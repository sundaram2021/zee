mod activity;
mod changes;
use harness::activity::Step;
mod design;
mod editor;
mod highlight;
#[cfg(all(target_os = "linux", target_env = "gnu"))]
mod reclaim;
mod sheet;
use editor::{Editor, read_range, readonly};
mod icons;
mod inbox;
mod lifetime;
mod logo_pixels;
mod picker;
mod preferences;
mod projects;
mod theme;
mod updates;
mod views;
use crate::{
    github::{self, Detail, Item},
    harness::{self, ALL, Access, Account, Provider},
    process::Stop,
    workspace::{self, Chat, ChatRow, Repo},
};
use anyhow::{Context, Result, ensure};
use design::*;
use fltk::{
    app,
    enums::*,
    prelude::*,
    text::{TextBuffer, TextEditor},
    window::Window,
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, atomic::Ordering},
    thread,
    time::{Duration, Instant},
};
use theme::{Settings, Theme};
use views::paint;

type Task = Box<dyn FnOnce(&mut Ui) -> Result<()> + Send + Sync>;
fn post(f: impl FnOnce(&mut Ui) -> Result<()> + Send + Sync + 'static) {
    app::Sender::<Task>::get().send(Box::new(f));
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Setup,
    Chat,
    Code,
    Changes,
    GitHub,
}
#[cfg_attr(all(test, target_os = "linux", target_env = "gnu"), derive(Default))]
struct Ui {
    win: Window,
    home: PathBuf,
    recent: Vec<PathBuf>,
    draft_view: Option<(i32, i32)>,
    repo: Option<Repo>,
    chats: Vec<ChatRow>,
    selected: Option<usize>,
    transcript_failed: bool,
    remember_pending: bool,
    accounts: [Account; ALL.len() + 1],
    signing_in: Option<Stop>,
    close_after_sign_in: bool,
    recheck: Option<usize>,
    provider: Provider,
    page: Page,
    panels: Vec<(Page, fltk::group::Group)>,
    composer: Option<TextEditor>,
    composer_drawn: std::rc::Rc<std::cell::Cell<bool>>,
    send_button: Option<fltk::button::Button>,
    draft_valid: std::rc::Rc<std::cell::Cell<bool>>,
    draft_revision: std::rc::Rc<std::cell::Cell<u64>>,
    limits_popup: sheet::LimitsPopup,
    limit_button: Option<fltk::button::Button>,
    limits: [Option<(harness::usage::Limits, Instant)>; ALL.len()],
    redraw: bool,
    notice: String,
    draft: TextBuffer,
    activity: activity::View,
    stream: Arc<(Mutex<String>, Condvar)>,
    last_frame: Option<Instant>,
    editor: Editor,
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    startup_trim: bool,
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    chat_trim: bool,
    diff: changes::Review,
    preview: TextBuffer,
    preview_style: TextBuffer,
    stop: Option<Stop>,
    opening: Option<Stop>,
    busy: bool,
    inbox: inbox::State,
    items: Vec<Item>,
    detail: Option<Detail>,
    request: Option<(u64, bool)>,
    sync: bool,
    refresh_pending: bool,
    settings: Settings,
    updates: updates::Updates,
    clean_exit: bool,
    preferences: bool,
    settings_window: Option<preferences::SettingsWindow>,
    section: preferences::Section,
    profile: Option<usize>,
    managed: Vec<Chat>,
    tree_page: usize,
    system_dark: bool,
    checking_theme: bool,
    theme_checked: Option<Instant>,
    epoch: u64,
    last: Option<Instant>,
    sync_error: String,
    failures: u32,
    rotation: usize,
    archive: bool,
    sidebar_width: i32,
    sidebar_hidden: bool,
    focus_sidebar: bool,
}
// Worker threads must never show native dialogs. Only grant the exact
// current request once, and fail closed if its context cannot be displayed.
pub(crate) fn approve_opencode(data: &serde_json::Value, stop: &Stop) -> bool {
    let Some(action) = data["action"].as_str() else {
        return false;
    };
    let Some(resources) = data["resources"].as_array() else {
        return false;
    };
    let details = format!(
        "{action}\n{}",
        resources
            .iter()
            .map(|r| r.to_string())
            .collect::<Vec<_>>()
            .join("\n")
    );
    approve_once(Provider::OpenCode, details, stop)
}
pub(crate) fn approve_once(provider: Provider, details: String, stop: &Stop) -> bool {
    if details.is_empty() || details.len() > 1500 || details.chars().any(|c| c == '\0') {
        return false;
    }
    let cancelled = stop.clone();
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    post(move |u| {
        let current = u
            .stop
            .as_ref()
            .is_some_and(|s| std::sync::Arc::ptr_eq(s, &cancelled));
        let allow = current
            && !cancelled.load(Ordering::Acquire)
            && sheet::permission(provider, &details)
            && !cancelled.load(Ordering::Acquire);
        let _ = tx.send(allow);
        Ok(())
    });
    while !stop.load(Ordering::Acquire) {
        match rx.recv_timeout(Duration::from_millis(150)) {
            Ok(v) => return v,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return false,
            _ => {}
        }
    }
    false
}
pub fn startup_error(error: &str) {
    sheet::error(error)
}

pub(crate) fn automatic_updates_enabled() -> Result<bool> {
    Ok(Settings::load(&crate::profile::data_home()?).auto_update)
}

pub fn run() -> Result<()> {
    let app = app::App::default().with_scheme(app::Scheme::Gtk);
    theme::apply(false);
    app::set_scrollbar_size(7);
    #[cfg(windows)]
    {
        Font::set_font(FONT, " Segoe UI");
        Font::set_font(BOLD, " Segoe UI Semibold");
        Font::set_font(MONO, " Consolas");
    }
    app::set_visible_focus(true);
    let (_, rx) = app::channel::<Task>();
    // The outgoing app still owns the profile lock during a health probe.
    let probe = crate::apply_update::is_probe()
        .then(tempfile::tempdir)
        .transpose()?;
    let home = match &probe {
        Some(dir) => dir.path().to_owned(),
        None => crate::profile::data_home()?,
    };
    workspace::private(&home)?;
    let settings = Settings::load(&home);
    theme::apply(settings.theme.dark(false));
    let lock = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(home.join("instance.lock"))?;
    lock.try_lock()
        .context("Another Zee window is using this data folder")?;
    let (sw, sh) = app::screen_size();
    let mut win = Window::default()
        .with_size(
            (sw as i32 - 60).clamp(888, 1240),
            (sh as i32 - 80).clamp(620, 800),
        )
        .with_label("Zee")
        .center_screen();
    win.set_color(BG);
    win.size_range(888, 620, 0, 0);
    win.make_resizable(true);
    win.set_icon(Some(logo_image()));
    win.set_callback(|_| {
        post(|u| {
            if let Some(stop) = &u.signing_in {
                stop.store(true, Ordering::Release);
                u.notice = "Cancelling sign-in…".into();
                u.redraw = true;
                u.close_after_sign_in = true;
                return Ok(());
            }
            if u.ready_to_leave()? {
                u.clean_exit = true;
                u.win.hide();
            }
            Ok(())
        })
    });
    let mut prev = (win.w(), win.h());
    win.resize_callback(move |_, _, _, w, h| {
        if prev != (w, h) {
            let narrow = prev.0 >= 900 && w < 900;
            prev = (w, h);
            post(move |u| {
                u.sidebar_hidden |= narrow;
                u.redraw = true;
                Ok(())
            })
        }
    });
    let limits_popup = sheet::LimitsPopup::default();
    let popup = limits_popup.clone();
    win.handle(move |_, ev| {
        if popup.dismiss(ev) {
            return true;
        }

        if matches!(ev, Event::Focus | Event::Show) {
            post(Ui::account_focus);
        }
        if ev == Event::Shortcut && app::event_key() == Key::Escape {
            post(|u| {
                if u.preferences {
                    u.toggle_settings()?;
                }
                Ok(())
            });
            return true;
        }
        if matches!(ev, Event::Shortcut | Event::KeyDown) && app::is_event_command() {
            let k = app::event_key();
            if k == Key::from_char('.') {
                post(Ui::stop_reply);
                return true;
            }
            if k == Key::from_char('a') && app::event_state().contains(Shortcut::Shift) {
                post(picker::agents);
                return true;
            }
            if k == Key::from_char('j') {
                post(picker::chats);
                return true;
            }
            if k == Key::from_char('p') {
                post(picker::files);
                return true;
            }
            if k == Key::from_char('k') {
                post(picker::commands);
                return true;
            }
            if k == Key::from_char(',') {
                post(Ui::toggle_settings);
                return true;
            }
            for (key, page) in [
                ('1', Page::Chat),
                ('2', Page::Code),
                ('3', Page::Changes),
                ('4', Page::GitHub),
            ] {
                if k == Key::from_char(key) {
                    post(move |u| views::navigate(u, page));
                    return true;
                }
            }
            if k == Key::from_char('s') {
                post(Ui::save_editor);
                return true;
            }
            if k == Key::from_char('n') {
                post(Ui::new_chat);
                return true;
            }
            if k == Key::from_char('f') {
                post(Ui::find);
                return true;
            }
            if k == Key::Enter {
                post(Ui::send);
                return true;
            }
        }
        false
    });
    win.end();
    let mut u = Ui {
        win,
        recent: fs::read(home.join("recent.json"))
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default(),
        draft_view: None,
        home,
        repo: None,
        chats: vec![],
        selected: None,
        transcript_failed: false,
        remember_pending: false,
        accounts: [Account::Unchecked; ALL.len() + 1],
        signing_in: None,
        close_after_sign_in: false,
        recheck: None,
        provider: Provider::Codex,
        page: Page::Setup,
        panels: vec![],
        composer: None,
        composer_drawn: Default::default(),
        send_button: None,
        draft_valid: Default::default(),
        draft_revision: Default::default(),
        limits_popup,
        limit_button: None,
        limits: [None; ALL.len()],
        redraw: true,
        notice: String::new(),
        draft: TextBuffer::default(),
        activity: activity::View::default(),
        stream: Default::default(),
        last_frame: None,
        editor: Editor::new(),
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        startup_trim: false,
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        chat_trim: false,
        diff: changes::Review::default(),
        preview: readonly(),
        preview_style: readonly(),
        stop: None,
        opening: None,
        busy: false,
        inbox: Default::default(),
        items: vec![],
        detail: None,
        request: None,
        sync: false,
        refresh_pending: false,
        settings,
        updates: Default::default(),
        clean_exit: false,
        preferences: false,
        settings_window: None,
        section: Default::default(),
        profile: None,
        managed: vec![],
        tree_page: 0,
        system_dark: false,
        checking_theme: false,
        theme_checked: None,
        epoch: 0,
        last: None,
        sync_error: String::new(),
        failures: 0,
        rotation: 0,
        archive: false,
        sidebar_width: 248,
        sidebar_hidden: sw as i32 - 60 < 900,
        focus_sidebar: false,
    };
    u.watch_draft();
    if let Some(dir) = probe {
        paint(&mut u);
        drop(lock);
        dir.close()?;
        crate::apply_update::healthy_startup();
        return Ok(());
    }
    let mut args = std::env::args_os().skip(1);
    let arg = args.next();
    if matches!(
        arg.as_deref().and_then(|a| a.to_str()),
        Some("--clone" | "--new")
    ) {
        let value = args.next().and_then(|a| a.into_string().ok()).context(
            "Use zee --clone owner/repo parent-directory or zee --new name parent-directory",
        )?;
        let parent = PathBuf::from(args.next().context("Choose a destination parent folder")?);
        ensure!(args.next().is_none(), "Unexpected additional arguments");
        let src = if arg.as_deref() == Some(std::ffi::OsStr::new("--clone")) {
            projects::Source::Clone(parent, value)
        } else {
            projects::Source::New(parent, value)
        };
        u.open_project(src);
    } else if let Some(path) = arg {
        u.open_project(projects::Source::Folder(path.into()));
    } else if u.settings.restore
        && let Ok(bytes) = fs::read(u.home.join("last.json"))
        && let Ok(path) = serde_json::from_slice::<PathBuf>(&bytes)
    {
        u.open_project(projects::Source::Folder(path));
    }
    u.detect_theme(true);
    paint(&mut u);
    crate::apply_update::healthy_startup();
    u.win.show();
    u.updates.poll(u.settings.auto_update);
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    let mut reclaim = reclaim::Reclaim::new();
    app::add_timeout3(4., |h| {
        post(|u| {
            u.poll(false);
            u.updates.poll(u.settings.auto_update);
            Ok(())
        });
        app::repeat_timeout3(4., h);
    });
    loop {
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        let delay = reclaim.delay(&mut u);
        #[cfg(not(all(target_os = "linux", target_env = "gnu")))]
        let delay: Option<Duration> = None;
        if u.stop.is_some() && u.win.shown() {
            // Keep input dispatch independent of token rate. Wake immediately
            // for the first delta and only schedule another frame if needed.
            let timeout = u.flush_stream(false).unwrap_or(Duration::from_millis(200));
            let _ = app::wait_for(timeout.as_secs_f64());
            if !u.win.shown() {
                break;
            }
            if u.page == Page::Chat && !u.preferences {
                u.activity.tick();
                u.update_limits();
            }
        } else if let Some(delay) = delay {
            let _ = app::wait_for(delay.as_secs_f64());
            if !u.win.shown() {
                break;
            }
        } else if !app.wait() {
            break;
        }
        while let Some(task) = rx.recv() {
            if let Err(e) = task(&mut u) {
                u.notice = format!("{e:#}");
                u.redraw = true;
            }
        }
        if u.redraw && u.win.shown() {
            paint(&mut u)
        }
        u.editor.update_feedback(&mut u.notice);
        if let Some(b) = &mut u.send_button {
            let disabled = !u.draft_valid.get();
            if b.active() == disabled {
                if disabled {
                    b.deactivate();
                } else {
                    b.activate();
                }
            }
        }
    }
    harness::opencode::release();
    if u.clean_exit
        && !u.busy
        && u.opening.is_none()
        && u.stop.is_none()
        && u.signing_in.is_none()
        && !u.sync
        && let Some(dir) = u.updates.staged(&u.home, u.settings.auto_update)
        && crate::apply_update::apply_on_exit(dir).is_err()
    {
        eprintln!("Zee could not install the staged update.");
    }
    Ok(())
}

impl Ui {
    fn watch_draft(&mut self) {
        let valid = self.draft_valid.clone();
        let revision = self.draft_revision.clone();
        self.draft
            .add_modify_callback2(move |draft, _, added, deleted, _, _| {
                if added != 0 || deleted != 0 {
                    // Undo can restore identical text without restoring consent to send.
                    revision.set(revision.get().wrapping_add(1));
                    let length = draft.length();
                    let mut start = 0;
                    if length <= 32768 {
                        while start < length
                            && let Some(c) = draft.char_at(start)
                            && c.is_whitespace()
                        {
                            start += c.len_utf8() as i32;
                        }
                    }
                    valid.set(length <= 32768 && start < length);
                }
            });
    }

    fn rail(&self) -> i32 {
        if self.sidebar_hidden {
            0
        } else {
            self.sidebar_width.min((self.win.w() - 700).max(200))
        }
    }

    fn sidebar_bounds(&self) -> Option<(i32, i32, i32, i32)> {
        let rail = self.rail();
        (rail > 0).then(|| (12, 80, rail - 24, self.win.h() - 148))
    }

    fn update_limits(&mut self) {
        let Some(chat) = self.selected.and_then(|i| self.chats.get(i)) else {
            return;
        };
        let Some(limits) = self
            .activity
            .current()
            .and_then(|a| a.snapshot().usage.limits())
        else {
            return;
        };
        let slot = &mut self.limits[chat.provider() as usize];
        if slot.is_some_and(|(old, _)| old == limits) {
            return;
        }
        *slot = Some((limits, Instant::now()));
        if chat.provider() == self.provider
            && let Some(b) = &mut self.limit_button
        {
            b.set_label(&format!("{} · {}", chat.provider().name(), limits.brief()));
        }
    }
    fn repo(&self) -> Result<Repo> {
        self.repo.clone().context("Choose a repository first")
    }
    fn chat(&self) -> Result<ChatRow> {
        self.selected
            .and_then(|i| self.chats.get(i))
            .cloned()
            .context("Start a chat first")
    }
    fn active(&self) -> Result<Chat> {
        self.selected
            .and_then(|i| self.chats.get(i))
            .context("Start a chat first")?
            .active()
            .cloned()
            .context("This chat is archived")
    }
    fn idle(&self) -> Result<()> {
        ensure!(
            !self.busy,
            if self.stop.is_some() {
                "Stop the reply first, or keep writing your next message."
            } else {
                "Finishing the current operation…"
            }
        );
        Ok(())
    }
    fn saved(&self) -> Result<()> {
        ensure!(!self.editor.dirty(), editor::SAVE_FIRST);
        Ok(())
    }
    fn ready_to_leave(&mut self) -> Result<bool> {
        self.idle()?;
        if !self.save_replies() {
            return Ok(false);
        }
        if self
            .chat()
            .is_ok_and(|c| self.diff.edited_message(c.title()))
        {
            return Ok(confirm(
                "Discard the edited commit message?\n\nAny unsaved editor changes and unsent prompt will also be discarded.",
                "Discard",
            ));
        }
        Ok((!self.editor.dirty() && self.draft.length() == 0)
            || confirm("Discard unsaved changes and the unsent prompt?", "Discard"))
    }
    fn detect_theme(&mut self, force: bool) {
        if self.settings.theme != Theme::System
            || self.checking_theme
            || (!force
                && self
                    .theme_checked
                    .is_some_and(|last| last.elapsed() < Duration::from_secs(2)))
        {
            return;
        }
        self.checking_theme = true;
        thread::spawn(|| {
            let dark = theme::system_dark();
            post(move |u| {
                u.checking_theme = false;
                u.theme_checked = Some(Instant::now());
                if dark != u.system_dark {
                    u.system_dark = dark;
                    if u.settings.theme == Theme::System {
                        theme::apply(dark);
                        u.redraw = true;
                    }
                }
                Ok(())
            });
        });
    }
    fn account_focus(&mut self) -> Result<()> {
        self.detect_theme(false);
        if !self.busy
            && (self.preferences || self.page == Page::Setup)
            && let Some(i) = self.recheck.take()
        {
            self.check_account(i);
        }
        Ok(())
    }
    fn toggle_settings(&mut self) -> Result<()> {
        self.idle()?;
        self.preferences = !self.preferences;
        self.profile = None;
        self.managed = Vec::new();
        self.redraw = true;
        if self.preferences {
            self.detect_theme(true);
            self.section(self.section)?;
        }
        Ok(())
    }
    fn save_settings(&mut self, next: Settings) -> Result<()> {
        workspace::save(&self.home.join("settings.json"), &next)?;
        if self.settings.auto_update != next.auto_update {
            self.updates.poll(next.auto_update);
        }
        if self.settings.access != next.access
            || self.settings.agents[Provider::OpenCode as usize].power
                != next.agents[Provider::OpenCode as usize].power
        {
            harness::opencode::release_async();
        }
        self.settings = next;
        theme::apply(self.settings.theme.dark(self.system_dark));
        self.detect_theme(true);
        self.redraw = true;
        Ok(())
    }
    fn start_github(&mut self) {
        if self.repo.as_ref().is_some_and(|r| r.github.is_some())
            && self.accounts[0] == Account::Unchecked
        {
            self.check_account(0);
        }
    }
    fn google_sign_in(&mut self) -> Result<()> {
        if let Some(stop) = &self.signing_in {
            stop.store(true, Ordering::Release);
            self.notice = "Cancelling sign-in…".into();
            self.redraw = true;
            return Ok(());
        }
        self.idle()?;
        if harness::google::installed().is_none()
            && !confirm(
                "Zee will download Google's Antigravity runtime and verify it before opening your browser. Google’s terms apply. No separate installation is needed.",
                "Continue",
            )
        {
            return Ok(());
        }
        let index = Provider::Antigravity as usize + 1;
        self.limits[Provider::Antigravity as usize] = None;
        self.accounts[index] = Account::Checking;
        let stop = Stop::default();
        self.signing_in = Some(stop.clone());
        self.notice = "Preparing Antigravity…".into();
        self.redraw = true;
        thread::spawn(move || {
            let result = harness::google::connect(&stop, || {
                post(|u| {
                    u.notice = "Finish signing in with Google in your browser.".into();
                    u.redraw = true;
                    Ok(())
                })
            });
            post(move |u| {
                u.redraw = true;
                u.signing_in = None;
                if std::mem::take(&mut u.close_after_sign_in) && u.ready_to_leave()? {
                    u.clean_exit = true;
                    u.win.hide();
                    return Ok(());
                }
                u.accounts[index] = Account::Unchecked;
                if stop.load(Ordering::Acquire) {
                    u.notice = "Google sign-in cancelled".into();
                    return Ok(());
                }
                result?;
                u.accounts[index] = Account::Connected;
                u.notice = "Google account connected".into();
                Ok(())
            });
        });
        Ok(())
    }
    fn connect_opencode(&mut self) -> Result<()> {
        self.idle()?;
        let i = Provider::OpenCode as usize + 1;
        if self.accounts[i] == Account::Checking {
            return Ok(());
        }
        harness::opencode::release_async();
        self.accounts[i] = Account::Checking;
        self.notice = "Checking OpenCode…".into();
        self.redraw = true;
        thread::spawn(move || {
            let p = Some(Provider::OpenCode);
            let state = harness::opencode_for_login();
            post(move |u| {
                u.accounts[i] = state;
                u.redraw = true;
                if state == Account::Missing {
                    u.notice = "Install OpenCode 2 and select Check.".into();
                    return open_url(harness::account(p).3);
                }
                if u.busy || (!u.preferences && u.page != Page::Setup) {
                    return Ok(());
                }
                harness::login(p, state == Account::Legacy)?;
                u.recheck = Some(i);
                u.notice =
                    "Choose a provider in the terminal. Return here and select Check.".into();
                Ok(())
            })
        });
        Ok(())
    }
    fn check_account(&mut self, index: usize) {
        if self.accounts[index] == Account::Checking {
            return;
        }
        if index > 0 && self.accounts[1..].contains(&Account::Checking) {
            self.notice = "Please finish the current account check first".into();
            self.redraw = true;
            return;
        }
        let provider = index.checked_sub(1).map(|k| ALL[k]);
        if let Some(p) = provider {
            self.limits[p as usize] = None;
        }
        self.accounts[index] = Account::Checking;
        self.redraw = true;
        thread::spawn(move || {
            let state = harness::check(provider);
            post(move |u| {
                u.accounts[index] = state;
                u.redraw = true;
                if index == 0 {
                    if state == Account::Connected {
                        u.poll(true);
                    } else {
                        u.last = None;
                        u.items.clear();
                        u.detail = None;
                    }
                }
                Ok(())
            })
        });
    }
    fn check_on_demand(
        &mut self,
        p: Provider,
        resume: impl FnOnce(&mut Ui) -> Result<()> + Send + Sync + 'static,
    ) {
        if self.accounts[1..].contains(&Account::Checking) {
            self.notice = "Please finish the current account check first".into();
            self.redraw = true;
            return;
        }
        self.busy = true;
        self.notice.clear();
        self.redraw = true;
        let slot = p as usize + 1;
        self.limits[p as usize] = None;
        self.accounts[slot] = Account::Checking;
        thread::spawn(move || {
            let state = harness::check(Some(p));
            post(move |u| {
                u.busy = false;
                u.accounts[slot] = state;
                u.notice.clear();
                u.redraw = true;
                if !state.can_send() {
                    if u.preferences || u.page != Page::Chat {
                        u.notice = format!("Check {} in Settings.", p.name());
                    }
                    return Ok(());
                }
                resume(u)
            });
        });
    }
    fn install(&mut self, repo: Repo, chats: Vec<ChatRow>) -> Result<()> {
        self.epoch += 1;
        self.sync = false;
        self.refresh_pending = false;
        self.inbox = Default::default();
        self.items.clear();
        self.request = None;
        self.detail = None;
        self.failures = 0;
        self.last = None;
        self.sync_error.clear();
        self.archive = false;
        let selected = repo.initial_chat(&chats);
        self.chats = chats;
        self.repo = Some(repo);
        self.notice.clear();
        self.select(selected)?;
        self.page = Page::Setup;
        self.redraw = true;
        Ok(())
    }
    fn start(&mut self) -> Result<()> {
        let r = self.repo()?;
        workspace::save(&self.home.join("last.json"), &r.root)?;
        self.recent.retain(|path| path != &r.root);
        self.recent.insert(0, r.root.clone());
        self.recent.truncate(5);
        let _ = workspace::save(&self.home.join("recent.json"), &self.recent);
        self.page = if r.local { Page::Code } else { Page::Chat };
        self.redraw = true;
        self.start_github();
        self.poll(true);
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        {
            self.startup_trim = true;
        }
        Ok(())
    }
    fn select(&mut self, i: Option<usize>) -> Result<()> {
        editor::reset_editable_buffer(&mut self.draft, "");
        self.draft_view = None;
        self.select_preserving_draft(i)
    }
    fn select_preserving_draft(&mut self, i: Option<usize>) -> Result<()> {
        harness::opencode::release_async();
        select_chat(&mut self.selected, i, &mut self.notice);
        self.editor.reset();
        self.diff.clear();
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        {
            // Only arm on selection, not the history reload before a send.
            self.chat_trim |= self.activity.len() > 512 * 1024;
        }
        if let Some(index) = i {
            self.provider = self.chats[index].provider();
        }
        self.remember_pending = false;
        self.reload_transcript()?;
        self.remember_selection()?;
        self.page = Page::Chat;
        self.redraw = true;
        Ok(())
    }
    fn reselect_chat(&mut self) -> Result<()> {
        if self.transcript_failed || self.remember_pending {
            self.idle()?;
            if self.transcript_failed {
                self.reload_transcript()?;
            }
            self.remember_selection()?;
            self.notice.clear();
            self.redraw = true;
        }
        views::navigate(self, Page::Chat)
    }
    fn remember_selection(&mut self) -> Result<()> {
        if self.page != Page::Setup
            && let Some(c) = self.selected.and_then(|index| self.chats[index].active())
        {
            self.remember_pending = true;
            self.repo()?
                .remember_chat(c)
                .context("Cannot save active chat. Select the chat again to retry")?;
        }
        self.remember_pending = false;
        Ok(())
    }
    fn reload_transcript(&mut self) -> Result<()> {
        self.activity = activity::View::default();
        if let Some(index) = self.selected {
            let c = &self.chats[index];
            self.transcript_failed = true;
            let (messages, trimmed) = harness::history(&c.log(&self.repo()?))
                .context("Cannot load history. Select the chat again to retry")?;
            if trimmed {
                self.line(
                    "Status",
                    "Showing the first and most recent messages. Full history is saved locally.",
                );
            }
            for msg in messages {
                self.activity.restore(msg);
            }
        }
        self.transcript_failed = false;
        Ok(())
    }
    fn line(&mut self, role: &str, text: &str) {
        self.activity.line(role, text)
    }
    fn flush_stream(&mut self, finishing: bool) -> Option<Duration> {
        let mut buffer = self.stream.0.lock().unwrap();
        if buffer.is_empty() {
            return None;
        }
        if !finishing
            && let Some(last) = self.last_frame
            && let Some(delay) = Duration::from_millis(33).checked_sub(last.elapsed())
        {
            return Some(delay);
        }
        let delta = std::mem::take(&mut *buffer);
        drop(buffer);
        self.stream.1.notify_one();
        self.activity.append(&delta);
        self.last_frame = Some(Instant::now());
        None
    }
    fn new_chat(&mut self) -> Result<()> {
        if self.preferences || self.page == Page::Setup {
            return Ok(());
        }
        if self.is_local() {
            self.saved()?;
        }
        if !self.ready_to_leave()? {
            return Ok(());
        }
        self.prepare_chat(None, Page::Chat, false)
    }
    fn prepare_chat(&mut self, input: Option<String>, page: Page, find_file: bool) -> Result<()> {
        self.idle()?;
        let r = self.repo()?;
        if r.local {
            return self.begin_git(input, page);
        }
        let p = self.provider;
        self.busy = true;
        self.notice = "Creating isolated worktree".into();
        let revision = self.draft_revision.get();
        self.redraw = true;
        thread::spawn(move || {
            let created = r.create("New chat", p);
            post(move |u| {
                u.busy = false;
                u.redraw = true;
                u.notice.clear();
                let chat = created?;
                u.archive = false;
                u.chats.insert(0, chat.into());
                if let Some(input) = input {
                    // Project initialization may have cleared the prompt.
                    // Don't rewrite a live draft: saving selection can fail.
                    let changed = u.draft_revision.get() != revision;
                    if !changed && u.draft_is_pristine() {
                        editor::reset_editable_buffer(&mut u.draft, &input);
                    }
                    u.select_preserving_draft(Some(0))?;
                    if changed || !u.draft_matches(&input) {
                        u.notice = "Draft changed. Review it before sending.".into();
                        return Ok(());
                    }
                    return u.send();
                }
                if u.selected.is_none() && page != Page::Chat {
                    // Opening Code or Changes for the first time materializes
                    // the draft's checkout. It is still the same conversation.
                    u.select_preserving_draft(Some(0))?;
                } else {
                    u.select(Some(0))?;
                }
                if find_file {
                    u.page = Page::Code;
                    picker::files(u)?;
                } else if page != Page::Chat {
                    views::navigate(u, page)?;
                }
                Ok(())
            });
        });
        Ok(())
    }
    fn require_account(&self, p: Provider) -> Result<()> {
        match self.accounts[p as usize + 1] {
            Account::Connected | Account::Configured | Account::Unverified => Ok(()),
            Account::Failed => anyhow::bail!("Could not check {}. Retry in Settings.", p.name()),
            Account::Legacy => {
                anyhow::bail!("OpenCode 1 detected. Upgrade to OpenCode 2 for native chat.")
            }
            Account::Unchecked | Account::Checking => {
                anyhow::bail!("Checking {}. Try again in a moment.", p.name())
            }
            Account::SignIn => anyhow::bail!(
                "Connect {} in Settings, then click Check. Your chat and draft are unchanged.",
                p.name()
            ),
            Account::Missing => anyhow::bail!(
                "Install {} in Settings, then click Check. Your chat and draft are unchanged.",
                p.name()
            ),
        }
    }
    fn switch(&mut self, p: Provider) -> Result<()> {
        self.idle()?;
        // A chat selection is local. Check credentials only on Send, so
        // browsing agents never launches a CLI or locks the draft.
        if self.preferences || self.page == Page::Setup {
            if matches!(
                self.accounts[p as usize + 1],
                Account::Unchecked
                    | Account::Failed
                    | Account::SignIn
                    | Account::Missing
                    | Account::Legacy
            ) {
                self.check_on_demand(p, move |u| u.switch(p));
                return Ok(());
            }
            self.require_account(p)?;
        }
        if p == self.provider {
            return Ok(());
        }
        self.handoff(p)?;
        Ok(())
    }
    fn handoff(&mut self, p: Provider) -> Result<bool> {
        if let Some(i) = self.selected
            && self.chats[i].provider() != p
        {
            let model = &self.settings.agents[p as usize].model;
            let sending = self.provider == p;
            let action = if sending { "Switch and send" } else { "Switch" };
            let note = if sending {
                "Cancel to keep editing your draft."
            } else {
                "Your draft stays here until you send it."
            };
            if !confirm(
                &format!(
                    "Switch to {} · {}?\n\nNext send shares chat history, {}branch, commits and Git status. Older messages may be referenced by local path. The agent uses the same worktree.\n\n{note}",
                    p.name(),
                    if model.is_empty() {
                        "default model"
                    } else {
                        model
                    },
                    if !self.chats[i].has_notes() {
                        ""
                    } else {
                        "pinned notes, "
                    }
                ),
                action,
            ) {
                return Ok(false);
            }
            let mut c = self.active()?;
            self.repo()?.update_chat(&mut c, |chat| chat.provider = p)?;
            self.chats[i] = c.into();
        }
        harness::opencode::release_async();
        self.provider = p;
        self.notice.clear();
        self.redraw = true;
        Ok(true)
    }
    fn stop_reply(&mut self) -> Result<()> {
        if let Some(stop) = &self.stop {
            self.activity.mark(Step::Stopping);
            stop.store(true, Ordering::Release);
            self.activity.tick();
        }
        Ok(())
    }
    fn draft_is_pristine(&mut self) -> bool {
        self.draft.length() == 0 && !self.draft.get_can_undo() && !self.draft.can_redo()
    }
    fn draft_matches(&self, input: &str) -> bool {
        self.draft.length() == input.len() as i32
            && read_range(&self.draft, 0, self.draft.length()) == input
    }
    fn retry(&mut self, index: usize) -> Result<()> {
        self.idle()?;
        let (provider, input) = self
            .activity
            .request(index)
            .context("Original request unavailable")?;
        ensure!(
            self.active()?.provider == provider && self.provider == provider,
            "Choose {} before retrying this request.",
            provider.name()
        );
        ensure!(
            self.draft.length() == 0 || self.draft_matches(&input),
            "Save or clear your newer draft before retrying."
        );
        if confirm(
            &format!(
                "Retry with {} and the current model and access? Check changes first. The agent may have edited files.\n\n{}",
                provider.name(),
                input
            ),
            "Retry request",
        ) {
            // Don't replace undoable edits before the remaining send checks.
            self.send_request((self.draft.length() == 0).then_some(input))?;
        }
        Ok(())
    }
    fn send(&mut self) -> Result<()> {
        self.send_request(None)
    }
    fn resume_after_check(
        &self,
        retry: Option<String>,
    ) -> impl FnOnce(&mut Ui) -> Result<()> + use<> {
        let revision = self.draft_revision.get();
        move |u| {
            if u.draft_revision.get() != revision {
                u.notice = "Draft changed during check. Review it before sending.".into();
                return Ok(());
            }
            u.send_request(retry)
        }
    }
    fn send_request(&mut self, retry: Option<String>) -> Result<()> {
        if self.busy {
            return Ok(());
        }
        self.saved()?;
        if self.preferences || self.page != Page::Chat {
            return Ok(());
        }
        ensure!(
            !self.transcript_failed,
            "Select this chat again to reload its history before sending."
        );
        match self.accounts[self.provider as usize + 1] {
            Account::Checking => return Ok(()),
            Account::Failed | Account::Missing | Account::Legacy | Account::SignIn => {
                if self.activity.len() > 0 {
                    self.check_on_demand(self.provider, |_| Ok(()));
                }
                return Ok(());
            }
            _ => {}
        }
        let from_retry = retry.is_some();
        let input =
            retry.unwrap_or_else(|| read_range(&self.draft, 0, self.draft.length().min(32769)));
        ensure!(input.len() <= 32768, "Enter a message up to 32 KiB");
        if input.trim().is_empty() {
            return Ok(());
        }
        self.settings.access.check(self.provider)?;
        // A draft chosen during streaming is local until this explicit send.
        if self
            .selected
            .is_some_and(|i| self.chats[i].provider() != self.provider)
            && !self.handoff(self.provider)?
        {
            return Ok(());
        }
        if self.accounts[self.provider as usize + 1] == Account::Unchecked {
            let resume = self.resume_after_check(from_retry.then_some(input));
            self.check_on_demand(self.provider, resume);
            return Ok(());
        }
        self.require_account(self.provider)?;
        let repo = self.repo()?;
        if self.selected.is_none() {
            return self.prepare_chat(Some(input), Page::Chat, false);
        }
        let mut c = self.active()?;
        let mut options = self.settings.agents[c.provider as usize].clone();
        options.access = self.settings.access;
        options.access.check(c.provider)?;
        options.validate(c.provider)?;
        if options.access == Access::Full
            && !confirm(
                &format!(
                    "Full Access for this {} request?\n\n{}\n\nOnly continue for trusted work. Provider and organization rules still apply.",
                    c.provider.name(),
                    Access::full_scope(c.provider)
                ),
                "Allow this turn",
            )
        {
            return Ok(());
        }
        if c.title == "New chat" {
            let first = input.trim().lines().next().unwrap_or_default();
            let title = match first {
                "Explain the architecture, entry points and how to run this project." => {
                    "Project overview".into()
                }
                "Review this codebase for a concrete bug. Show the evidence and a fix." => {
                    "Bug review".into()
                }
                "Find a missing test for an important behavior, add it and run the relevant tests." => {
                    "Test coverage".into()
                }
                _ if first.chars().count() > 64 => {
                    let short = first.chars().take(63).collect::<String>();
                    let prefix = short.rsplit_once(' ').map_or(short.as_str(), |(a, _)| {
                        if a.len() > 30 { a } else { &short }
                    });
                    format!("{prefix}…")
                }
                _ => first.into(),
            };
            repo.update_chat(&mut c, |chat| chat.title = title)?;
            self.chats[self.selected.unwrap()] = c.clone().into();
        }
        if self.activity.len() > 512 * 1024 {
            self.reload_transcript()?;
        }
        editor::reset_editable_buffer(&mut self.draft, "");
        self.line("You", &input);
        self.line(c.provider.name(), "");
        self.busy = true;
        self.redraw = true;
        self.notice.clear();
        let stop = Stop::default();
        self.stop = Some(stop.clone());
        self.limits[c.provider as usize] = None;
        let progress = self.activity.begin(&options.model);
        self.last_frame = None;
        let pending = self.stream.clone();
        thread::spawn(move || {
            let outcome =
                harness::run_turn(&repo, &c, &input, &stop, &options, &progress, |part| {
                    if part.is_empty() {
                        return;
                    }
                    let mut buf = pending.0.lock().unwrap();
                    while buf.len() >= 128 * 1024 {
                        if stop.load(Ordering::Acquire) {
                            return;
                        }
                        buf = pending
                            .1
                            .wait_timeout(buf, Duration::from_millis(100))
                            .unwrap()
                            .0;
                    }
                    let wake = buf.is_empty();
                    buf.push_str(part);
                    if wake {
                        drop(buf);
                        app::awake();
                    }
                });
            post(move |u| {
                u.flush_stream(true);
                u.busy = false;
                let stopped = stop.load(Ordering::Acquire);
                u.activity.mark(if stopped {
                    Step::Stopped
                } else if outcome.is_ok() {
                    Step::Complete
                } else {
                    Step::Failed
                });
                u.update_limits();
                u.stop = None;
                u.redraw = true;
                if let Err(e) = outcome {
                    if stopped {
                        // The turn already says Stopped. Keep the next draft in place.
                        u.notice = "Review any changes before retrying.".into();
                    } else {
                        u.notice.clear();
                        u.activity.failure(&format!("{e:#}"));
                        // Even an empty next draft can have edits to undo or redo.
                        if u.provider == c.provider && u.draft_is_pristine() {
                            editor::reset_editable_buffer(&mut u.draft, &input);
                            if let Some(c) = &mut u.composer {
                                c.set_insert_position(u.draft.length());
                            }
                        }
                    }
                } else {
                    u.notice.clear();
                }
                if u.page == Page::Changes {
                    u.review()?;
                }
                Ok(())
            })
        });
        Ok(())
    }
    fn job(
        &mut self,
        what: &str,
        work: impl FnOnce(Repo) -> Result<String> + Send + 'static,
    ) -> Result<()> {
        self.job_then(what, work, |_, notice| notice)
    }
    fn job_then<T: Send + Sync + 'static>(
        &mut self,
        what: &str,
        work: impl FnOnce(Repo) -> Result<T> + Send + 'static,
        done: impl FnOnce(&mut Ui, T) -> String + Send + Sync + 'static,
    ) -> Result<()> {
        self.idle()?;
        self.saved()?;
        let repo = self.repo()?;
        self.busy = true;
        self.redraw = true;
        self.notice = what.into();
        thread::spawn(move || {
            let result = work(repo.clone());
            post(move |u| {
                u.busy = false;
                u.redraw = true;
                let id = u.chat().ok().map(|c| c.id().to_owned());
                u.chats = repo.chat_list()?;
                u.selected = u.chats.iter().position(|c| Some(c.id()) == id.as_deref());
                if u.chat().is_ok_and(|c| c.done()) {
                    u.page = Page::Chat;
                    u.archive = true;
                    u.editor.reset();
                }
                let notice = result.map(|value| done(u, value));
                u.poll(true);
                u.notice = notice?;
                if u.page == Page::Changes {
                    u.review()?;
                }
                Ok(())
            });
        });
        Ok(())
    }
    fn review(&mut self) -> Result<()> {
        self.saved()?;
        let c = self.active()?;
        let repo = self.repo()?;
        if !self.inbox.pr_drafts.contains_key(&c.id)
            && let Ok(Some(draft)) = repo.pr_draft(&c)
        {
            self.inbox.pr_drafts.insert(c.id.clone(), draft);
        }
        self.diff.refresh(repo, c);
        self.page = Page::Changes;
        self.redraw = true;
        Ok(())
    }
    fn save_editor(&mut self) -> Result<()> {
        self.idle()?;
        if self.preferences {
            return Ok(());
        }
        if !self.editor.dirty() {
            return Ok(());
        }
        let dir = self.editor_root()?;
        let text = read_range(&self.editor.buf, 0, self.editor.buf.length());
        if let Err(error) = workspace::write_file(
            &dir,
            &self.editor.rel,
            self.editor.original.as_deref(),
            &text,
        ) {
            if let Ok(current) = workspace::read_file(&dir, &self.editor.rel)
                && self.editor.original.as_ref() != Some(&current)
            {
                self.editor.conflict = true;
                self.editor.disk = None;
                self.editor.problem = None;
                self.page = Page::Code;
                self.redraw = true;
                self.notice = editor::SAVE_BLOCKED.into();
                return Ok(());
            }
            return Err(error);
        }
        self.editor.conflict = false;
        self.editor.disk = None;
        self.editor.set_original(Some(text));
        self.notice = editor::SAVED.into();
        self.redraw = true;
        Ok(())
    }
    fn find(&mut self) -> Result<()> {
        if self.page != Page::Code || self.preferences || self.editor.widget.is_none() {
            return Ok(());
        }
        self.editor.query.get_or_insert_default();
        self.redraw = true;
        Ok(())
    }
    fn find_next(&mut self) -> Result<()> {
        if let Some(w) = &mut self.editor.widget
            && let Some(query) = &self.editor.query
            && !query.is_empty()
        {
            let pos = w.insert_position();
            let buf = &mut self.editor.buf;
            if let Some(i) = buf
                .search_forward(pos, query, true)
                .or_else(|| buf.search_forward(0, query, true))
            {
                buf.select(i, i + query.len() as i32);
                w.set_insert_position(i + query.len() as i32);
                w.show_insert_position();
            } else {
                self.notice = "No matches in this file".into();
                self.redraw = true;
            }
        }
        Ok(())
    }
    fn poll(&mut self, force: bool) {
        let Ok(repo) = self.repo() else { return };
        if self.sync {
            // Coalesce writes and explicit refreshes that race an older read.
            self.refresh_pending |= force;
            return;
        }
        if (!self.settings.auto_sync && !force)
            || self.accounts[0] != Account::Connected
            || repo.github.is_none()
            || self.page == Page::Setup
        {
            return;
        }
        let interval = if (self.page != Page::GitHub
            && !self
                .chats
                .iter()
                .filter_map(ChatRow::active)
                .any(|c| c.pr.is_some()))
            || !self.win.visible()
            || !self.win.has_focus() && app::focus().is_none()
        {
            Duration::from_secs(60)
        } else {
            inbox::FOREGROUND_INTERVAL
        };
        let delay = if self.failures == 0 {
            interval
        } else {
            Duration::from_secs((15u64 << self.failures.min(5)).min(300))
        };
        if !force && self.last.is_some_and(|t| t.elapsed() < delay) {
            return;
        }
        self.sync = true;
        let epoch = self.epoch;
        let detail = if self.page == Page::GitHub {
            self.inbox.read = inbox::ReadScope::Foreground(self.request);
            self.request
        } else {
            self.inbox.read = inbox::ReadScope::Background;
            None
        };
        let linked: Vec<_> = self
            .chats
            .iter()
            .filter_map(ChatRow::active)
            .filter(|c| c.pr.is_some())
            .collect();
        let chat = linked
            .get(self.rotation % linked.len().max(1))
            .map(|c| (*c).clone());
        self.rotation = self.rotation.wrapping_add(1);
        thread::spawn(move || {
            let inbox = github::inbox(&repo);
            let view = detail
                .filter(|_| inbox.is_ok())
                .map(|(id, pr)| github::detail(&repo, id, pr));
            let landed = chat.filter(|_| inbox.is_ok()).and_then(|c| {
                github::landed(&repo, &c)
                    .ok()
                    .flatten()
                    .map(|sha| (c.id, sha))
            });
            post(move |u| {
                if u.epoch != epoch {
                    return Ok(());
                }
                u.sync = false;
                let first = u.last.is_none();
                u.last = Some(Instant::now());
                let prev = u.sync_error.clone();
                let mut changed = false;
                match inbox {
                    Err(e) => {
                        u.detail = None;
                        u.failures += 1;
                        u.sync_error = format!("{e:#}");
                    }
                    Ok(items) => {
                        u.failures = 0;
                        u.sync_error.clear();
                        changed = u.items != items;
                        u.items = items;
                        if let Some(view) = view
                            && detail == u.request
                        {
                            match view {
                                Ok(d) => {
                                    changed |= u.detail.as_ref() != Some(&d);
                                    u.detail = Some(d);
                                }
                                Err(e) => {
                                    u.detail = None;
                                    u.sync_error = format!("{e:#}");
                                }
                            }
                        }
                    }
                }
                if (first || prev != u.sync_error) || (u.page == Page::GitHub && changed) {
                    u.redraw = true;
                }
                if !u.busy
                    && !(u.preferences && u.section == preferences::Section::Worktrees)
                    && let Some((id, sha)) = landed
                    && let Some(i) = u.chats.iter().position(|c| c.id() == id && !c.done())
                    && (u.selected != Some(i) || (!u.editor.dirty() && u.draft.length() == 0))
                    && let Some(c) = u.chats[i].active_mut()
                {
                    let result = repo.finish(c, Some(&sha));
                    if c.done {
                        u.chats[i].compact();
                        u.notice = match result {
                            Ok(()) => "Merged on GitHub. Clean worktree removed.".into(),
                            Err(err) => format!("{err:#}"),
                        };
                        if u.selected == Some(i) {
                            u.page = Page::Chat;
                            u.archive = true;
                            u.editor.reset();
                        }
                        u.redraw = true;
                    }
                }
                if std::mem::take(&mut u.refresh_pending)
                    || (u.page == Page::GitHub && u.request != detail)
                {
                    u.poll(true);
                }
                Ok(())
            });
        });
    }
}

fn select_chat(selected: &mut Option<usize>, next: Option<usize>, notice: &mut String) {
    if *selected != next {
        notice.clear();
        *selected = next;
    }
}

#[test]
fn linked_pr_feedback_only_survives_reselecting_the_same_chat() {
    let mut selected = Some(1);
    let mut notice = String::from("Linked PR #42");
    select_chat(&mut selected, Some(1), &mut notice);
    assert_eq!(notice, "Linked PR #42");
    select_chat(&mut selected, Some(0), &mut notice);
    assert_eq!(selected, Some(0));
    assert!(notice.is_empty());
}
