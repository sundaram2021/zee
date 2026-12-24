use super::*;
use fltk::text::TextDisplay;
use fltk_sys::text::{Fl_Text_Buffer, Fl_Text_Display, Fl_Text_Editor};

unsafe extern "C" {
    fn zee_thread_styles(
        display: *mut Fl_Text_Display,
        marks: *mut Fl_Text_Buffer,
        foreground: u32,
        muted: u32,
        font: i32,
        bold: i32,
    );
    fn zee_code_styles(
        editor: *mut Fl_Text_Editor,
        marks: *mut Fl_Text_Buffer,
        colors: *const u32,
        font: i32,
        size: i32,
        leading: i32,
    );
    fn zee_diff_styles(
        display: *mut Fl_Text_Display,
        marks: *mut Fl_Text_Buffer,
        colors: *const u32,
        backgrounds: *const u32,
        font: i32,
    );
}

pub(super) fn thread(display: &mut TextDisplay, marks: &TextBuffer) {
    // SAFETY: The UI thread owns this live display and keeps the preview
    // marks alive through teardown. The native table stores only values.
    unsafe {
        zee_thread_styles(
            display.as_widget_ptr().cast(),
            marks.as_ptr(),
            FG.bits(),
            SUB.bits(),
            FONT.bits(),
            BOLD.bits(),
        );
    }
}

pub(super) fn code(editor: &mut TextEditor, marks: &TextBuffer, size: i32, leading: i32) {
    let colors = [FG, ACCENT, MINT, SUB, BLUE].map(|c| c.bits());
    // SAFETY: Called during UI construction with a live native editor.
    // Ui owns the marks beyond panel teardown; C++ copies all five colors.
    unsafe {
        zee_code_styles(
            editor.as_widget_ptr().cast(),
            marks.as_ptr(),
            colors.as_ptr(),
            MONO.bits(),
            size,
            leading,
        );
    }
}

pub(super) fn diff(display: &mut TextDisplay, marks: &TextBuffer) {
    let palette = [FG, MINT, ROSE, BLUE, SUB];
    let colors = palette.map(|c| c.bits());
    let backgrounds = palette.map(|c| Color::color_average(c, BG, 0.09).bits());
    // SAFETY: As above, with a live display and two copied five-color arrays.
    unsafe {
        zee_diff_styles(
            display.as_widget_ptr().cast(),
            marks.as_ptr(),
            colors.as_ptr(),
            backgrounds.as_ptr(),
            MONO.bits(),
        );
    }
}
