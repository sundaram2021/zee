#![allow(clippy::too_many_arguments)]
use super::*;
use fltk::{
    button::Button,
    draw,
    text::{TextDisplay, WrapMode},
};
pub const BG: Color = Color::from_rgbi(16);
pub const SIDE: Color = Color::from_rgbi(17);
pub const TILE: Color = Color::from_rgbi(18);
pub const SOFT: Color = Color::from_rgbi(19);
pub const LINE: Color = Color::from_rgbi(20);
pub const FG: Color = Color::from_rgbi(21);
pub const SUB: Color = Color::from_rgbi(22);
pub const ACCENT: Color = Color::from_rgbi(23);
pub const MINT: Color = Color::from_rgbi(24);
pub const BLUE: Color = Color::from_rgbi(25);
pub const ROSE: Color = Color::from_rgbi(26);
pub const TINT: Color = Color::from_rgbi(27);
pub const ON_ACCENT: Color = Color::from_rgbi(28);
pub const HIGHLIGHT: Color = Color::from_rgbi(29);
pub const BOLD: Font = Font::HelveticaBold;
pub const FONT: Font = Font::Helvetica;
pub const MONO: Font = Font::Courier;
pub fn ask(label: &str, initial: &str) -> Option<String> {
    sheet::input(label, initial)
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}
pub fn confirm(text: &str, ok: &str) -> bool {
    sheet::confirm(text, ok)
}
pub fn rect(x: i32, y: i32, w: i32, h: i32, r: i32, c: Color) {
    let mut f = lifetime::frame(x, y, w, h);
    f.draw(move |b| draw::draw_rbox(b.x(), b.y(), b.w(), b.h(), r, true, c));
}
#[cfg(target_os = "linux")]
unsafe extern "C" {
    fn zee_runs(s: *const u8, len: i32, x: i32, y: i32, paint: bool) -> f64;
}
pub(super) fn run_width(s: &str) -> f64 {
    #[cfg(target_os = "linux")]
    if !s.is_ascii() {
        // SAFETY: borrowed UTF-8, used synchronously by FLTK on the UI thread.
        return unsafe { zee_runs(s.as_ptr(), s.len() as i32, 0, 0, false) };
    }
    draw::width(s)
}
pub(super) fn draw_runs(s: &str, x: i32, y: i32) {
    #[cfg(target_os = "linux")]
    if !s.is_ascii() {
        // SAFETY: same borrowed slice and UI-thread lifetime as run_width.
        unsafe { zee_runs(s.as_ptr(), s.len() as i32, x, y, true) };
        return;
    }
    draw::draw_text(s, x, y);
}
pub fn fitted(text: &str, x: i32, y: i32, w: i32) {
    if run_width(text) <= f64::from(w) {
        draw_runs(text, x, y);
    } else {
        let mut limit = text.floor_char_boundary(text.len().min(w.max(0) as usize));
        while limit > 0 && run_width(&text[..limit]) + run_width("…") > w as f64 {
            limit = text.floor_char_boundary(limit - 1);
        }
        draw_runs(&format!("{}…", &text[..limit]), x, y);
    }
}
pub fn label(
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    text: &str,
    size: i32,
    color: Color,
    font: Font,
) -> fltk::frame::Frame {
    let mut f = lifetime::frame(x, y, w, h);
    let s = text.replace(['\n', '\r', '\0'], " ");
    f.draw(move |b| {
        draw::set_font(font, size);
        draw::set_draw_color(color);
        draw::push_clip(b.x(), b.y(), b.w(), b.h());
        fitted(
            &s,
            b.x(),
            b.y() + (b.h() + draw::height()) / 2 - draw::descent(),
            b.w(),
        );
        draw::pop_clip();
    });
    f
}
pub(super) fn logo_image() -> fltk::image::RgbImage {
    // SAFETY: the immutable pixels have static lifetime. Each image has its
    // own scaling state; FLTK borrows the data without taking ownership.
    unsafe { fltk::image::RgbImage::from_data(logo_pixels::LOGO_RGBA, 128, 128, ColorDepth::Rgba8) }
        .unwrap()
}

pub fn logo(x: i32, y: i32, size: i32) {
    thread_local! {
        static LOGO: std::cell::RefCell<fltk::image::RgbImage> = std::cell::RefCell::new(logo_image());
    }
    let mut f = lifetime::frame(x, y, size, size);
    f.draw(move |b| {
        LOGO.with_borrow_mut(|img| {
            img.scale(size, size, true, true);
            img.draw(b.x(), b.y(), size, size);
        })
    });
}
pub fn button(
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    text: &str,
    bg: Color,
    fg: Color,
    action: impl Fn(&mut Ui) -> Result<()> + Clone + Send + Sync + 'static,
) -> Button {
    action_button(x, y, w, h, text, bg, fg, false, None, action)
}

pub fn icon_button(
    x: i32,
    y: i32,
    size: i32,
    icon: &'static str,
    tooltip: &str,
    bg: Color,
    fg: Color,
    action: impl Fn(&mut Ui) -> Result<()> + Clone + Send + Sync + 'static,
) -> Button {
    let mut b = action_button(x, y, size, size, tooltip, bg, fg, false, Some(icon), action);
    b.set_tooltip(tooltip);
    b
}

pub fn disclosure(
    x: i32,
    y: i32,
    w: i32,
    text: &str,
    bg: Color,
    fg: Color,
    action: impl Fn(&mut Ui) -> Result<()> + Clone + Send + Sync + 'static,
) -> Button {
    action_button(x, y, w, 28, text, bg, fg, true, None, action)
}

pub fn dropdown(
    x: i32,
    y: i32,
    w: i32,
    text: &str,
    fg: Color,
    action: impl Fn(&mut Ui) -> Result<()> + Clone + Send + Sync + 'static,
) -> Button {
    action_button(x, y, w, 28, text, SOFT, fg, true, None, action)
}

fn action_button(
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    text: &str,
    bg: Color,
    fg: Color,
    dropdown: bool,
    icon: Option<&'static str>,
    action: impl Fn(&mut Ui) -> Result<()> + Clone + Send + Sync + 'static,
) -> Button {
    let mark = match text {
        _ if dropdown && bg != SOFT => None,
        "New chat" | "New project" => Some("New chat"),
        "Clone GitHub" => Some("GitHub"),
        "Open folder" => Some("Project"),
        "Settings" => Some("Settings"),
        "Switch" | "Switch and send" => Some("Switch"),
        _ if text
            .split_once(" · ")
            .is_some_and(|(name, _)| ALL.iter().any(|p| p.name() == name)) =>
        {
            Some("Limits")
        }
        "Project" => Some("Project"),
        "Refresh" => Some("Refresh"),
        "Pin notes" => Some("Pin notes"),
        "Finish" => Some("Finish"),
        "Send" => Some("Send"),
        "Stop" => Some("Stop"),
        "Open workspace" => Some("Next"),
        "OpenAI Codex" => Some("OpenAI Codex"),
        "Claude Code" => Some("Claude Code"),
        "OpenCode" => Some("OpenCode"),
        "Antigravity" => Some("Antigravity"),
        "Commit all" => Some("Commit all"),
        "Push" => Some("Push"),
        "Open pull request" => Some("Open pull request"),
        "Merge locally" | "Squash & merge" => Some("Merge locally"),
        "Back" => Some("Back"),
        "Comment" => Some("Chat"),
        "Label" => Some("Label"),
        "Open file" | "Commands" | "Find chat" => Some("Find"),
        "Save" => Some("Save"),
        "Choose folder" => Some("Project"),
        "New issue" => Some("New chat"),
        "Active" => Some("Chat"),
        "Archive" => Some("Archive"),
        _ => None,
    };
    let mut b = lifetime::button(x, y, w, h);
    b.set_label(text);
    b.set_frame(FrameType::NoBox);
    b.set_color(bg);
    b.super_draw(false);
    b.draw(move |b| {
        let (fg, bg) = if mark == Some("Send") && !b.active() {
            (SUB, SOFT)
        } else {
            (fg, bg)
        };
        let fg = if b.active() {
            fg
        } else {
            Color::color_average(fg, bg, 0.72)
        };
        let over = b.active()
            && app::belowmouse::<fltk::widget::Widget>()
                .is_some_and(|widget| widget.as_widget_ptr() == b.as_widget_ptr());
        let fill = if b.value() {
            Color::color_average(bg, SIDE, 0.7)
        } else if over {
            Color::color_average(bg, FG, 0.92)
        } else {
            bg
        };
        draw::draw_rbox(b.x(), b.y(), b.w(), b.h(), 6, true, fill);
        if bg == TILE && mark.is_none() && icon.is_none() {
            draw::draw_rbox(b.x(), b.y(), b.w(), b.h(), 6, false, LINE);
        }
        if b.has_focus() {
            draw::draw_rbox(b.x(), b.y(), b.w(), b.h(), 6, false, BLUE);
            draw::draw_rbox(b.x() + 1, b.y() + 1, b.w() - 2, b.h() - 2, 5, false, BLUE);
        }
        if let Some(icon) = icon {
            icons::draw(
                icon,
                b.x() + (b.w() - 16) / 2,
                b.y() + (b.h() - 16) / 2,
                16,
                fg,
            );
            return;
        }
        draw::set_font(if fg == SUB { FONT } else { BOLD }, 13);
        draw::set_draw_color(fg);
        let txt = b.label();
        draw::push_clip(b.x() + 4, b.y(), b.w() - 8, b.h());
        let tw = run_width(&txt).ceil() as i32;
        let ink = mark.filter(|_| tw + 27 <= b.w());
        let extra = if ink.is_some() { 22 } else { 0 };
        let trailing = if dropdown { 20 } else { 0 };
        let xx = b.x()
            + if dropdown && bg != SOFT {
                8
            } else {
                ((b.w() - tw - extra - trailing) / 2).max(3)
            };
        if dropdown {
            let cx = b.x() + b.w() - 14;
            let cy = b.y() + b.h() / 2;
            draw::draw_line(cx - 4, cy - 2, cx, cy + 2);
            draw::draw_line(cx, cy + 2, cx + 4, cy - 2);
        }
        if let Some(name) = ink {
            icons::draw(name, xx, b.y() + (b.h() - 16) / 2, 16, fg);
        }
        fitted(
            &txt,
            xx + extra,
            b.y() + (b.h() + draw::height()) / 2 - draw::descent(),
            b.x() + b.w() - xx - extra - trailing - 4,
        );
        draw::pop_clip();
    });
    b.handle(|b, ev| {
        if matches!(ev, Event::Enter | Event::Leave) {
            b.redraw();
        }
        false
    });
    b.set_callback(move |_| post(action.clone()));
    b
}
pub fn display(x: i32, y: i32, w: i32, h: i32, buf: TextBuffer, wrap: bool) -> TextDisplay {
    let mut d = lifetime::display(x, y, w, h);
    d.set_frame(FrameType::FlatBox);
    d.set_color(BG);
    d.set_text_color(FG);
    d.set_text_font(if wrap { FONT } else { MONO });
    d.set_text_size(15);
    d.set_selection_color(HIGHLIGHT);
    d.set_buffer(buf);
    if wrap {
        d.wrap_mode(WrapMode::AtBounds, 0);
    }
    d
}
pub fn open_url(url: &str) -> Result<()> {
    ensure!(
        url.starts_with("https://"),
        "Only HTTPS links are supported"
    );
    #[cfg(target_os = "linux")]
    let name = "xdg-open";
    #[cfg(target_os = "macos")]
    let name = "open";
    #[cfg(windows)]
    let name = "explorer.exe";
    std::process::Command::new(name).arg(url).spawn()?;
    Ok(())
}
