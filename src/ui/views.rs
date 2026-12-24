use super::*;
use fltk::{browser::HoldBrowser, draw, text::WrapMode};
const RAIL: i32 = 222;

pub(super) fn paint(u: &mut Ui) {
    u.redraw = false;
    let pos = u
        .editor
        .widget
        .take()
        .map(|w| w.insert_position())
        .unwrap_or(u.editor_cursor);
    u.editor_cursor = pos;
    u.activity.widget = None;
    let cursor = u.composer.take().map(|c| c.insert_position());
    u.panels.clear();
    lifetime::retire(0);
    u.win.clear();
    build_panel(u, pos);
    if let (Some(at), Some(c)) = (cursor, &mut u.composer) {
        c.set_insert_position(at.min(u.draft.length()));
        c.show_insert_position();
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
        build_panel(u, 0);
    }
}

fn build_panel(u: &mut Ui, pos: i32) {
    u.win.begin();
    let (w, h) = (u.win.w(), u.win.h());
    let panel = lifetime::panel(0, 0, w, h);
    if u.preferences {
        settings(u, w, h);
    } else if u.page == Page::Setup {
        setup(u, w, h);
    } else {
        nav(u, w, h);
        let x = RAIL + 28;
        let width = w - x - 28;
        match u.page {
            Page::Chat => chat(u, x, width, h),
            Page::Code => code(u, x, width, h, pos),
            Page::Changes => changes(u, x, width, h),
            Page::GitHub => github_view(u, x, width, h),
            _ => {}
        }
        rect(RAIL, h - 32, w - RAIL, 1, 0, LINE);
        let msg = if u.notice.is_empty() {
            if u.stop.is_some() {
                "Working in the chat worktree"
            } else {
                "Ready"
            }
        } else {
            &u.notice
        };
        label(x, h - 31, width - 140, 30, msg, 12, SUB, FONT);
        let (state, col) = if !u.sync_error.is_empty() {
            ("GitHub offline", ROSE)
        } else if u.last.is_some() {
            ("GitHub synced", MINT)
        } else {
            ("Local workspace", SUB)
        };
        icons::icon("Dot", w - 161, h - 24, 16, col);
        label(w - 138, h - 31, 134, 30, state, 12, col, FONT);
    }
    panel.end();
    u.panels.push((u.page, panel));
    u.win.end();
    u.win.redraw();
}

fn accounts(u: &Ui, x: i32, y: i32, w: i32) {
    for (row, i) in [1usize, 2, 3, 4, 0].into_iter().enumerate() {
        let p = i.checked_sub(1).map(|k| ALL[k]);
        let name = p.map(Provider::name).unwrap_or("GitHub");
        let selected = p == Some(u.provider);
        let state = u.accounts[i];
        let py = y + row as i32 * 45;
        let subtitle = match state {
            Account::Configured => "No saved login · Use config or connect",
            Account::Legacy => "OpenCode 1 · Upgrade for native chat",
            Account::Unchecked if p == Some(Provider::Antigravity) => "Google account",
            Account::Missing | Account::SignIn if p == Some(Provider::Antigravity) => {
                "Google sign-in available"
            }
            Account::Unchecked if p == Some(Provider::OpenCode) => "Use your OpenCode profile",
            Account::Connected if p == Some(Provider::OpenCode) => {
                if selected {
                    "OpenCode 2 · Current agent"
                } else {
                    "Connected to OpenCode"
                }
            }
            Account::Missing if p == Some(Provider::OpenCode) => "Install OpenCode 2",
            Account::Unchecked => {
                if p.is_some() {
                    "Check your CLI sign-in"
                } else {
                    "Issues and pull requests"
                }
            }
            Account::Checking => "Checking account…",
            Account::Connected if selected => "Connected · Current agent",
            Account::Connected => "Connected",
            Account::Missing => "CLI not found",
            Account::SignIn if i == 1 && crate::profile::codex().ok().flatten().is_some() => {
                "Read-only home · Sign in for Zee"
            }
            Account::SignIn => "Sign-in required",
        };
        if row > 0 {
            rect(x + 44, py, w - 44, 1, 0, LINE);
        }
        icons::icon(name, x + 4, py + 11, 22, if selected { ACCENT } else { FG });
        label(x + 44, py + 1, w - 175, 22, name, 14, FG, BOLD);
        label(
            x + 44,
            py + 21,
            if p == Some(Provider::Antigravity) {
                w - 291
            } else {
                w - 235
            },
            20,
            subtitle,
            12,
            if state == Account::Connected {
                MINT
            } else {
                SUB
            },
            FONT,
        );
        if p == Some(Provider::Antigravity) && state != Account::Connected {
            if u.signing_in.is_some() {
                button(
                    x + w - 110,
                    py + 6,
                    110,
                    32,
                    "Cancel",
                    SOFT,
                    FG,
                    Ui::google_sign_in,
                );
            } else if state != Account::Checking {
                button(
                    x + w - 240,
                    py + 6,
                    158,
                    32,
                    "Sign in with Google",
                    TINT,
                    ACCENT,
                    Ui::google_sign_in,
                );
                button(x + w - 76, py + 6, 76, 32, "Check", SOFT, FG, move |u| {
                    u.idle()?;
                    u.check_account(i);
                    Ok(())
                });
            }
            continue;
        }
        if p == Some(Provider::OpenCode) && !matches!(state, Account::Checking | Account::Missing) {
            button(
                x + w - 185,
                py + 6,
                90,
                32,
                "Connect",
                TINT,
                ACCENT,
                Ui::connect_opencode,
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
            Account::Checking => "Checking",
            Account::Connected if p.is_some() && !selected => "Select",
            Account::Connected => "Recheck",
        };
        button(
            x + w - 88,
            py + 6,
            88,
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
                    Account::Connected | Account::Configured if p.is_some() && !selected => {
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
}
fn setup(u: &Ui, w: i32, h: i32) {
    let x = (w - 880) / 2;
    let y = (h - 534) / 2;
    let rx = x + 392;
    let rw = 488;
    let dir = u.repo.as_ref().map(|r| r.root.as_path());
    rect(0, 0, w, h, 0, BG);
    logo(x, y + 7, 36);
    label(x + 47, y + 4, 144, 42, "Zee", 23, FG, BOLD);
    button(
        x + 761,
        y + 9,
        119,
        34,
        "Settings",
        BG,
        SUB,
        Ui::toggle_settings,
    );
    rect(x, y + 66, 880, 1, 0, LINE);
    let project = dir
        .and_then(|path| path.file_name())
        .map(|name| name.to_string_lossy());
    label(
        x,
        y + 95,
        328,
        40,
        project.as_deref().unwrap_or("Open a project"),
        23,
        FG,
        BOLD,
    );
    label(
        x,
        y + 136,
        336,
        24,
        if dir.is_some() {
            "Project selected. Or choose another below."
        } else {
            "Start with a folder or a GitHub repository."
        },
        14,
        SUB,
        FONT,
    );
    rect(x + 354, y + 106, 1, 335, 0, LINE);
    for (i, (icon, title, subtitle)) in [
        (
            "Project",
            "Open folder",
            "Use an existing folder, even if it’s empty",
        ),
        ("New chat", "New project", "Create a folder on this device"),
        (
            "GitHub",
            "Clone GitHub",
            "Download a repository and open it here",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let mut b = button(
            x - 5,
            y + 187 + i as i32 * 82,
            333,
            70,
            title,
            BG,
            FG,
            move |u| match i {
                0 => projects::open(u),
                1 => projects::create(u),
                _ => projects::clone(u),
            },
        );
        if u.busy {
            b.deactivate()
        }
        b.draw(move |b| {
            let (x, y) = (b.x(), b.y());
            let over = b.has_focus()
                || b.value()
                || app::belowmouse::<fltk::widget::Widget>()
                    .is_some_and(|v| v.as_widget_ptr() == b.as_widget_ptr());
            draw::draw_rbox(x, y, b.w(), b.h(), 11, true, if over { SOFT } else { BG });
            draw::draw_rbox(
                x + 6,
                y + 12,
                44,
                44,
                11,
                true,
                if over { BG } else { TILE },
            );
            icons::draw(icon, x + 17, y + 23, 22, if over { ACCENT } else { FG });
            draw::set_draw_color(FG);
            draw::set_font(BOLD, 15);
            draw::draw_text(title, x + 62, y + 28);
            draw::set_draw_color(SUB);
            draw::set_font(FONT, 12);
            fitted(subtitle, x + 62, y + 49, 267);
            if over {
                icons::draw("Next", x + b.w() - 27, y + 13, 16, ACCENT)
            }
        });
    }
    label(rx, y + 95, rw, 40, "Choose one agent", 23, FG, BOLD);
    label(
        rx,
        y + 136,
        rw,
        24,
        "Check a sign-in now or later in chat. GitHub is optional.",
        14,
        SUB,
        FONT,
    );
    accounts(u, rx, y + 212, rw);
    rect(x, y + 464, 880, 1, 0, LINE);
    let note = if !u.notice.is_empty() {
        u.notice.clone()
    } else if let Some(dir) = dir {
        dir.display().to_string()
    } else {
        "Chats stay on this device. You can edit files without signing in.".into()
    };
    icons::icon(
        if u.busy {
            "Refresh"
        } else if dir.is_some() {
            "Project"
        } else {
            "Shield"
        },
        x,
        y + 499,
        17,
        SUB,
    );
    label(
        x + 26,
        y + 486,
        585,
        42,
        &note,
        13,
        if u.busy { ACCENT } else { SUB },
        FONT,
    );
    if u.opening.is_some() {
        button(x + 631, y + 483, 249, 46, "Cancel clone", SOFT, FG, |u| {
            if let Some(stop) = &u.opening {
                stop.store(true, Ordering::Release);
                u.notice = "Cancelling…".into();
                u.redraw = true;
            }
            Ok(())
        });
    } else if !u.busy && dir.is_some() {
        button(x + 631, y + 483, 249, 46, "Open workspace", FG, BG, |u| {
            u.idle()?;
            u.start()
        });
    }
}

fn settings(u: &Ui, w: i32, h: i32) {
    let x = (w - 748) / 2;
    let y = (h - 564) / 2;
    rect(0, 0, w, h, 0, BG);
    button(
        x - 4,
        y,
        96,
        34,
        if u.page == Page::Chat {
            "To chat"
        } else {
            "Back"
        },
        SIDE,
        FG,
        Ui::toggle_settings,
    );
    label(x + 105, y - 2, 340, 38, "Settings", 23, FG, BOLD);
    if preferences::body(u, x, y) {
        return;
    }
    rect(x, y + 52, 748, 1, 0, LINE);
    label(x, y + 70, 184, 30, "Appearance", 16, FG, BOLD);
    label(x, y + 102, 182, 22, "Choose a theme.", 13, SUB, FONT);
    let left = x + 207;
    for (idx, theme) in [Theme::System, Theme::Light, Theme::Dark]
        .into_iter()
        .enumerate()
    {
        let px = left + idx as i32 * 184;
        let active = theme == u.settings.theme;
        let mut b = button(px, y + 75, 173, 99, theme.name(), TILE, FG, move |u| {
            u.save_settings(Settings {
                theme,
                ..u.settings.clone()
            })
        });
        b.draw(move |b| {
            let (x, y) = (b.x(), b.y());
            draw::draw_rbox(x, y, 173, 99, 10, true, if active { TINT } else { SIDE });
            draw::draw_rbox(
                x,
                y,
                173,
                99,
                10,
                false,
                if active || b.has_focus() {
                    ACCENT
                } else {
                    LINE
                },
            );
            for i in 0..2 {
                let dark = theme.dark(i == 1);
                let bg = Color::from_hex(if dark { 0x242526 } else { 0xffffff });
                let stroke = Color::from_hex(if dark { 0x868889 } else { 0xc0bfbd });
                let side = Color::from_hex(if dark { 0x363738 } else { 0xe7e7e5 });
                draw::push_clip(x + 12 + i * 75, y + 10, 75, 51);
                draw::draw_rbox(x + 12, y + 10, 149, 51, 5, true, bg);
                draw::draw_rbox(x + 12, y + 10, 149, 51, 5, false, LINE);
                draw::draw_rect_fill(x + 17, y + 15, 31, 41, side);
                draw::draw_rect_fill(x + 55, y + 19, 34, 4, stroke);
                draw::draw_rect_fill(x + 55, y + 29, 74, 3, side);
                draw::draw_rect_fill(x + 55, y + 38, 53, 3, side);
                draw::draw_rbox(x + 128, y + 46, 24, 8, 3, true, Color::from_hex(0xe57b40));
                draw::pop_clip();
            }
            icons::draw(theme.name(), x + 14, y + 71, 17, FG);
            draw::set_font(BOLD, 13);
            draw::set_draw_color(FG);
            draw::draw_text(theme.name(), x + 41, y + 85);
            if active {
                icons::draw("Finish", x + 140, y + 70, 18, ACCENT);
            }
        });
    }
    label(left, y + 186, 330, 34, "Editor font size", 14, FG, FONT);
    for d in [-1, 1] {
        button(
            left + 416 + (d + 1) * 45,
            y + 186,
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
        left + 469,
        y + 186,
        40,
        33,
        &u.settings.editor_size.to_string(),
        14,
        FG,
        FONT,
    );
    rect(x, y + 242, 748, 1, 0, LINE);
    label(x, y + 262, 180, 27, "Accounts", 16, FG, BOLD);
    label(x, y + 296, 195, 21, "Only the agent you", 13, SUB, FONT);
    label(x, y + 317, 195, 21, "choose starts up.", 13, SUB, FONT);
    accounts(u, left, y + 251, 541);
    rect(x, y + 488, 748, 1, 0, LINE);
    if u.accounts[1] == Account::SignIn
        && let Ok(Some(home)) = crate::profile::codex()
    {
        label(
            x,
            y + 496,
            748,
            25,
            "Codex's usual profile is read-only. Connect to sign in to a separate, writable profile.",
            13,
            FG,
            FONT,
        );
        label(
            x,
            y + 521,
            748,
            25,
            &home.display().to_string(),
            12,
            SUB,
            MONO,
        );
    } else {
        label(
            x,
            y + 504,
            748,
            34,
            if u.notice.is_empty() {
                "Sign in with your provider. Zee never asks for your password."
            } else {
                &u.notice
            },
            13,
            SUB,
            FONT,
        );
    }
}

fn browser(x: i32, y: i32, w: i32, h: i32, bg: Color) -> HoldBrowser {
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
        u.start_github();
        u.poll(true);
    }
    Ok(())
}
fn nav(u: &Ui, w: i32, h: i32) {
    rect(0, 0, RAIL, h, 0, SIDE);
    rect(RAIL, 0, 1, h, 0, LINE);
    logo(17, 18, 27);
    label(55, 13, 110, 36, "Zee", 21, FG, BOLD);
    let repo = u.repo.as_ref().unwrap();
    let name = repo.root.file_name().unwrap_or_default().to_string_lossy();
    let mut project = button(13, 66, 196, 37, "Project", SIDE, FG, |u| {
        u.idle()?;
        u.page = Page::Setup;
        u.redraw = true;
        Ok(())
    });
    project.set_tooltip("Open another project or connect accounts");
    let name = name.to_string();
    project.draw(move |b| {
        draw::draw_rbox(
            b.x(),
            b.y(),
            b.w(),
            b.h(),
            7,
            true,
            if b.has_focus() || b.value() {
                SOFT
            } else {
                SIDE
            },
        );
        icons::draw("Project", b.x() + 6, b.y() + 10, 17, SUB);
        draw::set_draw_color(FG);
        draw::set_font(BOLD, 14);
        draw::push_clip(b.x() + 32, b.y(), 136, b.h());
        draw::draw_text(&name, b.x() + 32, b.y() + 24);
        draw::pop_clip();
        draw::set_draw_color(SUB);
        draw::draw_line(b.x() + 174, b.y() + 17, b.x() + 178, b.y() + 21);
        draw::draw_line(b.x() + 178, b.y() + 21, b.x() + 182, b.y() + 17);
    });
    button(14, 113, 194, 37, "New chat", SOFT, FG, Ui::new_chat).set_tooltip("New isolated chat");
    let mut find = button(12, 168, 102, 32, "Find chat", SIDE, SUB, picker::chats);
    find.set_tooltip(if cfg!(target_os = "macos") {
        "Search active and archived chats · Cmd + J"
    } else {
        "Search active and archived chats · Ctrl + J"
    });
    if u.chats.is_empty() || u.busy {
        find.deactivate();
    }
    button(
        115,
        168,
        95,
        32,
        if u.archive { "Active" } else { "Archive" },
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
        .filter(|(_, c)| c.done == u.archive)
        .map(|(i, _)| i)
        .collect();
    if indices.is_empty() {
        label(
            19,
            215,
            180,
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
    } else if indices.len() as i32 * 38 < h - 288 {
        for (n, &i) in indices.iter().enumerate() {
            let c = &u.chats[i];
            let current = u.selected == Some(i);
            let mut item = button(12, 208 + n as i32 * 38, 198, 35, "", SIDE, FG, move |u| {
                if u.selected == Some(i) {
                    return navigate(u, Page::Chat);
                }
                if u.ready_to_leave()? {
                    u.select(Some(i))?;
                }
                Ok(())
            });
            item.set_tooltip(&c.title);
            let title = c.title.replace(['\r', '\n', '\t'], " ");
            let provider = c.provider;
            item.draw(move |b| {
                let fill = if current {
                    TINT
                } else if b.has_focus() || b.value() {
                    LINE
                } else {
                    SIDE
                };
                draw::draw_rbox(b.x(), b.y(), b.w(), b.h(), 7, true, fill);
                icons::draw(
                    provider.name(),
                    b.x() + 9,
                    b.y() + 10,
                    15,
                    if current { ACCENT } else { SUB },
                );
                draw::set_font(FONT, 14);
                draw::set_draw_color(FG);
                draw::push_clip(b.x() + 33, b.y(), 154, 35);
                design::fitted(&title, b.x() + 33, b.y() + 23, 151);
                draw::pop_clip();
            });
        }
    } else {
        let mut list = browser(12, 208, 198, h - 286, SIDE);
        for &i in &indices {
            list.add(&format!(
                "  {}",
                u.chats[i].title.replace(['\n', '\t'], " ")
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
                        return navigate(u, Page::Chat);
                    }
                    if u.ready_to_leave()? {
                        u.select(Some(i))?;
                    }
                    Ok(())
                });
            }
        });
    }
    rect(15, h - 68, 192, 1, 0, LINE);
    button(
        10,
        h - 55,
        110,
        39,
        "Settings",
        SIDE,
        FG,
        Ui::toggle_settings,
    );
    label(
        151,
        h - 55,
        61,
        39,
        if cfg!(target_os = "macos") {
            "Cmd  ,"
        } else {
            "Ctrl  ,"
        },
        12,
        SUB,
        FONT,
    );
    for (i, (name, page)) in [
        ("Chat", Page::Chat),
        ("Code", Page::Code),
        ("Changes", Page::Changes),
        ("GitHub", Page::GitHub),
    ]
    .into_iter()
    .enumerate()
    {
        let x = RAIL + 15 + i as i32 * 101;
        let active = u.page == page;
        let mut tab = button(
            x,
            13,
            100,
            36,
            name,
            if active { TINT } else { BG },
            if active { ACCENT } else { SUB },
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
    }
    {
        let width = (w - 885).clamp(75, 156);
        button(
            w - 232 - width,
            15,
            width,
            32,
            if width < 120 {
                if cfg!(target_os = "macos") {
                    "Cmd K"
                } else {
                    "Ctrl K"
                }
            } else {
                "Commands"
            },
            SIDE,
            SUB,
            picker::commands,
        )
        .set_tooltip(if cfg!(target_os = "macos") {
            "Cmd + K"
        } else {
            "Ctrl + K"
        });
    }
    if u.is_local() {
        label(w - 200, 14, 186, 34, "Local folder", 13, SUB, FONT);
    } else if let Ok(chat) = u.chat() {
        icons::icon("Changes", w - 221, 23, 16, SUB);
        let status = if chat.done {
            "Archived".into()
        } else {
            format!("{} / {}", chat.base, &chat.id[24..])
        };
        label(w - 196, 14, 183, 34, &status, 13, SUB, FONT);
    }
    rect(RAIL, 62, w - RAIL, 1, 0, LINE);
}
fn suggestions(u: &Ui, x: i32, w: i32, available: i32) {
    let width = w.min(520);
    let left = x + (w - width) / 2;
    let tall = available >= 360;
    let top = 130 + (available - if tall { 330 } else { 224 }) / 2;
    if tall {
        logo(left, top, 38);
    }
    let y = top + if tall { 55 } else { 0 };
    label(left, y, width, 38, "What are we building?", 25, FG, BOLD);
    let name = u
        .repo
        .as_ref()
        .and_then(|r| r.root.file_name())
        .unwrap_or_default()
        .to_string_lossy();
    label(
        left,
        y + 43,
        width,
        25,
        &format!(
            "Start a draft with {} in {name}. You can edit it before sending.",
            u.provider.name()
        ),
        14,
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
        let step = if tall { 66 } else { 48 };
        let mut b = button(
            left,
            y + 80 + i as i32 * step,
            width,
            step - 7,
            title,
            BG,
            FG,
            move |u| {
                u.idle()?;
                if u.draft.length() == 0 || confirm("Replace your current draft?", "Replace") {
                    u.draft.set_text(prompt);
                    if let Some(c) = &mut u.composer {
                        c.set_insert_position(u.draft.length());
                        let _ = c.take_focus();
                    }
                }
                Ok(())
            },
        );
        b.set_tooltip(prompt);
        b.draw(move |b| {
            let over = b.has_focus()
                || b.value()
                || app::belowmouse::<fltk::widget::Widget>()
                    .is_some_and(|v| v.as_widget_ptr() == b.as_widget_ptr());
            draw::draw_rbox(
                b.x(),
                b.y(),
                b.w(),
                b.h(),
                10,
                true,
                if over { SOFT } else { TILE },
            );
            let mid = b.y() + b.h() / 2;
            draw::draw_rbox(b.x() + 10, mid - 14, 28, 28, 7, true, TINT);
            icons::draw(kind, b.x() + 15, mid - 9, 18, ACCENT);
            draw::set_font(BOLD, 14);
            draw::set_draw_color(FG);
            draw::draw_text(title, b.x() + 50, mid + if tall { -4 } else { 5 });
            if tall {
                draw::set_font(FONT, 13);
                draw::set_draw_color(SUB);
                fitted(hint, b.x() + 50, mid + 16, b.w() - 88);
            }
            icons::draw(
                "Next",
                b.x() + b.w() - 30,
                mid - 8,
                16,
                if over { ACCENT } else { SUB },
            );
        });
    }
}

fn agent_setup(u: &Ui, x: i32) {
    let provider = u.provider;
    let name = provider.name();
    let (status, color) = match u.accounts[provider as usize + 1] {
        Account::Connected => ("connected", MINT),
        Account::Configured => ("using config", SUB),
        Account::Checking => ("checking…", SUB),
        Account::Unchecked => {
            button(
                x,
                83,
                216,
                34,
                &format!("Check {name}"),
                TINT,
                ACCENT,
                move |u| {
                    u.idle()?;
                    u.check_on_demand(provider, |_| Ok(()));
                    Ok(())
                },
            )
            .set_tooltip("Check your sign-in without sending a message");
            return;
        }
        Account::Missing | Account::Legacy | Account::SignIn => {
            button(
                x,
                83,
                216,
                34,
                &format!("Set up {name}"),
                TINT,
                ACCENT,
                Ui::toggle_settings,
            );
            return;
        }
    };
    label(
        x,
        83,
        216,
        34,
        &format!("{name} · {status}"),
        14,
        color,
        FONT,
    );
}

fn chat(u: &mut Ui, x: i32, w: i32, h: i32) {
    let chat = u.chat().ok();
    let done = chat.as_ref().is_some_and(|c| c.done);
    let title = chat
        .as_ref()
        .map(|c| c.title.as_str())
        .unwrap_or("New chat");
    label(x, 83, w - 236, 33, title, 17, FG, BOLD);
    if chat.is_none() && !u.busy {
        agent_setup(u, x + w - 216);
    }
    if chat.is_some() && !done && !u.busy {
        button(x + w - 216, 83, 112, 34, "Pin notes", TILE, SUB, |u| {
            u.idle()?;
            let mut c = u.active()?;
            if let Some(notes) =
                sheet::input("Always include these instructions with this chat", &c.notes)
            {
                ensure!(notes.len() <= 8192, "Keep notes under 8 KiB");
                c.notes = notes;
                u.repo()?.write(&c)?;
                u.chats[u.selected.unwrap()] = c;
                u.redraw = true;
            }
            Ok(())
        });
        button(x + w - 94, 83, 94, 34, "Finish", TILE, SUB, |u| {
            let mut c = u.active()?;
            ensure!(
                u.draft.length() == 0,
                "Clear the unsent message before finishing"
            );
            if confirm(
                "Remove this clean worktree and archive the chat? The local branch and messages will be kept.",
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
    let y = h - 187;
    let width = w.min(890);
    let x = x + (w - width) / 2;
    let w = width;
    if u.activity.len() == 0 {
        suggestions(u, x, w, y - 139);
    } else {
        u.activity
            .show(x, 127, w, if done { h - 177 } else { y - 153 });
    }
    if done {
        return;
    }
    rect(x, y, w, 137, 16, LINE);
    rect(x + 1, y + 1, w - 2, 135, 15, TILE);
    let profile = &u.settings.agents[u.provider as usize];
    let mut status = if chat.as_ref().is_some_and(|c| !c.notes.is_empty()) {
        "Pinned notes".into()
    } else {
        String::new()
    };
    let model = if profile.model.is_empty() {
        "Default"
    } else {
        &profile.model
    };
    let model_w = (w / 3).min(265);
    let mut choose = button(
        x + 10,
        y + 58,
        model_w,
        28,
        &format!("Model: {model}   ▾"),
        SOFT,
        FG,
        |u| u.choose_model(u.provider),
    );
    choose.set_tooltip(&format!(
        "{} · {} · Choose model for future messages",
        u.provider.name(),
        model
    ));
    let access = u.settings.access;
    let mut permissions = button(
        x + 17 + model_w,
        y + 58,
        166,
        28,
        &format!("Access: {}   ▾", access.name()),
        SOFT,
        if access == Access::Full { ACCENT } else { FG },
        |u| u.choose_access(u.provider),
    );
    permissions.set_tooltip(
        "Access across all agents and chats. Full Access requires confirmation for every send.",
    );
    if u.busy {
        permissions.deactivate();
        choose.deactivate();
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
    composer.set_color(TILE);
    composer.set_selection_color(HIGHLIGHT);
    composer.set_text_color(FG);
    composer.set_cursor_color(ACCENT);
    composer.set_text_font(FONT);
    composer.set_text_size(15);
    composer.set_scrollbar_size(0);
    composer.set_scrollbar_align(Align::empty());
    composer.wrap_mode(WrapMode::AtBounds, 0);
    composer.set_buffer(u.draft.clone());
    composer.set_insert_position(u.draft.length());
    let draft = u.draft.clone();
    let hint = if u.stop.is_some() {
        "Write your next message…".to_owned()
    } else {
        format!("Ask {} about your project…", u.provider.name())
    };
    composer.super_draw_first(true);
    composer.draw(move |c| {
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
    composer.handle(|_, ev| {
        if ev == Event::KeyDown && app::event_key() == Key::Enter && app::is_event_command() {
            post(Ui::send);
            return true;
        }
        false
    });
    if u.busy && u.stop.is_none() {
        composer.deactivate();
    } else {
        let _ = composer.take_focus();
    }
    u.composer = Some(composer);
    let help = if u.stop.is_some() {
        "Draft for next turn"
    } else if cfg!(target_os = "macos") {
        "Cmd + Enter"
    } else {
        "Ctrl + Enter"
    };
    if !status.is_empty() && w - model_w > 444 {
        label(
            x + 192 + model_w,
            y + 63,
            w - 385 - model_w,
            20,
            &status,
            12,
            SUB,
            FONT,
        );
    }
    let hw = if u.stop.is_some() { 165 } else { 88 };
    label(x + w - hw - 11, y + 64, hw, 20, help, 12, SUB, FONT);
    let step = ((w - 119) / 4).min(126);
    for (i, p) in ALL.into_iter().enumerate() {
        let selected = u.provider == p;
        let mut b = button(
            x + 10 + i as i32 * step,
            y + 91,
            step - 3,
            34,
            p.name(),
            if selected { TINT } else { TILE },
            if selected { ACCENT } else { SUB },
            move |u| u.switch(p),
        );
        b.set_tooltip(if u.stop.is_some() {
            "Switch after this reply"
        } else {
            p.name()
        });
        if u.busy {
            b.deactivate();
        }
    }
    let stop = u.stop.is_some();
    let mut send = button(
        x + w - 102,
        y + 90,
        90,
        35,
        if stop { "Stop" } else { "Send" },
        if stop { SOFT } else { ACCENT },
        if stop { ROSE } else { ON_ACCENT },
        |u| {
            if let Some(stop) = &u.stop {
                u.activity.mark(Step::Stopping);
                stop.store(true, Ordering::Release);
                return Ok(());
            }
            u.send()
        },
    );
    if u.busy && !stop {
        send.deactivate()
    }
}

fn code(u: &mut Ui, x: i32, w: i32, h: i32, pos: i32) {
    let Some(repo) = u.repo.as_ref() else { return };
    let root = if repo.local {
        repo.root.clone()
    } else if let Ok(c) = u.active() {
        repo.tree(&c)
    } else {
        return;
    };
    let dir = root.join(&u.editor.dir);
    let left = 216;
    let right = x + left + 20;
    let ew = w - left - 20;
    button(x, 80, 66, 34, "Open", TILE, FG, picker::files).set_tooltip(
        if cfg!(target_os = "macos") {
            "Cmd + P"
        } else {
            "Ctrl + P"
        },
    );
    button(x + 71, 80, 75, 34, "+ Folder", TILE, FG, |u| {
        u.idle()?;
        if let Some(name) = ask("Folder name", "") {
            let root = u.editor_root()?;
            let rel = u.editor.dir.join(name);
            fs::create_dir(workspace::safe_path(&root, &rel)?)?;
            u.editor.dir = rel;
            u.redraw = true;
        }
        Ok(())
    });
    let create = |u: &mut Ui| {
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
    };
    button(x + 151, 80, 55, 34, "+ File", TILE, FG, create);
    let mut files = browser(x, 128, left - 8, h - 185, BG);
    let mut entries = vec![];
    if !u.editor.dir.as_os_str().is_empty() {
        files.add("  Parent folder");
        files.set_icon(1, Some(icons::image("Back", 16, SUB)));
        entries.push((true, u.editor.dir.parent().unwrap().to_owned()));
    }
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
            files.add(&format!(
                "  {}{}",
                n.to_string_lossy(),
                if file { "" } else { "/" }
            ));
            files.set_icon(
                files.size(),
                Some(icons::image(
                    if file { "File" } else { "Project" },
                    16,
                    if file { SUB } else { FG },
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
                    if !rel.as_os_str().is_empty() {
                        workspace::safe_path(&root, &rel)?;
                    }
                    u.editor.dir = rel;
                    u.redraw = true;
                } else {
                    u.saved()?;
                    let text = workspace::read_file(&root, &rel)?;
                    load(u, rel, Some(text));
                }
                Ok(())
            });
        }
    });
    rect(right - 15, 79, 1, h - 135, 0, LINE);
    if u.editor.rel.as_os_str().is_empty() {
        if empty && repo.local {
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
                create,
            );
            return;
        }
        label(
            right + 14,
            84,
            ew - 40,
            32,
            if cfg!(target_os = "macos") {
                "Cmd + P to open a file"
            } else {
                "Ctrl + P to open a file"
            },
            16,
            SUB,
            FONT,
        );
        return;
    }
    label(
        right,
        80,
        ew - 252,
        34,
        &u.editor.rel.display().to_string(),
        14,
        SUB,
        MONO,
    );
    button(x + w - 236, 80, 70, 34, "Reload", TILE, FG, |u| {
        if !u.editor.dirty() || confirm("Discard unsaved edits and reload from disk?", "Reload") {
            let rel = u.editor.rel.clone();
            let root = u.editor_root()?;
            let text = workspace::read_file(&root, &rel)?;
            load(u, rel, Some(text));
        }
        Ok(())
    });
    button(x + w - 156, 80, 69, 34, "Find", TILE, FG, Ui::find);
    button(
        x + w - 78,
        80,
        78,
        34,
        "Save",
        ACCENT,
        ON_ACCENT,
        Ui::save_editor,
    );
    let mut ed = lifetime::editor(right, 130, ew, h - 183);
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
    ed.set_linenumber_width(if u.settings.line_numbers { 54 } else { 0 });
    ed.set_linenumber_format("%d  ");
    ed.set_linenumber_bgcolor(BG);
    ed.set_linenumber_fgcolor(SUB);
    ed.set_linenumber_font(MONO);
    ed.set_linenumber_size(u.settings.editor_size - 1);
    if u.editor.buf.length() <= 128 * 1024 {
        ed.set_highlight_data(
            u.editor.style.clone(),
            [FG, ACCENT, MINT, SUB, BLUE]
                .map(|c| style(c, MONO, u.settings.editor_size))
                .to_vec(),
        );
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
    ed.set_insert_position(pos.min(u.editor.buf.length()));
    ed.show_insert_position();
    if u.busy {
        ed.deactivate();
    } else {
        let _ = ed.take_focus();
    }
    u.editor.widget = Some(ed);
}

pub(super) fn load(u: &mut Ui, rel: PathBuf, text: Option<String>) {
    u.editor_cursor = 0;
    u.editor.buf.set_text(text.as_deref().unwrap_or_default());
    u.editor.original = text;
    u.editor.rel = rel;
    u.editor.widget = None;
    u.redraw = true;
}

fn changes(u: &Ui, x: i32, w: i32, h: i32) {
    let Ok(c) = u.active() else { return };
    label(
        x,
        80,
        w - 134,
        34,
        &format!("Changes since branching from {}", c.base),
        18,
        FG,
        BOLD,
    );
    button(x + w - 115, 80, 115, 34, "Refresh", TILE, FG, Ui::review);
    label(x, 119, w, 26, &c.branch(), 13, SUB, MONO);
    let mut buf = u.preview.clone();
    let mut colors = u.preview_style.clone();
    let content = &u.diff[..u.diff.floor_char_boundary(u.diff.len().min(512 * 1024))];
    let mut marks = String::with_capacity(content.len());
    for line in content.split_inclusive('\n') {
        let s = match line.as_bytes().first() {
            Some(b'+') => "B",
            Some(b'-') => "C",
            Some(b'@') => "D",
            _ => "A",
        };
        marks.push_str(&s.repeat(line.len()));
    }
    buf.set_text(content);
    colors.set_text(&marks);
    let mut d = display(x, 158, w, h - 290, buf, false);
    d.set_highlight_data(
        colors,
        [FG, MINT, ROSE, BLUE].map(|c| style(c, MONO, 14)).to_vec(),
    );
    let note = if content.len() != u.diff.len() {
        "Showing the first 512 KiB. Inspect the full diff before committing."
    } else {
        "Commit includes all tracked and untracked changes. Review new files in Code."
    };
    label(x, h - 126, w, 23, note, 13, SUB, FONT);
    let y = h - 89;
    button(x, y, 130, 38, "Commit all", ACCENT, ON_ACCENT, |u| {
        let c = u.active()?;
        if let Some(msg) = ask("Commit all changes in this worktree", &c.title) {
            u.job("Committing", move |r| r.commit(&c, &msg))?;
        }
        Ok(())
    });
    button(x + 140, y, 118, 38, "Push", TILE, FG, |u| {
        let c = u.active()?;
        if confirm("Push this chat branch to origin?", "Push") {
            u.job("Pushing", move |r| {
                r.push(&c)?;
                Ok("Branch pushed".into())
            })?;
        }
        Ok(())
    });
    button(x + 268, y, 169, 38, "Open pull request", TILE, FG, |u| {
        let mut c = u.active()?;
        if let Some(title) = ask(
            &format!(
                "Push to origin and open a PR into {}. Enter a title.",
                c.base
            ),
            &c.title,
        ) && let Some(body) = sheet::input("Pull request description", "")
        {
            u.job("Opening pull request", move |r| {
                let n = github::open_pr(&r, &mut c, title, body)?;
                Ok(format!("Linked PR #{n}"))
            })?;
        }
        Ok(())
    });
    button(x + w - 151, y, 151, 38, "Merge locally", TILE, FG, |u| {
        let mut c = u.active()?;
        if confirm(
            &format!(
                "Fast-forward {} to this chat and remove the clean worktree?",
                c.base
            ),
            "Merge",
        ) {
            u.job("Merging", move |r| {
                r.merge_local(&c)?;
                r.finish(&mut c, None)
                    .context("Merged locally. Checkout retained")?;
                Ok("Merged and archived".into())
            })?;
        }
        Ok(())
    });
}

fn github_view(u: &Ui, x: i32, w: i32, h: i32) {
    let slug = u.repo.as_ref().and_then(|r| r.github.as_deref());
    label(x, 80, w - 270, 35, slug.unwrap_or("GitHub"), 19, FG, BOLD);
    if slug.is_none() || u.accounts[0] != Account::Connected {
        let help = if slug.is_none() {
            "Set origin to a GitHub repository and reopen the project."
        } else {
            "Connect GitHub in Settings to sync issues and pull requests."
        };
        label(x, 155, w, 35, help, 15, SUB, FONT);
        if slug.is_some() {
            button(x, 208, 120, 36, "Settings", TILE, FG, Ui::toggle_settings);
        }
        return;
    }
    button(x + w - 238, 80, 100, 35, "Refresh", TILE, FG, |u| {
        u.poll(true);
        Ok(())
    });
    button(
        x + w - 128,
        80,
        128,
        35,
        "New issue",
        ACCENT,
        ON_ACCENT,
        |u| {
            if let Some(title) = ask("Issue title", "")
                && let Some(body) = sheet::input("Issue description", "")
            {
                u.job("Creating issue", move |r| {
                    github::submit(&r, github::Action::Issue(title, body))
                })?;
            }
            Ok(())
        },
    );
    let info = if !u.sync_error.is_empty() {
        &u.sync_error
    } else if u.sync {
        "Syncing with GitHub"
    } else {
        "Recently updated   /   Open issues and pull requests"
    };
    label(x, 125, w, 26, info, 13, SUB, FONT);
    let width = (w / 3).max(236);
    let mut list = browser(x, 171, width, h - 227, BG);
    let mut ids = vec![];
    for i in &u.items {
        let pr = i.pull_request.is_some();
        list.add(&format!(
            "{}  #{}   {}",
            if pr { "PR" } else { "Issue" },
            i.number,
            i.title
        ));
        list.set_icon(
            list.size(),
            Some(icons::image(
                if pr { "Open pull request" } else { "Issue" },
                16,
                if pr { BLUE } else { MINT },
            )),
        );
        ids.push((i.number, pr));
        if u.request == Some((i.number, pr)) {
            list.select(ids.len() as i32);
        }
    }
    list.set_callback(move |b| {
        if let Some(&id) = ids.get(b.value().wrapping_sub(1) as usize) {
            post(move |u| {
                u.detail = None;
                u.request = Some(id);
                u.poll(true);
                u.redraw = true;
                Ok(())
            });
        }
    });
    let rx = x + width + 26;
    let rw = w - width - 26;
    rect(rx - 14, 165, 1, h - 218, 0, LINE);
    let Some(d) = &u.detail else {
        let text = if u.request.is_some() {
            "Loading conversation..."
        } else if u.items.is_empty() {
            "No open items to show"
        } else {
            "Select an issue or pull request"
        };
        label(rx, 177, rw, 32, text, 15, SUB, FONT);
        return;
    };
    let id = d.number;
    if let Some(item) = u.items.iter().find(|i| i.number == id) {
        let labels = item
            .labels
            .iter()
            .map(|l| l.name.as_str())
            .collect::<Vec<_>>()
            .join("  /  ");
        label(
            rx,
            161,
            rw,
            25,
            &format!("{} comments     {}", item.comments, labels),
            13,
            BLUE,
            FONT,
        );
    }
    let mut buf = u.preview.clone();
    buf.set_text(&d.text.replace('\0', "�"));
    display(rx, 198, rw, h - 310, buf, true);
    button(rx, h - 91, 103, 36, "Comment", TILE, FG, move |u| {
        if let Some(text) = ask(&format!("Add a public repository comment to #{id}"), "") {
            u.job("Posting comment", move |r| {
                github::submit(&r, github::Action::Comment(id, text))
            })?;
        }
        Ok(())
    });
    button(rx + 112, h - 91, 96, 36, "Label", TILE, FG, move |u| {
        if let Some(label) = ask(&format!("Add an existing label to #{id}"), "") {
            u.job("Adding label", move |r| {
                github::submit(&r, github::Action::Label(id, label))
            })?;
        }
        Ok(())
    });
    if let Some(sha) = d.head.clone() {
        button(
            rx + rw - 148,
            h - 91,
            148,
            36,
            "Squash & merge",
            ACCENT,
            ON_ACCENT,
            move |u| {
                let sha = sha.clone();
                if confirm(&format!("Squash and merge PR #{id} on GitHub?"), "Merge") {
                    u.job("Merging pull request", move |r| {
                        github::submit(&r, github::Action::Merge(id, sha))
                    })?;
                }
                Ok(())
            },
        );
    }
}
