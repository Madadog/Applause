//! **The filters**: thirty-nine of them, for eight channels at once.
//!
//! A channel is one side of one note. Every filter works a sample at a time and
//! waits for its own last one, so what goes side by side is channels: four notes
//! in stereo, or eight. They come in four sorts, each in a file of its own:
//! - [`clean`]: a state-variable filter that does nothing it is not told to
//!   (A. Simper, "Linear trapezoidal state variable filter in state increment
//!   form", 2013), once or twice over, as every shape there is a name for;
//! - [`analog`]: the machines of [`crate::analog::filters`], which has them one
//!   at a time: the same circuits with the same numbers, solved in the same way;
//! - [`rest`]: combs, a mouth, phasers, and three that are not filters at all.
//!
//! A cutoff, a resonance or a drive may be pushed at the speed of sound (see
//! [`super::quick`]). It is then worked out for every sample, tangent and all; where nothing
//! pushes, what the tangent comes to goes from one tick to the next in a
//! straight line.

mod analog;
mod clean;
mod rest;

use std::sync::LazyLock;

use super::pluck::Lines;
use super::rows::{tangent, Row, Rows, Way, GROUP, LONGEST};
use crate::analog::filters::{self as models, Filter, Paper};
use crate::parts::wide::{exp2, Eight};

/// The kinds, in the order the list has them: a place in it is saved.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Off,
    Low12,
    Low24,
    High12,
    High24,
    Band12,
    Band24,
    Notch,
    Peak,
    LowShelf,
    HighShelf,
    Morph,
    Ladder,
    DiodeLadder,
    Ota24,
    Ota12,
    Cem,
    Ssm,
    KeyLow,
    KeyHigh,
    PairsLow,
    PairsBand,
    PairsHigh,
    StateLow,
    StateBand,
    StateHigh,
    SlewLow,
    SlewBand,
    CmosLow,
    CmosBand,
    CmosHigh,
    CombUp,
    CombDown,
    CombFlat,
    Vowel,
    Phaser4,
    Phaser8,
    Crush,
    Ring,
    Fold,
}

impl Kind {
    pub const ALL: [Self; 40] = [
        Self::Off,
        Self::Low12,
        Self::Low24,
        Self::High12,
        Self::High24,
        Self::Band12,
        Self::Band24,
        Self::Notch,
        Self::Peak,
        Self::LowShelf,
        Self::HighShelf,
        Self::Morph,
        Self::Ladder,
        Self::DiodeLadder,
        Self::Ota24,
        Self::Ota12,
        Self::Cem,
        Self::Ssm,
        Self::KeyLow,
        Self::KeyHigh,
        Self::PairsLow,
        Self::PairsBand,
        Self::PairsHigh,
        Self::StateLow,
        Self::StateBand,
        Self::StateHigh,
        Self::SlewLow,
        Self::SlewBand,
        Self::CmosLow,
        Self::CmosBand,
        Self::CmosHigh,
        Self::CombUp,
        Self::CombDown,
        Self::CombFlat,
        Self::Vowel,
        Self::Phaser4,
        Self::Phaser8,
        Self::Crush,
        Self::Ring,
        Self::Fold,
    ];

    pub fn at(v: f32) -> Self {
        Self::ALL[(v.max(0.0).round() as usize).min(Self::ALL.len() - 1)]
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Low12 => "Low pass 12",
            Self::Low24 => "Low pass 24",
            Self::High12 => "High pass 12",
            Self::High24 => "High pass 24",
            Self::Band12 => "Band pass 12",
            Self::Band24 => "Band pass 24",
            Self::Notch => "Notch",
            Self::Peak => "Peak",
            Self::LowShelf => "Low shelf",
            Self::HighShelf => "High shelf",
            Self::Morph => "Low to band to high",
            Self::Ladder => "Ladder",
            Self::DiodeLadder => "Diode ladder",
            Self::Ota24 => "OTA 24",
            Self::Ota12 => "OTA 12",
            Self::Cem => "CEM3320",
            Self::Ssm => "SSM2040",
            Self::KeyLow => "Sallen-Key low",
            Self::KeyHigh => "Sallen-Key high",
            Self::PairsLow => "Diode pairs low",
            Self::PairsBand => "Diode pairs band",
            Self::PairsHigh => "Diode pairs high",
            Self::StateLow => "State-variable low",
            Self::StateBand => "State-variable band",
            Self::StateHigh => "State-variable high",
            Self::SlewLow => "Slewing low",
            Self::SlewBand => "Slewing band",
            Self::CmosLow => "CMOS low",
            Self::CmosBand => "CMOS band",
            Self::CmosHigh => "CMOS high",
            Self::CombUp => "Comb",
            Self::CombDown => "Hollow comb",
            Self::CombFlat => "Flanger comb",
            Self::Vowel => "Vowels",
            Self::Phaser4 => "Phaser 4",
            Self::Phaser8 => "Phaser 8",
            Self::Crush => "Crusher",
            Self::Ring => "Ring modulator",
            Self::Fold => "Folder",
        }
    }

    pub fn names() -> Vec<&'static str> {
        Self::ALL.iter().map(|k| k.name()).collect()
    }

    pub fn groups() -> Vec<(f32, String)> {
        let at = |k: Self, name: &str| (k as usize as f32, name.to_owned());
        vec![
            at(Self::Off, "None"),
            at(Self::Low12, "Clean"),
            at(Self::Ladder, "Analog"),
            at(Self::CombUp, "Combs"),
            at(Self::Vowel, "Mouths and phasers"),
            at(Self::Crush, "Broken"),
        ]
    }

    /// What *Character* does here, if anything.
    pub fn character(self) -> Option<&'static str> {
        match self {
            Self::Peak | Self::LowShelf | Self::HighShelf => Some("Gain"),
            Self::Morph => Some("Low to high"),
            k if k.model().is_some_and(|m| m.keeps_bass) => Some("Bass"),
            Self::CombUp | Self::CombDown | Self::CombFlat => Some("Damping"),
            Self::Vowel => Some("Vowel"),
            Self::Phaser4 | Self::Phaser8 => Some("Spacing"),
            Self::Crush => Some("Smooth"),
            Self::Ring => Some("Depth"),
            Self::Fold => Some("Lean"),
            _ => None,
        }
    }

    /// And what the resonance is called, where it is something else.
    pub fn resonance(self) -> &'static str {
        match self {
            Self::CombUp | Self::CombDown | Self::CombFlat | Self::Phaser4 | Self::Phaser8 => {
                "Feedback"
            }
            Self::Crush => "Fewer bits",
            Self::Ring => "Edge",
            Self::LowShelf | Self::HighShelf => "Slope",
            _ => "Resonance",
        }
    }

    /// Whether it needs a line to put things by in.
    pub fn delays(self) -> bool {
        matches!(self, Self::CombUp | Self::CombDown | Self::CombFlat)
    }

    /// Which of the machines it is.
    pub fn model(self) -> Option<Model> {
        use Kind::*;
        let of = |index: usize, mode: f32, keeps_bass: bool| Model {
            index,
            mode,
            keeps_bass,
        };
        // Their numbers in the list of models, which is saved as well.
        Some(match self {
            Ladder => of(1, 0.0, true),
            DiodeLadder => of(2, 0.0, true),
            Ota24 => of(3, 0.0, true),
            Ota12 => of(3, 1.0, true),
            Cem => of(4, 0.0, true),
            Ssm => of(5, 0.0, true),
            KeyLow => of(7, 0.0, false),
            KeyHigh => of(7, 1.0, false),
            PairsLow => of(8, 0.0, false),
            PairsBand => of(8, 1.0, false),
            PairsHigh => of(8, 2.0, false),
            StateLow => of(9, 0.0, false),
            StateBand => of(9, 2.0, false),
            StateHigh => of(9, 1.0, false),
            SlewLow => of(10, 0.0, false),
            SlewBand => of(10, 1.0, false),
            CmosLow => of(11, 0.0, false),
            CmosBand => of(11, 1.0, false),
            CmosHigh => of(11, 2.0, false),
            _ => return None,
        })
    }
}

/// One of [`crate::analog::filters::MODELS`], and how it is switched.
#[derive(Clone, Copy, Debug)]
pub struct Model {
    index: usize,
    mode: f32,
    /// Whether its bass goes as its resonance comes, and can be put back.
    pub keeps_bass: bool,
}

impl Kind {
    /// The circuit of a machine and its numbers. They are worked out once, by
    /// whoever asks first, which [`ready`] sees to.
    pub(crate) fn paper(self) -> Option<Paper> {
        PAPERS[self as usize]
    }
}

static PAPERS: LazyLock<Vec<Option<Paper>>> = LazyLock::new(|| {
    let of = |k: &Kind| k.model().map(|m| m.paper());
    Kind::ALL.iter().map(of).collect()
});

/// Not on the audio thread, before anything there wants one.
pub fn ready() {
    LazyLock::force(&PAPERS);
}

impl Model {
    /// It by itself, as it is set: for its numbers, and for its response.
    fn filter(&self) -> Filter {
        let mut f = Filter::new();
        f.set_model(self.index);
        match (self.index, self.mode) {
            // The state-variable has a knob for low to high, and a switch for
            // the band.
            (9, 2.0) => f.set_knob(1, 1.0),
            (_, mode) => f.set_knob(0, mode),
        }
        debug_assert!(self.index < models::MODELS.len());
        f
    }

    /// Its circuit and the numbers in it.
    pub(crate) fn paper(&self) -> Paper {
        let mut f = self.filter();
        f.prepare(96_000.0, crate::analog::Quality::Good);
        f.paper()
    }
}

/// How one channel's filter is set over a tick, from its beginning to its end.
#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
pub struct Ask {
    /// The cutoff in turns a sample, in octaves over one.
    pub pitch: [f32; 2],
    /// All from 0 to 1.
    pub resonance: [f32; 2],
    pub drive: [f32; 2],
    pub character: [f32; 2],
    pub mix: [f32; 2],
    /// What comes out is times this.
    pub level: [f32; 2],
}

impl Ask {
    /// Be on the way from where it was going to somewhere else.
    pub fn go(
        &mut self,
        pitch: f32,
        resonance: f32,
        drive: f32,
        character: f32,
        mix: f32,
        level: f32,
    ) {
        for (way, to) in [
            (&mut self.pitch, pitch),
            (&mut self.resonance, resonance),
            (&mut self.drive, drive),
            (&mut self.character, character),
            (&mut self.mix, mix),
            (&mut self.level, level),
        ] {
            *way = [way[1], to];
        }
    }
    /// Be there.
    pub fn stand(&mut self) {
        for way in [
            &mut self.pitch,
            &mut self.resonance,
            &mut self.drive,
            &mut self.character,
            &mut self.mix,
            &mut self.level,
        ] {
            way[0] = way[1];
        }
    }
}

/// How many numbers a filter keeps for a channel.
pub const KEEPS: usize = 25;
/// The last of them is what went into the bend that drives it.
const BENT: usize = KEEPS - 1;
/// And the one before it the tangent of a machine's cutoff.
const LAST: usize = KEEPS - 2;

/// What a channel's filter is between one tick and the next.
#[derive(Clone, Copy, Debug)]
pub struct Channel {
    keeps: [f32; KEEPS],
    /// Its line, one up; 0 for none.
    pub line: u32,
}

impl Default for Channel {
    fn default() -> Self {
        let mut new = Self {
            keeps: [0.0; KEEPS],
            line: 0,
        };
        // What sings by itself needs something to begin with.
        new.keeps[0] = 1e-4;
        new
    }
}

/// What of a filter something can push at the speed of sound: the cutoff and how
/// loud it is by octaves, the rest by all of the way there is.
pub const CUTOFF: usize = 0;
pub const RESONANCE: usize = 1;
pub const DRIVE: usize = 2;
pub const CHARACTER: usize = 3;
pub const MIX: usize = 4;
pub const LOUD: usize = 5;
pub const PUSHED: usize = 6;

/// A knob that goes in a straight line, and by what something pushes it from
/// there.
#[derive(Clone, Copy)]
struct Moving<'w> {
    way: Way,
    push: Option<&'w Rows>,
}

impl<'w> Moving<'w> {
    #[inline(always)]
    fn at<E: Eight>(&self, t: usize) -> E {
        let x = self.way.at::<E>(t);
        match self.push {
            Some(push) => (x + push[t].get()).within(0.0, 1.0),
            None => x,
        }
    }
    /// Where it is before sample `t`, for what goes straight from there to
    /// somewhere else.
    #[inline(always)]
    fn before(&self, t: usize) -> Row {
        let mut x = self.way.before(t);
        if let Some(push) = self.push {
            let push = &push[t.max(1) - 1].0;
            for (x, push) in x.0.iter_mut().zip(push) {
                *x = (*x + push).clamp(0.0, 1.0);
            }
        }
        x
    }
    /// What `of` makes of it: that goes straight from the first sample to the last,
    /// unless something pushes it.
    #[inline(always)]
    fn through<E: Eight, O: Of<E>>(self, from: usize, to: usize, of: O) -> Through<'w, O> {
        let ends = [from, to].map(|t| self.way.before(t));
        let ends = [of.of(ends[0].get::<E>()), of.of(ends[1].get::<E>())];
        Through {
            way: Way::new(ends[0], ends[1], from, to),
            moving: self,
            of,
        }
    }
}

/// Something that is worked out from where a knob is.
trait Of<E: Eight>: Copy {
    fn of(&self, x: E) -> E;
}

/// Two to the power of so much of it and so much more, times something: how hard
/// something is driven, or how damped it is.
#[derive(Clone, Copy)]
struct Power {
    by: f32,
    more: f32,
    times: f32,
}

impl<E: Eight> Of<E> for Power {
    #[inline(always)]
    fn of(&self, x: E) -> E {
        exp2(x * E::all(self.by) + E::all(self.more)) * E::all(self.times)
    }
}

/// So many times it, and 1 at most.
#[derive(Clone, Copy)]
struct Most(f32);

impl<E: Eight> Of<E> for Most {
    #[inline(always)]
    fn of(&self, x: E) -> E {
        (x * E::all(self.0)).least(E::all(1.0))
    }
}

#[derive(Clone, Copy)]
struct Through<'w, O> {
    way: Way,
    moving: Moving<'w>,
    of: O,
}

impl<O> Through<'_, O> {
    #[inline(always)]
    fn at<E: Eight>(&self, t: usize) -> E
    where
        O: Of<E>,
    {
        match self.moving.push {
            Some(_) => self.of.of(self.moving.at::<E>(t)),
            None => self.way.at::<E>(t),
        }
    }
}

/// What a kind has to go by: eight channels, sample for sample.
struct Work<'w> {
    x: &'w mut Rows,
    /// The tangent of half the cutoff's angle, for each sample; or how much of
    /// a turn the cutoff goes in one, for those that want that.
    g: &'w Rows,
    resonance: Moving<'w>,
    character: Moving<'w>,
    lines: &'w mut Lines,
    line: [u32; GROUP],
    from: usize,
    to: usize,
}

type Keeps = [Row; KEEPS];

/// Eight channels through a filter of the kind there is, `x` being what goes in
/// and comes out. `push` is what is pushed, and how far.
#[inline(always)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn run<E: Eight>(
    kind: Kind,
    paper: Option<&Paper>,
    asks: &[Ask; GROUP],
    channels: &mut [Channel],
    lines: &mut Lines,
    x: &mut Rows,
    push: [Option<&Rows>; PUSHED],
    start: usize,
    n: usize,
) {
    let [pitch, resonance, drive, character, mix, level] = aside::<E>(asks);
    let one = E::all(1.0);

    // The cutoff. A machine has its own idea of where that is.
    let k_top = paper.map_or(0.0, |p| p.k_top);
    // Turns a sample: from a cycle in two seconds to just under half.
    let (low, high) = (-17.0, -1.12);
    let mut ends = [E::all(0.0); 2];
    for end in 0..2 {
        let mut at = pitch[end];
        if let Some(p) = paper {
            let over =
                (resonance[end] * E::all(k_top) - E::all(p.sing)).most(E::all(0.0));
            at = at + E::all(p.tune.log2());
            let angle = exp2(at.within(low, high)) * E::all(std::f32::consts::PI);
            at = at + over * E::all(p.pull) * models::sag_left(angle);
        }
        ends[end] = at;
    }
    let turns = !matches!(
        kind,
        Kind::CombUp | Kind::CombDown | Kind::CombFlat | Kind::Crush | Kind::Ring
    );
    let mut g = [std::mem::MaybeUninit::<Row>::uninit(); LONGEST];
    match push[CUTOFF] {
        Some(push) => {
            let way = Way::new(ends[0], ends[1], start, n);
            for t in start..n {
                let at = way.at::<E>(t) + push[t].get();
                let at = exp2(at.within(low, high));
                let mut row = Row::NONE;
                row.set(if turns { tangent(at) } else { at });
                g[t].write(row);
            }
        }
        None => {
            let mut at = [
                exp2(ends[0].within(low, high)),
                exp2(ends[1].within(low, high)),
            ];
            if turns {
                at = [tangent(at[0]), tangent(at[1])];
            }
            let way = Way::new(at[0], at[1], start, n);
            for (t, g) in g.iter_mut().enumerate().take(n).skip(start) {
                let mut row = Row::NONE;
                row.set(way.at::<E>(t));
                g.write(row);
            }
        }
    }
    // SAFETY: a row is numbers, those from `start` to `n` are written, and
    // nobody looks at another.
    let g = unsafe { &*(&raw const g).cast::<Rows>() };

    let dry = *x;
    // Driven: louder in, and not as much softer out.
    let knob = |[a, b]: [E; 2], which: usize| Moving {
        way: Way::new(a, b, start, n),
        push: push[which],
    };
    let drives = knob(drive, DRIVE);
    let power = |by: f32, times: f32| Power {
        by,
        more: 0.0,
        times,
    };
    let into = paper.map_or(1.0, |p| p.level);
    let hard = drives.through::<E, _>(start, n, power(4.5, into));
    let soft = drives.through::<E, _>(start, n, power(-2.5, 1.0 / into));
    // One that is clean is only bent as it is driven.
    let bends = drives.through::<E, _>(start, n, Most(8.0));
    let driven = push[DRIVE].is_some() || asks.iter().any(|a| a.drive != [0.0; 2]);
    if paper.is_some() || kind == Kind::Fold {
        for (t, x) in x.iter_mut().enumerate().take(n).skip(start) {
            x.set(x.get::<E>() * hard.at::<E>(t));
        }
    }

    let mut keeps: Keeps = [Row::NONE; KEEPS];
    take::<E>(channels, &mut keeps);
    if driven && paper.is_none() && kind != Kind::Fold {
        // Bent, and as the mean of the bend between one sample and the next,
        // which folds much less over: of `y / √(1 + y²)` that mean is the sum
        // of the two over the sum of their roots.
        let mut last = keeps[BENT].get::<E>();
        for (t, x) in x.iter_mut().enumerate().take(n).skip(start) {
            let (y, b) = (x.get::<E>() * hard.at::<E>(t), bends.at::<E>(t));
            let (now, was) = ((one + y * y * b).sqrt(), (one + last * last * b).sqrt());
            let (plain, mean) = (y / now, (y + last) / (now + was));
            x.set(plain + (mean - plain) * b);
            last = y;
        }
        keeps[BENT].set(last);
    }
    let mut work = Work {
        x,
        g,
        resonance: knob(resonance, RESONANCE),
        character: knob(character, CHARACTER),
        lines,
        line: std::array::from_fn(|l| channels.get(l).map_or(0, |c| c.line)),
        from: start,
        to: n,
    };
    match (kind, paper) {
        (Kind::Off, _) => {}
        (_, Some(paper)) => analog::run::<E>(paper, kind, &mut work, &mut keeps),
        (k, _) if (k as usize) < Kind::Ladder as usize => {
            clean::run::<E>(kind, &mut work, &mut keeps);
        }
        _ => rest::run::<E>(kind, &mut work, &mut keeps),
    }
    put::<E>(&keeps, channels);

    let (mix, level) = (knob(mix, MIX), Way::new(level[0], level[1], start, n));
    for t in start..n {
        let y = (work.x[t].get::<E>() * soft.at::<E>(t)).within(-8.0, 8.0);
        let x = dry[t].get::<E>();
        work.x[t].set((x + (y - x) * mix.at(t)) * level.at(t));
    }
    if let Some(push) = push[LOUD] {
        for t in start..n {
            let by = exp2(push[t].get::<E>().within(-10.0, 4.0));
            work.x[t].set(work.x[t].get::<E>() * by);
        }
    }
}

/// What eight channels ask for: each of the six at the beginning and at the end.
#[inline(always)]
fn aside<E: Eight>(asks: &[Ask; GROUP]) -> [[E; 2]; 6] {
    let mut lines = [E::all(0.0); 8];
    let mut rest = [std::ptr::null(); 8];
    for (l, ask) in asks.iter().enumerate() {
        let ([a, b], [c, d]) = (ask.pitch, ask.resonance);
        let ([e, f], [g, h]) = (ask.drive, ask.character);
        lines[l] = E::of(&[a, b, c, d, e, f, g, h]);
        rest[l] = (&raw const ask.mix).cast::<f32>();
    }
    let [a, b, c, d, e, f, g, h] = E::turned(lines);
    // SAFETY: the level is right behind the mix, two numbers each.
    let [i, j, k, l] = unsafe { E::rows(&rest) };
    [[a, b], [c, d], [e, f], [g, h], [i, j], [k, l]]
}

/// What the channels have kept, side by side.
#[inline(always)]
fn take<E: Eight>(channels: &[Channel], keeps: &mut Keeps) {
    for from in (0..KEEPS - 1).step_by(8) {
        let mut lines = [E::all(0.0); 8];
        for (line, c) in lines.iter_mut().zip(channels) {
            *line = E::of(&c.keeps.as_chunks::<8>().0[from / 8]);
        }
        for (row, x) in keeps[from..from + 8].iter_mut().zip(E::turned(lines)) {
            row.set(x);
        }
    }
    for (l, c) in channels.iter().enumerate() {
        keeps[KEEPS - 1].0[l] = c.keeps[KEEPS - 1];
    }
}

/// And back. Too little to hear is nothing, and what has run away begins again.
#[inline(always)]
fn put<E: Eight>(keeps: &Keeps, channels: &mut [Channel]) {
    let (least, most) = (E::all(1e-15), E::all(1e6));
    for from in (0..KEEPS - 1).step_by(8) {
        let mut rows = [E::all(0.0); 8];
        for (x, row) in rows.iter_mut().zip(&keeps[from..from + 8]) {
            let y = row.get::<E>();
            *x = y.where_less(least, y.abs()).where_less(y.abs(), most);
        }
        for (x, c) in E::turned(rows).into_iter().zip(channels.iter_mut()) {
            x.put(&mut c.keeps.as_chunks_mut::<8>().0[from / 8]);
        }
    }
    for (l, c) in channels.iter_mut().enumerate() {
        let x = keeps[KEEPS - 1].0[l];
        let there = x.abs() > 1e-15 && x.abs() < 1e6;
        c.keeps[KEEPS - 1] = if there { x } else { 0.0 };
    }
}

/// Three times eight, and the one that is last.
const _: () = assert!(KEEPS % 8 == 1);

/// How loud a filter makes what is at `hz`, in dB, for whoever draws it: with
/// nothing driven, and through the filter alone.
pub fn response(kind: Kind, cutoff: f32, resonance: f32, character: f32, hz: f32) -> f32 {
    if let Some(model) = kind.model() {
        thread_local! {
            static LAST: std::cell::RefCell<Option<(Kind, Filter)>> = const { std::cell::RefCell::new(None) };
        }
        return LAST.with_borrow_mut(|last| {
            if last.as_ref().is_none_or(|(k, _)| *k != kind) {
                let mut f = model.filter();
                f.prepare(96_000.0, crate::analog::Quality::Good);
                *last = Some((kind, f));
            }
            let (_, f) = last.as_ref().expect("just made");
            let bass = match model.keeps_bass {
                true => analog::makes_up(character, resonance * f.paper().k_top, kind),
                false => 1.0,
            };
            f.response(cutoff, resonance, hz) + 20.0 * bass.log10()
        });
    }
    let r = f64::from(hz) / f64::from(cutoff.max(1.0));
    let (resonance, character) = (resonance.clamp(0.0, 1.0), character.clamp(0.0, 1.0));
    let h = match (kind as usize) < Kind::Ladder as usize {
        true => clean::response(kind, r, resonance, character),
        false => rest::response(kind, r, resonance, character),
    };
    20.0 * (h.max(1e-6) as f32).log10()
}
