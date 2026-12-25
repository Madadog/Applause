//! Where a drum is written: which line, which notehead, and whose it is, the
//! hands' or the feet's. The places are the ones the Percussive Arts Society
//! recommends and most drum books use.

use crate::drums::{Family, Piece};

/// The shape of a notehead.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Shape {
    #[default]
    Round,
    /// Cymbals and hats.
    Cross,
    /// A cross in a ring: an open hat.
    Ringed,
    /// A bell, a cowbell.
    Diamond,
    /// Everything else that is shaken, scraped or struck.
    Triangle,
}

/// Where one drum goes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Place {
    /// 0 on the bottom line, 8 on the top one.
    pub pos: i16,
    pub shape: Shape,
    /// Played with a foot, so written stem down.
    pub foot: bool,
}

/// Which drum each note number plays: what a kit's map comes down to.
pub type KitMap = [Option<Piece>; 128];

/// General MIDI's, for a kit that has not said otherwise.
pub fn general_midi() -> KitMap {
    std::array::from_fn(|n| Piece::from_gm(n as u8))
}

pub fn place(piece: Option<Piece>) -> Place {
    use Piece::*;
    let hand = |pos, shape| Place {
        pos,
        shape,
        foot: false,
    };
    let Some(piece) = piece else {
        return hand(5, Shape::Triangle);
    };
    match piece {
        Kick => Place {
            pos: 1,
            shape: Shape::Round,
            foot: true,
        },
        KickAlt => Place {
            pos: 0,
            shape: Shape::Round,
            foot: true,
        },
        HatPedal => Place {
            pos: -1,
            shape: Shape::Cross,
            foot: true,
        },
        Snare | SnareAlt => hand(5, Shape::Round),
        SideStick => hand(5, Shape::Cross),
        Clap => hand(5, Shape::Diamond),
        TomFloorLow => hand(2, Shape::Round),
        TomFloorHigh => hand(3, Shape::Round),
        TomLow => hand(4, Shape::Round),
        TomLowMid => hand(5, Shape::Triangle),
        TomHighMid => hand(6, Shape::Round),
        TomHigh => hand(7, Shape::Round),
        HatClosed => hand(9, Shape::Cross),
        HatOpen => hand(9, Shape::Ringed),
        Ride | RideAlt => hand(8, Shape::Cross),
        RideBell => hand(8, Shape::Diamond),
        Crash => hand(10, Shape::Cross),
        CrashAlt => hand(11, Shape::Cross),
        Splash => hand(12, Shape::Cross),
        China => hand(12, Shape::Ringed),
        Cowbell => hand(7, Shape::Diamond),
        Tambourine => hand(7, Shape::Triangle),
        _ => match piece.family() {
            Family::Percussion => hand(6, Shape::Triangle),
            _ => hand(5, Shape::Round),
        },
    }
}

/// Which drum a note written at `pos` is: the plainest of those written there,
/// or at the nearest place that has one.
pub fn drum_at(kit: &KitMap, pos: i16) -> Option<u8> {
    (0..128u8)
        .filter(|n| kit[*n as usize].is_some())
        .map(|n| (n, place(kit[n as usize])))
        .min_by_key(|(n, p)| ((p.pos - pos).abs(), p.shape as u8, *n))
        .map(|(n, _)| n)
}

/// The drum written `n` places up from this one, counting only places that
/// have a drum.
pub fn step(kit: &KitMap, pitch: u8, n: i32) -> u8 {
    let mut at = place(kit[pitch.min(127) as usize]).pos;
    let up = n.signum() as i16;
    let has = |pos: i16| kit.iter().any(|p| p.is_some() && place(*p).pos == pos);
    for _ in 0..n.abs() {
        match (1..20).map(|d| at + d * up).find(|pos| has(*pos)) {
            Some(next) => at = next,
            None => break,
        }
    }
    if at == place(kit[pitch.min(127) as usize]).pos {
        return pitch;
    }
    drum_at(kit, at).unwrap_or(pitch)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn up_the_staff_from_the_snare_are_the_toms_and_then_the_hat() {
        let kit = general_midi();
        let names = |n: u8| Piece::from_gm(n).unwrap();
        assert_eq!(drum_at(&kit, 5).map(names), Some(Piece::Snare));
        assert_eq!(drum_at(&kit, 9).map(names), Some(Piece::HatClosed));
        let snare = drum_at(&kit, 5).unwrap();
        assert_eq!(names(step(&kit, snare, 1)), Piece::TomHighMid);
        assert_eq!(names(step(&kit, snare, 4)), Piece::HatClosed);
        assert_eq!(step(&kit, snare, 0), snare);
        assert_eq!(step(&kit, snare, 40), step(&kit, snare, 41), "it stops");
    }

    #[test]
    fn no_two_drums_of_a_kit_look_the_same() {
        let mut seen = std::collections::BTreeMap::new();
        for piece in Piece::ALL {
            // The two snares are one line, and so are the two rides.
            let spare = matches!(piece, Piece::SnareAlt | Piece::RideAlt);
            if spare || piece.family() == Family::Percussion {
                continue;
            }
            let p = place(Some(*piece));
            let twin = seen.insert((p.pos, p.shape as u8), piece.name());
            assert_eq!(twin, None, "{} is written as {twin:?}", piece.name());
        }
    }

    #[test]
    fn feet_are_the_kick_and_the_pedal() {
        let feet: Vec<_> = (Piece::ALL.iter())
            .filter(|p| place(Some(**p)).foot)
            .map(|p| p.name())
            .collect();
        assert_eq!(feet, ["Acoustic Kick", "Kick", "Pedal Hat"]);
    }
}
