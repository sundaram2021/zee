//! Blocking update worker. Only the signed manifest selects a version and digest.
#![forbid(unsafe_code)]

use crate::release::{
    CHECK_INTERVAL, MANIFEST_NAME, MAX_MANIFEST_BYTES, Manifest, RELEASES, Target,
};
use anyhow::{Context, Result, ensure};
use ring::signature::{ED25519, UnparsedPublicKey};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};

const SIGNATURE: &str = "zee-update.json.sig";
const CURRENT: &str = env!("CARGO_PKG_VERSION");

const PREFIX: &[u8] = b"ZEE_UPDATE_PIN_V1:";
const PIN_LEN: usize = PREFIX.len() + 64 + 1;

const fn pin_marker(pin: Option<&str>) -> Option<[u8; PIN_LEN]> {
    let Some(hex) = pin else { return None };
    if hex.len() != 64 {
        return None;
    }
    let mut marker = [b':'; PIN_LEN];
    let mut i = 0;
    while i < PREFIX.len() {
        marker[i] = PREFIX[i];
        i += 1;
    }
    let mut nonzero = false;
    let mut j = 0;
    while j < 64 {
        let digit = hex.as_bytes()[j];
        if !digit.is_ascii_hexdigit() {
            return None;
        }
        nonzero |= digit != b'0';
        marker[PREFIX.len() + j] = digit.to_ascii_lowercase();
        j += 1;
    }
    if nonzero { Some(marker) } else { None }
}

// Packaging checks this exact marker. Read the key from it even under fat LTO.
#[used]
static UPDATE_PIN: Option<[u8; PIN_LEN]> = pin_marker(option_env!("ZEE_UPDATE_PUBLIC_KEY"));

fn pinned_key() -> Result<[u8; 32]> {
    let marker = std::hint::black_box(&UPDATE_PIN)
        .as_ref()
        .context("No valid update key in this build")?;
    let hex = std::str::from_utf8(&marker[PREFIX.len()..PIN_LEN - 1])?;
    let mut key = [0; 32];
    for (i, byte) in key.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16)?;
    }
    ensure!(key != [0; 32], "Empty update key");
    Ok(key)
}

fn authenticate(
    bytes: &[u8],
    signature: &[u8],
    key: &[u8; 32],
    target: Target,
    current: &str,
) -> Result<Option<Manifest>> {
    UnparsedPublicKey::new(&ED25519, key)
        .verify(bytes, signature)
        .map_err(|_| anyhow::anyhow!("Invalid update signature"))?;
    Manifest::parse_verified(bytes, current, target)
}

fn metadata(path: &Path) -> Result<fs::Metadata> {
    let meta = path.symlink_metadata()?;
    ensure!(!meta.is_symlink(), "Linked update path");
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        ensure!(
            meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0,
            "Redirected update path"
        );
    }
    Ok(meta)
}

fn private_dir(path: &Path) -> Result<()> {
    let meta = metadata(path)?;
    ensure!(meta.is_dir(), "Expected update directory");
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        ensure!(meta.mode() & 0o077 == 0, "Insecure update directory");
    }
    Ok(())
}

fn bounded(mut input: impl Read, limit: usize) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    input
        .by_ref()
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= limit, "Oversized update metadata");
    Ok(bytes)
}

fn open(path: &Path) -> Result<File> {
    ensure!(metadata(path)?.is_file(), "Expected regular update file");
    Ok(File::open(path)?)
}

pub fn verify_staged(dir: &Path) -> Result<Manifest> {
    verify(
        dir,
        &pinned_key()?,
        Target::current().context("Unsupported platform")?,
    )
}

fn verify(dir: &Path, key: &[u8; 32], target: Target) -> Result<Manifest> {
    verify_after(dir, key, target, CURRENT)
}

fn verify_after(dir: &Path, key: &[u8; 32], target: Target, current: &str) -> Result<Manifest> {
    private_dir(dir)?;
    let bytes = bounded(open(&dir.join(MANIFEST_NAME))?, MAX_MANIFEST_BYTES)?;
    let signature = bounded(open(&dir.join(SIGNATURE))?, 64)?;
    let manifest =
        authenticate(&bytes, &signature, key, target, current)?.context("Not an upgrade")?;
    let artifact = manifest.artifact();
    let mut input = open(&dir.join(target.asset()))?.take(artifact.size + 1);
    let mut digest = Sha256::new();
    ensure!(
        io::copy(&mut input, &mut digest)? == artifact.size,
        "Wrong update size"
    );
    ensure!(
        format!("{:x}", digest.finalize()) == artifact.sha256,
        "Wrong update digest"
    );
    Ok(manifest)
}

pub fn check_and_stage() -> Result<Option<PathBuf>> {
    let Some(target) = Target::current() else {
        return Ok(None);
    };
    if target.managed_exe().is_err() || UPDATE_PIN.is_none() {
        return Ok(None);
    }
    let key = pinned_key()?;
    let root = dirs::cache_dir()
        .filter(|p| p.is_absolute())
        .context("No user cache")?
        .join(format!("zee-updates-{}", target.id()));
    #[expect(
        deprecated,
        reason = "ring is the single TLS and Ed25519 backend for Zee"
    )]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(5)
        .timeout_global(Some(Duration::from_secs(180)))
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_per_read(Some(Duration::from_secs(20)))
        .build()
        .into();
    check(&root, &key, target, |url| {
        let response = agent.get(url).call()?;
        ensure!(response.status() == 200, "Unexpected update response");
        Ok(response.into_body().into_reader())
    })
}

fn check<R: Read>(
    root: &Path,
    key: &[u8; 32],
    target: Target,
    fetch: impl FnMut(&str) -> Result<R>,
) -> Result<Option<PathBuf>> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.recursive(true).create(root)?;
    private_dir(root)?;
    let lock_path = root.join("lock");
    let lock = match File::create_new(&lock_path) {
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => open(&lock_path)?,
        result => result?,
    };
    match lock.try_lock() {
        Ok(()) => (),
        Err(fs::TryLockError::WouldBlock) => return Ok(None),
        Err(fs::TryLockError::Error(err)) => return Err(err.into()),
    }

    let result = check_locked(root, key, target, fetch);
    // A concurrently spawned child can still hold a copy of the descriptor.
    lock.unlock()?;
    result
}

fn check_locked<R: Read>(
    root: &Path,
    key: &[u8; 32],
    target: Target,
    mut fetch: impl FnMut(&str) -> Result<R>,
) -> Result<Option<PathBuf>> {
    let stamp = root.join("last-check");
    let retry = root.join("last-attempt");
    let previous = staged_path(root, &stamp);
    if recent(&stamp) {
        return Ok(previous.filter(|dir| verify(dir, key, target).is_ok()));
    }
    // An attempt throttles failures, but only a successful refresh can renew
    // the staged pointer. Never return an expired stage while offline.
    if recent(&retry) {
        return Ok(None);
    }
    tempfile::NamedTempFile::new_in(root)?.persist(&retry)?;
    let next = refresh(root, key, target, previous.as_deref(), &mut fetch)?;
    let _ = fs::remove_file(retry);
    if let Some(old) = previous
        && next.as_ref() != Some(&old)
    {
        let _ = prune(&old, key, target);
    }
    Ok(next)
}

fn recent(path: &Path) -> bool {
    open(path)
        .and_then(|file| Ok(file.metadata()?.modified()?.elapsed()?))
        .is_ok_and(|age| age < CHECK_INTERVAL)
}

fn staged_path(root: &Path, stamp: &Path) -> Option<PathBuf> {
    let name = String::from_utf8(bounded(open(stamp).ok()?, 128).ok()?).ok()?;
    let (version, suffix) = name.strip_prefix('v')?.split_once('-')?;
    if version.split('.').count() != 3
        || !version
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
        || suffix.len() != 6
        || !suffix.bytes().all(|b| b.is_ascii_alphanumeric())
    {
        return None;
    }
    Some(root.join(name))
}

// Only the prior pointer is eligible. Never recursively remove cache contents.
fn prune(dir: &Path, key: &[u8; 32], target: Target) -> Result<()> {
    private_dir(dir)?;
    let files = [
        dir.join(MANIFEST_NAME),
        dir.join(SIGNATURE),
        dir.join(target.asset()),
    ];
    for path in &files {
        ensure!(metadata(path)?.is_file(), "Unexpected stage entry");
    }
    ensure!(
        fs::read_dir(dir)?
            .take(4)
            .collect::<io::Result<Vec<_>>>()?
            .len()
            == files.len(),
        "Unexpected stage contents"
    );
    // A successfully installed stage is no longer an upgrade. Only cleanup
    // may use this floor; it must still verify the actual payload.
    let manifest = verify_after(dir, key, target, "0.0.0")?;
    ensure!(
        dir.file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with(&format!("v{}-", manifest.version))),
        "Unexpected stage version"
    );
    for path in files {
        fs::remove_file(path)?;
    }
    fs::remove_dir(dir)?;
    Ok(())
}

fn refresh<R: Read>(
    root: &Path,
    key: &[u8; 32],
    target: Target,
    cached: Option<&Path>,
    mut fetch: impl FnMut(&str) -> Result<R>,
) -> Result<Option<PathBuf>> {
    let stamp = root.join("last-check");
    let latest = format!("{RELEASES}/latest/download");
    let bytes = bounded(
        fetch(&format!("{latest}/{MANIFEST_NAME}"))?,
        MAX_MANIFEST_BYTES,
    )?;
    let signature = bounded(fetch(&format!("{latest}/{SIGNATURE}"))?, 64)?;

    let Some(manifest) = authenticate(&bytes, &signature, key, target, CURRENT)? else {
        tempfile::NamedTempFile::new_in(root)?.persist(stamp)?;
        return Ok(None);
    };
    if let Some(dir) = cached
        && let Ok(previous) = verify(dir, key, target)
        && previous.version == manifest.version
        && previous.artifact().sha256 == manifest.artifact().sha256
        && previous.artifact().size == manifest.artifact().size
    {
        record_stage(root, &stamp, dir)?;
        return Ok(Some(dir.to_owned()));
    }
    let mut staging = tempfile::Builder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        staging.permissions(fs::Permissions::from_mode(0o700));
    }
    let dir = staging
        .prefix(&format!("v{}-", manifest.version))
        .tempdir_in(root)?;
    File::create_new(dir.path().join(MANIFEST_NAME))?.write_all(&bytes)?;
    File::create_new(dir.path().join(SIGNATURE))?.write_all(&signature)?;
    let asset = target.asset();
    let url = format!("{RELEASES}/download/v{}/{asset}", manifest.version);
    let size = manifest.artifact().size;
    let mut file = File::create_new(dir.path().join(asset))?;
    ensure!(
        io::copy(&mut fetch(&url)?.take(size + 1), &mut file)? == size,
        "Wrong download size"
    );
    file.sync_all()?;
    drop(file);
    verify(dir.path(), key, target)?;
    record_stage(root, &stamp, dir.path())?;
    Ok(Some(dir.keep()))
}

fn record_stage(root: &Path, stamp: &Path, dir: &Path) -> Result<()> {
    let mut record = tempfile::NamedTempFile::new_in(root)?;
    let name = dir.file_name().context("Invalid stage")?;
    record.write_all(name.as_encoded_bytes())?;
    record.persist(stamp)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::{
        rand::SystemRandom,
        signature::{Ed25519KeyPair, KeyPair},
    };

    const TARGET: Target = Target::LinuxX64;
    const DATA: &[u8] = b"test update";

    #[test]
    fn packaging_marker_matches_the_runtime_key() {
        let key = "Ab".repeat(32);
        let expected = format!("ZEE_UPDATE_PIN_V1:{}:", key.to_ascii_lowercase());
        assert_eq!(
            pin_marker(Some(&key)).unwrap().as_slice(),
            expected.as_bytes()
        );
        for invalid in [
            None,
            Some(""),
            Some("ab"),
            Some(&"0".repeat(64)),
            Some(&"x".repeat(64)),
        ] {
            assert!(pin_marker(invalid).is_none());
        }
        match UPDATE_PIN {
            Some(marker) => {
                let hex = pinned_key()
                    .unwrap()
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>();
                assert_eq!(
                    marker.as_slice(),
                    format!("ZEE_UPDATE_PIN_V1:{hex}:").as_bytes()
                );
                assert_eq!(
                    Some(hex),
                    option_env!("ZEE_UPDATE_PUBLIC_KEY").map(str::to_ascii_lowercase)
                );
            }
            None => assert!(pinned_key().is_err()),
        }
    }

    fn signer() -> Ed25519KeyPair {
        let pair = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
        Ed25519KeyPair::from_pkcs8(pair.as_ref()).unwrap()
    }

    fn fixture(version: &str) -> ([u8; 32], Vec<u8>, Vec<u8>) {
        signed(&signer(), version)
    }

    fn signed(signer: &Ed25519KeyPair, version: &str) -> ([u8; 32], Vec<u8>, Vec<u8>) {
        let bytes = serde_json::to_vec(&serde_json::json!({
            "schema": 1, "channel": "stable", "version": version,
            "artifacts": [{"target": TARGET.id(), "size": DATA.len(),
                "sha256": format!("{:x}", Sha256::digest(DATA))}]
        }))
        .unwrap();
        let sig = signer.sign(&bytes);
        (
            signer.public_key().as_ref().try_into().unwrap(),
            bytes,
            sig.as_ref().to_vec(),
        )
    }

    fn offline(_: &str) -> Result<io::Empty> {
        panic!("unexpected request")
    }

    #[test]
    fn signed_update_survives_restart_but_not_tampering() -> Result<()> {
        let cache = tempfile::tempdir()?;
        let root = cache.path().join("updates");
        let (key, bytes, signature) = fixture("999.0.0");
        let dir = check(&root, &key, TARGET, |url| {
            match url.strip_prefix(RELEASES).unwrap() {
                "/latest/download/zee-update.json" => Ok(bytes.as_slice()),
                "/latest/download/zee-update.json.sig" => Ok(signature.as_slice()),
                "/download/v999.0.0/zee-linux-x86_64-update" => Ok(DATA),
                _ => panic!("unexpected path"),
            }
        })?
        .unwrap();
        assert_eq!(verify(&dir, &key, TARGET)?.version, "999.0.0");
        assert_eq!(check(&root, &key, TARGET, offline)?.as_ref(), Some(&dir));
        assert!(verify(&dir, &fixture("999.0.0").0, TARGET).is_err());
        assert!(verify(&dir, &key, Target::WindowsX64).is_err());
        let asset = dir.join(TARGET.asset());
        fs::write(&asset, b"fake update")?;
        assert!(verify(&dir, &key, TARGET).is_err());
        assert!(check(&root, &key, TARGET, offline)?.is_none());
        fs::write(&asset, DATA)?;
        fs::write(dir.join(MANIFEST_NAME), [bytes.as_slice(), b" "].concat())?;
        assert!(verify(&dir, &key, TARGET).is_err());
        #[cfg(unix)]
        {
            fs::write(dir.join(MANIFEST_NAME), bytes)?;
            let linked = root.join("linked");
            fs::rename(&asset, &linked)?;
            std::os::unix::fs::symlink(linked, asset)?;
            assert!(verify(&dir, &key, TARGET).is_err());
        }
        Ok(())
    }

    fn expire(path: &Path) -> Result<()> {
        File::options()
            .write(true)
            .open(path)?
            .set_modified(std::time::SystemTime::now() - CHECK_INTERVAL)?;
        Ok(())
    }

    #[test]
    fn failed_refresh_preserves_but_never_renews_expired_stage() -> Result<()> {
        let cache = tempfile::tempdir()?;
        let root = cache.path().join("updates");
        let (key, bytes, signature) = fixture("999.0.0");
        let mut responses = [bytes.as_slice(), signature.as_slice(), DATA].into_iter();
        let dir = check(&root, &key, TARGET, |_| Ok(responses.next().unwrap()))?.unwrap();
        let stamp = root.join("last-check");
        expire(&stamp)?;
        let modified = stamp.metadata()?.modified()?;
        let pointer = fs::read(&stamp)?;
        assert!(
            check(&root, &key, TARGET, |_| -> Result<io::Empty> {
                anyhow::bail!("offline")
            })
            .is_err()
        );
        assert!(check(&root, &key, TARGET, offline)?.is_none());
        assert_eq!(fs::read(&stamp)?, pointer);
        assert_eq!(stamp.metadata()?.modified()?, modified);
        verify(&dir, &key, TARGET)?;

        expire(&root.join("last-attempt"))?;
        let mut refresh = [bytes.as_slice(), signature.as_slice()].into_iter();
        assert_eq!(
            check(&root, &key, TARGET, |_| Ok(refresh.next().unwrap()))?,
            Some(dir.clone())
        );
        assert!(refresh.next().is_none());
        assert_eq!(check(&root, &key, TARGET, offline)?, Some(dir));
        Ok(())
    }

    #[test]
    fn only_superseded_stage_is_removed_after_success() -> Result<()> {
        let cache = tempfile::tempdir()?;
        let root = cache.path().join("updates");
        let signer = signer();
        let mut old: Option<PathBuf> = None;
        for version in ["999.0.0", "999.0.1", CURRENT] {
            let (key, bytes, signature) = signed(&signer, version);
            let mut responses = [bytes.as_slice(), signature.as_slice(), DATA].into_iter();
            let next = check(&root, &key, TARGET, |_| Ok(responses.next().unwrap()))?;
            if let Some(dir) = old {
                assert!(!dir.exists());
            }
            assert_eq!(next.is_some(), version != CURRENT);
            old = next;
            expire(&root.join("last-check"))?;
        }
        Ok(())
    }

    #[test]
    fn refresh_preserves_replaced_payload_and_its_metadata() -> Result<()> {
        let signer = signer();
        for replacement in [b"fake update".as_slice(), b"short"] {
            let cache = tempfile::tempdir()?;
            let root = cache.path().join("updates");
            let (key, bytes, signature) = signed(&signer, "999.0.0");
            let mut responses = [bytes.as_slice(), signature.as_slice(), DATA].into_iter();
            let dir = check(&root, &key, TARGET, |_| Ok(responses.next().unwrap()))?.unwrap();
            let asset = dir.join(TARGET.asset());
            fs::write(&asset, replacement)?;
            expire(&root.join("last-check"))?;
            let (_, current, sig) = signed(&signer, CURRENT);
            let mut refresh = [current.as_slice(), sig.as_slice()].into_iter();
            assert!(check(&root, &key, TARGET, |_| Ok(refresh.next().unwrap()))?.is_none());
            assert_eq!(fs::read(&asset)?, replacement);
            assert_eq!(fs::read(dir.join(MANIFEST_NAME))?, bytes);
            assert_eq!(fs::read(dir.join(SIGNATURE))?, signature);
        }
        Ok(())
    }

    #[test]
    fn old_stage_requires_intact_payload_for_cleanup_but_cannot_install() -> Result<()> {
        let cache = tempfile::tempdir()?;
        let dir = cache.path().join("v0.0.1-abcdef");
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            fs::DirBuilder::new().mode(0o700).create(&dir)?;
        }
        #[cfg(not(unix))]
        fs::create_dir(&dir)?;
        let (key, bytes, signature) = fixture("0.0.1");
        fs::write(dir.join(MANIFEST_NAME), bytes)?;
        fs::write(dir.join(SIGNATURE), signature)?;
        let asset = dir.join(TARGET.asset());
        fs::write(&asset, b"fake update")?;
        assert!(prune(&dir, &key, TARGET).is_err());
        assert_eq!(fs::read(&asset)?, b"fake update");
        fs::write(asset, DATA)?;
        assert!(verify(&dir, &key, TARGET).is_err());
        prune(&dir, &key, TARGET)?;
        assert!(!dir.exists());
        Ok(())
    }

    #[test]
    fn cleanup_rejects_foreign_entries_and_redirected_paths() -> Result<()> {
        let cache = tempfile::tempdir()?;
        let root = cache.path().join("updates");
        let (key, bytes, signature) = fixture("999.0.0");
        let mut responses = [bytes.as_slice(), signature.as_slice(), DATA].into_iter();
        let dir = check(&root, &key, TARGET, |_| Ok(responses.next().unwrap()))?.unwrap();
        let stamp = root.join("last-check");
        for name in ["../v1.0.0-abcdef", "v1.0.0-abcdef/other", "valuable"] {
            fs::write(&stamp, name)?;
            assert!(staged_path(&root, &stamp).is_none());
        }
        let extra = dir.join("foreign");
        fs::write(&extra, DATA)?;
        assert!(prune(&dir, &key, TARGET).is_err());
        assert_eq!(fs::read(&extra)?, DATA);
        fs::remove_file(extra)?;
        assert!(prune(&dir, &fixture("999.0.0").0, TARGET).is_err());
        verify(&dir, &key, TARGET)?;
        #[cfg(unix)]
        {
            let link = root.join("v1.0.0-abcdef");
            std::os::unix::fs::symlink(&dir, &link)?;
            assert!(prune(&link, &key, TARGET).is_err());
            verify(&dir, &key, TARGET)?;
        }
        Ok(())
    }

    #[test]
    fn invalid_metadata_never_requests_an_asset() -> Result<()> {
        let (key, bytes, sig) = fixture("999.0.0");
        for (body, signature) in [
            (bytes.clone(), vec![]),
            (bytes.clone(), vec![0; 64]),
            (bytes, vec![0; 65]),
            (vec![0; MAX_MANIFEST_BYTES + 1], sig),
        ] {
            let cache = tempfile::tempdir()?;
            let root = cache.path().join("updates");
            let mut responses = [body, signature].into_iter();
            assert!(
                check(&root, &key, TARGET, |_| Ok(io::Cursor::new(
                    responses.next().unwrap()
                )))
                .is_err()
            );
            assert!(check(&root, &key, TARGET, offline)?.is_none());
        }
        Ok(())
    }

    #[test]
    fn bad_downloads_leave_no_staged_directory() -> Result<()> {
        let (key, bytes, signature) = fixture("999.0.0");
        for asset in [&DATA[1..], b"fake update", b"test update!"] {
            let cache = tempfile::tempdir()?;
            let root = cache.path().join("updates");
            let mut responses = [bytes.as_slice(), signature.as_slice(), asset].into_iter();
            assert!(check(&root, &key, TARGET, |_| Ok(responses.next().unwrap())).is_err());
            for entry in fs::read_dir(root)? {
                assert!(!entry?.file_type()?.is_dir());
            }
        }
        Ok(())
    }

    #[test]
    fn no_upgrade_rechecks_only_after_interval() -> Result<()> {
        let cache = tempfile::tempdir()?;
        let root = cache.path().join("updates");
        let (key, bytes, signature) = fixture(CURRENT);
        for _ in 0..2 {
            let mut responses = [bytes.as_slice(), signature.as_slice()].into_iter();
            assert!(check(&root, &key, TARGET, |_| Ok(responses.next().unwrap()))?.is_none());
            assert!(responses.next().is_none());
            assert!(check(&root, &key, TARGET, offline)?.is_none());
            expire(&root.join("last-check"))?;
        }
        Ok(())
    }
}
