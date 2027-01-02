//! **Recordings through a change of tempo**: they last as many seconds as they did.
//!
//! A clip's length is kept in beats, so at another tempo it is another piece of its
//! recording: at a faster one the end of a song that was brought in was gone, and at a
//! slower one it went on past its recording. Whoever changes the tempo does not ask for
//! either. So a clip begins at the beat it did, and ends where the sound in it ended.
//!
//! - **Pieces that read on from one another** are one recording still, and go along with
//!   the first of them: a cut is not heard at the new tempo either.
//! - **Where another clip begins before it ends, or as it ends,** it stays as many beats
//!   long as it is. A row of loops or a crossfade is as it was put, without holes.
//! - **Up to the next clip** is as long as it gets.
//! - Fades last as long as they did, and the other takes go along.
//!
//! While a tempo is being dragged, all of it is worked out from how the song was before the
//! hand took it: a clip that was as long as it gets on the way is not left so.

use applause_model::clip::{AudioClip, ClipCommand};
use applause_model::document::{Command, Document};
use applause_model::ids::{CompId, TrackId};
use applause_model::lay::{AnyClip, Put};
use applause_model::takes::TakeCommand;
use applause_model::tempo::TempoCommand;
use applause_time::{MusicalTime, TempoMap};

use crate::compile::reads_on;

/// `cmds`, and what keeps the recordings as long as they are if it is the tempo alone that
/// they change. `was` is the song before, `now` the one they are for, and `rate` what
/// offsets are counted in.
pub fn with_recordings(was: &Document, now: &Document, rate: u32, cmds: Vec<Command>) -> Vec<Command> {
    let tempo = |c: &Command| match c {
        Command::Tempo(t) => Some(*t),
        _ => None,
    };
    let Some(all) = cmds.iter().map(tempo).collect::<Option<Vec<TempoCommand>>>() else {
        return cmds;
    };
    if all.is_empty() || now.tracks.iter().all(|t| t.audio_clips.is_empty()) {
        return cmds;
    }
    let mut map = Document { tempo: now.tempo.clone(), ..Document::default() };
    for cmd in all {
        map.apply(cmd);
    }
    let mut cmds = cmds;
    cmds.extend(lasting(was, now, &map.tempo, rate));
    cmds
}

/// What has the recordings of `now` last at `tempo` what they lasted in `was`.
fn lasting(was: &Document, now: &Document, tempo: &TempoMap, rate: u32) -> Vec<Command> {
    let mut cmds = Vec::new();
    if was.tempo == *tempo && was.tempo == now.tempo {
        return cmds;
    }
    for t in &was.tracks {
        let Some(there) = now.track(t.id) else { continue };
        let mut clips: Vec<&AudioClip> = t.audio_clips.iter().collect();
        clips.sort_by_key(|c| (c.start, c.id));
        let samples = |at| was.tempo.ticks_to_samples(at, rate);
        let runs = clips.chunk_by(|a, b| a.start + a.len == b.start && reads_on(a, b, samples));
        let mut placed: Vec<AudioClip> = Vec::new();
        let mut shelved: Vec<Put> = Vec::new();
        let mut from = 0;
        for run in runs {
            from += run.len();
            let next = clips.get(from).map(|c| c.start);
            let place = Place { was: &was.tempo, now: tempo, at: run[0].start };
            let Some(run) = place.run(run, next, rate) else {
                placed.extend(run.iter().map(|c| (*c).clone()));
                continue;
            };
            let comps: Vec<CompId> = run.iter().filter_map(|c| c.comp).collect();
            let theirs = t.takes.iter().filter(|c| c.comp.is_some_and(|g| comps.contains(&g)));
            shelved.extend(theirs.filter(|c| c.len > MusicalTime::ZERO).map(|c| Put {
                clip: AnyClip::Audio(Box::new(place.clip(c))),
                live: false,
            }));
            placed.extend(run);
        }
        for to in &placed {
            let Some(c) = there.audio_clips.iter().find(|c| c.id == to.id) else { continue };
            cmds.extend(changes(t.id, c, to));
        }
        shelved.retain(|p| match &p.clip {
            AnyClip::Audio(c) => there.takes.iter().any(|t| t.id == c.id && *t != **c),
            _ => false,
        });
        if !shelved.is_empty() {
            cmds.push(TakeCommand::Replace { track: t.id, gone: Vec::new(), put: shelved }.into());
        }
    }
    cmds
}

/// Where things are at another tempo that are as many seconds after `at` as they were.
struct Place<'a> {
    was: &'a TempoMap,
    now: &'a TempoMap,
    at: MusicalTime,
}

impl Place<'_> {
    fn of(&self, at: MusicalTime) -> MusicalTime {
        let since = self.was.seconds_at(at) - self.was.seconds_at(self.at);
        MusicalTime::from_beats(self.now.beat_at_seconds(self.now.seconds_at(self.at) + since))
    }

    fn clip(&self, c: &AudioClip) -> AudioClip {
        let mut to = c.clone();
        let (start, end) = (self.of(c.start), self.of(c.start + c.len));
        to.fade_in = self.of(c.start + c.fade_in) - start;
        to.fade_out = end - self.of(c.start + c.len - c.fade_out);
        (to.start, to.len) = (start, (end - start).max(MusicalTime(1)));
        to
    }

    /// Clips that read on from one another, with `next` beginning after them. `None` if they
    /// are to stay as they are.
    fn run(&self, run: &[&AudioClip], next: Option<MusicalTime>, rate: u32) -> Option<Vec<AudioClip>> {
        let (first, last) = (run.first()?, run.last()?);
        let end = last.start + last.len;
        if next.is_some_and(|n| n <= end) || (self.of(end) - end).0.abs() <= 1 {
            return None;
        }
        let mut to: Vec<AudioClip> = run.iter().map(|c| self.clip(c)).collect();
        let tail = to.last_mut()?;
        if let Some(next) = next.filter(|n| tail.start + tail.len > *n) {
            if next <= tail.start {
                return None;
            }
            tail.len = next - tail.start;
            tail.fade_out = tail.fade_out.min(tail.len);
        }
        // Where they meet is rounded to a tick, which is several samples.
        let samples = |at| self.now.ticks_to_samples(at, rate) as i64;
        let head = if first.reversed { to.last()? } else { to.first()? }.clone();
        for c in &mut to {
            let further = match first.reversed {
                true => samples(head.start + head.len) - samples(c.start + c.len),
                false => samples(c.start) - samples(head.start),
            };
            c.offset_samples = head.offset_samples + (further as f64 * head.read_rate()).round() as i64;
        }
        Some(to)
    }
}

/// What makes `was` into `now`: where it is, how long, what it plays and how fast.
pub fn changes(track: TrackId, was: &AudioClip, now: &AudioClip) -> Vec<Command> {
    let clip = was.id;
    let mut cmds: Vec<ClipCommand> = Vec::new();
    if now.start != was.start {
        let start = now.start;
        cmds.push(ClipCommand::Move { track, clip, start });
    }
    if now.len != was.len {
        let len = now.len;
        cmds.push(ClipCommand::Resize { track, clip, len });
    }
    if now.offset_samples != was.offset_samples {
        cmds.push(ClipCommand::SetAudioOffset {
            track,
            clip,
            offset_samples: now.offset_samples,
        });
    }
    if (now.fade_in, now.fade_out) != (was.fade_in, was.fade_out) {
        cmds.push(ClipCommand::SetAudioMix {
            track,
            clip,
            gain_db: now.gain_db,
            fade_in: now.fade_in,
            fade_out: now.fade_out,
        });
    }
    if now.algo != was.algo {
        let algo = now.algo;
        cmds.push(ClipCommand::SetAudioStretchAlgo { track, clip, algo });
    }
    if (now.stretch, now.pitch_semitones) != (was.stretch, was.pitch_semitones) {
        cmds.push(ClipCommand::SetAudioWarp {
            track,
            clip,
            stretch: now.stretch,
            pitch_semitones: now.pitch_semitones,
        });
    }
    cmds.into_iter().map(Command::from).collect()
}
