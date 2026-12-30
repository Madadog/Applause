//! **The looper, as a client uses it**: one button, what it means now, and
//! where what it recorded goes.
//!
//! The engine plays and records ([`applause_engine::looper`]); the document
//! keeps the loops ([`applause_model::looper`]). This is what is between them.
//! It hands the engine a tape to record on, made beforehand; when the recording
//! is whole it reads the tape, files it as a take like any other recording, and
//! puts the loop in the document in one undo step. The engine has been playing
//! it off the tape meanwhile, and goes over to the document's copy when that
//! arrives.
//!
//! # What is going is not in the document
//!
//! Which loops are playing is read off the engine ([`Session::loop_now`]), as
//! the playhead is. Undo does not stop a loop, and it does not start one; but
//! undoing the loop itself does, there being nothing left to play.
//!
//! # A recording is never thrown away by something else happening
//!
//! The soundcard changing its rate, the project losing it to another tab, the
//! loop under an overdub being undone: what was played is closed at its last
//! whole beat and filed all the same ([`Session::settle_loops`]).

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use applause_engine::looper::{
    After, DeckNext, DeckState, LoopClock, LoopEvent, LoopHandle, NoteTape, RecordLoop, Recorded,
    Reel, Take, Tape, What, When, MAX_DECKS,
};
use applause_engine::{NodeId, NoteEvent, Source};
use applause_model::clip::AudioSource;
use applause_model::ids::{ClipId, LoopId, TrackId};
use applause_model::looper::{LaunchOn, Layer, Loop, LoopCommand, Material, SLOTS};
use applause_model::note::Note;
use applause_model::tempo::TempoCommand;
use applause_model::track::{Track, TrackKind};
use applause_model::{Command, Event};
use applause_time::{MusicalTime, TempoSegment};

use crate::loops::LoopPark;
use crate::performance::Stage;
use crate::preview::Phrase;

use super::loop_moves::Mix;
use super::Session;

/// How much tape is kept ready, in seconds, and how far ahead of a recording
/// more is made.
const READY: f64 = 30.0;
/// Events of a performance that are remembered. A long evening.
const LOG: usize = 50_000;

/// Something to do with the looper. Each acts on a track's slot, or on
/// everything.
#[derive(Clone, Debug, PartialEq)]
pub enum LoopAsk {
    /// The one button. An empty slot records; one recording closes and plays;
    /// one playing is recorded over; one being recorded over plays; and one
    /// that is stopped starts.
    Press {
        track: TrackId,
        slot: usize,
    },
    /// Play the loop in the slot from its top, on the next line.
    Launch {
        track: TrackId,
        slot: usize,
    },
    /// Start or stop recording on top of what the track is playing.
    Overdub(TrackId),
    Stop(Option<TrackId>),
    Fade(Option<TrackId>),
    /// Silence the track's loop, or let it be heard again. It goes on round.
    Mute(TrackId),
    /// Launch a scene: every track's loop in this slot, the others stopping.
    Scene(usize),
    /// Change the loop in a slot.
    Tweak {
        track: TrackId,
        slot: usize,
        how: Tweak,
    },
    /// To another slot, or a copy of it there.
    Move {
        from: (TrackId, usize),
        to: (TrackId, usize),
        copy: bool,
    },

    /// Write so many laps of a loop on the timeline, or of one layer of it.
    Put {
        track: TrackId,
        slot: usize,
        layer: Option<usize>,
        /// `None` for the loop's own.
        onto: Option<TrackId>,
        at: MusicalTime,
        laps: u32,
    },
    /// Write everything that is playing at the playhead.
    PutPlaying,
    /// Write what was played since the song began to roll, where it was.
    Capture,

    /// Make loops of clips: a scene of them, if they are on several tracks.
    Send {
        clips: Vec<(TrackId, ClipId)>,
        /// `None` for the first scene that is free.
        to: Option<(TrackId, usize)>,
    },
    /// Make loops of what these tracks have between two places.
    SendRange {
        tracks: Vec<TrackId>,
        from: MusicalTime,
        until: MusicalTime,
    },
    /// Make a loop of an audio file.
    SendFile {
        track: TrackId,
        slot: usize,
        path: PathBuf,
    },
    /// Make a loop of notes from outside the song.
    SendPhrase {
        track: TrackId,
        slot: usize,
        phrase: Phrase,
        name: Option<String>,
    },
}

/// A change to a loop.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tweak {
    /// Take back the recording being made; or else the last layer.
    StepBack,
    StepForward,
    HalfLength,
    DoubleLength,
    HalfSpeed,
    DoubleSpeed,
    Reverse,
    Clear,
}

/// What a track's looper is doing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LoopNow {
    pub state: DeckState,
    /// What it does on the next line, and in how many beats that is.
    pub next: DeckNext,
    pub due: f64,
    /// The slot it is doing it with, and the one that is next.
    pub slot: Option<usize>,
    pub next_slot: Option<usize>,
    pub id: Option<LoopId>,
    /// How far round it is, and how long a lap is, in beats. 0 for a length
    /// that is not known yet.
    pub beat: f64,
    pub len: f64,
    pub muted: bool,
}

/// Frames to one peak of a [`LoopTake`].
const PEAK: usize = 512;

/// What a recording that is still being made looks like.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LoopTake<'a> {
    pub slot: usize,
    /// On top of a loop, and not the first time round.
    pub dub: bool,
    /// How loud it was, from the top of the lap, every [`step`](Self::step)
    /// beats.
    pub peaks: &'a [f32],
    pub step: f64,
    /// Notes: the beat each is on, how long it is, and its pitch. One still
    /// held is as long as it has been.
    pub notes: Vec<(f64, f64, u8)>,
}

/// A recording that is being made.
pub(super) struct Making {
    pub take: u64,
    pub track: TrackId,
    pub id: LoopId,
    pub slot: usize,
    pub reel: Reel,
    pub dub: bool,
    /// What it set the tempo to.
    tempo: Option<f64>,
    /// What there is to draw of it, and the next peak there will be.
    peaks: Vec<f32>,
    drawn: usize,
}

#[derive(Default)]
pub(super) struct Looping {
    pub handle: Option<LoopHandle>,
    pub park: LoopPark,
    /// Whether it has been used, or looked at, at all.
    pub awake: bool,
    /// Tape nobody has recorded on yet, by channels.
    spare: [Option<Arc<Tape>>; 2],
    pub making: Vec<Making>,
    /// What is playing where, to start it again on another engine.
    going: BTreeMap<TrackId, LoopId>,
    /// Recordings the engine has been told to forget.
    forgotten: HashSet<u64>,
    /// What every track is doing, as the events have told it.
    pub stage: Stage,
    /// What was played the last time the song rolled with a loop going, and
    /// what was going when that began.
    pub log: Vec<LoopEvent>,
    pub before: Stage,
    /// The song has begun to roll and no loop has been heard yet. If one is,
    /// this is the performance, and the one before it is not.
    fresh: bool,
    /// What the engine has said, to be seen to.
    heard: Vec<LoopEvent>,
    /// Laps that have been mixed down.
    pub mixes: Vec<Mix>,
    pub news: Option<String>,
    /// What was done to the document with nobody there to be told of it.
    untold: Vec<Event>,
}

impl Looping {
    pub fn new(handle: Option<LoopHandle>) -> Self {
        Self {
            handle,
            ..Self::default()
        }
    }

    /// The song begins to roll. What is played from here on is a performance of
    /// its own, if any is.
    fn song_begins(&mut self) {
        self.take_in();
        self.fresh = true;
    }

    /// What was played has been written down. If the song is still rolling, what
    /// is played from here on is for the next time: from `on`, where the loops
    /// that are going are, or from the first that is heard.
    pub fn captured(&mut self, on: Option<LoopEvent>, rolling: bool) {
        self.log.clear();
        self.before = self.stage.clone();
        match self.stage.silent() {
            true => self.fresh = rolling,
            false => self.log.extend(on),
        }
    }

    /// Fetch what the engine has said since it was last asked.
    fn take_in(&mut self) {
        let events = self.handle.as_mut().map_or_else(Vec::new, |h| h.events());
        events.iter().for_each(|ev| self.remember(ev));
        self.heard.extend(events);
    }

    /// Keep what is needed to write down what was played.
    fn remember(&mut self, ev: &LoopEvent) {
        if self.fresh && ev.song.is_some() {
            let before = self.stage.clone();
            self.stage.follow(ev);
            if !self.stage.silent() {
                self.fresh = false;
                (self.before, self.log) = (before, vec![*ev]);
            }
            return;
        }
        self.stage.follow(ev);
        if !self.log.is_empty() && self.log.len() < LOG {
            self.log.push(*ev);
        }
    }
}

impl Session {
    // --- what there is to see -----------------------------------------------

    /// Say that the looper is on screen, so that it is ready when it is asked.
    pub fn wake_looper(&mut self) {
        if !self.looping.awake {
            self.looping.awake = true;
            self.set_up_looper();
            self.stock();
        }
    }

    /// Whether any loop is going round, or about to.
    pub fn loops_running(&self) -> bool {
        self.loop_clock().running
    }

    /// The looper's clock: its beat, and the bar it is in.
    pub fn loop_clock(&self) -> LoopClock {
        let handle = self.looping.handle.as_ref();
        let mut clock = handle.map_or_else(LoopClock::default, |h| h.board().clock());
        if clock.bar <= 0.0 {
            // It has not been looked at yet: what it will say when it is.
            let (tempo, at) = (&self.history.document().tempo, self.transient.playhead);
            let before = |s: &&TempoSegment| s.start_beat <= at.beats();
            let meter = tempo.segments().iter().rfind(before);
            let (over, under) = meter.map_or((4, 4), |s| (s.numer, s.denom.max(1)));
            clock.unit = 4.0 / f64::from(under);
            clock.bar = clock.unit * f64::from(over);
            clock.bpm = tempo.bpm_at_tick(at);
        }
        clock
    }

    /// What `track`'s looper is doing.
    pub fn loop_now(&self, track: TrackId) -> LoopNow {
        let Some(handle) = &self.looping.handle else {
            return LoopNow::default();
        };
        let r = handle.board().deck(NodeId(track.get()));
        let (doc, making) = (self.history.document(), &self.looping.making);
        let slot = |id: u64| {
            let id = LoopId(id);
            let made = making.iter().find(|m| m.id == id).map(|m| m.slot);
            doc.track(track)
                .and_then(|t| t.loop_by(id))
                .map(|l| l.slot)
                .or(made)
        };
        let is = |on: bool, id: u64| on.then(|| slot(id)).flatten();
        LoopNow {
            state: r.state,
            next: r.next,
            due: r.due,
            slot: is(r.state != DeckState::Idle, r.id),
            next_slot: match r.next {
                DeckNext::Launch | DeckNext::Begin => slot(r.next_id),
                _ => None,
            },
            id: (r.state != DeckState::Idle).then_some(LoopId(r.id)),
            beat: r.beat,
            len: r.len,
            muted: r.muted,
        }
    }

    /// Whether something is being recorded, so that the session has to be
    /// [polled](Session::poll) every few seconds whatever else goes on.
    pub fn loops_recording(&self) -> bool {
        !self.looping.making.is_empty()
    }

    /// What is being recorded on `track`, so far.
    pub fn loop_take(&self, track: TrackId) -> Option<LoopTake<'_>> {
        let now = self.loop_now(track);
        let dub = now.state == DeckState::Dubbing;
        let mut made = self.looping.making.iter();
        let m = made.find(|m| m.track == track && m.dub == dub)?;
        let Reel::Notes(tape) = &m.reel else {
            let bpm = self.loop_clock().bpm.max(1.0);
            return Some(LoopTake {
                slot: m.slot,
                dub,
                peaks: &m.peaks,
                step: PEAK as f64 / f64::from(self.cfg.sample_rate) * bpm / 60.0,
                notes: Vec::new(),
            });
        };
        let mut notes: Vec<(f64, f64, u8)> = Vec::new();
        let held = |notes: &mut Vec<(f64, f64, u8)>, pitch: u8| {
            let mut all = notes.iter_mut().rev();
            all.position(|n| n.2 == pitch && n.1 < 0.0)
                .map(|i| notes.len() - 1 - i)
        };
        for (at, ev) in tape.events() {
            match ev {
                NoteEvent::On { pitch, .. } => notes.push((at, -1.0, pitch)),
                NoteEvent::Off { pitch, .. } => {
                    if let Some(i) = held(&mut notes, pitch) {
                        notes[i].1 = (at - notes[i].0).max(0.0);
                    }
                }
                _ => {}
            }
        }
        for n in &mut notes {
            // On top of a loop the beats go on from lap to lap.
            let lap = if dub { now.len.max(1e-3) } else { f64::MAX };
            n.0 = n.0.rem_euclid(lap);
            if n.1 < 0.0 {
                n.1 = (now.beat - n.0).rem_euclid(lap);
            }
        }
        Some(LoopTake {
            slot: m.slot,
            dub,
            notes,
            ..LoopTake::default()
        })
    }

    /// Look at what has gone onto the tapes since the last time.
    fn draw_takes(&mut self) {
        let Some(handle) = &self.looping.handle else {
            return;
        };
        let board = handle.board();
        let beat = board.clock().bpm.max(1.0).recip() * 60.0 * f64::from(self.cfg.sample_rate);
        for m in &mut self.looping.making {
            let Reel::Audio(tape) = &m.reel else { continue };
            let loud = |peak: usize| {
                let frames = (peak * PEAK..(peak + 1) * PEAK).step_by(4);
                let each = frames
                    .map(|f| tape.frame(f))
                    .map(|(l, r)| l.abs().max(r.abs()));
                each.fold(0.0, f32::max)
            };
            let r = board.deck(NodeId(m.track.get()));
            let written = tape.written() / PEAK;
            if !m.dub {
                for peak in m.drawn..written {
                    m.peaks.push(loud(peak));
                }
                m.drawn = written.max(m.drawn);
            } else if r.state == DeckState::Dubbing && r.len > 0.0 {
                let lap = ((r.len * beat / PEAK as f64) as usize).max(1);
                let now = ((r.beat * beat / PEAK as f64) as usize).min(lap - 1);
                if m.peaks.len() != lap {
                    (m.peaks, m.drawn) = (vec![0.0; lap], now);
                }
                while m.drawn != now {
                    m.peaks[m.drawn] = loud(m.drawn);
                    m.drawn = (m.drawn + 1) % lap;
                }
            }
        }
    }

    /// Something the looper did that a person should be told, once.
    pub fn loop_news(&mut self) -> Option<String> {
        self.looping.news.take()
    }

    /// Whether a loop is being made to fit the tempo.
    pub fn loops_stretching(&self) -> bool {
        self.looping.park.is_working()
    }

    // --- what there is to do ------------------------------------------------

    /// Do it. `Err` is why not, for a status line; the events are what it did
    /// to the document.
    pub fn looper(&mut self, ask: LoopAsk) -> Result<Vec<Event>, String> {
        self.want_engine();
        self.wake_looper();
        let when = match self.prefs.looper.launch {
            LaunchOn::Bar => When::Bar,
            LaunchOn::Beat => When::Beat,
            LaunchOn::Now => When::Now,
        };
        let sent = match ask {
            LoopAsk::Press { track, slot } => self.press(track, slot, when)?,
            LoopAsk::Launch { track, slot } => self.launch(track, slot, when)?,
            LoopAsk::Overdub(track) => {
                let now = self.loop_now(track);
                match now.state {
                    DeckState::Dubbing => self.ask(|h| h.end_dub(NodeId(track.get()))),
                    DeckState::Playing => self.overdub(track)?,
                    _ => return Err("there is no loop going on that track".into()),
                }
            }
            LoopAsk::Stop(track) => {
                let node = track.map(|t| NodeId(t.get()));
                self.ask(|h| h.stop(node, when, 0.0))
            }
            LoopAsk::Fade(track) => {
                let node = track.map(|t| NodeId(t.get()));
                let over = f64::from(self.prefs.looper.fade_beats);
                self.ask(|h| h.stop(node, When::Now, over))
            }
            LoopAsk::Mute(track) => {
                let muted = !self.loop_now(track).muted;
                self.ask(|h| h.mute(NodeId(track.get()), muted))
            }
            LoopAsk::Scene(slot) => self.scene(slot, when)?,
            LoopAsk::Tweak { track, slot, how } => return self.tweak(track, slot, how),
            LoopAsk::Move { from, to, copy } => return self.move_loop(from, to, copy),
            LoopAsk::Put {
                track,
                slot,
                layer,
                onto,
                at,
                laps,
            } => return self.put_loop((track, slot), layer, onto, at, laps),
            LoopAsk::PutPlaying => {
                self.follow_playhead();
                return self.put_playing(self.transient.playhead);
            }
            LoopAsk::Capture => return self.capture_loops(),
            LoopAsk::Send { clips, to } => return self.clips_to_loops(&clips, to),
            LoopAsk::SendRange {
                tracks,
                from,
                until,
            } => return self.range_to_loops(&tracks, from, until),
            LoopAsk::SendFile { track, slot, path } => {
                return self.file_to_loop(track, slot, &path)
            }
            LoopAsk::SendPhrase {
                track,
                slot,
                phrase,
                name,
            } => return self.phrase_to_loop(track, slot, &phrase, name),
        };
        match sent {
            true => Ok(Vec::new()),
            false => Err("the audio engine is not answering".into()),
        }
    }

    /// The song is about to roll.
    pub(super) fn loops_join_song(&mut self) {
        self.looping.song_begins();
    }

    pub(super) fn stop_loops(&mut self) {
        self.ask(|h| h.stop(None, When::Now, 0.0));
    }

    /// Send something, and see that it arrives where there is no device to take
    /// it.
    fn ask(&mut self, f: impl FnOnce(&mut LoopHandle) -> bool) -> bool {
        let sent = self.looping.handle.as_mut().is_some_and(f);
        self.deliver();
        sent
    }

    pub(super) fn loop_track(&self, track: TrackId) -> Result<&Track, String> {
        let doc = self.history.document();
        let t = doc.track(track).ok_or("there is no such track")?;
        match t.kind {
            TrackKind::Bus => Err(format!("{} is a bus, and has no loops of its own", t.name)),
            _ => Ok(t),
        }
    }

    fn press(&mut self, track: TrackId, slot: usize, when: When) -> Result<bool, String> {
        let t = self.loop_track(track)?;
        let (held, now) = (t.loop_in(slot).map(|l| l.id), self.loop_now(track));
        let here = now.slot == Some(slot);
        Ok(match now.state {
            // Before it has begun, or while it is the first time round.
            DeckState::Waiting | DeckState::Recording if here => self.close(track, when),
            _ if now.next == DeckNext::Begin && now.next_slot == Some(slot) => {
                self.close(track, when)
            }
            DeckState::Waiting | DeckState::Recording if held.is_none() => {
                return Err("another slot of that track is still recording".into());
            }
            DeckState::Playing if here => self.overdub(track)?,
            DeckState::Dubbing if here => self.ask(|h| h.end_dub(NodeId(track.get()))),
            _ if held.is_some() => self.launch(track, slot, when)?,
            _ => self.record_loop(track, slot, when)?,
        })
    }

    fn launch(&mut self, track: TrackId, slot: usize, when: When) -> Result<bool, String> {
        let t = self.loop_track(track)?;
        let id = t.loop_in(slot).ok_or("there is no loop in that slot")?.id;
        if self.looping.park.plan(id).is_none() {
            return Err("that loop's audio is missing".into());
        }
        self.room_for(track)?;
        Ok(self.ask(|h| h.launch(NodeId(track.get()), id.get(), when)))
    }

    /// Whether another track can have a loop going, if `track` has none.
    fn room_for(&self, track: TrackId) -> Result<(), String> {
        let Some(handle) = &self.looping.handle else {
            return Ok(());
        };
        let going: Vec<u64> = handle.board().decks().map(|d| d.node).collect();
        match going.len() < MAX_DECKS || going.contains(&track.get()) {
            true => Ok(()),
            false => Err(format!(
                "{MAX_DECKS} tracks have a loop going, and that is all there is room for"
            )),
        }
    }

    fn scene(&mut self, slot: usize, when: When) -> Result<bool, String> {
        let doc = self.history.document();
        let row = doc.tracks.iter().map(|t| (t.id, t.loop_in(slot).is_some()));
        let row: Vec<(TrackId, bool)> = row.collect();
        if !row.iter().any(|r| r.1) {
            return Err(format!("there is nothing in scene {}", slot + 1));
        }
        let wanted = row.iter().filter(|r| r.1).count();
        if wanted > MAX_DECKS {
            return Err(format!(
                "there are {wanted} loops in that scene, and there is room for {MAX_DECKS} at once"
            ));
        }
        let mut sent = true;
        for (track, has) in row {
            sent &= match has {
                true => self.launch(track, slot, when)?,
                false => self.ask(|h| h.stop(Some(NodeId(track.get())), when, 0.0)),
            };
        }
        Ok(sent)
    }

    /// Close the recording on `track`, or let go of one that has not begun.
    fn close(&mut self, track: TrackId, when: When) -> bool {
        let first = |m: &&Making| m.track == track && !m.dub;
        let Some(m) = self.looping.making.iter().find(first) else {
            return false;
        };
        let (id, slot) = (m.id, m.slot);
        let (after, spare) = match self.prefs.looper.then_overdub {
            true => {
                let take = self.tape_for(track, 0.0);
                self.begin_making(track, id, slot, &take, true);
                (After::Dub, Some(take))
            }
            false => (After::Play, None),
        };
        self.ask(|h| h.close(NodeId(track.get()), when, after, spare))
    }

    fn record_loop(&mut self, track: TrackId, slot: usize, when: When) -> Result<bool, String> {
        if slot >= SLOTS {
            return Err(format!("a track has {SLOTS} slots"));
        }
        self.room_for(track)?;
        let inputs = self.loop_inputs(track)?;
        self.ids.observe(self.history.document());
        let id = self.ids.looped();
        let prefs = self.prefs.looper;
        let bars = (prefs.bars > 0).then_some(f64::from(prefs.bars));
        let free = bars.is_none() && self.sets_the_tempo();
        let take = self.tape_for(track, 0.0);
        self.begin_making(track, id, slot, &take, false);
        let mut rec = RecordLoop::new(NodeId(track.get()), id.get(), take);
        (rec.inputs, rec.monitor) = (inputs, prefs.monitor);
        rec.when = if free { When::Now } else { when };
        (rec.bars, rec.free) = (bars, free);
        rec.count_in = self.prefs.count_in_bars;
        rec.grid = prefs.quantize.map_or(0.0, MusicalTime::beats);
        if bars.is_some() && prefs.then_overdub {
            let spare = self.tape_for(track, 0.0);
            self.begin_making(track, id, slot, &spare, true);
            (rec.after, rec.spare) = (After::Dub, Some(spare));
        }
        Ok(self.ask(|h| h.record(rec)))
    }

    /// Whether a loop recorded now is what says how fast the song is: there is
    /// nothing in it to be in time with, and nothing is counting.
    pub fn sets_the_tempo(&self) -> bool {
        let doc = self.history.document();
        let bare = |t: &Track| {
            t.clips.is_empty()
                && t.audio_clips.is_empty()
                && t.lanes.is_empty()
                && t.loops.is_empty()
        };
        doc.tracks.iter().all(bare)
            && doc.tempo.segments().len() == 1
            && self.looping.making.is_empty()
            && !self.transient.playing
            && !self.prefs.metronome
            && self.prefs.count_in_bars == 0
    }

    fn overdub(&mut self, track: TrackId) -> Result<bool, String> {
        let now = self.loop_now(track);
        let (Some(id), Some(slot)) = (now.id, now.slot) else {
            return Err("there is no loop going on that track".into());
        };
        let inputs = self.loop_inputs(track)?;
        let take = self.tape_for(track, now.len);
        self.begin_making(track, id, slot, &take, true);
        let prefs = self.prefs.looper;
        let mut rec = RecordLoop::new(NodeId(track.get()), id.get(), take);
        (rec.inputs, rec.monitor) = (inputs, prefs.monitor);
        rec.grid = prefs.quantize.map_or(0.0, MusicalTime::beats);
        Ok(self.ask(|h| h.dub(rec)))
    }

    fn begin_making(&mut self, track: TrackId, id: LoopId, slot: usize, take: &Take, dub: bool) {
        self.looping.making.push(Making {
            take: take.take,
            track,
            id,
            slot,
            reel: take.reel.clone(),
            dub,
            tempo: None,
            peaks: Vec::new(),
            drawn: 0,
        });
    }

    /// The channels a loop on `track` is recorded from.
    fn loop_inputs(&self, track: TrackId) -> Result<[u32; 2], String> {
        let t = self.loop_track(track)?;
        if t.kind == TrackKind::Midi {
            return Ok([0, 1]);
        }
        let of = self.record.sockets_for(track);
        let there = self.device.as_ref().map(|d| d.input_channels as u32);
        let open = |c: &u32| there.is_none_or(|n| *c < n);
        match of {
            [] => Err(format!("{} has no input to record from", t.name)),
            _ if !of.iter().all(open) => {
                Err("that input is not open: choose one in Audio Settings".into())
            }
            [one] => Ok([*one, *one]),
            [l, r, ..] => Ok([*l, *r]),
        }
    }

    /// Something to record on, with room for a lap of `len` beats if that is
    /// known.
    fn tape_for(&mut self, track: TrackId, len: f64) -> Take {
        let take = self.mint_take();
        let t = self.history.document().track(track);
        if t.is_some_and(|t| t.kind == TrackKind::Midi) {
            let reel = Reel::Notes(NoteTape::new());
            return Take { take, reel };
        }
        let channels = self.record.sockets_for(track).len().clamp(1, 2);
        let tape = match self.looping.spare[channels - 1].take() {
            Some(tape) => tape,
            None => Tape::new(channels, self.seconds(READY)),
        };
        // The slowest the song gets, and something over.
        let slowest = self.history.document().tempo.segments().iter();
        let bpm = slowest.map(|s| s.bpm).fold(f64::INFINITY, f64::min);
        tape.extend(self.seconds(len * 60.0 / bpm.clamp(1.0, 1000.0) + 1.0));
        let reel = Reel::Audio(tape);
        Take { take, reel }
    }

    fn seconds(&self, seconds: f64) -> usize {
        (seconds * f64::from(self.cfg.sample_rate)) as usize
    }

    /// Have tape ready, and keep ahead of what is being recorded.
    fn stock(&mut self) {
        let wanted = self.history.document().tracks.iter();
        let audio = wanted.filter(|t| t.kind == TrackKind::Audio);
        let channels: HashSet<usize> = audio
            .map(|t| self.record.inputs_for(t.id).len().clamp(1, 2))
            .collect();
        let frames = self.seconds(READY);
        for c in channels {
            let spare = &mut self.looping.spare[c - 1];
            spare.get_or_insert_with(|| Tape::new(c, frames));
        }
        for m in &self.looping.making {
            if let Reel::Audio(tape) = &m.reel {
                if !m.dub && tape.ready() < tape.written() + frames {
                    tape.extend(tape.written() + frames);
                }
            }
        }
    }

    // --- what comes back ----------------------------------------------------

    /// Take in what the looper has done: the recordings that are whole go into
    /// the document. Part of [`Session::poll`].
    pub(super) fn tend_loops(&mut self) -> Vec<Event> {
        if !self.looping.awake {
            return Vec::new();
        }
        if self.looping.park.landed() {
            self.publish();
        }
        self.stock();
        self.draw_takes();
        let mut out = std::mem::take(&mut self.looping.untold);
        self.looping.take_in();
        for ev in std::mem::take(&mut self.looping.heard) {
            let track = TrackId(ev.node.0);
            match ev.what {
                What::Started { .. } => {
                    self.looping.going.insert(track, LoopId(ev.id));
                }
                What::Stopped { .. } => {
                    self.looping.going.remove(&track);
                }
                What::Closed { tempo, .. } => {
                    let made = self.looping.making.iter_mut();
                    for m in made.filter(|m| m.id.get() == ev.id && !m.dub) {
                        m.tempo = tempo;
                    }
                }
                What::Lost { take } => self.looping.making.retain(|m| m.take != take),
                What::Recorded(rec) => {
                    let made = self.looping.making.iter();
                    if let Some(i) = made.map(|m| m.take).position(|t| t == rec.take) {
                        let m = self.looping.making.remove(i);
                        out.extend(self.file_loop(m, rec));
                    }
                }
                What::Song(_) | What::Recording { .. } | What::Muted(_) => {}
            }
        }
        // One the engine has let go of without a word is not being made: tape
        // for an overdub that was never begun.
        self.looping.making.retain(|m| match &m.reel {
            Reel::Audio(tape) => Arc::strong_count(tape) > 1,
            Reel::Notes(tape) => Arc::strong_count(tape) > 1,
        });
        out
    }

    /// A recording is whole: into the document with it.
    fn file_loop(&mut self, m: Making, rec: Recorded) -> Vec<Event> {
        let rate = self.cfg.sample_rate;
        let len = MusicalTime::from_beats(rec.len);
        self.ids.observe(self.history.document());
        let material = match &m.reel {
            Reel::Audio(tape) => {
                let audio = tape.read(rec.offset as usize, rec.frames as usize);
                self.sources.add_take(rec.take, Source::new(audio));
                let seconds = rec.frames as f64 / f64::from(rate);
                Material::Audio {
                    source: AudioSource::Take(rec.take),
                    offset_samples: 0,
                    bpm: m.tempo.unwrap_or(rec.len * 60.0 / seconds),
                }
            }
            Reel::Notes(tape) => Material::Notes(self.notes_on(tape, len)),
        };
        let empty = matches!(&material, Material::Notes(n) if n.is_empty());
        let mut layer = Layer::new(len, material);
        let doc = self.history.document();
        let (track, id) = (m.track, m.id);
        let Some(t) = doc.track(track) else {
            return Vec::new();
        };
        let mut cmds: Vec<Command> = Vec::new();
        let place = match t.loop_by(id) {
            Some(_) if empty => return Vec::new(),
            Some(under) => {
                layer.left = rec.left;
                let at = under.kept().len();
                let layer = Box::new(layer);
                cmds.push(LoopCommand::AddLayer { track, id, layer }.into());
                (id, at)
            }
            // The first of it; or on top of one that has been undone, in which
            // case it is a loop of its own now.
            None if m.dub && empty => return Vec::new(),
            None => {
                let free = |s: &usize| t.loop_in(*s).is_none();
                let Some(slot) = Some(m.slot).filter(free).or((0..SLOTS).find(free)) else {
                    return Vec::new();
                };
                if let Some(bpm) = m.tempo {
                    let at = MusicalTime::ZERO;
                    cmds.push(TempoCommand::SetSegment { at, bpm }.into());
                    let bars = len.beats() / doc.tempo.beats_per_bar(0.0);
                    self.looping.news = Some(format!(
                        "Tempo set to {bpm:.1} by a loop of {bars:.0} bar{}",
                        if bars > 1.5 { "s" } else { "" }
                    ));
                }
                let item = Box::new(Loop::new(id, slot, layer));
                cmds.push(LoopCommand::Put { track, item }.into());
                (id, 0)
            }
        };
        self.looping.park.filed(place.0, place.1, rec.take);
        let events = self.history.edit_all(cmds);
        self.after(events)
    }

    /// What was played, as notes of a layer `len` long.
    fn notes_on(&mut self, tape: &NoteTape, len: MusicalTime) -> Vec<Note> {
        let mut down: BTreeMap<(u8, u8), (f64, f32)> = BTreeMap::new();
        let mut out = Vec::new();
        let mut note = |(channel, pitch): (u8, u8), at: f64, velocity: f32, until: f64| {
            let start = MusicalTime::from_beats(at.rem_euclid(len.beats()));
            let start = if start >= len {
                MusicalTime::ZERO
            } else {
                start
            };
            let long = MusicalTime::from_beats((until - at).min(len.beats()));
            let long = long.max(MusicalTime(1));
            let mut n = Note::plain(self.ids.note(), pitch, start, long, velocity);
            n.expression.channel = channel;
            out.push(n);
        };
        for (at, ev) in tape.events() {
            match ev {
                NoteEvent::On {
                    pitch, velocity, channel, ..
                } => {
                    down.insert((channel, pitch), (at, velocity));
                }
                NoteEvent::Off { pitch, channel, .. } => {
                    let key = (channel, pitch);
                    if let Some((on, velocity)) = down.remove(&key) {
                        note(key, on, velocity, at);
                    }
                }
                _ => {}
            }
        }
        for (key, (on, velocity)) in down {
            note(key, on, velocity, on + len.beats());
        }
        out.sort_by_key(|n| (n.start, n.pitch));
        out
    }

    /// Every loop worked out for the program about to be made.
    pub(super) fn prepare_loops(&mut self) {
        let rate = self.cfg.sample_rate as u32;
        let doc = self.history.document();
        self.looping.park.prepare(doc, &self.sources, rate);
    }

    /// Tell the engine of recordings that were taken back before it heard that
    /// they had been filed: it is still playing them off the tape.
    pub(super) fn forget_loops(&mut self) {
        if !self.looping.awake {
            return;
        }
        let doc = self.history.document();
        let kept =
            |id: LoopId, i: usize| doc.find_loop(id).is_some_and(|(_, l)| i < l.kept().len());
        let mut gone = Vec::new();
        for (id, i, take) in self.looping.park.recordings() {
            match kept(id, i) {
                true => drop(self.looping.forgotten.remove(&take)),
                false if self.looping.forgotten.insert(take) => gone.push(take),
                false => {}
            }
        }
        if let Some(handle) = &mut self.looping.handle {
            for take in gone {
                let _ = handle.forget(take);
            }
        }
    }

    // --- changing a loop ----------------------------------------------------

    fn tweak(&mut self, track: TrackId, slot: usize, how: Tweak) -> Result<Vec<Event>, String> {
        let now = self.loop_now(track);
        let making = matches!(
            now.state,
            DeckState::Dubbing | DeckState::Recording | DeckState::Waiting
        );
        if making && now.slot == Some(slot) && matches!(how, Tweak::StepBack | Tweak::Clear) {
            self.ask(|h| h.discard(NodeId(track.get())));
            if how == Tweak::StepBack || now.state != DeckState::Dubbing {
                return Ok(Vec::new());
            }
        }
        let t = self.loop_track(track)?;
        let item = t.loop_in(slot).ok_or("there is no loop in that slot")?;
        if how == Tweak::Clear {
            let id = item.id;
            return Ok(self.edit(LoopCommand::Remove { track, id }));
        }
        let mut item = Box::new(item.clone());
        let (did, why) = match how {
            Tweak::StepBack => (item.step_back(), "that is the only layer"),
            Tweak::StepForward => (item.step_forward(), "no layer has been taken back"),
            Tweak::HalfLength => {
                item.len = MusicalTime(item.len.0 / 2);
                (true, "")
            }
            Tweak::DoubleLength => {
                item.len = item.len * 2;
                (true, "")
            }
            Tweak::HalfSpeed => (item.faster(0.5), "it is as slow as it goes"),
            Tweak::DoubleSpeed => (item.faster(2.0), "it is as fast as it goes"),
            Tweak::Reverse => {
                item.reverse();
                (true, "")
            }
            Tweak::Clear => (false, ""),
        };
        match did {
            true => Ok(self.edit(LoopCommand::Put { track, item })),
            false => Err(why.into()),
        }
    }

    // --- when the engine is taken away --------------------------------------

    /// Stop the loops and file what was being recorded, here and now. Only
    /// where nobody else is playing this engine: it is played to its end on
    /// this thread, into nothing.
    ///
    /// Returns what it did to the document; and leaves what was going in
    /// `going`, for [`Session::resume_loops`].
    pub(super) fn settle_loops(&mut self) -> (Vec<Event>, BTreeMap<TrackId, LoopId>) {
        let mut events = self.tend_loops();
        let going = self.looping.going.clone();
        if !self.loops_running() && self.looping.making.is_empty() {
            return (events, going);
        }
        let halted = self.looping.handle.as_mut().is_some_and(LoopHandle::halt);
        if halted {
            let n = self.cfg.max_block.min(512);
            let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
            let nothing = vec![0.0; n * 2];
            let mut engine = self.cell.take();
            engine.drain_control();
            // The tail of a recording, and what was still on its way in.
            for _ in 0..self.seconds(0.6).div_ceil(n) {
                engine.write_input(&nothing, 2);
                engine.render(&mut l, &mut r);
            }
        }
        events.extend(self.tend_loops());
        self.looping.making.clear();
        self.looping.going.clear();
        (events, going)
    }

    /// The soundcard is gone, and nobody is playing the engine any more: stop
    /// here, and keep what was being recorded.
    pub(super) fn loops_fall_silent(&mut self) {
        if self.looping.awake {
            let (events, _) = self.settle_loops();
            self.looping.untold.extend(events);
        }
    }

    /// The looper of an engine that has just been put in.
    pub(super) fn rewire_loops(&mut self, handle: Option<LoopHandle>) {
        self.looping.handle = handle;
        self.set_up_looper();
    }

    pub(super) fn resume_loops(&mut self, going: BTreeMap<TrackId, LoopId>) {
        for (track, id) in going {
            self.ask(|h| h.launch(NodeId(track.get()), id.get(), When::Now));
        }
    }

    /// Another project: nothing of the old one's goes on.
    pub(super) fn reset_loops(&mut self) {
        if self.looping.awake {
            self.ask(LoopHandle::halt);
        }
        let was = std::mem::take(&mut self.looping);
        self.looping = Looping {
            handle: was.handle,
            awake: was.awake,
            spare: was.spare,
            ..Looping::default()
        };
    }
}
