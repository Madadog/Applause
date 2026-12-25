//! What a drum *is*, whatever number a kit gives it.
//!
//! General MIDI says a kick is note 36, and plenty of drum instruments
//! disagree. A [`Piece`] is the drum itself; a number is how one kit spells it.
//! A [`DrumMap`] is that spelling written down: which number plays which piece,
//! in the order a drummer would list them.

mod guess;
pub mod map;

pub use guess::guess;
pub use map::{DrumMap, Landing, Lane};

use serde::{Deserialize, Serialize};

/// Broad kinds of drum — what "one track for the cymbals" means.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
pub enum Family {
    Kick,
    Snare,
    Hats,
    Toms,
    Cymbals,
    Percussion,
}

impl Family {
    pub const ALL: [Family; 6] = [
        Family::Kick,
        Family::Snare,
        Family::Hats,
        Family::Toms,
        Family::Cymbals,
        Family::Percussion,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Family::Kick => "Kick",
            Family::Snare => "Snare",
            Family::Hats => "Hats",
            Family::Toms => "Toms",
            Family::Cymbals => "Cymbals",
            Family::Percussion => "Percussion",
        }
    }
}

macro_rules! pieces {
    ($($piece:ident = $note:literal, $family:ident, $name:literal;)+) => {
        /// One drum, or one way of striking it. The General MIDI percussion
        /// set, which is what most kits are a superset or a rearrangement of.
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
        pub enum Piece { $($piece,)+ }

        impl Piece {
            pub const ALL: &'static [Piece] = &[$(Piece::$piece,)+];

            /// The General MIDI note number (channel 10's map).
            pub const fn gm(self) -> u8 {
                match self { $(Piece::$piece => $note,)+ }
            }

            pub const fn name(self) -> &'static str {
                match self { $(Piece::$piece => $name,)+ }
            }

            pub const fn family(self) -> Family {
                match self { $(Piece::$piece => Family::$family,)+ }
            }
        }
    };
}

pieces! {
    KickAlt = 35, Kick, "Acoustic Kick";
    Kick = 36, Kick, "Kick";
    SideStick = 37, Snare, "Side Stick";
    Snare = 38, Snare, "Snare";
    Clap = 39, Snare, "Clap";
    SnareAlt = 40, Snare, "Electric Snare";
    TomFloorLow = 41, Toms, "Low Floor Tom";
    HatClosed = 42, Hats, "Closed Hat";
    TomFloorHigh = 43, Toms, "High Floor Tom";
    HatPedal = 44, Hats, "Pedal Hat";
    TomLow = 45, Toms, "Low Tom";
    HatOpen = 46, Hats, "Open Hat";
    TomLowMid = 47, Toms, "Low-Mid Tom";
    TomHighMid = 48, Toms, "High-Mid Tom";
    Crash = 49, Cymbals, "Crash";
    TomHigh = 50, Toms, "High Tom";
    Ride = 51, Cymbals, "Ride";
    China = 52, Cymbals, "China";
    RideBell = 53, Cymbals, "Ride Bell";
    Tambourine = 54, Percussion, "Tambourine";
    Splash = 55, Cymbals, "Splash";
    Cowbell = 56, Percussion, "Cowbell";
    CrashAlt = 57, Cymbals, "Crash 2";
    Vibraslap = 58, Percussion, "Vibraslap";
    RideAlt = 59, Cymbals, "Ride 2";
    BongoHigh = 60, Percussion, "High Bongo";
    BongoLow = 61, Percussion, "Low Bongo";
    CongaMute = 62, Percussion, "Mute Conga";
    CongaHigh = 63, Percussion, "High Conga";
    CongaLow = 64, Percussion, "Low Conga";
    TimbaleHigh = 65, Percussion, "High Timbale";
    TimbaleLow = 66, Percussion, "Low Timbale";
    AgogoHigh = 67, Percussion, "High Agogo";
    AgogoLow = 68, Percussion, "Low Agogo";
    Cabasa = 69, Percussion, "Cabasa";
    Maracas = 70, Percussion, "Maracas";
    WhistleShort = 71, Percussion, "Short Whistle";
    WhistleLong = 72, Percussion, "Long Whistle";
    GuiroShort = 73, Percussion, "Short Guiro";
    GuiroLong = 74, Percussion, "Long Guiro";
    Claves = 75, Percussion, "Claves";
    WoodblockHigh = 76, Percussion, "High Woodblock";
    WoodblockLow = 77, Percussion, "Low Woodblock";
    CuicaMute = 78, Percussion, "Mute Cuica";
    CuicaOpen = 79, Percussion, "Open Cuica";
    TriangleMute = 80, Percussion, "Mute Triangle";
    TriangleOpen = 81, Percussion, "Open Triangle";
    Shaker = 82, Percussion, "Shaker";
}

impl Piece {
    /// The drum General MIDI plays for a note number, if it names one.
    pub fn from_gm(note: u8) -> Option<Piece> {
        Piece::ALL.iter().copied().find(|p| p.gm() == note)
    }

    /// The pieces that are one object in the real world, so that one ends the
    /// other: an open hat is stopped by a closed one. General MIDI's exclusive
    /// classes. Two instruments cannot do it to each other, which is why
    /// splitting a kit keeps these together.
    pub const fn choke(self) -> Option<u8> {
        use Piece as P;
        match self {
            P::HatClosed | P::HatPedal | P::HatOpen => Some(1),
            P::WhistleShort | P::WhistleLong => Some(2),
            P::GuiroShort | P::GuiroLong => Some(3),
            P::CuicaMute | P::CuicaOpen => Some(4),
            P::TriangleMute | P::TriangleOpen => Some(5),
            _ => None,
        }
    }

    /// What to play instead on a kit that has no such drum, nearest first:
    /// the same thing struck another way, then its neighbours, then whatever
    /// keeps the same job in a groove (time on a shaker is time on a hat).
    pub const fn instead(self) -> &'static [Piece] {
        use Piece as P;
        match self {
            P::KickAlt => &[P::Kick],
            P::Kick => &[P::KickAlt],
            P::SideStick => &[P::SnareAlt, P::Snare],
            P::Snare => &[P::SnareAlt],
            P::Clap => &[P::SnareAlt, P::Snare],
            P::SnareAlt => &[P::Snare],
            P::HatClosed => &[P::HatPedal, P::Shaker, P::Ride],
            P::HatPedal => &[P::HatClosed, P::Shaker],
            P::HatOpen => &[P::HatClosed, P::CrashAlt, P::Crash],
            P::TomHigh => &[P::TomHighMid, P::TomLowMid, P::TomLow, P::TomFloorHigh],
            P::TomHighMid => &[P::TomHigh, P::TomLowMid, P::TomLow, P::TomFloorHigh],
            P::TomLowMid => &[P::TomLow, P::TomHighMid, P::TomHigh, P::TomFloorHigh],
            P::TomLow => &[P::TomLowMid, P::TomFloorHigh, P::TomHighMid, P::TomFloorLow],
            P::TomFloorHigh => &[P::TomFloorLow, P::TomLow, P::TomLowMid],
            P::TomFloorLow => &[P::TomFloorHigh, P::TomLow, P::TomLowMid],
            P::Crash => &[P::CrashAlt, P::Splash, P::China, P::Ride],
            P::CrashAlt => &[P::Crash, P::China, P::Splash, P::Ride],
            P::Splash => &[P::CrashAlt, P::Crash],
            P::China => &[P::CrashAlt, P::Crash],
            P::Ride => &[P::RideAlt, P::RideBell, P::HatClosed],
            P::RideAlt => &[P::Ride, P::RideBell, P::HatClosed],
            P::RideBell => &[P::Ride, P::RideAlt, P::Cowbell],
            P::Tambourine => &[P::Shaker, P::HatClosed],
            P::Shaker => &[P::Cabasa, P::Maracas, P::Tambourine, P::HatClosed],
            P::Cabasa | P::Maracas => &[P::Shaker, P::HatClosed],
            P::Cowbell => &[P::AgogoLow, P::RideBell],
            P::AgogoHigh => &[P::AgogoLow, P::Cowbell],
            P::AgogoLow => &[P::AgogoHigh, P::Cowbell],
            P::Claves => &[P::WoodblockHigh, P::SideStick],
            P::WoodblockHigh => &[P::WoodblockLow, P::Claves, P::SideStick],
            P::WoodblockLow => &[P::WoodblockHigh, P::Claves, P::SideStick],
            P::BongoHigh => &[P::BongoLow, P::CongaHigh, P::TomHigh],
            P::BongoLow => &[P::BongoHigh, P::CongaLow, P::TomLowMid],
            P::CongaMute => &[P::CongaHigh, P::BongoHigh, P::TomHigh],
            P::CongaHigh => &[P::CongaMute, P::CongaLow, P::BongoHigh, P::TomHighMid],
            P::CongaLow => &[P::CongaHigh, P::BongoLow, P::TomLow],
            P::TimbaleHigh => &[P::TimbaleLow, P::TomHigh],
            P::TimbaleLow => &[P::TimbaleHigh, P::TomLowMid],
            P::WhistleShort => &[P::WhistleLong],
            P::WhistleLong => &[P::WhistleShort],
            P::GuiroShort => &[P::GuiroLong, P::Cabasa],
            P::GuiroLong => &[P::GuiroShort, P::Cabasa],
            P::CuicaMute => &[P::CuicaOpen],
            P::CuicaOpen => &[P::CuicaMute],
            P::TriangleMute => &[P::TriangleOpen, P::RideBell],
            P::TriangleOpen => &[P::TriangleMute, P::RideBell],
            P::Vibraslap => &[],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_piece_has_a_note_of_its_own_and_comes_back_from_it() {
        for &p in Piece::ALL {
            assert_eq!(Piece::from_gm(p.gm()), Some(p), "{}", p.name());
        }
        assert_eq!(Piece::from_gm(60), Some(Piece::BongoHigh));
        assert_eq!(Piece::from_gm(12), None);
    }
}
