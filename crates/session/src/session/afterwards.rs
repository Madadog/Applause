//! **What was played before Record was pressed**, put on the timeline
//! afterwards.
//!
//! The engine keeps the last while of every input and of the keyboard in a
//! [`Memory`]; here is who gives it one, and what is made of it when somebody
//! says "keep that" ([`Session::capture_played`]).
//!
//! # Where it lands
//!
//! Played while the song was rolling, it was played *to* the song, and it goes
//! where the song was: the same place a take recorded then would have gone, to
//! the sample, recording delay and all. Played with the song standing still it
//! belongs nowhere in particular, and goes where the playhead is, from the
//! first sound.
//!
//! # Onto which tracks
//!
//! Sound goes onto the armed audio tracks, each from its own input; with none
//! armed, onto every audio track that has been given an input of its own. A
//! track need not have been armed while it was played: every input is
//! remembered, so arming afterwards is soon enough. Notes go to the track the
//! keyboard plays.

use std::sync::Arc;

use applause_engine::memory::Memory;
use applause_engine::{FinishedMidi, NodeId, Source, TakeId};
use applause_model::clip::{AudioSource, ClipCommand};
use applause_model::ids::TrackId;
use applause_model::takes::TakeCommand;
use applause_model::track::TrackKind;
use applause_model::{Command, Event};
use applause_time::MusicalTime;

use super::{Kind, Placed, Session};

/// The most sound a memory may hold, in bytes: past this it is made shorter
/// rather than bigger, and [`Session::memory_seconds`] says by how much.
pub const MEMORY_BUDGET: usize = 192 << 20;

/// Quieter than this at its loudest, a stretch is taken for nobody playing.
const SILENCE: f32 = 0.003;

/// Bytes of sound a memory of `seconds` of `channels` inputs holds.
pub fn memory_bytes(channels: usize, seconds: f32, rate: f32) -> usize {
    Memory::bytes(channels, seconds, rate)
}

/// What the session knows of its memory.
#[derive(Default)]
pub(super) struct Afterwards {
    /// How long somebody asked it to be, in seconds. None is none.
    wanted: f32,
    memory: Option<Arc<Memory>>,
    /// Whether the engine has it: a new engine has none.
    installed: bool,
    /// Everything before this frame of the memory is on the timeline already.
    taken: u64,
}

/// What [`Session::capture_played`] made.
#[derive(Clone, Debug, PartialEq)]
pub struct Captured {
    /// The audio tracks given a clip.
    pub tracks: Vec<TrackId>,
    /// The track given notes, and how many.
    pub notes: Option<(TrackId, usize)>,
    pub seconds: f64,
    /// Whether it was played to the song rolling, and so put where the song
    /// was; otherwise at the playhead.
    pub along: bool,
    /// Where it begins.
    pub at: MusicalTime,
}

impl Session {
    /// Keep the last `seconds` of what comes in, for
    /// [`capture_played`](Self::capture_played) and for anything that looks at
    /// an input. Nothing is kept until somebody asks, and nothing with no
    /// device open.
    pub fn set_memory_seconds(&mut self, seconds: f32) {
        let seconds = if seconds.is_finite() { seconds.clamp(0.0, 1_800.0) } else { 0.0 };
        if self.afterwards.wanted != seconds {
            self.afterwards.wanted = seconds;
            self.tend_memory();
        }
    }

    /// How long a memory was asked for, and how long the one there is, which
    /// is shorter where a wide interface would have needed too much room.
    pub fn memory_seconds(&self) -> (f32, f32) {
        let got = self.afterwards.memory.as_ref();
        (
            self.afterwards.wanted,
            got.map_or(0.0, |m| m.frames() as f32 / m.rate().max(1) as f32),
        )
    }

    /// The last `n` frames that came in on `channel` of the device, oldest
    /// first, appended to `out`. Nothing with no memory.
    pub fn latest_input(&self, channel: usize, n: usize, out: &mut Vec<f32>) {
        if let Some(memory) = &self.afterwards.memory {
            memory.latest(channel, n, out);
        }
    }

    /// Give the engine the memory the device calls for, if it has not got it.
    /// Once a frame: what it depends on changes with the device, with the
    /// engine and with the project in front.
    pub(super) fn tend_memory(&mut self) {
        let want = match (&self.device, self.afterwards.wanted > 0.0) {
            (Some(_), true) => {
                let (channels, rate) = (self.cfg.max_in_channels, self.cfg.sample_rate);
                let most = MEMORY_BUDGET as f32 / (channels.max(1) as f32 * rate.max(1.0) * 4.0);
                Some((channels, self.afterwards.wanted.min(most), rate))
            }
            _ => None,
        };
        let fits = |m: &Arc<Memory>, (channels, seconds, rate): (usize, f32, f32)| {
            let like = Memory::new(0, seconds, rate);
            m.channels() == channels && m.rate() == like.rate() && m.frames() == like.frames()
        };
        let same = match (&self.afterwards.memory, want) {
            (None, None) => true,
            (Some(m), Some(want)) => fits(m, want),
            _ => false,
        };
        if same && (self.afterwards.installed || want.is_none()) {
            return;
        }
        if !same {
            self.afterwards.memory =
                want.map(|(channels, seconds, rate)| Arc::new(Memory::new(channels, seconds, rate)));
            self.afterwards.taken = 0;
        }
        // The old one is let go of here, not in a callback.
        let old = self.cell.take().set_memory(self.afterwards.memory.clone());
        drop(old);
        self.afterwards.installed = true;
    }

    /// A new engine remembers nothing.
    pub(super) fn forget_memory(&mut self) {
        self.afterwards.installed = false;
    }

    /// What is on the timeline need not be put there again.
    pub(super) fn memory_is_filed(&mut self) {
        if let Some(memory) = &self.afterwards.memory {
            self.afterwards.taken = memory.now();
        }
    }

    /// Put what was just played on the timeline — see the module. With
    /// `last`, the last so many seconds whatever the song was doing, at the
    /// playhead.
    pub fn capture_played(&mut self, last: Option<f64>) -> Result<(Captured, Vec<Event>), String> {
        let memory = (self.afterwards.memory.clone())
            .ok_or("Nothing is being remembered: open an audio device, and see Preferences")?;
        if self.shared.is_recording() {
            return Err("That is being recorded already".into());
        }
        let rate = f64::from(self.cfg.sample_rate);
        let now = memory.now();
        let [audio_late, keys_late] = self.lateness().map(u64::from);
        let oldest = memory.oldest().max(self.afterwards.taken);

        // The span, on the memory's clock, as the transport saw it; and where
        // on the timeline its first frame belongs.
        let rolled = (memory.stretches().into_iter().rev())
            .find(|s| s.playing && s.until > oldest && s.len() as f64 >= rate / 4.0)
            .filter(|_| last.is_none());
        let (from, until, along, playhead) = match rolled {
            Some(s) => {
                let from = s.from.max(oldest);
                (from, s.until, true, s.playhead + (from - s.from))
            }
            None => {
                let span = last.map_or(u64::MAX, |secs| (secs.max(0.0) * rate) as u64);
                let from = now.saturating_sub(span).max(oldest);
                (from, now, false, self.samples(self.transient.playhead))
            }
        };
        if until <= from {
            return Err("Nothing has been played since the last time".into());
        }
        // Played to the song, sound comes in that much later than the song
        // was there; played to nothing, there is nothing for it to be late for.
        let (audio_late, keys_late) = match along {
            true => (audio_late, keys_late),
            false => (0, 0),
        };

        // The sound of every track that is to have some.
        let doc = self.history.document();
        let audio = |t: &&applause_model::track::Track| t.kind == TrackKind::Audio;
        let armed: Vec<TrackId> = (doc.tracks.iter().filter(audio))
            .filter(|t| t.arm)
            .map(|t| t.id)
            .collect();
        let chosen: Vec<TrackId> = (doc.tracks.iter().filter(audio))
            .filter(|t| self.record.track_inputs.contains_key(&t.id))
            .map(|t| t.id)
            .collect();
        let onto = if armed.is_empty() { chosen } else { armed };
        let mut heard: Vec<(TrackId, Vec<Vec<f32>>)> = Vec::new();
        for track in onto {
            let inputs = self.record.sockets_for(track);
            let mut channels = Vec::new();
            for &c in inputs {
                let mut samples = Vec::new();
                let (a, z) = (from + audio_late, (until + audio_late).min(now));
                let began = memory.read(c as usize, a, z, &mut samples);
                // Gone over at the front, or not come in yet at the back: the
                // same length for every channel, silence where there is none.
                let mut whole = vec![0.0; (began - a) as usize];
                whole.extend(samples);
                whole.resize((until - from) as usize, 0.0);
                channels.push(whole);
            }
            let loud = |c: &Vec<f32>| c.iter().any(|x| x.abs() > SILENCE);
            if channels.iter().any(loud) {
                heard.push((track, channels));
            }
        }

        // The keys, on the timeline's clock from here on.
        let plays = self.midi_plays();
        let keys: Vec<(u64, applause_engine::NoteEvent)> = match plays {
            Some(_) => (memory.keys(from + keys_late, until + keys_late).into_iter())
                .filter_map(|(at, raw)| Some((at - keys_late - from, applause_engine::decode_live(&raw)?)))
                .collect(),
            None => Vec::new(),
        };

        // Standing still, it begins with the first sound, not with a minute of
        // the room.
        let mut length = until - from;
        let mut lead = 0;
        if !along {
            let first_sound = (heard.iter().flat_map(|(_, cs)| cs))
                .filter_map(|c| c.iter().position(|x| x.abs() > SILENCE))
                .min();
            let first_key = keys.first().map(|k| k.0 as usize);
            let first = [first_sound, first_key].into_iter().flatten().min();
            lead = first.map_or(0, |f| f.saturating_sub((rate / 10.0) as usize));
            for (_, channels) in &mut heard {
                for c in channels {
                    c.drain(..lead.min(c.len()));
                }
            }
            length -= (lead as u64).min(length);
        }
        let keys: Vec<_> = (keys.into_iter())
            .filter_map(|(at, ev)| Some((playhead + at.checked_sub(lead as u64)?, ev)))
            .collect();
        if heard.is_empty() && keys.is_empty() {
            let nowhere = plays.is_none()
                && self.record.track_inputs.is_empty()
                && self.history.document().tracks.iter().all(|t| !t.arm);
            return Err(match nowhere {
                true => "Nothing to put it on: arm the track it was played for".into(),
                false => "Nothing was played".into(),
            });
        }

        let mut cmds: Vec<Command> = Vec::new();
        let mut placed: Vec<Placed> = Vec::new();
        let mut tracks = Vec::new();
        for (track, channels) in heard {
            let take = self.mint_take();
            self.sources.add_take(take, Source::new(channels));
            let (start, into) = self.tick_in(playhead, length);
            let end = self.ticks(playhead + length);
            let clip = self.ids.clip();
            cmds.push(
                ClipCommand::AddAudio {
                    track,
                    clip,
                    source: AudioSource::Take(take),
                    start,
                    len: end - start,
                    offset_samples: into as i64,
                }
                .into(),
            );
            let mut comp = None;
            if let Some((covered, group)) =
                self.overlapping(track, start, end - start, Kind::Audio, &placed)
            {
                comp = Some(group.unwrap_or_else(|| self.ids.comp()));
                cmds.push(
                    TakeCommand::Stash {
                        track,
                        comp: comp.unwrap(),
                        stash: covered,
                        active: clip,
                    }
                    .into(),
                );
            }
            placed.push(Placed {
                track,
                clip,
                start,
                len: end - start,
                kind: Kind::Audio,
                comp,
            });
            tracks.push(track);
        }
        let mut notes = None;
        if let (Some(track), false) = (plays, keys.is_empty()) {
            let take = FinishedMidi {
                node: NodeId(track.get()),
                id: TakeId(self.mint_take()),
                start: playhead,
                frames: length,
                events: keys,
                dropped: 0,
            };
            let made = self.performance(take, &mut placed);
            let n = (made.iter())
                .filter(|c| matches!(c, Command::Note(applause_model::note::NoteCommand::Add { .. })))
                .count();
            if !made.is_empty() {
                notes = Some((track, n));
                cmds.extend(made);
            }
        }
        if cmds.is_empty() {
            return Err("Nothing was played".into());
        }
        self.afterwards.taken = until;
        let events = self.history.edit_all(cmds);
        let captured = Captured {
            tracks,
            notes,
            seconds: length as f64 / rate,
            along,
            at: self.ticks(playhead),
        };
        Ok((captured, self.after(events)))
    }
}
