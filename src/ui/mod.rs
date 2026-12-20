mod design;
mod editor;
use editor::{Editor, read_range, readonly};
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
    accounts: [Account; 4],
    provider: Provider,
    page: Page,
    panels: Vec<(Page, fltk::group::Group)>,
    composer: Option<TextEditor>,
    redraw: bool,
    notice: String,
    draft: TextBuffer,
    transcript: TextBuffer,
    transcript_style: TextBuffer,
    viewer: Option<fltk::text::TextDisplay>,
    editor: Editor,
    diff: String,
    preview: TextBuffer,
    preview_style: TextBuffer,
    stop: Option<Stop>,
    busy: bool,
    items: Vec<Item>,
    detail: Option<Detail>,
    request: Option<(u64, bool)>,
    sync: bool,
    refresh_pending: bool,
    probing: bool,
    epoch: u64,
    last: Option<Instant>,
    sync_error: String,
    failures: u32,
    rotation: usize,
    archive: bool,
}
pub fn run() -> Result<()> {
    let app = app::App::default().with_scheme(app::Scheme::Gtk);
    app::background(30, 33, 39);
    app::background2(23, 26, 31);
    app::foreground(232, 234, 239);
    app::set_scrollbar_size(10);
    app::set_visible_focus(true);
    let (_, rx) = app::channel::<Task>();
    let home = std::env::var_os("ZEE_DATA").map(PathBuf::from).unwrap_or(
        dirs::data_local_dir()
            .context("Local data folder unavailable")?
            .join("zee-native"),
    );
    workspace::private(&home)?;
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
        if matches!(ev, Event::Shortcut | Event::KeyDown) && app::is_event_command() {
            let k = app::event_key();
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
        accounts: [Account::Unchecked; 4],
        provider: Provider::Codex,
        page: Page::Setup,
        panels: vec![],
        composer: None,
        redraw: true,
        notice: String::new(),
        draft: TextBuffer::default(),
        transcript: readonly(),
        transcript_style: readonly(),
        viewer: None,
        editor: Editor::new(),
        diff: String::new(),
        preview: readonly(),
        preview_style: readonly(),
        stop: None,
        busy: false,
        items: vec![],
        detail: None,
        request: None,
        sync: false,
        refresh_pending: false,
        probing: false,
        epoch: 0,
        last: None,
        sync_error: String::new(),
        failures: 0,
        rotation: 0,
        archive: false,
    };
    let arg = std::env::args_os().nth(1).map(PathBuf::from);
    let previous = fs::read(u.home.join("last.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<PathBuf>(&b).ok());
    let returning = arg.is_none();
    if let Some(p) = arg.or(previous) {
        match u.open(&p) {
            Ok(()) if returning => u.page = Page::Chat,
            Ok(()) => {}
            Err(err) => u.notice = format!("{err:#}"),
        }
    }
    u.probe();
    paint(&mut u);
    u.win.show();
    app::add_timeout3(4., |h| {
        post(|u| {
            u.poll(false);
            Ok(())
        });
        app::repeat_timeout3(4., h);
    });
    while app.wait() {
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
    // Run one CLI at a time. Returning to an existing chat should never
    // launch the other two runtimes just to populate the accounts screen.
    fn probe(&mut self) {
        if self.page == Page::Setup || self.selected.is_none() {
            self.accounts = [Account::Checking; 4];
        } else {
            self.accounts[self.provider as usize + 1] = Account::Checking;
            if self.repo.as_ref().is_some_and(|r| r.github.is_some()) {
                self.accounts[0] = Account::Checking;
            }
        }
        self.redraw = true;
        self.next_probe();
    }
    fn next_probe(&mut self) {
        if self.probing {
            return;
        }
        let active = self.provider as usize + 1;
        let Some(i) = [active, 0, 1, 2, 3]
            .into_iter()
            .find(|&i| self.accounts[i] == Account::Checking)
        else {
            return;
        };
        self.probing = true;
        let provider = i.checked_sub(1).map(|k| ALL[k]);
        thread::spawn(move || {
            let state = harness::check(provider);
            post(move |u| {
                u.probing = false;
                u.accounts[i] = state;
                if let Some(p) = provider
                    && state == Account::Connected
                    && u.selected.is_none()
                    && u.draft.length() == 0
                    && !u.busy
                    && u.accounts[u.provider as usize + 1] != Account::Connected
                {
                    u.provider = p;
                    u.redraw = true;
                }
                if u.page == Page::Setup || (i == 0 && u.page == Page::GitHub) {
                    u.redraw = true;
                }
                if i == 0 {
                    u.poll(true);
                }
                u.next_probe();
                Ok(())
            });
        });
    }
    fn check_on_demand(
        &mut self,
        p: Provider,
        resume: impl FnOnce(&mut Ui) -> Result<()> + Send + Sync + 'static,
    ) {
        self.busy = true;
        self.notice = format!("Checking {}", p.name());
        self.redraw = true;
        let slot = p as usize + 1;
        thread::spawn(move || {
            let state = harness::check(Some(p));
            post(move |u| {
                u.busy = false;
                u.accounts[slot] = state;
                u.notice.clear();
                u.redraw = true;
                resume(u)
            });
        });
    }
    fn open(&mut self, path: &Path) -> Result<()> {
        let repo = Repo::open(path, &self.home)?;
        let chats = repo.chats()?;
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
        self.page = Page::Chat;
        self.redraw = true;
        self.poll(true);
        Ok(())
    }
    fn select(&mut self, i: Option<usize>) -> Result<()> {
        self.selected = i;
        self.editor.reset();
        self.diff.clear();
        self.draft.set_text("");
        self.reload_transcript()?;
        self.page = Page::Chat;
        self.redraw = true;
        Ok(())
    }
    fn reload_transcript(&mut self) -> Result<()> {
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
        let title = format!("{}\n", role.to_uppercase());
        self.transcript_style
            .append(&(if role == "You" { "B" } else { "C" }).repeat(title.len()));
        self.transcript.append(&title);
        if !text.is_empty() {
            self.fragment(&format!("{text}\n\n"));
        }
    }
    fn fragment(&mut self, s: &str) {
        let s = s.replace('\0', "�");
        self.transcript_style.append(&"A".repeat(s.len()));
        self.transcript.append(&s);
        if let Some(d) = &mut self.viewer {
            d.set_insert_position(self.transcript.length());
            d.show_insert_position();
        }
    }
    fn new_chat(&mut self) -> Result<()> {
        if self.page == Page::Setup {
            return Ok(());
        }
        if !self.ready_to_leave()? {
            return Ok(());
        }
        self.prepare_chat(None)
    }
    fn prepare_chat(&mut self, input: Option<String>) -> Result<()> {
        let r = self.repo()?;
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
                u.select(Some(0))?;
                if let Some(input) = input {
                    u.draft.set_text(&input);
                    u.send()?;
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
                "Connect {} in Project & accounts, then click Check again. Your chat and draft are unchanged.",
                p.name()
            ),
            Account::Missing => anyhow::bail!(
                "Install {} in Project & accounts, then click Check again. Your chat and draft are unchanged.",
                p.name()
            ),
        }
    }
    fn switch(&mut self, p: Provider) -> Result<()> {
        self.idle()?;
        if self.accounts[p as usize + 1] == Account::Unchecked {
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
        self.provider = p;
        self.redraw = true;
        Ok(())
    }
    fn send(&mut self) -> Result<()> {
        self.idle()?;
        self.saved()?;
        if self.page != Page::Chat {
            return Ok(());
        }
        let input = read_range(&self.draft, 0, self.draft.length().min(32769));
        ensure!(
            !input.trim().is_empty() && input.len() <= 32768,
            "Enter a message up to 32 KiB"
        );
        if self.accounts[self.provider as usize + 1] == Account::Unchecked {
            self.check_on_demand(self.provider, Ui::send);
            return Ok(());
        }
        self.require_account(self.provider)?;
        let repo = self.repo()?;
        if self.selected.is_none() {
            return self.prepare_chat(Some(input));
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
        let stop = Stop::default();
        self.stop = Some(stop.clone());
        thread::spawn(move || {
            let mut text = String::new();
            let flush = |text: &mut String| {
                let part = std::mem::take(text);
                post(move |u| {
                    u.fragment(&part);
                    Ok(())
                });
                Instant::now()
            };
            let mut tick = Instant::now();
            let outcome = harness::turn(&repo, &c, &input, &stop, |part| {
                text.push_str(part);
                if tick.elapsed() > Duration::from_millis(50) {
                    tick = flush(&mut text);
                }
            });
            if !text.is_empty() {
                flush(&mut text);
            }
            post(move |u| {
                u.busy = false;
                u.stop = None;
                u.redraw = true;
                if let Err(e) = outcome {
                    u.notice = format!("{e:#}");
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
        if !self.editor.dirty() {
            return Ok(());
        }
        let dir = self.repo()?.checked(&self.active()?)?;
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
        if self.accounts[0] != Account::Connected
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
