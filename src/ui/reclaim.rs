use super::Ui;
use fltk::{app, prelude::WindowExt};
use std::{
    ffi::c_void,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

const QUIET: Duration = Duration::from_secs(30);
static ACTIVITY: AtomicBool = AtomicBool::new(false);

// Native events include input consumed by child widgets, but not Zee's
// four-second sync timer. Never consume or retain the event.
unsafe extern "C" fn observe(_: *mut c_void, _: *mut c_void) -> i32 {
    ACTIVITY.store(true, Ordering::Relaxed);
    0
}

pub(super) struct Reclaim {
    since: Option<Instant>,
}

impl Reclaim {
    pub(super) fn new() -> Self {
        // SAFETY: process-lifetime callback, no borrowed data, UI thread only.
        unsafe { app::add_system_handler(Some(observe), std::ptr::null_mut()) };
        Self { since: None }
    }

    pub(super) fn delay(&mut self, u: &mut Ui) -> Option<Duration> {
        if !(u.editor.trim_pending || u.startup_trim)
            || u.busy
            || u.stop.is_some()
            || !u.win.shown()
        {
            self.since = None;
            return None;
        }
        if ACTIVITY.swap(false, Ordering::Relaxed) {
            self.since = None;
        }
        // Large work supersedes the existing one-shot startup reclamation.
        let quiet = if u.editor.trim_pending {
            QUIET
        } else {
            Duration::from_secs(1)
        };
        let elapsed = self.since.get_or_insert_with(Instant::now).elapsed();
        if elapsed < quiet {
            return Some(quiet - elapsed);
        }
        self.since = None;
        if !app::ready() {
            u.editor.trim_pending = false;
            u.startup_trim = false;
            // SAFETY: glibc releases only unused pages; no pointers are passed.
            unsafe { libc::malloc_trim(0) };
        }
        None
    }
}
