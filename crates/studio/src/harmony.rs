//! **The song's harmony, as the frontend holds it**: the one reading every
//! surface draws from, and how the piano roll shows it.
//!
//! The reading itself is [`applause_edit::harmony`]'s. [`Harmony`] is what has
//! to live from one frame to the next to have it: the reader, and each shown
//! track's note labels. It belongs to a project and holds everything that
//! does, so a second open project is a second one of these. Whether to show
//! any of it is the user's, and is in [`Settings`](crate::settings::Settings).
//!
//! The lane under the ruler is [`crate::chord_lane`]. Here are the other two
//! ways it shows: rows in the roll shaded by what is sounding *there* rather
//! than by one key for the whole song, and a mark on the notes outside it.

use std::collections::BTreeMap;
use std::sync::Arc;

use egui::{pos2, vec2, Color32, Painter, Rect};
use serde::{Deserialize, Serialize};

use applause_edit::harmony::{
    labels, Analysis, Chord, Key, Labels, Mode, NoteLabel, PatternNote, PitchClass, Reader, Tone,
    TrackVerdict,
};
use applause_model::document::Document;
use applause_model::ids::{ClipId, TrackId};
use applause_model::note::Note;
use applause_model::prefs::{PrefsCommand, Scale, ScaleKind, SessionPrefs};
use applause_session::Session;
use applause_time::MusicalTime;

use crate::pitch::{self, Pitch};
use crate::theme;
use crate::view::View;

/// One project's harmony.
#[derive(Default)]
pub struct Harmony {
    reader: Reader,
    /// The labels of the tracks a roll has shown, and what they were made
    /// from: the reading, and which change to the notes.
    labels: BTreeMap<TrackId, Arc<Labels>>,
    labelled: Option<(Arc<Analysis>, u64)>,
}

impl Harmony {
    /// Keep up with the project, once a frame, and hold the reading for it. Nothing is worked out while a
    /// button is down or edits keep coming: see [`Reader::look`].
    pub fn look(&mut self, session: &Session, ctx: &egui::Context) -> Arc<Analysis> {
        let version = (session.documents(), session.revision());
        let busy = ctx.input(|i| i.pointer.any_down());
        let wake = ctx.clone();
        self.reader
            .look(session.document(), version, busy, move || {
                wake.request_repaint();
            });
        let (heard, changes) = (self.reader.read(), self.reader.changes());
        let same =
            (self.labelled.as_ref()).is_some_and(|(h, c)| Arc::ptr_eq(h, heard) && *c == changes);
        if !same {
            self.labels.clear();
            self.labelled = Some((heard.clone(), changes));
        }
        self.heard()
    }

    /// The reading of the project as it is now, waited for if need be: for
    /// something about to be written from it.
    pub fn settle(&mut self, session: &Session) -> Arc<Analysis> {
        let version = (session.documents(), session.revision());
        self.reader.settle(session.document(), version).clone()
    }

    /// The reading as it stands.
    pub fn heard(&self) -> Arc<Analysis> {
        self.reader.read().clone()
    }

    /// How many times the project's notes have been read and found changed.
    pub fn changes(&self) -> u64 {
        self.reader.changes()
    }

    /// A track's notes, labelled: made the first time a roll asks, and kept
    /// until a note moves.
    pub fn labels(&mut self, doc: &Document, track: TrackId) -> Arc<Labels> {
        let heard = self.reader.read();
        (self.labels.entry(track))
            .or_insert_with(|| {
                let t = doc.track(track);
                Arc::new(t.map(|t| labels(heard, t, doc.tuning_of(t.id))).unwrap_or_default())
            })
            .clone()
    }

    /// What a roll on `track` is told, or nothing if none of it is shown.
    pub fn in_roll(&mut self, doc: &Document, track: TrackId, showing: Showing) -> Option<InRoll> {
        showing.any().then(|| InRoll {
            heard: self.heard(),
            labels: self.labels(doc, track),
            showing,
        })
    }
}

/// The song's key at `at`, as a scale.
pub fn key_at(heard: &Analysis, at: MusicalTime) -> Option<Scale> {
    let key = key_for(heard, at)?;
    let kind = match key.mode {
        Mode::Major => ScaleKind::Major,
        Mode::Minor | Mode::MelodicMinor => ScaleKind::Minor,
        Mode::Dorian => ScaleKind::Dorian,
        Mode::Phrygian => ScaleKind::Phrygian,
        Mode::Lydian => ScaleKind::Lydian,
        Mode::Mixolydian => ScaleKind::Mixolydian,
        Mode::HarmonicMinor => ScaleKind::HarmonicMinor,
        Mode::MajorPentatonic => ScaleKind::MajorPentatonic,
        Mode::MinorPentatonic => ScaleKind::MinorPentatonic,
        Mode::Blues => ScaleKind::Blues,
        // Nothing here is called that.
        _ => return None,
    };
    Some(Scale { root: key.tonic.0 % 12, kind })
}

/// What the reading made of one track. `None` while the reading is of a
/// document with other tracks in it, which a long song's can be for a moment.
pub fn verdict(heard: &Analysis, doc: &Document, track: TrackId) -> Option<TrackVerdict> {
    if heard.tracks.len() != doc.tracks.len() {
        return None;
    }
    let i = doc.tracks.iter().position(|t| t.id == track)?;
    heard.tracks.get(i).copied()
}

/// What is shown of it. Both on out of the box, both quiet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Showing {
    /// The chord lane, under the arrangement's ruler and the roll's.
    pub lane: bool,
    /// The roll's rows follow the song, where no one scale is set.
    pub roll: bool,
}

impl Default for Showing {
    fn default() -> Self {
        Self {
            lane: true,
            roll: true,
        }
    }
}

impl Showing {
    /// Whether any of it is, and so whether the song need be read at all.
    pub fn any(&self) -> bool {
        self.lane || self.roll
    }

    /// Whether the roll's rows follow the song: they are asked to, and no one
    /// scale has been set over them.
    pub fn follows(&self, prefs: &SessionPrefs) -> bool {
        self.roll && prefs.scale.is_none()
    }
}

/// What following the song does to the one scale set for the whole of it.
pub const NO_SCALE: PrefsCommand = PrefsCommand::SetScale { scale: None };

/// What a piano roll is told of the harmony.
#[derive(Clone)]
pub struct InRoll {
    pub heard: Arc<Analysis>,
    pub labels: Arc<Labels>,
    pub showing: Showing,
}

/// The narrowest a chord's column of rows is worth drawing, on average. Any
/// narrower and the rows flicker along time, so they show the key alone.
const MIN_COLUMN_W: f32 = 18.0;

impl InRoll {
    /// What one note of `clip` is, where there is anything to say.
    pub fn label(&self, clip: ClipId, n: &Note) -> Option<NoteLabel> {
        let l = *self.labels.get(&(clip, n.id))?;
        (l.tone != Tone::Unknown).then_some(l)
    }

    /// A sentence about that, the clip being at `start`: "D, the 3rd of Bb".
    pub fn describe(&self, clip: ClipId, start: MusicalTime, n: &Note) -> Option<String> {
        let label = self.label(clip, n)?;
        let note = PatternNote {
            at: start + n.start,
            len: n.len,
            pitch: n.pitch,
            velocity: n.velocity,
        };
        Some(self.heard.describe(&note, label))
    }

    /// The rows behind the notes, each stretch of time shaded by its own chord
    /// and key: the chord's notes lit, its root as a scale's root is, and the
    /// notes outside the key darkened.
    pub fn rows(&self, p: &Painter, canvas: Rect, view: &View, rows: &Pitch) {
        // One mesh, so that a screen of chords is one shape to lay out.
        let mut mesh = egui::Mesh::default();
        for s in stretches(&self.heard, view, canvas.width()) {
            let x = canvas.x_range();
            let x0 = (canvas.min.x + view.x_of(s.from)).clamp(x.min, x.max);
            let x1 = (canvas.min.x + view.x_of(s.to)).clamp(x.min, x.max);
            for n in rows.shown(canvas.height()) {
                let Some(shade) = s.shade(n) else { continue };
                let y = canvas.min.y + rows.y_of(n, canvas.height());
                mesh.add_colored_rect(
                    Rect::from_min_size(pos2(x0, y), vec2(x1 - x0, rows.key_h)),
                    shade,
                );
            }
        }
        p.add(mesh);
    }
}

/// A stretch of time with one chord and one key in force.
struct Stretch {
    from: MusicalTime,
    to: MusicalTime,
    chord: Option<Chord>,
    key: Option<Key>,
}

impl Stretch {
    fn shade(&self, n: u8) -> Option<Color32> {
        let pc = PitchClass::of(pitch::ordinary(n));
        match (self.chord, self.key) {
            (Some(c), _) if c.root == pc => Some(theme::roll_root()),
            (Some(c), _) if c.contains(pc) => Some(theme::roll_chord()),
            (None, Some(k)) if k.tonic == pc => Some(theme::roll_root()),
            (_, Some(k)) => (!k.contains(pc)).then(theme::roll_black),
            (_, None) => pitch::is_black(n).then(theme::roll_black),
        }
    }
}

/// The visible time, cut wherever the chord or the key changes.
fn stretches(heard: &Analysis, view: &View, width: f32) -> Vec<Stretch> {
    let vis = view.visible(width);
    let mut chords = heard.chords_in(vis.start, vis.end);
    if chords.len() as f32 * MIN_COLUMN_W > width {
        chords = &[];
    }
    let mut cuts = vec![vis.start, vis.end];
    cuts.extend(chords.iter().flat_map(|c| [c.at, c.at + c.len]));
    cuts.extend(heard.keys_in(vis.start, vis.end).iter().map(|k| k.at));
    cuts.retain(|t| (vis.start..=vis.end).contains(t));
    cuts.sort();
    cuts.dedup();
    (cuts.windows(2))
        .map(|w| Stretch {
            from: w[0],
            to: w[1],
            chord: match chords.is_empty() {
                true => None,
                false => heard.chord_at(w[0]).map(|c| c.chord),
            },
            key: key_for(heard, w[0]),
        })
        .collect()
}

/// The key to write in at `at`: the one in force, or past the end of the music
/// the last one, since what is written next most likely goes on in it.
fn key_for(heard: &Analysis, at: MusicalTime) -> Option<Key> {
    let k = (heard.key_at(at))
        .or_else(|| heard.keys.iter().rev().find(|k| k.at <= at))
        .or_else(|| heard.keys.first())?;
    Some(k.key)
}

/// Mark a note that is outside the key: a line along its foot. All of it for a
/// note that stays outside; for an ornament, only the end, where it leads on to
/// the note it belongs to (and where it is clear of the note's name).
pub fn mark(p: &Painter, note: Rect, label: NoteLabel) {
    if label.tone != Tone::Outside || note.height() < 6.0 || note.width() < 4.0 {
        return;
    }
    let foot = note.shrink(1.0);
    let w = match label.is_decoration() {
        true => foot.width().min(6.0),
        false => foot.width(),
    };
    p.rect_filled(
        Rect::from_min_max(pos2(foot.max.x - w, foot.max.y - 2.0), foot.max),
        0.0,
        theme::accidental(),
    );
}
