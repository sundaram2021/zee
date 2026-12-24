//! One virtual transcript, including the activity of each assistant turn.
//! Reflow the unfinished line as text arrives. Paint visible rows only.
use super::*;
use crate::harness::activity::{Activity, Step, Trail};
use fltk::{draw, frame::Frame};
use std::{cell::RefCell, collections::VecDeque, rc::Rc};
const LINE_H: i32 = 24;
const STEP_H: i32 = 22;
const MAX_BYTES: usize = 768 * 1024;
const MAX_MESSAGES: usize = 512;
#[derive(Default)]
pub(super) struct View {
    feed: Rc<RefCell<Feed>>,
    pub widget: Option<Frame>,
    last: Option<(Step, u32, u64, harness::usage::Usage)>,
}
#[derive(Default)]
struct Feed {
    items: VecDeque<Message>,
    bytes: usize,
    offset: i32,
    bottom: i32,
    follow: bool,
    drag: Option<i32>,
    copied: Option<usize>,
    focus: Option<usize>,
    selecting: Option<usize>,
}
#[derive(Default)]
struct Message {
    role: String,
    body: String,
    trail: Option<Activity>,
    saved: Option<Box<harness::usage::Counts>>,
    expanded: bool,
    lines: Vec<Line>,
    width: i32,
    measured: usize,
    top: i32,
    height: i32,
    bubble: i32,
    selection: Option<(usize, usize)>,
}
#[derive(Clone, Copy)]
struct Line {
    // MAX_BYTES bounds offsets; split measures at most 1024 bytes.
    start: u32,
    len: u16,
    code: bool,
    heading: bool,
}
impl Line {
    fn range(&self) -> std::ops::Range<usize> {
        let start = self.start as usize;
        start..start + self.len as usize
    }
}
fn label_for(step: Step) -> (&'static str, &'static str) {
    use Step::*;
    match step {
        Preparing => ("Project", "Preparing worktree"),
        Connecting => ("Link", "Connecting to agent"),
        Waiting => ("Chat", "Waiting for model"),
        Thinking => ("Thinking", "Thinking"),
        Searching => ("Find", "Searching project"),
        Reading => ("File", "Reading files"),
        Editing => ("Edit", "Editing files"),
        Browsing => ("Globe", "Checking the web"),
        Command => ("OpenAI Codex", "Running a command"),
        Testing => ("Test", "Running tests"),
        Tool => ("Settings", "Using a tool"),
        ToolFailed => ("Issue", "Tool reported an error"),
        Planning => ("Map", "Planning"),
        Delegating => ("Changes", "Working with a subagent"),
        Permission => ("Shield", "Waiting for permission"),
        Compacting => ("Archive", "Summarizing context"),
        Retrying => ("Refresh", "Retrying"),
        Writing => ("Chat", "Writing reply"),
        Stopping => ("Stop", "Stopping"),
        Stopped => ("Stop", "Stopped"),
        Failed => ("Issue", "Turn failed"),
        Complete => ("Finish", "Reply complete"),
    }
}
fn clock(d: Duration) -> String {
    let s = d.as_secs();
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}
fn text(s: &str, x: i32, y: i32, size: i32, font: Font, col: Color) {
    draw::set_font(font, size);
    draw::set_draw_color(col);
    draw::draw_text(s, x, y + draw::height() / 2 - draw::descent());
}
fn split(s: &str, width: i32, measure: impl Fn(&str) -> i32) -> usize {
    // Bound work even for a minified file, a long URL or a CJK paragraph.
    let end = s.floor_char_boundary(s.len().min(1024));
    let mut lo = 0;
    // Most rows fit well under 128 bytes. Avoid shaping a whole KiB for each one.
    let mut hi = s.floor_char_boundary(end.min(128));
    while measure(&s[..hi]) <= width {
        if hi == end {
            return end;
        }
        lo = hi;
        hi = s.floor_char_boundary(end.min(hi * 2));
    }
    while hi > lo + 1 {
        let mid = s.floor_char_boundary((lo + hi) / 2);
        if mid <= lo {
            break;
        }
        if measure(&s[..mid]) <= width {
            lo = mid
        } else {
            hi = mid
        }
    }
    let at = s[..lo]
        .rfind(char::is_whitespace)
        .filter(|&i| i > lo / 3)
        .unwrap_or(lo);
    at.max(s.chars().next().map_or(0, char::len_utf8))
}
impl Message {
    fn user(&self) -> bool {
        self.role == "You"
    }
    fn reflow(&mut self, w: i32) {
        if self.width == w && self.measured == self.body.len() {
            return;
        }
        let user = self.user();
        // Only assistant messages stream. Measure user bubble width in one pass.
        if self.width != w || user {
            self.lines.clear();
            self.width = w;
            self.bubble = if user { 34 } else { 0 };
        }
        let mut start = 0;
        let mut code = false;
        let mut heading = false;
        if let Some(last) = self.lines.pop() {
            start = last.start as usize;
            code = last.code;
            heading = last.heading;
        }
        let body = self.body.trim_end_matches(['\r', '\n']);
        let limit = if user { w * 4 / 5 - 36 } else { w - 48 };
        for part in body[start..].split_inclusive('\n') {
            let end = start + part.len();
            let raw = part.trim_end_matches(['\r', '\n']);
            if !user && raw.trim_start().starts_with("```") {
                code = !code;
                start = end;
                continue;
            }
            let at_start = start == 0 || body.as_bytes()[start - 1] == b'\n';
            if at_start {
                heading = !code
                    && !user
                    && ["# ", "## ", "### ", "#### "]
                        .iter()
                        .any(|p| raw.starts_with(p));
            }
            let mut t = raw;
            draw::set_font(
                if code {
                    MONO
                } else if heading {
                    BOLD
                } else {
                    FONT
                },
                if code { 14 } else { 15 },
            );
            loop {
                let n = split(t, limit, |s| draw::width(s).ceil() as i32);
                if user {
                    self.bubble = self.bubble.max(draw::width(&t[..n]).ceil() as i32 + 34);
                }
                self.lines.push(Line {
                    start: start as u32,
                    len: n as u16,
                    code,
                    heading,
                });
                if n == t.len() {
                    break;
                }
                let next = t[n..].trim_start_matches([' ', '\t']);
                start += t.len() - next.len();
                t = next;
            }
            start = end;
        }
        self.measured = self.body.len();
    }
    fn trail_height(&self) -> i32 {
        if self.saved.is_some() {
            return 36;
        }
        self.trail.as_ref().map_or(0, |a| {
            36 + if self.expanded {
                a.snapshot().details().len() as i32 * STEP_H + 6
            } else {
                0
            }
        })
    }
    fn layout(&mut self, w: i32, top: i32) -> i32 {
        self.reflow(w);
        self.top = top;
        self.height = if self.user() {
            24
        } else {
            38 + self.trail_height()
        } + self.lines.len() as i32 * LINE_H;
        self.height + 24
    }
    fn position(&self, x: i32, y: i32, w: i32) -> usize {
        let (left, top) = if self.user() {
            (w - self.bubble + 17, 12)
        } else {
            (38, 36 + self.trail_height())
        };
        if y < top {
            return 0;
        }
        let Some(l) = self.lines.get(((y - top) / LINE_H) as usize) else {
            return self.body.len();
        };
        let bytes = l.range();
        let s = &self.body[bytes.clone()];
        draw::set_font(
            if l.code {
                MONO
            } else if l.heading {
                BOLD
            } else {
                FONT
            },
            if l.code { 14 } else { 15 },
        );
        let mut px = left as f64;
        for (i, c) in s.char_indices() {
            let width = draw::width(&s[i..i + c.len_utf8()]);
            if (x as f64) < px + width / 2.0 {
                return bytes.start + i;
            }
            px += width;
        }
        bytes.end
    }
    fn selected(&self) -> Option<std::ops::Range<usize>> {
        self.selection
            .and_then(|(a, b)| (a != b).then_some(a.min(b)..a.max(b)))
    }
    fn paint(&self, f: &Frame, x: i32, y: i32, w: i32, copied: bool, focused: bool) {
        let user = self.user();
        let status = self.role == "Status";
        let mut tx = x + 38;
        let mut ty = y + 36;
        if user {
            tx = x + w - self.bubble + 17;
            ty = y + 12;
            draw::draw_rbox(tx - 17, y, self.bubble, self.height, 14, true, SOFT);
        } else {
            let icon = ALL
                .iter()
                .map(|p| p.name())
                .find(|n| self.role.starts_with(n))
                .unwrap_or("Issue");
            let col = if status { ROSE } else { FG };
            draw::draw_rbox(x, y, 28, 28, 8, true, if status { SOFT } else { TINT });
            icons::draw(icon, x + 5, y + 5, 18, if status { ROSE } else { ACCENT });
            text(&self.role, tx, y + 14, 14, BOLD, col);
            let live = self.trail.as_ref().map(Activity::snapshot);
            if let Some(t) = &live {
                let left = tx + draw::width(&self.role).ceil() as i32 + 20;
                trail(t, self.expanded, left, y, x + w - left - 34, focused);
            }
            if let Some(usage) = live
                .map(|t| t.usage)
                .or_else(|| self.saved.as_ref().map(|c| c.reading()))
            {
                let mut start = tx;
                if let Some(percent) = usage.context_percent() {
                    draw::draw_rbox(tx, y + 43, 60, 6, 3, true, LINE);
                    if percent > 0 {
                        let fill = (i32::from(percent) * 60 / 100).max(2);
                        let color = match percent {
                            100 => ROSE,
                            80.. => ACCENT,
                            _ => MINT,
                        };
                        draw::draw_rbox(tx, y + 43, fill, 6, 3.min(fill / 2), true, color);
                    }
                    start += 70;
                }
                draw::set_font(FONT, 12);
                draw::set_draw_color(if usage.warning() { ROSE } else { SUB });
                let summary = if self.saved.is_some() {
                    format!("At reply   ·   {}", usage.tokens())
                } else {
                    usage.summary()
                };
                fitted(&summary, start, y + 50, x + w - start - 10);
                ty += self.trail_height();
            }
        }
        if !self.body.is_empty() {
            let cx = if user { tx - 44 } else { x + w - 20 };
            icons::draw(
                if copied { "Finish" } else { "Copy" },
                cx,
                y + if user { 16 } else { 7 },
                15,
                if copied { MINT } else { SUB },
            );
        }
        let first = ((f.y() - ty) / LINE_H).max(0) as usize;
        let count = (f.h() / LINE_H + 3) as usize;
        for (n, line) in self.lines.iter().enumerate().skip(first).take(count) {
            let yy = ty + n as i32 * LINE_H;
            let bytes = line.range();
            let mut s = &self.body[bytes.clone()];
            if let Some(range) = self.selected()
                && range.start < bytes.end
                && range.end > bytes.start
            {
                let from = range.start.saturating_sub(bytes.start).min(s.len());
                let to = (range.end - bytes.start).min(s.len());
                let font = if line.code {
                    MONO
                } else if line.heading {
                    BOLD
                } else {
                    FONT
                };
                let size = if line.code { 14 } else { 15 };
                draw::set_font(font, size);
                let at = tx + draw::width(&s[..from]).round() as i32;
                draw::draw_rect_fill(
                    at,
                    yy,
                    draw::width(&s[from..to]).ceil() as i32,
                    LINE_H,
                    HIGHLIGHT,
                );
                text(s, tx, yy + 12, size, font, FG);
                continue;
            }
            if line.heading {
                s = s.trim_start_matches('#').trim_start()
            }
            if line.code {
                draw::draw_rect_fill(tx - 7, yy, w - 33, LINE_H, TILE);
                text(s, tx + 4, yy + 12, 14, MONO, FG);
            } else if !user && !status && (s.contains('`') || s.contains("**")) {
                inline(s, tx, yy + 12);
            } else {
                text(
                    s,
                    tx,
                    yy + 12,
                    if status { 14 } else { 15 },
                    if line.heading { BOLD } else { FONT },
                    if status { SUB } else { FG },
                );
            }
        }
    }
}
fn inline(mut s: &str, mut x: i32, y: i32) {
    while !s.is_empty() {
        let a = s.find('`').unwrap_or(s.len());
        let b = s.find("**").unwrap_or(s.len());
        let first = a.min(b);
        let tag = if a < b { "`" } else { "**" };
        let Some(rest) = s.get(first + tag.len()..) else {
            break;
        };
        let Some((body, remaining)) = rest.split_once(tag) else {
            break;
        };
        text(&s[..first], x, y, 15, FONT, FG);
        x += draw::width(&s[..first]).round() as i32;
        if a < b {
            draw::set_font(MONO, 14);
            let width = draw::width(body).ceil() as i32;
            draw::draw_rbox(x, y - 10, width + 8, 21, 4, true, SOFT);
            text(body, x + 4, y, 14, MONO, FG);
            x += width + 8;
        } else {
            text(body, x, y, 15, BOLD, FG);
            x += draw::width(body).ceil() as i32;
        }
        s = remaining;
    }
    if !s.is_empty() {
        text(s, x, y, 15, FONT, FG);
    }
}
fn trail(t: &Trail, expanded: bool, x: i32, y: i32, w: i32, focused: bool) {
    let entry = t.current();
    let (ico, name) = label_for(entry.step);
    let live = t.end.is_none();
    let elapsed = t.end.unwrap_or_else(|| t.start.elapsed());
    let count = if t.tools == 0 {
        String::new()
    } else {
        format!(
            "   ·   {} tool call{}",
            t.tools,
            if t.tools == 1 { "" } else { "s" }
        )
    };
    let summary = if entry.step == Step::Complete {
        format!("Worked for {}{}", clock(elapsed), count)
    } else {
        format!("{}   ·   {}{}", name, clock(elapsed), count)
    };
    let col = match entry.step {
        Step::Failed | Step::ToolFailed => ROSE,
        Step::Complete => MINT,
        _ if live => ACCENT,
        _ => SUB,
    };
    if live || (focused && !expanded) {
        draw::set_font(FONT, 13);
        draw::draw_rbox(
            x - 6,
            y,
            w.min(draw::width(&summary).ceil() as i32 + 60),
            28,
            7,
            true,
            if live { TINT } else { TILE },
        )
    }
    icons::draw(ico, x, y + 6, 16, col);
    draw::set_font(FONT, 13);
    draw::set_draw_color(col);
    let available = w - 56;
    fitted(
        &summary,
        x + 24,
        y + 14 + draw::height() / 2 - draw::descent(),
        available,
    );
    let edge = x + 32 + (draw::width(&summary) as i32).min(available);
    icons::draw(if expanded { "Up" } else { "Down" }, edge, y + 7, 14, SUB);
    if expanded && !t.details().is_empty() {
        let start = y + 77;
        draw::set_draw_color(LINE);
        draw::draw_line(
            x + 8,
            start,
            x + 8,
            start + STEP_H * (t.details().len() as i32 - 1),
        );
        for (i, e) in t.details().iter().enumerate() {
            let cy = start + i as i32 * STEP_H;
            let (icon, label) = label_for(e.step);
            draw::draw_rect_fill(x - 1, cy - 9, 19, 18, BG);
            icons::draw(icon, x + 1, cy - 7, 14, SUB);
            let caption = if e.repeats > 1 {
                format!("{label} ×{}", e.repeats)
            } else {
                label.into()
            };
            text(
                &caption,
                x + 25,
                cy,
                13,
                FONT,
                if e.step == Step::ToolFailed {
                    ROSE
                } else {
                    SUB
                },
            );
            let time = if e.at.as_secs() == 0 {
                format!("{} ms", e.at.as_millis())
            } else {
                clock(e.at)
            };
            text(&time, x + 210, cy, 12, MONO, SUB);
        }
    }
}
impl Feed {
    fn trim(&mut self) {
        while self.items.len() > 1 && (self.items.len() > MAX_MESSAGES || self.bytes > MAX_BYTES) {
            let old = self.items.pop_front().unwrap();
            self.bytes -= old.body.len() + old.role.len();
            self.offset = (self.offset - old.height - 24).max(0);
            self.copied = None;
            self.focus = None;
            self.selecting = None;
        }
        if self.bytes > MAX_BYTES
            && let Some(m) = self.items.back_mut()
        {
            let n = m
                .body
                .ceil_char_boundary(m.body.len().saturating_sub(MAX_BYTES / 2));
            m.body.drain(..n);
            m.lines.clear();
            m.selection = None;
            self.selecting = None;
            m.measured = 0;
            self.bytes -= n;
        }
    }
    fn scroll(&mut self, to: i32) {
        self.offset = to.clamp(0, self.bottom);
        self.follow = self.offset >= self.bottom;
    }
    fn width(f: &Frame) -> i32 {
        (f.w() - 38).min(850)
    }
    fn thumb(&self, f: &Frame) -> (i32, i32) {
        let h = f.h();
        let size = (i64::from(h) * i64::from(h) / i64::from(h + self.bottom)).max(30) as i32;
        (
            f.y()
                + (i64::from(self.offset) * i64::from(h - size) / i64::from(self.bottom.max(1)))
                    as i32,
            size,
        )
    }
    fn paint(&mut self, f: &Frame) {
        let w = Self::width(f);
        let x = f.x() + (f.w() - w) / 2;
        let mut top = 12;
        for msg in &mut self.items {
            top += msg.layout(w, top)
        }
        self.bottom = (top - f.h()).max(0);
        self.scroll(if self.follow {
            self.bottom
        } else {
            self.offset
        });
        draw::push_clip(f.x(), f.y(), f.w(), f.h());
        draw::draw_rect_fill(f.x(), f.y(), f.w(), f.h(), BG);
        for (i, m) in self.items.iter().enumerate() {
            let y = f.y() + m.top - self.offset;
            if y > f.y() + f.h() {
                break;
            }
            if y + m.height >= f.y() {
                m.paint(f, x, y, w, self.copied == Some(i), self.focus == Some(i));
            }
        }
        if self.bottom > 0 {
            let (top, size) = self.thumb(f);
            draw::draw_rbox(
                f.x() + f.w() - 7,
                top,
                5,
                size,
                2,
                true,
                Color::color_average(SUB, BG, 0.5),
            );
        }
        draw::pop_clip();
    }
    fn handle(&mut self, f: &mut Frame, ev: Event) -> bool {
        let w = Self::width(f);
        let x = app::event_x() - f.x() - (f.w() - w) / 2;
        let y = app::event_y();
        match ev {
            Event::MouseWheel => self.scroll(self.offset + app::event_dy_value() * 42),
            Event::Push => {
                let _ = f.take_focus();
                if self.bottom > 0 && app::event_x() >= f.x() + f.w() - 14 {
                    let (top, h) = self.thumb(f);
                    if (top..top + h).contains(&y) {
                        self.drag = Some(y - top)
                    } else {
                        self.scroll(self.offset + if y < top { -f.h() } else { f.h() })
                    }
                } else {
                    self.copied = None;
                    self.selecting = None;
                    for m in &mut self.items {
                        m.selection = None;
                    }
                    for (i, m) in self.items.iter_mut().enumerate() {
                        let dy = y - f.y() + self.offset - m.top;
                        if !(0..m.height).contains(&dy) {
                            continue;
                        }
                        let cx = if m.user() { w - m.bubble - 27 } else { w - 20 };
                        if (cx - 7..cx + 23).contains(&x) && dy < 36 && !m.body.is_empty() {
                            app::copy(&m.body);
                            self.copied = Some(i);
                        } else if m.trail.is_some() && dy < 68 {
                            m.expanded = !m.expanded;
                            self.follow = false;
                            self.focus = Some(i);
                        } else if !m.body.is_empty() {
                            let pos = m.position(x, dy, w);
                            m.selection = Some((pos, pos));
                            self.selecting = Some(i);
                        }
                        break;
                    }
                }
            }
            Event::Drag if self.drag.is_some() => {
                let (_, h) = self.thumb(f);
                let rel = (y - f.y() - self.drag.unwrap()).clamp(0, (f.h() - h).max(1));
                self.scroll(
                    (i64::from(rel) * i64::from(self.bottom) / i64::from((f.h() - h).max(1)))
                        as i32,
                );
            }
            Event::Drag if self.selecting.is_some() => {
                if y < f.y() {
                    self.scroll(self.offset - LINE_H)
                }
                if y > f.y() + f.h() {
                    self.scroll(self.offset + LINE_H)
                }
                let msg = &mut self.items[self.selecting.unwrap()];
                let pos = msg.position(x, y - f.y() + self.offset - msg.top, w);
                if let Some(selection) = &mut msg.selection {
                    selection.1 = pos
                }
            }
            Event::Released => {
                self.drag = None;
                self.selecting = None
            }
            Event::KeyDown
                if app::is_event_command() && app::event_key() == Key::from_char('c') =>
            {
                if let Some(s) = self
                    .items
                    .iter()
                    .find_map(|m| m.selected().map(|range| &m.body[range]))
                {
                    app::copy(s);
                }
            }
            Event::Focus => return true,
            Event::Unfocus => self.focus = None,
            Event::KeyDown => match app::event_key() {
                Key::PageUp => self.scroll(self.offset - f.h() + 30),
                Key::PageDown => self.scroll(self.offset + f.h() - 30),
                Key::Home => self.scroll(0),
                Key::End => self.scroll(self.bottom),
                Key::Up => self.scroll(self.offset - 42),
                Key::Down => self.scroll(self.offset + 42),
                Key::Enter if !app::is_event_command() => {
                    if let Some(m) = self.items.iter_mut().rev().find(|m| m.trail.is_some()) {
                        m.expanded = !m.expanded
                    }
                }
                _ => return false,
            },
            _ => return false,
        }
        f.redraw();
        true
    }
}
impl View {
    pub fn len(&self) -> usize {
        self.feed.borrow().bytes
    }
    pub fn line(&mut self, role: impl Into<String>, text: impl Into<String>) {
        self.restore(harness::Message {
            role: role.into(),
            text: text.into(),
            counts: None,
        });
    }
    pub fn restore(&mut self, msg: harness::Message) {
        let mut feed = self.feed.borrow_mut();
        let role = msg.role;
        let mut body = msg.text;
        if body.contains('\0') {
            body = body.replace('\0', "�");
        }
        feed.bytes += body.len() + role.len();
        feed.items.push_back(Message {
            role,
            body,
            saved: msg.counts,
            ..Message::default()
        });
        feed.follow = true;
        feed.trim();
    }
    pub fn append(&mut self, part: &str) {
        let mut feed = self.feed.borrow_mut();
        if let Some(m) = feed.items.back_mut() {
            let before = m.body.len();
            if part.contains('\0') {
                m.body.push_str(&part.replace('\0', "�"))
            } else {
                m.body.push_str(part)
            }
            let added = m.body.len() - before;
            feed.bytes += added;
            feed.trim();
        }
        if let Some(f) = &mut self.widget {
            f.redraw()
        }
    }
    fn current(&self) -> Option<Activity> {
        self.feed
            .borrow()
            .items
            .back()
            .and_then(|m| m.trail.clone())
    }
    pub fn begin(&mut self) -> Activity {
        let a = Activity::default();
        self.feed.borrow_mut().items.back_mut().unwrap().trail = Some(a.clone());
        self.last = None;
        a
    }
    pub fn mark(&self, step: Step) {
        if let Some(a) = self.current() {
            a.mark(step)
        }
    }
    pub fn tick(&mut self) {
        if let Some(turn) = self.current() {
            let t = turn.snapshot();
            let key = (
                t.current().step,
                t.tools,
                t.start.elapsed().as_secs(),
                t.usage,
            );
            if self.last != Some(key) {
                self.last = Some(key);
                if let Some(f) = &mut self.widget {
                    f.redraw()
                }
            }
        }
    }
    pub fn show(&mut self, x: i32, y: i32, w: i32, h: i32) {
        let mut f = lifetime::frame(x, y, w, h);
        f.set_frame(FrameType::FlatBox);
        let feed = self.feed.clone();
        f.draw(move |f| feed.borrow_mut().paint(f));
        let feed = self.feed.clone();
        f.handle(move |f, ev| {
            feed.try_borrow_mut()
                .map_or(ev == Event::Focus, |mut m| m.handle(f, ev))
        });
        self.widget = Some(f);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wraps_before_words_and_handles_unicode() {
        let count = |s: &str| s.chars().count() as i32;
        assert_eq!(split("hello world", 8, count), 5);
        assert_eq!(split("🦀🦀🦀", 1, count), 4);
        assert_eq!(split("", 100, count), 0);
    }
    #[test]
    fn narrow_wrap_skips_distant_text_and_wide_wrap_respects_utf8() {
        let text = "x".repeat(4096);
        assert_eq!(
            split(&text, 80, |s| {
                assert!(s.len() <= 128);
                s.len() as i32
            }),
            80
        );
        let mixed = format!("a{}", "中".repeat(500));
        assert_eq!(split(&mixed, 600, |s| s.len() as i32), 598);
        assert_eq!(split(&mixed, 2000, |s| s.len() as i32), 1024);
    }
    #[test]
    fn history_keeps_owned_text_and_sanitizes_nuls() {
        let mut v = View::default();
        let text = "long reply".repeat(1000);
        let original = text.as_ptr();
        v.line("Codex", text);
        v.line("You", "one\0two");
        let feed = v.feed.borrow();
        assert_eq!(feed.items[0].body.as_ptr(), original);
        assert_eq!(feed.items[1].body, "one�two");
    }
    #[test]
    fn reload_associates_saved_measurements_by_row_not_text_or_position() {
        let mut view = View::default();
        for row in [
            r#"{"role":"OpenAI Codex","text":"same"}"#,
            r#"{"role":"Claude Code","text":"same","counts":{"context":20,"window":200,"output":7}}"#,
            r#"{"role":"Status","text":"Turn interrupted"}"#,
            r#"{"role":"OpenAI Codex","text":"same","counts":{"output":8}}"#,
        ] {
            view.restore(serde_json::from_str(row).unwrap());
        }
        let feed = view.feed.borrow();
        assert!(feed.items.iter().all(|m| m.trail.is_none()));
        assert_eq!(feed.items[0].trail_height(), 0);
        assert_eq!(feed.items[1].trail_height(), 36);
        assert_eq!(
            feed.items[1].saved.as_ref().unwrap().reading().tokens(),
            "Context 20 / 200 (10%)   ·   Output 7 tokens"
        );
        assert!(feed.items[2].saved.is_none());
        assert_eq!(
            feed.items[3].saved.as_ref().unwrap().reading().tokens(),
            "Context unknown   ·   Output 8 tokens"
        );
    }
    #[test]
    fn separate_turns_keep_their_own_timeline() {
        let mut v = View::default();
        v.line("Codex", "");
        v.begin().mark(Step::Complete);
        v.line("You", "next");
        v.line("OpenCode", "");
        v.begin().mark(Step::Reading);
        let feed = v.feed.borrow();
        assert_eq!(
            feed.items[0]
                .trail
                .as_ref()
                .unwrap()
                .snapshot()
                .current()
                .step,
            Step::Complete
        );
        assert_eq!(
            feed.items[2]
                .trail
                .as_ref()
                .unwrap()
                .snapshot()
                .current()
                .step,
            Step::Reading
        );
    }
    #[test]
    fn bounded_live_text() {
        let mut v = View::default();
        v.line("Codex", "");
        v.append("hello\0");
        assert_eq!(v.len(), "Codexhello�".len());
        v.append(&"中".repeat(300000));
        assert!(v.len() <= MAX_BYTES);
        for _ in 0..1024 {
            v.line("You", "test")
        }
        assert_eq!(v.feed.borrow().items.len(), MAX_MESSAGES);
    }
}
