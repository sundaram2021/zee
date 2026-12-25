// AppKit requires the original OS main thread. libtest uses a worker even
// when --test-threads=1, so this target supplies its own entry point.
#[path = "../src/ui/editor.rs"]
mod editor;
#[path = "../src/ui/logo_pixels.rs"]
mod logo_pixels;
use editor::{Editor, read_range, syntax};

fn logo_matches_png() {
    use fltk::{enums::ColorDepth, image::PngImage, prelude::ImageExt};

    let png = PngImage::from_data(include_bytes!("../assets/128x128.png")).unwrap();
    assert_eq!(
        (png.w(), png.h(), png.depth()),
        (128, 128, ColorDepth::Rgba8)
    );
    assert!(png.to_rgb_data() == logo_pixels::LOGO_RGBA);
}

fn undo_boundaries(editor: &mut Editor) {
    let large = "a\n".repeat(128 * 1024);
    editor.rel = "large.txt".into();
    editor.replace_document(&large);
    editor.set_original(Some(large.clone()));
    editor.buf.select(0, editor.buf.length());
    assert_eq!(editor.buf.selection_text(), large);
    editor.buf.remove_selection();
    editor.remember_view();
    assert!(editor.dirty());
    editor.buf.undo().unwrap();
    assert!(!editor.dirty());
    editor.buf.redo().unwrap();
    assert_eq!(editor.buf.length(), 0);
    editor.set_original(Some(String::new()));
    assert!(editor.buf.get_can_undo());

    editor.replace_document("fn next()");
    assert!(!editor.buf.get_can_undo());
    assert!(!editor.buf.can_redo());
    editor.buf.insert(0, "//");
    assert_eq!(editor.style.text(), syntax("//fn next()"));
    editor.buf.undo().unwrap();
    assert_eq!(editor.buf.text(), "fn next()");
    assert!(!editor.buf.get_can_undo());
    assert!(editor.buf.can_redo());
    editor.reset();
    assert!(!editor.buf.can_redo());
    assert!(!editor.buf.get_can_undo());
    editor.buf.insert(0, "new");
    editor.buf.undo().unwrap();
    assert_eq!(editor.buf.length(), 0);
}

fn save_feedback() {
    let mut editor = Editor::new();
    editor.rel = "a.txt".into();
    editor.buf.set_text("one");
    editor.set_original(Some("one".into()));
    let mut notice = String::from(editor::SAVED);
    editor.buf.select(0, 1);
    editor.update_feedback(&mut notice);
    assert_eq!(notice, editor::SAVED);
    editor.buf.replace(0, 1, "O");
    editor.update_feedback(&mut notice);
    assert!(editor.dirty() && notice.is_empty());

    notice = editor::SAVE_FIRST.into();
    editor.update_feedback(&mut notice);
    assert_eq!(notice, editor::SAVE_FIRST);
    editor.buf.undo().unwrap();
    editor.update_feedback(&mut notice);
    assert!(!editor.dirty() && notice.is_empty());
    editor.buf.redo().unwrap();
    editor.update_feedback(&mut notice);
    assert!(editor.dirty() && notice.is_empty());

    editor.conflict = true;
    notice = editor::SAVE_BLOCKED.into();
    editor.buf.undo().unwrap();
    editor.update_feedback(&mut notice);
    assert_eq!(notice, editor::SAVE_BLOCKED);
    editor.reset();
    editor.update_feedback(&mut notice);
    assert!(notice.is_empty());

    notice = "No matches in this file".into();
    assert!(!editor::file_notice(&notice));
    editor.update_feedback(&mut notice);
    assert_eq!(notice, "No matches in this file");
}

fn exact_dirty(attached: bool) {
    use fltk::{prelude::*, text::TextEditor};

    let mut editor = Editor::new();
    editor.rel = "unicode.txt".into();
    assert!(editor.dirty());
    editor.set_original(Some(String::new()));
    assert!(!editor.dirty());
    if attached {
        let mut view = TextEditor::new(0, 0, 320, 200, "");
        view.set_buffer(editor.buf.clone());
        editor.widget = Some(view);
    }
    for copies in [1, 20_000] {
        let text = "aλ你好🦀z\n".repeat(copies);
        editor.replace_document(&text);
        editor.set_original(Some(text.clone()));
        let len = editor.buf.length();
        for pos in [0, 3, len - 2, len] {
            editor.buf.insert(pos, "π");
            assert!(editor.dirty());
            editor.buf.remove(pos, pos + 2);
            assert!(!editor.dirty());
            for (at, replacement) in [(0, "b"), (1, "μ"), (9, "🐟"), (len - 1, "!")] {
                let end = at + replacement.len() as i32;
                editor.buf.replace(at, end, replacement);
                assert_eq!(editor.buf.length(), len);
                assert!(editor.dirty());
                editor
                    .buf
                    .replace(at, end, &text[at as usize..end as usize]);
                assert!(!editor.dirty());
            }
        }
    }
    if let Some(mut view) = editor.widget.take() {
        let mut other = fltk::text::TextBuffer::default();
        other.set_text(editor.original.as_deref().unwrap());
        view.set_buffer(other);
        editor.widget = Some(view);
        editor.buf.replace(0, 1, "b");
        assert!(editor.dirty());
    }
}

fn main() {
    #[cfg(target_os = "macos")]
    let _app = fltk::app::App::default();
    logo_matches_png();
    exact_dirty(false);
    if !cfg!(target_os = "linux") || std::env::var_os("DISPLAY").is_some() {
        exact_dirty(true);
    }
    save_feedback();
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        let mut ed = Editor::new();
        ed.replace_document("short");
        ed.set_original(Some("short".into()));
        assert!(!ed.trim_pending);
        let large = "x\n".repeat(512 * 1024);
        ed.replace_document(&large);
        ed.set_original(Some(large));
        assert!(ed.trim_pending);
        ed.trim_pending = false;
        ed.reset();
        assert!(ed.trim_pending);
    }
    check_line_digits();
    let mut editor = Editor::new();
    editor.buf.set_text("fn test() {\n    // comment\n}\n");
    editor.buf.insert(12, "let x = \"🦀\";\n");
    editor.buf.remove(0, 3);
    editor.buf.replace(2, 8, "hello\n你好\n");
    let expected = syntax(&read_range(&editor.buf, 0, editor.buf.length()));
    assert_eq!(
        read_range(&editor.style, 0, editor.style.length()),
        expected
    );
    editor.rel = "source.rs".into();
    editor.set_original(Some(read_range(&editor.buf, 0, editor.buf.length())));
    editor.update_feedback(&mut String::new());
    editor.query = Some("hello".into());
    editor.files_scroll = 40;
    editor.buf.insert(0, "//");
    editor.remember_view();
    assert!(editor.dirty());
    assert_eq!(editor.files_scroll, 40);
    assert_eq!(editor.query.as_deref(), Some("hello"));
    editor.buf.remove(0, 2);
    assert!(!editor.dirty());
    editor.reset();
    assert_eq!(editor.viewport(), (0, 1, 0));
    assert!(editor.query.is_none());
    assert_eq!(editor.files_scroll, 0);
    assert_eq!(editor.buf.length(), 0);
    assert_eq!(editor.style.length(), 0);
    let large = "// large\n".repeat(20_000);
    editor.buf.set_text(&large);
    editor.buf.insert(0, "x");
    assert_eq!(editor.style.length(), editor.buf.length());
    let small = "fn small() {}\n// 你好\n";
    editor.buf.set_text(small);
    assert_eq!(editor.style.text(), syntax(small));
    editor.buf.insert(0, "//");
    editor.buf.undo().unwrap();
    assert_eq!(editor.buf.text(), small);
    assert_eq!(editor.style.text(), syntax(small));
    editor.buf.set_text(&large);
    editor.buf.replace(0, editor.buf.length(), small);
    assert_eq!(editor.style.text(), syntax(small));
    editor.buf.undo().unwrap();
    assert_eq!(editor.buf.text(), large);
    assert_eq!(editor.style.text(), "A".repeat(large.len()));
    editor.buf.remove(90_000, editor.buf.length());
    editor.buf.remove(1, editor.buf.length());
    assert_eq!(editor.buf.text(), "/");
    assert_eq!(editor.style.text(), syntax("/"));
    editor.buf.set_text(small);
    assert_eq!(editor.style.text(), syntax(small));
    editor.buf.set_text(&large);
    editor.buf.remove(1, editor.buf.length());
    editor.buf.select(0, 1);
    assert_eq!(editor.buf.selection_text(), "/");
    editor.reset();
    assert_eq!(editor.style.length(), 0);
    editor.buf.set_text("a\nb\nc\nd\ne");
    editor.reveal(8);
    assert_eq!(editor.viewport(), (8, 2, 0));
    editor.reset();
    assert!(!editor.dirty());
    undo_boundaries(&mut editor);
    println!("Native editor checks passed");
}

fn check_line_digits() {
    let mut editor = Editor::new();
    for digits in 1..=5 {
        let text = "λ\n".repeat(10usize.pow(digits) - 2);
        editor.buf.set_text(&text);
        assert_eq!(editor.line_digits(), digits);
        editor.buf.insert(0, "\n");
        assert_eq!(editor.line_digits(), digits + 1);
        editor.buf.undo().unwrap();
        assert_eq!(editor.line_digits(), digits);
        editor.buf.redo().unwrap();
        assert_eq!(editor.line_digits(), digits + 1);
        editor.buf.replace(0, editor.buf.length(), "short");
        assert_eq!(editor.line_digits(), 1);
    }
}
