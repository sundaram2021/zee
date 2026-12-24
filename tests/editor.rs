// AppKit requires the original OS main thread. libtest uses a worker even
// when --test-threads=1, so this target supplies its own entry point.
#[path = "../src/ui/editor.rs"]
mod editor;
use editor::{Editor, read_range, syntax};
fn main() {
    #[cfg(target_os = "macos")]
    let _app = fltk::app::App::default();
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
    editor.update_marker();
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
    editor.buf.set_text("a\nb\nc\nd\ne");
    editor.reveal(8);
    assert_eq!(editor.viewport(), (8, 2, 0));
    editor.reset();
    assert!(!editor.dirty());
    println!("Native editor checks passed");
}
