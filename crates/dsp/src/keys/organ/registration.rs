//! **A registration**: nine numbers for nine drawbars, in the groups they are
//! always written in, as `88 8000 000`.

use super::manuals::BARS;

/// What is written, whatever is between the numbers; nothing if there are not
/// nine of them, or if one is over 8.
pub fn read(text: &str) -> Option<[f32; BARS]> {
    let mut bars = [0.0; BARS];
    let mut n = 0;
    for c in text.chars() {
        let out = match c.to_digit(10) {
            Some(d) if d <= 8 => d as f32,
            Some(_) => return None,
            None if c.is_whitespace() || "-./,|:".contains(c) => continue,
            None => return None,
        };
        *bars.get_mut(n)? = out;
        n += 1;
    }
    (n == BARS).then_some(bars)
}

/// How it is written; a bar between two of its steps is at the nearer.
pub fn write(bars: &[f32; BARS]) -> String {
    let mut text = String::with_capacity(BARS + 2);
    for (k, out) in bars.iter().enumerate() {
        if k == 2 || k == 6 {
            text.push(' ');
        }
        text.push(char::from(b'0' + out.round().clamp(0.0, 8.0) as u8));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_written_is_what_is_read() {
        let bars = read("88 8000 000").unwrap();
        assert_eq!(bars, [8.0, 8.0, 8.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        assert_eq!(write(&bars), "88 8000 000");
        assert_eq!(read(" 808-808.008 "), read("80 8808 008"));
        for wrong in [
            "",
            "88 8000 00",
            "88 8000 0000",
            "88 8000 009",
            "88 8000 00x",
        ] {
            assert_eq!(read(wrong), None, "{wrong}");
        }
        assert_eq!(write(&[7.6; BARS]), "88 8888 888");
    }
}
