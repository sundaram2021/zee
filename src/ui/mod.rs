mod activity;
use harness::activity::Step;
mod design;
mod editor;
use editor::{Editor, read_range, readonly};
mod icons;
mod lifetime;
mod picker;
mod preferences;
mod projects;
mod theme;
mod views;
use crate::{
    github::{self, Detail, Item},
    harness::{self, ALL, Account, Provider},
    process::Stop,
    workspace::{self, Chat, Repo},
};
use anyhow::{Context, Result, ensure};
use design::*;
use fltk::{
    app, dialog,
    enums::*,
    prelude::*,
    text::{TextBuffer, TextEditor},
    window::Window,
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::Ordering,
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
struct Ui {
    win: Window,
    home: PathBuf,
    repo: Option<Repo>,
    chats: Vec<Chat>,
    selected: Option<usize>,
    accounts: [Account; ALL.len() + 1],
    provider: Provider,
    page: Page,
    panels: Vec<(Page, fltk::group::Group)>,
    composer: Option<TextEditor>,
    redraw: bool,
    notice: String,
    draft: TextBuffer,
    transcript: TextBuffer,
    transcript_style: TextBuffer,
    activity: activity::View,
    viewer: Option<fltk::text::TextDisplay>,
    editor: Editor,
    editor_cursor: i32,
    diff: String,
    preview: TextBuffer,
    preview_style: TextBuffer,
    stop: Option<Stop>,
    opening: Option<Stop>,
    busy: bool,
    items: Vec<Item>,
    detail: Option<Detail>,
    request: Option<(u64, bool)>,
    sync: bool,
    refresh_pending: bool,
    settings: Settings,
    preferences: bool,
    section: preferences::Section,
    profile: usize,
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
            && confirm(
                &format!("OpenCode requests permission\n\n{details}"),
                "Allow once",
            );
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
pub fn run() -> Result<()> {
    let app = app::App::default().with_scheme(app::Scheme::Gtk);
    app::set_scrollbar_size(10);
    app::set_visible_focus(true);
    let (_, rx) = app::channel::<Task>();
    let home = crate::profile::data_home()?;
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
            (sw as i32 - 60).clamp(960, 1240),
            (sh as i32 - 80).clamp(620, 800),
        )
        .with_label("Zee")
        .center_screen();
    win.set_color(BG);
    win.size_range(960, 620, 0, 0);
    win.make_resizable(true);
    if let Ok(icon) = fltk::image::PngImage::from_data(include_bytes!("../../assets/128x128.png")) {
        win.set_icon(Some(icon));
    }
    win.set_callback(|_| {
        post(|u| {
            if u.ready_to_leave()? {
                u.win.hide();
            }
            Ok(())
        })
    });
    let mut prev = (win.w(), win.h());
    win.resize_callback(move |_, _, _, w, h| {
        if prev != (w, h) {
            prev = (w, h);
            post(|u| {
                u.redraw = true;
                Ok(())
            })
        }
    });
    win.handle(|_, ev| {
        if matches!(ev, Event::Focus | Event::Show) {
            post(|u| {
                u.detect_theme(false);
                Ok(())
            });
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
        home,
        repo: None,
        chats: vec![],
        selected: None,
        accounts: [Account::Unchecked; ALL.len() + 1],
        provider: Provider::Codex,
        page: Page::Setup,
        panels: vec![],
        composer: None,
        redraw: true,
        notice: String::new(),
        draft: TextBuffer::default(),
        transcript: readonly(),
        transcript_style: readonly(),
        activity: activity::View::default(),
        viewer: None,
        editor: Editor::new(),
        editor_cursor: 0,
        diff: String::new(),
        preview: readonly(),
        preview_style: readonly(),
        stop: None,
        opening: None,
        busy: false,
        items: vec![],
        detail: None,
        request: None,
        sync: false,
        refresh_pending: false,
        settings,
        preferences: false,
        section: Default::default(),
        profile: 0,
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
    };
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
        u.open_project(src, true);
    } else if let Some(path) = arg {
        u.open_project(projects::Source::Folder(path.into()), false);
    } else if u.settings.restore
        && let Ok(bytes) = fs::read(u.home.join("last.json"))
        && let Ok(path) = serde_json::from_slice::<PathBuf>(&bytes)
    {
        u.open_project(projects::Source::Folder(path), true);
    }
    u.detect_theme(true);
    paint(&mut u);
    u.win.show();
    app::add_timeout3(4., |h| {
        post(|u| {
            u.poll(false);
            Ok(())
        });
        app::repeat_timeout3(4., h);
    });
    loop {
        // Only the active chat needs a clock. No timers or polling when idle.
        if u.stop.is_some() && u.activity.widget.is_some() && u.win.shown() {
            let _ = app::wait_for(0.22);
            if !u.win.shown() {
                break;
            }
            u.activity.tick(&mut u.viewer);
        } else if !app.wait() {
            break;
        }
        while let Some(task) = rx.recv() {
            if let Err(e) = task(&mut u) {
                u.notice = format!("{e:#}");
                u.redraw = true;
                dialog::alert_default(&u.notice);
            }
        }
        if u.redraw && u.win.shown() {
            paint(&mut u)
        }
    }
    harness::opencode::release();
    Ok(())
}

impl Ui {
    fn repo(&self) -> Result<Repo> {
        self.repo.clone().context("Choose a repository first")
    }
    fn chat(&self) -> Result<Chat> {
        self.selected
            .and_then(|i| self.chats.get(i))
            .cloned()
            .context("Start a chat first")
    }
    fn active(&self) -> Result<Chat> {
        let c = self.chat()?;
        ensure!(!c.done, "This chat is archived");
        Ok(c)
    }
    fn idle(&self) -> Result<()> {
        ensure!(
            !self.busy,
            "Wait for this operation to finish or stop the active turn"
        );
        Ok(())
    }
    fn saved(&self) -> Result<()> {
        ensure!(!self.editor.dirty(), "Save your editor changes first");
        Ok(())
    }
    fn ready_to_leave(&self) -> Result<bool> {
        self.idle()?;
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
    fn toggle_settings(&mut self) -> Result<()> {
        self.idle()?;
        self.preferences = !self.preferences;
        self.profile = self.provider as usize;
        self.section = Default::default();
        self.managed = Vec::new();
        self.redraw = true;
        if self.preferences {
            self.detect_theme(true);
        }
        Ok(())
    }
    fn save_settings(&mut self, next: Settings) -> Result<()> {
        workspace::save(&self.home.join("settings.json"), &next)?;
        if self.settings.agents[Provider::OpenCode as usize].power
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
    fn check_account(&mut self, index: usize) {
        if self.accounts[index] == Account::Checking {
            return;
        }
        let provider = index.checked_sub(1).map(|k| ALL[k]);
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
                } else if let Some(p) = provider
                    && state == Account::Connected
                    && !u.busy
                    && (u.preferences || u.page == Page::Setup)
                    && !u.chat().is_ok_and(|c| c.done)
                {
                    u.switch(p)?;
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
        self.notice = format!("Checking {}", p.name());
        self.redraw = true;
        let slot = p as usize + 1;
        self.accounts[slot] = Account::Checking;
        thread::spawn(move || {
            let state = harness::check(Some(p));
            post(move |u| {
                u.busy = false;
                u.accounts[slot] = state;
                u.notice.clear();
                u.redraw = true;
                if state != Account::Connected {
                    u.preferences = true;
                    u.section = Default::default();
                    u.notice = format!(
                        "{} needs setup. Your draft is saved in this window.",
                        p.name()
                    );
                    return Ok(());
                }
                resume(u)
            });
        });
    }
    fn install(&mut self, repo: Repo, chats: Vec<Chat>) -> Result<()> {
        self.epoch += 1;
        self.sync = false;
        self.refresh_pending = false;
        self.items.clear();
        self.request = None;
        self.detail = None;
        self.failures = 0;
        self.last = None;
        self.sync_error.clear();
        self.archive = false;
        self.chats = chats;
        self.repo = Some(repo);
        self.notice.clear();
        self.select(self.chats.iter().position(|c| !c.done))?;
        self.page = Page::Setup;
        self.redraw = true;
        Ok(())
    }
    fn start(&mut self) -> Result<()> {
        let r = self.repo()?;
        workspace::save(&self.home.join("last.json"), &r.root)?;
        self.page = if r.local { Page::Code } else { Page::Chat };
        self.redraw = true;
        self.start_github();
        self.poll(true);
        Ok(())
    }
    fn select(&mut self, i: Option<usize>) -> Result<()> {
        self.draft.set_text("");
        self.select_preserving_draft(i)
    }
    fn select_preserving_draft(&mut self, i: Option<usize>) -> Result<()> {
        harness::opencode::release_async();
        self.selected = i;
        self.editor.reset();
        self.editor_cursor = 0;
        self.diff.clear();
        self.reload_transcript()?;
        self.page = Page::Chat;
        self.redraw = true;
        Ok(())
    }
    fn reload_transcript(&mut self) -> Result<()> {
        self.activity = activity::View::default();
        self.viewer = None;
        self.transcript.set_text("");
        self.transcript_style.set_text("");
        if let Some(index) = self.selected {
            let c = &self.chats[index];
            self.provider = c.provider;
            let (messages, trimmed) = harness::history(&self.repo()?.log(c))?;
            if trimmed {
                self.line(
                    "Status",
                    "Showing the first and most recent messages. Full history is saved locally.",
                );
            }
            for msg in messages {
                self.line(&msg.role, &msg.text);
            }
        }
        Ok(())
    }
    fn line(&mut self, role: &str, text: &str) {
        let title = format!("{}\n", role);
        self.transcript_style
            .append(&(if role == "You" { "B" } else { "C" }).repeat(title.len()));
        self.transcript.append(&title);
        if !text.is_empty() {
            self.fragment(&format!("{text}\n\n"));
        }
    }
    fn fragment(&mut self, s: &str) {
        let s = if s.contains('\0') {
            std::borrow::Cow::Owned(s.replace('\0', "�"))
        } else {
            std::borrow::Cow::Borrowed(s)
        };
        self.transcript_style.append(&"A".repeat(s.len()));
        // Keep the live text and style buffers bounded, including during a
        // single long turn. Never split a UTF-8 sequence when clipping.
        if self.transcript.length() > 768 * 1024 {
            let mut end = self.transcript.length() - 384 * 1024;
            while self.transcript.byte_at(end) & 0xc0 == 0x80 {
                end += 1;
            }
            self.transcript_style.remove(0, end);
            self.transcript.remove(0, end);
        }
        self.transcript.append(&s);
        if let Some(d) = &mut self.viewer {
            d.set_insert_position(self.transcript.length());
            d.show_insert_position();
        }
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
        self.redraw = true;
        thread::spawn(move || {
            let created = r.create("New chat", p);
            post(move |u| {
                u.busy = false;
                u.redraw = true;
                u.notice.clear();
                let chat = created?;
                u.archive = false;
                u.chats.insert(0, chat);
                if u.selected.is_none() && page != Page::Chat {
                    // Opening Code or Changes for the first time materializes
                    // the draft's checkout. It is still the same conversation.
                    u.select_preserving_draft(Some(0))?;
                } else {
                    u.select(Some(0))?;
                }
                if let Some(input) = input {
                    u.draft.set_text(&input);
                    u.send()?;
                } else if find_file {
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
            Account::Connected => Ok(()),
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
        if matches!(
            self.accounts[p as usize + 1],
            Account::Unchecked | Account::SignIn | Account::Missing
        ) {
            self.check_on_demand(p, move |u| u.switch(p));
            return Ok(());
        }
        self.require_account(p)?;
        if p == self.provider {
            return Ok(());
        }
        if let Some(i) = self.selected {
            if (self.transcript.length() > 0 || !self.chats[i].notes.is_empty())
                && !confirm(
                    &format!(
                        "Send shared chat history and pinned notes to {} with your next message?",
                        p.name()
                    ),
                    "Switch",
                )
            {
                return Ok(());
            }
            let mut c = self.active()?;
            c.provider = p;
            self.repo()?.write(&c)?;
            self.chats[i] = c;
        }
        harness::opencode::release_async();
        self.activity = activity::View::default();
        self.provider = p;
        self.notice.clear();
        self.redraw = true;
        Ok(())
    }
    fn send(&mut self) -> Result<()> {
        self.idle()?;
        self.saved()?;
        if self.preferences || self.page != Page::Chat {
            return Ok(());
        }
        let input = read_range(&self.draft, 0, self.draft.length().min(32769));
        ensure!(
            !input.trim().is_empty() && input.len() <= 32768,
            "Enter a message up to 32 KiB"
        );
        if matches!(
            self.accounts[self.provider as usize + 1],
            Account::Unchecked | Account::SignIn | Account::Missing
        ) {
            self.check_on_demand(self.provider, Ui::send);
            return Ok(());
        }
        self.require_account(self.provider)?;
        let repo = self.repo()?;
        if self.selected.is_none() {
            return self.prepare_chat(Some(input), Page::Chat, false);
        }
        let mut c = self.active()?;
        if c.title == "New chat" {
            c.title = input
                .trim()
                .lines()
                .next()
                .unwrap_or("")
                .chars()
                .take(64)
                .collect();
            repo.write(&c)?;
            self.chats[self.selected.unwrap()] = c.clone();
        }
        if self.transcript.length() > 512 * 1024 {
            self.reload_transcript()?;
        }
        self.draft.set_text("");
        self.line("You", &input);
        self.line(c.provider.name(), "");
        self.busy = true;
        self.redraw = true;
        self.notice = format!("{} is working", c.provider.name());
        let options = self.settings.agents[c.provider as usize].clone();
        let stop = Stop::default();
        self.stop = Some(stop.clone());
        let progress = self.activity.begin();
        thread::spawn(move || {
            let mut text = String::new();
            let flush = |text: &mut String| {
                let part = std::mem::take(text);
                let ack = (part.len() >= 128 * 1024).then(|| std::sync::mpsc::sync_channel(1));
                let (tx, rx) = ack.unzip();
                post(move |u| {
                    u.fragment(&part);
                    if let Some(tx) = tx {
                        let _ = tx.send(());
                    }
                    Ok(())
                });
                if let Some(rx) = rx {
                    let _ = rx.recv_timeout(Duration::from_secs(2));
                }
                Instant::now()
            };
            let mut tick = None;
            let outcome =
                harness::run_turn(&repo, &c, &input, &stop, &options, &progress, |part| {
                    text.push_str(part);
                    if !text.is_empty()
                        && (text.len() >= 128 * 1024
                            || tick.is_none_or(|at: Instant| {
                                at.elapsed() >= Duration::from_millis(33)
                            }))
                    {
                        tick = Some(flush(&mut text));
                    }
                });
            if !text.is_empty() {
                flush(&mut text);
            }
            post(move |u| {
                u.busy = false;
                let stopped = stop.load(Ordering::Acquire);
                u.activity.mark(if stopped {
                    Step::Stopped
                } else if outcome.is_ok() {
                    Step::Complete
                } else {
                    Step::Failed
                });
                u.stop = None;
                u.redraw = true;
                if let Err(e) = outcome {
                    u.notice = if stopped {
                        "Stopped. Check any changes before retrying.".into()
                    } else {
                        format!("{e:#}")
                    };
                    // A cancelled stream can stop in the middle of a word.
                    // Keep the local status distinct from the agent's text.
                    if u.transcript.length() > 0
                        && u.transcript.byte_at(u.transcript.length() - 1) != b'\n'
                    {
                        u.fragment("\n\n");
                    }
                    u.line("Status", &u.notice.clone());
                    if u.draft.length() == 0 {
                        u.draft.set_text(&input);
                    }
                } else {
                    u.notice = "Reply complete".into();
                    u.fragment("\n\n");
                }
                u.diff.clear();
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
                let id = u.chat().ok().map(|c| c.id);
                u.chats = repo.chats()?;
                u.selected = u.chats.iter().position(|c| Some(&c.id) == id.as_ref());
                if u.chat().is_ok_and(|c| c.done) {
                    u.page = Page::Chat;
                    u.archive = true;
                    u.editor.reset();
                }
                u.poll(true);
                u.notice = result?;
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
        self.diff = self.repo()?.diff(&c)?;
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
        workspace::write_file(
            &dir,
            &self.editor.rel,
            self.editor.original.as_deref(),
            &text,
        )?;
        self.editor.original = Some(text);
        self.notice = "Saved".into();
        self.redraw = true;
        Ok(())
    }
    fn find(&mut self) -> Result<()> {
        if self.page != Page::Code {
            return Ok(());
        }
        if let Some(w) = &mut self.editor.widget
            && let Some(query) = ask("Find in file", "")
        {
            let pos = w.insert_position();
            let buf = &mut self.editor.buf;
            if let Some(i) = buf
                .search_forward(pos, &query, true)
                .or_else(|| buf.search_forward(0, &query, true))
            {
                buf.select(i, i + query.len() as i32);
                w.set_insert_position(i + query.len() as i32);
                w.show_insert_position();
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
        let interval = if !self.win.visible() || !self.win.has_focus() && app::focus().is_none() {
            60
        } else {
            12
        };
        let delay = if self.failures == 0 {
            interval
        } else {
            (15u64 << self.failures.min(5)).min(300)
        };
        if !force
            && self
                .last
                .is_some_and(|t| t.elapsed() < Duration::from_secs(delay))
        {
            return;
        }
        self.sync = true;
        let epoch = self.epoch;
        let detail = if self.page == Page::GitHub {
            self.request
        } else {
            None
        };
        let linked: Vec<_> = self
            .chats
            .iter()
            .filter(|c| !c.done && c.pr.is_some())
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
                    && let Some(i) = u.chats.iter().position(|c| c.id == id && !c.done)
                    && (u.selected != Some(i) || (!u.editor.dirty() && u.draft.length() == 0))
                {
                    let c = &mut u.chats[i];
                    if repo.finish(c, Some(&sha)).is_ok() {
                        u.notice = "Merged on GitHub. Clean worktree removed.".into();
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
