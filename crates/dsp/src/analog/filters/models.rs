//! **The models**: which circuit each entry of the list is, with the numbers
//! that make it that circuit.
//!
//! # Why these
//!
//! One of each way a synthesiser filter has been built, and for the ways most
//! often built, the ones that sound most unlike each other:
//!
//! - four poles in a row with feedback: the transistor ladder (Moog), and the
//!   three chips of the polysynths: Roland's IR3109, the CEM3320 and the
//!   SSM2040, which differ in where they run out of room; and the Xpander's
//!   way of mixing their five points into fifteen responses;
//! - the diode ladder (TB-303), whose stages load each other;
//! - Sallen-Key with a clipper in its feedback (MS-20), and Steiner-Parker's,
//!   made of diodes, with an input for each response;
//! - the state-variable, three times, for three ways an integrator can fail:
//!   gently (SEM), by running out of current (Polivoks) and lopsidedly
//!   (Wasp);
//! - and the low-pass gate (Buchla 292), where the control is a lamp.
//!
//! Left out: ARP's 4012 is the Moog ladder (ARP withdrew it for being one),
//! and its 4072/4075 is another four-pole with feedback; the Ladder and the
//! chips cover what it does.
//!
//! # The numbers
//!
//! Inside, a level of 1 is where a part's main curve starts to bend (for a
//! differential pair, twice the thermal voltage). `level_in` is how far into
//! that a full-scale input goes at a drive of 1, `level_out` brings it back:
//! played quietly, each model passes its pass band at unity. Where a model
//! sings by itself, its resonance at 1 is `over` beyond where it starts to,
//! so that it starts in tens of milliseconds from its own hiss, as a real one
//! does with its knob near the end.

use super::cascade::{Cascade, FEEDBACK, INPUT};
use super::curves::{part, Bend, Shape};
use super::diode::Diode;
use super::gate::{Gate, Mode};
use super::key::Key;
use super::svf::Svf;
use super::{Body, Looks};
use crate::analog::{Knob, Model, Quality, MAX_KNOBS};

const SLOPES: &[&str] = &["24 dB", "12 dB"];
const LOW_HIGH: &[&str] = &["Low pass", "High pass"];
const LOW_BAND_HIGH: &[&str] = &["Low pass", "Band pass", "High pass"];
const LOW_BAND: &[&str] = &["Low pass", "Band pass"];
const FOUR: &[&str] = &["Low pass", "Band pass", "High pass", "Notch"];
const OFF_ON: &[&str] = &["Off", "On"];
const GATE: &[&str] = &["Both", "Low pass", "VCA"];

/// The Xpander's fifteen, by its own names: `LP` low, `HP` high, `BP` band,
/// `N` notch, `PH` phase (all-pass), the number the poles.
pub const POLE_MODES: &[&str] = &[
    "LP4", "LP3", "LP2", "LP1", "HP3", "HP2", "HP1", "BP4", "BP2", "N2", "PH3", "HP2+LP1",
    "HP3+LP1", "N2+LP1", "PH3+LP1",
];

/// How much of `[after the sum, stage 1..4]` each of [`POLE_MODES`] hears.
/// With `L = 1/(1 + s)` each stage, `(1 − L)ⁿ` is a high pass, `L(1 − L)` a
/// band pass, `1 − 2L + 2L²` a notch at the cutoff and `(2L − 1)³` three
/// all-passes; multiplied out they are sums of the points.
const POLE_TAPS: [[f32; 5]; 15] = [
    [0.0, 0.0, 0.0, 0.0, 1.0],
    [0.0, 0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 1.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0, 0.0],
    [1.0, -3.0, 3.0, -1.0, 0.0],
    [1.0, -2.0, 1.0, 0.0, 0.0],
    [1.0, -1.0, 0.0, 0.0, 0.0],
    [0.0, 0.0, 4.0, -8.0, 4.0],
    [0.0, 2.0, -2.0, 0.0, 0.0],
    [1.0, -2.0, 2.0, 0.0, 0.0],
    [-1.0, 6.0, -12.0, 8.0, 0.0],
    [0.0, 1.0, -2.0, 1.0, 0.0],
    [0.0, 1.0, -3.0, 3.0, -1.0],
    [0.0, 1.0, -2.0, 2.0, 0.0],
    [0.0, -1.0, 6.0, -12.0, 8.0],
];

/// Every filter, in the order the list shows them. A saved patch holds an
/// index into this: add at the end, never reorder.
pub static MODELS: &[Model] = &[
    Model {
        name: "Clean",
        after: "No circuit: a state-variable low pass that never bends.",
        knobs: &[],
    },
    Model {
        name: "Ladder",
        after: "The transistor ladder of the Moog modular and Minimoog: 24 dB, five \
                differential pairs that bend, the bottom one first. The bass thins as \
                the resonance rises, and near the end it sings a clean sine.",
        knobs: &[],
    },
    Model {
        name: "Diode ladder",
        after: "The diode ladder of the TB-303: stages that load each other, so the \
                slope is 12 to 18 dB near the cutoff and the resonance is thin and \
                peaky. Feedback through a coupling capacitor; it squelches, but does \
                not quite sing by itself.",
        knobs: &[],
    },
    Model {
        name: "OTA 4-pole",
        after: "Roland's IR3109, in the Jupiter-8, Juno-60 and -106: four OTA stages, \
                each bending a little, and a 12 dB slope as on the Jupiter-8. Polite, \
                and sings a clean sine.",
        knobs: &[Knob::switch("Slope", SLOPES)],
    },
    Model {
        name: "CEM3320",
        after: "The CEM3320 of the Prophet-5 rev 3, OB-Xa and Pro-One: linearised \
                stages that hardly bend, and a resonance VCA that does, so the \
                resonance rounds off and squashes before the signal does.",
        knobs: &[],
    },
    Model {
        name: "SSM2040",
        after: "The SSM2040 of the Prophet-5 rev 1 and 2: bare differential pairs at \
                every stage, run at a low level, so each stage grits up early and the \
                hiss is higher.",
        knobs: &[],
    },
    Model {
        name: "Pole mixer",
        after: "The Oberheim Xpander and Matrix-12: CEM3320 stages whose five points \
                are mixed into fifteen responses: low, high and band passes, notch, \
                phase, and pairs of them.",
        knobs: &[Knob::switch("Mode", POLE_MODES)],
    },
    Model {
        name: "Sallen-Key",
        after: "The Korg 35 of the early MS-20: two poles, with diodes clipping the \
                feedback, so the resonance screams and tears while the bass stays. \
                Low or high pass.",
        knobs: &[Knob::switch("Mode", LOW_HIGH)],
    },
    Model {
        name: "Diode pairs",
        after: "Steiner-Parker's Synthacon filter: two poles of diode pairs that bend \
                at a low level, an input for each response, and feedback that goes \
                past singing into a wild, dirty howl.",
        knobs: &[Knob::switch("Input", LOW_BAND_HIGH)],
    },
    Model {
        name: "State-variable",
        after: "Oberheim's SEM: two OTA integrators, 12 dB, a knob that sweeps from \
                low pass through notch to high pass, and band pass. Gentle; it rings \
                but never sings.",
        knobs: &[
            Knob::new("Mode", 0.0, 1.0, 0.0),
            Knob::switch("Band pass", OFF_ON),
        ],
    },
    Model {
        name: "Slewing",
        after: "The Polivoks: integrators made of op-amps that run out of current, so \
                a loud signal slews, the resonance turns triangular and its pitch sags, \
                and it spits when driven. Low or band pass.",
        knobs: &[Knob::switch("Mode", LOW_BAND)],
    },
    Model {
        name: "CMOS",
        after: "The EDP Wasp: a state-variable built from CMOS inverters used as \
                amplifiers, lopsided, so it buzzes with even harmonics as well as odd.",
        knobs: &[Knob::switch("Mode", FOUR)],
    },
    Model {
        name: "Low-pass gate",
        after: "Buchla's 292: a filter and a VCA opened together by a lamp on a \
                photoresistor, quick to open and slow, unevenly, to close, so a short \
                pulse plucks. The cutoff is how bright the lamp is.",
        knobs: &[
            Knob::switch("Mode", GATE),
            Knob::new("Decay", 20.0, 2000.0, 250.0).unit("ms").log(),
        ],
    },
];

pub const CLEAN: usize = 0;
pub const LADDER: usize = 1;
pub const DIODE: usize = 2;
pub const OTA: usize = 3;
pub const CEM: usize = 4;
pub const SSM: usize = 5;
pub const POLES: usize = 6;
pub const SALLEN_KEY: usize = 7;
pub const STEINER: usize = 8;
pub const SEM: usize = 9;
pub const POLIVOKS: usize = 10;
pub const WASP: usize = 11;
pub const LPG: usize = 12;

/// Which models sing by themselves at full resonance, exactly at their
/// cutoff, with nothing played.
pub const SINGERS: &[usize] = &[
    LADDER, OTA, CEM, SSM, POLES, SALLEN_KEY, STEINER, POLIVOKS, WASP,
];

/// How flat each model sings at full resonance, in cents, at Eco, Good and
/// Best, if nothing is done about it.
///
/// The louder a loop sings the more its stages bend, and a stage that bends
/// is a slower one: the pitch sags. What sets the level is how far the
/// resonance goes past where it starts, so the cutoff is raised in
/// proportion to that, from nothing where it starts to sing to these at the
/// top, and it sings at its cutoff (`table_singing` in the tests measures
/// them). Eco sags least, since its stages do not bend. At Good a cutoff near
/// the top of the inner rate sags less: see `sag_left`.
const SAG: [[f32; 3]; 13] = [
    [0.0, 0.0, 0.0],
    [-0.2, -49.2, -49.3],
    [0.0, 0.0, 0.0],
    [-0.1, -96.4, -96.4],
    [-0.1, -55.6, -55.6],
    [-0.1, -107.3, -107.3],
    [-0.1, -55.6, -55.6],
    [-16.3, -24.5, -24.5],
    [-12.8, -67.8, -67.8],
    [0.0, 0.0, 0.0],
    [-32.6, -61.6, -61.6],
    [-23.7, -46.2, -46.2],
    [0.0, 0.0, 0.0],
];

/// The diode ladder's coupling capacitor in its feedback, as a high pass.
const COUPLING: f32 = 50.0;

/// The inner rates the qualities aim at. Twice the rate of a session is
/// enough at Good for a circuit whose curves are gentle, or whose curves are
/// heard through enough of the filter; one whose curves have corners, or
/// that bends hard before it filters, needs four times.
const TWICE: f32 = 88_200.0;
pub const GOOD_RATE: f32 = 176_400.0;
pub const BEST_RATE: f32 = 352_800.0;

/// The inner rates `model` wants at Good and at Best, from what each folds
/// back driven four times over, in dB under the sound: the worst of twelve
/// sounds, sines and saws at 220, 1200 and 4200 Hz through 1500 Hz and through
/// twice their pitch, at twice a 48 kHz session and at four times:
///
/// ```text
///                  96k     192k
/// Ladder           -50      -95
/// OTA 4-pole       -61     -103
/// CEM3320, Poles   -66     -105
/// Sallen-Key       -58      -75
/// State-variable   -61     -103
/// Diode ladder     -39      -77
/// SSM2040          -29      -82
/// Diode pairs      -50      -72
/// CMOS             -28      -70
/// Slewing          -22      -48
/// ```
///
/// so the first five run at twice and the rest at four times or more. The
/// clean one does not bend at all, and a low-pass gate hardly does.
pub(super) fn wants(model: usize) -> (f32, f32) {
    match model {
        CLEAN => (0.0, 0.0),
        LPG => (TWICE, GOOD_RATE),
        LADDER | OTA | CEM | POLES | SALLEN_KEY | SEM => (TWICE, BEST_RATE),
        POLIVOKS => (BEST_RATE, 2.0 * BEST_RATE),
        _ => (GOOD_RATE, BEST_RATE),
    }
}

/// How a unit's parts are spread: `p(i)` is in ±`amount`.
struct Parts {
    seed: u32,
    amount: f32,
}

impl Parts {
    fn p(&self, what: u32) -> f32 {
        if self.amount == 0.0 {
            0.0
        } else {
            self.amount * part(self.seed, what)
        }
    }

    /// Each stage's cutoff, up to 3% apart.
    fn stages<const N: usize>(&self) -> [f32; N] {
        std::array::from_fn(|i| 1.0 + 0.03 * self.p(3 + i as u32))
    }

    /// A curve, off centre by up to a tenth of its room.
    fn bend(&self, shape: Shape, room: f32, which: u32) -> Bend {
        Bend::new(shape, room).off_centre(0.1 * self.p(7 + which))
    }
}

/// Settings for `model` with `knobs`, on `body` (made anew if it is another
/// kind, kept with its state if not) and `looks`. Allocates nothing.
#[allow(clippy::too_many_arguments)]
pub(super) fn configure(
    model: usize,
    quality: Quality,
    knobs: &[f32; MAX_KNOBS],
    seed: u32,
    amount: f32,
    inner: f32,
    body: &mut Body,
    looks: &mut Looks,
) {
    let parts = Parts { seed, amount };
    let p = &parts;
    let switch = |i: usize| knobs[i].max(0.0).round() as usize;
    let mut l = Looks {
        tune: 1.0,
        track: 0.01 * p.p(1),
        k_top: 1.0,
        level_in: 0.5,
        level_out: 2.0,
        hiss: 3e-5 * (1.0 + 0.5 * p.p(14)),
        bleed: 0.03 * p.p(13),
        sing: 0.0,
        pull: 0.0,
        plain: false,
    };
    let level = |l: &mut Looks, v: f32| {
        l.level_in = v;
        l.level_out = 1.0 / v;
    };
    let threshold = 1.0 + 0.05 * p.p(2);
    match model {
        LADDER => {
            let c = cascade(body, true);
            c.bend = [
                p.bend(Shape::Tanh, 1.0, 0),
                Bend::LINE,
                p.bend(Shape::Tanh, 1.0, 1),
                p.bend(Shape::Tanh, 1.0, 2),
                p.bend(Shape::Tanh, 1.0, 3),
                p.bend(Shape::Tanh, 1.0, 4),
            ];
            c.mism = p.stages();
            c.taps = [0.0, 0.0, 0.0, 0.0, 1.0];
            c.main = INPUT;
            l.k_top = 4.0 * 1.15 * threshold;
            level(&mut l, 0.6);
        }
        DIODE => {
            let d = diode(body);
            d.bend = [
                p.bend(Shape::Tanh, 0.6, 0),
                p.bend(Shape::Tanh, 0.6, 1),
                p.bend(Shape::Tanh, 0.6, 2),
                p.bend(Shape::Tanh, 0.6, 3),
            ];
            let m: [f32; 4] = p.stages();
            d.w = [m[0], m[1], m[2], 2.0 * m[3]];
            d.high_hz = COUPLING;
            d.gh = super::curves::tan(std::f32::consts::PI * COUPLING / inner);
            l.tune = std::f32::consts::FRAC_1_SQRT_2;
            l.k_top = 17.0 * 0.97 * threshold;
            level(&mut l, 0.5);
        }
        OTA | CEM | SSM | POLES => {
            let c = cascade(body, false);
            c.mism = p.stages();
            l.k_top = 4.0 * 1.12 * threshold;
            match model {
                OTA => {
                    c.bend = [
                        Bend::LINE,
                        p.bend(Shape::Tanh, 0.35, 0),
                        p.bend(Shape::Tanh, 1.0, 1),
                        p.bend(Shape::Tanh, 1.0, 2),
                        p.bend(Shape::Tanh, 1.0, 3),
                        p.bend(Shape::Tanh, 1.0, 4),
                    ];
                    c.main = FEEDBACK;
                    c.taps = if switch(0) == 1 {
                        [0.0, 0.0, 1.0, 0.0, 0.0]
                    } else {
                        [0.0, 0.0, 0.0, 0.0, 1.0]
                    };
                    level(&mut l, 0.4);
                }
                SSM => {
                    c.bend = [
                        p.bend(Shape::Tanh, 1.0, 0),
                        Bend::LINE,
                        p.bend(Shape::Tanh, 0.6, 1),
                        p.bend(Shape::Tanh, 0.6, 2),
                        p.bend(Shape::Tanh, 0.6, 3),
                        p.bend(Shape::Tanh, 0.6, 4),
                    ];
                    c.main = INPUT;
                    c.taps = [0.0, 0.0, 0.0, 0.0, 1.0];
                    l.hiss *= 3.0;
                    level(&mut l, 0.4);
                }
                _ => {
                    c.bend = [
                        Bend::LINE,
                        p.bend(Shape::Tanh, 0.3, 0),
                        p.bend(Shape::Soft, 1.4, 1),
                        p.bend(Shape::Soft, 1.4, 2),
                        p.bend(Shape::Soft, 1.4, 3),
                        p.bend(Shape::Soft, 1.4, 4),
                    ];
                    c.main = FEEDBACK;
                    c.taps = if model == POLES {
                        POLE_TAPS[switch(0).min(POLE_TAPS.len() - 1)]
                    } else {
                        [0.0, 0.0, 0.0, 0.0, 1.0]
                    };
                    level(&mut l, 0.4);
                }
            }
        }
        SALLEN_KEY | STEINER => {
            let k = key(body);
            k.mism = p.stages();
            if model == SALLEN_KEY {
                k.bend = [
                    p.bend(Shape::Tanh, 1.2, 0),
                    p.bend(Shape::Tanh, 1.2, 1),
                    p.bend(Shape::Hard, 0.6, 2),
                ];
                k.high = switch(0) == 1;
                (k.into_stage, k.into_feedback) = (1.0, 0.0);
                l.k_top = 2.0 * 1.15 * threshold;
            } else {
                k.bend = [
                    p.bend(Shape::Tanh, 0.5, 0),
                    p.bend(Shape::Tanh, 0.5, 1),
                    p.bend(Shape::Soft, 1.0, 2),
                ];
                let input = switch(0);
                k.high = input == 2;
                (k.into_stage, k.into_feedback) = if input == 1 { (0.0, 1.0) } else { (1.0, 0.0) };
                l.k_top = 2.0 * 1.2 * threshold;
            }
            level(&mut l, 0.5);
        }
        SEM | POLIVOKS | WASP => {
            let s = svf(body);
            s.mism = p.stages();
            match model {
                SEM => {
                    s.bend = [
                        p.bend(Shape::Tanh, 1.0, 0),
                        p.bend(Shape::Tanh, 1.0, 1),
                        Bend::LINE,
                    ];
                    let m = knobs[0].clamp(0.0, 1.0);
                    s.taps = if switch(1) == 1 {
                        [0.0, 1.0, 0.0]
                    } else {
                        [(2.0 * (1.0 - m)).min(1.0), 0.0, (2.0 * m).min(1.0)]
                    };
                    l.k_top = 0.96;
                }
                POLIVOKS => {
                    s.bend = [
                        p.bend(Shape::Hard, 0.35, 0),
                        p.bend(Shape::Hard, 0.35, 1),
                        p.bend(Shape::Tanh, 0.5, 2),
                    ];
                    s.taps = if switch(0) == 1 {
                        [0.0, 1.0, 0.0]
                    } else {
                        [1.0, 0.0, 0.0]
                    };
                    l.k_top = 1.06 * threshold;
                }
                _ => {
                    let lean = 0.35;
                    s.bend = [
                        Bend::new(Shape::Tanh, 0.5).off_centre(lean + 0.1 * p.p(7)),
                        Bend::new(Shape::Tanh, 0.5).off_centre(lean + 0.1 * p.p(8)),
                        p.bend(Shape::Tanh, 0.4, 2),
                    ];
                    s.taps = match switch(0) {
                        1 => [0.0, 1.0, 0.0],
                        2 => [0.0, 0.0, 1.0],
                        3 => [1.0, 0.0, 1.0],
                        _ => [1.0, 0.0, 0.0],
                    };
                    l.k_top = 1.04 * threshold;
                }
            }
            level(&mut l, 0.5);
        }
        LPG => {
            let g = gate(body);
            g.mode = match switch(0) {
                1 => Mode::Lowpass,
                2 => Mode::Vca,
                _ => Mode::Both,
            };
            g.decay = knobs[1].clamp(20.0, 2000.0) / 1000.0;
            g.input = p.bend(Shape::Tanh, 1.5, 0);
            g.core.mism = p.stages();
            l.k_top = 0.55;
            level(&mut l, 0.5);
        }
        _ => {
            let s = svf(body);
            s.bend = [Bend::LINE; 3];
            s.mism = [1.0; 2];
            s.taps = [1.0, 0.0, 0.0];
            l = Looks {
                tune: 1.0,
                track: 0.0,
                k_top: 0.99,
                level_in: 1.0,
                level_out: 1.0,
                hiss: 0.0,
                bleed: 0.0,
                sing: 0.0,
                pull: 0.0,
                plain: true,
            };
        }
    }
    l.tune *= (0.04 * p.p(0)).exp2();
    let sag = SAG.get(model).map_or(0.0, |s| s[quality as usize]);
    l.sing = match model {
        LADDER | OTA | CEM | SSM | POLES => 4.0,
        DIODE => 17.0,
        SALLEN_KEY | STEINER => 2.0,
        _ => 1.0,
    };
    if sag != 0.0 && l.k_top > l.sing {
        // Against the top as it is on paper, so that a unit whose resonance
        // starts early sings a little flat, as it would.
        let top = l.k_top / threshold;
        l.pull = -sag / 1200.0 / (top - l.sing);
    }
    *looks = l;
}

fn cascade(body: &mut Body, ladder: bool) -> &mut Cascade {
    if !matches!(body, Body::Cascade(c) if c.ladder == ladder) {
        *body = Body::Cascade(Cascade::new(ladder));
    }
    match body {
        Body::Cascade(c) => c,
        _ => unreachable!(),
    }
}

fn diode(body: &mut Body) -> &mut Diode {
    if !matches!(body, Body::Diode(_)) {
        *body = Body::Diode(Diode::new());
    }
    match body {
        Body::Diode(d) => d,
        _ => unreachable!(),
    }
}

fn key(body: &mut Body) -> &mut Key {
    if !matches!(body, Body::Key(_)) {
        *body = Body::Key(Key::new());
    }
    match body {
        Body::Key(k) => k,
        _ => unreachable!(),
    }
}

fn svf(body: &mut Body) -> &mut Svf {
    if !matches!(body, Body::Svf(_)) {
        *body = Body::Svf(Svf::new());
    }
    match body {
        Body::Svf(s) => s,
        _ => unreachable!(),
    }
}

fn gate(body: &mut Body) -> &mut Gate {
    if !matches!(body, Body::Gate(_)) {
        *body = Body::Gate(Gate::new());
    }
    match body {
        Body::Gate(g) => g,
        _ => unreachable!(),
    }
}
