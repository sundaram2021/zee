//! A bounded, in-memory record of observable work for the current turn.
//! Only fixed labels reach the UI. No reasoning text, tool arguments or results.
use super::{Provider, Value};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Preparing,
    Connecting,
    Waiting,
    Thinking,
    Reading,
    Searching,
    Browsing,
    Editing,
    Command,
    Testing,
    Planning,
    Delegating,
    Tool,
    Permission,
    Compacting,
    Retrying,
    ToolFailed,
    Writing,
    Stopping,
    Stopped,
    Failed,
    Complete,
}

#[derive(Clone, Copy)]
pub struct Entry {
    pub step: Step,
    pub at: Duration,
    pub repeats: u32,
}

pub const CAPACITY: usize = 7;
#[derive(Clone, Copy)]
pub struct Trail {
    pub usage: super::usage::Usage,
    pub start: Instant,
    recent: [Entry; CAPACITY],
    len: usize,
    pub tools: u32,
    pub end: Option<Duration>,
    agy_index: Option<u64>,
}

impl Trail {
    pub fn entries(&self) -> &[Entry] {
        &self.recent[..self.len]
    }
    // The summary already displays the outcome. Give the space to actual work.
    pub fn details(&self) -> &[Entry] {
        let entries = self.entries();
        if self.end.is_some() {
            &entries[..entries.len() - 1]
        } else {
            entries
        }
    }
    pub fn current(&self) -> &Entry {
        &self.recent[self.len - 1]
    }
    // Keep snapshots inline so painting never allocates a history buffer
    // or holds the event lock while calling the window toolkit.
    fn push(&mut self, entry: Entry) {
        if self.len == CAPACITY {
            self.recent.copy_within(1.., 0);
        } else {
            self.len += 1;
        }
        self.recent[self.len - 1] = entry;
    }
}

#[derive(Clone)]
pub struct Activity(Arc<Mutex<Trail>>);

impl Default for Activity {
    fn default() -> Self {
        let first = Entry {
            step: Step::Preparing,
            at: Duration::ZERO,
            repeats: 1,
        };
        Self(Arc::new(Mutex::new(Trail {
            usage: Default::default(),
            start: Instant::now(),
            recent: [first; CAPACITY],
            len: 1,
            tools: 0,
            end: None,
            agy_index: None,
        })))
    }
}

impl Activity {
    pub(super) fn usage(&self, p: Provider, kind: &str, event: &Value) {
        self.0.lock().unwrap().usage.update(p, kind, event);
    }
    #[cfg(test)]
    pub fn depth(&self) -> usize {
        self.0.lock().unwrap().len
    }
    pub fn snapshot(&self) -> Trail {
        *self.0.lock().unwrap()
    }
    pub fn mark(&self, step: Step) {
        self.record(step, false, None);
    }
    fn record(&self, step: Step, tool: bool, index: Option<u64>) {
        let mut t = self.0.lock().unwrap();
        let current = t.current().step;
        if t.end.is_some() || (current == Step::Stopping && step != Step::Stopped) {
            return;
        }
        if tool {
            if index.is_some() && index == t.agy_index {
                return;
            }
            t.agy_index = index;
            t.tools = t.tools.saturating_add(1);
        }
        // Waiting is a transient state between tools. Remove it before
        // grouping consecutive actions so the same search isn't listed twice.
        if t.tools > 0 && t.len > 1 && current == Step::Waiting && step != Step::Waiting {
            t.len -= 1;
        }
        if step == t.current().step {
            if tool {
                let i = t.len - 1;
                let last = &mut t.recent[i];
                last.repeats = last.repeats.saturating_add(1);
            }
            return;
        }
        let at = t.start.elapsed();
        if matches!(step, Step::Complete | Step::Stopped | Step::Failed) {
            t.end = Some(at);
        }
        t.push(Entry {
            step,
            at,
            repeats: 1,
        });
    }

    pub(super) fn tool(&self, name: &str) {
        self.record(classify(name), true, None)
    }
    pub(super) fn codex_item(&self, item: &Value, kind: &str, done: bool) {
        use Step::*;
        match kind {
            "agentMessage" => self.mark(Writing),
            "reasoning" => self.mark(if done { Waiting } else { Thinking }),
            "plan" => self.mark(Planning),
            "contextCompaction" => self.mark(Compacting),
            "commandExecution"
            | "fileChange"
            | "webSearch"
            | "mcpToolCall"
            | "dynamicToolCall"
            | "collabAgentToolCall"
                if done =>
            {
                self.mark(
                    if item["status"] == "failed"
                        || item["exitCode"].as_i64().is_some_and(|n| n != 0)
                    {
                        ToolFailed
                    } else {
                        Waiting
                    },
                );
            }
            "commandExecution" => self.record(codex_command(item), true, None),
            "fileChange" => self.tool("edit"),
            "webSearch" => self.tool("websearch"),
            "mcpToolCall" | "dynamicToolCall" => {
                self.tool(item["tool"].as_str().unwrap_or_default())
            }
            "collabAgentToolCall" => self.tool("subagent"),
            _ => (),
        }
    }
    pub(super) fn cli(&self, p: Provider, kind: &str, v: &Value) {
        use Step::*;
        if matches!(
            kind,
            "result"
                | "assistant"
                | "rate_limit_event"
                | "error"
                | "turn.failed"
                | "turn.completed"
        ) {
            self.usage(p, kind, v);
        }
        match (p, kind) {
            (Provider::Codex, "turn.started") | (Provider::Antigravity, "init") => {
                self.mark(Waiting)
            }
            (Provider::Codex, "error")
                if v["message"]
                    .as_str()
                    .is_some_and(|s| s.starts_with("Reconnecting...")) =>
            {
                self.mark(Retrying)
            }
            (Provider::Codex, "item.started") => {
                let item = &v["item"];
                match item["type"].as_str().unwrap_or_default() {
                    "reasoning" => self.mark(Thinking),
                    "agent_message" => self.mark(Writing),
                    "todo_list" => self.mark(Planning),
                    "command_execution" => self.record(codex_command(item), true, None),
                    "file_change" => self.tool("edit"),
                    "web_search" => self.tool("websearch"),
                    "mcp_tool_call" | "dynamic_tool_call" => {
                        self.tool(item["tool"].as_str().unwrap_or_default())
                    }
                    "collab_tool_call" => self.tool("subagent"),
                    _ => (),
                }
            }
            (Provider::Codex, "item.completed") => match v["item"]["type"].as_str() {
                Some("agent_message") => self.mark(Writing),
                Some("reasoning") => self.mark(Waiting),
                Some(
                    "command_execution" | "file_change" | "mcp_tool_call" | "dynamic_tool_call"
                    | "web_search" | "collab_tool_call",
                ) => {
                    let item = &v["item"];
                    if item["status"] == "failed"
                        || item["exit_code"].as_i64().is_some_and(|n| n != 0)
                    {
                        self.mark(ToolFailed)
                    } else {
                        self.mark(Waiting)
                    }
                }
                _ => (),
            },
            (Provider::Claude, "system") if v["subtype"] == "init" => self.mark(Waiting),
            (Provider::Claude, "assistant" | "user") => {
                if let Some(parts) = v["message"]["content"].as_array() {
                    for part in parts {
                        match part["type"].as_str() {
                            Some("text") if kind == "assistant" => self.mark(Writing),
                            Some("thinking" | "redacted_thinking") => self.mark(Thinking),
                            Some("tool_use" | "server_tool_use") => {
                                let name = part["name"].as_str().unwrap_or_default();
                                if name == "Bash" {
                                    self.record(shell(&part["input"]["command"]), true, None)
                                } else {
                                    self.tool(name)
                                }
                            }
                            Some("tool_result") => self.mark(if part["is_error"] == true {
                                ToolFailed
                            } else {
                                Waiting
                            }),
                            _ => (),
                        }
                    }
                }
            }
            (Provider::Antigravity, "step_update") => {
                let s = &v["step_update"];
                let kind = s["step_type"].as_str().unwrap_or_default();
                match kind {
                    "thinking" | "reasoning" => self.mark(Thinking),
                    "agent_response" if s["text_delta"].as_str().is_some_and(|a| !a.is_empty()) => {
                        self.mark(Writing)
                    }
                    "ask_permission" => self.mark(Permission),
                    other => {
                        let name = s["tool_name"]
                            .as_str()
                            .or_else(|| s["tool_call"]["name"].as_str())
                            .unwrap_or(other);
                        let step = classify(name);
                        if step != Tool || matches!(other, "tool_call" | "tool_use") {
                            self.record(step, true, s["step_index"].as_u64());
                            if s["state"] == "ERROR" {
                                self.mark(ToolFailed)
                            }
                        }
                    }
                }
            }
            _ => (),
        }
    }
}

fn classify(name: &str) -> Step {
    use Step::*;
    match name {
        "read" | "Read" | "view_file" | "view_file_outline" | "list_dir" | "list" => Reading,
        "glob" | "grep" | "Grep" | "Glob" | "find_by_name" | "grep_search" | "search" | "lsp" => {
            Searching
        }
        "websearch" | "webfetch" | "WebSearch" | "WebFetch" | "search_web" | "read_url_content" => {
            Browsing
        }
        "edit"
        | "write"
        | "apply_patch"
        | "Edit"
        | "Write"
        | "MultiEdit"
        | "NotebookEdit"
        | "write_to_file"
        | "replace_file_content"
        | "multi_replace_file_content" => Editing,
        "shell" | "bash" | "Bash" | "run_command" | "execute" => Command,
        "plan" | "TodoWrite" | "todowrite" | "EnterPlanMode" | "task_boundary" => Planning,
        "task" | "Task" | "Agent" | "subagent" => Delegating,
        _ => Tool,
    }
}
fn codex_command(item: &Value) -> Step {
    // Prefer Codex's structured signal. The shell fallback covers older
    // providers and commands that Codex itself classifies as unknown.
    match item["commandActions"][0]["type"].as_str() {
        Some("read" | "listFiles") => Step::Reading,
        Some("search") => Step::Searching,
        _ => shell(&item["command"]),
    }
}

fn shell(command: &Value) -> Step {
    use Step::*;
    // Recognize common wrappers including Windows PowerShell. Discard paths,
    // arguments and output before recording the event.
    let raw = command.as_str().unwrap_or_default();
    let prefix = &raw[..raw.floor_char_boundary(raw.len().min(1024))];
    let lower = prefix.to_ascii_lowercase();
    let cmd = [" -command ", " -lc ", " -c ", " /c "]
        .iter()
        .filter_map(|flag| lower.split_once(flag).map(|(_, cmd)| cmd))
        .max_by_key(|cmd| cmd.len())
        .unwrap_or(&lower);
    let mut words = cmd
        .trim_start()
        .trim_start_matches(['&', ' '])
        .split_ascii_whitespace()
        .map(|v| v.trim_matches(['\'', '"']));
    let exe = words
        .next()
        .unwrap_or_default()
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default();
    match (exe.strip_suffix(".exe").unwrap_or(exe), words.next()) {
        ("cargo" | "go" | "npm" | "pnpm" | "yarn" | "bun" | "deno" | "dotnet", Some("test"))
        | ("pytest" | "vitest" | "jest" | "invoke-pester", _) => Testing,
        ("rg" | "grep" | "find" | "fd" | "select-string" | "sls" | "findstr", _) => Searching,
        (
            "cat" | "head" | "tail" | "ls" | "get-content" | "gc" | "get-childitem" | "gci" | "dir"
            | "type",
            _,
        ) => Reading,
        ("set-content" | "add-content" | "out-file" | "apply_patch", _) => Editing,
        _ => Command,
    }
}

#[cfg(test)]
mod tests {
    use super::{Provider::*, Step::*, *};
    use serde_json::json;
    fn last(a: &Activity) -> Step {
        a.snapshot().current().step
    }

    #[test]
    fn codex_tracks_commands_without_retaining_the_command_or_output() {
        let a = Activity::default();
        a.cli(Codex, "turn.started", &Value::Null);
        assert_eq!(last(&a), Waiting);
        a.cli(
            Codex,
            "item.started",
            &json!({"item":{"type":"reasoning","text":"hidden"}}),
        );
        assert_eq!(last(&a), Thinking);
        a.cli(
            Codex,
            "item.completed",
            &json!({"item":{"type":"reasoning"}}),
        );
        assert_eq!(last(&a), Waiting);
        a.codex_item(&Value::Null, "reasoning", false);
        assert_eq!(last(&a), Thinking);
        a.codex_item(&Value::Null, "reasoning", true);
        assert_eq!(last(&a), Waiting);
        for (command, expected) in [
            ("/bin/bash -lc 'cargo test --locked'", Testing),
            ("rg -n key", Searching),
            ("cat src/main.rs", Reading),
            ("my_command token", Command),
        ] {
            a.cli(
                Codex,
                "item.started",
                &json!({"item":{"type":"command_execution","command":command}}),
            );
            assert_eq!(last(&a), expected);
        }
        a.cli(Codex,"item.completed",&json!({"item":{"type":"command_execution","exit_code":1,"aggregated_output":"private"}}));
        assert_eq!(last(&a), ToolFailed);
        a.cli(Codex, "error", &json!({"message":"Reconnecting... 2/5"}));
        assert_eq!(last(&a), Retrying);
        assert_eq!(a.snapshot().tools, 4);
    }
    #[test]
    fn windows_and_structured_actions_collapse_across_waits() {
        let a = Activity::default();
        for cmd in [
            r#"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe -Command "Get-Content src\main.rs""#,
            "pwsh -NoProfile -Command 'Get-ChildItem src'",
            "cmd.exe /D /C dir",
        ] {
            let item = json!({"command":cmd});
            a.codex_item(&item, "commandExecution", false);
            assert_eq!(last(&a), Reading);
            a.codex_item(&item, "commandExecution", true);
            assert_eq!(last(&a), Waiting);
        }
        let t = a.snapshot();
        assert_eq!(t.tools, 3);
        assert_eq!(t.entries()[1].repeats, 3);
        assert_eq!(t.entries().len(), 3);
        assert_eq!(shell(&json!("pwsh -Command 'rg.exe main'")), Searching);
        assert_eq!(shell(&json!("pwsh -Command 'cargo test'")), Testing);
        assert_eq!(
            codex_command(&json!({"commandActions":[{"type":"search"}]})),
            Searching
        );
        assert_eq!(
            codex_command(&json!({"commandActions":[{"type":"listFiles"}]})),
            Reading
        );
        assert_eq!(
            codex_command(
                &json!({"commandActions":[{"type":"unknown"}],"command":"Get-Content text"})
            ),
            Reading
        );
    }
    #[test]
    fn claude_and_antigravity_use_reported_phases_and_deduplicate() {
        let a = Activity::default();
        a.cli(Claude,"assistant",&json!({"message":{"content":[{"type":"redacted_thinking","data":"secret"},{"type":"tool_use","name":"Read"},{"type":"tool_use","name":"Read"}]}}));
        let trail = a.snapshot();
        assert_eq!(trail.entries()[1].step, Thinking);
        assert_eq!(trail.tools, 2);
        assert_eq!(trail.current().repeats, 2);
        a.cli(
            Claude,
            "user",
            &json!({"message":{"content":[{"type":"tool_result","is_error":true}]}}),
        );
        assert_eq!(last(&a), ToolFailed);
        for state in ["RUNNING", "DONE"] {
            a.cli(
                Antigravity,
                "step_update",
                &json!({"step_update":{"step_type":"write_to_file","step_index":3,"state":state}}),
            );
        }
        assert_eq!(last(&a), Editing);
        assert_eq!(a.snapshot().tools, 3);
        a.cli(
            Antigravity,
            "step_update",
            &json!({"step_update":{"step_type":"agent_response","text_delta":"done"}}),
        );
        assert_eq!(last(&a), Writing);
    }
    #[test]
    fn snapshots_keep_the_latest_steps_in_order_and_do_not_change_after_repaint() {
        let a = Activity::default();
        let before = a.snapshot();
        let steps = [
            Thinking, Reading, Writing, Searching, Testing, Waiting, Editing,
        ];
        for step in steps {
            a.mark(step);
        }
        a.tool("write");
        let after = a.snapshot();
        assert_eq!(before.entries().len(), 1);
        assert_eq!(before.current().step, Preparing);
        assert!(after.entries().iter().map(|e| e.step).eq(steps));
        assert_eq!(after.current().repeats, 2);
        assert_eq!(after.tools, 1);
    }

    #[test]
    fn burst_is_bounded_and_late_events_cannot_revive_a_stopped_turn() {
        let a = Activity::default();
        for _ in 0..10_000 {
            a.tool("glob");
            a.tool("untrusted dynamic label");
            a.mark(Thinking);
        }
        assert_eq!(a.depth(), CAPACITY);
        assert_eq!(a.snapshot().tools, 20_000);
        a.mark(Stopping);
        a.mark(Writing);
        assert_eq!(last(&a), Stopping);
        a.mark(Stopped);
        a.tool("read");
        a.mark(Complete);
        let trail = a.snapshot();
        assert_eq!(trail.tools, 20_000);
        assert_eq!(last(&a), Stopped);
        assert!(trail.end.is_some());
        assert!(trail.entries().iter().map(|e| e.at).is_sorted());
        assert_eq!(last(&Activity::default()), Preparing);
    }
}
