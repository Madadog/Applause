//! **Clips** — the windows on a track's timeline, MIDI and audio.
//!
//! A clip is a half-open span `[start, start + len)` in musical time plus what
//! plays inside it: notes for a [`Clip`], recorded samples for an [`AudioClip`].
//! Clips stack rather than tile — moving one never reorders it, because its
//! identity is its [`ClipId`] and never its position in the list.
//!
//! # Kind-agnostic verbs
//!
//! `ClipId`s are minted from one pool ([`IdAlloc`](crate::ids::IdAlloc)), so a
//! given id names exactly one clip whether it holds notes or samples. That is
//! what lets *move*, *resize*, *remove*, *mute* and *rename* be single verbs
//! rather than MIDI/audio pairs: the id locates the clip and the kind never
//! has to be spelled out. Only the verbs that genuinely
//! differ — adding one, and the audio-only mix/warp — stay split.
//!
//! # Deleting an active take
//!
//! Removing a clip that is the *active* take of a comp group drops the whole
//! group. Its stashed alternates are reached through the active take, so left
//! behind they would be unreachable state that nothing can select and the diff
//! silently loses. To keep them, select another take first.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use applause_time::MusicalTime;

use crate::command::Commands;
use crate::document::{reject, Document, Event};
use crate::ids::{ClipId, CompId, LinkId, TrackId};
use crate::note::Note;
use crate::recipe::Made;
use crate::takes::TakeEvent;
use crate::levels::Levels;
use crate::timing::Timing;
use crate::track::Track;

pub use applause_dsp::parts::care::Care;
pub use applause_stretch::StretchAlgo;

/// Where an [`AudioClip`]'s samples come from.
///
/// `File` is the **persistent** form: a recording's lasting identity is its file
/// on disk, and that survives save and load. `Take` names audio captured this
/// session that has not been filed yet — meaningful only within a run, which is
/// why the session resolves it before saving rather than the document trusting
/// it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AudioSource {
    /// A file on disk. Relative to the package when saved (see the package
    /// format); absolute only for material outside it.
    File(PathBuf),
    /// A recording captured this session, by the session's take number.
    Take(u64),
}

/// A MIDI clip: a window holding notes, whose positions are relative to it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    pub id: ClipId,
    pub start: MusicalTime,
    pub len: MusicalTime,
    #[serde(default)]
    pub notes: Vec<Note>,
    /// `Some(g)` marks this clip as a take in comp group `g`. The one in
    /// [`Track::clips`] is the *active* take; alternates sit in
    /// [`Track::midi_takes`].
    #[serde(default)]
    pub comp: Option<CompId>,
    /// A muted clip produces no sound — live and in an offline render alike.
    #[serde(default)]
    pub muted: bool,
    /// Display name; `None` falls back to the default label.
    #[serde(default)]
    pub name: Option<String>,
    /// What its notes were made from, if it was the library — see
    /// [`crate::recipe`]. Boxed, because most clips have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub made: Option<Box<Made>>,
    /// The clips that share this have the same notes: what is done to those of
    /// one is done to them all — see [`crate::links`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<LinkId>,
}

/// An audio clip: a window in musical time playing `source` from
/// `offset_samples` into the material.
///
/// The offset is in **samples**, not ticks, and deliberately: recorded audio is
/// not tempo-mapped, so "start 4410 samples in" survives a tempo change and
/// "start half a beat in" would silently mean something else afterwards.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AudioClip {
    pub id: ClipId,
    pub source: AudioSource,
    pub start: MusicalTime,
    pub len: MusicalTime,
    /// Read offset into the source material, in samples. Below zero, the clip
    /// begins that much before the recording does, and is silent until then.
    #[serde(default)]
    pub offset_samples: i64,

    #[serde(default)]
    pub gain_db: f32,
    /// Equal-power fade lengths; `ZERO` = no fade.
    #[serde(default)]
    pub fade_in: MusicalTime,
    #[serde(default)]
    pub fade_out: MusicalTime,

    /// Playback time ratio: `1.0` = unchanged.
    #[serde(default = "one")]
    pub stretch: f64,
    /// Playback pitch shift in semitones.
    #[serde(default)]
    pub pitch_semitones: f64,
    /// Play the source region backwards.
    #[serde(default)]
    pub reversed: bool,
    /// Which stretch algorithm renders `stretch`/`pitch_semitones`.
    #[serde(default)]
    pub algo: StretchAlgo,
    /// Where it begins or ends in the middle of a sound it is faded for a few
    /// milliseconds, so that it does not click, and so is what it was cut from
    /// or put against. What is recorded is. A clip of an older song is not, and
    /// sounds as it did.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub soft: bool,
    /// How carefully it is read between its samples where it plays at another
    /// speed or pitch, or `None` for however the song has it
    /// ([`Document::resampling`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resampling: Option<Care>,
    /// When what is in the recording is heard, where that is not as it was played.
    /// `offset_samples` is then a place in the recording as it is heard.
    #[serde(default, skip_serializing_if = "Timing::is_empty")]
    pub timing: Timing,
    /// How loud it is from one moment to the next, besides `gain_db`.
    #[serde(default, skip_serializing_if = "Levels::is_empty")]
    pub levels: Levels,

    /// `Some(g)` marks this clip as a take in comp group `g`. The one in
    /// [`Track::audio_clips`] is the *active* take; alternates sit in
    /// [`Track::takes`].
    #[serde(default)]
    pub comp: Option<CompId>,
    #[serde(default)]
    pub muted: bool,
    #[serde(default)]
    pub name: Option<String>,
}

/// `samples` at one rate, as the same time in samples at another.
pub fn recount(samples: i64, from: u32, to: u32) -> i64 {
    match from == to {
        true => samples,
        false => (samples as f64 * f64::from(to) / f64::from(from.max(1))).round() as i64,
    }
}

/// `serde` default for [`AudioClip::stretch`]: a missing field means "no
/// stretch" — 1.0, not the numeric default of 0.0, which would be a clip of zero
/// duration.
fn one() -> f64 {
    1.0
}

impl Clip {
    /// A new, empty MIDI clip.
    pub fn new(id: ClipId, start: MusicalTime, len: MusicalTime) -> Self {
        Self {
            id,
            start: start.at_least_zero(),
            len: len.at_least_zero(),
            notes: Vec::new(),
            comp: None,
            muted: false,
            name: None,
            made: None,
            link: None,
        }
    }
}

impl AudioClip {
    /// Where in the recording the piece of this clip from `start` to `until`
    /// begins to be read. `samples` is where a place in the song is, in samples.
    ///
    /// Read backwards, it is the *end* of the piece that is nearest to the
    /// beginning of the recording.
    pub fn offset_of(
        &self,
        start: MusicalTime,
        until: MusicalTime,
        samples: impl Fn(MusicalTime) -> u64,
    ) -> i64 {
        let (from, to) = match self.reversed {
            true => (until, self.start + self.len),
            false => (self.start, start),
        };
        let skipped = samples(to).saturating_sub(samples(from));
        self.offset_samples + (skipped as f64 * self.read_rate()).round() as i64
    }

    /// How many samples of the recording go by in one sample of the song.
    pub fn read_rate(&self) -> f64 {
        let pitched = match self.algo {
            StretchAlgo::Resample => 2f64.powf(self.pitch_semitones / 12.0),
            // The pitch is a thing of its own there, and takes no time.
            _ => 1.0,
        };
        pitched / self.stretch.max(1e-9)
    }

    /// Whether it is read between its samples, so that how carefully that is done
    /// can be heard. At its own speed and pitch it is a copy, and stretched at its
    /// own pitch it is put together out of pieces of itself.
    pub fn is_resampled(&self) -> bool {
        match self.algo {
            StretchAlgo::Resample => (self.read_rate() - 1.0).abs() >= 1e-9,
            _ => self.pitch_semitones != 0.0,
        }
    }

    /// A new audio clip at unity gain, no fades, no warp.
    pub fn new(
        id: ClipId,
        source: AudioSource,
        start: MusicalTime,
        len: MusicalTime,
        offset_samples: i64,
    ) -> Self {
        Self {
            id,
            source,
            start: start.at_least_zero(),
            len: len.at_least_zero(),
            offset_samples,
            gain_db: 0.0,
            fade_in: MusicalTime::ZERO,
            fade_out: MusicalTime::ZERO,
            stretch: 1.0,
            pitch_semitones: 0.0,
            reversed: false,
            algo: StretchAlgo::default(),
            soft: false,
            resampling: None,
            timing: Timing::default(),
            levels: Levels::default(),
            comp: None,
            muted: false,
            name: None,
        }
    }
}

/// What every clip has, whatever it holds.
///
/// The kind-agnostic verbs are written against this once, so a MIDI clip and an
/// audio clip cannot drift in what "move" or "mute" means. It is also the bound
/// [comping](crate::takes) is generic over.
pub(crate) trait ClipCommon {
    fn id(&self) -> ClipId;
    fn set_start(&mut self, at: MusicalTime);
    fn set_len(&mut self, len: MusicalTime);
    fn set_muted(&mut self, muted: bool);
    fn set_name(&mut self, name: Option<String>);
    fn comp(&self) -> Option<CompId>;
    fn set_comp(&mut self, comp: Option<CompId>);
    /// Have no notes in common with another clip, for one that is no longer on
    /// the timeline — see [`crate::links`].
    fn unlink(&mut self);
}

/// Implement [`ClipCommon`] for a type whose fields are named exactly like the
/// trait's accessors — which both clip kinds are, on purpose.
macro_rules! impl_clip_common {
    ($t:ty, $unlink:expr) => {
        impl ClipCommon for $t {
            fn id(&self) -> ClipId {
                self.id
            }
            fn set_start(&mut self, at: MusicalTime) {
                self.start = at;
            }
            fn set_len(&mut self, len: MusicalTime) {
                self.len = len;
            }
            fn set_muted(&mut self, muted: bool) {
                self.muted = muted;
            }
            fn set_name(&mut self, name: Option<String>) {
                self.name = name;
            }
            fn comp(&self) -> Option<CompId> {
                self.comp
            }
            fn set_comp(&mut self, comp: Option<CompId>) {
                self.comp = comp;
            }
            fn unlink(&mut self) {
                let unlink: fn(&mut Self) = $unlink;
                unlink(self)
            }
        }
    };
}
impl_clip_common!(Clip, |c| c.link = None);
impl_clip_common!(AudioClip, |_| {});

impl Track {
    /// The clip with this id, whatever kind it is, for the verbs that do not
    /// care.
    ///
    /// Only *active* clips are searched, not the take stashes — matching the
    /// reach of every other in-place clip verb. A stashed take's metadata is
    /// restored by the diff's take reconstruction, while it is transiently
    /// active.
    pub(crate) fn any_clip_mut(&mut self, clip: ClipId) -> Option<&mut dyn ClipCommon> {
        if let Some(c) = self.clips.find_mut(|c| c.id == clip) {
            return Some(c);
        }
        let audio = self.audio_clips.find_mut(|c| c.id == clip);
        audio.map(|c| c as &mut dyn ClipCommon)
    }
}

/// Timeline edits.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize, Commands)]
#[commands(domain = "clip", category = Clip)]
pub enum ClipCommand {
    AddMidi {
        track: TrackId,
        clip: ClipId,
        start: MusicalTime,
        len: MusicalTime,
    },
    AddAudio {
        track: TrackId,
        clip: ClipId,
        source: AudioSource,
        start: MusicalTime,
        len: MusicalTime,
        offset_samples: i64,
    },

    // Kind-agnostic: the id says which clip, never which kind.
    Remove {
        track: TrackId,
        clip: ClipId,
    },
    Move {
        track: TrackId,
        clip: ClipId,
        start: MusicalTime,
    },
    Resize {
        track: TrackId,
        clip: ClipId,
        len: MusicalTime,
    },
    #[cmd(title = "Mute/Unmute Clip")]
    SetMuted {
        track: TrackId,
        clip: ClipId,
        muted: bool,
    },
    /// `None` clears the name back to the default label.
    SetName {
        track: TrackId,
        clip: ClipId,
        name: Option<String>,
    },

    /// Say what a MIDI clip's notes were made from, or that it was nothing.
    /// The notes are not touched.
    SetRecipe {
        track: TrackId,
        clip: ClipId,
        made: Option<Box<Made>>,
    },

    /// Say which clips a MIDI clip has its notes in common with, or `None` for
    /// none. The notes are not touched.
    SetLink {
        track: TrackId,
        clip: ClipId,
        link: Option<LinkId>,
    },

    /// Have another recording where this one is. Where in it the clip begins, how long the
    /// clip is, and what was marked in the old recording are left as they are.
    #[cmd(title = "Put Another Recording in a Clip")]
    SetAudioSource {
        track: TrackId,
        clip: ClipId,
        source: AudioSource,
    },
    /// Change the read offset into the source material, in samples.
    SetAudioOffset {
        track: TrackId,
        clip: ClipId,
        offset_samples: i64,
    },
    /// Clip gain and equal-power fade lengths, together — they are one gesture
    /// in the arrange view and one undo step.
    SetAudioMix {
        track: TrackId,
        clip: ClipId,
        gain_db: f32,
        fade_in: MusicalTime,
        fade_out: MusicalTime,
    },
    SetAudioWarp {
        track: TrackId,
        clip: ClipId,
        stretch: f64,
        pitch_semitones: f64,
    },
    SetAudioReverse {
        track: TrackId,
        clip: ClipId,
        reversed: bool,
    },
    #[cmd(title = "Soften a Clip's Ends")]
    SetAudioSoft {
        track: TrackId,
        clip: ClipId,
        soft: bool,
    },
    #[cmd(title = "Set Stretch Algorithm")]
    SetAudioStretchAlgo {
        track: TrackId,
        clip: ClipId,
        algo: StretchAlgo,
    },
    /// How carefully this clip is read at another speed or pitch; `None` for as
    /// carefully as the song's others.
    #[cmd(title = "Set Clip Resampling")]
    SetAudioResampling {
        track: TrackId,
        clip: ClipId,
        care: Option<Care>,
    },
    /// Have what is in this clip's recording heard at other moments than it was played.
    #[cmd(title = "Set Clip Timing")]
    SetAudioTiming {
        track: TrackId,
        clip: ClipId,
        timing: Timing,
    },
    /// Draw the line that says how loud a recording is from one moment to the next.
    #[cmd(title = "Set the Volume Line of a Clip")]
    SetAudioLevels {
        track: TrackId,
        clip: ClipId,
        levels: Levels,
    },
    /// [`SetAudioResampling`](Self::SetAudioResampling) for every audio clip that does not
    /// say otherwise.
    #[cmd(title = "Set Project Resampling")]
    SetResampling {
        care: Care,
    },
}

/// What actually changed on the timeline.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum ClipEvent {
    MidiAdded {
        track: TrackId,
        clip: ClipId,
        start: MusicalTime,
        len: MusicalTime,
    },
    AudioAdded {
        track: TrackId,
        clip: ClipId,
        source: AudioSource,
        start: MusicalTime,
        len: MusicalTime,
        offset_samples: i64,
    },

    Removed {
        track: TrackId,
        clip: ClipId,
    },
    Moved {
        track: TrackId,
        clip: ClipId,
        start: MusicalTime,
    },
    Resized {
        track: TrackId,
        clip: ClipId,
        len: MusicalTime,
    },
    MutedChanged {
        track: TrackId,
        clip: ClipId,
        muted: bool,
    },
    NameChanged {
        track: TrackId,
        clip: ClipId,
        name: Option<String>,
    },

    RecipeChanged {
        track: TrackId,
        clip: ClipId,
        made: Option<Box<Made>>,
    },

    LinkChanged {
        track: TrackId,
        clip: ClipId,
        link: Option<LinkId>,
    },

    AudioSourceChanged {
        track: TrackId,
        clip: ClipId,
        source: AudioSource,
    },
    AudioOffsetChanged {
        track: TrackId,
        clip: ClipId,
        offset_samples: i64,
    },
    AudioMixChanged {
        track: TrackId,
        clip: ClipId,
        gain_db: f32,
        fade_in: MusicalTime,
        fade_out: MusicalTime,
    },
    AudioWarpChanged {
        track: TrackId,
        clip: ClipId,
        stretch: f64,
        pitch_semitones: f64,
    },
    AudioReverseChanged {
        track: TrackId,
        clip: ClipId,
        reversed: bool,
    },
    AudioSoftChanged {
        track: TrackId,
        clip: ClipId,
        soft: bool,
    },
    AudioStretchAlgoChanged {
        track: TrackId,
        clip: ClipId,
        algo: StretchAlgo,
    },
    AudioResamplingChanged {
        track: TrackId,
        clip: ClipId,
        care: Option<Care>,
    },
    AudioTimingChanged {
        track: TrackId,
        clip: ClipId,
        timing: Timing,
    },
    AudioLevelsChanged {
        track: TrackId,
        clip: ClipId,
        levels: Levels,
    },
    ResamplingChanged {
        care: Care,
    },
}

impl Document {
    pub(crate) fn apply_clip(&mut self, cmd: ClipCommand) -> Vec<Event> {
        use ClipCommand as C;
        use ClipEvent as E;
        match cmd {
            C::AddMidi {
                track,
                clip,
                start,
                len,
            } => {
                let Some(t) = self.track_mut(track) else {
                    return reject(format!("no such track {track}"));
                };
                if t.clips.iter().any(|c| c.id == clip) {
                    return reject(format!("clip {clip} already exists on track {track}"));
                }
                let c = Clip::new(clip, start, len);
                let (start, len) = (c.start, c.len);
                t.clips.push(c);
                vec![E::MidiAdded {
                    track,
                    clip,
                    start,
                    len,
                }
                .into()]
            }

            C::AddAudio {
                track,
                clip,
                source,
                start,
                len,
                offset_samples,
            } => {
                let Some(t) = self.track_mut(track) else {
                    return reject(format!("no such track {track}"));
                };
                if t.audio_clips.iter().any(|c| c.id == clip) {
                    return reject(format!("audio clip {clip} already exists on track {track}"));
                }
                let c = AudioClip::new(clip, source.clone(), start, len, offset_samples);
                let (start, len) = (c.start, c.len);
                t.audio_clips.push(c);
                vec![E::AudioAdded {
                    track,
                    clip,
                    source,
                    start,
                    len,
                    offset_samples,
                }
                .into()]
            }

            C::Remove { track, clip } => {
                let Some(t) = self.track_mut(track) else {
                    return reject(format!("no such track {track}"));
                };
                let Some(group) = t.remove_clip(clip) else {
                    return reject(format!("no such clip {clip} on track {track}"));
                };
                let mut events = vec![E::Removed { track, clip }.into()];
                // The active take is how its alternates are reached, so it takes
                // the whole group with it rather than orphaning them.
                if let Some(g) = group {
                    for take in t.drop_comp_group(g) {
                        events.push(TakeEvent::Deleted { track, take }.into());
                    }
                }
                events
            }

            C::Move { track, clip, start } => {
                let start = start.at_least_zero();
                match self.track_mut(track).and_then(|t| t.any_clip_mut(clip)) {
                    // A move keeps identity and z-order — the list is not touched.
                    Some(c) => c.set_start(start),
                    None => return reject(format!("no such clip {clip} on track {track}")),
                }
                vec![E::Moved { track, clip, start }.into()]
            }
            C::Resize { track, clip, len } => {
                let len = len.at_least_zero();
                match self.track_mut(track).and_then(|t| t.any_clip_mut(clip)) {
                    Some(c) => c.set_len(len),
                    None => return reject(format!("no such clip {clip} on track {track}")),
                }
                vec![E::Resized { track, clip, len }.into()]
            }
            C::SetMuted { track, clip, muted } => {
                match self.track_mut(track).and_then(|t| t.any_clip_mut(clip)) {
                    Some(c) => c.set_muted(muted),
                    None => return reject(format!("no such clip {clip} on track {track}")),
                }
                vec![E::MutedChanged { track, clip, muted }.into()]
            }
            C::SetName { track, clip, name } => {
                match self.track_mut(track).and_then(|t| t.any_clip_mut(clip)) {
                    Some(c) => c.set_name(name.clone()),
                    None => return reject(format!("no such clip {clip} on track {track}")),
                }
                vec![E::NameChanged { track, clip, name }.into()]
            }

            C::SetRecipe { track, clip, made } => {
                let t = self.track_mut(track);
                match t.and_then(|t| t.clips.find_mut(|c| c.id == clip)) {
                    Some(c) => c.made = made.clone(),
                    None => return reject(format!("no such MIDI clip {clip} on track {track}")),
                }
                vec![E::RecipeChanged { track, clip, made }.into()]
            }

            C::SetLink { track, clip, link } => {
                let t = self.track_mut(track);
                match t.and_then(|t| t.clips.find_mut(|c| c.id == clip)) {
                    Some(c) => c.link = link,
                    None => return reject(format!("no such MIDI clip {clip} on track {track}")),
                }
                vec![E::LinkChanged { track, clip, link }.into()]
            }

            C::SetAudioSource { track, clip, source } => {
                match self.track_mut(track).and_then(|t| t.audio_clip_mut(clip)) {
                    Some(c) => c.source = source.clone(),
                    None => return reject(format!("no such audio clip {clip} on track {track}")),
                }
                vec![E::AudioSourceChanged { track, clip, source }.into()]
            }
            C::SetAudioOffset {
                track,
                clip,
                offset_samples,
            } => {
                match self.track_mut(track).and_then(|t| t.audio_clip_mut(clip)) {
                    Some(c) => c.offset_samples = offset_samples,
                    None => return reject(format!("no such audio clip {clip} on track {track}")),
                }
                vec![E::AudioOffsetChanged {
                    track,
                    clip,
                    offset_samples,
                }
                .into()]
            }
            C::SetAudioMix {
                track,
                clip,
                gain_db,
                fade_in,
                fade_out,
            } => {
                if !gain_db.is_finite() {
                    return reject(format!("clip gain must be finite, got {gain_db}"));
                }
                let (fade_in, fade_out) = (fade_in.at_least_zero(), fade_out.at_least_zero());
                match self.track_mut(track).and_then(|t| t.audio_clip_mut(clip)) {
                    Some(c) => {
                        c.gain_db = gain_db;
                        c.fade_in = fade_in;
                        c.fade_out = fade_out;
                    }
                    None => return reject(format!("no such audio clip {clip} on track {track}")),
                }
                vec![E::AudioMixChanged {
                    track,
                    clip,
                    gain_db,
                    fade_in,
                    fade_out,
                }
                .into()]
            }
            C::SetAudioWarp {
                track,
                clip,
                stretch,
                pitch_semitones,
            } => {
                if !stretch.is_finite() || !pitch_semitones.is_finite() {
                    return reject("clip warp values must be finite".into());
                }
                // Clamped by the stretch crate, so the model never holds a ratio
                // the renderer would turn into an absurd buffer size.
                let warp = applause_stretch::Warp {
                    stretch,
                    pitch_semitones,
                }
                .sanitized();
                match self.track_mut(track).and_then(|t| t.audio_clip_mut(clip)) {
                    Some(c) => {
                        c.stretch = warp.stretch;
                        c.pitch_semitones = warp.pitch_semitones;
                    }
                    None => return reject(format!("no such audio clip {clip} on track {track}")),
                }
                vec![E::AudioWarpChanged {
                    track,
                    clip,
                    stretch: warp.stretch,
                    pitch_semitones: warp.pitch_semitones,
                }
                .into()]
            }
            C::SetAudioReverse {
                track,
                clip,
                reversed,
            } => {
                match self.track_mut(track).and_then(|t| t.audio_clip_mut(clip)) {
                    Some(c) => c.reversed = reversed,
                    None => return reject(format!("no such audio clip {clip} on track {track}")),
                }
                vec![E::AudioReverseChanged {
                    track,
                    clip,
                    reversed,
                }
                .into()]
            }
            C::SetAudioSoft { track, clip, soft } => {
                match self.track_mut(track).and_then(|t| t.audio_clip_mut(clip)) {
                    Some(c) => c.soft = soft,
                    None => return reject(format!("no such audio clip {clip} on track {track}")),
                }
                vec![E::AudioSoftChanged { track, clip, soft }.into()]
            }
            C::SetAudioStretchAlgo { track, clip, algo } => {
                match self.track_mut(track).and_then(|t| t.audio_clip_mut(clip)) {
                    Some(c) => c.algo = algo,
                    None => return reject(format!("no such audio clip {clip} on track {track}")),
                }
                vec![E::AudioStretchAlgoChanged { track, clip, algo }.into()]
            }
            C::SetAudioResampling { track, clip, care } => {
                match self.track_mut(track).and_then(|t| t.audio_clip_mut(clip)) {
                    Some(c) => c.resampling = care,
                    None => return reject(format!("no such audio clip {clip} on track {track}")),
                }
                vec![E::AudioResamplingChanged { track, clip, care }.into()]
            }
            C::SetAudioTiming { track, clip, timing } => {
                match self.track_mut(track).and_then(|t| t.audio_clip_mut(clip)) {
                    Some(c) => c.timing = timing.clone(),
                    None => return reject(format!("no such audio clip {clip} on track {track}")),
                }
                vec![E::AudioTimingChanged { track, clip, timing }.into()]
            }
            C::SetAudioLevels { track, clip, levels } => {
                match self.track_mut(track).and_then(|t| t.audio_clip_mut(clip)) {
                    Some(c) => c.levels = levels.clone(),
                    None => return reject(format!("no such audio clip {clip} on track {track}")),
                }
                vec![E::AudioLevelsChanged { track, clip, levels }.into()]
            }
            C::SetResampling { care } => {
                self.resampling = care;
                vec![E::ResamplingChanged { care }.into()]
            }
        }
    }

    pub(crate) fn fold_clip(&mut self, ev: &ClipEvent) {
        use ClipEvent as E;
        match ev {
            E::MidiAdded {
                track,
                clip,
                start,
                len,
            } => {
                if let Some(t) = self.track_mut(*track) {
                    if !t.clips.iter().any(|c| c.id == *clip) {
                        t.clips.push(Clip::new(*clip, *start, *len));
                    }
                }
            }
            E::AudioAdded {
                track,
                clip,
                source,
                start,
                len,
                offset_samples,
            } => {
                if let Some(t) = self.track_mut(*track) {
                    if !t.audio_clips.iter().any(|c| c.id == *clip) {
                        t.audio_clips.push(AudioClip::new(
                            *clip,
                            source.clone(),
                            *start,
                            *len,
                            *offset_samples,
                        ));
                    }
                }
            }
            // The comp-group cascade is *not* replayed here: `apply` emitted a
            // `TakeEvent::Deleted` per alternate, and folding those does it.
            E::Removed { track, clip } => {
                if let Some(t) = self.track_mut(*track) {
                    t.remove_clip(*clip);
                }
            }
            E::Moved { track, clip, start } => {
                if let Some(c) = self.track_mut(*track).and_then(|t| t.any_clip_mut(*clip)) {
                    c.set_start(*start);
                }
            }
            E::Resized { track, clip, len } => {
                if let Some(c) = self.track_mut(*track).and_then(|t| t.any_clip_mut(*clip)) {
                    c.set_len(*len);
                }
            }
            E::MutedChanged { track, clip, muted } => {
                if let Some(c) = self.track_mut(*track).and_then(|t| t.any_clip_mut(*clip)) {
                    c.set_muted(*muted);
                }
            }
            E::NameChanged { track, clip, name } => {
                if let Some(c) = self.track_mut(*track).and_then(|t| t.any_clip_mut(*clip)) {
                    c.set_name(name.clone());
                }
            }
            E::RecipeChanged { track, clip, made } => {
                let t = self.track_mut(*track);
                if let Some(c) = t.and_then(|t| t.clips.find_mut(|c| c.id == *clip)) {
                    c.made = made.clone();
                }
            }
            E::LinkChanged { track, clip, link } => {
                let t = self.track_mut(*track);
                if let Some(c) = t.and_then(|t| t.clips.find_mut(|c| c.id == *clip)) {
                    c.link = *link;
                }
            }
            E::AudioSourceChanged { track, clip, source } => {
                if let Some(c) = self.track_mut(*track).and_then(|t| t.audio_clip_mut(*clip)) {
                    c.source = source.clone();
                }
            }
            E::AudioOffsetChanged {
                track,
                clip,
                offset_samples,
            } => {
                if let Some(c) = self.track_mut(*track).and_then(|t| t.audio_clip_mut(*clip)) {
                    c.offset_samples = *offset_samples;
                }
            }
            E::AudioMixChanged {
                track,
                clip,
                gain_db,
                fade_in,
                fade_out,
            } => {
                if let Some(c) = self.track_mut(*track).and_then(|t| t.audio_clip_mut(*clip)) {
                    c.gain_db = *gain_db;
                    c.fade_in = *fade_in;
                    c.fade_out = *fade_out;
                }
            }
            E::AudioWarpChanged {
                track,
                clip,
                stretch,
                pitch_semitones,
            } => {
                if let Some(c) = self.track_mut(*track).and_then(|t| t.audio_clip_mut(*clip)) {
                    c.stretch = *stretch;
                    c.pitch_semitones = *pitch_semitones;
                }
            }
            E::AudioReverseChanged {
                track,
                clip,
                reversed,
            } => {
                if let Some(c) = self.track_mut(*track).and_then(|t| t.audio_clip_mut(*clip)) {
                    c.reversed = *reversed;
                }
            }
            E::AudioSoftChanged { track, clip, soft } => {
                if let Some(c) = self.track_mut(*track).and_then(|t| t.audio_clip_mut(*clip)) {
                    c.soft = *soft;
                }
            }
            E::AudioStretchAlgoChanged { track, clip, algo } => {
                if let Some(c) = self.track_mut(*track).and_then(|t| t.audio_clip_mut(*clip)) {
                    c.algo = *algo;
                }
            }
            E::AudioResamplingChanged { track, clip, care } => {
                if let Some(c) = self.track_mut(*track).and_then(|t| t.audio_clip_mut(*clip)) {
                    c.resampling = *care;
                }
            }
            E::AudioTimingChanged { track, clip, timing } => {
                if let Some(c) = self.track_mut(*track).and_then(|t| t.audio_clip_mut(*clip)) {
                    c.timing = timing.clone();
                }
            }
            E::AudioLevelsChanged { track, clip, levels } => {
                if let Some(c) = self.track_mut(*track).and_then(|t| t.audio_clip_mut(*clip)) {
                    c.levels = levels.clone();
                }
            }
            E::ResamplingChanged { care } => self.resampling = *care,
        }
    }
}

impl Track {
    /// Remove the clip with this id, of either kind, returning its comp group
    /// (`Some(None)` = it was removed and belonged to no group). `None` = there
    /// was no such clip.
    ///
    /// Shared by `apply` and `fold` so the two cannot disagree about which list
    /// a given id lives in.
    fn remove_clip(&mut self, clip: ClipId) -> Option<Option<CompId>> {
        if let Some(i) = self.clips.iter().position(|c| c.id == clip) {
            return Some(self.clips.remove(i).comp);
        }
        let i = self.audio_clips.iter().position(|c| c.id == clip)?;
        Some(self.audio_clips.remove(i).comp)
    }
}

// ---------------------------------------------------------------------------
// diff support
// ---------------------------------------------------------------------------

use crate::diff::emit;

/// Re-emit a rebuilt clip's non-default metadata. The `*Added` event carries
/// neither mute nor name, so without this a rebuild would silently drop them.
///
/// Also runs for a stashed take, which is transiently active when the take
/// reconstruction re-adds it — which is what makes a take's metadata round-trip.
pub(crate) fn emit_clip_meta(
    events: &mut Vec<Event>,
    work: &mut Document,
    track: TrackId,
    clip: ClipId,
    muted: bool,
    name: &Option<String>,
) {
    if muted {
        emit(
            events,
            work,
            ClipEvent::MutedChanged {
                track,
                clip,
                muted: true,
            }
            .into(),
        );
    }
    if name.is_some() {
        emit(
            events,
            work,
            ClipEvent::NameChanged {
                track,
                clip,
                name: name.clone(),
            }
            .into(),
        );
    }
}

/// The same for what only a clip of notes has.
pub(crate) fn emit_made(
    events: &mut Vec<Event>,
    work: &mut Document,
    track: TrackId,
    clip: ClipId,
    made: &Option<Box<Made>>,
) {
    if made.is_some() {
        let made = made.clone();
        emit(
            events,
            work,
            ClipEvent::RecipeChanged { track, clip, made }.into(),
        );
    }
}

/// And which other clips it has its notes in common with.
pub(crate) fn emit_link(
    events: &mut Vec<Event>,
    work: &mut Document,
    track: TrackId,
    clip: ClipId,
    link: Option<LinkId>,
) {
    if link.is_some() {
        emit(events, work, ClipEvent::LinkChanged { track, clip, link }.into());
    }
}

/// Diff how carefully the audio clips are read that do not say.
pub(crate) fn diff_resampling(events: &mut Vec<Event>, work: &mut Document, new: &Document) {
    if work.resampling != new.resampling {
        let care = new.resampling;
        emit(events, work, ClipEvent::ResamplingChanged { care }.into());
    }
}

/// Diff a track's MIDI clips.
///
/// If the *shape* matches — same ids in the same order, same comp tagging, same
/// take stash — each clip is diffed in place and the common edit stays a couple
/// of events. Any shape change rebuilds the list instead, because there is no
/// in-place verb for comp membership and a positional diff would have to guess
/// whether a clip moved or was replaced.
pub(crate) fn diff_clips(events: &mut Vec<Event>, work: &mut Document, id: TrackId, nt: &Track) {
    let wt = work.track(id).expect("track present").clone();
    let takes_match = wt.midi_takes == nt.midi_takes;
    let shape_matches = wt.clips.len() == nt.clips.len()
        && wt
            .clips
            .iter()
            .zip(&nt.clips)
            .all(|(a, b)| a.id == b.id && a.comp == b.comp)
        && takes_match;

    if shape_matches {
        for (i, nc) in nt.clips.iter().enumerate() {
            if !wt.clips.same_at(i, &nt.clips, i) {
                diff_clip_in_place(events, work, id, nc);
            }
        }
        return;
    }
    // Drop the stash first: the reconstruction below rebuilds it from scratch,
    // so anything left here would be a leftover with no mate in `new`.
    for take in wt.midi_takes.iter().map(|c| c.id).collect::<Vec<_>>() {
        emit(events, work, TakeEvent::Deleted { track: id, take }.into());
    }
    for clip in wt.clips.iter().map(|c| c.id).collect::<Vec<_>>() {
        emit(events, work, ClipEvent::Removed { track: id, clip }.into());
    }
    for nc in &nt.clips {
        emit(
            events,
            work,
            ClipEvent::MidiAdded {
                track: id,
                clip: nc.id,
                start: nc.start,
                len: nc.len,
            }
            .into(),
        );
        crate::note::diff_notes(events, work, id, nc);
        emit_clip_meta(events, work, id, nc.id, nc.muted, &nc.name);
        emit_made(events, work, id, nc.id, &nc.made);
        emit_link(events, work, id, nc.id, nc.link);
    }
    crate::takes::reconstruct_midi_takes(events, work, id, nt);
}

/// Diff one MIDI clip present in both: geometry, metadata, then its notes.
fn diff_clip_in_place(events: &mut Vec<Event>, work: &mut Document, track: TrackId, nc: &Clip) {
    let wc = work
        .track(track)
        .and_then(|t| t.clips.iter().find(|c| c.id == nc.id))
        .expect("clip present")
        .clone();
    if wc.start != nc.start {
        emit(
            events,
            work,
            ClipEvent::Moved {
                track,
                clip: nc.id,
                start: nc.start,
            }
            .into(),
        );
    }
    if wc.len != nc.len {
        emit(
            events,
            work,
            ClipEvent::Resized {
                track,
                clip: nc.id,
                len: nc.len,
            }
            .into(),
        );
    }
    if wc.muted != nc.muted {
        emit(
            events,
            work,
            ClipEvent::MutedChanged {
                track,
                clip: nc.id,
                muted: nc.muted,
            }
            .into(),
        );
    }
    if wc.name != nc.name {
        emit(
            events,
            work,
            ClipEvent::NameChanged {
                track,
                clip: nc.id,
                name: nc.name.clone(),
            }
            .into(),
        );
    }
    if wc.made != nc.made {
        let (clip, made) = (nc.id, nc.made.clone());
        emit(
            events,
            work,
            ClipEvent::RecipeChanged { track, clip, made }.into(),
        );
    }
    if wc.link != nc.link {
        let (clip, link) = (nc.id, nc.link);
        emit(events, work, ClipEvent::LinkChanged { track, clip, link }.into());
    }
    crate::note::diff_notes(events, work, track, nc);
}

/// Diff a track's audio clips — the [`diff_clips`] shape rule, plus `source` in
/// the identity (no verb changes a clip's source in place, so a changed source
/// is a different clip).
pub(crate) fn diff_audio_clips(
    events: &mut Vec<Event>,
    work: &mut Document,
    id: TrackId,
    nt: &Track,
) {
    let wt = work.track(id).expect("track present").clone();
    let takes_match = wt.takes == nt.takes;
    let shape_matches = wt.audio_clips.len() == nt.audio_clips.len()
        && wt
            .audio_clips
            .iter()
            .zip(&nt.audio_clips)
            .all(|(a, b)| a.id == b.id && a.comp == b.comp)
        && takes_match;

    if shape_matches {
        for (i, (wc, nc)) in wt.audio_clips.iter().zip(&nt.audio_clips).enumerate() {
            if !wt.audio_clips.same_at(i, &nt.audio_clips, i) {
                diff_audio_clip_in_place(events, work, id, wc, nc);
            }
        }
        return;
    }
    for take in wt.takes.iter().map(|c| c.id).collect::<Vec<_>>() {
        emit(events, work, TakeEvent::Deleted { track: id, take }.into());
    }
    for clip in wt.audio_clips.iter().map(|c| c.id).collect::<Vec<_>>() {
        emit(events, work, ClipEvent::Removed { track: id, clip }.into());
    }
    for nc in &nt.audio_clips {
        rebuild_audio_clip(events, work, id, nc);
    }
    crate::takes::reconstruct_takes(events, work, id, nt);
}

/// Emit the deltas between two versions of the same audio clip.
fn diff_audio_clip_in_place(
    events: &mut Vec<Event>,
    work: &mut Document,
    track: TrackId,
    wc: &AudioClip,
    nc: &AudioClip,
) {
    let clip = nc.id;
    if wc.start != nc.start {
        emit(
            events,
            work,
            ClipEvent::Moved {
                track,
                clip,
                start: nc.start,
            }
            .into(),
        );
    }
    if wc.len != nc.len {
        emit(
            events,
            work,
            ClipEvent::Resized {
                track,
                clip,
                len: nc.len,
            }
            .into(),
        );
    }
    if wc.source != nc.source {
        let source = nc.source.clone();
        emit(events, work, ClipEvent::AudioSourceChanged { track, clip, source }.into());
    }
    if wc.offset_samples != nc.offset_samples {
        emit(
            events,
            work,
            ClipEvent::AudioOffsetChanged {
                track,
                clip,
                offset_samples: nc.offset_samples,
            }
            .into(),
        );
    }
    if wc.gain_db != nc.gain_db || wc.fade_in != nc.fade_in || wc.fade_out != nc.fade_out {
        emit(
            events,
            work,
            ClipEvent::AudioMixChanged {
                track,
                clip,
                gain_db: nc.gain_db,
                fade_in: nc.fade_in,
                fade_out: nc.fade_out,
            }
            .into(),
        );
    }
    if wc.stretch != nc.stretch || wc.pitch_semitones != nc.pitch_semitones {
        emit(
            events,
            work,
            ClipEvent::AudioWarpChanged {
                track,
                clip,
                stretch: nc.stretch,
                pitch_semitones: nc.pitch_semitones,
            }
            .into(),
        );
    }
    if wc.reversed != nc.reversed {
        emit(
            events,
            work,
            ClipEvent::AudioReverseChanged {
                track,
                clip,
                reversed: nc.reversed,
            }
            .into(),
        );
    }
    if wc.soft != nc.soft {
        emit(events, work, ClipEvent::AudioSoftChanged { track, clip, soft: nc.soft }.into());
    }
    if wc.algo != nc.algo {
        emit(
            events,
            work,
            ClipEvent::AudioStretchAlgoChanged {
                track,
                clip,
                algo: nc.algo,
            }
            .into(),
        );
    }
    if wc.resampling != nc.resampling {
        let care = nc.resampling;
        let changed = ClipEvent::AudioResamplingChanged { track, clip, care };
        emit(events, work, changed.into());
    }
    if wc.timing != nc.timing {
        let timing = nc.timing.clone();
        let changed = ClipEvent::AudioTimingChanged { track, clip, timing };
        emit(events, work, changed.into());
    }
    if wc.levels != nc.levels {
        let levels = nc.levels.clone();
        let changed = ClipEvent::AudioLevelsChanged { track, clip, levels };
        emit(events, work, changed.into());
    }
    if wc.muted != nc.muted {
        emit(
            events,
            work,
            ClipEvent::MutedChanged {
                track,
                clip,
                muted: nc.muted,
            }
            .into(),
        );
    }
    if wc.name != nc.name {
        emit(
            events,
            work,
            ClipEvent::NameChanged {
                track,
                clip,
                name: nc.name.clone(),
            }
            .into(),
        );
    }
}

/// Re-add one audio clip and restore everything the add event does not carry.
///
/// Shared by the active-clip rebuild and the take reconstruction — and it has to
/// be, because `AudioAdded` always lands in `audio_clips`: a take is placed
/// there transiently and only then moved into the stash.
pub(crate) fn rebuild_audio_clip(
    events: &mut Vec<Event>,
    work: &mut Document,
    id: TrackId,
    nc: &AudioClip,
) {
    emit(
        events,
        work,
        ClipEvent::AudioAdded {
            track: id,
            clip: nc.id,
            source: nc.source.clone(),
            start: nc.start,
            len: nc.len,
            offset_samples: nc.offset_samples,
        }
        .into(),
    );
    if nc.gain_db != 0.0 || nc.fade_in != MusicalTime::ZERO || nc.fade_out != MusicalTime::ZERO {
        emit(
            events,
            work,
            ClipEvent::AudioMixChanged {
                track: id,
                clip: nc.id,
                gain_db: nc.gain_db,
                fade_in: nc.fade_in,
                fade_out: nc.fade_out,
            }
            .into(),
        );
    }
    if nc.stretch != 1.0 || nc.pitch_semitones != 0.0 {
        emit(
            events,
            work,
            ClipEvent::AudioWarpChanged {
                track: id,
                clip: nc.id,
                stretch: nc.stretch,
                pitch_semitones: nc.pitch_semitones,
            }
            .into(),
        );
    }
    if nc.reversed {
        emit(
            events,
            work,
            ClipEvent::AudioReverseChanged {
                track: id,
                clip: nc.id,
                reversed: true,
            }
            .into(),
        );
    }
    if nc.soft {
        let soft = ClipEvent::AudioSoftChanged { track: id, clip: nc.id, soft: true };
        emit(events, work, soft.into());
    }
    if nc.algo != StretchAlgo::default() {
        emit(
            events,
            work,
            ClipEvent::AudioStretchAlgoChanged {
                track: id,
                clip: nc.id,
                algo: nc.algo,
            }
            .into(),
        );
    }
    if nc.resampling.is_some() {
        let (track, clip, care) = (id, nc.id, nc.resampling);
        let changed = ClipEvent::AudioResamplingChanged { track, clip, care };
        emit(events, work, changed.into());
    }
    if !nc.timing.is_empty() {
        let (track, clip, timing) = (id, nc.id, nc.timing.clone());
        let changed = ClipEvent::AudioTimingChanged { track, clip, timing };
        emit(events, work, changed.into());
    }
    if !nc.levels.is_empty() {
        let (track, clip, levels) = (id, nc.id, nc.levels.clone());
        let changed = ClipEvent::AudioLevelsChanged { track, clip, levels };
        emit(events, work, changed.into());
    }
    emit_clip_meta(events, work, id, nc.id, nc.muted, &nc.name);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::track::{TrackCommand, TrackKind};

    const T: TrackId = TrackId(1);

    fn doc() -> Document {
        let mut d = Document::default();
        d.apply(TrackCommand::Add {
            id: T,
            kind: TrackKind::Audio,
            name: "audio".into(),
        });
        d
    }

    fn add_audio(d: &mut Document, clip: u64) {
        d.apply(ClipCommand::AddAudio {
            track: T,
            clip: ClipId(clip),
            source: AudioSource::Take(clip),
            start: MusicalTime::ZERO,
            len: MusicalTime::BEAT * 4,
            offset_samples: 0,
        });
    }

    #[test]
    fn one_move_verb_reaches_a_clip_of_either_kind() {
        // The point of the shared id pool: no caller has to know the kind.
        let mut d = doc();
        d.apply(ClipCommand::AddMidi {
            track: T,
            clip: ClipId(1),
            start: MusicalTime::ZERO,
            len: MusicalTime::BEAT,
        });
        add_audio(&mut d, 2);

        for clip in [1, 2] {
            d.apply(ClipCommand::Move {
                track: T,
                clip: ClipId(clip),
                start: MusicalTime::BEAT * 8,
            });
        }

        let t = d.track(T).unwrap();
        assert_eq!(t.clips[0].start, MusicalTime::BEAT * 8);
        assert_eq!(t.audio_clips[0].start, MusicalTime::BEAT * 8);
    }

    #[test]
    fn a_negative_position_is_clamped_not_rejected() {
        // Dragging a clip past zero is a gesture, not an error.
        let mut d = doc();
        add_audio(&mut d, 1);
        d.apply(ClipCommand::Move {
            track: T,
            clip: ClipId(1),
            start: MusicalTime(-500),
        });
        assert_eq!(d.track(T).unwrap().audio_clips[0].start, MusicalTime::ZERO);
    }

    #[test]
    fn warp_is_clamped_to_what_the_renderer_can_do() {
        let mut d = doc();
        add_audio(&mut d, 1);
        d.apply(ClipCommand::SetAudioWarp {
            track: T,
            clip: ClipId(1),
            stretch: 1e9,
            pitch_semitones: -400.0,
        });
        let c = &d.track(T).unwrap().audio_clips[0];
        assert_eq!((c.stretch, c.pitch_semitones), (10.0, -24.0));
    }

    #[test]
    fn a_non_finite_warp_is_refused_outright() {
        let mut d = doc();
        add_audio(&mut d, 1);
        let evs = d.apply(ClipCommand::SetAudioWarp {
            track: T,
            clip: ClipId(1),
            stretch: f64::NAN,
            pitch_semitones: 0.0,
        });
        assert!(matches!(evs.as_slice(), [Event::Rejected { .. }]));
        assert_eq!(d.track(T).unwrap().audio_clips[0].stretch, 1.0);
    }

    #[test]
    fn a_missing_stretch_field_loads_as_unchanged_not_as_zero() {
        // The serde default that matters: 0.0 would be a clip of no duration.
        let json = r#"{"id":1,"source":{"Take":1},"start":0,"len":1920}"#;
        let c: AudioClip = serde_json::from_str(json).unwrap();
        assert_eq!(c.stretch, 1.0);
        assert_eq!(c.algo, StretchAlgo::Resample);
    }
}
