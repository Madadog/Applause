//! **The Voder played by hand**, as it was: nobody typed anything at the
//! World's Fair. There was an operator with ten keys under ten fingers, one for
//! each band, a bar at the wrist that made the buzz a hiss, three keys for the
//! stops, and a pedal for the pitch (Dudley, Riesz and Watkins, "A Synthetic
//! Speaker", Journal of the Franklin Institute 227, 1939).
//!
//! | keys | |
//! |---|---|
//! | the white ones from C4 to E5 | the ten bands, low to high, deeper the harder they are struck |
//! | G#4 | hiss, while it is held |
//! | C#4, D#4, F#4 | p and b, t and d, k and g: a moment's silence and then a burst |
//! | anything under C4 | the pitch |

use applause_speech::voice::OWN;

use super::bands::voder;
use super::throat::Generator;

/// The fingers' keys.
pub const FINGERS: [u8; voder::TEN] = [60, 62, 64, 65, 67, 69, 71, 72, 74, 76];
const HISS: u8 = 68;
/// A stop's key, and the bands its burst is in.
const STOPS: [(u8, [usize; 2]); 3] = [(61, [0, 3]), (63, [7, 9]), (66, [5, 7])];

/// Seconds the mouth is shut for one, and then bursts.
const SHUT: f32 = 0.065;
const BURST: f32 = 0.022;
/// Seconds nothing may be pressed before the voice is given back.
const RESTS: f32 = 0.6;

/// What a band that is pressed right down lets through.
const FULL: [f32; 2] = [1.8, 0.1];

#[derive(Clone, Default)]
pub struct Hand {
    /// How far each is down, 0 to 1.
    fingers: [f32; voder::TEN],
    hiss: bool,
    /// Which stop it is in, and seconds since that was pressed.
    stop: Option<(usize, f32)>,
    /// The last key pressed for the pitch.
    pub pitch: Option<u8>,
    /// Seconds nothing has been down.
    idle: f32,
}

/// Whether the keys are the Voder's own.
pub fn plays(g: &Generator, own: &[f32; OWN]) -> bool {
    g.number == 1 && own[voder::HAND] > 0.5
}

impl Hand {
    /// A key goes down, or with no velocity up.
    pub fn press(&mut self, key: u8, velocity: f32) {
        self.idle = 0.0;
        if let Some(k) = FINGERS.iter().position(|f| *f == key) {
            self.fingers[k] = velocity.clamp(0.0, 1.0);
        } else if key == HISS {
            self.hiss = velocity > 0.0;
        } else if velocity > 0.0 {
            match STOPS.iter().position(|s| s.0 == key) {
                Some(k) => self.stop = Some((k, 0.0)),
                None if key < FINGERS[0] => self.pitch = Some(key),
                None => {}
            }
        }
    }

    /// Whether anything is down, or was a moment ago.
    pub fn is_playing(&self) -> bool {
        self.idle < RESTS
    }

    /// How long until something changes by itself.
    pub fn until(&self) -> f32 {
        match self.stop {
            Some((_, since)) if since < SHUT => SHUT - since,
            Some((_, since)) => SHUT + BURST - since,
            None => f32::INFINITY,
        }
    }

    /// `seconds` have gone by.
    pub fn pass(&mut self, seconds: f32) {
        if let Some((_, since)) = &mut self.stop {
            *since += seconds;
            if *since >= SHUT + BURST - 1e-4 {
                self.stop = None;
            }
        }
        match self.stop.is_some() || self.fingers.iter().any(|f| *f > 0.0) {
            true => self.idle = 0.0,
            false => self.idle += seconds,
        }
    }

    /// Tell the Voder.
    pub fn put(&self, own: &mut [f32; OWN]) {
        let (hiss, at): (bool, [f32; voder::TEN]) = match self.stop {
            Some((_, since)) if since < SHUT - 1e-4 => (false, [0.0; voder::TEN]),
            Some((k, _)) => {
                let [from, to] = STOPS[k].1;
                let burst = |b: usize| if (from..=to).contains(&b) { 1.0 } else { 0.0 };
                (true, std::array::from_fn(burst))
            }
            None => (self.hiss, self.fingers),
        };
        own[voder::HISSES] = if hiss { 1.0 } else { 0.0 };
        let full = FULL[usize::from(hiss)];
        for (own, v) in own[voder::FIRST..].iter_mut().zip(at) {
            // Thirty decibels from a touch to a blow.
            *own = if v > 0.0 {
                full * 10f32.powf(-1.5 * (1.0 - v))
            } else {
                0.0
            };
        }
    }
}
