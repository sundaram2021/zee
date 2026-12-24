use super::*;
use std::collections::{HashMap, HashSet};
use tempfile::TempPath;

pub(crate) const STALE: &str = "Files or staging changed. Refresh and review before committing.";

pub struct CommitReview {
    head: String,
    staged: String,
    tree: String,
    paths: Vec<String>,
    changed: HashSet<String>,
    tracked: HashMap<String, String>,
    replacements: Option<(tempfile::TempDir, HashSet<String>)>,
}

fn pending(files: &[Change]) -> impl Iterator<Item = &str> {
    files.iter().filter(|f| f.pending).map(|f| f.path.as_str())
}

fn index_info(dir: &Path) -> Result<(PathBuf, String, String)> {
    let info = git(
        dir,
        &[
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            "index",
            "--git-path",
            "objects",
            "HEAD",
        ],
    )?;
    let mut lines = info.lines();
    let index = PathBuf::from(lines.next().context("Missing index")?);
    let objects = lines.next().context("Missing object database")?;
    let head = lines.next().context("Missing HEAD")?;
    ensure!(
        lines.next().is_none()
            && index.is_absolute()
            && index.is_file()
            && !index.is_symlink()
            && Path::new(objects).is_absolute(),
        "Invalid Git metadata"
    );
    Ok((index, objects.into(), head.into()))
}

impl Repo {
    pub fn review_commit(&self, c: &Chat, files: &[Change]) -> Result<CommitReview> {
        let dir = self.review_root(c)?;
        let mut tracked = HashMap::new();
        let paths: Vec<_> = pending(files).map(str::to_owned).collect();
        if paths.is_empty() {
            let head = git(&dir, &["rev-parse", "HEAD"])?;
            return Ok(CommitReview {
                tree: head.clone(),
                head,
                paths,
                changed: HashSet::new(),
                tracked,
                staged: String::new(),
                replacements: None,
            });
        }
        // The preview must not stage files or leave unconfirmed blobs in the repo.
        let (index, objects, head) = index_info(&dir)?;
        let snapshot = tempfile::tempdir_in(&self.data)?;
        let root = snapshot.path();
        let copy = root.join("index");
        fs::copy(index, &copy)?;
        let store = root.join("objects");
        fs::create_dir_all(store.join("info"))?;
        fs::write(store.join("info/alternates"), format!("{objects}\n"))?;
        let run =
            |args: &[&str], input| process::indexed_git(&dir, args, &copy, Some(&store), input);
        let staged = run(&["write-tree"], None)?;
        let trust_mode = run(
            &[
                "config",
                "--bool",
                "--default",
                "true",
                "--get",
                "core.filemode",
            ],
            None,
        )? == "true";
        // With core.filemode=false Git retains the staged executable bit and
        // defaults new paths to 100644, even on an executable filesystem.
        let mut executables = HashSet::new();
        if !trust_mode {
            let mut paths = files
                .iter()
                .filter(|f| f.pending && !f.untracked)
                .peekable();
            while paths.peek().is_some() {
                let mut args = vec!["--literal-pathspecs", "ls-files", "--stage", "-z", "--"];
                let mut bytes = 0;
                // Bound the command line on Windows, not just the path count.
                for file in paths.by_ref() {
                    args.push(&file.path);
                    bytes += file.path.len() + 3;
                    if bytes >= 16000 {
                        break;
                    }
                }
                let entries = run(&args, None)?;
                for entry in entries.split_terminator('\0') {
                    if let Some((mode, path)) = entry.split_once('\t')
                        && mode.starts_with("100755 ")
                    {
                        executables.insert(path.to_owned());
                    }
                }
            }
        }
        // Hash through Git's clean filters, but don't write blob objects. Only
        // the disposable index and its directory trees need to exist on disk.
        let mut names = Vec::new();
        let mut regular = Vec::new();
        let mut special = Vec::new();
        let mut updates = Vec::new();
        for file in files.iter().filter(|f| f.pending) {
            let path = &file.path;
            let meta = match fs::symlink_metadata(dir.join(path)) {
                Ok(m) => m,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    write!(updates, "0 {}\t{path}\0", "0".repeat(head.len()))?;
                    continue;
                }
                Err(e) => return Err(e.into()),
            };
            if !meta.is_file() {
                ensure!(meta.is_symlink() || meta.is_dir(), "Unsupported file type");
                write!(special, "{path}\0")?;
                continue;
            }
            #[cfg(unix)]
            let disk_executable = {
                use std::os::unix::fs::PermissionsExt;
                meta.permissions().mode() & 0o100 != 0
            };
            #[cfg(not(unix))]
            let disk_executable = false;
            let executable = if trust_mode {
                disk_executable
            } else {
                executables.contains(path)
            };
            regular.push((file, if executable { "100755" } else { "100644" }));
            // --stdin-paths accepts Git's C-style quoted paths.
            writeln!(names, "{}", serde_json::to_string(path)?)?;
        }
        if !regular.is_empty() {
            let ids = run(&["hash-object", "--stdin-paths"], Some(names))?;
            ensure!(ids.lines().count() == regular.len(), STALE);
            for ((file, mode), id) in regular.into_iter().zip(ids.lines()) {
                let path = &file.path;
                write!(updates, "{mode} {id}\t{path}\0")?;
            }
        }
        if !updates.is_empty() {
            run(&["update-index", "-z", "--index-info"], Some(updates))?;
        }
        if !special.is_empty() {
            run(
                &[
                    "--literal-pathspecs",
                    "add",
                    "--pathspec-from-file=-",
                    "--pathspec-file-nul",
                ],
                Some(special),
            )?;
        }
        let tree = run(&["write-tree", "--missing-ok"], None)?;
        // Raw records describe every branch difference (including deletions)
        // without opening blobs absent from the temporary object store.
        let raw = |base: &str| {
            run(
                &[
                    "diff",
                    "--cached",
                    "--raw",
                    "--no-abbrev",
                    "--no-renames",
                    "--no-ext-diff",
                    "-z",
                    base,
                    "--",
                ],
                None,
            )
        };
        let replacements: HashSet<_> = files
            .iter()
            .filter(|f| f.recreated)
            .map(|f| f.path.clone())
            .collect();
        let mut changed = HashSet::new();
        let mut collect = |base: &str| -> Result<()> {
            let records = raw(base)?;
            let mut fields = records.split_terminator('\0');
            while let Some(header) = fields.next() {
                let path = fields.next().context("Missing reviewed path")?;
                if base == head {
                    changed.insert(path.to_owned());
                }
                let preview_base = if replacements.contains(path) {
                    &head
                } else {
                    &c.start
                };
                if base == preview_base {
                    tracked.insert(path.to_owned(), header.to_owned());
                }
            }
            Ok(())
        };
        collect(&head)?;
        if c.start != head {
            collect(&c.start)?;
        }
        Ok(CommitReview {
            head,
            staged,
            tree,
            paths,
            changed,
            tracked,
            replacements: (!replacements.is_empty()).then_some((snapshot, replacements)),
        })
    }
}

impl CommitReview {
    pub fn matches_head(&self) -> bool {
        !self.paths.is_empty() && self.changed.is_empty()
    }

    pub fn includes(&self, path: &str) -> bool {
        self.changed.contains(path)
    }

    pub fn has_diff(&self, path: &str) -> bool {
        self.tracked.contains_key(path)
    }

    pub fn file_diff(&self, repo: &Repo, chat: &Chat, path: &str) -> Result<String> {
        let dir = repo.review_root(chat)?;
        let mut args = vec![
            "--literal-pathspecs",
            "diff",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
        ];
        if self.paths.is_empty() {
            args.extend([&chat.start, &self.head, "--", path]);
            return git(&dir, &args);
        }
        // Read the patch and its mode/type in one Git invocation. For a
        // worktree modification the raw destination ID is zero; the patch
        // index line supplies the actual blob ID (mode-only edits reuse it).
        args.extend(["--raw", "-p", "--full-index", "--no-abbrev", "-z"]);
        // The live index sees a deletion. Only the review index includes the
        // replacement, so compare it with HEAD and validate the same raw record.
        let diff = if let Some((snapshot, paths)) = &self.replacements
            && paths.contains(path)
        {
            args.extend([&self.head, "--", path]);
            let root = snapshot.path();
            process::indexed_git(
                &dir,
                &args,
                &root.join("index"),
                Some(&root.join("objects")),
                None,
            )?
        } else {
            args.extend([&chat.start, "--", path]);
            git(&dir, &args)?
        };
        let Some(expected) = self.tracked.get(path) else {
            ensure!(diff.is_empty(), STALE);
            return Ok(diff);
        };
        let (record, patch) = diff.split_once("\0\0").context(STALE)?;
        let (header, name) = record.split_once('\0').context(STALE)?;
        ensure!(name == path, STALE);
        let mut fields: Vec<_> = header.split_whitespace().collect();
        ensure!(fields.len() == 5, STALE);
        if fields[1] != "000000" && fields[3].bytes().all(|b| b == b'0') {
            fields[3] = patch
                .lines()
                .rev()
                .find_map(|line| {
                    let (_, ids) = line.strip_prefix("index ")?.split_once("..")?;
                    ids.split_whitespace().next()
                })
                .unwrap_or(fields[2]);
        }
        ensure!(fields.join(" ") == *expected, STALE);
        Ok(patch.to_owned())
    }

    pub fn commit(&self, repo: &Repo, c: &Chat, message: &str) -> Result<String> {
        ensure!(
            !self.changed.is_empty(),
            "Nothing to commit: reviewed files match HEAD"
        );
        ensure!(!message.trim().is_empty(), "Enter a commit message");
        ensure!(
            !self.paths.is_empty()
                && pending(&repo.changes(c)?).eq(self.paths.iter().map(String::as_str)),
            STALE
        );
        let dir = repo.checked(c)?;
        let (index, _, head) = index_info(&dir)?;
        ensure!(head == self.head, STALE);
        // Follow Git's index lock protocol. Build and commit only the verified
        // candidate. Never reset the worktree or roll back somebody else's index.
        let lock = index.with_extension("lock");
        fs::File::create_new(&lock)
            .context("Git index busy. Retry after the other operation finishes.")?;
        let lock = TempPath::try_from_path(lock)?;
        fs::copy(&index, &lock)?;
        let run = |args: &[&str]| process::indexed_git(&dir, args, &lock, None, None);
        ensure!(run(&["write-tree"])? == self.staged, STALE);
        run(&["add", "-A", "--", "."])?;
        ensure!(
            run(&["write-tree"])? == self.tree && repo.head(c)? == self.head,
            STALE
        );
        let notice = run(&["commit", "-m", message])?;
        lock.persist(index)
            .context("Committed. Could not update the index; check Git status.")?;
        Ok(notice)
    }
}
