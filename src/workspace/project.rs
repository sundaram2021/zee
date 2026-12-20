//! Opening a folder never stages user files. Only a reviewed first commit
//! transitions a plain editor into an isolated, worktree-backed project.
use super::*;
use anyhow::bail;

pub(super) fn local_only(root: &Path) -> Result<bool> {
    let marker = root.join(".git");
    ensure!(!marker.is_symlink(), "Linked Git metadata is unsupported");
    if !marker.try_exists()? {
        ensure!(
            !(root.join("HEAD").is_file() && root.join("objects").is_dir()),
            "Choose a working directory, not a bare repository"
        );
        return Ok(true);
    }
    ensure!(
        fs::canonicalize(git(root, &["rev-parse", "--show-toplevel"])?)? == root,
        "Select the project root"
    );
    if git(root, &["rev-parse", "--verify", "HEAD^{commit}"]).is_ok() {
        return Ok(false);
    }
    git(root, &["symbolic-ref", "HEAD"]).context("Cannot find a valid Git branch")?;
    ensure!(
        git(root, &["for-each-ref", "--count=1"])?.is_empty(),
        "Check out an existing branch in this repository"
    );
    Ok(true)
}

fn safe_name(name: &str) -> Result<()> {
    let lower = name.to_ascii_lowercase();
    let base = lower.split('.').next().unwrap_or("");
    ensure!(
        !name.is_empty()
            && name.len() <= 180
            && name.trim() == name
            && !name.ends_with('.')
            && !name.starts_with('-')
            && !matches!(lower.as_str(), "." | ".." | ".git")
            && !name
                .chars()
                .any(|c| c.is_control() || "/\\:*?\"<>|".contains(c))
            && !matches!(base, "aux" | "con" | "prn" | "nul" | "conin$" | "conout$")
            && !(base.len() == 4
                && (base.starts_with("com") || base.starts_with("lpt"))
                && base.as_bytes()[3].is_ascii_digit()),
        "Choose a simple folder name without separators or reserved characters"
    );
    Ok(())
}

fn destination(parent: &Path, name: &str, home: &Path) -> Result<PathBuf> {
    safe_name(name)?;
    let dir = parent.canonicalize()?.join(name);
    let storage = home.canonicalize()?;
    ensure!(
        !dir.starts_with(&storage) && !storage.starts_with(&dir),
        "Choose a folder outside Zee data"
    );
    ensure!(
        !dir.try_exists()? && !dir.is_symlink(),
        "That project folder already exists. Open it or choose another location."
    );
    Ok(dir)
}

pub fn new_project(parent: &Path, name: &str, home: &Path) -> Result<Repo> {
    let dir = destination(parent, name, home)?;
    fs::create_dir(&dir)?;
    Repo::open(&dir, home)
}

fn clone_source(input: &str) -> Result<(String, String)> {
    let value = input.trim();
    let slug = github_repo(value)
        .or_else(|| github_repo(&format!("https://github.com/{value}")))
        .context("Use owner/repository or a GitHub clone URL without credentials")?;
    let (owner, name) = slug.split_once('/').unwrap();
    ensure!(
        owner.len() <= 39
            && owner
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            && !owner.starts_with('-')
            && !owner.ends_with('-')
            && name.len() <= 100,
        "Invalid GitHub repository"
    );
    safe_name(name)?;
    let url = if value.starts_with("git@") || value.starts_with("ssh://") {
        format!("git@github.com:{slug}.git")
    } else {
        format!("https://github.com/{slug}.git")
    };
    Ok((url, name.to_owned()))
}

pub fn clone_github(parent: &Path, input: &str, home: &Path, stop: &Stop) -> Result<Repo> {
    let (url, name) = clone_source(input)?;
    let dir = destination(parent, &name, home)?;
    // Use a private sibling on the same volume. No incomplete checkout is
    // visible at the destination, even if Git is stopped or authentication fails.
    let tmp = tempfile::Builder::new()
        .prefix(".zee-download-")
        .tempdir_in(dir.parent().unwrap())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(tmp.path(), fs::Permissions::from_mode(0o700))?;
    }
    let transport = if url.starts_with("git@") {
        "protocol.ssh.allow=always"
    } else {
        "protocol.https.allow=always"
    };
    let expanded = git(tmp.path(), &["ls-remote", "--get-url", &url])?;
    ensure!(
        expanded == url,
        "A Git URL rewrite changed the clone destination. Use the matching GitHub HTTPS or SSH address."
    );
    process::run(
        tmp.path(),
        "git",
        &[
            "-c",
            "protocol.allow=never",
            "-c",
            transport,
            "-c",
            "http.followRedirects=false",
            "-c",
            "credential.interactive=false",
            "-c",
            "core.hooksPath=../disabled-hooks",
            "clone",
            "--filter=blob:none",
            "--no-recurse-submodules",
            "--",
            &url,
            "checkout",
        ],
        None,
        stop,
        3600,
        |_| Ok(()),
    )
    .context("Clone failed. For private projects check Git credentials or GitHub CLI setup")?;
    let checkout = tmp.path().join("checkout");
    ensure!(
        checkout.join(".git").is_dir()
            && !checkout.join(".git").is_symlink()
            && git(&checkout, &["config", "--get", "remote.origin.url"])? == url,
        "Unexpected clone destination"
    );
    ensure!(
        !stop.load(std::sync::atomic::Ordering::Acquire),
        "Clone cancelled"
    );
    publish(&checkout, &dir).context("Cannot publish clone. Destination must be new")?;
    Repo::open(&dir, home)
}

// A last-moment competing mkdir must win, even for an empty destination.
fn publish(src: &Path, dst: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::{ffi::CString, os::unix::ffi::OsStrExt};
        let a = CString::new(src.as_os_str().as_bytes())?;
        let b = CString::new(dst.as_os_str().as_bytes())?;
        // SAFETY: a and b are valid, nul-terminated filesystem paths.
        #[cfg(target_os = "linux")]
        let code = unsafe {
            libc::renameat2(
                libc::AT_FDCWD,
                a.as_ptr(),
                libc::AT_FDCWD,
                b.as_ptr(),
                libc::RENAME_NOREPLACE,
            )
        };
        #[cfg(target_os = "macos")]
        let code = unsafe { libc::renamex_np(a.as_ptr(), b.as_ptr(), libc::RENAME_EXCL) };
        if code != 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        let a: Vec<_> = src.as_os_str().encode_wide().chain([0]).collect();
        let b: Vec<_> = dst.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: Both paths are NUL-terminated and valid for the duration
        // of the call. MoveFileW never requests replacement of a destination.
        if unsafe { windows_sys::Win32::Storage::FileSystem::MoveFileW(a.as_ptr(), b.as_ptr()) }
            == 0
        {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }
}

const EXCLUDED: &[&str] = &[
    ".env",
    ".env.*",
    "*.pem",
    "*.key",
    "*.p12",
    "*.pfx",
    ".npmrc",
    ".netrc",
    ".ssh/",
    ".aws/",
    ".gnupg/",
    "credentials.json",
    "id_rsa*",
    "id_ed25519*",
    ".git-credentials",
    ".pypirc",
    ".kube/",
    ".docker/",
    ".config/",
    ".codex/",
    ".gemini/",
    "service-account*.json",
    "node_modules/",
    "target/",
    "dist/",
    "build/",
    ".venv/",
    "venv/",
    "__pycache__/",
];
fn excluded(name: &str, dir: bool) -> bool {
    let lower = name.to_lowercase();
    EXCLUDED.iter().any(|rule| {
        if let Some((start, end)) = rule.split_once('*') {
            lower.starts_with(start) && lower.ends_with(end)
        } else if let Some(n) = rule.strip_suffix('/') {
            dir && lower == n
        } else {
            lower == *rule
        }
    })
}

pub fn local_files(root: &Path) -> Result<Vec<String>> {
    let mut dirs = vec![root.to_owned()];
    let mut files = vec![];
    let mut entries = 0;
    while let Some(dir) = dirs.pop() {
        if !dir.starts_with(root) || dir.is_symlink() || dir != root && dir.join(".git").exists() {
            continue;
        }
        for entry in fs::read_dir(&dir)? {
            let f = entry?;
            entries += 1;
            ensure!(
                entries <= 50000,
                "Large project. Browse folders in the editor instead."
            );
            let kind = f.file_type()?;
            let Some(name) = f.file_name().to_str().map(String::from) else {
                continue;
            };
            if name.eq_ignore_ascii_case(".git") || excluded(&name, kind.is_dir()) {
                continue;
            }
            if kind.is_dir() {
                dirs.push(f.path())
            } else if kind.is_file() {
                files.push(f.path().strip_prefix(root)?.to_string_lossy().to_string())
            }
        }
    }
    files.sort();
    Ok(files)
}

impl Repo {
    pub fn initial_files(&self) -> Result<Vec<String>> {
        ensure!(
            self.local && local_only(&self.root)?,
            "Project changed. Reopen the folder."
        );
        if !self.root.join(".git").try_exists()? {
            git(&self.root, &["init", "-b", "main"])?;
            let exclude = self.root.join(".git/info/exclude");
            ensure!(!exclude.is_symlink(), "Invalid Git exclusions");
            let mut rules = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(exclude)?;
            writeln!(
                rules,
                "\n# Local credentials and build output excluded by Zee\n{}",
                EXCLUDED.join("\n")
            )?;
        }
        ensure!(
            git(&self.root, &["ls-files", "--cached", "-z"])?.is_empty(),
            "You already have staged files. Complete the first commit in Git and reopen this project."
        );
        let raw = git(
            &self.root,
            &["ls-files", "--others", "--exclude-standard", "-z"],
        )?;
        let mut files = vec![];
        for n in raw.split_terminator('\0') {
            if n.ends_with('/') || n.split('/').any(|x| excluded(x, true)) {
                continue;
            }
            ensure!(
                !n.chars().any(char::is_control),
                "Rename files with control characters first"
            );
            let path = self.root.join(n);
            if path.is_symlink() || !path.is_file() {
                continue;
            }
            ensure!(
                files.len() < 50000,
                "For a larger folder create your first commit in Git."
            );
            files.push(n.to_owned())
        }
        Ok(files)
    }
    pub fn initialize(&self, files: &[String]) -> Result<()> {
        ensure!(
            self.initial_files()? == files,
            "Files changed. Review your folder again."
        );
        if !files.is_empty() {
            let mut names = files.join("\0").into_bytes();
            names.push(0);
            process::run(
                &self.root,
                "git",
                &[
                    "--literal-pathspecs",
                    "add",
                    "--pathspec-from-file=-",
                    "--pathspec-file-nul",
                ],
                Some(names),
                &Stop::default(),
                180,
                |_| Ok(()),
            )?;
        }
        let staged = git(&self.root, &["ls-files", "--cached", "-z"])?;
        let mut expected = files.to_owned();
        expected.sort();
        if !staged
            .split_terminator('\0')
            .eq(expected.iter().map(String::as_str))
        {
            bail!("The index changed during setup. Review the staged files in Git.");
        }
        let mut args = vec![];
        if git(&self.root, &["var", "GIT_AUTHOR_IDENT"]).is_err() {
            args.extend(["-c", "user.name=Zee", "-c", "user.email=zee@localhost"]);
        }
        args.extend(["commit", "--allow-empty", "-m", "Initial project"]);
        git(&self.root, &args)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::Provider;
    use tempfile::tempdir;

    #[test]
    fn reject_ambiguous_sources_and_unsafe_destinations() -> Result<()> {
        for source in [
            "",
            "--upload-pack=test",
            "a/b/c",
            "git://github.com/x/y",
            "https://github.com.evil/x/y",
            "https://example@github.com/a/b",
            "a/..",
            "a/.git",
            "a/b?token=x",
            "https://github.com/a/%2e%2e",
            "a/b\nother",
            "/tmp/foo",
            "owner/com1",
            "a/x\\b",
            "a/xyz.",
            "a/.git.git",
            "a/-v",
            "-a/b",
        ] {
            assert!(clone_source(source).is_err(), "{source}");
        }
        for name in [
            "..", "", ".", "a/b", r"..\b", ".GIT", "a:b", "-a", "Nul.txt", "COM1", "LPT3.", r"Z:\",
            "a\nb",
        ] {
            assert!(safe_name(name).is_err(), "{name}");
        }
        for source in [
            "team/sample",
            "https://github.com/team/sample.git",
            "https://github.com/team/sample/",
        ] {
            assert_eq!(
                clone_source(source)?,
                ("https://github.com/team/sample.git".into(), "sample".into())
            );
        }
        assert_eq!(
            clone_source("ssh://git@github.com/a/b.git")?.0,
            "git@github.com:a/b.git"
        );
        Ok(())
    }
    #[test]
    fn competing_destination_survives_and_pre_cancel_creates_nothing() -> Result<()> {
        let d = tempdir()?;
        let home = d.path().join("state");
        private(&home)?;
        let path = d.path().join("project");
        let tmp = d.path().join("download");
        fs::create_dir(&tmp)?;
        fs::create_dir(&path)?;
        assert!(publish(&tmp, &path).is_err());
        assert!(tmp.is_dir());
        fs::write(path.join("file"), "preserved")?;
        assert!(new_project(d.path(), "project", &home).is_err());
        assert!(clone_github(d.path(), "org/project", &home, &Stop::default()).is_err());
        let stop = Stop::default();
        stop.store(true, std::sync::atomic::Ordering::Release);
        assert!(clone_github(d.path(), "org/other", &home, &stop).is_err());
        assert!(!d.path().join("other").exists());
        assert_eq!(fs::read_dir(d.path())?.count(), 3);
        assert_eq!(fs::read_to_string(path.join("file"))?, "preserved");
        Ok(())
    }
    #[test]
    fn initialize_empty_and_populated_without_losing_local_files() -> Result<()> {
        let d = tempdir()?;
        let home = d.path().join("state");
        private(&home)?;
        for (name, empty) in [("empty", true), ("project in हिन्दी", false)] {
            let r = new_project(d.path(), name, &home)?;
            assert!(r.local);
            assert!(!r.root.join(".git").exists());
            assert!(r.create("direct root edits", Provider::Codex).is_err());
            if !empty {
                for f in [
                    "hello world.rs",
                    ".env",
                    "server.pem",
                    "id_ed25519",
                    "service-account-x.json",
                    ".npmrc",
                ] {
                    fs::write(r.root.join(f), "local\n")?;
                }
                fs::create_dir(r.root.join("node_modules"))?;
                fs::write(r.root.join("node_modules/ignored"), "test")?;
                fs::write(r.root.join(".gitignore"), "private\n")?;
                fs::write(r.root.join("private"), "test")?;
                assert!(local_files(&r.root)?.contains(&"hello world.rs".into()));
            }
            let files = r.initial_files()?;
            if empty {
                assert!(files.is_empty());
            } else {
                assert_eq!(files, [".gitignore", "hello world.rs"]);
            }
            r.initialize(&files)?;
            let reopened = Repo::open(&r.root, &home)?;
            assert!(!reopened.local);
            let mut chat = reopened.create("first turn", Provider::Antigravity)?;
            let root = reopened.checked(&chat)?;
            assert_ne!(root, r.root);
            if !empty {
                assert!(root.join("hello world.rs").exists());
                assert!(r.root.join(".env").exists());
            }
            assert!(!root.join(".env").exists());
            assert!(git(&r.root, &["status", "--porcelain"])?.is_empty());
            reopened.finish(&mut chat, None)?;
        }
        Ok(())
    }
    #[test]
    fn first_commit_rechecks_review_and_preserves_staging() -> Result<()> {
        let d = tempdir()?;
        let root = d.path().join("plain");
        fs::create_dir(&root)?;
        git(&root, &["init", "-b", "starter"])?;
        fs::write(root.join("a"), "A")?;
        let r = Repo::open(&root, &d.path().join("data"))?;
        let files = r.initial_files()?;
        fs::write(root.join("b"), "B")?;
        assert!(r.initialize(&files).is_err());
        git(&root, &["add", "b"])?;
        assert!(r.initial_files().is_err());
        assert_eq!(git(&root, &["ls-files"])?, "b");
        assert_eq!(git(&root, &["symbolic-ref", "--short", "HEAD"])?, "starter");
        Ok(())
    }
}
