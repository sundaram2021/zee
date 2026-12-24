//! Codex app-server over private stdio, one ephemeral thread per request.
//! Only public response deltas are chat text. Never echo thoughts or tool data.
use super::*;
use crate::process::rpc::Peer;

fn command_details(p: &Value) -> Option<String> {
    if !p["networkApprovalContext"].is_null()
        || !p["additionalPermissions"].is_null()
        || (!p["availableDecisions"].is_null()
            && !p["availableDecisions"]
                .as_array()?
                .iter()
                .any(|d| d == "accept"))
    {
        return None;
    }
    let command = p["command"].as_str()?;
    let cwd = p["cwd"].as_str()?;
    if command.trim().is_empty() || cwd.trim().is_empty() {
        return None;
    }
    Some(format!(
        "Run outside the sandbox?\nDirectory: {}\nCommand: {}",
        p["cwd"], p["command"]
    ))
}

pub struct Session {
    peer: Peer,
    thread: String,
}
fn reply(peer: &Peer, id: u64) -> Result<Value> {
    loop {
        let v = peer.startup()?;
        if v["id"] != id || v.get("method").is_some() {
            continue;
        }
        ensure!(
            v.get("error").is_none(),
            "Codex could not initialize the workspace. Check your Codex version, model and permissions."
        );
        return Ok(v["result"].clone());
    }
}
impl Session {
    pub fn open(dir: &Path, options: &Options, stop: &Stop) -> Result<Self> {
        let mut cmd = crate::codex_bin::command(&process::executable("codex")?);
        if let Some(profile) = crate::profile::codex()? {
            crate::profile::configure(&mut cmd, profile);
        }
        cmd.arg("app-server");
        let peer = Peer::open(cmd, dir, "codex", stop, options.seconds())?;
        peer.send(json!({"method":"initialize","id":1,"params":{"clientInfo":{"name":"zee","title":"Zee","version":env!("CARGO_PKG_VERSION")}}}))?;
        reply(&peer, 1)?;
        peer.send(json!({"method":"initialized","params":{}}))?;
        let mut params = json!({"cwd":dir,"ephemeral":true,
            "approvalPolicy": if options.access == Access::Full {"on-request"} else {"never"},
            "sandbox":options.access.sandbox()});
        if options.access == Access::Full {
            params["approvalsReviewer"] = json!("user");
        }
        if !options.model.is_empty() {
            params["model"] = json!(options.model);
        }
        peer.send(json!({"id":2,"method":"thread/start","params":params}))?;
        let result = reply(&peer, 2)?;
        let sandbox = result["sandbox"]["type"].as_str();
        ensure!(
            match options.access {
                Access::Restricted => sandbox == Some("readOnly"),
                Access::Default => matches!(sandbox, Some("workspaceWrite" | "readOnly")),
                Access::Full =>
                    sandbox == Some("workspaceWrite")
                        && result["approvalPolicy"] == "on-request"
                        && result["approvalsReviewer"] == "user",
            },
            "Codex did not confirm the selected access policy. Check your CLI version and settings."
        );
        let thread = result["thread"]["id"]
            .as_str()
            .filter(|s| !s.is_empty())
            .context("Codex returned no thread")?
            .into();
        Ok(Self { peer, thread })
    }

    pub fn prompt(
        &self,
        input: &str,
        options: &Options,
        stop: &Stop,
        activity: &Activity,
        mut emit: impl FnMut(&str) -> Result<()>,
    ) -> Result<()> {
        let mut params = json!({"threadId":self.thread,"input":[{"type":"text","text":input,"text_elements":[]}]});
        if !matches!(options.effort.as_str(), "" | "default") {
            params["effort"] = json!(options.effort);
        }
        self.peer
            .send(json!({"method":"turn/start","id":3,"params":params}))?;
        activity.mark(Step::Waiting);
        let mut turn = None;
        let mut output = Output::default();
        loop {
            let v = self.peer.next()?;
            let p = &v["params"];
            if v["id"] == 3 && v.get("method").is_none() {
                if v.get("error").is_some() {
                    activity.usage(Provider::Codex, "error", &v);
                }
                ensure!(
                    v.get("error").is_none(),
                    "Codex rejected the turn. Check your model, effort and sign-in."
                );
                let id = v["result"]["turn"]["id"]
                    .as_str()
                    .context("Missing Codex turn")?;
                turn = Some(id.to_owned());
                continue;
            }
            if v.get("id").is_some() && v.get("method").is_some() {
                if v["method"] == "item/commandExecution/requestApproval" {
                    let allow = options.access == Access::Full
                        && p["threadId"] == self.thread
                        && turn.as_ref().is_some_and(|t| p["turnId"] == *t)
                        && command_details(p).is_some_and(|details| {
                            activity.mark(Step::Permission);
                            let approved = crate::ui::approve_once(Provider::Codex, details, stop);
                            activity.mark(Step::Waiting);
                            approved
                        });
                    self.peer.send(json!({"id":v["id"],"result":{"decision":if allow {"accept"} else {"decline"}}}))?;
                    continue;
                }
                self.peer.send(json!({"id":v["id"],"error":{"code":-32601,"message":"Unsupported client request"}}))?;
                continue;
            }
            if v["method"] == "account/rateLimits/updated" && p.get("threadId").is_none() {
                activity.usage(Provider::Codex, "account/rateLimits/updated", p);
                continue;
            }
            if p["threadId"] != self.thread {
                continue;
            }
            let kind = v["method"].as_str().unwrap_or("");
            if kind == "turn/started" && turn.is_none() {
                turn = p["turn"]["id"].as_str().map(str::to_owned);
            }
            let Some(expected) = turn.as_deref() else {
                continue;
            };
            if p["turnId"].as_str().or(p["turn"]["id"].as_str()) != Some(expected) {
                continue;
            }
            match kind {
                "thread/tokenUsage/updated" => activity.usage(Provider::Codex, kind, p),
                "item/agentMessage/delta" => {
                    activity.mark(Step::Writing);
                    output.add(&p["itemId"], &p["delta"], false, &mut emit)?;
                }
                "item/started" | "item/completed" => {
                    let item = &p["item"];
                    let ty = item["type"].as_str().unwrap_or("");
                    let done = kind == "item/completed";
                    if ty == "agentMessage" && done {
                        output.add(&item["id"], &item["text"], true, &mut emit)?;
                    }
                    activity.codex_item(item, ty, done);
                }
                "item/reasoning/summaryTextDelta" | "item/reasoning/summaryPartAdded" => {
                    activity.mark(Step::Thinking)
                }
                "turn/plan/updated" => activity.mark(Step::Planning),
                "error" if p["willRetry"] == true => activity.mark(Step::Retrying),
                "error" => activity.usage(Provider::Codex, kind, p),
                "turn/completed" => {
                    let t = &p["turn"];
                    if t["status"] != "completed" {
                        activity.usage(Provider::Codex, kind, t);
                        let msg = t["error"]["message"].as_str().unwrap_or("Turn interrupted");
                        bail!("Codex • {}", process::diagnostic(msg.as_bytes()));
                    }
                    return Ok(());
                }
                _ => {}
            }
        }
    }
}
#[derive(Default)]
struct Output {
    id: String,
    bytes: usize,
}
impl Output {
    fn add(
        &mut self,
        id: &Value,
        text: &Value,
        final_text: bool,
        emit: &mut impl FnMut(&str) -> Result<()>,
    ) -> Result<()> {
        let id = id
            .as_str()
            .filter(|s| !s.is_empty())
            .context("Missing Codex message ID")?;
        let text = text.as_str().unwrap_or("");
        if text.is_empty() {
            return Ok(());
        }
        if id != self.id {
            if self.bytes > 0 {
                emit("\n\n")?;
            }
            self.bytes = 0;
            self.id = id.to_owned();
        }
        let tail = if final_text {
            text.get(self.bytes..)
                .context("Codex changed the streamed message")?
        } else {
            text
        };
        if !tail.is_empty() {
            emit(tail)?;
            self.bytes += tail.len();
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_offer_plain_one_time_command_approvals() {
        let mut p =
            json!({"command":"cargo test","cwd":"/work","availableDecisions":["accept","decline"]});
        assert!(command_details(&p).unwrap().contains("cargo test"));
        p["networkApprovalContext"] = json!({"host":"example.invalid"});
        assert!(command_details(&p).is_none());
        p["networkApprovalContext"] = Value::Null;
        p["availableDecisions"] = json!(["acceptForSession"]);
        assert!(command_details(&p).is_none());
        assert!(command_details(&json!({"command":"cargo test"})).is_none());
    }
    #[test]
    fn streams_deltas_and_only_the_missing_final_suffix() -> Result<()> {
        let mut out = Output::default();
        let mut s = String::new();
        for (id, text, done) in [
            ("a", "α", false),
            ("a", "β", false),
            ("a", "αβ!", true),
            ("b", "ok", true),
        ] {
            out.add(&json!(id), &json!(text), done, &mut |t| {
                s.push_str(t);
                Ok(())
            })?;
        }
        assert_eq!(s, "αβ!\n\nok");
        Ok(())
    }
}
