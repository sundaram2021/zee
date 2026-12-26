//! Stable desktop release contract. The transport must authenticate the exact
//! manifest bytes before parsing and verify the staged file before swapping.
#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

pub const DEFAULT_AUTO_UPDATE: bool = true;
pub const CHECK_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
pub const MAX_MANIFEST_BYTES: usize = 64 * 1024;
pub const MAX_ASSET_BYTES: u64 = 128 * 1024 * 1024;
pub const RELEASES: &str = "https://github.com/sundaram2021/zee/releases";
pub const MANIFEST_NAME: &str = "zee-update.json";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    LinuxX64,
    LinuxArm64,
    WindowsX64,
    DarwinX64,
    DarwinArm64,
}

impl Target {
    pub const ALL: [Self; 5] = [
        Self::LinuxX64,
        Self::LinuxArm64,
        Self::WindowsX64,
        Self::DarwinX64,
        Self::DarwinArm64,
    ];

    pub fn current() -> Option<Self> {
        match (std::env::consts::OS, std::env::consts::ARCH) {
            ("linux", "x86_64") => Some(Self::LinuxX64),
            ("linux", "aarch64") => Some(Self::LinuxArm64),
            ("windows", "x86_64") => Some(Self::WindowsX64),
            ("macos", "x86_64") => Some(Self::DarwinX64),
            ("macos", "aarch64") => Some(Self::DarwinArm64),
            _ => None,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::LinuxX64 => "linux-x86_64",
            Self::LinuxArm64 => "linux-aarch64",
            Self::WindowsX64 => "windows-x86_64",
            Self::DarwinX64 => "darwin-x86_64",
            Self::DarwinArm64 => "darwin-aarch64",
        }
    }

    /// Raw executable except on macOS, where the entire app bundle is zipped.
    pub fn asset(self) -> String {
        format!("zee-{}-update", self.id())
    }

    /// Expected location, not proof of ownership. Never follow a redirected
    /// install path or use the profile (including ZEE_DATA) as an install root.
    pub fn installed_exe(self) -> Option<PathBuf> {
        let path = match self {
            Self::LinuxX64 | Self::LinuxArm64 => dirs::home_dir()?.join(".local/bin/zee"),
            Self::WindowsX64 => dirs::data_local_dir()?.join("Programs/Zee/Zee.exe"),
            Self::DarwinX64 | Self::DarwinArm64 => {
                dirs::home_dir()?.join("Applications/Zee.app/Contents/MacOS/Zee")
            }
        };
        path.is_absolute().then_some(path)
    }

    pub fn managed_exe(self) -> Result<PathBuf> {
        self.destination(Some(&std::env::current_exe()?))
    }

    /// The Windows replacement helper runs from a temporary copy.
    #[cfg(windows)]
    pub(crate) fn managed_destination(self) -> Result<PathBuf> {
        self.destination(None)
    }

    fn destination(self, running: Option<&Path>) -> Result<PathBuf> {
        ensure!(Some(self) == Self::current(), "Wrong update platform");
        let expected = self.installed_exe().context("Missing user install root")?;
        self.check_install(&expected, running.unwrap_or(&expected))?;
        Ok(expected)
    }

    pub(crate) fn check_install(self, expected: &Path, running: &Path) -> Result<()> {
        ensure!(expected == running, "Not running the user installation");
        let (depth, marker_depth) = match self {
            Self::DarwinX64 | Self::DarwinArm64 => (5, 4),
            _ => (3, 1),
        };
        for path in expected.ancestors().take(depth + 1) {
            let meta = unlinked(path)?;
            ensure!(
                if path == expected {
                    meta.is_file()
                } else {
                    meta.is_dir()
                },
                "Invalid install path"
            );
        }
        let marker = expected
            .ancestors()
            .nth(marker_depth)
            .context("Missing install directory")?
            .join(".zee-managed");
        let meta = unlinked(&marker)?;
        const MARK: &[u8] = b"zee-v1\n";
        ensure!(
            meta.is_file() && meta.len() == MARK.len() as u64 && fs::read(marker)? == MARK,
            "Not a managed Zee installation"
        );
        Ok(())
    }
}

pub(crate) fn unlinked(path: &Path) -> Result<fs::Metadata> {
    let meta = path.symlink_metadata()?;
    ensure!(!meta.is_symlink(), "Linked installation");
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        ensure!(
            meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0,
            "Redirected installation"
        );
    }
    Ok(meta)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Artifact {
    pub target: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Feed {
    schema: u32,
    channel: String,
    version: String,
    artifacts: Vec<Artifact>,
}

#[derive(Debug)]
pub struct Manifest {
    pub version: String,
    artifact: Artifact,
}

impl Manifest {
    /// Only for data already authenticated with the pinned release key.
    /// A valid but stale release or a missing platform is not an upgrade.
    pub fn parse_verified(bytes: &[u8], current: &str, target: Target) -> Result<Option<Self>> {
        ensure!(
            bytes.len() <= MAX_MANIFEST_BYTES,
            "Oversized release manifest"
        );
        let feed: Feed = serde_json::from_slice(bytes)?;
        ensure!(
            feed.schema == 1 && feed.channel == "stable",
            "Unsupported update feed"
        );
        ensure!(
            !feed.artifacts.is_empty() && feed.artifacts.len() <= Target::ALL.len(),
            "Invalid artifact count"
        );
        let mut seen = std::collections::HashSet::new();
        for file in &feed.artifacts {
            ensure!(
                Target::ALL.iter().any(|t| t.id() == file.target),
                "Unsupported artifact"
            );
            ensure!(seen.insert(&file.target), "Duplicate artifact");
            ensure!(
                (1..=MAX_ASSET_BYTES).contains(&file.size),
                "Invalid artifact size"
            );
            ensure!(
                file.sha256.len() == 64
                    && file
                        .sha256
                        .bytes()
                        .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f')),
                "Invalid artifact digest"
            );
        }
        if stable_version(&feed.version)? <= stable_version(current)? {
            return Ok(None);
        }
        Ok(feed
            .artifacts
            .into_iter()
            .find(|file| file.target == target.id())
            .map(|artifact| Self {
                version: feed.version,
                artifact,
            }))
    }

    pub fn artifact(&self) -> &Artifact {
        &self.artifact
    }
}

fn stable_version(version: &str) -> Result<[u64; 3]> {
    let mut parts = version.split('.');
    let mut numbers = [0; 3];
    for number in &mut numbers {
        let part = parts.next().context("Incomplete release version")?;
        ensure!(
            part == "0" || !part.starts_with('0') && part.bytes().all(|b| b.is_ascii_digit()),
            "Invalid release version"
        );
        *number = part.parse()?;
    }
    ensure!(parts.next().is_none(), "Invalid release version");
    Ok(numbers)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn feed() -> Value {
        json!({
            "schema": 1, "channel": "stable", "version": "0.10.0",
            "artifacts": [{
                "target": "linux-x86_64", "size": 20, "sha256": "ab".repeat(32)
            }]
        })
    }

    #[test]
    fn user_install_requires_exact_marker_and_executable() -> Result<()> {
        for (target, parent, relative) in [
            (Target::LinuxX64, ".local/bin", "zee"),
            (Target::WindowsX64, "Programs/Zee", "Zee.exe"),
            (
                Target::DarwinArm64,
                "Applications",
                "Zee.app/Contents/MacOS/Zee",
            ),
        ] {
            let home = tempfile::tempdir()?;
            let root = home.path().join(parent);
            let exe = root.join(relative);
            let marker = root.join(".zee-managed");
            fs::create_dir_all(exe.parent().unwrap())?;
            fs::write(&exe, b"fixture")?;
            assert!(target.check_install(&exe, &exe).is_err());
            fs::write(&marker, b"zee-v1\r\n")?;
            assert!(target.check_install(&exe, &exe).is_err());
            fs::write(&marker, b"zee-v1\n")?;
            target.check_install(&exe, &exe)?;
            assert!(
                target
                    .check_install(&exe, &home.path().join("portable"))
                    .is_err()
            );
            #[cfg(unix)]
            {
                fs::rename(&marker, root.join("other"))?;
                std::os::unix::fs::symlink("other", &marker)?;
                assert!(target.check_install(&exe, &exe).is_err());
            }
        }
        Ok(())
    }

    fn parse(value: Value) -> Result<Option<Manifest>> {
        Manifest::parse_verified(&serde_json::to_vec(&value)?, "0.9.9", Target::LinuxX64)
    }

    #[test]
    fn native_release_matrix() -> Result<()> {
        let mut value = feed();
        let files = value["artifacts"].as_array_mut().unwrap();
        files.clear();
        for (n, target) in Target::ALL.iter().enumerate() {
            files.push(json!({"target":target.id(), "size":n+1, "sha256":"fd".repeat(32)}));
        }
        let bytes = serde_json::to_vec(&value)?;
        for (n, target) in Target::ALL.into_iter().enumerate() {
            let release = Manifest::parse_verified(&bytes, "0.9.9", target)?.unwrap();
            assert_eq!(release.version, "0.10.0");
            assert_eq!(release.artifact().size, n as u64 + 1);
            assert_eq!(
                target.asset(),
                format!("zee-{}-update", release.artifact().target)
            );
        }
        Ok(())
    }

    #[test]
    fn no_downgrades_reinstalls_or_platform_fallback() -> Result<()> {
        let bytes = serde_json::to_vec(&feed())?;
        for current in ["0.10.0", "0.10.1", "1.0.0"] {
            assert!(Manifest::parse_verified(&bytes, current, Target::LinuxX64)?.is_none());
        }
        assert!(Manifest::parse_verified(&bytes, "0.9.9", Target::LinuxArm64)?.is_none());
        assert!(Manifest::parse_verified(&bytes, "dev", Target::LinuxX64).is_err());
        Ok(())
    }

    #[test]
    fn reject_ambiguous_or_unbounded_metadata() {
        for version in [
            "1.0",
            "1.0.0.0",
            "1.0.0-beta",
            "01.0.0",
            "+1.0.0",
            "1.0.0/../",
        ] {
            let mut value = feed();
            value["version"] = json!(version);
            assert!(parse(value).is_err());
        }
        for (key, bad) in [
            ("size", json!(0)),
            ("size", json!(MAX_ASSET_BYTES + 1)),
            ("sha256", json!("ff")),
            ("sha256", json!("Z".repeat(64))),
            ("target", json!("other")),
            ("url", json!("https://example.org")),
        ] {
            let mut value = feed();
            value["artifacts"][0][key] = bad;
            assert!(parse(value).is_err());
        }
        for (key, bad) in [
            ("schema", json!(2)),
            ("channel", json!("preview")),
            ("artifacts", json!([])),
        ] {
            let mut value = feed();
            value[key] = bad;
            assert!(parse(value).is_err());
        }
        let mut value = feed();
        let file = value["artifacts"][0].clone();
        value["artifacts"] = json!([file, file]);
        assert!(parse(value).is_err());
        let mut bytes = serde_json::to_vec(&feed()).unwrap();
        bytes.resize(MAX_MANIFEST_BYTES + 1, b' ');
        assert!(Manifest::parse_verified(&bytes, "0.9.9", Target::LinuxX64).is_err());
    }
}
