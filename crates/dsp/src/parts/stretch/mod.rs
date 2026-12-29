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
mod hands;
pub mod hits;
mod out;
mod pair;
mod places;
mod throat;
mod turns;
mod windows;

use out::Out;
use pair::{Bins, Lens};
use places::{Map, On, Place, EDGE};
use throat::Throat;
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
/// How many windows one core takes at a time.
const AT_ONCE: usize = 16;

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
    sound: Sound<'a>,
    long: usize,
    hits: Vec<usize>,
    /// For each core that works on it, a lens of every size.
    hands: Vec<Vec<Lens>>,
}

/// The recording, and through which windows to look at it.
struct Sound<'a> {
    sides: Vec<&'a [f32]>,
    rate: f32,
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
    /// How it differs from what would go on from the window before, if there is one.
    between: Between,
    /// On a hit: how loud each region is before it and after it.
    around: Option<[Vec<f32>; 2]>,
    /// By what angle each region is turned.
    turns: Vec<f32>,
    /// How much louder each bin becomes, if that is asked for.
    gains: Option<Vec<f32>>,
}

impl<'a> Heard<'a> {
    pub fn new(sides: &[&'a [f32]], rate: f32) -> Self {
        let long = sides.iter().map(|s| s.len()).max().unwrap_or(0);
        Self::by(hands::there_are(long, rate), sides, rate)
    }

    /// With so many cores at work. What comes out is the same to the bit however many it is.
    fn by(hands: usize, sides: &[&'a [f32]], rate: f32) -> Self {
        let long = sides.iter().map(|s| s.len()).max().unwrap_or(0);
        let sized = |n: usize| Lens::new((n as f32 * scale(rate)) as usize);
        let lenses: Vec<Lens> = SIZES.into_iter().map(sized).collect();
        let mut hands = vec![lenses; hands];
        let hits = hits::found(hands.len(), sides, rate);
        let windows = Windows::choose(sides, rate, &mut hands, &hits);
        Self {
            sound: Sound {
                sides: sides.to_vec(),
                rate,
                windows,
            },
            long,
            hits,
            hands,
        }
    }

    /// Where something is struck, in samples.
    pub fn hits(&self) -> &[usize] {
        &self.hits
    }

    /// All of the sides, made `long` samples long. If that is as long as they are, they are
    /// what they were to the bit.
    pub fn stretched(&mut self, long: usize) -> Vec<Vec<f32>> {
        self.to_be_read(long, 1.0)
    }

    /// All of the sides, made `long` samples long and to be read `speed` times as fast after
    /// that: a voice is then as high as that makes it, and still the same one's. What is
    /// read is `long / speed` samples.
    pub fn to_be_read(&mut self, long: usize, speed: f32) -> Vec<Vec<f32>> {
        let Self { sound, hands, .. } = self;
        let same = long == self.long && speed == 1.0;
        if same || long == 0 || self.long == 0 {
            let copy = |s: &&[f32]| {
                let there = &s[..s.len().min(long)];
                [there, &vec![0.0; long - there.len()]].concat()
            };
            return sound.sides.iter().map(copy).collect();
        }
        let map = Map::through(&self.hits, [self.long, long], sound.rate);
        let sizes: Vec<usize> = hands[0].iter().map(Lens::size).collect();
        let places = map.places(|from| sizes[sound.windows.size(from)]);
        let towards = (TOWARDS * sound.rate) as i64;

        let throat = (speed != 1.0).then(|| Throat::new(speed, sound.rate));

        let mut out = Out::new(sound.sides.len(), long);
        let mut held: Vec<Read> = Vec::new();
        let mut done: Vec<Read> = Vec::new();
        // Some at a time: they are read side by side, turned one after the other, since each
        // goes on from the last, and laid down side by side again.
        let some = AT_ONCE * hands.len();
        for first in (0..places.len()).step_by(some) {
            let these: Vec<usize> = (first..places.len().min(first + some)).collect();
            let read = hands::each(hands, these, |lenses, i| {
                let last = i.checked_sub(1).map(|i| places[i]);
                sound.read(lenses, places[i], last, &map, throat.clone())
            });
            for mut read in read {
                // The last is still held: it is not let go before the next has been turned.
                if let Some(last) = held.last() {
                    sound.go_on(&mut hands[0], last, &mut read);
                }
                let left = match read.place.on {
                    On::Between => None,
                    On::Hit => Some(read.struck()),
                    // The end is as it was recorded, so that what follows it there can follow
                    // it here: the other half of a recording that was cut, or its own
                    // beginning.
                    On::End => Some(read.turns.iter_mut().map(recorded).collect()),
                };
                let over = match left {
                    Some(left) => {
                        sound.bring(&mut held, &read, left);
                        held.len()
                    }
                    None => held
                        .iter()
                        .take_while(|r| read.place.to - r.place.to > towards)
                        .count(),
                };
                held.push(read);
                done.extend(held.drain(..over));
            }
            if first + some >= places.len() {
                done.append(&mut held);
            }
            let laid = hands::each(hands, std::mem::take(&mut done), |lenses, read| {
                sound.back(lenses, read)
            });
            for read in laid {
                for (i, pair) in read.pairs.iter().enumerate() {
                    out.add(i, read.place.to, &read.window, pair);
                }
                out.count(read.place.to, &read.window);
            }
        }
        out.done()
    }
}

fn lens(lenses: &mut [Lens], size: usize) -> &mut Lens {
    let of = lenses.iter_mut().find(|l| l.size() == size);
    of.expect("a size there is")
}

/// How loud all sides are together, bin by bin.
fn power(lens: &Lens, pairs: &[Bins]) -> Vec<f32> {
    let mut power = vec![0.0; lens.size() / 2 + 1];
    pairs.iter().for_each(|x| lens.power(x, &mut power));
    power
}

impl Sound<'_> {
    /// The spectra of all sides about `from`, through a window.
    fn look(&self, lens: &mut Lens, from: i64, window: &[f32]) -> Vec<Bins> {
        let pairs = self.sides.chunks(2).map(|pair| {
            let mut bins = Bins::default();
            lens.look(pair, from, window, &mut bins);
            bins
        });
        pairs.collect()
    }

    /// Read the window at `place`, and what there is to know of it to turn it so that it goes
    /// on from the one at `last`.
    fn read(
        &self,
        lenses: &mut [Lens],
        place: Place,
        last: Option<Place>,
        map: &Map,
        throat: Option<Throat>,
    ) -> Read {
        let Place { to, from, size, .. } = place;
        let lens = lens(lenses, size);
        let mut window = lens.window.clone();
        map.part(&place, &mut window);
        let pairs = self.look(lens, from, &window);
        let loud = power(lens, &pairs);
        let mut regions = Regions::default();
        regions.of(&loud);
        let gains = throat.map(|mut throat| throat.gains(&loud, &regions.peaks));

        let mut between = Between::default();
        if let Some(last) = last {
            between.clear(size);
            // Where it would have been read had nothing been stretched since.
            let by_itself = last.from + to - last.to;
            if by_itself == from {
                between.d.re = loud;
            } else {
                let on = self.look(lens, by_itself, &window);
                for (z, x) in on.iter().zip(&pairs) {
                    lens.against(z, x, &mut between.d);
                }
            }
        }
        let around = (place.on == On::Hit).then(|| {
            let whole = lens.window.clone();
            let edge = size / 2 - (0.5 * EDGE * scale(self.rate)) as usize;
            [0..edge, edge..size].map(|keep| {
                let mut one = vec![0.0; size];
                one[keep.clone()].copy_from_slice(&whole[keep]);
                let pairs = self.look(lens, from, &one);
                regions.sums(&power(lens, &pairs))
            })
        });
        Read {
            turns: vec![0.0; regions.peaks.len()],
            place,
            window,
            pairs,
            regions,
            between,
            around,
            gains,
        }
    }

    /// Turn what has been read so that it goes on from `last`.
    fn go_on(&self, lenses: &mut [Lens], last: &Read, read: &mut Read) {
        let size = read.place.size;
        let mut between = std::mem::take(&mut read.between);
        between.turn(size, &last.regions, &last.turns, last.place.size);
        read.turns = between.angles(lens(lenses, size), self.rate, &read.regions);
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

    /// Turn a window, and take it back from its spectrum.
    fn back(&self, lenses: &mut [Lens], mut read: Read) -> Read {
        let place = read.place;
        let by = read.regions.spread(&read.turns);
        let noise = out::share(&place, self.windows.noise(place.from), self.rate);
        let lens = lens(lenses, place.size);
        for (i, pair) in read.pairs.iter_mut().enumerate() {
            lens.turn(pair, &by);
            if let Some(share) = &noise {
                out::afresh(lens, self.rate, &read.window, &place, i, share, pair);
            }
            if let Some(gains) = &read.gains {
                louder(pair, gains);
            }
            lens.back(pair);
        }
        read
    }
}

/// Make both sides so many times as loud, bin by bin up to the middle one.
fn louder(x: &mut Bins, gains: &[f32]) {
    let n = x.re.len();
    for x in [&mut x.re, &mut x.im] {
        let (up, down) = x.split_at_mut(n / 2 + 1);
        up.iter_mut().zip(gains).for_each(|(x, g)| *x *= g);
        let gains = gains[1..n / 2].iter().rev();
        down.iter_mut().zip(gains).for_each(|(x, g)| *x *= g);
    }
}

impl Read {
    /// At a hit, what begins with it is as it was recorded. By how much each region is
    /// not turned that would have been, for going on.
    fn struck(&mut self) -> Vec<f32> {
        let [before, after] = self.around.take().unwrap_or_default();
        let floor = 1e-9 * after.iter().fold(0.0f32, |m, &a| m.max(a));
        let levels = before.iter().zip(&after);
        (levels.zip(&mut self.turns))
            .map(|((before, after), turn)| {
                if after + floor <= BEGINS * (before + floor) {
                    return 0.0;
                }
                recorded(turn)
            })
            .collect()
    }
}

/// Do not turn it after all. By how much more it would have had to be turned to be back where
/// it was.
fn recorded(turn: &mut f32) -> f32 {
    wrapped(-std::mem::take(turn))
}

#[cfg(test)]
mod tests;
