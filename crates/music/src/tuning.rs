//! **Tunings**: which pitch each of the 128 keys sounds, where that is not twelve
//! equal steps to the octave, and intervals as ratios of whole numbers.
//!
//! A [`Scale`] is what a Scala file (`.scl`) holds: steps up from 1/1, the last of
//! which is where it begins again. [`Keys`] is what a keyboard mapping (`.kbm`)
//! holds: which key is 1/1, which key has which frequency, and, if the scale is not
//! simply laid out key after key, which step each key plays. The two of them are a
//! [`Tuning`].
//!
//! A **pitch** here is a key number with a fraction: 69 is 440 Hz, 69.5 is a
//! quarter tone above it, whatever tuning is in force.

mod library;
mod ratio;
mod scala;

use serde::{Deserialize, Serialize};

pub use library::{equal, library, named, Preset};
pub use ratio::{by_odd_limit, cents_said, chord, name_of, Ratio};

/// What key 60 sounds in twelve equal steps from A at 440 Hz.
pub const MIDDLE_C: f64 = 261.625_565_300_598_6;
/// The most steps a scale may have.
pub const MOST_STEPS: usize = 1024;
/// The furthest up a step of a scale may be, in cents: more than the 128 keys.
const FURTHEST: f64 = 24_000.0;

/// One step of a scale: how far it is above 1/1.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum Step {
    Ratio(u64, u64),
    Cents(f64),
}

impl Step {
    pub fn cents(self) -> f64 {
        match self {
            Step::Ratio(n, d) => 1200.0 * (n as f64 / d as f64).log2(),
            Step::Cents(c) => c,
        }
    }

    /// As it is written in a Scala file, which tells the two apart by the point.
    pub fn written(self) -> String {
        match self {
            Step::Ratio(n, d) => format!("{n}/{d}"),
            Step::Cents(c) => {
                let s = format!("{c:.6}");
                let s = s.trim_end_matches('0');
                match s.ends_with('.') {
                    true => format!("{s}0"),
                    false => s.to_string(),
                }
            }
        }
    }

    fn is_fine(self) -> bool {
        let fine = match self {
            Step::Ratio(n, d) => n > 0 && d > 0,
            Step::Cents(c) => c.is_finite(),
        };
        fine && self.cents().abs() <= FURTHEST
    }
}

/// The steps of a scale, without 1/1, the last of them where it begins again:
/// mostly the octave.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Scale {
    pub name: String,
    pub steps: Vec<Step>,
}

impl Scale {
    /// How many steps there are until it begins again.
    pub fn len(&self) -> usize {
        self.steps.len()
    }

    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    /// Where it begins again, in cents.
    pub fn period(&self) -> f64 {
        self.steps.last().map_or(1200.0, |s| s.cents())
    }

    /// How far `degree` is above 1/1, in cents, counting on past the last step and
    /// back below the first.
    pub fn cents(&self, degree: i32) -> f64 {
        let n = self.steps.len().max(1) as i32;
        let (times, step) = (degree.div_euclid(n), degree.rem_euclid(n));
        let within = match step {
            0 => 0.0,
            k => self.steps.get(k as usize - 1).map_or(0.0, |s| s.cents()),
        };
        f64::from(times) * self.period() + within
    }

    /// Why it cannot be played. `None` when it can.
    pub fn trouble(&self) -> Option<String> {
        if self.steps.is_empty() {
            return Some("a scale needs at least one step".into());
        }
        if self.steps.len() > MOST_STEPS {
            return Some(format!("a scale may have {MOST_STEPS} steps, this has {}", self.steps.len()));
        }
        if let Some(k) = self.steps.iter().position(|s| !s.is_fine()) {
            return Some(format!("step {} of the scale is not an interval", k + 1));
        }
        if self.period() <= 0.0 {
            return Some("the last step of a scale has to be above 1/1: it is where the scale begins again".into());
        }
        None
    }
}

/// Which step each key plays, and how high.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Keys {
    /// The key that plays 1/1.
    pub root: u8,
    /// A key, and the frequency it has.
    pub reference: u8,
    pub hz: f64,
    /// The keys that play at all.
    #[serde(default, skip_serializing_if = "is_first")]
    pub first: u8,
    #[serde(default = "last", skip_serializing_if = "is_last")]
    pub last: u8,
    /// From the root up, which step each key plays, over and over; `None` is a key
    /// that plays nothing. Empty is one step a key.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub map: Vec<Option<i32>>,
    /// How many steps the map goes up each time it begins again. 0 is as many as
    /// the scale has.
    #[serde(default, skip_serializing_if = "is_none")]
    pub octave: i32,
}

fn is_first(k: &u8) -> bool {
    *k == 0
}
fn last() -> u8 {
    127
}
fn is_last(k: &u8) -> bool {
    *k == 127
}
fn is_none(k: &i32) -> bool {
    *k == 0
}

impl Default for Keys {
    /// One step a key from middle C, which is as high as it always is.
    fn default() -> Self {
        Self {
            root: 60,
            reference: 60,
            hz: MIDDLE_C,
            first: 0,
            last: 127,
            map: Vec::new(),
            octave: 0,
        }
    }
}

/// A scale laid out over the keys.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Tuning {
    pub scale: Scale,
    #[serde(default)]
    pub keys: Keys,
}

/// Where a pitch is among the keys: the key nearest to it, and how far above
/// that key's own pitch it is, in cents.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Spot {
    pub key: u8,
    pub cents: f32,
}

/// A frequency as a pitch.
pub fn pitch_of(hz: f64) -> f64 {
    69.0 + 12.0 * (hz / 440.0).log2()
}

/// A pitch as a frequency.
pub fn hz_of(pitch: f64) -> f64 {
    440.0 * ((pitch - 69.0) / 12.0).exp2()
}

impl Tuning {
    pub fn new(scale: Scale) -> Self {
        Self { scale, keys: Keys::default() }
    }

    /// Why it cannot be played. `None` when it can.
    pub fn trouble(&self) -> Option<String> {
        if let Some(why) = self.scale.trouble() {
            return Some(why);
        }
        let k = &self.keys;
        if k.root > 127 || k.reference > 127 || k.first > 127 || k.last > 127 {
            return Some("keys are numbered 0 to 127".into());
        }
        if !k.hz.is_finite() || !(1.0..=20_000.0).contains(&k.hz) {
            return Some(format!("a key cannot be tuned to {} Hz", k.hz));
        }
        if k.map.len() > MOST_STEPS || k.octave.unsigned_abs() as usize > MOST_STEPS {
            return Some("the keyboard mapping is too long".into());
        }
        if k.map.iter().flatten().any(|d| d.unsigned_abs() as usize > MOST_STEPS * 8) {
            return Some("the keyboard mapping names a step that is too far away".into());
        }
        if self.laid(k.reference).is_none() {
            return Some(format!("key {} has the frequency, and the mapping gives it no step", k.reference));
        }
        None
    }

    /// The step `key` would play by the map alone.
    fn laid(&self, key: u8) -> Option<i32> {
        let up = i32::from(key) - i32::from(self.keys.root);
        let n = self.keys.map.len() as i32;
        if n == 0 {
            return Some(up);
        }
        let octave = match self.keys.octave {
            0 => self.scale.len() as i32,
            o => o,
        };
        let step = self.keys.map[up.rem_euclid(n) as usize]?;
        Some(step + up.div_euclid(n) * octave)
    }

    /// The step of the scale `key` plays, counted from 1/1 at the root; `None` for
    /// a key that plays nothing.
    pub fn degree(&self, key: u8) -> Option<i32> {
        (self.keys.first..=self.keys.last).contains(&key).then(|| self.laid(key))?
    }

    /// The pitch `key` sounds; `None` for one that sounds nothing.
    pub fn pitch(&self, key: u8) -> Option<f64> {
        let cents = |d| self.scale.cents(d);
        let up = cents(self.degree(key)?) - cents(self.laid(self.keys.reference)?);
        let pitch = pitch_of(self.keys.hz) + up / 100.0;
        // Nobody hears what is further off, and no instrument makes it.
        (-24.0..=160.0).contains(&pitch).then_some(pitch)
    }

    /// Whether twelve keys go round it once, so that a key is still the note whose
    /// name it has.
    pub fn is_twelve(&self) -> bool {
        self.scale.len() == 12 && self.keys.map.is_empty()
            || self.keys.map.len() == 12 && (self.scale.period() - 1200.0).abs() < 50.0
    }

    /// How many keys it is until the scale begins again.
    pub fn keys_round(&self) -> usize {
        match self.keys.map.len() {
            0 => self.scale.len(),
            n => n,
        }
    }
}

/// The pitch `key` sounds under `tuning`, or as ever with none.
pub fn sounds(tuning: Option<&Tuning>, key: u8) -> Option<f64> {
    match tuning {
        None => Some(f64::from(key)),
        Some(t) => t.pitch(key),
    }
}

/// The key to write `pitch` on: the nearest that is not among the `taken`, and how
/// far off that key it is. `None` if there is none within `reach` semitones.
pub fn place(tuning: Option<&Tuning>, pitch: f64, taken: &[u8], reach: f64) -> Option<Spot> {
    let free = (0..128u8).filter(|k| !taken.contains(k));
    let near = free.filter_map(|key| Some((key, pitch - sounds(tuning, key)?)));
    let (key, off) = near.min_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))?;
    (off.abs() <= reach).then(|| {
        let cents = (off * 100.0) as f32;
        // What is left of a sum that should have come to nothing.
        Spot { key, cents: if cents.abs() < 1e-3 { 0.0 } else { cents } }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn twelve_equal_steps_are_the_keys_as_they_are() {
        let t = Tuning::new(equal(12, Step::Ratio(2, 1)));
        assert!(t.is_twelve() && t.trouble().is_none());
        for key in 0..128u8 {
            assert!((t.pitch(key).unwrap() - f64::from(key)).abs() < 1e-9);
        }
    }

    #[test]
    fn a_scale_goes_on_above_and_below_its_steps() {
        let t = Tuning::new(equal(19, Step::Ratio(2, 1)));
        assert!((t.pitch(79).unwrap() - 72.0).abs() < 1e-9, "19 keys are an octave");
        assert!((t.pitch(41).unwrap() - 48.0).abs() < 1e-9);
        assert!((t.pitch(59).unwrap() - (60.0 - 12.0 / 19.0)).abs() < 1e-9);
        assert_eq!(t.degree(59), Some(-1));
    }

    #[test]
    fn a_map_leaves_keys_out_and_says_what_an_octave_is() {
        // The white keys play seven equal steps, the black ones nothing.
        let mut t = Tuning::new(equal(7, Step::Ratio(2, 1)));
        let white = [0, 2, 4, 5, 7, 9, 11];
        t.keys.map = (0..12).map(|k| white.iter().position(|w| *w == k).map(|d| d as i32)).collect();
        t.keys.octave = 7;
        assert_eq!(t.trouble(), None);
        assert_eq!(t.pitch(61), None);
        assert!((t.pitch(72).unwrap() - 72.0).abs() < 1e-9);
        assert!((t.pitch(62).unwrap() - (60.0 + 12.0 / 7.0)).abs() < 1e-9);
        t.keys.reference = 61;
        assert!(t.trouble().is_some(), "that key has no step to put the frequency to");
    }

    #[test]
    fn a_pitch_is_written_on_the_nearest_key_there_is_room_on() {
        let seventh = 60.0 + 12.0 * (7f64 / 4.0).log2();
        let spot = place(None, seventh, &[], 2.0).unwrap();
        assert_eq!(spot.key, 70);
        assert!((spot.cents + 31.174).abs() < 1e-2, "{}", spot.cents);
        let next = place(None, seventh, &[70], 2.0).unwrap();
        assert_eq!(next.key, 69);
        assert!((next.cents - 68.826).abs() < 1e-2);
        assert_eq!(place(None, 140.0, &[], 2.0), None);
        assert_eq!(place(None, 64.0, &[], 2.0), Some(Spot { key: 64, cents: 0.0 }));
    }

    #[test]
    fn what_cannot_be_played_says_why() {
        let bad = |steps| Scale { name: String::new(), steps }.trouble().is_some();
        assert!(bad(vec![]));
        assert!(bad(vec![Step::Cents(0.0)]));
        assert!(bad(vec![Step::Ratio(0, 1), Step::Ratio(2, 1)]));
        assert!(bad(vec![Step::Cents(f64::NAN)]));
        assert!(!bad(vec![Step::Cents(-20.0), Step::Cents(1200.0)]), "a step may go down");
    }
}
