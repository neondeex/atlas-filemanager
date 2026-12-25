//! Text decoding shared by the previews that show a file's text.

/// `bytes` as text, or `None` when they are not text in an encoding that can be
/// recognised: UTF-8, UTF-16 with a byte order mark, or the system's ANSI code
/// page on Windows.
pub(crate) fn decode_text(bytes: Vec<u8>) -> Option<String> {
    let unit: fn([u8; 2]) -> u16 = match bytes.get(..2) {
        Some([0xff, 0xfe]) => u16::from_le_bytes,
        Some([0xfe, 0xff]) => u16::from_be_bytes,
        _ => {
            return match String::from_utf8(bytes) {
                Ok(text) => Some(match text.strip_prefix('\u{feff}') {
                    Some(rest) => rest.to_owned(),
                    None => text,
                }),
                Err(error) => decode_ansi(error.as_bytes(), false),
            }
        }
    };
    if bytes.len() % 2 != 0 {
        return None;
    }
    let units: Vec<u16> = bytes[2..]
        .chunks_exact(2)
        .map(|pair| unit([pair[0], pair[1]]))
        .collect();
    String::from_utf16(&units).ok().filter(|text| is_text(text))
}

/// Whether decoded text is free of control characters that text files do not
/// contain. Most binary data is valid UTF-16 or valid in a single-byte code
/// page, and only these characters give it away.
fn is_text(text: &str) -> bool {
    !text
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\t' | '\n' | '\r' | '\u{c}' | '\u{1b}'))
}

/// `bytes` read with the system's ANSI code page, which is what older Windows
/// programs write. `None` when they are not valid text in it, and always on
/// systems that have no such code page. `clipped` bytes may end in the middle of
/// a character, which is then left out.
pub(crate) fn decode_ansi(bytes: &[u8], clipped: bool) -> Option<String> {
    #[cfg(windows)]
    {
        use windows::Win32::Globalization::CP_ACP;
        decode_code_page(bytes, CP_ACP, clipped)
    }
    #[cfg(not(windows))]
    {
        let _ = (bytes, clipped);
        None
    }
}

/// See [`decode_ansi`].
#[cfg(windows)]
fn decode_code_page(bytes: &[u8], code_page: u32, clipped: bool) -> Option<String> {
    let text = to_utf16(bytes, code_page).or_else(|| match bytes {
        // Characters of the ANSI code pages have at most two bytes.
        [rest @ .., _] if clipped => to_utf16(rest, code_page),
        _ => None,
    })?;
    String::from_utf16(&text).ok().filter(|text| is_text(text))
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn to_utf16(bytes: &[u8], code_page: u32) -> Option<Vec<u16>> {
    use windows::Win32::Globalization::{MultiByteToWideChar, MB_ERR_INVALID_CHARS};
    // UTF-16 never needs more units than the encoded text has bytes.
    let mut wide = vec![0u16; bytes.len()];
    // SAFETY: both buffers are valid slices for the duration of the call.
    let len =
        unsafe { MultiByteToWideChar(code_page, MB_ERR_INVALID_CHARS, bytes, Some(&mut wide)) };
    wide.truncate(usize::try_from(len).ok().filter(|&len| len > 0)?);
    Some(wide)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utf16(text: &str, unit: fn(u16) -> [u8; 2]) -> Vec<u8> {
        "\u{feff}"
            .encode_utf16()
            .chain(text.encode_utf16())
            .flat_map(unit)
            .collect()
    }

    #[test]
    fn utf16_with_a_byte_order_mark_is_text() {
        for unit in [u16::to_le_bytes, u16::to_be_bytes] {
            let decoded = decode_text(utf16("메모 📁\r\nnotes", unit));
            assert_eq!(decoded.as_deref(), Some("메모 📁\r\nnotes"));
        }
    }

    #[test]
    fn broken_utf16_is_not_text() {
        assert_eq!(decode_text(vec![0xff, 0xfe, b'a']), None);
        // High surrogate without its pair.
        assert_eq!(decode_text(vec![0xff, 0xfe, 0x00, 0xd8, b'a', 0]), None);
    }

    #[test]
    fn utf16_with_binary_control_characters_is_not_text() {
        assert_eq!(decode_text(vec![0xff, 0xfe, 0, 0, 1, 0]), None);
        assert_eq!(decode_text(utf16("a\u{1}b", u16::to_be_bytes)), None);
        let decoded = decode_text(utf16("a\tb\r\n", u16::to_le_bytes));
        assert_eq!(decoded.as_deref(), Some("a\tb\r\n"));
    }

    #[test]
    fn utf8_byte_order_mark_is_not_part_of_the_text() {
        let decoded = decode_text(b"\xef\xbb\xbf# Title".to_vec());
        assert_eq!(decoded.as_deref(), Some("# Title"));
    }

    #[test]
    fn plain_utf8_is_unchanged_and_binary_is_not_text() {
        assert_eq!(decode_text("한글".into()).as_deref(), Some("한글"));
        assert_eq!(decode_text(vec![0x89, b'P', 0, 0xff, 0xfe, 1]), None);
    }

    #[cfg(windows)]
    #[test]
    fn code_page_text_decodes_but_binary_with_that_code_page_does_not() {
        // "메모" in code page 949.
        let raw = [0xb8, 0xde, 0xb8, 0xf0];
        assert_eq!(decode_code_page(&raw, 949, false).as_deref(), Some("메모"));
        assert_eq!(decode_code_page(b"\xb8\xde\x00\x01", 949, false), None);
    }

    #[cfg(windows)]
    #[test]
    fn a_character_cut_off_by_a_clipped_read_is_left_out() {
        let cut = [0xb8, 0xde, 0xb8];
        assert_eq!(decode_code_page(&cut, 949, true).as_deref(), Some("메"));
        assert_eq!(decode_code_page(&cut, 949, false), None);
    }
}
