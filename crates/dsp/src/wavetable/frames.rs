//! **Frames made while it plays**: what a warp of the spectrum reads.
//!
//! Every note keeps two frames of its own for each oscillator that has such a
//! warp: the one it came from and the one it is on the way to. When it has got
//! there and something has moved in the meantime, another is made and the way
//! goes on to that one, so the sound never jumps and nothing is made while
//! nothing moves. A way takes a hundredth of a second at most
//! ([`EVERY`]); quicker than that, a warp of the spectrum does not follow.
//!
//! Making one is a look at the harmonics of the table where the note is, one or
//! two passes over them ([`super::warps::spectrum`]) and one transform, for as
//! many harmonics as can be heard at its pitch: five to fifteen microseconds. A
//! new note needs one at once, the others are spread by when their notes began.

use super::params::{OSCS, X};
use super::warps::{self, Kind};
use crate::fft::Fft;
use crate::parts::bank::{cycle, Bank, Point};

/// How many ticks one way is: a third of a millisecond each.
const EVERY: u32 = 12;
/// The most harmonics such a frame has, and points.
const MOST: usize = 512;
const POINTS: usize = 2048;
/// The highest harmonic worth making.
const HEARD: f32 = 22_000.0;

/// Which frames a strand is to read, how many points they have, and where
/// between them it is at the beginning of a tick and at its end.
#[derive(Clone, Copy, Debug)]
pub struct Made {
    pub points: [*const Point; 2],
    pub size: u32,
    pub along: [f32; 2],
}

// SAFETY: they point into the pool that is moved together with what they are
// in, and they are looked through only while that is being worked on.
unsafe impl Send for Made {}
unsafe impl Sync for Made {}

impl Default for Made {
    fn default() -> Self {
        static NOTHING: [Point; 33] = [[0.0; 2]; 33];
        Self {
            points: [NOTHING.as_ptr(); 2],
            size: 32,
            along: [0.0; 2],
        }
    }
}

/// What a frame is made from.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Recipe {
    place: f32,
    amounts: [f32; 2],
    kinds: [Kind; 2],
    /// Which bank, by where it is.
    bank: usize,
}

impl Recipe {
    /// Near enough the same not to be made again.
    fn like(&self, o: &Self) -> bool {
        let near = |a: f32, b: f32| (a - b).abs() < 2e-4;
        self.kinds == o.kinds
            && self.bank == o.bank
            && near(self.place, o.place)
            && near(self.amounts[0], o.amounts[0])
            && near(self.amounts[1], o.amounts[1])
    }
}

/// Where a note is between its two frames.
#[derive(Clone, Copy, Debug, Default)]
struct State {
    there: bool,
    /// How many ticks of the way are over.
    gone: u32,
    /// Which of the two it comes from.
    first: usize,
    size: usize,
    is: [Recipe; 2],
}

/// The frames of all the notes, and what it takes to make them.
pub struct Maker {
    /// Two for each oscillator of each place, one after another.
    points: Vec<Point>,
    states: Vec<[State; OSCS]>,
    /// One for each size, from 32 points up.
    ffts: Vec<Fft>,
    spectrum: Vec<[f32; 2]>,
    between: Vec<[f32; 2]>,
    after: Vec<[f32; 2]>,
    re: Vec<f32>,
    im: Vec<f32>,
}

const LONG: usize = POINTS + 1;
const SMALLEST: usize = 32;

impl Maker {
    pub fn new(places: usize) -> Self {
        let sizes = SMALLEST.trailing_zeros()..=POINTS.trailing_zeros();
        Self {
            points: vec![[0.0; 2]; places * OSCS * 2 * LONG],
            states: vec![[State::default(); OSCS]; places],
            ffts: sizes.map(|b| Fft::new(1 << b)).collect(),
            spectrum: vec![[0.0; 2]; MOST],
            between: vec![[0.0; 2]; MOST],
            after: vec![[0.0; 2]; MOST],
            re: vec![0.0; POINTS],
            im: vec![0.0; POINTS],
        }
    }

    /// Forget what oscillator `o` of the note in `place` had.
    pub fn forget(&mut self, place: usize) {
        self.states[place] = [State::default(); OSCS];
    }

    /// A note goes on in another place.
    pub fn moved(&mut self, from: usize, to: usize) {
        self.states[to] = self.states[from];
        let long = OSCS * 2 * LONG;
        self.points
            .copy_within(from * long..(from + 1) * long, to * long);
    }

    /// What oscillator `o` of the note in `place` is to read in the next tick:
    /// `x` is where its knobs are, `step` how much of a turn it goes in a sample,
    /// and `rate` how many of those there are in a second.
    #[allow(clippy::too_many_arguments)]
    pub fn next(
        &mut self,
        (place, o): (usize, usize),
        bank: &Bank,
        kinds: [Kind; 2],
        x: &[f32; X],
        step: f32,
        rate: f32,
    ) -> Made {
        let wanted = Recipe {
            place: x[0].clamp(0.0, 1.0),
            // One of the way round is not for here to do.
            amounts: [0, 1].map(|k| if kinds[k].spectral() { x[1 + k] } else { 0.0 }),
            kinds,
            bank: std::ptr::from_ref(bank) as usize,
        };
        let size = size_for(step * rate);
        let s = self.states[place][o];
        if !s.there || s.size != size {
            // From nothing, or a pitch that needs more of them or fewer: both
            // at once.
            let is = if s.there { s.is[1 - s.first] } else { wanted };
            let was = if is.bank == wanted.bank { is } else { wanted };
            self.states[place][o] = State {
                there: true,
                gone: EVERY,
                first: 0,
                size,
                is: [was; 2],
            };
            for which in 0..2 {
                self.make((place, o, which), bank, &was, size, step * rate);
            }
        }
        let s = &mut self.states[place][o];
        if s.gone >= EVERY && !s.is[1 - s.first].like(&wanted) {
            let which = s.first;
            s.first = 1 - which;
            (s.is[which], s.gone) = (wanted, 0);
            self.make((place, o, which), bank, &wanted, size, step * rate);
        }
        let s = &mut self.states[place][o];
        let from = s.gone.min(EVERY);
        s.gone = (s.gone + 1).min(EVERY);
        let at = |which: usize| self.points[spot((place, o, which))..][..LONG].as_ptr();
        Made {
            points: [at(s.first), at(1 - s.first)],
            size: size as u32,
            along: [from, s.gone].map(|k| k as f32 / EVERY as f32),
        }
    }

    fn make(
        &mut self,
        which: (usize, usize, usize),
        bank: &Bank,
        of: &Recipe,
        size: usize,
        hz: f32,
    ) {
        let heard = (HEARD / hz.max(1.0)) as usize;
        let count = heard.clamp(1, (size / 4).min(MOST));
        let far = of.place * (bank.frames() - 1) as f32;
        let (first, part) = (far as usize, far.fract());
        let (a, b) = (bank.partials(first), bank.partials(first + 1));
        // All it has: what is over the last that can be heard may come down.
        let there = a.len().max(b.len()).min(MOST);
        let at = |p: &[[f32; 2]], k: usize| p.get(k).copied().unwrap_or([0.0; 2]);
        for (k, to) in self.spectrum[..there].iter_mut().enumerate() {
            let ([c, s], [d, t]) = (at(a, k), at(b, k));
            *to = [c + (d - c) * part, s + (t - s) * part];
        }
        let from = &self.spectrum[..there];
        let (room, out) = (&mut self.between, &mut self.after[..count]);
        warps::both(of.kinds, of.amounts, from, room, out);
        let bits = size.trailing_zeros() - SMALLEST.trailing_zeros();
        let (re, im) = (&mut self.re[..size], &mut self.im[..size]);
        cycle(&mut self.ffts[bits as usize], out, re, im);
        let to = &mut self.points[spot(which)..][..size + 1];
        for (p, (v, d)) in to.iter_mut().zip(re.iter().zip(im.iter())) {
            *p = [*v, *d];
        }
        to[size] = to[0];
    }
}

fn spot((place, o, which): (usize, usize, usize)) -> usize {
    ((place * OSCS + o) * 2 + which) * LONG
}

/// How many points a frame has at so many turns a second: eight to its highest
/// harmonic that is heard, but for the lowest notes.
fn size_for(hz: f32) -> usize {
    let harmonics = (HEARD / hz.max(1.0)) as usize;
    (harmonics.max(1) * 8)
        .next_power_of_two()
        .clamp(SMALLEST, POINTS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parts::bank::{Frames, Loud, Partials};
    use crate::parts::wide::{Eight, EightWhole, Loops};

    fn read(made: Made, along: f32, turns: f32) -> f32 {
        // SAFETY: the pool it points into is still there.
        let frames =
            unsafe { Frames::at([made.points[0]; 8], [made.points[1]; 8], [made.size; 8]) };
        let phase = <Loops as Eight>::Whole::all((turns * 4_294_967_296.0) as u32);
        frames.read(Loops::all(along), phase).each()[0]
    }

    #[test]
    fn a_frame_that_is_made_with_nothing_done_to_it_is_the_tables() {
        let saw: Partials = (1..=512).map(|k| [0.0, 1.0 / k as f32]).collect();
        let bank = Bank::new(&[saw.clone(), vec![[0.0, 1.0]]], 512, Loud::AsGiven);
        let mut maker = Maker::new(2);
        let kinds = [Kind::HighCut, Kind::Off];
        let made = maker.next((1, 2), &bank, kinds, &[0.0; X], 220.0 / 96_000.0, 96_000.0);
        for k in 0..100 {
            let x = k as f32 / 100.0;
            let to_be: f32 = (1..=100)
                .map(|h| (std::f32::consts::TAU * x * h as f32).sin() / h as f32)
                .sum();
            let is = read(made, 0.0, x);
            assert!((is - to_be).abs() < 0.004, "{x}: {is} and {to_be}");
        }
    }

    #[test]
    fn it_goes_from_one_to_the_next_and_rests_there() {
        let bank = Bank::new(&[vec![[0.0, 1.0]], vec![[1.0, 0.0]]], 2, Loud::AsGiven);
        let mut maker = Maker::new(1);
        let kinds = [Kind::LowCut, Kind::Off];
        let mut x = [0.0; X];
        let next = |maker: &mut Maker, x: &[f32; X]| {
            maker.next((0, 0), &bank, kinds, x, 440.0 / 96_000.0, 96_000.0)
        };
        let first = next(&mut maker, &x);
        let before = read(first, first.along[1], 0.0);
        assert!(before.abs() < 1e-3);
        x[0] = 1.0;
        let mut was = before;
        for k in 0..2 * EVERY {
            let made = next(&mut maker, &x);
            let [a, b] = made.along.map(|along| read(made, along, 0.0));
            assert!((a - was).abs() < 1e-5, "{k}: {was} to {a}");
            assert!(b >= a - 1e-6);
            was = b;
        }
        assert!((was - 1.0).abs() < 1e-3, "{was}");
    }
}
