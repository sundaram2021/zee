use fltk::{
    browser::HoldBrowser,
    draw,
    prelude::*,
    text::{PositionType, TextBuffer, TextEditor},
};
use std::path::PathBuf;
pub(super) const SAVED: &str = "Saved";
pub(super) const SAVE_FIRST: &str = "Save your editor changes first";
pub(super) const SAVE_BLOCKED: &str = "Save blocked: the file changed on disk";

pub(super) fn file_notice(msg: &str) -> bool {
    matches!(msg, SAVED | SAVE_FIRST | SAVE_BLOCKED)
}

#[derive(Default)]
pub(super) struct Editor {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    pub(super) trim_pending: bool,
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
    pub(super) footers: Vec<fltk::frame::Frame>,
    marker_state: std::rc::Rc<std::cell::Cell<Option<bool>>>,
    newlines: std::rc::Rc<std::cell::Cell<usize>>,
    gutter_digits: u32,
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

pub(super) fn reset_editable_buffer(buf: &mut TextBuffer, text: &str) {
    // Keep undo enabled during set_text so FLTK clears both history lists.
    // Toggling it afterwards releases the cleared action's deletion buffer.
    buf.set_text(text);
    buf.can_undo(false);
    buf.can_undo(true);
}

impl Editor {
    pub(super) fn remember_view(&mut self) {
        self.marker = None;
        self.footers.clear();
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
        let mut large_style = false;
        let marker_state = editor.marker_state.clone();
        let newlines = editor.newlines.clone();
        editor
            .buf
            .add_modify_callback2(move |buf, offset, added, deleted, _, removed| {
                if added == 0 && deleted == 0 {
                    return;
                }
                marker_state.set(None);
                let inserted = buf.count_lines(offset, offset + added) as usize;
                let removed = removed.bytes().filter(|&b| b == b'\n').count();
                newlines.set(newlines.get() + inserted - removed);
                let left = buf.line_start(offset);
                let right = buf.line_end(offset + added);
                let end = right - added + deleted;
                let len = buf.length();
                let small = len <= 128 * 1024;
                let marks = if small {
                    syntax(&read_range(buf, left, right))
                } else {
                    large_style = true;
                    "A".repeat((right - left) as usize)
                };
                // Partial deletions leave a gap even if only one byte survives.
                // Rebuild the style storage on the next complete small replacement.
                if large_style && small && added == len {
                    styles.set_text(&marks);
                    large_style = false;
                } else {
                    styles.replace(left, end, &marks);
                }
            });
        editor
    }
    pub(super) fn set_original(&mut self, text: Option<String>) {
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        if text.as_ref().is_some_and(|s| s.len() >= 1024 * 1024) {
            self.trim_pending = true;
        }
        self.marker_state.set(Some(text.is_none()));
        self.original = text;
    }
    pub(super) fn update_feedback(&mut self, notice: &mut String) {
        let edited = self.marker_state.get().is_none();
        self.update_marker();
        let stale = match notice.as_str() {
            SAVED => edited || self.rel.as_os_str().is_empty(),
            SAVE_FIRST => self.rel.as_os_str().is_empty() || !self.cached_dirty(),
            SAVE_BLOCKED => !self.conflict,
            _ => false,
        };
        if stale {
            notice.clear();
            // Both cached panels can display this notice. Don't rebuild the editor mid-edit.
            for mut footer in self.footers.drain(..) {
                footer.hide();
            }
        }
    }
    // Cache only the feedback, never the guard used for saving or switching files.
    fn cached_dirty(&self) -> bool {
        self.marker_state.get().unwrap_or_else(|| {
            let dirty = self.dirty();
            self.marker_state.set(Some(dirty));
            dirty
        })
    }
    pub(super) fn line_digits(&self) -> u32 {
        (self.newlines.get() + 1).ilog10() + 1
    }
    pub(super) fn configure_gutter(&mut self, ed: &mut TextEditor, enabled: bool) {
        if !enabled {
            self.gutter_digits = 0;
            ed.set_linenumber_width(0);
            return;
        }
        self.gutter_digits = self.line_digits();
        ed.set_linenumber_format("%d ");
        draw::set_font(ed.linenumber_font(), ed.linenumber_size());
        // FLTK reserves three pixels per side. Keep one space before the code.
        let width = draw::width(&format!("{} ", self.newlines.get() + 1));
        let width = (width.ceil() as i32 + 6).max(46);
        if ed.linenumber_width() != width {
            ed.set_linenumber_width(width);
            ed.redraw();
        }
    }
    fn update_marker(&mut self) {
        if self.gutter_digits != 0
            && self.gutter_digits != self.line_digits()
            && let Some(mut ed) = self.widget.clone()
        {
            self.configure_gutter(&mut ed, true);
        }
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
        let dirty = self.cached_dirty();
        if marker.visible() != dirty {
            if dirty {
                marker.clone().show();
            } else {
                marker.clone().hide();
            }
        }
    }
    pub(super) fn replace_document(&mut self, text: &str) {
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        if self.buf.length() >= 1024 * 1024 {
            self.trim_pending = true;
        }
        reset_editable_buffer(&mut self.buf, text);
    }
    pub(super) fn reset(&mut self) {
        self.rel.clear();
        self.change_dir(PathBuf::new());
        self.original = None;
        self.replace_document("");
        self.reset_view();
    }
    pub(super) fn dirty(&self) -> bool {
        if self.rel.as_os_str().is_empty() {
            return false;
        }
        let Some(original) = self.original.as_ref() else {
            return true;
        };
        let len = self.buf.length();
        if original.len() != len as usize {
            return true;
        }
        #[cfg(zee_native)]
        if len > 0
            && let Some(ed) = self.widget.as_ref().filter(|ed| !ed.was_deleted())
        {
            unsafe extern "C" {
                fn zee_editor_dirty(
                    editor: *mut fltk_sys::text::Fl_Text_Editor,
                    first: *const std::ffi::c_char,
                    original: *const u8,
                    length: i32,
                ) -> i32;
            }
            // SAFETY: On the UI thread, neither the live editor nor either
            // buffer can change during this synchronous, callback-free read.
            // Check identity by first byte address; TextBuffer::as_ptr in
            // fltk-rs 1.5.24 retains a strong reference on every call.
            let result = unsafe {
                zee_editor_dirty(
                    ed.as_widget_ptr().cast(),
                    self.buf.address(0),
                    original.as_ptr(),
                    len,
                )
            };
            if result >= 0 {
                return result != 0;
            }
        }
        original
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
