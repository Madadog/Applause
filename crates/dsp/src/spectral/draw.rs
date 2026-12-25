//! **What is drawn, and what was heard**: the four spectra a hand has drawn,
//! the filter curve, and a sound taken apart, which together are the
//! processor's state ([`Plugin::takes_state`](applause_plugin::Plugin::takes_state)).
//!
//! The parameters say where every knob is; this says the rest. It is kept as
//! levels of a quarter of a decibel in a byte, so four spectra of 512
//! partials, a curve and a sound of 64 moments of 256 partials come to under
//! 20 KB in a project: the sound itself is never kept, only what it was made
//! of ([`super::resynth`]).

use super::filters::{DRAWN_DB, POINTS};
use super::quality::PARTIALS;
use super::rough::exp2;

/// Drawn spectra: one for each layer.
pub const SPECTRA: usize = 4;
/// The quietest level a byte can hold; under it is silence.
pub const FLOOR_DB: f32 = -63.5;
/// The most moments a sound taken apart keeps.
pub const MOMENTS: usize = 64;
/// The most partials a moment keeps.
pub const HEARD: usize = 256;

const MAGIC: &[u8; 4] = b"SPC1";

/// What a hand drew and an ear heard, as the editor and a project keep it.
#[derive(Clone, Debug, PartialEq)]
pub struct Drawing {
    /// Each layer's partials, in decibels, the first being the fundamental.
    /// Anything at or under [`FLOOR_DB`] is silent.
    pub spectra: [Vec<f32>; SPECTRA],
    /// The drawn filter, in decibels, at [`POINTS`] frequencies from 20 Hz to
    /// 20 kHz.
    pub curve: [f32; POINTS],
    pub sound: Option<Sound>,
}

/// A sound taken apart: its partials' levels at moments through it.
#[derive(Clone, Debug, PartialEq)]
pub struct Sound {
    /// Its pitch, in hertz.
    pub pitch: f32,
    /// Seconds from one moment to the next.
    pub step: f32,
    /// Partials in each moment.
    pub partials: usize,
    /// Decibels, moment after moment.
    pub levels: Vec<f32>,
}

impl Sound {
    pub fn moments(&self) -> usize {
        self.levels.len() / self.partials.max(1)
    }
}

impl Default for Drawing {
    fn default() -> Self {
        let db = |a: f32| 20.0 * a.max(1e-6).log10();
        // A sawtooth; a hollow one; one with a voice's bumps; a few bright ones.
        let saw: Vec<f32> = (1..=32).map(|k| db(1.0 / k as f32)).collect();
        let hollow: Vec<f32> = (1..=31)
            .map(|k| {
                if k % 2 == 1 {
                    db(1.0 / k as f32)
                } else {
                    FLOOR_DB
                }
            })
            .collect();
        let voice: Vec<f32> = (1..=40)
            .map(|k| {
                let k = k as f32;
                let bump = |at: f32, w: f32| (-((k - at) / w).powi(2)).exp();
                db((0.15 + bump(4.0, 1.5) + 0.6 * bump(11.0, 2.0)) / k.sqrt())
            })
            .collect();
        let few = vec![0.0, -6.0, -3.0, FLOOR_DB, -9.0, FLOOR_DB, FLOOR_DB, -6.0];
        Drawing {
            spectra: [saw, hollow, voice, few],
            curve: [0.0; POINTS],
            sound: None,
        }
    }
}

/// A level as a byte: 0 is silence, 255 is 0 dB.
fn byte(db: f32) -> u8 {
    match db > FLOOR_DB {
        true => (255.0 + 4.0 * db.min(0.0)).round().clamp(1.0, 255.0) as u8,
        false => 0,
    }
}

fn level(b: u8) -> f32 {
    match b {
        0 => FLOOR_DB - 1.0,
        b => (f32::from(b) - 255.0) / 4.0,
    }
}

/// Decibels as an amplitude, silence being nothing.
#[inline]
pub fn amplitude(db: f32) -> f32 {
    match db > FLOOR_DB {
        true => exp2(db * (std::f32::consts::LOG2_10 / 20.0)),
        false => 0.0,
    }
}

impl Drawing {
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = MAGIC.to_vec();
        for s in &self.spectra {
            let n = s.len().min(PARTIALS);
            out.extend((n as u16).to_le_bytes());
            out.extend(s[..n].iter().map(|&db| byte(db)));
        }
        let (low, high) = DRAWN_DB;
        out.extend(
            self.curve
                .iter()
                .map(|&db| db.clamp(low, high).round() as i8 as u8),
        );
        match &self.sound {
            None => out.push(0),
            Some(s) => {
                out.push(1);
                out.extend(s.pitch.to_le_bytes());
                out.extend(s.step.to_le_bytes());
                let partials = s.partials.min(HEARD);
                let moments = s.moments().min(MOMENTS);
                out.extend((moments as u16).to_le_bytes());
                out.extend((partials as u16).to_le_bytes());
                for m in 0..moments {
                    let row = &s.levels[m * s.partials..][..partials];
                    out.extend(row.iter().map(|&db| byte(db)));
                }
            }
        }
        out
    }

    /// What `to_bytes` made, or nothing for what it could not have.
    pub fn from_bytes(bytes: &[u8]) -> Option<Drawing> {
        let mut r = Reader(bytes);
        if r.take(4)? != MAGIC {
            return None;
        }
        let mut spectra: [Vec<f32>; SPECTRA] = Default::default();
        for s in &mut spectra {
            let n = r.u16()? as usize;
            if n > PARTIALS {
                return None;
            }
            *s = r.take(n)?.iter().map(|&b| level(b)).collect();
        }
        let mut curve = [0.0; POINTS];
        for (c, &b) in curve.iter_mut().zip(r.take(POINTS)?) {
            *c = f32::from(b as i8);
        }
        let sound = match r.take(1)?[0] {
            0 => None,
            _ => {
                let pitch = r.f32()?;
                let step = r.f32()?;
                let moments = r.u16()? as usize;
                let partials = r.u16()? as usize;
                let ok = pitch.is_finite() && pitch > 0.0 && step.is_finite() && step > 0.0;
                if !ok || moments > MOMENTS || partials > HEARD || partials == 0 {
                    return None;
                }
                let levels = r
                    .take(moments * partials)?
                    .iter()
                    .map(|&b| level(b))
                    .collect();
                Some(Sound {
                    pitch,
                    step,
                    partials,
                    levels,
                })
            }
        };
        Some(Drawing {
            spectra,
            curve,
            sound,
        })
    }
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        if self.0.len() < n {
            return None;
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Some(a)
    }

    fn u16(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.take(2)?.try_into().ok()?))
    }

    fn f32(&mut self) -> Option<f32> {
        Some(f32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
}

/// A drawing as the audio thread plays it: amplitudes, ready.
pub struct Drawn {
    pub spectra: [[f32; PARTIALS]; SPECTRA],
    pub curve: [f32; POINTS],
    pub sound: Option<Heard>,
}

/// A sound taken apart, as amplitudes.
pub struct Heard {
    pub pitch: f32,
    pub step: f32,
    pub partials: usize,
    pub moments: usize,
    pub amps: Vec<f32>,
}

impl Drawn {
    pub fn new(d: &Drawing) -> Drawn {
        let mut spectra = [[0.0; PARTIALS]; SPECTRA];
        for (to, from) in spectra.iter_mut().zip(&d.spectra) {
            for (a, &db) in to.iter_mut().zip(from) {
                *a = amplitude(db);
            }
        }
        let sound = d.sound.as_ref().filter(|s| s.moments() > 0).map(|s| Heard {
            pitch: s.pitch,
            step: s.step,
            partials: s.partials,
            moments: s.moments(),
            amps: s.levels.iter().map(|&db| amplitude(db)).collect(),
        });
        Drawn {
            spectra,
            curve: d.curve,
            sound,
        }
    }
}

impl Default for Drawn {
    fn default() -> Self {
        Drawn::new(&Drawing::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drawing_comes_back_from_its_bytes() {
        let mut d = Drawing::default();
        d.curve[3] = -12.0;
        d.sound = Some(Sound {
            pitch: 220.0,
            step: 0.05,
            partials: 3,
            levels: vec![0.0, -6.0, -12.25, -1.0, FLOOR_DB - 5.0, -20.0],
        });
        let bytes = d.to_bytes();
        let back = Drawing::from_bytes(&bytes).unwrap();
        assert_eq!(back.curve, d.curve);
        assert_eq!(back.spectra[1].len(), 31);
        for (a, b) in back.spectra[0].iter().zip(&d.spectra[0]) {
            assert!((a - b).abs() <= 0.125, "{a} {b}");
        }
        let s = back.sound.unwrap();
        assert_eq!((s.pitch, s.partials, s.moments()), (220.0, 3, 2));
        assert_eq!(amplitude(s.levels[4]), 0.0);
        assert!(Drawing::from_bytes(&bytes[..bytes.len() - 1]).is_none());
        assert!(Drawing::from_bytes(b"nonsense").is_none());
    }
}
