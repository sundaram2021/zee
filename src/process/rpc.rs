//! Short-lived stdio clients. Bound both pipes and supervise stalled reads
//! and writes. No shell, open port, or background server after a turn.
use super::*;
use serde_json::Value;
use std::io::{BufRead, BufReader};

pub struct Peer {
    child: Child,
    send: Option<mpsc::SyncSender<Vec<u8>>>,
    lines: mpsc::Receiver<Result<Vec<u8>>>,
    stop: Stop,
    start: Instant,
    seconds: u64,
}
impl Peer {
    pub fn open(
        mut cmd: Command,
        dir: &Path,
        owner: &str,
        stop: &Stop,
        seconds: u64,
    ) -> Result<Self> {
        ensure!(!stop.load(Ordering::Acquire), "Stopped");
        isolate(&mut cmd);
        scope_credentials(&mut cmd, owner);
        let mut child = cmd
            .current_dir(dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .env("NO_COLOR", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .spawn()
            .with_context(|| format!("Cannot start {owner}"))?;
        let mut stdin = child.stdin.take().unwrap();
        let mut stdout = BufReader::new(child.stdout.take().unwrap());
        let (send, requests) = mpsc::sync_channel::<Vec<u8>>(2);
        let (events, lines) = mpsc::sync_channel(4);
        thread::spawn(move || {
            for bytes in requests {
                if stdin.write_all(&bytes).is_err() {
                    break;
                }
            }
        });
        thread::spawn(move || {
            let mut total = 0usize;
            let mut read = || -> Result<()> {
                loop {
                    let mut line = vec![];
                    let n = stdout.by_ref().take(4 << 20).read_until(b'\n', &mut line)?;
                    if n == 0 {
                        break;
                    }
                    total += n;
                    ensure!(
                        total <= 64 << 20 && line.ends_with(b"\n"),
                        "Agent stream exceeded the event limit"
                    );
                    if !line.iter().all(u8::is_ascii_whitespace) && events.send(Ok(line)).is_err() {
                        break;
                    }
                }
                Ok(())
            };
            if let Err(e) = read() {
                let _ = events.send(Err(e));
            }
        });
        Ok(Self {
            child,
            send: Some(send),
            lines,
            stop: stop.clone(),
            start: Instant::now(),
            seconds,
        })
    }
    pub fn send(&self, msg: Value) -> Result<()> {
        let mut line = serde_json::to_vec(&msg)?;
        line.push(b'\n');
        self.send
            .as_ref()
            .unwrap()
            .try_send(line)
            .map_err(|_| anyhow::anyhow!("Agent stopped accepting requests"))
    }
    pub fn next(&self) -> Result<Value> {
        self.wait(self.seconds)
    }
    pub fn startup(&self) -> Result<Value> {
        self.wait(45)
    }
    fn wait(&self, limit: u64) -> Result<Value> {
        loop {
            ensure!(!self.stop.load(Ordering::Acquire), "Stopped");
            ensure!(self.start.elapsed().as_secs() < limit, "Agent timed out");
            match self.lines.recv_timeout(Duration::from_millis(80)) {
                Ok(line) => return serde_json::from_slice(&line?).context("Invalid agent event"),
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(_) => bail!(
                    "Agent closed before completing the request. Check its version and sign-in."
                ),
            }
        }
    }
}
impl Drop for Peer {
    fn drop(&mut self) {
        self.send.take();
        // A short grace period lets account writes and profile locks settle.
        if !self.stop.load(Ordering::Acquire) {
            for delay in [1, 3, 8, 16, 32, 48] {
                if self.child.try_wait().ok().flatten().is_some() {
                    return;
                }
                thread::sleep(Duration::from_millis(delay));
            }
        }
        if self.child.try_wait().ok().flatten().is_none() {
            terminate(&mut self.child)
        }
    }
}
