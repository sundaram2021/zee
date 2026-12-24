//! Per-reply measurements. Never use cumulative billing totals as context.
use super::{Provider, Value};
use serde::{Deserialize, Serialize};

// Only turn measurements and the selected model belong in the journal. Account state and
// errors expire with the live turn.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Counts {
    // Empty means provider default; absent means an older reply didn't record it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    input: Option<u64>,
    context: Option<u64>,
    window: Option<u64>,
    output: Option<u64>,
}

impl Counts {
    pub fn reading(&self) -> Usage {
        Usage {
            input: self.input,
            context: self.context,
            window: self.window,
            output: self.output,
            ..Usage::default()
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    has_opencode_step: bool,
    input: Option<u64>,
    context: Option<u64>,
    window: Option<u64>,
    output: Option<u64>,
    primary: Option<Rate>,
    secondary: Option<Rate>,
    limit: Option<&'static str>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Rate {
    used: u8,
    minutes: Option<u64>,
    reset: Option<u64>,
}

impl Rate {
    fn read(v: &Value) -> Option<Self> {
        let used = v["usedPercent"].as_u64().filter(|&n| n <= 100)?;
        Some(Self {
            used: used as u8,
            reset: v["resetsAt"].as_u64().filter(|&n| n > 0),
            minutes: v["windowDurationMins"].as_u64().filter(|&m| m > 0),
        })
    }

    fn label(self, fallback: &str) -> String {
        let used = self.used;
        match self.minutes {
            Some(m) if m % 1440 == 0 => format!("{}d used {used}%", m / 1440),
            Some(m) if m % 60 == 0 => format!("{}h used {used}%", m / 60),
            Some(m) => format!("{m}m used {used}%"),
            None => format!("{fallback} used {used}%"),
        }
    }
}

impl Usage {
    pub(super) fn counts(self) -> Option<Counts> {
        let window = self.window.filter(|&w| w > 0);
        (self.input.is_some()
            || self.context.is_some()
            || window.is_some()
            || self.output.is_some())
        .then_some(Counts {
            model: None,
            input: self.input,
            context: self.context,
            window,
            output: self.output,
        })
    }

    pub(super) fn update(&mut self, provider: Provider, kind: &str, v: &Value) {
        use Provider::*;
        let error = if provider == Provider::Antigravity && kind == "result" {
            &v["result"]["error"]
        } else {
            &v["error"]
        };
        let limit = [
            &error["codexErrorInfo"],
            &error["code"],
            &error["type"],
            &error["name"],
            &error["status"],
            &error["data"]["code"],
            error,
        ]
        .into_iter()
        .filter_map(Value::as_str)
        .find_map(|code| match code {
            "context_length_exceeded" | "contextWindowExceeded" | "ContextOverflowError" => {
                Some("Context full")
            }
            "usageLimitExceeded" | "insufficient_quota" | "quota_exceeded" => {
                Some("Quota exhausted")
            }
            "rate_limit_error" | "rate_limit" | "rate_limit_exceeded" | "rateLimitExceeded" => {
                Some("Rate limited")
            }
            "RESOURCE_EXHAUSTED" => Some("Resource exhausted"),
            _ => None,
        });
        if let Some(label) = limit {
            self.limit = Some(label);
        } else if error["data"]["statusCode"] == 429
            || error["statusCode"] == 429
            || error["code"] == 429
        {
            self.limit = Some("Rate limited");
        }
        match (provider, kind) {
            (Codex, "thread/tokenUsage/updated") if v["tokenUsage"]["last"].is_object() => {
                let usage = &v["tokenUsage"];
                self.input = usage["last"]["inputTokens"].as_u64();
                self.context = usage["last"]["totalTokens"].as_u64();
                self.window = usage["modelContextWindow"].as_u64();
                self.output = usage["last"]["outputTokens"].as_u64();
            }
            (Codex, "turn.completed") => {
                self.input = v["usage"]["input_tokens"].as_u64();
                self.output = v["usage"]["output_tokens"].as_u64();
            }
            (Codex, "account/rateLimits/updated") => {
                self.primary = Rate::read(&v["rateLimits"]["primary"]);
                self.secondary = Rate::read(&v["rateLimits"]["secondary"]);
            }
            (Claude, "assistant") if v["message"]["usage"].is_object() => {
                let u = &v["message"]["usage"];
                self.context = u["input_tokens"].as_u64().and_then(|n| {
                    n.checked_add(u["cache_read_input_tokens"].as_u64().unwrap_or(0))?
                        .checked_add(u["cache_creation_input_tokens"].as_u64().unwrap_or(0))
                });
            }
            (Claude, "result") => {
                self.input = v["usage"]["input_tokens"].as_u64();
                self.output = v["usage"]["output_tokens"].as_u64();
                if let Some(models) = v["modelUsage"].as_object()
                    && models.len() == 1
                {
                    self.window = models.values().next().unwrap()["contextWindow"].as_u64();
                }
                if v["stop_reason"] == "max_tokens" {
                    self.limit = Some("Output cap reached");
                } else if v["stop_reason"] == "model_context_window_exceeded" {
                    self.limit = Some("Context full");
                }
            }
            (Claude, "rate_limit_event") => {
                self.limit = match v["rate_limit_info"]["status"].as_str() {
                    Some("rejected") => Some("Rate limited"),
                    Some("allowed_warning") => Some("Rate warning"),
                    Some("allowed") => Some("Rate OK"),
                    _ => self.limit,
                };
            }
            (Antigravity, "result") => {
                let r = &v["result"];
                self.context = r["usageMetadata"]["promptTokenCount"].as_u64();
                self.input = self.context;
                self.output = r["usageMetadata"]["candidatesTokenCount"].as_u64();
                self.window = r["contextWindow"].as_u64();
                if r["status"] == "RESOURCE_EXHAUSTED" {
                    self.limit = Some("Resource exhausted");
                }
            }
            (OpenCode, "session.step.ended") => {
                // Each step reports its own counts. An incomplete sum is not a turn total.
                let add = |previous: Option<u64>, key: &str| {
                    let n = v["tokens"][key].as_u64()?;
                    if self.has_opencode_step {
                        previous?.checked_add(n)
                    } else {
                        Some(n)
                    }
                };
                self.input = add(self.input, "input");
                self.output = add(self.output, "output");
                self.has_opencode_step = true;
            }
            (OpenCode, "session.execution.succeeded") => {
                // v2.6.6 sends only a session ID here. Prefer explicit final counts if present.
                self.input = v["tokens"]["input"].as_u64().or(self.input);
                self.output = v["tokens"]["output"].as_u64().or(self.output);
                self.context = v["context"]["used"].as_u64();
                self.window = v["context"]["limit"].as_u64();
            }
            _ => {}
        }
    }

    pub fn context_percent(self) -> Option<u8> {
        let window = self.window.filter(|&n| n > 0)?;
        let used = self.context?.min(window);
        Some((100 * u128::from(used) / u128::from(window)) as u8)
    }

    pub fn has_counts(self) -> bool {
        self.context.is_some()
            || self.input.is_some()
            || self.output.is_some()
            || self.window.is_some_and(|n| n > 0)
    }

    pub fn alert(self) -> Option<&'static str> {
        self.limit.filter(|s| *s != "Rate OK")
    }

    pub fn compact(self) -> String {
        let mut labels = Vec::new();
        if let Some(n) = self.output {
            labels.push(format!("{} output tokens", grouped(n)));
        }
        if let Some(percent) = self.context_percent() {
            labels.push(format!("Context {percent}%"));
        } else if let Some(n) = self.context {
            labels.push(format!("{} context tokens", grouped(n)));
        } else if let Some(n) = self.window.filter(|n| *n > 0) {
            labels.push(format!("{} token window", grouped(n)));
        }
        if labels.is_empty()
            && let Some(n) = self.input
        {
            labels.push(format!("{} input tokens", grouped(n)));
        }
        labels.join("   ·   ")
    }

    pub fn breakdown(self) -> String {
        let mut labels = Vec::new();
        match (self.context, self.window.filter(|n| *n > 0)) {
            (Some(n), Some(w)) => {
                labels.push(format!("{} of {} context tokens", grouped(n), grouped(w)))
            }
            (Some(n), None) => labels.push(format!("{} context tokens", grouped(n))),
            (None, Some(w)) => labels.push(format!("{} token window", grouped(w))),
            _ => {}
        }
        if let Some(n) = self.input {
            labels.push(format!("{} input", grouped(n)));
        }
        if let Some(n) = self.output {
            labels.push(format!("{} output", grouped(n)));
        }
        labels.join("   ·   ")
    }

    pub fn limits(self) -> Option<Limits> {
        let label = self
            .limit
            .filter(|s| !matches!(*s, "Output cap reached" | "Context full"));
        (self.primary.is_some() || self.secondary.is_some() || label.is_some()).then_some(Limits {
            primary: self.primary,
            secondary: self.secondary,
            label,
        })
    }
}

fn grouped(n: u64) -> String {
    let mut digits = n.to_string();
    let mut i = digits.len();
    while i > 3 {
        i -= 3;
        digits.insert(i, ',');
    }
    digits
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    primary: Option<Rate>,
    secondary: Option<Rate>,
    label: Option<&'static str>,
}
impl Limits {
    pub fn brief(self) -> String {
        if let Some(label) = self.label {
            return label.into();
        }
        self.primary
            .into_iter()
            .chain(self.secondary)
            .max_by_key(|r| r.used)
            .map(|r| format!("{}% used", r.used))
            .unwrap_or_default()
    }
    pub fn details(self) -> String {
        let mut rows = Vec::new();
        if let Some(label) = self.label {
            rows.push(label.into());
        }
        for (name, rate) in [("Primary", self.primary), ("Secondary", self.secondary)] {
            if let Some(r) = rate {
                let mut text = r.label(name);
                if let Some(epoch) = r.reset {
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_secs();
                    if epoch > now {
                        text.push_str(&format!(" · resets in {} min", (epoch - now).div_ceil(60)));
                    } else {
                        text.push_str(" · reset time passed");
                    }
                }
                rows.push(text);
            }
        }
        rows.join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::{Provider::*, *};
    use serde_json::json;
    #[test]
    fn opencode_step_counts_are_per_turn_not_context() {
        let mut u = Usage::default();
        for input in [485, 528] {
            u.update(
                OpenCode,
                "session.step.ended",
                &json!({"tokens":{"input":input,"output":19}}),
            );
        }
        u.update(
            OpenCode,
            "session.execution.succeeded",
            &json!({"sessionID":"ses_local"}),
        );
        assert_eq!(u.compact(), "38 output tokens");
        assert_eq!(u.breakdown(), "1,013 input   ·   38 output");
        assert_eq!(u.context_percent(), None);
        u.update(
            OpenCode,
            "session.step.ended",
            &json!({"tokens":{"input":u64::MAX}}),
        );
        u.update(
            OpenCode,
            "session.step.ended",
            &json!({"tokens":{"input":3,"output":2}}),
        );
        assert!(!u.has_counts());
        u.update(
            OpenCode,
            "session.execution.succeeded",
            &json!({"tokens":{"output":41}}),
        );
        assert_eq!(u.compact(), "41 output tokens");
    }
    #[test]
    fn structured_limits_survive_generic_codes_and_missing_measurements() {
        for (p, kind, event, label) in [
            (
                Codex,
                "error",
                json!({"error":{"code":"generic","codexErrorInfo":"usageLimitExceeded"}}),
                "Quota exhausted",
            ),
            (
                Claude,
                "result",
                json!({"stop_reason":"model_context_window_exceeded"}),
                "Context full",
            ),
            (
                OpenCode,
                "session.execution.failed",
                json!({"error":{"name":"APIError","data":{"statusCode":429}}}),
                "Rate limited",
            ),
            (
                Antigravity,
                "result",
                json!({"result":{"error":{"code":429,"status":"RESOURCE_EXHAUSTED"}}}),
                "Resource exhausted",
            ),
        ] {
            let mut u = Usage::default();
            u.update(p, kind, &event);
            assert_eq!(u.alert(), Some(label));
        }
        let mut u = Usage::default();
        u.update(
            Claude,
            "assistant",
            &json!({"message":{"usage":{"input_tokens":20}}}),
        );
        u.update(Claude, "assistant", &json!({"message":{"content":[]}}));
        assert_eq!(u.context, Some(20));
        u.update(
            Codex,
            "thread/tokenUsage/updated",
            &json!({"tokenUsage":{"last":{"totalTokens":5,"outputTokens":0}}}),
        );
        u.update(
            Codex,
            "thread/tokenUsage/updated",
            &json!({"tokenUsage":null}),
        );
        assert_eq!(u.context, Some(5));
        assert_eq!(u.output, Some(0));
    }
    #[test]
    fn compact_turn_and_account_limits_are_separate() {
        let mut u = Usage::default();
        assert!(u.compact().is_empty());
        assert!(u.limits().is_none());
        u.update(Codex,"thread/tokenUsage/updated",&json!({"tokenUsage":{"last":{"totalTokens":5312,"outputTokens":186,"inputTokens":5126},"modelContextWindow":32000}}));
        u.update(
            Codex,
            "account/rateLimits/updated",
            &json!({"rateLimits":{"primary":{"usedPercent":28,"windowDurationMins":300}}}),
        );
        assert_eq!(u.compact(), "186 output tokens   ·   Context 16%");
        assert_eq!(
            u.breakdown(),
            "5,312 of 32,000 context tokens   ·   5,126 input   ·   186 output"
        );
        assert_eq!(u.limits().unwrap().details(), "5h used 28%");
        let restored = u.counts().unwrap().reading();
        assert_eq!(restored.breakdown(), u.breakdown());
        assert!(restored.limits().is_none());
    }

    #[test]
    fn context_meter_requires_a_window_and_never_rounds_up_to_full() {
        let mut u = Usage::default();
        assert_eq!(u.context_percent(), None);
        u.context = Some(u64::MAX - 1);
        u.window = Some(0);
        assert_eq!(u.context_percent(), None);
        u.window = Some(u64::MAX);
        assert_eq!(u.context_percent(), Some(99));
        u.window = Some(1);
        assert_eq!(u.context_percent(), Some(100));
        assert!(u.compact().contains("100%"));
    }
    #[test]
    fn rate_windows_come_only_from_the_report() {
        let mut u = Usage::default();
        u.update(
            Codex,
            "account/rateLimits/updated",
            &json!({"rateLimits":{
                "primary":{"usedPercent":0, "windowDurationMins":300},
                "secondary":{"usedPercent":93, "windowDurationMins":10080}
            }}),
        );
        assert_eq!(u.limits().unwrap().details(), "5h used 0%\n7d used 93%");
        u.update(
            Codex,
            "account/rateLimits/updated",
            &json!({"rateLimits":{
                "primary":{"usedPercent":12, "windowDurationMins":0},
                "secondary":{"usedPercent":101, "windowDurationMins":10080}
            }}),
        );
        assert_eq!(u.limits().unwrap().details(), "Primary used 12%");
        assert!(!u.limits().unwrap().details().contains("7d"));
        assert!(u.counts().is_none());
    }
    #[test]
    fn measurements_are_not_guesses() {
        for p in super::super::ALL {
            let mut u = Usage::default();
            u.update(p, "result", &json!({"text":"quota_exceeded"}));
            assert!(u.compact().is_empty() && u.limits().is_none());
            u.update(p, "error", &json!({"error":{"code":"quota_exceeded"}}));
            assert_eq!(u.alert(), Some("Quota exhausted"));
        }
        let mut u = Usage::default();
        u.update(Codex, "thread/tokenUsage/updated", &json!({"tokenUsage":{"last":{"totalTokens":42},"total":{"totalTokens":500},"modelContextWindow":100}}));
        assert!(u.breakdown().contains("42 of 100"));
        u.update(
            Codex,
            "account/rateLimits/updated",
            &json!({"rateLimits":{"secondary":{"usedPercent":100}}}),
        );
        assert_eq!(u.limits().unwrap().brief(), "100% used");
        let mut u = Usage::default();
        u.update(Claude,"assistant",&json!({"message":{"usage":{"input_tokens":4,"cache_read_input_tokens":10,"cache_creation_input_tokens":2}}}));
        u.update(Claude,"result",&json!({"usage":{"input_tokens":100,"output_tokens":7},"modelUsage":{"a":{"contextWindow":200}}}));
        assert_eq!(u.compact(), "7 output tokens   ·   Context 8%");
        u.update(
            Antigravity,
            "result",
            &json!({"result":{"usageMetadata":{"promptTokenCount":9}}}),
        );
        assert_eq!(u.context, Some(9));
        u.update(
            OpenCode,
            "session.execution.succeeded",
            &json!({"tokens":{"output":8}}),
        );
        assert_eq!(u.output, Some(8));
        assert_eq!(u.context, None);
    }
}
