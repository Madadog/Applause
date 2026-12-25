//! **Text as old programs wrote it.** Voice banks from Japan keep their names
//! in Shift-JIS, newer ones in UTF-8, and nothing says which: what is not valid
//! UTF-8 is taken for Shift-JIS.
//!
//! The table is Windows code page 932, written out with Python's `cp932`: for
//! each pair of bytes the character, in UTF-16.

static CP932: &[u8] = include_bytes!("../data/cp932.bin");

/// How many second bytes there are to each first one.
const TRAILS: usize = 188;

pub(crate) fn decode(bytes: &[u8]) -> String {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_string(),
        Err(_) => shift_jis(bytes),
    }
}

/// What has no meaning becomes U+FFFD, and nothing is an error.
pub(crate) fn shift_jis(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        i += 1;
        let one = match b {
            0x00..=0x7f => char::from(b),
            // Half-width katakana.
            0xa1..=0xdf => char::from_u32(0xff61 + u32::from(b - 0xa1)).unwrap_or('\u{fffd}'),
            0x81..=0x9f | 0xe0..=0xfc => {
                let row = usize::from(if b < 0xa0 { b - 0x81 } else { b - 0xe0 + 31 });
                let cell = match bytes.get(i) {
                    Some(&t @ 0x40..=0x7e) => Some(t - 0x40),
                    Some(&t @ 0x80..=0xfc) => Some(t - 0x41),
                    _ => None,
                };
                match cell {
                    Some(cell) => {
                        i += 1;
                        let at = (row * TRAILS + usize::from(cell)) * 2;
                        let unit = CP932
                            .get(at..at + 2)
                            .map_or(0, |u| u16::from_le_bytes([u[0], u[1]]));
                        match unit {
                            0 => '\u{fffd}',
                            u => char::from_u32(u32::from(u)).unwrap_or('\u{fffd}'),
                        }
                    }
                    None => '\u{fffd}',
                }
            }
            _ => '\u{fffd}',
        };
        out.push(one);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_ways_of_writing_japanese_read_the_same() {
        let utf8 = "あ.wav=- か,ヴ,息";
        let sjis = b"\x82\xa0.wav=- \x82\xa9,\x83\x94,\x91\xa7";
        assert_eq!(decode(utf8.as_bytes()), utf8);
        assert_eq!(decode(sjis), utf8);
        assert_eq!(decode(b"\xef\xbb\xbfka"), "ka");
        assert_eq!(decode(b"\xb1"), "ｱ");
    }

    #[test]
    fn any_bytes_at_all_are_read_as_something() {
        for a in 0..=255u8 {
            for b in 0..=255u8 {
                decode(&[a, b]);
                decode(&[0xff, a, b]);
            }
        }
    }
}
