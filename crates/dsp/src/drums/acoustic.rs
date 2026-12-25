//! **The acoustic models**: which object each is, and what the knobs do to it.
//!
//! The last models of a slot, from "Studio" on, are not recipes of parts but
//! things that are struck ([`super::struck`]). The objects are written down in
//! [`super::specs`]; what is here is the player's side of them. Every knob moves
//! something a drummer would put a hand to: a head is tuned, a drum is bigger,
//! the foot comes up off the hats, the stick falls nearer the edge.

use applause_music::Piece;

use super::models::{line, span, Knobs};
use super::specs::*;
use super::struck::{Spec, Touch};
use super::Slot;

/// How many of a slot's models are not struck.
pub fn machines(slot: Slot) -> u8 {
    use Slot::*;
    match slot {
        Kick | Kick2 | Snare | Snare2 => 10,
        Rim => 5,
        Clap => 6,
        ClosedHat | OpenHat => 8,
        LowTom | MidTom | HighTom => 6,
        Crash | Splash => 6,
        Ride => 5,
        Bells | Shakers | Hands | Latin => 4,
    }
}

/// What `piece` is played by `model` and how it is hit, or `None` if that model
/// is one of [`super::models`].
pub fn build(piece: Piece, slot: Slot, model: u8, k: &Knobs) -> Option<(Spec, Touch)> {
    let model = model.checked_sub(machines(slot)).filter(|m| *m > 0)?;
    let big = k.size.clamp(-1.0, 1.0);
    let mut t = Touch {
        velocity: k.velocity,
        // Twice the drum is not half the pitch: a bigger one is strung tighter.
        tune: 2f32.powf(k.tune / 12.0 - 0.42 * big),
        decay: k.decay * 2f32.powf(0.35 * big),
        tilt: line(k.tone, -3.0, 0.0, 2.5) - 0.4 * big,
    };
    let mut s = object(piece, slot, model, k);
    // The stick: how hard its tip is, and how much of it is heard.
    s.contact.0 *= span(k.snap, 0.3, 1.0, 2.6);
    s.slap.louder(line(k.snap, -14.0, 0.0, 7.0));

    use Slot::*;
    match slot {
        Kick | Kick2 => {
            s.bend.0 *= line(k.x, 0.0, 1.0, 2.5);
            s.bend.1 *= span(k.y, 0.35, 1.0, 3.0);
            // Felt to wood.
            s.contact.0 *= span(k.strike, 0.4, 1.0, 2.5);
            s.slap.louder(line(k.strike, -9.0, 0.0, 6.0));
            s.slap.longer(span(k.strike, 1.3, 1.0, 0.7));
            s.lower_head(k.head);
        }
        Snare | Snare2 => {
            // All the way down is the strainer let off.
            s.wires.louder(if k.x <= -0.99 {
                -90.0
            } else {
                line(k.x, -24.0, 0.0, 9.0)
            });
            s.wires.longer(span(k.y, 0.35, 1.0, 2.6));
            s.across(k.strike);
            s.lower_head(k.head);
        }
        Rim => s.ring.0[..4]
            .iter_mut()
            .for_each(|l| *l += line(k.x, -18.0, 0.0, 8.0)),
        ClosedHat | OpenHat => {
            s = foot(piece, s, k);
            let metal = line(k.x, -9.0, 0.0, 6.0);
            s.ring.0.iter_mut().for_each(|l| *l += metal);
            s.slap.louder(-0.7 * metal);
        }
        LowTom | MidTom | HighTom => {
            s.bend.0 *= line(k.x, 0.0, 1.0, 2.5);
            s.bend.1 *= span(k.y, 0.35, 1.0, 3.0);
            s.across(k.strike);
            s.lower_head(k.head);
        }
        Crash | Splash => {
            let hiss = line(k.x, -12.0, 0.0, 8.0);
            s.bloom.0[6..].iter_mut().for_each(|l| *l += hiss);
            let swell = span(k.y, 0.5, 1.0, 12.0);
            s.open = (s.open.0 * swell, s.open.1 * swell, s.open.2 * swell.sqrt());
            // Rolled up with mallets there is no stick at all.
            let stick = line(k.y, 3.0, 0.0, -18.0);
            s.ring.0.iter_mut().for_each(|l| *l += stick);
            s.slap.louder(stick);
        }
        Ride => {
            let ping = line(k.x, -10.0, 0.0, 6.0);
            s.ring.0[5..8].iter_mut().for_each(|l| *l += 0.5 * ping);
            s.slap.louder(ping);
        }
        Bells => s.uneven.0 = (s.uneven.0 * span(k.x, 0.3, 1.0, 2.5)).min(12.0),
        Shakers => {
            s.slap.rise *= span(k.snap, 4.0, 1.0, 0.3);
            // Coarse is bigger beads, which is lower and grittier.
            let low = line(k.x, -8.0, 0.0, 10.0);
            s.slap.level[..4].iter_mut().for_each(|l| *l += low);
            s.slap.level[6..].iter_mut().for_each(|l| *l -= 0.5 * low);
            s.ring
                .0
                .iter_mut()
                .for_each(|l| *l += line(k.y, -20.0, 0.0, 9.0));
        }
        Hands => {
            s.slap.louder(line(k.x, -12.0, 0.0, 9.0));
            s.contact.0 *= span(k.x, 0.6, 1.0, 1.6);
            s.bend.0 *= line(k.y, -0.3, 1.0, 4.0).max(0.0);
            s.across(k.strike);
        }
        Clap | Latin => {}
    }
    // A pedal, a mute, a rimshot: their own length, not the slot's.
    t.decay = t.decay.max(0.02);
    Some((s, t))
}

/// Where the stick falls with the strike knob and the kit's together at `to`,
/// from the middle (0) to the edge (1), if `model` is a drum with a head.
pub fn falls(slot: Slot, model: u8, to: f32) -> Option<f32> {
    let knobs = Knobs {
        tune: 0.0,
        decay: 1.0,
        tone: 0.0,
        snap: 0.0,
        drive: 0.0,
        x: 0.0,
        y: 0.0,
        strike: to,
        size: 0.0,
        head: 0.0,
        velocity: 1.0,
    };
    build(slot.note().1, slot, model, &knobs).map(|(s, _)| s.strike)
}

/// The object, before any knob but the two that choose between two of them.
fn object(piece: Piece, slot: Slot, model: u8, k: &Knobs) -> Spec {
    use Slot::*;
    match slot {
        Kick | Kick2 => [KICK, KICK_BIG, KICK_JAZZ, KICK_DRY][model as usize - 1],
        Snare | Snare2 => {
            let all = [
                SNARE, SNARE_BIG, SNARE_JAZZ, SNARE_DRY, RIMSHOT, BRUSH, SWIRL,
            ];
            all[model as usize - 1]
        }
        Rim => STICK,
        ClosedHat | OpenHat => match (piece, model) {
            (Piece::HatPedal, _) => PEDAL_HAT,
            (Piece::HatOpen, 1) => OPEN_HAT,
            (Piece::HatOpen, _) => OPEN_HAT_DARK,
            (_, 1) => CLOSED_HAT,
            _ => CLOSED_HAT_DARK,
        },
        LowTom | MidTom | HighTom => tom(piece, model),
        Crash | Splash => match (piece, model) {
            (Piece::Splash, 1) => SPLASH,
            (Piece::China, 1) => CHINA,
            (Piece::Splash, _) => darker(SPLASH, 25),
            (Piece::China, _) => darker(CHINA, 26),
            (Piece::CrashAlt, 1) => Spec { seed: 23, ..CRASH }.lower(0.86),
            (_, 1) => CRASH,
            (Piece::CrashAlt, _) => Spec {
                seed: 24,
                ..CRASH_DARK
            }
            .lower(0.86),
            _ => CRASH_DARK,
        },
        Ride => {
            let ride = if model == 1 { RIDE } else { RIDE_DARK };
            let ride = match piece {
                Piece::RideAlt => Spec { seed: 27, ..ride }.lower(1.15),
                _ => ride,
            };
            // The bell of the same cymbal, or some of the way there.
            let cup = line(k.y, 0.0, 0.0, 0.8);
            let cup = if piece == Piece::RideBell {
                (1.0 + k.y).clamp(0.2, 1.0)
            } else {
                cup
            };
            let ride = ride.mix(
                &Spec {
                    wires: ride.wires,
                    ..BELL
                },
                cup,
            );
            // And the edge, where a ride is a slow crash.
            let edge = line(k.strike, 0.0, 0.0, 0.8);
            ride.mix(if model == 1 { &CRASH } else { &CRASH_DARK }, edge)
        }
        Bells => match piece {
            Piece::AgogoHigh => AGOGO_HIGH,
            Piece::AgogoLow => AGOGO_LOW,
            Piece::TriangleMute => TRIANGLE_MUTE,
            Piece::TriangleOpen => TRIANGLE,
            _ => COWBELL,
        },
        Shakers => match piece {
            Piece::Tambourine => TAMBOURINE,
            Piece::Cabasa => CABASA,
            Piece::Maracas => MARACA,
            _ => SHAKER,
        },
        Hands => match piece {
            Piece::BongoHigh => BONGO_HIGH,
            Piece::BongoLow => BONGO_LOW,
            Piece::CongaMute => CONGA_MUTE,
            Piece::CongaHigh => CONGA_HIGH,
            Piece::CongaLow => CONGA_LOW,
            Piece::TimbaleHigh => TIMBALE_HIGH,
            _ => TIMBALE_LOW,
        },
        // No struck model in these.
        Clap | Latin => STICK,
    }
}

/// Another cymbal of the same kind, heavier and older.
fn darker(mut s: Spec, seed: u32) -> Spec {
    for (i, (ring, bloom)) in s.ring.0.iter_mut().zip(&mut s.bloom.0).enumerate() {
        let by = -2.0 * (i as f32 - 4.0);
        *ring += by;
        *bloom += by;
    }
    for (i, l) in s.slap.level.iter_mut().enumerate() {
        *l -= 1.6 * (i as f32 - 2.0);
    }
    s.secs.0.iter_mut().for_each(|t| *t *= 1.2);
    Spec { seed, ..s }.lower(0.88)
}

fn tom(piece: Piece, model: u8) -> Spec {
    let s = match piece {
        Piece::TomFloorLow | Piece::TomFloorHigh => TOM_LOW,
        Piece::TomLow | Piece::TomLowMid => TOM,
        _ => TOM_HIGH,
    };
    // Three drums, struck as six. Lower than the machines' toms, which is where
    // the recorded ones are.
    let hz = match piece {
        Piece::TomFloorLow => 70.0,
        Piece::TomFloorHigh => 83.0,
        Piece::TomLow => 94.0,
        Piece::TomLowMid => 106.0,
        Piece::TomHighMid => 122.0,
        _ => 141.0,
    };
    let mut s = Spec { hz, ..s };
    match model {
        // A big rock kit: lower, longer, hit harder.
        2 => {
            s.hz *= 0.86;
            s.secs.0.iter_mut().for_each(|t| *t *= 1.45);
            s.slap.louder(3.5);
            s.slap.longer(1.3);
            s.bend.0 *= 1.3;
        }
        // A bop kit: small, tuned up, both heads ringing the same note.
        3 => {
            s.hz *= 1.22;
            s.secs.0.iter_mut().for_each(|t| *t *= 1.25);
            s.slap.louder(-4.0);
            s.contact.0 *= 0.75;
            s.bend.0 *= 0.6;
            s.under = (1.04, s.under.1.max(0.4));
        }
        // Taped down.
        4 => {
            s.secs.0.iter_mut().for_each(|t| *t *= 0.42);
            s.slap.longer(0.8);
            s.under.1 *= 0.3;
        }
        _ => {}
    }
    s
}

/// How far the foot is up: the same two cymbals, from clamped to just touching
/// to apart.
fn foot(piece: Piece, s: Spec, k: &Knobs) -> Spec {
    let open = k.strike.clamp(-1.0, 1.0);
    let mut s = match piece {
        Piece::HatOpen if open < 0.0 => s.mix(&CLOSED_HAT, -0.8 * open),
        Piece::HatClosed if open > 0.0 => s.mix(&OPEN_HAT, 0.8 * open),
        _ => s,
    };
    let longer = match piece {
        Piece::HatPedal => span(k.y, 0.35, 1.0, 3.0) * 2f32.powf(open),
        Piece::HatOpen => 2f32.powf(0.9 * open.max(0.0)),
        _ => 2f32.powf(1.2 * open.min(0.0)),
    };
    s.secs.0.iter_mut().for_each(|t| *t *= longer);
    s.slap.longer(longer.powf(0.6));
    s
}

impl Spec {
    /// The same object, its modes this many times higher.
    fn lower(mut self, times: f32) -> Spec {
        if let super::struck::Shape::Plate { low, high, .. } = &mut self.shape {
            *low *= times;
            *high *= times;
        }
        self
    }
    /// Nearer the middle (dry, all thump) or the edge (thin, all ring).
    fn across(&mut self, to: f32) {
        self.strike = if to < 0.0 {
            self.strike * (1.0 + to.max(-1.0))
        } else {
            self.strike + (0.92 - self.strike) * to.min(1.0)
        };
    }
    /// The other head, up or down by up to a fifth. The further it is from the
    /// first, the less the two have to say to each other.
    fn lower_head(&mut self, to: f32) {
        let to = to.clamp(-1.0, 1.0);
        self.under.0 *= 2f32.powf(to * 7.0 / 12.0);
        self.under.1 = (self.under.1 + 0.35 * to.abs()).min(1.0);
    }
}
