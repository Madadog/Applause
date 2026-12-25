//! **What was played on the looper while the song rolled**, as stretches of the
//! song: from here to there, this loop, this far round.
//!
//! The engine says what happened and on which sample ([`LoopEvent`]). This
//! follows it, a deck at a time, and nothing here knows about clips: turning a
//! stretch into some is the session's business.
//!
//! # Where the beats come from
//!
//! The looper counts beats of its own, because it may have been running before
//! the song was. While the two run together they keep step, so a stretch is
//! told in both: where the song was, and how far round the loop.
//!
//! # An overdub is there from where it was played
//!
//! While a layer is being recorded it is heard live and not yet from the loop.
//! Here a layer begins where its recording did, so that what was played is on the
//! timeline where it was heard, the first time included.
//!
//! # Where the track's own clips were quiet
//!
//! Not the same places as where a loop was heard. A loop that is muted goes
//! round, and the track's clips stay quiet under it; and while a loop is being
//! recorded the first time they are heard along with it ([`Quiet`]).

use std::collections::BTreeMap;

use applause_engine::looper::{LoopEvent, What};
use applause_model::ids::{LoopId, TrackId};

/// A loop going on a track.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Going {
    pub id: LoopId,
    /// The looper's beat its laps are counted from.
    origin: f64,
    muted: bool,
    /// The recording it is, while it has not closed.
    first: Option<u64>,
}

/// What every track is doing, as far as the events so far say.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Stage {
    decks: BTreeMap<TrackId, Going>,
}

/// A recording, by the looper's own count of samples: the song may have been
/// over the same place before it was made.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Dub {
    pub take: u64,
    pub from: i64,
    pub until: Option<i64>,
}

/// One track playing one loop without a break.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Stretch {
    pub track: TrackId,
    pub id: LoopId,
    /// The song's samples.
    pub from: i64,
    pub until: i64,
    /// Somewhere in the song, and how many beats the loop had been going
    /// there: what says where its laps are.
    pub mark: (i64, f64),
    /// It dies away over so many beats after `until`.
    pub fade: f64,
    /// What to add to a place in the song for the looper's count of samples.
    pub clock: i64,
}

/// Where a loop was going round in place of a track's own clips, heard or
/// muted.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Quiet {
    pub track: TrackId,
    pub id: LoopId,
    /// The song's samples.
    pub from: i64,
    pub until: i64,
    /// As a [`Stretch`]'s: which time over the place it was.
    clock: i64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Performance {
    pub stretches: Vec<Stretch>,
    /// In order, and apart from each other on any one track.
    pub quiet: Vec<Quiet>,
    /// Everything recorded while it went on, the first time round of a loop
    /// included.
    pub dubs: Vec<Dub>,
}

impl Stage {
    pub fn silent(&self) -> bool {
        self.decks.is_empty()
    }

    /// Take in one event: what it leaves going.
    pub fn follow(&mut self, ev: &LoopEvent) {
        let track = TrackId(ev.node.0);
        match ev.what {
            What::Started { phase } => {
                let was = self.decks.get_mut(&track);
                let muted = was.as_ref().is_some_and(|d| d.muted);
                // A recording that closed and goes round: its laps are counted
                // from where it was begun.
                if let Some(d) = was.filter(|d| d.first.is_some() && d.id.get() == ev.id) {
                    d.first = None;
                    return;
                }
                let going = Going {
                    id: LoopId(ev.id),
                    origin: ev.beat - phase,
                    muted,
                    first: None,
                };
                self.decks.insert(track, going);
            }
            // Heard as it is played, so it counts from its first note.
            What::Recording { dub: false, take } => {
                let going = Going {
                    id: LoopId(ev.id),
                    origin: ev.beat,
                    muted: false,
                    first: Some(take),
                };
                self.decks.insert(track, going);
            }
            What::Stopped { .. } => {
                self.decks.remove(&track);
            }
            // One that was on top of a loop leaves the loop.
            What::Lost { take } => {
                let only = |d: &Going| d.first == Some(take);
                if self.decks.get(&track).is_some_and(only) {
                    self.decks.remove(&track);
                }
            }
            What::Muted(muted) => {
                if let Some(d) = self.decks.get_mut(&track) {
                    d.muted = muted;
                }
            }
            // It set the tempo, and beats are not what they were.
            What::Closed { tempo: Some(_), .. } => {
                if let Some(d) = self.decks.get_mut(&track) {
                    d.first = None;
                }
            }
            What::Song(_) | What::Recording { .. } | What::Closed { .. } | What::Recorded(_) => {}
        }
    }
}

/// The quiet that has not ended, and what there has been.
#[derive(Default)]
struct Hush {
    open: BTreeMap<TrackId, (LoopId, i64, i64)>,
    all: Vec<Quiet>,
}

impl Hush {
    /// What is in place of `track`'s clips from `at`.
    fn now(&mut self, track: TrackId, by: Option<&Going>, at: i64, clock: i64) {
        // The first time round, nothing is yet.
        let by = by.filter(|d| d.first.is_none()).map(|d| d.id);
        if self.open.get(&track).map(|o| o.0) == by {
            return;
        }
        self.end(track, at);
        if let Some(id) = by {
            self.open.insert(track, (id, at, clock));
        }
    }

    fn end(&mut self, track: TrackId, at: i64) {
        if let Some((id, from, clock)) = self.open.remove(&track).filter(|o| at > o.1) {
            self.all.push(Quiet {
                track,
                id,
                from,
                until: at,
                clock,
            });
        }
    }

    fn end_all(&mut self, at: i64) {
        let tracks: Vec<TrackId> = self.open.keys().copied().collect();
        tracks.into_iter().for_each(|t| self.end(t, at));
    }

    /// What there was, less the places that were gone over again and have
    /// another time's loop written there.
    fn left(self, kept: &[Stretch]) -> Vec<Quiet> {
        let mut out: Vec<Quiet> = Vec::new();
        for q in self.all {
            let mut parts = vec![q];
            for s in kept {
                parts = parts
                    .into_iter()
                    .flat_map(|q| {
                        if s.track != q.track || s.clock == q.clock {
                            return vec![q];
                        }
                        let until = q.until.min(s.from);
                        let from = q.from.max(s.until);
                        let before = Quiet { until, ..q.clone() };
                        vec![before, Quiet { from, ..q }]
                    })
                    .filter(|q| q.until > q.from)
                    .collect();
            }
            out.extend(parts);
        }
        out.sort_by_key(|q| (q.track, q.from));
        out
    }
}

/// A stretch that has not ended.
struct Open {
    from: i64,
    mark: (i64, f64),
    id: LoopId,
    clock: i64,
}

/// What `log` says was played, having begun with `stage` going. Whatever is
/// still going at the end of it is cut off at `now`, where the song is.
pub(crate) fn performed(stage: &Stage, log: &[LoopEvent], now: Option<i64>) -> Performance {
    let mut stage = stage.clone();
    let mut open: BTreeMap<TrackId, Open> = BTreeMap::new();
    let mut out: Vec<Stretch> = Vec::new();
    let mut dubs: Vec<Dub> = Vec::new();
    let mut rolling = false;
    let mut hush = Hush::default();
    let mut close = |open: &mut BTreeMap<TrackId, Open>, track: TrackId, at: i64, fade: f64| {
        if let Some(o) = open.remove(&track).filter(|o| at > o.from) {
            out.push(Stretch {
                track,
                id: o.id,
                from: o.from,
                until: at,
                mark: o.mark,
                fade,
                clock: o.clock,
            });
        }
    };
    let begin = |d: &Going, at: i64, ev: &LoopEvent| Open {
        from: at,
        mark: (at, ev.beat - d.origin),
        id: d.id,
        clock: ev.at - at,
    };
    for ev in log {
        let track = TrackId(ev.node.0);
        match ev.what {
            What::Recording { take, .. } => dubs.push(Dub {
                take,
                from: ev.at,
                until: None,
            }),
            What::Recorded(rec) => {
                for d in dubs.iter_mut().filter(|d| d.take == rec.take) {
                    d.until = Some(ev.at);
                }
            }
            What::Lost { take } => dubs.retain(|d| d.take != take),
            _ => {}
        }
        let was = stage.clone();
        stage.follow(ev);
        match (ev.what, ev.song) {
            (What::Song(true), Some(at)) => {
                rolling = true;
                for (track, d) in stage.decks.iter().filter(|(_, d)| !d.muted) {
                    open.entry(*track).or_insert_with(|| begin(d, at, ev));
                }
                for (track, d) in &stage.decks {
                    hush.now(*track, Some(d), at, ev.at - at);
                }
            }
            (What::Song(false), Some(at)) => {
                rolling = false;
                hush.end_all(at);
                let tracks: Vec<TrackId> = open.keys().copied().collect();
                for track in tracks {
                    close(&mut open, track, at, 0.0);
                }
            }
            (_, None) => {}
            (what, Some(at)) => {
                rolling = true;
                hush.now(track, stage.decks.get(&track), at, ev.at - at);
                let fade = match what {
                    What::Stopped { over } => over,
                    _ => 0.0,
                };
                match stage.decks.get(&track).filter(|d| !d.muted) {
                    // The same loop with the same laps is the same stretch: what
                    // closes a recording and starts it playing is not a break.
                    Some(d)
                        if open.get(&track).is_some_and(|o| o.id == d.id) && {
                            let same = was.decks.get(&track).map(|w| w.origin);
                            same.is_some_and(|o| (o - d.origin).abs() < 1e-6)
                        } => {}
                    Some(d) => {
                        close(&mut open, track, at, 0.0);
                        open.insert(track, begin(d, at, ev));
                    }
                    None => close(&mut open, track, at, fade),
                }
            }
        }
    }
    if let Some(at) = now.filter(|_| rolling) {
        hush.end_all(at);
        let tracks: Vec<TrackId> = open.keys().copied().collect();
        for track in tracks {
            close(&mut open, track, at, 0.0);
        }
    }
    let stretches = latest(out);
    Performance {
        quiet: hush.left(&stretches),
        stretches,
        dubs,
    }
}

/// The song may have gone over the same place twice, in a loop of its own or
/// after a locate. What was played there last is what is kept, as on a tape.
fn latest(all: Vec<Stretch>) -> Vec<Stretch> {
    let mut out: Vec<Stretch> = Vec::new();
    for new in all {
        let mut kept = Vec::with_capacity(out.len() + 1);
        for old in out {
            if old.track != new.track || old.until <= new.from || old.from >= new.until {
                kept.push(old);
                continue;
            }
            if old.from < new.from {
                kept.push(Stretch {
                    until: new.from,
                    fade: 0.0,
                    ..old.clone()
                });
            }
            if old.until > new.until {
                kept.push(Stretch {
                    from: new.until,
                    ..old
                });
            }
        }
        kept.push(new);
        out = kept;
    }
    out.sort_by_key(|s| (s.from, s.track));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_engine::NodeId;

    /// Two beats a second, at 48,000: 24,000 samples to a beat.
    const BEAT: i64 = 24_000;

    struct Log(Vec<LoopEvent>);

    impl Log {
        /// `beat` of the looper, at `song` beats, if the song is going.
        fn say(&mut self, node: u64, id: u64, beat: f64, song: Option<f64>, what: What) {
            let samples = |b: f64| (b * BEAT as f64) as i64;
            self.0.push(LoopEvent {
                node: NodeId(node),
                id,
                song: song.map(samples),
                at: samples(beat),
                beat,
                what,
            });
        }
    }

    const STOPPED: What = What::Stopped { over: 0.0 };
    const STARTED: What = What::Started { phase: 0.0 };

    fn told(s: &[Stretch]) -> Vec<(u64, u64, i64, i64)> {
        let one = |s: &Stretch| (s.track.0, s.id.0, s.from / BEAT, s.until / BEAT);
        s.iter().map(one).collect()
    }

    fn played(stage: &Stage, log: &[LoopEvent], now: Option<i64>) -> Vec<Stretch> {
        performed(stage, log, now).stretches
    }

    #[test]
    fn a_loop_is_there_from_where_it_was_launched_to_where_it_stopped() {
        let mut log = Log(Vec::new());
        log.say(1, 5, 4.0, Some(4.0), STARTED);
        log.say(2, 6, 8.0, Some(8.0), STARTED);
        // Another in its place, and out while it is muted.
        log.say(1, 5, 12.0, Some(12.0), STOPPED);
        log.say(1, 7, 12.0, Some(12.0), STARTED);
        log.say(1, 7, 14.0, Some(14.0), What::Muted(true));
        log.say(1, 7, 16.0, Some(16.0), What::Muted(false));
        let got = played(&Stage::default(), &log.0, Some(20 * BEAT));
        assert_eq!(
            told(&got),
            [(1, 5, 4, 12), (2, 6, 8, 20), (1, 7, 12, 14), (1, 7, 16, 20)]
        );
        assert_eq!(got[3].mark, (16 * BEAT, 4.0), "still in its own laps");
    }

    #[test]
    fn loops_that_were_going_before_the_song_are_in_it_from_its_start() {
        let mut log = Log(Vec::new());
        let mut before = Log(Vec::new());
        before.say(1, 5, 0.0, None, STARTED);
        let mut stage = Stage::default();
        before.0.iter().for_each(|ev| stage.follow(ev));
        log.say(0, 0, 6.0, Some(2.0), What::Song(true));
        log.say(0, 0, 10.0, Some(6.0), What::Song(false));
        log.say(1, 5, 10.0, None, STOPPED);
        let got = played(&stage, &log.0, None);
        assert_eq!(told(&got), [(1, 5, 2, 6)]);
        assert_eq!(got[0].mark, (2 * BEAT, 6.0));
    }

    #[test]
    fn recording_closing_and_going_round_is_one_stretch() {
        let mut log = Log(Vec::new());
        let first = What::Recording {
            take: 9,
            dub: false,
        };
        log.say(1, 5, 4.0, Some(4.0), first);
        let closed = What::Closed {
            len: 4.0,
            frames: 4 * BEAT,
            tempo: None,
        };
        log.say(1, 5, 8.0, Some(8.0), closed);
        log.say(1, 5, 8.0, Some(8.0), STARTED);
        log.say(
            1,
            5,
            9.0,
            Some(9.0),
            What::Recording {
                take: 10,
                dub: true,
            },
        );
        let whole = What::Recorded(applause_engine::looper::Recorded {
            take: 10,
            dub: true,
            len: 4.0,
            frames: 4 * BEAT as u64,
            offset: 0,
            left: 1.0,
        });
        log.say(1, 5, 13.0, None, whole);
        let got = performed(&Stage::default(), &log.0, Some(16 * BEAT));
        assert_eq!(told(&got.stretches), [(1, 5, 4, 16)]);
        let dubs = &got.dubs;
        assert_eq!((dubs[0].take, dubs[0].from), (9, 4 * BEAT));
        assert_eq!(
            (dubs[1].take, dubs[1].from, dubs[1].until),
            (10, 9 * BEAT, Some(13 * BEAT))
        );
    }

    fn quiet(stage: &Stage, log: &[LoopEvent], now: Option<i64>) -> Vec<(u64, i64, i64)> {
        let all = performed(stage, log, now).quiet;
        let one = |q: &Quiet| (q.track.0, q.from / BEAT, q.until / BEAT);
        all.iter().map(one).collect()
    }

    #[test]
    fn a_muted_loop_keeps_the_clips_quiet_and_a_first_recording_does_not() {
        let mut log = Log(Vec::new());
        log.say(1, 5, 4.0, Some(4.0), STARTED);
        log.say(1, 5, 6.0, Some(6.0), What::Muted(true));
        log.say(1, 5, 8.0, Some(8.0), What::Muted(false));
        log.say(1, 5, 12.0, Some(12.0), STOPPED);
        let first = What::Recording {
            take: 9,
            dub: false,
        };
        log.say(2, 6, 4.0, Some(4.0), first);
        log.say(2, 6, 8.0, Some(8.0), STARTED);
        let got = quiet(&Stage::default(), &log.0, Some(16 * BEAT));
        assert_eq!(got, [(1, 4, 12), (2, 8, 16)]);
    }

    #[test]
    fn a_place_gone_over_again_is_as_quiet_as_the_last_time() {
        let mut log = Log(Vec::new());
        log.say(1, 5, 0.0, Some(0.0), STARTED);
        log.say(0, 0, 8.0, Some(8.0), What::Song(false));
        // Again from the top with another, which is being recorded until 4.
        let first = What::Recording {
            take: 9,
            dub: false,
        };
        log.say(1, 5, 8.0, None, STOPPED);
        log.say(0, 0, 8.0, Some(0.0), What::Song(true));
        log.say(1, 6, 8.0, Some(0.0), first);
        log.say(1, 6, 12.0, Some(4.0), STARTED);
        log.say(1, 6, 14.0, Some(6.0), STOPPED);
        let got = quiet(&Stage::default(), &log.0, Some(8 * BEAT));
        assert_eq!(got, [(1, 4, 6), (1, 6, 8)]);
    }

    #[test]
    fn the_last_time_over_a_place_is_the_one_that_counts() {
        let mut log = Log(Vec::new());
        log.say(1, 5, 0.0, Some(0.0), STARTED);
        // Round the song's own loop, from 8 back to 4.
        log.say(0, 0, 8.0, Some(8.0), What::Song(false));
        log.say(0, 0, 8.0, Some(4.0), What::Song(true));
        log.say(1, 5, 10.0, Some(6.0), STOPPED);
        let got = played(&Stage::default(), &log.0, Some(8 * BEAT));
        assert_eq!(told(&got), [(1, 5, 0, 4), (1, 5, 4, 6), (1, 5, 6, 8)]);
        assert_eq!(got[1].mark, (4 * BEAT, 8.0));
        assert_eq!(got[2].mark, (0, 0.0), "what is left of the first time");
    }
}
