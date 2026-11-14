use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tauri::{Manager, RunEvent, WebviewUrl, WebviewWindowBuilder};

const PREFERRED_PORT: u16 = 4123;
const FALLBACK_WS: &str = "ws://127.0.0.1:4123";
const WORKSPACE_MARKER: &str = "workspace.json";

struct Sidecar {
    child: Mutex<Option<Child>>,
    ws_url: Arc<Mutex<Option<String>>>,
    resources: std::path::PathBuf,
}

fn workspace_state_path() -> Option<std::path::PathBuf> {
    std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .ok()
        .map(|home| {
            std::path::PathBuf::from(home)
                .join(".zee")
                .join(WORKSPACE_MARKER)
        })
}

fn legacy_workspace_state_path() -> Option<std::path::PathBuf> {
    std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .ok()
        .map(|home| {
            std::path::PathBuf::from(home)
                .join(".orchestrator")
                .join(WORKSPACE_MARKER)
        })
}

fn saved_workspace() -> Option<String> {
    let path = workspace_state_path()
        .filter(|path| path.exists())
        .or_else(legacy_workspace_state_path)?;
    let raw = std::fs::read_to_string(path).ok()?;
    let last = serde_json::from_str::<serde_json::Value>(&raw)
        .ok()?
        .get("last")?
        .as_str()?
        .to_string();
    if last.is_empty() || !Path::new(&last).is_dir() {
        return None;
    }
    Some(last)
}

fn remember_workspace(workspace: &str) {
    let Some(path) = workspace_state_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let payload = serde_json::json!({ "last": workspace });
    let _ = std::fs::write(&path, serde_json::to_string(&payload).unwrap_or_default());
}

fn free_port() -> u16 {
    TcpListener::bind(("127.0.0.1", PREFERRED_PORT))
        .or_else(|_| TcpListener::bind(("127.0.0.1", 0)))
        .and_then(|listener| listener.local_addr())
        .map(|addr| addr.port())
        .unwrap_or(PREFERRED_PORT)
}

fn sidecar_command(resources: &Path) -> Command {
    if let Ok(entry) = std::env::var("ZEE_SIDECAR_ENTRY") {
        let mut cmd = Command::new("node");
        cmd.arg(entry);
        return cmd;
    }
    if cfg!(debug_assertions) {
        let manifest = env!("CARGO_MANIFEST_DIR");
        let mut cmd = Command::new("node");
        cmd.arg(format!(
            "{manifest}/../../../services/sidecar/dist/index.js"
        ));
        cmd
    } else {
        let dir = resources.join("resources");
        let mut cmd = Command::new(dir.join(if cfg!(windows) { "node.exe" } else { "node" }));
        cmd.arg(dir.join("sidecar.mjs"));
        cmd
    }
}

fn spawn_sidecar(
    workspace: &str,
    port: u16,
    ws_url: Arc<Mutex<Option<String>>>,
    resources: &Path,
) -> std::io::Result<Child> {
    let mut command = sidecar_command(resources);
    command.current_dir(workspace);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    command
        .env("ZEE_PORT", port.to_string())
        .env("ZEE_WORKSPACE", workspace)
        .env("ZEE_VERSION", env!("CARGO_PKG_VERSION"));
    if !cfg!(debug_assertions) {
        command.env("ZEE_UPDATER", "1");
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()?;

    if let Some(stdout) = child.stdout.take() {
        std::thread::spawn(move || {
            let reader = BufReader::new(stdout);
            for line in reader.lines().map_while(Result::ok) {
                if let Some(url) = line.strip_prefix("ZEE_WS=") {
                    if let Ok(mut guard) = ws_url.lock() {
                        *guard = Some(url.trim().to_string());
                    }
                }
                println!("[sidecar] {line}");
            }
        });
    }
    Ok(child)
}

fn kill_tree(child: &mut Child) {
    if let Some(stdin) = child.stdin.as_mut() {
        let _ = writeln!(stdin, "ZEE_SHUTDOWN");
        for _ in 0..30 {
            if matches!(child.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    #[cfg(windows)]
    {
        let pid = child.id().to_string();
        let _ = Command::new("taskkill")
            .args(["/PID", &pid, "/T", "/F"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(not(windows))]
    {
        let _ = child.kill();
    }
    let _ = child.wait();
}

fn wait_ready(child: &mut Child, ws_url: &Arc<Mutex<Option<String>>>) -> Result<String, String> {
    for _ in 0..600 {
        if let Ok(guard) = ws_url.lock() {
            if let Some(url) = guard.as_ref() {
                return Ok(url.clone());
            }
        }
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            return Err(format!("Zee's local service exited ({status}). Check that the runtime and workspace are available."));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err("Zee's local service did not become ready within 60 seconds.".into())
}

#[tauri::command]
async fn restart_sidecar(
    workspace: String,
    state: tauri::State<'_, Sidecar>,
) -> Result<String, String> {
    if !Path::new(&workspace).is_dir() {
        return Err("Choose an existing workspace folder.".into());
    }
    if let Ok(mut guard) = state.child.lock() {
        if let Some(mut child) = guard.take() {
            kill_tree(&mut child);
        }
    }
    if let Ok(mut url) = state.ws_url.lock() {
        *url = None;
    }
    let port = free_port();
    let mut child = spawn_sidecar(&workspace, port, state.ws_url.clone(), &state.resources)
        .map_err(|e| e.to_string())?;
    let ready = wait_ready(&mut child, &state.ws_url);
    if ready.is_err() {
        kill_tree(&mut child);
    }
    if let Ok(mut guard) = state.child.lock() {
        *guard = Some(child);
    }

    if ready.is_ok() {
        remember_workspace(&workspace);
    }
    ready
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let workspace = std::env::var("ZEE_WORKSPACE")
        .ok()
        .or_else(saved_workspace)
        .unwrap_or_else(|| {
            std::env::current_dir()
                .unwrap_or_default()
                .display()
                .to_string()
        });
    let port = free_port();
    let ws_url = Arc::new(Mutex::new(None));
    let setup_url = ws_url.clone();

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![restart_sidecar])
        .setup(move |app| {
            let resources = app.path().resource_dir()?;
            let mut child = spawn_sidecar(&workspace, port, setup_url.clone(), &resources).ok();
            let ready = match child.as_mut() {
                Some(child) => wait_ready(child, &setup_url),
                None => Err("Could not start Zee's local service. Reinstall Zee or check the development Node.js installation.".into()),
            };
            let error = ready.as_ref().err().cloned();
            let url = ready.unwrap_or_else(|_| format!("ws://127.0.0.1:{port}"));
            app.manage(Sidecar { child: Mutex::new(child), ws_url, resources });

            let script = format!(
                "window.__ZEE_WS__ = {}; window.__ZEE_STARTUP_ERROR__ = {};",
                serde_json::to_string(&url).unwrap_or_else(|_| format!("\"{FALLBACK_WS}\"")),
                serde_json::to_string(&error).unwrap_or_else(|_| "null".into())
            );

            WebviewWindowBuilder::new(app, "main", WebviewUrl::default())
                .title("Zee")
                .inner_size(1440.0, 900.0)
                .min_inner_size(960.0, 600.0)
                .decorations(false)
                .background_color(tauri::window::Color(10, 11, 14, 255))
                .initialization_script(script)
                .build()?;

            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app_handle, event| {
            if let RunEvent::ExitRequested { .. } | RunEvent::Exit = event {
                if let Some(state) = app_handle.try_state::<Sidecar>() {
                    if let Ok(mut guard) = state.child.lock() {
                        if let Some(mut child) = guard.take() {
                            kill_tree(&mut child);
                        }
                    }
                }
            }
        });
}
