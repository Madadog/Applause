//! **The tracks of one song, brought in as files**: what is known of them together that no
//! single one of them says.
//!
//! - **How fast the song goes.** One of them may be a voice or a long note, but all of them
//!   together are the song, and its beat is heard in that. A song that is empty goes at their
//!   tempo then, if theirs begin on a beat, as what was written out of another program does.
//!   Where they do not it is only said: to move them is not for an import to decide.
//! - **Which side they are on.** "Gtr L" and "Gtr R", one channel each, are a left and a right
//!   one.

use std::path::{Path, PathBuf};

use applause_dsp::beat;
use applause_engine::Source;
use applause_model::clip::ClipCommand;
use applause_model::document::Command;
use applause_model::ids::TrackId;
use applause_model::tempo::TempoCommand;
use applause_model::track::TrackCommand;
use applause_time::{MusicalTime, TempoMap};

use crate::own_tempo;

/// A first beat as near as this to where the files begin is there, in seconds.
const THERE: f64 = 0.03;
/// Played further than this from an even beat, it has no one tempo, in seconds.
const LOOSE: f64 = 0.015;

/// What was made of several files that came together.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Together {
    /// What the song goes at now, since they do.
    pub goes: Option<f64>,
    /// What they go at, where the song was left alone.
    pub sound_like: Option<f64>,
    /// They are songs, and not the tracks of one.
    pub songs: bool,
    /// How many were put to one side.
    pub sides: usize,
}

/// Whether files of these lengths are the tracks of one song, and not songs: most of them are
/// about as long as the longest, and that is no loop.
pub(super) fn are_one_song(seconds: &[f64]) -> bool {
    let longest = seconds.iter().fold(0.0, |a: f64, b| a.max(*b));
    let as_long = seconds.iter().filter(|s| **s > longest * 0.95).count();
    longest > own_tempo::LONGEST && as_long >= 2 && as_long * 2 >= seconds.len()
}

/// Whether files of these lengths are songs, each by itself.
pub(super) fn are_songs(seconds: &[f64]) -> bool {
    !are_one_song(seconds) && seconds.iter().all(|s| *s > own_tempo::LONGEST)
}

/// The tempo of these, played together, and when the first beat is.
pub(super) fn beat_of(all: &[&Source], rate: f32) -> Option<(f64, f64)> {
    let frames = all.iter().map(|s| s.channel(0).len()).max()?;
    let mut sum = vec![0.0f32; frames.min((beat::LONGEST * f64::from(rate)) as usize)];
    for source in all {
        for c in 0..source.channels() {
            sum.iter_mut().zip(source.channel(c)).for_each(|(sum, x)| *sum += x);
        }
    }
    let heard = beat::beat(&sum, rate)?;
    (heard.drift <= LOOSE).then(|| (own_tempo::given(heard.bpm), heard.first))
}

/// Whether a beat falls on where the files begin.
pub(super) fn begins_on_it(bpm: f64, first: f64) -> bool {
    let each = 60.0 / bpm;
    let after = first.rem_euclid(each);
    after.min(each - after) < THERE
}

/// Have the song go at `bpm` in `cmds`, which bring files in at the song's tempo `was`.
pub(super) fn go_at(cmds: &mut Vec<Command>, was: &TempoMap, bpm: f64) {
    let now = TempoMap::constant(bpm);
    for cmd in cmds.iter_mut() {
        if let Command::Clip(ClipCommand::AddAudio { start, len, .. }) = cmd {
            let seconds = was.seconds_at(*start + *len) - was.seconds_at(*start);
            let end = now.beat_at_seconds(now.seconds_at(*start) + seconds);
            *len = MusicalTime::from_beats(end) - *start;
        }
    }
    cmds.insert(0, TempoCommand::SetSegment { at: MusicalTime::ZERO, bpm }.into());
}

/// Which side each of these is on, for a track of one channel whose name says so and whose
/// other side is there as well.
pub(super) fn sides(names: &[(TrackId, PathBuf, usize)]) -> Vec<Command> {
    let all: Vec<_> = names.iter().map(|(_, path, channels)| side(path).filter(|_| *channels == 1)).collect();
    let pan = |at: usize| {
        let (stem, left) = all[at].as_ref()?;
        let other = |(s, l): &(String, bool)| s == stem && l != left;
        let pan = if *left { -1.0 } else { 1.0 };
        let id = names[at].0;
        all.iter().flatten().any(other).then(|| TrackCommand::SetPan { id, pan }.into())
    };
    (0..names.len()).filter_map(pan).collect()
}

/// What a name like "05_Gtr L" or "OH.R" is without its side and its number, and whether that
/// is the left one.
fn side(path: &Path) -> Option<(String, bool)> {
    let name = path.file_stem()?.to_string_lossy().to_lowercase();
    let gap = |c: char| matches!(c, ' ' | '_' | '-' | '.' | '(' | ')');
    let name = name.trim_end_matches(gap);
    let at = name.rfind(gap)?;
    let left = match &name[at + 1..] {
        "l" | "left" => true,
        "r" | "right" => false,
        _ => return None,
    };
    let stem = name[..at].trim_end_matches(gap);
    let stem = stem.trim_start_matches(|c: char| c.is_ascii_digit() || gap(c));
    Some((stem.to_string(), left))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_side_is_told_by_the_end_of_a_name_if_the_other_is_there() {
        let all = ["05_Gtr L.wav", "06_Gtr R.wav", "OH.L.wav", "Bass.wav", "Keys Left.wav", "Keys (Right).wav", "Will.wav"];
        let of = |(n, name): (usize, &&str)| (TrackId(n as u64), PathBuf::from(name), 1);
        let mut all: Vec<_> = all.iter().enumerate().map(of).collect();
        let pans = |all: &[(TrackId, PathBuf, usize)]| -> Vec<(u64, f32)> {
            let pan = |c| match c {
                Command::Track(TrackCommand::SetPan { id, pan }) => (id.0, pan),
                other => panic!("{other:?}"),
            };
            sides(all).into_iter().map(pan).collect()
        };
        assert_eq!(pans(&all), [(0, -1.0), (1, 1.0), (4, -1.0), (5, 1.0)]);
        // In two channels it has both already.
        all[1].2 = 2;
        assert_eq!(pans(&all), [(4, -1.0), (5, 1.0)]);
    }

    #[test]
    fn several_songs_are_not_one() {
        assert!(are_one_song(&[200.0, 200.0, 199.0, 31.0]));
        assert!(!are_one_song(&[200.0, 143.0, 251.0]));
        assert!(are_songs(&[200.0, 143.0, 251.0]));
        assert!(!are_songs(&[200.0, 143.0, 31.0]));
        assert!(!are_one_song(&[8.0, 8.0]), "loops");
        assert!(!are_one_song(&[200.0]));
    }
}
