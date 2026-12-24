//! Local suggestions, not an account entitlement check. No CLI or network probe.
use super::{Options, Provider, Value};
use std::{fs, io::Read, path::Path};

const MAX_BYTES: u64 = 1 << 20;
type Choices = Vec<(String, &'static str)>;

fn read(path: &Path) -> Option<Value> {
    let meta = path.symlink_metadata().ok()?;
    if !meta.is_file() || meta.len() > MAX_BYTES {
        return None;
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .ok()?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_BYTES {
        return None;
    }
    serde_json::from_slice(&bytes).ok()
}

fn collect(p: Provider, v: &Value, source: &'static str, rows: &mut Choices) {
    let mut add = |id: &str| {
        if rows.len() >= 512 || id.is_empty() || id.len() > 128 {
            return;
        }
        let opt = Options {
            model: id.into(),
            ..Options::default()
        };
        if opt.validate(p).is_ok() && !rows.iter().any(|(old, _)| old == id) {
            rows.push((opt.model, source));
        }
    };
    match p {
        Provider::Codex => {
            for m in v["models"].as_array().into_iter().flatten() {
                if m["visibility"] == "list"
                    && let Some(id) = m["slug"].as_str()
                {
                    add(id);
                }
            }
        }
        Provider::Claude => {
            if let Some(id) = v["model"].as_str() {
                add(id);
            }
            for id in v["availableModels"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                add(id);
            }
        }
        Provider::OpenCode => {
            if let Some(id) = v["model"].as_str() {
                add(id);
            }
            for (provider, config) in v["providers"].as_object().into_iter().flatten() {
                if provider.contains('/') || config["disabled"] == true {
                    continue;
                }
                for (id, model) in config["models"].as_object().into_iter().flatten() {
                    if model.is_object()
                        && model["disabled"] != true
                        && provider.len() + id.len() < 128
                    {
                        add(&format!("{provider}/{id}"));
                    }
                }
            }
        }
        Provider::Antigravity => {}
    }
}

pub fn suggestions(p: Provider, project: Option<&Path>) -> Choices {
    let mut rows = Vec::new();
    let mut load = |path: &Path, source| {
        if let Some(v) = read(path) {
            collect(p, &v, source, &mut rows);
        }
    };
    match p {
        Provider::Codex => {
            if let Ok(home) = crate::profile::codex_home() {
                load(&home.join("models_cache.json"), "Codex cache");
            }
        }
        Provider::Claude => {
            if let Some(dir) = std::env::var_os("CLAUDE_CONFIG_DIR")
                .filter(|s| !s.is_empty())
                .map(std::path::PathBuf::from)
                .or_else(|| dirs::home_dir().map(|d| d.join(".claude")))
            {
                load(&dir.join("settings.json"), "Claude settings");
            }
            for id in ["sonnet", "opus", "haiku"] {
                if !rows.iter().any(|(old, _)| old == id) {
                    rows.push((id.into(), "Alias"));
                }
            }
        }
        Provider::OpenCode => {
            if let Some(root) = project {
                load(&root.join("opencode.json"), "Project config");
            }
            if let Some(dir) = dirs::config_dir() {
                load(&dir.join("opencode/opencode.json"), "User config");
            }
        }
        Provider::Antigravity => {}
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_valid_local_ids_are_suggested() {
        let mut out = Vec::new();
        collect(
            Provider::Codex,
            &json!({"models":[
            {"slug":"visible","visibility":"list"},{"slug":"hidden","visibility":"hide"},
            {"slug":"--flag","visibility":"list"},{"slug":"unknown"}]}),
            "cache",
            &mut out,
        );
        collect(
            Provider::Claude,
            &json!({"model":"custom","availableModels":["custom","bad id",42]}),
            "settings",
            &mut out,
        );
        collect(
            Provider::OpenCode,
            &json!({"model":"missing-provider","providers":{
                "local":{"models":{"test":{},"off":{"disabled":true}},"settings":{"key":"private"}}
            }}),
            "config",
            &mut out,
        );
        assert_eq!(
            out,
            [
                ("visible".into(), "cache"),
                ("custom".into(), "settings"),
                ("local/test".into(), "config")
            ]
        );
        assert!(suggestions(Provider::Antigravity, None).is_empty());
    }

    #[test]
    fn unreadable_catalog_is_not_a_picker_error() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("models_cache.json");
        assert!(read(&f).is_none());
        fs::write(&f, "{").unwrap();
        assert!(read(&f).is_none());
        fs::write(&f, "{}").unwrap();
        assert!(read(&f).is_some());
        fs::File::options()
            .write(true)
            .open(&f)
            .unwrap()
            .set_len(MAX_BYTES + 1)
            .unwrap();
        assert!(read(&f).is_none());
    }
}
