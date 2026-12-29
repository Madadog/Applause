//! **The cloud module**: the oscillator's table, heard as short grains of it, four at
//! a time and each on its way in while another is on its way out (C. Roads,
//! *Microsound*, 2001).
//!
//! Every grain is from somewhere else: as far from *Position* as *Spread* lets it be,
//! and stays there for as long as it lasts, which *Length* says, from a hundredth of a
//! second to a whole one. Long ones make a still sound out of a table that is never
//! the same twice; short ones make a rough one. A table that was read from a
//! recording is then that recording, held still where it is wanted.
//!
//! *Scatter* is how far apart they are in pitch: a little out of tune, or, with
//! another of [`NAMES`], how many of them are another note than the one that is played.
//! With none of it they all go round together, and nothing is heard of there being
//! grains but that the wave changes.
//!
//! How loud a grain is goes in straight lines from tick to tick, and one begins only
//! where a tick does, so that all there is to find out about them is found out once a
//! tick ([`ready`]). It is the same sum for every way of doing eight at once.

use super::kernel::{Group, Job, Osc, Shared};
use super::rows::{as_phase, turns, Bits, Row, Way, GROUP};
use crate::parts::bank::Frames;
use crate::parts::wide::Eight;
use crate::synth::fast::{exp2, sin_pi};

/// How many grains of a strand there are at once.
const GRAINS: usize = 4;
/// The row of chance; how far through its life the first grain is, and never nothing
/// once there are any; then for each grain how far ahead of the strand it is, and
/// where in the table and how far from the note ([`pack`]).
pub const KEEPS: usize = 2 + 2 * GRAINS;
const AHEAD: usize = 2;
const WHERE: usize = AHEAD + GRAINS;

/// What notes the grains are.
pub const NAMES: [&str; 6] = [
    "Out of tune",
    "Octaves up",
    "Octaves",
    "Fifths",
    "Major",
    "Minor",
];
/// How far those are that are not the one that is played.
const NOTES: [&[f32]; 6] = [
    &[0.0],
    &[12.0, 12.0, 24.0],
    &[12.0, -12.0],
    &[7.0, 12.0, 19.0, -12.0],
    &[4.0, 7.0, 12.0, 16.0, -12.0],
    &[3.0, 7.0, 12.0, 15.0, -12.0],
];

/// The shortest there is, in seconds, and how many octaves longer the longest.
const SHORTEST: f32 = 0.01;
const LONGER: f32 = 6.644;
/// How far the furthest is out of tune, in hundredths of a semitone; and how far one
/// that is another note.
const FURTHEST: f32 = 150.0;
const HARDLY: f32 = 8.0;
/// Turns a sample above which there is no room for a harmonic.
const ROOM: f32 = 0.5;

/// What the grains of a group are over a tick.
pub struct Grains {
    each: [Grain; GRAINS],
}

struct Grain {
    /// Which level of the table, and the first of the two frames.
    level: [usize; GROUP],
    frame: [usize; GROUP],
    along: Row,
    loud: Way,
    /// How far ahead of the strand it is before the first sample, and how much
    /// further with each.
    ahead: Bits,
    further: Row,
}

/// How long a grain is with its knob at `x`, in seconds.
pub fn long(x: f32) -> f32 {
    SHORTEST * exp2(x.clamp(0.0, 1.0) * LONGER)
}

/// How loud a grain is that is so far through its life.
fn swell(through: u32) -> f32 {
    // Up to 2³² and it is as long as a turn.
    let up = sin_pi((through >> 8) as f32 * (1.0 / 16_777_216.0));
    up * up
}

/// The next of a row of chance, 0 to 1.
fn draw(seed: &mut u32) -> f32 {
    let mut x = *seed | u32::from(*seed == 0);
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *seed = x;
    (x >> 8) as f32 * (1.0 / 16_777_216.0)
}

/// Where in the table, 0 to 1, and how many hundredths of a semitone from the note, in
/// one word.
fn pack(place: f32, cents: f32) -> u32 {
    let place = (place.clamp(0.0, 1.0) * 65_535.0).round() as u32;
    let cents = (cents * 8.0 + 32_768.0).clamp(0.0, 65_535.0).round() as u32;
    place << 16 | cents
}
fn unpack(word: u32) -> (f32, f32) {
    let place = (word >> 16) as f32 * (1.0 / 65_535.0);
    (place, ((word & 0xffff) as f32 - 32_768.0) * 0.125)
}

/// A new grain: how far ahead of the strand it begins, where, and how far from the
/// note.
fn begun(seed: &mut u32, [position, spread, scatter]: [f32; 3], notes: &[f32]) -> [u32; 2] {
    let place = position + spread * (2.0 * draw(seed) - 1.0);
    // What would be past an end is as far within it.
    let place = place.abs();
    let place = if place > 1.0 { 2.0 - place } else { place };
    let (off, whether, which) = (2.0 * draw(seed) - 1.0, draw(seed), draw(seed));
    let cents = match notes.len() {
        1 => off * scatter * scatter * FURTHEST,
        n => {
            let other = notes[((which * n as f32) as usize).min(n - 1)];
            let note = if whether < scatter { other } else { 0.0 };
            100.0 * note + off * scatter * HARDLY
        }
    };
    let ahead = (draw(seed) - 0.5) * apart(scatter);
    [turns(ahead), pack(place, cents)]
}

/// How much the grains have to do with one another: they are in step with nothing
/// scattered, and wherever they please with a tenth.
fn apart(scatter: f32) -> f32 {
    (scatter * 10.0).clamp(0.0, 1.0)
}

/// Find out what the grains of eight strands are in a tick, and go on to the next.
#[inline(always)]
pub fn ready<E: Eight>(
    osc: &Osc,
    group: &mut Group<'_>,
    shared: &Shared,
    grains: &mut Grains,
    start: usize,
    n: usize,
) {
    let bank = group.ready.bank();
    let last = (bank.frames() - 1) as f32;
    let notes = NOTES[(osc.picks[0] as usize).min(NOTES.len() - 1)];
    let seconds = (n - start) as f32 * osc.picks[1];
    let knobs: [Row; 4] = std::array::from_fn(|k| shared.x[k].before(n));
    let step = group.step.before(n);
    let mut ends = [[Row::NONE; GRAINS]; 2];
    for l in 0..GROUP {
        let [position, spread, size, scatter] = knobs.map(|k| k.0[l].clamp(0.0, 1.0));
        let position = (position + group.off.0[l] * shared.fan.0[l]).clamp(0.0, 1.0);
        let knobs = [position, spread, scatter];
        let mut seed = group.keeps[0].0[l];
        let mut clock = group.keeps[1].0[l];
        if clock == 0 {
            clock = 1;
            for g in 0..GRAINS {
                let [ahead, place] = begun(&mut seed, knobs, notes);
                group.keeps[AHEAD + g].0[l] = ahead;
                group.keeps[WHERE + g].0[l] = place;
            }
        }
        let on = turns((seconds / long(size)).min(0.25));
        // Four that go round together are twice as loud as one.
        let all = 0.5 + 0.3 * apart(scatter);
        for (g, grain) in grains.each.iter_mut().enumerate() {
            let from = clock.wrapping_add((g as u32) << 30);
            let (to, over) = from.overflowing_add(on);
            let ahead = group.keeps[AHEAD + g].0[l];
            let (place, cents) = unpack(group.keeps[WHERE + g].0[l]);
            let ratio = exp2(cents * (1.0 / 1_200.0));
            let fastest = group.fastest.0[l] * ratio;
            let all = all * ((0.48 - step.0[l] * ratio) * 25.0).clamp(0.0, 1.0);
            // One that has only begun was nothing where this tick did.
            ends[0][g].0[l] = if from < on { 0.0 } else { all * swell(from) };
            ends[1][g].0[l] = if over { 0.0 } else { all * swell(to) };
            let place = place * last;
            grain.frame[l] = place as usize;
            grain.along.0[l] = place.fract();
            grain.level[l] = bank.level(fastest, ROOM);
            let further = step.0[l] * (ratio - 1.0);
            grain.further.0[l] = further;
            grain.ahead.0[l] = ahead.wrapping_sub(turns(further * start as f32));
            let mut ahead = ahead.wrapping_add(turns(further * (n - start) as f32));
            if over {
                let place;
                [ahead, place] = begun(&mut seed, knobs, notes);
                group.keeps[WHERE + g].0[l] = place;
            }
            group.keeps[AHEAD + g].0[l] = ahead;
        }
        clock = clock.wrapping_add(on);
        group.keeps[0].0[l] = seed;
        group.keeps[1].0[l] = clock | u32::from(clock == 0);
    }
    for (g, grain) in grains.each.iter_mut().enumerate() {
        grain.loud = Way::new(ends[0][g].get::<E>(), ends[1][g].get::<E>(), start, n);
    }
}

/// Its knobs are the position, the spread, the length and the scatter; what stands
/// still is which notes they are, and how long a sample is. All of them were seen to
/// in [`ready`].
#[inline(always)]
pub fn make<E: Eight>(job: &mut Job<'_, '_>) {
    let bank = job.g.ready.bank();
    let last = bank.frames() - 1;
    for (g, grain) in job.grains.each.iter().enumerate() {
        let frames = Frames::new(std::array::from_fn(|l| {
            let (level, frame) = (grain.level[l], grain.frame[l].min(last));
            (
                bank.frame(level, frame),
                bank.frame(level, (frame + 1).min(last)),
            )
        }));
        let (along, ahead) = (grain.along.get::<E>(), grain.ahead.get::<E>());
        let further = grain.further.get::<E>();
        for t in job.r.from..job.r.to {
            let on = as_phase::<E>(further * E::all((t + 1) as i32 as f32));
            let phase = job.phases[t].get::<E>() + ahead + on;
            let y = frames.read(along, phase) * grain.loud.at::<E>(t);
            let out = &mut job.out[t + 2];
            match g {
                0 => out.set(y),
                _ => out.set(out.get::<E>() + y),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_grain_is_where_it_may_be_and_a_note_it_may_be() {
        let mut seed = 77;
        for (k, notes) in NOTES.iter().enumerate() {
            for scatter in [0.0, 0.3, 1.0] {
                let mut others = 0;
                for _ in 0..2_000 {
                    let [ahead, word] = begun(&mut seed, [0.2, 0.3, scatter], notes);
                    let (place, cents) = unpack(word);
                    assert!((-1e-4..0.5001).contains(&place), "{place}");
                    let near =
                        |n: f32| (cents - 100.0 * n).abs() <= if k == 0 { 151.0 } else { 9.0 };
                    assert!(near(0.0) || notes.iter().any(|n| near(*n)), "{k}: {cents}");
                    others += u32::from(!near(0.0));
                    assert!(scatter > 0.0 || (ahead == 0 && cents == 0.0));
                }
                let part = others as f32 / 2_000.0;
                assert!(k == 0 || (part - scatter).abs() < 0.05, "{k}: {part}");
            }
        }
    }

    #[test]
    fn four_that_go_round_together_are_always_as_loud() {
        for at in 0..1_000u32 {
            let each = (0..4u32).map(|g| swell((at * 4_294_967).wrapping_add(g << 30)));
            assert!((each.sum::<f32>() - 2.0).abs() < 1e-3);
        }
        assert!((long(0.0) - 0.01).abs() < 1e-4 && (long(1.0) - 1.0).abs() < 0.01);
    }
}
