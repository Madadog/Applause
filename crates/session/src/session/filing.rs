//! **What a recording becomes** when it is put on the timeline: a take, a layer,
//! or what is there from now on. Which is a preference, [`Passes`].
//!
//! # Layers of sound
//!
//! A clip of sound has the one recording, so a pass over another goes on a track
//! of its own, which is like the armed one and comes after it. "Voice" is
//! followed by "Voice 2" and "Voice 3"; those that are there are used again where
//! nothing is on them, so a song sung in three parts has three tracks however
//! many verses it has.
//!
//! # Heard the next time round
//!
//! Somebody singing the second part of a chorale round a loop sings it to the
//! first. A pass is here a moment after it ends, and by then the next has begun:
//! its first beat would be missing from what that is sung to. So a little before
//! the end of the loop the engine is given the song with what there is of the
//! pass by then in it. The document has none of this: it has the pass when that
//! has arrived whole.

use std::collections::HashSet;

use applause_engine::{FinishedMidi, TakeId};
use applause_model::clip::{recount, AudioClip, AudioSource, ClipCommand};
use applause_model::ids::{ClipId, TrackId};
use applause_model::note::NoteCommand;
use applause_model::track::{Track, TrackCommand, TrackKind};
use applause_model::{Command, Document, History, Passes};
use applause_time::MusicalTime;

use super::Session;

/// How long before the end of the loop, in seconds, the passes there are go to
/// the engine: time to copy them and to start the plugins of a new track, with
/// a client that looks in ten times a second.
const LEAD: f64 = 0.4;

/// Passes round a loop begin and end where the samples fell, and nobody wants
/// the difference.
const SLACK: MusicalTime = MusicalTime(MusicalTime::BEAT.0 / 32);

/// What the session keeps from one pass to the next.
#[derive(Default)]
pub(super) struct Filing {
    ahead: Option<Ahead>,
    /// Tracks made for a layer that has not arrived whole, each with the one it
    /// is beside as that was: the track the layer goes on in the end is the
    /// same one, so its plugins go on running.
    aside: Vec<(Track, Track)>,
    /// The tracks that have recorded all the way round since the song was
    /// started.
    round: HashSet<TrackId>,
}

/// The song with the passes in it that are still being recorded.
struct Ahead {
    passes: Vec<(TakeId, Pass)>,
    /// The state of the document it was made of.
    revision: u64,
    document: Document,
}

/// A recording, by what it is of.
#[derive(Clone)]
pub(super) enum Pass {
    Notes(FinishedMidi),
    Sound(Sound),
}

/// A recording of sound: which take it is, and from where in the song, for how
/// long, in samples.
#[derive(Clone, Copy)]
pub(super) struct Sound {
    pub track: TrackId,
    pub take: u64,
    pub start: u64,
    pub frames: u64,
}

/// What a clip that has just been put on a track does to what is there.
enum Over {
    /// It is heard, and what was there is another take of it.
    Take,
    /// It is another take of what was there, which goes on being heard.
    Aside,
    /// It is heard, and what was there has gone.
    Instead,
    /// Its notes go into the clips that are there, with what those had or in
    /// place of it.
    Into { instead: bool },
}

impl Session {
    /// Put a recording in `doc`, and add what that takes to `cmds`. One that was
    /// `broken_off` is where somebody reached for Stop after the passes they
    /// meant, and is kept without being heard.
    ///
    /// The track it is on, and how many notes there are in it.
    pub(super) fn file(
        &mut self,
        doc: &mut Document,
        pass: Pass,
        broken_off: bool,
        cmds: &mut Vec<Command>,
    ) -> (TrackId, usize) {
        let passes = self.prefs.passes;
        match pass {
            Pass::Sound(mut sound) => {
                let over = match passes {
                    _ if broken_off => Over::Aside,
                    Passes::Replace => Over::Instead,
                    Passes::Takes | Passes::Layers => Over::Take,
                };
                let printed = self.record.printed_for(sound.track).is_some();
                if passes == Passes::Layers && !broken_off {
                    sound.track = self.layer(doc, sound, cmds);
                }
                let (clip, made) = self.recorded(sound, printed);
                self.put(doc, sound.track, Some(clip), made, over, cmds);
                (sound.track, 0)
            }
            Pass::Notes(take) => {
                let track = TrackId(take.node.0);
                let over = match passes {
                    Passes::Takes if broken_off => Over::Aside,
                    Passes::Takes => Over::Take,
                    Passes::Layers => Over::Into { instead: false },
                    Passes::Replace => Over::Into { instead: true },
                };
                let (clip, made) = self.performance(take);
                let note = |c: &&Command| matches!(c, Command::Note(NoteCommand::Add { .. }));
                let notes = made.iter().filter(note).count();
                self.put(doc, track, clip, made, over, cmds);
                (track, notes)
            }
        }
    }

    /// A finished audio pass, as the clip that plays it.
    /// Its ends are soft, unless it is what another track put out: that is to be
    /// the same sound again, to the sample.
    fn recorded(&mut self, sound: Sound, printed: bool) -> (ClipId, Vec<Command>) {
        let (start, into) = self.tick_in(sound.start, sound.frames);
        let end = self.ticks(sound.start + sound.frames);
        let clip = self.ids.clip();
        let rate = self.cfg.sample_rate as u32;
        let counted = self.history.document().rate(rate);
        let track = sound.track;
        let made = ClipCommand::AddAudio {
            track,
            clip,
            source: AudioSource::Take(sound.take),
            start,
            len: end - start,
            offset_samples: recount(into as i64, rate, counted),
        };
        let mut made = vec![made.into()];
        if !printed {
            made.push(ClipCommand::SetAudioSoft { track, clip, soft: true }.into());
        }
        (clip, made)
    }

    /// Put `made` in `doc`, and have its clip do to what is there what `over`
    /// says. What that takes is added to `cmds`.
    fn put(
        &mut self,
        doc: &mut Document,
        track: TrackId,
        clip: Option<ClipId>,
        made: Vec<Command>,
        over: Over,
        cmds: &mut Vec<Command>,
    ) {
        for c in &made {
            doc.apply(c.clone());
        }
        cmds.extend(made);
        let (Some(clip), Some(was)) = (clip, doc.track(track)) else {
            return;
        };
        let mut now = was.clone();
        let (tempo, rate) = (&doc.tempo, doc.rate(self.cfg.sample_rate as u32));
        let samples = |t| tempo.ticks_to_samples(t, rate);
        match over {
            Over::Take => now.lay(clip, &mut self.ids, &samples),
            Over::Aside => now.lay_aside(clip, &mut self.ids, &samples),
            Over::Instead => now.lay_instead(clip, &mut self.ids, &samples),
            Over::Into { instead } => now.join(clip, instead, &|t| tempo.next_bar(t)),
        }
        if let Some(cmd) = now.replacing(was) {
            doc.apply(cmd.clone());
            cmds.push(cmd.into());
        }
    }

    /// The track a recording goes on if it is to be heard together with what is
    /// there: the one it was made for, if that has nothing where it goes, or
    /// the first of the layers of it that has nothing, or a new one.
    fn layer(&mut self, doc: &mut Document, sound: Sound, cmds: &mut Vec<Command>) -> TrackId {
        let (from, _) = self.tick_in(sound.start, sound.frames);
        let span = (from, self.ticks(sound.start + sound.frames));
        let there = doc.tracks.iter().position(|t| t.id == sound.track);
        let Some(mut last) = there.filter(|i| !free(&doc.tracks[*i], span)) else {
            return sound.track;
        };
        let base = doc.tracks[last].name.clone();
        let mut name = String::new();
        for n in 2.. {
            name = layer_name(&base, n);
            let called = |t: &&Track| t.name == name && t.kind == TrackKind::Audio;
            let Some(i) = doc.tracks.iter().position(|t| called(&t)) else {
                break;
            };
            if !doc.tracks[i].arm && free(&doc.tracks[i], span) {
                return doc.tracks[i].id;
            }
            last = last.max(i);
        }
        let new = self.track_beside(doc, sound.track, name);
        let id = new.id;
        let insert = TrackCommand::Insert { track: Box::new(new), index: last + 1 };
        doc.apply(insert.clone());
        cmds.push(insert.into());
        id
    }

    /// A track like `track` in `doc`, for a layer: the one that was made for it
    /// already, if there is one and it is still like it.
    fn track_beside(&mut self, doc: &Document, track: TrackId, name: String) -> Track {
        let bare = |doc: &Document| doc.track(track).map(Track::bare);
        let now = bare(doc);
        let mut made = self.filing.aside.iter();
        if let Some((_, t)) = made.find(|(was, t)| t.name == name && Some(was) == now.as_ref()) {
            return t.clone();
        }
        // As its plugins stand now, which only they know.
        let there = self.history.document().track(track);
        let plugins: Vec<_> = (there.iter())
            .flat_map(|t| t.instrument.iter().chain(&t.fx).map(|p| p.id))
            .collect();
        for p in plugins {
            self.capture_state(p);
        }
        self.ids.observe(self.history.document());
        let was = bare(self.history.document()).or(now);
        let was = was.unwrap_or_else(|| Track::new(track, TrackKind::Audio, name.clone()));
        let made = was.beside(name, &mut self.ids);
        self.filing.aside.push((was, made.clone()));
        made
    }

    /// Whether a pass on `track`, of `frames` from `start`, was stopped less
    /// than half way round the loop after one that had gone all the way. Asked
    /// of every pass, in order.
    pub(super) fn broken_off(&mut self, track: TrackId, start: u64, frames: u64) -> bool {
        let doc = self.history.document();
        let Some((from, to)) = doc.loop_region else {
            return false;
        };
        let (from, to) = match doc.punch {
            Some((into, out)) => (from.max(into), to.min(out)),
            None => (from, to),
        };
        let (from, to) = (self.samples(from), self.samples(to));
        let near = self.cfg.sample_rate as u64 / 50;
        if start + frames + near >= to {
            self.filing.round.insert(track);
            return false;
        }
        self.filing.round.contains(&track) && start <= from + near && frames < (to - from) / 2
    }

    /// From where in a pass, in samples, a note that is held to its end belongs
    /// to the next: a little before the end of the loop, if the pass goes on to
    /// that and there is to be one.
    pub(super) fn next_begins(&self, take: &FinishedMidi) -> Option<u64> {
        let (from, to) = self.history.document().loop_region?;
        if self.record.punch.is_some_and(|(at, _)| at > from) {
            return None;
        }
        let near = MusicalTime((MusicalTime::BEAT.0 as f64 * applause_engine::EARLY) as i64);
        let ends = take.start + take.frames == self.samples(to);
        ends.then(|| self.samples(to - near).saturating_sub(take.start))
    }

    /// The song has been started: nothing has gone round yet.
    pub(super) fn start_filing(&mut self) {
        self.filing.round.clear();
        self.arrived(|_| true);
    }

    /// The passes that are `whole` now are on the timeline, or have come to
    /// nothing, and the engine has no more need of what there was of them.
    /// Whether it had any.
    pub(super) fn arrived(&mut self, whole: impl Fn(TakeId) -> bool) -> bool {
        let Some(ahead) = &mut self.filing.ahead else {
            return false;
        };
        let had = ahead.passes.len();
        let sources = &mut self.sources;
        ahead.passes.retain(|(id, pass)| {
            if let (true, Pass::Sound(s)) = (whole(*id), pass) {
                sources.remove_take(s.take);
            }
            !whole(*id)
        });
        let some = ahead.passes.len() < had;
        if ahead.passes.is_empty() {
            self.filing.ahead = None;
        }
        // Made again, without them.
        else if some {
            ahead.revision = u64::MAX;
        }
        some
    }

    /// Have what is being recorded heard when the loop comes round — see the
    /// module.
    pub(super) fn hear_ahead(&mut self) {
        let t = &self.transient;
        let layered = self.prefs.passes != Passes::Takes;
        let (true, Some((from, to))) =
            (t.playing && t.recording && layered, self.history.document().loop_region)
        else {
            return;
        };
        let (from, to) = (self.samples(from), self.samples(to));
        let lead = ((LEAD * f64::from(self.cfg.sample_rate)) as u64).min(to.saturating_sub(from) / 2);
        let now = self.shared.playhead();
        if now + lead < to || now >= to {
            return;
        }
        let known = |id: TakeId| {
            let ahead = self.filing.ahead.iter().flat_map(|a| &a.passes);
            ahead.map(|(id, _)| *id).any(|k| k == id)
        };
        let mut more = Vec::new();
        for take in self.handle.growing().filter(|t| !known(t.id)) {
            let node = take.node;
            let (id, start) = (take.id, take.start);
            let track = TrackId(node.0);
            if take.midi {
                if !take.events.is_empty() {
                    let (events, frames) = (take.events.to_vec(), to.saturating_sub(start));
                    let notes = FinishedMidi { node, id, start, frames, events, dropped: 0 };
                    more.push((id, Pass::Notes(notes), None));
                }
            } else if let Some(sound) = self.handle.so_far(id) {
                let frames = sound.frames() as u64;
                let pass = Sound { track, take: 0, start, frames };
                more.push((id, Pass::Sound(pass), Some(sound)));
            }
        }
        if more.is_empty() {
            return;
        }
        let mut passes = self.filing.ahead.take().map_or(Vec::new(), |a| a.passes);
        for (id, mut pass, sound) in more {
            if let (Pass::Sound(s), Some(sound)) = (&mut pass, sound) {
                s.take = self.mint_take();
                self.sources.add_take(s.take, sound);
            }
            passes.push((id, pass));
        }
        let document = self.history.document().clone();
        self.filing.ahead = Some(Ahead { passes, revision: u64::MAX, document });
        self.publish();
    }

    /// Have the song the engine is given made of the document as it is now.
    pub(super) fn bring_ahead_up_to_date(&mut self) {
        let revision = self.history.revision();
        let Some(mut ahead) = self.filing.ahead.take_if(|a| a.revision != revision) else {
            return;
        };
        let mut document = self.history.document().clone();
        for (_, pass) in &ahead.passes {
            self.file(&mut document, pass.clone(), false, &mut Vec::new());
        }
        ahead.document = document;
        ahead.revision = revision;
        self.filing.ahead = Some(ahead);
    }

    /// Nothing is on its way that a track was made for.
    pub(super) fn forget_layers(&mut self) {
        if self.filing.ahead.is_none() {
            self.filing.aside.clear();
        }
    }
}

/// The song as the engine is to play it.
pub(super) fn sounding<'a>(filing: &'a Filing, history: &'a History) -> &'a Document {
    match &filing.ahead {
        Some(a) => &a.document,
        None => history.document(),
    }
}

/// Whether there is no sound on `track` over `span`.
fn free(track: &Track, (from, to): (MusicalTime, MusicalTime)) -> bool {
    let over = |c: &AudioClip| (c.start + c.len).min(to) - c.start.max(from) > SLACK;
    !track.audio_clips.iter().any(over)
}

/// What the `n`th layer of a track called `base` is called. "Voice" has a
/// "Voice 2"; "Audio 1" would have an "Audio 1 2", or an "Audio 2" that is
/// somebody's guitar.
fn layer_name(base: &str, n: usize) -> String {
    match base.ends_with(|c: char| c.is_ascii_digit()) {
        true => format!("{base} ({n})"),
        false => format!("{base} {n}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_layer_is_called_after_its_track() {
        assert_eq!(layer_name("Voice", 2), "Voice 2");
        assert_eq!(layer_name("Audio 1", 3), "Audio 1 (3)");
    }
}
