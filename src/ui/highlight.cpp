#include <FL/Fl_Text_Editor.H>

// A missing or rebound view must fall back to comparing the model itself.
extern "C" int zee_editor_dirty(Fl_Text_Editor *editor, const char *first,
                                const unsigned char *original, int length) {
    const Fl_Text_Buffer *buf = editor->buffer();
    if (!buf || buf->length() != length || buf->address(0) != first)
        return -1;
    for (int i = 0; i < length; ++i) {
        if (static_cast<unsigned char>(*buf->address(i)) != original[i])
            return 1;
    }
    return 0;
}

// FLTK documents that the caller manages the style table. cfltk 1.5.24
// allocates one per call without returning it. Instead keep one table per
// view, valid through widget destruction. Zee rebuilds each view only on
// the UI thread, after clearing the previous panel.
using Entry = Fl_Text_Display::Style_Table_Entry;

extern "C" void zee_code_styles(Fl_Text_Editor *editor, Fl_Text_Buffer *marks,
                                const unsigned *colors, int font, int size, int leading) {
    static Entry table[6];
    for (int i = 0; i < 5; ++i)
        table[i] = {colors[i], font, size, 0, 0};
    table[5] = {colors[0], font, size + leading, 0, 0};
    editor->highlight_data(marks, table, 6, 'A', nullptr, nullptr);
}

extern "C" void zee_diff_styles(Fl_Text_Display *display, Fl_Text_Buffer *marks,
                                const unsigned *colors, const unsigned *backgrounds, int font) {
    static Entry table[5];
    for (int i = 0; i < 5; ++i) {
        unsigned attr = (i >= 1 && i <= 3) ? Fl_Text_Display::ATTR_BGCOLOR_EXT : 0;
        table[i] = {colors[i], font, 15, attr, backgrounds[i]};
    }
    display->highlight_data(marks, table, 5, 'A', nullptr, nullptr);
}

extern "C" void zee_thread_styles(Fl_Text_Display *display, Fl_Text_Buffer *marks,
                                  unsigned foreground, unsigned muted, int font, int bold) {
    static Entry table[3];
    table[0] = {foreground, font, 15, 0, 0};
    table[1] = {foreground, bold, 17, 0, 0};
    table[2] = {muted, bold, 13, 0, 0};
    display->highlight_data(marks, table, 3, 'A', nullptr, nullptr);
}
