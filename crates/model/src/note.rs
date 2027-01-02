//! **Notes** — what a MIDI clip holds.
//!
//! Positions are **relative to the clip**, which is what makes moving a clip
//! free: nothing inside it is touched. Both are still [`MusicalTime`], so a note
//! that lands on a sixteenth stays on that sixteenth however the clip is dragged
//! or the tempo map is rewritten.
//!
//! A note's identity is its [`NoteId`] and never its index, so the list order is
//! insertion order and stays that way — a move changes pitch and position, not
//! where the note sits in the `Vec`. That matters for the diff: a matching
//! sequence of ids means every note can be diffed in place.

use serde::{Deserialize, Serialize};

use applause_time::MusicalTime;

use crate::clip::Clip;
use crate::command::Commands;
use crate::curve::{self, Interp};
use crate::document::{reject, Document, Event};
use crate::ids::{ClipId, IdAlloc, NoteId, PhraseId, TrackId};

/// One note inside a [`Clip`], positioned relative to the clip's start.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub id: NoteId,
    pub pitch: u8,
    pub start: MusicalTime,
    pub len: MusicalTime,
    /// Normalized `[0, 1]`, not a MIDI 0–127 byte: the document keeps the
    /// musical value and the MIDI encoding stays at the edge that speaks MIDI.
    pub velocity: f32,
    /// The note's own bend and modulation, over its length — see
    /// [`Expression`]. Empty for almost every note, and then not written to
    /// the file at all.
    #[serde(default, skip_serializing_if = "Expression::is_empty")]
    pub expression: Expression,
}

impl Note {
    /// A note with no expression of its own.
    pub fn plain(
        id: NoteId,
        pitch: u8,
        start: MusicalTime,
        len: MusicalTime,
        velocity: f32,
    ) -> Self {
        Self {
            id,
            pitch,
            start,
            len,
            velocity,
            expression: Expression::default(),
        }
    }

    /// The largest number it has been given, for whoever hands out the next.
    pub(crate) fn most_id(&self) -> u64 {
        self.id.0.max(self.expression.phrase.map_or(0, |p| p.0))
    }
}

/// One of the curves a single note carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Expr {
    /// Pitch, in semitones up (or down, negative) from the note's own — a bend
    /// for this note and no other. Within [`Expr::PITCH_RANGE`].
    Pitch,
    /// What the mod wheel does, for this note alone. `[0, 1]`.
    Modulation,
    /// How hard its key is leaned on while it is down: polyphonic aftertouch.
    /// `[0, 1]`.
    Pressure,
}

impl Expr {
    pub const ALL: [Expr; 3] = [Expr::Pitch, Expr::Modulation, Expr::Pressure];

    /// How far a per-note bend may go, in semitones either way: two octaves,
    /// which is the MPE default and more than any guitar string.
    pub const PITCH_RANGE: f32 = 24.0;

    /// The values a point may take.
    pub fn range(self) -> (f32, f32) {
        match self {
            Expr::Pitch => (-Self::PITCH_RANGE, Self::PITCH_RANGE),
            Expr::Modulation | Expr::Pressure => (0.0, 1.0),
        }
    }

    /// The value a note has where its curve says nothing.
    pub fn rest(self) -> f32 {
        0.0
    }

    pub fn name(self) -> &'static str {
        match self {
            Expr::Pitch => "Pitch",
            Expr::Modulation => "Modulation",
            Expr::Pressure => "Pressure",
        }
    }

    /// What a processor calls it.
    pub fn told(self) -> applause_plugin::NoteExpr {
        use applause_plugin::NoteExpr;
        match self {
            Expr::Pitch => NoteExpr::Tuning,
            Expr::Modulation => NoteExpr::Modulation,
            Expr::Pressure => NoteExpr::Pressure,
        }
    }
}

/// One point of a note's curve. `at` is **relative to the note's start**, so
/// the curve moves with the note, the way the note moves with its clip.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ExprPoint {
    pub at: MusicalTime,
    pub value: f32,
    /// How the line goes from here to the next point. Straight in every file
    /// written before it could be anything else, and then not written.
    #[serde(default, skip_serializing_if = "Join::is_straight")]
    pub join: Join,
}

impl ExprPoint {
    /// A point with a straight line to the next.
    pub fn new(at: MusicalTime, value: f32) -> Self {
        let join = Join::STRAIGHT;
        Self { at, value, join }
    }

    /// The same point, with another way to the next.
    pub fn joined(self, join: Join) -> Self {
        Self { join, ..self }
    }
}

/// The way from one point of a note's line to the next: what a
/// [`Breakpoint`](curve::Breakpoint) has for a lane, and [`curve::shape`] is what each looks like.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Join {
    pub interp: Interp,
    /// How far it is bent, −1 to 1.
    #[serde(default)]
    pub tension: f32,
}

impl Join {
    pub const STRAIGHT: Join = Join {
        interp: Interp::Linear,
        tension: 0.0,
    };
    /// Leaves one point level and comes to the next level: a slide as a voice
    /// or a finger makes one.
    pub const SMOOTH: Join = Join {
        interp: Interp::Smooth,
        tension: 0.0,
    };

    /// A line bent this far: up from 0 it starts slowly, down from it at once.
    pub fn bent(tension: f32) -> Self {
        let tension = if tension.is_finite() { tension.clamp(-1.0, 1.0) } else { 0.0 };
        Self {
            interp: Interp::Linear,
            tension,
        }
    }

    pub fn is_straight(&self) -> bool {
        *self == Self::STRAIGHT
    }
}

/// The longest [mark](Expression::mark), in bytes of UTF-8.
pub use applause_plugin::MARK_MAX;

/// A note's own expression: the per-note pitch bend and modulation that MPE
/// controllers play and CLAP calls note expressions, and what is written on
/// it.
///
/// Each curve is a list of points in time order, each [joined](Join) to the
/// next, and held flat before the first and after the last. An empty curve is the
/// note's [`rest`](Expr::rest) value throughout, which is also what a note
/// without the field reads as — so every project written before this existed
/// still means what it meant.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Expression {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pitch: Vec<ExprPoint>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modulation: Vec<ExprPoint>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pressure: Vec<ExprPoint>,
    /// What is written on the note, for its instrument to read as it begins: a
    /// syllable to a voice, a way of playing to a stringed instrument. Most
    /// instruments read nothing, and it stays there for one that does.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mark: String,
    /// The note is written and not played: kept in the clip, drawn hollow,
    /// and passed over by everything that turns the clip into sound. Here
    /// with the rest of what a note carries besides its pitch, place and
    /// velocity, so that it goes wherever the note is copied.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub muted: bool,
    /// The phrase it is part of. The notes of a clip that name the same one are
    /// a single line for a single voice, in order of time: the first is struck,
    /// and each of the others takes the sound over from the one before it, which
    /// lasts until then. Of those that begin together the highest is played.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phrase: Option<PhraseId>,
    /// The MIDI channel it is on, counted from 0 as MIDI does; people count from
    /// 1. A plugin with several parts plays each on its own, and a MIDI file
    /// says it. The built-in instruments are one part each and play them all.
    #[serde(default, skip_serializing_if = "is_first")]
    pub channel: u8,
    /// How fast its key comes up, `[0, 1]`: MIDI's release velocity, which some
    /// pianos and organs end a note by. Nothing is said of it at 0.
    #[serde(default, skip_serializing_if = "is_still")]
    pub release: f32,
    /// How far it is off its key, in cents: a third that is exact is 14 under the
    /// keyboard's. Counted from where the song's [tuning](crate::tuning) has the key,
    /// and what it is [bent](Expr::Pitch) by comes on top.
    #[serde(default, skip_serializing_if = "is_still")]
    pub tune: f32,
    /// The string it is to be fingered on in tablature, counted from the one by
    /// the thumb, where somebody chose it. Without one the fingering does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub string: Option<u8>,
}

/// The furthest a note may be off its key, in cents.
pub const MOST_TUNE: f32 = 100.0 * Expr::PITCH_RANGE;

/// Give the phrases these commands put notes in numbers of their own, the same
/// for the same phrase: for a copy of notes that lands in one clip with them, or
/// it would be one line with what it is a copy of.
pub fn own_phrases(commands: &mut [crate::document::Command], ids: &mut IdAlloc) {
    let mut own = std::collections::HashMap::new();
    for c in commands {
        if let crate::document::Command::Note(NoteCommand::SetPhrase { phrase: Some(p), .. }) = c {
            *p = *own.entry(*p).or_insert_with(|| ids.phrase());
        }
    }
}

/// How the notes of a clip follow one another in their phrases, note for note as
/// they are given: what each goes on from, and which are passed over. A muted
/// note is in no phrase while it is muted.
pub fn phrases(notes: &[Note]) -> Vec<applause_plugin::Place> {
    applause_plugin::lined_up(notes, |n| {
        let e = &n.expression;
        Some((e.phrase.filter(|_| !e.muted)?, n.start, n.pitch))
    })
}

/// How many channels there are for a note to be on.
pub use applause_plugin::CHANNELS;

fn is_first(channel: &u8) -> bool {
    *channel == 0
}

fn is_still(release: &f32) -> bool {
    *release == 0.0
}

impl Expression {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    pub fn get(&self, which: Expr) -> &[ExprPoint] {
        match which {
            Expr::Pitch => &self.pitch,
            Expr::Modulation => &self.modulation,
            Expr::Pressure => &self.pressure,
        }
    }

    pub fn get_mut(&mut self, which: Expr) -> &mut Vec<ExprPoint> {
        match which {
            Expr::Pitch => &mut self.pitch,
            Expr::Modulation => &mut self.modulation,
            Expr::Pressure => &mut self.pressure,
        }
    }

    /// The curve's value at `at`, relative to the note's start.
    pub fn value(&self, which: Expr, at: MusicalTime) -> f32 {
        value_at(self.get(which), at).unwrap_or(which.rest())
    }

    /// Whether there is anything for an instrument to be told of it: a curve, or
    /// for the pitch a note that is off its key all along.
    pub fn says(&self, which: Expr) -> bool {
        !self.get(which).is_empty() || which == Expr::Pitch && self.tune != 0.0
    }

    /// What an instrument is told there: [`value`](Self::value), and for the pitch
    /// what the note is off its key besides.
    pub fn told(&self, which: Expr, at: MusicalTime) -> f32 {
        let off = match which {
            Expr::Pitch => self.tune / 100.0,
            _ => 0.0,
        };
        self.value(which, at) + off
    }

    /// The commands that give `note` these curves and this mark: what a copy of
    /// a note issues after its `Add`, which carries only pitch, place and
    /// velocity. None at all for a note without expression.
    pub fn commands(
        &self,
        track: TrackId,
        clip: ClipId,
        note: NoteId,
    ) -> impl Iterator<Item = crate::document::Command> + '_ {
        Expr::ALL
            .into_iter()
            .filter(|w| !self.get(*w).is_empty())
            .map(move |which| {
                NoteCommand::SetExpression {
                    track,
                    clip,
                    note,
                    which,
                    points: self.get(which).to_vec(),
                }
                .into()
            })
            .chain((!self.mark.is_empty()).then(|| {
                NoteCommand::SetMark {
                    track,
                    clip,
                    note,
                    mark: self.mark.clone(),
                }
                .into()
            }))
            .chain(self.muted.then(|| {
                NoteCommand::SetMuted {
                    track,
                    clip,
                    note,
                    muted: true,
                }
                .into()
            }))
            .chain(self.phrase.map(|phrase| {
                NoteCommand::SetPhrase {
                    track,
                    clip,
                    note,
                    phrase: Some(phrase),
                }
                .into()
            }))
            .chain((self.channel != 0).then(|| {
                NoteCommand::SetChannel {
                    track,
                    clip,
                    note,
                    channel: self.channel,
                }
                .into()
            }))
            .chain((self.release != 0.0).then(|| {
                NoteCommand::SetRelease {
                    track,
                    clip,
                    note,
                    release: self.release,
                }
                .into()
            }))
            .chain((self.tune != 0.0).then(|| {
                NoteCommand::SetTune {
                    track,
                    clip,
                    note,
                    cents: self.tune,
                }
                .into()
            }))
            .chain(self.string.map(|string| {
                NoteCommand::SetString {
                    track,
                    clip,
                    note,
                    string: Some(string),
                }
                .into()
            }))
    }

    /// The same curves for a note that now starts `by` later than it did — a
    /// split's right half, which has to go on bending where the whole note
    /// was. The value at the new start is kept as a point, so nothing jumps.
    /// It is struck again there, and so it is played the way it says again; in a
    /// phrase, it is still in it.
    pub fn shifted(&self, by: MusicalTime) -> Self {
        let mut out = Expression {
            mark: self.mark.clone(),
            muted: self.muted,
            phrase: self.phrase,
            channel: self.channel,
            release: self.release,
            tune: self.tune,
            string: self.string,
            ..Default::default()
        };
        for which in Expr::ALL {
            let pts = self.get(which);
            if pts.is_empty() {
                continue;
            }
            let mut v = since(pts, by);
            v.iter_mut().for_each(|p| p.at = p.at - by);
            *out.get_mut(which) = v;
        }
        out
    }
}

/// A curve's value at `at`: along the [`Join`] between points, flat beyond
/// them, `None` for a curve with no points.
pub fn value_at(points: &[ExprPoint], at: MusicalTime) -> Option<f32> {
    let first = points.first()?;
    if at <= first.at {
        return Some(first.value);
    }
    for w in points.windows(2) {
        let (a, b) = (w[0], w[1]);
        if at < b.at {
            let span = (b.at - a.at).ticks() as f64;
            if span <= 0.0 {
                return Some(b.value);
            }
            let t = (at - a.at).ticks() as f64 / span;
            let t = match a.join.is_straight() {
                true => t,
                false => curve::shape(a.join.interp, f64::from(a.join.tension), t),
            };
            return Some(a.value + (b.value - a.value) * t as f32);
        }
    }
    points.last().map(|p| p.value)
}

/// A curve from `at` on, with a point there: it goes on as it did, whatever way
/// it was on between two points. Empty for an empty one.
pub fn since(points: &[ExprPoint], at: MusicalTime) -> Vec<ExprPoint> {
    let Some(value) = value_at(points, at) else {
        return Vec::new();
    };
    let next = points.partition_point(|p| p.at <= at);
    let mut out = match (next.checked_sub(1).map(|i| points[i]), points.get(next)) {
        (Some(a), _) if a.at == at => vec![a],
        (Some(a), Some(b)) => part(a, *b, (at, b.at)),
        _ => vec![ExprPoint::new(at, value)],
    };
    out.extend_from_slice(&points[next..]);
    out
}

/// A curve up to `at`, with a point there: what comes before [`since`]. Where
/// the curve steps at `at`, this ends before the step.
pub fn until(points: &[ExprPoint], at: MusicalTime) -> Vec<ExprPoint> {
    let n = points.partition_point(|p| p.at < at);
    let mut out = points[..n].to_vec();
    match (out.last().copied(), points.get(n)) {
        (_, Some(b)) if b.at == at => out.push(b.joined(Join::STRAIGHT)),
        (Some(a), Some(b)) => {
            let value = value_at(points, at).unwrap_or(b.value);
            out.pop();
            out.extend(part(a, *b, (a.at, at)));
            out.push(ExprPoint::new(at, value));
        }
        (Some(a), None) => out.push(ExprPoint::new(at, a.value)),
        (None, Some(b)) => out.push(ExprPoint::new(at, b.value)),
        (None, None) => {}
    }
    out
}

/// The line from `a` to `b` between two times of it: the points it takes from
/// the first of them up to the second, which is not among them.
///
/// Part of a straight line is one, and part of a bent one is one bent by less.
/// No part of an S is any of the three, so it is as many bends as follow it to a
/// two-hundredth of its height: a note cut in the middle of a slide slides on.
fn part(a: ExprPoint, b: ExprPoint, (from, to): (MusicalTime, MusicalTime)) -> Vec<ExprPoint> {
    const PIECES: i64 = 8;
    let span = (b.at - a.at).0;
    let whole = f64::from(b.value) - f64::from(a.value);
    let up = |at: f64| {
        let u = (at - a.at.0 as f64) / span as f64;
        curve::shape(a.join.interp, f64::from(a.join.tension), u)
    };
    let reads = |at: MusicalTime| (f64::from(a.value) + whole * up(at.0 as f64)) as f32;
    match a.join.interp {
        Interp::Linear => {
            let share = (to - from).0 as f32 / span as f32;
            let join = Join::bent(a.join.tension * share);
            vec![ExprPoint::new(from, reads(from)).joined(join)]
        }
        Interp::Hold => vec![ExprPoint::new(from, a.value).joined(a.join)],
        Interp::Smooth => {
            let inner = (1..PIECES).map(|k| MusicalTime(a.at.0 + span * k / PIECES));
            let mut at: Vec<_> = inner.filter(|t| from < *t && *t < to).collect();
            at.insert(0, from);
            at.push(to);
            let piece = |w: &[MusicalTime]| {
                let (lo, hi) = (up(w[0].0 as f64), up(w[1].0 as f64));
                let mid = up((w[0].0 + w[1].0) as f64 / 2.0);
                let tension = match hi - lo > 1e-9 {
                    true => curve::tension_for_midpoint((mid - lo) / (hi - lo)),
                    false => 0.0,
                };
                ExprPoint::new(w[0], reads(w[0])).joined(Join::bent(tension as f32))
            };
            at.windows(2).map(piece).collect()
        }
    }
}

/// Why a curve cannot be set: points out of order, before the note, or out of
/// range. `None` when it is fine.
fn invalid(which: Expr, points: &[ExprPoint]) -> Option<String> {
    let (lo, hi) = which.range();
    if let Some(p) = points
        .iter()
        .find(|p| !p.value.is_finite() || p.value < lo || p.value > hi)
    {
        return Some(format!(
            "{} must be in [{lo}, {hi}], got {}",
            which.name().to_lowercase(),
            p.value
        ));
    }
    if points.iter().any(|p| !(-1.0..=1.0).contains(&p.join.tension)) {
        return Some("an expression point's line bends from -1 to 1".into());
    }
    if points.iter().any(|p| p.at < MusicalTime::ZERO) {
        return Some("an expression point cannot come before its note".into());
    }
    if points.windows(2).any(|w| w[1].at < w[0].at) {
        return Some("expression points must be in time order".into());
    }
    None
}

/// Why a mark cannot be written. `None` when it can.
fn unwritable(mark: &str) -> Option<String> {
    if mark.len() > MARK_MAX {
        return Some(format!(
            "a mark must fit in {MARK_MAX} bytes, got {}",
            mark.len()
        ));
    }
    if mark.chars().any(char::is_control) {
        return Some("a mark is one line of plain text".into());
    }
    None
}

/// Note editing.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize, Commands)]
#[commands(domain = "note", category = Note)]
pub enum NoteCommand {
    Add {
        track: TrackId,
        clip: ClipId,
        note: NoteId,
        #[param(min = 0, max = 127)]
        pitch: u8,
        start: MusicalTime,
        len: MusicalTime,
        #[param(min = 0.0, max = 1.0)]
        velocity: f32,
    },
    Remove {
        track: TrackId,
        clip: ClipId,
        note: NoteId,
    },
    /// Pitch and position together — dragging a note in a piano roll changes
    /// both at once, and it is one undo step.
    Move {
        track: TrackId,
        clip: ClipId,
        note: NoteId,
        #[param(min = 0, max = 127)]
        pitch: u8,
        start: MusicalTime,
    },
    Resize {
        track: TrackId,
        clip: ClipId,
        note: NoteId,
        len: MusicalTime,
    },
    SetVelocity {
        track: TrackId,
        clip: ClipId,
        note: NoteId,
        #[param(min = 0.0, max = 1.0)]
        velocity: f32,
    },
    /// Replace one of a note's expression curves. An empty list clears it.
    SetExpression {
        track: TrackId,
        clip: ClipId,
        note: NoteId,
        which: Expr,
        points: Vec<ExprPoint>,
    },
    /// Write on a note, for its instrument to read: see [`Expression::mark`].
    /// An empty one clears it.
    SetMark {
        track: TrackId,
        clip: ClipId,
        note: NoteId,
        mark: String,
    },
    /// Leave a note written and stop playing it, or play it again: see
    /// [`Expression::muted`].
    SetMuted {
        track: TrackId,
        clip: ClipId,
        note: NoteId,
        muted: bool,
    },
    /// Make a note part of a phrase, or of none: see [`Expression::phrase`].
    SetPhrase {
        track: TrackId,
        clip: ClipId,
        note: NoteId,
        phrase: Option<PhraseId>,
    },
    /// Put a note on a MIDI channel, counted from 0: see
    /// [`Expression::channel`].
    SetChannel {
        track: TrackId,
        clip: ClipId,
        note: NoteId,
        #[param(min = 0, max = 15)]
        channel: u8,
    },
    /// How fast a note's key comes up: see [`Expression::release`].
    SetRelease {
        track: TrackId,
        clip: ClipId,
        note: NoteId,
        #[param(min = 0.0, max = 1.0)]
        release: f32,
    },
    /// Put a note off its key by so many cents, or back on it: see
    /// [`Expression::tune`].
    SetTune {
        track: TrackId,
        clip: ClipId,
        note: NoteId,
        #[param(min = -2400.0, max = 2400.0)]
        cents: f32,
    },
    /// Say which string a note is fingered on, or leave it to the fingering: see
    /// [`Expression::string`].
    SetString {
        track: TrackId,
        clip: ClipId,
        note: NoteId,
        string: Option<u8>,
    },
}

/// What actually changed inside a clip.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum NoteEvent {
    Added {
        track: TrackId,
        clip: ClipId,
        note: NoteId,
        pitch: u8,
        start: MusicalTime,
        len: MusicalTime,
        velocity: f32,
    },
    Removed {
        track: TrackId,
        clip: ClipId,
        note: NoteId,
    },
    Moved {
        track: TrackId,
        clip: ClipId,
        note: NoteId,
        pitch: u8,
        start: MusicalTime,
    },
    Resized {
        track: TrackId,
        clip: ClipId,
        note: NoteId,
        len: MusicalTime,
    },
    VelocityChanged {
        track: TrackId,
        clip: ClipId,
        note: NoteId,
        velocity: f32,
    },
    ExpressionChanged {
        track: TrackId,
        clip: ClipId,
        note: NoteId,
        which: Expr,
        points: Vec<ExprPoint>,
    },
    MarkChanged {
        track: TrackId,
        clip: ClipId,
        note: NoteId,
        mark: String,
    },
    MutedChanged {
        track: TrackId,
        clip: ClipId,
        note: NoteId,
        muted: bool,
    },
    PhraseChanged {
        track: TrackId,
        clip: ClipId,
        note: NoteId,
        phrase: Option<PhraseId>,
    },
    ChannelChanged {
        track: TrackId,
        clip: ClipId,
        note: NoteId,
        channel: u8,
    },
    ReleaseChanged {
        track: TrackId,
        clip: ClipId,
        note: NoteId,
        release: f32,
    },
    TuneChanged {
        track: TrackId,
        clip: ClipId,
        note: NoteId,
        cents: f32,
    },
    StringChanged {
        track: TrackId,
        clip: ClipId,
        note: NoteId,
        string: Option<u8>,
    },
}

impl Document {
    pub(crate) fn apply_note(&mut self, cmd: NoteCommand) -> Vec<Event> {
        use NoteCommand as C;
        use NoteEvent as E;
        match cmd {
            C::Add {
                track,
                clip,
                note,
                pitch,
                start,
                len,
                velocity,
            } => {
                if pitch > 127 {
                    return reject(format!("pitch must be in [0, 127], got {pitch}"));
                }
                if !velocity.is_finite() || !(0.0..=1.0).contains(&velocity) {
                    return reject(format!("note velocity must be in [0, 1], got {velocity}"));
                }
                let Some(c) = self.clip_mut(track, clip) else {
                    return reject(format!("no such clip {clip} on track {track}"));
                };
                if c.notes.iter().any(|n| n.id == note) {
                    return reject(format!("note {note} already exists in clip {clip}"));
                }
                let (start, len) = (start.at_least_zero(), len.at_least_zero());
                c.notes.push(Note::plain(note, pitch, start, len, velocity));
                vec![E::Added {
                    track,
                    clip,
                    note,
                    pitch,
                    start,
                    len,
                    velocity,
                }
                .into()]
            }

            C::Remove { track, clip, note } => {
                let Some(c) = self.clip_mut(track, clip) else {
                    return reject(format!("no such clip {clip} on track {track}"));
                };
                match c.notes.iter().position(|n| n.id == note) {
                    Some(i) => drop(c.notes.remove(i)),
                    None => return reject(format!("no such note {note} in clip {clip}")),
                }
                vec![E::Removed { track, clip, note }.into()]
            }

            C::Move {
                track,
                clip,
                note,
                pitch,
                start,
            } => {
                if pitch > 127 {
                    return reject(format!("pitch must be in [0, 127], got {pitch}"));
                }
                let start = start.at_least_zero();
                let Some(c) = self.clip_mut(track, clip) else {
                    return reject(format!("no such clip {clip} on track {track}"));
                };
                match c.notes.iter_mut().find(|n| n.id == note) {
                    // Order in the list is identity, so a move never reorders.
                    Some(n) => {
                        n.pitch = pitch;
                        n.start = start;
                    }
                    None => return reject(format!("no such note {note} in clip {clip}")),
                }
                vec![E::Moved {
                    track,
                    clip,
                    note,
                    pitch,
                    start,
                }
                .into()]
            }

            C::Resize {
                track,
                clip,
                note,
                len,
            } => {
                let len = len.at_least_zero();
                let Some(c) = self.clip_mut(track, clip) else {
                    return reject(format!("no such clip {clip} on track {track}"));
                };
                match c.notes.iter_mut().find(|n| n.id == note) {
                    Some(n) => n.len = len,
                    None => return reject(format!("no such note {note} in clip {clip}")),
                }
                vec![E::Resized {
                    track,
                    clip,
                    note,
                    len,
                }
                .into()]
            }

            C::SetVelocity {
                track,
                clip,
                note,
                velocity,
            } => {
                if !velocity.is_finite() || !(0.0..=1.0).contains(&velocity) {
                    return reject(format!("note velocity must be in [0, 1], got {velocity}"));
                }
                let Some(c) = self.clip_mut(track, clip) else {
                    return reject(format!("no such clip {clip} on track {track}"));
                };
                match c.notes.iter_mut().find(|n| n.id == note) {
                    Some(n) => n.velocity = velocity,
                    None => return reject(format!("no such note {note} in clip {clip}")),
                }
                vec![E::VelocityChanged {
                    track,
                    clip,
                    note,
                    velocity,
                }
                .into()]
            }

            C::SetExpression {
                track,
                clip,
                note,
                which,
                points,
            } => {
                if let Some(why) = invalid(which, &points) {
                    return reject(why);
                }
                let Some(c) = self.clip_mut(track, clip) else {
                    return reject(format!("no such clip {clip} on track {track}"));
                };
                match c.notes.iter_mut().find(|n| n.id == note) {
                    Some(n) => *n.expression.get_mut(which) = points.clone(),
                    None => return reject(format!("no such note {note} in clip {clip}")),
                }
                vec![E::ExpressionChanged {
                    track,
                    clip,
                    note,
                    which,
                    points,
                }
                .into()]
            }

            C::SetMark {
                track,
                clip,
                note,
                mark,
            } => {
                if let Some(why) = unwritable(&mark) {
                    return reject(why);
                }
                let Some(c) = self.clip_mut(track, clip) else {
                    return reject(format!("no such clip {clip} on track {track}"));
                };
                match c.notes.iter_mut().find(|n| n.id == note) {
                    Some(n) => n.expression.mark.clone_from(&mark),
                    None => return reject(format!("no such note {note} in clip {clip}")),
                }
                vec![E::MarkChanged {
                    track,
                    clip,
                    note,
                    mark,
                }
                .into()]
            }

            C::SetMuted {
                track,
                clip,
                note,
                muted,
            } => {
                let Some(c) = self.clip_mut(track, clip) else {
                    return reject(format!("no such clip {clip} on track {track}"));
                };
                match c.notes.iter_mut().find(|n| n.id == note) {
                    Some(n) => n.expression.muted = muted,
                    None => return reject(format!("no such note {note} in clip {clip}")),
                }
                vec![E::MutedChanged {
                    track,
                    clip,
                    note,
                    muted,
                }
                .into()]
            }

            C::SetPhrase {
                track,
                clip,
                note,
                phrase,
            } => {
                let Some(c) = self.clip_mut(track, clip) else {
                    return reject(format!("no such clip {clip} on track {track}"));
                };
                match c.notes.iter_mut().find(|n| n.id == note) {
                    Some(n) => n.expression.phrase = phrase,
                    None => return reject(format!("no such note {note} in clip {clip}")),
                }
                vec![E::PhraseChanged {
                    track,
                    clip,
                    note,
                    phrase,
                }
                .into()]
            }

            C::SetChannel {
                track,
                clip,
                note,
                channel,
            } => {
                if channel >= CHANNELS {
                    return reject(format!("a channel must be in [0, 15], got {channel}"));
                }
                let Some(c) = self.clip_mut(track, clip) else {
                    return reject(format!("no such clip {clip} on track {track}"));
                };
                match c.notes.iter_mut().find(|n| n.id == note) {
                    Some(n) => n.expression.channel = channel,
                    None => return reject(format!("no such note {note} in clip {clip}")),
                }
                vec![E::ChannelChanged {
                    track,
                    clip,
                    note,
                    channel,
                }
                .into()]
            }

            C::SetRelease {
                track,
                clip,
                note,
                release,
            } => {
                if !(0.0..=1.0).contains(&release) {
                    return reject(format!("a release must be in [0, 1], got {release}"));
                }
                let Some(c) = self.clip_mut(track, clip) else {
                    return reject(format!("no such clip {clip} on track {track}"));
                };
                match c.notes.iter_mut().find(|n| n.id == note) {
                    Some(n) => n.expression.release = release,
                    None => return reject(format!("no such note {note} in clip {clip}")),
                }
                vec![E::ReleaseChanged {
                    track,
                    clip,
                    note,
                    release,
                }
                .into()]
            }

            C::SetString {
                track,
                clip,
                note,
                string,
            } => {
                let Some(c) = self.clip_mut(track, clip) else {
                    return reject(format!("no such clip {clip} on track {track}"));
                };
                match c.notes.iter_mut().find(|n| n.id == note) {
                    Some(n) => n.expression.string = string,
                    None => return reject(format!("no such note {note} in clip {clip}")),
                }
                vec![E::StringChanged {
                    track,
                    clip,
                    note,
                    string,
                }
                .into()]
            }

            C::SetTune {
                track,
                clip,
                note,
                cents,
            } => {
                if !(-MOST_TUNE..=MOST_TUNE).contains(&cents) {
                    return reject(format!("a note can be off its key by {MOST_TUNE} cents at most, not {cents}"));
                }
                let Some(c) = self.clip_mut(track, clip) else {
                    return reject(format!("no such clip {clip} on track {track}"));
                };
                match c.notes.iter_mut().find(|n| n.id == note) {
                    Some(n) => n.expression.tune = cents,
                    None => return reject(format!("no such note {note} in clip {clip}")),
                }
                vec![E::TuneChanged {
                    track,
                    clip,
                    note,
                    cents,
                }
                .into()]
            }
        }
    }

    pub(crate) fn fold_note(&mut self, ev: &NoteEvent) {
        use NoteEvent as E;
        match ev {
            E::Added {
                track,
                clip,
                note,
                pitch,
                start,
                len,
                velocity,
            } => {
                if let Some(c) = self.clip_mut(*track, *clip) {
                    if !c.notes.iter().any(|n| n.id == *note) {
                        c.notes
                            .push(Note::plain(*note, *pitch, *start, *len, *velocity));
                    }
                }
            }
            E::Removed { track, clip, note } => {
                if let Some(c) = self.clip_mut(*track, *clip) {
                    c.notes.retain(|n| n.id != *note);
                }
            }
            E::Moved {
                track,
                clip,
                note,
                pitch,
                start,
            } => {
                if let Some(n) = self.note_mut(*track, *clip, *note) {
                    n.pitch = *pitch;
                    n.start = *start;
                }
            }
            E::Resized {
                track,
                clip,
                note,
                len,
            } => {
                if let Some(n) = self.note_mut(*track, *clip, *note) {
                    n.len = *len;
                }
            }
            E::VelocityChanged {
                track,
                clip,
                note,
                velocity,
            } => {
                if let Some(n) = self.note_mut(*track, *clip, *note) {
                    n.velocity = *velocity;
                }
            }
            E::ExpressionChanged {
                track,
                clip,
                note,
                which,
                points,
            } => {
                if let Some(n) = self.note_mut(*track, *clip, *note) {
                    *n.expression.get_mut(*which) = points.clone();
                }
            }
            E::MarkChanged {
                track,
                clip,
                note,
                mark,
            } => {
                if let Some(n) = self.note_mut(*track, *clip, *note) {
                    n.expression.mark.clone_from(mark);
                }
            }
            E::MutedChanged {
                track,
                clip,
                note,
                muted,
            } => {
                if let Some(n) = self.note_mut(*track, *clip, *note) {
                    n.expression.muted = *muted;
                }
            }
            E::PhraseChanged {
                track,
                clip,
                note,
                phrase,
            } => {
                if let Some(n) = self.note_mut(*track, *clip, *note) {
                    n.expression.phrase = *phrase;
                }
            }
            E::ChannelChanged {
                track,
                clip,
                note,
                channel,
            } => {
                if let Some(n) = self.note_mut(*track, *clip, *note) {
                    n.expression.channel = *channel;
                }
            }
            E::ReleaseChanged {
                track,
                clip,
                note,
                release,
            } => {
                if let Some(n) = self.note_mut(*track, *clip, *note) {
                    n.expression.release = *release;
                }
            }
            E::StringChanged {
                track,
                clip,
                note,
                string,
            } => {
                if let Some(n) = self.note_mut(*track, *clip, *note) {
                    n.expression.string = *string;
                }
            }
            E::TuneChanged {
                track,
                clip,
                note,
                cents,
            } => {
                if let Some(n) = self.note_mut(*track, *clip, *note) {
                    n.expression.tune = *cents;
                }
            }
        }
    }

    /// A MIDI clip by track and id, for mutation. Active clips only — a stashed
    /// take is not edited in place.
    fn clip_mut(&mut self, track: TrackId, clip: ClipId) -> Option<&mut Clip> {
        self.track_mut(track)?.clip_mut(clip)
    }

    fn note_mut(&mut self, track: TrackId, clip: ClipId, note: NoteId) -> Option<&mut Note> {
        self.clip_mut(track, clip)?
            .notes
            .iter_mut()
            .find(|n| n.id == note)
    }
}

// ---------------------------------------------------------------------------
// diff support
// ---------------------------------------------------------------------------

use crate::diff::emit;

/// Diff a clip's notes.
///
/// A matching sequence of ids means every note can be diffed in place, so the
/// gestures that dominate editing — nudge, stretch, re-velocity — cost one event
/// each. Anything else (a note added, removed, or reordered) rebuilds the list,
/// which is the only unambiguous answer when ids no longer line up.
pub(crate) fn diff_notes(events: &mut Vec<Event>, work: &mut Document, track: TrackId, nc: &Clip) {
    let wc = work
        .track(track)
        .and_then(|t| t.clips.iter().find(|c| c.id == nc.id))
        .expect("clip present")
        .clone();
    let ids_match = wc.notes.len() == nc.notes.len()
        && wc.notes.iter().zip(&nc.notes).all(|(a, b)| a.id == b.id);

    if !ids_match {
        for note in wc.notes.iter().map(|n| n.id).collect::<Vec<_>>() {
            emit(
                events,
                work,
                NoteEvent::Removed {
                    track,
                    clip: nc.id,
                    note,
                }
                .into(),
            );
        }
        for n in &nc.notes {
            emit(
                events,
                work,
                NoteEvent::Added {
                    track,
                    clip: nc.id,
                    note: n.id,
                    pitch: n.pitch,
                    start: n.start,
                    len: n.len,
                    velocity: n.velocity,
                }
                .into(),
            );
            diff_expression(events, work, track, nc.id, &Expression::default(), n);
        }
        return;
    }

    for (wn, nn) in wc.notes.iter().zip(&nc.notes) {
        if wn.pitch != nn.pitch || wn.start != nn.start {
            emit(
                events,
                work,
                NoteEvent::Moved {
                    track,
                    clip: nc.id,
                    note: nn.id,
                    pitch: nn.pitch,
                    start: nn.start,
                }
                .into(),
            );
        }
        if wn.len != nn.len {
            emit(
                events,
                work,
                NoteEvent::Resized {
                    track,
                    clip: nc.id,
                    note: nn.id,
                    len: nn.len,
                }
                .into(),
            );
        }
        if wn.velocity != nn.velocity {
            emit(
                events,
                work,
                NoteEvent::VelocityChanged {
                    track,
                    clip: nc.id,
                    note: nn.id,
                    velocity: nn.velocity,
                }
                .into(),
            );
        }
        diff_expression(events, work, track, nc.id, &wn.expression, nn);
    }
}

/// One event for each of a note's curves that differs from `was`, and one for
/// its mark.
fn diff_expression(
    events: &mut Vec<Event>,
    work: &mut Document,
    track: TrackId,
    clip: ClipId,
    was: &Expression,
    now: &Note,
) {
    for which in Expr::ALL {
        if was.get(which) != now.expression.get(which) {
            emit(
                events,
                work,
                NoteEvent::ExpressionChanged {
                    track,
                    clip,
                    note: now.id,
                    which,
                    points: now.expression.get(which).to_vec(),
                }
                .into(),
            );
        }
    }
    if was.mark != now.expression.mark {
        emit(
            events,
            work,
            NoteEvent::MarkChanged {
                track,
                clip,
                note: now.id,
                mark: now.expression.mark.clone(),
            }
            .into(),
        );
    }
    if was.muted != now.expression.muted {
        emit(
            events,
            work,
            NoteEvent::MutedChanged {
                track,
                clip,
                note: now.id,
                muted: now.expression.muted,
            }
            .into(),
        );
    }
    if was.phrase != now.expression.phrase {
        emit(
            events,
            work,
            NoteEvent::PhraseChanged {
                track,
                clip,
                note: now.id,
                phrase: now.expression.phrase,
            }
            .into(),
        );
    }
    if was.channel != now.expression.channel {
        emit(
            events,
            work,
            NoteEvent::ChannelChanged {
                track,
                clip,
                note: now.id,
                channel: now.expression.channel,
            }
            .into(),
        );
    }
    if was.release != now.expression.release {
        emit(
            events,
            work,
            NoteEvent::ReleaseChanged {
                track,
                clip,
                note: now.id,
                release: now.expression.release,
            }
            .into(),
        );
    }
    if was.string != now.expression.string {
        emit(
            events,
            work,
            NoteEvent::StringChanged {
                track,
                clip,
                note: now.id,
                string: now.expression.string,
            }
            .into(),
        );
    }
    if was.tune != now.expression.tune {
        emit(
            events,
            work,
            NoteEvent::TuneChanged {
                track,
                clip,
                note: now.id,
                cents: now.expression.tune,
            }
            .into(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip::ClipCommand;
    use crate::track::{TrackCommand, TrackKind};

    const T: TrackId = TrackId(1);
    const C: ClipId = ClipId(10);

    fn doc() -> Document {
        let mut d = Document::default();
        d.apply(TrackCommand::Add {
            id: T,
            kind: TrackKind::Midi,
            name: "synth".into(),
        });
        d.apply(ClipCommand::AddMidi {
            track: T,
            clip: C,
            start: MusicalTime::ZERO,
            len: MusicalTime::BEAT * 4,
        });
        d
    }

    fn add(d: &mut Document, note: u64, pitch: u8, start: MusicalTime) -> Vec<Event> {
        d.apply(NoteCommand::Add {
            track: T,
            clip: C,
            note: NoteId(note),
            pitch,
            start,
            len: MusicalTime::BEAT,
            velocity: 0.8,
        })
    }

    fn pt(at: MusicalTime, value: f32) -> ExprPoint {
        ExprPoint::new(at, value)
    }

    #[test]
    fn a_curve_is_straight_between_its_points_and_flat_beyond_them() {
        let b = MusicalTime::BEAT;
        let e = Expression {
            pitch: vec![pt(b, 0.0), pt(b * 3, 2.0)],
            ..Default::default()
        };
        assert_eq!(e.value(Expr::Pitch, MusicalTime::ZERO), 0.0);
        assert_eq!(e.value(Expr::Pitch, b * 2), 1.0);
        assert_eq!(e.value(Expr::Pitch, b * 9), 2.0);
        assert_eq!(e.value(Expr::Modulation, b), 0.0, "an empty curve rests");
    }

    #[test]
    fn a_split_notes_second_half_bends_on_from_where_it_was() {
        let b = MusicalTime::BEAT;
        let e = Expression {
            pitch: vec![pt(MusicalTime::ZERO, 0.0), pt(b * 2, 4.0)],
            ..Default::default()
        };
        let tail = e.shifted(b);
        assert_eq!(tail.pitch, [pt(MusicalTime::ZERO, 2.0), pt(b, 4.0)]);
        assert!(
            tail.modulation.is_empty(),
            "nothing invented for an empty curve"
        );
    }

    #[test]
    fn a_curved_line_cut_in_two_goes_where_it_went() {
        let t = |k: i64| MusicalTime(k * 48);
        let bent = |tension| Join::bent(tension);
        for (join, near) in [(Join::STRAIGHT, 1e-5), (bent(0.6), 1e-3), (bent(-0.9), 1e-3), (Join::SMOOTH, 0.02)] {
            let whole = [pt(t(10), 0.0).joined(join), pt(t(50), 4.0).joined(bent(0.3)), pt(t(90), 1.0)];
            let read = |line: &[ExprPoint], k| value_at(line, t(k)).unwrap();
            assert_eq!((read(&whole, 10), read(&whole, 50)), (0.0, 4.0));
            for cut in [0, 10, 23, 50, 77, 90, 95] {
                let (a, b) = (until(&whole, t(cut)), since(&whole, t(cut)));
                assert_eq!((a.last().unwrap().at, b[0].at), (t(cut), t(cut)));
                for k in 0..=100 {
                    let half = if k <= cut { &a } else { &b };
                    let (got, want) = (read(half, k), read(&whole, k));
                    assert!((got - want).abs() <= near, "{join:?} cut at {cut}: {got}, not {want}, at {k}");
                }
            }
        }
        assert!(since(&[], t(3)).is_empty() && until(&[], t(3)).is_empty());
        // A step goes to both: one ends before it, the other begins after.
        let step = [pt(t(5), 0.0), pt(t(5), 2.0)];
        assert_eq!((until(&step, t(5)), since(&step, t(5))), (vec![step[0]], vec![step[1]]));
    }

    #[test]
    fn a_straight_line_is_written_as_it_always_was_and_a_curved_one_comes_back() {
        let text = serde_json::to_string(&pt(MusicalTime(5), 1.0)).unwrap();
        assert_eq!(text, r#"{"at":5,"value":1.0}"#);
        for p in [pt(MusicalTime(5), 1.0), pt(MusicalTime(5), 1.0).joined(Join::SMOOTH)] {
            let text = serde_json::to_string(&p).unwrap();
            assert_eq!(serde_json::from_str::<ExprPoint>(&text).unwrap(), p);
        }
    }

    #[test]
    fn a_mark_is_one_short_line_and_is_undone() {
        let mut d = doc();
        add(&mut d, 1, 60, MusicalTime::ZERO);
        let set = |mark: &str| NoteCommand::SetMark {
            track: T,
            clip: C,
            note: NoteId(1),
            mark: mark.into(),
        };
        let before = d.clone();
        for bad in ["two\nlines", &"x".repeat(MARK_MAX + 1)] {
            assert!(matches!(
                d.apply(set(bad)).as_slice(),
                [Event::Rejected { .. }]
            ));
        }
        assert_eq!(d, before);
        d.apply(set("hel-"));
        let e = &d.tracks[0].clips[0].notes[0].expression;
        assert_eq!(e.mark, "hel-");
        assert!(!e.is_empty(), "so that a copy of the note carries it");
        let copied: Vec<_> = e.commands(T, C, NoteId(1)).collect();
        assert_eq!(copied, [set("hel-").into()]);
        let mut back = d.clone();
        for ev in crate::diff::diff(&d, &before) {
            back.fold(&ev);
        }
        assert_eq!(back, before);
        d.apply(set(""));
        assert_eq!(d, before, "nothing left behind");
    }

    #[test]
    fn a_curve_out_of_range_or_out_of_order_is_refused_and_one_in_is_undone_whole() {
        let mut d = doc();
        add(&mut d, 1, 60, MusicalTime::ZERO);
        let set = |which, points| NoteCommand::SetExpression {
            track: T,
            clip: C,
            note: NoteId(1),
            which,
            points,
        };
        let b = MusicalTime::BEAT;
        let before = d.clone();
        for bad in [
            set(Expr::Pitch, vec![pt(b, 30.0)]),
            set(Expr::Modulation, vec![pt(b, -0.5)]),
            set(Expr::Pitch, vec![pt(b, 1.0), pt(MusicalTime::ZERO, 1.0)]),
        ] {
            assert!(matches!(d.apply(bad).as_slice(), [Event::Rejected { .. }]));
        }
        assert_eq!(d, before);
        let curve = vec![pt(MusicalTime::ZERO, -1.0), pt(b / 2, 3.5)];
        assert!(matches!(
            d.apply(set(Expr::Pitch, curve.clone())).as_slice(),
            [Event::Note(NoteEvent::ExpressionChanged { .. })]
        ));
        assert_eq!(d.tracks[0].clips[0].notes[0].expression.pitch, curve);
        // The diff says it back: undo and redo both reach it.
        let mut back = before.clone();
        for ev in crate::diff::diff(&before, &d) {
            back.fold(&ev);
        }
        assert_eq!(back, d);
    }

    #[test]
    fn a_phrase_is_kept_through_a_save_and_a_copy_and_its_number_is_not_given_again() {
        let mut d = doc();
        add(&mut d, 1, 60, MusicalTime::ZERO);
        let set = |note, phrase| {
            let phrase = Some(PhraseId(phrase));
            NoteCommand::SetPhrase { track: T, clip: C, note: NoteId(note), phrase }
        };
        d.apply(set(1, 90));
        let n = &d.tracks[0].clips[0].notes[0];
        let json = serde_json::to_string(n).unwrap();
        assert_eq!(&serde_json::from_str::<Note>(&json).unwrap(), n);
        assert_eq!(n.expression.shifted(MusicalTime(9)).phrase, Some(PhraseId(90)));

        let mut ids = IdAlloc::new();
        ids.observe(&d);
        let mut copy: Vec<_> = n.expression.commands(T, C, NoteId(2)).collect();
        copy.extend([set(3, 90).into(), set(4, 80).into()]);
        own_phrases(&mut copy, &mut ids);
        assert_eq!(copy, [set(2, 91).into(), set(3, 91).into(), set(4, 92).into()]);
    }

    #[test]
    fn a_muted_note_is_kept_muted_through_a_save_a_copy_and_an_undo() {
        let mut d = doc();
        add(&mut d, 1, 60, MusicalTime::ZERO);
        let set = |muted| NoteCommand::SetMuted {
            track: T,
            clip: C,
            note: NoteId(1),
            muted,
        };
        let before = d.clone();
        assert!(matches!(
            d.apply(set(true)).as_slice(),
            [Event::Note(NoteEvent::MutedChanged { .. })]
        ));
        let e = &d.tracks[0].clips[0].notes[0].expression;
        assert!(e.muted && !e.is_empty());
        assert_eq!(
            e.commands(T, C, NoteId(1)).collect::<Vec<_>>(),
            [set(true).into()],
            "a copy is muted too"
        );
        let json = serde_json::to_string(&d.tracks[0].clips[0].notes[0]).unwrap();
        let back: Note = serde_json::from_str(&json).unwrap();
        assert!(back.expression.muted);
        let mut undone = d.clone();
        for ev in crate::diff::diff(&d, &before) {
            undone.fold(&ev);
        }
        assert_eq!(undone, before);
        d.apply(set(false));
        assert_eq!(d, before);
    }

    #[test]
    fn a_note_keeps_its_channel_through_a_save_a_copy_a_split_and_an_undo() {
        let mut d = doc();
        add(&mut d, 1, 60, MusicalTime::ZERO);
        let set = |channel| NoteCommand::SetChannel {
            track: T,
            clip: C,
            note: NoteId(1),
            channel,
        };
        let before = d.clone();
        assert!(matches!(d.apply(set(16)).as_slice(), [Event::Rejected { .. }]));
        assert_eq!(d, before);
        d.apply(set(9));
        let n = &d.tracks[0].clips[0].notes[0];
        assert_eq!(
            n.expression.commands(T, C, NoteId(1)).collect::<Vec<_>>(),
            [set(9).into()],
        );
        assert_eq!(n.expression.shifted(MusicalTime(5)).channel, 9);
        let back: Note = serde_json::from_str(&serde_json::to_string(n).unwrap()).unwrap();
        assert_eq!(back, *n);
        let mut undone = d.clone();
        for ev in crate::diff::diff(&d, &before) {
            undone.fold(&ev);
        }
        assert_eq!(undone, before);
    }

    #[test]
    fn a_note_without_expression_is_written_as_it_always_was() {
        let n = Note::plain(NoteId(1), 60, MusicalTime::ZERO, MusicalTime::BEAT, 0.5);
        let json = serde_json::to_string(&n).unwrap();
        assert!(!json.contains("expression"), "{json}");
        let back: Note = serde_json::from_str(&json).unwrap();
        assert_eq!(back, n);
        let mut bent = n.clone();
        bent.expression.modulation.push(pt(MusicalTime::BEAT, 0.5));
        let back: Note = serde_json::from_str(&serde_json::to_string(&bent).unwrap()).unwrap();
        assert_eq!(back, bent);
    }

    #[test]
    fn moving_a_note_does_not_reorder_the_clip() {
        // Identity is the id, so the diff can rely on the sequence being stable.
        let mut d = doc();
        add(&mut d, 1, 60, MusicalTime::ZERO);
        add(&mut d, 2, 64, MusicalTime::BEAT);
        d.apply(NoteCommand::Move {
            track: T,
            clip: C,
            note: NoteId(1),
            pitch: 72,
            start: MusicalTime::BEAT * 3,
        });
        let notes = &d.track(T).unwrap().clips[0].notes;
        assert_eq!(notes.iter().map(|n| n.id.0).collect::<Vec<_>>(), vec![1, 2]);
        assert_eq!(notes[0].pitch, 72);
    }

    #[test]
    fn an_out_of_range_velocity_is_refused_and_changes_nothing() {
        let mut d = doc();
        add(&mut d, 1, 60, MusicalTime::ZERO);
        let evs = d.apply(NoteCommand::SetVelocity {
            track: T,
            clip: C,
            note: NoteId(1),
            velocity: 1.5,
        });
        assert!(matches!(evs.as_slice(), [Event::Rejected { .. }]));
        assert_eq!(d.track(T).unwrap().clips[0].notes[0].velocity, 0.8);
    }

    #[test]
    fn an_out_of_range_pitch_is_refused_before_anything_is_touched() {
        let mut d = doc();
        assert!(matches!(
            add(&mut d, 1, 200, MusicalTime::ZERO).as_slice(),
            [Event::Rejected { .. }]
        ));
        assert!(d.track(T).unwrap().clips[0].notes.is_empty());
    }

    #[test]
    fn a_duplicate_note_id_is_refused() {
        let mut d = doc();
        add(&mut d, 1, 60, MusicalTime::ZERO);
        assert!(matches!(
            add(&mut d, 1, 67, MusicalTime::BEAT).as_slice(),
            [Event::Rejected { .. }]
        ));
        assert_eq!(d.track(T).unwrap().clips[0].notes.len(), 1);
    }

    #[test]
    fn notes_stay_put_when_their_clip_moves() {
        // Clip-relative positions are the whole reason a clip move is free.
        let mut d = doc();
        add(&mut d, 1, 60, MusicalTime::BEAT);
        d.apply(ClipCommand::Move {
            track: T,
            clip: C,
            start: MusicalTime::BEAT * 16,
        });
        assert_eq!(
            d.track(T).unwrap().clips[0].notes[0].start,
            MusicalTime::BEAT
        );
    }
}
