//! Native decisions keep their actions in view even when the evidence scrolls.
use super::*;
use fltk::draw;
use std::{
    borrow::Cow,
    cell::{Cell, RefCell},
    rc::Rc,
};

const WIDTH: i32 = 520;
const PAD: i32 = 20;
const INSET: i32 = 12;
const READING: i32 = 15;
const INNER: i32 = WIDTH - 2 * PAD;

pub(super) fn popover(x: i32, y: i32, w: i32, h: i32) {
    draw::draw_rbox(x, y, w, h, 10, true, LINE);
    draw::draw_rbox(x + 1, y + 1, w - 2, h - 2, 9, true, BG);
}

pub fn input(title: &str, initial: &str) -> Option<String> {
    let mut value = initial.to_owned();
    edit_draft(title, &mut value).then_some(value)
}
pub fn edit_draft(title: &str, draft: &mut String) -> bool {
    show("Enter details", title, "Continue", Some(draft))
}
pub fn commit_all(count: usize, initial: &str) -> Option<String> {
    let mut value = initial.to_owned();
    show(
        "Commit all changes?",
        &format!(
            "Include all tracked changes and new files in this worktree.\nPaths to commit: {count}"
        ),
        "Commit all",
        Some(&mut value),
    )
    .then_some(value)
}
pub fn confirm(text: &str, action: &str) -> bool {
    let (heading, body) = text
        .split_once('\n')
        .filter(|(h, _)| h.ends_with('?'))
        .map(|(h, b)| (h, b.strip_prefix('\n').unwrap_or(b)))
        .unwrap_or((action, text));
    show(heading, body, action, None)
}
pub fn permission(provider: Provider, details: &str) -> bool {
    show(
        &format!("Allow this request from {}?", provider.name()),
        details,
        "Allow once",
        None,
    )
}
pub fn first_commit(files: &[String]) -> bool {
    let body = format!(
        "These files will enter Git history and be available to your agents. To exclude files, cancel and update .gitignore.\n\n{}",
        files.join("\n")
    );
    show(
        &format!("Review {} files", files.len()),
        &body,
        "Commit locally",
        None,
    )
}
pub fn error(title: &str) {
    show("Zee could not start", title, "Close", None);
}

pub(super) fn centered(title: &str, width: i32, height: i32) -> Window {
    let mut win = lifetime::modal(0, 0, width, height).with_label(title);
    if let Some(parent) = app::first_window() {
        let (x, y, w, h) = app::screen_work_area(parent.screen_num());
        win.set_pos(
            (parent.x() + (parent.w() - width) / 2).clamp(x, x + (w - width).max(0)),
            (parent.y() + (parent.h() - height) / 2).clamp(y, y + (h - height).max(0)),
        );
    } else {
        win = win.center_screen();
    }
    win.set_color(BG);
    win.make_modal(true);
    rect(0, 0, width, height, 0, LINE);
    rect(1, 1, width - 2, height - 2, 0, BG);
    win
}

fn body_height(text: &str, width: i32, font: Font, max: i32) -> i32 {
    draw::set_font(font, READING);
    let mut height = 10;
    for line in text.lines() {
        let rows = (draw::width(line) / (width - 24) as f64).ceil().max(1.) as i32;
        height += rows * draw::height();
        if height >= max {
            return max;
        }
    }
    height
}

fn show(heading: &str, text: &str, action: &str, initial: Option<&mut String>) -> bool {
    show_with_copy(heading, text, action, initial, None)
}

pub(super) fn discard_reply(id: u64, draft: &str, error: &anyhow::Error) -> bool {
    let local = if draft.is_empty() {
        "Your local edit cleared the reply."
    } else {
        "To keep a copy, paste it elsewhere before leaving.\n\nYour local edit:"
    };
    show_with_copy(
        &format!("Could not save GitHub reply #{id}"),
        &format!(
            "{error}\n\nCancel to keep editing. Discard edit keeps the version on disk and drops only your local change to #{id}.\n\n{local}\n{draft}"
        ),
        "Discard edit",
        None,
        (!draft.is_empty()).then_some(draft),
    )
}

fn show_with_copy(
    heading: &str,
    text: &str,
    action: &str,
    initial: Option<&mut String>,
    copy: Option<&str>,
) -> bool {
    let mark = lifetime::mark();
    let focus = app::focus();
    let permission = action == "Allow once";
    let fatal = action == "Close";
    let destructive = matches!(
        action,
        "Discard" | "Discard edit" | "Reload" | "Remove" | "Finish"
    );
    let commit = action == "Commit locally";
    draw::set_font(BOLD, 17);
    let (heading, body) = if heading.contains('\n') || draw::width(heading) > (INNER - 32) as f64 {
        (action, Cow::Owned(format!("{heading}\n\n{text}")))
    } else if initial.is_some() && !text.contains('\n') && draw::width(text) <= (INNER - 32) as f64
    {
        (text, Cow::Borrowed(""))
    } else {
        (heading, Cow::Borrowed(text))
    };
    draw::set_font(BOLD, 13);
    let button_h = (draw::height() + 18).max(36);
    let font = if permission { MONO } else { FONT };
    let fixed = 58
        + 2 * PAD
        + button_h
        + if initial.is_some() {
            if body.is_empty() { 40 } else { 52 }
        } else {
            0
        }
        + if permission { 30 } else { 0 };
    let max = app::first_window().map_or(400, |p| p.h() * 3 / 4 - fixed);
    let body_h = if body.is_empty() {
        0
    } else {
        body_height(&body, INNER - 2 * INSET, font, (max - 2 * INSET).max(80)) + 2 * INSET
    };
    let h = fixed + body_h;
    let mut win = centered(
        if commit {
            "First local commit"
        } else {
            "Zee · Review"
        },
        WIDTH,
        h,
    );
    let icon = if initial.is_some() {
        "Edit"
    } else if commit {
        "Commit all"
    } else if fatal || destructive {
        "Issue"
    } else {
        match action {
            "Switch and send" | "Switch" => "Switch",
            "Push" => "Push",
            "Merge locally" | "Squash merge" => "Merge locally",
            "Comment" => "Chat",
            _ => "Shield",
        }
    };
    icons::icon(
        icon,
        PAD,
        23,
        20,
        if fatal || destructive { ROSE } else { ACCENT },
    );
    label(PAD + 30, 20, INNER - 30, 26, heading, 17, FG, BOLD);
    if !body.is_empty() {
        rect(PAD, 58, INNER, body_h, 6, SIDE);
        let mut words = readonly();
        words.set_text(&body);
        let mut view = display(
            PAD + INSET,
            58 + INSET,
            INNER - 2 * INSET,
            body_h - 2 * INSET,
            words,
            true,
        );
        view.set_text_size(READING);
        view.set_text_font(font);
        view.wrap_mode(fltk::text::WrapMode::AtPixel, INNER - 2 * INSET - 24);
        view.set_color(SIDE);
        view.set_insert_position(0);
    }
    if permission {
        label(
            PAD,
            66 + body_h,
            INNER,
            20,
            "Applies to this request only.",
            13,
            SUB,
            FONT,
        );
    }
    let input = initial.as_deref().map(|initial| {
        let y = 58 + body_h + if body_h == 0 { 0 } else { 10 };
        rect(PAD, y, INNER, 40, 6, TILE);
        let mut outline = lifetime::frame(PAD, y, INNER, 40);
        let mut b = lifetime::input(PAD + 12, y + 5, INNER - 24, 30);
        let field = b.clone();
        outline.draw(move |f| {
            let (x, y, w, h) = (f.x(), f.y(), f.w(), f.h());
            let focused = field.has_focus();
            draw::draw_rbox(x, y, w, h, 6, false, if focused { BLUE } else { LINE });
            draw::draw_rbox(
                x + 1,
                y + 1,
                w - 2,
                h - 2,
                5,
                false,
                if focused { BLUE } else { TILE },
            );
        });
        b.handle(move |_, e| {
            if matches!(e, Event::Focus | Event::Unfocus) {
                outline.redraw();
            }
            false
        });
        b.set_frame(FrameType::FlatBox);
        b.set_color(TILE);
        b.set_text_color(FG);
        b.set_cursor_color(ACCENT);
        b.set_selection_color(HIGHLIGHT);
        b.set_text_size(15);
        b.set_value(initial);
        b.set_position(initial.len() as i32).ok();
        b
    });
    let answer = Rc::new(Cell::new(false));
    let safe = if permission {
        "Deny"
    } else if matches!(action, "Discard" | "Reload") {
        "Keep editing"
    } else {
        "Cancel"
    };
    draw::set_font(BOLD, 13);
    let primary = (draw::width(action).ceil() as i32 + 36).clamp(88, 310);
    let secondary = (draw::width(safe).ceil() as i32 + 36).max(84);
    let right = WIDTH - PAD - primary;
    let copy_button = copy.map(|text| {
        let mut b = button(
            PAD,
            h - PAD - button_h,
            132,
            button_h,
            "Copy reply",
            SOFT,
            FG,
            |_| Ok(()),
        );
        let text = text.to_owned();
        b.set_callback(move |b| {
            app::copy(&text);
            b.set_label("Copied");
        });
        b
    });
    let mut buttons = Vec::new();
    for (x, w, name, yes) in [
        (right - 12 - secondary, secondary, safe, false),
        (right, primary, action, true),
    ] {
        if fatal && !yes {
            continue;
        }
        let (bg, fg) = if !yes || fatal {
            (SOFT, FG)
        } else if destructive {
            (ROSE, ON_ACCENT)
        } else {
            (ACCENT, ON_ACCENT)
        };
        let mut b = button(x, h - PAD - button_h, w, button_h, name, bg, fg, |_| Ok(()));
        let answer = answer.clone();
        let mut target = win.clone();
        b.set_callback(move |_| {
            answer.set(yes);
            target.hide()
        });
        buttons.push(b);
    }
    let accept = answer.clone();
    let field = input.clone();
    let primary = buttons.last().unwrap().clone();
    let cancel = buttons[0].clone();
    let mut held = app::event_key_down(Key::Enter) || app::event_key_down(Key::KPEnter);
    win.handle(move |win, e| {
        let key = app::event_key();
        if e == Event::KeyUp && matches!(key, Key::Enter | Key::KPEnter) {
            held = false;
        }
        if !matches!(e, Event::KeyDown | Event::Shortcut) {
            return false;
        }
        match key {
            Key::Escape => win.hide(),
            Key::Enter | Key::KPEnter => {
                if !app::is_event_command() {
                    if !held
                        && (primary.has_focus() || field.as_ref().is_some_and(|i| i.has_focus()))
                    {
                        accept.set(true);
                        win.hide();
                    } else if let Some(mut b) = copy_button.clone().filter(|b| b.has_focus()) {
                        b.do_callback();
                    } else if cancel.has_focus() {
                        win.hide();
                    }
                }
            }
            _ => return false,
        }
        true
    });
    win.end();
    win.show();
    if let Some(mut b) = input.clone() {
        let _ = b.take_focus();
    } else {
        let _ = buttons[0].take_focus();
    }
    while win.shown() && app::wait() {}
    if let (Some(draft), Some(field)) = (initial, input) {
        *draft = field.value();
    }
    lifetime::retire(mark);
    app::delete_widget(win);
    if let Some(mut widget) = focus {
        let _ = widget.take_focus();
    }
    answer.get()
}

// This is a child of the chat panel, not another event loop: a snapshot
// must never stall the stream or hold up an incoming permission request.
#[derive(Clone, Default)]
pub(super) struct LimitsPopup(Rc<RefCell<Option<fltk::frame::Frame>>>);
impl LimitsPopup {
    pub fn clear(&self) {
        self.0.borrow_mut().take();
    }

    pub fn dismiss(&self, ev: Event) -> bool {
        if !matches!(
            ev,
            Event::Push | Event::KeyDown | Event::Unfocus | Event::Hide
        ) {
            return false;
        }
        let mut popup = self.0.borrow_mut();
        let Some(frame) = popup.as_mut().filter(|f| f.visible_r()) else {
            return false;
        };
        if ev == Event::Push && app::event_inside_widget(frame) {
            return true;
        }
        frame.hide();
        ev == Event::KeyDown && app::event_key() == Key::Escape
    }

    pub fn show(&self, u: &Ui) {
        let Some(anchor) = u.limit_button.as_ref().filter(|b| b.visible_r()) else {
            return;
        };
        let Some(parent) = anchor.parent() else {
            return;
        };
        let (text, note) = u.limits[u.provider as usize].map_or_else(
            || {
                (
                    "Limits unavailable".into(),
                    "No account measurements reported.".into(),
                )
            },
            |(limits, at)| {
                (
                    limits.details(),
                    format!(
                        "Session snapshot · Last change {}s ago",
                        at.elapsed().as_secs()
                    ),
                )
            },
        );
        let width = 360;
        draw::set_font(FONT, 15);
        let line_height = (draw::height() + 4).max(22);
        let height = 84 + text.lines().count() as i32 * line_height;
        let x = (anchor.x() + anchor.w() - width).clamp(0, u.win.w() - width);
        let above = anchor.y() - height - 8;
        let y = if above >= 0 {
            above
        } else {
            anchor.y() + anchor.h() + 8
        };
        let mut popup = self.0.borrow_mut();
        let frame = popup.get_or_insert_with(|| {
            let previous = fltk::group::Group::try_current();
            parent.begin();
            let frame = lifetime::frame(x, y, width, height);
            // end() would leave the main window current and nest the next modal.
            fltk::group::Group::set_current(previous.as_ref());
            frame
        });
        frame.resize(x, y, width, height);
        let name = u.provider.name();
        frame.draw(move |f| {
            let (x, y) = (f.x(), f.y());
            popover(x, y, width, height);
            draw::set_font(BOLD, 15);
            draw::set_draw_color(FG);
            draw::draw_text(name, x + 18, y + 27);
            draw::set_font(FONT, 13);
            draw::set_draw_color(SUB);
            draw::draw_text("CLI account", x + width - 100, y + 27);
            draw::draw_text(&note, x + 18, y + height - 16);
            draw::set_draw_color(LINE);
            draw::draw_line(x + 18, y + 40, x + width - 18, y + 40);
            draw::set_font(FONT, 15);
            draw::set_draw_color(FG);
            for (i, line) in text.lines().enumerate() {
                fitted(line, x + 18, y + 62 + line_height * i as i32, width - 36);
            }
        });
        frame.show();
        frame.redraw();
    }
}
