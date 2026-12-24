use crate::{
    harness::Provider,
    process::{self, Stop, call},
};
mod chat_list;
pub use chat_list::ChatRow;
mod project;
mod review;
use anyhow::{Context, Result, ensure};
pub use project::{clone_github, local_files, new_project};
pub use review::CommitReview;
pub(crate) use review::STALE as STALE_REVIEW;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    fs,
    io::Write,
    path::{Component, Path, PathBuf},
    sync::Mutex,
};
use tempfile::NamedTempFile;

pub fn save(path: &Path, value: &impl Serialize) -> Result<()> {
    stage(path, value)?.persist(path)?;
    Ok(())
}

fn stage(path: &Path, value: &impl Serialize) -> Result<NamedTempFile> {
    let mut file = NamedTempFile::new_in(path.parent().context("Missing parent")?)?;
    serde_json::to_writer(&mut file, value)?;
    file.as_file().sync_all()?;
    Ok(file)
}

pub fn private(path: &Path) -> Result<()> {
    let mut b = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        b.mode(0o700);
    }
    b.recursive(true).create(path)?;
    ensure!(!path.is_symlink(), "Refusing a linked data directory");
    Ok(())
}

#[derive(Clone, Debug)]
pub struct Repo {
    pub root: PathBuf,
    pub data: PathBuf,
    pub github: Option<String>,
    pub local: bool,
}

#[derive(Default)]
pub struct Change {
    pub path: String,
    pub pending: bool,
    pub untracked: bool,
    pub recreated: bool,
    pub kind: char,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq)]
pub struct Chat {
    pub id: String,
    pub title: String,
    pub provider: Provider,
    pub base: String,
    pub start: String,
    pub notes: String,
    pub pr: Option<u64>,
    pub done: bool,
    #[serde(skip)]
    missing_record: bool,
}

// The desktop holds instance.lock. Only overlapping tasks in this process
// need to serialize the same record's compare-and-save.
static BUSY_CHATS: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());
pub struct ChatLock(PathBuf);

impl Drop for ChatLock {
    fn drop(&mut self) {
        BUSY_CHATS.lock().unwrap().remove(&self.0);
    }
}

impl Chat {
    pub fn branch(&self) -> String {
        format!("zee/{}", self.id)
    }
}

fn git(dir: &Path, args: &[&str]) -> Result<String> {
    call(dir, "git", args)
}

pub fn github_repo(url: &str) -> Option<String> {
    let repo = [
        "https://github.com/",
        "git@github.com:",
        "ssh://git@github.com/",
    ]
    .iter()
    .find_map(|p| url.strip_prefix(p))?
    .trim_end_matches('/');
    let repo = repo.strip_suffix(".git").unwrap_or(repo);
    let parts: Vec<_> = repo.split('/').collect();
    (parts.len() == 2
        && parts.iter().all(|s| {
            !s.is_empty()
                && !matches!(*s, "." | "..")
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
        }))
    .then(|| repo.to_owned())
}

impl Repo {
    pub fn open(dir: &Path, home: &Path) -> Result<Self> {
        let root = dir
            .canonicalize()
            .context("Choose an existing project folder")?;
        ensure!(
            root.is_dir() && root.parent().is_some(),
            "Choose a project directory"
        );
        private(home)?;
        let storage = home.canonicalize()?;
        ensure!(
            !storage.starts_with(&root) && !root.starts_with(&storage),
            "Keep projects and Zee data in separate folders"
        );
        let local = project::local_only(&root)?;
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut hash = DefaultHasher::new();
        root.hash(&mut hash);
        let data = home.join(format!("repo-{:016x}", hash.finish()));
        private(&data)?;
        let marker = data.join("root.json");
        if marker.exists() {
            ensure!(
                serde_json::from_slice::<PathBuf>(&fs::read(marker)?)? == root,
                "Repository identity mismatch"
            );
        } else {
            save(&marker, &root)?;
        }
        let github = if local {
            None
        } else {
            git(&root, &["config", "--get", "remote.origin.url"])
                .ok()
                .and_then(|url| github_repo(&url))
        };
        Ok(Self {
            root,
            data,
            github,
            local,
        })
    }

    pub fn chats(&self) -> Result<Vec<Chat>> {
        Ok(self.load_chats(|c| c, |c| &c.id)?.0)
    }

    fn load_chats<T>(
        &self,
        row: impl Fn(Chat) -> T,
        id: impl Fn(&T) -> &str,
    ) -> Result<(Vec<T>, String)> {
        let mut chats = vec![];
        let mut warning = String::new();
        if self.local {
            return Ok((chats, warning));
        }
        let mut pending = Vec::new();
        for entry in fs::read_dir(&self.data)? {
            let path = entry?.path();
            if path.extension().is_some_and(|ext| ext == "chat") {
                match self
                    .read_chat(&path)
                    .and_then(|chat| chat.context("Missing chat metadata"))
                {
                    Ok(c) => chats.push(row(c)),
                    Err(_) if path.with_extension("archiving").try_exists()? => continue,
                    Err(err) => return Err(err),
                }
            } else if path.extension().is_some_and(|ext| ext == "archiving") {
                pending.push(path);
            }
        }
        for path in pending {
            let Some(key) = path
                .file_stem()
                .and_then(|s| s.to_str())
                .filter(|s| valid_id(s))
            else {
                continue;
            };
            chats.retain(|item| id(item) != key);
            match self.recover_archive(&path) {
                Ok(Some(c)) => chats.push(row(c)),
                Ok(None) => (),
                Err(err) => {
                    warning = format!("Cleanup pending for {}: {err:#}", &key[24..]);
                }
            }
        }
        chats.sort_by(|a, b| id(b).cmp(id(a)));
        Ok((chats, warning))
    }
    pub fn initial_chat(&self, chats: &[ChatRow]) -> Option<usize> {
        let saved = read_state::<String>(&self.data.join("active.json"))
            .ok()
            .flatten();
        chats
            .iter()
            .position(|c| !c.done() && Some(c.id()) == saved.as_deref())
            .or_else(|| chats.iter().position(|c| !c.done()))
    }
    pub fn remember_chat(&self, c: &Chat) -> Result<()> {
        if !c.done {
            ensure!(!self.data.is_symlink(), "Refusing a linked data directory");
            save(&self.data.join("active.json"), &c.id)?;
        }
        Ok(())
    }
    fn reply_path(&self, id: u64) -> Result<PathBuf> {
        use sha2::{Digest, Sha256};
        ensure!(!self.data.is_symlink(), "Refusing a linked data directory");
        let slug = self.github.as_ref().context("Missing GitHub origin")?;
        let origin = Sha256::digest(slug.as_bytes());
        Ok(self.data.join(format!("reply-{origin:x}-{id}.json")))
    }

    pub fn reply(&self, id: u64) -> Result<String> {
        let Some((root, slug, number, text)) =
            read_state::<(PathBuf, String, u64, String)>(&self.reply_path(id)?)?
        else {
            return Ok(String::new());
        };
        ensure!(
            root == self.root
                && Some(&slug) == self.github.as_ref()
                && number == id
                && !text.contains('\0'),
            "Invalid GitHub reply draft"
        );
        Ok(text)
    }

    /// Returns false if a different draft replaced the expected version.
    pub fn save_reply(&self, id: u64, previous: &str, text: &str) -> Result<bool> {
        let path = self.reply_path(id)?;
        let marker = self.data.join("root.json");
        ensure!(
            marker.symlink_metadata()?.is_file(),
            "Invalid project marker"
        );
        let lock = fs::File::open(marker)?;
        lock.try_lock().context("Project data is busy")?;
        let result = self.update_reply(&path, id, previous, text);
        // A concurrently spawned child may still hold a copy of this descriptor.
        lock.unlock()?;
        result
    }

    fn update_reply(&self, path: &Path, id: u64, previous: &str, text: &str) -> Result<bool> {
        let current = self.reply(id)?;
        if current == text {
            return Ok(true);
        }
        if current != previous {
            return Ok(false);
        }
        if text.is_empty() {
            fs::remove_file(path)?;
        } else {
            let value = (&self.root, &self.github, id, text);
            ensure!(
                serde_json::to_vec(&value)?.len() < 1 << 20,
                "Reply #{id} too large"
            );
            save(path, &value)?;
        }
        Ok(true)
    }

    fn draft_path(&self, c: &Chat) -> Result<PathBuf> {
        ensure!(!self.data.is_symlink(), "Refusing a linked data directory");
        ensure!(valid_id(&c.id), "Invalid chat id");
        Ok(self.data.join(format!("{}.pr.json", c.id)))
    }
    pub fn pr_draft(&self, c: &Chat) -> Result<Option<(String, String)>> {
        if c.done || c.pr.is_some() || self.github.is_none() {
            return Ok(None);
        }
        let Some((slug, base, draft)) =
            read_state::<(String, String, (String, String))>(&self.draft_path(c)?)?
        else {
            return Ok(None);
        };
        ensure!(
            Some(&slug) == self.github.as_ref() && base == c.base,
            "PR draft belongs to a different origin or base"
        );
        Ok(Some(draft))
    }
    pub fn save_pr_draft(&self, c: &Chat, title: &str, body: &str) -> Result<()> {
        ensure!(
            !c.done && c.pr.is_none(),
            "Chat is archived or already linked"
        );
        let slug = self.github.as_ref().context("Missing GitHub origin")?;
        let value = (slug, &c.base, (title, body));
        ensure!(
            serde_json::to_vec(&value)?.len() < 1 << 20,
            "PR draft too large"
        );
        save(&self.draft_path(c)?, &value)
    }
    pub fn clear_pr_draft(&self, c: &Chat) -> Result<()> {
        match fs::remove_file(self.draft_path(c)?) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            result => Ok(result?),
        }
    }
    pub fn tree(&self, c: &Chat) -> PathBuf {
        self.data.join(&c.id)
    }
    fn meta(&self, c: &Chat) -> PathBuf {
        self.data.join(format!("{}.chat", c.id))
    }
    pub fn log(&self, c: &Chat) -> PathBuf {
        self.data.join(format!("{}.jsonl", c.id))
    }
    fn read_chat(&self, path: &Path) -> Result<Option<Chat>> {
        ensure!(!self.data.is_symlink(), "Refusing a linked data directory");
        let chat: Option<Chat> = read_state(path)?;
        if let Some(c) = &chat {
            ensure!(valid_id(&c.id) && path == self.meta(c), "Invalid chat id");
        }
        Ok(chat)
    }
    fn lock_chat(&self, c: &Chat) -> Result<ChatLock> {
        ensure!(
            !self.local && valid_id(&c.id) && !self.data.is_symlink(),
            "Invalid chat"
        );
        let path = self.meta(c);
        ensure!(
            BUSY_CHATS.lock().unwrap().insert(path.clone()),
            "Chat is busy"
        );
        Ok(ChatLock(path))
    }
    pub fn current_chat(&self, c: &Chat) -> Result<Chat> {
        ensure!(
            !self.local && !c.done && valid_id(&c.id) && !self.pending(c).try_exists()?,
            "Chat changed or cleanup is pending."
        );
        self.read_chat(&self.meta(c))?
            .filter(|chat| !chat.done)
            .context("Chat changed. The record is missing or archived.")
    }
    pub fn check_chat(&self, c: &Chat) -> Result<()> {
        ensure!(
            self.current_chat(c)? == *c,
            "Chat changed. Choose Pin notes to review and reload without losing your draft."
        );
        Ok(())
    }
    pub fn lock_live_chat(&self, c: &Chat) -> Result<ChatLock> {
        let lock = self.lock_chat(c)?;
        self.check_chat(c)?;
        Ok(lock)
    }
    pub fn update_chat(&self, c: &mut Chat, edit: impl FnOnce(&mut Chat)) -> Result<()> {
        let _guard = self.lock_live_chat(c)?;
        let mut next = c.clone();
        edit(&mut next);
        ensure!(next.id == c.id && !next.done, "Invalid chat update");
        self.save_chat(&next, Some(c))?;
        *c = next;
        Ok(())
    }
    fn save_chat(&self, next: &Chat, expected: Option<&Chat>) -> Result<()> {
        let path = self.meta(next);
        let staged = stage(&path, next)?;
        // Recheck after sync, as close as possible to the atomic rename.
        ensure!(
            self.read_chat(&path)?.as_ref() == expected,
            "Chat changed. Choose Pin notes to review and reload."
        );
        if expected.is_some() {
            staged.persist(path)?;
        } else {
            staged.persist_noclobber(path)?;
        }
        Ok(())
    }
    // A concurrent worktree add may observe another add before Git writes
    // its commondir file. Lock only the shared administrative mutations,
    // including when separate Zee processes open linked checkouts.
    fn lock_worktrees(&self) -> Result<fs::File> {
        let common = PathBuf::from(git(
            &self.root,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        )?);
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(common.join("zee-worktrees.lock"))?;
        lock.lock().context("Cannot lock Git worktree metadata")?;
        Ok(lock)
    }
    pub fn create(&self, title: &str, provider: Provider) -> Result<Chat> {
        use std::time::{SystemTime, UNIX_EPOCH};
        ensure!(!self.local, "Initialize Git before creating a worktree");
        let _guard = self.lock_worktrees()?;
        let c = Chat {
            id: format!(
                "{:032x}",
                SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
            ),
            title: title.trim().chars().take(100).collect(),
            provider,
            base: git(&self.root, &["symbolic-ref", "--short", "HEAD"])
                .context("Check out a branch first")?,
            start: git(&self.root, &["rev-parse", "HEAD"])?,
            notes: String::new(),
            pr: None,
            done: false,
            missing_record: false,
        };
        let dir = self.tree(&c);
        ensure!(
            !dir.try_exists()? && !self.meta(&c).try_exists()?,
            "Chat already exists"
        );
        git(
            &self.root,
            &[
                "worktree",
                "add",
                "-b",
                &c.branch(),
                dir.to_str().context("Non-UTF8 path")?,
                &c.start,
            ],
        )?;
        save(&self.meta(&c), &c)
            .with_context(|| format!("Checkout preserved at {}", dir.display()))?;
        Ok(c)
    }
    pub fn checked(&self, c: &Chat) -> Result<PathBuf> {
        ensure!(!c.done, "Chat is archived");
        self.checked_checkout(c)
    }
    fn checked_checkout(&self, c: &Chat) -> Result<PathBuf> {
        ensure!(!self.local && valid_id(&c.id), "Invalid chat");
        let dir = self.tree(c);
        ensure!(
            !self.data.is_symlink()
                && !dir.is_symlink()
                && dir.is_dir()
                && !dir.join(".git").is_symlink()
                && dir.join(".git").is_file(),
            "Missing or replaced worktree"
        );
        ensure!(
            dir.canonicalize()?.parent() == Some(self.data.canonicalize()?.as_path()),
            "Worktree moved"
        );
        // Read all three checkout properties from a single Git invocation.
        // Always recheck them, including immediately before a native prompt.
        let common = git(
            &self.root,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        )?;
        let state = git(
            &dir,
            &[
                "rev-parse",
                "--path-format=absolute",
                "--git-common-dir",
                "--show-toplevel",
                "--symbolic-full-name",
                "HEAD",
            ],
        )?;
        let mut fields = state.lines();
        let git_dir = fields.next().context("Missing repository identity")?;
        let root = fields.next().context("Missing worktree root")?;
        let branch = fields.next().context("Missing worktree branch")?;
        ensure!(
            fields.next().is_none()
                && Path::new(git_dir).is_absolute()
                && Path::new(root).is_absolute()
                && fs::canonicalize(common)? == fs::canonicalize(git_dir)?
                && fs::canonicalize(root)? == dir.canonicalize()?,
            "Wrong repository"
        );
        ensure!(
            branch == format!("refs/heads/{}", c.branch()),
            "Chat branch changed"
        );
        Ok(dir)
    }
    pub fn head(&self, c: &Chat) -> Result<String> {
        git(&self.checked(c)?, &["rev-parse", "HEAD"])
    }
    pub fn status(&self, c: &Chat) -> Result<String> {
        git(
            &self.checked(c)?,
            &["status", "--short", "--untracked-files=all"],
        )
    }
    fn review_root(&self, c: &Chat) -> Result<PathBuf> {
        let dir = self.checked(c)?;
        ensure!(
            c.start.len() >= 40 && c.start.bytes().all(|b| b.is_ascii_hexdigit()),
            "Invalid base"
        );
        Ok(dir)
    }
    pub fn changes(&self, c: &Chat) -> Result<Vec<Change>> {
        let dir = self.review_root(c)?;
        // Keep both sides of renames selectable. NUL delimiters preserve
        // whitespace and avoid Git's quoting rules for non-ASCII names.
        let status = git(
            &dir,
            &[
                "status",
                "--porcelain=v1",
                "-z",
                "--no-renames",
                "--untracked-files=all",
            ],
        )?;
        let names = git(
            &dir,
            &[
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "--name-status",
                "--no-renames",
                "-z",
                &c.start,
                "--",
            ],
        )?;
        let mut files = std::collections::BTreeMap::new();
        let mut fields = names.split_terminator('\0');
        while let Some(kind) = fields.next() {
            let path = fields.next().context("Missing diff path")?;
            files.insert(
                path,
                Change {
                    kind: kind.chars().next().context("Missing status")?,
                    ..Default::default()
                },
            );
        }
        for record in status.split_terminator('\0') {
            let path = record.get(3..).context("Missing status path")?;
            let file = files.entry(path).or_default();
            // A path added since branching and deleted now is absent from
            // both ends of the branch diff. Keep its pending Git status.
            if matches!(&record[..2], " D" | "D " | "MD" | "TD") {
                file.kind = 'D';
            }
            // Git reports a staged deletion followed by a replacement as
            // two records for the same path: D and ?? (in either order).
            let untracked = record.starts_with("?? ");
            if file.pending && (file.untracked || untracked) {
                file.recreated = true;
                file.kind = 'M';
            }
            file.pending = true;
            file.untracked = untracked && !file.recreated;
        }
        Ok(files
            .into_iter()
            .map(|(path, file)| Change {
                path: path.into(),
                ..file
            })
            .collect())
    }
    #[cfg(test)]
    pub fn commit(&self, c: &Chat, message: &str) -> Result<String> {
        self.review_commit(c, &self.changes(c)?)?
            .commit(self, c, message)
    }
    pub fn push(&self, c: &Chat) -> Result<String> {
        let dir = self.checked(c)?;
        let origin = git(&dir, &["remote", "get-url", "--push", "origin"])?;
        ensure!(
            self.github.is_some() && github_repo(&origin) == self.github,
            "Push target differs from GitHub origin"
        );
        let sha = git(&dir, &["rev-parse", "HEAD"])?;
        git(
            &dir,
            &[
                "push",
                "origin",
                &format!("{sha}:refs/heads/{}", c.branch()),
            ],
        )?;
        Ok(sha)
    }
    fn check_base(&self, c: &Chat) -> Result<()> {
        ensure!(
            git(&self.root, &["symbolic-ref", "--short", "HEAD"])? == c.base,
            "Switch the main checkout back to {}",
            c.base
        );
        ensure!(
            git(&self.root, &["status", "--porcelain"])?.is_empty(),
            "Main checkout has changes"
        );
        Ok(())
    }
    pub fn preview_merge(&self, c: &Chat) -> Result<()> {
        self.check_base(c)?;
        git(
            &self.root,
            &["merge-base", "--is-ancestor", "HEAD", &c.branch()],
        )
        .context("Cannot fast-forward the original checkout to this branch")?;
        Ok(())
    }
    pub fn merge_local(&self, c: &Chat) -> Result<()> {
        ensure!(self.status(c)?.is_empty(), "Commit your changes first");
        self.check_base(c)?;
        git(&self.root, &["merge", "--ff-only", &self.head(c)?])?;
        Ok(())
    }
    // Git ignores ignored files when removing worktrees. Check them explicitly.
    // Keep the branch as a recovery point even after the checkout is gone.
    pub fn finish(&self, c: &mut Chat, merged_head: Option<&str>) -> Result<()> {
        let _chat = self.lock_chat(c)?;
        crate::harness::opencode::release_for(&self.tree(c));
        let _guard = self.lock_worktrees()?;
        let dir = self.checked_checkout(c)?;
        ensure!(
            !git(&dir, &["ls-files", "-v", "-z"])?
                .split_terminator('\0')
                .any(|s| s
                    .as_bytes()
                    .first()
                    .is_some_and(|b| b.is_ascii_lowercase() || *b == b'S')),
            "Hidden index changes may be present. Restore normal tracking before cleanup."
        );
        let before = git(&dir, &["rev-parse", "HEAD"])?;
        if let Some(sha) = merged_head {
            ensure!(sha == before, "New commits since merge, keeping checkout");
        }
        ensure!(
            git(
                &dir,
                &[
                    "status",
                    "--porcelain",
                    "--ignored",
                    "--untracked-files=all",
                    "--ignore-submodules=none"
                ]
            )?
            .is_empty(),
            "Checkout retained. Commit or move all changes, including ignored files."
        );
        ensure!(
            git(&dir, &["rev-parse", "HEAD"])? == before,
            "Branch changed during cleanup"
        );
        let path = self.meta(c);
        let expected = (!c.missing_record).then_some(&*c);
        let dir = dir.to_str().context("Invalid path")?;
        let pending = self.pending(c);
        ensure!(
            !pending.try_exists()?,
            "Cleanup pending. Reopen the project."
        );
        // Keep the real record untouched until Git succeeds. A separate snapshot
        // also covers recovered checkouts that never had a chat file.
        stage(&pending, &(!c.missing_record, &*c))?.persist_noclobber(&pending)?;
        let remove = || {
            ensure!(
                self.read_chat(&path)?.as_ref() == expected,
                "Chat changed. Refresh before cleanup."
            );
            git(&self.root, &["worktree", "remove", dir])
        };
        let result = remove().map(|_| ());
        // Git can remove the checkout and then fail to delete its administrative files.
        match self.reconcile_removal(c) {
            Ok(()) => {
                result?;
                ensure!(c.done, "Git retained the checkout");
                Ok(())
            }
            Err(err) => {
                let message = if c.done {
                    "Worktree removed; archive pending"
                } else {
                    "Worktree retained or uncertain; pending cleanup"
                };
                let detail = format!("{message}. Reopen the project to retry: {err:#}");
                match result {
                    Err(original) => Err(original.context(detail)),
                    Ok(()) => Err(anyhow::anyhow!(detail)),
                }
            }
        }
    }

    fn reconcile_removal(&self, c: &mut Chat) -> Result<()> {
        if self.checkout_present(c)? {
            self.checked_checkout(c)
                .context("Repair the checkout before retrying cleanup")?;
            ensure!(
                self.read_chat(&self.meta(c))?.is_some() || c.missing_record,
                "Missing chat record. Reopen to recover pinned notes."
            );
            fs::remove_file(self.pending(c))?;
        } else {
            c.done = true;
            if let Some(archived) = self.complete_archive(c)? {
                *c = archived;
            }
        }
        Ok(())
    }

    fn pending(&self, c: &Chat) -> PathBuf {
        self.data.join(format!("{}.archiving", c.id))
    }

    fn checkout_present(&self, c: &Chat) -> Result<bool> {
        let tree = self.tree(c);
        Ok(tree.is_symlink() || tree.try_exists()?)
    }

    fn complete_archive(&self, snapshot: &Chat) -> Result<Option<Chat>> {
        let path = self.meta(snapshot);
        let current = self.read_chat(&path)?;
        let mut latest = current
            .clone()
            .or_else(|| (!snapshot.missing_record).then(|| snapshot.clone()));
        if let Some(c) = &mut latest {
            c.done = true;
            if current.as_ref() != Some(c) {
                self.save_chat(c, current.as_ref())?;
            }
        }
        fs::remove_file(self.pending(snapshot))?;
        Ok(latest)
    }

    fn recover_archive(&self, path: &Path) -> Result<Option<Chat>> {
        ensure!(!self.data.is_symlink(), "Invalid data directory");
        let Some((had_record, mut snapshot)) = read_state::<(bool, Chat)>(path)? else {
            return Ok(None);
        };
        ensure!(
            valid_id(&snapshot.id) && self.pending(&snapshot) == path,
            "Invalid cleanup marker"
        );
        snapshot.missing_record = !had_record;
        let _guard = self.lock_chat(&snapshot)?;
        if !path.try_exists()? {
            return self.read_chat(&self.meta(&snapshot));
        }
        if !self.checkout_present(&snapshot)? {
            return self.complete_archive(&snapshot);
        }
        self.checked_checkout(&snapshot)
            .context("Repair the checkout and reopen the project")?;
        let mut current = self.read_chat(&self.meta(&snapshot))?;
        if current.is_none() && had_record {
            self.save_chat(&snapshot, None)?;
            current = Some(snapshot);
        }
        fs::remove_file(path)?;
        Ok(current)
    }
}

fn read_state<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    let meta = match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        result => result?,
    };
    ensure!(
        meta.is_file() && meta.len() < 1 << 20,
        "Invalid local state"
    );
    Ok(Some(
        serde_json::from_slice(&fs::read(path)?)
            .map_err(|_| anyhow::anyhow!("Invalid local state"))?,
    ))
}

fn valid_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|x| x.is_ascii_hexdigit())
}

pub fn safe_path(root: &Path, rel: &Path) -> Result<PathBuf> {
    ensure!(!rel.as_os_str().is_empty(), "Empty path");
    let mut file = root.to_owned();
    for part in rel.components() {
        let Component::Normal(part) = part else {
            anyhow::bail!("Choose a path inside this chat")
        };
        ensure!(
            !part.eq_ignore_ascii_case(".git") && !part.to_string_lossy().contains(':'),
            "Invalid filename"
        );
        file.push(part);
        ensure!(!file.is_symlink(), "Symlink editing is disabled");
    }
    ensure!(
        file.parent()
            .unwrap()
            .canonicalize()?
            .starts_with(root.canonicalize()?),
        "Path leaves chat"
    );
    Ok(file)
}

pub fn read_file(root: &Path, rel: &Path) -> Result<String> {
    let path = safe_path(root, rel)?;
    let info = path.metadata()?;
    ensure!(
        info.is_file() && info.len() <= 2 << 20,
        "Choose a text file up to 2 MiB"
    );
    let text = fs::read_to_string(path)?;
    ensure!(!text.contains('\0'), "Binary file");
    Ok(text)
}

pub fn write_file(root: &Path, rel: &Path, previous: Option<&str>, text: &str) -> Result<()> {
    let path = safe_path(root, rel)?;
    ensure!(text.len() <= 2 << 20, "Editor limit is 2 MiB");
    let mut tmp = NamedTempFile::new_in(path.parent().unwrap())?;
    tmp.write_all(text.as_bytes())?;
    tmp.as_file().sync_all()?;
    if let Some(old) = previous {
        ensure!(
            read_file(root, rel)? == old,
            "File changed on disk. Save a copy or reload."
        );
        tmp.as_file()
            .set_permissions(path.metadata()?.permissions())?;
        tmp.persist(path)?;
    } else {
        tmp.persist_noclobber(path)?;
    }
    Ok(())
}

impl Repo {
    // Include a completed or missing chat record only when a checkout still
    // exists and Git confirms both the exact branch and repository identity.
    pub fn managed(&self) -> Result<Vec<Chat>> {
        if self.local {
            return Ok(Vec::new());
        }
        let mut chats = std::collections::BTreeMap::new();
        for c in self.chats()? {
            chats.insert(c.id.clone(), c);
        }
        let mut list = Vec::new();
        for entry in fs::read_dir(&self.data)? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(id) = name.to_str().filter(|x| valid_id(x)) else {
                continue;
            };
            if !entry.file_type()?.is_dir()
                || self.data.join(format!("{id}.archiving")).try_exists()?
            {
                continue;
            }
            if let Some(chat) = chats.remove(id) {
                if !chat.done || self.checked_checkout(&chat).is_ok() {
                    list.push(chat);
                }
            } else {
                let mut c = Chat {
                    id: id.into(),
                    title: "Recovered checkout".into(),
                    provider: Provider::Codex,
                    base: String::new(),
                    start: String::new(),
                    notes: String::new(),
                    pr: None,
                    done: false,
                    missing_record: true,
                };
                if let Ok(head) = self.head(&c) {
                    c.start = head;
                    list.push(c);
                }
            }
        }
        list.sort_by(|a, b| b.id.cmp(&a.id));
        Ok(list)
    }
}

#[test]
fn refuse_to_overwrite_changed_or_invalid_replies() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let repo = Repo {
        root: tmp.path().join("a"),
        data: tmp.path().to_owned(),
        github: Some("example/a".into()),
        local: false,
    };
    save(&repo.data.join("root.json"), &repo.root)?;
    repo.save_reply(7, "", "newer")?;
    assert!(!repo.save_reply(7, "older", "")?);
    assert_eq!(repo.reply(7)?, "newer");
    let path = repo.reply_path(7)?;
    fs::copy(&path, repo.reply_path(9)?)?;
    assert!(repo.reply(9).is_err());
    fs::write(&path, b"{")?;
    assert!(repo.save_reply(7, "", "replacement").is_err());
    assert_eq!(fs::read(&path)?, b"{");
    #[cfg(unix)]
    {
        fs::remove_file(&path)?;
        std::os::unix::fs::symlink(repo.reply_path(9)?, &path)?;
        assert!(repo.reply(7).is_err());
        assert!(repo.save_reply(7, "", "replacement").is_err());
    }
    Ok(())
}
