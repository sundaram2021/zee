#![allow(clippy::too_many_arguments)]
use super::*;
use fltk::{
    button::Button,
    draw,
    frame::Frame,
    text::{StyleTableEntry, TextDisplay, WrapMode},
};
pub const BG: Color = Color::from_hex(0x16181c);
pub const SIDE: Color = Color::from_hex(0x101215);
pub const TILE: Color = Color::from_hex(0x202328);
pub const SOFT: Color = Color::from_hex(0x2a2e34);
pub const LINE: Color = Color::from_hex(0x34383e);
pub const FG: Color = Color::from_hex(0xf4f2ec);
pub const SUB: Color = Color::from_hex(0xa5abb6);
pub const PEACH: Color = Color::from_hex(0xff9a5c);
pub const MINT: Color = Color::from_hex(0x8adbb5);
pub const BLUE: Color = Color::from_hex(0x99baff);
pub const ROSE: Color = Color::from_hex(0xff918d);
pub const BOLD: Font = Font::HelveticaBold;
pub const FONT: Font = Font::Helvetica;
pub const MONO: Font = Font::Courier;
pub fn ask(label: &str, initial: &str) -> Option<String> {
    dialog::input_default(label, initial)
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}
pub fn confirm(text: &str, ok: &str) -> bool {
    dialog::choice2_default(text, "Cancel", ok, "") == Some(1)
}
pub fn rect(x: i32, y: i32, w: i32, h: i32, r: i32, c: Color) {
    let mut f = Frame::new(x, y, w, h, None);
    f.draw(move |b| draw::draw_rbox(b.x(), b.y(), b.w(), b.h(), r, true, c));
}
pub fn label(x: i32, y: i32, w: i32, h: i32, text: &str, size: i32, color: Color, font: Font) {
    let mut f = Frame::new(x, y, w, h, None);
    let s = text.replace(['\n', '\r', '\0'], " ");
    f.draw(move |b| {
        draw::set_font(font, size);
        draw::set_draw_color(color);
        draw::push_clip(b.x(), b.y(), b.w(), b.h());
        draw::draw_text(
            &s,
            b.x(),
            b.y() + (b.h() + draw::height()) / 2 - draw::descent(),
        );
        draw::pop_clip();
    });
}
pub fn logo(x: i32, y: i32, size: i32) {
    let mut f = Frame::new(x, y, size, size, None);
    let mut img =
        fltk::image::PngImage::from_data(include_bytes!("../../assets/128x128.png")).unwrap();
    img.scale(size, size, true, true);
    f.set_image(Some(img));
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
    let mut b = Button::new(x, y, w, h, None);
    b.set_label(text);
    b.set_frame(FrameType::FlatBox);
    b.set_color(bg);
    b.draw(move |b| {
        let over = app::belowmouse::<fltk::widget::Widget>()
            .is_some_and(|widget| widget.as_widget_ptr() == b.as_widget_ptr());
        let fill = if b.value() {
            Color::color_average(bg, SIDE, 0.7)
        } else if over {
            Color::color_average(bg, FG, 0.92)
        } else {
            bg
        };
        draw::draw_rbox(b.x(), b.y(), b.w(), b.h(), 7, true, fill);
        if b.has_focus() {
            draw::draw_rbox(b.x(), b.y(), b.w(), b.h(), 7, false, PEACH);
        }
        draw::set_font(BOLD, 13);
        draw::set_draw_color(fg);
        let txt = b.label();
        draw::push_clip(b.x() + 4, b.y(), b.w() - 8, b.h());
        draw::draw_text(
            &txt,
            b.x() + ((b.w() - draw::width(&txt) as i32) / 2).max(7),
            b.y() + (b.h() + draw::height()) / 2 - draw::descent(),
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
pub fn style(color: Color, font: Font, size: i32) -> StyleTableEntry {
    StyleTableEntry { color, font, size }
}
pub fn display(x: i32, y: i32, w: i32, h: i32, buf: TextBuffer, wrap: bool) -> TextDisplay {
    let mut d = TextDisplay::new(x, y, w, h, None);
    d.set_frame(FrameType::FlatBox);
    d.set_color(BG);
    d.set_text_color(FG);
    d.set_text_font(if wrap { FONT } else { MONO });
    d.set_text_size(15);
    d.set_selection_color(Color::from_hex(0x62432e));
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
pub fn syntax(code: &str) -> String {
    let mut marks = vec![b'A'; code.len()];
    let mut offset = 0;
    for line in code.split_inclusive('\n') {
        let bytes = line.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            let start = i;
            let ch = bytes[i];
            i += 1;
            let color = if ch == b'#' || (ch == b'/' && bytes.get(i) == Some(&b'/')) {
                i = bytes.len();
                b'D'
            } else if ch == b'"' || ch == b'\'' || ch == b'\x60' {
                while i < bytes.len() {
                    let b = bytes[i];
                    i += 1;
                    if b == ch {
                        break;
                    }
                    if b == b'\\' && i < bytes.len() {
                        i += 1
                    }
                }
                b'C'
            } else if ch.is_ascii_alphanumeric() || ch == b'_' {
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1
                }
                match &line[start..i] {
                    "fn" | "return" | "const" | "let" | "var" | "mut" | "if" | "else" | "match"
                    | "for" | "while" | "loop" | "as" | "impl" | "use" | "import" | "package"
                    | "func" | "type" | "pub" | "mod" | "struct" | "enum" | "class" | "def"
                    | "function" | "export" | "from" | "async" | "await" | "in" | "true"
                    | "false" | "nil" | "null" => b'B',
                    _ if ch.is_ascii_digit() || bytes.get(i) == Some(&b'(') => b'E',
                    _ => b'A',
                }
            } else {
                b'A'
            };
            marks[offset + start..offset + i].fill(color);
        }
        offset += bytes.len();
    }
    String::from_utf8(marks).unwrap()
}
