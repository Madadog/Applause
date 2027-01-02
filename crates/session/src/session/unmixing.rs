//! **A recording taken apart on a thread of its own** while everything goes on: into its
//! voice, its drums, its bass and the rest ([`applause_dsp::unmix`]).
//!
//! It is the whole of the recording that is taken apart and not what a clip plays of it. So
//! each part is as long as that is, and a clip that was cut, stretched or faded is so for
//! every part without anything having to be done about it.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use applause_dsp::unmix::unmix;
use applause_engine::Source;
use applause_model::clip::AudioSource;
use applause_model::ids::{ClipId, TrackId};

use super::cores::suitable_cores;
use super::Session;

/// The longest there is, in minutes: each moment of it is held against every other.
const LONGEST: usize = 20;

/// The parts of a recording, each a take: see [`applause_dsp::unmix::PARTS`].
#[derive(Clone, Debug, PartialEq)]
pub struct Unmixed {
    /// The clips it was asked of that play it still.
    pub clips: Vec<(TrackId, ClipId)>,
    pub parts: [AudioSource; 4],
}

type Made = Option<[Arc<Source>; 4]>;

pub(super) struct Unmixing {
    clips: Vec<(TrackId, ClipId)>,
    source: AudioSource,
    audio: Arc<Source>,
    /// What it is called, for whoever says how far it is.
    name: String,
    stop: Arc<AtomicBool>,
    /// Out of a thousand.
    done: Arc<AtomicU32>,
    made: Arc<Mutex<Made>>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Unmixing {
    fn drop(&mut self) {
        // It sees that within a second or two, and nobody waits for it.
        self.stop.store(true, Relaxed);
    }
}

impl Session {
    /// Begin to take apart the recording that these clips play, which has to be one.
    /// [`unmixing`](Self::unmixing) says how far it is and
    /// [`take_unmixed`](Self::take_unmixed) what came of it.
    pub fn begin_unmix(&mut self, clips: Vec<(TrackId, ClipId)>) -> Result<String, String> {
        if let Some(now) = &self.unmixing {
            return Err(format!("{} is being taken apart already", now.name));
        }
        let doc = self.history.document();
        let of = |(track, clip): &(TrackId, ClipId)| {
            let t = doc.track(*track)?;
            Some((t, t.audio_clips.iter().find(|c| c.id == *clip)?))
        };
        let all: Vec<_> = clips.iter().filter_map(of).collect();
        let Some((track, clip)) = all.first() else {
            return Err("there is no recording there".into());
        };
        if all.iter().any(|(_, c)| c.source != clip.source) {
            return Err("these clips play different recordings: one is taken apart at a time".into());
        }
        let name = clip.name.clone().unwrap_or_else(|| track.name.to_string());
        let source = clip.source.clone();
        let Some(audio) = self.sources.get(&source) else {
            return Err(format!("the recording of {name} could not be read"));
        };
        let rate = self.cfg.sample_rate;
        if audio.frames() as f64 > LONGEST as f64 * 60.0 * f64::from(rate) {
            return Err(format!("it is longer than {LONGEST} minutes"));
        }
        let (stop, done) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicU32::new(0)));
        let made = Arc::new(Mutex::new(None));
        let thread = {
            let (stop, done, made) = (Arc::clone(&stop), Arc::clone(&done), Arc::clone(&made));
            let audio = Arc::clone(&audio);
            std::thread::Builder::new()
                .name("applause-unmix".into())
                .spawn(move || {
                    // More than two sides are not a song, and the others would be lost.
                    let sides: Vec<&[f32]> = (0..audio.channels().min(2)).map(|c| audio.channel(c)).collect();
                    let came = unmix(&sides, rate as f32, suitable_cores(), |far| {
                        done.store((far * 1000.0) as u32, Relaxed);
                        !stop.load(Relaxed)
                    });
                    *made.lock().unwrap_or_else(|e| e.into_inner()) = came.map(|parts| parts.map(Source::new));
                })
                .map_err(|e| format!("could not begin to take it apart: {e}"))?
        };
        self.unmixing =
            Some(Unmixing { clips, source, audio, name: name.clone(), stop, done, made, thread: Some(thread) });
        Ok(name)
    }

    /// What is being taken apart, and how far that is, from 0 to 1.
    pub fn unmixing(&self) -> Option<(&str, f32)> {
        self.unmixing.as_ref().map(|u| (&*u.name, u.done.load(Relaxed) as f32 / 1000.0))
    }

    /// What came of it once it is over, once.
    pub fn take_unmixed(&mut self) -> Option<Result<Unmixed, String>> {
        let over = |u: &Unmixing| u.thread.as_ref().is_none_or(|t| t.is_finished());
        self.unmixing.as_ref().is_some_and(over).then(|| self.close_unmix()).flatten()
    }

    /// Wait for it, for a client with nothing else to do.
    pub fn finish_unmix(&mut self) -> Option<Result<Unmixed, String>> {
        self.unmixing.as_mut()?.thread.take().map(|t| t.join());
        self.close_unmix()
    }

    /// Call it off.
    pub fn cancel_unmix(&mut self) {
        self.unmixing = None;
    }

    fn close_unmix(&mut self) -> Option<Result<Unmixed, String>> {
        let it = self.unmixing.take()?;
        let Some(made) = it.made.lock().unwrap_or_else(|e| e.into_inner()).take() else {
            return Some(Err(format!("{} could not be taken apart", it.name)));
        };
        // A clip can be gone by now, or play something else, or all of it be another project.
        let same = self.sources.get(&it.source).is_some_and(|now| Arc::ptr_eq(&now, &it.audio));
        let doc = self.history.document();
        let plays = |(track, clip): &(TrackId, ClipId)| {
            let t = doc.track(*track);
            same && t.is_some_and(|t| t.audio_clips.iter().any(|c| c.id == *clip && c.source == it.source))
        };
        let clips: Vec<_> = it.clips.iter().copied().filter(plays).collect();
        if clips.is_empty() {
            return Some(Err(format!("{} is not there any more", it.name)));
        }
        let parts = made.map(|audio| {
            let take = self.mint_take();
            self.sources.add_take(take, audio);
            AudioSource::Take(take)
        });
        Some(Ok(Unmixed { clips, parts }))
    }
}
