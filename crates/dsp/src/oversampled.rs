//! **Any processor run faster than the song**: at two, four or eight times its
//! rate, and back.
//!
//! Whatever bends a sound (a distortion, a fast compressor, an oscillator that
//! is drawn naively) makes harmonics, and those over half the sample rate come
//! back down as tones that have nothing to do with the note. Run faster, there
//! is room for them, and they are filtered away before the rate is halved again.
//! Many of the built-ins see to that themselves where they need it. This does it
//! to a processor from outside, so to a hosted plugin as well: [`Oversampled`]
//! is a [`Plugin`] around another one, which believes the project is at the
//! higher rate.
//!
//! # The filters
//!
//! Each doubling is a half-band filter with a straight phase (Kaiser's window).
//! The one next to the song's rate is flat to 20 kHz at 44.1 kHz and 100 dB down
//! from 24.1 kHz on, so what does fold back lands over 20 kHz; the others have
//! an octave and more to do it in and are short.
//!
//! A straight phase costs a wait, the same for every frequency, which is what
//! lets the host make up for it exactly: 69 samples for an effect at twice the
//! rate, 77 at four times and 79 at eight. The filters built into some effects
//! ([`parts::down`](crate::parts::down)) are hardly late and turn the phase of
//! the treble instead, which is right inside a synthesiser and wrong here, where
//! what comes out may be mixed with the same sound from another track.
//!
//! # Time
//!
//! Notes, the place in the song and the side-chain are told at the higher rate,
//! and as late as the sound they belong to. Everything the processor does is cut
//! into the same pieces whatever the blocks are cut into.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use applause_plugin::{MAX_BLOCK, NoteEvent, Outs, OUTS, ParamInfo, Plugin, PluginKind, SongLoop, SongPosition, TakesState, Watch};

/// How many times faster there is to choose from, besides not at all.
pub const TIMES: [usize; 3] = [2, 4, 8];

/// The highest rate anything is run at. Hosted plugins are seldom tried higher,
/// and there is nothing to be won.
pub const MOST_RATE: f32 = 384_000.0;

/// How many times faster a processor asked for `times` is run in a project at
/// `rate`: as many, or as fit under [`MOST_RATE`].
pub fn fitting(times: usize, rate: f32) -> usize {
    let mut fits = 1;
    while fits * 2 <= times.min(8) && rate * (fits * 2) as f32 <= MOST_RATE {
        fits *= 2;
    }
    fits
}

/// How long the filters are: each has `4 * k + 3` taps, of which every other one
/// is nought but for the middle.
const NEAR: usize = 34;
const MIDDLE: usize = 7;
const FAR: usize = 4;

/// How many numbers are summed side by side.
const LANES: usize = 8;

/// The even taps of a half-band filter, `2 * k + 2` of them, whose sum is a
/// half, after as many noughts as make them whole [`LANES`]. The middle tap, a
/// half itself, is the only odd one there is.
fn half_band(k: usize) -> Vec<f32> {
    let middle = (2 * k + 1) as f64;
    // 100 dB, by Kaiser's rule.
    let beta = 0.1102 * (100.0 - 8.7);
    let taps: Vec<f64> = (0..2 * k + 2)
        .map(|j| {
            let from = 2.0 * j as f64 - middle;
            let turn = std::f64::consts::FRAC_PI_2 * from;
            let edge = (1.0 - (from / middle).powi(2)).max(0.0).sqrt();
            turn.sin() / turn * bessel(beta * edge)
        })
        .collect();
    let sum: f64 = taps.iter().sum();
    let mut all = vec![0.0; taps.len().next_multiple_of(LANES) - taps.len()];
    all.extend(taps.iter().map(|t| (t * 0.5 / sum) as f32));
    all
}

/// Bessel's function of the first kind and order nought, of an imaginary number.
fn bessel(x: f64) -> f64 {
    let (mut sum, mut term) = (1.0, 1.0);
    for n in 1..60 {
        term *= (x / (2.0 * f64::from(n))).powi(2);
        sum += term;
    }
    sum
}

#[inline(always)]
fn dot(taps: &[f32], of: &[f32]) -> f32 {
    let mut sums = [0.0f32; LANES];
    for (t, x) in taps.chunks_exact(LANES).zip(of.chunks_exact(LANES)) {
        for i in 0..LANES {
            sums[i] += t[i] * x[i];
        }
    }
    let [a, b, c, d, e, f, g, h] = sums;
    ((a + b) + (c + d)) + ((e + f) + (g + h))
}

/// The last samples of a stream, the oldest first, and room for a block after
/// them, so that a filter reads both in one piece.
struct Past {
    all: Vec<f32>,
    keep: usize,
}

impl Past {
    fn new(keep: usize) -> Self {
        let all = vec![0.0; keep + MAX_BLOCK];
        Self { all, keep }
    }

    /// Where the next `n` samples go.
    fn next(&mut self, n: usize) -> &mut [f32] {
        &mut self.all[self.keep..self.keep + n]
    }

    /// Those `n` are past.
    fn move_on(&mut self, n: usize) {
        self.all.copy_within(n..n + self.keep, 0);
    }
}

/// One doubling of one side.
struct Up {
    k: usize,
    taps: Vec<f32>,
    past: Past,
}

impl Up {
    fn new(k: usize) -> Self {
        let taps = half_band(k);
        let past = Past::new(taps.len() - 1);
        Self { k, taps, past }
    }

    /// The first `n` samples of `x` at twice the rate, `2 * k + 1` late there.
    fn run(&mut self, x: &mut [f32], n: usize) {
        self.past.next(n).copy_from_slice(&x[..n]);
        for i in 0..n {
            let upto = self.past.keep + i;
            let of = &self.past.all[upto + 1 - self.taps.len()..=upto];
            x[2 * i] = 2.0 * dot(&self.taps, of);
            x[2 * i + 1] = self.past.all[upto - self.k];
        }
        self.past.move_on(n);
    }
}

/// One halving of one side.
struct Down {
    k: usize,
    taps: Vec<f32>,
    even: Past,
    odd: Past,
}

impl Down {
    fn new(k: usize) -> Self {
        let taps = half_band(k);
        let (even, odd) = (Past::new(taps.len() - 1), Past::new(k + 1));
        Self { k, taps, even, odd }
    }

    /// The first `2 * n` samples of `x` at half the rate, `2 * k + 1` of theirs
    /// late.
    fn run(&mut self, x: &mut [f32], n: usize) {
        for (i, two) in x[..2 * n].chunks_exact(2).enumerate() {
            self.even.all[self.even.keep + i] = two[0];
            self.odd.all[self.odd.keep + i] = two[1];
        }
        for (i, y) in x[..n].iter_mut().enumerate() {
            let upto = self.even.keep + i;
            let of = &self.even.all[upto + 1 - self.taps.len()..=upto];
            *y = dot(&self.taps, of) + 0.5 * self.odd.all[self.odd.keep + i - self.k - 1];
        }
        self.even.move_on(n);
        self.odd.move_on(n);
    }
}

/// How long the filters are that `times` needs, from the song's rate up.
fn filters(times: usize) -> &'static [usize] {
    match times {
        0 | 1 => &[],
        2 | 3 => &[NEAR],
        4..=7 => &[NEAR, MIDDLE],
        _ => &[NEAR, MIDDLE, FAR],
    }
}

/// How late going up, or coming down, makes the sound, in samples of the higher
/// rate.
fn one_way(times: usize) -> usize {
    let each = filters(times).iter().enumerate();
    each.map(|(s, k)| (2 * k + 1) * (times >> (s + 1))).sum()
}

/// How late a processor of `kind` is at the song's rate when it is run at
/// `times` that, and `inside` samples late there; and how many samples it has to
/// wait besides for that to be a whole number.
fn lateness(times: usize, kind: PluginKind, inside: u32) -> (u32, usize) {
    if times <= 1 {
        return (inside, 0);
    }
    let ways = match kind {
        PluginKind::Effect => 2,
        PluginKind::Instrument => 1,
    };
    let all = ways * one_way(times) + inside as usize;
    let whole = all.next_multiple_of(times);
    ((whole / times) as u32, whole - all)
}

/// [`Plugin::latency`] of an [`Oversampled`] whose processor says `inside`.
pub fn latency(times: usize, kind: PluginKind, inside: u32) -> u32 {
    lateness(times, kind, inside).0
}

/// A side of the sound, on its way up and down.
struct Side {
    up: Vec<Up>,
    down: Vec<Down>,
    /// For a latency that is whole.
    wait: Past,
    x: Vec<f32>,
}

impl Side {
    fn new(times: usize, wait: usize) -> Self {
        let each = filters(times);
        Self {
            up: each.iter().map(|&k| Up::new(k)).collect(),
            down: each.iter().map(|&k| Down::new(k)).collect(),
            wait: Past::new(wait),
            x: vec![0.0; MAX_BLOCK],
        }
    }

    fn climb(&mut self, from: &[f32]) {
        self.x[..from.len()].copy_from_slice(from);
        for (s, up) in self.up.iter_mut().enumerate() {
            up.run(&mut self.x, from.len() << s);
        }
    }

    fn descend(&mut self, to: &mut [f32]) {
        let n = to.len() << self.down.len();
        self.wait.next(n).copy_from_slice(&self.x[..n]);
        self.x[..n].copy_from_slice(&self.wait.all[..n]);
        self.wait.move_on(n);
        for (s, down) in self.down.iter_mut().enumerate().rev() {
            down.run(&mut self.x, to.len() << s);
        }
        to.copy_from_slice(&self.x[..to.len()]);
    }
}

/// Where a processor is left when whoever plays it lets go of it, instead of
/// coming to an end: so that it can be played again as it was.
pub type Home = Arc<Mutex<Option<Box<dyn Plugin>>>>;

/// As many notes as wait for their sound, or places in the song: more than come
/// in two blocks.
const NOTES: usize = 2048;
const PLACES: usize = 256;

/// A processor run at a multiple of the song's rate. See the [module](self).
pub struct Oversampled {
    /// Always there, until this is dropped.
    inner: Option<Box<dyn Plugin>>,
    home: Option<Home>,
    times: usize,
    kind: PluginKind,
    /// The higher one.
    rate: f64,
    late: u32,
    sides: [Side; 2],
    /// The same for the outputs that are wanted apart, and where they are made.
    outs: Vec<[Side; 2]>,
    out_x: Vec<[Vec<f32>; 2]>,
    /// The side-chain, if this block has one.
    key: Side,
    keyed: bool,
    detector: Vec<f32>,
    /// Samples of the higher rate there have been, which the times below are in.
    now: u64,
    /// How much later than it was told something counts: as late as the sound.
    behind: u64,
    notes: VecDeque<(u64, NoteEvent)>,
    these: Vec<NoteEvent>,
    places: VecDeque<(u64, SongPosition)>,
    place: Option<(u64, SongPosition)>,
    song: Vec<SongPosition>,
}

impl Oversampled {
    /// `inner`, which has been prepared for `times` a project's `rate` and for
    /// blocks of [`MAX_BLOCK`], and has all it is given before it plays. One
    /// time is `inner` as it is.
    pub fn new(inner: Box<dyn Plugin>, times: usize, rate: f32) -> Self {
        let kind = inner.kind();
        // As it is, nothing waits.
        let room = |most: usize| if times > 1 { most } else { 0 };
        let mut new = Self {
            inner: Some(inner),
            home: None,
            times,
            kind,
            rate: f64::from(rate) * times as f64,
            late: 0,
            sides: [Side::new(1, 0), Side::new(1, 0)],
            outs: Vec::new(),
            out_x: Vec::new(),
            key: Side::new(1, 0),
            keyed: false,
            detector: vec![0.0; MAX_BLOCK],
            now: 0,
            behind: 0,
            notes: VecDeque::with_capacity(room(NOTES)),
            these: Vec::with_capacity(room(NOTES)),
            places: VecDeque::with_capacity(room(PLACES)),
            place: None,
            song: Vec::with_capacity(room(PLACES)),
        };
        new.start_over();
        new
    }

    /// The same, leaving the processor at `home` in the end.
    pub fn with_home(mut self, home: Home) -> Self {
        self.home = Some(home);
        self
    }

    /// Everything here as if nothing had been played.
    fn start_over(&mut self) {
        let (late, wait) = lateness(self.times, self.kind, self.inner().latency());
        self.late = late;
        self.sides = [Side::new(self.times, wait), Side::new(self.times, wait)];
        let outs = match self.times > 1 && self.inner().has_outs() {
            true => OUTS,
            false => 0,
        };
        let two = |_| [0, 1].map(|_| Side::new(self.times, wait));
        self.outs = (0..outs).map(two).collect();
        self.out_x = (0..outs).map(|_| [0, 1].map(|_| vec![0.0; MAX_BLOCK])).collect();
        self.key = Side::new(self.times, 0);
        self.keyed = false;
        self.now = 0;
        self.behind = match self.kind {
            PluginKind::Effect => one_way(self.times) as u64,
            PluginKind::Instrument => 0,
        };
        self.notes.clear();
        self.places.clear();
        self.place = None;
    }

    fn inner(&self) -> &dyn Plugin {
        self.inner.as_deref().expect("there until the end")
    }

    fn inner_mut(&mut self) -> &mut dyn Plugin {
        self.inner.as_deref_mut().expect("there until the end")
    }

    /// When something at `frame` of the block about to be played counts.
    fn when(&self, frame: u32) -> u64 {
        self.now + u64::from(frame) * self.times as u64 + self.behind
    }

    /// Where the song is in the `n` samples from now, for the processor.
    fn tell_song(&mut self, n: usize) {
        self.song.clear();
        while let Some(next) = self.places.front().filter(|p| p.0 <= self.now) {
            self.place = Some(*next);
            self.places.pop_front();
        }
        // The first there ever was may not have come yet: it is on its way there.
        let Some((at, place)) = self.place.or(self.places.front().copied()) else {
            return;
        };
        self.song
            .push(moved(&place, self.now as i64 - at as i64, self.rate));
        while let Some(next) = self.places.front().filter(|p| p.0 < self.now + n as u64) {
            let frame = (next.0 - self.now) as u32;
            self.song.push(SongPosition { frame, ..next.1 });
            self.place = Some(*next);
            self.places.pop_front();
        }
        let inner = self.inner.as_deref_mut().expect("there until the end");
        inner.set_song(&self.song);
    }

    /// The notes of the `n` samples from now.
    fn gather(&mut self, n: usize) {
        self.these.clear();
        while let Some(next) = self.notes.front().filter(|e| e.0 < self.now + n as u64) {
            let frame = next.0.saturating_sub(self.now) as u32;
            self.these.push(next.1.on_frame(frame));
            self.notes.pop_front();
        }
    }
}

/// `place` as it is `by` samples later, or earlier, at the first of a block.
fn moved(place: &SongPosition, by: i64, rate: f64) -> SongPosition {
    let mut on = SongPosition { frame: 0, ..*place };
    if on.playing {
        on.sample += by;
        on.beat += by as f64 * on.tempo / (60.0 * rate);
    }
    on
}

impl Drop for Oversampled {
    fn drop(&mut self) {
        if let Some(home) = &self.home {
            *home.lock().unwrap_or_else(|e| e.into_inner()) = self.inner.take();
        }
    }
}

impl Plugin for Oversampled {
    fn kind(&self) -> PluginKind {
        self.kind
    }

    fn name(&self) -> &str {
        self.inner().name()
    }

    fn prepare(&mut self, sample_rate: f32, max_block: usize) {
        let (rate, block) = match self.times {
            1 => (sample_rate, max_block),
            times => (sample_rate * times as f32, MAX_BLOCK),
        };
        self.rate = f64::from(rate);
        self.inner_mut().prepare(rate, block);
        self.start_over();
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], notes: &[NoteEvent]) {
        self.process_outs(l, r, notes, &mut Outs::none());
    }

    fn process_outs(
        &mut self,
        l: &mut [f32],
        r: &mut [f32],
        notes: &[NoteEvent],
        outs: &mut Outs<'_>,
    ) {
        if self.times == 1 {
            return self.inner_mut().process_outs(l, r, notes, outs);
        }
        for note in notes {
            let times = self.times as u32;
            let note = match *note {
                NoteEvent::Length {
                    frame,
                    pitch,
                    samples,
                } => NoteEvent::Length {
                    frame,
                    pitch,
                    samples: samples.saturating_mul(times),
                },
                other => other,
            };
            if self.notes.len() < NOTES {
                self.notes.push_back((self.when(note.frame()), note));
            }
        }
        let (all, keyed) = (l.len().min(r.len()), std::mem::take(&mut self.keyed));
        let most = MAX_BLOCK / self.times;
        let mut from = 0;
        while from < all {
            let upto = all.min(from + most);
            let n = (upto - from) * self.times;
            let (l, r) = (&mut l[from..upto], &mut r[from..upto]);
            if self.kind == PluginKind::Effect {
                self.sides[0].climb(l);
                self.sides[1].climb(r);
            }
            if keyed {
                self.key.climb(&self.detector[from..upto]);
                let inner = self.inner.as_deref_mut().expect("there until the end");
                inner.set_sidechain(&self.key.x[..n]);
            }
            self.tell_song(n);
            self.gather(n);
            let [a, b] = &mut self.sides;
            let inner = self.inner.as_deref_mut().expect("there until the end");
            let (left, right) = (&mut a.x[..n], &mut b.x[..n]);
            if outs.is_empty() {
                inner.process(left, right, &self.these);
            } else {
                let most = self.out_x.len().min(self.outs.len());
                let ids = &outs.ids()[..outs.ids().len().min(most)];
                let those = &mut self.out_x[..ids.len()];
                those.iter_mut().flatten().for_each(|x| x[..n].fill(0.0));
                inner.process_outs(left, right, &self.these, &mut Outs::new(ids, those));
                for (k, sides) in self.outs[..ids.len()].iter_mut().enumerate() {
                    let to = outs.at(k);
                    for ((side, to), x) in sides.iter_mut().zip(to).zip(&self.out_x[k]) {
                        side.x[..n].copy_from_slice(&x[..n]);
                        side.descend(&mut to[from..upto]);
                    }
                }
            }
            a.descend(l);
            b.descend(r);
            self.now += n as u64;
            from = upto;
        }
    }

    fn has_outs(&self) -> bool {
        self.inner().has_outs()
    }

    fn params(&self) -> Vec<ParamInfo> {
        self.inner().params()
    }

    fn set_param(&mut self, id: u32, value: f32) {
        self.inner_mut().set_param(id, value);
    }

    fn turn(&mut self, id: u32, value: f32) {
        self.inner_mut().turn(id, value);
    }

    fn take_param_edits(&mut self, report: &mut dyn FnMut(u32, f32)) {
        self.inner_mut().take_param_edits(report);
    }

    fn set_sidechain(&mut self, detector: &[f32]) {
        if self.times == 1 {
            return self.inner_mut().set_sidechain(detector);
        }
        let n = detector.len().min(MAX_BLOCK);
        self.detector[..n].copy_from_slice(&detector[..n]);
        self.detector[n..].fill(0.0);
        self.keyed = true;
    }

    fn hears_notes(&self) -> bool {
        self.inner().hears_notes()
    }

    fn settled(&self) -> Option<u32> {
        self.inner().settled()
    }

    fn follows_song(&self) -> bool {
        self.inner().follows_song()
    }

    fn set_song(&mut self, song: &[SongPosition]) {
        if self.times == 1 {
            return self.inner_mut().set_song(song);
        }
        let times = self.times as u64;
        let ends = |l: SongLoop| SongLoop {
            start: l.start * times,
            end: l.end * times,
            ..l
        };
        for place in song {
            let higher = SongPosition {
                sample: place.sample * times as i64,
                looping: place.looping.map(ends),
                ..*place
            };
            if self.places.len() < PLACES {
                self.places.push_back((self.when(place.frame), higher));
            }
        }
    }

    // On frames of the project's rate: one that does is never run faster.
    fn sends(&self) -> bool {
        self.inner().sends()
    }

    fn take_sent(&mut self, to: &mut dyn FnMut(i32, [u8; 3], u8)) {
        self.inner_mut().take_sent(to);
    }

    fn watch(&self) -> Option<Arc<Watch>> {
        self.inner().watch()
    }

    fn shapes_notes(&self) -> bool {
        self.inner().shapes_notes()
    }

    fn shape(
        &mut self,
        notes: &[NoteEvent],
        out: &mut Vec<NoteEvent>,
        frames: u32,
        bypassed: bool,
    ) {
        self.inner_mut().shape(notes, out, frames, bypassed);
    }

    fn all_notes_off(&mut self) {
        self.notes.clear();
        self.inner_mut().all_notes_off();
    }

    fn latency(&self) -> u32 {
        self.late
    }

    fn takes_state(&self) -> Option<Arc<dyn TakesState>> {
        self.inner().takes_state()
    }
}
