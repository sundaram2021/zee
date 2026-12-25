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
        let large = u.editor.trim_pending || u.chat_trim;
        if !(large || u.startup_trim) || u.busy || u.stop.is_some() || !u.win.shown() {
            self.since = None;
            return None;
        }
        if ACTIVITY.swap(false, Ordering::Relaxed) {
            self.since = None;
        }
        // Large work supersedes the existing one-shot startup reclamation.
        let quiet = if large { QUIET } else { Duration::from_secs(1) };
        let elapsed = self.since.get_or_insert_with(Instant::now).elapsed();
        if elapsed < quiet {
            return Some(quiet - elapsed);
        }
        self.since = None;
        if !app::ready() {
            u.editor.trim_pending = false;
            u.chat_trim = false;
            u.startup_trim = false;
            // SAFETY: glibc releases only unused pages; no pointers are passed.
            unsafe { libc::malloc_trim(0) };
        }
        None
    }
}

#[cfg(test)]
#[expect(
    clippy::derivable_impls,
    reason = "defaults only for this test fixture"
)]
mod tests {
    use super::super::*;

    impl Default for Page {
        fn default() -> Self {
            Self::Setup
        }
    }
    impl Default for Provider {
        fn default() -> Self {
            Self::Codex
        }
    }
    impl Default for Account {
        fn default() -> Self {
            Self::Unchecked
        }
    }

    #[test]
    fn chat_selection_and_first_send() -> Result<()> {
        // Keep FLTK and its shared task channel on one test thread.
        draft_undo_follows_chat_boundaries()?;
        only_leaving_a_large_transcript_arms_chat_trim()?;
        failed_active_save_preserves_first_prompt()?;
        retry_after_history_repair_remembers_selection()
    }

    fn draft_undo_follows_chat_boundaries() -> Result<()> {
        let (_temp, repo) = crate::tests::fixture()?;
        let chat = repo.create("existing", Provider::Codex)?;
        let mut u = Ui {
            chats: vec![chat.into()],
            repo: Some(repo),
            ..Default::default()
        };
        u.win.end();
        let original = "你好".repeat(4096);
        u.draft.append(&original);
        u.draft.replace(0, u.draft.length(), "replacement");
        u.select_preserving_draft(Some(0))?;
        u.draft.undo()?;
        assert_eq!(u.draft.text(), original);
        u.draft.redo()?;
        assert_eq!(u.draft.text(), "replacement");
        u.select(None)?;
        assert_eq!(u.draft.length(), 0);
        assert!(!u.draft.get_can_undo() && !u.draft.can_redo());
        u.draft.append("fresh");
        u.draft.undo()?;
        assert_eq!(u.draft.length(), 0);
        assert!(!u.draft.get_can_undo());
        Ok(())
    }

    fn retry_after_history_repair_remembers_selection() -> Result<()> {
        use std::fs;
        let (_temp, repo) = crate::tests::fixture()?;
        let old = repo.create("old", Provider::Codex)?;
        let next = repo.create("next", Provider::Claude)?;
        let log = repo.log(&next);
        let active = repo.data.join("active.json");
        let mut u = Ui {
            repo: Some(repo.clone()),
            chats: vec![old.into(), next.into()],
            page: Page::Chat,
            ..Default::default()
        };
        u.win.end();
        u.select(Some(0))?;
        let saved = fs::read(&active)?;
        fs::write(&log, "damaged\n")?;
        assert!(u.select(Some(1)).is_err());
        assert_eq!(fs::read(&active)?, saved);
        u.draft.set_text("unsent");
        fs::write(&log, "")?;
        fs::remove_file(&active)?;
        fs::create_dir(&active)?;
        assert!(u.reselect_chat().is_err());
        fs::remove_dir(&active)?;
        fs::write(&active, saved)?;
        u.line("Status", "keep this view");
        let len = u.activity.len();
        u.redraw = true;
        u.reselect_chat()?;
        assert_eq!(repo.initial_chat(&u.chats), Some(1));
        assert_eq!(u.activity.len(), len);
        assert_eq!(u.draft.text(), "unsent");
        assert_eq!(u.provider, Provider::Claude);
        assert!(!u.busy && fs::read(&log)?.is_empty());
        Ok(())
    }

    fn failed_active_save_preserves_first_prompt() -> Result<()> {
        let (_temp, repo) = crate::tests::fixture()?;
        std::fs::create_dir_all(repo.data.join("active.json"))?;
        let mut u = Ui {
            repo: Some(repo.clone()),
            page: Page::Chat,
            ..Default::default()
        };
        u.win.end();
        u.accounts[Provider::Codex as usize + 1] = Account::Connected;
        u.draft.append("earlier edit");
        u.draft.replace(0, u.draft.length(), "first unsent prompt");
        let (_, rx) = app::channel::<Task>();
        u.send()?;
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(finish) = rx.recv() {
                assert!(finish(&mut u).is_err());
                break;
            }
            assert!(Instant::now() < deadline, "chat creation did not finish");
            thread::yield_now();
        }
        assert!(!u.busy);
        assert_eq!(u.selected, Some(0));
        assert_eq!(u.draft.text(), "first unsent prompt");
        u.draft.undo()?;
        assert_eq!(u.draft.text(), "earlier edit");
        u.draft.redo()?;
        assert_eq!(u.draft.text(), "first unsent prompt");
        assert!(!repo.log(&u.active()?).exists());
        Ok(())
    }

    fn only_leaving_a_large_transcript_arms_chat_trim() -> Result<()> {
        let (_temp, repo) = crate::tests::fixture()?;
        let chat = repo.create("existing", Provider::Codex)?;
        let mut u = Ui {
            chats: vec![chat.clone().into()],
            repo: Some(repo.clone()),
            ..Default::default()
        };
        u.win.end();
        u.line("You", "ordinary");
        u.select(Some(0))?;
        assert!(!u.chat_trim);

        let large = "x".repeat(512 * 1024);
        u.line("You", &large);
        assert!(u.activity.len() > 512 * 1024);
        u.select(None)?;
        assert!(u.chat_trim);
        u.select(Some(0))?;
        assert!(u.chat_trim);

        // A normal send also reloads large history. Keep the worker offline.
        let _lock = repo.lock_live_chat(&chat)?;
        u.chat_trim = false;
        u.accounts[Provider::Codex as usize + 1] = Account::Connected;
        u.line("You", &large);
        assert!(u.activity.len() > 512 * 1024);
        u.draft.set_text("continue");
        let (_, rx) = app::channel::<Task>();
        let finish_turn = |u: &mut Ui| -> Result<()> {
            let deadline = Instant::now() + Duration::from_secs(5);
            while u.busy {
                if let Some(finish) = rx.recv() {
                    finish(u)?;
                } else {
                    assert!(Instant::now() < deadline, "worker did not finish");
                    thread::yield_now();
                }
            }
            Ok(())
        };
        u.send()?;
        assert!(u.busy && u.activity.len() < 1024);
        assert!(!u.draft.get_can_undo() && !u.draft.can_redo());
        assert!(!u.chat_trim);
        finish_turn(&mut u)?;
        assert_eq!(u.selected, Some(0));
        assert_eq!(u.draft.text(), "continue");
        assert!(!u.chat_trim);

        // Simulate a confirmed Retry waiting for sign-in. Returning to empty
        // is an edit, not consent to dispatch the old prompt.
        u.watch_draft();
        editor::reset_editable_buffer(&mut u.draft, "");
        let resume = u.resume_after_check(Some("retry".into()));
        u.draft.append("edited 你好");
        u.draft.remove(0, u.draft.length());
        resume(&mut u)?;
        assert!(!u.busy && u.draft.length() == 0);
        u.draft.undo()?;
        assert_eq!(u.draft.text(), "edited 你好");
        u.draft.redo()?;
        assert_eq!(u.draft.length(), 0);

        // Without intervening edits, resume the exact request. The locked
        // worktree rejects dispatch offline and restores that prompt.
        let resume = u.resume_after_check(Some("retry".into()));
        resume(&mut u)?;
        assert!(u.busy);
        finish_turn(&mut u)?;
        assert_eq!(u.draft.text(), "retry");

        for deleted in [true, false] {
            u.send()?;
            assert!(u.busy && u.draft_is_pristine());
            u.draft.append("newer draft");
            if deleted {
                u.draft.remove(0, u.draft.length());
            } else {
                u.draft.undo()?;
            }
            finish_turn(&mut u)?;
            assert_eq!(u.draft.length(), 0);
            u.transcript_failed = true;
            assert!(u.send_request(Some("retry".into())).is_err());
            u.transcript_failed = false;
            if deleted {
                u.draft.undo()?;
            } else {
                u.draft.redo()?;
            }
            assert_eq!(u.draft.text(), "newer draft");
        }
        Ok(())
    }
}
