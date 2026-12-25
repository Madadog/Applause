//! **Ensembles of more than one kind of instrument**: a woodwind quintet, the
//! brass of an orchestra, the horns of a big band.
//!
//! Each part is one of the [`instruments`](super::instruments), whole: an oboe
//! in a quintet is the oboe there is. The parameters are about the instrument
//! of the first part, or whichever they are nearest to, and what has been
//! turned away from where that one has it is turned for everybody by as much
//! ([`Values::as_played_by`]).
//!
//! Who plays a note is settled by its pitch: each part has a range in which it
//! is at home ([`Part::home`]), and a chord goes from the lowest up.

use std::sync::LazyLock;

use super::instruments::INSTRUMENTS;
use super::params::{param as p, Values};

/// One part of an ensemble.
pub struct Part {
    pub name: &'static str,
    /// What they play: one of the instruments, by name; nothing, if it is
    /// whatever the parameters say.
    pub plays: &'static str,
    /// How many of so many players it has.
    pub share: f32,
    /// Where it is at home, in semitones.
    pub home: (f32, f32),
    /// Where it sits: from -1 to 1 across, and how many metres back.
    pub across: (f32, f32),
    pub back: f32,
    /// dB.
    pub loud: f32,
}

/// What somebody plays who plays what the parameters say.
const THE_SAME: Part = Part {
    name: "All of them",
    plays: "",
    share: 1.0,
    home: (0.0, 127.0),
    across: (-1.0, 1.0),
    back: 0.0,
    loud: 0.0,
};

macro_rules! parts {
    ($( $name:literal plays $plays:literal, $share:literal, $low:literal .. $high:literal,
        at $left:literal .. $right:literal, $back:literal back, $loud:literal dB; )*) => {
        &[$(Part {
            name: $name,
            plays: $plays,
            share: $share,
            home: ($low, $high),
            across: ($left, $right),
            back: $back,
            loud: $loud,
        },)*]
    };
}

/// A kind of ensemble.
pub struct Kind {
    pub name: &'static str,
    pub parts: &'static [Part],
}

/// **Permanent order.**
pub static KINDS: &[Kind] = &KINDS_ARE;

/// As a constant, for the names of them to be read when this is compiled.
pub const KINDS_ARE: [Kind; 14] = [
    Kind {
        name: "all alike",
        parts: &[THE_SAME],
    },
    Kind {
        name: "woodwind quintet",
        parts: parts! {
            "Flute" plays "Flute", 0.2, 67.0..98.0, at -0.9..-0.9, 0.0 back, 0.0 dB;
            "Oboe" plays "Oboe", 0.2, 62.0..89.0, at -0.4..-0.4, 0.5 back, -1.0 dB;
            "Clarinet" plays "Clarinet", 0.2, 55.0..86.0, at 0.4..0.4, 0.5 back, 0.0 dB;
            "Horn" plays "French Horn", 0.2, 43.0..74.0, at 0.0..0.0, 1.2 back, -1.0 dB;
            "Bassoon" plays "Bassoon", 0.2, 34.0..65.0, at 0.9..0.9, 0.0 back, 0.0 dB;
        },
    },
    Kind {
        name: "brass quintet",
        parts: parts! {
            "Trumpet" plays "Trumpet", 0.3, 62.0..86.0, at -0.9..-0.4, 0.0 back, 0.0 dB;
            "Second trumpet" plays "Trumpet", 0.1, 57.0..79.0, at 0.9..0.9, 0.0 back, -1.0 dB;
            "Horn" plays "French Horn", 0.2, 46.0..74.0, at 0.0..0.0, 0.8 back, 0.0 dB;
            "Trombone" plays "Trombone", 0.2, 40.0..67.0, at 0.45..0.45, 0.4 back, 0.0 dB;
            "Tuba" plays "Tuba", 0.2, 24.0..53.0, at -0.2..-0.2, 1.2 back, 0.0 dB;
        },
    },
    Kind {
        name: "saxophone quartet",
        parts: parts! {
            "Soprano" plays "Soprano Saxophone", 0.25, 62.0..87.0, at -0.9..-0.9, 0.0 back, 0.0 dB;
            "Alto" plays "Alto Saxophone", 0.25, 54.0..80.0, at -0.3..-0.3, 0.4 back, 0.0 dB;
            "Tenor" plays "Tenor Saxophone", 0.25, 47.0..74.0, at 0.35..0.35, 0.4 back, 0.0 dB;
            "Baritone" plays "Baritone Saxophone", 0.25, 36.0..66.0, at 0.9..0.9, 0.0 back, 0.0 dB;
        },
    },
    Kind {
        name: "big-band saxophones",
        parts: parts! {
            "Altos" plays "Alto, Jazz", 0.4, 56.0..80.0, at -0.6..0.3, 0.0 back, 0.0 dB;
            "Tenors" plays "Tenor, Jazz", 0.4, 47.0..74.0, at -1.0..0.7, 0.2 back, 0.0 dB;
            "Baritone" plays "Baritone Saxophone", 0.2, 36.0..62.0, at 1.0..1.0, 0.2 back, 0.0 dB;
        },
    },
    Kind {
        name: "horn section",
        parts: parts! {
            "Trumpet" plays "Trumpet, Lead", 0.3, 63.0..86.0, at -0.7..-0.2, 0.0 back, 0.0 dB;
            "Alto" plays "Alto, Jazz", 0.2, 57.0..79.0, at 0.2..0.4, 0.0 back, 0.0 dB;
            "Tenor" plays "Tenor, Jazz", 0.25, 48.0..73.0, at 0.6..0.9, 0.0 back, 0.0 dB;
            "Trombone" plays "Trombone", 0.25, 40.0..67.0, at -1.0..-0.8, 0.3 back, 0.0 dB;
        },
    },
    Kind {
        name: "flutes of every size",
        parts: parts! {
            "Piccolo" plays "Piccolo", 0.1, 79.0..105.0, at -0.9..-0.9, 0.0 back, -4.0 dB;
            "Flutes" plays "Flute", 0.45, 64.0..94.0, at -0.8..0.2, 0.0 back, 0.0 dB;
            "Altos" plays "Alto Flute", 0.25, 55.0..79.0, at 0.2..0.7, 0.4 back, 0.0 dB;
            "Basses" plays "Bass Flute", 0.2, 48.0..69.0, at 0.6..1.0, 0.8 back, 1.0 dB;
        },
    },
    Kind {
        name: "recorder consort",
        parts: parts! {
            "Soprano" plays "Soprano Recorder", 0.25, 74.0..98.0, at -0.8..-0.8, 0.0 back, -3.0 dB;
            "Alto" plays "Alto Recorder", 0.25, 66.0..91.0, at -0.3..-0.3, 0.2 back, -1.0 dB;
            "Tenor" plays "Tenor Recorder", 0.25, 60.0..81.0, at 0.3..0.3, 0.2 back, 0.0 dB;
            "Bass" plays "Bass Recorder", 0.25, 53.0..74.0, at 0.8..0.8, 0.0 back, 1.0 dB;
        },
    },
    Kind {
        name: "clarinet choir",
        parts: parts! {
            "Little" plays "Little Clarinet", 0.1, 70.0..96.0, at -0.9..-0.9, 0.0 back, -3.0 dB;
            "Clarinets" plays "Clarinet", 0.5, 52.0..86.0, at -0.8..0.4, 0.0 back, 0.0 dB;
            "Bass" plays "Bass Clarinet", 0.25, 36.0..64.0, at 0.4..0.9, 0.4 back, 0.0 dB;
            "Contrabass" plays "Contrabass Clarinet", 0.15, 24.0..48.0, at 0.9..0.9, 1.0 back, 0.0 dB;
        },
    },
    Kind {
        name: "orchestral woodwinds",
        parts: parts! {
            "Flutes" plays "Flute", 0.25, 67.0..98.0, at -0.6..-0.1, 0.0 back, 0.0 dB;
            "Oboes" plays "Oboe", 0.25, 60.0..89.0, at 0.1..0.6, 0.0 back, -1.0 dB;
            "Clarinets" plays "Clarinet", 0.25, 50.0..86.0, at -0.6..-0.1, 1.2 back, 0.0 dB;
            "Bassoons" plays "Bassoon", 0.25, 34.0..65.0, at 0.1..0.6, 1.2 back, 0.0 dB;
        },
    },
    Kind {
        name: "orchestral brass",
        parts: parts! {
            "Trumpets" plays "Trumpet", 0.27, 60.0..86.0, at -0.1..0.35, 0.8 back, -1.0 dB;
            "Horns" plays "French Horn", 0.36, 43.0..74.0, at -1.0..-0.4, 0.0 back, 0.0 dB;
            "Trombones" plays "Trombone", 0.27, 38.0..67.0, at 0.4..0.8, 0.8 back, 0.0 dB;
            "Tuba" plays "Tuba", 0.1, 24.0..50.0, at 1.0..1.0, 0.6 back, 0.0 dB;
        },
    },
    Kind {
        name: "brass band",
        parts: parts! {
            "Cornets" plays "Cornet", 0.38, 58.0..84.0, at -1.0..-0.3, 0.0 back, 0.0 dB;
            "Flugelhorn" plays "Flugelhorn", 0.06, 54.0..79.0, at 0.0..0.0, 0.6 back, 0.0 dB;
            "Tenor horns" plays "Tenor Horn", 0.18, 49.0..72.0, at -0.2..0.3, 0.4 back, 0.0 dB;
            "Euphoniums" plays "Euphonium", 0.14, 40.0..67.0, at 0.4..0.7, 0.0 back, 0.0 dB;
            "Trombones" plays "Trombone", 0.12, 40.0..65.0, at 0.7..1.0, 0.0 back, -1.5 dB;
            "Basses" plays "Tuba", 0.12, 22.0..50.0, at -0.1..0.6, 1.4 back, 0.0 dB;
        },
    },
    Kind {
        name: "cornetts and sackbuts",
        parts: parts! {
            "Cornetts" plays "Cornett", 0.4, 57.0..84.0, at -0.8..-0.2, 0.0 back, 0.0 dB;
            "Sackbuts" plays "Sackbut", 0.4, 45.0..69.0, at 0.1..0.6, 0.2 back, 0.0 dB;
            "Bass sackbut" plays "Bass Trombone", 0.2, 29.0..55.0, at 0.9..0.9, 0.2 back, -2.0 dB;
        },
    },
    Kind {
        name: "wind band",
        parts: parts! {
            "Flutes" plays "Flute", 0.14, 72.0..98.0, at -1.0..-0.6, 0.0 back, 0.0 dB;
            "Clarinets" plays "Clarinet", 0.24, 58.0..88.0, at -0.8..-0.1, 0.4 back, 0.0 dB;
            "Alto saxophones" plays "Alto Saxophone", 0.1, 52.0..78.0, at 0.1..0.4, 0.4 back, -1.0 dB;
            "Trumpets" plays "Trumpet", 0.14, 58.0..86.0, at 0.0..0.5, 1.4 back, -1.0 dB;
            "Horns" plays "French Horn", 0.13, 45.0..72.0, at -0.6..-0.2, 1.4 back, 0.0 dB;
            "Trombones" plays "Trombone", 0.12, 38.0..65.0, at 0.5..0.9, 1.4 back, -1.0 dB;
            "Tubas" plays "Tuba", 0.13, 22.0..50.0, at 0.6..1.0, 0.6 back, 0.0 dB;
        },
    },
];

/// The most parts any of them has.
pub const PARTS: usize = 8;

impl Kind {
    /// How many of `n` players are in each part: one to each that there is
    /// anybody for, from the first, and the others by their shares.
    pub fn divide(&self, n: usize) -> [usize; PARTS] {
        let mut out = [0usize; PARTS];
        let parts = &self.parts[..self.parts.len().min(PARTS)];
        let mut left = n;
        for o in out[..parts.len()].iter_mut() {
            *o = usize::from(left > 0);
            left = left.saturating_sub(1);
        }
        while left > 0 {
            let short = |k: &usize| parts[*k].share * n as f32 - out[*k] as f32;
            let most = (0..parts.len()).max_by(|a, b| short(a).total_cmp(&short(b)));
            out[most.unwrap_or(0)] += 1;
            left -= 1;
        }
        out
    }

    /// Which part player `who` of `n` is in, by number, which of it, and of
    /// how many.
    pub fn place(&self, who: usize, n: usize) -> (usize, usize, usize) {
        let mut at = who;
        for (part, many) in self.divide(n).into_iter().enumerate() {
            if at < many {
                return (part, at, many);
            }
            at -= many;
        }
        (0, 0, 1)
    }

    pub fn part(&self, who: usize, n: usize) -> (&'static Part, usize, usize) {
        let (part, nth, of) = self.place(who, n);
        (&self.parts[part], nth, of)
    }
}

/// Everything everybody can play, as parameters, worked out before anybody
/// does: see [`ready`].
struct Known {
    /// In the order of the instruments.
    instruments: Vec<Values>,
    /// For every kind, for every part, which of them it plays.
    parts: Vec<Vec<usize>>,
}

static KNOWN: LazyLock<Known> = LazyLock::new(|| {
    let instruments: Vec<_> = INSTRUMENTS
        .iter()
        .map(|i| Values::of(&i.params()))
        .collect();
    let named = |name: &str| INSTRUMENTS.iter().position(|i| i.name == name);
    let parts = KINDS.iter().map(|k| {
        let plays = k.parts.iter().map(|p| named(p.plays).unwrap_or(0));
        plays.collect()
    });
    Known {
        parts: parts.collect(),
        instruments,
    }
});

/// Have it all worked out: not for the audio thread, which only looks things
/// up in it.
pub fn ready() {
    LazyLock::force(&KNOWN);
}

/// What everybody plays who is in an ensemble of `kind`, if they are not alike.
pub fn everything(kind: usize) -> impl Iterator<Item = &'static Values> {
    let parts = KNOWN.parts.get(kind).filter(|p| p.len() > 1);
    parts.into_iter().flatten().map(|n| &KNOWN.instruments[*n])
}

/// Which instrument `v` is nearest to: the one it has most in common with, and
/// of those the first.
pub fn nearest(v: &Values) -> &'static Values {
    let all = &KNOWN.instruments;
    let best = all.iter().enumerate().max_by_key(|(n, i)| {
        let same = v.in_common(i);
        (same, usize::MAX - n)
    });
    best.map_or(&all[0], |b| b.1)
}

/// What somebody in part `part` of `kind` plays, where the parameters stand
/// where `v` has them, and how much louder in dB than the one they are about.
/// `first` is what [`nearest`] has for `v`.
pub fn played(v: &Values, first: &Values, kind: usize, part: usize) -> (Values, f32) {
    if KINDS[kind].parts.len() < 2 {
        return (v.clone(), 0.0);
    }
    let theirs = &KNOWN.instruments[KNOWN.parts[kind][part]];
    // Each was measured by itself, and is as loud as it was measured to be.
    let trim = theirs.get(p::VOLUME) - KNOWN.instruments[KNOWN.parts[kind][0]].get(p::VOLUME);
    (v.as_played_by(first, theirs), trim)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::winds::instruments::Instrument;

    #[test]
    fn everybody_is_in_a_part_and_every_part_has_somebody_if_there_are_enough() {
        for k in KINDS {
            assert!(k.parts.len() <= PARTS);
            for n in 1..=16 {
                let many = k.divide(n);
                assert_eq!(many.iter().sum::<usize>(), n, "{} of {n}", k.name);
                let there = many.iter().filter(|m| **m > 0).count();
                assert_eq!(there, n.min(k.parts.len()), "{} of {n}", k.name);
            }
        }
        assert_eq!(&KINDS[1].divide(5)[..5], &[1, 1, 1, 1, 1]);
        assert_eq!(&KINDS[10].divide(11)[..4], &[3, 4, 3, 1]);
    }

    #[test]
    fn every_part_plays_something_there_is_and_can_play_what_is_its_own() {
        for k in KINDS.iter().skip(1) {
            for part in k.parts {
                let i = Instrument::named(part.plays);
                let i = i.unwrap_or_else(|| panic!("{}: no {}", k.name, part.plays));
                let v = Values::of(&i.params());
                let (low, high) = (v.get(p::LOWEST), v.get(p::HIGHEST));
                assert!(
                    part.home.0 >= low && part.home.1 <= high,
                    "{}: {} from {low} to {high}",
                    k.name,
                    part.name
                );
            }
        }
    }

    #[test]
    fn there_is_somebody_at_home_wherever_an_ensemble_can_play() {
        for k in KINDS.iter().skip(1) {
            let low = k.parts.iter().map(|p| p.home.0).fold(127.0, f32::min);
            let high = k.parts.iter().map(|p| p.home.1).fold(0.0, f32::max);
            for pitch in low as i32..=high as i32 {
                let at_home = |p: &Part| (p.home.0..=p.home.1).contains(&(pitch as f32));
                assert!(k.parts.iter().any(at_home), "{}: {pitch}", k.name);
            }
        }
    }
}
