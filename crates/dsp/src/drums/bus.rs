//! **What the whole kit goes through**: a room, a little overdrive, a
//! compressor to hold it together, the volume, and a filter that takes out
//! anything below hearing.
//!
//! Once nothing has sounded for a moment the bus forgets everything and stops
//! working. That is for the CPU, and it is also what lets a render begin from
//! exactly the state the last playback did.

use super::parts::{fall, relax};
use super::voice::soft;

/// The master knobs, with the kit's own already added.
#[derive(Clone, Copy, Debug)]
pub struct BusKnobs {
    pub volume: f32,
    pub drive: f32,
    pub glue: f32,
    pub room: f32,
    pub room_secs: f32,
    pub gated: bool,
}

/// Below this the room is empty (-110 dB).
const EMPTY: f32 = 3e-6;

pub struct Bus {
    sr: f32,
    room: Room,
    /// Samples in a row that nothing went in and nothing could be heard.
    quiet: u32,
    asleep: bool,
    // Where the knobs have got to; they glide, so moving one is not a click.
    volume: f32,
    drive: f32,
    glue: f32,
    wet: f32,
    worked: Worked,
    last: [f32; 2],
    loud: f32,
    dc: [(f32, f32); 2],
}

/// What the knobs come to, worked out again only while one is moving.
#[derive(Clone, Copy, Default)]
struct Worked {
    wet: f32,
    push: f32,
    /// What the drive gives back, and how much of it there is at all.
    makeup: f32,
    mix: f32,
    /// Where the compressor starts (as a power), and what it gives back.
    over: f32,
    lift: f32,
}

impl Bus {
    pub fn new(sr: f32) -> Self {
        Self {
            sr,
            room: Room::new(sr),
            quiet: 0,
            asleep: true,
            volume: 1.0,
            drive: 0.0,
            glue: 0.0,
            wet: 0.0,
            worked: Worked::default(),
            last: [0.0; 2],
            loud: 0.0,
            dc: [(0.0, 0.0); 2],
        }
    }

    /// `sounding` is whether anything may be in `l`, `r` and `send` at all.
    pub fn run(&mut self, l: &mut [f32], r: &mut [f32], send: &[f32], k: BusKnobs, sounding: bool) {
        if self.asleep && !sounding {
            return;
        }
        let glide = 1.0 - relax(0.005, self.sr);
        let dc = 1.0 - std::f32::consts::TAU * 6.0 / self.sr;
        let (rise, sink) = (1.0 - relax(0.004, self.sr), 1.0 - relax(0.11, self.sr));
        let rest_after = (0.1 * self.sr) as u32;
        self.room.set(k.room_secs);
        for i in 0..l.len() {
            let mut x = [l[i], r[i]];
            // Asked sample by sample, so that when the bus wakes and when it
            // rests do not depend on where a block ends.
            let silent = x == [0.0; 2] && send[i] == 0.0;
            if self.asleep {
                if silent {
                    continue;
                }
                // Waking up: there is nothing to glide from.
                self.asleep = false;
                (self.volume, self.drive, self.glue, self.wet) =
                    (k.volume, k.drive, k.glue, k.room);
                self.work_out();
            }
            let towards = |now: &mut f32, to: f32| {
                let was = *now;
                *now += (to - was) * glide;
                if (to - *now).abs() < 1e-4 {
                    *now = to;
                }
                *now != was
            };
            towards(&mut self.volume, k.volume);
            let moved = towards(&mut self.drive, k.drive)
                | towards(&mut self.glue, k.glue)
                | towards(&mut self.wet, k.room);
            if moved {
                self.work_out();
            }
            let w = self.worked;

            if w.wet > 0.0 {
                let [a, b] = self.room.step(send[i], k.gated);
                x[0] += a * w.wet;
                x[1] += b * w.wet;
            }
            if w.mix > 0.0 {
                for (x, last) in x.iter_mut().zip(&mut self.last) {
                    let now = *x * w.push;
                    *x += (soft(*last, now) * w.makeup - *x) * w.mix;
                    *last = now;
                }
            }
            if self.glue > 0.0 {
                let now = (x[0] * x[0]).max(x[1] * x[1]);
                self.loud += (now - self.loud) * if now > self.loud { rise } else { sink };
                let mut gain = w.lift;
                if self.loud > w.over {
                    gain *= (self.loud / w.over).powf(-0.375);
                }
                x = x.map(|x| x * gain);
            }
            for (x, (before, after)) in x.iter_mut().zip(&mut self.dc) {
                let out = *x - *before + dc * *after;
                *before = *x;
                *after = crate::fd(out);
                *x = out * self.volume;
            }
            (l[i], r[i]) = (x[0], x[1]);

            if silent && x[0].abs().max(x[1].abs()) < EMPTY {
                self.quiet += 1;
                if self.quiet > rest_after {
                    self.rest();
                }
            } else {
                self.quiet = 0;
            }
        }
    }

    fn work_out(&mut self) {
        let push = 1.0 + self.drive * self.drive * 9.0;
        // Down to -22 dB at four to one.
        let over = 10f32.powf(-0.5 - self.glue * 1.7);
        self.worked = Worked {
            // Steeper at the bottom, where a room is felt rather than heard.
            wet: self.wet * self.wet * 1.6 + self.wet * 0.25,
            push,
            // What peaks at half keeps its peak.
            makeup: 0.5 / soft(0.5 * push, 0.5 * push),
            mix: (self.drive * 8.0).min(1.0),
            over,
            lift: over.powf(-0.17 * self.glue),
        };
    }

    /// Back to the state it was made in, without letting go of any memory.
    fn rest(&mut self) {
        self.room.clear();
        self.last = [0.0; 2];
        self.loud = 0.0;
        self.dc = [(0.0, 0.0); 2];
        self.quiet = 0;
        self.asleep = true;
    }
}

// ---------------------------------------------------------------------------

const LINES: usize = 8;
/// Milliseconds round each way through the room. Unrelated, so no echo lines
/// up with another, and short: this is a drum booth, not a hall.
const WALLS: [f32; LINES] = [7.13, 9.67, 12.31, 14.89, 18.17, 21.43, 25.61, 29.87];
const SMEAR: [f32; 2] = [1.73, 4.07];

/// **A small room**: eight delays feeding each other, each pass a little
/// duller than the last. Two short all-passes in front smear a click into
/// something that has already been around the walls.
struct Room {
    lines: Vec<Vec<f32>>,
    at: [usize; LINES],
    keep: [f32; LINES],
    dull: [f32; LINES],
    dull_k: f32,
    smear: Vec<Vec<f32>>,
    smear_at: [usize; 2],
    sr: f32,
    secs: f32,
    /// Samples a gated room stays open for, and how open it is.
    open: u32,
    gate: f32,
}

impl Room {
    fn new(sr: f32) -> Self {
        let line = |ms: &f32| vec![0.0; ((ms * 0.001 * sr) as usize).max(1)];
        Self {
            lines: WALLS.iter().map(line).collect(),
            at: [0; LINES],
            keep: [0.0; LINES],
            dull: [0.0; LINES],
            dull_k: 1.0 - (-std::f32::consts::TAU * 5_200.0 / sr).exp(),
            smear: SMEAR.iter().map(line).collect(),
            smear_at: [0; 2],
            sr,
            secs: 0.0,
            open: 0,
            gate: 0.0,
        }
    }

    fn set(&mut self, secs: f32) {
        let secs = secs.clamp(0.08, 4.0);
        if secs == self.secs {
            return;
        }
        self.secs = secs;
        for (keep, line) in self.keep.iter_mut().zip(&self.lines) {
            *keep = fall(secs, self.sr).powi(line.len() as i32);
        }
    }

    fn clear(&mut self) {
        for line in self.lines.iter_mut().chain(&mut self.smear) {
            line.fill(0.0);
        }
        self.at = [0; LINES];
        self.smear_at = [0; 2];
        self.dull = [0.0; LINES];
        self.open = 0;
        self.gate = 0.0;
    }

    fn step(&mut self, x: f32, gated: bool) -> [f32; 2] {
        let key = x.abs();
        let mut x = x * 0.5;
        for (line, at) in self.smear.iter_mut().zip(&mut self.smear_at) {
            let held = line[*at];
            let out = held - 0.6 * x;
            line[*at] = x + 0.6 * out;
            *at += 1;
            if *at == line.len() {
                *at = 0;
            }
            x = out;
        }
        let mut heard = [0.0f32; LINES];
        for (i, heard) in heard.iter_mut().enumerate() {
            let raw = self.lines[i][self.at[i]];
            self.dull[i] += (raw - self.dull[i]) * self.dull_k;
            *heard = self.dull[i];
        }
        // A Householder reflection: every line hears every other, and none of
        // the energy is lost except where `keep` takes it.
        let all = heard.iter().sum::<f32>() * (2.0 / LINES as f32);
        for i in 0..LINES {
            let line = &mut self.lines[i];
            let back = (heard[i] - all) * self.keep[i] + if i % 2 == 0 { x } else { -x };
            line[self.at[i]] = if back.abs() < 1e-15 { 0.0 } else { back };
            self.at[i] += 1;
            if self.at[i] == line.len() {
                self.at[i] = 0;
            }
        }
        let gate = if gated {
            // Keyed by the drums themselves, as a desk would: something has to
            // hit it hard enough.
            if key > 0.11 {
                self.open = (0.21 * self.sr) as u32;
            }
            let to = if self.open > 0 { 1.0 } else { 0.0 };
            self.open = self.open.saturating_sub(1);
            let secs = if to > self.gate { 0.002 } else { 0.014 };
            self.gate += (to - self.gate) / (secs * self.sr);
            self.gate
        } else {
            1.0
        };
        [
            (heard[0] - heard[2] + heard[4] - heard[6]) * gate,
            (heard[1] - heard[3] + heard[5] - heard[7]) * gate,
        ]
    }
}

/// What a drum that is heard by itself goes through instead: as loud as the kit, and with
/// no more below hearing than it, which also keeps the two in phase.
#[derive(Clone, Copy, Default)]
pub struct Alone {
    dc: [(f32, f32); 2],
    /// Not there yet before the first block: there is nothing to glide from.
    volume: Option<f32>,
}

impl Alone {
    pub fn run(&mut self, sides: [&mut [f32]; 2], volume: f32, sr: f32) {
        let glide = 1.0 - relax(0.005, sr);
        let dc = 1.0 - std::f32::consts::TAU * 6.0 / sr;
        let was = self.volume.unwrap_or(volume);
        for (x, (before, after)) in sides.into_iter().zip(&mut self.dc) {
            let mut now = was;
            for x in x {
                now += (volume - now) * glide;
                let out = *x - *before + dc * *after;
                *before = *x;
                *after = crate::fd(out);
                *x = out * now;
            }
            self.volume = Some(now);
        }
    }
}
