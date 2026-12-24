//! Keyboard-first switching. File discovery runs only when requested, and
//! the list is dropped with the dialog. Nothing continuously indexes a repo.
use super::*;
use fltk::browser::HoldBrowser;
use std::cell::RefCell;
use std::rc::Rc;

const ACTIONS: &[&str] = &[
    "New chat",
    "Find chat…",
    "Open file…",
    "Go to chat",
    "Choose model",
    "Go to code",
    "Review changes",
    "Open GitHub",
    "Switch to OpenAI Codex",
    "Switch to Claude Code",
    "Switch to Antigravity",
    "Switch to OpenCode",
    "Settings",
    "New project…",
    "Clone GitHub repository…",
    "Open another project…",
];

fn matches(rows: &[String], query: &str) -> Vec<usize> {
    let q = query.to_lowercase();
    let parts: Vec<_> = q.split_whitespace().collect();
    let mut results = Vec::new();
    for (idx, row) in rows.iter().enumerate() {
        if parts.iter().all(|part| row.contains(part)) {
            results.push(idx);
        }
        if results.len() == 80 {
            break;
        }
    }
    results
}

pub(super) fn select(title: &'static str, rows: Vec<String>) -> Option<String> {
    let rows = Rc::new(rows);
    let index = select_index(title, rows.clone(), title, 0)?;
    Some(rows[index].clone())
}

pub(super) fn select_index(
    title: &'static str,
    rows: Rc<Vec<String>>,
    heading: &str,
    initial: usize,
) -> Option<usize> {
    let mark = lifetime::mark();
    let height = 162 + rows.len().clamp(2, 12) as i32 * 24;
    let mut dialog = lifetime::modal(0, 0, 610, height)
        .with_label(title)
        .center_screen();
    dialog.make_modal(true);
    dialog.set_color(BG);
    label(22, 10, 566, 28, heading, 14, FG, BOLD);
    rect(18, 46, 574, 40, 8, TILE);
    icons::icon("Find", 29, 56, 20, ACCENT);
    let mut input = lifetime::input(58, 49, 525, 34);
    input.set_frame(FrameType::FlatBox);
    input.set_color(TILE);
    input.set_text_color(FG);
    input.set_text_size(17);
    input.set_cursor_color(ACCENT);
    let mut list = lifetime::browser(18, 98, 574, height - 158);
    list.set_frame(FrameType::FlatBox);
    list.set_color(BG);
    list.set_selection_color(HIGHLIGHT);
    list.set_text_size(16);
    list.set_format_char('\x1f');
    rect(16, height - 50, 578, 1, 0, LINE);
    label(
        22,
        height - 42,
        557,
        32,
        "Type to filter       ↑ ↓  Move       Enter  Open       Esc  Cancel",
        13,
        SUB,
        FONT,
    );
    dialog.end();
    let lower: Vec<_> = rows.iter().map(|s| s.to_lowercase()).collect();
    let shown = Rc::new(RefCell::new(Vec::new()));
    let chosen = Rc::new(RefCell::new(None));
    let update = {
        let rows = rows.clone();
        let shown = shown.clone();
        move |l: &mut HoldBrowser, q: &str| {
            let ids = matches(&lower, q);
            l.clear();
            for idx in &ids {
                l.add(&format!(
                    "  {}",
                    rows[*idx].replace(['\n', '\r', '\t'], " ")
                ));
            }
            if ids.is_empty() {
                l.add("  No matches");
            } else {
                let selected = if q.is_empty() {
                    ids.iter().position(|&i| i == initial).unwrap_or(0)
                } else {
                    0
                };
                l.select(selected as i32 + 1);
            }
            *shown.borrow_mut() = ids;
        }
    };
    update(&mut list, "");
    input.set_trigger(CallbackTrigger::Changed);
    let mut results = list.clone();
    input.set_callback(move |i| update(&mut results, &i.value()));
    let accept = {
        let chosen = chosen.clone();
        let mut win = dialog.clone();
        move |line: i32| {
            if let Some(index) = shown.borrow().get(line.wrapping_sub(1) as usize) {
                *chosen.borrow_mut() = Some(*index);
                win.hide();
            }
        }
    };
    let mut click = accept.clone();
    list.set_callback(move |l| click(l.value()));
    let mut enter = accept;
    let mut win = dialog.clone();
    input.handle(move |_, ev| {
        if ev != Event::KeyDown {
            return false;
        }
        match app::event_key() {
            Key::Enter | Key::KPEnter => enter(list.value()),
            Key::Escape => win.hide(),
            k @ (Key::Down | Key::Up) => {
                let to =
                    (list.value() + if k == Key::Up { -1 } else { 1 }).clamp(1, list.size().max(1));
                list.select(to);
                if !list.displayed(to) {
                    list.middle_line(to);
                }
            }
            _ => return false,
        }
        true
    });
    dialog.show();
    let _ = input.take_focus();
    while dialog.shown() && app::wait() {}
    lifetime::retire(mark);
    app::delete_widget(dialog);
    chosen.take()
}

pub(super) fn chats(u: &mut Ui) -> Result<()> {
    if u.page == Page::Setup || u.preferences || u.busy {
        return Ok(());
    }
    if u.chats.is_empty() {
        return views::navigate(u, Page::Chat);
    }
    let rows = u
        .chats
        .iter()
        .map(|c| {
            let state = if c.done { "Archived" } else { "Active" };
            format!(
                "{}  ·  {state}  ·  {}  ·  {}",
                c.title,
                c.provider.name(),
                &c.id[24..]
            )
        })
        .collect();
    if let Some(i) = select_index(
        "Find chat",
        Rc::new(rows),
        "Find chat   /   Active and archived",
        0,
    ) {
        if u.selected == Some(i) {
            views::navigate(u, Page::Chat)?;
        } else if u.ready_to_leave()? {
            u.select(Some(i))?;
        } else {
            return Ok(());
        }
        u.archive = u.chats[i].done;
        u.redraw = true;
    }
    Ok(())
}

pub(super) fn commands(u: &mut Ui) -> Result<()> {
    if u.page == Page::Setup || u.preferences {
        return Ok(());
    }
    u.idle()?;
    let Some(choice) = select(
        "Zee commands",
        ACTIONS.iter().map(|s| s.to_string()).collect(),
    ) else {
        return Ok(());
    };
    match choice.as_str() {
        "New chat" => u.new_chat(),
        "Find chat…" => chats(u),
        "Open file…" => files(u),
        "Go to chat" => views::navigate(u, Page::Chat),
        "Choose model" => u.choose_model(u.provider),
        "Go to code" => views::navigate(u, Page::Code),
        "Review changes" => views::navigate(u, Page::Changes),
        "Open GitHub" => views::navigate(u, Page::GitHub),
        "Settings" => u.toggle_settings(),
        "New project…" => projects::create(u),
        "Clone GitHub repository…" => projects::clone(u),
        "Open another project…" => {
            u.page = Page::Setup;
            u.redraw = true;
            Ok(())
        }
        _ => u.switch(
            ALL.into_iter()
                .find(|p| choice.ends_with(p.name()))
                .context("Unknown agent")?,
        ),
    }
}

pub(super) fn files(u: &mut Ui) -> Result<()> {
    if u.page == Page::Setup || u.preferences {
        return Ok(());
    }
    u.idle()?;
    u.saved()?;
    if !u.is_local() && u.active().is_err() {
        if u.selected.is_none() || u.ready_to_leave()? {
            u.prepare_chat(None, Page::Code, true)?;
        }
        return Ok(());
    }
    let repo = u.repo()?;
    let c = u.active().ok();
    u.busy = true;
    u.notice = "Finding files…".into();
    u.redraw = true;
    thread::spawn(move || {
        let result = (|| -> Result<Vec<String>> {
            if repo.local {
                return workspace::local_files(&repo.root);
            }
            let root = repo.checked(c.as_ref().context("No current chat")?)?;
            let names = crate::process::call(
                &root,
                "git",
                &[
                    "ls-files",
                    "-z",
                    "--cached",
                    "--others",
                    "--exclude-standard",
                    "--deduplicate",
                ],
            )?;
            let mut rows = Vec::new();
            for name in names.split_terminator('\0') {
                ensure!(
                    rows.len() < 50_000,
                    "More than 50,000 files. Browse the Explorer instead."
                );
                rows.push(name.to_owned());
            }
            Ok(rows)
        })();
        post(move |u| {
            u.busy = false;
            u.notice.clear();
            u.redraw = true;
            let rows = result?;
            if rows.is_empty() {
                u.notice = "No project files yet".into();
                return Ok(());
            }
            if let Some(name) = select("Open file", rows) {
                let root = u.editor_root()?;
                let rel = PathBuf::from(name);
                let text = workspace::read_file(&root, &rel)?;
                u.editor.dir = rel.parent().unwrap_or(Path::new("")).to_owned();
                views::load(u, rel, Some(text));
                u.page = Page::Code;
            }
            Ok(())
        });
    });
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn folders_and_words_in_either_order() {
        let files = vec!["src/界面/theme.rs".into(), "test.rs".into()];
        assert_eq!(matches(&files, "THEME 界面"), vec![0]);
        assert!(matches(&files, "README").is_empty());
        assert_eq!(matches(&vec![String::new(); 5000], "").len(), 80);
    }
}
