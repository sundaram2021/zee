use super::*;
use fltk::{
    draw,
    group::{Group, Scroll, ScrollType},
};
use harness::DurationLimit;

const PAGE_SIZE: usize = 3;

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum Section {
    #[default]
    General,
    Editor,
    Agents,
    Worktrees,
    GitHub,
}
impl Ui {
    pub(super) fn choose_access(&mut self, p: Provider) -> Result<()> {
        self.idle()?;
        let modes = [Access::Restricted, Access::Default, Access::Full];
        let rows = modes.map(|mode| {
            format!(
                "{}   ·   {}",
                mode.name(),
                match mode {
                    Access::Restricted if mode.check(p).is_err() => "Unavailable for this agent",
                    Access::Restricted => "Inspect and plan only",
                    Access::Default => "Work with standard permissions",
                    Access::Full if mode.check(p).is_err() => "Requires Codex app-server",
                    Access::Full => "Confirm each send · resets on restart",
                }
            )
        });
        let Some(choice) = picker::preference(
            "Agent access",
            rows.to_vec(),
            modes
                .iter()
                .position(|m| *m == self.settings.access)
                .unwrap_or_default(),
        ) else {
            return Ok(());
        };
        let Some(index) = rows.iter().position(|row| row == &choice) else {
            return Ok(());
        };
        let access = modes[index];
        access.check(p)?;
        self.save_settings(Settings {
            access,
            ..self.settings.clone()
        })
    }

    pub(super) fn choose_model(&mut self, p: Provider) -> Result<()> {
        if self.stop.is_some() {
            // Use only remembered models; never clear the live turn's busy flag.
            return self.model_picker(p, vec![]);
        }
        self.idle()?;
        let repo = self.repo.clone();
        let chat = self.active().ok();
        self.busy = true;
        thread::spawn(move || {
            let project = repo
                .filter(|_| p == Provider::OpenCode)
                .and_then(|repo| match chat {
                    Some(c) => repo.checked(&c).ok(),
                    None => Some(repo.root),
                });
            let suggestions = harness::models::suggestions(p, project.as_deref());
            post(move |u| {
                u.busy = false;
                u.model_picker(p, suggestions)
            });
        });
        Ok(())
    }

    fn model_picker(
        &mut self,
        p: Provider,
        suggestions: Vec<(String, &'static str)>,
    ) -> Result<()> {
        let i = p as usize;
        let current = &self.settings.agents[i].model;
        let mut rows = vec!["Provider default".to_owned(), "Custom model ID…".to_owned()];
        let mut ids = Vec::new();
        for model in std::iter::once(current).chain(self.settings.recent_models[i].iter().take(6)) {
            if !model.is_empty() && !ids.contains(model) {
                let label = if model == current {
                    "Current"
                } else {
                    "Recent"
                };
                rows.push(format!("{model}   ·   {label}"));
                ids.push(model.clone());
            }
        }
        for (model, source) in suggestions {
            if !ids.contains(&model) {
                rows.push(format!("{model}   ·   {source}"));
                ids.push(model);
            }
        }
        let initial = if current.is_empty() { 0 } else { 2 };
        let anchor = if self.preferences {
            picker::Anchor::focused()
        } else {
            picker::Anchor::composer(self, 170)
        };
        let rows = std::rc::Rc::new(rows);
        let Some(index) = picker::select_index("Choose model", rows.clone(), anchor, initial)
        else {
            return Ok(());
        };
        let model = match index {
            0 => String::new(),
            1 => {
                let title = if p == Provider::OpenCode {
                    "OpenCode · provider/model ID"
                } else {
                    "Model ID or alias supported by your CLI"
                };
                let Some(id) = sheet::input(title, current) else {
                    return Ok(());
                };
                id.trim().to_owned()
            }
            _ => ids[index - 2].clone(),
        };
        let mut next = self.settings.clone();
        let opt = &mut next.agents[i];
        opt.model = model;
        if p == Provider::OpenCode && opt.model.is_empty() {
            opt.effort.clear();
        }
        opt.validate(p)?;
        let recent = &mut next.recent_models[i];
        for id in [current, &opt.model] {
            if !id.is_empty() {
                recent.retain(|s| s != id);
                recent.insert(0, id.clone());
            }
        }
        recent.truncate(6);
        self.save_settings(next)
    }
    pub(super) fn agent_settings(&mut self) -> Result<()> {
        self.idle()?;
        self.section = Section::Agents;
        self.toggle_settings()
    }
    pub(super) fn section(&mut self, tab: Section) -> Result<()> {
        self.idle()?;
        self.section = tab;
        self.profile = None;
        self.managed.clear();
        self.tree_page = 0;
        self.redraw = true;
        if tab == Section::Worktrees {
            self.refresh_worktrees()?;
        }
        Ok(())
    }
    fn refresh_worktrees(&mut self) -> Result<()> {
        self.idle()?;
        let Some(repo) = self.repo.clone() else {
            return Ok(());
        };
        self.busy = true;
        self.redraw = true;
        thread::spawn(move || {
            let res = repo.managed();
            post(move |u| {
                u.busy = false;
                u.redraw = true;
                u.managed = res?;
                u.tree_page = u
                    .tree_page
                    .min(u.managed.len().saturating_sub(1) / PAGE_SIZE);
                Ok(())
            })
        });
        Ok(())
    }
    fn remove_tree(&mut self, index: usize) -> Result<()> {
        self.idle()?;
        let mut c = self
            .managed
            .get(index)
            .cloned()
            .context("Refresh the worktree list")?;
        if self.chat().is_ok_and(|selected| selected.id() == c.id) {
            self.saved()?;
            ensure!(
                self.draft.length() == 0,
                "Send or clear the unsent draft first."
            );
        }
        let repo = self.repo()?;
        if !confirm(
            &format!(
                "Remove the clean worktree for “{}”?\nBranch: {}\n{}\n\nThe branch and chat history will stay on this device.",
                c.title,
                c.branch(),
                repo.tree(&c).display()
            ),
            "Remove",
        ) {
            return Ok(());
        }
        self.busy = true;
        self.redraw = true;
        thread::spawn(move || {
            let result = repo.finish(&mut c, None);
            post(move |u| {
                u.busy = false;
                u.redraw = true;
                if !c.done {
                    return result;
                }
                let active = u.chat().is_ok_and(|s| s.id() == c.id);
                let selected = u.chat().ok().map(|s| s.id().to_owned());
                u.chats = repo.chat_list()?;
                u.selected = u
                    .chats
                    .iter()
                    .position(|s| Some(s.id()) == selected.as_deref());
                if active {
                    u.editor.reset();
                    u.page = Page::Chat;
                    u.archive = true;
                    u.diff.clear();
                }
                u.refresh_worktrees()?;
                result?;
                u.notice = "Worktree removed. Branch and chat kept.".into();
                Ok(())
            })
        });
        Ok(())
    }
}

pub(super) struct SettingsWindow {
    win: Window,
    chrome: Group,
    pane: Scroll,
    mark: usize,
    page: (Section, Option<usize>, usize),
}

impl SettingsWindow {
    fn new(parent: &Window) -> Self {
        let mut win = Window::new(
            parent.x() + (parent.w() - 880) / 2,
            parent.y() + (parent.h() - 560) / 2,
            880,
            560,
            "Settings",
        );
        win.make_modal(true);
        win.set_color(BG);
        let chrome = Group::new(0, 0, 880, 560, None);
        chrome.end();
        let mut pane = Scroll::new(180, 0, 700, 504, None);
        pane.set_type(ScrollType::Vertical);
        pane.set_frame(FrameType::FlatBox);
        pane.set_color(BG);
        pane.end();
        win.end();
        win.make_resizable(true);
        win.size_range(820, 340, 0, 0);
        win.set_callback(|_| post(close));
        win.handle(|_, ev| {
            if matches!(ev, Event::Focus | Event::Show) {
                post(Ui::account_focus);
            }
            if matches!(ev, Event::Shortcut | Event::KeyDown) {
                if app::event_key() == Key::Escape {
                    post(close);
                    return true;
                }
                if app::is_event_command() && app::event_key() == Key::from_char(',') {
                    return true;
                }
            }
            false
        });
        let mut size = (880, 560);
        win.resize_callback(move |_, _, _, w, h| {
            if size != (w, h) {
                size = (w, h);
                post(|u| {
                    u.redraw |= u.preferences;
                    Ok(())
                });
            }
        });
        Self {
            win,
            chrome,
            pane,
            mark: 0,
            page: (Section::General, None, 0),
        }
    }
    fn clear(&mut self) {
        lifetime::retire(self.mark);
        self.pane.scroll_to(0, 0);
        self.chrome.clear();
        self.pane.clear();
    }
    pub(super) fn dismiss(&mut self) {
        if self.win.shown() {
            self.win.hide();
            self.clear();
        }
    }
}

fn close(u: &mut Ui) -> Result<()> {
    if u.preferences {
        u.toggle_settings()?;
    }
    Ok(())
}

pub(super) fn paint(u: &mut Ui) {
    u.redraw = false;
    let mut settings = u
        .settings_window
        .take()
        .unwrap_or_else(|| SettingsWindow::new(&u.win));
    let page = (u.section, u.profile, u.tree_page);
    let offset = if settings.win.shown() && settings.page == page {
        settings.pane.yposition()
    } else {
        0
    };
    if settings.win.shown() {
        settings.clear();
    } else {
        settings.mark = lifetime::mark();
    }
    settings.page = page;
    let (w, h) = (settings.win.w(), settings.win.h());
    settings.chrome.resize(0, 0, w, h);
    settings.chrome.begin();
    let title = chrome(u, w, h);
    settings.chrome.end();
    settings.pane.resize(180, 0, w - 180, h - 56);
    settings.pane.begin();
    let (x, y, width) = (204, 20, w - 228);
    rect(180, 0, 1, 1, 0, BG);
    label(x, y, width - 150, 32, title, 20, FG, BOLD);
    match u.section {
        Section::General => general(u, x, y, width),
        Section::Editor => editor(u, x, y, width),
        Section::Agents => {
            if let Some(i) = u.profile {
                options(u, x, y, width, i)
            } else {
                agents(u, x, y, width)
            }
        }
        Section::Worktrees => worktrees(u, x, y, width),
        Section::GitHub => github(u, x, y, width),
    }
    settings.pane.end();
    settings.win.end();
    let bars = [
        settings.pane.scrollbar().as_widget_ptr(),
        settings.pane.hscrollbar().as_widget_ptr(),
    ];
    let bottom = (0..settings.pane.children())
        .filter_map(|i| settings.pane.child(i))
        .filter(|child| !bars.contains(&child.as_widget_ptr()))
        .map(|child| child.y() + child.h())
        .max()
        .unwrap_or_default();
    settings
        .pane
        .scroll_to(0, offset.clamp(0, (bottom - settings.pane.h()).max(0)));
    if !settings.win.shown() {
        settings.win.show();
    }
    settings.win.redraw();
    u.settings_window = Some(settings);
}

fn chrome(u: &Ui, w: i32, h: i32) -> &'static str {
    rect(0, 0, 180, h, 0, SIDE);
    rect(179, 0, 1, h, 0, LINE);
    label(22, 18, 144, 32, "Settings", 18, FG, BOLD);
    if let Some(repo) = &u.repo {
        let mut scope = repo
            .root
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        if let Ok(c) = u.chat() {
            scope.push_str(&format!("   /   {}", c.branch()));
        }
        label(20, h - 47, 146, 34, &scope, 13, SUB, FONT);
    }
    let mut title = "";
    for (i, (name, icon, tab)) in [
        ("General", "Settings", Section::General),
        ("Editor", "Code", Section::Editor),
        ("Agents", "Chat", Section::Agents),
        ("Worktrees", "Changes", Section::Worktrees),
        ("GitHub", "GitHub", Section::GitHub),
    ]
    .into_iter()
    .enumerate()
    {
        let selected = tab == u.section;
        let mut b = button(12, 68 + i as i32 * 42, 156, 38, name, BG, FG, move |u| {
            u.section(tab)
        });
        b.draw(move |b| {
            let (x, y) = (b.x(), b.y());
            let color = if selected { FG } else { SUB };
            let hover = app::belowmouse::<fltk::widget::Widget>()
                .is_some_and(|v| v.as_widget_ptr() == b.as_widget_ptr());
            draw::draw_rbox(
                x,
                y,
                b.w(),
                b.h(),
                6,
                true,
                if selected {
                    SOFT
                } else if hover || b.value() {
                    TILE
                } else {
                    SIDE
                },
            );
            if b.has_focus() {
                focus_ring(b);
            }
            icons::draw(icon, x + 12, y + 10, 18, color);
            draw::set_draw_color(color);
            draw::set_font(if selected { BOLD } else { FONT }, 13);
            draw::draw_text(name, x + 42, y + 24);
        });
        if selected {
            title = name;
        }
    }
    rect(180, h - 56, w - 180, 1, 0, LINE);
    let notice = if u.notice.is_empty() {
        "Changes save automatically. Your draft stays in chat."
    } else {
        &u.notice
    };
    label(204, h - 49, w - 345, 42, notice, 13, SUB, FONT);
    button(w - 118, h - 45, 94, 34, "Done", ACCENT, ON_ACCENT, close);
    title
}

fn focus_ring(b: &fltk::button::Button) {
    for i in 0..2 {
        draw::draw_rbox(
            b.x() + i,
            b.y() + i,
            b.w() - i * 2,
            b.h() - i * 2,
            6 - i,
            false,
            BLUE,
        );
    }
}

fn row(x: i32, y: i32, w: i32, title: &str, info: &str) {
    rect(x, y, w, 1, 0, LINE);
    label(x, y + 4, w - 196, 21, title, 13, FG, BOLD);
    label(x, y + 24, w - 196, 20, info, 13, SUB, FONT);
}

fn toggle(
    enabled: bool,
    x: i32,
    y: i32,
    w: i32,
    title: &str,
    info: &str,
    field: fn(&mut Settings) -> &mut bool,
) {
    row(x, y, w, title, info);
    button(
        x + w - 84,
        y + 7,
        84,
        34,
        if enabled { "On" } else { "Off" },
        if enabled { TINT } else { SOFT },
        if enabled { ACCENT } else { FG },
        move |u| {
            let mut next = u.settings.clone();
            let value = field(&mut next);
            *value = !*value;
            u.save_settings(next)
        },
    );
}
fn general(u: &Ui, x: i32, y: i32, w: i32) {
    label(x, y + 42, w, 30, "Appearance", 15, FG, BOLD);
    label(
        x,
        y + 70,
        w,
        22,
        "System follows the light or dark theme on this device.",
        13,
        SUB,
        FONT,
    );
    for (idx, theme) in [Theme::System, Theme::Light, Theme::Dark]
        .into_iter()
        .enumerate()
    {
        let card = (w - 24) / 3;
        let px = x + idx as i32 * (card + 12);
        let active = theme == u.settings.theme;
        let mut b = button(px, y + 112, card, 99, theme.name(), TILE, FG, move |u| {
            u.save_settings(Settings {
                theme,
                ..u.settings.clone()
            })
        });
        b.draw(move |b| {
            let (x, y) = (b.x(), b.y());
            draw::draw_rbox(x, y, card, 99, 6, true, if active { TINT } else { SIDE });
            draw::draw_rbox(x, y, card, 99, 6, false, if active { ACCENT } else { LINE });
            if b.has_focus() {
                focus_ring(b);
            }
            let preview = x + (card - 149) / 2;
            for i in 0..2 {
                let dark = theme.dark(i == 1);
                let bg = Color::from_hex(if dark { 0x15171b } else { 0xffffff });
                let stroke = Color::from_hex(if dark { 0x868889 } else { 0xc0bfbd });
                let side = Color::from_hex(if dark { 0x272c34 } else { 0xe8ecf1 });
                draw::push_clip(preview + i * 75, y + 10, 75, 51);
                draw::draw_rbox(preview, y + 10, 149, 51, 5, true, bg);
                draw::draw_rbox(preview, y + 10, 149, 51, 5, false, LINE);
                draw::draw_rect_fill(preview + 5, y + 15, 31, 41, side);
                draw::draw_rect_fill(preview + 43, y + 19, 34, 4, stroke);
                draw::draw_rect_fill(preview + 43, y + 29, 74, 3, side);
                draw::draw_rect_fill(preview + 43, y + 38, 53, 3, side);
                draw::draw_rbox(
                    preview + 116,
                    y + 46,
                    24,
                    8,
                    3,
                    true,
                    Color::from_hex(if dark { 0xffad73 } else { 0xa53d08 }),
                );
                draw::pop_clip();
            }
            icons::draw(theme.name(), x + 14, y + 71, 17, FG);
            draw::set_font(BOLD, 13);
            draw::set_draw_color(FG);
            draw::draw_text(theme.name(), x + 41, y + 85);
            if active {
                icons::draw("Finish", x + card - 32, y + 70, 18, ACCENT);
            }
        });
    }

    toggle(
        u.settings.restore,
        x,
        y + 232,
        w,
        "Reopen last project",
        "Return to your last workspace when Zee starts.",
        |s| &mut s.restore,
    );
    toggle(
        u.settings.auto_update,
        x,
        y + 284,
        w,
        "Automatic updates",
        u.updates.description(u.settings.auto_update),
        |s| &mut s.auto_update,
    );
}
fn editor(u: &Ui, x: i32, y: i32, w: i32) {
    label(x, y + 60, 330, 34, "Editor font size", 14, FG, FONT);
    for d in [-1, 1] {
        button(
            x + w - 124 + (d + 1) * 45,
            y + 60,
            33,
            33,
            if d < 0 { "−" } else { "+" },
            SOFT,
            FG,
            move |u| {
                u.save_settings(Settings {
                    editor_size: (u.settings.editor_size + d).clamp(12, 22),
                    ..u.settings.clone()
                })
            },
        );
    }
    label(
        x + w - 72,
        y + 60,
        40,
        33,
        &u.settings.editor_size.to_string(),
        14,
        FG,
        FONT,
    );

    rect(x, y + 114, w, 80, 6, SIDE);
    label(
        x + 20,
        y + 126,
        w - 40,
        56,
        r#"let message = "Hello, Zee!";"#,
        u.settings.editor_size,
        FG,
        MONO,
    );
    toggle(
        u.settings.line_numbers,
        x,
        y + 214,
        w,
        "Line numbers",
        "Show line numbers alongside the editor.",
        |s| &mut s.line_numbers,
    );
    toggle(
        u.settings.wrap,
        x,
        y + 262,
        w,
        "Wrap long lines",
        "Fit code to the window without changing the file.",
        |s| &mut s.wrap,
    );
}
fn github(u: &Ui, x: i32, y: i32, w: i32) {
    label(
        x,
        y + 36,
        w,
        24,
        "Connect GitHub to work with issues and pull requests.",
        14,
        SUB,
        FONT,
    );
    account(u, x, y + 82, w, 0);
    toggle(
        u.settings.auto_sync,
        x,
        y + 146,
        w,
        "Automatic refresh",
        "Check for updates periodically when connected.",
        |s| &mut s.auto_sync,
    );
    let remote = u
        .repo
        .as_ref()
        .and_then(|r| r.github.as_deref())
        .unwrap_or("No GitHub repository selected");
    label(x, y + 228, w, 24, remote, 15, FG, BOLD);
    label(
        x,
        y + 254,
        w,
        24,
        if u.sync {
            "Refreshing…"
        } else if u.accounts[0] != Account::Connected {
            "Not connected"
        } else if !u.settings.auto_sync {
            "Manual refresh"
        } else {
            "Automatic refresh enabled"
        },
        13,
        SUB,
        FONT,
    );
}
fn agents(u: &Ui, x: i32, y: i32, w: i32) {
    label(
        x,
        y + 32,
        w,
        26,
        "Choose a model for each agent. Only the agent you use starts up.",
        14,
        SUB,
        FONT,
    );
    for i in 1..=ALL.len() {
        account(u, x, y + 76 + (i as i32 - 1) * 48, w, i);
    }
    if u.accounts[1] == Account::SignIn
        && let Ok(Some(home)) = crate::profile::codex()
    {
        label(
            x,
            y + 290,
            w,
            25,
            "Codex's usual profile is read-only. Connect to sign in to a separate, writable profile.",
            13,
            FG,
            FONT,
        );
        label(
            x,
            y + 324,
            w,
            25,
            &home.display().to_string(),
            12,
            SUB,
            MONO,
        );
    }
}
fn account(u: &Ui, x: i32, py: i32, w: i32, i: usize) {
    let p = i.checked_sub(1).map(|k| ALL[k]);
    let name = p.map(Provider::name).unwrap_or("GitHub");
    let selected = p == Some(u.provider);
    let state = u.accounts[i];

    let subtitle = match state {
        Account::Configured => "No login · Use config or connect",
        Account::Unverified => "Login unverified · Can still send",
        Account::Failed => "Check failed · Try again",
        Account::Legacy => "OpenCode 1 · Upgrade required",
        Account::Unchecked if p == Some(Provider::Antigravity) => "Google account",
        Account::Missing | Account::SignIn if p == Some(Provider::Antigravity) => {
            "Google sign-in available"
        }
        Account::Unchecked if p == Some(Provider::OpenCode) => "Use your OpenCode profile",
        Account::Connected if p == Some(Provider::OpenCode) => {
            if selected {
                "OpenCode 2 · Connected"
            } else {
                "Connected to OpenCode"
            }
        }
        Account::Missing if p == Some(Provider::OpenCode) => "Install OpenCode 2",
        Account::Unchecked => {
            if p.is_some() {
                "Not checked"
            } else {
                "Issues and pull requests"
            }
        }
        Account::Checking => "Checking account…",
        Account::Connected => "Connected",
        Account::Missing => "CLI not found",
        Account::SignIn if i == 1 && crate::profile::codex().ok().flatten().is_some() => {
            "Read-only home · Sign in for Zee"
        }
        Account::SignIn => "Sign-in required",
    };

    rect(x, py, w, 1, 0, LINE);
    icons::icon(name, x, py + 13, 22, if selected { ACCENT } else { FG });
    label(x + 34, py + 3, 116, 21, name, 13, FG, BOLD);
    if selected {
        rect(x + 150, py + 4, 72, 20, 6, TINT);
        label(x + 155, py + 4, 65, 20, "Selected", 13, ACCENT, BOLD);
    }
    label(
        x + 34,
        py + 23,
        192,
        21,
        subtitle,
        13,
        if state == Account::Connected {
            MINT
        } else {
            SUB
        },
        FONT,
    );
    if let Some(p) = p {
        let model = &u.settings.agents[i - 1].model;
        let model = if model.is_empty() {
            "Default model"
        } else {
            model
        };
        dropdown(x + 230, py + 10, w - 486, model, FG, move |u| {
            u.choose_model(p)
        })
        .set_tooltip(model);
        button(x + w - 248, py + 8, 78, 32, "Options", TILE, FG, move |u| {
            u.idle()?;
            u.profile = Some(i - 1);
            u.redraw = true;
            Ok(())
        });
    }
    if p == Some(Provider::Antigravity) && state != Account::Connected {
        if u.signing_in.is_some() {
            button(
                x + w - 110,
                py + 8,
                110,
                32,
                "Cancel",
                SOFT,
                FG,
                Ui::google_sign_in,
            );
        } else if state != Account::Checking {
            button(
                x + w - 162,
                py + 8,
                92,
                32,
                "Sign in",
                TINT,
                ACCENT,
                Ui::google_sign_in,
            );
            button(x + w - 64, py + 8, 64, 32, "Check", SOFT, FG, move |u| {
                u.idle()?;
                u.check_account(i);
                Ok(())
            });
        }
        return;
    }
    if p == Some(Provider::OpenCode)
        && matches!(
            state,
            Account::Unchecked
                | Account::Configured
                | Account::SignIn
                | Account::Unverified
                | Account::Failed
        )
    {
        button(
            x + w - 162,
            py + 8,
            82,
            32,
            "Connect",
            TINT,
            ACCENT,
            Ui::connect_opencode,
        );
    }
    if state == Account::Failed && p != Some(Provider::OpenCode) {
        button(
            x + w - 162,
            py + 8,
            82,
            32,
            "Connect",
            TINT,
            ACCENT,
            move |u| {
                u.idle()?;
                harness::login(p, false)?;
                u.accounts[i] = Account::Unchecked;
                u.notice = "Finish sign-in, then choose Check.".into();
                u.redraw = true;
                Ok(())
            },
        );
    }
    let action = match state {
        Account::Legacy => "Upgrade",
        Account::Configured if !selected => "Select",
        Account::Configured => "Recheck",
        Account::SignIn if p == Some(Provider::OpenCode) => "Recheck",
        Account::Missing => "Install",
        Account::SignIn => "Connect",
        Account::Unchecked => "Check",
        Account::Failed => "Retry",
        Account::Unverified if !selected => "Select",
        Account::Unverified => "Recheck",
        Account::Checking => "Checking",
        Account::Connected if p.is_some() && !selected => "Select",
        Account::Connected => "Recheck",
    };
    button(
        x + w - 74,
        py + 8,
        74,
        32,
        action,
        if state == Account::SignIn { TINT } else { SOFT },
        if state == Account::SignIn { ACCENT } else { FG },
        move |u| {
            u.idle()?;
            if u.accounts[i] == Account::Checking {
                return Ok(());
            }
            match state {
                Account::Legacy | Account::Missing => {
                    open_url(harness::account(p).3)?;
                    u.accounts[i] = Account::Unchecked;
                    u.redraw = true;
                }
                Account::SignIn if p == Some(Provider::OpenCode) => u.check_account(i),
                Account::SignIn => {
                    harness::login(p, false)?;
                    u.accounts[i] = Account::Unchecked;
                    u.notice = "Finish sign-in, then choose Check.".into();
                    u.redraw = true;
                }
                Account::Connected | Account::Configured | Account::Unverified
                    if p.is_some() && !selected =>
                {
                    u.switch(ALL[i - 1])?
                }
                _ => {
                    u.notice.clear();
                    u.check_account(i);
                }
            }
            Ok(())
        },
    );
}

fn options(u: &Ui, x: i32, y: i32, w: i32, i: usize) {
    label(x + 100, y, 400, 32, ALL[i].name(), 17, SUB, BOLD);
    button(x + w - 144, y, 144, 32, "All agents", SOFT, FG, |u| {
        u.section(Section::Agents)
    });
    let s = &u.settings.agents[i];
    let open = ALL[i] == Provider::OpenCode;
    let model = if s.model.is_empty() {
        "Provider default"
    } else {
        &s.model
    };
    let effort = if s.effort.is_empty() || s.effort == "default" {
        "Provider default"
    } else {
        &s.effort
    };
    for (index, (name, info, value)) in [
        (
            "Model",
            if open {
                "Use provider/model or leave the OpenCode default."
            } else {
                "Use a model ID or alias supported by your account."
            },
            model,
        ),
        (
            "Reasoning effort",
            "Higher levels can take longer and cost more.",
            effort,
        ),
        (
            "Access · all agents",
            "Full Access asks before each turn. Restricted limits tools.",
            u.settings.access.name(),
        ),
        (
            "Shared history",
            "Recent messages sent with each request.",
            if s.extended {
                "Extended · 384 KiB"
            } else {
                "Standard · 96 KiB"
            },
        ),
        (
            "Run time",
            "The Stop button is always available during a turn.",
            match s.duration {
                DurationLimit::Hour => "1 hour",
                DurationLimit::FourHours => "4 hours",
                DurationLimit::Manual => "Until stopped",
            },
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let py = y + 60 + index as i32 * 48;
        row(x, py, w, name, info);
        button(x + w - 184, py + 8, 184, 32, value, SOFT, FG, move |u| {
            let mut next = u.settings.clone();
            let opt = &mut next.agents[i];
            let p = ALL[i];
            match index {
                0 => return u.choose_model(p),
                1 => {
                    let Some(choice) = picker::preference(
                        "Reasoning effort",
                        p.efforts().iter().map(|s| s.to_string()).collect(),
                        p.efforts()
                            .iter()
                            .position(|s| *s == opt.effort)
                            .unwrap_or_default(),
                    ) else {
                        return Ok(());
                    };
                    opt.effort = choice;
                }
                2 => return u.choose_access(p),
                3 => opt.extended = !opt.extended,
                _ => {
                    opt.duration = match opt.duration {
                        DurationLimit::Hour => DurationLimit::FourHours,
                        DurationLimit::FourHours => DurationLimit::Manual,
                        DurationLimit::Manual => DurationLimit::Hour,
                    }
                }
            }
            opt.validate(p)?;
            u.save_settings(next)
        })
        .set_tooltip(value);
    }
    if open {
        use harness::opencode::Power;
        let (mode, desc) = match s.power {
            Power::Eco => ("Eco", "Shut down after each reply."),
            Power::Balanced => ("Balanced", "Keep warm for 30 seconds."),
            Power::Performance => ("Performance", "Keep warm in this chat until you switch."),
        };
        row(x, y + 300, w, "OpenCode power", desc);
        button(x + w - 184, y + 308, 184, 32, mode, SOFT, FG, move |u| {
            let mut next = u.settings.clone();
            next.agents[i].power = match picker::preference(
                "OpenCode power",
                vec!["Eco".into(), "Balanced".into(), "Performance".into()],
                match next.agents[i].power {
                    Power::Eco => 0,
                    Power::Balanced => 1,
                    Power::Performance => 2,
                },
            )
            .as_deref()
            {
                Some("Eco") => Power::Eco,
                Some("Balanced") => Power::Balanced,
                Some("Performance") => Power::Performance,
                _ => return Ok(()),
            };
            u.save_settings(next)
        });
    } else {
        label(
            x,
            y + 362,
            w - 145,
            24,
            "Availability depends on your model, account and CLI version.",
            13,
            SUB,
            FONT,
        );
        label(
            x,
            y + 386,
            w - 145,
            24,
            "Applies to the next request. Provider permissions stay in force.",
            13,
            SUB,
            FONT,
        );
    }
    button(
        x + w - 137,
        y + 370,
        137,
        34,
        "Reset agent",
        TILE,
        FG,
        move |u| {
            let mut next = u.settings.clone();
            next.agents[i] = Default::default();
            u.save_settings(next)
        },
    );
}
fn worktrees(u: &Ui, x: i32, y: i32, w: i32) {
    let Some(repo) = &u.repo else {
        label(
            x,
            y + 54,
            w,
            30,
            "Open a project to manage its worktrees.",
            15,
            SUB,
            FONT,
        );
        return;
    };
    button(
        x + w - 120,
        y,
        120,
        33,
        "Refresh",
        TILE,
        FG,
        Ui::refresh_worktrees,
    );
    label(
        x,
        y + 38,
        w,
        24,
        "Only clean worktrees can be removed. The Git branch and conversation are kept.",
        13,
        SUB,
        FONT,
    );
    if u.busy || u.managed.is_empty() {
        label(
            x,
            y + 110,
            w,
            30,
            if u.busy {
                "Checking worktrees…"
            } else {
                "No worktrees to clean up."
            },
            15,
            SUB,
            FONT,
        );
        return;
    }
    let first = u.tree_page * PAGE_SIZE;
    for (offset, c) in u.managed.iter().skip(first).take(PAGE_SIZE).enumerate() {
        let idx = first + offset;
        let py = y + 78 + offset as i32 * 104;
        rect(x, py, w, 1, 0, LINE);
        let current = if u.chat().is_ok_and(|s| s.id() == c.id) {
            "Current  ·  "
        } else {
            ""
        };
        label(
            x,
            py + 8,
            w - 232,
            24,
            &format!("{current}{}", c.title),
            14,
            FG,
            BOLD,
        );
        let path = repo.tree(c).display().to_string();
        let mut buf = TextBuffer::default();
        buf.set_text(&format!("{}\n{path}", c.branch()));
        let mut paths = display(x, py + 35, w - 232, 64, buf, true);
        paths.set_text_color(SUB);
        paths.set_text_font(MONO);
        paths.set_text_size(13);
        button(
            x + w - 216,
            py + 32,
            104,
            34,
            "Copy path",
            SOFT,
            FG,
            move |u| {
                app::copy(&path);
                u.notice = "Worktree path copied".into();
                u.redraw = true;
                Ok(())
            },
        );
        button(
            x + w - 100,
            py + 32,
            100,
            34,
            "Remove",
            TILE,
            ROSE,
            move |u| u.remove_tree(idx),
        );
    }
    label(
        x,
        y + 398,
        400,
        32,
        &format!(
            "{}–{} of {}",
            first + 1,
            (first + PAGE_SIZE).min(u.managed.len()),
            u.managed.len()
        ),
        13,
        SUB,
        FONT,
    );
    if first > 0 {
        button(x + w - 216, y + 398, 104, 32, "Previous", SIDE, FG, |u| {
            u.tree_page = u.tree_page.saturating_sub(1);
            u.redraw = true;
            Ok(())
        });
    }
    if first + PAGE_SIZE < u.managed.len() {
        button(x + w - 100, y + 398, 100, 32, "Next", SIDE, FG, |u| {
            u.tree_page += 1;
            u.redraw = true;
            Ok(())
        });
    }
}
