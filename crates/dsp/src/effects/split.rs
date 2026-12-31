//! **The split**: the sound taken apart, for other effects to work on a part of
//! it, and put together again. In two, three or four bands; into its middle and
//! its sides; or into left and right.
//!
//! It is the two halves of an effect with a hole between them
//! ([`Plugin::take_apart`] and [`Plugin::put_together`]). What is in the hole is
//! the engine's affair; with nothing there, [`Plugin::process`] is both halves.
//!
//! # The bands
//!
//! The crossovers are Linkwitz and Riley's of the fourth order, the same filters
//! as the multiband compressor's ([`super::multiband::split`]): they are not late,
//! and the bands add up to the sound with its loudness at every frequency as it
//! was. What they cost is phase. The sum is an all-pass, so near a crossover the
//! sound comes a little later than elsewhere, about a cycle's worth in all, and a
//! split in parallel with the same sound unsplit would leave dips there.
//!
//! # The middle and the sides
//!
//! Every part is a stereo sound of its own, so that whatever is put on it finds
//! what it expects. The middle is on both sides alike. So are the sides: what is
//! put on them hears `(l − r) / 2` left and right, and not one the other upside
//! down, which a reverb that begins by adding the two would hear as nothing. The
//! right is turned over on the way out. What an effect makes different left from
//! right on either of them is therefore kept, and nothing is folded to mono.
//! Taking apart and putting together is exact but for the rounding.

use std::sync::Arc;

use applause_plugin::{NoteEvent, ParamInfo, Parts, Plugin, PluginKind, Watch, PARTS};

use super::common::{Glide, Pace};
use super::level::{self, lin};
use super::multiband::split::{place, Eight, Filter, LANES, OVER, TURNED, UNDER};
use super::multiband::APART;
use crate::shelf::Preset;

/// Readings a second told to whoever is watching: how loud every part is as it
/// goes back in, in dB.
pub const READINGS: f32 = 60.0;
pub const FLOOR: f32 = -120.0;

/// Samples between one place of a crossover on its way and the next.
const STEP: usize = 16;
/// Samples between one look at whether there is anything left and the next.
const CHUNK: usize = 64;
/// The most filters there are between the sound and a band of it.
const ROWS: usize = 5;

pub fn make() -> Box<dyn Plugin> {
    Box::new(Split::new())
}

/// What the sound is taken into.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Way {
    Two,
    Three,
    Four,
    MidSide,
    LeftRight,
}

impl Way {
    pub const ALL: [Way; 5] = [Way::Two, Way::Three, Way::Four, Way::MidSide, Way::LeftRight];

    /// The one a value of [`Split::WAY`] means.
    pub fn of(value: f32) -> Self {
        Self::ALL[(value.max(0.0) + 0.5) as usize % Self::ALL.len()]
    }

    pub const fn name(self) -> &'static str {
        match self {
            Way::Two => "Two bands",
            Way::Three => "Three bands",
            Way::Four => "Four bands",
            Way::MidSide => "Mid / side",
            Way::LeftRight => "Left / right",
        }
    }

    /// What each of its parts is called. There are as many as there are names.
    pub const fn parts(self) -> &'static [&'static str] {
        match self {
            Way::Two => &["Low", "High"],
            Way::Three => &["Low", "Mid", "High"],
            Way::Four => &["Low", "Low mid", "High mid", "High"],
            Way::MidSide => &["Middle", "Sides"],
            Way::LeftRight => &["Left", "Right"],
        }
    }

    /// How many crossovers it has.
    pub const fn crossovers(self) -> usize {
        match self {
            Way::MidSide | Way::LeftRight => 0,
            _ => self.parts().len() - 1,
        }
    }
}

/// What a parameter of a part is about.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Field {
    Level,
    Muted,
    Alone,
}

/// The number of a part's parameter, the first part being 0.
pub const fn param(part: usize, field: Field) -> u32 {
    10 + 10 * part as u32 + field as u32
}

/// The crossovers as they are used, the first `n` of them: in order, and apart.
pub fn crossovers(set: [f32; 3], n: usize, sr: f32) -> [f32; 3] {
    let mut out = set;
    let mut least = 10.0;
    for (k, hz) in out.iter_mut().enumerate().take(n) {
        let most = sr * 0.45 / APART.powi((n - 1 - k) as i32);
        *hz = hz.max(least).min(most);
        least = *hz * APART;
    }
    out
}

/// How much of the sound at `hz` is in a band, in dB, with the crossovers where
/// [`crossovers`] says: what a picture draws.
pub fn response(way: Way, band: usize, hz: f32, at: [f32; 3]) -> f32 {
    let under = |k: usize| 1.0 / (1.0 + (hz / at[k]).powi(4));
    let over = |k: usize| 1.0 - under(k);
    let g = match (way, band) {
        (Way::MidSide | Way::LeftRight, _) => 1.0,
        (Way::Four, _) => return super::multiband::split::response(band, hz, at),
        (_, 0) => under(0),
        (Way::Two, _) => over(0),
        (_, 1) => over(0) * under(1),
        _ => over(0) * over(1),
    };
    20.0 * g.max(1e-9).log10()
}

/// The filters: a lane for every band on the left, and then on the right.
#[derive(Default)]
struct Bands {
    row: [Filter<LANES>; ROWS],
    /// How many of them there is anything to do for.
    rows: usize,
}

impl Bands {
    fn tune(&mut self, way: Way, at: [f32; 3], sr: f32) {
        const AS_IT_IS: [f32; 3] = [1.0, 0.0, 0.0];
        let [one, two, three] = at.map(|hz| place(hz, sr));
        let still = (one, AS_IT_IS);
        // What a band goes through. One that never met a crossover is turned as
        // that would have turned it.
        let each: [[(f32, [f32; 3]); ROWS]; PARTS] = match way {
            Way::Two => [
                [(one, UNDER), (one, UNDER), still, still, still],
                [(one, OVER), (one, OVER), still, still, still],
                [still; ROWS],
                [still; ROWS],
            ],
            Way::Three => [
                [(one, UNDER), (one, UNDER), (two, TURNED), still, still],
                [(one, OVER), (one, OVER), (two, UNDER), (two, UNDER), still],
                [(one, OVER), (one, OVER), (two, OVER), (two, OVER), still],
                [still; ROWS],
            ],
            Way::Four => {
                let low = [(two, UNDER), (two, UNDER), (three, TURNED)];
                let high = [(two, OVER), (two, OVER), (one, TURNED)];
                let then = |a: [(f32, [f32; 3]); 3], b| [a[0], a[1], a[2], b, b];
                [
                    then(low, (one, UNDER)),
                    then(low, (one, OVER)),
                    then(high, (three, UNDER)),
                    then(high, (three, OVER)),
                ]
            }
            Way::MidSide | Way::LeftRight => return self.rows = 0,
        };
        self.rows = way.crossovers() + 1 + usize::from(way != Way::Two);
        for (k, row) in self.row.iter_mut().enumerate().take(self.rows) {
            for lane in 0..LANES {
                let (g, out) = each[lane % PARTS][k];
                row.set(lane, g, out);
            }
        }
    }

    fn run(&mut self, x: &mut [Eight]) {
        for f in &mut self.row[..self.rows] {
            let mut now = *f;
            for x in x.iter_mut() {
                *x = now.step(x);
            }
            *f = now;
        }
    }

    fn clear(&mut self) {
        self.row.iter_mut().for_each(Filter::clear);
    }

    fn tidy(&mut self) -> f32 {
        let all = self.row[..self.rows].iter_mut();
        all.fold(0.0, |most, f| most.max(f.tidy()))
    }
}

pub struct Split {
    sr: f32,
    way: Way,
    cross: [f32; 3],
    /// Level in dB, and the two switches, of every part.
    level: [f32; PARTS],
    muted: [bool; PARTS],
    alone: [bool; PARTS],

    cross_at: [Glide; 3],
    level_at: [Glide; PARTS],
    pace: Pace,
    bands: Bands,
    /// Samples since the crossovers on their way were last looked at.
    steps: usize,
    /// Samples of this chunk that are done, and whether all were silence.
    done: usize,
    quiet: bool,
    asleep: bool,
    report: Report,
}

impl Split {
    pub const WAY: u32 = 0;
    pub const CROSS: [u32; 3] = [1, 2, 3];

    pub fn new() -> Self {
        let mut out = Self {
            sr: 48_000.0,
            way: Way::Two,
            cross: [200.0, 2_500.0, 8_000.0],
            level: [0.0; PARTS],
            muted: [false; PARTS],
            alone: [false; PARTS],
            cross_at: [Glide::at(0.0); 3],
            level_at: [Glide::at(1.0); PARTS],
            pace: Pace::default(),
            bands: Bands::default(),
            steps: 0,
            done: 0,
            quiet: true,
            asleep: true,
            report: Report::new(),
        };
        out.aim();
        out
    }

    /// Send everything to where it was put.
    fn aim(&mut self) {
        let over = self.pace.over();
        let n = self.way.parts().len();
        let any = self.alone[..n].contains(&true);
        for part in 0..PARTS {
            let heard = part < n && !self.muted[part] && (!any || self.alone[part]);
            let to = if heard { lin(self.level[part]) } else { 0.0 };
            // Exactly as it was, for one that was left alone.
            let to = if heard && self.level[part] == 0.0 { 1.0 } else { to };
            self.level_at[part].go(to, over);
        }
        let over = if self.asleep { 0 } else { over };
        let cross = crossovers(self.cross, self.way.crossovers(), self.sr);
        for (at, hz) in self.cross_at.iter_mut().zip(cross) {
            at.go(hz.ln(), over);
        }
        if over == 0 {
            self.tune();
        }
    }

    fn tune(&mut self) {
        let at = self.cross_at.map(|g| g.now().exp());
        self.bands.tune(self.way, at, self.sr);
    }

    fn still(&self) -> bool {
        self.cross_at.iter().all(Glide::still)
    }

    /// The next few samples into bands: no more than a [`CHUNK`], or a [`STEP`]
    /// while a crossover is on its way.
    fn into_bands(&mut self, l: &[f32], r: &[f32], parts: &mut Parts<'_>, from: usize) {
        let n = l.len();
        let silent = level::peak(l) == 0.0 && level::peak(r) == 0.0;
        if !(self.asleep && silent) {
            self.asleep = false;
            let mut room = [[0.0; LANES]; CHUNK];
            let x = &mut room[..n];
            for (x, (l, r)) in x.iter_mut().zip(l.iter().zip(r)) {
                // What is not a number would never leave.
                let [l, r] = [*l, *r].map(|x| if x.abs() < 1e9 { x } else { 0.0 });
                *x = [l, l, l, l, r, r, r, r];
            }
            self.bands.run(x);
            for (part, [a, b]) in parts.iter_mut().enumerate().take(self.way.parts().len()) {
                let out = a[from..from + n].iter_mut().zip(&mut b[from..from + n]);
                for ((a, b), x) in out.zip(x.iter()) {
                    (*a, *b) = (x[part], x[part + PARTS]);
                }
            }
        } else {
            for [a, b] in parts.iter_mut() {
                a[from..from + n].fill(0.0);
                b[from..from + n].fill(0.0);
            }
        }
        self.quiet &= silent;
        if !self.still() {
            for _ in 0..n {
                self.cross_at.iter_mut().for_each(|g| _ = g.next());
            }
            self.steps += n;
            if self.steps >= STEP || self.still() {
                self.steps = 0;
                self.tune();
            }
        }
        self.done += n;
        if self.done == CHUNK {
            self.done = 0;
            let left = self.bands.tidy();
            if std::mem::replace(&mut self.quiet, true) && left < 1e-9 {
                self.sleep();
            }
        }
    }

    fn sleep(&mut self) {
        self.bands.clear();
        (self.asleep, self.steps) = (true, 0);
        self.cross_at.iter_mut().for_each(Glide::arrive);
        self.tune();
    }
}

impl Default for Split {
    fn default() -> Self {
        Self::new()
    }
}

/// What is told to a watcher.
struct Report {
    watch: Arc<Watch>,
    step: usize,
    left: usize,
    peaks: [f32; PARTS],
}

impl Report {
    fn new() -> Self {
        Self {
            watch: Watch::new(PARTS),
            step: 800,
            left: 800,
            peaks: [0.0; PARTS],
        }
    }

    /// A block has gone by, with each part this loud in it. A long block is one
    /// reading.
    fn done(&mut self, n: usize, peaks: [f32; PARTS]) {
        for (most, now) in self.peaks.iter_mut().zip(peaks) {
            *most = most.max(now);
        }
        self.left = self.left.saturating_sub(n);
        if self.left == 0 {
            self.watch.tell(&self.peaks.map(|x| level::db(x).max(FLOOR)));
            (self.left, self.peaks) = (self.step, [0.0; PARTS]);
        }
    }
}

impl Plugin for Split {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }

    fn name(&self) -> &str {
        "Split"
    }

    fn prepare(&mut self, sr: f32, _block: usize) {
        self.sr = sr.max(8_000.0);
        self.pace.prepare(self.sr);
        (self.quiet, self.done) = (true, 0);
        self.sleep();
        self.report.step = ((self.sr / READINGS) as usize).max(1);
        (self.report.left, self.report.peaks) = (self.report.step, [0.0; PARTS]);
        self.aim();
    }

    fn take_apart(&mut self, l: &[f32], r: &[f32], parts: &mut Parts<'_>) {
        let used = self.way.parts().len();
        for [a, b] in &mut parts[used..] {
            a.fill(0.0);
            b.fill(0.0);
        }
        match self.way {
            Way::MidSide => {
                let [[ml, mr], [sl, sr], ..] = parts;
                for (i, (l, r)) in l.iter().zip(r).enumerate() {
                    let (mid, side) = ((l + r) * 0.5, (l - r) * 0.5);
                    (ml[i], mr[i], sl[i], sr[i]) = (mid, mid, side, side);
                }
            }
            Way::LeftRight => {
                let [[ll, lr], [rl, rr], ..] = parts;
                ll.copy_from_slice(l);
                rr.copy_from_slice(r);
                lr.fill(0.0);
                rl.fill(0.0);
            }
            _ => {
                let mut from = 0;
                while from < l.len() {
                    let room = match self.still() {
                        true => CHUNK - self.done,
                        false => (CHUNK - self.done).min(STEP - self.steps),
                    };
                    let to = l.len().min(from + room);
                    self.into_bands(&l[from..to], &r[from..to], parts, from);
                    from = to;
                }
            }
        }
    }

    fn put_together(&mut self, parts: &Parts<'_>, l: &mut [f32], r: &mut [f32]) {
        l.fill(0.0);
        r.fill(0.0);
        let watched = self.report.watch.on();
        let mut peaks = [0.0; PARTS];
        for (part, [a, b]) in parts.iter().enumerate() {
            let gain = &mut self.level_at[part];
            // The sides are the other way up on the right.
            let over = match (self.way, part) {
                (Way::MidSide, 1) => -1.0,
                _ => 1.0,
            };
            if watched {
                peaks[part] = gain.now() * level::peak(a).max(level::peak(b));
            }
            let out = l.iter_mut().zip(r.iter_mut()).zip(a.iter().zip(b.iter()));
            if gain.still() {
                let by = gain.now();
                if by != 0.0 {
                    for ((l, r), (a, b)) in out {
                        *l += a * by;
                        *r += b * (by * over);
                    }
                }
            } else {
                for ((l, r), (a, b)) in out {
                    let by = gain.next();
                    *l += a * by;
                    *r += b * (by * over);
                }
            }
        }
        if watched {
            self.report.done(l.len(), peaks);
        }
        self.pace.begun();
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], _notes: &[NoteEvent]) {
        let n = l.len().min(r.len());
        let mut room = [[[0.0; CHUNK]; 2]; PARTS];
        for (l, r) in l[..n].chunks_mut(CHUNK).zip(r[..n].chunks_mut(CHUNK)) {
            let n = l.len();
            let mut parts = room.each_mut().map(|p| p.each_mut().map(|side| &mut side[..n]));
            self.take_apart(l, r, &mut parts);
            self.put_together(&parts, l, r);
        }
    }

    fn params(&self) -> Vec<ParamInfo> {
        let rest = Self::new();
        let names = Way::ALL.map(Way::name);
        let mut out = vec![
            ParamInfo::choice(Self::WAY, "into", &names, self.way as u8 as f32).with_default(0.0),
        ];
        for (k, id) in Self::CROSS.into_iter().enumerate() {
            let name = format!("crossover {} Hz", k + 1);
            let info = ParamInfo::new(id, name, 20.0, 16_000.0, self.cross[k]);
            out.push(info.with_default(rest.cross[k]).log());
        }
        let out_first = out.into_iter().map(|p| p.in_section("Split"));
        let parts = (0..PARTS).flat_map(|k| {
            let n = k + 1;
            let switch = |field, name: &str, on: bool| {
                let on = f32::from(on);
                ParamInfo::choice(param(k, field), format!("part {n} {name}"), &["Off", "On"], on)
                    .with_default(0.0)
            };
            let level = format!("part {n} level dB");
            [
                ParamInfo::new(param(k, Field::Level), level, -24.0, 24.0, self.level[k])
                    .with_default(0.0),
                switch(Field::Muted, "muted", self.muted[k]),
                switch(Field::Alone, "alone", self.alone[k]),
            ]
            .map(|p| p.in_section(format!("Part {n}")))
        });
        out_first.chain(parts).collect()
    }

    fn set_param(&mut self, id: u32, value: f32) {
        self.turn(id, value);
    }

    fn turn(&mut self, id: u32, value: f32) {
        if !value.is_finite() {
            return;
        }
        match id {
            Self::WAY => {
                let way = Way::of(value.min(Way::ALL.len() as f32 - 1.0));
                if way != self.way {
                    self.way = way;
                    // The filters are others, with nothing in them yet.
                    self.bands.clear();
                    self.cross_at.iter_mut().for_each(Glide::arrive);
                    self.aim();
                    self.tune();
                }
                return;
            }
            1..=3 => self.cross[id as usize - 1] = value.clamp(20.0, 16_000.0),
            10.. => {
                let (part, field) = ((id as usize - 10) / 10, (id - 10) % 10);
                if part >= PARTS {
                    return;
                }
                match field {
                    0 => self.level[part] = value.clamp(-24.0, 24.0),
                    1 => self.muted[part] = value >= 0.5,
                    2 => self.alone[part] = value >= 0.5,
                    _ => return,
                }
            }
            _ => return,
        }
        self.aim();
    }

    fn watch(&self) -> Option<Arc<Watch>> {
        Some(Arc::clone(&self.report.watch))
    }
}

/// Ways to take a sound apart. What to do with the parts is not in a preset:
/// that is other effects.
pub fn presets() -> &'static [Preset] {
    static ALL: std::sync::LazyLock<Vec<Preset>> = std::sync::LazyLock::new(|| {
        let preset = |name, family, way: Way, cross: &[f32]| Preset {
            name,
            family,
            sets: std::iter::once((Split::WAY, way as u8 as f32))
                .chain(Split::CROSS.into_iter().zip(cross.iter().copied()))
                .collect(),
            state: None,
        };
        vec![
            preset("Sub and the rest", "By frequency", Way::Two, &[90.0]),
            preset("Bass and the rest", "By frequency", Way::Two, &[200.0]),
            preset("Air and the rest", "By frequency", Way::Two, &[7_000.0]),
            preset("Bass, body, top", "By frequency", Way::Three, &[180.0, 3_000.0]),
            preset("For mastering", "By frequency", Way::Four, &[100.0, 800.0, 6_000.0]),
            preset("Middle and sides", "By place", Way::MidSide, &[]),
            preset("Left and right", "By place", Way::LeftRight, &[]),
        ]
    });
    &ALL
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn made(way: Way, sets: &[(u32, f32)]) -> Split {
        let mut p = Split::new();
        p.turn(Split::WAY, way as u8 as f32);
        sets.iter().for_each(|(id, v)| p.turn(*id, *v));
        p.prepare(SR, 512);
        p
    }

    /// Something of everything, and not the same on both sides.
    fn noise(n: usize) -> [Vec<f32>; 2] {
        let mut x = 0x1234_5678u32;
        let mut next = || {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (x >> 8) as f32 / (1 << 23) as f32 - 1.0
        };
        let l: Vec<f32> = (0..n).map(|_| next() * 0.5).collect();
        let r = l.iter().map(|l| l * 0.5 + next() * 0.25).collect();
        [l, r]
    }

    /// The size of `x` at `hz`, in dB.
    fn size(x: &[f32], hz: f32) -> f32 {
        let w = std::f64::consts::TAU * f64::from(hz / SR);
        let (a, b) = x.iter().enumerate().fold((0.0, 0.0), |(a, b), (k, x)| {
            let (s, c) = (w * k as f64).sin_cos();
            (a + f64::from(*x) * c, b + f64::from(*x) * s)
        });
        (10.0 * (a * a + b * b).max(1e-18).log10()) as f32
    }

    /// An impulse through it, whole or with only one part heard.
    fn impulse(way: Way, alone: Option<usize>) -> Vec<f32> {
        let sets = alone.map(|k| (param(k, Field::Alone), 1.0));
        let mut p = made(way, sets.as_slice());
        let (mut l, mut r) = (vec![0.0; 48_000], vec![0.0; 48_000]);
        (l[0], r[0]) = (1.0, 1.0);
        p.process(&mut l, &mut r, &[]);
        assert_eq!(l, r);
        l
    }

    #[test]
    fn the_bands_add_up_flat_and_are_where_the_picture_says() {
        for way in [Way::Two, Way::Three, Way::Four] {
            let whole = impulse(way, None);
            let bands: Vec<_> = (0..way.parts().len()).map(|k| impulse(way, Some(k))).collect();
            let at = crossovers(Split::new().cross, way.crossovers(), SR);
            for hz in [30.0, 120.0, 200.0, 500.0, 2_500.0, 3_300.0, 9_000.0, 18_000.0] {
                let sum = size(&whole, hz);
                assert!(sum.abs() < 0.01, "{way:?} at {hz}: {sum} dB");
                for (k, band) in bands.iter().enumerate().filter(|_| hz < 5_000.0) {
                    let (is, want) = (size(band, hz), response(way, k, hz, at));
                    assert!((is - want).abs() < 1.0 || want < -30.0, "{way:?} {k} at {hz}: {is}, {want}");
                }
            }
        }
    }

    #[test]
    fn middle_and_sides_and_left_and_right_come_back_as_they_were() {
        let [l, r] = noise(5_000);
        for way in [Way::MidSide, Way::LeftRight] {
            let mut p = made(way, &[]);
            let (mut a, mut b) = (l.clone(), r.clone());
            p.process(&mut a, &mut b, &[]);
            let off = a.iter().zip(&l).chain(b.iter().zip(&r)).map(|(a, b)| (a - b).abs());
            assert!(off.fold(0.0, f32::max) < 1e-7, "{way:?}");
        }
        // Without the sides it is mono, and without the middle it is upside down.
        for (muted, sign) in [(1, 1.0), (0, -1.0)] {
            let mut p = made(Way::MidSide, &[(param(muted, Field::Muted), 1.0)]);
            let (mut a, mut b) = (l.clone(), r.clone());
            p.process(&mut a, &mut b, &[]);
            assert!(a.iter().zip(&b).all(|(a, b)| *a == *b * sign));
            assert!(level::peak(&a) > 0.05);
        }
    }

    #[test]
    fn it_is_the_same_whatever_the_blocks_are_while_everything_moves() {
        let sound = noise(12_000);
        let run = |size: usize| {
            let mut p = made(Way::Three, &[]);
            let [mut l, mut r] = sound.clone();
            for (k, (l, r)) in l.chunks_mut(1_200).zip(r.chunks_mut(1_200)).enumerate() {
                p.turn(Split::CROSS[0], 100.0 + 90.0 * k as f32);
                p.turn(param(1, Field::Level), k as f32 - 5.0);
                for (l, r) in l.chunks_mut(size).zip(r.chunks_mut(size)) {
                    p.process(l, r, &[]);
                }
            }
            [l, r]
        };
        let one = run(1_200);
        assert!(run(37) == one && run(1) == one);
    }

    #[test]
    fn it_goes_to_sleep_and_wakes_and_lets_go_of_what_is_no_number() {
        let mut p = made(Way::Four, &[]);
        let [mut l, mut r] = noise(512);
        l[100] = f32::NAN;
        r[200] = f32::INFINITY;
        p.process(&mut l, &mut r, &[]);
        assert!(l.iter().chain(&r).all(|x| x.is_finite()));
        for _ in 0..400 {
            l.fill(0.0);
            r.fill(0.0);
            p.process(&mut l, &mut r, &[]);
        }
        assert!(p.asleep && level::peak(&l) == 0.0);
        l[7] = 1.0;
        p.process(&mut l, &mut r, &[]);
        assert!(level::peak(&l) > 0.1);
    }
}
