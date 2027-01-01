//! **From here to there**: what a Shift-click picks.
//!
//! The same in every surface that has tracks or clips to click: everything from
//! what was picked last without Shift up to what is clicked, whichever way that
//! is, in the order the song has them. A second Shift-click counts from the same
//! place, so a run that went too far is drawn in by clicking again. With Ctrl as
//! well, what was selected before stays.

use applause_model::document::Document;
use applause_model::ids::{ClipId, TrackId};
use applause_time::MusicalTime;

use crate::selection::Selection;

/// Tracks, up to and with `to`. The master channel is in no run of them, and is
/// picked by itself.
pub fn tracks(order: &[TrackId], sel: &Selection, to: TrackId, keep: bool) -> Selection {
    let mut out = sel.clone();
    match to {
        TrackId::MASTER => out.select_track(to),
        _ => out.run_of_tracks(order, to, keep),
    }
    out
}

/// The lead track's neighbour, `step` away, and everything between that and
/// where the run began.
pub fn step(order: &[TrackId], sel: &Selection, step: isize) -> Selection {
    let Some(last) = order.len().checked_sub(1) else {
        return sel.clone();
    };
    let lead = sel.track().and_then(|t| order.iter().position(|o| *o == t));
    let to = lead.map_or(0, |i| i.saturating_add_signed(step).min(last));
    tracks(order, sel, order[to], false)
}

/// Clips, on every track from the one the run begins on to `track`: those that
/// sound at any time between the two clips, they included.
pub fn clips(
    doc: &Document,
    sel: &Selection,
    (track, clip): (TrackId, ClipId),
    keep: bool,
) -> Selection {
    let from = sel.clip_run_from().and_then(|c| find(doc, c));
    let Some((here, (at, until))) = find(doc, clip) else {
        return sel.clone();
    };
    let Some((there, (a, b))) = from else {
        // Nothing to count from.
        let mut out = sel.clone();
        match keep {
            true => out.add_clip(track, clip),
            false => out.select_clip(track, clip),
        }
        return out;
    };
    let (at, until) = (at.min(a), until.max(b));
    let rows = doc
        .tracks
        .iter()
        .skip(here.min(there))
        .take(here.abs_diff(there) + 1);
    let run = rows.clone().flat_map(|t| {
        let midi = t.clips.iter().map(|c| (c.id, c.start, c.len));
        let audio = t.audio_clips.iter().map(|c| (c.id, c.start, c.len));
        midi.chain(audio)
            .filter(|(_, start, len)| *start < until && *start + *len > at)
            .map(|(id, ..)| (t.id, id))
    });
    let mut out = sel.clone();
    out.run_of_clips(rows.map(|t| t.id), run, (track, clip), keep);
    out
}

/// The row a clip is in, and when it begins and ends.
fn find(doc: &Document, id: ClipId) -> Option<(usize, (MusicalTime, MusicalTime))> {
    doc.tracks.iter().enumerate().find_map(|(row, t)| {
        let midi = t.clips.iter().map(|c| (c.id, c.start, c.len));
        let audio = t.audio_clips.iter().map(|c| (c.id, c.start, c.len));
        let (_, start, len) = midi.chain(audio).find(|(c, ..)| *c == id)?;
        Some((row, (start, start + len)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_model::clip::Clip;
    use applause_model::track::{Track, TrackKind};

    /// Six tracks, each with a clip in every one of four bars but the fourth
    /// track, which has none. Clip 23 is on track 2 in bar 3.
    fn song() -> Document {
        let bar = MusicalTime::BEAT * 4;
        let tracks = (1..=6).map(|t| {
            let mut track = Track::new(TrackId(t), TrackKind::Midi, String::new());
            let bars = (1..=4).filter(|_| t != 4);
            track.clips = bars
                .map(|b| Clip::new(ClipId(t * 10 + b), bar * (b as i64 - 1), bar))
                .collect();
            track
        });
        Document {
            tracks: tracks.collect(),
            ..Document::default()
        }
    }

    fn ids<T: Copy + Ord>(set: &crate::id_set::IdSet<T>, n: impl Fn(T) -> u64) -> Vec<u64> {
        set.sorted().map(n).collect()
    }

    fn rows(sel: &Selection) -> Vec<u64> {
        ids(sel.tracks(), |t| t.0)
    }

    fn order(doc: &Document) -> Vec<TrackId> {
        doc.tracks.iter().map(|t| t.id).collect()
    }

    #[test]
    fn a_run_goes_either_way_and_counts_from_the_same_place() {
        let doc = song();
        let mut sel = Selection::new();
        sel.select_track(TrackId(3));
        let down = tracks(&order(&doc), &sel, TrackId(5), false);
        assert_eq!(rows(&down), [3, 4, 5]);
        assert_eq!(down.track(), Some(TrackId(5)), "the one clicked leads");
        assert!(down.track_was_last());
        let less = tracks(&order(&doc), &down, TrackId(4), false);
        assert_eq!(rows(&less), [3, 4]);
        let up = tracks(&order(&doc), &less, TrackId(1), false);
        assert_eq!(rows(&up), [1, 2, 3]);
    }

    #[test]
    fn with_ctrl_the_run_is_added_to_what_there_was() {
        let doc = song();
        let mut sel = Selection::new();
        sel.select_track(TrackId(1));
        sel.toggle_track(TrackId(4));
        assert_eq!(rows(&tracks(&order(&doc), &sel, TrackId(6), false)), [4, 5, 6]);
        assert_eq!(rows(&tracks(&order(&doc), &sel, TrackId(6), true)), [1, 4, 5, 6]);
    }

    /// The track the run began on can be deleted, by this user or another.
    #[test]
    fn a_run_from_nowhere_is_the_track_clicked() {
        let mut doc = song();
        assert_eq!(
            rows(&tracks(&order(&doc), &Selection::new(), TrackId(2), false)),
            [2]
        );
        let mut sel = Selection::new();
        sel.select_track(TrackId(5));
        doc.tracks.retain(|t| t.id != TrackId(5));
        sel.prune(&doc);
        assert_eq!(rows(&tracks(&order(&doc), &sel, TrackId(2), false)), [2]);
    }

    #[test]
    fn the_arrow_keys_draw_it_out_and_in_again() {
        let doc = song();
        let mut sel = Selection::new();
        sel.select_track(TrackId(5));
        for want in [vec![5, 6], vec![5, 6]] {
            sel = step(&order(&doc), &sel, 1);
            assert_eq!(rows(&sel), want, "and stops at the end");
        }
        sel = step(&order(&doc), &sel, -1);
        assert_eq!(rows(&sel), [5]);
        sel = step(&order(&doc), &sel, -1);
        assert_eq!(rows(&sel), [4, 5]);
        assert_eq!(rows(&step(&order(&doc), &Selection::new(), 1)), [1]);
    }

    #[test]
    fn clips_are_picked_across_tracks_in_the_time_between() {
        let doc = song();
        let mut sel = Selection::new();
        sel.select_clip(TrackId(2), ClipId(23));
        let run = clips(&doc, &sel, (TrackId(5), ClipId(52)), false);
        assert_eq!(ids(run.clips(), |c| c.0), [22, 23, 32, 33, 52, 53]);
        assert_eq!(rows(&run), [2, 3, 4, 5], "with the tracks between them");
        assert_eq!(run.clip(), Some(ClipId(52)));
        assert_eq!(run.track(), Some(TrackId(5)));
        let back = clips(&doc, &run, (TrackId(2), ClipId(24)), false);
        assert_eq!(ids(back.clips(), |c| c.0), [23, 24]);
        assert_eq!(rows(&back), [2]);
    }
}
