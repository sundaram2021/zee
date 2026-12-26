//! Install only a private, rehashed copy. Exercise startup before replacing
//! anything and again at the final path while the old build is recoverable.
use crate::release::{Artifact, Target};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{self, Read},
    path::{Path, PathBuf},
    process::{self, Command, Stdio},
    time::{Duration, Instant},
};

mod receipt;

const PROBE: &str = "ZEE_UPDATE_PROBE";
const HEALTHY: i32 = 73;

pub fn is_probe() -> bool {
    env::var_os(PROBE).as_deref() == Some(std::ffi::OsStr::new("1"))
}

pub fn early_startup() -> bool {
    if is_probe() {
        // No error dialog or normal shutdown tasks in a hidden startup check.
        let _ = crate::ui::run();
        process::exit(1);
    }
    if env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--zee-recover-update")) {
        if let Err(error) = receipt::restore_previous() {
            eprintln!("Update recovery failed: {error:#}");
            process::exit(1);
        }
        return true;
    }
    #[cfg(windows)]
    if env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new(windows::APPLY)) {
        if let Err(error) = windows::run() {
            eprintln!("Update failed: {error:#}");
        }
        return true;
    }
    false
}

pub fn healthy_startup() {
    if is_probe() {
        process::exit(HEALTHY);
    }
    receipt::recover_after_startup();
    #[cfg(windows)]
    windows::cleanup_after_startup();
}

pub fn apply_on_exit(staged: &Path) -> Result<()> {
    // The window is closed. Keep the instance lock until the worker finishes.
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .spawn_scoped(scope, || apply(staged))?
            .join()
            .map_err(|_| anyhow::anyhow!("Update worker failed"))?
    })
}

fn apply(staged: &Path) -> Result<()> {
    let target = Target::current().context("Unsupported update platform")?;
    let live = target.managed_exe()?;
    #[cfg(windows)]
    return windows::dispatch(&live, staged);
    #[cfg(not(windows))]
    install(target, &live, staged)
}

fn digest(path: &Path) -> Result<String> {
    let mut hash = Sha256::new();
    io::copy(&mut fs::File::open(path)?, &mut hash)?;
    Ok(format!("{:x}", hash.finalize()))
}

fn copy_verified(source: &Path, dest: &Path, artifact: &Artifact) -> Result<()> {
    ensure!(source.symlink_metadata()?.is_file(), "Invalid staged file");
    let mut input = fs::File::open(source)?.take(artifact.size + 1);
    let mut output = fs::File::create_new(dest)?;
    ensure!(
        io::copy(&mut input, &mut output)? == artifact.size,
        "Update size changed"
    );
    output.sync_all()?;
    drop(output);
    ensure!(digest(dest)? == artifact.sha256, "Update digest changed");
    Ok(())
}

fn probe(exe: &Path, root: &Path) -> Result<()> {
    let profile = tempfile::tempdir_in(root)?;
    let mut child = Command::new(exe)
        .current_dir(profile.path())
        .env("ZEE_DATA", profile.path())
        .env(PROBE, "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            ensure!(
                status.code() == Some(HEALTHY),
                "Update failed startup: {status}"
            );
            return Ok(());
        }
        if start.elapsed() >= Duration::from_secs(30) {
            let _ = child.kill();
            child.wait()?;
            anyhow::bail!("Update startup timed out");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn prepare(root: &Path, staged: &Path, target: Target) -> Result<(PathBuf, String)> {
    let manifest = crate::updater::verify_staged(staged)?;
    let payload = root.join(if cfg!(target_os = "macos") {
        "Zee.zip"
    } else {
        "Zee.exe"
    });
    copy_verified(&staged.join(target.asset()), &payload, manifest.artifact())?;
    #[cfg(target_os = "macos")]
    {
        let exe = mac::extract(root, &payload)?;
        let verified = fingerprint(installation(&exe)?)?;
        Ok((exe, verified))
    }
    #[cfg(not(target_os = "macos"))]
    {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&payload, fs::Permissions::from_mode(0o755))?;
        }
        Ok((payload, manifest.artifact().sha256.clone()))
    }
}

fn installation(exe: &Path) -> Result<&Path> {
    #[cfg(target_os = "macos")]
    return mac::bundle(exe);
    #[cfg(not(target_os = "macos"))]
    Ok(exe)
}

fn fingerprint(path: &Path) -> Result<String> {
    #[cfg(target_os = "macos")]
    {
        ensure!(path.symlink_metadata()?.is_dir(), "Invalid Zee bundle");
        let value = receipt::bundle_digest(path)?;
        ensure!(
            Command::new("/usr/bin/codesign")
                .args(["--verify", "--deep", "--strict"])
                .arg(path)
                .status()?
                .success(),
            "Invalid Zee.app signature"
        );
        Ok(value)
    }
    #[cfg(not(target_os = "macos"))]
    {
        ensure!(
            crate::release::unlinked(path)?.is_file(),
            "Not an executable file"
        );
        digest(path)
    }
}

fn install(target: Target, exe: &Path, staged: &Path) -> Result<()> {
    let live = installation(exe)?;
    let parent = live.parent().context("Missing install directory")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        // SAFETY: geteuid has no arguments or preconditions.
        let owner = unsafe { libc::geteuid() };
        ensure!(
            owner != 0 && fs::metadata(exe)?.uid() == owner,
            "Not a user-owned installation"
        );
        for path in parent
            .ancestors()
            .take(if cfg!(target_os = "macos") { 2 } else { 3 })
        {
            let meta = path.symlink_metadata()?;
            ensure!(
                meta.is_dir() && meta.uid() == owner && meta.mode() & 0o022 == 0,
                "Insecure installation directory"
            );
        }
    }
    let original = fingerprint(live)?;
    receipt::verify(parent, &original)?;
    let mut builder = tempfile::Builder::new();
    builder.prefix(".zee-update-").rand_bytes(12);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(fs::Permissions::from_mode(0o700));
    }
    let work = builder.tempdir_in(parent)?;
    let (candidate, verified) = prepare(work.path(), staged, target)?;
    probe(&candidate, work.path())?;

    #[cfg(not(windows))]
    ensure!(target.managed_exe()? == exe);
    #[cfg(windows)]
    ensure!(windows::destination(target)? == exe);
    let _marker = receipt::lock(parent)?;
    ensure!(
        crate::ui::automatic_updates_enabled()?,
        "Automatic updates disabled"
    );
    let candidate = installation(&candidate)?;
    ensure!(
        fingerprint(candidate)? == verified,
        "Candidate changed during startup"
    );
    ensure!(
        fingerprint(live)? == original,
        "Installation changed during update"
    );
    replace(
        work,
        live,
        candidate,
        &original,
        &verified,
        fingerprint,
        |root| {
            ensure!(fingerprint(live)? == verified, "Installed update changed");
            probe(exe, root)
        },
    )
}

fn replace(
    work: tempfile::TempDir,
    live: &Path,
    candidate: &Path,
    old: &str,
    new: &str,
    identify: fn(&Path) -> Result<String>,
    check: impl FnOnce(&Path) -> Result<()>,
) -> Result<()> {
    let parent = live.parent().context("Missing install directory")?;
    receipt::begin(parent, work.path(), old, new)?;
    #[cfg(target_os = "macos")]
    let backup = {
        if let Err(error) = mac::swap(live, candidate) {
            receipt::finish(parent, old)?;
            return Err(error.into());
        }
        candidate.to_owned()
    };
    #[cfg(not(target_os = "macos"))]
    let backup = {
        let saved = work.path().join("previous");
        if let Err(error) = fs::hard_link(live, &saved).and_then(|()| fs::rename(candidate, live)) {
            receipt::finish(parent, old)?;
            return Err(error.into());
        }
        saved
    };
    let health = check(work.path());
    if !identify(&backup).is_ok_and(|hash| hash == old)
        || !identify(live).is_ok_and(|hash| hash == new)
    {
        let _ = work.keep();
        anyhow::bail!("Installation or backup changed; preserved both files");
    }
    if let Err(error) = health.and_then(|()| receipt::finish(parent, new)) {
        #[cfg(target_os = "macos")]
        let restored = mac::swap(live, &backup);
        #[cfg(not(target_os = "macos"))]
        let restored = fs::rename(&backup, live);
        if let Err(failure) = restored {
            let _ = work.keep();
            return Err(error.context(format!(
                "Rollback failed: {failure}; previous installation: {}",
                backup.display()
            )));
        }
        receipt::finish(parent, old)?;
        return Err(error.context("Previous installation restored"));
    }
    Ok(())
}

#[cfg(target_os = "macos")]
mod mac {
    use super::*;
    use std::{ffi::CString, os::unix::ffi::OsStrExt};

    pub(super) fn bundle(exe: &Path) -> Result<&Path> {
        exe.ancestors().nth(3).context("Missing Zee.app")
    }

    pub(super) fn extract(root: &Path, zip: &Path) -> Result<PathBuf> {
        let out = root.join("extracted");
        fs::create_dir(&out)?;
        ensure!(
            Command::new("/usr/bin/ditto")
                .args(["-x", "-k"])
                .arg(zip)
                .arg(&out)
                .status()?
                .success(),
            "Cannot unpack Zee.app"
        );
        let app = out.join("Zee.app");
        let exe = app.join("Contents/MacOS/Zee");
        for path in exe.ancestors().take(4) {
            let meta = path.symlink_metadata()?;
            ensure!(
                if path == exe {
                    meta.is_file()
                } else {
                    meta.is_dir()
                },
                "Invalid Zee.app"
            );
        }
        ensure!(
            Command::new("/usr/bin/codesign")
                .args(["--verify", "--deep", "--strict"])
                .arg(app)
                .status()?
                .success(),
            "Invalid Zee.app signature"
        );
        Ok(exe)
    }

    pub(super) fn swap(left: &Path, right: &Path) -> io::Result<()> {
        let left = CString::new(left.as_os_str().as_bytes())?;
        let right = CString::new(right.as_os_str().as_bytes())?;
        // SAFETY: both NUL-terminated paths live through the call. RENAME_SWAP
        // atomically exchanges two non-empty bundles on the same volume.
        if unsafe { libc::renamex_np(left.as_ptr(), right.as_ptr(), libc::RENAME_SWAP) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

#[cfg(windows)]
mod windows {
    use super::*;
    use std::io::Write;

    pub(super) const APPLY: &str = "--zee-apply-update";
    fn cache() -> Result<PathBuf> {
        let dir = dirs::cache_dir()
            .filter(|p| p.is_absolute())
            .context("No user cache")?
            .join("zee-update-helper");
        if dir.try_exists()? {
            ensure!(
                crate::release::unlinked(&dir)?.is_dir(),
                "Invalid helper cache"
            );
        }
        Ok(dir)
    }

    fn recorded(root: &Path) -> Result<(PathBuf, String)> {
        let record = root.join("helper");
        let meta = crate::release::unlinked(&record)?;
        ensure!(meta.is_file() && meta.len() < 150);
        let bytes = fs::read_to_string(record)?;
        let (id, hash) = bytes.split_once('\n').context("Invalid helper record")?;
        ensure!(id.len() == 12 && id.bytes().all(|b| b.is_ascii_alphanumeric()));
        let helper = root.join(id).join("Zee.exe");
        ensure!(crate::release::unlinked(&root.join(id))?.is_dir());
        ensure!(fingerprint(&helper)? == hash, "Changed update helper");
        Ok((helper, hash.to_owned()))
    }

    pub(super) fn cleanup_after_startup() {
        let Ok(root) = cache() else { return };
        if !root.join("helper").exists() || Target::WindowsX64.managed_exe().is_err() {
            return;
        }
        let _ = std::thread::Builder::new().spawn(move || -> Result<()> {
            let (helper, _) = recorded(&root)?;
            fs::remove_file(&helper)?;
            fs::remove_file(root.join("helper"))?;
            let _ = fs::remove_dir(helper.parent().context("Missing helper directory")?);
            Ok(())
        });
    }

    pub(super) fn dispatch(live: &Path, staged: &Path) -> Result<()> {
        let parent = live.parent().context("Missing installation directory")?;
        let hash = fingerprint(live)?;
        receipt::verify(parent, &hash)?;
        let root = cache()?;
        fs::create_dir_all(&root)?;
        ensure!(crate::release::unlinked(&root)?.is_dir());
        let dir = tempfile::Builder::new()
            .prefix("")
            .rand_bytes(12)
            .tempdir_in(&root)?;
        let helper = dir.path().join("Zee.exe");
        let mut tmp = fs::File::create_new(&helper)?;
        io::copy(&mut fs::File::open(live)?, &mut tmp)?;
        tmp.sync_all()?;
        drop(tmp);
        ensure!(hash == fingerprint(&helper)?, "Invalid update helper");
        let mut record = tempfile::NamedTempFile::new_in(&root)?;
        let id = dir
            .path()
            .file_name()
            .and_then(|s| s.to_str())
            .context("Missing helper id")?;
        write!(record, "{id}\n{hash}")?;
        record.persist_noclobber(root.join("helper"))?;
        let child = Command::new(helper)
            .current_dir(parent)
            .arg(APPLY)
            .arg(std::path::absolute(staged)?)
            .stdin(Stdio::piped())
            .spawn();
        if child.is_err() {
            fs::remove_file(root.join("helper"))?;
        }
        let mut child = child?;
        let _ = dir.keep();
        let mut pipe = child.stdin.take().context("Missing update pipe")?;
        pipe.write_all(b"apply")?;
        // Keep the write end open until Windows closes our process handles.
        // Dropping Child or returning from this function must not trigger a swap.
        std::mem::forget(pipe);
        Ok(())
    }

    pub(super) fn destination(target: Target) -> Result<PathBuf> {
        let live = target.managed_destination()?;
        let (helper, hash) = recorded(&cache()?)?;
        ensure!(
            env::current_exe()? == helper && hash == fingerprint(&live)?,
            "Not the current installation's update helper"
        );
        Ok(live)
    }

    pub(super) fn run() -> Result<()> {
        let target = Target::current().context("Unsupported platform")?;
        let live = destination(target)?;
        let staged = env::args_os().nth(2).context("Missing staged update")?;
        let mut request = Vec::new();
        io::stdin().take(6).read_to_end(&mut request)?;
        ensure!(request == b"apply", "Invalid update request");
        install(target, &live, Path::new(&staged))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_changed_or_linked_payload() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let source = tmp.path().join("staged");
        let dest = tmp.path().join("candidate");
        fs::write(&source, b"good")?;
        let artifact = Artifact {
            target: "test".into(),
            size: 4,
            sha256: digest(&source)?,
        };
        copy_verified(&source, &dest, &artifact)?;
        assert!(copy_verified(&source, &dest, &artifact).is_err());
        for (i, bytes) in ["bad", "evil", "extra"].iter().enumerate() {
            fs::write(&source, bytes)?;
            assert!(copy_verified(&source, &tmp.path().join(i.to_string()), &artifact).is_err());
        }
        #[cfg(unix)]
        {
            let link = tmp.path().join("link");
            std::os::unix::fs::symlink(dest, &link)?;
            assert!(copy_verified(&link, &tmp.path().join("other"), &artifact).is_err());
        }
        Ok(())
    }

    #[test]
    fn swap_commits_only_after_healthy_startup() -> Result<()> {
        for healthy in [false, true] {
            let tmp = tempfile::tempdir()?;
            let live = tmp.path().join("installed");
            let work = tempfile::Builder::new()
                .prefix(".zee-update-")
                .rand_bytes(12)
                .tempdir_in(tmp.path())?;
            let new = work.path().join("candidate");
            fs::write(&live, "old")?;
            fs::write(&new, "new")?;
            let original = digest(&live)?;
            let next = digest(&new)?;
            fs::write(
                tmp.path().join(".zee-managed.sha256"),
                format!("{original}\n"),
            )?;
            let result = replace(work, &live, &new, &original, &next, digest, |_| {
                assert_eq!(fs::read_to_string(&live)?, "new");
                ensure!(healthy, "Failed startup");
                Ok(())
            });
            assert_eq!(result.is_ok(), healthy);
            assert_eq!(
                fs::read_to_string(live)?,
                if healthy { "new" } else { "old" }
            );
        }
        Ok(())
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn foreign_live_or_backup_survives_failed_probe_and_recovery() -> Result<()> {
        for change_live in [false, true] {
            let tmp = tempfile::tempdir()?;
            let live = tmp.path().join("zee");
            let work = tempfile::Builder::new()
                .prefix(".zee-update-")
                .rand_bytes(12)
                .tempdir_in(tmp.path())?;
            let saved = work.path().join("previous");
            let candidate = work.path().join("candidate");
            fs::write(&candidate, b"new")?;
            fs::write(&live, b"old")?;
            let old = digest(&live)?;
            let new = digest(&candidate)?;
            fs::write(tmp.path().join(".zee-managed.sha256"), format!("{old}\n"))?;
            let foreign = if change_live { &live } else { &saved };
            assert!(
                replace(work, &live, &candidate, &old, &new, fingerprint, |_| {
                    fs::write(foreign, b"foreign")?;
                    anyhow::bail!("Failed probe")
                })
                .is_err()
            );
            assert!(receipt::reconcile(&live, true).is_err());
            assert!(receipt::reconcile(&live, false).is_err());
            assert_eq!(fs::read(foreign)?, b"foreign");
            assert!(saved.exists() && live.exists());
            receipt::verify(tmp.path(), &old)?;
        }
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn probe_requires_explicit_health_and_uses_isolated_home() -> Result<()> {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir()?;
        let exe = tmp.path().join("Zee");
        for code in [0, 1, HEALTHY] {
            fs::write(
                &exe,
                format!(
                    "#!/bin/sh\n[ \"$ZEE_UPDATE_PROBE\" = 1 ] && [ -d \"$ZEE_DATA\" ] && [ $# = 0 ] || exit 1\nexit {code}\n"
                ),
            )?;
            fs::set_permissions(&exe, fs::Permissions::from_mode(0o700))?;
            assert_eq!(probe(&exe, tmp.path()).is_ok(), code == HEALTHY);
        }
        assert_eq!(tmp.path().read_dir()?.count(), 1);
        Ok(())
    }
}
