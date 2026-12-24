use fltk::{
    browser::HoldBrowser,
    prelude::*,
    text::{PositionType, TextBuffer, TextEditor},
};
use std::path::PathBuf;
#[derive(Default)]
pub(super) struct Editor {
    pub(super) rel: PathBuf,
    pub(super) dir: PathBuf,
    pub(super) original: Option<String>,
    pub(super) buf: TextBuffer,
    pub(super) style: TextBuffer,
    pub(super) widget: Option<TextEditor>,
    pub(super) files: Option<HoldBrowser>,
    pub(super) files_scroll: i32,
    view: (i32, i32, i32),
    pub(super) query: Option<String>,
    pub(super) problem: Option<String>,
    pub(super) conflict: bool,
    pub(super) disk: Option<TextBuffer>,
    pub(super) marker: Option<fltk::frame::Frame>,
    marker_state: std::rc::Rc<std::cell::Cell<Option<bool>>>,
}
// FLTK gives each display a reference to its backing buffer. Keep one buffer
// per role for the window lifetime, including across tab and file changes.
pub(super) fn read_range(buf: &TextBuffer, start: i32, end: i32) -> String {
    let bytes: Vec<_> = (start..end).map(|n| buf.byte_at(n)).collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

pub(super) fn readonly() -> TextBuffer {
    let mut b = TextBuffer::default();
    b.can_undo(false);
    b
}

impl Editor {
    pub(super) fn remember_view(&mut self) {
        self.marker = None;
        if let Some(files) = self.files.take() {
            self.files_scroll = files.position();
        }
        if let Some(ed) = self.widget.take() {
            // FLTK's flat text display has a three-pixel margin after the gutter.
            let left = ed.x() + ed.linenumber_width() + 3;
            let first = ed
                .xy_to_position(left, ed.y() + 3, PositionType::Cursor)
                .max(0);
            let start = ed.line_start(first);
            let (x, y) = ed.position_to_xy(start);
            let offset = if y == 0 { 0 } else { (left - x).max(0) };
            self.view = (
                ed.insert_position(),
                1 + ed.count_lines(0, start, true),
                offset,
            );
        }
    }
    pub(super) fn viewport(&self) -> (i32, i32, i32) {
        let (cursor, top, offset) = self.view;
        (cursor.min(self.buf.length()), top.max(1), offset)
    }
    pub(super) fn reveal(&mut self, cursor: i32) {
        let line = 1 + self.buf.count_lines(0, cursor);
        self.view = (cursor, (line - 3).max(1), 0);
    }
    pub(super) fn reset_view(&mut self) {
        self.widget = None;
        self.view = Default::default();
        self.query = None;
        self.problem = None;
        self.conflict = false;
        self.disk = None;
    }
    pub(super) fn change_dir(&mut self, dir: PathBuf) {
        self.dir = dir;
        self.files = None;
        self.files_scroll = 0;
    }
    pub(super) fn new() -> Self {
        let mut editor = Self {
            style: readonly(),
            ..Self::default()
        };
        editor.buf.set_tab_distance(4);
        let mut styles = editor.style.clone();
        let marker_state = editor.marker_state.clone();
        editor
            .buf
            .add_modify_callback2(move |buf, offset, added, deleted, _, _| {
                if added == 0 && deleted == 0 {
                    return;
                }
                marker_state.set(None);
                let left = buf.line_start(offset);
                let right = buf.line_end(offset + added);
                let end = right - added + deleted;
                let marks = if buf.length() <= 128 * 1024 {
                    syntax(&read_range(buf, left, right))
                } else {
                    "A".repeat((right - left) as usize)
                };
                styles.replace(left, end, &marks);
            });
        editor
    }
    pub(super) fn set_original(&mut self, text: Option<String>) {
        self.marker_state.set(Some(text.is_none()));
        self.original = text;
    }
    // Cache only the badge, never the guard used for saving or switching files.
    pub(super) fn update_marker(&self) {
        let Some(marker) = &self.marker else { return };
        if let Some(ed) = &self.widget {
            let cursor = ed.insert_position();
            let current = self.buf.highlight_position();
            if self.marker_state.get().is_none()
                || !current.is_some_and(|(a, b)| (a..b).contains(&cursor))
            {
                let start = self.buf.line_start(cursor);
                let end = (self.buf.line_end(cursor) + 1).min(self.buf.length());
                if current != Some((start, end)) && (start < end || current.is_some()) {
                    self.buf.clone().highlight(start, end);
                }
            }
        }
        let dirty = self.marker_state.get().unwrap_or_else(|| {
            let dirty = self.dirty();
            self.marker_state.set(Some(dirty));
            dirty
        });
        if marker.visible() != dirty {
            if dirty {
                marker.clone().show();
            } else {
                marker.clone().hide();
            }
        }
    }
    pub(super) fn reset(&mut self) {
        self.rel.clear();
        self.change_dir(PathBuf::new());
        self.original = None;
        self.buf.set_text("");
        self.reset_view();
    }
    pub(super) fn dirty(&self) -> bool {
        if self.rel.as_os_str().is_empty() {
            return false;
        }
        let Some(original) = self.original.as_ref() else {
            return true;
        };
        original.len() != self.buf.length() as usize
            || original
                .bytes()
                .enumerate()
                .any(|(pos, byte)| self.buf.byte_at(pos as i32) != byte)
    }
}

pub(super) fn syntax(code: &str) -> String {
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
