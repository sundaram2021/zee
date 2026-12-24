//! OpenCode 2. The CLI's own private-server mode signals readiness on stdout
//! and uses stdin as a lifetime lease. HTTP never leaves IPv4 loopback.
use super::*;
use crate::{process::lease::Lease, workspace};
use base64::prelude::*;
use std::{
    fs,
    path::PathBuf,
    sync::{Mutex, atomic::Ordering},
    time::Duration,
};

#[derive(Debug, Default, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum Power {
    #[default]
    Eco,
    Balanced,
    Performance,
}

struct Server {
    access: Access,
    dir: PathBuf,
    lease: Lease,
    agent: ureq::Agent,
    base: String,
    auth: String,
}
static IDLE: Mutex<Option<Server>> = Mutex::new(None);

// Leave potentially slow process shutdown off the FLTK thread. Join the
// retiring worker before the next turn, checkout removal, or desktop exit.
static RETIRING: Mutex<Option<std::thread::JoinHandle<()>>> = Mutex::new(None);
pub fn release_async() {
    if let Some(mut server) = IDLE.lock().unwrap().take() {
        *RETIRING.lock().unwrap() = server.lease.begin_close();
    }
}
fn wait_for_shutdown() {
    if let Some(worker) = RETIRING.lock().unwrap().take() {
        let _ = worker.join();
    }
}
pub fn release() {
    wait_for_shutdown();
    let old = IDLE.lock().unwrap().take();
    drop(old);
}

pub fn release_for(path: &Path) {
    wait_for_shutdown();
    let mut cached = IDLE.lock().unwrap();
    if cached.as_ref().is_some_and(|s| s.dir == path) {
        let old = cached.take();
        drop(cached);
        drop(old);
    }
}
fn loopback(line: &str) -> Result<String> {
    #[derive(Deserialize)]
    struct Ready {
        url: String,
    }
    let ready: Ready =
        serde_json::from_str(line).context("Unexpected OpenCode server handshake")?;
    let port = ready
        .url
        .strip_prefix("http://127.0.0.1:")
        .context("Refusing a non-local OpenCode server")?;
    ensure!(
        port.bytes().all(|b| b.is_ascii_digit()) && port.parse::<u16>()? > 0,
        "Invalid OpenCode port"
    );
    Ok(format!("{}/api", ready.url))
}

impl Server {
    fn open(dir: &Path, options: &Options, stop: &Stop) -> Result<Self> {
        wait_for_shutdown();
        let old = IDLE.lock().unwrap().take();
        if let Some(server) = old
            && options.power != Power::Eco
            && server.access == options.access
            && server.dir == dir
            && server.lease.resume(stop, options.seconds())
        {
            return Ok(server);
        }
        let mut entropy = [0; 32];
        getrandom::fill(&mut entropy).map_err(|_| anyhow::anyhow!("OS randomness unavailable"))?;
        let password = BASE64_URL_SAFE_NO_PAD.encode(entropy);
        let (lease, ready) = Lease::start(
            dir,
            &password,
            stop,
            options.seconds(),
            options.power == Power::Eco,
        )?;
        let base = loopback(&ready)?;
        let auth = format!(
            "Basic {}",
            BASE64_STANDARD.encode(format!("opencode:{password}"))
        );
        let agent = ureq::Agent::config_builder()
            .proxy(None)
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(3)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .timeout_per_read(Some(Duration::from_secs(60)))
            .timeout_per_write(Some(Duration::from_secs(15)))
            .build()
            .into();
        Ok(Self {
            access: options.access,
            dir: dir.to_owned(),
            lease,
            agent,
            base,
            auth,
        })
    }
    fn request(
        &self,
        path: &str,
        body: Option<&Value>,
    ) -> Result<ureq::http::Response<ureq::Body>> {
        let url = format!("{}/{}", self.base, path);
        let r = if let Some(input) = body {
            self.agent
                .post(&url)
                .header("Authorization", &self.auth)
                .header("Content-Type", "application/json")
                .send(serde_json::to_vec(input)?)
        } else {
            self.agent
                .get(&url)
                .header("Authorization", &self.auth)
                .call()
        }
        .map_err(|_| anyhow::anyhow!("OpenCode disconnected or timed out"))?;
        Ok(r)
    }
    fn json(&self, path: &str, body: Option<&Value>) -> Result<Value> {
        let mut r = self.request(path, body)?;
        if r.status() == 404 && body.is_none() {
            return Ok(Value::Null);
        }
        ensure!(
            r.status().is_success(),
            "OpenCode API returned {}. Check the model, sign-in and OpenCode 2 installation.",
            r.status().as_u16()
        );
        let bytes = r.body_mut().with_config().limit(1 << 20).read_to_vec()?;
        if bytes.is_empty() {
            return Ok(Value::Null);
        }
        Ok(serde_json::from_slice(&bytes)?)
    }
}

#[derive(Serialize, Deserialize)]
struct Bookmark {
    id: String,
    offset: u64,
    model: String,
    effort: String,
    access: Access,
}
fn safe_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}
fn restricted_rules() -> Value {
    // Session rules have the last word. Never add an allow that could override a user denial.
    Value::Array(
        [
            "edit",
            "shell",
            "execute",
            "subagent",
            "skill",
            "webfetch",
            "websearch",
            "*_*",
        ]
        .map(|action| json!({"action":action,"resource":"*","effect":"deny"}))
        .into(),
    )
}
fn verified(value: &Value, dir: &Path, chat: &Chat, access: Access) -> bool {
    value["location"]["directory"]
        .as_str()
        .and_then(|path| fs::canonicalize(path).ok())
        .is_some_and(|p| dir.canonicalize().is_ok_and(|root| p == root))
        && value["metadata"]["zeeChat"] == chat.id
        && if access == Access::Restricted {
            value["agent"] == "plan" && value["permissions"] == restricted_rules()
        } else {
            value["agent"] == "build"
        }
}
pub struct Session {
    server: Server,
    id: String,
    path: PathBuf,
    pub offset: u64,
}
impl Session {
    pub fn open(repo: &Repo, chat: &Chat, dir: &Path, opt: &Options, stop: &Stop) -> Result<Self> {
        let server = Server::open(dir, opt, stop)?;
        let path = repo.data.join(format!("{}.opencode", chat.id));
        let prior = fs::symlink_metadata(&path)
            .ok()
            .filter(|m| m.is_file() && m.len() < 4096)
            .and_then(|_| fs::read(&path).ok())
            .and_then(|d| serde_json::from_slice::<Bookmark>(&d).ok());
        if let Some(old) = prior
            && old.model == opt.model
            && old.effort == opt.effort
            && old.access == opt.access
            && old.offset > 0
            && fs::metadata(repo.log(chat)).is_ok_and(|m| m.len() >= old.offset)
            && safe_id(&old.id)
            && old.id.starts_with("ses_")
        {
            let existing = server.json(&format!("session/{}", old.id), None)?;
            if !existing.is_null() {
                ensure!(
                    existing["data"]["id"] == old.id
                        && verified(&existing["data"], dir, chat, opt.access),
                    "OpenCode session did not confirm the chat, directory or access policy"
                );
                return Ok(Self {
                    server,
                    id: old.id,
                    path,
                    offset: old.offset,
                });
            }
        }
        let mut payload = json!({
            "location": {"directory": dir},
            "title": format!("Zee · {}",chat.id),
            "agent": if opt.access == Access::Restricted {"plan"}else{"build"},
            "metadata": {"zeeChat":chat.id}
        });
        if opt.access == Access::Restricted {
            payload["permissions"] = restricted_rules();
        }
        if let Some((provider, name)) = opt.model.split_once('/') {
            payload["model"] = json!({"providerID":provider,"id":name});
            if !opt.effort.is_empty() && opt.effort != "default" {
                payload["model"]["variant"] = json!(opt.effort);
            }
        }
        let new = server.json("session", Some(&payload))?;
        let id = new["data"]["id"]
            .as_str()
            .context("OpenCode returned no session")?;
        ensure!(
            safe_id(id) && id.starts_with("ses_") && verified(&new["data"], dir, chat, opt.access),
            "OpenCode did not confirm the session, worktree or access policy. Check your OpenCode 2 version."
        );
        Ok(Self {
            server,
            id: id.into(),
            path,
            offset: 0,
        })
    }

    pub fn prompt(
        &mut self,
        input: &str,
        stop: &Stop,
        activity: &Activity,
        mut emit: impl FnMut(&str) -> Result<()>,
    ) -> Result<()> {
        let result = self.run(input, stop, activity, &mut emit);
        if stop.load(Ordering::Acquire) {
            bail!("Stopped")
        }
        result
    }
    fn run(
        &self,
        input: &str,
        stop: &Stop,
        activity: &Activity,
        emit: &mut impl FnMut(&str) -> Result<()>,
    ) -> Result<()> {
        // Only consume phase labels, step counts and visible text. Never
        // subscribe to reasoning content, tool arguments or tool results.
        const EVENTS: &str = concat!(
            "event?types=session.execution.started&types=session.execution.succeeded",
            "&types=session.execution.failed&types=session.execution.interrupted",
            "&types=session.step.started&types=session.step.ended",
            "&types=session.reasoning.started&types=session.tool.input.started",
            "&types=session.retry.scheduled&types=session.compaction.started",
            "&types=session.text.delta&types=session.text.ended&types=permission.asked&types=form.created"
        );
        let response = self.server.request(EVENTS, None)?;
        ensure!(
            response.status() == 200,
            "OpenCode event stream unavailable"
        );
        let mut reader = BufReader::new(response.into_body().into_reader().take(64 << 20));
        let mut line = Vec::new();
        let mut sent = false;
        let mut started = false;
        let mut streamed = 0;
        let mut blocks = 0;
        let route = format!("session/{}", self.id);
        loop {
            ensure!(!stop.load(Ordering::Acquire), "Stopped");
            line.clear();
            reader
                .by_ref()
                .take((4 << 20) + 1)
                .read_until(b'\n', &mut line)?;
            ensure!(
                line.last() == Some(&b'\n') && line.len() <= 4 << 20,
                "OpenCode stream ended early or exceeded the output budget"
            );
            let Some(bytes) = line.strip_prefix(b"data:") else {
                continue;
            };
            let event: Value = serde_json::from_slice(bytes)?;
            let kind = event["type"].as_str().unwrap_or("");
            let data = &event["data"];
            if kind == "server.connected" && !sent {
                // A failed or interrupted turn cannot be used as committed context.
                if self.path.try_exists()? {
                    fs::remove_file(&self.path)?;
                }
                let ack = self
                    .server
                    .json(&format!("{route}/prompt"), Some(&json!({"text":input})))?;
                ensure!(
                    ack["data"]["sessionID"] == self.id,
                    "OpenCode prompt acknowledgement mismatch"
                );
                sent = true;
                continue;
            }
            let owner = if kind == "form.created" {
                &data["form"]["sessionID"]
            } else {
                &data["sessionID"]
            };
            if !sent || *owner != self.id {
                continue;
            }
            match kind {
                "session.execution.started" => {
                    started = true;
                    activity.mark(Step::Waiting);
                }
                "session.step.started" if started => activity.mark(Step::Waiting),
                "session.step.ended" if started => activity.usage(Provider::OpenCode, kind, data),
                "session.reasoning.started" if started => activity.mark(Step::Thinking),
                "session.retry.scheduled" if started => activity.mark(Step::Retrying),
                "session.compaction.started" if started => activity.mark(Step::Compacting),
                "session.tool.input.started" if started => {
                    activity.tool(data["name"].as_str().unwrap_or_default())
                }
                "session.execution.succeeded" if started => {
                    activity.usage(Provider::OpenCode, kind, data);
                    ensure!(streamed == 0, "Incomplete OpenCode response");
                    return Ok(());
                }
                "session.execution.failed" => {
                    activity.usage(Provider::OpenCode, kind, data);
                    bail!(
                        "OpenCode failed. Check the selected model, provider sign-in and permissions."
                    )
                }
                "session.execution.interrupted" => bail!("OpenCode interrupted this request"),
                "permission.asked" => {
                    let id = data["id"]
                        .as_str()
                        .filter(|s| safe_id(s))
                        .context("Bad permission ID")?;
                    activity.mark(Step::Permission);
                    let allow = self.server.access == Access::Full
                        && crate::ui::approve_opencode(data, stop);
                    activity.mark(Step::Waiting);
                    let reply = json!({"decision":if allow{"once"}else{"reject"}});
                    self.server
                        .json(&format!("{route}/permission/{id}/reply"), Some(&reply))?;
                }
                "form.created" => bail!(
                    "OpenCode requested interactive input. Provide the details in your prompt and try again."
                ),
                "session.text.delta" if started => {
                    let delta = data["delta"].as_str().context("Missing OpenCode text")?;
                    if streamed == 0 {
                        activity.mark(Step::Writing);
                    }
                    if streamed == 0 && blocks > 0 {
                        emit("\n")?;
                    }
                    streamed += delta.len();
                    emit(delta)?;
                }
                "session.text.ended" if started => {
                    let text = data["text"].as_str().context("Missing final text")?;
                    if streamed == 0 {
                        activity.mark(Step::Writing);
                    }
                    if streamed == 0 && blocks > 0 {
                        emit("\n")?;
                    }
                    ensure!(
                        text.is_char_boundary(streamed),
                        "Mismatched OpenCode stream"
                    );
                    emit(&text[streamed..])?;
                    blocks += 1;
                    streamed = 0;
                }
                _ => {}
            }
        }
    }
    pub fn save(self, log: &Path, opt: &Options) -> Result<()> {
        let entry = Bookmark {
            id: self.id,
            offset: fs::metadata(log)?.len(),
            model: opt.model.clone(),
            effort: opt.effort.clone(),
            access: opt.access,
        };
        workspace::save(&self.path, &entry)?;
        let timeout = match opt.power {
            Power::Eco => return Ok(()),
            Power::Balanced => Some(Duration::from_secs(30)),
            Power::Performance => None,
        };
        if self.server.lease.idle(timeout) {
            *IDLE.lock().unwrap() = Some(self.server);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_private_ipv4_http_endpoints_are_accepted() {
        for bad in [
            "http://localhost:123",
            "https://127.0.0.1:43",
            "http://127.0.0.1:1@remote",
            "http://0.0.0.0:1",
            "http://127.0.0.1:0",
            "http://127.0.0.1:65536",
            "http://127.0.0.1:9/?q=2",
        ] {
            assert!(loopback(&json!({"url":bad}).to_string()).is_err());
        }
        assert_eq!(
            loopback(r#"{"url":"http://127.0.0.1:63142"}"#).unwrap(),
            "http://127.0.0.1:63142/api"
        );
        assert!(!safe_id("../../session"));
        assert!(!safe_id("id?bad=1"));
    }
}
