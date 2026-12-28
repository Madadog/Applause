//! **What is being recorded, while it is**: the clip each armed track is on its
//! way to having, as far as it has come.
//!
//! None of it is in the document. A pass becomes a clip when it ends, in one
//! edit that can be undone (see [`absorb_takes`](Session::absorb_takes)); until
//! then it is something to look at. So it is handed out in the shape of the clip
//! it will be, with a number no clip has, and a timeline can draw it as it draws
//! any other.
//!
//! A frontend asks once a frame, so what is here is brought up to date rather
//! than made anew: an hour's recording costs no more to follow than a second's.

use applause_engine::{GrowingTake, NoteEvent, TakeId};
use applause_model::clip::{AudioClip, AudioSource, Clip};
use applause_model::ids::{ClipId, NoteId, TrackId};
use applause_model::note::Note;
use applause_time::MusicalTime;

use super::Session;
use crate::notes;
use crate::peaks::Peaks;

/// A pass that is being recorded.
#[derive(Clone, Debug)]
pub struct Growing {
    pub track: TrackId,
    pub part: Part,
    take: TakeId,
    /// How many events its notes were made of, and whether one of them is still
    /// held, and so is longer every time it is looked at.
    events: usize,
    held: bool,
}

/// What it is a recording of: the clip there would be if it ended now.
#[derive(Clone, Debug)]
pub enum Part {
    Audio(AudioClip, Peaks),
    Midi(Clip),
}

impl Growing {
    fn new(take: &GrowingTake<'_>, start: MusicalTime) -> Self {
        let nobody = ClipId(u64::MAX);
        let part = match take.midi {
            true => Part::Midi(Clip::new(nobody, start, MusicalTime::ZERO)),
            false => Part::Audio(
                AudioClip::new(
                    nobody,
                    AudioSource::Take(take.id.0),
                    start,
                    MusicalTime::ZERO,
                    0,
                ),
                Peaks::default(),
            ),
        };
        Self {
            track: TrackId(take.node.0),
            part,
            take: take.id,
            events: 0,
            held: false,
        }
    }

    pub fn start(&self) -> MusicalTime {
        match &self.part {
            Part::Audio(c, _) => c.start,
            Part::Midi(c) => c.start,
        }
    }

    pub fn len(&self) -> MusicalTime {
        match &self.part {
            Part::Audio(c, _) => c.len,
            Part::Midi(c) => c.len,
        }
    }

    /// Whether it has only just begun.
    pub fn is_empty(&self) -> bool {
        self.len() <= MusicalTime::ZERO
    }
}

impl Session {
    /// What is being recorded, as of the last [`poll`](Self::poll): a pass for
    /// each track that is recording one, and for a moment after a loop has gone
    /// round the one before it as well.
    pub fn growing(&self) -> &[Growing] {
        &self.growing
    }

    pub(super) fn follow_takes(&mut self) {
        // Nearly always.
        if self.growing.is_empty() && self.handle.growing().next().is_none() {
            return;
        }
        let mut was = std::mem::take(&mut self.growing);
        let now = self.shared.playhead();
        let mut grown = Vec::with_capacity(was.len());
        for take in self.handle.growing() {
            let mut g = match was.iter().position(|g| g.take == take.id) {
                Some(n) => was.swap_remove(n),
                None => Growing::new(&take, self.ticks(take.start)),
            };
            self.grow(&mut g, &take, now);
            grown.push(g);
        }
        self.growing = grown;
    }

    fn grow(&self, g: &mut Growing, take: &GrowingTake<'_>, now: u64) {
        match &mut g.part {
            Part::Audio(clip, peaks) => {
                // Once it has ended there is no more to see of it, and what
                // there was stays until the recording itself is here.
                if let Some(frames) = self.handle.sketch(take.id, &mut peaks.pairs) {
                    peaks.frames = frames;
                    peaks.group();
                    clip.len = self.ticks(take.start + frames) - clip.start;
                }
            }
            Part::Midi(clip) => {
                // As long as the song has played on since. It can have gone
                // back by now, round a loop, and the pass is no shorter for it.
                let end = self.ticks(now.max(take.start));
                clip.len = clip.len.max(end - clip.start);
                if take.events.len() == g.events && !g.held {
                    return;
                }
                g.events = take.events.len();
                g.held = held(take.events);
                let until = now.max(take.events.last().map_or(0, |(at, _)| *at));
                let played = notes::assemble(take.events, take.start, until);
                clip.notes.clear();
                clip.notes.extend(played.iter().enumerate().map(|(n, p)| {
                    let on = self.ticks(take.start + p.start);
                    let len = self.ticks(take.start + p.start + p.len) - on;
                    let on = self.written_at(on, (clip.start, MusicalTime(i64::MAX)));
                    let id = NoteId(u64::MAX - n as u64);
                    Note::plain(id, p.pitch, on - clip.start, len, p.velocity)
                }));
            }
        }
    }
}

/// Whether a key is down after all of these.
fn held(events: &[(u64, NoteEvent)]) -> bool {
    let mut down = 0u128;
    for (_, e) in events {
        match e {
            NoteEvent::On { pitch, .. } => down |= 1 << (pitch & 127),
            NoteEvent::Off { pitch, .. } => down &= !(1 << (pitch & 127)),
            _ => {}
        }
    }
    down != 0
}
