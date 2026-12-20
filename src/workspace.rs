use crate::{harness::Provider, process::call};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Write,
    path::{Component, Path, PathBuf},
};
use tempfile::NamedTempFile;

pub fn save(path: &Path, value: &impl Serialize) -> Result<()> {
    let mut file = NamedTempFile::new_in(path.parent().context("Missing parent")?)?;
    serde_json::to_writer(&mut file, value)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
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
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Chat {
    pub id: String,
    pub title: String,
    pub provider: Provider,
    pub base: String,
    pub start: String,
    pub notes: String,
    pub pr: Option<u64>,
    pub done: bool,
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
        let root = fs::canonicalize(
            git(dir, &["rev-parse", "--show-toplevel"])
                .context("Select a Git repository with at least one commit")?,
        )?;
        git(&root, &["rev-parse", "--verify", "HEAD"]).context("Create an initial commit first")?;
        private(home)?;
        ensure!(
            !home.canonicalize()?.starts_with(&root),
            "Zee data must live outside the project"
        );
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
        let github = git(&root, &["remote", "get-url", "origin"])
            .ok()
            .and_then(|url| github_repo(&url));
        Ok(Self { root, data, github })
    }

    pub fn chats(&self) -> Result<Vec<Chat>> {
        let mut chats = vec![];
        for entry in fs::read_dir(&self.data)? {
            let path = entry?.path();
            if path.extension().is_some_and(|ext| ext == "chat") {
                let c: Chat = serde_json::from_slice(&fs::read(&path)?)?;
                ensure!(valid_id(&c.id) && path == self.meta(&c), "Invalid chat id");
                chats.push(c);
            }
        }
        chats.sort_by(|a, b| b.id.cmp(&a.id));
        Ok(chats)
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
    pub fn write(&self, c: &Chat) -> Result<()> {
        ensure!(valid_id(&c.id), "Invalid chat id");
        save(&self.meta(c), c)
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
        self.write(&c)
            .with_context(|| format!("Checkout preserved at {}", dir.display()))?;
        Ok(c)
    }
    pub fn checked(&self, c: &Chat) -> Result<PathBuf> {
        ensure!(!c.done && valid_id(&c.id), "Chat is archived or invalid");
        let dir = self.tree(c);
        ensure!(
            !dir.is_symlink() && dir.is_dir() && dir.join(".git").is_file(),
            "Missing or replaced worktree"
        );
        ensure!(
            dir.canonicalize()?.parent() == Some(self.data.canonicalize()?.as_path()),
            "Worktree moved"
        );
        let common = |d: &Path| -> Result<PathBuf> {
            Ok(fs::canonicalize(git(
                d,
                &["rev-parse", "--path-format=absolute", "--git-common-dir"],
            )?)?)
        };
        ensure!(
            common(&self.root)? == common(&dir)?
                && fs::canonicalize(git(&dir, &["rev-parse", "--show-toplevel"])?)?
                    == dir.canonicalize()?,
            "Wrong repository"
        );
        ensure!(
            git(&dir, &["symbolic-ref", "HEAD"])? == format!("refs/heads/{}", c.branch()),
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
    pub fn diff(&self, c: &Chat) -> Result<String> {
        let dir = self.checked(c)?;
        ensure!(
            c.start.len() >= 40 && c.start.bytes().all(|b| b.is_ascii_hexdigit()),
            "Invalid base"
        );
        let stat = git(&dir, &["status", "--short"])?;
        let diff = git(
            &dir,
            &["diff", "--no-ext-diff", "--no-textconv", &c.start, "--"],
        )?;
        Ok(format!(
            "{}\n\n{}",
            if stat.is_empty() {
                "Clean working tree"
            } else {
                &stat
            },
            diff
        ))
    }
    pub fn commit(&self, c: &Chat, message: &str) -> Result<String> {
        ensure!(!message.trim().is_empty(), "Enter a commit message");
        let dir = self.checked(c)?;
        git(&dir, &["add", "-A", "--", "."])?;
        git(&dir, &["commit", "-m", message])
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
    pub fn merge_local(&self, c: &Chat) -> Result<()> {
        ensure!(self.status(c)?.is_empty(), "Commit your changes first");
        ensure!(
            git(&self.root, &["symbolic-ref", "--short", "HEAD"])? == c.base,
            "Switch the main checkout back to {}",
            c.base
        );
        ensure!(
            git(&self.root, &["status", "--porcelain"])?.is_empty(),
            "Main checkout has changes"
        );
        git(&self.root, &["merge", "--ff-only", &self.head(c)?])?;
        Ok(())
    }
    // Git ignores ignored files when removing worktrees. Check them explicitly.
    // Keep the branch as a recovery point even after the checkout is gone.
    pub fn finish(&self, c: &mut Chat, merged_head: Option<&str>) -> Result<()> {
        let _guard = self.lock_worktrees()?;
        let dir = self.checked(c)?;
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
        git(
            &self.root,
            &["worktree", "remove", dir.to_str().context("Invalid path")?],
        )?;
        c.done = true;
        self.write(c)
    }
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
