//! **What the mouth is doing**: from where a voice has got to in a line to the
//! resonances of the throat, how much voice, breath and hiss go through it, and
//! how far the nose is open.
//!
//! Every generator that is a model of something speaks through this: the
//! formant voice uses the numbers as they are, and the chips are given what
//! their own analysis would have found in them. So this is the one place where
//! English is turned into sound, and all that is asked of a generator is to
//! sound like itself.
//!
//! # Where the numbers come from
//!
//! * Vowels: the averages for men of G. E. Peterson and H. L. Barney, "Control
//!   methods used in a study of the vowels", JASA 24 (1952), and for the ones
//!   English has not got, J. C. Catford, *A Practical Introduction to Phonetics*
//!   (1988). The second halves of diphthongs, the bandwidths, and the
//!   consonants: D. H. Klatt, "Software for a cascade/parallel formant
//!   synthesizer", JASA 67 (1980), tables II and III.
//! * How a vowel bends towards the consonant beside it: straight lines between
//!   the second resonance of the vowel and the one it has at the consonant's
//!   edge, one line for each place in the mouth (B. Lindblom's *locus equations*
//!   of 1963).
//!
//! # How a moment is worked out
//!
//! There is nothing to remember: [`frame`] is a function of the line and the
//! place in it, so a voice can be stopped, held, and started anywhere. Each sound
//! has a target, and on each side a value at the edge it shares with its
//! neighbour; near an edge the target gives way to it, over a time that depends
//! on which two sounds they are.

use applause_speech::{Kind, Now, Phone, Phoneme, Place, Stress};

/// How many resonances of the throat are described. The rest of them are where
/// a tube of that length would have them.
pub const FORMANTS: usize = 3;
/// How many peaks a hiss has.
pub const PEAKS: usize = 3;

/// A noise made in front of the throat: peaks at so many hertz, so wide and so
/// strong, and what there is of everything.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hiss {
    pub peaks: [(f32, f32, f32); PEAKS],
    pub flat: f32,
}

/// The mouth at one moment.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    /// Hertz: the resonances, and how wide they are.
    pub f: [f32; FORMANTS],
    pub b: [f32; FORMANTS],
    /// How much of the voice goes through, 0 to 1, and how much duller than
    /// usual it is, 0 to 1: what comes through a shut mouth is all bass.
    pub voice: f32,
    pub dull: f32,
    /// Breath through the whole throat, and hiss made at the front of it.
    pub breath: f32,
    pub hiss: f32,
    pub noise: Hiss,
    /// How far the nose is open, 0 to 1.
    pub nose: f32,
    /// How open the lips are, 0 to 1, for something to draw.
    pub lips: f32,
}

impl Frame {
    /// A mouth at rest.
    pub const REST: Frame = Frame {
        f: [500.0, 1500.0, 2500.0],
        b: [70.0, 90.0, 150.0],
        voice: 0.0,
        dull: 0.0,
        breath: 0.0,
        hiss: 0.0,
        noise: FLAT,
        nose: 0.0,
        lips: 0.1,
    };

    /// Whether there is nothing to hear.
    pub fn is_silent(&self) -> bool {
        self.voice <= 1e-4 && self.breath <= 1e-4 && self.hiss <= 1e-4
    }
}

const NO: (f32, f32, f32) = (1000.0, 1000.0, 0.0);
const FLAT: Hiss = Hiss {
    peaks: [NO; PEAKS],
    flat: 0.0,
};

/// Where the resonances of a sound are: at its beginning, and at its end for
/// one that moves.
fn formants(p: Phoneme) -> ([f32; 3], Option<[f32; 3]>) {
    use Phoneme as P;
    let one = |a: f32, b: f32, c: f32| ([a, b, c], None);
    let two = |a: [f32; 3], b: [f32; 3]| (a, Some(b));
    match p {
        P::IY | P::IN => one(270.0, 2290.0, 3010.0),
        P::IH => one(390.0, 1990.0, 2550.0),
        P::EH => one(530.0, 1840.0, 2480.0),
        P::AE => one(660.0, 1720.0, 2410.0),
        P::AA => one(730.0, 1090.0, 2440.0),
        P::AO => one(570.0, 840.0, 2410.0),
        P::AH => one(640.0, 1190.0, 2390.0),
        P::AX => one(500.0, 1400.0, 2400.0),
        P::IX => one(420.0, 1750.0, 2500.0),
        P::UH => one(440.0, 1020.0, 2240.0),
        P::UW | P::UN => one(300.0, 870.0, 2240.0),
        P::UX => one(310.0, 1500.0, 2250.0),
        P::ER | P::AXR => one(490.0, 1350.0, 1690.0),
        P::EY => two([480.0, 1950.0, 2550.0], [330.0, 2200.0, 2750.0]),
        P::AY => two([710.0, 1200.0, 2500.0], [380.0, 2000.0, 2550.0]),
        P::OY => two([550.0, 880.0, 2400.0], [370.0, 1950.0, 2500.0]),
        P::AW => two([700.0, 1250.0, 2450.0], [430.0, 940.0, 2350.0]),
        P::OW => two([540.0, 1050.0, 2350.0], [400.0, 850.0, 2300.0]),
        P::A => one(800.0, 1450.0, 2500.0),
        P::AT | P::AM => one(660.0, 1350.0, 2450.0),
        P::E => one(390.0, 2250.0, 2750.0),
        P::O => one(400.0, 740.0, 2400.0),
        P::OD => one(650.0, 900.0, 2450.0),
        P::OX => one(530.0, 1450.0, 2400.0),
        P::YY => one(260.0, 2000.0, 2300.0),
        P::YI => one(360.0, 1750.0, 2250.0),
        P::OE => one(380.0, 1700.0, 2250.0),
        P::OO | P::OM => one(560.0, 1600.0, 2350.0),
        P::OU => one(400.0, 1400.0, 2250.0),
        P::UU => one(310.0, 1350.0, 2350.0),
        P::OV => one(450.0, 1250.0, 2400.0),
        P::AN => one(680.0, 1000.0, 2500.0),
        P::EN => one(580.0, 1700.0, 2450.0),
        P::ON => one(500.0, 800.0, 2450.0),
        P::W | P::WH => one(290.0, 610.0, 2150.0),
        P::WG => one(300.0, 1000.0, 2250.0),
        P::WY => one(270.0, 1800.0, 2200.0),
        P::Y => one(260.0, 2070.0, 3020.0),
        P::LY => one(280.0, 2000.0, 2900.0),
        P::R => one(310.0, 1060.0, 1380.0),
        P::L | P::LC => one(330.0, 1050.0, 2880.0),
        P::LX => one(440.0, 820.0, 2750.0),
        P::VW => one(320.0, 1100.0, 2200.0),
        P::M | P::MV => one(480.0, 1270.0, 2130.0),
        P::N | P::NC => one(480.0, 1340.0, 2470.0),
        P::NY => one(420.0, 1900.0, 2700.0),
        P::NG => one(480.0, 1700.0, 2400.0),
        _ => match p.sound().place {
            Place::Lips | Place::LipTeeth => one(280.0, 1100.0, 2100.0),
            Place::Teeth => one(290.0, 1290.0, 2540.0),
            Place::BehindRidge => one(300.0, 1840.0, 2750.0),
            Place::Curled => one(300.0, 1500.0, 2000.0),
            Place::Palate => one(270.0, 2150.0, 2900.0),
            Place::Velum => one(300.0, 1800.0, 2450.0),
            Place::Uvula => one(400.0, 1150.0, 2400.0),
            Place::Throat => one(650.0, 1250.0, 2450.0),
            Place::Glottis => one(500.0, 1500.0, 2500.0),
            _ => one(300.0, 1600.0, 2600.0),
        },
    }
}

/// The second and third resonance at the edge between a consonant and a vowel
/// that has them at `v`.
fn locus(c: Phoneme, v: [f32; 3]) -> [f32; 3] {
    let place = c.sound().place;
    let f2 = match place {
        Place::Lips => 0.84 * v[1] + 150.0,
        Place::LipTeeth => 0.75 * v[1] + 300.0,
        Place::Teeth => 0.5 * v[1] + 720.0,
        Place::Ridge => 0.45 * v[1] + 1000.0,
        Place::BehindRidge => 0.42 * v[1] + 1150.0,
        Place::Curled => 0.5 * v[1] + 800.0,
        Place::Palate => 0.4 * v[1] + 1350.0,
        // Further forward before a front vowel: two sounds with one name.
        Place::Velum if v[1] > 1500.0 => 0.5 * v[1] + 1180.0,
        Place::Velum => 1.05 * v[1] + 280.0,
        Place::Uvula => 0.75 * v[1] + 250.0,
        Place::Throat => 0.8 * v[1] + 250.0,
        _ => v[1],
    };
    let f3 = match place {
        Place::Lips | Place::LipTeeth => 0.85 * v[2] + 200.0,
        Place::Ridge | Place::Teeth => 0.4 * v[2] + 1600.0,
        Place::Curled => 1850.0,
        // The two run together in front of a "k".
        Place::Velum => (0.6 * v[2] + 800.0).max(f2 + 250.0),
        Place::Palate => 0.5 * v[2] + 1450.0,
        _ => v[2],
    };
    let f1 = match c.kind() {
        Kind::Fricative if place == Place::Glottis => v[0],
        Kind::Nasal => 0.5 * v[0] + 170.0,
        _ if place == Place::Throat => v[0].max(600.0),
        _ if c.is_voiced() => 0.2 * v[0] + 170.0,
        _ => 0.35 * v[0] + 200.0,
    };
    [f1, f2, f3]
}

/// How the hiss of a sound is spread over the frequencies, beside a vowel that
/// has its second resonance at `f2`.
fn hiss(p: Phoneme, f2: f32) -> Hiss {
    use Phoneme as P;
    let of = |a, b, c, flat| Hiss {
        peaks: [a, b, c],
        flat,
    };
    let velar = match f2 > 1500.0 {
        true => 0.5 * f2 + 1180.0,
        false => 1.05 * f2 + 300.0,
    };
    match p {
        P::S | P::Z | P::TS | P::DZ => of(
            (4300.0, 700.0, 0.4),
            (5800.0, 1200.0, 0.9),
            (7800.0, 2200.0, 0.7),
            0.02,
        ),
        P::SH | P::ZH | P::CH | P::JH => of(
            (2600.0, 350.0, 0.75),
            (3500.0, 600.0, 0.65),
            (4900.0, 1200.0, 0.4),
            0.02,
        ),
        P::SJ | P::ZJ | P::TJ | P::DJ => of(
            (3100.0, 400.0, 0.7),
            (4200.0, 700.0, 0.7),
            (5600.0, 1400.0, 0.4),
            0.02,
        ),
        P::SR | P::ZR | P::TR | P::DR => of(
            (2200.0, 300.0, 0.75),
            (3100.0, 500.0, 0.6),
            (4400.0, 1200.0, 0.3),
            0.02,
        ),
        P::F | P::V | P::PH | P::BH => of(
            (1300.0, 900.0, 0.06),
            (4200.0, 2500.0, 0.08),
            (7500.0, 3500.0, 0.16),
            0.07,
        ),
        P::TH | P::DH => of(
            (1500.0, 500.0, 0.05),
            (5200.0, 2200.0, 0.12),
            (7500.0, 3000.0, 0.14),
            0.04,
        ),
        P::T | P::D | P::DX | P::RR | P::TC | P::DC | P::RD => of(
            (3000.0, 500.0, 0.3),
            (4000.0, 800.0, 0.8),
            (5800.0, 1800.0, 0.6),
            0.04,
        ),
        P::K | P::G | P::X | P::GH => of(
            (velar, 220.0, 1.0),
            (velar + 1700.0, 600.0, 0.25),
            (4500.0, 1200.0, 0.12),
            0.02,
        ),
        P::KY | P::GY | P::XJ | P::ZY => of(
            (2900.0, 350.0, 0.8),
            (3900.0, 600.0, 0.5),
            (5400.0, 1400.0, 0.2),
            0.02,
        ),
        P::KU | P::GU | P::XU | P::RH | P::RU => of(
            (1100.0, 250.0, 0.9),
            (2400.0, 500.0, 0.3),
            (3600.0, 900.0, 0.12),
            0.02,
        ),
        P::HU | P::AY_N => of(
            (900.0, 300.0, 0.6),
            (1600.0, 400.0, 0.5),
            (2700.0, 700.0, 0.2),
            0.02,
        ),
        P::LS | P::LZ => of(
            (2800.0, 450.0, 0.5),
            (3700.0, 700.0, 0.5),
            (5500.0, 1600.0, 0.35),
            0.04,
        ),
        P::P | P::B => of(
            (900.0, 600.0, 0.35),
            (1800.0, 900.0, 0.15),
            (4000.0, 2500.0, 0.08),
            0.08,
        ),
        _ => FLAT,
    }
}

/// How strong its hiss is.
fn hissing(p: Phoneme) -> f32 {
    use Phoneme as P;
    match p {
        P::S | P::TS => 0.5,
        P::Z | P::DZ => 0.3,
        P::SH | P::SR | P::SJ | P::CH | P::TR | P::TJ => 0.5,
        P::ZH | P::ZR | P::ZJ | P::JH | P::DR | P::DJ => 0.32,
        P::F | P::PH => 0.62,
        P::TH => 0.5,
        P::V | P::BH | P::DH => 0.22,
        P::X | P::XU | P::XJ | P::HU => 0.4,
        P::GH | P::RH | P::ZY | P::AY_N => 0.14,
        P::LS => 0.4,
        P::LZ => 0.2,
        _ => 0.0,
    }
}

/// Whether the throat rings through it as through a vowel, so that its target
/// is something to be reached and not only pointed at.
fn rings(p: Phoneme) -> bool {
    p.is_vowel() || p.kind() == Kind::Glide
}

/// Seconds from the end back to where a stop opens: the burst, and the breath
/// after it before the voice is there. Half of the sound at most.
pub fn release(now: &Now<'_>, at: usize) -> f32 {
    let p = &now.phones[at];
    let after = now.phones.get(at + 1);
    let before = at.checked_sub(1).map(|k| &now.phones[k]);
    if p.what.kind() == Kind::Affricate {
        return 0.6 * p.long;
    }
    let opens = after.is_some_and(|a| rings(a.what));
    let long: f32 = match (p.what.is_voiced(), opens) {
        (true, true) => match p.what.sound().place {
            Place::Lips => 0.010,
            Place::Velum | Place::Uvula | Place::Palate => 0.022,
            _ => 0.015,
        },
        (true, false) => 0.012,
        (false, true) => {
            let s = before.is_some_and(|b| b.what == Phoneme::S) && !p.is_start_of(Phone::SYLLABLE);
            let leaned = after.is_some_and(|a| a.stress != Stress::None);
            let far = match p.what.sound().place {
                Place::Lips => 0.0,
                Place::Velum | Place::Uvula => 0.014,
                _ => 0.008,
            };
            match (s, leaned || p.is_start_of(Phone::WORD)) {
                (true, _) => 0.016 + far,
                (_, true) => 0.044 + far,
                _ => 0.028 + far,
            }
        }
        // Into another stop it is hardly let go; at the end, with a puff.
        (false, false) => match after.map(|a| a.what.kind()) {
            None | Some(Kind::Pause) => 0.05,
            Some(Kind::Stop | Kind::Affricate | Kind::Nasal) => 0.008,
            _ => 0.025,
        },
    };
    long.min(0.65 * p.long)
}

/// What the resonances are beside an edge: on the side of a sound that rings,
/// next to `other`.
fn edge(own: [f32; 3], other: Option<&Phone>, first: bool) -> Option<[f32; 3]> {
    let other = other?.what;
    if other.is_pause() || other == Phoneme::Q {
        return None;
    }
    if rings(other) {
        let (on, off) = formants(other);
        // The side of it that is next to here.
        let theirs = if first { off.unwrap_or(on) } else { on };
        let share = match other.kind() {
            Kind::Glide => 0.397,
            _ => 0.5,
        };
        return Some(std::array::from_fn(|n| {
            own[n] + (theirs[n] - own[n]) * share
        }));
    }
    Some(locus(other, own))
}

/// How long it takes to get from the edge to the target, on the side of a sound
/// that rings.
fn bend(other: Phoneme) -> f32 {
    match (other.kind(), other.sound().place) {
        (Kind::Glide, _) => 0.075,
        (Kind::Vowel | Kind::Diphthong, _) => 0.0813,
        (_, Place::Lips | Place::LipTeeth) => 0.045,
        (_, Place::Velum | Place::Uvula | Place::Palate) => 0.07,
        (_, Place::Glottis) => 0.02,
        _ => 0.055,
    }
}

/// 1 at an edge, 0 from `long` on, and round at both ends.
#[inline]
fn near(t: f32, long: f32) -> f32 {
    let x = (1.0 - t / long.max(1e-4)).clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// 0 at 0, 1 from `long` on.
#[inline]
fn ramp(t: f32, long: f32) -> f32 {
    (t / long.max(1e-4)).clamp(0.0, 1.0)
}

/// The mouth at this moment. Nothing about who is speaking is in it yet but how
/// far the mouth is open.
pub fn frame(now: &Now<'_>) -> Frame {
    frame_joined(now, 1.0)
}

/// [`frame`], where a sound only leans so far towards its neighbours: 0 for not
/// at all, which is what a machine did that had its sounds in a box.
pub fn frame_joined(now: &Now<'_>, joined: f32) -> Frame {
    let p = now.phone();
    let what = p.what;
    let (before, after) = (now.before(), now.after());
    let (into, left) = (now.into.max(0.0), now.left.max(0.0));
    let long = match left.is_finite() {
        true => into + left,
        false => p.long.max(into),
    };
    let kind = what.kind();
    let mut f = Frame {
        voice: 0.0,
        ..Frame::REST
    };
    let quiet = |o: Option<&Phone>| o.is_none_or(|o| o.what.is_pause());
    let unvoiced = |o: Option<&Phone>| o.is_some_and(|o| !o.what.is_voiced() && !o.what.is_pause());

    // --- where the resonances are ---------------------------------------
    if rings(what) {
        let (on, off) = formants(what);
        let mut own = on;
        if let Some(off) = off {
            // The glide is at the end, however long the beginning is held.
            let glide = (0.62 * long).min(0.2);
            let rest = 0.12 * glide;
            let x = ramp(glide + rest - left, glide);
            let x = x * x * (3.0 - 2.0 * x);
            own = std::array::from_fn(|n| on[n] + (off[n] - on[n]) * x);
        }
        f.f = own;
        for (other, first, t) in [(before, true, into), (after, false, left)] {
            let Some(o) = other else { continue };
            // Out of a stop the mouth has been opening since it burst.
            let t = match o.what.kind() {
                Kind::Stop if first => t + release(now, now.at - 1),
                _ => t,
            };
            let long = bend(o.what).min(match kind {
                Kind::Glide => 0.6 * long,
                _ => 0.55 * long + if first { t - into } else { 0.0 },
            });
            let near = near(t, long) * joined;
            if near > 0.0 {
                if let Some(e) = edge(own, other, first) {
                    for n in 0..FORMANTS {
                        f.f[n] += (e[n] - f.f[n]) * near;
                    }
                }
            }
        }
    } else {
        // Through a consonant, from one edge to the other.
        let own = formants(what).0;
        let side = |o: Option<&Phone>, first: bool| match o {
            Some(o) if rings(o.what) => {
                let (on, off) = formants(o.what);
                locus(what, if first { off.unwrap_or(on) } else { on })
            }
            _ => own,
        };
        let (a, b) = (side(before, true), side(after, false));
        match kind {
            Kind::Nasal => {
                // A room of its own, with the mouth behind it.
                let x = ramp(into, long);
                f.f = own;
                f.f[1] = 0.6 * own[1] + 0.4 * (a[1] + (b[1] - a[1]) * x);
            }
            Kind::Stop | Kind::Affricate => {
                let opened = release(now, now.at) - left;
                let after = after.filter(|o| opened > 0.0 && kind == Kind::Stop && rings(o.what));
                match after {
                    // Breath on its way to the vowel.
                    Some(o) => {
                        let to = formants(o.what).0;
                        let near = near(opened, bend(what));
                        f.f = std::array::from_fn(|n| to[n] + (b[n] - to[n]) * near);
                    }
                    None => f.f = if opened > 0.0 { b } else { a },
                }
            }
            _ if what.sound().place == Place::Glottis => {
                // "h" is the vowel after it, breathed.
                f.f = b;
                if quiet(after) || !after.is_some_and(|o| rings(o.what)) {
                    f.f = a;
                }
            }
            _ => {
                let x = ramp(into, long);
                f.f = std::array::from_fn(|n| a[n] + (b[n] - a[n]) * x);
            }
        }
    }
    f.b = match kind {
        Kind::Vowel | Kind::Diphthong => [
            0.8 * (50.0 + 0.045 * f.f[0]),
            0.8 * (60.0 + 0.02 * f.f[1]),
            0.8 * (90.0 + 0.035 * f.f[2]),
        ],
        Kind::Glide => [60.0, 95.0, 160.0],
        Kind::Nasal => [60.0, 200.0, 250.0],
        _ => [70.0, 110.0, 190.0],
    };

    // --- what goes through them -------------------------------------------
    let level = match p.stress {
        _ if !what.is_vowel() => 1.0,
        Stress::None => 0.75,
        Stress::Second => 0.9,
        Stress::First => 1.0,
    };
    // Coming from silence a voice swells, and going to it it dies away; on the
    // side of a consonant without voice it is cut.
    let swell = |start: f32, end: f32| {
        let a = match before {
            _ if quiet(before) && !now.joined => ramp(into, start),
            Some(b) if b.what == Phoneme::Q => ramp(into, 0.012),
            _ if unvoiced(before) => ramp(into, 0.012),
            _ => 1.0,
        };
        let b = match after {
            _ if quiet(after) => ramp(left, end),
            _ if unvoiced(after) => ramp(left, 0.02),
            _ => 1.0,
        };
        a * b
    };
    match kind {
        // Before a syllable that is sung there is one only to draw a breath in.
        Kind::Pause if now.at == 0 && !now.joined && !now.free && after.is_some() => {
            f.breath = 0.2 * ramp(into, 0.6 * long) * ramp(left - 0.02, 0.05);
        }
        Kind::Pause => {}
        Kind::Vowel | Kind::Diphthong => {
            f.voice = level * swell(0.03, (0.4 * long).min(0.09));
            // The last of the air.
            if quiet(after) {
                f.breath = 0.1 * near(left, 0.09);
            }
        }
        Kind::Glide => {
            let mut deep = match what {
                Phoneme::R => 0.72,
                Phoneme::LX => 0.8,
                _ => 0.62,
            };
            if !quiet(before) && !quiet(after) && before.is_some_and(|b| rings(b.what)) {
                deep += 0.1;
            }
            let t = into.min(left);
            f.voice = (1.0 + (deep - 1.0) * ramp(t, 0.03).max(0.35)) * swell(0.03, 0.07);
            if unvoiced(before) && before.is_some_and(|b| b.what.kind() != Kind::Fricative) {
                // "play", "try": the breath of the stop is in the glide.
                let x = near(into, 0.045);
                f.breath = 0.35 * x;
                f.voice *= 1.0 - x;
            }
            if what == Phoneme::WH {
                f.breath = 0.4;
                f.voice *= 0.2;
            }
        }
        Kind::Nasal => {
            f.voice = 0.496 * swell(0.03, 0.07);
            f.nose = 1.0;
            f.dull = 0.1;
        }
        Kind::Tap => {
            let x = into.min(left);
            match what {
                Phoneme::RR | Phoneme::RU => {
                    // The tongue shuts it twenty-five times a second.
                    let beat = (into * 25.0).fract();
                    let shut = near((beat - 0.35).abs(), 0.25);
                    f.voice = (0.8 - 0.65 * shut) * swell(0.02, 0.05);
                    f.dull = 0.5 * shut;
                }
                _ => {
                    f.voice = 1.0 - 0.75 * ramp(x, 0.01);
                    f.dull = 0.5 * ramp(x, 0.01);
                }
            }
        }
        Kind::Stop | Kind::Affricate => {
            let release = release(now, now.at);
            let opened = release - left;
            let voiced = what.is_voiced();
            if opened < 0.0 {
                if voiced && what != Phoneme::Q {
                    // What comes through the cheeks, dying as they fill.
                    let start = if quiet(before) { 0.1 } else { 0.35 };
                    f.voice = start * (1.0 - 0.5 * ramp(into, 0.08));
                    f.dull = 1.0;
                    f.f[0] = 200.0;
                    f.b[0] = 80.0;
                }
            } else if what != Phoneme::Q {
                let vowel = after.filter(|o| rings(o.what));
                let f2 = vowel.map_or(1500.0, |o| formants(o.what).0[1]);
                f.noise = hiss(what, f2);
                if kind == Kind::Affricate {
                    f.hiss = hissing(what) * ramp(opened, 0.006) * ramp(left, 0.02);
                    if voiced {
                        f.voice = 0.25;
                        f.dull = 0.7;
                    }
                } else {
                    // The burst, and then the breath.
                    let burst = match what.sound().place {
                        Place::Lips => 0.55,
                        Place::Velum | Place::Uvula | Place::Palate => 0.69,
                        _ => 0.496,
                    } * if voiced { 0.938 } else { 1.0 };
                    let gone = if vowel.is_some() { 0.012 } else { 0.02 };
                    f.hiss = burst * near(opened - 0.003, gone + 0.008);
                    if !voiced {
                        let on = ramp(opened - 0.006, 0.01);
                        f.breath = 0.42
                            * on
                            * if vowel.is_some() {
                                1.0
                            } else {
                                ramp(left, 0.03) * 0.5
                            };
                        f.b[0] = 250.0;
                        // What is left of the hiss at the same place.
                        f.hiss = f.hiss.max(0.12 * on * near(opened, 0.06));
                    } else {
                        f.voice = 0.4;
                        f.dull = 0.6;
                    }
                }
            }
        }
        Kind::Fricative if what.sound().place == Place::Glottis => {
            f.breath = 0.5 * ramp(into, 0.03) * if quiet(after) { ramp(left, 0.05) } else { 1.0 };
            f.b[0] = 200.0;
            if what.is_voiced() || before.is_some_and(|b| rings(b.what)) {
                f.voice = if what.is_voiced() {
                    0.5
                } else {
                    0.5 * near(into, 0.03)
                };
                f.dull = 0.3;
            }
        }
        Kind::Fricative => {
            let vowel = after.or(before).filter(|o| rings(o.what));
            let f2 = vowel.map_or(1500.0, |o| formants(o.what).0[1]);
            f.noise = hiss(what, f2);
            let soft = if p.stress == Stress::None && !p.is_start_of(Phone::SYLLABLE) {
                0.85
            } else {
                1.0
            };
            f.hiss = hissing(what) * soft * ramp(into, 0.025).min(ramp(left, 0.022)).max(0.1);
            if what.is_voiced() {
                let on = if quiet(before) { ramp(into, 0.03) } else { 1.0 };
                let off = if quiet(after) { ramp(left, 0.06) } else { 1.0 };
                f.voice = 0.36 * on * off;
                f.dull = 0.44;
                f.f[0] = f.f[0].min(280.0);
            }
        }
    }

    // --- the nose ------------------------------------------------------------
    if what.is_vowel() {
        let nasal = |o: Option<&Phone>| o.is_some_and(|o| o.what.kind() == Kind::Nasal);
        if what.is_nasal_vowel() {
            f.nose = 0.8;
        }
        if nasal(before) {
            f.nose = f.nose.max(0.5 * near(into, 0.06));
        }
        if nasal(after) {
            f.nose = f.nose.max(0.48 * near(left, 0.1));
        }
    }
    // An "r" draws the vowel beside it down with it already in its bandwidths;
    // an open mouth is for singing high.
    if now.body.open != 0.0 && rings(what) {
        f.f[0] *= 2f32.powf(now.body.open / 12.0);
    }
    f.lips = lips(what, &f);
    f
}

/// How open the lips look.
fn lips(p: Phoneme, f: &Frame) -> f32 {
    let round = (1.0 - (f.f[1] - 700.0) / 1200.0).clamp(0.0, 1.0);
    match (p.kind(), p.sound().place) {
        (Kind::Pause, _) => 0.08,
        (_, Place::Lips) if !rings(p) => 0.0,
        (_, Place::LipTeeth) => 0.1,
        _ => (((f.f[0] - 220.0) / 520.0).clamp(0.12, 1.0)) * (1.0 - 0.35 * round),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_speech::{say, voice::OWN, Body, Line};

    pub fn at(line: &Line, at: usize, into: f32) -> Frame {
        let p = &line.phones[at];
        frame(&Now {
            phones: &line.phones,
            melody: &line.melody,
            key: 0,
            at,
            into,
            left: p.long - into,
            hz: [100.0; 2],
            loud: [1.0; 2],
            joined: false,
            free: true,
            body: Body::default(),
            own: &[0.0; OWN],
        })
    }

    #[test]
    fn nothing_jumps_where_two_sounds_meet_but_where_the_mouth_does() {
        // All through vowels and glides the resonances run on from one sound to
        // the next.
        let line = say("we all owe you a yellow wheel");
        for k in 0..line.phones.len() - 1 {
            let (a, b) = (line.phones[k], line.phones[k + 1]);
            if !rings(a.what) || !rings(b.what) {
                continue;
            }
            let (x, y) = (at(&line, k, a.long - 1e-4), at(&line, k + 1, 0.0));
            for n in 0..3 {
                let off = (x.f[n] / y.f[n]).log2().abs();
                assert!(
                    off < 0.22,
                    "{:?} {:?} F{}: {} {}",
                    a.what,
                    b.what,
                    n + 1,
                    x.f[n],
                    y.f[n]
                );
            }
        }
    }

    #[test]
    fn a_stop_is_shut_and_then_bursts() {
        let line = say("[AA1 T AA1]");
        let t = line.phones[1].long;
        assert!(at(&line, 1, 0.3 * t).is_silent());
        let end = at(&line, 1, t - 0.02);
        assert!(end.breath > 0.1 || end.hiss > 0.1);
        // And one with a voice in it is not quite silent.
        let line = say("[AA1 D AA1]");
        let f = at(&line, 1, 0.3 * line.phones[1].long);
        assert!(f.voice > 0.1 && f.dull == 1.0);
    }

    #[test]
    fn every_sound_beside_every_other_is_within_what_a_throat_can_do() {
        for a in Phoneme::all() {
            for b in Phoneme::all() {
                let line = Line {
                    phones: [a, b, a].map(Phone::new).to_vec(),
                    ..Line::default()
                };
                for k in 0..3 {
                    for x in [0.0, 0.3, 0.7, 1.0] {
                        let f = at(&line, k, x * line.phones[k].long);
                        assert!((150.0..1000.0).contains(&f.f[0]), "{a:?}{b:?} {:?}", f.f);
                        assert!((500.0..3000.0).contains(&f.f[1]), "{a:?}{b:?} {:?}", f.f);
                        assert!((1200.0..3600.0).contains(&f.f[2]), "{a:?}{b:?} {:?}", f.f);
                        assert!((0.0..=1.2).contains(&f.voice) && (0.0..=1.0).contains(&f.hiss));
                    }
                }
            }
        }
    }
}
