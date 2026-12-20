use fltk::text::{TextBuffer, TextEditor};
use std::path::PathBuf;
#[derive(Default)]
pub(super) struct Editor {
    pub(super) rel: PathBuf,
    pub(super) dir: PathBuf,
    pub(super) original: Option<String>,
    pub(super) buf: TextBuffer,
    pub(super) style: TextBuffer,
    pub(super) widget: Option<TextEditor>,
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
    pub(super) fn new() -> Self {
        let mut editor = Self {
            style: readonly(),
            ..Self::default()
        };
        editor.buf.set_tab_distance(4);
        let mut styles = editor.style.clone();
        editor
            .buf
            .add_modify_callback2(move |buf, offset, added, deleted, _, _| {
                if added == 0 && deleted == 0 {
                    return;
                }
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
    pub(super) fn reset(&mut self) {
        self.rel.clear();
        self.dir.clear();
        self.original = None;
        self.buf.set_text("");
        self.widget = None;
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
