//! **One loop going round**: which sample of which layer is heard on each
//! frame.
//!
//! Nothing here is carried from block to block except where the loop began. A
//! frame's place in its lap is worked out from the clock every time it is
//! asked, as a clip's is from the playhead, so there is nothing to drift, no
//! cursor to put right after a locate, and the size of a block cannot matter.
//!
//! # The seam
//!
//! A lap is as long as the tempo map says, which at most tempos is not a whole
//! number of samples: some are one longer than others. Where a lap's length is
//! exactly its material's, the end runs into the beginning untouched. Where it
//! is not — by that one sample, or because the loop has been cut to half its
//! length — the end is carried on for a few milliseconds under the beginning,
//! which is what would have been heard had it not been cut.

use std::sync::Arc;

use applause_plugin::{key_of, NoteEvent, KEYS};

use super::clock::Pulse;
use super::plan::{nearest, LoopAudio, LoopBody, LoopPlan, LENGTH_UNIT};
use super::tape::{NoteTape, Reel, Tape};

/// Recordings a voice may be playing that the document has not taken yet.
pub(crate) const LIVES: usize = 4;
/// A lap whose material is out by no more than this is played as it is, and
/// not slowed down to fit.
const CLOSE: f64 = 2.0;

/// A value on its way to another, in a straight line.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ramp {
    cur: f32,
    to: f32,
    step: f32,
}

impl Ramp {
    pub fn at(v: f32) -> Self {
        Self {
            cur: v,
            to: v,
            step: 0.0,
        }
    }

    pub fn go(&mut self, to: f32, frames: usize) {
        self.to = to;
        self.step = (to - self.cur) / frames.max(1) as f32;
        if self.step == 0.0 {
            self.cur = to;
        }
    }

    pub fn to(&self) -> f32 {
        self.to
    }

    pub fn now(&self) -> f32 {
        self.cur
    }

    pub fn resting(&self) -> bool {
        self.cur == self.to
    }

    /// Multiply `out` by it and move on.
    pub fn fold(&mut self, out: &mut [f32]) {
        if self.resting() {
            if self.cur != 1.0 {
                out.iter_mut().for_each(|g| *g *= self.cur);
            }
            return;
        }
        for g in out {
            *g *= self.cur;
            self.cur += self.step;
            if (self.step > 0.0) == (self.cur >= self.to) {
                (self.cur, self.step) = (self.to, 0.0);
            }
        }
    }
}

/// A recording being played straight off the tape.
#[derive(Clone)]
pub(crate) struct Live {
    pub take: u64,
    pub reel: Reel,
    /// Where on the tape its first frame is, and how many it has.
    pub offset: usize,
    pub frames: usize,
    pub len: f64,
    /// What recording over it has left of it.
    pub decay: Ramp,
    /// What recording it left of everything beneath it.
    pub left: f32,
}

pub(crate) struct Voice {
    pub id: u64,
    /// `None` until a program arrives that has it.
    pub plan: Option<Arc<LoopPlan>>,
    pub lives: [Option<Live>; LIVES],
    /// The beat its first lap began on.
    pub origin: f64,
    /// Whether that is still where its tapes were recorded from. Then what was
    /// played is first repeated a lap after it was played; started again from
    /// somewhere else, it is simply the loop.
    pub own: bool,
    pub len: f64,
    pub env: Ramp,
    /// What recording over them has left of the plan's layers.
    pub decay: Ramp,
}

/// One time round.
#[derive(Clone, Copy, Debug)]
struct Lap {
    start: i64,
    end: i64,
    /// How long it would be if the loop did not cut it off.
    natural: i64,
    /// The one before: where it started and how long it would have been.
    before: Option<(i64, i64)>,
}

/// The lap of `part` beats, inside a loop of `len`, that `frame` is in.
fn lap_at(pulse: &Pulse<'_>, origin: f64, len: f64, part: f64, frame: i64) -> Lap {
    let find = |base: f64, len: f64| {
        let mut k = ((pulse.beat(frame) - base) / len).floor();
        while pulse.frame(base + k * len) > frame {
            k -= 1.0;
        }
        // Bounded: a lap is never shorter than `SHORTEST`.
        while pulse.frame(base + (k + 1.0) * len) <= frame {
            k += 1.0;
        }
        k
    };
    let k = find(origin, len);
    let top = origin + k * len;
    let whole_end = pulse.frame(top + len);
    let near = len * 1e-9;
    let m = match part < len - near {
        true => find(top, part),
        false => 0.0,
    };
    let base = top + m * part;
    let start = pulse.frame(base);
    let natural = pulse.frame(base + part) - start;
    let before = if m > 0.0 {
        Some(base - part)
    } else if k > 0.0 {
        let last = (len / part - 1e-9).floor().max(0.0);
        Some(top - len + last * part)
    } else {
        None
    };
    Lap {
        start,
        end: (start + natural).min(whole_end),
        natural: natural.max(1),
        before: before.map(|b| {
            let s = pulse.frame(b);
            (s, (pulse.frame(b + part) - s).max(1))
        }),
    }
}

/// Where a recording at `frame` goes in a lap of `len` beats from `origin`:
/// how far into it, and how many frames until the next.
pub(crate) fn place(pulse: &Pulse<'_>, origin: f64, len: f64, frame: i64) -> (i64, i64) {
    let lap = lap_at(pulse, origin, len, len, frame);
    (frame - lap.start, lap.end - frame)
}

/// Something with frames in it.
trait Material {
    fn frames(&self) -> usize;
    fn at(&self, i: usize) -> (f32, f32);

    /// Add the frames from `from`, which are all there, times `g` and `k`.
    fn add(&self, from: usize, k: f32, g: &[f32], l: &mut [f32], r: &mut [f32]) {
        for (j, g) in g.iter().enumerate() {
            let (a, b) = self.at(from + j);
            l[j] += a * g * k;
            r[j] += b * g * k;
        }
    }
}

struct Made<'a> {
    audio: &'a LoopAudio,
    reversed: bool,
}

impl Material for Made<'_> {
    fn frames(&self) -> usize {
        self.audio.frames as usize
    }

    fn at(&self, i: usize) -> (f32, f32) {
        let i = match self.reversed {
            true => self.frames() - 1 - i,
            false => i,
        };
        self.audio.source.frame(self.audio.offset as usize + i)
    }

    fn add(&self, from: usize, k: f32, g: &[f32], l: &mut [f32], r: &mut [f32]) {
        let n = g.len();
        let at = match self.reversed {
            true => self.frames() - from - n,
            false => from,
        } + self.audio.offset as usize;
        let source = &self.audio.source;
        let right = usize::from(source.channels() > 1);
        for (out, c) in [(l, 0), (r, right)] {
            // Short where the source is: the rest of the lap is silence.
            let Some(s) = source.channel(c).get(at..at + n) else {
                for (j, g) in g.iter().enumerate() {
                    let i = match self.reversed {
                        true => at + n - 1 - j,
                        false => at + j,
                    };
                    let (a, b) = source.frame(i);
                    let s = if c == 0 { a } else { b };
                    out[j] += s * g * k;
                }
                continue;
            };
            let each = out.iter_mut().zip(g);
            match self.reversed {
                true => each
                    .zip(s.iter().rev())
                    .for_each(|((o, g), s)| *o += s * g * k),
                false => each.zip(s).for_each(|((o, g), s)| *o += s * g * k),
            }
        }
    }
}

struct Raw<'a> {
    tape: &'a Tape,
    offset: usize,
    frames: usize,
}

impl Material for Raw<'_> {
    fn frames(&self) -> usize {
        self.frames
    }

    fn at(&self, i: usize) -> (f32, f32) {
        self.tape.frame(self.offset + i)
    }
}

/// `m` at a place between two frames, the end running on into the beginning.
fn between<M: Material>(m: &M, pos: f64) -> (f32, f32) {
    let frames = m.frames();
    let i = pos.max(0.0) as usize;
    let frac = (pos - i as f64) as f32;
    let a = m.at(i % frames);
    if frac == 0.0 {
        return a;
    }
    let b = m.at((i + 1) % frames);
    (a.0 + (b.0 - a.0) * frac, a.1 + (b.1 - a.1) * frac)
}

/// How fast `frames` are read to last `natural`.
fn pace(frames: usize, natural: i64) -> f64 {
    match (frames as f64 - natural as f64).abs() <= CLOSE {
        true => 1.0,
        false => frames as f64 / natural as f64,
    }
}

/// One stretch of one layer: frames `from..to` of the block, all in `lap`.
#[allow(clippy::too_many_arguments)]
fn stretch<M: Material>(
    now: &M,
    last: Option<&M>,
    lap: &Lap,
    (from, to): (i64, i64),
    seam: i64,
    k: f32,
    g: &[f32],
    l: &mut [f32],
    r: &mut [f32],
) {
    let frames = now.frames();
    if frames == 0 {
        return;
    }
    let rate = pace(frames, lap.natural);
    let mut j = from;
    if let (Some((start, natural)), Some(last)) = (lap.before, last.filter(|m| m.frames() > 0)) {
        let was = pace(last.frames(), natural);
        // To the sample, there is nothing to hide.
        let met = rate == 1.0 && was == 1.0 && last.frames() as i64 == lap.start - start;
        let seam = seam.min(lap.natural / 2);
        while !met && j < to.min(lap.start + seam) {
            let at = (j - from) as usize;
            let w = ((j - lap.start) as f32 + 0.5) / seam as f32;
            let a = between(now, (j - lap.start) as f64 * rate);
            let b = between(last, (j - start) as f64 * was);
            l[at] += (a.0 * w + b.0 * (1.0 - w)) * g[at] * k;
            r[at] += (a.1 * w + b.1 * (1.0 - w)) * g[at] * k;
            j += 1;
        }
    }
    if rate != 1.0 {
        for j in j..to {
            let at = (j - from) as usize;
            let a = between(now, (j - lap.start) as f64 * rate);
            l[at] += a.0 * g[at] * k;
            r[at] += a.1 * g[at] * k;
        }
        return;
    }
    while j < to {
        // A lap a sample longer than its material runs on into its beginning.
        let pos = (j - lap.start) as usize % frames;
        let n = ((to - j) as usize).min(frames - pos);
        let at = (j - from) as usize;
        let here = at..at + n;
        now.add(pos, k, &g[here.clone()], &mut l[here.clone()], &mut r[here]);
        j += n as i64;
    }
}

/// Every lap of a part of `part` beats in the cut, with the frames of it that
/// are.
fn laps(
    cut: &Cut<'_, '_>,
    (origin, len): (f64, f64),
    part: f64,
    mut each: impl FnMut(Lap, (i64, i64)),
) {
    let mut j = cut.from;
    while j < cut.to {
        let lap = lap_at(cut.pulse, origin, len, part, j);
        let stop = lap.end.clamp(j + 1, cut.to);
        each(lap, (j, stop));
        j = stop;
    }
}

/// What there is to play a block of.
pub(crate) struct Cut<'a, 'p> {
    pub pulse: &'a Pulse<'p>,
    /// Frames of the block, and how long a seam is.
    pub from: i64,
    pub to: i64,
    pub seam: i64,
}

impl Voice {
    pub fn new(id: u64, plan: Option<Arc<LoopPlan>>, origin: f64, len: f64) -> Self {
        Self {
            id,
            len: plan.as_ref().map_or(len, |p| p.len),
            plan,
            lives: [const { None }; LIVES],
            origin,
            own: false,
            env: Ramp::at(1.0),
            decay: Ramp::at(1.0),
        }
    }

    /// The same sound again, for one to fade out under the other.
    pub fn twin(&self) -> Self {
        Self {
            id: self.id,
            plan: self.plan.clone(),
            lives: self.lives.clone(),
            ..*self
        }
    }

    /// Add the audio of the layers, at gain `g` for each frame of the cut.
    /// `own` is room to work out a layer's in.
    pub fn audio(
        &mut self,
        cut: &Cut<'_, '_>,
        g: &[f32],
        own: &mut [f32],
        l: &mut [f32],
        r: &mut [f32],
    ) {
        if let Some(plan) = &self.plan {
            own.copy_from_slice(g);
            self.decay.fold(own);
            for layer in plan.layers.iter() {
                let LoopBody::Audio { made, reversed } = &layer.body else {
                    continue;
                };
                let k = layer.gain * plan.gain;
                laps(cut, (self.origin, self.len), layer.len, |lap, span| {
                    let of = |natural: i64| {
                        nearest(made, natural as f64).map(|audio| Made {
                            audio,
                            reversed: *reversed,
                        })
                    };
                    let Some(now) = of(lap.natural) else { return };
                    let last = lap.before.and_then(|(_, natural)| of(natural));
                    let at = (span.0 - cut.from) as usize..(span.1 - cut.from) as usize;
                    stretch(
                        &now,
                        last.as_ref(),
                        &lap,
                        span,
                        cut.seam,
                        k,
                        &own[at.clone()],
                        &mut l[at.clone()],
                        &mut r[at],
                    );
                });
            }
        }
        let k = self.plan.as_ref().map_or(1.0, |p| p.gain);
        for live in self.lives.iter_mut().flatten() {
            let Reel::Audio(tape) = &live.reel else {
                continue;
            };
            own.copy_from_slice(g);
            live.decay.fold(own);
            let raw = Raw {
                tape,
                offset: live.offset,
                frames: live.frames,
            };
            laps(cut, (self.origin, self.len), live.len, |lap, span| {
                let at = (span.0 - cut.from) as usize..(span.1 - cut.from) as usize;
                stretch(
                    &raw,
                    Some(&raw),
                    &lap,
                    span,
                    cut.seam,
                    k,
                    &own[at.clone()],
                    &mut l[at.clone()],
                    &mut r[at],
                );
            });
        }
    }

    /// Every note that begins or ends in the cut, each with its frame, in no
    /// particular order.
    pub fn notes(&self, cut: &Cut<'_, '_>, mut emit: impl FnMut(i64, NoteEvent)) {
        let pulse = cut.pulse;
        let here = cut.from..cut.to;
        let slack = pulse.near() * 4.0;
        let decay = self.decay.now();
        if let Some(plan) = &self.plan {
            for layer in plan.layers.iter() {
                let LoopBody::Notes(notes) = &layer.body else {
                    continue;
                };
                let k = layer.gain * plan.gain * decay;
                let first = pulse.beat(cut.from) - slack;
                let mut lap = ((first - self.origin) / self.len).floor().max(0.0);
                loop {
                    let top = self.origin + lap * self.len;
                    if pulse.frame(top) >= cut.to {
                        break;
                    }
                    let from = notes.partition_point(|(at, _)| top + at < first);
                    for (at, ev) in &notes[from..] {
                        let frame = pulse.frame(top + at);
                        if frame >= cut.to {
                            break;
                        }
                        if here.contains(&frame) {
                            let mut ev = louder(*ev, k);
                            if let NoteEvent::Length { samples, .. } = &mut ev {
                                let ends = top + at + f64::from(*samples) / LENGTH_UNIT;
                                *samples = (pulse.frame(ends) - frame).max(1) as u32;
                            }
                            emit(frame, ev);
                        }
                    }
                    lap += 1.0;
                }
            }
        }
        let k = self.plan.as_ref().map_or(1.0, |p| p.gain);
        for live in self.lives.iter().flatten() {
            let Reel::Notes(tape) = &live.reel else {
                continue;
            };
            let k = k * live.decay.now();
            // Not where it was played but a lap later, and every lap after.
            let (soonest, wrap) = match self.own {
                true => (1.0, false),
                false => (0.0, true),
            };
            for (at, ev) in tape.events() {
                let at = match wrap {
                    true => at.rem_euclid(self.len),
                    false => at,
                };
                let first = self.origin + at;
                let lap = ((pulse.beat(cut.from) - slack - first) / self.len).ceil();
                let mut lap = lap.max(soonest);
                loop {
                    let frame = pulse.frame(first + lap * self.len);
                    if frame >= cut.to {
                        break;
                    }
                    if here.contains(&frame) {
                        emit(frame, louder(ev, k));
                    }
                    lap += 1.0;
                }
            }
        }
    }

    /// How many notes of each key are sounding at `beat`, which a change of
    /// what is played must not leave hanging.
    pub fn held(&self, beat: f64, out: &mut [u8; KEYS]) {
        out.fill(0);
        let at = (beat - self.origin).rem_euclid(self.len);
        if let Some(plan) = &self.plan {
            for layer in plan.layers.iter() {
                let LoopBody::Notes(notes) = &layer.body else {
                    continue;
                };
                // Once round finds what is held over the seam, and then as far
                // as here.
                let here = notes.partition_point(|(t, _)| *t <= at);
                let mut open = [0u8; KEYS];
                for (_, ev) in notes.iter().chain(&notes[..here]) {
                    match *ev {
                        NoteEvent::On { pitch, channel, .. } => open[key_of(channel, pitch)] = 1,
                        NoteEvent::Off { pitch, channel, .. } => open[key_of(channel, pitch)] = 0,
                        _ => {}
                    }
                }
                out.iter_mut().zip(open).for_each(|(o, n)| *o += n);
            }
        }
        for live in self.lives.iter().flatten() {
            let Reel::Notes(tape) = &live.reel else {
                continue;
            };
            held_on(tape, self.len, at, out);
        }
    }
}

/// [`Voice::held`] for a tape, whose notes are not in the order of the lap.
fn held_on(tape: &NoteTape, len: f64, at: f64, out: &mut [u8; KEYS]) {
    for i in 0..tape.len() {
        let Some((on, NoteEvent::On { pitch, channel, .. })) = tape.get(i) else {
            continue;
        };
        let ends = (i + 1..tape.len()).find_map(|k| match tape.get(k) {
            Some((off, NoteEvent::Off { pitch: p, channel: c, .. })) if (p, c) == (pitch, channel) => {
                Some(off)
            }
            _ => None,
        });
        let lasts = ends.map_or(len, |off| off - on);
        if (at - on).rem_euclid(len) < lasts {
            let slot = &mut out[key_of(channel, pitch)];
            *slot = slot.saturating_add(1);
        }
    }
}

fn louder(ev: NoteEvent, k: f32) -> NoteEvent {
    match ev {
        NoteEvent::On {
            frame,
            pitch,
            velocity,
            channel,
        } => NoteEvent::On {
            frame,
            pitch,
            channel,
            velocity: (velocity * k).clamp(0.0, 1.0),
        },
        other => other,
    }
}
