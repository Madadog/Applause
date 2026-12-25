//! Where the notes of a chord go.

use crate::harmony::{above, nearest};
use crate::player::Ctx;
use crate::theory::{Chord, Key, PitchClass};

/// One chord laid out.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Voicing {
    /// Lowest first; never empty.
    pub notes: Vec<i32>,
    /// What a left hand, or a thumb, plays under it.
    pub bass: i32,
    /// The other note the thumb goes to.
    pub other: i32,
}

/// The ways of laying one out, as a knob lists them.
pub(crate) const KINDS: &[&str] = &[
    "Close",
    "Open",
    "Shell",
    "Guitar",
    "Power",
    "Upper triad",
    "Two notes",
];

/// A voicing for every chord, each led from the one before.
pub(crate) fn lead(ctx: &Ctx) -> Vec<Voicing> {
    let kind = ctx.knobs.or("voicing", 0.0) as usize;
    let key = ctx.harmony.key;
    let mut out: Vec<Voicing> = Vec::new();
    for s in ctx.harmony.segments() {
        let before = out.last().map(|v| v.notes.as_slice());
        out.push(lay_out(s.chord, key, KINDS[kind.min(6)], ctx.range, before));
    }
    out
}

fn lay_out(
    chord: Chord,
    key: Key,
    kind: &str,
    range: (i32, i32),
    before: Option<&[i32]>,
) -> Voicing {
    let (low, high) = range;
    let tones: Vec<PitchClass> = chord.tones().collect();
    match kind {
        "Guitar" => return guitar(chord, range, before),
        "Power" => {
            let root = nearest(chord.lowest(), low + 5, low, high);
            let fifth = root + chord.root.up(above::fifth(chord)).above(chord.lowest()) as i32;
            let fifth = if fifth == root { root + 7 } else { fifth };
            return Voicing {
                notes: vec![root, fifth, root + 12],
                bass: root,
                other: fifth,
            };
        }
        _ => {}
    }
    let root = chord.root;
    let pcs: Vec<PitchClass> = match kind {
        // The two notes that say what the chord is, and a colour on top. A
        // plain triad has no seventh to give, and stays plain.
        "Shell" if tones.len() >= 4 => {
            let third = root.up(above::third(chord, key));
            let seventh = root.up(above::seventh(chord, key));
            vec![third, seventh, root.up(above::second(chord, key))]
        }
        "Upper triad" if tones.len() >= 4 => tones[1..4].to_vec(),
        "Two notes" => {
            let third = root.up(above::third(chord, key));
            vec![third, *tones.get(3).unwrap_or(&tones[tones.len() - 1])]
        }
        // Five notes are four without the root, which is the bass's.
        _ if tones.len() > 4 => tones[1..].to_vec(),
        _ => tones.clone(),
    };
    let mut pcs: Vec<PitchClass> = pcs;
    pcs.dedup();
    let middle = (low + high) / 2;
    let mut best: Option<(i32, Vec<i32>)> = None;
    for bottom in low..=(high - 4).max(low) {
        if !pcs.contains(&PitchClass::new(bottom)) {
            continue;
        }
        let mut notes: Vec<i32> = pcs
            .iter()
            .map(|p| bottom + p.above(PitchClass::new(bottom)) as i32)
            .collect();
        notes.sort_unstable();
        notes.dedup();
        if kind == "Open" && notes.len() >= 3 {
            // Drop two: the second voice from the top goes down an octave.
            let i = notes.len() - 2;
            notes[i] -= 12;
            notes.sort_unstable();
        }
        if notes[0] < low || notes[notes.len() - 1] > high {
            continue;
        }
        let mean = notes.iter().sum::<i32>() / notes.len() as i32;
        let moved = before.map_or(0, |b| movement(b, &notes));
        // Half a tone rubbing at the very bottom is mud.
        let mud = (notes.len() > 2 && notes[1] - notes[0] == 1 && notes[0] < 55) as i32 * 6;
        let cost = moved * 3 + (mean - middle).abs() + mud;
        if best.as_ref().is_none_or(|(c, _)| cost < *c) {
            best = Some((cost, notes));
        }
    }
    let notes = best.map_or_else(
        || {
            // A range too small for the chord: from its bottom, up.
            let bottom = nearest(pcs[0], low, low, high);
            let up = |p: &PitchClass| bottom + p.above(pcs[0]) as i32;
            let mut notes: Vec<i32> = pcs.iter().map(up).collect();
            notes.sort_unstable();
            notes
        },
        |(_, n)| n,
    );
    let bass = nearest(chord.lowest(), 41, 33, 52);
    let fifth = chord.root.up(above::fifth(chord));
    let fifth = if fifth == chord.lowest() {
        chord.root
    } else {
        fifth
    };
    Voicing {
        notes,
        bass,
        other: nearest(fifth, bass - 4, 33, 55),
    }
}

/// How far the hand moves, voice by voice.
pub(crate) fn movement(a: &[i32], b: &[i32]) -> i32 {
    let far = |from: &[i32], to: &[i32]| -> i32 {
        from.iter()
            .map(|x| to.iter().map(|y| (x - y).abs()).min().unwrap_or(0))
            .sum()
    };
    far(a, b).max(far(b, a))
}

/// Standard tuning, low E first.
pub(crate) const STRINGS: [i32; 6] = [40, 45, 50, 55, 59, 64];

/// A shape that fingers can hold: the root on one of the three low strings, a
/// span of three frets, no gaps inside, and every note that makes the chord
/// what it is.
fn guitar(chord: Chord, range: (i32, i32), before: Option<&[i32]>) -> Voicing {
    let tones: Vec<PitchClass> = chord.tones().collect();
    let bass = chord.lowest();
    // The register knob is a capo, or a smaller guitar.
    let capo = ((range.0 - 40).div_euclid(12) * 12).clamp(-12, 24);
    let mut best: Option<(i32, Vec<i32>)> = None;
    for base in 0..=9 {
        for first in 0..3 {
            let reach = |string: i32, want: &dyn Fn(PitchClass) -> bool| -> Option<i32> {
                (base..=base + 3)
                    .map(|f| string + f)
                    .find(|p| want(PitchClass::new(*p)))
            };
            let Some(root) = reach(STRINGS[first], &|p| p == bass) else {
                continue;
            };
            let mut notes = vec![root];
            for s in &STRINGS[first + 1..] {
                if let Some(p) = reach(*s, &|p| tones.contains(&p)) {
                    notes.push(p);
                }
            }
            // A missing string in the middle cannot be strummed round.
            if notes.len() != 6 - first {
                continue;
            }
            let has = |pc: &PitchClass| notes.iter().any(|n| PitchClass::new(*n) == *pc);
            let missing = tones.iter().filter(|t| !has(t)).count() as i32;
            // A third on the two lowest strings growls.
            let growl = (root < 43 && notes[1] - root < 5) as i32 * 12;
            let moved = before.map_or(0, |b| movement(b, &notes));
            let cost = missing * 25 + base * 2 + moved / 2 + first as i32 * 2 + growl;
            if best.as_ref().is_none_or(|(c, _)| cost < *c) {
                best = Some((cost, notes));
            }
        }
    }
    let mut notes = best.map_or_else(
        || {
            let root = nearest(bass, 45, 40, 55);
            tones.iter().map(|t| root + t.above(bass) as i32).collect()
        },
        |(_, n)| n,
    );
    for n in &mut notes {
        *n += capo;
    }
    notes.sort_unstable();
    notes.dedup();
    Voicing {
        bass: notes[0],
        other: notes[1.min(notes.len() - 1)],
        notes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theory::Mode;

    const C: Key = Key::new(PitchClass(0), Mode::Major);

    fn shape(name: &str) -> Vec<i32> {
        let chord = Chord::parse(name).unwrap();
        lay_out(chord, C, "Guitar", (40, 76), None).notes
    }

    #[test]
    fn a_guitar_finds_the_shapes_everybody_learns_first() {
        assert_eq!(shape("C"), [48, 52, 55, 60, 64]);
        assert_eq!(shape("G"), [43, 47, 50, 55, 59, 67]);
        assert_eq!(shape("Am"), [45, 52, 57, 60, 64]);
        assert_eq!(shape("Em"), [40, 47, 52, 55, 59, 64]);
        assert_eq!(shape("F"), [41, 48, 53, 57, 60, 65], "a barre");
    }

    #[test]
    fn every_chord_can_be_held_on_a_guitar() {
        for root in 0..12 {
            for q in crate::Quality::ALL {
                let chord = Chord::new(PitchClass(root), q);
                let v = lay_out(chord, C, "Guitar", (40, 76), None);
                assert_eq!(PitchClass::new(v.notes[0]), chord.root);
                assert!(v.notes.iter().all(|n| chord.contains(PitchClass::new(*n))));
            }
        }
    }

    #[test]
    fn chords_are_joined_by_the_shortest_way() {
        let of = |name: &str, before: Option<&[i32]>| {
            lay_out(Chord::parse(name).unwrap(), C, "Close", (52, 79), before).notes
        };
        let c = of("C", None);
        let f = of("F", Some(&c));
        assert!(movement(&c, &f) <= 3, "{c:?} to {f:?}");
        let am = of("Am", Some(&c));
        assert!(movement(&c, &am) <= 2, "{c:?} to {am:?}");
    }
}
