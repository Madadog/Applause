//! **Making one clip of several audio clips**: a recording of what is heard of
//! them, where pieces of one recording can not simply be made whole again.

use applause_model::clip::{AudioSource, ClipCommand};
use applause_model::ids::{ClipId, TrackId};
use applause_model::track::Track;
use applause_model::Command;

use applause_engine::Source;

use super::Session;

impl Session {
    /// What puts one clip, `into`, in the place of `clips` on `track`: from the
    /// beginning of the first of them to the end of the last, with a recording
    /// of what is heard of them there, their gain and fades played into it.
    ///
    /// The recording is a take, saved with the project like any other. If all
    /// the clips are muted the new one is, and has in it what they would sound
    /// like; if some are, those are not heard and not in it.
    pub fn glued(
        &mut self,
        track: TrackId,
        clips: &[ClipId],
        into: ClipId,
    ) -> Result<Vec<Command>, String> {
        let Some(t) = self.history.document().track(track) else {
            return Err(format!("there is no track {track}"));
        };
        let mut only = Track::new(t.id, t.kind, t.name.clone());
        let these = t.audio_clips.iter().filter(|c| clips.contains(&c.id));
        only.audio_clips = these.cloned().collect();
        let all = &mut only.audio_clips;
        let from = all.iter().map(|c| c.start).min();
        let until = all.iter().map(|c| c.start + c.len).max();
        let (Some(from), Some(until)) = (from, until) else {
            return Err("there are no audio clips to glue".into());
        };
        if let Some(c) = all.iter().find(|c| self.sources.get(&c.source).is_none()) {
            let name = c.name.as_deref().unwrap_or("one of the clips");
            return Err(format!("the recording of {name} could not be read"));
        }
        // Faded where the recording is cut again, as the clips would be.
        let soft = all.iter().any(|c| c.soft);
        let muted = all.iter().all(|c| c.muted);
        if muted {
            all.iter_mut().for_each(|c| c.muted = false);
        }
        let first = all
            .iter()
            .filter(|c| c.name.is_some())
            .min_by_key(|c| c.start);
        let name = first.and_then(|c| c.name.clone());

        let (a, b) = (self.samples(from), self.samples(until));
        let audio = self.sound_of(only, a, b.saturating_sub(a).max(1))?;
        let take = self.mint_take();
        self.sources.add_take(take, Source::new(audio));

        let gone = clips
            .iter()
            .map(|clip| ClipCommand::Remove { track, clip: *clip });
        let mut cmds: Vec<Command> = gone.map(Command::from).collect();
        let clip = into;
        cmds.push(
            ClipCommand::AddAudio {
                track,
                clip,
                source: AudioSource::Take(take),
                start: from,
                len: until - from,
                offset_samples: 0,
            }
            .into(),
        );
        if soft {
            cmds.push(ClipCommand::SetAudioSoft { track, clip, soft }.into());
        }
        if muted {
            cmds.push(ClipCommand::SetMuted { track, clip, muted }.into());
        }
        if name.is_some() {
            cmds.push(ClipCommand::SetName { track, clip, name }.into());
        }
        Ok(cmds)
    }
}
