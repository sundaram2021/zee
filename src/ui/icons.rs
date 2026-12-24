//! Small vector strokes, cached per colour and size on FLTK's UI thread.
use super::*;
use fltk::image::SvgImage;
use std::{cell::RefCell, collections::HashMap};
type Glyphs = HashMap<(&'static str, u32, i32, usize), SvgImage>;
thread_local! { static GLYPHS:RefCell<Glyphs>=RefCell::new(HashMap::new()); }

use Motion::*;
enum Motion {
    Still,
    Rail(&'static str),
    Rise(&'static str),
    Pulse(&'static str),
    Trace,
}

// The shell stays still. Only the second stroke group moves on the 20-unit grid.
fn mark(name: &str) -> Option<(&'static str, Motion)> {
    Some(match name {
        "Preparing" => ("M2 6V4H8L10 6H18V16H2Z", Rail("M5 11H9M7 9V13")),
        "Connecting" => (
            "M6 4H4L2 6V14L4 16H6M14 4H16L18 6V14L16 16H14",
            Rail("M6 10H10M8 8L10 10L8 12"),
        ),
        "Waiting" => ("M3 5H17M3 15H17", Rail("M5 8H11L5 12H11")),
        "Thinking" => (
            "M8 3L10 8L15 10L10 12L8 17L6 12L2 10L6 8Z",
            Pulse("M15 2V6M13 4H17M15 14L17 16"),
        ),
        "Searching" => (
            "M2.5 8a5.5 5.5 0 1 0 11 0a5.5 5.5 0 1 0-11 0M12 12L17 17",
            Rise("M5 6H11"),
        ),
        "Reading" => ("M4 2H12L16 6V18H4ZM12 2V6H16", Rise("M7 9H13")),
        "Test" => (
            "M7 2H13M8 2V8L3 16L4 18H16L17 16L12 8V2",
            Pulse("M6 13H14M10 10V10.5"),
        ),
        "Running" => ("M2 5L4 3H18V15L16 17H2ZM5 7L8 10L5 13", Pulse("M11 13H15")),
        "Writing" => ("M3 5H16M3 10H12M3 15H8", Rail("M11 13V17")),
        "Edit" => ("M3 14L14 3L17 6L6 17H3ZM11 6L14 9", Trace),
        "Syncing" => ("M3 8L6 5H17L14 2M17 12L14 15H3L6 18", Rail("M6 10H10")),
        "Finish" => ("M3 10L8 15L17 5", Still),
        "Stop" => ("M4 6L6 4H16V14L14 16H4Z", Still),
        "Failed" => ("M6 2H14L18 6V14L14 18H6L2 14V6ZM10 6V11M10 14V14.2", Still),
        "Shield" => (
            "M10 2L17 5V10Q17 15 10 18Q3 15 3 10V5ZM7 10L9 12L13 8",
            Still,
        ),
        "Switch" => ("M3 4H13L16 7L13 10M16 7H7M17 16H7L4 13L7 10M4 13H12", Still),
        "Limits" => (
            "M3 15A8 8 0 1 1 17 15M10 12L14 8M5 10H6M10 5V6M9 12a1 1 0 1 0 2 0a1 1 0 1 0-2 0",
            Still,
        ),
        "Settings" => (
            "M2 6H5M9 6H18M2 14H11M15 14H18M5 6a2 2 0 1 0 4 0a2 2 0 1 0-4 0M11 14a2 2 0 1 0 4 0a2 2 0 1 0-4 0",
            Still,
        ),
        "Chat" => ("M2 5L4 3H18V13L16 15H8L4 18V15H2ZM6 7H14M6 11H11", Still),
        _ => return None,
    })
}

pub fn phase(name: &str, elapsed: Duration) -> usize {
    let frame = (elapsed.as_millis() / 200 % 6) as usize;
    match mark(name) {
        None | Some((_, Still)) => 0,
        Some((_, Trace)) => frame.min(2),
        _ => [0, 1, 2, 2, 1, 0][frame],
    }
}

fn vector(name: &str, size: i32, color: Color, phase: usize) -> SvgImage {
    let (r, g, b) = color.to_rgb();
    let (grid, stroke, shell, detail) = if let Some((shell, motion)) = mark(name) {
        let offset = phase * 2;
        let detail = match motion {
            Still => String::new(),
            Rail(d) => format!(r#"<path transform="translate({offset} 0)" d="{d}"/>"#),
            Rise(d) => format!(r#"<path transform="translate(0 {offset})" d="{d}"/>"#),
            Pulse(d) => format!(
                r#"<path stroke-opacity="{}" d="{d}"/>"#,
                [1., 0.72, 0.42][phase]
            ),
            Trace => format!(r#"<path d="M9 17H{}"/>"#, [11, 15, 17][phase]),
        };
        (20, if size == 16 { 1.875 } else { 1.6 }, shell, detail)
    } else {
        (24, 1.85, path(name), String::new())
    };
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {grid} {grid}" width="{size}" height="{size}"><g fill="none" stroke="#{r:02x}{g:02x}{b:02x}" stroke-width="{stroke}" stroke-linecap="round" stroke-linejoin="round"><path d="{shell}"/>{detail}</g></svg>"##
    );
    SvgImage::from_data(&svg).expect("internal SVG icon")
}

fn path(icon: &str) -> &'static str {
    match icon {
        "Hide sidebar" => {
            "M4 3H20Q22 3 22 5V19Q22 21 20 21H4Q2 21 2 19V5Q2 3 4 3ZM9 3V21M17 9L14 12L17 15"
        }
        "Show sidebar" => {
            "M4 3H20Q22 3 22 5V19Q22 21 20 21H4Q2 21 2 19V5Q2 3 4 3ZM9 3V21M14 9L17 12L14 15"
        }
        "Copy" => "M9 8h11v13H9z M5 16H3V3h11v2",
        "File" => "M5 2h9l5 5v15H5z M14 2v6h5 M8 13h8M8 17h6",
        "Issue" => "M12 2a10 10 0 100 20 10 10 0 100-20 M12 10a2 2 0 100 4 2 2 0 100-4",
        "Code" => "M7 6l-6 6 6 6m10-12 6 6-6 6M14 3l-4 18",
        "Changes" => {
            "M6 6v12m0-6c0-5 12 1 12-6M6 2a2 2 0 100 4 2 2 0 100-4M6 18a2 2 0 100 4 2 2 0 100-4M18 2a2 2 0 100 4 2 2 0 100-4"
        }
        "GitHub" => {
            "M9 21c-5 1-5-3-7-3m13 4v-4a4 4 0 00-1-3c4-.4 7-1.8 7-6 0-1.5-.5-2.8-1.6-3.8.2-1 .2-2.1-.2-3.2-1.6.2-2.9.8-4 1.5a15 15 0 00-7 0C7 2.8 5.8 2.2 4.3 2a6 6 0 00-.2 3.3A5 5 0 002.5 9c0 4.3 3.1 5.6 7 6a4 4 0 00-1 3v4"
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
        "Send" => "M12 20V4m-7 7 7-7 7 7",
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
        "Map" => "M3 5l6-2 6 2 6-2v16l-6 2-6-2-6 2zM9 3v16M15 5v16",
        "Bug" => {
            "M7 9h10v7a5 5 0 01-10 0z M9 9V6a3 3 0 016 0v3m-8 3L3 9m4 7H2m15-4 4-3m-4 7h5M12 13v8"
        }
        "Link" => "M10 14l4-4M8 10l-3 3a4 4 0 006 6l3-3M10 8l3-3a4 4 0 016 6l-3 3",
        "New file" => "M5 2h9l5 5v15H5z M14 2v6h5 M9 14h6m-3-3v6",
        "New folder" => {
            "M2 7a2 2 0 012-2h5l3 3h8a2 2 0 012 2v8a2 2 0 01-2 2H4a2 2 0 01-2-2z M9 14h6m-3-3v6"
        }
        "Parent" => "M12 20V4m-7 7 7-7 7 7",
        "File actions" => "M5 12h.1M12 12h.1M19 12h.1",
        "Tree file" => "M7 5h6l4 4v10H7z M13 5v4h4 M10 13h4M10 16h3",
        "Tree folder" => "M5 8a1 1 0 011-1h4l2 2h6a1 1 0 011 1v7H5z",
        "Up" => "M5 15l7-7 7 7",
        "Down" => "M5 9l7 7 7-7",
        "Globe" => "M12 2a10 10 0 100 20a10 10 0 100-20M2 12h20M12 2q-9 10 0 20q9-10 0-20",
        "Dot" => "M12 9a3 3 0 100 6 3 3 0 100-6",
        _ => "M5 12h14",
    }
}
pub fn draw(name: &'static str, x: i32, y: i32, size: i32, color: Color) {
    image(name, size, color).draw(x, y, size, size);
}
// HoldBrowser borrows its icon. Keep a reference in GLYPHS for the UI lifetime.
pub fn image(name: &'static str, size: i32, color: Color) -> SvgImage {
    cached(name, size, color, 0)
}
pub fn draw_live(name: &'static str, x: i32, y: i32, phase: usize) {
    cached(name, 16, ACCENT, phase).draw(x, y, 16, 16);
}
fn cached(name: &'static str, size: i32, color: Color, phase: usize) -> SvgImage {
    let (r, g, b) = color.to_rgb();
    GLYPHS.with(|cache| {
        let key = (name, Color::from_rgb(r, g, b).bits(), size, phase);
        cache
            .borrow_mut()
            .entry(key)
            .or_insert_with(|| vector(name, size, color, phase))
            .clone()
    })
}
pub fn icon(name: &'static str, x: i32, y: i32, size: i32, color: Color) {
    let mut frame = lifetime::frame(x, y, size, size);
    frame.draw(move |f| draw(name, f.x(), f.y(), size, color));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_live_marks_change_phase() {
        let cycle = |name| {
            std::array::from_fn::<_, 7, _>(|i| phase(name, Duration::from_millis(i as u64 * 200)))
        };
        for name in [
            "Preparing",
            "Connecting",
            "Waiting",
            "Thinking",
            "Searching",
            "Reading",
            "Test",
            "Running",
            "Writing",
            "Syncing",
        ] {
            assert_eq!(cycle(name), [0, 1, 2, 2, 1, 0, 0], "{name}");
        }
        assert_eq!(cycle("Edit"), [0, 1, 2, 2, 2, 2, 0]);
        for name in [
            "Finish", "Stop", "Failed", "Shield", "Switch", "Limits", "Settings", "Chat",
        ] {
            assert!(matches!(mark(name), Some((_, Still))));
            assert_eq!(cycle(name), [0; 7], "{name}");
        }
    }
}
