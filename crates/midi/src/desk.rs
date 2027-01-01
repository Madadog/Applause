//! **A mixer with motor faders**, as most of them speak: the Mackie Control protocol, and
//! nothing of what anything on it is for.
//!
//! One box has eight strips. Each is a fader that moves by itself and knows when it is
//! touched, a dial without an end and a ring of lamps round it, four buttons with a lamp in
//! each, and seven letters on each of two lines. The first box also has the master's fader, a
//! wheel, a clock and the rest of the buttons. Every button and its lamp are one number, and so
//! is a strip that is touched.
//!
//! [`heard`] says what a message from it means. What it shows is a [`Face`], and [`Told`] says
//! only as much of one as is new.

/// The strips of one box.
pub const STRIPS: usize = 8;
/// The master's fader, after them.
pub const MASTER: usize = 8;
/// The letters a strip has on a line. The last is best left empty, for the next begins there.
pub const LETTERS: usize = 7;
/// As many lamps as there are numbers of them.
const LAMPS: usize = 128;
/// From the foot of a fader to its top.
const TOP: f32 = 16_383.0;

/// The buttons by number. Of those a strip has, the first strip's.
pub mod button {
    pub const ARM: u8 = 0;
    pub const SOLO: u8 = 8;
    pub const MUTE: u8 = 16;
    pub const SELECT: u8 = 24;
    /// The dial, pressed.
    pub const DIAL: u8 = 32;
    pub const TRACK: u8 = 40;
    pub const SEND: u8 = 41;
    pub const PAN: u8 = 42;
    pub const PLUGIN: u8 = 43;
    pub const EQ: u8 = 44;
    pub const INSTRUMENT: u8 = 45;
    pub const BANK_LEFT: u8 = 46;
    pub const BANK_RIGHT: u8 = 47;
    pub const STRIP_LEFT: u8 = 48;
    pub const STRIP_RIGHT: u8 = 49;
    pub const FLIP: u8 = 50;
    pub const EVERY: u8 = 51;
    pub const CLOCK: u8 = 53;
    /// The first of eight.
    pub const F1: u8 = 54;
    pub const MIDI_TRACKS: u8 = 62;
    pub const AUDIO_TRACKS: u8 = 64;
    pub const BUSES: u8 = 67;
    pub const SHIFT: u8 = 70;
    pub const READ: u8 = 74;
    pub const WRITE: u8 = 75;
    pub const TOUCH: u8 = 77;
    pub const LATCH: u8 = 78;
    pub const SAVE: u8 = 80;
    pub const UNDO: u8 = 81;
    pub const MARKER: u8 = 84;
    pub const CYCLE: u8 = 86;
    pub const CLICK: u8 = 89;
    /// Every solo off.
    pub const SOLOS: u8 = 90;
    pub const REWIND: u8 = 91;
    pub const FORWARD: u8 = 92;
    pub const STOP: u8 = 93;
    pub const PLAY: u8 = 94;
    pub const RECORD: u8 = 95;
    pub const UP: u8 = 96;
    pub const DOWN: u8 = 97;
    pub const LEFT: u8 = 98;
    pub const RIGHT: u8 = 99;
    /// The two foot switches.
    pub const FOOT: u8 = 102;
    /// A finger on a fader, and after the eight on the master's.
    pub const FINGER: u8 = 104;
    /// What the clock shows: time, or bars.
    pub const SHOWS_TIME: u8 = 113;
    pub const SHOWS_BARS: u8 = 114;
    /// Something is soloed.
    pub const ANY_SOLO: u8 = 115;
}

/// What was done on a box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Heard {
    /// A fader is at `at` of its way, 0 to 1. Strip 8 is the master.
    Fader { strip: usize, at: f32 },
    /// A finger is on a fader, or off it again.
    Finger { strip: usize, on: bool },
    /// A dial, by so many clicks, to the right above nothing.
    Dial { strip: usize, by: i32 },
    Wheel(i32),
    Button { which: u8, down: bool },
}

/// What a message means, if anything.
pub fn heard(data: [u8; 3]) -> Option<Heard> {
    let [status, a, b] = data;
    let by = || {
        let clicks = i32::from(b & 0x3f);
        if b & 0x40 == 0 { clicks } else { -clicks }
    };
    Some(match (status & 0xF0, a) {
        (0xE0, _) => {
            let strip = usize::from(status & 15);
            let at = f32::from(u16::from(b & 127) << 7 | u16::from(a & 127)) / TOP;
            (strip <= MASTER).then_some(Heard::Fader { strip, at })?
        }
        // The same button let go of: a note that is off, or one of no strength.
        (0x80 | 0x90, _) => {
            let down = status & 0xF0 == 0x90 && b > 0;
            match a.checked_sub(button::FINGER).map(usize::from) {
                Some(strip) if strip <= MASTER => Heard::Finger { strip, on: down },
                _ => Heard::Button { which: a, down },
            }
        }
        (0xB0, 16..=23) => Heard::Dial { strip: usize::from(a - 16), by: by() },
        (0xB0, 60) => Heard::Wheel(by()),
        _ => return None,
    })
}

/// How a ring of eleven lamps shows a number.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Ring {
    #[default]
    Off,
    /// One lamp, where it is from 0 to 1.
    Dot(f32),
    /// From the middle to there: a pan.
    Middle(f32),
    /// From the left to there.
    Fill(f32),
}

impl Ring {
    fn byte(self) -> u8 {
        let lamp = |at: f32| 1 + (at.clamp(0.0, 1.0) * 10.0).round() as u8;
        match self {
            Ring::Off => 0,
            Ring::Dot(at) => lamp(at),
            Ring::Middle(at) => 0x10 | lamp(at),
            Ring::Fill(at) => 0x20 | lamp(at),
        }
    }
}

/// The colour behind the letters of a strip, on a box that has it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tint(u8);

impl Tint {
    pub const WHITE: Tint = Tint(7);

    /// The nearest to `rgb` of the eight there are, black being no light at all.
    pub fn near(rgb: [u8; 3]) -> Tint {
        let most = f32::from(rgb.into_iter().max().unwrap_or(0));
        let least = f32::from(rgb.into_iter().min().unwrap_or(0));
        if most - least <= most * 0.15 {
            return Tint::WHITE;
        }
        let half = (most + least) / 2.0;
        let bit = |k: usize| u8::from(f32::from(rgb[k]) > half) << k;
        Tint(bit(0) | bit(1) | bit(2))
    }
}

/// Everything there is to see on one box.
#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    /// 0 to 1, the master's last.
    pub faders: [f32; STRIPS + 1],
    pub rings: [Ring; STRIPS],
    /// By the number of the button it is in.
    pub lamps: [bool; LAMPS],
    /// The two lines over each strip.
    pub text: [[String; STRIPS]; 2],
    pub tints: [Tint; STRIPS],
    /// The clock, and which of its digits have a dot after them, a bit each, the leftmost the lowest.
    pub clock: [char; 10],
    pub dots: u16,
    /// The two letters beside it.
    pub page: [char; 2],
}

impl Default for Face {
    fn default() -> Self {
        Self {
            faders: [0.0; STRIPS + 1],
            rings: Default::default(),
            lamps: [false; LAMPS],
            text: Default::default(),
            tints: Default::default(),
            clock: [' '; 10],
            dots: 0,
            page: [' '; 2],
        }
    }
}

/// What a box has been told, and so what is on it.
pub struct Told {
    /// Every number that was sent, by what it is for; nothing, to one that has just been
    /// plugged in.
    faders: [Option<u16>; STRIPS + 1],
    rings: [Option<u8>; STRIPS],
    lamps: [Option<bool>; LAMPS],
    text: [[Option<[u8; LETTERS]>; STRIPS]; 2],
    tints: Option<[Tint; STRIPS]>,
    digits: [Option<u8>; 12],
}

impl Default for Told {
    fn default() -> Self {
        Self {
            faders: Default::default(),
            rings: Default::default(),
            lamps: [None; LAMPS],
            text: Default::default(),
            tints: None,
            digits: Default::default(),
        }
    }
}

impl Told {
    /// What there is to say for `face` to be on it, a message at a time. The faders that are
    /// `held` are not pushed against the hand that is on them, and go where they belong once it
    /// is off.
    pub fn say(&mut self, face: &Face, held: u16, mut out: impl FnMut(&[u8])) {
        for (k, at) in face.faders.iter().enumerate() {
            if held >> k & 1 == 1 {
                // Wherever it is left, it is not where it was last sent.
                self.faders[k] = None;
                continue;
            }
            let to = (at.clamp(0.0, 1.0) * TOP).round() as u16;
            if self.faders[k].replace(to) != Some(to) {
                out(&[0xE0 | k as u8, (to & 127) as u8, (to >> 7) as u8]);
            }
        }
        for (k, ring) in face.rings.iter().enumerate() {
            let to = ring.byte();
            if self.rings[k].replace(to) != Some(to) {
                out(&[0xB0, 48 + k as u8, to]);
            }
        }
        for (k, on) in face.lamps.iter().enumerate() {
            // A finger is no lamp.
            if (usize::from(button::FINGER)..=112).contains(&k) {
                continue;
            }
            if self.lamps[k].replace(*on) != Some(*on) && (*on || k <= usize::from(button::ANY_SOLO)) {
                out(&[0x90, k as u8, if *on { 127 } else { 0 }]);
            }
        }
        for (line, strips) in face.text.iter().enumerate() {
            for (k, text) in strips.iter().enumerate() {
                let to = letters(text);
                if self.text[line][k].replace(to) == Some(to) {
                    continue;
                }
                let at = (line * STRIPS + k) * LETTERS;
                let mut said = vec![0x12, at as u8];
                said.extend(to);
                by_name(&said, &mut out);
            }
        }
        if self.tints.replace(face.tints) != Some(face.tints) {
            let mut said = vec![0x72];
            said.extend(face.tints.map(|t| t.0));
            by_name(&said, &mut out);
        }
        // From the right, and the two letters after them.
        let clock = face.clock.iter().rev().enumerate().map(|(k, c)| (k, *c, face.dots >> (9 - k) & 1 == 1));
        let page = face.page.iter().rev().enumerate().map(|(k, c)| (10 + k, *c, false));
        for (k, c, dot) in clock.chain(page) {
            let to = digit(c) | if dot { 0x40 } else { 0 };
            if self.digits[k].replace(to) != Some(to) {
                out(&[0xB0, 64 + k as u8, to]);
            }
        }
    }
}

/// How loud a strip is. It falls by itself, so it is said again and again.
pub fn meter(strip: usize, db: f32) -> [u8; 2] {
    let lamps = [-50.0, -42.0, -36.0, -30.0, -24.0, -18.0, -14.0, -10.0, -8.0, -6.0, -4.0, -2.0];
    let level = match db >= 0.0 {
        // The red one, which stays until it is put out.
        true => 14,
        false => lamps.iter().take_while(|lamp| db >= **lamp).count() as u8,
    };
    [0xD0, (strip as u8) << 4 | level]
}

/// The red lamp of a strip's meter out again.
pub fn forgive(strip: usize) -> [u8; 2] {
    [0xD0, (strip as u8) << 4 | 15]
}

/// A message only Mackie's box understands, and those that say they are one. An extension has
/// another name, and what is not for it is passed over, so each is told both.
fn by_name(said: &[u8], out: &mut impl FnMut(&[u8])) {
    for name in [0x14, 0x15] {
        let mut whole = vec![0xF0, 0, 0, 0x66, name];
        whole.extend(said);
        whole.push(0xF7);
        out(&whole);
    }
}

fn letters(text: &str) -> [u8; LETTERS] {
    let mut to = [b' '; LETTERS];
    for (to, c) in to.iter_mut().zip(text.chars()) {
        *to = plain(c);
    }
    to
}

/// The letter such a display has for `c`: an ä is an a to it.
fn plain(c: char) -> u8 {
    match c {
        ' '..='~' => c as u8,
        'à'..='å' => b'a',
        'À'..='Å' => b'A',
        'ç' => b'c',
        'è'..='ë' => b'e',
        'È'..='Ë' => b'E',
        'ì'..='ï' => b'i',
        'ñ' => b'n',
        'ò'..='ö' | 'ø' => b'o',
        'Ò'..='Ö' | 'Ø' => b'O',
        'ù'..='ü' => b'u',
        'Ù'..='Ü' => b'U',
        'ß' => b's',
        '−' | '–' | '—' => b'-',
        '♯' => b'#',
        '♭' => b'b',
        '∞' => b'~',
        _ => b'?',
    }
}

/// A letter as the clock has it: capitals, and numbers where they are.
fn digit(c: char) -> u8 {
    match c.to_ascii_uppercase() {
        c @ '@'..='_' => c as u8 - 0x40,
        c @ ' '..='?' => c as u8,
        _ => b' ',
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(told: &mut Told, face: &Face, held: u16) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        told.say(face, held, |m| out.push(m.to_vec()));
        out
    }

    #[test]
    fn what_is_done_on_it_is_understood() {
        assert_eq!(heard([0xE0, 0x7f, 0x7f]), Some(Heard::Fader { strip: 0, at: 1.0 }));
        assert_eq!(heard([0xE8, 0, 0]), Some(Heard::Fader { strip: MASTER, at: 0.0 }));
        assert_eq!(heard([0xE9, 0, 0]), None);
        assert_eq!(heard([0xB0, 18, 3]), Some(Heard::Dial { strip: 2, by: 3 }));
        assert_eq!(heard([0xB0, 23, 0x42]), Some(Heard::Dial { strip: 7, by: -2 }));
        assert_eq!(heard([0xB0, 60, 0x41]), Some(Heard::Wheel(-1)));
        assert_eq!(heard([0x90, 94, 127]), Some(Heard::Button { which: button::PLAY, down: true }));
        assert_eq!(heard([0x90, 94, 0]), Some(Heard::Button { which: button::PLAY, down: false }));
        assert_eq!(heard([0x80, 94, 64]), Some(Heard::Button { which: button::PLAY, down: false }));
        assert_eq!(heard([0x90, 112, 127]), Some(Heard::Finger { strip: MASTER, on: true }));
        assert_eq!(heard([0xD0, 1, 0]), None);
    }

    #[test]
    fn only_what_is_new_is_said() {
        let (mut told, mut face) = (Told::default(), Face::default());
        face.faders[2] = 1.0;
        face.text[0][1] = "Bässe and more".into();
        let first = said(&mut told, &face, 0);
        assert!(first.contains(&vec![0xE2, 127, 127]), "a fader");
        let line = [&[0xF0, 0, 0, 0x66, 0x14, 0x12, 7][..], b"Basse a", &[0xF7]].concat();
        assert!(first.contains(&line), "seven letters, from the seventh place");
        assert!(said(&mut told, &face, 0).is_empty(), "and then there is nothing to say");

        face.lamps[usize::from(button::PLAY)] = true;
        face.rings[0] = Ring::Middle(0.5);
        face.clock[9] = '7';
        face.dots = 1 << 9;
        assert_eq!(
            said(&mut told, &face, 0),
            [vec![0xB0, 48, 0x16], vec![0x90, 94, 127], vec![0xB0, 64, 0x40 | b'7']]
        );
    }

    #[test]
    fn a_fader_in_a_hand_is_let_be_and_goes_home_after() {
        let (mut told, mut face) = (Told::default(), Face::default());
        said(&mut told, &face, 0);
        face.faders[0] = 0.5;
        assert!(said(&mut told, &face, 1).is_empty());
        // Back where it was before it was touched, and the fader itself is not.
        face.faders[0] = 0.0;
        assert_eq!(said(&mut told, &face, 0), [vec![0xE0, 0, 0]]);
    }

    #[test]
    fn a_colour_is_the_nearest_there_is() {
        let of = |r, g, b| Tint::near([r, g, b]).0;
        assert_eq!([of(220, 40, 50), of(60, 200, 80), of(230, 200, 40)], [1, 2, 3]);
        assert_eq!([of(50, 90, 230), of(200, 60, 210), of(40, 200, 220)], [4, 5, 6]);
        assert_eq!([of(128, 128, 128), of(0, 0, 0)], [7, 7]);
    }

    #[test]
    fn a_meter_has_twelve_lamps_and_a_red_one() {
        assert_eq!(meter(1, -90.0), [0xD0, 0x10]);
        assert_eq!(meter(1, -1.0), [0xD0, 0x1C]);
        assert_eq!(meter(7, 0.1), [0xD0, 0x7E]);
        assert_eq!(forgive(7), [0xD0, 0x7F]);
    }
}
