use super::*;
use std::io::Write;

const RECEIPT: &str = ".zee-managed.sha256";
const PENDING: &str = ".zee-managed.pending";

pub(super) fn lock(parent: &Path) -> Result<fs::File> {
    let path = parent.join(".zee-managed");
    let marker = fs::File::open(&path)?;
    marker.try_lock().context("Installation already busy")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let locked = marker.metadata()?;
        let live = path.symlink_metadata()?;
        ensure!(
            live.is_file() && (live.dev(), live.ino()) == (locked.dev(), locked.ino()),
            "Installation marker changed"
        );
    }
    Ok(marker)
}

fn read(path: &Path, size: u64) -> Result<String> {
    let meta = crate::release::unlinked(path)?;
    ensure!(
        meta.is_file() && meta.len() == size,
        "Invalid ownership receipt"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        // SAFETY: geteuid has no preconditions.
        let uid = unsafe { libc::geteuid() };
        ensure!(
            uid != 0 && meta.uid() == uid && meta.mode() & 0o022 == 0,
            "Unsafe ownership receipt"
        );
    }
    Ok(fs::read_to_string(path)?)
}

pub(super) fn verify(parent: &Path, digest: &str) -> Result<()> {
    ensure!(
        read(&parent.join(RECEIPT), 65)? == format!("{digest}\n"),
        "Installed Zee has changed"
    );
    Ok(())
}

// Keep the old receipt until the installed build has passed its second probe.
// The journal also covers a process exit between the two atomic renames.
pub(super) fn begin(parent: &Path, work: &Path, old: &str, new: &str) -> Result<()> {
    verify(parent, old)?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    let name = work
        .file_name()
        .and_then(|s| s.to_str())
        .context("Missing transaction name")?;
    ensure!(valid_name(name), "Invalid transaction directory");
    writeln!(tmp, "{old}\n{new}\n{name}")?;
    tmp.as_file().sync_all()?;
    tmp.persist_noclobber(parent.join(PENDING))?;
    #[cfg(unix)]
    fs::File::open(parent)?.sync_all()?;
    Ok(())
}

fn valid_name(name: &str) -> bool {
    name.strip_prefix(".zee-update-")
        .is_some_and(|id| id.len() == 12 && id.bytes().all(|b| b.is_ascii_alphanumeric()))
}

fn pending(parent: &Path) -> Result<(String, String, PathBuf)> {
    let record = read(&parent.join(PENDING), 155)?;
    let mut lines = record.lines();
    let (Some(old), Some(new), Some(name), None) =
        (lines.next(), lines.next(), lines.next(), lines.next())
    else {
        anyhow::bail!("Invalid transaction");
    };
    ensure!(valid_name(name), "Invalid transaction directory");
    ensure!(
        [old, new].iter().all(|s| s.len() == 64
            && s.bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))),
        "Invalid transaction digest"
    );
    Ok((old.to_owned(), new.to_owned(), parent.join(name)))
}

pub(super) fn finish(parent: &Path, live: &str) -> Result<()> {
    let (old, new, _) = pending(parent)?;
    let path = parent.join(PENDING);
    let (old, new) = (old.as_str(), new.as_str());
    ensure!(
        live == old || live == new,
        "Installation changed during update"
    );
    if live == new && verify(parent, new).is_err() {
        verify(parent, old)?;
        let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
        writeln!(tmp, "{new}")?;
        tmp.as_file().sync_all()?;
        tmp.persist(parent.join(RECEIPT))?;
    } else {
        verify(parent, live)?;
    }
    // Once the receipt is committed an unlink failure must not trigger rollback.
    let _ = fs::remove_file(path);
    Ok(())
}

pub(super) fn recover_after_startup() {
    let Some(target) = Target::current() else {
        return;
    };
    let Ok(exe) = target.managed_exe() else {
        return;
    };
    let Ok(live) = installation(&exe) else { return };
    let Some(parent) = live.parent() else { return };
    if !parent.join(PENDING).exists() {
        return;
    }
    let _ = std::thread::Builder::new().spawn(move || -> Result<()> {
        let live = installation(&exe)?;
        let parent = live.parent().context("Missing install directory")?;
        ensure!(target.managed_exe()? == exe);
        let _marker = lock(parent)?;
        reconcile(live, false)
    });
}

pub(super) fn reconcile(live: &Path, restore: bool) -> Result<()> {
    let parent = live.parent().context("Missing install directory")?;
    let (old, new, work) = pending(parent)?;
    ensure!(
        crate::release::unlinked(&work)?.is_dir(),
        "Invalid transaction directory"
    );
    #[cfg(target_os = "macos")]
    let backup = {
        ensure!(crate::release::unlinked(&work.join("extracted"))?.is_dir());
        work.join("extracted/Zee.app")
    };
    #[cfg(not(target_os = "macos"))]
    let backup = work.join("previous");
    let current = fingerprint(live)?;
    if current == old {
        // Interrupted before replacement or after restoring the previous file.
        if backup.try_exists()? {
            let saved = fingerprint(&backup)?;
            ensure!(saved == old || saved == new, "Backup changed");
        }
        return finish(parent, &old);
    }
    ensure!(
        current == new && fingerprint(&backup)? == old,
        "Update or backup changed"
    );
    if restore {
        verify(parent, &old)?;
        #[cfg(target_os = "macos")]
        mac::swap(live, &backup)?;
        #[cfg(not(target_os = "macos"))]
        {
            let mut tmp = tempfile::NamedTempFile::new_in(&work)?;
            io::copy(&mut fs::File::open(&backup)?, tmp.as_file_mut())?;
            tmp.as_file()
                .set_permissions(fs::metadata(&backup)?.permissions())?;
            tmp.as_file().sync_all()?;
            ensure!(fingerprint(tmp.path())? == old && fingerprint(live)? == new);
            tmp.persist(live)?;
        }
        return finish(parent, &old);
    }
    finish(parent, &new)
}

pub(super) fn restore_previous() -> Result<()> {
    let target = Target::current().context("Unsupported update platform")?;
    let exe = target.installed_exe().context("Missing installation")?;
    target.check_install(&exe, &exe)?;
    let live = installation(&exe)?;
    let _marker = lock(live.parent().context("Missing installation directory")?)?;
    reconcile(live, true)
}

#[cfg(any(all(test, unix), target_os = "macos"))]
pub(super) fn bundle_digest(root: &Path) -> Result<String> {
    let mut stack = vec![root.to_owned()];
    let mut records = std::collections::BTreeMap::new();
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            let name = path
                .strip_prefix(root)?
                .to_str()
                .context("Non-UTF8 bundle path")?
                .to_owned();
            let kind = entry.file_type()?;
            ensure!(
                kind.is_dir() || kind.is_file(),
                "Linked or special bundle entry"
            );
            if kind.is_dir() {
                stack.push(path);
            }
            records.insert(name, kind.is_dir());
        }
    }
    let mut hash = Sha256::new();
    for (path, directory) in records {
        hash.update(if directory { b"D" } else { b"F" });
        hash.update(path.as_bytes());
        hash.update([0]);
        if !directory {
            let mut file = Sha256::new();
            io::copy(&mut fs::File::open(root.join(path))?, &mut file)?;
            hash.update(file.finalize());
        }
    }
    Ok(format!("{:x}", hash.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn receipt_survives_interruption_and_rejects_foreign_files() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let parent = tmp.path();
        let work = parent.join(".zee-update-0123456789ab");
        let old = "ab".repeat(32);
        let new = "cd".repeat(32);
        fs::write(parent.join(RECEIPT), format!("{old}\n"))?;
        assert!(begin(parent, &work, &new, &old).is_err());
        begin(parent, &work, &old, &new)?;
        assert!(finish(parent, &"00".repeat(32)).is_err());
        finish(parent, &old)?;
        verify(parent, &old)?;
        begin(parent, &work, &old, &new)?;
        finish(parent, &new)?;
        verify(parent, &new)?;
        assert!(!parent.join(PENDING).exists());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn bundle_uses_sorted_raw_relative_paths_and_file_hashes() -> Result<()> {
        let root = tempfile::tempdir()?;
        fs::create_dir(root.path().join("A"))?;
        fs::write(root.path().join("A/a"), "two")?;
        fs::write(root.path().join("A-"), "one")?;
        let expected = "28a6168fcd8cd2ff7fb3a2ffd3b74bf49d8cefef347faf7751606c9aa1692cfe";
        #[cfg(unix)]
        {
            assert_eq!(bundle_digest(root.path())?, expected);
            std::os::unix::fs::symlink("A", root.path().join("link"))?;
            assert!(bundle_digest(root.path()).is_err());
        }

        Ok(())
    }
}
