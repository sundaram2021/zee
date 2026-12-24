//! Subprocesses have a lifetime, a bounded output budget and no implicit shell.
use anyhow::{Context, Result, bail, ensure};
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

pub mod lease;
pub mod rpc;

fn isolate(cmd: &mut Command) {
    // Never let a parent hook or editor redirect Git away from this checkout.
    for key in [
        "GIT_DIR",
        "GIT_INDEX_FILE",
        "GIT_COMMON_DIR",
        "GIT_WORK_TREE",
        "GIT_PREFIX",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_CONFIG_COUNT",
        "GIT_CONFIG_PARAMETERS",
        "GH_REPO",
    ] {
        cmd.env_remove(key);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
}

pub type Stop = Arc<AtomicBool>;

pub fn executable(name: &str) -> Result<PathBuf> {
    #[cfg(test)]
    if let Some(path) = TEST_BIN.with(|p| p.borrow().as_ref().map(|b| b.join(name)))
        && path.is_file()
    {
        return Ok(path);
    }
    if name == "agy"
        && let Some(path) = crate::harness::google::installed()
    {
        return Ok(path);
    }
    let mut paths: Vec<_> = std::env::var_os("PATH")
        .iter()
        .flat_map(std::env::split_paths)
        .filter(|p| p.is_absolute())
        .collect();
    if let Some(home) = dirs::home_dir() {
        for dir in [
            ".local/bin",
            ".cargo/bin",
            ".antigravity/bin",
            ".opencode/bin",
            ".npm-global/bin",
            ".bun/bin",
            ".local/share/pnpm",
            "scoop/shims",
            "AppData/Local/pnpm",
            "AppData/Local/Microsoft/WinGet/Links",
            "AppData/Local/Programs/OpenCode",
            "AppData/Local/OpenCode",
            "AppData/Roaming/npm",
        ] {
            paths.push(home.join(dir));
        }
    }
    #[cfg(unix)]
    paths.extend(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"].map(PathBuf::from));
    let path = which::which_in(
        name,
        Some(std::env::join_paths(paths)?),
        std::env::temp_dir(),
    )
    .with_context(|| format!("Install {name} and add it to PATH, then check accounts again"))?;
    // The npm-generated .cmd shim may be outside the desktop PATH.
    // Use the adjacent native executable shipped by the verified package.
    #[cfg(windows)]
    if name == "opencode"
        && path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("cmd"))
        && let Some(parent) = path.parent()
    {
        for pkg in ["@opencode/cli", "opencode-ai"] {
            let root = parent.join("node_modules").join(pkg);
            let bin = root.join("bin/opencode.exe");
            if bin.is_file()
                && !bin.is_symlink()
                && std::fs::read(root.join("package.json"))
                    .ok()
                    .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
                    .is_some_and(|m| {
                        m["name"] == pkg
                            && matches!(
                                m["bin"]["opencode"].as_str(),
                                Some("./bin/opencode.exe" | "bin/opencode.exe")
                            )
                    })
            {
                return Ok(bin);
            }
        }
    }
    Ok(path)
}

fn terminate(child: &mut Child) {
    #[cfg(unix)]
    // SAFETY: the child was launched as leader of a new process group.
    unsafe {
        libc::kill(-(child.id() as i32), libc::SIGKILL);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = Command::new("taskkill.exe")
            .creation_flags(0x08000000)
            .args(["/PID", &child.id().to_string(), "/T", "/F"])
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

pub fn call(dir: &Path, name: &str, args: &[&str]) -> Result<String> {
    let output = run(
        dir,
        name,
        args,
        None,
        &Stop::default(),
        if name == "gh" { 25 } else { 90 },
        |_| Ok(()),
    )?;
    let mut text = String::from_utf8(output)?;
    text.truncate(text.trim_end_matches(['\r', '\n']).len());
    Ok(text)
}

// Keep the common provider and GitHub login variables out of unrelated
// subprocesses. This is defense in depth. Tool permissions still come from
// the CLI and operating system, and the user controls the rest of PATH.
pub fn scope_credentials(cmd: &mut Command, name: &str) {
    for key in [
        "OPENCODE_PASSWORD",
        "OPENCODE_SERVER_PASSWORD",
        "OPENCODE_SERVER_USERNAME",
    ] {
        cmd.env_remove(key);
    }
    for (owner, keys) in [
        (
            "opencode",
            &[
                "OPENCODE_API_KEY",
                "OPENCODE_GO_API_KEY",
                "OPENCODE_AUTH_CONTENT",
            ][..],
        ),
        (
            "codex",
            &[
                "OPENAI_API_KEY",
                "CODEX_API_KEY",
                "OPENAI_ADMIN_KEY",
                "OPENAI_ACCESS_TOKEN",
            ][..],
        ),
        (
            "claude",
            &[
                "ANTHROPIC_API_KEY",
                "ANTHROPIC_AUTH_TOKEN",
                "CLAUDE_CODE_OAUTH_TOKEN",
            ],
        ),
        (
            "agy",
            &["GEMINI_API_KEY", "GOOGLE_API_KEY", "ANTIGRAVITY_API_KEY"],
        ),
        (
            "gh",
            &[
                "GH_TOKEN",
                "GITHUB_TOKEN",
                "GH_ENTERPRISE_TOKEN",
                "GITHUB_ENTERPRISE_TOKEN",
            ],
        ),
    ] {
        if owner != name && !(owner == "gh" && name == "git") {
            for key in keys {
                cmd.env_remove(key);
            }
        }
    }
}
pub fn diagnostic(errors: &[u8]) -> String {
    let message = String::from_utf8_lossy(errors);
    let lower = message.to_ascii_lowercase();
    if [
        "authorization:",
        "access_token=",
        "api_key=",
        "password=",
        "github_pat_",
        "ghp_",
        "gho_",
        "ghs_",
        "sk-ant-",
        "sk-proj-",
        "bearer ",
    ]
    .iter()
    .any(|s| lower.contains(s))
        || (lower.contains("://") && lower.contains('@'))
    {
        return "Credential-bearing diagnostic hidden. Check CLI authentication.".into();
    }
    message.trim().chars().take(600).collect()
}

pub fn run(
    dir: &Path,
    name: &str,
    args: &[&str],
    input: Option<Vec<u8>>,
    stop: &Stop,
    seconds: u64,
    on_bytes: impl FnMut(&[u8]) -> Result<()>,
) -> Result<Vec<u8>> {
    run_scoped(dir, name, args, input, stop, seconds, on_bytes, None)
}

pub fn indexed_git(
    dir: &Path,
    args: &[&str],
    index: &Path,
    objects: Option<&Path>,
    input: Option<Vec<u8>>,
) -> Result<String> {
    let bytes = run_scoped(
        dir,
        "git",
        args,
        input,
        &Stop::default(),
        90,
        |_| Ok(()),
        Some((index, objects)),
    )?;
    let mut text = String::from_utf8(bytes)?;
    text.truncate(text.trim_end_matches(['\r', '\n']).len());
    Ok(text)
}

#[allow(clippy::too_many_arguments)]
fn run_scoped(
    dir: &Path,
    name: &str,
    args: &[&str],
    input: Option<Vec<u8>>,
    stop: &Stop,
    seconds: u64,
    mut on_bytes: impl FnMut(&[u8]) -> Result<()>,
    git_index: Option<(&Path, Option<&Path>)>,
) -> Result<Vec<u8>> {
    ensure!(!stop.load(Ordering::Acquire), "Stopped");
    let program = executable(name)?;
    let mut cmd = if name == "codex" {
        crate::codex_bin::command(&program)
    } else {
        Command::new(program)
    };
    if name == "codex"
        && let Some(profile) = crate::profile::codex()?
    {
        crate::profile::configure(&mut cmd, profile);
    }
    if name == "claude" && std::env::var_os("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC").is_none() {
        cmd.env("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1");
    }
    scope_credentials(&mut cmd, name);
    if name == "git" && (args.contains(&"clone") || args.contains(&"--get-url")) {
        if let Some(parent) = dir.parent() {
            cmd.env("GIT_CEILING_DIRECTORIES", parent);
        }
        cmd.env(
            "GIT_SSH_COMMAND",
            "ssh -o BatchMode=yes -o StrictHostKeyChecking=yes",
        );
    }
    cmd.args(args)
        .current_dir(dir)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("NO_COLOR", "1")
        .env("GH_PROMPT_DISABLED", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_PAGER", "cat")
        .env("GH_PAGER", "cat");
    isolate(&mut cmd);
    if let Some((index, objects)) = git_index {
        cmd.env("GIT_INDEX_FILE", index);
        if let Some(objects) = objects {
            cmd.env("GIT_OBJECT_DIRECTORY", objects);
        }
    }
    // Linux may still see a newly installed CLI or test executable as open
    // for writing. Retry only an OS refusal before the program has started.
    let mut attempts = 0;
    let mut child = loop {
        match cmd.spawn() {
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy && attempts < 5 => {
                thread::sleep(Duration::from_millis(10 << attempts));
                ensure!(!stop.load(Ordering::Acquire), "Stopped");
                attempts += 1;
            }
            result => break result.with_context(|| format!("Cannot launch {name}"))?,
        }
    };
    let stream = input.is_some() && git_index.is_none();
    let writer = input.map(|data| {
        let mut pipe = child.stdin.take().unwrap();
        thread::spawn(move || pipe.write_all(&data))
    });
    let (tx, rx) = mpsc::sync_channel(16);
    let pipes: [Box<dyn Read + Send>; 2] = [
        Box::new(child.stdout.take().unwrap()),
        Box::new(child.stderr.take().unwrap()),
    ];
    for (i, mut reader) in pipes.into_iter().enumerate() {
        let tx = tx.clone();
        thread::spawn(move || {
            let mut buf = [0u8; 8192];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        if tx.send((i, Ok(buf[..n].to_vec()))).is_err() {
                            break;
                        }
                    }
                    Err(e) => {
                        let _ = tx.send((i, Err(e)));
                        break;
                    }
                }
            }
        });
    }
    drop(tx);
    let start = Instant::now();
    let mut stdout = Vec::new();
    let mut errors = Vec::new();
    let mut bytes = 0usize;
    // A short-lived command often closes the last pipe just before exiting.
    // Keep hot-path Git operations fast without spinning on a slow child.
    let mut exit_delay = 1;
    let result = (|| -> Result<_> {
        loop {
            ensure!(!stop.load(Ordering::Acquire), "Stopped");
            ensure!(
                start.elapsed() < Duration::from_secs(seconds),
                "{name} timed out"
            );
            match rx.recv_timeout(Duration::from_millis(80)) {
                Ok((i, chunk)) => {
                    let chunk = chunk?;
                    bytes += chunk.len();
                    ensure!(
                        bytes <= if stream { 64 << 20 } else { 8 << 20 },
                        "{name} output exceeded the safety limit"
                    );
                    if i == 1 {
                        errors.extend_from_slice(&chunk[..chunk.len().min(8192 - errors.len())]);
                    } else if stream {
                        on_bytes(&chunk)?;
                    } else {
                        stdout.extend(chunk);
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    if let Some(code) = child.try_wait()? {
                        return Ok(code);
                    }
                    thread::sleep(Duration::from_millis(exit_delay));
                    exit_delay = (exit_delay * 2).min(25);
                }
            }
        }
    })();
    let status = match result {
        Ok(s) => s,
        Err(e) => {
            terminate(&mut child);
            return Err(e);
        }
    };
    // Claude Code exits 1 for a valid signed-out status response.
    let signed_out = name == "claude"
        && args == ["auth", "status"]
        && status.code() == Some(1)
        && crate::harness::signed_out_json(&stdout);
    if !status.success() && !signed_out {
        bail!("{name} {status}  {}", diagnostic(&errors));
    }
    if let Some(w) = writer {
        w.join()
            .map_err(|_| anyhow::anyhow!("Input writer failed"))??;
    }
    Ok(stdout)
}

#[cfg(test)]
thread_local! {
    pub static TEST_BIN:std::cell::RefCell<Option<PathBuf>>=const {std::cell::RefCell::new(None)};
}

#[cfg(test)]
mod hygiene {
    use super::*;
    #[test]
    fn filters_unrelated_provider_credentials_and_private_diagnostics() {
        let keys = [
            "GH_TOKEN",
            "OPENAI_API_KEY",
            "ANTHROPIC_API_KEY",
            "GEMINI_API_KEY",
        ];
        for (i, name) in ["gh", "codex", "claude", "agy"].into_iter().enumerate() {
            let mut cmd = Command::new(name);
            for key in keys {
                cmd.env(key, "fixture");
            }
            scope_credentials(&mut cmd, name);
            let kept: Vec<_> = cmd
                .get_envs()
                .filter_map(|(k, v)| v.map(|_| k.to_str().unwrap()))
                .collect();
            assert_eq!(kept, vec![keys[i]]);
        }
        for msg in [
            "Authorization: Bearer private",
            "https://user:private@github.com/x",
            "ghp_private",
        ] {
            assert!(!diagnostic(msg.as_bytes()).contains("private"));
        }
    }
}
