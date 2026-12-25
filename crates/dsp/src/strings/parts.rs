//! **Ensembles of more than one kind of instrument**: a string orchestra, a
//! quartet, and what else is a family of one shape in several sizes.
//!
//! The parameters describe one instrument, which is the one the first part
//! plays. What another part has instead is its strings and its body, and how
//! much longer its strings ring and nearer the bridge it is bowed, as *times* or
//! *more* than the parameters say: so that every knob still turns all of them.
//!
//! Who plays a note is settled by its pitch: each part has a range in which it
//! is at home ([`Part::home`]), and a chord goes from the basses up.
//!
//! The numbers of the fiddles are those of the solo instruments in
//! [`instruments`](super::instruments), against the violin's. The sizes of the
//! others are from how long their strings are; nobody has measured a
//! contrabass balalaika for this.

use super::params::{Settings, NECK_STRINGS};

/// One part of an ensemble.
pub struct Part {
    pub name: &'static str,
    /// How many of so many players it has.
    pub share: f32,
    /// Its open strings; none, if they are what the parameters say.
    pub strings: &'static [f32],
    /// Its body, by number, and how large against what the parameters say.
    pub body: Option<usize>,
    pub size: f32,
    /// Times as long as the first part's strings ring, and as stiff.
    pub ring: f32,
    pub stiff: f32,
    /// Times as far from the bridge, and how much more pressure, under a bow.
    pub place: f32,
    pub press: f32,
    /// Times as fast and as deep a vibrato, and as long to begin.
    pub shake: (f32, f32),
    pub swell: f32,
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
    share: 1.0,
    strings: &[],
    body: None,
    size: 1.0,
    ring: 1.0,
    stiff: 1.0,
    place: 1.0,
    press: 0.0,
    shake: (1.0, 1.0),
    swell: 1.0,
    home: (0.0, 127.0),
    across: (-1.0, 1.0),
    back: 0.0,
    loud: 0.0,
};

const VIOLINS: Part = Part {
    name: "First violins",
    share: 0.28,
    strings: &[55.0, 62.0, 69.0, 76.0],
    body: Some(8),
    home: (66.0, 100.0),
    across: (-1.0, -0.5),
    ..THE_SAME
};
const SECONDS: Part = Part {
    name: "Second violins",
    share: 0.24,
    home: (55.0, 86.0),
    across: (-0.4, 0.05),
    back: 0.8,
    ..VIOLINS
};
const VIOLAS: Part = Part {
    name: "Violas",
    share: 0.19,
    strings: &[48.0, 55.0, 62.0, 69.0],
    body: Some(9),
    ring: 1.2,
    shake: (0.95, 1.0),
    swell: 1.15,
    home: (48.0, 77.0),
    across: (0.12, 0.45),
    back: 1.0,
    loud: 0.2,
    ..THE_SAME
};
const CELLOS: Part = Part {
    name: "Cellos",
    share: 0.18,
    strings: &[36.0, 43.0, 50.0, 57.0],
    body: Some(10),
    ring: 1.15,
    place: 0.73,
    press: 0.24,
    shake: (0.9, 0.9),
    swell: 1.1,
    home: (36.0, 67.0),
    across: (0.45, 0.9),
    back: 0.4,
    ..THE_SAME
};
const BASSES: Part = Part {
    name: "Double basses",
    share: 0.11,
    strings: &[28.0, 33.0, 38.0, 43.0],
    body: Some(11),
    ring: 0.95,
    stiff: 2.0,
    place: 0.73,
    press: 0.25,
    shake: (0.8, 0.6),
    swell: 1.3,
    home: (28.0, 47.0),
    across: (0.7, 1.0),
    back: 2.5,
    loud: -0.5,
    ..THE_SAME
};

const MANDOLINS: Part = Part {
    name: "Mandolins",
    share: 0.45,
    strings: &[55.0, 62.0, 69.0, 76.0],
    body: Some(5),
    home: (60.0, 96.0),
    across: (-1.0, 0.1),
    ..THE_SAME
};
const MANDOLAS: Part = Part {
    name: "Mandolas",
    share: 0.25,
    strings: &[48.0, 55.0, 62.0, 69.0],
    size: 1.18,
    ring: 1.1,
    home: (48.0, 74.0),
    across: (0.15, 0.6),
    back: 0.8,
    ..MANDOLINS
};
const MANDOCELLOS: Part = Part {
    name: "Mandocellos",
    share: 0.2,
    strings: &[36.0, 43.0, 50.0, 57.0],
    size: 1.5,
    ring: 1.25,
    stiff: 1.3,
    home: (36.0, 62.0),
    across: (0.55, 0.95),
    back: 1.0,
    ..MANDOLINS
};
const MANDOBASS: Part = Part {
    name: "Mandobass",
    share: 0.1,
    strings: &[28.0, 33.0, 38.0, 43.0],
    size: 2.1,
    ring: 1.2,
    stiff: 1.8,
    home: (28.0, 45.0),
    across: (0.6, 0.9),
    back: 2.0,
    ..MANDOLINS
};

const PRIMAS: Part = Part {
    name: "Primas",
    share: 0.4,
    strings: &[64.0, 64.0, 69.0],
    home: (64.0, 96.0),
    across: (-1.0, 0.0),
    ..THE_SAME
};
const SECUNDAS: Part = Part {
    name: "Secundas",
    share: 0.2,
    strings: &[57.0, 57.0, 62.0],
    size: 1.2,
    ring: 1.1,
    home: (57.0, 76.0),
    across: (0.0, 0.4),
    back: 0.8,
    ..THE_SAME
};
const ALTOS: Part = Part {
    name: "Altos",
    share: 0.15,
    strings: &[52.0, 52.0, 57.0],
    size: 1.4,
    ring: 1.2,
    home: (52.0, 70.0),
    across: (0.4, 0.8),
    back: 1.0,
    ..THE_SAME
};
const BALALAIKA_BASSES: Part = Part {
    name: "Basses",
    share: 0.15,
    strings: &[40.0, 45.0, 50.0],
    size: 2.0,
    ring: 1.3,
    stiff: 1.5,
    home: (40.0, 58.0),
    across: (0.5, 0.9),
    back: 1.4,
    ..THE_SAME
};
const CONTRABASSES: Part = Part {
    name: "Contrabasses",
    share: 0.1,
    strings: &[28.0, 33.0, 38.0],
    size: 2.8,
    ring: 1.3,
    stiff: 2.0,
    home: (28.0, 45.0),
    across: (-0.3, 0.2),
    back: 2.4,
    ..THE_SAME
};

/// A kind of ensemble.
pub struct Kind {
    pub name: &'static str,
    pub parts: &'static [Part],
}

/// **Permanent order.**
pub static KINDS: &[Kind] = &KINDS_ARE;

/// As a constant, for the names of them to be read when this is compiled.
pub const KINDS_ARE: [Kind; 5] = [
    Kind {
        name: "all alike",
        parts: &[THE_SAME],
    },
    Kind {
        name: "string orchestra",
        parts: &[VIOLINS, SECONDS, VIOLAS, CELLOS, BASSES],
    },
    Kind {
        name: "string quartet",
        parts: &[
            Part {
                share: 0.25,
                home: (64.0, 100.0),
                across: (-0.9, -0.9),
                ..VIOLINS
            },
            Part {
                share: 0.25,
                home: (55.0, 86.0),
                across: (-0.35, -0.35),
                back: 0.5,
                ..VIOLINS
            },
            Part {
                share: 0.25,
                across: (0.35, 0.35),
                back: 0.5,
                ..VIOLAS
            },
            Part {
                share: 0.25,
                across: (0.9, 0.9),
                back: 0.0,
                ..CELLOS
            },
        ],
    },
    Kind {
        name: "mandolin orchestra",
        parts: &[MANDOLINS, MANDOLAS, MANDOCELLOS, MANDOBASS],
    },
    Kind {
        name: "balalaika orchestra",
        parts: &[PRIMAS, SECUNDAS, ALTOS, BALALAIKA_BASSES, CONTRABASSES],
    },
];

impl Kind {
    /// How many of `n` players are in each part: one to each that there is
    /// anybody for, from the first, and the others by their shares.
    pub fn divide(&self, n: usize) -> [usize; 8] {
        let mut out = [0usize; 8];
        let parts = &self.parts[..self.parts.len().min(8)];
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

    /// Which part player `who` of `n` is in, which of it, and of how many.
    pub fn part(&self, who: usize, n: usize) -> (&'static Part, usize, usize) {
        let mut at = who;
        for (part, many) in self.parts.iter().zip(self.divide(n)) {
            if at < many {
                return (part, at, many);
            }
            at -= many;
        }
        (&self.parts[0], 0, 1)
    }
}

impl Part {
    /// The settings of somebody who plays this and not what they say.
    pub fn dress(&self, s: &mut Settings) {
        if !self.strings.is_empty() {
            s.strings.open = [0.0; NECK_STRINGS];
            s.strings.n = self.strings.len();
            s.strings.drones = 0;
            s.strings.open[..self.strings.len()].copy_from_slice(self.strings);
        }
        if let Some(body) = self.body {
            s.body.kind = body;
        }
        s.body.size *= self.size;
        s.ring *= self.ring;
        s.stiff *= self.stiff;
        s.place = (s.place * self.place).clamp(0.005, 0.5);
        s.bow_pressure = (s.bow_pressure + self.press).clamp(0.0, 1.0);
        s.vibrato_rate *= self.shake.0;
        s.vibrato *= self.shake.1;
        s.swell *= self.swell;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::strings::body::WOODS;

    #[test]
    fn everybody_is_in_a_part_and_every_part_has_somebody_if_there_are_enough() {
        for k in KINDS {
            for n in 1..=16 {
                let many = k.divide(n);
                assert_eq!(many.iter().sum::<usize>(), n, "{} of {n}", k.name);
                let there = many.iter().filter(|m| **m > 0).count();
                assert_eq!(there, n.min(k.parts.len()), "{} of {n}", k.name);
            }
            let bodies = k.parts.iter().filter_map(|p| p.body);
            assert!(bodies.into_iter().all(|b| b < WOODS.len()));
        }
        assert_eq!(&KINDS[1].divide(16)[..5], &[4, 4, 3, 3, 2]);
        assert_eq!(&KINDS[2].divide(4)[..4], &[1, 1, 1, 1]);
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
            for p in k.parts {
                let low = p.strings.iter().copied().fold(127.0, f32::min);
                assert!(p.home.0 >= low, "{}: {}", k.name, p.name);
            }
        }
    }
}
