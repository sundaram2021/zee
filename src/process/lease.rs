//! Supervise one private OpenCode server. Losing Zee's stdin pipe also
//! terminates the server if the desktop process exits unexpectedly.
use super::*;
use std::{
    ffi::OsString,
    io::{BufRead, BufReader},
    sync::mpsc::{Receiver, RecvTimeoutError, Sender},
    thread::JoinHandle,
};

enum State {
    Running(Stop, u64, Option<Sender<()>>),
    Idle(Option<Duration>),
    Close,
}

pub struct Lease {
    tx: Sender<State>,
    worker: Option<JoinHandle<()>>,
}

// A short-lived Bun server gains little from compiling cold setup code.
// Leave all JIT tiers available for hot code. Lower the heap growth target,
// without a hard ceiling that could terminate a large session. Never change
// the parent environment, a user's runtime settings or a long-lived server.
fn tune_eco(cmd: &mut Command, mut keys: impl Iterator<Item = OsString>) {
    // Environment keys on Windows are case-insensitive. Prefer the
    // user's runtime policy even if the launcher normalized its casing.
    if keys.any(|key| {
        let name = key.as_encoded_bytes();
        name.eq_ignore_ascii_case(b"ZEE_OPENCODE_STOCK")
            || name
                .get(..b"BUN_JSC_".len())
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"BUN_JSC_"))
    }) {
        return;
    }
    // During a single turn, additional parallel GC workers cost more
    // startup CPU than they save. Never request more than available.
    let markers = std::thread::available_parallelism().map_or(1, |n| n.get().min(3));
    cmd.env("BUN_JSC_numberOfGCMarkers", markers.to_string())
        .env("BUN_JSC_thresholdForJITAfterWarmUp", "1000")
        .env("BUN_JSC_thresholdForOptimizeAfterWarmUp", "4000")
        .env("BUN_JSC_smallHeapGrowthFactor", "1.5");
}

impl Lease {
    pub fn start(
        dir: &Path,
        password: &str,
        stop: &Stop,
        seconds: u64,
        eco: bool,
    ) -> Result<(Self, String)> {
        ensure!(!stop.load(Ordering::Acquire), "Stopped");
        let mut cmd = Command::new(executable("opencode")?);
        if eco {
            tune_eco(&mut cmd, std::env::vars_os().map(|(key, _)| key));
        }
        scope_credentials(&mut cmd, "opencode");
        isolate(&mut cmd);
        let mut child = cmd
            .current_dir(dir)
            .args(["serve", "--stdio", "--hostname", "127.0.0.1", "--port", "0"])
            .env("OPENCODE_PASSWORD", password)
            .env("NO_COLOR", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .context("Unable to start OpenCode 2")?;
        let pipe = child.stdout.take().context("Missing OpenCode pipe")?;
        let (tx, rx) = mpsc::channel();
        let (ready, wait) = mpsc::sync_channel(1);
        thread::spawn(move || {
            let mut reader = BufReader::new(pipe);
            let mut line = String::new();
            if reader.by_ref().take(4096).read_line(&mut line).is_ok() && line.ends_with('\n') {
                let _ = ready.send(line);
            }
            drop(ready);
            // Never forward the server's private diagnostics or password.
            let _ = std::io::copy(&mut reader, &mut std::io::sink());
        });
        let initial = State::Running(stop.clone(), seconds, None);
        let worker = thread::spawn(move || supervise(child, rx, initial));
        let lease = Self {
            tx,
            worker: Some(worker),
        };
        let line = wait.recv_timeout(Duration::from_secs(20)).context(
            "OpenCode failed to start. Install OpenCode 2 and check your configuration.",
        )?;
        Ok((lease, line))
    }
    pub fn resume(&self, stop: &Stop, seconds: u64) -> bool {
        let (tx, rx) = mpsc::channel();
        self.tx
            .send(State::Running(stop.clone(), seconds, Some(tx)))
            .is_ok()
            && rx.recv_timeout(Duration::from_secs(2)).is_ok()
    }
    pub fn begin_close(&mut self) -> Option<JoinHandle<()>> {
        let _ = self.tx.send(State::Close);
        self.worker.take()
    }

    pub fn idle(&self, timeout: Option<Duration>) -> bool {
        self.tx.send(State::Idle(timeout)).is_ok()
    }
}
impl Drop for Lease {
    fn drop(&mut self) {
        if let Some(t) = self.begin_close() {
            let _ = t.join();
        }
    }
}
fn supervise(mut child: Child, rx: Receiver<State>, mut state: State) {
    let mut since = Instant::now();
    loop {
        let event = match &state {
            State::Close => break,
            State::Running(stop, seconds, _) => {
                if stop.load(Ordering::Acquire) || since.elapsed().as_secs() >= *seconds {
                    stop.store(true, Ordering::Release);
                    terminate(&mut child);
                    return;
                }
                match rx.recv_timeout(Duration::from_millis(100)) {
                    Err(RecvTimeoutError::Timeout) => continue,
                    msg => msg.ok(),
                }
            }
            State::Idle(Some(limit)) => rx.recv_timeout(*limit).ok(),
            State::Idle(None) => rx.recv().ok(),
        };
        let Some(next) = event else { break };
        if let State::Running(_, _, Some(tx)) = &next {
            if child.try_wait().ok().flatten().is_some() {
                return;
            }
            let _ = tx.send(());
        }
        state = next;
        since = Instant::now();
    }
    // EOF asks OpenCode to flush SQLite and shut down. Escalate only if stuck.
    drop(child.stdin.take());
    let deadline = Instant::now() + Duration::from_millis(1500);
    let mut delay = 2;
    while Instant::now() < deadline {
        if child.try_wait().ok().flatten().is_some() {
            return;
        }
        thread::sleep(Duration::from_millis(delay));
        delay = (delay * 2).min(40);
    }
    terminate(&mut child);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn runtime_overrides_skip_all_eco_tuning() {
        for key in [
            "ZEE_OPENCODE_STOCK",
            "BUN_JSC_useJIT",
            "bun_jsc_smallHeapGrowthFactor",
        ] {
            let mut cmd = Command::new("opencode");
            tune_eco(&mut cmd, ["PATH", key].map(OsString::from).into_iter());
            assert_eq!(cmd.get_envs().count(), 0);
        }
    }

    #[test]
    fn eco_keeps_jit_enabled_and_bounds_gc_parallelism() {
        let mut cmd = Command::new("opencode");
        tune_eco(
            &mut cmd,
            ["PATH", "BUN_INSTALL"].map(OsString::from).into_iter(),
        );
        let hints: std::collections::HashMap<_, _> =
            cmd.get_envs().map(|(k, v)| (k, v.unwrap())).collect();
        let markers: usize = hints[OsStr::new("BUN_JSC_numberOfGCMarkers")]
            .to_str()
            .unwrap()
            .parse()
            .unwrap();
        assert!((1..=3).contains(&markers));
        assert_eq!(hints[OsStr::new("BUN_JSC_smallHeapGrowthFactor")], "1.5");
        assert!(hints.contains_key(OsStr::new("BUN_JSC_thresholdForJITAfterWarmUp")));
        assert!(hints.contains_key(OsStr::new("BUN_JSC_thresholdForOptimizeAfterWarmUp")));
        assert_eq!(hints.len(), 4);
    }
}
