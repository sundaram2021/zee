//! One keyboard-friendly prompt for the desktop. Ordinary errors stay inline.
use super::*;
use std::{cell::Cell, rc::Rc};
pub fn input(title: &str, initial: &str) -> Option<String> {
    show(title, "Continue", Some(initial))
}
pub fn confirm(title: &str, action: &str) -> bool {
    show(title, action, None).is_some()
}
pub fn error(title: &str) {
    show(title, "Close", None);
}
fn show(title: &str, action: &str, initial: Option<&str>) -> Option<String> {
    let fatal = action == "Close" && initial.is_none();
    let mark = lifetime::mark();
    let rows = title
        .lines()
        .map(|line| line.chars().count() / 48 + 1)
        .sum::<usize>()
        .clamp(1, 9) as i32;
    let body = rows * 24 + 24;
    let h = body + 120 + if initial.is_some() { 58 } else { 0 };
    let mut win = lifetime::modal(0, 0, 532, h)
        .with_label("Zee · Review")
        .center_screen();
    win.set_color(BG);
    win.make_modal(true);
    rect(0, 0, 532, h, 0, LINE);
    rect(1, 1, 530, h - 2, 0, BG);
    icons::icon(
        if initial.is_some() { "Edit" } else { "Shield" },
        24,
        20,
        18,
        ACCENT,
    );
    label(
        52,
        13,
        444,
        32,
        if initial.is_some() {
            "Enter details"
        } else if fatal {
            "Zee could not start"
        } else {
            "Review action"
        },
        16,
        FG,
        BOLD,
    );
    let mut words = readonly();
    words.set_text(title);
    let mut body_view = display(23, 54, 487, body, words, true);
    body_view.set_text_size(14);
    body_view.set_insert_position(0);
    let input = initial.map(|initial| {
        rect(24, 56 + body, 484, 42, 8, LINE);
        rect(25, 57 + body, 482, 40, 7, TILE);
        let mut b = lifetime::input(35, 62 + body, 460, 30);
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
    for (x, w, name, yes) in [(178, 110, "Cancel", false), (298, 210, action, true)] {
        if fatal && !yes {
            continue;
        }
        let mut b = button(
            x,
            h - 57,
            w,
            36,
            name,
            if yes { FG } else { SOFT },
            if yes { BG } else { FG },
            |_| Ok(()),
        );
        let answer = answer.clone();
        let mut target = win.clone();
        b.set_callback(move |_| {
            answer.set(yes);
            target.hide()
        });
    }
    let accept = answer.clone();
    win.handle(move |win, e| {
        if matches!(e, Event::KeyDown | Event::Shortcut)
            && !app::is_event_command()
            && matches!(app::event_key(), Key::Enter | Key::Escape)
        {
            accept.set(app::event_key() == Key::Enter);
            win.hide();
            return true;
        }
        false
    });
    win.end();
    win.show();
    if let Some(mut b) = input.clone() {
        let _ = b.take_focus();
    }
    while win.shown() && app::wait() {}
    let result = answer
        .get()
        .then(|| input.map(|b| b.value()).unwrap_or_default());
    lifetime::retire(mark);
    app::delete_widget(win);
    result
}
