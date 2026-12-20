//! Google's ACP registry distribution. Fetch only on explicit Google sign-in.
//! https://github.com/agentclientprotocol/registry/blob/main/antigravity-acp/agent.json
use super::*;
use crate::{process::rpc::Peer, workspace};
use sha2::{Digest, Sha256};
use std::{fs, path::PathBuf};

const VERSION: &str = "1.5.32";
fn distribution() -> Result<(&'static str, &'static str)> {
    Ok(match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => (
            "https://storage.googleapis.com/antigravity-public/antigravity-cli/1.5.32-6473668667244544/darwin-arm/cli_mac_arm64.tar.gz",
            "635d63a0ef40890a9f5ed2079278925e3de568ae543e777309ead23b33699c82",
        ),
        ("macos", "x86_64") => (
            "https://storage.googleapis.com/antigravity-public/antigravity-cli/1.5.32-6473668667244544/darwin-x64/cli_mac_x64.tar.gz",
            "788ffe1d0044d2b927a3764d51abbc60d2a03cb45882489d4f149dfd473db992",
        ),
        ("linux", "x86_64") => (
            "https://storage.googleapis.com/antigravity-public/antigravity-cli/1.5.32-6473668667244544/linux-x64/cli_linux_x64.tar.gz",
            "e27ebe5049e0dd31d5d7340ac02375e15cacc892e879050343ad2446ffb35a5b",
        ),
        ("linux", "aarch64") => (
            "https://storage.googleapis.com/antigravity-public/antigravity-cli/1.5.32-6473668667244544/linux-arm/cli_linux_arm64.tar.gz",
            "81645d3773b58e47a172b714110cc86ac98ff3533d60bd6169b736234817fa32",
        ),
        ("windows", "x86_64") => (
            "https://storage.googleapis.com/antigravity-public/antigravity-cli/1.5.32-6473668667244544/windows-x64/cli_windows_x64.exe",
            "bf14c83056131bbb96e0c33ce2596483664cfe94cd3702744f1644f41280902a",
        ),
        ("windows", "aarch64") => (
            "https://storage.googleapis.com/antigravity-public/antigravity-cli/1.5.32-6473668667244544/windows-arm/cli_windows_arm64.exe",
            "04dcd41f2356e2ce9f63b1735ea1f2c325dace717b5c1bbaa5666030db88baa0",
        ),
        _ => bail!("Google does not offer an Antigravity runtime for this platform"),
    })
}
fn folder() -> Result<PathBuf> {
    Ok(crate::profile::data_home()?
        .join(format!("antigravity-{VERSION}-{}", std::env::consts::ARCH)))
}
fn name() -> &'static str {
    if cfg!(windows) {
        "antigravity.exe"
    } else {
        "antigravity"
    }
}
pub(crate) fn installed() -> Option<PathBuf> {
    let dir = folder().ok()?;
    let path = dir.join(name());
    (!dir.is_symlink() && path.is_file() && !path.is_symlink()).then_some(path)
}
fn verify(path: &Path, expected: &str) -> Result<()> {
    let mut hash = Sha256::new();
    std::io::copy(&mut BufReader::new(File::open(path)?), &mut hash)?;
    ensure!(
        format!("{:x}", hash.finalize()) == expected,
        "Google runtime checksum mismatch. Download discarded."
    );
    Ok(())
}
fn install(stop: &Stop) -> Result<PathBuf> {
    if let Some(bin) = installed() {
        return Ok(bin);
    }
    let (url, expected) = distribution()?;
    let dir = folder()?;
    workspace::private(&dir)?;
    let tmp = tempfile::tempdir_in(&dir)?;
    let path = tmp.path();
    let archive = "package";
    process::run(
        path,
        "curl",
        &[
            "--disable",
            "--fail",
            "--silent",
            "--show-error",
            "--proto",
            "=https",
            "--connect-timeout",
            "15",
            "--max-filesize",
            "536870912",
            "--output",
            archive,
            url,
        ],
        None,
        stop,
        240,
        |_| Ok(()),
    )
    .context("Antigravity download failed. Check your connection and curl installation.")?;
    verify(&path.join(archive), expected)?;
    ensure!(
        !stop.load(std::sync::atomic::Ordering::Acquire),
        "Cancelled"
    );
    if !cfg!(windows) {
        process::run(
            path,
            "tar",
            &["-xzf", archive, "antigravity"],
            None,
            stop,
            60,
            |_| Ok(()),
        )?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(path.join(name()), fs::Permissions::from_mode(0o700))?;
        }
    }
    let src = path.join(if cfg!(windows) { archive } else { name() });
    ensure!(
        fs::symlink_metadata(&src)?.is_file(),
        "Invalid Google runtime"
    );
    fs::rename(src, dir.join(name()))?;
    installed().context("Unable to install the Google runtime")
}
fn response(peer: &Peer, id: u64) -> Result<Value> {
    loop {
        let msg = peer.next()?;
        if msg.get("method").is_some() {
            continue;
        }
        if msg["id"] == id {
            ensure!(
                msg.get("error").is_none() && msg.get("result").is_some(),
                "Google sign-in was cancelled or unavailable. Try again."
            );
            return Ok(msg["result"].clone());
        }
    }
}
fn authenticate(path: &Path, dir: &Path, stop: &Stop) -> Result<()> {
    let mut cmd = Command::new(path);
    cmd.args(["acp", "--process-per-session"]);
    let peer = Peer::open(cmd, dir, "agy", stop, 300)?;
    peer.send(json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
        "protocolVersion":1,"clientCapabilities":{},"clientInfo":{"name":"zee","version":env!("CARGO_PKG_VERSION")}}}))?;
    let init = response(&peer, 1)?;
    ensure!(
        init["authMethods"]
            .as_array()
            .is_some_and(|methods| methods.iter().any(|m| m["id"] == "oauth-personal")),
        "Google sign-in is unavailable in this runtime."
    );
    peer.send(json!({"jsonrpc":"2.0","method":"authenticate","id":2,"params":{"methodId":"oauth-personal"}}))?;
    response(&peer, 2)?;
    Ok(())
}
pub fn connect(stop: &Stop, ready: impl FnOnce()) -> Result<()> {
    let bin = install(stop)?;
    ready();
    authenticate(
        &bin,
        &dirs::home_dir().context("Home folder unavailable")?,
        stop,
    )?;
    ensure!(
        check(Some(Provider::Antigravity)) == Account::Connected,
        "Google sign-in could not be verified. Select Check to retry."
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_bad_downloads() -> Result<()> {
        let f = tempfile::NamedTempFile::new()?;
        let (url, hash) = distribution()?;
        assert!(url.starts_with("https://storage.googleapis.com/antigravity-public/"));
        assert!(url.contains(VERSION));
        assert!(verify(f.path(), hash).is_err());
        Ok(())
    }
    #[cfg(unix)]
    #[test]
    fn acp_requests_only_google_sign_in() -> Result<()> {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir()?;
        let path = d.path().join("runtime");
        fs::write(
            &path,
            r#"#!/bin/sh
set -eu
test "$*" = "acp --process-per-session"
read -r init
echo "$init" | grep -q initialize
echo '{"id":1,"result":{"authMethods":[{"id":"oauth-personal"}]}}'
read -r auth
echo "$auth" | grep -q '"methodId":"oauth-personal"'
echo '{"id":2,"result":{}}'
"#,
        )?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700))?;
        authenticate(&path, d.path(), &Stop::default())
    }
}
