//! **From a mouth in a book to somebody's own**: what [`mouth`](super::super::mouth)
//! says of a sound is for a man of average size who is not in a hurry. Here it
//! becomes one person's throat, at the pitch they are singing, with the folds
//! used the way they use them.
//!
//! * A woman's throat is not a man's at another speed: the open vowels go
//!   further than the shut ones and the front ones further than the back ones
//!   (G. Fant, "Non-uniform vowel normalization", STL-QPSR 2-3, 1975; the sizes
//!   against G. E. Peterson and H. L. Barney 1952 and J. Hillenbrand and others,
//!   JASA 97, 1995).
//! * How wide a resonance is follows from what is lost in the walls, in the air
//!   and at the lips (G. Fant, "The vocal tract in your pocket calculator",
//!   STL-QPSR 2-3, 1985).
//! * When a note is higher than the lowest resonance of its vowel, the mouth is
//!   opened until it no longer is (E. Joliveau, J. Smith and J. Wolfe, "Tuning
//!   of vocal tract resonance by sopranos", Nature 427, 2004).
//! * The third, fourth and fifth resonance drawn together are the ring that
//!   carries one voice over an orchestra (J. Sundberg, "Articulatory
//!   interpretation of the singing formant", JASA 55, 1974).
//! * Beside a consonant without voice the folds are already on their way apart,
//!   and at the end of a breath they never quite shut.

use applause_speech::{Body, Kind, Now, Phone, Phoneme};

use super::super::heard;
use super::person::Person;
use super::tract::{Pair, Shape, SIDES, TUBES};
use super::tune::Sung;
use super::way::{Part, Register, Way};
use super::Pose;

/// The folds at one moment.
#[derive(Clone, Copy, Debug, Default)]
pub struct Quality {
    /// See [`folds`](super::folds).
    pub rd: f32,
    /// How much breath goes with the voice.
    pub breath: f32,
    /// How much louder than usual it is.
    pub loud: f32,
    pub bright: f32,
    /// How much of a creak it is.
    pub creak: f32,
}

/// 0 below 0, 1 over 1, and round at both ends.
#[inline]
pub fn round(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// How the folds are used for a note of `semis`.
pub fn quality(p: &Pose, me: &Person, way: &Way, body: &Body, semis: f32) -> Quality {
    let thin = me.kind.thin;
    let mut rd = 0.82 + 0.3 * thin + me.soft;
    let (mut breath, mut bright) = (me.breath + 0.6 * body.breath, 0.0);
    rd += 0.8 * body.breath + if body.press > 0.0 { -0.42 } else { 0.9 } * body.press.abs();
    bright += 0.1 * body.press + 0.05 * me.habits.bright;
    // Which way it is sung.
    let light = |x: f32| (x * (1.15 - 0.45 * thin), 0.07 * x, -0.04 * x);
    let part = match way.line(me.part) {
        Part::High(_) => Register::Falsetto,
        _ => way.register,
    };
    let (a, b, c) = match part {
        Register::Chest => (-0.05, 0.0, 0.03),
        Register::Mix => (0.2, 0.01, 0.0),
        Register::Falsetto => light(1.0),
        Register::Belt => (-0.42, -0.02, 0.2),
        Register::Any => {
            let x = round((semis - me.kind.turns) / 7.0);
            light(0.75 * x)
        }
    };
    rd += a;
    breath += b;
    bright += c;
    // Louder is brighter.
    let effort = p.gain - 0.85;
    rd -= 0.35 * effort;
    bright += 0.12 * effort;
    // Nobody sings hard into a microphone at their lips.
    rd += 0.2 * way.close;
    breath += 0.03 * way.close;
    // Towards a consonant without voice, and out of breath.
    rd += 1.2 * p.soft;
    breath += 0.06 * p.soft;
    if way.shout > 0.0 {
        rd -= 0.45 * way.shout;
        bright += 0.18 * way.shout;
    }
    // Children and the old are breathier.
    let child = round((16.0 - me.kind.age) / 8.0);
    let old = round((me.kind.age - 55.0) / 35.0);
    rd += 0.25 * child + 0.15 * old;
    breath += 0.05 * child + 0.09 * old;
    // The last of a sentence that falls.
    let creak = match p.sings {
        true => 0.0,
        false => way.fry * round(1.0 - p.last / 0.22) * round((p.speaks + 1.5 - semis) / 3.0),
    };
    rd -= 0.5 * creak;
    let rd = rd.clamp(super::folds::LEAST, super::folds::MOST);
    // More puffs in a second are more sound. Who sings makes up for most of it.
    let even = match p.sings {
        true => 3.2 * ((53.0 + 7.0 * thin - semis) / 12.0).clamp(-3.0, 2.0),
        false => 0.0,
    };
    Quality {
        rd,
        breath: breath.max(0.0) * (1.0 - 0.7 * creak),
        // What shuts more softly is softer.
        loud: (1.22 - 0.24 * rd).clamp(0.45, 1.2) * (1.0 - 0.25 * creak) * crate::db_to_lin(even),
        bright,
        creak,
    }
}

/// One person's throat.
pub fn shape(
    p: &Pose,
    me: &Person,
    way: &Way,
    body: &Body,
    hz: f32,
    q: &Quality,
    sung: &Sung,
) -> Shape {
    let f = &p.frame;
    let size = (me.size * body.size).clamp(0.35, 2.6)
        * 2f32.powf(-(way.throat + sung.moved * way.pull.map_or(0.0, |p| p.throat)) / 12.0);
    let up = 1.0 / size;
    let l = up.ln();
    let own = |k: usize| me.own[k.min(4)];
    // How much of it goes with the length, by where it is.
    let first = up * (l * 0.22 * round((f.f[0] - 300.0) / 400.0)).exp();
    let second = up * (l * (0.18 * round((f.f[1] - 900.0) / 1300.0) - 0.1)).exp();
    let mut at = [0.0; TUBES];
    at[0] = f.f[0] * first * own(0);
    at[1] = f.f[1] * second * own(1);
    at[2] = f.f[2] * up * own(2);
    let ring = if p.sings {
        way.ring * me.kind.ring
    } else {
        0.3 * way.ring * me.kind.ring
    };
    let near = |a: f32, b: f32| a + (b - a) * ring;
    at[2] = near(at[2], at[2] + 0.55 * (2600.0 * up - at[2]));
    for (k, (far, close)) in [
        (3480.0, 2950.0),
        (4450.0, 3420.0),
        (5500.0, 5100.0),
        (6500.0, 6400.0),
        (7500.0, 7500.0),
    ]
    .into_iter()
    .enumerate()
    {
        at[3 + k] = near(far, close) * up * own(3 + k);
    }
    // A note over the lowest resonance opens the mouth.
    let over = way.opens * if p.sings { 1.0 } else { 0.5 };
    let mut opened = 0.0;
    if hz > 0.7 * at[0] {
        let want = 1.08 * hz;
        let soft = 0.12 * hz;
        // The larger of the two, round where they meet.
        let d = at[0] - want;
        let most = 0.5 * (at[0] + want + (d * d + soft * soft).sqrt());
        opened = over * round((hz / at[0] - 0.7) / 0.3);
        at[0] += (most - at[0]) * over;
    }
    at[1] = at[1].max(at[0] + 180.0 * up);
    at[2] = at[2].max(at[1] + 250.0 * up);
    for k in 3..TUBES {
        at[k] = at[k].max(at[k - 1] + 200.0 * up);
    }

    // --- what is lost ----------------------------------------------------
    let man = at.map(|f| f * size);
    let (a, b) = (man[0] / 500.0, man[1] / 500.0);
    let wide = [
        15.0 / (a * a) + 20.0 * a.sqrt() + 5.0 * a * a,
        22.0 + 16.0 * a * a + 12_000.0 / (man[2] - man[1]).max(150.0),
        25.0 * a * a + 4.0 * b * b + 10.0 * man[2] / (man[3] - man[2]).max(250.0),
    ];
    let walls = up * (1.0 + 0.1 * me.kind.thin);
    let leak = 1.0 + 2.2 * q.breath + 1.2 * body.whisper;
    let mut b = [0.0; TUBES];
    for k in 0..3 {
        // The book's own, for what is not a vowel.
        b[k] = wide[k].max(0.72 * f.b[k]) * walls * if k == 0 { leak } else { 1.0 };
    }
    // A mouth as wide open as that lets a lot of it out.
    b[0] = b[0].max(0.17 * hz * opened);
    for (k, (far, close)) in [
        (150.0, 105.0),
        (210.0, 140.0),
        (320.0, 320.0),
        (420.0, 420.0),
        (520.0, 520.0),
    ]
    .into_iter()
    .enumerate()
    {
        b[3 + k] = near(far, close) * walls;
    }

    // --- the nose --------------------------------------------------------
    let nose = 0.75 * f.nose;
    let note = hz;
    let mut sides = [Pair::default(); SIDES];
    for (side, (hz, by, wide)) in sides
        .iter_mut()
        .zip([(270.0, 260.0, 90.0), (1250.0, -150.0, 160.0)])
    {
        // A note that is over the lower one would fall into the hole after it.
        let pole = if by > 0.0 && p.sings {
            (hz * up).max(0.9 * note * nose)
        } else {
            hz * up
        };
        // Shut, it is nothing at all.
        let zero = if nose > 0.01 {
            pole * (1.0 + by / hz * nose)
        } else {
            pole
        };
        *side = Pair { pole, zero, wide };
    }

    let loud = 1.0 - 0.8 * way.soft * if me.lips < 0.5 { 1.0 } else { 0.6 };
    let peaks = heard::peaks(&f.noise, body, 18_000.0);
    Shape {
        f: at,
        b,
        sides,
        hollow: (4700.0 * up, 0.55),
        dull: heard::dull(f) * up.min(1.5),
        bright: q.bright,
        hiss: peaks.map(|(hz, wide, gain)| (hz * (0.5 + 0.5 / me.size), 0.7 * wide, gain * loud)),
        flat: f.noise.flat * 1.6 * loud,
        open: (0.012 + 0.02 * round((man[0] - 300.0) / 400.0)) * (1.0 - 0.4 * me.kind.thin),
    }
}

/// How far the folds are on their way apart, 0 to 1: at either side of silence
/// and beside a sound without voice.
pub fn apart(now: &Now<'_>) -> f32 {
    let what = now.phone().what;
    if !what.is_voiced() {
        return 1.0;
    }
    let beside = |o: Option<&Phone>, t: f32, first: bool| {
        let (long, most) = match o {
            None => (
                if first { 0.07 } else { 0.16 },
                if first { 0.6 } else { 0.9 },
            ),
            Some(o) if o.what.is_pause() => (
                if first { 0.07 } else { 0.16 },
                if first { 0.6 } else { 0.9 },
            ),
            // Shut tight, and not open at all.
            Some(o) if o.what == Phoneme::Q => return 0.0,
            Some(o) if !o.what.is_voiced() => (0.05, 1.0),
            _ => return 0.0,
        };
        most * round(1.0 - t / long)
    };
    let before = if now.joined && now.at == 0 {
        0.0
    } else {
        beside(now.before(), now.into, true)
    };
    before.max(beside(now.after(), now.left, false))
}

/// Semitones the pitch goes by what the mouth is doing: less air goes through
/// the folds while something shuts it in front of them, and they are tightened
/// for a sound without voice.
pub fn dip(now: &Now<'_>) -> f32 {
    let p = now.phone().what;
    let edge = (now.into.min(now.left) / 0.02).clamp(0.0, 1.0);
    match (p.kind(), p.is_voiced()) {
        (Kind::Stop | Kind::Affricate, true) => -0.9 * edge,
        (Kind::Fricative, true) => -0.7 * edge,
        (Kind::Tap, _) => -0.4 * edge,
        (Kind::Nasal, _) => -0.12 * edge,
        (Kind::Stop | Kind::Affricate | Kind::Fricative, false) => 0.45,
        _ => 0.0,
    }
}
