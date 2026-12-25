//! **The equalizer** — eight bands in a row, each any shape, on the whole
//! sound or only its middle, its sides or one channel, and each able to move
//! with the music.
//!
//! The first three bands are the low shelf, the bell and the high shelf this
//! equalizer began as, under the parameter numbers they always had. While they
//! are all there is, the original single-precision filters run and nothing
//! else does; anything more and every band runs in double precision, which is
//! what keeps a steep cut at 30 Hz from hissing.
//!
//! # A band that moves
//!
//! With a *range*, a band listens to its own stretch of the spectrum, or to
//! the same stretch of the side-chain, and moves its gain towards that many dB
//! more as the sound there passes the threshold. Keyed from a vocal it makes
//! room for the vocal, at the vocal's frequencies, only while it sings.
//!
//! # The same arithmetic on screen
//!
//! [`Settings`] reads the parameters and [`Band::response`] says what one band
//! does at a frequency, from the very coefficients the audio runs through.

use std::f64::consts::{FRAC_1_SQRT_2, PI, TAU};
use std::sync::Arc;

use applause_plugin::{NoteEvent, ParamInfo, Plugin, PluginKind, Watch, MAX_BLOCK};

use super::common::{biquad_coeffs, db2lin, ease, Biquad, FilterMode, Glide, Pace};

pub const BANDS: usize = 8;

/// What a band does to the sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Bell,
    LowShelf,
    HighShelf,
    HighPass,
    LowPass,
    Notch,
    BandPass,
    /// Darker or brighter: a straight lean about the frequency.
    Tilt,
}

impl Kind {
    pub const ALL: [Kind; 8] = [
        Kind::Bell,
        Kind::LowShelf,
        Kind::HighShelf,
        Kind::HighPass,
        Kind::LowPass,
        Kind::Notch,
        Kind::BandPass,
        Kind::Tilt,
    ];
    pub const NAMES: [&'static str; 8] = [
        "Bell",
        "Low shelf",
        "High shelf",
        "High pass",
        "Low pass",
        "Notch",
        "Band pass",
        "Tilt",
    ];

    fn from(v: f32) -> Self {
        Self::ALL[(v.round().max(0.0) as usize).min(Self::ALL.len() - 1)]
    }

    /// Whether its gain does anything.
    pub fn has_gain(self) -> bool {
        matches!(
            self,
            Kind::Bell | Kind::LowShelf | Kind::HighShelf | Kind::Tilt
        )
    }

    /// Whether it can be made steeper.
    pub fn has_slope(self) -> bool {
        matches!(self, Kind::HighPass | Kind::LowPass)
    }
}

/// Which part of the sound a band works on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Stereo,
    Mid,
    Side,
    Left,
    Right,
}

impl Place {
    pub const ALL: [Place; 5] = [
        Place::Stereo,
        Place::Mid,
        Place::Side,
        Place::Left,
        Place::Right,
    ];
    pub const NAMES: [&'static str; 5] = ["Stereo", "Mid", "Side", "Left", "Right"];

    fn from(v: f32) -> Self {
        Self::ALL[(v.round().max(0.0) as usize).min(Self::ALL.len() - 1)]
    }
}

/// The slopes a pass filter comes in, and the order each is.
pub const SLOPES: [&str; 6] = ["6 dB", "12 dB", "18 dB", "24 dB", "36 dB", "48 dB"];
const ORDERS: [u32; 6] = [1, 2, 3, 4, 6, 8];
/// 12 dB an octave, into [`SLOPES`].
const SLOPE_12: u32 = 1;

/// One of a band's settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    On,
    Kind,
    Freq,
    Gain,
    Q,
    Slope,
    Place,
    /// How far the band may move with the sound, in dB; 0 and it does not.
    Range,
    /// How loud it must be there before it does.
    Threshold,
}

impl Field {
    const ALL: [Field; 9] = [
        Field::On,
        Field::Kind,
        Field::Freq,
        Field::Gain,
        Field::Q,
        Field::Slope,
        Field::Place,
        Field::Range,
        Field::Threshold,
    ];
}

/// The parameter that holds `field` of `band`.
pub const fn param(band: usize, field: Field) -> u32 {
    match (band, field) {
        // The numbers these three had when they were all the bands there were.
        (0, Field::Freq) => Equalizer::LOW_FREQ,
        (0, Field::Gain) => Equalizer::LOW_GAIN,
        (1, Field::Freq) => Equalizer::MID_FREQ,
        (1, Field::Gain) => Equalizer::MID_GAIN,
        (1, Field::Q) => Equalizer::MID_Q,
        (2, Field::Freq) => Equalizer::HIGH_FREQ,
        (2, Field::Gain) => Equalizer::HIGH_GAIN,
        _ => 100 + band as u32 * 10 + field as u32,
    }
}

/// The band and the setting a parameter holds, for the ones that hold one.
pub fn meaning(id: u32) -> Option<(usize, Field)> {
    let (band, field) = match id {
        Equalizer::LOW_FREQ => (0, Field::Freq),
        Equalizer::LOW_GAIN => (0, Field::Gain),
        Equalizer::MID_FREQ => (1, Field::Freq),
        Equalizer::MID_GAIN => (1, Field::Gain),
        Equalizer::MID_Q => (1, Field::Q),
        Equalizer::HIGH_FREQ => (2, Field::Freq),
        Equalizer::HIGH_GAIN => (2, Field::Gain),
        _ => {
            let at = id.checked_sub(100)? as usize;
            (at / 10, *Field::ALL.get(at % 10)?)
        }
    };
    (band < BANDS).then_some((band, field))
}

/// How a band is set.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Band {
    pub on: bool,
    pub kind: Kind,
    pub freq: f32,
    pub gain: f32,
    pub q: f32,
    /// Into [`SLOPES`].
    pub slope: u32,
    pub place: Place,
    pub range: f32,
    pub threshold: f32,
}

/// What a shelf's Q was before it could be set.
const SHELF_Q: f32 = 0.707;

impl Band {
    const fn starts(band: usize) -> Self {
        let (on, kind, freq, q) = match band {
            0 => (true, Kind::LowShelf, 120.0, SHELF_Q),
            1 => (true, Kind::Bell, 1_000.0, 0.7),
            2 => (true, Kind::HighShelf, 8_000.0, SHELF_Q),
            3 => (false, Kind::Bell, 60.0, 1.0),
            4 => (false, Kind::Bell, 300.0, 1.0),
            5 => (false, Kind::Bell, 3_000.0, 1.0),
            6 => (false, Kind::Bell, 5_000.0, 1.0),
            _ => (false, Kind::Bell, 12_000.0, 1.0),
        };
        Self {
            on,
            kind,
            freq,
            gain: 0.0,
            q,
            slope: SLOPE_12,
            place: Place::Stereo,
            range: 0.0,
            threshold: -24.0,
        }
    }

    fn get(&self, field: Field) -> f32 {
        match field {
            Field::On => self.on as u8 as f32,
            Field::Kind => self.kind as u8 as f32,
            Field::Freq => self.freq,
            Field::Gain => self.gain,
            Field::Q => self.q,
            Field::Slope => self.slope as f32,
            Field::Place => self.place as u8 as f32,
            Field::Range => self.range,
            Field::Threshold => self.threshold,
        }
    }

    fn set(&mut self, field: Field, v: f32) {
        match field {
            Field::On => self.on = v >= 0.5,
            Field::Kind => self.kind = Kind::from(v),
            Field::Freq => self.freq = v.clamp(20.0, 20_000.0),
            Field::Gain => self.gain = v.clamp(-24.0, 24.0),
            Field::Q => self.q = v.clamp(0.1, 24.0),
            Field::Slope => self.slope = (v.round().max(0.0) as u32).min(SLOPES.len() as u32 - 1),
            Field::Place => self.place = Place::from(v),
            Field::Range => self.range = v.clamp(-24.0, 24.0),
            Field::Threshold => self.threshold = v.clamp(-80.0, 0.0),
        }
    }

    /// Whether it moves with the sound.
    pub fn moves(&self) -> bool {
        self.range != 0.0 && self.kind.has_gain()
    }

    /// What it does to a tone of `hz`, in dB, with `extra` dB of gain on top:
    /// how far it has moved. Whether it is on is not asked.
    pub fn response(&self, hz: f32, extra: f32, rate: f32) -> f32 {
        Response::of(self, extra, rate).at(hz)
    }
}

/// One band's response, worked out once and read at many frequencies.
#[derive(Clone, Copy, Debug)]
pub struct Response {
    filter: Design,
    rate: f64,
}

impl Response {
    pub fn of(band: &Band, extra: f32, rate: f32) -> Self {
        let gain = f64::from(band.gain + extra);
        Self {
            filter: design(
                band.kind,
                band.slope,
                band.freq.into(),
                gain,
                band.q.into(),
                rate.into(),
            ),
            rate: rate.into(),
        }
    }

    /// In dB.
    pub fn at(&self, hz: f32) -> f32 {
        let w = TAU * (f64::from(hz) / self.rate).min(0.4999);
        (10.0
            * self
                .filter
                .power(w.cos(), (2.0 * w).cos())
                .max(1e-20)
                .log10()) as f32
    }
}

/// Every setting of an equalizer, read from wherever its parameters are kept.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub bands: [Band; BANDS],
    pub output: f32,
    pub auto_gain: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            bands: std::array::from_fn(Band::starts),
            output: 0.0,
            auto_gain: false,
        }
    }
}

impl Settings {
    /// From what each parameter holds.
    pub fn read(value: impl Fn(u32) -> f32) -> Self {
        let mut s = Self::default();
        for (n, band) in s.bands.iter_mut().enumerate() {
            for field in Field::ALL {
                band.set(field, value(param(n, field)));
            }
        }
        s.output = value(Equalizer::OUTPUT);
        s.auto_gain = value(Equalizer::AUTO_GAIN) >= 0.5;
        s
    }

    /// What is taken off the output to make up for the bands, in dB: their
    /// average over the octaves music is loudest in, so that louder is not
    /// mistaken for better. 0 with auto gain off.
    pub fn make_up(&self, rate: f32) -> f32 {
        match self.auto_gain {
            true => make_up(&self.bands, &Ear::new(rate.into())),
            false => 0.0,
        }
    }
}

/// Up to four second-order sections and a gain: a filter, before it has heard
/// anything.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Design {
    sections: [[f64; 5]; 4],
    count: usize,
}

impl Design {
    fn power(&self, cos: f64, cos2: f64) -> f64 {
        self.sections[..self.count]
            .iter()
            .map(|[b0, b1, b2, a1, a2]| {
                let top = b0 * b0
                    + b1 * b1
                    + b2 * b2
                    + 2.0 * (b0 * b1 + b1 * b2) * cos
                    + 2.0 * b0 * b2 * cos2;
                let under = 1.0 + a1 * a1 + a2 * a2 + 2.0 * (a1 + a1 * a2) * cos + 2.0 * a2 * cos2;
                top / under
            })
            .product()
    }
}

/// The Q of each second-order section of a Butterworth filter of `order`; an
/// odd one has a first-order section besides.
fn butterworth(order: u32) -> &'static [f64] {
    match order {
        0 | 1 => &[],
        2 => &[FRAC_1_SQRT_2],
        3 => &[1.0],
        4 => &[0.541_196_1, 1.306_563],
        6 => &[0.517_638_1, FRAC_1_SQRT_2, 1.931_851_7],
        _ => &[0.509_795_6, 0.601_344_9, 0.899_976_2, 2.562_915_4],
    }
}

/// How far apart a tilt's four steps are, in octaves from the middle. Four
/// gentle shelves this far apart make a line straight to within a fraction of
/// a dB over ten octaves.
const TILT_AT: [f64; 4] = [-3.75, -1.25, 1.25, 3.75];

fn design(kind: Kind, slope: u32, freq: f64, gain: f64, q: f64, rate: f64) -> Design {
    let f0 = (freq / rate).clamp(1e-5, 0.49);
    let (sn, cs) = (TAU * f0).sin_cos();
    let a = 10f64.powf(gain / 40.0);
    let mut out = Design {
        sections: [[1.0, 0.0, 0.0, 0.0, 0.0]; 4],
        count: 1,
    };
    let over = |b: [f64; 3], a: [f64; 3]| {
        [
            b[0] / a[0],
            b[1] / a[0],
            b[2] / a[0],
            a[1] / a[0],
            a[2] / a[0],
        ]
    };
    let alpha = |q: f64| sn / (2.0 * q.max(1e-3));
    // The passes: a Butterworth's sections, the sharpest of them as resonant
    // as the Q says. At the usual 0.707 that is the Butterworth itself.
    let mut pass = |high: bool| {
        let order = ORDERS[slope as usize % ORDERS.len()];
        let qs = butterworth(order);
        out.count = 0;
        if order % 2 == 1 {
            let k = (PI * f0).tan();
            let (b0, b1) = match high {
                true => (1.0, -1.0),
                false => (k, k),
            };
            out.sections[0] = over([b0, b1, 0.0], [1.0 + k, k - 1.0, 0.0]);
            out.count = 1;
        }
        for (n, &own) in qs.iter().enumerate() {
            let own = match n + 1 == qs.len() {
                true => own * q / FRAC_1_SQRT_2,
                false => own,
            };
            let al = alpha(own);
            let (k, b1) = match high {
                true => ((1.0 + cs) / 2.0, -(1.0 + cs)),
                false => ((1.0 - cs) / 2.0, 1.0 - cs),
            };
            out.sections[out.count] = over([k, b1, k], [1.0 + al, -2.0 * cs, 1.0 - al]);
            out.count += 1;
        }
    };
    match kind {
        Kind::HighPass => pass(true),
        Kind::LowPass => pass(false),
        Kind::Bell => {
            let al = alpha(q);
            out.sections[0] = over(
                [1.0 + al * a, -2.0 * cs, 1.0 - al * a],
                [1.0 + al / a, -2.0 * cs, 1.0 - al / a],
            );
        }
        Kind::Notch | Kind::BandPass => {
            let al = alpha(q);
            let b = match kind {
                Kind::Notch => [1.0, -2.0 * cs, 1.0],
                _ => [al, 0.0, -al],
            };
            out.sections[0] = over(b, [1.0 + al, -2.0 * cs, 1.0 - al]);
        }
        Kind::LowShelf | Kind::HighShelf => {
            let s = 2.0 * a.sqrt() * alpha(q);
            // A high shelf is a low one with the spectrum the other way round.
            let m = match kind {
                Kind::LowShelf => 1.0,
                _ => -1.0,
            };
            let (up, down) = (a + 1.0, a - 1.0);
            out.sections[0] = over(
                [
                    a * (up - m * down * cs + s),
                    2.0 * m * a * (down - m * up * cs),
                    a * (up - m * down * cs - s),
                ],
                [
                    up + m * down * cs + s,
                    -2.0 * m * (down + m * up * cs),
                    up + m * down * cs - s,
                ],
            );
        }
        Kind::Tilt => {
            let each = 10f64.powf(gain / 80.0);
            for (section, octaves) in out.sections.iter_mut().zip(TILT_AT) {
                let at = freq * 2f64.powf(octaves) / rate;
                let k = (PI * at.clamp(1e-5, 0.49)).tan();
                *section = over(
                    [each + k, k - each, 0.0],
                    [1.0 + each * k, each * k - 1.0, 0.0],
                );
            }
            out.count = 4;
            // Near the top there is no room for all four: whatever that does,
            // the frequency it turns about stays where it is.
            let w = TAU * f0;
            let off = out.power(w.cos(), (2.0 * w).cos()).sqrt();
            for b in &mut out.sections[0][..3] {
                *b /= off;
            }
        }
    }
    out
}

/// Where loudness is measured for the make-up gain: as many frequencies, even
/// in pitch, from 40 Hz to 12 kHz.
struct Ear([(f64, f64); 24]);

impl Ear {
    fn new(rate: f64) -> Self {
        Self(std::array::from_fn(|k| {
            let hz = 40.0 * 300f64.powf(k as f64 / 23.0);
            let w = TAU * (hz / rate).min(0.49);
            (w.cos(), (2.0 * w).cos())
        }))
    }
}

/// The dB that undo what `bands` do to the loudness of music, which has about
/// as much power in one octave as in the next.
fn make_up(bands: &[Band; BANDS], ear: &Ear) -> f32 {
    // A filter each would be eight designs, so the rate is recovered from the
    // ear rather than passed in twice.
    let rate = TAU * 40.0 / ear.0[0].0.acos();
    let mut at = [1.0f64; 24];
    for band in bands.iter().filter(|b| b.on) {
        // One side or one channel is half of it.
        let part = match band.place {
            Place::Stereo => 1.0,
            Place::Mid => 0.8,
            Place::Side => 0.2,
            Place::Left | Place::Right => 0.5,
        };
        let filter = design(
            band.kind,
            band.slope,
            band.freq.into(),
            band.gain.into(),
            band.q.into(),
            rate,
        );
        for (power, &(cos, cos2)) in at.iter_mut().zip(&ear.0) {
            *power *= 1.0 + part * (filter.power(cos, cos2) - 1.0);
        }
    }
    let mean = at.iter().sum::<f64>() / at.len() as f64;
    (-10.0 * mean.max(1e-4).log10()).clamp(-24.0, 24.0) as f32
}

/// How many samples a filter runs before its settings are looked at again.
const STEP: usize = 32;

/// How a band's shape changes: out, changed, and in again. In seconds.
const FADE: f32 = 0.008;

/// Two lanes of a signal, a sample of each together so that both go through a
/// filter in the time of one.
type Lanes = [[f64; 2]; STEP];

/// A direct-form filter's memory: the last two in and the last two out, of two
/// lanes. Nothing in it depends on the coefficients, so they can change under
/// it.
#[derive(Clone, Copy, Debug, Default)]
struct Memory {
    x1: [f64; 2],
    x2: [f64; 2],
    y1: [f64; 2],
    y2: [f64; 2],
}

impl Memory {
    /// As if `x` had gone in and come out for ever.
    fn resting_at(x: [f64; 2]) -> Self {
        Self {
            x1: x,
            x2: x,
            y1: x,
            y2: x,
        }
    }

    /// Whether what comes out is what went in.
    fn is_resting(&self) -> bool {
        (0..2).all(|k| {
            (self.x1[k] - self.y1[k]).abs() < 1e-6 && (self.x2[k] - self.y2[k]).abs() < 1e-6
        })
    }

    #[inline]
    fn run(&mut self, c: &[f64; 5], x: &mut [[f64; 2]]) {
        let Memory {
            mut x1,
            mut x2,
            mut y1,
            mut y2,
        } = *self;
        for s in x {
            let mut y = [0.0; 2];
            for k in 0..2 {
                // What the memory holds is added up first, so that the only
                // thing the next sample waits for is the last product.
                let past = c[1] * x1[k] + c[2] * x2[k] - c[4] * y2[k];
                y[k] = (c[0] * s[k] + past) - c[3] * y1[k];
            }
            (x2, x1) = (x1, *s);
            (y2, y1) = (y1, y);
            *s = y;
        }
        // Silence decays into numbers the processor is slow with.
        for k in 0..2 {
            if y1[k].abs() < 1e-30 {
                y1[k] = 0.0;
            }
            if y2[k].abs() < 1e-30 {
                y2[k] = 0.0;
            }
        }
        *self = Self { x1, x2, y1, y2 };
    }
}

/// One band at work.
struct Voice {
    /// What is running now: the kind, the slope and the place, which change
    /// only while the band is faded out.
    kind: Kind,
    slope: u32,
    place: Place,
    freq: Glide,
    gain: Glide,
    q: Glide,
    /// How much of it is in the sound.
    fade: Glide,
    filter: Design,
    memory: [Memory; 4],
    /// The coefficients are of other settings than these.
    stale: bool,
    /// What it listens through when it moves with the sound.
    key: Design,
    key_memory: Memory,
    /// The power there lately, and how far the band has moved for it.
    level: f64,
    moved: f32,
}

impl Voice {
    fn new(band: &Band) -> Self {
        let none = design(Kind::Bell, SLOPE_12, 1_000.0, 0.0, 1.0, 48_000.0);
        Self {
            kind: band.kind,
            slope: band.slope,
            place: band.place,
            freq: Glide::at(band.freq),
            gain: Glide::at(band.gain),
            q: Glide::at(band.q),
            fade: Glide::at(band.on as u8 as f32),
            filter: none,
            memory: [Memory::default(); 4],
            stale: true,
            key: none,
            key_memory: Memory::default(),
            level: 0.0,
            moved: 0.0,
        }
    }

    fn still(&self) -> bool {
        self.freq.still() && self.gain.still() && self.q.still() && self.fade.still()
    }

    /// Whether it does anything to the sound at present.
    fn idle(&self, band: &Band) -> bool {
        let out = self.fade.still() && self.fade.now() == 0.0 && !band.on;
        let flat = band.on
            && self.still()
            && self.gain.now() == 0.0
            && self.kind.has_gain()
            && self.kind == band.kind
            && !band.moves()
            && self.moved == 0.0
            // Flat, but what it did before it was is still ringing.
            && self.memory[..self.filter.count].iter().all(Memory::is_resting);
        out || flat
    }

    /// Run `x` through it. `heard` is the side-chain, if there is one.
    fn run(&mut self, band: &Band, x: &mut [[f64; 2]], heard: Option<&[f32]>, rate: f32) {
        let n = x.len() as u32;
        // Another shape is put in while this one is out.
        let same = (self.kind, self.slope, self.place) == (band.kind, band.slope, band.place);
        if !same && self.fade.now() == 0.0 {
            (self.kind, self.slope, self.place) = (band.kind, band.slope, band.place);
            self.stale = true;
            self.level = 0.0;
            self.moved = 0.0;
            self.memory = [Memory::resting_at(self.lane(x[0])); 4];
            (self.freq, self.gain, self.q) = (
                Glide::at(band.freq),
                Glide::at(band.gain),
                Glide::at(band.q),
            );
        }
        let want = match band.on && same {
            true => 1.0,
            false => 0.0,
        };
        self.fade.go(want, (rate * FADE) as u32);

        if !(self.freq.still() && self.gain.still() && self.q.still()) {
            self.freq.skip(n);
            self.gain.skip(n);
            self.q.skip(n);
            self.stale = true;
        }
        if band.moves() || self.moved != 0.0 {
            self.listen(band, x, heard, rate);
        }
        if std::mem::take(&mut self.stale) {
            self.filter = design(
                self.kind,
                self.slope,
                self.freq.now().into(),
                (self.gain.now() + self.moved).into(),
                self.q.now().into(),
                rate.into(),
            );
        }

        let sections = &self.filter.sections[..self.filter.count];
        if self.place == Place::Stereo && self.fade.still() && self.fade.now() == 1.0 {
            for (c, memory) in sections.iter().zip(&mut self.memory) {
                memory.run(c, x);
            }
            return;
        }
        // Part of the sound, or part of the way in: the filter's own doing is
        // worked out apart and added.
        let mut y: Lanes = [[0.0; 2]; STEP];
        let y = &mut y[..x.len()];
        for (y, x) in y.iter_mut().zip(x.iter()) {
            *y = self.lane(*x);
        }
        for (c, memory) in sections.iter().zip(&mut self.memory) {
            memory.run(c, y);
        }
        for (x, y) in x.iter_mut().zip(y) {
            let fade = f64::from(ease(self.fade.next()));
            let was = self.lane(*x);
            let d = [(y[0] - was[0]) * fade, (y[1] - was[1]) * fade];
            match self.place {
                Place::Stereo => {
                    x[0] += d[0];
                    x[1] += d[1];
                }
                Place::Mid => {
                    x[0] += d[0];
                    x[1] += d[0];
                }
                Place::Side => {
                    x[0] += d[0];
                    x[1] -= d[0];
                }
                Place::Left => x[0] += d[0],
                Place::Right => x[1] += d[0],
            }
        }
    }

    /// The part of a sample it works on.
    #[inline]
    fn lane(&self, [l, r]: [f64; 2]) -> [f64; 2] {
        let one = match self.place {
            Place::Stereo => return [l, r],
            Place::Mid => (l + r) * 0.5,
            Place::Side => (l - r) * 0.5,
            Place::Left => l,
            Place::Right => r,
        };
        [one, one]
    }

    /// Follow the sound where the band is, and move with it.
    fn listen(&mut self, band: &Band, x: &[[f64; 2]], heard: Option<&[f32]>, rate: f32) {
        let mut y: Lanes = [[0.0; 2]; STEP];
        let y = &mut y[..x.len()];
        match heard {
            Some(key) => {
                for (y, k) in y.iter_mut().zip(key) {
                    *y = [f64::from(*k); 2];
                }
            }
            None => {
                for (y, x) in y.iter_mut().zip(x) {
                    *y = self.lane(*x);
                }
            }
        }
        if self.stale {
            let kind = match self.kind {
                Kind::LowShelf => Kind::LowPass,
                Kind::HighShelf => Kind::HighPass,
                _ => Kind::BandPass,
            };
            let q = match kind {
                Kind::BandPass => self.q.now().clamp(0.5, 8.0).into(),
                _ => FRAC_1_SQRT_2,
            };
            let freq = self.freq.now().into();
            self.key = design(kind, SLOPE_12, freq, 0.0, q, rate.into());
        }
        self.key_memory.run(&self.key.sections[0], y);
        // The level over a cycle or so, which is as fast as a level can be
        // known; then the band goes there quickly and comes back slowly.
        let period = 1.0 / self.freq.now();
        let over = |tau: f32, n: usize| (-(n as f32) / (tau * rate)).exp();
        let c = f64::from(over(period.max(0.004), 1));
        for s in y.iter() {
            let power = s[0] * s[0] + s[1] * s[1];
            self.level = power + (self.level - power) * c;
        }
        if self.level < 1e-20 {
            self.level = 0.0;
        }
        // Both lanes' power is a sine's amplitude squared.
        let db = 10.0 * (self.level.max(1e-12) as f32).log10();
        let to = moved(band, db);
        let tau = match to.abs() > self.moved.abs() {
            true => 0.004,
            false => (3.0 * period).max(0.08),
        };
        let c = over(tau, x.len());
        let now = match (to - self.moved).abs() < 0.02 {
            true => to,
            false => to + (self.moved - to) * c,
        };
        if now != self.moved {
            self.moved = now;
            self.stale = true;
        }
    }
}

/// How far a moving band goes for each dB over its threshold.
const RATIO: f32 = 0.75;

/// How far a band keyed by a sound of `db` dB there moves.
pub fn moved(band: &Band, db: f32) -> f32 {
    match band.moves() {
        true => ((db - band.threshold) * RATIO).clamp(0.0, band.range.abs()) * band.range.signum(),
        false => 0.0,
    }
}

pub struct Equalizer {
    sr: f32,
    pace: Pace,
    set: Settings,
    ear: Ear,
    voices: [Voice; BANDS],
    /// The three bands as they were, for as long as they are all there is.
    plain: [Biquad; 3],
    /// Which of the two sets of filters holds what was last heard.
    in_full: bool,
    out: Glide,
    /// The output's target is of other settings than these.
    unmeasured: bool,
    key: Vec<f32>,
    keyed: bool,
    watch: Arc<Watch>,
    /// The band heard alone, and how much of that is heard.
    alone: Option<usize>,
    alone_fade: Glide,
    alone_filter: Design,
    alone_memory: Memory,
}

impl Equalizer {
    pub const LOW_FREQ: u32 = 0;
    pub const LOW_GAIN: u32 = 1;
    pub const MID_FREQ: u32 = 2;
    pub const MID_GAIN: u32 = 3;
    pub const MID_Q: u32 = 4;
    pub const HIGH_FREQ: u32 = 5;
    pub const HIGH_GAIN: u32 = 6;
    pub const OUTPUT: u32 = 10;
    pub const AUTO_GAIN: u32 = 11;

    pub fn new() -> Self {
        let set = Settings::default();
        let mut e = Self {
            sr: 48_000.0,
            pace: Pace::default(),
            ear: Ear::new(48_000.0),
            voices: std::array::from_fn(|k| Voice::new(&set.bands[k])),
            set,
            plain: [Biquad::default(); 3],
            in_full: false,
            out: Glide::at(0.0),
            unmeasured: false,
            key: Vec::with_capacity(MAX_BLOCK),
            keyed: false,
            watch: Watch::new(BANDS),
            alone: None,
            alone_fade: Glide::at(0.0),
            alone_filter: design(Kind::BandPass, SLOPE_12, 1_000.0, 0.0, 1.0, 48_000.0),
            alone_memory: Memory::default(),
        };
        e.settle_plain();
        e
    }

    /// Whether the three original bands, as they always were, are all that is
    /// wanted and all that is running.
    fn is_plain(&self) -> bool {
        let shelf = |n: usize, kind| {
            let b = &self.set.bands[n];
            b.kind == kind && b.q == SHELF_Q
        };
        let first = |n: usize| {
            let (b, v) = (&self.set.bands[n], &self.voices[n]);
            b.on && b.place == Place::Stereo
                && !b.moves()
                && v.kind == b.kind
                && v.place == Place::Stereo
                && v.fade.still()
                && v.fade.now() == 1.0
                && v.moved == 0.0
                && v.q.still()
        };
        shelf(0, Kind::LowShelf)
            && shelf(2, Kind::HighShelf)
            && self.set.bands[1].kind == Kind::Bell
            && (0..3).all(first)
            && (3..BANDS).all(|n| !self.set.bands[n].on && self.voices[n].fade.now() == 0.0)
            && !self.set.auto_gain
            && self.set.output == 0.0
            && self.out.now() == 0.0
            && self.alone_fade.now() == 0.0
            && self.watch.asked() == 0
    }

    fn settle_plain(&mut self) {
        let modes = [
            FilterMode::LowShelf,
            FilterMode::Peak,
            FilterMode::HighShelf,
        ];
        for (n, mode) in modes.into_iter().enumerate() {
            let v = &self.voices[n];
            let (freq, q, gain) = (v.freq.now(), v.q.now(), v.gain.now());
            self.plain[n].set(biquad_coeffs(mode, self.sr, freq, q, gain));
        }
    }

    fn run_plain(&mut self, l: &mut [f32], r: &mut [f32]) {
        if std::mem::take(&mut self.in_full) {
            // The same memory in the other's words.
            for (p, v) in self.plain.iter_mut().zip(&mut self.voices) {
                for (k, side) in [&mut p.l, &mut p.r].into_iter().enumerate() {
                    let m = &v.memory[0];
                    side.x1 = m.x1[k] as f32;
                    side.x2 = m.x2[k] as f32;
                    side.y1 = m.y1[k] as f32;
                    side.y2 = m.y2[k] as f32;
                }
                v.stale = true;
            }
        }
        let mut from = 0;
        while from < l.len() {
            let moving = self.voices[..3].iter().any(|v| !v.still());
            let to = match moving {
                true => (from + STEP).min(l.len()),
                false => l.len(),
            };
            if moving {
                for v in &mut self.voices[..3] {
                    v.freq.skip((to - from) as u32);
                    v.gain.skip((to - from) as u32);
                    v.q.skip((to - from) as u32);
                    v.stale = true;
                }
            }
            if self.voices[..3].iter().any(|v| v.stale) {
                self.voices[..3].iter_mut().for_each(|v| v.stale = false);
                self.settle_plain();
            }
            for p in &mut self.plain {
                p.process(&mut l[from..to], &mut r[from..to]);
            }
            from = to;
        }
    }

    fn run_full(&mut self, l: &mut [f32], r: &mut [f32]) {
        if !std::mem::replace(&mut self.in_full, true) {
            for (p, v) in self.plain.iter().zip(&mut self.voices) {
                let pair = |a: f32, b: f32| [f64::from(a), f64::from(b)];
                v.memory[0] = Memory {
                    x1: pair(p.l.x1, p.r.x1),
                    x2: pair(p.l.x2, p.r.x2),
                    y1: pair(p.l.y1, p.r.y1),
                    y2: pair(p.l.y2, p.r.y2),
                };
                v.stale = true;
            }
        }
        if std::mem::take(&mut self.unmeasured) {
            let make_up = match self.set.auto_gain {
                true => make_up(&self.set.bands, &self.ear),
                false => 0.0,
            };
            self.out.go(self.set.output + make_up, self.pace.over());
        }
        self.look_alone();
        let mut lanes: Lanes = [[0.0; 2]; STEP];
        for from in (0..l.len()).step_by(STEP) {
            let to = (from + STEP).min(l.len());
            let x = &mut lanes[..to - from];
            for ((x, l), r) in x.iter_mut().zip(&l[from..to]).zip(&r[from..to]) {
                *x = [f64::from(*l), f64::from(*r)];
            }
            let key = self.keyed.then(|| &self.key[from..to]);
            for (band, voice) in self.set.bands.iter().zip(&mut self.voices) {
                match voice.idle(band) {
                    // Ready to come in as if it had been there.
                    true => voice.memory = [Memory::resting_at(x[x.len() - 1]); 4],
                    false => voice.run(band, x, key, self.sr),
                }
            }
            if !self.out.still() || self.out.now() != 0.0 {
                let a = f64::from(db2lin(self.out.now()));
                let b = f64::from(db2lin(self.out.skip(x.len() as u32)));
                let each = (b - a) / x.len() as f64;
                for (k, x) in x.iter_mut().enumerate() {
                    let gain = match a == b {
                        true => b,
                        false => a + each * (k + 1) as f64,
                    };
                    x[0] *= gain;
                    x[1] *= gain;
                }
            }
            if self.alone_fade.now() > 0.0 || !self.alone_fade.still() {
                let mut y = *x.first_chunk::<STEP>().unwrap_or(&[[0.0; 2]; STEP]);
                y[..x.len()].copy_from_slice(x);
                let y = &mut y[..x.len()];
                for c in &self.alone_filter.sections[..self.alone_filter.count] {
                    self.alone_memory.run(c, y);
                }
                for (x, y) in x.iter_mut().zip(y) {
                    let fade = f64::from(ease(self.alone_fade.next()));
                    x[0] += (y[0] - x[0]) * fade;
                    x[1] += (y[1] - x[1]) * fade;
                }
            }
            for ((x, l), r) in x.iter().zip(&mut l[from..to]).zip(&mut r[from..to]) {
                *l = x[0] as f32;
                *r = x[1] as f32;
            }
        }
    }

    /// Let only one band's part of the spectrum through, while an editor asks:
    /// what a bell is on, or what a pass filter takes away.
    fn look_alone(&mut self) {
        let asked = match self.watch.asked() as usize {
            n @ 1..=BANDS => Some(n - 1),
            _ => None,
        };
        let over = (self.sr * FADE) as u32;
        if asked != self.alone && self.alone_fade.now() == 0.0 {
            self.alone = asked;
            self.alone_memory = Memory::default();
        }
        let open = asked.is_some() && asked == self.alone;
        self.alone_fade.go(open as u8 as f32, over);
        if let Some(n) = self.alone {
            let b = &self.set.bands[n];
            let kind = match b.kind {
                Kind::LowShelf | Kind::HighPass => Kind::LowPass,
                Kind::HighShelf | Kind::LowPass => Kind::HighPass,
                _ => Kind::BandPass,
            };
            let q = match kind {
                Kind::BandPass => f64::from(b.q).clamp(0.7, 12.0),
                _ => FRAC_1_SQRT_2,
            };
            self.alone_filter = design(kind, SLOPE_12, b.freq.into(), 0.0, q, self.sr.into());
        }
    }
}

impl Default for Equalizer {
    fn default() -> Self {
        Self::new()
    }
}

impl Plugin for Equalizer {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }
    fn name(&self) -> &str {
        "EQ"
    }
    fn prepare(&mut self, sr: f32, max_block: usize) {
        self.sr = sr.max(1.0);
        self.pace.prepare(self.sr);
        self.ear = Ear::new(self.sr.into());
        self.voices = std::array::from_fn(|k| Voice::new(&self.set.bands[k]));
        self.plain.iter_mut().for_each(Biquad::reset);
        self.in_full = false;
        self.unmeasured = true;
        self.key = Vec::with_capacity(max_block);
        self.keyed = false;
        self.alone = None;
        self.alone_fade = Glide::at(0.0);
        self.settle_plain();
    }
    fn set_sidechain(&mut self, detector: &[f32]) {
        self.key.clear();
        self.key.extend_from_slice(detector);
        self.keyed = true;
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _notes: &[NoteEvent]) {
        let n = l.len().min(r.len());
        self.keyed &= self.key.len() >= n;
        match self.is_plain() {
            true => self.run_plain(&mut l[..n], &mut r[..n]),
            false => self.run_full(&mut l[..n], &mut r[..n]),
        }
        self.keyed = false;
        self.pace.begun();
        if self.watch.on() {
            self.watch.tell(&std::array::from_fn::<f32, BANDS, _>(|k| {
                self.voices[k].moved
            }));
        }
    }
    fn params(&self) -> Vec<ParamInfo> {
        const OLD: [&str; 3] = ["low", "mid", "high"];
        let mut out = Vec::new();
        for (n, band) in self.set.bands.iter().enumerate() {
            let (name, section) = match OLD.get(n) {
                Some(old) => (old.to_string(), format!("Band {} ({old})", n + 1)),
                None => (format!("band {}", n + 1), format!("Band {}", n + 1)),
            };
            for field in Field::ALL {
                let id = param(n, field);
                let v = band.get(field);
                let called = |what: &str| format!("{name} {what}");
                let info = match field {
                    Field::On => ParamInfo::choice(id, called("on"), &["Off", "On"], v),
                    Field::Kind => ParamInfo::choice(id, called("shape"), &Kind::NAMES, v),
                    Field::Freq => ParamInfo::new(id, called("freq"), 20.0, 20_000.0, v).log(),
                    Field::Gain => ParamInfo::new(id, called("gain"), -24.0, 24.0, v),
                    Field::Q => ParamInfo::new(id, called("Q"), 0.1, 24.0, v).log(),
                    Field::Slope => ParamInfo::choice(id, called("slope"), &SLOPES, v),
                    Field::Place => ParamInfo::choice(id, called("place"), &Place::NAMES, v),
                    Field::Range => ParamInfo::new(id, called("range dB"), -24.0, 24.0, v),
                    Field::Threshold => ParamInfo::new(id, called("threshold dB"), -80.0, 0.0, v),
                };
                out.push(info.in_section(section.clone()));
            }
        }
        out.push(
            ParamInfo::new(Self::OUTPUT, "output dB", -24.0, 24.0, self.set.output)
                .in_section("Output"),
        );
        out.push(
            ParamInfo::choice(
                Self::AUTO_GAIN,
                "auto gain",
                &["Off", "On"],
                self.set.auto_gain as u8 as f32,
            )
            .in_section("Output"),
        );
        out
    }
    fn set_param(&mut self, id: u32, value: f32) {
        self.pace.at_once = id <= Self::HIGH_GAIN && self.is_plain() && !self.in_full;
        self.turn(id, value);
        self.pace.at_once = false;
    }
    fn turn(&mut self, id: u32, value: f32) {
        match id {
            Self::OUTPUT => self.set.output = value.clamp(-24.0, 24.0),
            Self::AUTO_GAIN => self.set.auto_gain = value >= 0.5,
            _ => {
                let Some((n, field)) = meaning(id) else {
                    return;
                };
                let was = self.set.bands[n];
                self.set.bands[n].set(field, value);
                let band = self.set.bands[n];
                // An automation lane says the same thing every block.
                if band == was {
                    return;
                }
                let over = self.pace.over();
                let v = &mut self.voices[n];
                if over == 0 {
                    *v = Voice::new(&band);
                } else {
                    v.freq.go(band.freq, over);
                    v.gain.go(band.gain, over);
                    v.q.go(band.q, over);
                }
            }
        }
        self.unmeasured = true;
    }
    fn watch(&self) -> Option<Arc<Watch>> {
        Some(Arc::clone(&self.watch))
    }
}
