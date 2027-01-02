//! **The arrangement's vertical axis** — tracks, and the lanes under them.
//!
//! [`View`](crate::View) owns the horizontal axis, which every canvas shares.
//! The vertical axis is a list of tracks, each followed by its take rows and
//! its automation lanes when those are shown, so the y of track 40 depends on
//! what tracks 0…39 are showing. [`Rows`] is built fresh each frame by one pass
//! over the track list, keeping only the bands on screen: O(tracks) per frame
//! and nothing per clip.
//!
//! Under the last track is the **master channel**, while it has lanes: there is
//! nothing else of it to see over time. Its row is as low as a name is, and
//! counts as one more track, so that a lane there is a lane like any other; what
//! is in a row is asked of [`strip`].

use std::collections::{BTreeMap, BTreeSet};

use applause_edit::ops::groups::Shown;
use applause_model::document::Document;
use applause_model::ids::{LaneId, TrackId};
use applause_model::track::{Track, TrackKind};

/// A row's identity, as indices into the document.
///
/// Indices rather than ids because everything that draws a row immediately
/// wants the `Track` next to it, and the alternative is a lookup per row per
/// frame. They are resolved against the same document the [`Rows`] was built
/// from, in the same frame.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Row {
    /// A track's own row: clips, notes, waveforms.
    Track(usize),
    /// One automation lane, drawn under its track.
    Lane { track: usize, lane: usize },
    /// One row of stashed takes, drawn under its track — see
    /// [`crate::takes`].
    Take { track: usize, row: usize },
    /// The track's notes, open to be written on, right under its clips: see
    /// [`crate::arrange::notes`].
    Notes { track: usize },
}

impl Row {
    /// The track this row belongs to, whichever kind it is.
    pub fn track(self) -> usize {
        match self {
            Row::Track(i) => i,
            Row::Lane { track, .. } | Row::Take { track, .. } | Row::Notes { track } => track,
        }
    }

    /// A track's own row, where its clips are edited.
    pub fn is_track(self) -> bool {
        matches!(self, Row::Track(_))
    }

    pub fn is_lane(self) -> bool {
        matches!(self, Row::Lane { .. })
    }

    pub fn is_take(self) -> bool {
        matches!(self, Row::Take { .. })
    }

    pub fn is_notes(self) -> bool {
        matches!(self, Row::Notes { .. })
    }
}

/// The strip a row belongs to: a track, or past the last of them the master
/// channel.
pub fn strip(doc: &Document, row: Row) -> &Track {
    let track = doc.tracks.get(row.track());
    track.unwrap_or(&doc.master.strip)
}

/// How tall a track's own row is while its notes are open under it: its clips'
/// names, to take hold of them by.
pub const TITLES_H: f32 = 20.0;

/// How tall the master channel's own row is: its name, over its lanes.
pub const MASTER_H: f32 = 22.0;

/// One row with its place on the canvas, in canvas-local points.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Band {
    pub row: Row,
    /// The top edge, relative to the top of the canvas. May be negative — a
    /// band scrolled halfway off the top is still a band.
    pub top: f32,
    pub h: f32,
}

impl Band {
    pub fn bottom(&self) -> f32 {
        self.top + self.h
    }

    pub fn contains(&self, y: f32) -> bool {
        y >= self.top && y < self.bottom()
    }
}

/// The rows on screen, in order, and how tall the whole arrangement is.
#[derive(Clone, Debug, Default)]
pub struct Rows {
    bands: Vec<Band>,
    content_h: f32,
}

impl Rows {
    /// Lay out the arrangement and keep the bands that intersect
    /// `0..height`.
    ///
    /// A track folded into another has no row, nor have its lanes: a [`Row`]'s
    /// index is the track's in the document all the same.
    ///
    /// `open` is the set of tracks showing their automation lanes and `takes`
    /// the set showing their stashed takes (window state, not the document's).
    /// A lane is as tall as it has been `dragged`, and `lane_h` if it never
    /// was; a take row is as tall as that too. `notes` is how tall the notes of
    /// a track are that has them open.
    #[allow(clippy::too_many_arguments)]
    pub fn of(
        doc: &Document,
        shown: &Shown,
        open: &BTreeSet<TrackId>,
        takes: &BTreeSet<TrackId>,
        notes: impl Fn(TrackId) -> Option<f32>,
        row_h: f32,
        lane_h: f32,
        dragged: &BTreeMap<LaneId, f32>,
        scroll_y: f32,
        height: f32,
    ) -> Self {
        let mut bands = Vec::new();
        let mut y = 0.0f32;
        let mut push = |row: Row, top: f32, h: f32| {
            let top = top - scroll_y;
            if top + h > 0.0 && top < height {
                bands.push(Band { row, top, h });
            }
        };
        let master = Some(&doc.master.strip)
            .filter(|m| !m.lanes.is_empty() && !doc.tracks.is_empty());
        for (i, t) in doc.tracks.iter().chain(master).enumerate() {
            if shown.hides(t.id) {
                continue;
            }
            let written = notes(t.id).filter(|_| t.kind == TrackKind::Midi);
            let h = match i < doc.tracks.len() {
                true if written.is_some() => TITLES_H,
                true => row_h,
                false => MASTER_H,
            };
            push(Row::Track(i), y, h);
            y += h;
            if let Some(h) = written {
                push(Row::Notes { track: i }, y, h);
                y += h;
            }
            if takes.contains(&t.id) {
                for row in 0..crate::takes::rows(t) {
                    push(Row::Take { track: i, row }, y, lane_h);
                    y += lane_h;
                }
            }
            if open.contains(&t.id) {
                for (j, l) in t.lanes.iter().enumerate() {
                    let h = dragged.get(&l.id).copied().unwrap_or(lane_h).max(1.0);
                    push(Row::Lane { track: i, lane: j }, y, h);
                    y += h;
                }
            }
        }
        Rows {
            bands,
            content_h: y,
        }
    }

    /// The bands on screen, top to bottom.
    pub fn bands(&self) -> &[Band] {
        &self.bands
    }

    /// How tall the arrangement is in total, which is what a vertical scroll
    /// has to stop at.
    pub fn content_h(&self) -> f32 {
        self.content_h
    }

    pub fn is_empty(&self) -> bool {
        self.bands.is_empty()
    }

    /// The band at a canvas-local y, if any is there. Linear over the
    /// *visible* bands, which is at most a screenful.
    pub fn at(&self, y: f32) -> Option<Band> {
        self.bands.iter().copied().find(|b| b.contains(y))
    }

    /// Where a particular row is, if it is on screen.
    pub fn find(&self, row: Row) -> Option<Band> {
        self.bands.iter().copied().find(|b| b.row == row)
    }

    /// The track at a canvas-local y — its own row, or one of its lanes. A
    /// click on a lane selects the lane's track: the selection has no slot for
    /// a lane.
    pub fn track_at(&self, y: f32) -> Option<usize> {
        self.at(y).map(|b| b.row.track())
    }

    /// The nearest track to a canvas-local y, clamped to the ends.
    ///
    /// For a rubber band, which must keep meaning something when it is dragged
    /// off the bottom of the canvas.
    pub fn nearest_track(&self, y: f32) -> Option<usize> {
        if let Some(t) = self.track_at(y) {
            return Some(t);
        }
        match y < self.bands.first()?.top {
            true => Some(self.bands.first()?.row.track()),
            false => Some(self.bands.last()?.row.track()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_model::automation::{AutomationCommand, AutomationTarget};
    use applause_model::ids::LaneId;
    use applause_model::track::TrackCommand;

    /// Four tracks; the second has two automation lanes.
    fn doc() -> (Document, Vec<TrackId>) {
        let mut doc = Document::default();
        let ids: Vec<TrackId> = (1..=4).map(TrackId).collect();
        for (i, id) in ids.iter().enumerate() {
            doc.apply(TrackCommand::Add {
                id: *id,
                kind: TrackKind::Midi,
                name: format!("t{i}"),
            });
        }
        for (n, target) in [
            (10u64, AutomationTarget::TrackGain),
            (11, AutomationTarget::TrackPan),
        ] {
            doc.apply(AutomationCommand::AddLane {
                track: ids[1],
                lane: LaneId(n),
                target,
                default: 0.0,
                scale: None,
            });
        }
        (doc, ids)
    }

    /// With nothing folded.
    #[allow(clippy::too_many_arguments)]
    fn of(
        doc: &Document,
        lanes: &BTreeSet<TrackId>,
        takes: &BTreeSet<TrackId>,
        row_h: f32,
        lane_h: f32,
        dragged: &BTreeMap<LaneId, f32>,
        scroll_y: f32,
        height: f32,
    ) -> Rows {
        let shown = Shown::of(doc, &BTreeSet::new());
        Rows::of(doc, &shown, lanes, takes, |_| None, row_h, lane_h, dragged, scroll_y, height)
    }

    fn open(of: &[TrackId]) -> BTreeSet<TrackId> {
        of.iter().copied().collect()
    }

    #[test]
    fn take_rows_sit_between_a_track_and_its_lanes() {
        use applause_model::clip::{AudioClip, AudioSource};
        use applause_model::ids::{ClipId, CompId};
        use applause_time::MusicalTime;
        let (mut doc, ids) = doc();
        for id in [20, 21] {
            let mut c = AudioClip::new(
                ClipId(id),
                AudioSource::Take(id),
                MusicalTime::ZERO,
                MusicalTime::BEAT,
                0,
            );
            c.comp = Some(CompId(5));
            doc.tracks[1].takes.push(c);
        }
        let both = open(&[ids[1]]);
        let r = of(&doc, &both, &both, 60.0, 30.0, &BTreeMap::new(), 0.0, 1000.0);
        let second: Vec<Row> = r
            .bands()
            .iter()
            .map(|b| b.row)
            .filter(|row| row.track() == 1)
            .collect();
        assert_eq!(
            second,
            [
                Row::Track(1),
                Row::Take { track: 1, row: 0 },
                Row::Take { track: 1, row: 1 },
                Row::Lane { track: 1, lane: 0 },
                Row::Lane { track: 1, lane: 1 },
            ]
        );
        assert_eq!(r.content_h(), 4.0 * 60.0 + 4.0 * 30.0);
        // Shown on a track with nothing stashed, there is nothing to show.
        let none = of(&doc, &open(&[]), &open(&[ids[0]]), 60.0, 30.0, &BTreeMap::new(), 0.0, 1000.0);
        assert_eq!(none.bands().len(), 4);
    }

    #[test]
    fn a_closed_track_is_one_row_and_an_open_one_is_three() {
        let (doc, ids) = doc();
        let shut = of(&doc, &open(&[]), &open(&[]), 60.0, 30.0, &BTreeMap::new(), 0.0, 1000.0);
        assert_eq!(shut.bands().len(), 4);
        assert_eq!(shut.content_h(), 240.0);
        assert!(shut.bands().iter().all(|b| !b.row.is_lane()));

        let lanes = of(&doc, &open(&[ids[1]]), &open(&[]), 60.0, 30.0, &BTreeMap::new(), 0.0, 1000.0);
        assert_eq!(lanes.bands().len(), 6, "four tracks and two lanes");
        assert_eq!(lanes.content_h(), 300.0);
        assert_eq!(
            lanes
                .find(Row::Lane { track: 1, lane: 0 })
                .map(|b| (b.top, b.h)),
            Some((120.0, 30.0)),
            "the first lane sits directly under its track"
        );
        assert_eq!(
            lanes.find(Row::Track(2)).map(|b| b.top),
            Some(180.0),
            "and the track after it is pushed down by both lanes"
        );
    }

    #[test]
    fn opening_a_track_with_no_lanes_changes_nothing() {
        // An open track with no lanes must not leave a gap.
        let (doc, ids) = doc();
        let a = of(&doc, &open(&[]), &open(&[]), 60.0, 30.0, &BTreeMap::new(), 0.0, 1000.0);
        let b = of(
            &doc,
            &open(&[ids[0], ids[2]]),
            &open(&[]),
            60.0,
            30.0,
            &BTreeMap::new(),
            0.0,
            1000.0,
        );
        assert_eq!(a.bands(), b.bands());
        assert_eq!(a.content_h(), b.content_h());
    }

    #[test]
    fn only_the_bands_on_screen_are_kept() {
        // The cull. A row scrolled halfway off the top is still a row; one
        // entirely above or below the canvas is not.
        let (doc, ids) = doc();
        let r = of(&doc, &open(&[ids[1]]), &open(&[]), 60.0, 30.0, &BTreeMap::new(), 130.0, 100.0);
        let rows: Vec<Row> = r.bands().iter().map(|b| b.row).collect();
        assert_eq!(
            rows,
            [
                Row::Lane { track: 1, lane: 0 },
                Row::Lane { track: 1, lane: 1 },
                Row::Track(2)
            ],
            "scrolled to 130 with 100 points of canvas"
        );
        assert_eq!(
            r.content_h(),
            300.0,
            "the cull does not change how tall the song is"
        );

        // Scrolled past everything: no bands, and nothing panics.
        let past = of(&doc, &open(&[]), &open(&[]), 60.0, 30.0, &BTreeMap::new(), 10_000.0, 100.0);
        assert!(past.is_empty());
        assert_eq!(past.at(5.0), None);
        assert_eq!(past.nearest_track(5.0), None);
    }

    #[test]
    fn a_y_lands_in_exactly_one_band() {
        let (doc, ids) = doc();
        let r = of(&doc, &open(&[ids[1]]), &open(&[]), 60.0, 30.0, &BTreeMap::new(), 0.0, 1000.0);
        for b in r.bands() {
            assert_eq!(
                r.at(b.top).map(|f| f.row),
                Some(b.row),
                "the top pixel of {:?}",
                b.row
            );
            assert_eq!(
                r.at(b.bottom() - 0.01).map(|f| f.row),
                Some(b.row),
                "the bottom pixel of {:?}",
                b.row
            );
        }
        assert_eq!(r.at(-1.0), None, "above the first track");
        assert_eq!(r.at(r.content_h() + 1.0), None, "below the last");
    }

    #[test]
    fn the_master_channel_is_under_the_tracks_while_it_has_lanes() {
        use applause_model::ids::ProcessorId;
        use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
        let (mut doc, ids) = doc();
        let rows = |doc: &Document, lanes: &[TrackId]| {
            let none = BTreeMap::new();
            of(doc, &open(lanes), &open(&[]), 60.0, 30.0, &none, 0.0, 1000.0)
        };
        let processor = ProcessorId(30);
        doc.apply(PluginCommand::Insert {
            track: TrackId::MASTER,
            slot: PluginSlot::Fx(0),
            id: processor,
            plugin: PluginRef::Builtin(BuiltinId::Limiter),
        });
        let without = rows(&doc, &ids);
        assert_eq!(without.bands().len(), 6, "effects alone are the mixer's");
        doc.apply(AutomationCommand::AddLane {
            track: TrackId::MASTER,
            lane: LaneId(12),
            target: AutomationTarget::PluginBypass { processor },
            default: 0.0,
            scale: None,
        });
        // Folded: its name, to unfold it by.
        let folded = rows(&doc, &ids);
        assert_eq!(folded.content_h(), without.content_h() + MASTER_H);
        let row = folded.at(folded.content_h() - 1.0).unwrap().row;
        assert_eq!(row, Row::Track(4));
        assert_eq!(strip(&doc, row).id, TrackId::MASTER);
        let shown = rows(&doc, &[TrackId::MASTER]);
        let row = shown.at(shown.content_h() - 1.0).unwrap().row;
        assert_eq!(row, Row::Lane { track: 4, lane: 0 });
        assert_eq!(strip(&doc, row).id, TrackId::MASTER);
        assert_eq!(strip(&doc, Row::Track(3)).id, ids[3]);
    }

    #[test]
    fn a_lane_belongs_to_the_track_above_it() {
        // Clicking an automation lane selects its track.
        let (doc, ids) = doc();
        let r = of(&doc, &open(&[ids[1]]), &open(&[]), 60.0, 30.0, &BTreeMap::new(), 0.0, 1000.0);
        assert_eq!(r.track_at(130.0), Some(1), "in the gain lane");
        assert_eq!(r.track_at(160.0), Some(1), "in the pan lane");
        assert_eq!(r.track_at(185.0), Some(2), "and past both of them");

        // Dragged off either end, a band still names the nearest track, so a
        // rubber band pulled below the last row selects to the end.
        assert_eq!(r.nearest_track(-500.0), Some(0));
        assert_eq!(r.nearest_track(50_000.0), Some(3));
    }

    #[test]
    fn a_folded_group_is_the_row_of_its_bus() {
        use applause_model::routing::{Route, RoutingCommand};
        let (mut doc, ids) = doc();
        // The second, with its lanes, and the fourth play into the third.
        for id in [ids[1], ids[3]] {
            let route = Route::Track(ids[2]);
            doc.apply(RoutingCommand::SetRoute { id, route });
        }
        let shown = Shown::of(&doc, &open(&[ids[2]]));
        let none = BTreeMap::new();
        let r = Rows::of(&doc, &shown, &open(&ids), &open(&[]), |_| None, 60.0, 30.0, &none, 0.0, 1000.0);
        let rows: Vec<Row> = r.bands().iter().map(|b| b.row).collect();
        assert_eq!(rows, [Row::Track(0), Row::Track(2)]);
        assert_eq!(r.content_h(), 120.0);
    }

    #[test]
    fn a_track_with_its_notes_open_is_its_clips_names_and_the_notes() {
        let (doc, ids) = doc();
        let shown = Shown::of(&doc, &BTreeSet::new());
        let none = BTreeSet::new();
        let notes = |t| (t == ids[1]).then_some(200.0);
        let (lanes, scroll, h) = (BTreeMap::new(), 0.0, 2000.0);
        let rows = Rows::of(&doc, &shown, &none, &none, notes, 64.0, 40.0, &lanes, scroll, h);
        assert_eq!(rows.content_h(), 3.0 * 64.0 + TITLES_H + 200.0);
        let at = |row| rows.find(row).map(|b| (b.top, b.h));
        assert_eq!(at(Row::Track(1)), Some((64.0, TITLES_H)));
        assert_eq!(at(Row::Notes { track: 1 }), Some((64.0 + TITLES_H, 200.0)));
        assert_eq!(rows.track_at(200.0), Some(1));
    }
}
