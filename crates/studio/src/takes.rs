//! **Take rows** — a comp group's alternates, laid out under their track.
//!
//! A comp group is the clips recorded over one stretch: one is on the timeline
//! and heard, the rest are stashed. Shown, all of them get rows of their own
//! under the track, at their positions on the timeline, the one that is heard
//! lit. So a take can be seen and heard-by-choosing rather than cycled through
//! blind, and what has been chosen where is read off the rows.
//!
//! A track can hold several groups, at different places. Row `k` holds the
//! `k`-th take of **every** group, so the rows a track needs is the most any one
//! group has — not one row per take. They are in the order they were recorded in,
//! so that a take cut in pieces, each of which is in a group of its own, is
//! still all on one row.

use applause_model::clip::{AudioClip, AudioSource, Clip};
use applause_model::ids::{ClipId, CompId};
use applause_model::track::Track;
use applause_time::MusicalTime;

/// One take, of either kind.
#[derive(Clone, Copy, Debug)]
pub enum Alternate<'a> {
    Audio(&'a AudioClip),
    Midi(&'a Clip),
}

impl Alternate<'_> {
    pub fn id(&self) -> ClipId {
        match self {
            Alternate::Audio(c) => c.id,
            Alternate::Midi(c) => c.id,
        }
    }

    pub fn comp(&self) -> Option<CompId> {
        match self {
            Alternate::Audio(c) => c.comp,
            Alternate::Midi(c) => c.comp,
        }
    }

    pub fn start(&self) -> MusicalTime {
        match self {
            Alternate::Audio(c) => c.start,
            Alternate::Midi(c) => c.start,
        }
    }

    pub fn len(&self) -> MusicalTime {
        match self {
            Alternate::Audio(c) => c.len,
            Alternate::Midi(c) => c.len,
        }
    }
}

/// Where a take is, in the order they are made in: one is given a file soon after it was
/// recorded, so what has none yet is newer.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Kept {
    Filed(Vec<u64>),
    Here(u64),
    /// Nothing recorded: what was put with them by hand.
    Else,
}

/// When the take in this file was recorded, by the numbers in its name: first the moment
/// the program was started, then which one it was.
fn recorded(path: &std::path::Path) -> Option<Vec<u64>> {
    let numbers = path.file_stem()?.to_str()?.strip_prefix("take-")?;
    numbers.split('-').map(|n| n.parse().ok()).collect()
}

impl Alternate<'_> {
    /// What says which of the group was recorded first, the same for every piece
    /// a take is cut in. A piece of MIDI has only its notes to say it by.
    fn order(&self) -> (Kept, ClipId) {
        let of = match self {
            Alternate::Audio(c) => match &c.source {
                AudioSource::Take(n) => Kept::Here(*n),
                AudioSource::File(path) => recorded(path).map_or(Kept::Else, Kept::Filed),
            },
            Alternate::Midi(c) => {
                c.notes.iter().map(|n| n.id.get()).min().map_or(Kept::Else, Kept::Here)
            }
        };
        (of, self.id())
    }
}

/// Every take on `t` that is one of several, each with its place among those,
/// and whether it is the one that is heard.
fn ranked(t: &Track) -> Vec<(usize, Alternate<'_>, bool)> {
    let stash = (t.takes.iter().map(Alternate::Audio)).chain(t.midi_takes.iter().map(Alternate::Midi));
    let mut all: Vec<_> = stash.map(|a| (a, false)).collect();
    let groups: Vec<_> = all.iter().map(|(a, _)| a.comp()).collect();
    let live = (t.audio_clips.iter().map(Alternate::Audio)).chain(t.clips.iter().map(Alternate::Midi));
    all.extend(live.filter(|a| a.comp().is_some() && groups.contains(&a.comp())).map(|a| (a, true)));
    all.sort_by_key(|(a, _)| (a.comp(), a.order()));
    let mut last = None;
    let mut rank = 0;
    (all.into_iter())
        .map(|(a, live)| {
            rank = if last == Some(a.comp()) { rank + 1 } else { 0 };
            last = Some(a.comp());
            (rank, a, live)
        })
        .collect()
}

/// How many take rows `t` needs: the most takes any one of its groups has. Zero
/// for a track with nothing stashed.
pub fn rows(t: &Track) -> usize {
    ranked(t).iter().map(|(rank, ..)| rank + 1).max().unwrap_or(0)
}

/// The takes drawn in take row `k`, and whether each is heard: the `k`-th of
/// each group.
pub fn in_row(t: &Track, k: usize) -> Vec<(Alternate<'_>, bool)> {
    let row = ranked(t).into_iter().filter(|(rank, ..)| *rank == k);
    let mut row: Vec<_> = row.map(|(_, a, live)| (a, live)).collect();
    row.sort_by_key(|(a, _)| a.start());
    row
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_model::ids::TrackId;
    use applause_model::track::TrackKind;

    fn take(id: u64, comp: u64, start: i64) -> AudioClip {
        let mut c = AudioClip::new(
            ClipId(id),
            AudioSource::Take(id),
            MusicalTime(start),
            MusicalTime(100),
            0,
        );
        c.comp = Some(CompId(comp));
        c
    }

    #[test]
    fn a_row_holds_the_same_rank_of_every_group() {
        let mut t = Track::new(TrackId(1), TrackKind::Audio, "vox".into());
        // Group 7 has four takes, group 8 two. The second of each is heard.
        t.takes = vec![take(6, 7, 0), take(2, 8, 500), take(1, 7, 0), take(4, 7, 0)].into();
        t.audio_clips = vec![take(3, 7, 0), take(5, 8, 500)].into();
        assert_eq!(rows(&t), 4, "the biggest group decides");
        let ids = |k| in_row(&t, k).iter().map(|(a, live)| (a.id().0, *live)).collect::<Vec<_>>();
        assert_eq!(ids(0), [(1, false), (2, false)], "the first of each group");
        assert_eq!(ids(1), [(3, true), (5, true)]);
        assert_eq!(ids(2), [(4, false)]);
        assert_eq!(ids(3), [(6, false)]);
        assert!(in_row(&t, 4).is_empty());
    }

    /// The older one of two passes is cut where the newer one ends, and its piece is a
    /// clip newer than either. Once they have files, only those tell which was first.
    #[test]
    fn takes_that_were_given_files_are_in_the_order_they_were_recorded_in() {
        let of = |id, name: &str| {
            let mut c = take(id, 7, 0);
            c.source = AudioSource::File(name.into());
            c
        };
        let mut t = Track::new(TrackId(1), TrackKind::Audio, "vox".into());
        t.takes = vec![of(9, "/c/take-50-0-2.wav"), of(8, "/c/take-7-0-3.wav")].into();
        t.audio_clips = vec![of(3, "/c/take-50-0-10.wav")].into();
        let mut new = take(1, 7, 0);
        new.source = AudioSource::Take(1);
        t.takes.push(new);
        let ids: Vec<_> = (0..4).map(|k| in_row(&t, k)[0].0.id().0).collect();
        assert_eq!(ids, [8, 9, 3, 1]);
    }

    #[test]
    fn a_track_with_nothing_stashed_needs_no_rows() {
        let t = Track::new(TrackId(1), TrackKind::Midi, "keys".into());
        assert_eq!(rows(&t), 0);
    }
}
