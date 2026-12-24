// Store the PNG's pixels once so neither startup path needs a PNG decoder.
pub(super) const LOGO_RGBA: &[u8; 128 * 128 * 4] = &{
    let mut pixels = *include_bytes!("../../assets/128x128.rgba");
    // Match FLTK's WinAPI PNG decoder for fully transparent pixels.
    if cfg!(windows) {
        let mut i = 0;
        while i < pixels.len() {
            if pixels[i + 3] == 0 {
                pixels[i] = 0;
                pixels[i + 1] = 0;
                pixels[i + 2] = 0;
            }
            i += 4;
        }
    }
    pixels
};
