//! **Take rows** — a comp group's alternates, laid out under their track.
//!
//! A comp group is the clips recorded over one stretch: one is on the timeline
//! and heard, the rest are stashed. Shown, the stashed ones get rows of their
//! own under the track, at their positions on the timeline, so a take can be
//! seen and heard-by-choosing rather than cycled through blind.
//!
//! A track can hold several groups, at different places. Row `k` holds the
//! `k`-th alternate of **every** group, so the rows a track needs is the most
//! alternates any one group has — not one row per take.

use applause_model::clip::{AudioClip, Clip};
use applause_model::ids::{ClipId, CompId};
use applause_model::track::Track;
use applause_time::MusicalTime;

/// One stashed take, of either kind.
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

/// Every stashed take on `t`, each with its place among its group's
/// alternates, in stash order.
fn ranked(t: &Track) -> Vec<(usize, Alternate<'_>)> {
    let all = t
        .takes
        .iter()
        .map(Alternate::Audio)
        .chain(t.midi_takes.iter().map(Alternate::Midi));
    let mut seen: Vec<(Option<CompId>, usize)> = Vec::new();
    all.map(|a| {
        let rank = match seen.iter_mut().find(|(g, _)| *g == a.comp()) {
            Some((_, n)) => {
                *n += 1;
                *n - 1
            }
            None => {
                seen.push((a.comp(), 1));
                0
            }
        };
        (rank, a)
    })
    .collect()
}

/// How many take rows `t` needs: the most alternates any one of its groups
/// has. Zero for a track with nothing stashed.
pub fn rows(t: &Track) -> usize {
    ranked(t)
        .iter()
        .map(|(rank, _)| rank + 1)
        .max()
        .unwrap_or(0)
}

/// The alternates drawn in take row `k`: the `k`-th of each group.
pub fn in_row(t: &Track, k: usize) -> Vec<Alternate<'_>> {
    ranked(t)
        .into_iter()
        .filter(|(rank, _)| *rank == k)
        .map(|(_, a)| a)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_model::clip::AudioSource;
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
        // Group 7 has three alternates, group 8 one.
        t.takes = vec![take(1, 7, 0), take(2, 8, 500), take(3, 7, 0), take(4, 7, 0)].into();
        assert_eq!(rows(&t), 3, "the biggest group decides");
        let ids = |k| in_row(&t, k).iter().map(|a| a.id().0).collect::<Vec<_>>();
        assert_eq!(ids(0), [1, 2], "the first alternate of each group");
        assert_eq!(ids(1), [3]);
        assert_eq!(ids(2), [4]);
        assert!(in_row(&t, 3).is_empty());
    }

    #[test]
    fn a_track_with_nothing_stashed_needs_no_rows() {
        let t = Track::new(TrackId(1), TrackKind::Midi, "keys".into());
        assert_eq!(rows(&t), 0);
    }
}
