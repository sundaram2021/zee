//! fltk-rs 1.5.24 schedules a heap-allocated timeout for each widget deleted.
//! The timeout drops the widget callbacks but retains its own allocation.
//! Retire our temporary controls synchronously between event dispatches. Use
//! concrete types so toolkit-owned widgets (e.g. scrollbars) never enter here.
//! Re-evaluate this workaround before changing the pinned toolkit version.
use fltk::prelude::*;
use std::cell::RefCell;

type Cleanup = Vec<Box<dyn FnOnce()>>;
thread_local! {static CONTROLS: RefCell<Cleanup> = const {RefCell::new(Vec::new())};}

pub fn mark() -> usize {
    CONTROLS.with(|v| v.borrow().len())
}

// cfltk copies each row icon. Only remove_icon releases that copy;
// destroying the native browser just discards its pointers.
pub fn retire_icons(mut list: fltk::browser::HoldBrowser) {
    CONTROLS.with(|controls| {
        controls.borrow_mut().push(Box::new(move || {
            if !list.was_deleted() {
                for line in 1..=list.size() {
                    list.remove_icon(line);
                }
            }
        }));
    });
}

// Modal windows only retire controls created since they opened.
pub fn retire(mark: usize) {
    CONTROLS.with(|controls| {
        let mut controls = controls.borrow_mut();
        while controls.len() > mark {
            controls.pop().unwrap()();
        }
    });
}

macro_rules! constructor {
    ($name:ident,$kind:ty,$module:ident,$hook:ident,$resize:ident) => {
        pub fn $name(x: i32, y: i32, w: i32, h: i32) -> $kind {
            let widget = <$kind>::new(x, y, w, h, None);
            let owned = widget.clone();
            CONTROLS.with(|controls| {
                controls.borrow_mut().push(Box::new(move || {
                    if owned.was_deleted() {
                        return;
                    }
                    // SAFETY: The pointer comes from this concrete Rust constructor.
                    // Only the typed Rust callback setters are used on these widgets.
                    // retire() is called on the UI thread outside their callbacks,
                    // immediately before deleting the enclosing group. Take ownership
                    // via fltk-rs's own APIs (which also clear the callback pointers).
                    // Leave the original cleanup installed for controls with resize data.
                    unsafe {
                        let ptr = owned.as_widget_ptr();
                        if !fltk_sys::$module::$resize(ptr as _).is_null() {
                            return;
                        }
                        drop(owned.user_data());
                        drop(owned.handle_data());
                        drop(owned.draw_data());
                        fltk_sys::$module::$hook(ptr as _, None, std::ptr::null_mut());
                    }
                }));
            });
            widget
        }
    };
}

constructor!(
    frame,
    fltk::frame::Frame,
    frame,
    Fl_Box_set_deletion_callback,
    Fl_Box_resize_data
);
constructor!(
    button,
    fltk::button::Button,
    button,
    Fl_Button_set_deletion_callback,
    Fl_Button_resize_data
);
constructor!(
    panel,
    fltk::group::Group,
    group,
    Fl_Group_set_deletion_callback,
    Fl_Group_resize_data
);
constructor!(
    browser,
    fltk::browser::HoldBrowser,
    browser,
    Fl_Hold_Browser_set_deletion_callback,
    Fl_Hold_Browser_resize_data
);
constructor!(
    input,
    fltk::input::Input,
    input,
    Fl_Input_set_deletion_callback,
    Fl_Input_resize_data
);
constructor!(
    editor,
    fltk::text::TextEditor,
    text,
    Fl_Text_Editor_set_deletion_callback,
    Fl_Text_Editor_resize_data
);
constructor!(
    display,
    fltk::text::TextDisplay,
    text,
    Fl_Text_Display_set_deletion_callback,
    Fl_Text_Display_resize_data
);
constructor!(
    modal,
    fltk::window::DoubleWindow,
    window,
    Fl_Double_Window_set_deletion_callback,
    Fl_Double_Window_resize_data
);

#[cfg(target_os = "linux")]
pub fn style_draft(editor: &fltk::text::TextEditor) {
    unsafe extern "C" {
        fn zee_draft(editor: *mut fltk_sys::text::Fl_Text_Editor) -> *mut std::ffi::c_void;
        fn zee_end_draft(data: *mut std::ffi::c_void);
    }
    // SAFETY: registered after attaching the buffer. LIFO retirement removes
    // the native callback before releasing the editor or its buffer.
    let data = unsafe { zee_draft(editor.as_widget_ptr().cast()) };
    CONTROLS.with(|controls| {
        controls
            .borrow_mut()
            .push(Box::new(move || unsafe { zee_end_draft(data) }))
    });
}
