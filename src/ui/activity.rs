//! One virtual transcript, including the activity of each assistant turn.
//! Reflow the unfinished line as text arrives. Paint visible rows only.
use super::*;
use crate::harness::activity::{Activity, Step, Trail};
use fltk::{draw, frame::Frame};
use std::{cell::RefCell, collections::VecDeque, rc::Rc};
const GUTTER: i32 = 19;
const LINE_H: i32 = 24;
const STEP_H: i32 = 22;
const STOP_W: i32 = 78;
const COPY_W: i32 = 34;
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
    glyph: Option<LiveGlyph>,
    items: VecDeque<Message>,
    bytes: usize,
    offset: i32,
    bottom: i32,
    follow: bool,
    drag: Option<i32>,
    copied: Option<usize>,
    focus: Option<usize>,
    usage_focus: bool,
    selecting: Option<usize>,
}
#[derive(Default)]
struct Message {
    role: String,
    body: String,
    trail: Option<Activity>,
    saved: Option<Box<harness::usage::Counts>>,
    expanded: bool,
    usage_open: bool,
    model: Option<String>,
    lines: Vec<Line>,
    width: i32,
    measured: usize,
    top: i32,
    height: i32,
    bubble: i32,
    selection: Option<(usize, usize)>,
}
#[derive(Clone, Copy)]
enum Disclosure {
    Activity,
    Usage,
}
#[derive(Clone, Copy)]
struct LiveGlyph {
    name: &'static str,
    x: i32,
    y: i32,
    phase: usize,
}
impl LiveGlyph {
    fn draw(self) {
        draw::draw_rect_fill(self.x, self.y, 16, 16, TINT);
        icons::draw_live(self.name, self.x, self.y, self.phase);
    }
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
        Preparing => ("Preparing", "Preparing worktree"),
        Connecting => ("Connecting", "Connecting…"),
        Waiting => ("Waiting", "Waiting for model"),
        Thinking => ("Thinking", "Thinking"),
        Searching => ("Searching", "Searching project"),
        Reading => ("Reading", "Reading files"),
        Editing => ("Edit", "Editing files"),
        Browsing => ("Globe", "Checking the web"),
        Command => ("Running", "Running a command"),
        Testing => ("Test", "Running tests"),
        Tool => ("Settings", "Using a tool"),
        ToolFailed => ("Failed", "Tool reported an error"),
        Planning => ("Map", "Planning"),
        Delegating => ("Changes", "Working with a subagent"),
        Permission => ("Shield", "Waiting for permission"),
        Compacting => ("Archive", "Summarizing context"),
        Retrying => ("Syncing", "Retrying"),
        Writing => ("Writing", "Writing…"),
        Stopping => ("Stop", "Stopping"),
        Stopped => ("Stop", "Stopped"),
        Failed => ("Failed", "Turn failed"),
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
    fn model_label(&self) -> &str {
        match self
            .model
            .as_deref()
            .or_else(|| self.saved.as_ref()?.model.as_deref())
        {
            Some("") => "Default at send",
            Some(model) => model,
            None => "Not recorded",
        }
    }

    fn live(&self) -> bool {
        self.trail
            .as_ref()
            .is_some_and(|a| a.snapshot().end.is_none())
    }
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
                let n = split(t, if code || user { limit } else { limit.min(610) }, |s| {
                    draw::width(s).ceil() as i32
                });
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
        if !self.expanded {
            return 0;
        }
        self.trail
            .as_ref()
            .map_or(0, |a| a.snapshot().details().len() as i32 * STEP_H + 8)
    }
    fn interrupted(&self) -> bool {
        self.trail
            .as_ref()
            .is_some_and(|a| matches!(a.snapshot().current().step, Step::Stopped | Step::Failed))
    }
    fn usage(&self) -> Option<harness::usage::Usage> {
        if self.body.is_empty() && self.live() {
            return None;
        }
        self.trail
            .as_ref()
            .map(|a| a.snapshot().usage)
            .or_else(|| self.saved.as_deref().map(harness::usage::Counts::reading))
            .filter(|u| u.has_counts())
    }
    fn footer_height(&self) -> i32 {
        if self.usage().is_none() {
            0
        } else if self.usage_open {
            78
        } else {
            32
        }
    }
    fn footer(&self, x: i32, y: i32, w: i32, focused: bool) {
        let Some(u) = self.usage() else { return };
        let y = y + 18;
        let color = if u.context_percent() == Some(100) {
            ROSE
        } else {
            SUB
        };
        let caption = u.compact();
        draw::set_font(FONT, 13);
        let width = (draw::width(&caption).ceil() as i32).min(w - 32);
        if focused {
            focus_ring(x - 5, y - 12, width + 34, 24);
        }
        draw::set_draw_color(color);
        fitted(
            &caption,
            x,
            y + draw::height() / 2 - draw::descent(),
            width + 1,
        );
        icons::draw(
            if self.usage_open { "Up" } else { "Down" },
            x + width + 6,
            y - 7,
            14,
            SUB,
        );
        if self.usage_open {
            let model = self.model_label();
            for (i, row) in [u.breakdown(), format!("Selected model: {model}")]
                .iter()
                .enumerate()
            {
                fitted(row, x, y + 28 + 22 * i as i32, w - 8);
            }
        }
    }
    fn layout(&mut self, w: i32, top: i32) -> i32 {
        self.reflow(w);
        self.top = top;
        self.height = if self.user() {
            24
        } else {
            38 + self.trail_height() + self.footer_height()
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
    fn paint(
        &self,
        f: &Frame,
        x: i32,
        y: i32,
        w: i32,
        copied: bool,
        focus: Option<Disclosure>,
    ) -> Option<LiveGlyph> {
        let mut glyph = None;
        let user = self.user();
        let live = self.trail.as_ref().map(Activity::snapshot);
        let status = self.role == "Status";
        let mut tx = x + 38;
        let mut ty = y + 36;
        if user {
            tx = x + w - self.bubble + 17;
            ty = y + 12;
            draw::draw_rbox(tx - 17, y, self.bubble, self.height, 14, true, SOFT);
        } else {
            ty += self.trail_height();
            self.footer(
                tx,
                ty + self.lines.len() as i32 * LINE_H,
                w - 38,
                matches!(focus, Some(Disclosure::Usage)),
            );
        }
        if user && !self.body.is_empty() {
            let cx = tx - 44;
            icons::draw(
                if copied { "Finish" } else { "Copy" },
                cx,
                y + 16,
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
        if !user {
            // Pin only the live header, not the reply body or its expanded details.
            if self.expanded
                && ty >= f.y()
                && let Some(t) = &live
            {
                draw::set_font(BOLD, 14);
                details(t, tx, y);
            }
            let pinned = y < f.y() && live.is_some_and(|t| t.end.is_none());
            if pinned {
                draw::draw_rect_fill(x, f.y(), w, 34, BG);
            }
            let y = if pinned { f.y() } else { y };
            let icon = ALL
                .iter()
                .map(|p| p.name())
                .find(|n| self.role.starts_with(n))
                .unwrap_or("Issue");
            let col = if status { ROSE } else { FG };
            draw::draw_rbox(x, y, 28, 28, 8, true, if status { SOFT } else { TINT });
            icons::draw(icon, x + 5, y + 5, 18, if status { ROSE } else { ACCENT });
            text(&self.role, tx, y + 14, 14, BOLD, col);

            if let Some(t) = &live {
                let left = tx + draw::width(&self.role).ceil() as i32 + 20;
                let right = x + w - if t.end.is_none() { 0 } else { COPY_W };
                let space = if t.end.is_none() {
                    let sx = right - STOP_W;
                    draw::draw_rbox(sx, y, STOP_W, 28, 7, true, SOFT);
                    icons::draw("Stop", sx + 9, y + 6, 16, ROSE);
                    text("Stop", sx + 30, y + 14, 13, BOLD, ROSE);
                    STOP_W + 8
                } else if self.interrupted() {
                    let sx = right - STOP_W;
                    draw::draw_rbox(sx, y, STOP_W, 28, 7, true, SOFT);
                    text("Retry…", sx + 13, y + 14, 13, BOLD, FG);
                    STOP_W + 8
                } else {
                    0
                };
                glyph = trail(
                    t,
                    self.expanded && !pinned,
                    left,
                    y,
                    right - left - space,
                    matches!(focus, Some(Disclosure::Activity)),
                );
            }

            if !self.body.is_empty() && !self.live() {
                icons::draw(
                    if copied { "Finish" } else { "Copy" },
                    x + w - 20,
                    y + 7,
                    15,
                    if copied { MINT } else { SUB },
                );
            }
        }
        glyph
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
fn live_phase(t: &Trail) -> usize {
    static REDUCED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *REDUCED.get_or_init(|| std::env::var_os("ZEE_REDUCED_MOTION").is_some())
        || app::focus().is_none()
        || app::modal().is_some()
    {
        return 0;
    }
    let entry = t.current();
    icons::phase(
        label_for(entry.step).0,
        t.start.elapsed().saturating_sub(entry.at),
    )
}
fn focus_ring(x: i32, y: i32, w: i32, h: i32) {
    draw::draw_rbox(x, y, w, h, 6, false, BLUE);
    draw::draw_rbox(x + 1, y + 1, w - 2, h - 2, 5, false, BLUE);
}

fn trail(t: &Trail, expanded: bool, x: i32, y: i32, w: i32, focused: bool) -> Option<LiveGlyph> {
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
    let cap = t
        .usage
        .alert()
        .filter(|s| matches!(*s, "Output cap reached" | "Context full"));
    let summary = if let Some(alert) = t.usage.alert().filter(|_| entry.step == Step::Failed) {
        format!("Interrupted   ·   {alert}")
    } else if entry.step == Step::Complete
        && let Some(cap) = cap
    {
        format!("{cap}   ·   {}", clock(elapsed))
    } else if entry.step == Step::Complete {
        format!("Worked for {}s{}", elapsed.as_secs(), count)
    } else {
        format!("{}   ·   {}", name, clock(elapsed))
    };
    let col = match entry.step {
        Step::Failed | Step::ToolFailed => ROSE,
        Step::Complete if cap.is_some() => ROSE,
        Step::Complete => SUB,
        _ if live => ACCENT,
        _ => SUB,
    };
    draw::set_font(FONT, 13);
    let width = w.min(draw::width(&summary).ceil() as i32 + 60);
    if live {
        draw::draw_rbox(x - 6, y, width, 28, 6, true, TINT);
    }
    if focused {
        focus_ring(x - 6, y, width, 28);
    }
    let glyph = if live && col == ACCENT {
        let glyph = LiveGlyph {
            name: ico,
            x,
            y: y + 6,
            phase: live_phase(t),
        };
        glyph.draw();
        Some(glyph)
    } else {
        icons::draw(ico, x, y + 6, 16, col);
        None
    };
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
    glyph
}
fn details(t: &Trail, x: i32, y: i32) {
    if !t.details().is_empty() {
        let start = y + 46;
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
            text(&format!("+{time}"), x + 210, cy, 12, MONO, SUB);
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
        f.w() - 2 * GUTTER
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
        if f.damage_type() == Damage::User1
            && let Some(glyph) = self.glyph
        {
            glyph.draw();
            return;
        }
        self.glyph = None;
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
                let glyph = m.paint(
                    f,
                    x,
                    y,
                    w,
                    self.copied == Some(i),
                    (self.focus == Some(i)).then_some(if self.usage_focus {
                        Disclosure::Usage
                    } else {
                        Disclosure::Activity
                    }),
                );
                if i + 1 == self.items.len() && (self.follow || y + 28 <= f.y() + f.h() - 38) {
                    self.glyph = glyph;
                }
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
        if !self.follow && self.bottom > self.offset {
            let left = x + (w - 146) / 2;
            let top = f.y() + f.h() - 38;
            draw::draw_rbox(left, top, 146, 32, 14, true, SOFT);
            draw::draw_rbox(left, top, 146, 32, 14, false, LINE);
            icons::draw("Down", left + 9, top + 8, 16, FG);
            text("Jump to latest", left + 30, top + 16, 13, BOLD, FG);
            if self.offscreen_reply(f) {
                draw::draw_rbox(left + 154, top, STOP_W, 32, 12, true, SOFT);
                text("Stop", left + 175, top + 16, 13, BOLD, ROSE);
            }
        }
        draw::pop_clip();
    }
    fn offscreen_reply(&self, f: &Frame) -> bool {
        self.items
            .back()
            .is_some_and(|m| m.live() && m.top - self.offset > f.h() - 34)
    }
    fn handle(&mut self, f: &mut Frame, ev: Event) -> bool {
        let w = Self::width(f);
        let x = app::event_x() - f.x() - (f.w() - w) / 2;
        let y = app::event_y();
        match ev {
            Event::MouseWheel => self.scroll(self.offset + app::event_dy_value() * 42),
            Event::Push => {
                let _ = f.take_focus();
                let jump = x - (w - 146) / 2;
                let on_jump = !self.follow
                    && self.bottom > self.offset
                    && (6..=38).contains(&(f.y() + f.h() - y));
                if on_jump && (0..146).contains(&jump) {
                    self.scroll(self.bottom);
                } else if on_jump && (154..154 + STOP_W).contains(&jump) && self.offscreen_reply(f)
                {
                    post(Ui::stop_reply);
                } else if self.bottom > 0 && app::event_x() >= f.x() + f.w() - 14 {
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
                        let mut dy = y - f.y() + self.offset - m.top;
                        if m.top < self.offset && y - f.y() < 34 && m.live() {
                            dy = y - f.y();
                        }
                        if !(0..m.height).contains(&dy) {
                            continue;
                        }
                        let cx = if m.user() { w - m.bubble - 27 } else { w - 20 };
                        if dy < 28 && (w - STOP_W..w).contains(&x) && m.live() {
                            post(Ui::stop_reply);
                        } else if dy < 28
                            && (w - COPY_W - STOP_W..w - COPY_W).contains(&x)
                            && m.interrupted()
                        {
                            post(move |u| u.retry(i));
                        } else if (cx - 7..cx + 23).contains(&x) && dy < 36 && !m.body.is_empty() {
                            app::copy(&m.body);
                            self.copied = Some(i);
                        } else if dy >= m.height - m.footer_height() && x >= 38 {
                            m.usage_open = !m.usage_open;
                            self.focus = Some(i);
                            self.usage_focus = true;
                        } else if m.trail.is_some() && dy < 32 {
                            self.usage_focus = false;
                            if m.top < self.offset && m.live() {
                                self.offset = m.top;
                                m.expanded = true;
                            } else {
                                m.expanded = !m.expanded;
                            }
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
                k if k == Key::from_char('u') && !app::is_event_command() => {
                    if let Some(m) = self.items.iter_mut().rev().find(|m| m.usage().is_some()) {
                        m.usage_open = !m.usage_open;
                    }
                }
                Key::Home => self.scroll(0),
                Key::End => self.scroll(self.bottom),
                Key::Up => self.scroll(self.offset - 42),
                Key::Down => self.scroll(self.offset + 42),
                Key::Enter if !app::is_event_command() => {
                    if let Some(i) = self.focus.or_else(|| {
                        self.items
                            .iter()
                            .rposition(|m| m.trail.is_some() || m.usage().is_some())
                    }) && let Some(m) = self.items.get_mut(i)
                    {
                        if m.trail.is_none() || (self.focus.is_some() && self.usage_focus) {
                            m.usage_open = !m.usage_open;
                        } else {
                            m.expanded = !m.expanded;
                        }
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
    pub fn request(&self, i: usize) -> Option<(Provider, String)> {
        let feed = self.feed.borrow();
        let reply = feed.items.get(i)?;
        let user = feed.items.get(i.checked_sub(1)?)?;
        let provider = ALL.into_iter().find(|p| p.name() == reply.role)?;
        (reply.interrupted() && user.user() && user.body.len() <= 32768)
            .then(|| (provider, user.body.clone()))
    }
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
    pub fn failure(&mut self, error: &str) {
        // Keep partial provider output distinct from Zee's error when copying.
        if self
            .feed
            .borrow()
            .items
            .back()
            .is_some_and(|m| m.body.is_empty())
        {
            self.append(error);
        } else {
            self.line("Status", error);
        }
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
    pub fn current(&self) -> Option<Activity> {
        self.feed
            .borrow()
            .items
            .back()
            .and_then(|m| m.trail.clone())
    }
    pub fn begin(&mut self, model: &str) -> Activity {
        self.feed.borrow_mut().items.back_mut().unwrap().model = Some(model.to_owned());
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
            } else if t.end.is_none()
                && let Some(f) = &mut self.widget
                && f.visible_r()
                && let Some(glyph) = &mut self.feed.borrow_mut().glyph
                && glyph.name == label_for(t.current().step).0
            {
                let phase = live_phase(&t);
                if glyph.phase != phase {
                    glyph.phase = phase;
                    f.set_damage_area(Damage::User1, glyph.x, glyph.y, 16, 16);
                }
            }
        }
    }
    pub fn show(&mut self, x: i32, y: i32, w: i32, h: i32) {
        self.feed.borrow_mut().glyph = None;
        let mut f = lifetime::frame(x - GUTTER, y, w + 2 * GUTTER, h);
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
    fn restored_model_distinguishes_default_from_missing() {
        for (model, label) in [
            (None, "Not recorded"),
            (Some(""), "Default at send"),
            (Some("local/model"), "local/model"),
        ] {
            let mut row = serde_json::json!({"input":485, "output":19});
            if let Some(id) = model {
                row["model"] = id.into();
            }
            let message = Message {
                saved: Some(serde_json::from_value(row).unwrap()),
                ..Default::default()
            };
            assert_eq!(message.model_label(), label);
        }
    }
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
        assert_eq!(feed.items[1].trail_height(), 0);
        assert_eq!(feed.items[1].footer_height(), 32);
        assert_eq!(
            feed.items[1].saved.as_ref().unwrap().reading().breakdown(),
            "20 of 200 context tokens   ·   7 output"
        );
        assert!(feed.items[2].saved.is_none());
        assert_eq!(
            feed.items[3].saved.as_ref().unwrap().reading().breakdown(),
            "8 output"
        );
    }
    #[test]
    fn retry_matches_only_the_interrupted_request() {
        let mut v = View::default();
        v.line("You", "original");
        v.line("OpenAI Codex", "partial");
        let a = v.begin("fixture");
        assert!(v.request(1).is_none());
        a.mark(Step::Stopped);
        v.line("You", "newer");
        assert_eq!(v.request(1), Some((Provider::Codex, "original".into())));
        assert!(v.request(2).is_none());
    }
    #[test]
    fn separate_turns_keep_their_own_timeline() {
        let mut v = View::default();
        v.line("Codex", "");
        v.begin("").mark(Step::Complete);
        v.line("You", "next");
        v.line("OpenCode", "");
        v.begin("").mark(Step::Reading);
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
