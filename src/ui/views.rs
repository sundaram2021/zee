use super::*;
use fltk::{browser::HoldBrowser, draw, text::WrapMode};

pub(super) fn paint(u: &mut Ui) {
    if u.preferences {
        preferences::paint(u);
        return;
    }
    if let Some(settings) = &mut u.settings_window {
        settings.dismiss();
    }
    u.diff.remember();
    u.redraw = false;
    u.inbox.capture();
    u.editor.remember_view();
    let reading = u.activity.widget.take().is_some_and(|f| f.has_focus());
    u.send_button = None;
    u.limits_popup.clear();
    u.limit_button = None;
    // FLTK divides by the font height, which is zero until the first draw.
    if let Some(c) = u.composer.take()
        && u.composer_drawn.get()
    {
        let first = c.xy_to_position(c.x() + 3, c.y() + 3, fltk::text::PositionType::Cursor);
        u.draft_view = Some((
            c.insert_position(),
            1 + c.count_lines(0, first.max(0), true),
        ));
    }
    u.panels.clear();
    lifetime::retire(0);
    u.win.clear();
    build_panel(u);
    if reading && let Some(f) = &mut u.activity.widget {
        let _ = f.take_focus();
    }
    if let (Some((at, top)), Some(c)) = (u.draft_view, &mut u.composer) {
        c.set_insert_position(at.clamp(0, u.draft.length()));
        c.scroll(top, 0);
    }
}

// Keep at most a chat and an editor while toggling tabs. A model change or
// resize invalidates both, so old projects never keep widgets alive.
fn switch_panel(u: &mut Ui, page: Page) {
    u.page = page;
    let mut hit = false;
    for (tab, panel) in &mut u.panels {
        if page == *tab {
            panel.show();
            hit = true;
        } else {
            panel.hide();
        }
    }
    if hit {
        let target = if page == Page::Chat {
            &mut u.composer
        } else {
            &mut u.editor.widget
        };
        if let Some(editor) = target {
            let _ = editor.take_focus();
        }
        u.win.redraw();
    } else {
        build_panel(u);
    }
}

fn build_panel(u: &mut Ui) {
    u.win.begin();
    let (w, h) = (u.win.w(), u.win.h());
    let panel = lifetime::panel(0, 0, w, h);
    {
        let mut toggle = nav(u, w, h);
        let rail = u.rail();
        let pad = if u.page == Page::Chat { 28 } else { 12 };
        let x = rail + pad;
        let width = w - x - pad;
        match u.page {
            Page::Setup => setup(u, rail, w, h),
            Page::Chat => chat(u, x, width, h),
            Page::Code => code(u, x, width, h),
            Page::Changes => changes::paint(u, x, width, h),
            Page::GitHub => inbox::show(u, x, width, h),
        }
        if std::mem::take(&mut u.focus_sidebar) {
            let _ = toggle.take_focus();
        }
        if rail > 0 {
            splitter(rail, w, h);
        }
        rect(rail, h - 24, w - rail, 1, 0, LINE);
        let msg = if u.notice.is_empty() {
            if u.stop.is_some() {
                if cfg!(target_os = "macos") {
                    "Cmd + .  Stop reply"
                } else {
                    "Ctrl + .  Stop reply"
                }
            } else {
                ""
            }
        } else {
            &u.notice
        };
        let show_limits = u.page == Page::Chat && u.activity.len() > 0;
        let footer = label(
            x,
            h - 23,
            width - if show_limits { 395 } else { 140 },
            23,
            msg,
            12,
            SUB,
            FONT,
        );
        if editor::file_notice(msg) {
            u.editor.footers.push(footer);
        }
        if show_limits {
            let limits = u.limits[u.provider as usize];
            let brief = limits.map_or_else(|| "Limits unavailable".into(), |(l, _)| l.brief());
            u.limit_button = Some(button(
                w - 414,
                h - 23,
                246,
                23,
                &format!("{} · {brief}", u.provider.name()),
                BG,
                SUB,
                |u| {
                    u.limits_popup.show(u);
                    Ok(())
                },
            ));
        }
        let (state, col) = if !u.sync_error.is_empty() {
            ("GitHub offline", ROSE)
        } else if u.last.is_some() {
            ("GitHub synced", MINT)
        } else {
            ("Local workspace", SUB)
        };
        icons::icon("Dot", w - 161, h - 20, 16, col);
        label(w - 138, h - 23, 134, 23, state, 12, col, FONT);
    }
    panel.end();
    u.panels.push((u.page, panel));
    u.win.end();
    u.win.redraw();
}

fn recent_projects(u: &Ui, sw: i32) {
    label(20, 48, sw - 8, 28, "Recent projects", 13, SUB, BOLD);
    let dir = u.repo.as_ref().map(|r| r.root.as_path());
    let mut recent = u
        .recent
        .iter()
        .filter(|p| Some(p.as_path()) != dir)
        .take(5)
        .peekable();
    if recent.peek().is_some() {
        for (i, path) in recent.enumerate() {
            let path = path.clone();
            let title = path.display().to_string();
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let mut item = button(12, 80 + i as i32 * 54, sw, 52, &title, SIDE, FG, move |u| {
                if u.ready_to_leave()? {
                    u.open_project(projects::Source::Folder(path.clone()));
                }
                Ok(())
            });
            item.set_tooltip(&title);
            picker::suggestion(&mut item, "Project", name, title, SIDE);
            if u.busy {
                item.deactivate();
            }
        }
    } else {
        label(20, 80, sw - 8, 32, "No recent projects", 13, SUB, FONT);
    }
}

fn setup(u: &Ui, rail: i32, w: i32, h: i32) {
    let x = rail + (w - rail - 480) / 2;
    let y = (h - 192) / 2;
    label(x, y, 480, 40, "Open a project", 26, FG, BOLD);
    label(
        x,
        y + 44,
        480,
        26,
        "Edit a trusted folder locally without signing in.",
        15,
        SUB,
        FONT,
    );
    for (i, (title, width, offset)) in [
        ("Open folder…", 144, 0),
        ("New project…", 140, 152),
        ("Clone from GitHub…", 180, 300),
    ]
    .into_iter()
    .enumerate()
    {
        let mut b = button(
            x + offset,
            y + 94,
            width,
            38,
            title,
            if i == 0 { ACCENT } else { BG },
            if i == 0 { ON_ACCENT } else { FG },
            move |u| match i {
                0 => projects::open(u),
                1 => projects::create(u),
                _ => projects::clone(u),
            },
        );
        if u.busy {
            b.deactivate();
        }
    }
    if u.opening.is_some() {
        button(x, y + 157, 168, 36, "Cancel clone", SOFT, FG, |u| {
            if let Some(stop) = &u.opening {
                stop.store(true, Ordering::Release);
                u.notice = "Cancelling…".into();
                u.redraw = true;
            }
            Ok(())
        });
    } else if !u.busy && u.repo.is_some() {
        button(x, y + 157, 168, 36, "Open workspace", SOFT, FG, |u| {
            u.idle()?;
            u.start()
        });
    }
}

pub(super) fn browser(x: i32, y: i32, w: i32, h: i32, bg: Color) -> HoldBrowser {
    let mut list = lifetime::browser(x, y, w, h);
    list.set_frame(FrameType::FlatBox);
    list.set_color(bg);
    list.set_selection_color(HIGHLIGHT);
    list.set_text_size(15);
    list.set_has_scrollbar(fltk::browser::BrowserScrollbar::Vertical);
    list.set_format_char('\x1f');
    list
}
pub(super) fn navigate(u: &mut Ui, page: Page) -> Result<()> {
    if u.page == Page::Setup || (u.busy && u.stop.is_none()) {
        return Ok(());
    }
    if u.preferences {
        u.preferences = false;
        u.redraw = true;
    }
    if (page == Page::Changes || page == Page::Code && !u.is_local()) && u.active().is_err() {
        if u.selected.is_some() && !u.ready_to_leave()? {
            return Ok(());
        }
        return u.prepare_chat(None, page, false);
    }
    if page == Page::Changes {
        return u.review();
    }
    if page == Page::Code && !u.panels.iter().any(|(p, _)| *p == Page::Code) {
        u.editor_root()?;
    }
    if !u.redraw
        && !u.busy
        && matches!(u.page, Page::Chat | Page::Code)
        && matches!(page, Page::Chat | Page::Code)
    {
        switch_panel(u, page);
        return Ok(());
    }
    u.page = page;
    u.redraw = true;
    if page == Page::GitHub {
        u.visit_github();
    }
    Ok(())
}
// Move just a guide while dragging: rebuilding the panel would retire the
// widget holding the pointer and reset selection before the release event.
fn splitter(rail: i32, w: i32, h: i32) {
    let mut grip = lifetime::frame(rail - 4, 0, 8, h);
    grip.set_tooltip("Resize sidebar");
    grip.draw(move |b| {
        if b.x() + 4 != rail {
            draw::draw_rect_fill(b.x() + 3, 0, 2, b.h(), ACCENT);
        }
    });
    let mut offset = 0;
    grip.handle(move |b, event| {
        let Some(mut win) = b.window() else {
            return false;
        };
        match event {
            Event::Enter => win.set_cursor(Cursor::WE),
            Event::Leave => win.set_cursor(Cursor::Default),
            Event::Push => offset = rail - app::event_x(),
            Event::Drag => {
                let x = (app::event_x() + offset).clamp(200, (w - 700).clamp(200, 360));
                b.set_pos(x - 4, 0);
                win.redraw();
            }
            Event::Released => {
                win.set_cursor(Cursor::Default);
                let width = b.x() + 4;
                if width != rail {
                    post(move |u| {
                        u.sidebar_width = width;
                        u.redraw = true;
                        Ok(())
                    });
                }
            }
            _ => return false,
        }
        true
    });
}

fn nav(u: &Ui, w: i32, h: i32) -> fltk::button::Button {
    let rail = u.rail();
    let collapsed = rail == 0;
    if let Some((_, _, sw, _)) = u.sidebar_bounds() {
        rect(0, 0, rail, h, 0, SIDE);
        rect(rail - 1, 0, 1, h, 0, LINE);
        logo(12, 10, 24);
        label(44, 0, 94, 44, "Zee", 17, FG, BOLD);
        if u.page == Page::Setup {
            recent_projects(u, sw);
        } else {
            let title = u
                .selected
                .and_then(|i| u.chats.get(i))
                .map_or("Switch chat", |c| c.title());
            let chat = u.page == Page::Chat;
            let mut switch = disclosure(
                12,
                48,
                if chat { sw } else { sw - 32 },
                title,
                SIDE,
                SUB,
                picker::chats,
            );
            if !chat {
                icon_button(
                    rail - 40,
                    48,
                    28,
                    "New chat",
                    "New chat",
                    SIDE,
                    SUB,
                    Ui::new_chat,
                );
            }
            switch.set_tooltip(if cfg!(target_os = "macos") {
                "Switch chat · Cmd + J"
            } else {
                "Switch chat · Ctrl + J"
            });
        }
        button(
            12,
            h - 52,
            100,
            36,
            "Settings",
            SIDE,
            SUB,
            Ui::toggle_settings,
        );
        if u.page == Page::Chat {
            conversations(u, rail, h);
        }
    }
    let action = if collapsed {
        "Show sidebar"
    } else {
        "Hide sidebar"
    };
    let toggle = icon_button(
        if collapsed { 12 } else { rail - 40 },
        8,
        28,
        action,
        action,
        if collapsed { BG } else { SIDE },
        SUB,
        |u| {
            u.sidebar_hidden = !u.sidebar_hidden;
            u.focus_sidebar = true;
            u.redraw = true;
            Ok(())
        },
    );
    let left = if collapsed { 48 } else { rail + 12 };
    if u.page == Page::Setup {
        rect(rail, 43, w - rail, 1, 0, LINE);
        let title = u
            .repo
            .as_ref()
            .map_or_else(|| "Projects".into(), |r| r.root.display().to_string());
        label(left, 0, w - left - 144, 44, &title, 13, FG, BOLD);
        if collapsed {
            button(
                w - 124,
                4,
                112,
                36,
                "Settings",
                BG,
                SUB,
                Ui::toggle_settings,
            );
        }
        return toggle;
    }
    let repo = u.repo.as_ref().unwrap();
    let name = repo.root.file_name().unwrap_or_default().to_string_lossy();
    let project_width = ((w - left - 410) / 3).clamp(64, 160);
    let mut project = disclosure(left, 8, project_width, &name, BG, FG, |u| {
        u.idle()?;
        u.page = Page::Setup;
        u.redraw = true;
        Ok(())
    });
    project.set_tooltip(&format!("{name} · Open another project"));
    let start = left + project_width + 8;
    let tw = ((w - start - 172) / 4).clamp(68, 90);
    rect(rail, 43, w - rail, 1, 0, LINE);
    for (i, (name, page)) in [
        ("Chat", Page::Chat),
        ("Code", Page::Code),
        ("Changes", Page::Changes),
        ("GitHub", Page::GitHub),
    ]
    .into_iter()
    .enumerate()
    {
        let x = start + i as i32 * tw;
        let active = u.page == page;
        let mut tab = button(
            x,
            4,
            tw,
            36,
            name,
            BG,
            if active { FG } else { SUB },
            move |u| navigate(u, page),
        );
        tab.set_tooltip(&format!(
            "{} + {}",
            if cfg!(target_os = "macos") {
                "Cmd"
            } else {
                "Ctrl"
            },
            i + 1
        ));
        if active {
            rect(x + 12, 42, tw - 24, 2, 0, ACCENT);
            rect(x + tw - 12, 42, 2, 1, 0, ACCENT);
        }
    }
    let cmd = start + 4 * tw + 8;
    let mut commands = if w - cmd >= 330 {
        button(w - 320, 8, 104, 28, "Commands", BG, SUB, picker::commands)
    } else {
        icon_button(cmd, 8, 28, "Find", "Commands", BG, SUB, picker::commands)
    };
    commands.set_tooltip(if cfg!(target_os = "macos") {
        "Commands · Cmd + K"
    } else {
        "Commands · Ctrl + K"
    });
    let status = if u.is_local() {
        "Local folder".to_string()
    } else if let Some(chat) = u.selected.and_then(|i| u.chats.get(i)) {
        if let Some(c) = chat.active() {
            format!("{} / {}", c.base, &c.id[24..])
        } else {
            "Archived".into()
        }
    } else {
        String::new()
    };
    if !status.is_empty() {
        let sx = (w - 208).max(cmd + 40);
        icons::icon("Changes", sx, 14, 16, SUB);
        label(sx + 24, 0, w - sx - 36, 44, &status, 13, SUB, FONT);
    }
    toggle
}

fn conversations(u: &Ui, rail: i32, h: i32) {
    button(12, 82, rail - 24, 32, "New chat", SOFT, FG, Ui::new_chat)
        .set_tooltip("New isolated chat");
    label(
        12,
        122,
        rail - 96,
        28,
        if u.archive { "Archived" } else { "Chats" },
        13,
        SUB,
        BOLD,
    );
    let mut find = icon_button(
        rail - 72,
        122,
        28,
        "Find",
        "Find chat",
        SIDE,
        SUB,
        picker::chats,
    );
    if u.chats.is_empty() || u.busy {
        find.deactivate();
    }
    icon_button(
        rail - 40,
        122,
        28,
        if u.archive { "Chat" } else { "Archive" },
        if u.archive {
            "Active chats"
        } else {
            "Archived chats"
        },
        SIDE,
        SUB,
        |u| {
            u.archive = !u.archive;
            u.redraw = true;
            Ok(())
        },
    );
    let indices: Vec<_> = u
        .chats
        .iter()
        .enumerate()
        .filter(|(_, c)| c.done() == u.archive)
        .map(|(i, _)| i)
        .collect();
    if indices.is_empty() {
        label(
            19,
            160,
            rail - 24,
            22,
            if u.archive {
                "No finished chats"
            } else {
                "No chats yet"
            },
            13,
            SUB,
            FONT,
        );
    } else if indices.len() as i32 * 28 <= h - 224 {
        for (n, &i) in indices.iter().enumerate() {
            let c = &u.chats[i];
            let current = u.selected == Some(i);
            let mut item = button(
                12,
                156 + n as i32 * 28,
                rail - 24,
                28,
                "",
                SIDE,
                FG,
                move |u| {
                    if u.selected == Some(i) {
                        return u.reselect_chat();
                    }
                    if u.ready_to_leave()? {
                        u.select(Some(i))?;
                    }
                    Ok(())
                },
            );
            item.set_tooltip(c.title());
            let title = c.title().replace(['\r', '\n', '\t'], " ");
            let provider = c.provider();
            item.draw(move |b| {
                let fill = if current {
                    SOFT
                } else if b.has_focus() || b.value() {
                    LINE
                } else {
                    SIDE
                };
                draw::draw_rbox(b.x(), b.y(), b.w(), b.h(), 6, true, fill);
                if current {
                    draw::draw_rect_fill(b.x(), b.y() + 4, 2, 20, ACCENT);
                }
                icons::draw(
                    provider.name(),
                    b.x() + 9,
                    b.y() + 6,
                    15,
                    if current { ACCENT } else { SUB },
                );
                draw::set_font(FONT, 13);
                draw::set_draw_color(FG);
                draw::push_clip(b.x() + 33, b.y(), b.w() - 39, 28);
                design::fitted(&title, b.x() + 33, b.y() + 19, b.w() - 39);
                draw::pop_clip();
            });
        }
    } else {
        let mut list = browser(12, 156, rail - 24, h - 224, SIDE);
        list.set_selection_color(SOFT);
        for &i in &indices {
            list.add(&format!(
                "  {}",
                u.chats[i].title().replace(['\n', '\t'], " ")
            ));
            if u.selected == Some(i) {
                list.select(list.size());
            }
        }
        list.set_callback(move |b| {
            if let Some(&i) = indices.get(b.value().wrapping_sub(1) as usize) {
                post(move |u| {
                    u.redraw = true;
                    if u.selected == Some(i) {
                        return u.reselect_chat();
                    }
                    if u.ready_to_leave()? {
                        u.select(Some(i))?;
                    }
                    Ok(())
                });
            }
        });
    }
}
fn suggestions(x: i32, w: i32, available: i32) {
    let width = w.min(520);
    let left = x + (w - width) / 2;
    let y = 80 + (available - 258) / 2;
    label(
        left + 12,
        y,
        width - 24,
        38,
        "What are we building?",
        25,
        FG,
        BOLD,
    );
    label(
        left + 12,
        y + 40,
        width - 24,
        24,
        "Choose a starting point, then edit the draft before sending.",
        15,
        SUB,
        FONT,
    );
    for (i, (kind, title, hint, prompt)) in [
        (
            "Map",
            "Explore this project",
            "Map the architecture, entry points and run commands.",
            "Explain the architecture, entry points and how to run this project.",
        ),
        (
            "Bug",
            "Find a bug",
            "Review the code and propose a fix with evidence.",
            "Review this codebase for a concrete bug. Show the evidence and a fix.",
        ),
        (
            "Code",
            "Add test coverage",
            "Find an untested behavior, write a test and run it.",
            "Find a missing test for an important behavior, add it and run the relevant tests.",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let step = 60;
        let mut b = button(
            left,
            y + 80 + i as i32 * step,
            width,
            step - 4,
            title,
            BG,
            FG,
            move |u| {
                u.idle()?;
                if u.draft.length() == 0
                    || confirm("Add this starter after your current draft?", "Append")
                {
                    if u.draft.length() > 0 {
                        u.draft.append("\n");
                    }
                    u.draft.append(prompt);
                    if let Some(c) = &mut u.composer {
                        c.set_insert_position(u.draft.length());
                        c.show_insert_position();
                        let _ = c.take_focus();
                    }
                }
                Ok(())
            },
        );
        b.set_tooltip(prompt);
        picker::suggestion(&mut b, kind, title.into(), hint.into(), BG);
    }
}

fn account_hint(u: &Ui) -> &'static str {
    match u.accounts[u.provider as usize + 1] {
        Account::Unchecked => "Not checked",
        Account::Checking => "Checking sign-in…",
        Account::Failed => "Check failed · Retry won’t send",
        Account::Missing => "Not installed · Open Settings",
        Account::Legacy => "OpenCode 2 required · Open Settings",
        Account::SignIn => "Signed out · Connect in Settings",
        Account::Connected => "Ready",
        Account::Configured => "Using config",
        Account::Unverified => "Login unverified · Can still send",
    }
}

fn agent_setup(u: &Ui, x: i32, w: i32, y: i32) {
    let state = u.accounts[u.provider as usize + 1];
    let left = x + (w - 480) / 2;
    let top = (y + 80 - 136) / 2;
    let title = match state {
        Account::Unchecked => "What are we building?",
        Account::Checking => "Keep drafting",
        Account::Failed => "Couldn’t check this agent",
        Account::Missing => "Install your agent",
        Account::Legacy => "Upgrade OpenCode",
        Account::SignIn => "Sign in to continue",
        _ => return,
    };
    label(left, top, 480, 38, title, 25, FG, BOLD);
    let detail = match state {
        Account::Unchecked => "Choose an agent. Checking sign-in won’t send your draft.",
        Account::Checking => "Keep editing while Zee checks your sign-in.",
        Account::Failed => "Try again or check the CLI setup in Settings.",
        Account::Missing | Account::SignIn | Account::Legacy => {
            "Finish setup in Settings or choose another agent."
        }
        _ => return,
    };
    label(left, top + 46, 480, 24, detail, 15, SUB, FONT);
    let action = match state {
        Account::Checking => "Checking…",
        Account::Unchecked => "Check sign-in",
        _ => "Retry check",
    };
    let mut check = button(x + w - 232, y + 62, 120, 28, action, BG, ACCENT, |u| {
        u.idle()?;
        u.check_on_demand(u.provider, |_| Ok(()));
        Ok(())
    });
    check.set_tooltip("Check the selected account without sending your draft");
    if u.busy {
        check.deactivate();
    }
    if !matches!(state, Account::Unchecked | Account::Checking) {
        button(
            left,
            top + 86,
            108,
            32,
            "Settings",
            SOFT,
            FG,
            Ui::agent_settings,
        );
    }
}

fn chat(u: &mut Ui, x: i32, w: i32, h: i32) {
    let chat = u.chat().ok();
    let done = chat.as_ref().is_some_and(|c| c.done());
    let width = w.min(820);
    let x = x + (w - width) / 2;
    let w = width;
    if let Some(c) = &chat {
        label(x, 44, w - 236, 36, c.title(), 13, FG, BOLD);
    }
    if chat.is_some() && !done && !u.busy {
        button(x + w - 216, 48, 112, 28, "Pin notes", BG, SUB, |u| {
            u.idle()?;
            let mut c = u.active()?;
            let repo = u.repo()?;
            let latest = repo.current_chat(&c)?;
            if latest != c {
                let notes = if latest.notes.is_empty() {
                    "(none)"
                } else {
                    &latest.notes
                };
                if confirm(
                    &format!(
                        "Reload changed chat?\n\nYour draft will stay here. Nothing will be sent.\n\nAgent: {}\nCurrent pinned notes:\n{notes}",
                        latest.provider.name()
                    ),
                    "Reload",
                ) {
                    repo.check_chat(&latest)?;
                    u.provider = latest.provider;
                    u.chats[u.selected.unwrap()] = latest.into();
                    u.reload_transcript()?;
                    u.notice = "Chat reloaded. Review your draft before sending.".into();
                    u.redraw = true;
                }
                return Ok(());
            }
            if let Some(notes) =
                sheet::input("Always include these instructions with this chat", &c.notes)
            {
                ensure!(notes.len() <= 8192, "Keep notes under 8 KiB");
                repo.update_chat(&mut c, |chat| chat.notes = notes)?;
                u.chats[u.selected.unwrap()] = c.into();
                u.redraw = true;
            }
            Ok(())
        });
        button(x + w - 94, 48, 94, 28, "Finish", BG, SUB, |u| {
            let mut c = u.active()?;
            ensure!(
                u.draft.length() == 0,
                "Clear the unsent message before finishing"
            );
            if confirm(
                &format!(
                    "Archive this chat?\n\n{}\nRemove the clean worktree at {}. Branch {} and messages will be kept.",
                    c.title,
                    u.repo()?.tree(&c).display(),
                    c.branch()
                ),
                "Finish",
            ) {
                u.job("Checking worktree", move |repo| {
                    repo.finish(&mut c, None)?;
                    Ok("Chat archived".into())
                })?;
            }
            Ok(())
        });
    }
    let y = h - 155;
    let account = u.accounts[u.provider as usize + 1];
    let setup = u.activity.len() == 0 && !account.can_send();
    if u.activity.len() > 0 {
        let bottom = if done { h - 38 } else { y - 26 };
        u.activity.show(x, 80, w, bottom - 80);
    }
    if done {
        return;
    }
    rect(x, y, w, 105, 10, LINE);
    rect(x + 1, y + 1, w - 2, 103, 9, BG);
    if setup {
        agent_setup(u, x, w, y);
    } else if u.activity.len() == 0 {
        suggestions(x, w, y - 108);
    }
    let profile = &u.settings.agents[u.provider as usize];
    let mut status = if chat.as_ref().is_some_and(|c| c.has_notes()) {
        "Pinned notes".into()
    } else {
        String::new()
    };
    let model = if profile.model.is_empty() {
        "Default"
    } else {
        &profile.model
    };
    let live = u.stop.is_some();
    let row = y + 62;
    let mut agent = disclosure(x + 12, row, 162, u.provider.name(), BG, FG, picker::agents);
    agent.set_tooltip(if cfg!(target_os = "macos") {
        "Choose agent · Cmd + Shift + A"
    } else {
        "Choose agent · Ctrl + Shift + A"
    });
    let actions = if setup { 232 } else { 102 };
    let model_w = (w - 342 - actions).min(230);
    let mut choose = disclosure(
        x + 182,
        row,
        model_w,
        if profile.model.is_empty() && model_w < 90 {
            "Auto"
        } else if profile.model.is_empty() {
            "Default model"
        } else {
            model
        },
        BG,
        SUB,
        |u| u.choose_model(u.provider),
    );
    choose.set_tooltip(&format!(
        "{} · {} · Choose model for future messages",
        u.provider.name(),
        model
    ));
    let access = u.settings.access;
    let mut permissions = disclosure(
        x + 190 + model_w,
        row,
        144,
        if access == Access::Default {
            "Default access"
        } else {
            access.name()
        },
        BG,
        if access == Access::Full { ACCENT } else { SUB },
        |u| u.choose_access(u.provider),
    );
    permissions.set_tooltip(
        "Access across all agents and chats. Full Access requires confirmation for every send.",
    );
    if u.busy {
        permissions.deactivate();
        if !live {
            agent.deactivate();
            choose.deactivate();
        } else {
            permissions.set_tooltip("Access is locked until the current reply ends");
        }
    }
    let item = &profile.effort;
    if !item.is_empty() && item != "default" {
        if !status.is_empty() {
            status.push_str("   ·   ")
        }
        status.push_str(item);
    }
    let mut composer = lifetime::editor(x + 17, y + 10, w - 34, 45);
    composer.set_frame(FrameType::FlatBox);
    composer.set_color(BG);
    composer.set_selection_color(HIGHLIGHT);
    composer.set_text_color(FG);
    composer.set_cursor_color(ACCENT);
    composer.set_text_font(FONT);
    composer.set_text_size(15);
    composer.set_scrollbar_size(0);
    composer.set_scrollbar_align(Align::empty());
    composer.wrap_mode(WrapMode::AtBounds, 0);
    composer.set_buffer(u.draft.clone());
    #[cfg(target_os = "linux")]
    lifetime::style_draft(&composer);
    composer.set_insert_position(u.draft.length());
    let draft = u.draft.clone();
    let hint = if u.stop.is_some() {
        "Write your next message…".to_owned()
    } else {
        format!("Ask {} about your project…", u.provider.name())
    };
    composer.super_draw_first(true);
    let drawn = u.composer_drawn.clone();
    drawn.set(false);
    composer.draw(move |c| {
        drawn.set(true);
        if draft.length() == 0 {
            draw::set_font(FONT, 15);
            draw::set_draw_color(SUB);
            draw::draw_text(
                &hint,
                c.x() + 6,
                c.y() + 3 + draw::height() - draw::descent(),
            );
        }
    });
    composer.add_key_binding(Key::Enter, Shortcut::Command, |_, _| {
        post(Ui::send);
        1
    });
    if u.busy && u.stop.is_none() && u.accounts[u.provider as usize + 1] != Account::Checking {
        composer.deactivate();
    } else {
        let _ = composer.take_focus();
    }
    u.composer = Some(composer);
    let pending = chat.as_ref().is_some_and(|c| c.provider() != u.provider);
    let blocked = account != Account::Unchecked && !account.can_send();
    let help = if live || blocked {
        ""
    } else if pending {
        "Review on send"
    } else if !status.is_empty() {
        &status
    } else if cfg!(target_os = "macos") {
        "Cmd + Enter"
    } else {
        "Ctrl + Enter"
    };
    let gap = w - model_w - 356 - actions;
    if gap >= 90 {
        label(x + 348 + model_w, row, gap, 28, help, 12, SUB, FONT);
    }
    if live {
        label(
            x + 12,
            y - 26,
            w - 24,
            22,
            &format!("Draft for {}   ·   Not queued", u.provider.name()),
            12,
            SUB,
            FONT,
        );
    } else if account != Account::Unchecked
        && !setup
        && !matches!(account, Account::Connected | Account::Configured)
    {
        let hint = format!("{}   ·   {}", u.provider.name(), account_hint(u));
        label(x + w - 424, y - 26, 424, 22, &hint, 12, SUB, FONT);
    }
    let mut send = button(
        x + w - 102,
        row - 3,
        90,
        34,
        if blocked && u.activity.len() > 0 && !u.busy {
            "Retry"
        } else {
            "Send"
        },
        if u.busy || blocked { SOFT } else { ACCENT },
        if u.busy || blocked { SUB } else { ON_ACCENT },
        Ui::send,
    );
    if u.busy || (blocked && u.activity.len() == 0) {
        send.deactivate();
    } else if !blocked {
        if !u.draft_valid.get() {
            send.deactivate();
        }
        u.send_button = Some(send);
    }
}

pub(super) fn read_editor_file(u: &mut Ui, root: &Path, rel: &Path) -> Option<String> {
    match workspace::read_file(root, rel) {
        Ok(text) => Some(text),
        Err(error) => {
            u.editor.problem = Some(format!("Cannot open {}: {error}", rel.display()));
            u.redraw = true;
            None
        }
    }
}

fn explorer(u: &mut Ui, dir: PathBuf, (x, y, w, h): (i32, i32, i32, i32)) -> bool {
    label(x, y, w - 94, 36, "Files", 13, FG, BOLD);
    let mut up = icon_button(
        x,
        y + 36,
        28,
        "Parent",
        "Go to parent folder",
        SIDE,
        SUB,
        |u| {
            let root = u.editor_root()?;
            if let Some(parent) = u.editor.dir.parent() {
                if !parent.as_os_str().is_empty() {
                    workspace::safe_path(&root, parent)?;
                }
                u.editor.change_dir(parent.to_owned());
                u.redraw = true;
            }
            Ok(())
        },
    );
    if u.editor.dir.as_os_str().is_empty() {
        up.deactivate();
    }
    let folder = if u.editor.dir.as_os_str().is_empty() {
        dir.file_name().unwrap_or_default().to_string_lossy()
    } else {
        u.editor.dir.to_string_lossy()
    };
    label(x + 34, y + 36, w - 34, 28, &folder, 13, SUB, FONT);
    let tip = if cfg!(target_os = "macos") {
        "Find file (Cmd+P)"
    } else {
        "Find file (Ctrl+P)"
    };
    icon_button(x + w - 92, y + 4, 28, "Find", tip, SIDE, SUB, picker::files);
    icon_button(
        x + w - 60,
        y + 4,
        28,
        "New file",
        "New file",
        SIDE,
        SUB,
        create_file,
    );
    icon_button(
        x + w - 28,
        y + 4,
        28,
        "New folder",
        "New folder",
        SIDE,
        SUB,
        |u| {
            u.idle()?;
            if let Some(name) = ask("Folder name", "") {
                let root = u.editor_root()?;
                let rel = u.editor.dir.join(name);
                fs::create_dir(workspace::safe_path(&root, &rel)?)?;
                u.editor.change_dir(rel);
                u.redraw = true;
            }
            Ok(())
        },
    );
    let mut files = browser(x, y + 68, w, h - 68, SIDE);
    lifetime::retire_icons(files.clone());
    files.set_has_scrollbar(fltk::browser::BrowserScrollbar::Both);
    files.set_text_size(13);
    files.set_selection_color(SOFT);
    files.super_draw_first(true);
    files.draw(|b| {
        if b.value() > 0 {
            let top = b.y() + (b.value() - 1) * 28 - b.position();
            draw::push_clip(b.x(), b.y(), b.w(), b.h());
            draw::draw_rect_fill(b.x(), top, 2, 28, ACCENT);
            draw::pop_clip();
        }
    });
    let mut entries = vec![];
    if let Ok(read) = fs::read_dir(dir) {
        let mut choices: Vec<_> = read
            .flatten()
            .filter(|f| f.file_name() != ".git")
            .filter_map(|f| {
                let t = f.file_type().ok()?;
                if !t.is_dir() && !t.is_file() {
                    return None;
                }
                Some((!t.is_dir(), f.file_name()))
            })
            .take(5000)
            .collect();
        choices.sort();
        for (file, n) in choices {
            files.add(&format!("  {}", n.to_string_lossy()));
            files.set_icon(
                files.size(),
                Some(icons::image(
                    if file { "Tree file" } else { "Tree folder" },
                    26,
                    SUB,
                )),
            );
            let rel = u.editor.dir.join(n);
            entries.push((!file, rel.clone()));
            if u.editor.rel == rel {
                files.select(files.size());
            }
        }
    }
    let empty = entries.is_empty();
    files.set_callback(move |b| {
        if let Some((folder, rel)) = entries.get(b.value().wrapping_sub(1) as usize).cloned() {
            post(move |u| {
                let root = u.editor_root()?;
                if folder {
                    workspace::safe_path(&root, &rel)?;
                    u.editor.change_dir(rel);
                    u.redraw = true;
                } else {
                    u.saved()?;
                    if let Some(text) = read_editor_file(u, &root, &rel) {
                        load(u, rel, Some(text));
                    }
                }
                Ok(())
            });
        }
    });
    files.set_position(u.editor.files_scroll);
    u.editor.files = Some(files);
    empty
}

fn create_file(u: &mut Ui) -> Result<()> {
    u.idle()?;
    u.saved()?;
    if let Some(path) = ask("New file path, relative to this folder", "") {
        let root = u.editor_root()?;
        let rel = u.editor.dir.join(path);
        ensure!(
            !workspace::safe_path(&root, &rel)?.try_exists()?,
            "File already exists"
        );
        load(u, rel, None);
    }
    Ok(())
}

fn close_find(u: &mut Ui) -> Result<()> {
    u.editor.query = None;
    u.redraw = true;
    Ok(())
}

fn find_bar(x: i32, y: i32, w: i32, query: &str) {
    rect(x, y, w, 40, 8, SIDE);
    icons::icon("Find", x + 12, y + 12, 16, SUB);
    let mut input = lifetime::input(x + 36, y + 4, w - 190, 32);
    input.set_frame(FrameType::FlatBox);
    input.set_color(SIDE);
    input.set_text_color(FG);
    input.set_cursor_color(ACCENT);
    input.set_selection_color(HIGHLIGHT);
    input.set_text_size(14);
    input.set_value(query);
    input.set_trigger(CallbackTrigger::Changed);
    input.set_callback(|i| {
        let text = i.value();
        post(move |u| {
            u.editor.query = Some(text);
            Ok(())
        });
    });
    input.handle(|_, event| {
        if event != Event::KeyDown {
            return false;
        }
        match app::event_key() {
            Key::Enter => post(Ui::find_next),
            Key::Escape => post(close_find),
            _ => return false,
        }
        true
    });
    button(x + w - 144, y + 5, 68, 30, "Next", TILE, FG, Ui::find_next);
    button(x + w - 72, y + 5, 66, 30, "Close", SIDE, SUB, close_find);
    let _ = input.take_focus();
}

fn conflict_bar(x: i32, y: i32, w: i32) {
    rect(x, y, w, 44, 8, TINT);
    label(x + 12, y, w - 230, 44, "Changed on disk", 13, FG, BOLD);
    button(x + w - 214, y + 6, 86, 32, "Compare", TILE, FG, |u| {
        let root = u.editor_root()?;
        let current = workspace::read_file(&root, &u.editor.rel)?;
        let mut disk = readonly();
        disk.set_text(&current);
        u.editor.disk = Some(disk);
        u.redraw = true;
        Ok(())
    });
    button(
        x + w - 122,
        y + 6,
        116,
        32,
        "Keep editing",
        TINT,
        ACCENT,
        |u| {
            u.editor.conflict = false;
            u.editor.disk = None;
            u.notice.clear();
            u.redraw = true;
            Ok(())
        },
    );
}

fn more_file_actions(u: &mut Ui) -> Result<()> {
    if picker::preference("File actions", vec!["Reload from disk".into()], 0).is_some()
        && (!u.editor.dirty()
            || confirm(
                &format!(
                    "Reload from disk?\n\nDiscard unsaved edits to {}.",
                    u.editor.rel.display()
                ),
                "Reload",
            ))
    {
        let rel = u.editor.rel.clone();
        let root = u.editor_root()?;
        if let Some(text) = read_editor_file(u, &root, &rel) {
            load(u, rel, Some(text));
            u.notice.clear();
        }
    }
    Ok(())
}

fn editor_header(u: &mut Ui, x: i32, w: i32) {
    let end = x + w;
    let path_w = w - 192;
    let name = u
        .editor
        .rel
        .file_name()
        .unwrap_or_default()
        .to_string_lossy();
    let parent = u
        .editor
        .rel
        .parent()
        .unwrap_or(Path::new(""))
        .to_string_lossy();
    draw::set_font(BOLD, 14);
    let name_w = (draw::width(&name).ceil() as i32 + 3).min(path_w);
    let mut offset = 0;
    if !parent.is_empty() && path_w - name_w > 50 {
        draw::set_font(FONT, 13);
        let width = (draw::width(&parent).ceil() as i32 + 3).min(path_w - name_w - 18);
        label(x, 80, width, 36, &parent, 13, SUB, FONT);
        label(x + width + 4, 80, 14, 36, "/", 13, SUB, FONT);
        offset = width + 18;
    }
    label(x + offset, 80, name_w, 36, &name, 14, FG, BOLD);
    let mut marker = lifetime::frame(x + offset + name_w + 10, 86, 76, 24);
    marker.draw(|b| {
        draw::set_draw_color(ACCENT);
        draw::draw_pie(b.x(), b.y() + 9, 6, 6, 0., 360.);
        draw::set_font(FONT, 12);
        draw::draw_text2(
            "Unsaved",
            b.x() + 12,
            b.y(),
            64,
            24,
            Align::Left | Align::Inside,
        );
    });
    u.editor.marker = Some(marker);
    let (find, save) = if cfg!(target_os = "macos") {
        ("Find in file (Cmd+F)", "Save (Cmd+S)")
    } else {
        ("Find in file (Ctrl+F)", "Save (Ctrl+S)")
    };
    icon_button(end - 92, 84, 28, "Find", find, BG, SUB, Ui::find);
    icon_button(end - 60, 84, 28, "Save", save, BG, SUB, Ui::save_editor);
    icon_button(
        end - 28,
        84,
        28,
        "File actions",
        "More file actions",
        BG,
        SUB,
        more_file_actions,
    );
    rect(x, 116, w, 1, 0, LINE);
}

fn code(u: &mut Ui, right: i32, ew: i32, h: i32) {
    let Some(repo) = u.repo.as_ref() else { return };
    let local = repo.local;
    let root = if local {
        repo.root.clone()
    } else if let Ok(c) = u.active() {
        repo.tree(&c)
    } else {
        return;
    };
    let empty = u
        .sidebar_bounds()
        .is_some_and(|bounds| explorer(u, root.join(&u.editor.dir), bounds));
    let mut top = 124;
    if let Some(error) = &u.editor.problem {
        let y = if u.editor.rel.as_os_str().is_empty() {
            78
        } else {
            top
        };
        rect(right, y, ew, 64, 8, TINT);
        label(right + 12, y + 6, ew - 100, 24, error, 14, FG, BOLD);
        label(
            right + 12,
            y + 31,
            ew - 24,
            24,
            "Open a UTF-8 text file up to 2 MiB.",
            13,
            SUB,
            FONT,
        );
        button(
            right + ew - 80,
            y + 8,
            70,
            28,
            "Dismiss",
            TINT,
            ACCENT,
            |u| {
                u.editor.problem = None;
                u.redraw = true;
                Ok(())
            },
        );
        top += 74;
    }
    if u.editor.rel.as_os_str().is_empty() {
        if empty && local {
            let left = right + (ew - 334) / 2;
            let top = h / 2 - 86;
            logo(left, top, 40);
            label(left, top + 58, 332, 32, "Start with a file", 23, FG, BOLD);
            label(
                left,
                top + 96,
                336,
                26,
                "Edit locally. Set up Git with your first chat.",
                14,
                SUB,
                FONT,
            );
            button(
                left,
                top + 140,
                138,
                38,
                "New file",
                ACCENT,
                ON_ACCENT,
                create_file,
            );
            return;
        }
        let left = right + (ew - 290) / 2;
        let y = h / 2 - 66;
        icons::icon("Code", left, y, 32, ACCENT);
        label(left, y + 46, 290, 34, "Open a file", 23, FG, BOLD);
        label(
            left,
            y + 82,
            290,
            28,
            "Select a file from the tree or search.",
            14,
            SUB,
            FONT,
        );
        button(
            left,
            y + 126,
            116,
            34,
            "Find file",
            ACCENT,
            ON_ACCENT,
            picker::files,
        );
        button(
            left + 126,
            y + 126,
            104,
            34,
            "New file",
            TILE,
            FG,
            create_file,
        );
        return;
    }
    editor_header(u, right, ew);
    if u.editor.conflict {
        conflict_bar(right, top, ew);
        top += 54;
    }
    if let Some(query) = &u.editor.query {
        find_bar(right, top, ew, query);
        top += 50;
    }
    let mut bottom = h - 30;
    if let Some(disk) = &u.editor.disk {
        let mid = (top + bottom) / 2;
        rect(right, mid, ew, 1, 0, LINE);
        label(right, mid + 2, ew, 32, "On disk · read only", 13, SUB, BOLD);
        let mut preview = display(right, mid + 36, ew, bottom - mid - 36, disk.clone(), false);
        preview.set_text_size(u.settings.editor_size);
        if u.settings.wrap {
            preview.wrap_mode(WrapMode::AtBounds, 0);
        }
        let (_, line, offset) = u.editor.viewport();
        preview.scroll(line, offset);
        bottom = mid - 6;
    }
    let mut ed = lifetime::editor(right, top, ew, bottom - top);
    ed.set_frame(FrameType::FlatBox);
    ed.set_color(BG);
    ed.set_text_color(FG);
    ed.set_cursor_color(ACCENT);
    ed.set_text_font(MONO);
    ed.set_text_size(u.settings.editor_size);
    ed.set_selection_color(HIGHLIGHT);
    ed.set_buffer(u.editor.buf.clone());
    if u.settings.wrap {
        ed.wrap_mode(WrapMode::AtBounds, 0);
    }
    ed.set_linenumber_bgcolor(BG);
    ed.set_linenumber_fgcolor(SUB);
    ed.set_linenumber_font(MONO);
    ed.set_linenumber_size(u.settings.editor_size - 1);
    u.editor.configure_gutter(&mut ed, u.settings.line_numbers);
    if u.editor.buf.length() <= 128 * 1024 {
        let size = u.settings.editor_size;
        // FLTK spaces lines by the tallest style; keep the glyphs at the user's size.
        draw::set_font(MONO, size);
        let leading = (size * 3 / 2 - draw::height()).max(0);
        highlight::code(&mut ed, &u.editor.style, size, leading);
    }
    ed.handle(|_, ev| {
        if ev != Event::KeyDown || !app::is_event_command() {
            return false;
        }
        if app::event_key() == Key::from_char('s') {
            post(Ui::save_editor);
            return true;
        }
        if app::event_key() == Key::from_char('f') {
            post(Ui::find);
            return true;
        }
        false
    });
    let (cursor, line, offset) = u.editor.viewport();
    ed.set_insert_position(cursor);
    ed.scroll(line, offset);
    if u.busy {
        ed.deactivate();
    } else if u.editor.query.is_none() {
        let _ = ed.take_focus();
    }
    u.editor.widget = Some(ed);
}

pub(super) fn load(u: &mut Ui, rel: PathBuf, text: Option<String>) {
    if editor::file_notice(&u.notice) {
        u.notice.clear();
    }
    u.editor.reset_view();
    u.editor
        .replace_document(text.as_deref().unwrap_or_default());
    u.editor.set_original(text);
    u.editor.rel = rel;
    u.redraw = true;
}
