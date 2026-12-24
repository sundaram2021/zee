//! A read-only CODEX_HOME can report a valid login but cannot start a turn.
//! Use a separate private CLI profile in this case. Never copy credential
//! files, change permissions on the original profile, or replay a prompt.
use crate::workspace::private;
use anyhow::{Context, Result, ensure};
use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
};

pub fn data_home() -> Result<PathBuf> {
    if let Some(path) = std::env::var_os("ZEE_DATA") {
        let home = PathBuf::from(path);
        ensure!(!home.as_os_str().is_empty(), "Set ZEE_DATA to a directory");
        return Ok(std::path::absolute(home)?);
    }
    Ok(dirs::data_local_dir()
        .context("Local data folder unavailable")?
        .join("zee-native"))
}

fn choose(source: &Path, app: &Path) -> Result<Option<PathBuf>> {
    if !source.try_exists()? {
        match private(source) {
            Ok(()) => return Ok(None),
            Err(e) if !e.downcast_ref::<std::io::Error>().is_some_and(read_only) => return Err(e),
            Err(_) => {}
        }
    } else {
        ensure!(source.is_dir(), "CODEX_HOME must be a directory");
        match tempfile::Builder::new()
            .prefix(".zee-write-")
            .tempfile_in(source)
        {
            Ok(_) => return Ok(None),
            Err(e) if read_only(&e) => {}
            Err(e) => return Err(e.into()),
        }
    }
    fallback(source, app)
}
fn fallback(source: &Path, app: &Path) -> Result<Option<PathBuf>> {
    // Distinct source profiles never inherit each other's fallback login.
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut key = DefaultHasher::new();
    source.hash(&mut key);
    let home = app.join(format!("codex-{:016x}", key.finish()));
    private(app)?;
    private(&home).context("Choose a writable ZEE_DATA folder for Codex")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        ensure!(
            std::fs::metadata(&home)?.permissions().mode() & 0o077 == 0,
            "The Zee Codex profile must be private to your user"
        );
    }
    tempfile::tempfile_in(&home).context("Zee's Codex profile is not writable")?;
    Ok(Some(home))
}

fn read_only(e: &std::io::Error) -> bool {
    matches!(
        e.kind(),
        std::io::ErrorKind::ReadOnlyFilesystem | std::io::ErrorKind::PermissionDenied
    )
}

fn codex_source() -> Result<PathBuf> {
    let source = std::env::var_os("CODEX_HOME")
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .or_else(|| dirs::home_dir().map(|p| p.join(".codex")))
        .context("Missing Codex home")?;
    Ok(std::path::absolute(source)?)
}

pub fn codex_home() -> Result<PathBuf> {
    codex()?.map_or_else(codex_source, |dir| Ok(dir.to_owned()))
}

pub fn codex() -> Result<Option<&'static Path>> {
    #[cfg(test)]
    if crate::process::TEST_BIN.with(|p| p.borrow().is_some()) {
        return Ok(None);
    }
    static PROFILE: OnceLock<Result<Option<PathBuf>, String>> = OnceLock::new();
    let result = PROFILE.get_or_init(|| {
        let resolve = || -> Result<_> { choose(&codex_source()?, &data_home()?) };
        resolve().map_err(|err| format!("{err:#}"))
    });
    result
        .as_ref()
        .map(|home| home.as_deref())
        .map_err(|e| anyhow::anyhow!("{e}"))
}

pub fn configure(cmd: &mut Command, home: &Path) {
    cmd.env("CODEX_HOME", home)
        .env("CODEX_SQLITE_HOME", home)
        .env("CODEX_LOG_DIR", home);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    #[test]
    fn preserves_writable_profiles() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let source = tmp.path().join("developer");
        let app = tmp.path().join("state");
        assert!(choose(&source, &app)?.is_none());
        fs::write(source.join("config.toml"), "model = 'test'")?;
        assert!(choose(&source, &app)?.is_none());
        assert_eq!(fs::read_dir(source)?.count(), 1);
        assert!(!app.exists());
        Ok(())
    }
    #[cfg(unix)]
    #[test]
    fn read_only_mount_uses_one_private_home_for_login_and_turns() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let app = tmp.path().join("app data");
        let source = tmp.path().join("source");
        private(&source)?;
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&source, fs::Permissions::from_mode(0o500))?;
        let home = fallback(&source, &app)?.unwrap();
        if tempfile::tempfile_in(&source).is_err() {
            assert_eq!(choose(&source, &app)?, Some(home.clone()));
        }
        fs::set_permissions(&source, fs::Permissions::from_mode(0o700))?;
        assert_eq!(Some(home.clone()), fallback(&source, &app)?);
        assert_ne!(
            Some(home.clone()),
            fallback(&source.join("different"), &app)?
        );
        assert_eq!(fs::read_dir(&home)?.count(), 0);
        for mode in ["login", "exec"] {
            let mut cmd = Command::new("sh");
            configure(&mut cmd, &home);
            let check=cmd.args(["-c",r#"test "$CODEX_HOME" = "$CODEX_SQLITE_HOME" && echo "$0" >> "$CODEX_HOME/check""#,mode]).status()?;
            assert!(check.success());
        }
        assert_eq!(fs::read_to_string(home.join("check"))?, "login\nexec\n");
        Ok(())
    }
}
