//! **How each drum is made** — one recipe per model, per slot.
//!
//! A recipe sets up the parts of a [`Voice`] and leaves. It speaks in the
//! drum's own units (hertz, seconds to fall 60 dB) and says how far each knob
//! moves it; every knob arrives as `-1..=1` with 0 meaning "as this model is".
//! That is the whole of the relation between a kit and the knobs: a kit is a
//! model and a set of knob offsets, and the user's own offsets are added to it
//! (see [`super::kits`]).
//!
//! Levels here are only relative, part against part. How loud a finished drum
//! is comes from [`super::trims`], which was measured.
//!
//! The models at the end of each list that has them, from "Studio" on, are not
//! made this way: see [`super::acoustic`].

use applause_music::Piece;

use super::parts::*;
use super::voice::Voice;

/// The knobs of one hit, after the kit, the slot and the master are added up.
#[derive(Clone, Copy, Debug)]
pub struct Knobs {
    /// Semitones.
    pub tune: f32,
    /// A factor on every decay.
    pub decay: f32,
    pub tone: f32,
    pub snap: f32,
    pub drive: f32,
    /// The two knobs whose meaning is the slot's own.
    pub x: f32,
    pub y: f32,
    /// Where it is hit, how big it is, and how its other head is tuned: only a
    /// [struck](super::acoustic) drum has these.
    pub strike: f32,
    pub size: f32,
    pub head: f32,
    /// `0..=1`.
    pub velocity: f32,
}

impl Default for Knobs {
    fn default() -> Self {
        Self {
            tune: 0.0,
            decay: 1.0,
            tone: 0.0,
            snap: 0.0,
            drive: 0.0,
            x: 0.0,
            y: 0.0,
            strike: 0.0,
            size: 0.0,
            head: 0.0,
            velocity: 1.0,
        }
    }
}

/// A knob's reach: what it gives at -1, at 0 and at 1, moving by equal ratios.
pub(super) fn span(knob: f32, low: f32, mid: f32, high: f32) -> f32 {
    let k = knob.clamp(-1.0, 1.0);
    mid * if k < 0.0 {
        (low / mid).powf(-k)
    } else {
        (high / mid).powf(k)
    }
}

/// The same moving by equal steps, for something that may be zero.
pub(super) fn line(knob: f32, low: f32, mid: f32, high: f32) -> f32 {
    let k = knob.clamp(-1.0, 1.0);
    mid + if k < 0.0 {
        (mid - low) * k
    } else {
        (high - mid) * k
    }
}

/// A hit being set up.
struct Make<'a> {
    v: &'a mut Voice,
    sr: f32,
    k: Knobs,
    /// The tune knob as a ratio.
    tune: f32,
    /// The decay knob.
    d: f32,
    /// How hard, as a brightness: 1 at full velocity, 0.45 at a whisper.
    hard: f32,
    drive: f32,
    rng: Rng,
}

impl Make<'_> {
    fn fall(&self, secs: f32) -> Env {
        Env::fall((secs * self.d).min(14.0), self.sr)
    }
    /// A decay the knob leaves alone: an attack, a click.
    fn tick(&self, secs: f32) -> Env {
        Env::fall(secs, self.sr)
    }
    fn osc(&mut self, hz: f32, gain: f32, env: Env) -> &mut Osc {
        let osc = Osc::new(hz * self.tune, gain, env, self.sr);
        self.v.add_osc(osc)
    }
    fn band(&mut self, gain: f32, env: Env) -> &mut Band {
        self.v.add_band(Band::new(gain, env))
    }
    fn lp(&self, hz: f32, q: f32) -> Svf {
        Svf::new(Pass::Low, hz, q, self.sr)
    }
    fn bp(&self, hz: f32, q: f32) -> Svf {
        Svf::new(Pass::Band, hz, q, self.sr)
    }
    fn hp(&self, hz: f32, q: f32) -> Svf {
        Svf::new(Pass::High, hz, q, self.sr)
    }
    fn squares(&mut self, hz: &[f32]) {
        self.v.metal = Metal::new(hz, self.tune, self.sr, &mut self.rng);
    }
    /// Modes at `ratios` of `hz`, as `(ratio, gain, seconds)`.
    fn ring(&mut self, hz: f32, gain: f32, modes: &[(f32, f32, f32)]) {
        for &(ratio, g, secs) in modes {
            let at = hz * ratio * self.tune;
            let secs = (secs * self.d).min(14.0);
            self.v.modes.push(at, g * gain, secs, 0.0, self.sr);
        }
    }
    /// The model's own drive, which the drive knob is added to.
    fn distort(&mut self, own: f32) {
        self.drive = own;
    }
    /// The attack knob on a recipe with no stick to turn up: the front of the
    /// sound itself, softened or pushed.
    fn punch(&mut self) {
        self.v.punch(line(self.k.snap, -0.75, 0.0, 1.6), 0.010);
    }
    /// A short burst of filtered noise at the front: a stick, a beater.
    fn stick(&mut self, gain: f32, hz: f32, secs: f32) {
        let f = self.lp(hz, 0.7);
        let env = self.tick(secs);
        self.band(gain, env).through(f);
    }
}

/// Set `v` up to sound `piece` by `model` (1-based: 0 is "ask the kit", and
/// the caller has). `v` must be fresh ([`Voice::OFF`]), and leaves with its
/// peak near 1 at full velocity.
pub fn build(v: &mut Voice, piece: Piece, slot: super::Slot, model: u8, k: Knobs, seed: u32) {
    let trim = crate::db2lin(super::trims::db(piece.gm(), model));
    let sr = v.sr;
    v.hiss = Hiss::new(sr);
    // Noise and squares reach up to Nyquist, wherever that is. At 96 kHz the
    // top octave of them is level and drive that nobody hears.
    v.air = (sr > 60_000.0).then(|| Svf::new(Pass::Low, 19_500.0, 0.75, sr));
    let mut rng = Rng::new(seed);
    v.rng = Rng::new(rng.draw());
    let mut m = Make {
        v,
        sr,
        tune: 2f32.powf(k.tune / 12.0),
        d: k.decay,
        hard: 0.45 + 0.55 * k.velocity,
        drive: 0.0,
        k,
        rng,
    };
    use super::Slot::*;
    match slot {
        Kick | Kick2 => kick(&mut m, model),
        Snare | Snare2 => snare(&mut m, model),
        Rim => rim(&mut m, model),
        Clap => clap(&mut m, model),
        ClosedHat => hat(&mut m, model, false, piece == Piece::HatPedal),
        OpenHat => hat(&mut m, model, true, false),
        LowTom | MidTom | HighTom => tom(&mut m, model, piece),
        Crash | Splash => crash(&mut m, model, piece),
        Ride => ride(&mut m, model, piece),
        Bells => bell(&mut m, model, piece),
        Shakers => shaker(&mut m, model, piece),
        Hands => hand(&mut m, model, piece),
        Latin => latin(&mut m, model, piece),
    }
    // Pushed once a sample, so pushed harder the more samples there are.
    m.v.modes.excite *= 48_000.0 / sr;
    // A recipe with drive of its own was written to reach it at about full
    // scale. One without was not, so it is brought there first; otherwise the
    // drive knob would be mostly a volume knob on the quiet ones.
    let into = if m.drive > 0.0 { 1.0 } else { trim };
    let drive = (m.drive + k.drive).clamp(0.0, 1.0);
    // Fuller is louder; give back what the knob added.
    let less = crate::db2lin(-6.0 * (drive - m.drive).max(0.0));
    v.distort(drive, into);
    v.level = trim / into * less;
}

// ---------------------------------------------------------------------------
// Kicks. `x` is how far the pitch falls, `y` how long it takes to.
// ---------------------------------------------------------------------------

pub const KICKS: &[&str] = &[
    "Kit", "808", "909", "FM", "Sub", "Hardcore", "Acoustic", "Lo-Fi", "Techno", "Electro",
    "8-Bit", "Studio", "Big", "Jazz", "Dry",
];

fn kick(m: &mut Make, model: u8) {
    let (sr, k) = (m.sr, m.k);
    let deep = line(k.x, 0.0, 1.0, 2.5);
    let slow = span(k.y, 0.35, 1.0, 3.0);
    let click = line(k.snap, 0.0, 1.0, 3.0) * m.hard;
    match model {
        // A resonator struck by a pulse: a long sine, a little high for its
        // first cycle because the pulse is still pushing it, and what is left
        // of the pulse after the tone knob's low-pass.
        1 => {
            let env = m.fall(1.15);
            m.osc(49.0, 1.0, env)
                .sweep(1.5 * deep, 0.0055 * slow, sr)
                .sweep(0.07 * deep, 0.07 * slow, sr);
            let env = m.tick(0.006);
            let tone = span(k.tone, 500.0, 1_600.0, 7_000.0);
            m.osc(tone * 0.35, 0.28 * click, env).sweep(2.0, 0.0012, sr);
            // And a little of the octave above, which is what a small speaker
            // hears of it.
            let env = m.fall(0.6);
            m.osc(98.0, line(k.tone, 0.0, 0.03, 0.22), env)
                .sweep(1.5 * deep, 0.0055 * slow, sr);
            m.distort(0.06);
        }
        // A triangle worn down to nearly a sine, swept hard, with its own
        // click: a burst of noise and a pulse through a low-pass.
        2 => {
            let env = m.fall(0.48).hold(0.012, sr);
            m.osc(51.0, 0.85, env)
                .sweep(3.6 * deep, 0.010 * slow, sr)
                .sweep(0.55 * deep, 0.045 * slow, sr);
            let env = m.fall(0.30);
            let third = line(k.tone, 0.0, 0.16, 0.45);
            m.osc(51.0, third, env)
                .wave(Wave::Triangle)
                .sweep(3.6 * deep, 0.010 * slow, sr)
                .sweep(0.55 * deep, 0.045 * slow, sr);
            m.stick(
                0.45 * click,
                span(k.tone, 1_200.0, 4_200.0, 12_000.0),
                0.012,
            );
            m.distort(0.18);
        }
        // A sine bent by another that fades before it does: hollow, then pure.
        3 => {
            let env = m.fall(0.50);
            let index = span(k.tone, 0.7, 3.2, 9.0) * m.hard;
            let ratio = [1.0, 1.41, 2.76][(line(k.snap, 0.0, 1.0, 2.0) + 0.5) as usize];
            m.osc(50.0, 1.0, env)
                .fm(ratio, index, 0.035 * slow, 0.04, sr)
                .sweep(1.8 * deep, 0.016 * slow, sr);
            m.stick(0.12 * click, 5_000.0, 0.004);
            m.distort(0.05);
        }
        // As little as a kick can be: a low sine that barely moves.
        4 => {
            let env = m.fall(1.7).rise(span(k.snap, 0.012, 0.003, 0.0004), sr);
            m.osc(41.0, 1.0, env).sweep(0.9 * deep, 0.022 * slow, sr);
            let env = m.fall(0.9);
            m.osc(82.0, line(k.tone, 0.0, 0.10, 0.5), env)
                .sweep(0.9 * deep, 0.022 * slow, sr);
            m.distort(0.12);
        }
        // The same machine as the 909, through a wall: clipped until the sine
        // is square, swept far enough to bark.
        5 => {
            let env = m.fall(0.75).hold(0.03, sr);
            m.osc(54.0, 1.0, env)
                .sweep(5.0 * deep, 0.013 * slow, sr)
                .sweep(1.2 * deep, 0.060 * slow, sr);
            m.stick(0.8 * click, 6_000.0, 0.018);
            m.distort(0.80);
            let f = m.lp(span(k.tone, 900.0, 4_200.0, 14_000.0), 0.9);
            m.v.through(f);
        }
        // A skin and a shell: the modes of a drum head, a soft beater that
        // does not excite the high ones, and the slap of it landing.
        6 => {
            let soft = span(k.tone, 0.35, 1.0, 2.6) * m.hard;
            m.ring(
                57.0,
                1.0,
                &[
                    (1.0, 0.85, 0.42),
                    (1.59, 0.34 * soft, 0.20),
                    (2.14, 0.20 * soft, 0.13),
                ],
            );
            m.ring(
                57.0,
                0.16 * soft,
                &[
                    (2.65, 1.0, 0.10),
                    (3.16, 0.8, 0.09),
                    (4.9, 0.6, 0.06),
                    (7.2, 0.5, 0.04),
                ],
            );
            m.v.modes.glide(0.35 * deep * m.hard, 0.016 * slow, sr);
            let f = m.bp(span(k.tone, 1_700.0, 3_100.0, 5_200.0), 0.9);
            let env = m.tick(0.022);
            m.band(0.75 * click, env).through(f);
            let f = m.bp(160.0, 0.8);
            let env = m.fall(0.11);
            m.band(0.55, env).through(f);
            m.distort(0.10);
        }
        // A kick somebody sampled at 10 kHz, from tape.
        7 => {
            let env = m.fall(0.30).hold(0.01, sr);
            m.osc(68.0, 0.8, env)
                .wave(Wave::Triangle)
                .sweep(2.0 * deep, 0.011 * slow, sr)
                .sweep(0.25 * deep, 0.05 * slow, sr);
            m.stick(0.45 * click, 3_000.0, 0.035);
            let f = m.bp(1_100.0, 0.5);
            let env = m.fall(0.22);
            m.band(0.28, env).through(f);
            m.distort(0.34);
            m.v.crush(span(k.tone, 3_500.0, 8_000.0, 20_000.0), 5.5);
            let f = m.lp(span(k.tone, 1_500.0, 4_600.0, 12_000.0), 0.7);
            m.v.through(f);
            let f = m.hp(62.0, 0.8);
            m.v.through(f);
        }
        // Short and hard, with a rumble that comes up behind it: the room a
        // techno kick brings along.
        8 => {
            let env = m.fall(0.26).hold(0.018, sr);
            m.osc(47.0, 1.0, env)
                .sweep(6.5 * deep, 0.011 * slow, sr)
                .sweep(0.8 * deep, 0.030 * slow, sr);
            let f = m.lp(span(k.tone, 55.0, 110.0, 260.0), 1.6);
            let g = m.lp(400.0, 0.7);
            let env = m.fall(0.75).rise(0.09, sr);
            m.band(1.5, env).through(f).through(g);
            m.stick(0.5 * click, 9_000.0, 0.006);
            m.distort(0.34);
        }
        // Dry and quick, more knock than boom.
        9 => {
            let env = m.fall(0.17);
            m.osc(63.0, 0.8, env)
                .wave(Wave::Triangle)
                .sweep(1.9 * deep, 0.009 * slow, sr);
            let env = m.fall(0.06);
            let knock = line(k.tone, 0.0, 0.35, 0.9);
            m.osc(178.0, knock, env).sweep(0.6 * deep, 0.006 * slow, sr);
            m.stick(0.30 * click, 5_500.0, 0.005);
            m.distort(0.12);
        }
        // One triangle channel, falling.
        _ => {
            let env = m.fall(0.24).hold(0.03, sr);
            m.osc(52.0, 0.9, env)
                .wave(Wave::Steps)
                .sweep(5.0 * deep, 0.022 * slow, sr);
            m.v.hiss
                .held(span(k.tone, 4_000.0, 11_000.0, 30_000.0), true, sr);
            let env = m.tick(0.02);
            m.band(0.55 * click, env);
        }
    }
}

// ---------------------------------------------------------------------------
// Snares. `x` is how much of the wires is heard, `y` how long they rattle.
// ---------------------------------------------------------------------------

pub const SNARES: &[&str] = &[
    "Kit",
    "808",
    "909",
    "Acoustic",
    "FM",
    "Noise",
    "Tight",
    "Gated",
    "Brush",
    "Metal",
    "8-Bit",
    "Studio",
    "Big",
    "Jazz",
    "Dry",
    "Rimshot",
    "Brush Tap",
    "Brush Swirl",
];

fn snare(m: &mut Make, model: u8) {
    let (sr, k) = (m.sr, m.k);
    let wires = line(k.x, 0.0, 1.0, 2.4) * (0.5 + 0.5 * m.hard);
    let rattle = span(k.y, 0.3, 1.0, 3.0);
    let snap = line(k.snap, 0.0, 1.0, 2.6) * m.hard;
    match model {
        // Two resonators and high-passed noise; tone leans from one resonator
        // to the other.
        1 => {
            let low = line(k.tone, 1.2, 0.75, 0.3);
            let env = m.fall(0.16);
            m.osc(178.0, 0.75 * low, env).sweep(0.5 * snap, 0.004, sr);
            let env = m.fall(0.10);
            m.osc(331.0, 0.75 * (1.35 - low), env)
                .sweep(0.4 * snap, 0.003, sr);
            let f = m.hp(1_150.0, 0.8);
            let g = m.lp(span(k.tone, 5_500.0, 9_000.0, 16_000.0), 0.7);
            let env = m.fall(0.24 * rattle);
            m.band(0.62 * wires, env).through(f).through(g);
            m.distort(0.04);
        }
        // Two triangles that start sharp, and two noises: one bright and
        // short for the crack, one low-passed for the body of the rattle.
        2 => {
            let env = m.fall(0.15);
            m.osc(186.0, 0.62, env)
                .wave(Wave::Triangle)
                .sweep(1.1 * snap, 0.008, sr);
            let env = m.fall(0.11);
            m.osc(294.0, 0.42, env)
                .wave(Wave::Triangle)
                .sweep(0.8 * snap, 0.008, sr);
            let f = m.lp(span(k.tone, 3_000.0, 7_000.0, 14_000.0), 0.7);
            let env = m.fall(0.30 * rattle);
            m.band(0.50 * wires, env).through(f);
            let f = m.hp(span(k.tone, 1_500.0, 2_800.0, 5_000.0), 0.8);
            let env = m.fall(0.17 * rattle);
            m.band(0.60 * wires, env).through(f);
            m.distort(0.14);
        }
        // A head, a shell, a stick, and wires that start a moment late and
        // ring on after the head has stopped.
        3 => {
            let bright = span(k.tone, 0.4, 1.0, 2.4) * m.hard;
            m.ring(
                184.0,
                0.55,
                &[
                    (1.0, 1.0, 0.20),
                    (1.59, 0.60 * bright, 0.15),
                    (1.95, 0.35, 0.17),
                    (2.14, 0.42 * bright, 0.11),
                    (2.65, 0.30 * bright, 0.09),
                    (2.92, 0.28 * bright, 0.08),
                    (3.60, 0.20 * bright, 0.07),
                    (4.75, 0.14 * bright, 0.05),
                ],
            );
            m.v.modes.glide(0.10 * m.hard, 0.020, sr);
            let f = m.bp(span(k.tone, 3_300.0, 4_900.0, 7_200.0), 0.45);
            let g = m.hp(1_100.0, 0.7);
            let env = m
                .fall(0.15 * rattle)
                .tail(0.28, 0.34 * rattle * m.d, sr)
                .rise(0.0015, sr);
            m.band(0.95 * wires, env).through(f).through(g);
            m.stick(0.55 * snap, span(k.tone, 5_000.0, 9_000.0, 15_000.0), 0.007);
            m.distort(0.10);
        }
        // Two operators at a ratio no drum has.
        4 => {
            let env = m.fall(0.20);
            let index = span(k.tone, 0.8, 3.0, 8.0) * m.hard;
            m.osc(196.0, 0.7, env)
                .fm(2.76, index, 0.045, 0.1, sr)
                .sweep(0.8 * snap, 0.007, sr);
            let env = m.fall(0.13 * rattle);
            m.osc(1_730.0, 0.34 * wires, env)
                .fm(1.618, index * 2.0, 0.05, 0.5, sr);
            let f = m.hp(3_000.0, 0.7);
            let env = m.fall(0.15 * rattle);
            m.band(0.35 * wires, env).through(f);
            m.distort(0.06);
        }
        // Hardly a drum at all: a band of noise with a thump under it.
        5 => {
            let env = m.fall(0.05);
            m.osc(210.0, 0.30 * snap, env).sweep(0.6, 0.006, sr);
            let f = m.bp(span(k.tone, 1_100.0, 2_300.0, 5_000.0), 0.75);
            let g = m.hp(500.0, 0.7);
            let env = m.fall(0.19 * rattle);
            m.band(1.2 * wires.max(0.15), env).through(f).through(g);
            m.distort(0.05);
        }
        // High, hard and gone: a cranked head and a layer of clap on top.
        6 => {
            let bright = span(k.tone, 0.5, 1.0, 2.0);
            m.ring(
                318.0,
                0.6,
                &[
                    (1.0, 1.0, 0.10),
                    (1.72, 0.6 * bright, 0.07),
                    (2.95, 0.4 * bright, 0.045),
                    (5.1, 0.3 * bright, 0.03),
                ],
            );
            m.v.modes.glide(0.25 * snap.min(2.0), 0.005, sr);
            let f = m.hp(span(k.tone, 1_800.0, 3_400.0, 6_000.0), 1.1);
            let env = m.fall(0.13 * rattle);
            m.band(0.75 * wires, env).through(f);
            let f = m.bp(1_900.0, 1.4);
            let env = m.fall(0.07);
            let k = fall(0.012, sr);
            let every = (0.009 * sr) as u32;
            m.band(0.7 * snap, env).through(f).grain(Grain::Bursts {
                left: 2,
                every,
                at: 0,
                level: 1.0,
                k,
            });
            m.distort(0.16);
        }
        // The eighties: a big hit into a big room, and a gate slammed on it.
        7 => {
            let env = m.fall(0.24);
            m.osc(164.0, 0.75, env)
                .wave(Wave::Triangle)
                .sweep(0.9 * snap, 0.016, sr);
            let f = m.lp(span(k.tone, 3_000.0, 6_500.0, 13_000.0), 0.7);
            let env = m.fall(0.10);
            m.band(0.55 * snap, env).through(f);
            let f = m.bp(span(k.tone, 1_300.0, 2_100.0, 3_600.0), 0.35);
            let held = (0.17 * m.d * rattle).min(1.2);
            let env = m.tick(0.06).hold(held, sr);
            m.band(0.60 * wires, env).through(f);
            m.distort(0.22);
        }
        // Wire across a head: a slow swish, hardly any drum.
        8 => {
            let f = m.bp(span(k.tone, 1_600.0, 2_900.0, 5_200.0), 0.5);
            let g = m.hp(700.0, 0.7);
            let env = m
                .fall(0.34 * rattle)
                .rise(span(k.snap, 0.06, 0.020, 0.002), sr);
            m.band(0.9 * wires, env).through(f).through(g);
            m.ring(
                171.0,
                0.14 * m.hard,
                &[(1.0, 1.0, 0.16), (1.59, 0.5, 0.10), (2.3, 0.3, 0.07)],
            );
            let beads = Grain::Beads {
                odds: 900.0 / sr,
                level: 0.0,
                k: fall(0.006, sr),
            };
            let f = m.hp(4_200.0, 0.7);
            let env = m.fall(0.22 * rattle);
            m.band(0.5 * wires, env).through(f).grain(beads);
        }
        // Sheet steel.
        9 => {
            m.squares(&[331.0, 487.0, 613.0, 927.0, 1_319.0, 1_741.0]);
            let env = m.fall(0.09);
            m.osc(174.0, 0.7, env).sweep(1.4 * snap, 0.009, sr);
            let f = m.bp(span(k.tone, 1_400.0, 2_600.0, 5_200.0), 0.6);
            let env = m.fall(0.24 * rattle);
            m.band(1.0 * wires, env).through(f).metal(0.65);
            let f = m.hp(5_000.0, 0.7);
            let env = m.fall(0.07);
            m.band(0.5 * snap, env).through(f);
            m.distort(0.32);
        }
        // The noise channel, with a blip of pulse on the front.
        _ => {
            m.v.hiss
                .held(span(k.tone, 5_000.0, 14_000.0, 40_000.0), true, sr);
            let env = m.fall(0.16 * rattle);
            m.band(0.8 * wires.max(0.2), env);
            let env = m.tick(0.05);
            m.osc(240.0, 0.35 * snap, env)
                .wave(Wave::Square)
                .sweep(1.0, 0.012, sr);
        }
    }
}

// ---------------------------------------------------------------------------
// Rim. `x` is the body under the click.
// ---------------------------------------------------------------------------

pub const RIMS: &[&str] = &["Kit", "808", "909", "Cross Stick", "FM", "8-Bit", "Studio"];

fn rim(m: &mut Make, model: u8) {
    let (sr, k) = (m.sr, m.k);
    let body = line(k.x, 0.0, 1.0, 2.5);
    let bright = span(k.tone, 0.45, 1.0, 2.2) * m.hard;
    let snap = line(k.snap, 0.0, 1.0, 2.5) * m.hard;
    match model {
        1 => {
            let env = m.fall(0.032);
            m.osc(1_667.0, 0.7 * bright, env);
            let env = m.fall(0.050);
            m.osc(455.0, 0.6 * body, env);
            m.stick(0.3 * snap, 8_000.0, 0.003);
            m.distort(0.45);
            let f = m.hp(380.0, 0.7);
            m.v.through(f);
        }
        2 => {
            for (hz, g, t) in [
                (222.0, 0.5 * body, 0.05),
                (498.0, 0.7, 0.035),
                (1_005.0, 0.6 * bright, 0.028),
            ] {
                let env = m.fall(t);
                m.osc(hz, g, env).wave(Wave::Triangle);
            }
            m.stick(0.5 * snap, 11_000.0, 0.004);
            m.distort(0.60);
            let f = m.hp(260.0, 0.7);
            m.v.through(f);
        }
        // The shoulder of a stick laid across the head and knocked on the rim.
        3 => {
            m.ring(
                412.0,
                0.5,
                &[
                    (1.0, 0.8, 0.060),
                    (2.61, 1.0 * bright, 0.050),
                    (4.15, 0.75 * bright, 0.036),
                    (6.30, 0.5 * bright, 0.024),
                    (9.10, 0.3 * bright, 0.015),
                ],
            );
            m.ring(188.0, 0.35 * body, &[(1.0, 1.0, 0.10), (1.62, 0.6, 0.07)]);
            m.stick(0.45 * snap, 9_000.0, 0.005);
        }
        4 => {
            let index = span(k.tone, 0.8, 2.6, 7.0) * m.hard;
            let env = m.fall(0.055);
            m.osc(820.0, 0.8, env).fm(1.73, index, 0.008, 0.1, sr);
            let env = m.fall(0.06);
            m.osc(310.0, 0.4 * body, env);
            m.stick(0.25 * snap, 9_000.0, 0.003);
        }
        _ => {
            let env = m.fall(0.045);
            m.osc(930.0, 0.5 * bright.min(1.5), env)
                .wave(Wave::Square)
                .sweep(0.5, 0.003, sr);
            let env = m.fall(0.05);
            m.osc(233.0, 0.4 * body, env).wave(Wave::Steps);
            m.v.hiss.held(16_000.0, true, sr);
            let env = m.tick(0.012);
            m.band(0.4 * snap, env);
        }
    }
}

// ---------------------------------------------------------------------------
// Clap. `x` is how far apart the hands are, `y` the room they are in.
// ---------------------------------------------------------------------------

pub const CLAPS: &[&str] = &["Kit", "808", "909", "Hands", "Snap", "Gated", "8-Bit"];

fn clap(m: &mut Make, model: u8) {
    let (sr, k) = (m.sr, m.k);
    let apart = span(k.x, 0.35, 1.0, 2.6);
    let room = line(k.y, 0.0, 1.0, 2.5);
    let snap = span(k.snap, 2.2, 1.0, 0.45);
    let bursts = |left: u32, secs: f32, ring: f32| Grain::Bursts {
        left,
        every: ((secs * apart * sr) as u32).max(8),
        at: 0,
        level: 1.0,
        k: fall(ring * snap, sr),
    };
    match model {
        // One band of noise: three quick bursts, then one that is let ring.
        1 => {
            let hz = span(k.tone, 650.0, 1_050.0, 1_900.0) * m.tune;
            let (f, g) = (m.bp(hz, 1.5), m.hp(500.0, 0.7));
            let env = m.fall(0.045 * snap);
            m.band(1.5, env)
                .through(f)
                .through(g)
                .grain(bursts(3, 0.0105, 0.022));
            let (f, g) = (m.bp(hz * 1.05, 1.1), m.hp(600.0, 0.7));
            let env = m.fall(0.24).rise(0.03 * apart, sr);
            m.band(0.48 * room, env).through(f).through(g);
            m.distort(0.10);
        }
        // Brighter, one more hand, less room.
        2 => {
            let hz = span(k.tone, 900.0, 1_450.0, 2_600.0) * m.tune;
            let (f, g) = (m.bp(hz, 0.95), m.hp(800.0, 0.8));
            let env = m.fall(0.06 * snap);
            m.band(1.2, env)
                .through(f)
                .through(g)
                .grain(bursts(4, 0.0090, 0.016));
            let f = m.hp(hz * 2.2, 0.7);
            let env = m.fall(0.05 * snap);
            m.band(0.35, env).through(f).grain(bursts(4, 0.0090, 0.010));
            let f = m.bp(hz * 1.2, 0.8);
            let env = m.fall(0.17).rise(0.035 * apart, sr);
            m.band(0.45 * room, env).through(f);
            m.distort(0.16);
        }
        // Three people, who are not together and do not sound alike.
        3 => {
            let tone = span(k.tone, 0.65, 1.0, 1.7) * m.tune;
            for (i, (hz, q)) in [(920.0, 1.9), (1_370.0, 1.6), (2_150.0, 1.4)]
                .into_iter()
                .enumerate()
            {
                let late = 0.004 + 0.011 * i as f32 + 0.006 * m.rng.unit();
                let who = 0.94 + 0.12 * m.rng.unit();
                let f = m.bp(hz * tone * who, q);
                let g = m.hp(450.0, 0.7);
                let env = m.fall(0.075 * snap).tail(0.12 * room, 0.28 * m.d, sr);
                m.band(1.1 - 0.15 * i as f32, env)
                    .through(f)
                    .through(g)
                    .grain(bursts(1 + (i == 1) as u32, late, 0.020));
            }
        }
        // Fingers, not hands.
        4 => {
            let hz = span(k.tone, 1_500.0, 2_250.0, 3_400.0) * m.tune;
            let (f, g) = (m.bp(hz, 3.2), m.hp(900.0, 0.7));
            let env = m.fall(0.055 * snap);
            m.band(2.4, env)
                .through(f)
                .through(g)
                .grain(bursts(1, 0.013, 0.008));
            let f = m.bp(hz * 1.9, 2.0);
            let env = m.fall(0.03 * snap);
            m.band(0.8, env).through(f).grain(bursts(1, 0.013, 0.005));
            let f = m.bp(hz * 0.8, 0.7);
            let env = m.fall(0.20).rise(0.02, sr);
            m.band(0.34 * room, env).through(f);
        }
        5 => {
            let hz = span(k.tone, 800.0, 1_300.0, 2_400.0) * m.tune;
            let f = m.bp(hz, 0.8);
            let env = m.fall(0.07 * snap);
            m.band(1.2, env).through(f).grain(bursts(3, 0.0115, 0.020));
            let f = m.bp(hz * 1.15, 0.45);
            let held = (0.19 * m.d).min(1.2);
            let env = m.tick(0.06).hold(held, sr);
            m.band(0.62 * room, env).through(f);
            m.distort(0.25);
        }
        _ => {
            m.v.hiss
                .held(span(k.tone, 5_000.0, 11_000.0, 28_000.0) * m.tune, true, sr);
            let env = m.fall(0.09 * snap).tail(0.2 * room.min(2.0), 0.2 * m.d, sr);
            m.band(0.8, env).grain(bursts(2, 0.014, 0.016));
        }
    }
}

// ---------------------------------------------------------------------------
// Hats. `x` is metal against noise. On the closed slot `y` is how long the
// pedal rings; on the open one `y` is the choke, which the machine reads.
// ---------------------------------------------------------------------------

pub const HATS: &[&str] = &[
    "Kit", "808", "606", "909", "CR-78", "Noise", "FM", "Acoustic", "8-Bit", "Studio", "Dark",
];

/// The six oscillators of the two machines that had six.
const SIX_808: [f32; 6] = [205.3, 304.4, 369.6, 522.7, 540.0, 800.0];
const SIX_606: [f32; 6] = [245.0, 306.0, 365.0, 415.0, 437.0, 619.0];
const SIX_909: [f32; 6] = [263.0, 400.0, 421.0, 474.0, 587.0, 845.0];

fn hat(m: &mut Make, model: u8, open: bool, pedal: bool) {
    let (sr, k) = (m.sr, m.k);
    let metal = line(k.x, 0.0, 0.5, 1.0);
    let snap = line(k.snap, 0.0, 1.0, 3.0) * m.hard;
    let tone = span(k.tone, 0.55, 1.0, 1.6) * (0.75 + 0.25 * m.hard);
    // A pedal shuts two cymbals on each other: duller, a little longer.
    let (tone, shut) = match pedal {
        true => (tone * 0.80, span(k.y, 0.5, 1.5, 4.5)),
        false => (tone, 1.0),
    };
    let t = |closed: f32, opened: f32| if open { opened } else { closed * shut };
    // The gain of a share of metal against one of noise.
    let mix = |own: f32| {
        (own + (metal - 0.5) * 2.0 * if metal > 0.5 { 1.0 - own } else { own }).clamp(0.0, 1.0)
    };
    match model {
        1 => {
            m.squares(&SIX_808);
            let (f, g) = (m.bp(8_600.0 * tone, 1.1), m.hp(6_200.0 * tone, 0.9));
            let env = m.fall(t(0.055, 0.42));
            m.band(1.6, env).through(f).through(g).metal(mix(0.92));
            let f = m.hp(8_000.0, 0.7);
            let env = m.tick(0.006);
            m.band(0.25 * snap, env).through(f);
        }
        2 => {
            m.squares(&SIX_606);
            let (f, g) = (m.hp(7_400.0 * tone, 1.6), m.hp(6_000.0 * tone, 0.7));
            let env = m.fall(t(0.038, 0.30));
            m.band(1.2, env).through(f).through(g).metal(mix(0.85));
            let f = m.hp(9_500.0, 0.8);
            let env = m.tick(0.004);
            m.band(0.35 * snap, env).through(f);
        }
        // Cymbals sampled in six bits: fuller, grittier, with a real attack.
        3 => {
            m.squares(&SIX_909);
            let (f, g) = (m.hp(5_200.0 * tone, 0.8), m.lp(13_500.0, 0.7));
            let env = m
                .fall(t(0.085, 0.62))
                .hold(if open { 0.02 } else { 0.004 }, sr);
            m.band(0.75, env).through(f).through(g).metal(mix(0.45));
            let f = m.bp(3_900.0 * tone, 1.2);
            let env = m.fall(t(0.03, 0.12));
            m.band(0.35, env).through(f).metal(mix(0.6));
            let f = m.hp(7_000.0, 0.7);
            let env = m.tick(0.008);
            m.band(0.6 * snap, env).through(f);
            m.v.crush(31_000.0, 6.0);
            let f = m.hp(2_800.0, 0.7);
            m.v.through(f);
        }
        // A tick of tuned noise; this one never pretended to be a cymbal.
        4 => {
            m.squares(&[1_150.0, 1_730.0, 2_590.0]);
            let f = m.bp(6_900.0 * tone, 3.2);
            let g = m.hp(4_500.0, 0.7);
            let env = m.fall(t(0.030, 0.20));
            m.band(1.9, env).through(f).through(g).metal(mix(0.25));
            let f = m.bp(5_000.0, 1.5);
            let env = m.tick(0.004);
            m.band(0.4 * snap, env).through(f);
        }
        5 => {
            m.squares(&SIX_808);
            let (f, g) = (
                m.hp(7_800.0 * tone * m.tune, 0.7),
                m.lp(span(k.x, 8_500.0, 16_000.0, 18_000.0), 0.6),
            );
            let env = m.fall(t(0.05, 0.36));
            m.band(0.8, env)
                .through(f)
                .through(g)
                .metal((metal - 0.5).max(0.0) * 2.0);
            let f = m.hp(5_000.0, 0.7);
            let env = m.tick(0.005);
            m.band(0.35 * snap, env).through(f);
        }
        // Two pairs of sines at ratios that never meet.
        6 => {
            // Not far: the sidebands are already at the top of hearing.
            let index = line(k.x, 0.2, 1.1, 1.8);
            let d = t(0.055, 0.40);
            let env = m.fall(d);
            m.osc(4_130.0 * tone, 0.6, env)
                .fm(1.4471, index, 0.25 * d, 0.45, sr);
            let env = m.fall(d * 0.8);
            m.osc(6_470.0 * tone, 0.5, env)
                .fm(0.7193, index * 1.3, 0.3 * d, 0.5, sr);
            let f = m.hp(8_000.0, 0.7);
            let env = m.tick(0.005);
            m.band(0.3 * snap, env).through(f);
            let f = m.hp(3_000.0, 0.7);
            m.v.through(f);
        }
        // Two thin cymbals: a spread of modes, the hiss they make against each
        // other, and the tip of a stick.
        7 => {
            let d = t(0.09, 0.95);
            m.v.hiss = Hiss::new(sr);
            let ring = 0.10 * line(k.x, 0.1, 1.0, 2.2);
            for i in 0..14 {
                // Irrational steps up from 2 kHz, so no two land in a chord
                // and none is low enough to be heard as a note.
                let hz =
                    2_050.0 * (1.0 + 0.40 * i as f32 + 0.29 * ((i * i) as f32 * 0.618).fract());
                let g = ring * if hz < 4_000.0 { 0.5 } else { 1.0 };
                let secs = d * m.d * (1.25 - 0.045 * i as f32);
                let turn = m.rng.unit();
                let at = hz * m.tune * (0.85 + 0.15 * tone);
                m.v.modes.push(at, g, secs, turn, sr);
            }
            let hiss = line(k.x, 1.4, 1.0, 0.4);
            let (f, g) = (m.bp(8_200.0 * tone, 0.55), m.hp(3_600.0 * tone, 0.7));
            let env = m.fall(d * 0.75);
            m.band(0.80 * hiss, env).through(f).through(g);
            if open {
                // Loose plates sizzle.
                let f = m.hp(6_000.0, 0.7);
                let env = m.fall(d).rise(0.006, sr);
                let beads = Grain::Beads {
                    odds: 2_500.0 / sr,
                    level: 0.0,
                    k: fall(0.004, sr),
                };
                m.band(0.35 * hiss, env).through(f).grain(beads);
            }
            let f = m.bp(5_200.0, 0.8);
            let env = m.tick(0.007);
            m.band(0.8 * snap, env).through(f);
        }
        _ => {
            m.v.hiss.held(
                (span(k.tone, 18_000.0, 44_000.0, 60_000.0) * m.tune).min(sr * 0.98),
                true,
                sr,
            );
            m.squares(&[2_093.0, 3_136.0]);
            let env = m.fall(t(0.045, 0.28));
            m.band(0.6, env).metal(mix(0.15));
            m.punch();
            let f = m.hp(4_000.0, 0.6);
            m.v.through(f);
        }
    }
}

// ---------------------------------------------------------------------------
// Toms. `x` is how far the pitch falls, `y` how long it takes to.
// ---------------------------------------------------------------------------

pub const TOMS: &[&str] = &[
    "Kit", "808", "909", "Acoustic", "FM", "Hexagon", "8-Bit", "Studio", "Big", "Jazz", "Dry",
];

/// The six General MIDI toms, in hertz: three drums, struck as six.
fn tom_hz(piece: Piece) -> f32 {
    match piece {
        Piece::TomFloorLow => 78.0,
        Piece::TomFloorHigh => 94.0,
        Piece::TomLow => 112.0,
        Piece::TomLowMid => 134.0,
        Piece::TomHighMid => 163.0,
        _ => 196.0,
    }
}

fn tom(m: &mut Make, model: u8, piece: Piece) {
    let (sr, k) = (m.sr, m.k);
    let hz = tom_hz(piece);
    // Small drums stop sooner.
    let d = (110.0 / hz).powf(0.35);
    let deep = line(k.x, 0.0, 1.0, 2.5);
    let slow = span(k.y, 0.35, 1.0, 3.0);
    let snap = line(k.snap, 0.0, 1.0, 3.0) * m.hard;
    match model {
        1 => {
            let env = m.fall(0.42 * d);
            m.osc(hz, 1.0, env).sweep(0.35 * deep, 0.035 * slow, sr);
            let f = m.lp(span(k.tone, 250.0, 700.0, 2_800.0), 0.7);
            let env = m.fall(0.30 * d);
            m.band(line(k.tone, 0.0, 0.18, 0.32), env).through(f);
            let env = m.tick(0.005);
            m.osc(900.0, 0.14 * snap, env).sweep(1.5, 0.001, sr);
            m.distort(0.03);
        }
        2 => {
            for (ratio, g, t) in [(1.0, 0.75, 0.40), (1.5, 0.26, 0.26), (2.0, 0.14, 0.18)] {
                let g = if ratio > 1.0 {
                    g * span(k.tone, 0.3, 1.0, 2.5)
                } else {
                    g
                };
                let env = m.fall(t * d);
                m.osc(hz * ratio, g, env)
                    .wave(Wave::Triangle)
                    .sweep(0.9 * deep, 0.018 * slow, sr)
                    .sweep(0.16 * deep, 0.09 * slow, sr);
            }
            let f = m.lp(5_000.0, 0.7);
            let env = m.tick(0.018);
            m.band(0.4 * snap, env).through(f);
            m.distort(0.14);
        }
        3 => {
            let bright = span(k.tone, 0.4, 1.0, 2.3) * m.hard;
            m.ring(
                hz,
                0.75,
                &[
                    (1.0, 1.0, 0.60 * d),
                    (1.59, 0.42 * bright, 0.40 * d),
                    (2.14, 0.26 * bright, 0.28 * d),
                    (2.30, 0.20 * bright, 0.24 * d),
                    (2.65, 0.16 * bright, 0.20 * d),
                    (2.92, 0.13 * bright, 0.17 * d),
                    (3.50, 0.10 * bright, 0.13 * d),
                    (4.60, 0.07 * bright, 0.09 * d),
                ],
            );
            m.v.modes.glide(0.16 * deep * m.hard, 0.045 * slow, sr);
            let f = m.bp(span(k.tone, 1_600.0, 2_800.0, 5_000.0), 0.8);
            let env = m.tick(0.016);
            m.band(0.55 * snap, env).through(f);
            let f = m.bp(hz * 3.5, 0.6);
            let env = m.fall(0.10 * d);
            m.band(0.22, env).through(f);
            m.distort(0.05);
        }
        4 => {
            let env = m.fall(0.42 * d);
            let index = span(k.tone, 0.5, 2.2, 7.0) * m.hard;
            m.osc(hz, 0.95, env)
                .fm(1.5, index, 0.06, 0.08, sr)
                .sweep(0.5 * deep, 0.030 * slow, sr);
            m.stick(0.2 * snap, 6_000.0, 0.006);
        }
        // The six-sided pad everyone had in 1984: a long fall, and noise
        // falling with it.
        5 => {
            let env = m.fall(0.62 * d);
            m.osc(hz * 0.95, 0.85, env)
                .wave(Wave::Triangle)
                .sweep(1.5 * deep, 0.11 * slow, sr);
            let f = m.lp(span(k.tone, 900.0, 2_600.0, 8_000.0), 1.0);
            let env = m.fall(0.20 * d);
            m.band(0.35, env).through(f);
            m.stick(0.5 * snap, 7_000.0, 0.012);
            m.distort(0.12);
        }
        _ => {
            let env = m.fall(0.28 * d).hold(0.03, sr);
            m.osc(hz, 0.9, env)
                .wave(if k.tone > 0.4 {
                    Wave::Square
                } else {
                    Wave::Steps
                })
                .sweep(1.8 * deep, 0.045 * slow, sr);
            let f = m.lp(span(k.tone, 450.0, 14_000.0, 18_000.0), 0.7);
            m.v.through(f);
            m.v.hiss.held(9_000.0, true, sr);
            let env = m.tick(0.02);
            m.band(0.4 * snap, env);
        }
    }
}

// ---------------------------------------------------------------------------
// Cymbals. `x` is the hiss against the metal, `y` how it opens up.
// ---------------------------------------------------------------------------

pub const CYMBALS: &[&str] = &[
    "Kit", "808", "909", "Acoustic", "FM", "Noise", "8-Bit", "Studio", "Dark",
];

/// `(pitch, length, roughness)` of each cymbal, against a 16-inch crash.
fn plate(piece: Piece) -> (f32, f32, f32) {
    match piece {
        Piece::CrashAlt => (1.16, 0.85, 0.0),
        Piece::Splash => (1.55, 0.36, 0.0),
        // Turned up at the rim, so it barks and stops.
        Piece::China => (0.78, 0.62, 1.0),
        Piece::RideAlt => (1.12, 0.85, 0.0),
        _ => (1.0, 1.0, 0.0),
    }
}

/// A plate's modes: `n` of them between `low` and `high`, packed closer as
/// they go up and never in a chord, the low ones ringing longest.
fn plate_modes(m: &mut Make, low: f32, high: f32, n: usize, gain: f32, secs: f32, tilt: f32) {
    for i in 0..n {
        let along = (i as f32 + 0.6 * ((i * 7 + 3) as f32 * 0.618_034).fract()) / n as f32;
        let hz = low * (high / low).powf(along.powf(0.8));
        let g = gain * (hz / 2_000.0).powf(tilt).min(3.0);
        let t = (secs * m.d / (1.0 + hz / 5_000.0)).min(14.0);
        let turn = m.rng.unit();
        m.v.modes.push(hz * m.tune, g, t, turn, m.sr);
    }
}

fn crash(m: &mut Make, model: u8, piece: Piece) {
    let (sr, k) = (m.sr, m.k);
    let (pitch, long, rough) = plate(piece);
    let tone = span(k.tone, 0.55, 1.0, 1.6) * pitch.sqrt() * (0.7 + 0.3 * m.hard);
    let hiss = line(k.x, 0.2, 1.0, 2.0);
    let metal = line(k.x, 1.6, 1.0, 0.3);
    let bloom = span(k.y, 0.002, 0.012, 0.15);
    // A machine's cymbal opens at once unless it is told to swell.
    let swell = span(k.y, 0.0002, 0.0006, 0.15);
    let snap = line(k.snap, 0.0, 1.0, 2.5) * m.hard;
    m.tune *= pitch;
    match model {
        // Squares through two bands that fall at different speeds.
        1 => {
            m.squares(&SIX_808);
            let f = m.bp(3_440.0 * tone, 1.3);
            let env = m.fall(1.3 * long).rise(swell, sr);
            m.band(0.9, env).through(f).metal((0.9 * metal).min(1.0));
            let (f, g) = (m.bp(7_800.0 * tone, 0.8), m.hp(5_000.0 * tone, 0.7));
            let env = m
                .fall(0.5 * long)
                .tail(0.35, 2.0 * long * m.d, sr)
                .rise(swell, sr);
            m.band(1.2, env).through(f).through(g).metal(0.75);
            let f = m.hp(8_000.0, 0.7);
            let env = m.tick(0.015);
            m.band(0.35 * snap, env).through(f);
        }
        2 => {
            m.squares(&SIX_909);
            let (f, g) = (m.hp(3_400.0 * tone, 0.7), m.lp(13_000.0, 0.7));
            let env = m
                .fall(0.45 * long)
                .tail(0.45, 2.1 * long * m.d, sr)
                .rise(swell, sr);
            m.band(0.8 * hiss, env).through(f).through(g).metal(0.3);
            let f = m.bp(5_200.0 * tone, 1.0);
            let env = m.fall(0.9 * long).rise(swell, sr);
            m.band(0.6 * metal, env).through(f).metal(0.75);
            let f = m.hp(6_000.0, 0.7);
            let env = m.tick(0.03);
            m.band(0.5 * snap, env).through(f);
            m.v.crush(31_000.0, 6.5);
            let f = m.hp(1_800.0, 0.7);
            m.v.through(f);
        }
        // As many modes as there are, and behind them the wash, which arrives
        // late because a real one takes a moment to get going.
        3 => {
            plate_modes(m, 330.0, 9_500.0, 20, 0.055 * metal, 3.4 * long, 0.25);
            let (f, g) = (m.bp(5_600.0 * tone, 0.4), m.hp(1_500.0 * tone, 0.7));
            let env = m
                .fall(0.60 * long)
                .tail(0.42, 3.2 * long * m.d, sr)
                .rise(bloom, sr);
            m.band(0.80 * hiss, env).through(f).through(g);
            let f = m.hp(7_500.0 * tone, 0.7);
            let env = m.fall(1.3 * long).rise(bloom * 2.5, sr);
            m.band(0.28 * hiss, env).through(f);
            let f = m.bp(3_600.0, 0.6);
            let env = m.tick(0.02);
            m.band(0.7 * snap, env).through(f);
        }
        4 => {
            let index = span(k.tone, 1.5, 3.6, 8.0);
            let d = 1.5 * long;
            for (hz, ratio, g, t) in [
                (1_870.0, std::f32::consts::SQRT_2, 0.45, 1.0),
                (3_260.0, 1.7321, 0.4, 0.8),
                (5_050.0, 0.6180, 0.35, 0.6),
            ] {
                let env = m.fall(d * t);
                m.osc(hz, g * metal.max(0.3), env)
                    .fm(ratio, index, 0.5 * d, 0.5, sr);
            }
            let f = m.hp(6_500.0 * tone, 0.7);
            let env = m.fall(0.6 * long).rise(bloom, sr);
            m.band(0.35 * hiss, env).through(f);
            m.punch();
            let f = m.hp(900.0, 0.7);
            m.v.through(f);
        }
        5 => {
            let tone = tone * m.tune;
            let f = m.bp(6_300.0 * tone, span(k.x, 1.6, 0.45, 0.2));
            let g = m.hp(2_200.0 * tone, 0.7);
            let env = m
                .fall(0.5 * long)
                .tail(0.4, 1.6 * long * m.d, sr)
                .rise(bloom * 0.3, sr);
            m.band(1.0, env).through(f).through(g);
            let f = m.hp(9_000.0, 0.7);
            let env = m.tick(0.02);
            m.band(0.3 * snap, env).through(f);
        }
        _ => {
            m.v.hiss
                .held(span(k.tone, 9_000.0, 22_000.0, 44_000.0) * m.tune, true, sr);
            m.squares(&[1_175.0, 1_661.0, 2_489.0]);
            let env = m.fall(1.1 * long).rise(swell, sr);
            m.band(0.7, env).metal(line(k.x, 0.7, 0.15, 0.0));
            m.punch();
            let f = m.hp(1_500.0, 0.6);
            m.v.through(f);
        }
    }
    m.distort(0.16 * rough);
}

// ---------------------------------------------------------------------------
// Ride. `x` is the stick against the wash, `y` how much of the bell is in it.
// ---------------------------------------------------------------------------

pub const RIDES: &[&str] = &[
    "Kit", "808", "909", "Acoustic", "FM", "8-Bit", "Studio", "Dark",
];

fn ride(m: &mut Make, model: u8, piece: Piece) {
    let (sr, k) = (m.sr, m.k);
    let (pitch, long, _) = plate(piece);
    let on_bell = piece == Piece::RideBell;
    let tone = span(k.tone, 0.6, 1.0, 1.6) * pitch.sqrt();
    let ping = line(k.x, 0.2, 1.0, 2.2) * m.hard;
    let wash = line(k.x, 1.8, 1.0, 0.25) * if on_bell { 0.45 } else { 1.0 };
    let bell = line(k.y, 0.0, 1.0, 2.6) * if on_bell { 3.2 } else { 0.30 };
    let snap = line(k.snap, 0.0, 1.0, 2.5) * m.hard;
    m.tune *= pitch;
    if model != 3 {
        m.punch();
    }
    match model {
        1 => {
            m.squares(&SIX_808);
            let f = m.bp(5_300.0 * tone, 1.0);
            let env = m.fall(1.1 * long);
            m.band(0.55 * wash, env).through(f).metal(0.9);
            for (hz, g) in [(540.0, 0.16), (800.0, 0.16)] {
                let env = m.fall(0.9 * long);
                m.osc(hz, g * bell, env).wave(Wave::Square);
            }
            let f = m.hp(6_500.0 * tone, 0.8);
            let env = m.fall(0.07);
            m.band(0.7 * ping, env).through(f).metal(0.8);
            let f = m.hp(700.0, 0.7);
            m.v.through(f);
        }
        2 => {
            m.squares(&SIX_909);
            let (f, g) = (m.hp(4_800.0 * tone, 0.7), m.lp(13_500.0, 0.7));
            let env = m.fall(0.35 * long).tail(0.5, 1.7 * long * m.d, sr);
            m.band(0.45 * wash, env).through(f).through(g).metal(0.45);
            m.ring(
                3_050.0,
                0.22 * ping,
                &[
                    (1.0, 1.0, 0.8 * long),
                    (1.37, 0.8, 0.6 * long),
                    (1.93, 0.6, 0.4 * long),
                ],
            );
            m.ring(
                742.0,
                0.20 * bell,
                &[
                    (1.0, 1.0, 1.1 * long),
                    (1.51, 0.8, 0.9 * long),
                    (2.63, 0.6, 0.6 * long),
                ],
            );
            m.v.crush(31_000.0, 7.0);
            let f = m.hp(600.0, 0.7);
            m.v.through(f);
        }
        3 => {
            let bell_at = 585.0;
            m.ring(
                bell_at,
                0.13 * bell,
                &[
                    (1.0, 0.7, 2.2 * long),
                    (1.48, 1.0, 1.9 * long),
                    (2.37, 0.9, 1.5 * long),
                    (3.41, 0.6, 1.1 * long),
                    (4.73, 0.5, 0.8 * long),
                ],
            );
            plate_modes(m, 1_900.0, 8_600.0, 13, 0.050 * ping, 1.7 * long, 0.1);
            let (f, g) = (m.bp(6_600.0 * tone, 0.5), m.hp(3_000.0 * tone, 0.7));
            let env = m
                .fall(0.30 * long)
                .tail(0.5, 2.0 * long * m.d, sr)
                .rise(0.004, sr);
            m.band(0.22 * wash, env).through(f).through(g);
            let f = m.bp(4_800.0 * tone, 0.9);
            let env = m.tick(0.012);
            m.band(0.65 * snap, env).through(f);
        }
        4 => {
            let index = span(k.tone, 0.8, 2.2, 5.0);
            let env = m.fall(1.4 * long);
            m.osc(3_310.0, 0.45 * wash, env)
                .fm(std::f32::consts::SQRT_2, index, 0.4, 0.5, sr);
            let env = m.fall(1.6 * long);
            m.osc(790.0, 0.30 * bell, env)
                .fm(3.51, index * 0.8, 0.2, 0.3, sr);
            let env = m.fall(0.12);
            m.osc(4_700.0, 0.5 * ping, env)
                .fm(0.6180, index * 1.5, 0.05, 0.2, sr);
            let f = m.hp(500.0, 0.7);
            m.v.through(f);
        }
        _ => {
            m.squares(&[1_568.0, 2_349.0, 3_136.0]);
            m.v.hiss.held(30_000.0, true, sr);
            let env = m.fall(0.6 * long);
            m.band(0.4 * wash, env).metal(0.5);
            let env = m.fall(0.35 * long);
            m.osc(1_046.0, 0.22 * bell, env).wave(Wave::Square);
            let f = m.hp(1_200.0 * tone, 0.7);
            m.v.through(f);
        }
    }
}

// ---------------------------------------------------------------------------
// Bells: cowbell, agogos, triangles. `x` is the gap between the partials.
// ---------------------------------------------------------------------------

pub const BELLS: &[&str] = &["Kit", "808", "Struck", "FM", "8-Bit", "Studio"];

fn bell(m: &mut Make, model: u8, piece: Piece) {
    let (sr, k) = (m.sr, m.k);
    // Pitch, seconds, and whether it is a bar of steel rather than a bell.
    let (hz, long, bar) = match piece {
        Piece::AgogoHigh => (905.0, 0.34, false),
        Piece::AgogoLow => (640.0, 0.40, false),
        Piece::TriangleMute => (2_350.0, 0.09, true),
        Piece::TriangleOpen => (2_350.0, 1.9, true),
        _ => (540.0, 0.30, false),
    };
    let gap = line(k.x, 1.12, 1.482, 1.95);
    let bright = span(k.tone, 0.4, 1.0, 2.2) * m.hard;
    let snap = line(k.snap, 0.0, 1.0, 2.5) * m.hard;
    match model {
        // Two squares a wrong fifth apart, loud for a moment and then not.
        1 => {
            m.squares(&[hz, hz * gap]);
            let f = m.bp((hz * 4.6 * span(k.tone, 0.5, 1.0, 2.0)).min(15_000.0), 0.9);
            let env = m.fall(0.05).tail(0.42, long * m.d, sr);
            m.band(1.1, env).through(f).metal(1.0);
            let f = m.hp(hz * 0.9, 0.7);
            m.v.through(f);
            m.stick(0.15 * snap, 9_000.0, 0.004);
        }
        2 if bar => {
            m.punch();
            m.ring(
                hz,
                0.4,
                &[
                    (1.0, 0.5, long),
                    (1.0 + 0.62 * gap, 1.0, long * 0.95),
                    (2.71, 0.9 * bright, long * 0.8),
                    (3.53, 0.6 * bright, long * 0.6),
                    (4.62, 0.45 * bright, long * 0.45),
                ],
            );
        }
        2 => {
            m.ring(
                hz,
                0.45,
                &[
                    (1.0, 1.0, long),
                    (gap, 0.85, long * 0.85),
                    (2.21, 0.5 * bright, long * 0.55),
                    (2.93, 0.5 * bright, long * 0.45),
                    (4.12, 0.4 * bright, long * 0.3),
                    (5.83, 0.3 * bright, long * 0.2),
                    (7.91, 0.2 * bright, long * 0.12),
                ],
            );
            let f = m.bp(5_500.0, 0.9);
            let env = m.tick(0.006);
            m.band(0.5 * snap, env).through(f);
        }
        3 => {
            let index = span(k.tone, 0.6, 1.9, 5.0) * m.hard;
            let env = m.fall(long);
            m.osc(hz, 0.7, env)
                .fm(gap * 1.69, index, 0.3 * long, 0.25, sr);
            let env = m.fall(long * 0.7);
            m.osc(hz * gap, 0.35, env)
                .fm(1.41, index * 0.6, 0.2 * long, 0.2, sr);
            m.stick(0.15 * snap, 9_000.0, 0.004);
        }
        _ => {
            m.punch();
            let env = m.fall(long.min(0.6));
            m.osc(hz, 0.45, env).wave(Wave::Square);
            let env = m.fall(long.min(0.5) * 0.8);
            m.osc(hz * gap, 0.40 * bright.min(1.5), env)
                .wave(Wave::Square);
        }
    }
}

// ---------------------------------------------------------------------------
// Shakers: shaker, maracas, cabasa, tambourine. `x` is how coarse the beads
// are, `y` how much the jingles ring.
// ---------------------------------------------------------------------------

pub const SHAKERS: &[&str] = &["Kit", "808", "Beads", "Metal", "8-Bit", "Studio"];

fn shaker(m: &mut Make, model: u8, piece: Piece) {
    let (sr, k) = (m.sr, m.k);
    // Centre, rise, fall, beads a second, jingles.
    let (hz, up, long, beads, jingle) = match piece {
        Piece::Maracas => (6_800.0, 0.002, 0.055, 2_600.0, 0.0),
        Piece::Cabasa => (8_600.0, 0.008, 0.085, 1_500.0, 0.15),
        Piece::Tambourine => (7_600.0, 0.001, 0.26, 1_100.0, 1.0),
        _ => (5_900.0, 0.024, 0.11, 3_200.0, 0.0),
    };
    let hz = hz * span(k.tone, 0.55, 1.0, 1.6) * m.tune;
    let up = up * span(k.snap, 3.0, 1.0, 0.2);
    let ring = jingle * line(k.y, 0.0, 1.0, 2.5) + (k.y.max(0.0)) * 0.4;
    let coarse = span(k.x, 3.0, 1.0, 0.18);
    match model {
        1 => {
            // Coarse is fewer, heavier beads: noise held longer, and rung more.
            m.v.hiss
                .held(span(k.x, 400_000.0, 90_000.0, 11_000.0), false, sr);
            let (f, g) = (
                m.hp(hz * 0.8, span(k.x, 0.5, 0.9, 2.2)),
                m.lp(15_000.0, 0.7),
            );
            let env = m.fall(long).rise(up, sr);
            m.band(0.8, env).through(f).through(g);
            if ring > 0.0 {
                m.squares(&[2_310.0, 3_170.0, 4_430.0, 5_270.0]);
                let f = m.hp(6_500.0, 1.0);
                let env = m.fall(long * 1.1);
                m.band(0.5 * ring, env).through(f).metal(0.9);
            }
        }
        // Beads landing one by one, each a click into the gourd.
        2 => {
            let odds = (beads * coarse / sr).min(0.9);
            let (f, g) = (m.bp(hz, 1.3), m.hp(1_800.0, 0.7));
            let env = m.fall(long * 1.1).rise(up, sr);
            let grain = Grain::Beads {
                odds,
                level: 0.6,
                k: fall(0.0045, sr),
            };
            m.band(1.2, env).through(f).through(g).grain(grain);
            if ring > 0.0 {
                for (i, at) in [4_730.0, 5_960.0, 7_240.0, 8_810.0, 10_300.0]
                    .into_iter()
                    .enumerate()
                {
                    let t = long * (1.1 - 0.12 * i as f32) * m.d;
                    let turn = m.rng.unit();
                    m.v.modes.push(at * m.tune, 0.05 * ring, t, turn, sr);
                }
                m.v.modes.excite = 0.012 * ring;
            }
        }
        3 => {
            m.squares(&[1_870.0, 2_630.0, 3_410.0, 4_190.0, 5_330.0, 6_070.0]);
            let f = m.bp(hz * 1.1, 1.0);
            let env = m.fall(long * 1.2).rise(up * 0.7, sr);
            let share = line(k.x, 0.05, 0.45, 0.85) + 0.4 * ring.min(1.2) * (1.0 - k.x.abs() * 0.6);
            m.band(1.0, env).through(f).metal(share.clamp(0.0, 1.0));
        }
        _ => {
            m.v.hiss
                .held((hz * 4.0 * coarse.sqrt()).min(sr * 0.98), true, sr);
            let env = m.fall(long).rise(up, sr);
            m.squares(&[2_637.0, 3_951.0, 5_274.0]);
            m.band(0.6, env).metal((0.3 * ring).min(0.8));
            let f = m.hp(hz * 0.5, 0.7);
            m.v.through(f);
        }
    }
}

// ---------------------------------------------------------------------------
// Hand drums: bongos, congas, timbales. `x` is the slap, `y` how the pitch
// bends.
// ---------------------------------------------------------------------------

pub const HANDS: &[&str] = &["Kit", "808", "Skin", "FM", "8-Bit", "Studio"];

fn hand(m: &mut Make, model: u8, piece: Piece) {
    let (sr, k) = (m.sr, m.k);
    // Pitch, seconds, and how metallic the shell is.
    let (hz, long, shell) = match piece {
        Piece::BongoHigh => (415.0, 0.13, 0.0),
        Piece::BongoLow => (310.0, 0.18, 0.0),
        Piece::CongaMute => (262.0, 0.07, 0.0),
        Piece::CongaHigh => (232.0, 0.28, 0.0),
        Piece::CongaLow => (176.0, 0.36, 0.0),
        Piece::TimbaleHigh => (372.0, 0.36, 1.0),
        _ => (268.0, 0.42, 1.0),
    };
    let mute = piece == Piece::CongaMute;
    let slap = line(k.x, 0.0, 1.0, 2.6) * m.hard * if mute { 1.8 } else { 1.0 };
    let bend = line(k.y, -0.3, 1.0, 4.0);
    let bright = span(k.tone, 0.4, 1.0, 2.3) * m.hard;
    let snap = line(k.snap, 0.0, 1.0, 2.5) * m.hard;
    match model {
        1 => {
            let env = m.fall(long);
            m.osc(hz, 0.9, env).sweep(0.12 * bend, 0.012, sr);
            let env = m.fall(long * 0.4);
            m.osc(hz * 2.02, 0.18 * bright, env);
            m.stick(0.40 * snap * (0.1 + 0.9 * slap), 4_500.0, 0.005);
            m.distort(0.03);
        }
        2 => {
            m.ring(
                hz,
                0.65,
                &[
                    (1.0, 1.0, long),
                    (1.59, 0.45 * bright, long * 0.6),
                    (2.14, 0.35 * bright, long * 0.45),
                    (2.65, 0.22 * bright, long * 0.35),
                    (3.16, 0.18 * bright, long * 0.25),
                ],
            );
            if shell > 0.0 {
                m.ring(
                    hz * 5.3,
                    0.16 * bright,
                    &[
                        (1.0, 1.0, long * 0.9),
                        (1.47, 0.8, long * 0.7),
                        (1.91, 0.7, long * 0.5),
                    ],
                );
            }
            m.v.modes.glide(0.06 * bend, 0.02, sr);
            let f = m.bp(if shell > 0.0 { 3_800.0 } else { 2_100.0 }, 0.8);
            let env = m.tick(0.014);
            m.band(0.5 * slap, env).through(f);
            m.stick(0.25 * snap, 7_000.0, 0.003);
            m.distort(0.04);
        }
        3 => {
            let env = m.fall(long);
            let index = span(k.tone, 0.4, 1.5, 5.0) * m.hard * (0.7 + 0.3 * slap);
            m.osc(hz, 0.9, env)
                .fm(
                    if shell > 0.0 { 3.73 } else { 1.71 },
                    index,
                    long * 0.15,
                    0.06,
                    sr,
                )
                .sweep(0.10 * bend, 0.015, sr);
            m.stick(0.2 * snap, 6_000.0, 0.004);
        }
        _ => {
            let env = m.fall(long * 0.9);
            m.osc(hz, 0.8, env)
                .wave(Wave::Steps)
                .sweep(0.35 * bend, 0.018, sr);
            m.v.hiss
                .held(span(k.tone, 5_000.0, 12_000.0, 30_000.0), true, sr);
            let env = m.tick(0.012);
            m.band(0.35 * slap * (0.5 + 0.5 * snap), env);
        }
    }
}

// ---------------------------------------------------------------------------
// Latin: claves, wood blocks, guiro, vibraslap, cuica, whistle. `x` is how
// fast the moving ones move, `y` how far.
// ---------------------------------------------------------------------------

pub const LATINS: &[&str] = &["Kit", "808", "Wood", "FM", "8-Bit"];

fn latin(m: &mut Make, model: u8, piece: Piece) {
    let (sr, k) = (m.sr, m.k);
    let bright = span(k.tone, 0.45, 1.0, 2.1) * m.hard;
    let snap = line(k.snap, 0.0, 1.0, 2.5) * m.hard;
    let fast = span(k.x, 0.5, 1.0, 2.0);
    let far = line(k.y, 0.0, 1.0, 2.2);
    m.punch();
    if model == 4 {
        m.v.hiss
            .held(span(k.tone, 8_000.0, 22_000.0, 46_000.0) * m.tune, true, sr);
    }
    match piece {
        Piece::Claves | Piece::WoodblockHigh | Piece::WoodblockLow => {
            let (hz, long) = match piece {
                Piece::Claves => (2_480.0, 0.055),
                Piece::WoodblockHigh => (1_050.0, 0.060),
                _ => (760.0, 0.075),
            };
            match model {
                1 => {
                    let env = m.fall(long);
                    m.osc(hz, 0.9, env);
                    let env = m.fall(long * 0.5);
                    m.osc(hz * 1.51, 0.2 * bright, env);
                }
                2 => {
                    m.ring(
                        hz,
                        0.6,
                        &[
                            (1.0, 1.0, long),
                            (1.42, 0.5 * bright, long * 0.7),
                            (2.57, 0.5 * bright, long * 0.45),
                            (4.10, 0.3 * bright, long * 0.3),
                        ],
                    );
                    m.stick(0.4 * snap, 7_000.0, 0.004);
                }
                3 => {
                    let env = m.fall(long);
                    m.osc(hz, 0.9, env)
                        .fm(1.41, 1.4 * bright, long * 0.2, 0.05, sr);
                }
                _ => {
                    let env = m.fall(long);
                    m.osc(hz, 0.6, env).wave(Wave::Square);
                }
            }
        }
        // A stick dragged over notches: teeth of noise, quicker as it goes.
        Piece::GuiroShort | Piece::GuiroLong => {
            let long = piece == Piece::GuiroLong;
            let (secs, rate) = if long { (0.34, 78.0) } else { (0.10, 105.0) };
            let every = sr / (rate * fast);
            let stretch = if long {
                1.0 - 0.022 * far
            } else {
                1.0 + 0.02 * far
            };
            let grain = Grain::Teeth {
                every,
                stretch,
                at: 0.0,
                level: 1.0,
                k: fall(0.010, sr),
            };
            let env = m.tick(0.05).hold((secs * m.d).min(2.0), sr).rise(0.01, sr);
            let hz = 2_700.0 * span(k.tone, 0.5, 1.0, 1.9) * m.tune;
            match model {
                1 => {
                    let (f, g) = (m.bp(hz, 1.6), m.hp(900.0, 0.7));
                    m.band(1.0, env).through(f).through(g).grain(grain);
                }
                2 => {
                    let f = m.bp(hz * 1.3, 0.7);
                    m.band(0.35, env).through(f).grain(grain);
                    for (r, g) in [(0.52, 0.0), (1.0, 0.0), (1.83, 0.0)] {
                        m.v.modes.push(hz * r, g, 0.03, 0.0, sr);
                    }
                    m.v.modes.excite = 0.22;
                }
                3 => {
                    m.squares(&[hz * 0.31, hz * 0.47, hz * 0.83]);
                    let f = m.bp(hz * 1.2, 1.0);
                    m.band(1.0, env).through(f).grain(grain).metal(0.8);
                }
                _ => {
                    m.band(0.6, env).grain(grain);
                }
            }
        }
        // A ball on a rod, and a box of teeth it makes rattle.
        Piece::Vibraslap => {
            let every = sr / (24.0 * fast);
            let grain = Grain::Teeth {
                every,
                stretch: 1.0 - 0.012 * far,
                at: 0.0,
                level: 1.0,
                k: fall(0.028, sr),
            };
            let env = m.fall(0.85);
            let hz = 2_900.0 * span(k.tone, 0.6, 1.0, 1.7) * m.tune;
            match model {
                1 => {
                    let f = m.bp(hz, 2.2);
                    m.band(1.2, env).through(f).grain(grain);
                }
                2 => {
                    let f = m.bp(hz, 1.0);
                    m.band(0.4, env).through(f).grain(grain);
                    for r in [0.69, 1.0, 1.47, 2.2] {
                        m.v.modes.push(hz * r, 0.0, 0.05, 0.0, sr);
                    }
                    m.v.modes.excite = 0.16;
                }
                3 => {
                    m.squares(&[hz * 0.37, hz * 0.59, hz * 1.13]);
                    let f = m.bp(hz, 1.2);
                    m.band(1.0, env).through(f).grain(grain).metal(0.85);
                }
                _ => {
                    m.band(0.6, env).grain(grain);
                }
            }
        }
        // A wet cloth on a stick tied to a drum skin: it talks.
        Piece::CuicaMute | Piece::CuicaOpen => {
            let open = piece == Piece::CuicaOpen;
            let (hz, secs, fall_to) = if open {
                (640.0, 0.20, 0.7)
            } else {
                (470.0, 0.075, -0.25)
            };
            let env = m
                .fall(secs * 1.2)
                .rise(0.006, sr)
                .hold((secs * m.d).min(1.0), sr);
            let wave = match model {
                1 => Wave::Triangle,
                4 => Wave::Steps,
                _ => Wave::Sine,
            };
            let bend = secs * 0.6 / fast;
            let osc = m.osc(hz, 0.8, env);
            osc.wave(wave).sweep(fall_to * far, bend, sr);
            match model {
                2 => {
                    osc.fm(1.0, 0.9 * bright, 0.3, 0.7, sr);
                }
                3 => {
                    osc.fm(2.0, 2.4 * bright, 0.3, 0.6, sr);
                }
                _ => {}
            }
            // The cloth.
            let f = m.bp(hz * 3.0, 1.0);
            let env = m.fall(secs);
            m.band(0.25 * snap, env).through(f);
        }
        // A pea in a whistle: a tone and a breath, both chopped.
        _ => {
            let secs = if piece == Piece::WhistleLong {
                0.42
            } else {
                0.11
            };
            let hz = 2_280.0;
            let env = m.tick(0.05).rise(0.012, sr).hold((secs * m.d).min(3.0), sr);
            let trill = 31.0 * fast / hz;
            let wave = if model == 4 { Wave::Square } else { Wave::Sine };
            // The pea wobbles the pitch; as a modulation that slow, the index
            // *is* the depth.
            let depth = match model {
                3 => 9.0,
                _ => 4.0,
            } * far;
            m.osc(hz, if model == 4 { 0.35 } else { 0.6 }, env)
                .wave(wave)
                .fm(trill, depth, 10.0, 1.0, sr);
            if model != 1 {
                let env = m.tick(0.05).rise(0.012, sr).hold((secs * m.d).min(3.0), sr);
                m.osc(hz * 1.021, 0.3, env).wave(wave);
            }
            let f = m.bp(hz * 1.4, 1.2);
            let env = m.tick(0.06).hold((secs * m.d).min(3.0), sr);
            m.band(0.16 * bright + 0.1 * snap, env).through(f);
        }
    }
}
