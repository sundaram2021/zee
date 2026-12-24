//! Per-reply measurements. Never use cumulative billing totals as context.
use super::{Provider, Value};
use serde::{Deserialize, Serialize};

// Only these numeric measurements belong in the journal. Account state and
// errors expire with the live turn.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Counts {
    context: Option<u64>,
    window: Option<u64>,
    output: Option<u64>,
}

impl Counts {
    pub fn reading(self) -> Usage {
        Usage {
            context: self.context,
            window: self.window,
            output: self.output,
            ..Usage::default()
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    context: Option<u64>,
    window: Option<u64>,
    output: Option<u64>,
    primary: Option<u8>,
    secondary: Option<u8>,
    limit: Option<&'static str>,
}

impl Usage {
    pub(super) fn counts(self) -> Option<Counts> {
        let window = self.window.filter(|&w| w > 0);
        (self.context.is_some() || window.is_some() || self.output.is_some()).then_some(Counts {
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
                self.context = usage["last"]["totalTokens"].as_u64();
                self.window = usage["modelContextWindow"].as_u64();
                self.output = usage["last"]["outputTokens"].as_u64();
            }
            (Codex, "turn.completed") => {
                self.output = v["usage"]["output_tokens"].as_u64();
            }
            (Codex, "account/rateLimits/updated") => {
                let percent = |key: &str| {
                    v["rateLimits"][key]["usedPercent"]
                        .as_u64()
                        .filter(|&n| n <= 100)
                        .map(|n| n as u8)
                };
                self.primary = percent("primary");
                self.secondary = percent("secondary");
            }
            (Claude, "assistant") if v["message"]["usage"].is_object() => {
                let u = &v["message"]["usage"];
                self.context = u["input_tokens"].as_u64().and_then(|n| {
                    n.checked_add(u["cache_read_input_tokens"].as_u64().unwrap_or(0))?
                        .checked_add(u["cache_creation_input_tokens"].as_u64().unwrap_or(0))
                });
            }
            (Claude, "result") => {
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
                self.output = r["usageMetadata"]["candidatesTokenCount"].as_u64();
                self.window = r["contextWindow"].as_u64();
                if r["status"] == "RESOURCE_EXHAUSTED" {
                    self.limit = Some("Resource exhausted");
                }
            }
            (OpenCode, "session.execution.succeeded") => {
                self.output = v["tokens"]["output"].as_u64();
                self.context = v["context"]["used"].as_u64();
                self.window = v["context"]["limit"].as_u64();
            }
            _ => {}
        }
    }

    pub fn warning(self) -> bool {
        self.limit.is_some_and(|s| s != "Rate OK")
            || self.primary == Some(100)
            || self.secondary == Some(100)
            || matches!((self.context, self.window), (Some(n), Some(w)) if w > 0 && n >= w)
    }

    pub fn context_percent(self) -> Option<u8> {
        let window = self.window.filter(|&n| n > 0)?;
        let used = self.context?.min(window);
        Some((100 * u128::from(used) / u128::from(window)) as u8)
    }

    pub fn summary(self) -> String {
        if self == Self::default() {
            return "Token usage and limits unknown".into();
        }
        let rate = match (self.limit, self.primary, self.secondary) {
            (Some(label), _, _) => label.into(),
            (_, Some(a), Some(b)) => format!("Rate used {a}% / {b}%"),
            (_, Some(a), _) => format!("Primary used {a}%"),
            (_, _, Some(b)) => format!("Secondary used {b}%"),
            _ => "Limit unknown".into(),
        };
        format!("{}   ·   {rate}", self.tokens())
    }

    pub fn tokens(self) -> String {
        let number = |v: Option<u64>| v.map_or_else(|| "unknown".into(), |n| n.to_string());
        let window = self.window.filter(|&n| n > 0);
        let context = match (self.context, window) {
            (None, None) => "unknown".into(),
            (Some(n), Some(w)) => format!("{n} / {w} ({}%)", self.context_percent().unwrap()),
            (used, limit) => format!("{} / {}", number(used), number(limit)),
        };
        let output = self
            .output
            .map_or_else(|| "unknown".into(), |n| format!("{n} tokens"));
        format!("Context {context}   ·   Output {output}")
    }
}

#[cfg(test)]
mod tests {
    use super::{Provider::*, *};
    use serde_json::json;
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
            assert!(u.warning());
            assert!(u.summary().contains(label));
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
        assert!(u.warning());
    }
    #[test]
    fn measurements_are_not_guesses() {
        for p in super::super::ALL {
            let mut u = Usage::default();
            u.update(p, "result", &json!({"text":"quota_exceeded"}));
            assert_eq!(u.summary(), "Token usage and limits unknown");
            u.update(p, "error", &json!({"error":{"code":"quota_exceeded"}}));
            assert!(u.warning());
        }
        let mut u = Usage::default();
        u.update(Codex, "thread/tokenUsage/updated", &json!({"tokenUsage":{"last":{"totalTokens":42},"total":{"totalTokens":500},"modelContextWindow":100}}));
        assert!(u.summary().contains("42 / 100"));
        u.update(
            Codex,
            "account/rateLimits/updated",
            &json!({"rateLimits":{"secondary":{"usedPercent":100}}}),
        );
        assert!(u.warning());
        let mut u = Usage::default();
        u.update(Claude,"assistant",&json!({"message":{"usage":{"input_tokens":4,"cache_read_input_tokens":10,"cache_creation_input_tokens":2}}}));
        u.update(Claude,"result",&json!({"usage":{"input_tokens":100,"output_tokens":7},"modelUsage":{"a":{"contextWindow":200}}}));
        assert!(u.summary().contains("16 / 200 (8%)   ·   Output 7 tokens"));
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
