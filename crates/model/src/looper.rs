//! **Loops** — what a track can play round and round, beside its timeline.
//!
//! A track has a row of slots and a slot holds one [`Loop`]: a length, and the
//! layers that were recorded on top of each other. Which loop is *going* is not
//! here: like the playhead, that is a thing of the moment and not of the piece.
//! The timeline knows nothing of any of this, and a bounce has none of it.
//!
//! # Nothing is thrown away
//!
//! Half as long, backwards, at half speed, a layer taken back: each is written
//! beside the material and worked out when it is played, so each can be put
//! back as it was. What was taken back ([`Loop::undone`]) goes when something
//! new is recorded on top, as a redo does.
//!
//! # Two events
//!
//! Whatever a command does to a loop, the event is the loop as it is now. A
//! loop is a few layers, and one that says everything cannot leave a client
//! with a copy that is nearly right.

use serde::{Deserialize, Serialize};

use applause_time::MusicalTime;

use crate::clip::AudioSource;
use crate::command::Commands;
use crate::document::{reject, Document, Event};
use crate::ids::{LoopId, TrackId};
use crate::note::Note;
use crate::track::{Track, TrackKind};

/// Slots a track can have.
pub const SLOTS: usize = 64;

/// The shortest a loop can be: what the engine can go round.
pub const SHORTEST: MusicalTime = MusicalTime::note(64);

/// One loop.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Loop {
    pub id: LoopId,
    /// Which of the track's slots it is in, from 0. The same slot on every
    /// track is a scene.
    pub slot: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// How long once round is.
    pub len: MusicalTime,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub gain_db: f32,
    /// The oldest first.
    pub layers: Vec<Layer>,
    /// How many of the last layers have been taken back.
    #[serde(default, skip_serializing_if = "is_none")]
    pub undone: usize,
}

/// One layer. Shorter than its loop it goes round inside it; longer, it is cut
/// off where the loop ends.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layer {
    /// How long it is now, whatever `speed` has made of it.
    pub len: MusicalTime,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub gain_db: f32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub muted: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reversed: bool,
    /// Against how it was made: 0.5 is half as fast, and twice as long. Audio
    /// is an octave down with it, as on a tape.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub speed: f64,
    /// What recording this one left of the layers beneath it, 0 to 1.
    #[serde(default = "full", skip_serializing_if = "is_full")]
    pub left: f32,
    pub material: Material,
}

/// What a layer is made of.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Material {
    Audio {
        source: AudioSource,
        /// Where in the source it starts, in samples, as a clip has it.
        #[serde(default, skip_serializing_if = "no_samples")]
        offset_samples: u64,
        /// The tempo it was played at. With the length that says how much of
        /// the source it is; and in a song of another tempo it is stretched.
        bpm: f64,
    },
    /// Notes, from the top of the layer, as they were played: at `speed` 1
    /// and forwards.
    Notes(Vec<Note>),
}

fn one() -> f64 {
    1.0
}
fn full() -> f32 {
    1.0
}
fn is_one(v: &f64) -> bool {
    *v == 1.0
}
fn is_full(v: &f32) -> bool {
    *v == 1.0
}
fn is_zero(v: &f32) -> bool {
    *v == 0.0
}
fn is_none(v: &usize) -> bool {
    *v == 0
}
fn no_samples(v: &u64) -> bool {
    *v == 0
}

impl Layer {
    pub fn new(len: MusicalTime, material: Material) -> Self {
        Self {
            len,
            gain_db: 0.0,
            muted: false,
            reversed: false,
            speed: 1.0,
            left: 1.0,
            material,
        }
    }

    pub fn is_audio(&self) -> bool {
        matches!(self.material, Material::Audio { .. })
    }

    pub fn source(&self) -> Option<&AudioSource> {
        match &self.material {
            Material::Audio { source, .. } => Some(source),
            Material::Notes(_) => None,
        }
    }

    pub fn source_mut(&mut self) -> Option<&mut AudioSource> {
        match &mut self.material {
            Material::Audio { source, .. } => Some(source),
            Material::Notes(_) => None,
        }
    }

    /// How long the material itself is, in beats.
    pub fn made_len(&self) -> f64 {
        self.len.beats() * self.speed
    }

    /// Its notes as they are heard: at its speed, and the way round it goes. A
    /// note that goes on past the end goes on round to the beginning.
    pub fn notes(&self) -> Vec<Note> {
        let Material::Notes(notes) = &self.material else {
            return Vec::new();
        };
        if self.speed == 1.0 && !self.reversed {
            return notes.clone();
        }
        let scaled = |t: MusicalTime| MusicalTime((t.0 as f64 / self.speed).round() as i64);
        let mut out: Vec<Note> = notes
            .iter()
            .map(|n| {
                let mut n = n.clone();
                (n.start, n.len) = (scaled(n.start), scaled(n.len).max(MusicalTime(1)));
                if self.reversed {
                    let end = self.len.0 - n.start.0 - n.len.0;
                    n.start = MusicalTime(end.rem_euclid(self.len.0.max(1)));
                }
                n
            })
            .collect();
        out.sort_by_key(|n| (n.start, n.pitch));
        out
    }

    fn check(&self) -> Result<(), String> {
        if self.len < SHORTEST {
            return Err(format!("a layer of {} is too short", self.len));
        }
        if !(self.speed.is_finite() && (1.0 / 64.0..=64.0).contains(&self.speed)) {
            return Err(format!("{} is not a speed", self.speed));
        }
        match &self.material {
            Material::Audio { bpm, .. } if !(bpm.is_finite() && *bpm > 0.0) => {
                Err(format!("{bpm} is not a tempo"))
            }
            _ => Ok(()),
        }
    }
}

impl Loop {
    pub fn new(id: LoopId, slot: usize, layer: Layer) -> Self {
        Self {
            id,
            slot,
            name: None,
            len: layer.len,
            gain_db: 0.0,
            layers: vec![layer],
            undone: 0,
        }
    }

    /// What it is called.
    pub fn label(&self) -> String {
        let number = || format!("Loop {}", self.slot + 1);
        self.name.clone().unwrap_or_else(number)
    }

    /// The layers there are, without those taken back.
    pub fn kept(&self) -> &[Layer] {
        &self.layers[..self.layers.len().saturating_sub(self.undone)]
    }

    /// The layers that are heard, by their place, each with what it is
    /// multiplied by: its own level, and what was left of it by those recorded
    /// on top.
    pub fn heard(&self) -> Vec<(usize, f32)> {
        let mut left = 1.0;
        let mut out = Vec::new();
        for (i, layer) in self.kept().iter().enumerate().rev() {
            if !layer.muted {
                out.push((i, left * 10f32.powf(layer.gain_db / 20.0)));
            }
            left *= layer.left.clamp(0.0, 1.0);
        }
        out.reverse();
        out
    }

    /// Whether it has been recorded (or could be) from an input rather than
    /// from keys.
    pub fn is_audio(&self) -> bool {
        self.layers.iter().any(Layer::is_audio)
    }

    /// Put a layer on top, for good or until it is taken back.
    pub fn push(&mut self, layer: Layer) {
        self.layers.truncate(self.kept().len());
        self.undone = 0;
        self.layers.push(layer);
    }

    /// Take the last layer back, or put back the last that was. `false` if
    /// there is none. The first layer stays: without it there is no loop.
    pub fn step_back(&mut self) -> bool {
        let can = self.kept().len() > 1;
        self.undone += usize::from(can);
        can
    }

    pub fn step_forward(&mut self) -> bool {
        let can = self.undone > 0;
        self.undone -= usize::from(can);
        can
    }

    /// Everything twice as fast, or half, or any other number of times.
    pub fn faster(&mut self, by: f64) -> bool {
        let scaled = |t: MusicalTime| MusicalTime((t.0 as f64 / by).round() as i64);
        let was = self.clone();
        self.len = scaled(self.len);
        for layer in &mut self.layers {
            layer.len = scaled(layer.len);
            layer.speed *= by;
        }
        let fits = self.check().is_ok();
        if !fits {
            *self = was;
        }
        fits
    }

    pub fn reverse(&mut self) {
        for layer in &mut self.layers {
            layer.reversed = !layer.reversed;
        }
    }

    pub(crate) fn check(&self) -> Result<(), String> {
        if self.slot >= SLOTS {
            return Err(format!("there is no slot {}", self.slot + 1));
        }
        if self.len < SHORTEST {
            return Err(format!("a loop of {} is too short", self.len));
        }
        if self.kept().is_empty() {
            return Err("a loop with nothing in it".into());
        }
        self.layers.iter().try_for_each(Layer::check)
    }
}

/// Where a loop starts, stops and closes.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum LaunchOn {
    #[default]
    Bar,
    Beat,
    Now,
}

/// How a project's looper is set up: part of its
/// [`SessionPrefs`](crate::prefs::SessionPrefs), so saved and never undone.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct LooperPrefs {
    pub launch: LaunchOn,
    /// Bars to record before a loop closes by itself; 0 for when it is told to.
    pub bars: u32,
    /// Record on top as soon as a loop has closed.
    pub then_overdub: bool,
    /// Go on when the transport is stopped.
    pub run_on: bool,
    /// What is left of the older layers after a lap recorded over them, 0 to 1.
    pub feedback: f32,
    /// The grid played notes are moved to, if they are.
    pub quantize: Option<MusicalTime>,
    /// Hear the input through the track while it is recorded.
    pub monitor: bool,
    /// Beats "fade out" takes.
    pub fade_beats: u32,
}

impl Default for LooperPrefs {
    fn default() -> Self {
        Self {
            launch: LaunchOn::Bar,
            bars: 0,
            then_overdub: false,
            run_on: false,
            feedback: 1.0,
            quantize: None,
            monitor: false,
            fade_beats: 8,
        }
    }
}

impl LooperPrefs {
    pub(crate) fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub(crate) fn sane(mut self) -> Self {
        self.bars = self.bars.min(64);
        self.feedback = match self.feedback.is_finite() {
            true => self.feedback.clamp(0.0, 1.0),
            false => 1.0,
        };
        self.quantize = self.quantize.filter(|q| *q > MusicalTime::ZERO);
        self.fade_beats = self.fade_beats.clamp(1, 64);
        self
    }
}

/// Edits to loops.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize, Commands)]
#[commands(domain = "looper", category = Clip)]
pub enum LoopCommand {
    /// Put a loop in its slot, or a changed one in place of itself.
    #[cmd(title = "Put a Loop in a Slot")]
    Put { track: TrackId, item: Box<Loop> },
    #[cmd(title = "Delete Loop")]
    Remove { track: TrackId, id: LoopId },
    /// To another slot, and another track if it is another.
    #[cmd(title = "Move Loop")]
    Move {
        track: TrackId,
        id: LoopId,
        to: TrackId,
        slot: usize,
    },
    /// Put a layer on top of a loop, in place of those taken back.
    #[cmd(title = "Add a Layer to a Loop")]
    AddLayer {
        track: TrackId,
        id: LoopId,
        layer: Box<Layer>,
    },
    #[cmd(title = "Set Loop Level")]
    SetGain {
        track: TrackId,
        id: LoopId,
        #[param(min = -60.0, max = 24.0)]
        db: f32,
    },
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum LoopEvent {
    /// The loop as it is now, new or not.
    Put {
        track: TrackId,
        item: Box<Loop>,
    },
    Removed {
        track: TrackId,
        id: LoopId,
    },
}

impl Track {
    pub fn loop_in(&self, slot: usize) -> Option<&Loop> {
        self.loops.iter().find(|l| l.slot == slot)
    }

    pub fn loop_by(&self, id: LoopId) -> Option<&Loop> {
        self.loops.iter().find(|l| l.id == id)
    }

    /// In slot order, so that two documents with the same loops are the same.
    fn put_loop(&mut self, item: Loop) {
        self.loops.retain(|l| l.id != item.id);
        let at = self.loops.partition_point(|l| l.slot < item.slot);
        self.loops.insert(at, item);
    }
}

impl Document {
    /// A loop, and the track it is on.
    pub fn find_loop(&self, id: LoopId) -> Option<(&Track, &Loop)> {
        self.tracks
            .iter()
            .find_map(|t| t.loop_by(id).map(|l| (t, l)))
    }

    fn room_for(&self, track: TrackId, item: &Loop) -> Result<(), String> {
        item.check()?;
        let Some(t) = self.track(track) else {
            return Err(format!("no such track {track}"));
        };
        if t.kind == TrackKind::Bus {
            return Err(format!("{} is a bus, and has no loops of its own", t.name));
        }
        let taken = |l: &Loop| l.slot == item.slot && l.id != item.id;
        if t.loops.iter().any(taken) {
            return Err(format!("slot {} of {} is taken", item.slot + 1, t.name));
        }
        Ok(())
    }

    pub(crate) fn apply_loop(&mut self, cmd: LoopCommand) -> Vec<Event> {
        use LoopCommand as C;
        let find = |track: TrackId, id: LoopId| {
            let found = self.track(track).and_then(|t| t.loop_by(id)).cloned();
            found.ok_or_else(|| format!("no such loop {id} on track {track}"))
        };
        let (from, track, item) = match cmd {
            C::Put { track, item } => {
                if self.find_loop(item.id).is_some_and(|(t, _)| t.id != track) {
                    return reject(format!("loop {} is on another track", item.id));
                }
                (None, track, Ok(*item))
            }
            C::Remove { track, id } => {
                return match find(track, id) {
                    Ok(_) => self.did(LoopEvent::Removed { track, id }),
                    Err(reason) => reject(reason),
                };
            }
            C::Move {
                track,
                id,
                to,
                slot,
            } => {
                let item = find(track, id).map(|l| Loop { slot, ..l });
                ((track != to).then_some(track), to, item)
            }
            C::AddLayer { track, id, layer } => {
                let item = find(track, id).map(|mut l| {
                    l.push(*layer);
                    l
                });
                (None, track, item)
            }
            C::SetGain { track, id, db } => {
                let gain_db = db.clamp(-60.0, 24.0);
                let item = find(track, id).map(|l| Loop { gain_db, ..l });
                (None, track, item)
            }
        };
        match item.and_then(|item| self.room_for(track, &item).map(|()| item)) {
            Ok(item) => {
                let mut events = Vec::new();
                if let Some(track) = from {
                    events.extend(self.did(LoopEvent::Removed { track, id: item.id }));
                }
                let item = Box::new(item);
                events.extend(self.did(LoopEvent::Put { track, item }));
                events
            }
            Err(reason) => reject(reason),
        }
    }

    fn did(&mut self, ev: LoopEvent) -> Vec<Event> {
        self.fold_loop(&ev);
        vec![ev.into()]
    }

    pub(crate) fn fold_loop(&mut self, ev: &LoopEvent) {
        match ev {
            LoopEvent::Put { track, item } => {
                if let Some(t) = self.track_mut(*track) {
                    t.put_loop((**item).clone());
                }
            }
            LoopEvent::Removed { track, id } => {
                if let Some(t) = self.track_mut(*track) {
                    t.loops.retain(|l| l.id != *id);
                }
            }
        }
    }
}

/// Make a track's loops those of `nt`. What is gone goes first, so that a slot
/// is free before another loop moves into it.
pub(crate) fn diff_loops(events: &mut Vec<Event>, work: &mut Document, nt: &Track) {
    let track = nt.id;
    let Some(had) = work.track(track).map(|t| t.loops.clone()) else {
        return;
    };
    for old in &had {
        if nt.loop_by(old.id).is_none_or(|new| new.slot != old.slot) {
            let id = old.id;
            crate::diff::emit(events, work, LoopEvent::Removed { track, id }.into());
        }
    }
    for new in &nt.loops {
        if !had.contains(new) {
            let item = Box::new(new.clone());
            crate::diff::emit(events, work, LoopEvent::Put { track, item }.into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::NoteId;
    use crate::track::TrackCommand;

    const B: MusicalTime = MusicalTime::BEAT;

    fn note(id: u64, pitch: u8, start: MusicalTime, len: MusicalTime) -> Note {
        Note::plain(NoteId(id), pitch, start, len, 0.8)
    }

    fn layer(beats: i64) -> Layer {
        Layer::new(B * beats, Material::Notes(vec![note(1, 60, B, B)]))
    }

    fn doc() -> Document {
        let mut d = Document::default();
        for (id, kind) in [(1, TrackKind::Midi), (2, TrackKind::Audio)] {
            let name = format!("t{id}");
            let id = TrackId(id);
            d.apply(TrackCommand::Add { id, kind, name });
        }
        d
    }

    fn put(d: &mut Document, track: u64, item: Loop) -> Vec<Event> {
        let (track, item) = (TrackId(track), Box::new(item));
        d.apply(LoopCommand::Put { track, item })
    }

    #[test]
    fn a_slot_holds_one_loop() {
        let mut d = doc();
        put(&mut d, 1, Loop::new(LoopId(5), 2, layer(4)));
        let evs = put(&mut d, 1, Loop::new(LoopId(6), 2, layer(4)));
        assert!(evs[0].is_rejection());
        // The same slot of another track is the same scene.
        let evs = put(&mut d, 2, Loop::new(LoopId(6), 2, layer(4)));
        assert!(!evs[0].is_rejection());
        // And one loop is in one place.
        assert!(put(&mut d, 1, Loop::new(LoopId(6), 3, layer(4)))[0].is_rejection());
    }

    #[test]
    fn a_loop_goes_to_another_track_and_to_no_bus() {
        let mut d = doc();
        put(&mut d, 1, Loop::new(LoopId(5), 0, layer(4)));
        let (track, id) = (TrackId(1), LoopId(5));
        let to = TrackId(2);
        d.apply(LoopCommand::Move {
            track,
            id,
            to,
            slot: 7,
        });
        assert!(d.track(track).unwrap().loops.is_empty());
        assert_eq!(d.track(to).unwrap().loop_in(7).unwrap().id, id);
        d.apply(TrackCommand::Add {
            id: TrackId(3),
            kind: TrackKind::Bus,
            name: "verb".into(),
        });
        let evs = d.apply(LoopCommand::Move {
            track: to,
            id,
            to: TrackId(3),
            slot: 0,
        });
        assert!(evs[0].is_rejection());
        assert!(d.find_loop(id).is_some(), "and is where it was");
    }

    #[test]
    fn what_was_taken_back_goes_when_something_new_is_put_on() {
        let mut l = Loop::new(LoopId(5), 0, layer(4));
        l.push(layer(8));
        l.push(layer(16));
        assert!(l.step_back() && l.step_back() && !l.step_back());
        assert_eq!(l.kept().len(), 1);
        assert!(l.step_forward());
        assert_eq!(l.kept().last().unwrap().len, B * 8);
        l.push(layer(2));
        assert_eq!(
            l.layers.iter().map(|l| l.len).collect::<Vec<_>>(),
            [B * 4, B * 8, B * 2]
        );
        assert!(!l.step_forward());
    }

    #[test]
    fn what_a_recording_took_from_the_others_comes_back_when_it_is_taken_back() {
        let mut l = Loop::new(LoopId(5), 0, layer(4));
        l.push(Layer {
            left: 0.5,
            ..layer(4)
        });
        l.push(Layer {
            left: 0.5,
            ..layer(4)
        });
        let levels = |l: &Loop| l.heard().iter().map(|h| h.1).collect::<Vec<_>>();
        assert_eq!(levels(&l), [0.25, 0.5, 1.0]);
        l.step_back();
        assert_eq!(levels(&l), [0.5, 1.0]);
        // Muted, it still did what it did.
        l.layers[1].muted = true;
        assert_eq!(levels(&l), [0.5]);
    }

    #[test]
    fn half_speed_and_backwards_come_undone_exactly() {
        let first = Loop::new(LoopId(5), 0, layer(4));
        let mut l = first.clone();
        assert!(l.faster(0.5));
        assert_eq!((l.len, l.layers[0].len), (B * 8, B * 8));
        let n = &l.layers[0].notes()[0];
        assert_eq!((n.start, n.len), (B * 2, B * 2));
        l.reverse();
        let n = &l.layers[0].notes()[0];
        assert_eq!((n.start, n.len), (B * 4, B * 2));
        l.reverse();
        assert!(l.faster(2.0));
        assert_eq!(l, first);
        // It stops where there would be nothing left of it.
        for _ in 0..20 {
            l.faster(2.0);
        }
        assert!(l.check().is_ok());
    }

    #[test]
    fn a_loop_of_nothing_is_refused() {
        let mut d = doc();
        let mut bad = Loop::new(LoopId(5), 0, layer(4));
        bad.layers.clear();
        assert!(put(&mut d, 1, bad)[0].is_rejection());
        assert!(put(&mut d, 1, Loop::new(LoopId(5), SLOTS, layer(4)))[0].is_rejection());
        let len = MusicalTime(3);
        let item = Loop::new(LoopId(5), 0, Layer { len, ..layer(4) });
        assert!(put(&mut d, 1, item)[0].is_rejection());
        assert!(d.tracks[0].loops.is_empty());
    }

    #[test]
    fn a_loop_is_saved_without_what_it_does_not_have() {
        let l = Loop::new(LoopId(5), 1, layer(4));
        let text = serde_json::to_string(&l).unwrap();
        assert!(!text.contains("gain") && !text.contains("speed") && !text.contains("undone"));
        assert_eq!(serde_json::from_str::<Loop>(&text).unwrap(), l);
        // And a track without loops does not say so.
        let t = serde_json::to_string(&doc().tracks[0]).unwrap();
        assert!(!t.contains("loops"), "{t}");
    }
}
