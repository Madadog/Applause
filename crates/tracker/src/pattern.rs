//! Tracker data model: notes, effects, the pattern grid, and small helpers.
//!
//! Plain data, no audio and no UI. It is the *editing surface* and not the
//! music: what gets saved is the document the grid is mirrored into, which is
//! why nothing here is serializable.

pub const N_CHANNELS: usize = 4;
pub const N_ROWS: usize = 64;
/// Sub-columns within one channel: note, effect-command, param-hi, param-lo.
pub const SUBCOLS: usize = 4;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Note {
    Empty,
    Off,
    On(u8), // MIDI note number (60 = C-4)
}

#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub struct Effect {
    pub cmd: u8,   // 0x0 ..= 0xF
    pub param: u8, // 0x00 ..= 0xFF
}

impl Effect {
    pub fn is_empty(&self) -> bool {
        self.cmd == 0 && self.param == 0
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct Cell {
    pub note: Note,
    pub effect: Effect,
}

impl Default for Cell {
    fn default() -> Self {
        Self {
            note: Note::Empty,
            effect: Effect::default(),
        }
    }
}

pub type Pattern = [[Cell; N_CHANNELS]; N_ROWS];

pub fn empty_pattern() -> Pattern {
    [[Cell::default(); N_CHANNELS]; N_ROWS]
}

const NAMES: [&str; 12] = [
    "C-", "C#", "D-", "D#", "E-", "F-", "F#", "G-", "G#", "A-", "A#", "B-",
];

pub fn note_str(note: Note) -> String {
    match note {
        Note::Empty => "---".into(),
        Note::Off => "===".into(),
        Note::On(n) => {
            let n = n as i32;
            format!("{}{}", NAMES[(n % 12) as usize], n / 12 - 1)
        }
    }
}

pub fn effect_str(e: Effect) -> String {
    if e.is_empty() {
        "...".into()
    } else {
        format!("{:X}{:02X}", e.cmd & 0xF, e.param)
    }
}

/// Map a key to `(semitone 0..11, octave_shift)` for note entry,
/// FastTracker-style: the `z` row is the base octave, the `q` row one above.
pub fn piano(c: char) -> Option<(i32, i32)> {
    Some(match c {
        'z' => (0, 0),
        's' => (1, 0),
        'x' => (2, 0),
        'd' => (3, 0),
        'c' => (4, 0),
        'v' => (5, 0),
        'g' => (6, 0),
        'b' => (7, 0),
        'h' => (8, 0),
        'n' => (9, 0),
        'j' => (10, 0),
        'm' => (11, 0),
        'q' => (0, 1),
        '2' => (1, 1),
        'w' => (2, 1),
        '3' => (3, 1),
        'e' => (4, 1),
        'r' => (5, 1),
        '5' => (6, 1),
        't' => (7, 1),
        '6' => (8, 1),
        'y' => (9, 1),
        '7' => (10, 1),
        'u' => (11, 1),
        _ => return None,
    })
}

/// Parse a single hex digit (for effect entry).
pub fn hex(c: char) -> Option<u8> {
    c.to_digit(16).map(|d| d as u8)
}
