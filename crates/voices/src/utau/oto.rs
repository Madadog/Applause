//! `oto.ini`: where in each recording the sound of each name is.
//!
//! One line for each: `file.wav=name,offset,consonant,cutoff,preutterance,overlap`,
//! the numbers in milliseconds. The format was never written down by its author;
//! this is as the users of UTAU describe it and as OpenUtau (MIT) reads it.

use std::collections::HashMap;

/// One line of it. Seconds, counted from the beginning of the recording.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Entry {
    pub file: String,
    pub name: String,
    pub from: f32,
    /// Up to here it must not be stretched.
    pub fixed: f32,
    /// The end; below zero, so far before the recording's own.
    pub to: f32,
    /// Where the note begins.
    pub meet: f32,
    pub overlap: f32,
}

/// What can be read of it: a line that makes no sense is left out, as every
/// program that reads these does.
pub(crate) fn read(text: &str) -> Vec<Entry> {
    text.lines().filter_map(line).collect()
}

fn line(line: &str) -> Option<Entry> {
    let (file, rest) = line.trim().split_once('=')?;
    let mut parts = rest.split(',');
    let name = parts.next()?.trim();
    let mut ms = || {
        let text = parts.next().unwrap_or("").trim();
        let value: f32 = text.parse().unwrap_or(0.0);
        // An hour is more than anybody means.
        Some(value / 1000.0).filter(|v| v.abs() < 3600.0)
    };
    let (offset, consonant, cutoff) = (ms()?.max(0.0), ms()?.max(0.0), ms()?);
    let (ahead, overlap) = (ms()?.max(0.0), ms()?);
    let name = match name {
        "" => file.rsplit(['/', '\\']).next()?.rsplit_once('.')?.0,
        name => name,
    };
    Some(Entry {
        file: file.replace('\\', "/"),
        name: name.to_string(),
        from: offset,
        fixed: offset + consonant,
        to: if cutoff < 0.0 {
            offset - cutoff
        } else {
            -cutoff.max(1e-6)
        },
        meet: offset + ahead,
        overlap: overlap.clamp(0.0, 0.2),
    })
}

/// `prefix.map`: for each key of the piano, what is put before and after a name
/// to have it as it was recorded near there.
pub(crate) fn registers(text: &str) -> HashMap<u8, (String, String)> {
    let mut out = HashMap::new();
    for line in text.lines() {
        let mut parts = line.trim_end_matches(['\r', '\n']).split('\t');
        let Some(key) = parts.next().and_then(key) else {
            continue;
        };
        let mut part = || parts.next().unwrap_or("").to_string();
        out.insert(key, (part(), part()));
    }
    out
}

/// `C#4` as a MIDI note.
fn key(name: &str) -> Option<u8> {
    let name = name.trim();
    let mut letters = name.chars();
    let letter = match letters.next()?.to_ascii_uppercase() {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let rest = letters.as_str();
    let (sharp, octave) = match rest.strip_prefix('#') {
        Some(rest) => (1, rest),
        None => (0, rest),
    };
    let octave: i32 = octave.parse().ok().filter(|o| (-1..=9).contains(o))?;
    u8::try_from((octave + 1) * 12 + letter + sharp).ok()
}

/// A `.frq` file: the pitch of a recording as UTAU found it, every so many
/// samples. In hertz every [`HOP`](crate::sound::HOP).
pub(crate) fn pitch(file: &[u8], rate: f32) -> Option<Vec<f32>> {
    let mut b = crate::bytes::Bytes::new(file);
    if b.take(8)? != b"FREQ0003" {
        return None;
    }
    let every = b.i32().filter(|n| (16..=8192).contains(n))? as f32;
    let _average = b.f64()?;
    b.take(16)?;
    let n = usize::try_from(b.i32()?).ok()?.min(b.left() / 16);
    let mut found = Vec::with_capacity(n);
    for _ in 0..n {
        let hz = b.f64()? as f32;
        b.f64()?;
        found.push(if (50.0..1200.0).contains(&hz) {
            hz
        } else {
            0.0
        });
    }
    if found.iter().all(|&hz| hz == 0.0) {
        return None;
    }
    let seconds = n as f32 * every / rate;
    let frames = (seconds / crate::sound::HOP) as usize;
    let at = |f: usize| (f as f32 * crate::sound::HOP * rate / every) as usize;
    Some((0..frames).map(|f| found[at(f).min(n - 1)]).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_says_where_a_syllable_is() {
        let all = read(
            "a.wav=- か,100,80,-300,60,20\r\n_あ.wav=,5,,50,,\nrubbish\nb.wav=x,1e30,nan,inf,,",
        );
        assert_eq!(all.len(), 2);
        let ka = &all[0];
        assert_eq!((ka.file.as_str(), ka.name.as_str()), ("a.wav", "- か"));
        assert!((ka.from - 0.1).abs() < 1e-6 && (ka.meet - 0.16).abs() < 1e-6);
        assert!((ka.fixed - 0.18).abs() < 1e-6 && (ka.to - 0.4).abs() < 1e-6);
        assert_eq!(all[1].name, "_あ");
        assert!((all[1].to + 0.05).abs() < 1e-6);
    }

    #[test]
    fn the_registers_of_a_bank_are_told_apart_by_key() {
        let map = registers("C4\t\t_low\nC#5\thi \t\nH2\tx\ty\n");
        assert_eq!(map[&60], (String::new(), "_low".into()));
        assert_eq!(map[&73], ("hi ".into(), String::new()));
        assert_eq!(map.len(), 2);
    }
}
