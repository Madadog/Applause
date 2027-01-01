//! **How loud a recording is from one moment to the next**: the volume line of an audio clip
//! ([`applause_model::levels`]), drawn by hand or by listening.
//!
//! The line belongs to the recording, and here it is spoken of by when it is heard, in
//! seconds of the song, as whoever draws it sees it.

use applause_model::clip::{AudioClip, ClipCommand};
use applause_model::document::{Command, Document};
use applause_model::ids::TrackId;
use applause_model::levels::{Level, Levels};

use super::stretch::Placed;
use super::tighten::{heard_at, moment_at};

/// The points of a clip's line: which moment of the recording each is at, when that is heard,
/// and how loud. In the order they are heard, those outside of the clip as well.
pub fn heard(doc: &Document, rate: u32, clip: &AudioClip) -> Vec<(f64, f64, f32)> {
    let points = clip.levels.points().iter();
    let mut out: Vec<_> =
        points.map(|p| (p.at, heard_at(doc, rate, clip, p.at), p.db)).collect();
    out.sort_by(|a, b| a.1.total_cmp(&b.1));
    out
}

/// Have the line of each of these go by these points, in seconds of the song and decibels.
/// What a clip's recording has outside of the clip is level with its ends.
pub fn drawn(doc: &Document, rate: u32, clips: &[Placed], line: &[(f64, f32)]) -> Vec<Command> {
    let on = |at: f64| -> f32 {
        let next = line.partition_point(|p| p.0 <= at);
        match (next.checked_sub(1).map(|k| line[k]), line.get(next)) {
            (Some(a), Some(b)) => a.1 + (b.1 - a.1) * ((at - a.0) / (b.0 - a.0)) as f32,
            (a, b) => a.or(b.copied()).map_or(0.0, |p| p.1),
        }
    };
    let one = |(track, c): &Placed| {
        let ends = (doc.tempo.seconds_at(c.start), doc.tempo.seconds_at(c.start + c.len));
        let inside = line.iter().filter(|p| p.0 > ends.0 && p.0 < ends.1).copied();
        let edges = [ends.0, ends.1].map(|at| (at, on(at)));
        let points = inside.chain(edges).map(|(at, db)| Level {
            at: moment_at(doc, rate, c, at),
            // To a hundredth, as the other levels are.
            db: (db * 100.0).round() / 100.0,
        });
        set(*track, c, Levels::of(points.collect()))
    };
    clips.iter().filter_map(one).collect()
}

/// The command that gives a clip this line, unless it has it.
pub fn set(track: TrackId, clip: &AudioClip, levels: Levels) -> Option<Command> {
    let clip_id = clip.id;
    (clip.levels != levels)
        .then(|| ClipCommand::SetAudioLevels { track, clip: clip_id, levels }.into())
}
