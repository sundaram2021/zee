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

#ifdef __linux__
#include <FL/Fl.H>
#include <FL/Fl_Graphics_Driver.H>
#include <ft2build.h>
#include FT_FREETYPE_H
#include <FL/fl_draw.H>
#include <FL/fl_utf8.h>
#include <cstdio>
#include <cstring>
#include <fontconfig/fontconfig.h>

namespace {
// A private FLTK slot, resolved only on first use. Xft selects one
// face even when given a comma-separated list of families.
constexpr int han_font = FL_FREE_FONT;
// FLTK keeps an Xft glyph cache for each requested size. Measure the
// scalable face with FreeType first, then give FLTK just the fitting size.
int fitting_size(FcPattern *match) {
    FcChar8 *file;
    int index;
    if (FcPatternGetString(match, FC_FILE, 0, &file) != FcResultMatch ||
        FcPatternGetInteger(match, FC_INDEX, 0, &index) != FcResultMatch)
        return 0;
    FT_Library library;
    if (FT_Init_FreeType(&library))
        return 0;
    FT_Face face;
    int fit = 0;
    if (!FT_New_Face(library, (const char *)file, index, &face)) {
        int height = fl_height(FL_HELVETICA, 15);
        float scale = fl_graphics_driver->scale();
        for (int size = 15; size >= 10; --size) {
            if (FT_Set_Pixel_Sizes(face, 0, unsigned(size * scale)))
                continue;
            auto &m = face->size->metrics;
            if (int((m.ascender - m.descender) / 64 / scale) <= height) {
                fit = size;
                break;
            }
        }
        FT_Done_Face(face);
    }
    FT_Done_FreeType(library);
    return fit;
}

struct Han {
    FcPattern *match = nullptr;
    FcCharSet *coverage = nullptr;
    char family[256];
    int size = 0;
    Han() {
        FcPattern *p = FcNameParse((const FcChar8 *)"sans:lang=zh-cn:charset=4f60");
        if (!p)
            return;
        FcConfigSubstitute(nullptr, p, FcMatchPattern);
        FcDefaultSubstitute(p);
        FcResult result;
        match = FcFontMatch(nullptr, p, &result);
        FcPatternDestroy(p);
        FcChar8 *name;
        if (!match || FcPatternGetString(match, FC_FAMILY, 0, &name) != FcResultMatch ||
            FcPatternGetCharSet(match, FC_CHARSET, 0, &coverage) != FcResultMatch ||
            !FcCharSetHasChar(coverage, 0x4f60))
            return;
        if (strlen((const char *)name) >= sizeof family - 1 || strchr((const char *)name, ','))
            return;
        snprintf(family, sizeof family, " %s", name);
        Fl::set_font(han_font, family);
        size = fitting_size(match);
        if (size && fl_height(han_font, size) > fl_height(FL_HELVETICA, 15))
            size = 0;
    }
    ~Han() {
        if (match)
            FcPatternDestroy(match);
    }
};
Han &han() {
    static Han h;
    return h;
}
bool use_han(unsigned c) {
    return ((c >= 0x3400 && c <= 0x9fff) || (c >= 0x3000 && c <= 0x303f) ||
            (c >= 0xff01 && c <= 0xff60) || (c >= 0x20000 && c <= 0x323af)) &&
           han().size && FcCharSetHasChar(han().coverage, c);
}

// FLTK runs newer modify callbacks first. Update byte-aligned styles
// before the display measures changed lines, without editing the text.
struct Draft {
    static char *plain(int len) {
        auto buf = new char[size_t(len) + 1];
        memset(buf, 'A', len);
        buf[len] = 0;
        return buf;
    }
    Fl_Text_Editor *ed;
    Fl_Text_Buffer *marks = nullptr;
    Entry styles[2];
    static void edit(int pos, int ins, int del, int, const char *, void *data) {
        auto &d = *static_cast<Draft *>(data);
        auto b = d.ed->buffer();
        if (!ins && !del)
            return;
        if (!b->length()) {
            d.clear();
            return;
        }
        char *added = nullptr;
        for (int i = pos; i < pos + ins;) {
            int n = fl_utf8len1(b->byte_at(i));
            if (n > pos + ins - i)
                n = 1;
            if (n >= 3 && use_han(b->char_at(i))) {
                if (!added)
                    added = plain(ins);
                memset(added + i - pos, 'B', n);
            }
            i += n;
        }
        if (!d.marks) {
            if (!added)
                return;
            d.styles[0] = {d.ed->textcolor(), 0, 15, 0, 0};
            d.styles[1] = {d.ed->textcolor(), han_font, han().size, 0, 0};
            d.marks = new Fl_Text_Buffer;
            d.marks->canUndo(0);
            int old = b->length() - ins + del;
            if (old) {
                auto init = plain(old);
                d.marks->text(init);
                delete[] init;
            }
            d.ed->highlight_data(d.marks, d.styles, 2, 0, nullptr, nullptr);
        }
        if (!added)
            added = plain(ins);
        d.marks->replace(pos, pos + del, added);
        delete[] added;
    }
    void clear() {
        if (!marks)
            return;
        ed->highlight_data(nullptr, nullptr, 0, 0, nullptr, nullptr);
        delete marks;
        marks = nullptr;
    }
};
} // namespace
extern "C" void *zee_draft(Fl_Text_Editor *ed) {
    auto d = new Draft;
    d->ed = ed;
    auto b = ed->buffer();
    b->add_modify_callback(Draft::edit, d);
    Draft::edit(0, b->length(), 0, 0, nullptr, d);
    return d;
}
extern "C" void zee_end_draft(void *data) {
    auto d = static_cast<Draft *>(data);
    d->ed->buffer()->remove_modify_callback(Draft::edit, d);
    d->clear();
    delete d;
}
extern "C" double zee_runs(const char *s, int len, int x, int y, bool draw) {
    auto font = fl_font();
    int size = fl_size();
    double width = 0;
    int start = 0;
    bool alt = false;
    auto flush = [&](int end) {
        if (start == end)
            return;
        if (alt)
            fl_font(han_font, han().size);
        else
            fl_font(font, size);
        if (draw)
            fl_draw(s + start, end - start, x + int(width + .5), y);
        width += fl_width(s + start, end - start);
        start = end;
    };
    for (int i = 0; i < len;) {
        int n;
        unsigned c = fl_utf8decode(s + i, s + len, &n);
        bool next = use_han(c);
        if (next != alt) {
            flush(i);
            alt = next;
        }
        i += n;
    }
    flush(len);
    fl_font(font, size);
    return width;
}
#endif
