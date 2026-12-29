//! Small helpers shared across modules.

use windows::Win32::Foundation::COLORREF;

/// UTF-16, NUL-terminated (for Win32 APIs that take a `PCWSTR`).
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// UTF-16 without the NUL (for `DrawTextW` that takes a slice + length).
pub fn wide_nz(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// Build a `COLORREF` from R, G, B bytes (COLORREF is 0x00BBGGRR).
#[allow(dead_code)]
pub const fn rgb(r: u32, g: u32, b: u32) -> COLORREF {
    COLORREF(r | (g << 8) | (b << 16))
}

/// Does the text contain Persian/Arabic-script letters?
pub fn has_persian(s: &str) -> bool {
    s.chars().any(|c| ('\u{0600}'..='\u{06FF}').contains(&c) || ('\u{FB50}'..='\u{FDFF}').contains(&c) || ('\u{FE70}'..='\u{FEFF}').contains(&c))
}
