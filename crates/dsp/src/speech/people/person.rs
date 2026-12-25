//! **Who is singing.** No two of them are one person at two pitches: a throat
//! is longer or shorter, the folds are thick or thin and change over at
//! different notes, and everybody's resonances are a little off where the book
//! has them. How late they are, how far out and how they shake is
//! [`crowd`](crate::crowd)'s.

use crate::crowd::{self, Crowd, Seats};

/// A kind of voice, as a choir has them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Kind {
    pub name: &'static str,
    /// The length of the throat beside a man's.
    pub size: f32,
    /// 0 for the thick folds of a man, 1 for a woman's or a child's.
    pub thin: f32,
    /// The note in the middle of what it sings, and the one where the voice
    /// changes over from the chest.
    pub middle: f32,
    pub turns: f32,
    /// How old, in years.
    pub age: f32,
    /// How much of the ring at three kilohertz it has when it sings.
    pub ring: f32,
}

const fn kind(name: &'static str, [size, thin, middle, turns, age, ring]: [f32; 6]) -> Kind {
    Kind {
        name,
        size,
        thin,
        middle,
        turns,
        age,
        ring,
    }
}

pub const SOPRANO: Kind = kind("Soprano", [0.835, 1.0, 71.0, 66.0, 30.0, 0.4]);
pub const ALTO: Kind = kind("Alto", [0.88, 0.85, 64.5, 65.0, 35.0, 0.5]);
pub const TENOR: Kind = kind("Tenor", [0.96, 0.1, 58.0, 66.0, 35.0, 1.0]);
pub const BASS: Kind = kind("Bass", [1.05, 0.0, 49.0, 62.0, 45.0, 0.9]);
pub const CHILD: Kind = kind("Child", [0.74, 1.0, 69.0, 70.0, 10.0, 0.0]);
pub const DEEP: Kind = kind("Deep bass", [1.12, 0.0, 41.0, 58.0, 55.0, 0.7]);

/// Which kind the `k`th of `of` singers is on a note of `pitch`: each kind as
/// often as the note suits it.
pub fn suited(kinds: &[Kind], pitch: f32, k: usize, of: usize) -> Kind {
    let fits = |v: &Kind| (-((pitch - v.middle) / 5.5).powi(2)).exp();
    let nearest = |v: &&Kind| ((pitch - v.middle).abs() * 8.0) as i32;
    let all: f32 = kinds.iter().map(fits).sum();
    let at = (k as f32 + 0.5) / of.max(1) as f32 * all;
    let mut sum = 0.0;
    if all > 1e-6 {
        for v in kinds {
            sum += fits(v);
            if at <= sum {
                return *v;
            }
        }
    }
    *kinds.iter().min_by_key(nearest).unwrap_or(&TENOR)
}

/// One singer.
#[derive(Clone, Copy, Debug)]
pub struct Person {
    pub kind: Kind,
    /// What they are like together with others.
    pub habits: crowd::Person,
    /// The length of their own throat, and each resonance beside where that
    /// puts it.
    pub size: f32,
    pub own: [f32; 5],
    /// Softer than usual, or more pressed, in `Rd`; and breath.
    pub soft: f32,
    pub breath: f32,
    /// Which line of the harmony they sing, and the semitones from it of those
    /// who sing it lower.
    pub part: usize,
    pub octave: f32,
    pub pan: [f32; 2],
    /// How much of their consonants is heard.
    pub lips: f32,
}

impl Person {
    /// The `k`th of a crowd.
    pub fn new(kind: Kind, crowd: &Crowd, k: usize) -> Person {
        let habits = crowd.person(k);
        Person {
            kind,
            habits,
            size: kind.size * habits.size,
            own: std::array::from_fn(|n| 1.0 + 0.018 * crowd.habit_of(k, n as u32)),
            soft: 0.12 * crowd.habit_of(k, 8),
            breath: 0.02 * crowd.habit_of(k, 9).abs(),
            part: 0,
            octave: 0.0,
            pan: [1.0; 2],
            lips: 1.0,
        }
    }

    /// Take a place among the others.
    pub fn stand(&mut self, crowd: &Crowd, k: usize, how: Seats, width: f32, loud: f32) {
        let seat = crowd.seat(k, how);
        self.pan = seat.sides(width).map(|p| p * loud * seat.loud());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everybody_sings_what_they_can_reach() {
        let choir = [SOPRANO, ALTO, TENOR, BASS];
        let of = |pitch: f32| -> Vec<&str> {
            (0..8).map(|k| suited(&choir, pitch, k, 8).name).collect()
        };
        assert!(of(43.0).iter().all(|n| *n == "Bass"));
        assert!(of(20.0).iter().all(|n| *n == "Bass"));
        assert!(of(78.0).iter().all(|n| *n == "Soprano"));
        let middle = of(61.0);
        assert!(middle.contains(&"Alto") && middle.contains(&"Tenor"));
        assert!(!middle.contains(&"Bass"), "{middle:?}");
    }
}
