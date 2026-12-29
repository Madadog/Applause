//! **A recording made longer or shorter, at the pitch it has.**
//!
//! It is cut into windows that overlap, and these are laid down further apart or
//! closer together than they were taken. All of the art is in what must not be
//! lost on the way, and there are four such things, which ask for opposite
//! treatment. What makes them go together here is that the recording is all there
//! beforehand, so that nothing has to be guessed.
//!
//! * **What is struck.** Where that is is found first ([`hits`]). A window then stands
//!   exactly on every hit, laid down as it was recorded, about it nothing is
//!   stretched for a few hundredths of a second, and no other window reaches over it.
//!   So a hit is heard once, at its place and as sharp as it was.
//! * **What goes on** has to go round without a jump (`turns`). Where partials begin
//!   with a hit they are as recorded there, and what came before is turned towards that
//!   over half a second, so that the angle is right at both ends.
//! * **The time it takes to change** and the notes in a chord want different
//!   windows; the sound says which (`windows`).
//! * **Noise** that is stretched repeats itself: windows that overlap have most of
//!   their samples in common, further apart than they were, and the same grain heard
//!   twice is a tone. Where it is found to be noise it is made afresh, as loud in every
//!   band and as wide as it was.
//!
//! All of it is one window at a time over the whole spectrum: whatever is not turned
//! is a copy, and at a ratio of one all of it is.
//!
//! `notes/stretch.md` has what else was tried and what was measured.

mod foretold;
pub mod hits;
mod out;
mod pair;
mod places;
mod turns;
mod windows;

use out::Out;
use pair::{Bins, Lens};
use places::{Map, On, Place, EDGE};
use turns::{wrapped, Between, Regions};
use windows::Windows;

/// The windows there are, at 48 kHz.
const SIZES: [usize; 4] = [1024, 2048, 4096, 8192];
/// Louder than before by this factor, a partial begins with the hit.
const BEGINS: f32 = 2.0;
/// Over how long before a hit what comes before is turned towards it, in seconds.
const TOWARDS: f32 = 0.6;
/// This long before the hit it is there.
const THERE: f32 = 0.004;

/// By how much more samples there are than at 48 kHz, as a power of two.
fn scale(rate: f32) -> f32 {
    (rate / 48_000.0).log2().round().clamp(-4.0, 4.0).exp2()
}

/// All of the sides of a recording made `long` samples long, at the pitch they have. What
/// is done to one side is done to the others, so that everything stays where it stands
/// between them.
pub fn stretched(sides: &[&[f32]], rate: f32, long: usize) -> Vec<Vec<f32>> {
    Heard::new(sides, rate).stretched(long)
}

/// A recording that has been listened to: what there is to know about it whatever length
/// it will be given.
pub struct Heard<'a> {
    sides: Vec<&'a [f32]>,
    rate: f32,
    long: usize,
    lenses: Vec<Lens>,
    hits: Vec<usize>,
    windows: Windows,
}

/// A window of sound that has been read and not yet laid down.
#[derive(Default)]
struct Read {
    place: Place,
    window: Vec<f32>,
    /// The spectra, two sides in each.
    pairs: Vec<Bins>,
    regions: Regions,
    /// By what angle each region is turned.
    turns: Vec<f32>,
}

impl<'a> Heard<'a> {
    pub fn new(sides: &[&'a [f32]], rate: f32) -> Self {
        let long = sides.iter().map(|s| s.len()).max().unwrap_or(0);
        let sized = |n: usize| Lens::new((n as f32 * scale(rate)) as usize);
        let mut lenses: Vec<Lens> = SIZES.into_iter().map(sized).collect();
        let hits = hits::find(sides, rate);
        let windows = Windows::choose(sides, rate, &mut lenses, &hits);
        Self {
            sides: sides.to_vec(),
            rate,
            long,
            lenses,
            hits,
            windows,
        }
    }

    /// Where something is struck, in samples.
    pub fn hits(&self) -> &[usize] {
        &self.hits
    }

    /// All of the sides, made `long` samples long. If that is as long as they are, they are
    /// what they were to the bit.
    pub fn stretched(&mut self, long: usize) -> Vec<Vec<f32>> {
        if long == self.long || long == 0 || self.long == 0 {
            let copy = |s: &&[f32]| {
                let there = &s[..s.len().min(long)];
                [there, &vec![0.0; long - there.len()]].concat()
            };
            return self.sides.iter().map(copy).collect();
        }
        let map = Map::through(&self.hits, [self.long, long], self.rate);
        let sizes: Vec<usize> = self.lenses.iter().map(Lens::size).collect();
        let places = map.places(|from| sizes[self.windows.size(from)]);
        let towards = (TOWARDS * self.rate) as i64;

        let mut out = Out::new(self.sides.len(), long);
        let mut between = Between::default();
        let mut held: Vec<Read> = Vec::new();
        for place in places {
            let mut read = self.read(place, &map);
            // The last is still held: it is not let go before the next has been read.
            if let Some(last) = held.last() {
                self.go_on(last, &mut read, &mut between);
            }
            let left = match place.on {
                On::Between => None,
                On::Hit => Some(self.struck(&mut read)),
                // The end is as it was recorded, so that what follows it there can follow it
                // here: the other half of a recording that was cut, or its own beginning.
                On::End => Some(read.turns.iter_mut().map(recorded).collect()),
            };
            let done = match left {
                Some(left) => {
                    self.bring(&mut held, &read, left);
                    held.len()
                }
                None => held
                    .iter()
                    .take_while(|r| place.to - r.place.to > towards)
                    .count(),
            };
            held.push(read);
            for read in held.drain(..done) {
                self.lay(read, &mut out);
            }
        }
        for read in held {
            self.lay(read, &mut out);
        }
        out.done()
    }

    fn lens(&mut self, size: usize) -> &mut Lens {
        let i = self.lenses.iter().position(|l| l.size() == size);
        &mut self.lenses[i.expect("a size there is")]
    }

    /// The spectra of all sides about `from`, through a window.
    fn look(&mut self, size: usize, from: i64, window: &[f32]) -> Vec<Bins> {
        let sides = std::mem::take(&mut self.sides);
        let lens = self.lens(size);
        let pairs = sides.chunks(2).map(|pair| {
            let mut bins = Bins::default();
            lens.look(pair, from, window, &mut bins);
            bins
        });
        let pairs = pairs.collect();
        self.sides = sides;
        pairs
    }

    /// How loud all sides are together, bin by bin.
    fn power(&mut self, size: usize, pairs: &[Bins]) -> Vec<f32> {
        let mut power = vec![0.0; size / 2 + 1];
        let lens = self.lens(size);
        pairs.iter().for_each(|x| lens.power(x, &mut power));
        power
    }

    fn read(&mut self, place: Place, map: &Map) -> Read {
        let mut window = self.lens(place.size).window.clone();
        map.part(&place, &mut window);
        let pairs = self.look(place.size, place.from, &window);
        let mut regions = Regions::default();
        regions.of(&self.power(place.size, &pairs));
        Read {
            place,
            window,
            pairs,
            turns: vec![0.0; regions.peaks.len()],
            regions,
        }
    }

    /// Turn what has been read so that it goes on from `last`.
    fn go_on(&mut self, last: &Read, read: &mut Read, between: &mut Between) {
        let Place { to, from, size, .. } = read.place;
        // Where it would have been read had nothing been stretched since.
        let by_itself = last.place.from + to - last.place.to;
        between.clear(size);
        if by_itself == from {
            between.d.re = self.power(size, &read.pairs);
        } else {
            let pairs = self.look(size, by_itself, &read.window);
            let lens = self.lens(size);
            for (z, x) in pairs.iter().zip(&read.pairs) {
                lens.against(z, x, &mut between.d);
            }
        }
        between.turn(size, &last.regions, &last.turns, last.place.size);
        let rate = self.rate;
        let lens = self.lens(size);
        read.turns = between.angles(lens, rate, &read.regions);
    }

    /// At a hit, what begins with it is as it was recorded. By how much each region is
    /// not turned that would have been, for going on.
    fn struck(&mut self, read: &mut Read) -> Vec<f32> {
        let Place { from, size, .. } = read.place;
        let window = self.lens(size).window.clone();
        let edge = size / 2 - (0.5 * EDGE * scale(self.rate)) as usize;
        let mut half = |keep: std::ops::Range<usize>| {
            let mut one = vec![0.0; size];
            one[keep.clone()].copy_from_slice(&window[keep]);
            let pairs = self.look(size, from, &one);
            read.regions.sums(&self.power(size, &pairs))
        };
        let (before, after) = (half(0..edge), half(edge..size));
        let floor = 1e-9 * after.iter().fold(0.0f32, |m, &a| m.max(a));
        let levels = before.iter().zip(&after);
        (levels.zip(&mut read.turns))
            .map(|((before, after), turn)| {
                if after + floor <= BEGINS * (before + floor) {
                    return 0.0;
                }
                recorded(turn)
            })
            .collect()
    }

    /// Bring what comes before a hit round to it little by little: `left` is what is left
    /// over at the hit for each of its regions.
    fn bring(&self, held: &mut [Read], hit: &Read, mut left: Vec<f32>) {
        let Some(first) = held.first() else { return };
        let there = hit.place.to - (THERE * self.rate) as i64;
        // What still has the last hit in it stays as it is.
        let clear = first.place.to + first.place.size as i64 / 2;
        let from = (hit.place.to - (TOWARDS * self.rate) as i64).max(clear);
        let long = (there - from).max(1) as f32;
        let mut next = (&hit.regions, hit.place.size);
        for read in held.iter_mut().rev() {
            let n = read.place.size;
            left = (read.regions.within(n, next.0, next.1))
                .map(|i| left[i])
                .collect();
            let share = ((read.place.to - from) as f32 / long).clamp(0.0, 1.0);
            for (turn, left) in read.turns.iter_mut().zip(&left) {
                *turn += share * left;
            }
            next = (&read.regions, n);
        }
    }

    /// Lay one window down.
    fn lay(&mut self, mut read: Read, out: &mut Out) {
        let place = read.place;
        let by = read.regions.spread(&read.turns);
        let rate = self.rate;
        let noise = out::share(&place, self.windows.noise(place.from), rate);
        let lens = self.lens(place.size);
        for (i, pair) in read.pairs.iter_mut().enumerate() {
            lens.turn(pair, &by);
            if let Some(share) = &noise {
                out::afresh(lens, rate, &read.window, &place, i, share, pair);
            }
            lens.back(pair);
            out.add(i, place.to, &read.window, pair);
        }
        out.count(place.to, &read.window);
    }
}

/// Do not turn it after all. By how much more it would have had to be turned to be back where
/// it was.
fn recorded(turn: &mut f32) -> f32 {
    wrapped(-std::mem::take(turn))
}

#[cfg(test)]
mod tests;
