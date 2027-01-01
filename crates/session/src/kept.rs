//! **What was worked out for the song as it was**, for the song as it is now.
//!
//! The song is compiled again with every edit, and while something is dragged
//! that is with every move of the hand. Nearly all of the work is in turning
//! what is on the tracks' timelines into samples, and nearly none of that is
//! different from one time to the next: a fader moves no note. So what a track
//! plays, each lane's corners and how its recordings lie over one another are
//! kept here from one compile to the next.
//!
//! **Nothing here is ever wrong, only absent.** Each thing is kept beside the
//! very clips and lanes it was made from ([`Seen`]), and asked for again it is
//! given only if the track still has those, as they were, and nothing else. What
//! holds for all of them, the tempo and the rate, is compared as well, and if it
//! is another everything is let go.

use std::collections::{HashMap, HashSet};

use applause_engine::{Layout, Ride, Score};
use applause_model::automation::AutomationLane;
use applause_model::clip::{AudioClip, Care, Clip};
use applause_model::ids::{LaneId, TrackId};
use applause_model::list::Seen;
use applause_model::{Document, List};
use applause_time::TempoMap;

use crate::compile::Reads;

/// What was worked out for a song the last time it was compiled, for
/// [`compile_again`](crate::compile_again).
#[derive(Default)]
pub struct Kept {
    /// What the whole of it was worked out by.
    by: Option<By>,
    /// The audio there was ([`Resources::edition`](crate::Resources::edition)).
    audio: Option<u64>,
    tracks: HashMap<TrackId, OfTrack>,
    /// The lanes that LFOs and macros move, drawn.
    pub(crate) drawn: crate::moved::Drawn,
}

#[derive(PartialEq)]
struct By {
    tempo: TempoMap,
    rate: u32,
    counted: u32,
    /// How carefully the clips are read that do not say.
    care: Care,
}

/// What is kept for one track.
#[derive(Default)]
pub(crate) struct OfTrack {
    score: Option<(Seen<Clip>, Seen<AutomationLane>, Reads, Score)>,
    layout: Option<(Seen<AudioClip>, Layout)>,
    rides: HashMap<LaneId, (Seen<AutomationLane>, Ride)>,
}

impl Kept {
    /// Let go of what is no use for `document` at `rate`, with the audio there
    /// is now.
    pub(crate) fn begin(&mut self, document: &Document, rate: u32, audio: Option<u64>) {
        let counted = document.rate(rate);
        let care = document.resampling;
        let same = |by: &By| {
            by.tempo == document.tempo && (by.rate, by.counted, by.care) == (rate, counted, care)
        };
        if !self.by.as_ref().is_some_and(same) {
            let tempo = document.tempo.clone();
            self.by = Some(By {
                tempo,
                rate,
                counted,
                care,
            });
            self.tracks.clear();
            self.drawn.clear();
        }
        if audio.is_none() || audio != self.audio {
            self.audio = audio;
            self.tracks.values_mut().for_each(|t| t.layout = None);
        }
    }

    /// Let go of the tracks that are not in `document`, `many` of whose strips
    /// were compiled.
    pub(crate) fn end(&mut self, document: &Document, many: usize) {
        if self.tracks.len() > many {
            let there: HashSet<TrackId> = document.strips().map(|t| t.id).collect();
            self.tracks.retain(|id, _| there.contains(id));
        }
    }

    pub(crate) fn track(&mut self, id: TrackId) -> &mut OfTrack {
        self.tracks.entry(id).or_default()
    }
}

impl OfTrack {
    /// What the track plays: its `clips`, and those `lanes` that are messages
    /// to its instrument, which is told what it reads (`reads`).
    pub(crate) fn score(
        &mut self,
        clips: &List<Clip>,
        lanes: &List<AutomationLane>,
        reads: Reads,
        make: impl FnOnce() -> Score,
    ) -> Score {
        if let Some((c, l, m, score)) = &self.score {
            if c.are(clips) && l.are(lanes) && *m == reads {
                return score.clone();
            }
        }
        let score = make();
        self.score = Some((Seen::of(clips), Seen::of(lanes), reads, score.clone()));
        score
    }

    /// Where the lane at `index` of `lanes` goes.
    pub(crate) fn ride(
        &mut self,
        lanes: &List<AutomationLane>,
        index: usize,
        make: impl FnOnce() -> Ride,
    ) -> Ride {
        let id = lanes[index].id;
        if let Some((l, ride)) = self.rides.get(&id) {
            if l.same_at(0, lanes, index) {
                return ride.clone();
            }
        }
        let ride = make();
        self.rides
            .insert(id, (Seen::one(lanes, index), ride.clone()));
        ride
    }

    /// Forget the lanes that are not on the track any more.
    pub(crate) fn only(&mut self, lanes: &List<AutomationLane>) {
        self.rides.retain(|id, _| lanes.iter().any(|l| l.id == *id));
    }

    /// How the track's recordings lie over one another.
    pub(crate) fn layout(
        &mut self,
        clips: &List<AudioClip>,
        make: impl FnOnce() -> Layout,
    ) -> Layout {
        if let Some((c, layout)) = &self.layout {
            if c.are(clips) {
                return layout.clone();
            }
        }
        let layout = make();
        self.layout = Some((Seen::of(clips), layout.clone()));
        layout
    }
}
