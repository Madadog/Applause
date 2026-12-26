//! **The harmony**: up to four more of the same voice, on other notes.
//!
//! Each is told which note by the lead's: so many notes of the scale away, or
//! one that is held. What the lead does about its note, a scoop or a vibrato,
//! they do too, and each a little otherwise if they are let: a drift of its own,
//! a moment late, slower from note to note.

use std::mem::{discriminant, Discriminant};

use super::frame::Frame;
use super::params::{param, Part, Settings};
use super::scale::Held;
use super::singer::{Desk, Path, Singer, Sum, Throat};
use super::tape::Tape;
use super::tuner::pass_on;

/// How much of the lead's consonants each of them has: they are the same ones,
/// so they add up.
const CONSONANTS: f32 = 0.3;
/// Milliseconds each is late by when it is as loose as can be.
const LATE: [f32; param::VOICES] = [13.0, 21.0, 8.0, 27.0];

#[derive(Clone, Copy, Debug)]
struct Chorister {
    singer: Singer,
    /// How far from the lead it is, or on which note, and its pitch now and a hop
    /// ago, and a hop before that.
    note: Option<f32>,
    /// Which of the two, by the kind of part it was last given.
    part: Discriminant<Part>,
    pitch: [f32; 3],
    /// Its own drift, where that is going, and for how many seconds yet.
    drift: f32,
    towards: f32,
    left: f32,
    late: i64,
    sings: bool,
}

impl Default for Chorister {
    fn default() -> Self {
        Self {
            singer: Singer::default(),
            note: None,
            part: discriminant(&Part::None),
            pitch: [0.0; 3],
            drift: 0.0,
            towards: 0.0,
            left: 0.0,
            late: 0,
            sings: false,
        }
    }
}

pub struct Choir {
    all: [Chorister; param::VOICES],
    /// The note the lead is on, for how many seconds, and what it does there.
    near: i32,
    since: f32,
    does: f32,
    seed: u32,
    rate: f32,
}

impl Choir {
    pub fn new(rate: f32) -> Self {
        Self {
            all: [Chorister::default(); param::VOICES],
            near: 0,
            since: 0.0,
            does: 0.0,
            seed: 0x9e37_79b9,
            rate,
        }
    }

    pub fn stop(&mut self) {
        for c in &mut self.all {
            c.singer.stop();
            c.sings = false;
        }
    }

    pub fn is_silent(&self, set: &Settings) -> bool {
        set.harmony.iter().all(|h| h.part == Part::None)
    }

    /// The pitch each is to have next, the lead's being `lead` on the way to
    /// `note`.
    pub fn follow(&mut self, set: &Settings, lead: f32, note: Option<i32>, held: &Held, dt: f32) {
        let near = note
            .or_else(|| set.notes.nearest(lead))
            .unwrap_or(lead.round() as i32);
        // What the lead does about its note, which is nothing while it is on its
        // way to it from another.
        self.since = if near == self.near {
            self.since + dt
        } else {
            0.0
        };
        self.near = near;
        let does =
            (lead - near as f32).clamp(-1.0, 1.0) * ((self.since - 0.05) / 0.1).clamp(0.0, 1.0);
        self.does += (does - self.does) * (dt / 0.015).min(1.0);
        for (c, h) in self.all.iter_mut().zip(&set.harmony) {
            // So far from the lead, which it goes along with wherever that is
            // going; or a note of its own.
            let (to, from) = match h.part {
                Part::None => {
                    c.note = None;
                    continue;
                }
                Part::Octave(k) => (12.0 * k as f32, lead),
                Part::Along(steps, semis) => {
                    let to = match set.steps {
                        7 => set.notes.along(near, steps),
                        _ => {
                            let at = near as f32 + semis;
                            set.notes.nearest(at).unwrap_or(at.round() as i32)
                        }
                    };
                    ((to - near) as f32, lead)
                }
                Part::Played(k) => match held.from_below(k) {
                    Some(n) => (f32::from(n) + held.bend, self.does),
                    None => {
                        c.note = None;
                        continue;
                    }
                },
            };
            c.left -= dt;
            if c.left <= 0.0 {
                self.seed = self
                    .seed
                    .wrapping_mul(1_664_525)
                    .wrapping_add(1_013_904_223);
                let at = (self.seed >> 8) as f32 / (1u32 << 24) as f32;
                c.towards = 2.0 * at - 1.0;
                c.left = 0.15 + 0.2 * ((self.seed & 255) as f32 / 255.0);
            }
            c.drift += (c.towards - c.drift) * (dt / 0.12).min(1.0);
            let slow = 0.012 + 0.05 * h.loose;
            // From one to the next it goes, but not when it is given another
            // part, or a note that is far away.
            let same = discriminant(&h.part) == c.part;
            c.part = discriminant(&h.part);
            let was = c
                .note
                .filter(|was| c.sings && same && (to - was).abs() < 7.5);
            let at = was.map_or(to, |was| was + (to - was) * (1.0 - (-dt / slow).exp()));
            c.note = Some(at);
            let pitch = from + at + 0.16 * h.loose * c.drift + set.transpose;
            c.pitch = match c.sings {
                true => [c.pitch[1], c.pitch[2], pitch],
                false => [pitch; 3],
            };
            c.sings = true;
        }
    }

    /// What voice `k` sings: now and a hop from now.
    pub fn notes(&self, k: usize) -> Option<[f32; 2]> {
        let c = &self.all[k];
        c.note.map(|_| [c.pitch[1], c.pitch[2]])
    }

    /// The highest any of them sings, in cycles a sample.
    pub fn highest(&self, reference: f32, rate: f32) -> f64 {
        let all = self.all.iter().filter(|c| c.note.is_some());
        let top = all.flat_map(|c| c.pitch).fold(0.0, f32::max);
        match top > 0.0 {
            true => f64::from(pace(top, reference, rate)),
            false => 0.0,
        }
    }

    /// Lay down a piece of each. `frame` is the lead's, if it sings.
    pub fn sing(
        &mut self,
        set: &Settings,
        desk: &mut Desk,
        frame: Option<&Frame>,
        tapes: [&Tape; 2],
        t: i64,
        sum: &mut Sum,
    ) {
        for (k, (c, h)) in self.all.iter_mut().zip(&set.harmony).enumerate() {
            if c.note.is_none() && h.part == Part::None {
                c.singer.stop();
                continue;
            }
            let gain = match c.note {
                Some(_) => h.gain,
                None => [0.0; 2],
            };
            let Some(frame) = frame else {
                c.singer.stop();
                c.sings = false;
                c.late = (LATE[k] * 1e-3 * h.loose * self.rate) as i64;
                pass_on(desk, tapes, gain.map(|g| g * CONSONANTS), t, sum);
                continue;
            };
            let [before, now, after] = c
                .pitch
                .map(|p| f64::from(pace(p, set.reference, self.rate)));
            let path = Path { before, now, after };
            let throat = Throat {
                formant: set.throat.formant * h.formant,
                ..set.throat
            };
            (c.singer).sing(desk, frame, path, throat, gain, t + c.late, sum);
        }
    }
}

fn pace(note: f32, reference: f32, rate: f32) -> f32 {
    let hz = reference * 2f32.powf((note - 69.0) / 12.0);
    hz.clamp(20.0, (0.4 * rate).min(5_000.0)) / rate
}
