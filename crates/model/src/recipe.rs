//! **Where a clip's notes came from**, when it was the library: which entry,
//! what somebody did to it, and which bar of it the clip begins on.
//!
//! The notes are ordinary notes, and nothing plays from this. It is what lets
//! somebody go back to a bass line a week later and turn its knobs, or have it
//! follow chords that have changed since.
//!
//! # Edited by hand
//!
//! Notes that somebody has moved are theirs, and writing the clip again would
//! lose that. So a [`Made`] keeps a [sum](sum) of the notes as they were
//! written, and a clip whose notes no longer come to it has been edited
//! ([`Made::is_as_written`]). It keeps the recipe all the same: "this was a
//! walking bass, with changes" is worth knowing, and whether to start again
//! from it is the user's to say. Nothing has to notice an edit for this to be
//! right, an undone one included.

use applause_music::Recipe;
use applause_time::MusicalTime;
use serde::{Deserialize, Serialize};

use crate::clip::Clip;
use crate::note::Note;

/// What a clip was made from.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Made {
    pub recipe: Recipe,
    /// How far into the recipe the clip begins: not at its top, for the second
    /// half of one that was split.
    #[serde(default, skip_serializing_if = "is_top")]
    pub from: MusicalTime,
    /// [`sum`] of the notes as they were written.
    pub sum: u64,
}

fn is_top(from: &MusicalTime) -> bool {
    *from == MusicalTime::ZERO
}

impl Made {
    pub fn new(recipe: Recipe, from: MusicalTime, notes: &[Note]) -> Self {
        Self {
            recipe,
            from,
            sum: sum(notes),
        }
    }

    /// This for some of the notes, from `by` further into the recipe: what a
    /// half of a split clip has. One that had been edited still has been.
    pub fn part(&self, whole: &Clip, by: MusicalTime, notes: &[Note]) -> Self {
        Self {
            recipe: self.recipe.clone(),
            from: self.from + by,
            sum: match self.is_as_written(whole) {
                true => sum(notes),
                false => self.sum,
            },
        }
    }

    /// Whether `clip`'s notes are the ones that were written.
    pub fn is_as_written(&self, clip: &Clip) -> bool {
        sum(&clip.notes) == self.sum
    }
}

/// The points of a note's curves. None for a note without, which most are.
fn curves(n: &Note) -> impl Iterator<Item = u64> + '_ {
    let bend = n.expression.pitch.iter().map(|p| (0, p));
    let modulation = n.expression.modulation.iter().map(|p| (1, p));
    bend.chain(modulation)
        .flat_map(|(which, p)| {
            // The way to the next point only where it is not straight, so that
            // what was counted before there was another still counts the same.
            let join = (!p.join.is_straight()).then(|| {
                let how = p.join.interp as u64 + 1;
                [how, u64::from(p.join.tension.to_bits())]
            });
            [which, p.at.0 as u64, u64::from(p.value.to_bits())]
                .into_iter()
                .chain(join.into_iter().flatten())
        })
}

/// A number for a set of notes, whatever order they are in and whatever their
/// ids: the same for the same notes, and next to never for others.
pub fn sum(notes: &[Note]) -> u64 {
    notes.iter().fold(notes.len() as u64, |all, n| {
        let touch = (n.velocity * 1000.0).round() as u64;
        let bent = !(n.expression.pitch.is_empty() && n.expression.modulation.is_empty()) as u64;
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        for word in [
            n.start.0 as u64,
            n.len.0 as u64,
            u64::from(n.pitch),
            touch,
            bent,
        ]
        .into_iter()
        .chain(n.expression.mark.bytes().map(u64::from))
        .chain(curves(n))
        // Which phrase is only a number, and another one in every copy.
        .chain(n.expression.phrase.map(|_| 1))
        {
            h = (h ^ word).wrapping_mul(0x0100_0000_01b3);
            h ^= h >> 29;
        }
        all.wrapping_add(h.wrapping_mul(0x94d0_49bb_1331_11eb))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip::ClipCommand;
    use crate::document::Document;
    use crate::ids::{ClipId, NoteId, TrackId};
    use crate::note::NoteCommand;
    use crate::track::{TrackCommand, TrackKind};
    const B: MusicalTime = MusicalTime::BEAT;
    const T: TrackId = TrackId(1);
    const C: ClipId = ClipId(2);

    fn doc() -> Document {
        let mut d = Document::default();
        d.apply(TrackCommand::Add {
            id: T,
            kind: TrackKind::Midi,
            name: "Bass".into(),
        });
        d.apply(ClipCommand::AddMidi {
            track: T,
            clip: C,
            start: B * 4,
            len: B * 4,
        });
        for i in 0..4 {
            d.apply(NoteCommand::Add {
                track: T,
                clip: C,
                note: NoteId(10 + i),
                pitch: 40 + i as u8,
                start: B * i as i64,
                len: B,
                velocity: 0.7,
            });
        }
        let made = Made::new(
            Recipe::new("bass/walking"),
            MusicalTime::ZERO,
            &clip(&d).notes,
        );
        let set = ClipCommand::SetRecipe {
            track: T,
            clip: C,
            made: Some(Box::new(made)),
        };
        assert_eq!(d.apply(set).len(), 1);
        d
    }

    fn clip(d: &Document) -> &Clip {
        &d.track(T).unwrap().clips[0]
    }

    fn as_written(d: &Document) -> bool {
        let c = clip(d);
        c.made.as_ref().unwrap().is_as_written(c)
    }

    #[test]
    fn a_clip_knows_whether_its_notes_are_still_the_ones_that_were_written() {
        let mut d = doc();
        assert!(as_written(&d));
        // Moving the clip, or making it longer, is not editing its notes.
        d.apply(ClipCommand::Move {
            track: T,
            clip: C,
            start: B * 8,
        });
        d.apply(ClipCommand::Resize {
            track: T,
            clip: C,
            len: B * 16,
        });
        assert!(as_written(&d));
        let pitch = |pitch| NoteCommand::Move {
            track: T,
            clip: C,
            note: NoteId(11),
            pitch,
            start: B,
        };
        d.apply(pitch(60));
        assert!(!as_written(&d));
        d.apply(pitch(41));
        assert!(as_written(&d), "put back, it is as it was");
        d.apply(NoteCommand::Remove {
            track: T,
            clip: C,
            note: NoteId(11),
        });
        assert!(!as_written(&d));
    }

    /// A curve that came with the notes is part of them, and one that has been
    /// drawn over is somebody's own.
    #[test]
    fn a_curve_on_a_note_counts_as_its_writing_does() {
        use crate::note::{Expr, ExprPoint};
        let mut d = doc();
        let draw = |d: &mut Document, which, value| {
            let points = vec![ExprPoint::new(B, value)];
            d.apply(NoteCommand::SetExpression {
                track: T,
                clip: C,
                note: NoteId(11),
                which,
                points,
            });
        };
        draw(&mut d, Expr::Modulation, 0.5);
        assert!(!as_written(&d));
        let recipe = Recipe::new("bass/walking");
        let made = Made::new(recipe, MusicalTime::ZERO, &clip(&d).notes);
        d.apply(ClipCommand::SetRecipe {
            track: T,
            clip: C,
            made: Some(Box::new(made)),
        });
        assert!(as_written(&d));
        draw(&mut d, Expr::Modulation, 0.6);
        assert!(!as_written(&d));
        draw(&mut d, Expr::Modulation, 0.5);
        assert!(as_written(&d));
        draw(&mut d, Expr::Pitch, 0.5);
        assert!(!as_written(&d));
    }

    #[test]
    fn it_is_saved_with_the_song_and_a_clip_without_one_says_nothing() {
        let mut d = doc();
        let text = serde_json::to_string(&d).unwrap();
        assert!(text.contains(r#""made":{"recipe":{"id":"bass/walking"},"sum":"#));
        assert_eq!(serde_json::from_str::<Document>(&text).unwrap(), d);
        d.apply(ClipCommand::SetRecipe {
            track: T,
            clip: C,
            made: None,
        });
        assert!(!serde_json::to_string(&d).unwrap().contains("made"));
    }

    #[test]
    fn every_way_from_one_document_to_another_carries_it() {
        let d = doc();
        let empty = Document::default();
        let mut bare = d.clone();
        bare.apply(ClipCommand::SetRecipe {
            track: T,
            clip: C,
            made: None,
        });
        for (a, b) in [(&empty, &d), (&d, &empty), (&bare, &d), (&d, &bare)] {
            let mut work = a.clone();
            for ev in crate::diff::diff(a, b) {
                work.fold(&ev);
            }
            assert_eq!(&work, b);
        }
    }

    #[test]
    fn only_a_clip_of_notes_has_one() {
        let mut d = doc();
        let set = ClipCommand::SetRecipe {
            track: T,
            clip: ClipId(99),
            made: None,
        };
        let said = format!("{:?}", d.apply(set));
        assert!(said.contains("no such"), "{said}");
    }
}
