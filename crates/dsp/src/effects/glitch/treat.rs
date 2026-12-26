//! **What can be done to a slice**, by name. How each sounds is
//! [`voice`](super::voice)'s business.

/// One treatment. The numbers are in saved patterns, and in the parameters
/// that hold each one's weight: they are for ever.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum Kind {
    #[default]
    Nothing,
    Reverse,
    Repeat,
    TapeStop,
    TapeStart,
    SpinBack,
    HalfSpeed,
    DoubleSpeed,
    Pitch,
    Shuffle,
    Gate,
    Crush,
    Filter,
    Comb,
    Pan,
    Silence,
}

/// How many there are, nothing among them.
pub const KINDS: usize = 16;

impl Kind {
    pub const ALL: [Kind; KINDS] = [
        Kind::Nothing,
        Kind::Reverse,
        Kind::Repeat,
        Kind::TapeStop,
        Kind::TapeStart,
        Kind::SpinBack,
        Kind::HalfSpeed,
        Kind::DoubleSpeed,
        Kind::Pitch,
        Kind::Shuffle,
        Kind::Gate,
        Kind::Crush,
        Kind::Filter,
        Kind::Comb,
        Kind::Pan,
        Kind::Silence,
    ];

    pub fn at(n: usize) -> Kind {
        Self::ALL.get(n).copied().unwrap_or_default()
    }

    pub const fn name(self) -> &'static str {
        match self {
            Kind::Nothing => "Nothing",
            Kind::Reverse => "Reverse",
            Kind::Repeat => "Repeat",
            Kind::TapeStop => "Tape stop",
            Kind::TapeStart => "Tape start",
            Kind::SpinBack => "Spin back",
            Kind::HalfSpeed => "Half speed",
            Kind::DoubleSpeed => "Double speed",
            Kind::Pitch => "Pitch jump",
            Kind::Shuffle => "Shuffle",
            Kind::Gate => "Gate",
            Kind::Crush => "Crush",
            Kind::Filter => "Filter",
            Kind::Comb => "Comb",
            Kind::Pan => "Pan",
            Kind::Silence => "Silence",
        }
    }

    /// The same for where there is little room.
    pub const fn short(self) -> &'static str {
        match self {
            Kind::Nothing => "-",
            Kind::Reverse => "Rev",
            Kind::Repeat => "Rpt",
            Kind::TapeStop => "Stop",
            Kind::TapeStart => "Start",
            Kind::SpinBack => "Spin",
            Kind::HalfSpeed => "Half",
            Kind::DoubleSpeed => "Dbl",
            Kind::Pitch => "Pitch",
            Kind::Shuffle => "Shuf",
            Kind::Gate => "Gate",
            Kind::Crush => "Crush",
            Kind::Filter => "Filt",
            Kind::Comb => "Comb",
            Kind::Pan => "Pan",
            Kind::Silence => "Mute",
        }
    }

    /// Whether its amount goes two ways from the middle: down and up, left and
    /// right.
    pub const fn both_ways(self) -> bool {
        matches!(self, Kind::Pitch | Kind::Filter | Kind::Pan)
    }

    /// What an amount of it means.
    pub const fn amount(self) -> &'static str {
        match self {
            Kind::Nothing => "",
            Kind::Reverse => "how much of the slice is turned round, from its end",
            Kind::Repeat => "how many times: from two to all there are",
            Kind::TapeStop => "how soon it stands still",
            Kind::TapeStart => "how long it takes to get going",
            Kind::SpinBack => "how fast it is spun",
            Kind::HalfSpeed => "how far down to half speed",
            Kind::DoubleSpeed => "how far up to double speed",
            Kind::Pitch => "down or up, from the middle",
            Kind::Shuffle => "how far back the other slice is",
            Kind::Gate => "how many times it is cut",
            Kind::Crush => "how much is left out",
            Kind::Filter => "closing or opening, from the middle",
            Kind::Comb => "how long it rings",
            Kind::Pan => "left or right, from the middle",
            Kind::Silence => "how much of the slice is silent, from its end",
        }
    }
}
