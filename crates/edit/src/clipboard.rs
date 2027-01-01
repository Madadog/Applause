//! **The clipboard** — typed, and one of them.
//!
//! One [`Clipboard`] with a variant per kind means the last copy wins and the
//! paste is determined by the copy, not by where the pointer is. What a paste
//! *needs* from the focused surface is only the anchor — where to put it.
//!
//! # Everything is relative to an anchor
//!
//! A copy stores positions relative to the earliest thing copied, so a paste
//! re-anchors the whole group at a target position and keeps its internal
//! layout. Clips additionally carry their **absolute track**: pasting a
//! two-track drum pattern onto its own tracks is the common case, and an offset
//! would need a track order to be meaningful against.
//!
//! # Across projects
//!
//! There is one clipboard however many projects are open, and an absolute track
//! means nothing in another one. So beside it goes an [`Origin`]: which project
//! the copy was made in, and what its tracks were called. A paste anywhere else
//! goes through [`crate::ops::foreign`].

use applause_model::automation::{AutomationTarget, Scale};
use applause_model::clip::{AudioSource, Care, StretchAlgo};
use applause_model::curve::Interp;
use applause_model::document::Document;
use applause_model::drums::Drums;
use applause_model::ids::TrackId;
use applause_model::track::{Colour, Track, TrackKind};
use applause_time::{MusicalTime, TempoMap};

/// A copied note: position relative to the copy anchor, pitch absolute.
///
/// Pitch stays absolute because transposing on paste is a separate gesture — if
/// pitch were relative, pasting into an empty clip would have no reference and
/// every paste would be at the bottom of the roll.
#[derive(Clone, Debug, PartialEq)]
pub struct CopiedNote {
    pub pitch: u8,
    /// Offset from the clipboard anchor. Never negative.
    pub at: MusicalTime,
    pub len: MusicalTime,
    pub velocity: f32,
    /// The note's own bend and modulation, relative to the note — so it
    /// travels unchanged wherever the note is pasted.
    pub expression: applause_model::note::Expression,
}

/// What a copied clip holds — which `Add*` command a paste reconstructs it
/// with, and what has to travel for the copy to be faithful.
#[derive(Clone, Debug, PartialEq)]
pub enum CopiedContent {
    /// Notes at clip-local positions, recreated with `AddMidi` + one `Add` per
    /// note.
    Midi { notes: Vec<CopiedNote> },
    /// A window into recorded or imported material. The `source` is *shared*:
    /// a pasted audio clip references the same recording, so a copy costs
    /// nothing on disk and nothing is destroyed by deleting either one.
    Audio {
        source: AudioSource,
        offset_samples: i64,
        gain_db: f32,
        fade_in: MusicalTime,
        fade_out: MusicalTime,
        stretch: f64,
        pitch_semitones: f64,
        reversed: bool,
        algo: StretchAlgo,
        /// See [`AudioClip::soft`](applause_model::clip::AudioClip::soft).
        soft: bool,
        /// See [`AudioClip::resampling`](applause_model::clip::AudioClip::resampling).
        resampling: Option<Care>,
        /// See [`AudioClip::timing`](applause_model::clip::AudioClip::timing).
        timing: applause_model::timing::Timing,
        /// See [`AudioClip::levels`](applause_model::clip::AudioClip::levels).
        levels: applause_model::levels::Levels,
    },
}

/// A copied clip: its track, its offset from the anchor, and its contents.
#[derive(Clone, Debug, PartialEq)]
pub struct CopiedClip {
    pub track: TrackId,
    /// Where it was. Only a paste into another project reads this, to ask that
    /// project's tempo how long the clip lasted.
    pub start: MusicalTime,
    /// Offset from the clipboard anchor. Never negative.
    pub at: MusicalTime,
    pub len: MusicalTime,
    pub content: CopiedContent,
    /// Kind-agnostic clip metadata, so a paste is a copy of the clip and not
    /// just of its material.
    pub muted: bool,
    pub name: Option<String>,
    /// What its notes were made from, if it was the library.
    pub made: Option<Box<applause_model::recipe::Made>>,
}

/// A copied automation breakpoint, relative to the anchor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CopiedPoint {
    pub at: MusicalTime,
    pub value: f64,
    /// Where the value sat on its lane's travel, from 0 to 1: what a paste
    /// onto a lane of another kind goes by, so a shape copied from a filter's
    /// lane is the same shape on a fader's.
    pub travel: f64,
    pub interp: Interp,
    pub tension: f64,
}

/// Copied automation: points picked out of a lane, or a whole stretch of one.
#[derive(Clone, Debug, PartialEq)]
pub struct CopiedPoints {
    /// What the lane they came from drives, and its span if it is a plugin's
    /// parameter: a paste onto the same kind of lane keeps the numbers.
    pub target: AutomationTarget,
    pub scale: Option<Scale>,
    /// How long the stretch was, if a stretch is what was copied: a paste
    /// then writes over that much of the lane, where points alone are set
    /// among what is there.
    pub len: Option<MusicalTime>,
    pub points: Vec<CopiedPoint>,
}

/// The copy buffer. One value: the last copy wins, whatever surface made it.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Clipboard {
    #[default]
    Empty,
    Notes(Vec<CopiedNote>),
    Clips(Vec<CopiedClip>),
    Points(CopiedPoints),
    /// Whole tracks, as the document held them — their plugins' state included
    /// — under the ids they had there.
    Tracks(Vec<Track>),
}

/// Where what is on the clipboard came from: enough to paste it into a project
/// that has never heard of it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Origin {
    /// The document it was copied in, by [`Session::identity`] — so a project
    /// replaced by Open counts as another one, whatever tab it is in.
    ///
    /// [`Session::identity`]: applause_session::Session::identity
    pub project: u64,
    /// That project's tracks, in order.
    pub tracks: Vec<OriginTrack>,
    /// Its tempo, which is what says how many seconds a copied length was.
    pub tempo: TempoMap,
    /// The rate it counts offsets into recordings at.
    pub rate: u32,
}

/// A track as a copied clip remembers it: what one made for it elsewhere is to
/// be.
#[derive(Clone, Debug, PartialEq)]
pub struct OriginTrack {
    pub id: TrackId,
    pub name: String,
    pub kind: TrackKind,
    pub colour: Option<Colour>,
    /// The drum map it read its notes by, if somebody has said it is
    /// drums. One that only looks it is left to look it there.
    pub drums: Option<Box<Drums>>,
}

impl Origin {
    pub fn of(project: u64, doc: &Document, rate: u32) -> Self {
        let remember = |t: &Track| OriginTrack {
            id: t.id,
            name: t.name.clone(),
            kind: t.kind,
            colour: t.colour,
            drums: t.drums.clone(),
        };
        Self {
            project,
            tracks: doc.tracks.iter().map(remember).collect(),
            tempo: doc.tempo.clone(),
            rate,
        }
    }
}

impl Clipboard {
    /// Every recording and file in it.
    pub fn sources_mut(&mut self) -> Vec<&mut AudioSource> {
        match self {
            Clipboard::Clips(v) => v
                .iter_mut()
                .filter_map(|c| match &mut c.content {
                    CopiedContent::Audio { source, .. } => Some(source),
                    _ => None,
                })
                .collect(),
            Clipboard::Tracks(v) => v.iter_mut().flat_map(|t| t.audio_sources_mut()).collect(),
            Clipboard::Empty | Clipboard::Notes(_) | Clipboard::Points(_) => Vec::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        match self {
            Clipboard::Empty => true,
            Clipboard::Notes(v) => v.is_empty(),
            Clipboard::Clips(v) => v.is_empty(),
            Clipboard::Points(v) => v.points.is_empty(),
            Clipboard::Tracks(v) => v.is_empty(),
        }
    }

    /// How many items a paste would produce — for a status line, and for an
    /// `enabled` that wants to say "Paste 3 clips".
    pub fn len(&self) -> usize {
        match self {
            Clipboard::Empty => 0,
            Clipboard::Notes(v) => v.len(),
            Clipboard::Clips(v) => v.len(),
            Clipboard::Points(v) => v.points.len(),
            Clipboard::Tracks(v) => v.len(),
        }
    }

    /// A human label for the contents: "3 notes", "1 clip", "empty".
    pub fn label(&self) -> String {
        let (n, what) = match self {
            Clipboard::Empty => return "empty".into(),
            Clipboard::Notes(v) => (v.len(), "note"),
            Clipboard::Clips(v) => (v.len(), "clip"),
            Clipboard::Points(v) => (v.points.len(), "point"),
            Clipboard::Tracks(v) => (v.len(), "track"),
        };
        match n {
            0 => "empty".into(),
            1 => format!("1 {what}"),
            n => format!("{n} {what}s"),
        }
    }

    /// The extent of what was copied: the distance from the anchor to the far
    /// end of the last item. A duplicate offsets by this, so the copy lands
    /// immediately after the original instead of on top of it.
    pub fn span(&self) -> MusicalTime {
        let end = match self {
            Clipboard::Empty => 0,
            Clipboard::Notes(v) => v.iter().map(|n| (n.at + n.len).0).max().unwrap_or(0),
            Clipboard::Clips(v) => v.iter().map(|c| (c.at + c.len).0).max().unwrap_or(0),
            Clipboard::Points(v) => {
                let last = v.points.iter().map(|p| p.at.0).max().unwrap_or(0);
                v.len.map_or(last, |len| len.0)
            }
            // A track is all of the timeline; its copy goes beside it, not
            // after it.
            Clipboard::Tracks(_) => 0,
        };
        MusicalTime(end.max(0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(at: i64, len: i64) -> CopiedNote {
        CopiedNote {
            expression: Default::default(),
            pitch: 60,
            at: MusicalTime(at),
            len: MusicalTime(len),
            velocity: 0.8,
        }
    }

    #[test]
    fn a_copy_replaces_whatever_was_there() {
        // The point of one clipboard: after copying notes, a paste pastes
        // notes — there is no second buffer still holding clips for the same
        // keystroke to find.
        let mut cb = Clipboard::Clips(vec![CopiedClip {
            track: TrackId(1),
            start: MusicalTime::ZERO,
            at: MusicalTime::ZERO,
            len: MusicalTime(1920),
            content: CopiedContent::Midi { notes: vec![] },
            muted: false,
            made: None,
            name: None,
        }]);
        assert_eq!(cb.label(), "1 clip");
        cb = Clipboard::Notes(vec![note(0, 480), note(480, 480)]);
        assert!(matches!(cb, Clipboard::Notes(_)));
        assert_eq!(cb.len(), 2);
        assert_eq!(cb.label(), "2 notes");
    }

    #[test]
    fn the_span_is_what_a_duplicate_offsets_by() {
        let cb = Clipboard::Notes(vec![note(0, 480), note(1440, 480)]);
        assert_eq!(
            cb.span(),
            MusicalTime(1920),
            "anchor to the end of the last note"
        );
        assert_eq!(Clipboard::Empty.span(), MusicalTime::ZERO);
        assert_eq!(Clipboard::Empty.label(), "empty");
        assert_eq!(Clipboard::Notes(vec![note(0, 1)]).label(), "1 note");
    }
}
