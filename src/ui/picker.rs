//! Keyboard-first switching. File discovery runs only when requested, and
//! the list is dropped with the dialog. Nothing continuously indexes a repo.
use super::*;
use fltk::draw;
use std::cell::{Cell, RefCell};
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

#[derive(Clone, Copy)]
pub(super) struct Anchor {
    x: i32,
    top: i32,
    bottom: i32,
}

impl Anchor {
    pub fn composer(u: &Ui, offset: i32) -> Option<Self> {
        let c = u.composer.as_ref()?;
        let top = u.win.y_root() + c.y() + 52;
        Some(Self {
            x: u.win.x_root() + c.x() - 5 + offset,
            top,
            bottom: top + 28,
        })
    }
    pub fn focused() -> Option<Self> {
        let win = app::first_window()?;
        let button = app::focus()?;
        let top = win.y_root() + button.y();
        Some(Self {
            x: win.x_root() + button.x(),
            top,
            bottom: top + button.h(),
        })
    }
}

struct Results {
    ids: Vec<usize>,
    cursor: usize,
    first: usize,
    page: usize,
}
impl Results {
    fn filter(&mut self, lower: &[String], query: &str, initial: usize) {
        self.ids = matches(lower, query);
        self.cursor = if query.is_empty() {
            self.ids.iter().position(|id| *id == initial).unwrap_or(0)
        } else {
            0
        };
        self.first = (self.cursor + 1).saturating_sub(self.page);
    }

    fn step(&mut self, delta: i32) {
        self.cursor = self
            .cursor
            .saturating_add_signed(delta as isize)
            .min(self.ids.len().saturating_sub(1));
        self.first = self
            .first
            .min(self.cursor)
            .max((self.cursor + 1).saturating_sub(self.page));
    }

    fn height(&self, row: i32) -> i32 {
        60 + self.ids.len().clamp(1, self.page) as i32 * row
    }
}

#[derive(Clone, Copy)]
struct Panel {
    width: i32,
    x: i32,
    edge: i32,
    up: bool,
}

impl Panel {
    fn new(anchor: Option<Anchor>, height: i32) -> Self {
        let parent = app::first_window().unwrap();
        let width = if anchor.is_some() { 400 } else { 560 };
        let (x, y, w, h) = app::screen_work_area(parent.screen_num());
        let (left, edge, up) = if let Some(a) = anchor {
            let up = a.top - 6 - height >= y || a.bottom + 6 + height > y + h;
            (a.x, if up { a.top - 6 } else { a.bottom + 6 }, up)
        } else {
            (
                parent.x_root() + (parent.w() - width) / 2,
                parent.y_root() + (parent.h() - height) / 2,
                false,
            )
        };
        Self {
            width,
            x: left.clamp(x, x + (w - width).max(0)),
            edge: if up {
                edge.max(y + height)
            } else {
                edge.clamp(y, y + (h - height).max(0))
            },
            up,
        }
    }

    fn layout(
        &self,
        win: &mut Window,
        frame: &mut fltk::frame::Frame,
        input: &mut fltk::input::Input,
        height: i32,
    ) {
        win.resize(
            self.x,
            self.edge - if self.up { height } else { 0 },
            self.width,
            height,
        );
        frame.resize(0, 0, self.width, height);
        input.resize(42, self.search_y(height) + 4, self.width - 64, 28);
        win.redraw();
    }

    fn search_y(&self, h: i32) -> i32 {
        if self.up { h - 44 } else { 8 }
    }
    fn list_y(&self) -> i32 {
        if self.up { 8 } else { 52 }
    }
}

struct Row<'a> {
    icon: &'static str,
    name: &'a str,
    detail: &'a str,
    status: &'a str,
}
impl Row<'_> {
    fn draw(&self, x: i32, mid: i32, right: i32, highlighted: bool) {
        icons::draw(
            self.icon,
            x,
            mid - 10,
            20,
            if highlighted { FG } else { SUB },
        );
        draw::set_font(FONT, 13);
        let status_w = draw::width(self.status).ceil() as i32;
        draw::set_draw_color(if self.status == "Connected" {
            MINT
        } else {
            SUB
        });
        draw::draw_text(self.status, right - status_w, mid + 5);
        let width = right - status_w - x - 40;
        if !self.detail.is_empty() {
            draw::set_draw_color(SUB);
            fitted(self.detail, x + 32, mid + 16, width);
        }
        draw::set_draw_color(FG);
        draw::set_font(BOLD, 13);
        fitted(
            self.name,
            x + 32,
            mid + if self.detail.is_empty() { 5 } else { -4 },
            width,
        );
    }
}

pub(super) fn suggestion(
    item: &mut fltk::button::Button,
    icon: &'static str,
    name: String,
    detail: String,
    bg: Color,
) {
    item.draw(move |b| {
        let highlighted = b.has_focus()
            || b.value()
            || app::belowmouse::<fltk::widget::Widget>()
                .is_some_and(|v| v.as_widget_ptr() == b.as_widget_ptr());
        draw::draw_rbox(
            b.x(),
            b.y(),
            b.w(),
            b.h(),
            6,
            true,
            if highlighted { SOFT } else { bg },
        );
        if b.has_focus() {
            draw::draw_rbox(b.x(), b.y(), b.w(), b.h(), 6, false, BLUE);
            draw::draw_rbox(b.x() + 1, b.y() + 1, b.w() - 2, b.h() - 2, 5, false, BLUE);
        }
        Row {
            icon,
            name: &name,
            detail: &detail,
            status: "",
        }
        .draw(
            b.x() + 12,
            b.y() + b.h() / 2,
            b.x() + b.w() - 8,
            highlighted,
        );
    });
}

pub(super) fn select(title: &'static str, rows: Vec<String>) -> Option<String> {
    let rows = Rc::new(rows);
    let index = select_index(title, rows.clone(), None, 0)?;
    Some(rows[index].clone())
}

pub(super) fn preference(title: &'static str, rows: Vec<String>, initial: usize) -> Option<String> {
    let rows = Rc::new(rows);
    let index = select_index(title, rows.clone(), Anchor::focused(), initial)?;
    Some(rows[index].clone())
}

pub(super) fn select_index(
    title: &'static str,
    rows: Rc<Vec<String>>,
    anchor: Option<Anchor>,
    initial: usize,
) -> Option<usize> {
    let mark = lifetime::mark();
    let focus = app::focus();
    let (kind, icon) = match title {
        "Choose agent" => ("agents", "Switch"),
        "Choose model" => ("models", "Code"),
        "Agent access" => ("access modes", "Shield"),
        "Open file" => ("files", "File"),
        "Find chat" => ("chats", "Chat"),
        "Zee commands" => ("commands", "Running"),
        "Reasoning effort" => ("effort levels", "Thinking"),
        "OpenCode power" => ("power modes", "System"),
        _ => ("options", "Find"),
    };
    let has_current = matches!(
        title,
        "Choose agent" | "Choose model" | "OpenCode power" | "Reasoning effort" | "Agent access"
    );
    let lower: Vec<_> = rows.iter().map(|s| s.to_lowercase()).collect();
    draw::set_font(BOLD, 13);
    let row = if has_current || matches!(title, "Find chat" | "Open file") {
        (2 * draw::height() + 16).max(52)
    } else {
        (draw::height() + 16).max(38)
    };
    let page =
        app::first_window().map_or(8, |p| ((p.h() * 3 / 4 - 60) / row).clamp(2, 10) as usize);
    let mut results = Results {
        ids: Vec::new(),
        cursor: 0,
        first: 0,
        page,
    };
    results.filter(&lower, "", initial);
    let h = results.height(row);
    let panel = Panel::new(anchor, h);
    let results = Rc::new(RefCell::new(results));
    let chosen = Rc::new(Cell::new(None));
    let mut win = lifetime::modal(0, 0, panel.width, h).with_label(title);
    win.set_color(BG);
    win.set_border(false);
    win.make_modal(true);
    let mut frame = lifetime::frame(0, 0, panel.width, h);
    let mut input = lifetime::input(42, 0, panel.width - 64, 28);
    input.set_selection_color(HIGHLIGHT);
    input.set_frame(FrameType::FlatBox);
    input.set_color(TILE);
    input.set_text_color(FG);
    input.set_text_size(13);
    input.set_cursor_color(BLUE);
    let hint = match title {
        "Open file" => "Find a file by name or path".to_owned(),
        "Zee commands" => "Search commands".to_owned(),
        _ => format!("Filter {kind}"),
    };
    input.super_draw_first(true);
    input.draw(move |i| {
        if i.value().is_empty() {
            draw::set_font(FONT, 13);
            draw::set_draw_color(SUB);
            draw::draw_text(&hint, i.x() + 5, i.y() + 19);
        }
    });
    let data = results.clone();
    let query = input.clone();
    frame.draw(move |f| {
        let w = panel.width;
        let y = panel.search_y(f.h());
        sheet::popover(0, 0, w, f.h());
        draw::draw_rbox(8, y, w - 16, 36, 6, true, BLUE);
        draw::draw_rbox(10, y + 2, w - 20, 32, 4, true, TILE);
        icons::draw("Find", 19, y + 9, 18, SUB);
        let data = data.borrow();
        let top = panel.list_y();
        if data.ids.is_empty() {
            draw::set_font(FONT, 13);
            draw::set_draw_color(SUB);
            fitted(
                &format!("No {kind} match ‘{}’", query.value()),
                20,
                top + row / 2 + 5,
                w - 158,
            );
            draw::draw_rbox(w - 128, top + row / 2 - 16, 112, 32, 6, true, SOFT);
            draw::set_font(BOLD, 13);
            draw::set_draw_color(FG);
            draw::draw_text("Clear filter", w - 113, top + row / 2 + 5);
        }
        for (n, &id) in data.ids.iter().skip(data.first).take(data.page).enumerate() {
            let glyph = if title == "Choose agent" {
                ALL[id].name()
            } else {
                icon
            };
            let clean;
            let text = if rows[id].contains(['\n', '\r', '\t']) {
                clean = rows[id].replace(['\n', '\r', '\t'], " ");
                clean.as_str()
            } else {
                rows[id].as_str()
            };
            let y = top + n as i32 * row;
            let highlighted = data.first + n == data.cursor;
            if highlighted {
                draw::draw_rbox(8, y, w - 16, row, 6, true, SOFT);
            }
            if has_current && id == initial {
                icons::draw("Finish", w - 38, y + row / 2 - 9, 18, ACCENT);
            }
            let (name, detail) = match title {
                "Choose agent" | "Find chat" | "Choose model" | "Agent access" => {
                    text.split_once("   ·   ").unwrap_or((text, ""))
                }
                "Open file" => text
                    .rsplit_once(std::path::is_separator)
                    .map_or((text, ""), |(dir, file)| (file, dir)),
                _ => (text, ""),
            };
            let (status, detail) = if matches!(title, "Choose agent" | "Find chat") {
                detail.split_once("   ·   ").unwrap_or(("", detail))
            } else {
                ("", detail)
            };
            Row {
                icon: glyph,
                name,
                detail,
                status,
            }
            .draw(
                20,
                y + row / 2,
                w - if has_current { 46 } else { 22 },
                highlighted,
            );
        }
        if data.ids.len() > data.page {
            let length = row * data.page as i32;
            let thumb = (length * data.page as i32 / data.ids.len() as i32).max(12);
            let pos = (length - thumb) * data.first as i32 / (data.ids.len() - data.page) as i32;
            draw::draw_rbox(w - 6, top + pos, 3, thumb, 1, true, SUB);
        }
    });
    win.end();
    panel.layout(&mut win, &mut frame, &mut input, h);
    let data = results.clone();
    let mut target = win.clone();
    let mut background = frame.clone();
    input.set_trigger(CallbackTrigger::Changed);
    input.set_callback(move |input| {
        let mut data = data.borrow_mut();
        data.filter(&lower, &input.value(), initial);
        let height = data.height(row);
        drop(data);
        panel.layout(&mut target, &mut background, input, height);
    });
    let answer = chosen.clone();
    let mut search = input.clone();
    let mut pressed = None;
    let mut alt_pressed = false;
    let mut held = app::event_key_down(Key::Enter) || app::event_key_down(Key::KPEnter);
    win.handle(move |win, ev| {
        let key = app::event_key();
        if ev == Event::KeyDown {
            alt_pressed = matches!(key, Key::AltL | Key::AltR) || app::is_event_alt();
        }

        let point = || {
            let (x, y) = app::event_coords();
            (x >= 8
                && x < panel.width - 8
                && y >= panel.list_y()
                && y < win.h() - if panel.up { 52 } else { 8 })
            .then(|| ((y - panel.list_y()) / row) as usize)
        };
        let selection = match ev {
            Event::KeyUp if matches!(key, Key::Enter | Key::KPEnter) => {
                held = false;
                return true;
            }
            // KWin may consume F4 down and FLTK ignores WM_CLOSE during a grab.
            // Alt can be released before the remaining F4 up arrives.
            Event::KeyUp if key == Key::F4 && alt_pressed => {
                win.hide();
                return true;
            }
            Event::KeyDown if key == Key::Escape || (key == Key::F4 && app::is_event_alt()) => {
                win.hide();
                return true;
            }
            Event::KeyDown if matches!(key, Key::Up | Key::Down | Key::PageUp | Key::PageDown) => {
                let n = if matches!(key, Key::PageUp | Key::PageDown) {
                    results.borrow().page as i32
                } else {
                    1
                };
                results
                    .borrow_mut()
                    .step(if matches!(key, Key::Up | Key::PageUp) {
                        -n
                    } else {
                        n
                    });
                win.redraw();
                return true;
            }
            Event::MouseWheel => {
                results.borrow_mut().step(app::event_dy_value());
                win.redraw();
                return true;
            }
            Event::KeyDown
                if matches!(key, Key::Enter | Key::KPEnter)
                    && !held
                    && !app::is_event_command() =>
            {
                results.borrow().cursor
            }
            Event::Push if !app::event_inside(0, 0, win.w(), win.h()) => {
                win.hide();
                return true;
            }
            Event::Push if point().is_some() => {
                pressed = point();
                if results.borrow().ids.is_empty()
                    && app::event_inside(panel.width - 128, panel.list_y() + row / 2 - 16, 112, 32)
                {
                    search.set_value("");
                    search.do_callback();
                    let _ = search.take_focus();
                    pressed = None;
                }
                return true;
            }
            Event::Released if pressed.is_some() => {
                let Some(n) = pressed.take().filter(|&n| Some(n) == point()) else {
                    return true;
                };
                results.borrow().first + n
            }
            Event::KeyDown => {
                search.handle_event(ev);
                return true;
            }
            _ => return false,
        };
        if let Some(&id) = results.borrow().ids.get(selection) {
            answer.set(Some(id));
            win.hide();
        }
        true
    });
    win.show();
    let _ = input.take_focus();
    app::set_grab(Some(win.clone()));
    while win.shown() && app::wait() {}
    app::set_grab::<Window>(None);
    lifetime::retire(mark);
    app::delete_widget(win);
    if let Some(mut widget) = focus {
        let _ = widget.take_focus();
    }
    chosen.get()
}

pub(super) fn agents(u: &mut Ui) -> Result<()> {
    if u.preferences
        || u.page != Page::Chat
        || (u.busy && u.stop.is_none())
        || u.selected.is_some_and(|i| u.chats[i].done())
    {
        return Ok(());
    }
    let rows = ALL.map(|p| {
        let state = match u.accounts[p as usize + 1] {
            Account::Unchecked => "Not checked",
            Account::Failed => "Check failed",
            Account::Unverified => "Login unverified",
            Account::Checking => "Checking…",
            Account::Connected => "Connected",
            Account::Configured => "Using config",
            Account::Legacy => "Upgrade required",
            Account::Missing => "Not installed",
            Account::SignIn => "Sign in",
        };
        let model = &u.settings.agents[p as usize].model;
        let model = if model.is_empty() { "Default" } else { model };
        format!("{}   ·   {state}   ·   {model}", p.name())
    });
    let selection = select_index(
        "Choose agent",
        Rc::new(rows.to_vec()),
        Anchor::composer(u, 0),
        u.provider as usize,
    );
    if let Some(c) = &mut u.composer {
        let _ = c.take_focus();
    }
    if let Some(index) = selection
        && ALL[index] != u.provider
    {
        u.provider = ALL[index];
        u.notice.clear();
        u.redraw = true;
    }
    Ok(())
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
            let state = if c.done() { "Archived" } else { "Active" };
            format!(
                "{}   ·   {state}   ·   {}  ·  {}",
                c.title(),
                c.provider().name(),
                &c.id()[24..]
            )
        })
        .collect();
    if let Some(i) = select_index("Find chat", Rc::new(rows), None, 0) {
        if u.selected == Some(i) {
            views::navigate(u, Page::Chat)?;
        } else if u.ready_to_leave()? {
            u.select(Some(i))?;
        } else {
            return Ok(());
        }
        u.archive = u.chats[i].done();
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
                u.page = Page::Code;
                let Some(text) = views::read_editor_file(u, &root, &rel) else {
                    return Ok(());
                };
                u.editor
                    .change_dir(rel.parent().unwrap_or(Path::new("")).to_owned());
                views::load(u, rel, Some(text));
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
    fn compact_results_follow_keyboard_selection() {
        let mut list = Results {
            ids: vec![],
            cursor: 0,
            first: 0,
            page: 4,
        };
        let names = ALL.map(|p| p.name().to_lowercase());
        list.filter(&names, "", 1);
        assert_eq!(list.height(52), 268);
        list.step(4);
        assert_eq!(list.cursor, 3);
        list.filter(&names, "openco", 1);
        assert_eq!(list.ids, [3]);
        assert_eq!(list.height(52), 112);
        list.filter(&names, "opencoz", 1);
        list.step(-1);
        assert!(list.ids.get(list.cursor).is_none());
        assert_eq!(list.height(52), 112);
        list.filter(&names, "", 1);
        assert_eq!(list.cursor, 1);
    }

    #[test]
    fn folders_and_words_in_either_order() {
        let files = vec!["src/界面/theme.rs".into(), "test.rs".into()];
        assert_eq!(matches(&files, "THEME 界面"), vec![0]);
        assert!(matches(&files, "README").is_empty());
        assert_eq!(matches(&vec![String::new(); 5000], "").len(), 80);
    }
}
