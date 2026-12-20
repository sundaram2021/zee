//! Small vector strokes, cached per colour and size on FLTK's UI thread.
use super::*;
use fltk::image::SvgImage;
use std::{cell::RefCell, collections::HashMap};
type Glyphs = HashMap<(&'static str, u32, i32), SvgImage>;
thread_local! { static GLYPHS:RefCell<Glyphs>=RefCell::new(HashMap::new()); }

fn path(icon: &str) -> &'static str {
    match icon {
        "Copy" => "M9 8h11v13H9z M5 16H3V3h11v2",
        "File" => "M5 2h9l5 5v15H5z M14 2v6h5 M8 13h8M8 17h6",
        "Issue" => "M12 2a10 10 0 100 20 10 10 0 100-20 M12 10a2 2 0 100 4 2 2 0 100-4",
        "Chat" => "M4 4h16a2 2 0 012 2v10a2 2 0 01-2 2H9l-6 4V6a2 2 0 012-2z M7 9h10M7 13h6",
        "Code" => "M7 6l-6 6 6 6m10-12 6 6-6 6M14 3l-4 18",
        "Changes" => {
            "M6 6v12m0-6c0-5 12 1 12-6M6 2a2 2 0 100 4 2 2 0 100-4M6 18a2 2 0 100 4 2 2 0 100-4M18 2a2 2 0 100 4 2 2 0 100-4"
        }
        "GitHub" => {
            "M9 21c-5 1-5-3-7-3m13 4v-4a4 4 0 00-1-3c4-.4 7-1.8 7-6 0-1.5-.5-2.8-1.6-3.8.2-1 .2-2.1-.2-3.2-1.6.2-2.9.8-4 1.5a15 15 0 00-7 0C7 2.8 5.8 2.2 4.3 2a6 6 0 00-.2 3.3A5 5 0 002.5 9c0 4.3 3.1 5.6 7 6a4 4 0 00-1 3v4"
        }
        "Settings" => {
            "M3 6h4m4 0h10M3 18h10m4 0h4M9 3a3 3 0 100 6 3 3 0 100-6M15 15a3 3 0 100 6 3 3 0 100-6"
        }
        "OpenAI Codex" => {
            "M5 4h14a3 3 0 013 3v10a3 3 0 01-3 3H5a3 3 0 01-3-3V7a3 3 0 013-3z M6 9l3 3-3 3m6 0h6"
        }
        "Claude Code" => {
            "M12 2v20M2 12h20M5 5l14 14m0-14L5 19M8 3l8 18M3 8l18 8M3 16l18-8M8 21l8-18"
        }
        "OpenCode" => "M4 3h16v18H4z M9 8h6v8H9z M9 12h6",
        "Antigravity" => "M2 18C8 16 6 4 12 4s4 12 10 14M7 18q5-6 10 0",
        "New chat" => "M5 12h14M12 5v14",
        "Project" => "M2 7a2 2 0 012-2h5l3 3h8a2 2 0 012 2v8a2 2 0 01-2 2H4a2 2 0 01-2-2z",
        "Archive" => "M3 4h18v4H3zM5 8v12h14V8m-9 4h4",
        "Pin notes" => "M15 3l6 6-3 1-4 5v4l-9-9h4l5-4zM9 15l-6 6",
        "Finish" => "M4 12l5 5L20 6",
        "Send" => "M12 20V4m-7 7 7-7 7 7",
        "Stop" => "M6 6h12v12H6z",
        "System" => "M2 4h20v13H2zM12 17v4m-5 0h10",
        "Light" => {
            "M12 7a5 5 0 100 10 5 5 0 100-10M12 1v2m0 18v2M1 12h2m18 0h2M4 4l2 2m12 12 2 2M4 20l2-2M18 6l2-2"
        }
        "Dark" => "M21 14A10 10 0 0110 3a9 9 0 1011 11",
        "Next" => "M4 12h16m-6-6 6 6-6 6",
        "Back" => "M20 12H4m6-6-6 6 6 6",
        "Reload" => "M21 11A9 9 0 104 17m13-6h4V6m-8 9h6m-3-3v6",
        "Refresh" => "M20 11a8 8 0 10-2 7m-3-7h5V6",
        "Find" => "M10 3a7 7 0 100 14 7 7 0 100-14m5 12 6 6",
        "Save" => "M4 3h12l4 4v14H4zM8 3v6h8V3M8 21v-7h8v7",
        "Commit all" => "M7 12H2m20 0h-5M12 7a5 5 0 100 10 5 5 0 100-10",
        "Push" => "M12 16V3m-6 6 6-6 6 6M4 16v5h16v-5",
        "Open pull request" => {
            "M5 7v10M5 3a2 2 0 100 4 2 2 0 100-4M5 17a2 2 0 100 4 2 2 0 100-4M19 17a2 2 0 100 4 2 2 0 100-4m0 0V9q0-4-4-4h-3m3-3-3 3 3 3"
        }
        "Merge locally" => {
            "M6 6v12m0-10c0 6 12 2 12 10M6 2a2 2 0 100 4 2 2 0 100-4M6 18a2 2 0 100 4 2 2 0 100-4M18 18a2 2 0 100 4 2 2 0 100-4"
        }
        "Label" => "M3 3h9l9 9-9 9-9-9zM8 7a1 1 0 100 2 1 1 0 100-2",
        "Shield" => "M12 2L3 6v6q0 6 9 10 9-4 9-10V6zM8 12l3 3 5-6",
        "Map" => "M3 5l6-2 6 2 6-2v16l-6 2-6-2-6 2zM9 3v16M15 5v16",
        "Bug" => {
            "M7 9h10v7a5 5 0 01-10 0z M9 9V6a3 3 0 016 0v3m-8 3L3 9m4 7H2m15-4 4-3m-4 7h5M12 13v8"
        }
        "Link" => "M10 14l4-4M8 10l-3 3a4 4 0 006 6l3-3M10 8l3-3a4 4 0 016 6l-3 3",
        "Up" => "M5 15l7-7 7 7",
        "Down" => "M5 9l7 7 7-7",
        "Thinking" => "M10 3Q10 12 2 12Q10 12 10 21Q10 12 18 12Q10 12 10 3ZM19 2V8M16 5H22",
        "Edit" => "M4 16L16 4Q18 2 20 4Q22 6 20 8L8 20L3 21ZM14 6L18 10M13 21H21",
        "Globe" => "M12 2a10 10 0 100 20a10 10 0 100-20M2 12h20M12 2q-9 10 0 20q9-10 0-20",
        "Test" => "M8 3h8M10 3v7l-6 9q-1 2 2 2h12q3 0 2-2l-6-9V3M7 15h10",
        "Dot" => "M12 9a3 3 0 100 6 3 3 0 100-6",
        _ => "M5 12h14",
    }
}
pub fn draw(name: &'static str, x: i32, y: i32, size: i32, color: Color) {
    image(name, size, color).draw(x, y, size, size);
}
// HoldBrowser borrows its icon. Keep a reference in GLYPHS for the UI lifetime.
pub fn image(name: &'static str, size: i32, color: Color) -> SvgImage {
    let (r, g, b) = color.to_rgb();
    GLYPHS.with(|cache|{
        let mut map=cache.borrow_mut();
        let key=(name,Color::from_rgb(r,g,b).bits(),size);
        let image=map.entry(key).or_insert_with(||{
            let svg=format!(r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" width="{size}" height="{size}"><path fill="none" stroke="#{r:02x}{g:02x}{b:02x}" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round" d="{}"/></svg>"##,path(name));
            SvgImage::from_data(&svg).expect("internal SVG icon")
        });
        image.clone()
    })
}
pub fn icon(name: &'static str, x: i32, y: i32, size: i32, color: Color) {
    let mut frame = lifetime::frame(x, y, size, size);
    frame.draw(move |f| draw(name, f.x(), f.y(), size, color));
}
