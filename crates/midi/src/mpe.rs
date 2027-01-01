//! **Keyboards that bend every note by itself** (MPE): a Seaboard, a LinnStrument, a
//! Continuum.
//!
//! MIDI bends a channel, not a note, so such a keyboard puts each note on a channel of its
//! own and bends that. To everything here a channel is a part of a band, and a note has a
//! bend of its own; so a [`Reader`] stands between the port and the rest and says what
//! comes in the other way: all the notes on one channel, and with each what its finger
//! does to it ([`lean`]).
//!
//! A keyboard says that it is one when it is plugged in, with registered parameter 6, and
//! is believed. Many say it only when told to or never, so a [`Reader`] can be told too.

use crate::RawMidi;

/// How far a whole bend of one note goes until the keyboard says otherwise, in semitones.
const RANGE: f32 = 48.0;
/// The furthest a note is bent here, in semitones either way.
pub const MOST: f32 = 24.0;
/// The middle of fourteen bits.
const MIDDLE: f32 = 8192.0;

/// What a finger does to its own note: the message that says it, which is none of MIDI's.
/// A status byte has its top bit set. These begin with one that has not, but for how hard
/// the key is pressed, which MIDI can say.
pub mod lean {
    use super::{RawMidi, MIDDLE, MOST};

    /// Marks the message that says how far forward a finger has slid.
    const SLID: u8 = 0xF4;

    /// Note `pitch` bent by so many semitones.
    pub fn bent(like: &RawMidi, pitch: u8, semitones: f32) -> RawMidi {
        let v = (semitones.clamp(-MOST, MOST) / MOST * (MIDDLE - 1.0) + MIDDLE).round() as u16;
        RawMidi { data: [(v >> 7) as u8 & 0x7f, pitch & 0x7f, v as u8 & 0x7f], len: 3, ..*like }
    }

    pub fn slid(like: &RawMidi, pitch: u8, by: u8) -> RawMidi {
        RawMidi { data: [SLID, pitch & 0x7f, by & 0x7f], len: 3, ..*like }
    }

    pub fn pressed(like: &RawMidi, pitch: u8, by: u8) -> RawMidi {
        RawMidi { data: [0xA0, pitch & 0x7f, by & 0x7f], len: 3, ..*like }
    }

    /// The note and how far it is bent, in semitones, if that is what `m` says.
    pub fn is_bent(m: &RawMidi) -> Option<(u8, f32)> {
        let v = f32::from(u16::from(m.data[0] & 0x7f) << 7 | u16::from(m.data[2] & 0x7f));
        (m.len == 3 && m.data[0] < 0x80)
            .then(|| (m.data[1] & 0x7f, (v - MIDDLE) / (MIDDLE - 1.0) * MOST))
    }

    /// Likewise how far forward its finger is, `0..=127`.
    pub fn is_slid(m: &RawMidi) -> Option<(u8, u8)> {
        (m.len == 3 && m.data[0] == SLID).then_some((m.data[1] & 0x7f, m.data[2] & 0x7f))
    }
}

/// One channel: the notes on it, and where its finger is.
#[derive(Clone, Copy, Debug)]
struct Finger {
    /// A bit for each key that is down and was passed on as one of this keyboard's.
    down: u128,
    /// In semitones.
    bend: f32,
    /// How far up the key the finger is, and how far it was as it came down.
    up: u8,
    began: u8,
    pressed: u8,
    /// The registered parameter being set, if it is one.
    setting: [u8; 2],
}

impl Finger {
    const fn new() -> Self {
        Self { down: 0, bend: 0.0, up: 0, began: 0, pressed: 0, setting: [127; 2] }
    }

    /// How far it has gone up the key since it came down, of what there was to go. Where
    /// it lands is chance, and no note should begin with the wheel half up for it.
    fn slid(&self) -> u8 {
        let most = 127 - self.began.min(126);
        (u32::from(self.up.saturating_sub(self.began)) * 127 / u32::from(most)) as u8
    }
}

/// What one port says, in the terms of everything here. See the [module](self).
#[derive(Clone, Debug)]
pub struct Reader {
    /// It was told that it is such a keyboard.
    told: bool,
    /// How many channels from the second up have a note each, and how many from the last
    /// but one down.
    zones: [u8; 2],
    ranges: [f32; 2],
    fingers: [Finger; 16],
}

impl Default for Reader {
    fn default() -> Self {
        Self { told: false, zones: [0; 2], ranges: [RANGE; 2], fingers: [Finger::new(); 16] }
    }
}

impl Reader {
    /// Whether what comes is read as such a keyboard's whatever it says of itself.
    pub fn tell(&mut self, told: bool) {
        self.told = told;
    }

    /// Whether the keyboard has said that it is one.
    pub fn says(&self) -> bool {
        self.zones != [0; 2]
    }

    /// The zones there are: what it says, or where it says nothing and is one, all of it.
    fn zones(&self) -> [u8; 2] {
        match self.told && !self.says() {
            true => [15, 0],
            false => self.zones,
        }
    }

    /// Which zone `channel` is in, and whether it has notes of its own there.
    fn zone(&self, channel: u8) -> Option<(usize, bool)> {
        let [low, high] = self.zones();
        match channel {
            0 if low > 0 => Some((0, false)),
            15 if high > 0 => Some((1, false)),
            c if (1..=low).contains(&c) => Some((0, true)),
            c if c < 15 && c + high >= 15 => Some((1, true)),
            _ => None,
        }
    }

    /// The channel all of a zone is on from here.
    fn home(&self, zone: usize) -> u8 {
        match zone == 1 && self.zones()[0] > 0 {
            true => 15,
            false => 0,
        }
    }

    /// Hear `raw` and pass on what it comes to.
    pub fn hear(&mut self, raw: RawMidi, mut on: impl FnMut(RawMidi)) {
        let [status, d1, d2] = [raw.data[0], raw.data[1] & 0x7f, raw.data[2] & 0x7f];
        let channel = status & 0x0f;
        let c = usize::from(channel);
        if raw.len == 0 || !(0x80..0xF0).contains(&status) {
            return on(raw);
        }
        if status & 0xF0 == 0xB0 && self.set(channel, d1, d2) {
            return;
        }
        let bit = 1u128 << d1;
        // One that was passed on as such a keyboard's ends as one, whatever it is now.
        let ends = matches!(status & 0xF0, 0x80) || status & 0xF0 == 0x90 && d2 == 0;
        let had = self.fingers[c].down & bit != 0;
        let Some((zone, own)) = self.zone(channel) else {
            if ends && had {
                self.fingers[c].down &= !bit;
                return on(at(raw, 0));
            }
            return on(raw);
        };
        let home = self.home(zone);
        let finger = &mut self.fingers[c];
        match status & 0xF0 {
            // It began before this was known to be such a keyboard.
            _ if ends && !had => on(raw),
            _ if ends => {
                finger.down &= !bit;
                // Two fingers can be on one key's note, on a keyboard of strings. It
                // sounds until the last of them is up.
                let others = self.fingers.iter().any(|f| f.down & bit != 0);
                if !others {
                    on(at(raw, home));
                }
            }
            0x90 => {
                finger.down |= bit;
                finger.began = finger.up;
                on(at(raw, home));
                if own && finger.bend != 0.0 {
                    on(lean::bent(&raw, d1, finger.bend));
                }
                if own && finger.pressed > 0 {
                    on(lean::pressed(&raw, d1, finger.pressed));
                }
            }
            0xE0 if own => {
                let v = f32::from(u16::from(d2) << 7 | u16::from(d1));
                finger.bend = (v - MIDDLE) / MIDDLE * self.ranges[zone];
                each(finger.down, |pitch| on(lean::bent(&raw, pitch, finger.bend)));
            }
            0xD0 if own => {
                finger.pressed = d1;
                each(finger.down, |pitch| on(lean::pressed(&raw, pitch, d1)));
            }
            0xB0 if own && d1 == 74 => {
                let was = finger.slid();
                finger.up = d2;
                if finger.slid() != was {
                    each(finger.down, |pitch| on(lean::slid(&raw, pitch, finger.slid())));
                }
            }
            _ => on(at(raw, home)),
        }
    }

    /// Take a controller that sets a registered parameter, if it is one that is read here.
    fn set(&mut self, channel: u8, controller: u8, value: u8) -> bool {
        let c = usize::from(channel);
        let inside = self.zone(channel);
        let setting = &mut self.fingers[c].setting;
        match controller {
            101 => setting[0] = value,
            100 => setting[1] = value,
            // How many channels there are, which only the first or the last can say.
            6 if *setting == [0, 6] && matches!(channel, 0 | 15) => {
                let (this, other) = (usize::from(channel == 15), usize::from(channel == 0));
                self.zones[this] = value.min(15);
                // The one said last has what it asks for.
                let left = 14u8.saturating_sub(self.zones[this]);
                self.zones[other] = self.zones[other].min(left);
                self.ranges[this] = RANGE;
                return true;
            }
            6 if *setting == [0, 0] => {
                if let Some((zone, true)) = inside {
                    self.ranges[zone] = f32::from(value);
                    return true;
                }
            }
            _ => {}
        }
        inside.is_some() && matches!(controller, 6 | 38 | 100 | 101)
    }
}

/// The same message on another channel.
fn at(raw: RawMidi, channel: u8) -> RawMidi {
    let data = [raw.data[0] & 0xF0 | channel, raw.data[1], raw.data[2]];
    RawMidi { data, ..raw }
}

fn each(mut keys: u128, mut f: impl FnMut(u8)) {
    while keys != 0 {
        f(keys.trailing_zeros() as u8);
        keys &= keys - 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(data: [u8; 3]) -> RawMidi {
        RawMidi { frame: 7, data, len: 3 }
    }

    fn say(r: &mut Reader, data: [u8; 3]) -> Vec<[u8; 3]> {
        let mut out = Vec::new();
        r.hear(raw(data), |m| out.push(m.data));
        out
    }

    /// The one bend that `data` comes to.
    fn bend(r: &mut Reader, data: [u8; 3]) -> (u8, f32) {
        let mut out = Vec::new();
        r.hear(raw(data), |m| out.push(lean::is_bent(&m).expect("a bend")));
        assert_eq!(out.len(), 1);
        out[0]
    }

    fn plugged_in(channels: u8) -> Reader {
        let mut r = Reader::default();
        for data in [[0xB0, 101, 0], [0xB0, 100, 6], [0xB0, 6, channels]] {
            say(&mut r, data);
        }
        assert!(r.says());
        r
    }

    #[test]
    fn any_other_keyboard_is_passed_on_as_it_is() {
        let mut r = Reader::default();
        for data in [[0x92, 60, 90], [0xE2, 0, 80], [0xB2, 74, 90], [0xD2, 9, 0], [0x82, 60, 0]] {
            assert_eq!(say(&mut r, data), [data]);
        }
    }

    #[test]
    fn each_finger_bends_its_own_note() {
        let mut r = plugged_in(15);
        assert_eq!(say(&mut r, [0x91, 60, 90]), [[0x90, 60, 90]]);
        assert_eq!(say(&mut r, [0x92, 64, 80]), [[0x90, 64, 80]]);
        // A 48th of the way up is a semitone.
        let (pitch, by) = bend(&mut r, [0xE2, 0x2B, 0x41]);
        assert!(pitch == 64 && (by - 1.0).abs() < 0.01, "{by}");
        assert_eq!(say(&mut r, [0xD1, 50, 0]), [[0xA0, 60, 50]]);
        assert_eq!(say(&mut r, [0x81, 60, 30]), [[0x80, 60, 30]]);
        assert_eq!(say(&mut r, [0xE1, 0, 80]).len(), 0, "nothing is down on it");
        // The next one begins where the finger is already.
        let next = say(&mut r, [0x91, 62, 90]);
        assert_eq!((next[0], next[1][1], next[2]), ([0x90, 62, 90], 62, [0xA0, 62, 50]));
        // What is said to all of them is for all of them.
        assert_eq!(say(&mut r, [0xE0, 0, 70]), [[0xE0, 0, 70]]);
        assert_eq!(say(&mut r, [0xB0, 64, 127]), [[0xB0, 64, 127]]);
    }

    #[test]
    fn a_slide_counts_from_where_the_finger_came_down() {
        let mut r = Reader::default();
        r.tell(true);
        assert!(!r.says());
        assert!(say(&mut r, [0xB3, 74, 63]).is_empty());
        assert_eq!(say(&mut r, [0x93, 60, 90]), [[0x90, 60, 90]]);
        assert_eq!(say(&mut r, [0xB3, 74, 95]), [[0xF4, 60, 63]]);
        assert_eq!(say(&mut r, [0xB3, 74, 127]), [[0xF4, 60, 127]]);
        assert_eq!(say(&mut r, [0xB3, 74, 20]), [[0xF4, 60, 0]]);
    }

    #[test]
    fn the_range_is_what_the_keyboard_says() {
        let mut r = plugged_in(8);
        for data in [[0xB1, 101, 0], [0xB1, 100, 0], [0xB1, 6, 12]] {
            assert!(say(&mut r, data).is_empty());
        }
        say(&mut r, [0x92, 64, 80]);
        let (_, by) = bend(&mut r, [0xE2, 0, 96]);
        assert!((by - 6.0).abs() < 0.01, "{by}");
        // Channel 10 is none of its eight.
        assert_eq!(say(&mut r, [0x99, 64, 80]), [[0x99, 64, 80]]);
    }

    #[test]
    fn a_note_two_fingers_hold_sounds_until_both_are_up() {
        let mut r = plugged_in(15);
        say(&mut r, [0x91, 60, 90]);
        say(&mut r, [0x92, 60, 90]);
        assert!(say(&mut r, [0x81, 60, 0]).is_empty());
        assert_eq!(say(&mut r, [0x92, 60, 0]), [[0x90, 60, 0]]);
    }

    #[test]
    fn a_note_that_is_down_as_it_is_told_otherwise_still_ends() {
        let mut r = Reader::default();
        r.tell(true);
        say(&mut r, [0x95, 60, 90]);
        r.tell(false);
        assert_eq!(say(&mut r, [0x85, 60, 0]), [[0x80, 60, 0]]);
        say(&mut r, [0x95, 60, 90]);
        r.tell(true);
        assert_eq!(say(&mut r, [0x85, 60, 0]).len(), 1);
    }

    #[test]
    fn two_zones_are_two_parts() {
        let mut r = plugged_in(7);
        for data in [[0xBF, 101, 0], [0xBF, 100, 6], [0xBF, 6, 7]] {
            say(&mut r, data);
        }
        assert_eq!(say(&mut r, [0x91, 60, 90]), [[0x90, 60, 90]]);
        assert_eq!(say(&mut r, [0x9E, 72, 90]), [[0x9F, 72, 90]]);
        assert_eq!(say(&mut r, [0x98, 72, 90]), [[0x9F, 72, 90]], "the lowest of the upper");
    }

    #[test]
    fn a_bend_says_the_same_going_in_and_coming_out() {
        for by in [-24.0f32, -1.0, 0.0, 0.07, 12.0, 24.0] {
            let (pitch, back) = lean::is_bent(&lean::bent(&raw([0; 3]), 61, by)).unwrap();
            assert!(pitch == 61 && (back - by).abs() < 0.002, "{by} {back}");
        }
    }
}
