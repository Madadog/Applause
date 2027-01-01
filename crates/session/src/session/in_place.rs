//! **Another recording where a clip has one**: to try one kick, or one loop, after
//! another in the song itself.

use std::path::Path;

use applause_model::clip::{AudioClip, ClipCommand};
use applause_model::document::Command;
use applause_model::ids::TrackId;
use applause_stretch::StretchAlgo;
use applause_time::MusicalTime;

use super::{package, Session};
use crate::own_tempo::{self, Fit, Was};

impl Session {
    /// What puts the recording at `path` where these clips have theirs, and what it was
    /// brought from if it is a loop that was made to `fit`.
    ///
    /// The clips are as they are to be counted from, which is as they were before the first
    /// of several was tried: a short sound tried on the way does not leave them short. Each
    /// stays where it is with its level, its fades and its direction. One that played its
    /// recording to the end plays this one to the end, or until the next clip on its track;
    /// one that was cut short is no longer than it was. Its speed and pitch stay if they
    /// were set by hand, and go if they were those of a loop brought to the song.
    pub fn in_place_of(
        &mut self,
        clips: &[(TrackId, AudioClip)],
        path: &Path,
        fit: Fit,
    ) -> Result<(Vec<Command>, Option<Was>), String> {
        let path = self.unpacked(&package::absolutize(path))?;
        let (source, frames) = self.read_audio(&path)?;
        let rate = f64::from(self.cfg.sample_rate);
        let (mut cmds, mut said) = (Vec::new(), None);
        for (track, was) in clips {
            let track = *track;
            let song = self.history.document().tempo.bpm_at_tick(was.start);
            let mut new = was.clone();
            new.source = source.clone();
            new.offset_samples = 0;
            (new.timing, new.levels, new.name) = Default::default();
            let own = self.sources.get(&source).filter(|_| fit != Fit::No).and_then(|audio| {
                let channels: Vec<&[f32]> = (0..audio.channels()).map(|c| audio.channel(c)).collect();
                let own = own_tempo::of(&path, &channels, rate, song)?;
                Some((own, fit.semitones(&path, &channels, rate)))
            });
            if let Some((own, moved)) = own {
                (new.stretch, new.pitch_semitones) = (own.bpm / song, f64::from(moved));
                new.algo = StretchAlgo::Spectral;
                said = Some(Was { bpm: own.bpm, moved });
            } else if was.stretch != 1.0 && self.was_brought(was, song) {
                (new.stretch, new.pitch_semitones) = (1.0, 0.0);
            }
            // How long all of it is, in the song.
            let all = match own {
                Some((own, _)) => MusicalTime::from_beats(own.beats),
                None => {
                    let samples = frames as f64 / new.read_rate().max(1e-6);
                    self.ticks(self.samples(was.start) + samples.round() as u64) - was.start
                }
            };
            let most = match self.played_out(was) {
                true => self.until_next(track, was).unwrap_or(all),
                false => was.len,
            };
            new.len = all.min(most);
            new.fade_in = was.fade_in.min(new.len);
            new.fade_out = was.fade_out.min(new.len - new.fade_in);
            cmds.extend(changes(track, new));
        }
        Ok((cmds, said))
    }

    /// Whether the speed of this clip is the one that brings its recording to the song.
    fn was_brought(&mut self, clip: &AudioClip, song: f64) -> bool {
        let applause_model::clip::AudioSource::File(path) = &clip.source else { return false };
        let rate = f64::from(self.cfg.sample_rate);
        let Some(audio) = self.sources.get(&clip.source) else { return false };
        let channels: Vec<&[f32]> = (0..audio.channels()).map(|c| audio.channel(c)).collect();
        let own = own_tempo::of(path, &channels, rate, song);
        own.is_some_and(|own| (own.bpm / song / clip.stretch - 1.0).abs() < 1e-3)
    }

    /// Whether the clip goes on to the end of its recording, or near enough.
    fn played_out(&mut self, clip: &AudioClip) -> bool {
        let Some(audio) = self.sources.get(&clip.source) else { return true };
        let frames = audio.frames() as f64;
        let long = self.samples(clip.start + clip.len) - self.samples(clip.start);
        let read = long as f64 * clip.read_rate();
        read + clip.offset_samples.max(0) as f64 >= frames * 0.98
    }

    /// From where a clip begins to where the next one on its track does.
    fn until_next(&self, track: TrackId, clip: &AudioClip) -> Option<MusicalTime> {
        let clips = self.history.document().track(track)?.audio_clips.iter();
        // One that it ran into already is no reason to stop short.
        let after = clips.filter(|c| c.start >= clip.start + clip.len && c.id != clip.id);
        after.map(|c| c.start - clip.start).min()
    }
}

/// What makes the clip with this id be this.
fn changes(track: TrackId, c: AudioClip) -> [Command; 9] {
    let clip = c.id;
    [
        ClipCommand::SetAudioSource { track, clip, source: c.source }.into(),
        ClipCommand::SetAudioOffset { track, clip, offset_samples: c.offset_samples }.into(),
        ClipCommand::Resize { track, clip, len: c.len }.into(),
        ClipCommand::SetAudioMix { track, clip, gain_db: c.gain_db, fade_in: c.fade_in, fade_out: c.fade_out }
            .into(),
        ClipCommand::SetAudioStretchAlgo { track, clip, algo: c.algo }.into(),
        ClipCommand::SetAudioWarp { track, clip, stretch: c.stretch, pitch_semitones: c.pitch_semitones }.into(),
        ClipCommand::SetAudioTiming { track, clip, timing: c.timing }.into(),
        ClipCommand::SetAudioLevels { track, clip, levels: c.levels }.into(),
        ClipCommand::SetName { track, clip, name: c.name }.into(),
    ]
}
