use super::*;
use fltk::{browser::HoldBrowser, draw, frame::Frame, text::WrapMode};
const RAIL: i32 = 222;

pub(super) fn paint(u: &mut Ui) {
    u.redraw = false;
    let pos = u
        .editor
        .widget
        .take()
        .map(|w| w.insert_position())
        .unwrap_or_default();
    u.viewer = None;
    u.composer = None;
    u.panels.clear();
    u.win.clear();
    build_panel(u, pos);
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
    let panel = fltk::group::Group::new(0, 0, w, h, None);
    if u.page == Page::Setup {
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
            "Ready"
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
        label(w - 138, h - 31, 134, 30, state, 12, col, FONT);
    }
    panel.end();
    u.panels.push((u.page, panel));
    u.win.end();
    u.win.redraw();
}

fn setup(u: &Ui, w: i32, h: i32) {
    let x = (w - 856) / 2;
    let y = (h - 538) / 2;
    logo(x, y, 44);
    label(x + 55, y, 200, 44, "Zee", 27, FG, BOLD);
    label(x + 2, y + 99, 320, 45, "Open a project.", 32, FG, BOLD);
    label(x + 2, y + 142, 320, 45, "Pick an agent.", 32, PEACH, BOLD);
    label(
        x + 4,
        y + 213,
        331,
        25,
        "Each chat has a private Git worktree.",
        15,
        SUB,
        FONT,
    );
    label(
        x + 4,
        y + 238,
        331,
        25,
        "Switch agents and keep your work.",
        15,
        SUB,
        FONT,
    );
    let mut art = Frame::new(x + 4, y + 316, 292, 164, None);
    art.draw(move |b| {
        let (x, y) = (b.x(), b.y());
        for a in 0..17 {
            for b in 0..10 {
                draw::draw_circle_fill(x + a * 17, y + b * 17, 2, LINE);
            }
        }
        for (i, col) in [PEACH, BLUE, MINT].iter().enumerate() {
            let k = i as i32;
            draw::set_draw_color(*col);
            draw::set_line_style(draw::LineStyle::Solid, 2);
            let v = y + 35 + 34 * k;
            draw::draw_line(x + 17, v, x + 69, v);
            draw::draw_line(x + 69, v, x + 120, v + 51);
            draw::draw_line(x + 120, v + 51, x + 239, v + 51);
            for (dx, dy) in [(18, 0), (238, 51)] {
                draw::draw_circle_fill(x + dx - 5, v + dy - 5, 11, *col);
            }
            draw::set_line_style(draw::LineStyle::Solid, 0);
        }
    });
    let rx = x + 360;
    rect(rx, y, 496, 538, 16, TILE);
    label(rx + 25, y + 20, 360, 28, "01    Repository", 17, FG, BOLD);
    let repo = u
        .repo
        .as_ref()
        .map(|r| r.root.display().to_string())
        .unwrap_or_else(|| "Choose a local Git folder".to_string());
    label(rx + 25, y + 60, 318, 32, &repo, 14, SUB, FONT);
    button(rx + 352, y + 58, 120, 36, "Browse", SOFT, FG, |u| {
        if !u.ready_to_leave()? {
            return Ok(());
        }
        let mut pick = dialog::NativeFileChooser::new(dialog::NativeFileChooserType::BrowseDir);
        pick.set_title("Select a trusted Git repository");
        pick.show();
        let dir = pick.filename();
        if !dir.as_os_str().is_empty() {
            u.open(&dir)?;
        }
        Ok(())
    });
    rect(rx + 25, y + 116, 446, 1, 0, LINE);
    label(rx + 25, y + 134, 268, 32, "02    Accounts", 17, FG, BOLD);
    button(rx + 352, y + 134, 120, 32, "Check again", TILE, SUB, |u| {
        u.probe();
        Ok(())
    });
    label(
        rx + 25,
        y + 166,
        446,
        23,
        "Use any one agent. GitHub is optional.",
        14,
        SUB,
        FONT,
    );
    for (j, i) in [1usize, 2, 3, 0].into_iter().enumerate() {
        let p = if i == 0 { None } else { Some(ALL[i - 1]) };
        let py = y + 203 + j as i32 * 49;
        let state = u.accounts[i];
        let (text, col) = match state {
            Account::Checking | Account::Unchecked => ("Checking", SUB),
            Account::Missing => ("Install", FG),
            Account::Connected => ("Connected", MINT),
            Account::SignIn => ("Connect", PEACH),
        };
        let name = p.map(Provider::name).unwrap_or("GitHub");
        rect(rx + 26, py + 5, 30, 30, 7, SOFT);
        label(
            rx + 34,
            py + 5,
            25,
            30,
            ["GH", "O", "C", "A"][i],
            13,
            [FG, MINT, PEACH, BLUE][i],
            BOLD,
        );
        label(rx + 69, py, 194, 40, name, 15, FG, BOLD);
        label(rx + 232, py, 82, 40, harness::account(p).0, 13, SUB, MONO);
        button(
            rx + 351,
            py + 3,
            120,
            34,
            text,
            if state == Account::Connected {
                TILE
            } else {
                SOFT
            },
            col,
            move |u| {
                match state {
                    Account::Missing => open_url(harness::account(p).3)?,
                    Account::SignIn => {
                        harness::login(p)?;
                        u.notice =
                            "Finish sign-in in your terminal, then click Check again.".into();
                        u.redraw = true;
                    }
                    Account::Connected => {
                        if let Some(p) = p {
                            u.switch(p)?;
                            if u.provider == p {
                                u.notice = format!("{} selected", p.name());
                            }
                        }
                    }
                    _ => {}
                }
                Ok(())
            },
        );
    }
    let note = if u.notice.is_empty() {
        "Sign in through the official CLI. Only open trusted projects."
    } else {
        &u.notice
    };
    label(rx + 25, y + 413, 448, 28, note, 13, SUB, FONT);
    button(
        rx + 25,
        y + 461,
        446,
        49,
        "Open workspace",
        PEACH,
        SIDE,
        Ui::start,
    );
}

fn browser(x: i32, y: i32, w: i32, h: i32, bg: Color) -> HoldBrowser {
    let mut list = HoldBrowser::new(x, y, w, h, None);
    list.set_frame(FrameType::FlatBox);
    list.set_color(bg);
    list.set_selection_color(LINE);
    list.set_text_size(15);
    list.set_has_scrollbar(fltk::browser::BrowserScrollbar::Vertical);
    list.set_format_char('\x1f');
    list
}
fn nav(u: &Ui, w: i32, h: i32) {
    rect(0, 0, RAIL, h, 0, SIDE);
    rect(RAIL, 0, 1, h, 0, LINE);
    logo(16, 17, 32);
    label(58, 16, 130, 34, "Zee", 22, FG, BOLD);
    let repo = u.repo.as_ref().unwrap();
    let name = repo.root.file_name().unwrap_or_default().to_string_lossy();
    label(19, 70, 182, 29, &name, 16, FG, BOLD);
    button(16, 114, 190, 38, "+   New chat", SOFT, FG, Ui::new_chat);
    label(
        20,
        170,
        90,
        25,
        if u.archive { "ARCHIVE" } else { "CHATS" },
        12,
        SUB,
        BOLD,
    );
    button(
        109,
        166,
        97,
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
    let mut list = browser(12, 208, 198, h - 286, SIDE);
    let mut indices = vec![];
    for (i, c) in u
        .chats
        .iter()
        .enumerate()
        .filter(|(_, c)| c.done == u.archive)
    {
        list.add(&format!("  {}", c.title.replace(['\n', '\t'], " ")));
        indices.push(i);
        if u.selected == Some(i) {
            list.select(indices.len() as i32);
        }
    }
    list.set_callback(move |b| {
        if let Some(&i) = indices.get(b.value().wrapping_sub(1) as usize) {
            post(move |u| {
                u.redraw = true;
                if u.selected != Some(i) && u.ready_to_leave()? {
                    u.select(Some(i))?;
                }
                Ok(())
            })
        }
    });
    button(15, h - 58, 191, 36, "Project & accounts", TILE, SUB, |u| {
        u.idle()?;
        u.page = Page::Setup;
        u.redraw = true;
        u.probe();
        Ok(())
    });
    for (index, (name, page)) in [
        ("Chat", Page::Chat),
        ("Code", Page::Code),
        ("Changes", Page::Changes),
        ("GitHub", Page::GitHub),
    ]
    .into_iter()
    .enumerate()
    {
        let selected = page == u.page;
        let x = RAIL + 20 + index as i32 * 94;
        button(
            x,
            14,
            90,
            34,
            name,
            if selected { SOFT } else { BG },
            if selected { FG } else { SUB },
            move |u| {
                if u.busy && u.stop.is_none() {
                    return Ok(());
                }
                if page == Page::Changes {
                    return u.review();
                }
                if page == Page::Code && !u.panels.iter().any(|(p, _)| *p == Page::Code) {
                    u.repo()?.checked(&u.active()?)?;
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
                    u.poll(true);
                }
                Ok(())
            },
        );
    }
    if let Ok(c) = u.chat() {
        let s = if c.done {
            "Archived".into()
        } else {
            format!("{}  /  {}", c.base, &c.id[23..])
        };
        label(w - 235, 13, 200, 35, &s, 13, SUB, MONO);
    }
    rect(RAIL, 62, w - RAIL, 1, 0, LINE);
}

fn chat(u: &mut Ui, x: i32, w: i32, h: i32) {
    let chat = u.chat().ok();
    let done = chat.as_ref().is_some_and(|c| c.done);
    let title = chat
        .as_ref()
        .map(|c| c.title.as_str())
        .unwrap_or("New chat");
    label(x, 83, w - 236, 33, title, 20, FG, BOLD);
    if chat.is_some() && !done {
        button(x + w - 216, 83, 112, 34, "Pin notes", TILE, SUB, |u| {
            u.idle()?;
            let mut c = u.active()?;
            if let Some(notes) =
                dialog::input_default("Always include these instructions with this chat", &c.notes)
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
    let y = h - 205;
    if u.transcript.length() == 0 {
        let center = x + (w - 490) / 2;
        let top = (130 + y - 156) / 2;
        logo(center, top, 46);
        label(
            center,
            top + 59,
            490,
            38,
            "What are we building?",
            27,
            FG,
            BOLD,
        );
        label(
            center,
            top + 104,
            510,
            25,
            "Changes stay in this chat’s Git worktree.",
            15,
            SUB,
            FONT,
        );
        label(
            center,
            top + 130,
            510,
            25,
            "Use Code to edit files and Changes to review the diff.",
            15,
            SUB,
            FONT,
        );
    } else {
        let mut d = display(
            x,
            139,
            w,
            if done { h - 196 } else { y - 159 },
            u.transcript.clone(),
            true,
        );
        d.set_highlight_data(
            u.transcript_style.clone(),
            vec![
                style(FG, FONT, 16),
                style(PEACH, BOLD, 13),
                style(MINT, BOLD, 13),
            ],
        );
        d.set_insert_position(u.transcript.length());
        d.show_insert_position();
        u.viewer = Some(d);
    }
    if done {
        return;
    }
    rect(x, y, w, 155, 13, LINE);
    rect(x + 1, y + 1, w - 2, 153, 12, TILE);
    let hint = if chat.as_ref().is_some_and(|c| !c.notes.is_empty()) {
        "Pinned notes included"
    } else {
        "Message"
    };
    label(x + 17, y + 7, w - 200, 23, hint, 12, SUB, BOLD);
    label(
        x + w - 183,
        y + 7,
        174,
        23,
        if cfg!(target_os = "macos") {
            "Cmd + Enter to send"
        } else {
            "Ctrl + Enter to send"
        },
        12,
        SUB,
        FONT,
    );
    let mut composer = TextEditor::new(x + 15, y + 34, w - 30, 56, None);
    composer.set_frame(FrameType::FlatBox);
    composer.set_color(TILE);
    composer.set_text_color(FG);
    composer.set_cursor_color(PEACH);
    composer.set_text_font(FONT);
    composer.set_text_size(16);
    composer.wrap_mode(WrapMode::AtBounds, 0);
    composer.set_buffer(u.draft.clone());
    composer.set_insert_position(u.draft.length());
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
    rect(x + 14, y + 95, w - 28, 1, 0, LINE);
    for (i, p) in ALL.into_iter().enumerate() {
        let selected = u.provider == p;
        button(
            x + 12 + i as i32 * 133,
            y + 106,
            128,
            36,
            p.name(),
            if selected { SOFT } else { TILE },
            if selected { PEACH } else { SUB },
            move |u| u.switch(p),
        );
    }
    if u.stop.is_some() {
        button(x + w - 115, y + 106, 102, 36, "Stop", ROSE, SIDE, |u| {
            if let Some(stop) = &u.stop {
                stop.store(true, Ordering::Release)
            }
            Ok(())
        });
    } else {
        button(x + w - 115, y + 106, 102, 36, "Send", PEACH, SIDE, Ui::send);
    }
}

fn code(u: &mut Ui, x: i32, w: i32, h: i32, pos: i32) {
    let Ok(c) = u.active() else { return };
    let root = u.repo.as_ref().unwrap().tree(&c);
    let dir = root.join(&u.editor.dir);
    let left = 216;
    let right = x + left + 20;
    let ew = w - left - 20;
    label(x, 80, 126, 34, "Explorer", 17, FG, BOLD);
    button(x + 126, 80, 80, 34, "+ File", TILE, FG, |u| {
        u.idle()?;
        u.saved()?;
        if let Some(path) = ask("New file path, relative to this folder", "") {
            let root = u.repo()?.checked(&u.active()?)?;
            let rel = u.editor.dir.join(path);
            ensure!(
                !workspace::safe_path(&root, &rel)?.try_exists()?,
                "File already exists"
            );
            load(u, rel, None);
        }
        Ok(())
    });
    let mut files = browser(x, 128, left - 8, h - 185, BG);
    let mut entries = vec![];
    if !u.editor.dir.as_os_str().is_empty() {
        files.add("  ../");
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
            let rel = u.editor.dir.join(n);
            entries.push((!file, rel.clone()));
            if u.editor.rel == rel {
                files.select(files.size());
            }
        }
    }
    files.set_callback(move |b| {
        if let Some((folder, rel)) = entries.get(b.value().wrapping_sub(1) as usize).cloned() {
            post(move |u| {
                let root = u.repo()?.checked(&u.active()?)?;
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
        label(
            right + 14,
            84,
            ew - 40,
            32,
            "Select a file to edit",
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
            let root = u.repo()?.checked(&u.active()?)?;
            let text = workspace::read_file(&root, &rel)?;
            load(u, rel, Some(text));
        }
        Ok(())
    });
    button(x + w - 156, 80, 69, 34, "Find", TILE, FG, Ui::find);
    button(x + w - 78, 80, 78, 34, "Save", PEACH, SIDE, Ui::save_editor);
    let mut ed = TextEditor::new(right, 130, ew, h - 183, None);
    ed.set_frame(FrameType::FlatBox);
    ed.set_color(BG);
    ed.set_text_color(FG);
    ed.set_cursor_color(PEACH);
    ed.set_text_font(MONO);
    ed.set_text_size(15);
    ed.set_buffer(u.editor.buf.clone());
    ed.set_linenumber_width(48);
    ed.set_linenumber_bgcolor(BG);
    ed.set_linenumber_fgcolor(SUB);
    ed.set_linenumber_font(MONO);
    ed.set_linenumber_size(13);
    if u.editor.buf.length() <= 128 * 1024 {
        ed.set_highlight_data(
            u.editor.style.clone(),
            [FG, PEACH, MINT, SUB, BLUE]
                .map(|c| style(c, MONO, 15))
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

fn load(u: &mut Ui, rel: PathBuf, text: Option<String>) {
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
    button(x, y, 130, 38, "Commit all", PEACH, SIDE, |u| {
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
        ) && let Some(body) = dialog::input_default("Pull request description", "")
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
            "Connect GitHub under Project & accounts to sync issues and pull requests."
        };
        label(x, 155, w, 35, help, 15, SUB, FONT);
        return;
    }
    button(x + w - 238, 80, 100, 35, "Refresh", TILE, FG, |u| {
        u.poll(true);
        Ok(())
    });
    button(x + w - 128, 80, 128, 35, "+  Issue", PEACH, SIDE, |u| {
        if let Some(title) = ask("Issue title", "")
            && let Some(body) = dialog::input_default("Issue description", "")
        {
            u.job("Creating issue", move |r| {
                github::submit(&r, github::Action::Issue(title, body))
            })?;
        }
        Ok(())
    });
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
    button(rx + 112, h - 91, 96, 36, "+ Label", TILE, FG, move |u| {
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
            PEACH,
            SIDE,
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
