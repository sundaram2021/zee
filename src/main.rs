#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod codex_bin;
mod github;
mod harness;
mod process;
mod profile;
#[cfg(test)]
mod tests;
mod ui;
mod workspace;

fn main() {
    if let Err(e) = ui::run() {
        eprintln!("{e:#}");
        fltk::dialog::alert_default(&format!("{e:#}"));
    }
}
