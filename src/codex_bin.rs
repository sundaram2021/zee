//! The official npm distribution ships a native executable. For recognized
//! packages, launch it directly so a JS runtime isn't needed on every turn.
//! Keep custom wrappers, package managers with different layouts, and native
//! installs on their normal PATH entry.
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

fn target() -> Option<(&'static str, &'static str)> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => Some(("linux-x64", "x86_64-unknown-linux-musl")),
        ("linux", "aarch64") => Some(("linux-arm64", "aarch64-unknown-linux-musl")),
        ("macos", "x86_64") => Some(("darwin-x64", "x86_64-apple-darwin")),
        ("macos", "aarch64") => Some(("darwin-arm64", "aarch64-apple-darwin")),
        ("windows", "x86_64") => Some(("win32-x64", "x86_64-pc-windows-msvc")),
        ("windows", "aarch64") => Some(("win32-arm64", "aarch64-pc-windows-msvc")),
        _ => None,
    }
}
fn small(path: &Path) -> Option<String> {
    let m = fs::symlink_metadata(path).ok()?;
    if !m.is_file() || m.len() > 32 * 1024 {
        return None;
    }
    fs::read_to_string(path).ok()
}
fn manifest(package: &Path) -> Option<serde_json::Value> {
    let json: serde_json::Value =
        serde_json::from_str(&small(&package.join("package.json"))?).ok()?;
    (json["name"] == "@openai/codex").then_some(json)
}
fn native(launcher: &Path) -> Option<(PathBuf, PathBuf)> {
    let entry = fs::canonicalize(launcher).ok()?;
    #[cfg(windows)]
    let entry = if entry
        .file_name()?
        .to_str()?
        .eq_ignore_ascii_case("codex.cmd")
    {
        let cmd = small(&entry)?;
        if !cmd.contains(r"\node_modules\@openai\codex\bin\codex.js") || !cmd.contains("%*") {
            return None;
        }
        entry
            .parent()?
            .join("node_modules/@openai/codex/bin/codex.js")
    } else {
        entry
    };
    if !entry.ends_with("node_modules/@openai/codex/bin/codex.js") {
        return None;
    }
    let script = small(&entry)?;
    if !script.starts_with("#!/usr/bin/env node")
        || !script.contains("CODEX_MANAGED_PACKAGE_ROOT")
        || !script.contains("findCodexExecutable()")
    {
        return None;
    }
    let root = entry.parent()?.parent()?;
    let pkg = manifest(root)?;
    if pkg["bin"]["codex"] != "bin/codex.js" {
        return None;
    }
    let (platform, triple) = target()?;
    let name = format!("codex-{platform}");
    let expected = format!("{}-{platform}", pkg["version"].as_str()?);
    if pkg["optionalDependencies"][format!("@openai/{name}")]
        != format!("npm:@openai/codex@{expected}")
    {
        return None;
    }
    let nested = root.join("node_modules/@openai").join(&name);
    let dist = if nested.exists() {
        nested
    } else {
        root.parent()?.join(name)
    };
    if dist.is_symlink() || manifest(&dist)?["version"] != expected {
        return None;
    }
    let bin = dist
        .join("vendor")
        .join(triple)
        .join("bin")
        .join(if cfg!(windows) { "codex.exe" } else { "codex" });
    if !bin.is_file() || fs::canonicalize(&bin).ok()? != bin {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if fs::metadata(&bin).ok()?.permissions().mode() & 0o111 == 0 {
            return None;
        }
    }
    Some((bin, root.to_owned()))
}
pub fn command(path: &Path) -> Command {
    let Some((bin, root)) = native(path) else {
        return Command::new(path);
    };
    let mut cmd = Command::new(bin);
    cmd.env("CODEX_MANAGED_PACKAGE_ROOT", root)
        .env("CODEX_MANAGED_BY_NPM", "1");
    for key in [
        "CODEX_MANAGED_BY_BUN",
        "CODEX_MANAGED_BY_VITE_PLUS",
        "CODEX_MANAGED_BY_PNPM",
        "OSC7577_TOKEN",
        "PROGRAM_RESUME_TOKEN",
    ] {
        cmd.env_remove(key);
    }
    cmd
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn uses_only_matching_npm_binary() -> std::io::Result<()> {
        let Some((platform, triple)) = target() else {
            return Ok(());
        };
        let tmp = tempfile::tempdir()?;
        let scope = tmp.path().join("node_modules/@openai");
        let root = scope.join("codex");
        let entry = root.join("bin/codex.js");
        let pkg = scope.join(format!("codex-{platform}"));
        let bin = pkg
            .join("vendor")
            .join(triple)
            .join("bin")
            .join(if cfg!(windows) { "codex.exe" } else { "codex" });
        fs::create_dir_all(bin.parent().unwrap())?;
        fs::create_dir_all(entry.parent().unwrap())?;
        fs::write(
            &entry,
            "#!/usr/bin/env node\n// CODEX_MANAGED_PACKAGE_ROOT findCodexExecutable()",
        )?;
        fs::write(root.join("package.json"),json!({"name":"@openai/codex","version":"1","bin":{"codex":"bin/codex.js"},"optionalDependencies":{format!("@openai/codex-{platform}"):format!("npm:@openai/codex@1-{platform}")}}).to_string())?;
        fs::write(
            pkg.join("package.json"),
            json!({"name":"@openai/codex","version":format!("1-{platform}")}).to_string(),
        )?;
        assert!(native(&entry).is_none());
        fs::write(&bin, "test")?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&bin, fs::Permissions::from_mode(0o755))?;
        }
        assert_eq!(
            native(&entry),
            Some((fs::canonicalize(&bin)?, fs::canonicalize(&root)?))
        );
        fs::write(
            pkg.join("package.json"),
            r#"{"name":"@openai/codex","version":"2"}"#,
        )?;
        assert!(native(&entry).is_none());
        assert_eq!(command(&entry).get_program(), entry.as_os_str());
        Ok(())
    }
}
