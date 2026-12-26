#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod apply_update;
mod codex_bin;
mod github;
mod harness;
mod process;
mod profile;
pub mod release;
#[cfg(test)]
mod tests;
mod ui;
mod updater;
mod workspace;

fn main() {
    if apply_update::early_startup() {
        return;
    }
    if let Err(e) = ui::run() {
        eprintln!("{e:#}");
        ui::startup_error(&format!("{e:#}"));
    }
}
