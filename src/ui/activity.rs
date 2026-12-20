//! One compact disclosure for the latest turn. Painting this widget never
//! recreates the composer or the transcript.
use super::*;
use crate::harness::activity::{Activity, Step, Trail};
use fltk::{button::Button, draw, text::TextDisplay};

const BAR: i32 = 38;
const ROW: i32 = 25;
const GAP: i32 = 8;

#[derive(Default)]
pub(super) struct View {
    pub turn: Option<Activity>,
    pub widget: Option<Button>,
    expanded: bool,
    last: Option<Instant>,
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
fn draw_trail(b: &Button, t: &Trail, expanded: bool) {
    let (x, y, w, h) = (b.x(), b.y(), b.w(), b.h());
    let mid = y + h - BAR / 2;
    let now = t.end.unwrap_or_else(|| t.start.elapsed());
    let current = t.current();
    let live = t.end.is_none();
    let color = match current.step {
        Step::Complete => MINT,
        Step::Failed | Step::ToolFailed => ROSE,
        Step::Stopped => SUB,
        _ => ACCENT,
    };
    draw::push_clip(x, y, w, h);
    draw::draw_rect_fill(x, y, w, h, BG);
    if expanded {
        draw::draw_rbox(x, y, w, h, 10, true, SIDE);
        let n = ((h - BAR - GAP) / ROW) as usize;
        let prev = t.entries().len() - 1;
        let take = prev.min(n);
        let top = mid - BAR / 2 - ROW * take as i32 + ROW / 2;
        if take > 0 {
            draw::set_draw_color(LINE);
            draw::draw_line(x + 21, top, x + 21, mid);
        }
        for (i, e) in t.entries().iter().skip(prev - take).take(take).enumerate() {
            let cy = top + ROW * i as i32;
            let (icon, label) = label_for(e.step);
            let col = if e.step == Step::ToolFailed {
                ROSE
            } else {
                SUB
            };
            draw::draw_rect_fill(x + 12, cy - 10, 19, 20, SIDE);
            icons::draw(icon, x + 14, cy - 7, 14, col);
            text(label, x + 39, cy, 13, FONT, col);
            if e.repeats > 1 {
                text(
                    &format!("×{}", e.repeats),
                    x + 44 + draw::width(label) as i32,
                    cy,
                    12,
                    BOLD,
                    SUB,
                );
            }
            text(&clock(e.at), x + w - 89, cy, 12, MONO, SUB);
        }
        if take == 0 {
            text(
                "Activity will appear here",
                x + 39,
                mid - ROW,
                13,
                FONT,
                SUB,
            );
        }
    }
    let over = b.has_focus()
        || app::belowmouse::<fltk::widget::Widget>()
            .is_some_and(|v| v.as_widget_ptr() == b.as_widget_ptr());
    draw::draw_rbox(
        x,
        y + h - BAR,
        w,
        BAR,
        9,
        true,
        if over {
            SOFT
        } else if expanded {
            TILE
        } else {
            SIDE
        },
    );
    let (icon, label) = label_for(current.step);
    icons::draw(icon, x + 12, mid - 9, 18, color);
    text(label, x + 39, mid, 14, BOLD, FG);
    let end = x + 39 + draw::width(label) as i32;
    if live {
        let shift = (now.as_millis() / 220) % 4;
        for i in 0..3 {
            draw::set_draw_color(if shift == i { color } else { LINE });
            draw::draw_pie(end + 8 + i as i32 * 7, mid - 1, 4, 4, 0., 360.);
        }
    }
    if t.tools > 0 {
        let tools = format!(
            "{} tool call{}",
            t.tools,
            if t.tools == 1 { "" } else { "s" }
        );
        text(&tools, x + w - 195, mid, 12, FONT, SUB);
        draw::set_draw_color(LINE);
        draw::draw_line(x + w - 105, mid - 7, x + w - 105, mid + 7);
    }
    text(
        &clock(now),
        x + w - 89,
        mid,
        12,
        MONO,
        if live { FG } else { SUB },
    );
    icons::draw(
        if expanded { "Down" } else { "Up" },
        x + w - 27,
        mid - 8,
        16,
        SUB,
    );
    draw::pop_clip();
}

impl View {
    pub fn begin(&mut self) -> Activity {
        let a = Activity::default();
        *self = Self {
            turn: Some(a.clone()),
            ..Self::default()
        };
        a
    }
    pub fn mark(&self, step: Step) {
        if let Some(a) = &self.turn {
            a.mark(step);
        }
    }
    fn height(&self, available: i32) -> i32 {
        if !self.expanded {
            return BAR;
        }
        // Keep room for the transcript on very short windows.
        let room = (available - 148) / ROW;
        if room < 1 {
            return BAR;
        }
        let rows = self
            .turn
            .as_ref()
            .map_or(1, |a| a.depth() as i32 - 1)
            .clamp(1, 6)
            .min(room);
        BAR + GAP + rows * ROW
    }
    pub fn tick(&mut self, viewer: &mut Option<TextDisplay>) {
        if self
            .last
            .is_some_and(|at| at.elapsed() < Duration::from_millis(200))
        {
            return;
        }
        let (Some(b), Some(d)) = (&self.widget, viewer) else {
            return;
        };
        let available = b.h() + GAP + d.h();
        let height = self.height(available);
        let b = self.widget.as_mut().unwrap();
        if b.h() != height {
            let bottom = b.y() + b.h();
            b.resize(b.x(), bottom - height, b.w(), height);
            d.resize(d.x(), d.y(), d.w(), available - height - GAP);
            if let Some(mut panel) = b.parent() {
                panel.redraw();
            }
        }
        b.redraw();
        self.last = Some(Instant::now());
    }
    pub fn show(&mut self, x: i32, bottom: i32, w: i32, available: i32) -> i32 {
        let Some(turn) = self.turn.clone() else {
            return 0;
        };
        let height = self.height(available);
        let mut b = lifetime::button(x, bottom - height - GAP, w, height);
        b.set_frame(FrameType::FlatBox);
        b.set_tooltip("Show or hide recent activity");
        b.draw(move |b| draw_trail(b, &turn.snapshot(), b.h() > BAR));
        b.handle(|b, ev| {
            if matches!(ev, Event::Enter | Event::Leave) {
                b.redraw()
            }
            false
        });
        b.set_callback(|_| {
            post(|u| {
                u.activity.expanded = !u.activity.expanded;
                u.activity.last = None;
                u.activity.tick(&mut u.viewer);
                Ok(())
            })
        });
        self.widget = Some(b);
        height + GAP
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elapsed_time_includes_hours_only_when_needed() {
        for (seconds, expected) in [
            (0, "0:00"),
            (59, "0:59"),
            (60, "1:00"),
            (3599, "59:59"),
            (3601, "1:00:01"),
        ] {
            assert_eq!(clock(Duration::from_secs(seconds)), expected);
        }
    }

    #[test]
    fn expansion_is_bounded_by_transcript_space_and_recent_history() {
        let mut view = View::default();
        let turn = view.begin();
        assert_eq!(view.height(500), BAR);
        view.expanded = true;
        assert_eq!(view.height(120), BAR);
        assert_eq!(view.height(500), BAR + GAP + ROW);
        for _ in 0..8 {
            turn.mark(Step::Reading);
            turn.mark(Step::Thinking);
        }
        assert_eq!(view.height(200), BAR + GAP + 2 * ROW);
        assert_eq!(view.height(500), BAR + GAP + 6 * ROW);
        view.begin();
        assert_eq!(view.height(500), BAR);
    }
}
