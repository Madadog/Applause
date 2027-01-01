//! **The source park** — where a clip's audio is kept.
//!
//! The document names audio two ways: a file on disk, or a take captured this
//! run. Neither is samples. This turns both into [`Source`]s the compiler can
//! put in a program, keeps them while anything can still reach them, and lets
//! go when nothing can.
//!
//! # Three caches, one reason each
//!
//! * **Files.** Decoding a WAV is milliseconds; a recompile happens on every
//!   fader move. So a file is read once and shared by `Arc` — the same buffer
//!   behind every clip that plays it, in every program ever built from it.
//! * **Takes.** A finished recording arrives from the engine as samples with no
//!   home yet. It lives here until it is filed to disk, and the document refers
//!   to it by number meanwhile.
//! * **Renders.** A pitch-preserving stretch is expensive and deterministic —
//!   the definition of something to cache. Keyed by the whole request, because
//!   two clips on one take can be warped differently.
//!
//! And one more beside them: **files as they were recorded**, for the sampler.
//! It reads a recording at every pitch, and does that better once than after
//! somebody has already turned it to the session's rate. A file at that rate
//! is the same either way, and is kept once.
//!
//! # Collecting is by *reachability*, not by liveness
//!
//! A take reachable only through the undo stack has no clip on the timeline, and
//! freeing it would turn the redo that brings the clip back into silence. So the
//! root set is [`History::referenced_takes`](applause_model::History::referenced_takes)
//! — the union over undo, the document, and redo — and it is the caller that
//! supplies it, because only the caller knows how far back the user can go.
//!
//! # Long recordings are on the disk
//!
//! Once there is a good deal held, [`SourcePark::tend_long`] has the longest of it moved to
//! the disk, beside the song ([`crate::on_disk`]).
//!
//! # Stretched beside the song
//!
//! A clip that is stretched at its pitch takes longer to make than a frame, so
//! [`SourcePark::tend_warps`] has it done on a thread of its own, one clip at a
//! time, and says when one is there for the song to be compiled with. What is
//! wanted is asked afresh each time, so dragging an edge leaves no queue of clips
//! nobody stopped at.
//!
//! Meanwhile the clip is played from a render that has all of it, if there is one:
//! a clip that was cut in two goes on as it was. With none it is played as it was
//! before it was changed ([`SourcePark::meanwhile`]), or as a tape is if it was not
//! heard before. Whatever is written to a file waits for the clip's own
//! ([`SourcePark::settle_warps`]), and so does not depend on what was done before.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::Arc;

use applause_engine::{Source, StretchAlgo, Warp};

use crate::meanwhile::Meanwhile;
use crate::on_disk;
use crate::peaks::Peaks;
use applause_dsp::sampler::levels::Owned;
use applause_model::clip::{AudioClip, AudioSource, Care};
use applause_model::ids::ClipId;
use applause_model::list::Seen;
use applause_dsp::tune::hand::{self, Voice};
use applause_model::timing::Timing;
use applause_model::plugin::{BuiltinId, PluginRef};
use applause_model::track::Track;
use applause_model::Document;
use applause_plugin::Recording;

use crate::compile::{reads_on, Warped};
use crate::retimed::{self, Retimed};

/// What identifies a rendered warp: the region, the warp, the algorithm, and how
/// carefully it was read.
///
/// The `f64`s are compared by bit pattern, which is what makes this hashable and
/// is exactly right here — a warp that differs in the last bit is a different
/// render, and two warps that are bit-identical produce identical audio.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
struct RenderKey {
    source: SourceKey,
    offset: i64,
    len: u64,
    stretch: u64,
    pitch: u64,
    algo: u8,
    care: Care,
    timing: Held,
}

/// A [`Timing`] as a hash key, bit by bit.
type Held = (Vec<[u64; 2]>, Vec<[u64; 4]>);

fn held(timing: &Timing) -> Held {
    let held = match timing.in_time() {
        true => Vec::new(),
        false => (timing.held().iter()).map(|h| [h.at.to_bits(), h.to.to_bits()]).collect(),
    };
    let sung = timing.sung().iter().map(|s| {
        [s.from, s.to, s.by.into(), s.steady.into()].map(f64::to_bits)
    });
    (held, sung.collect())
}

/// [`AudioSource`] as a hash key. The model's type is compared, serialized and
/// diffed, which is why it isn't `Hash` itself.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
enum SourceKey {
    File(PathBuf),
    Take(u64),
}

impl From<&AudioSource> for SourceKey {
    fn from(source: &AudioSource) -> Self {
        match source {
            AudioSource::File(p) => SourceKey::File(p.clone()),
            AudioSource::Take(id) => SourceKey::Take(*id),
        }
    }
}

impl RenderKey {
    fn of(req: &Warped<'_>) -> Self {
        Self {
            source: req.source.into(),
            offset: req.offset,
            len: req.len,
            stretch: req.warp.stretch.to_bits(),
            pitch: req.warp.pitch_semitones.to_bits(),
            algo: req.algo as u8,
            // At its own pitch it is not read at another speed at all.
            care: match req.warp.pitch_semitones == 0.0 {
                true => Care::default(),
                false => req.care,
            },
            timing: held(req.timing),
        }
    }

    /// Where in this render a clip that wants `other` begins, if all of it is here,
    /// read as carefully as it wants or not.
    fn holds(&self, other: &Self) -> Option<i64> {
        let same = |k: &Self| (k.stretch, k.pitch, k.algo);
        if self.source != other.source || self.timing != other.timing || same(self) != same(other) {
            return None;
        }
        let further = (other.offset - self.offset) as f64 * f64::from_bits(self.stretch);
        let from = further.round() as i64;
        let over = from + other.len as i64 - self.len as i64;
        (from >= -ROUNDED && over <= ROUNDED).then_some(from.max(0))
    }
}

/// How many samples may be missing from either end of a render that a clip is
/// played from: where a clip is cut is rounded to a sample.
const ROUNDED: i64 = 2;

/// Every clip of `document` that is stretched at its pitch, whether that has been
/// done or not.
///
/// Clips that go on where the one before ends, as the two sides of a cut do, are
/// one here: stretched one by one they would not fit where they meet.
fn stretched(document: &Document, rate: u32) -> Vec<(RenderKey, Warped<'_>)> {
    let samples = |at| document.tempo.ticks_to_samples(at, rate);
    let counted = |at| document.tempo.ticks_to_samples(at, document.rate(rate));
    let mut all = Vec::new();
    for track in &document.tracks {
        let mut clips: Vec<&AudioClip> = track.audio_clips.iter().collect();
        clips.retain(|c| c.algo != StretchAlgo::Resample && !c.muted && !warp_of(c).is_identity());
        clips.sort_by_key(|c| c.start);
        let mut clips = clips.into_iter().peekable();
        while let Some(first) = clips.next() {
            let (mut last, mut offset) = (first, first.offset_samples);
            // How far each is from where it would be if none had been rounded.
            let off = |c: &AudioClip| {
                let read = document.offset_at(rate, c.offset_samples) as f64;
                let read = read * warp_of(c).stretch;
                match c.reversed {
                    true => read + samples(c.start + c.len) as f64,
                    false => read - samples(c.start) as f64,
                }
            };
            let (mut least, mut most) = (off(first), off(first));
            while let Some(next) = clips.peek().copied() {
                (least, most) = (least.min(off(next)), most.max(off(next)));
                let meets = last.start + last.len == next.start && most - least <= 1.0;
                let alike = document.resampling_of(last) == document.resampling_of(next);
                if !meets || !alike || !reads_on(last, next, counted) {
                    break;
                }
                offset = offset.min(next.offset_samples);
                last = next;
                clips.next();
            }
            let req = Warped {
                source: &first.source,
                offset: document.offset_at(rate, offset),
                len: samples(last.start + last.len).saturating_sub(samples(first.start)),
                warp: warp_of(first),
                algo: first.algo,
                care: document.resampling_of(first),
                timing: &first.timing,
            };
            if req.len > 0 {
                all.push((RenderKey::of(&req), req));
            }
        }
    }
    all
}

/// How a clip is stretched, within what can be.
fn warp_of(clip: &AudioClip) -> Warp {
    let (stretch, pitch_semitones) = (clip.stretch, clip.pitch_semitones);
    Warp {
        stretch,
        pitch_semitones,
    }
    .sanitized()
}

/// The recording of `clip` with its moments moved, where it has to be made for it.
fn to_retime(clip: &AudioClip) -> Option<(SourceKey, Held)> {
    let wanted = !clip.timing.is_plain() && !at_once(&warp_of(clip), clip.algo, &clip.timing);
    (wanted && !clip.muted).then(|| ((&clip.source).into(), held(&clip.timing)))
}

/// Whether a clip that is stretched so is stretched from its recording as it was made,
/// its moments moved on the way, and not from one that has them moved already. One whose
/// notes are sung otherwise has to have that done first.
fn at_once(warp: &Warp, algo: StretchAlgo, timing: &Timing) -> bool {
    timing.sung().is_empty() && !warp.is_identity() && algo == StretchAlgo::Spectral && warp.pitch_semitones == 0.0
}

/// What is to be made beside the song.
enum Job {
    /// A clip stretched, and what of.
    Stretch {
        key: RenderKey,
        whole: Arc<Source>,
        offset: i64,
        len: u64,
        warp: Warp,
        how: (StretchAlgo, Care),
        timing: Timing,
    },
    /// Listened to, for where something is struck in it.
    Listen { key: SourceKey, whole: Arc<Source> },
    /// Listened to, for the notes a voice sings in it.
    Sing { key: SourceKey, whole: Arc<Source> },
    /// A recording with its moments moved, and what was made of it before.
    Retime {
        key: (SourceKey, Held),
        whole: Arc<Source>,
        timing: Timing,
        before: Vec<Retimed>,
    },
}

/// What has been made.
enum Made {
    Render(RenderKey, Arc<Source>),
    Retimed((SourceKey, Held), Retimed),
    Struck(SourceKey, Vec<f64>),
    Heard(SourceKey, Arc<Voice>),
}

impl Job {
    fn stretch(key: RenderKey, req: Warped<'_>, whole: Arc<Source>) -> Self {
        Self::Stretch {
            key,
            whole,
            offset: req.offset,
            len: req.len,
            warp: req.warp,
            how: (req.algo, req.care),
            timing: req.timing.clone(),
        }
    }

    fn done(self, rate: u32) -> Made {
        match self {
            // Feed the stretcher only the region the clip plays: roughly
            // `len / stretch` source samples from the clip's offset. Rendering
            // the whole source would spend most of its time on material this
            // clip never reaches.
            Self::Stretch { key, whole, offset, len, warp, how, timing } => {
                let long = len as f64 / warp.stretch.max(1e-9);
                let made = match !timing.is_plain() && at_once(&warp, how.0, &timing) {
                    true => {
                        let all = retimed::cuts(&timing, whole.frames(), rate);
                        let part = retimed::part(&all, (offset, long), warp.stretch, len);
                        retimed::made(&whole, &part, rate, &[])
                    }
                    false => {
                        let long = long.ceil() as usize + 1;
                        slice(&whole, offset, long).warped(warp, how, rate as f32)
                    }
                };
                Made::Render(key, made)
            }
            Self::Listen { key, whole } => {
                let sides: Vec<&[f32]> = (0..whole.channels()).map(|c| whole.channel(c)).collect();
                let hits = applause_dsp::parts::stretch::hits::find(&sides, rate as f32);
                let hits = hits.into_iter().map(|at| at as f64 / f64::from(rate));
                Made::Struck(key, hits.collect())
            }
            Self::Retime { key, whole, timing, before } => {
                Made::Retimed(key, retimed::whole(whole, &timing, rate, &before))
            }
            Self::Sing { key, whole } => {
                let sides: Vec<&[f32]> = (0..whole.channels()).map(|c| whole.channel(c)).collect();
                Made::Heard(key, Arc::new(hand::voice(&sides, rate as f32)))
            }
        }
    }
}

/// This machine's cache for Applause: `$XDG_CACHE_HOME/applause`, else
/// `~/.cache/applause`, else the temp directory.
///
/// **Nothing in this crate calls these three by itself.** A [`Session`] keeps
/// to folders of its own until a program says it is the application on this
/// machine ([`Session::adopt_machine`]), so a test cannot write into the
/// developer's cache or read what their last crash left there.
///
/// [`Session`]: crate::Session
/// [`Session::adopt_machine`]: crate::Session::adopt_machine
pub fn cache_dir() -> PathBuf {
    let xdg = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute());
    let home = std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache"));
    xdg.or(home)
        .unwrap_or_else(std::env::temp_dir)
        .join("applause")
}

/// Where the application writes takes when a project is saved:
/// [`cache_dir`]`/takes`.
///
/// A cache, not the project: the package copies each file in, so what is here
/// is this machine's working copy and is safe to clear between sessions.
pub fn takes_dir() -> PathBuf {
    cache_dir().join("takes")
}

/// A folder of this process's own for the application to unpack `.applause`
/// archives into: [`cache_dir`]`/open/<pid>-<when>`.
///
/// **Its own**, because an open project's audio is read from where it was
/// unpacked for as long as it is open: two programs unpacking into one folder
/// — two windows, or the app and a test run — play and then *save* each
/// other's files. **In the cache** and not the temp directory, because unsaved
/// work is recovered through it: an autosaved copy names its audio where the
/// archive was unpacked, and a temp directory does not survive the reboot a
/// crash can come with.
pub fn unpack_dir() -> PathBuf {
    let when = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    cache_dir()
        .join("open")
        .join(format!("{}-{when}", std::process::id()))
}

/// A number for [`SourcePark::edition`] that has not been given out before.
fn another() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Relaxed)
}

/// The audio one session has.
pub struct SourcePark {
    sample_rate: u32,
    /// See [`SourcePark::edition`].
    edition: u64,
    /// The tracks whose files are all held, as they were when this was the
    /// edition.
    loaded: Option<(u64, Seen<Track>)>,
    files: HashMap<PathBuf, Arc<Source>>,
    /// Those that were recorded at another rate, at that one.
    recorded: HashMap<PathBuf, Arc<Owned>>,
    takes: BTreeMap<u64, Arc<Source>>,
    /// Takes that were made at another rate, as they were made: what they are at
    /// this one is worked out from that, however often it has changed.
    made: HashMap<u64, (u32, Arc<Source>)>,
    renders: HashMap<RenderKey, Arc<Source>>,
    /// Recordings with their moments moved.
    retimed: HashMap<(SourceKey, Held), Retimed>,
    /// Where something is struck in the recordings that were listened to, in seconds,
    /// and whether all of the song's are to be.
    struck: HashMap<SourceKey, Vec<f64>>,
    listening: bool,
    /// What is sung in those that somebody wanted to know it of, and the one that is
    /// wanted now.
    voices: HashMap<SourceKey, Arc<Voice>>,
    singing: Option<AudioSource>,
    /// What is being made beside the song.
    working: Option<Receiver<Made>>,
    /// Whether the song may want a clip stretched that is not.
    due: bool,
    /// What the clips that wait for that are played as.
    meanwhile: Meanwhile,
    /// What is being moved to the disk, and what comes of it.
    moving: Option<(Arc<Source>, Receiver<std::io::Result<Arc<Source>>>)>,
    /// The state of the park in which there was nothing more to move, or no room for it.
    moved: Option<u64>,
    /// How many samples are held before any are moved.
    pub(crate) enough: usize,
    /// Files that could not be read, so a recompile doesn't hit the disk again
    /// for each of them. Cleared by [`SourcePark::forget`].
    unreadable: HashMap<PathBuf, String>,
    /// What each held source *looks* like — see [`crate::peaks`]. Computed when
    /// the audio arrives rather than when a surface asks, so that drawing a
    /// waveform is a shared borrow and cannot be a decode.
    peaks: HashMap<SourceKey, Peaks>,
}

impl SourcePark {
    /// A park that will resample what it reads to `sample_rate`.
    pub fn new(sample_rate: u32) -> Self {
        Self {
            sample_rate,
            edition: another(),
            loaded: None,
            files: HashMap::new(),
            recorded: HashMap::new(),
            takes: BTreeMap::new(),
            made: HashMap::new(),
            renders: HashMap::new(),
            retimed: HashMap::new(),
            struck: HashMap::new(),
            voices: HashMap::new(),
            singing: None,
            listening: false,
            working: None,
            due: true,
            meanwhile: Meanwhile::default(),
            moving: None,
            moved: None,
            enough: on_disk::ENOUGH,
            unreadable: HashMap::new(),
            peaks: HashMap::new(),
        }
    }

    /// Which state of the park this is: another number after every change to
    /// what audio is here, and never one that any park has had before. So what
    /// was made of the audio is good for as long as the number is the same.
    pub fn edition(&self) -> u64 {
        self.edition
    }

    /// Move to another sample rate: files and renders are let go, to be read
    /// and made again at the new one, and takes are resampled.
    ///
    /// Takes cannot be let go. They are the only copy of a recording that has
    /// not been saved yet, and changing the soundcard must not lose them.
    pub fn retune(&mut self, sample_rate: u32) {
        let mut was = std::mem::replace(self, Self::new(sample_rate));
        self.enough = was.enough;
        self.recorded = was.recorded;
        for (take, source) in was.takes {
            let (rate, made) = was.made.remove(&take).unwrap_or((was.sample_rate, source));
            if rate == sample_rate {
                self.add_take(take, made);
                continue;
            }
            let channels = (0..made.channels())
                .map(|c| applause_audio_file::resample(made.channel(c), rate, sample_rate))
                .collect();
            self.add_take(take, Source::new(channels));
            self.made.insert(take, (rate, made));
        }
    }

    /// A take as it was made, and the rate it was made at.
    pub fn as_made(&self, take: u64) -> Option<(u32, Arc<Source>)> {
        let now = || Some((self.sample_rate, Arc::clone(self.takes.get(&take)?)));
        self.made.get(&take).cloned().or_else(now)
    }

    /// Whether sound is kept under this take's number.
    pub fn has_take(&self, take: u64) -> bool {
        self.takes.contains_key(&take)
    }

    /// Hand the park a finished recording's audio, under the take number the
    /// session minted for it.
    pub fn add_take(&mut self, take: u64, source: Arc<Source>) {
        self.edition = another();
        self.peaks.insert(SourceKey::Take(take), Peaks::of(&source));
        self.takes.insert(take, source);
        self.made.remove(&take);
    }

    /// The same for one that was made at another rate: it is kept as it was made, and
    /// resampled to be played.
    pub fn add_take_made_at(&mut self, take: u64, rate: u32, source: Arc<Source>) {
        if rate == self.sample_rate {
            return self.add_take(take, source);
        }
        let to = self.sample_rate;
        let side = |c| applause_audio_file::resample(source.channel(c), rate, to);
        self.add_take(take, Source::new((0..source.channels()).map(side).collect()));
        self.made.insert(take, (rate, source));
    }

    /// Let go of `take`, which was only there until the whole of it was.
    pub fn remove_take(&mut self, take: u64) {
        self.edition = another();
        self.peaks.remove(&SourceKey::Take(take));
        self.takes.remove(&take);
        self.made.remove(&take);
    }

    /// Hold `take`'s audio under `path` as well: it has just been written
    /// there, and the document is about to name the file instead of the take.
    /// The same samples, not a second read of them.
    pub fn bind(&mut self, take: u64, path: &Path) {
        let Some(source) = self.takes.get(&take) else {
            return;
        };
        let key = SourceKey::File(path.to_path_buf());
        if let Some(peaks) = self.peaks.get(&SourceKey::Take(take)).cloned() {
            self.peaks.insert(key, peaks);
        }
        self.files.insert(path.to_path_buf(), Arc::clone(source));
        self.edition = another();
    }

    /// What `source` looks like, if this park is holding it.
    ///
    /// `None` covers both "not loaded yet" and "the file is missing", and a
    /// caller draws the same thing for each: a clip with no waveform in it,
    /// which is exactly what an unreadable source sounds like.
    pub fn peaks(&self, source: &AudioSource) -> Option<&Peaks> {
        self.peaks.get(&SourceKey::from(source))
    }

    /// The audio for `source`, reading and caching a file the first time.
    pub fn get(&mut self, source: &AudioSource) -> Option<Arc<Source>> {
        match source {
            AudioSource::Take(id) => self.takes.get(id).map(Arc::clone),
            AudioSource::File(path) => self.file(path),
        }
    }

    /// The audio for `source` without touching the disk — the read-only lookup
    /// the compiler uses, so compiling stays a pure function of what the session
    /// already has.
    pub fn peek(&self, source: &AudioSource) -> Option<Arc<Source>> {
        match source {
            AudioSource::Take(id) => self.takes.get(id).map(Arc::clone),
            AudioSource::File(path) => self.files.get(path).map(Arc::clone),
        }
    }

    /// `source` with its moments heard when `timing` has them, if that has been made.
    pub fn retimed(&self, source: &AudioSource, timing: &Timing) -> Option<Arc<Source>> {
        let made = self.retimed.get(&(source.into(), held(timing)))?;
        Some(Arc::clone(&made.sound))
    }

    /// Whether the song's recordings are to be listened to for where something is struck
    /// in them, beside the song and after what is to be heard.
    pub fn listen(&mut self, on: bool) {
        self.due |= on && !self.listening;
        self.listening = on;
    }

    /// Where something is struck in `source`, in seconds, once that is known.
    pub fn struck(&self, source: &AudioSource) -> Option<&[f64]> {
        self.struck.get(&source.into()).map(Vec::as_slice)
    }

    /// What is sung in `source`, once that is known. Asked for, it is listened to beside
    /// the song, and after what is to be heard.
    pub fn voice(&mut self, source: &AudioSource) -> Option<Arc<Voice>> {
        if let Some(voice) = self.voices.get(&source.into()) {
            return Some(Arc::clone(voice));
        }
        if self.singing.as_ref() != Some(source) {
            self.singing = Some(source.clone());
            self.due = true;
        }
        None
    }

    /// The same, listened to here and now.
    pub fn voice_now(&mut self, source: &AudioSource) -> Option<Arc<Voice>> {
        if let Some(voice) = self.voices.get(&source.into()) {
            return Some(Arc::clone(voice));
        }
        let (key, whole) = (source.into(), self.get(source)?);
        self.put(Job::Sing { key, whole }.done(self.sample_rate));
        self.voices.get(&source.into()).cloned()
    }

    /// A recording to listen to, if there is one that is to be.
    fn to_hear(&self, document: &Document) -> Option<Job> {
        let wanted = self.singing.as_ref().and_then(|source| {
            let key = SourceKey::from(source);
            let whole = self.peek(source).filter(|_| !self.voices.contains_key(&key))?;
            Some(Job::Sing { key, whole })
        });
        if wanted.is_some() {
            return wanted;
        }
        let clips = document.tracks.iter().flat_map(|t| t.audio_clips.iter());
        clips.filter(|_| self.listening).find_map(|c| {
            let key = SourceKey::from(&c.source);
            let whole = self.peek(&c.source).filter(|_| !self.struck.contains_key(&key))?;
            Some(Job::Listen { key, whole })
        })
    }

    /// What a clip that asks for `req` is stretched from, if it is here.
    fn stretched_from(&self, req: &Warped<'_>) -> Option<Arc<Source>> {
        match req.timing.is_plain() || at_once(&req.warp, req.algo, req.timing) {
            true => self.peek(req.source),
            false => self.retimed(req.source, req.timing),
        }
    }

    /// What there is to do before `clip` has its recording with its moments moved.
    fn retiming(&self, clip: &AudioClip) -> Option<Job> {
        let key = to_retime(clip).filter(|key| !self.retimed.contains_key(key))?;
        let whole = self.peek(&clip.source)?;
        let same = self.retimed.iter().filter(|(k, _)| k.0 == key.0);
        let before = same.map(|(_, r)| r.clone()).collect();
        let timing = clip.timing.clone();
        Some(Job::Retime { key, whole, timing, before })
    }

    /// Put away what was made.
    fn put(&mut self, made: Made) {
        match made {
            Made::Render(key, sound) => drop(self.renders.insert(key, sound)),
            Made::Retimed(key, made) => drop(self.retimed.insert(key, made)),
            // Nothing that is played has to do with it.
            Made::Struck(key, hits) => return drop(self.struck.insert(key, hits)),
            Made::Heard(key, voice) => return drop(self.voices.insert(key, voice)),
        }
        self.edition = another();
    }

    /// A finished render for `req`, if one has been made, and where in it to begin:
    /// its own, or until there is that one another that has all of it.
    pub fn render(&self, req: &Warped<'_>) -> Option<(Arc<Source>, i64)> {
        let key = RenderKey::of(req);
        if let Some(own) = self.renders.get(&key) {
            return Some((Arc::clone(own), 0));
        }
        let all = self.renders.iter();
        let holding = all.filter_map(|(had, render)| Some((had.holds(&key)?, had, render)));
        // One that is read as this is to be, and of those the one that is least
        // longer than it has to be.
        let (from, _, render) =
            holding.min_by_key(|(from, had, _)| (had.care != key.care, had.len, *from))?;
        Some((Arc::clone(render), from))
    }

    /// Read every file `document` refers to that isn't loaded yet.
    ///
    /// Returns the sources it could not read, with the reason — a project opened
    /// from a drive that isn't plugged in should say so, not play silence.
    pub fn load(&mut self, document: &Document) -> Vec<(PathBuf, String)> {
        self.due = true;
        let mut meanwhile = std::mem::take(&mut self.meanwhile);
        meanwhile.changed();
        let mut failed = Vec::new();
        let before = self.loaded.take().filter(|(edition, _)| *edition == self.edition);
        for (i, track) in document.strips().enumerate() {
            let there = |(_, seen): &(_, Seen<Track>)| seen.same_at(i, &document.tracks, i);
            if before.as_ref().is_some_and(there) {
                continue;
            }
            let ours = as_recorded(track);
            for source in track.audio_sources() {
                let AudioSource::File(path) = source else {
                    continue;
                };
                if self.files.contains_key(path) {
                    continue;
                }
                let own = ours.iter().any(|o| o.as_ptr_range().contains(&(source as *const _)));
                let there = match own {
                    true => self.recorded.contains_key(path) || self.as_recorded(path),
                    false => self.file(path).is_some(),
                };
                if !there {
                    if let Some(why) = self.unreadable.get(path) {
                        failed.push((path.clone(), why.clone()));
                    }
                }
            }
            meanwhile.note(&track.audio_clips, |clip| self.ready(document, clip));
        }
        self.meanwhile = meanwhile;
        self.end_waits(document);
        if failed.is_empty() {
            self.loaded = Some((self.edition, Seen::of(&document.tracks)));
        }
        failed
    }

    /// Have the clips heard as they are now that waited for what is there now.
    fn end_waits(&mut self, document: &Document) {
        let mut meanwhile = std::mem::take(&mut self.meanwhile);
        if meanwhile.end(|clip| self.ready(document, clip)) {
            self.edition = another();
        }
        self.meanwhile = meanwhile;
    }

    /// Whether `clip` can be played as it is to be heard: it is stretched already, or
    /// need not be, or never will be because there is no sound for it.
    fn ready(&self, document: &Document, clip: &AudioClip) -> bool {
        let warp = warp_of(clip);
        let as_it_is = clip.algo == StretchAlgo::Resample || warp.is_identity();
        if clip.muted || self.peek(&clip.source).is_none() {
            return true;
        }
        let there = to_retime(clip).is_none_or(|key| self.retimed.contains_key(&key));
        if as_it_is || !there {
            return there;
        }
        let samples = |at| document.tempo.ticks_to_samples(at, self.sample_rate);
        let req = Warped {
            source: &clip.source,
            offset: document.offset_at(self.sample_rate, clip.offset_samples),
            len: samples(clip.start + clip.len).saturating_sub(samples(clip.start)),
            warp,
            algo: clip.algo,
            care: document.resampling_of(clip),
            timing: &clip.timing,
        };
        req.len == 0 || self.render(&req).is_some()
    }

    /// What `clip` is played as while it waits to be stretched, if it does: what it was
    /// before it was changed.
    pub fn meanwhile(&self, clip: ClipId) -> Option<&AudioClip> {
        self.meanwhile.of(clip)
    }

    /// Render every pitch-preserving warp `document` asks for and hasn't got.
    ///
    /// Mandatory before an offline bounce: without it the render would be
    /// racing a faster-than-realtime playback it cannot win, and the bounce
    /// would non-deterministically capture the varispeed fallback instead.
    pub fn render_warps(&mut self, document: &Document) {
        for clip in document.tracks.iter().flat_map(|t| t.audio_clips.iter()) {
            if to_retime(clip).is_some() {
                self.get(&clip.source);
            }
            if let Some(job) = self.retiming(clip) {
                self.put(job.done(self.sample_rate));
            }
        }
        for (key, req) in stretched(document, self.sample_rate) {
            if self.renders.contains_key(&key) {
                continue;
            }
            self.get(req.source);
            let Some(whole) = self.stretched_from(&req) else {
                continue;
            };
            self.put(Job::stretch(key, req, whole).done(self.sample_rate));
        }
        self.end_waits(document);
    }

    /// [`render_warps`](Self::render_warps), and let go of every render that
    /// `document` does not ask for itself, so that what it sounds like does not
    /// depend on what it was before.
    pub fn settle_warps(&mut self, document: &Document) {
        self.render_warps(document);
        self.keep_only(document, stretched(document, self.sample_rate));
    }

    /// Let go of every render but these.
    fn keep_only(&mut self, document: &Document, all: Vec<(RenderKey, Warped<'_>)>) {
        let used: HashSet<_> = all.into_iter().map(|(key, _)| key).collect();
        let clips = document.tracks.iter().flat_map(|t| t.audio_clips.iter());
        let moved: HashSet<_> = clips.filter_map(to_retime).collect();
        let had = (self.renders.len(), self.retimed.len());
        self.renders.retain(|key, _| used.contains(key));
        self.retimed.retain(|key, _| moved.contains(key));
        if (self.renders.len(), self.retimed.len()) != had {
            self.edition = another();
        }
    }

    /// Have the clips of `document` stretched that are not yet, beside the song: to
    /// be called often. Whether one has been finished, in which case the song has to
    /// be compiled again to have it.
    pub fn tend_warps(&mut self, document: &Document) -> bool {
        let landed = self.landed();
        if self.due && self.working.is_none() {
            let all = stretched(document, self.sample_rate);
            match self.next(document, &all).or_else(|| self.to_hear(document)) {
                Some(job) => self.start(job),
                None => {
                    self.due = false;
                    // A clip whose edge is dragged has another render for every
                    // place it stopped at.
                    self.keep_only(document, all);
                }
            }
        }
        landed
    }

    /// Whether a clip is being stretched, or may have to be.
    pub fn stretching(&self) -> bool {
        self.due || self.working.is_some()
    }

    /// The clip to stretch next: one that is played as a tape is until then, before
    /// one that has a render of another clip to go on with.
    fn next(&self, document: &Document, all: &[(RenderKey, Warped<'_>)]) -> Option<Job> {
        let mut clips = document.tracks.iter().flat_map(|t| t.audio_clips.iter());
        if let Some(job) = clips.find_map(|c| self.retiming(c)) {
            return Some(job);
        }
        let mut missing = all.iter().filter(|(key, req)| {
            !self.renders.contains_key(key) && self.stretched_from(req).is_some()
        });
        let first = missing.clone().find(|(_, req)| self.render(req).is_none());
        let (key, req) = first.or_else(|| missing.next())?;
        Some(Job::stretch(key.clone(), *req, self.stretched_from(req)?))
    }

    fn start(&mut self, job: Job) {
        let (tx, rx) = std::sync::mpsc::channel();
        let rate = self.sample_rate;
        let work = move || {
            let _ = tx.send(job.done(rate));
        };
        // No thread to be had, no stretch: it is played as it is until something is
        // changed.
        let named = std::thread::Builder::new().name("clip-stretch".into());
        match named.spawn(work).is_ok() {
            true => self.working = Some(rx),
            false => self.due = false,
        }
    }

    fn landed(&mut self) -> bool {
        let Some(rx) = &self.working else {
            return false;
        };
        let done = match rx.try_recv() {
            Ok(done) => Some(done),
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => None,
        };
        self.working = None;
        let Some(made) = done else {
            // It would only go wrong again, until something is changed.
            self.due = false;
            return false;
        };
        let heard = !matches!(made, Made::Struck(..));
        self.put(made);
        heard
    }

    /// Every recording and render there is, each as often as it is kept.
    fn all(&self) -> impl Iterator<Item = &Arc<Source>> {
        let made = self.made.values().map(|(_, s)| s);
        self.files.values().chain(self.takes.values()).chain(made).chain(self.renders.values())
    }

    /// How many samples of them are held in memory.
    pub fn holding(&self) -> usize {
        let mut seen = HashSet::new();
        self.all().filter(|s| seen.insert(Arc::as_ptr(s))).map(|s| on_disk::holds(s)).sum()
    }

    /// If more is held than need be, have the longest recording of it moved to a file in `dir`,
    /// beside the song: to be called often. Whether one has been, in which case the song has to
    /// be compiled again for the other to be let go of.
    pub fn tend_long(&mut self, dir: &Path) -> bool {
        if let Some((was, there)) = &self.moving {
            let there = match there.try_recv() {
                Err(TryRecvError::Empty) => return false,
                Err(TryRecvError::Disconnected) => None,
                Ok(there) => there.ok(),
            };
            let was = Arc::clone(was);
            self.moving = None;
            let Some(there) = there else {
                // No room there either. It is held, as it was.
                self.moved = Some(self.edition);
                return false;
            };
            let made = self.made.values_mut().map(|(_, s)| s);
            let all = self.files.values_mut().chain(self.takes.values_mut());
            for kept in all.chain(made).chain(self.renders.values_mut()) {
                if Arc::ptr_eq(kept, &was) {
                    *kept = Arc::clone(&there);
                }
            }
            self.edition = another();
            return true;
        }
        if self.moved == Some(self.edition) {
            return false;
        }
        let longest = self.all().max_by_key(|s| on_disk::holds(s));
        let wanted = longest.filter(|l| self.holding() > self.enough && on_disk::holds(l) >= self.enough / 32);
        let Some(source) = wanted.cloned() else {
            self.moved = Some(self.edition);
            return false;
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let (theirs, dir) = (Arc::clone(&source), dir.to_path_buf());
        let work = move || {
            let _ = tx.send(on_disk::moved(&theirs, &dir));
        };
        match std::thread::Builder::new().name("to the disk".into()).spawn(work).is_ok() {
            true => self.moving = Some((source, rx)),
            false => self.moved = Some(self.edition),
        }
        false
    }

    /// Drop everything nothing can reach any more.
    ///
    /// `reachable_takes` is the caller's root set — for a session with undo,
    /// that is every take the *history* can reach, not merely the ones on the
    /// timeline. Files are collected by what the document still names.
    pub fn collect(&mut self, document: &Document, reachable_takes: &[u64]) {
        let held = (self.held(), self.recorded.len());
        let keep: HashSet<u64> = reachable_takes.iter().copied().collect();
        self.takes.retain(|id, _| keep.contains(id));
        self.made.retain(|id, _| keep.contains(id));

        let mut paths = HashSet::new();
        for track in document.strips() {
            for source in track.audio_sources() {
                if let AudioSource::File(p) = source {
                    paths.insert(p.clone());
                }
            }
        }
        self.files.retain(|p, _| paths.contains(p));
        self.recorded.retain(|p, _| paths.contains(p));
        self.unreadable.retain(|p, _| paths.contains(p));

        // A summary outlives neither, either: it is as big as the audio it
        // describes divided by `peaks::BUCKET`, which is not nothing.
        let takes = &self.takes;
        let files = &self.files;
        self.peaks.retain(|key, _| match key {
            SourceKey::Take(id) => takes.contains_key(id),
            SourceKey::File(p) => files.contains_key(p),
        });

        // A render outlives neither its source nor its reason to exist.
        let takes = &self.takes;
        let files = &self.files;
        self.renders.retain(|key, _| match &key.source {
            SourceKey::Take(id) => takes.contains_key(id),
            SourceKey::File(p) => files.contains_key(p),
        });
        let there = |source: &SourceKey| match source {
            SourceKey::Take(id) => takes.contains_key(id),
            SourceKey::File(p) => files.contains_key(p),
        };
        self.retimed.retain(|(source, _), _| there(source));
        self.struck.retain(|source, _| there(source));
        self.voices.retain(|source, _| there(source));
        self.meanwhile.forget_gone(document);
        if (self.held(), self.recorded.len()) != held {
            self.edition = another();
        }
    }

    /// Why `path` could not be read, if it could not.
    pub fn why(&self, path: &Path) -> Option<&str> {
        self.unreadable.get(path).map(String::as_str)
    }

    /// Forget a file, so the next request re-reads it — after the user has
    /// plugged the drive in, or replaced the take.
    pub fn forget(&mut self, path: &Path) {
        self.peaks.remove(&SourceKey::File(path.to_path_buf()));
        self.files.remove(path);
        self.recorded.remove(path);
        self.unreadable.remove(path);
        self.renders
            .retain(|key, _| key.source != SourceKey::File(path.to_path_buf()));
        self.retimed
            .retain(|key, _| key.0 != SourceKey::File(path.to_path_buf()));
        self.struck.remove(&SourceKey::File(path.to_path_buf()));
        self.voices.remove(&SourceKey::File(path.to_path_buf()));
        self.edition = another();
    }

    /// How many sources are held, as (files, takes, renders) — for a status
    /// line, and for a test that wants to see collection happen.
    pub fn held(&self) -> (usize, usize, usize) {
        (self.files.len(), self.takes.len(), self.renders.len())
    }

    /// Read a file, resampling it to the session's rate, and cache it.
    fn file(&mut self, path: &Path) -> Option<Arc<Source>> {
        if let Some(source) = self.files.get(path) {
            return Some(Arc::clone(source));
        }
        let (channels, rate) = self.read(path)?;
        // Channel-counted from here on: a stereo file stays stereo, and mono is
        // the one-channel case rather than the only case.
        let channels = channels
            .into_iter()
            .map(|c| applause_audio_file::resample(&c, rate, self.sample_rate))
            .collect();
        Some(self.keep(path, channels))
    }

    /// Keep what was read from a file, at the session's rate.
    fn keep(&mut self, path: &Path, channels: Vec<Vec<f32>>) -> Arc<Source> {
        let source = Source::new(channels);
        self.peaks
            .insert(SourceKey::File(path.to_path_buf()), Peaks::of(&source));
        self.files.insert(path.to_path_buf(), Arc::clone(&source));
        self.edition = another();
        source
    }

    /// Read a file and keep it as it was recorded, and say whether it could be.
    fn as_recorded(&mut self, path: &Path) -> bool {
        let Some((channels, rate)) = self.read(path) else {
            return false;
        };
        if rate == self.sample_rate {
            self.keep(path, channels);
        } else {
            let rate = rate as f32;
            let sound = Arc::new(Owned { channels, rate });
            self.recorded.insert(path.to_path_buf(), sound);
        }
        true
    }

    /// A file's samples and their rate, unless it could not be read now or
    /// before.
    fn read(&mut self, path: &Path) -> Option<(Vec<Vec<f32>>, u32)> {
        if self.unreadable.contains_key(path) {
            return None;
        }
        match applause_audio_file::read_channels(path) {
            Ok(read) => Some(read),
            Err(why) => {
                self.unreadable.insert(path.to_path_buf(), why.to_string());
                None
            }
        }
    }

    /// The recording `plugin` is given for `source`, if this park is holding
    /// it: at the session's rate, or as it was recorded if that is how it reads
    /// one.
    pub fn heard_by(&self, plugin: &PluginRef, source: &AudioSource) -> Option<Arc<dyn Recording>> {
        if !wants_as_recorded(plugin) {
            return self.peek(source).map(|s| s as Arc<dyn Recording>);
        }
        let kept = match source {
            AudioSource::File(path) => self.recorded.get(path),
            AudioSource::Take(_) => None,
        };
        match kept {
            Some(sound) => Some(sound.clone()),
            None => {
                let sound = self.peek(source)?;
                let rate = self.sample_rate as f32;
                Some(Arc::new(AtRate { sound, rate }))
            }
        }
    }
}

/// Whether a plugin reads recordings at the rate they were made at.
fn wants_as_recorded(plugin: &PluginRef) -> bool {
    *plugin == PluginRef::Builtin(BuiltinId::Sampler)
}

/// The recordings of those plugins on `track` that do.
fn as_recorded(track: &Track) -> Vec<&[AudioSource]> {
    let plugins = track.instrument.iter().chain(&track.fx);
    let those = plugins.filter(|p| wants_as_recorded(&p.plugin));
    those.map(|p| &p.sounds[..]).collect()
}

/// A recording that is at the session's rate, saying so.
struct AtRate {
    sound: Arc<Source>,
    rate: f32,
}

impl Recording for AtRate {
    fn channels(&self) -> usize {
        self.sound.channels()
    }

    fn frames(&self) -> usize {
        self.sound.frames()
    }

    fn channel(&self, c: usize) -> &[f32] {
        match c < self.sound.channels() {
            true => self.sound.channel(c),
            false => &[],
        }
    }

    fn rate(&self) -> f32 {
        self.rate
    }
}

/// `len` frames of `source` from `offset`, as a source of its own. Short if the
/// region runs past the end, which is what a clip reading past its material
/// should do — end, rather than repeat. What is asked for from before it begins
/// is silence.
fn slice(source: &Source, offset: i64, len: usize) -> Arc<Source> {
    let before = (offset.min(0).unsigned_abs() as usize).min(len);
    let offset = offset.max(0) as usize;
    let end = (offset + len - before).min(source.frames());
    let from = offset.min(end);
    Source::new(
        (0..source.channels())
            .map(|c| {
                let mut out = vec![0.0; before];
                out.extend_from_slice(&source.channel(c)[from..end]);
                out
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_model::ids::{ClipId, TrackId};
    use applause_model::track::{Track, TrackKind};
    use applause_time::{MusicalTime, TempoMap};

    /// A folder of this test's own, removed as its thread ends — see the
    /// helper of the same name in `tests/session.rs`.
    fn scratch(tag: &str) -> PathBuf {
        thread_local! {
            static ROOT: tempfile::TempDir = tempfile::Builder::new()
                .prefix("applause-sources-")
                .tempdir()
                .expect("a scratch folder");
        }
        let dir = ROOT.with(|root| root.path().join(tag));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("scratch dir");
        dir
    }

    fn document(clips: Vec<AudioClip>) -> Document {
        let mut track = Track::new(TrackId(1), TrackKind::Audio, "t".into());
        track.audio_clips = clips.into();
        Document {
            tracks: vec![track].into(),
            ..Document::default()
        }
    }

    fn clip(id: u64, source: AudioSource) -> AudioClip {
        AudioClip::new(ClipId(id), source, MusicalTime::ZERO, MusicalTime::BEAT, 0)
    }

    #[test]
    fn a_file_is_read_once_and_shared() {
        let dir = scratch("read-once");
        let path = dir.join("vox.wav");
        applause_audio_file::write(&path, &[0.5; 100], 48_000).expect("write");

        let mut park = SourcePark::new(48_000);
        let source = AudioSource::File(path.clone());
        let first = park.get(&source).expect("read");
        let second = park.get(&source).expect("cached");
        assert!(
            Arc::ptr_eq(&first, &second),
            "the same buffer, not a second decode"
        );
        assert_eq!(first.frames(), 100);
    }

    /// A stereo file arrives stereo. The park is the last place this could be
    /// quietly lost.
    #[test]
    fn a_stereo_file_keeps_its_sides() {
        let dir = scratch("stereo");
        let path = dir.join("stereo.wav");
        applause_audio_file::write_stereo(&path, &[0.7; 64], &[-0.7; 64], 48_000).expect("write");

        let mut park = SourcePark::new(48_000);
        let source = park.get(&AudioSource::File(path)).expect("read");
        assert_eq!(source.channels(), 2);
        let (l, r) = source.frame(0);
        assert!(l > 0.6 && r < -0.6, "the sides survived: {l} {r}");
    }

    /// A file recorded at another rate is brought to the session's, or every
    /// clip on it would play at the wrong speed.
    #[test]
    fn a_file_at_another_rate_is_resampled_to_the_sessions() {
        let dir = scratch("resample");
        let path = dir.join("44k.wav");
        applause_audio_file::write(&path, &[0.5; 44_100], 44_100).expect("write");

        let mut park = SourcePark::new(48_000);
        let source = park.get(&AudioSource::File(path)).expect("read");
        assert_eq!(source.frames(), 48_000, "one second is one second");
    }

    #[test]
    fn a_file_that_cannot_be_read_is_reported_and_not_retried() {
        let dir = scratch("missing");
        let path = dir.join("gone.wav");
        let mut park = SourcePark::new(48_000);

        let failed = park.load(&document(vec![clip(1, AudioSource::File(path.clone()))]));
        assert_eq!(
            failed.len(),
            1,
            "the session can say what is missing: {failed:?}"
        );
        assert!(park.get(&AudioSource::File(path.clone())).is_none());

        // Now it appears. The park has to be told, because it deliberately
        // stopped asking.
        applause_audio_file::write(&path, &[0.25; 10], 48_000).expect("write");
        assert!(
            park.get(&AudioSource::File(path.clone())).is_none(),
            "still remembered as gone"
        );
        park.forget(&path);
        assert!(
            park.get(&AudioSource::File(path)).is_some(),
            "and now it reads"
        );
    }

    #[test]
    fn a_take_that_has_been_at_another_rate_comes_back_as_it_was() {
        let mut park = SourcePark::new(48_000);
        let sound: Vec<f32> = (0..4_800).map(|i| (i as f32 * 0.9).sin()).collect();
        park.add_take(1, Source::new(vec![sound.clone()]));
        park.retune(22_050);
        park.retune(44_100);
        let take = AudioSource::Take(1);
        assert_eq!(park.get(&take).unwrap().frames(), 4_410);
        let (rate, made) = park.as_made(1).unwrap();
        assert_eq!((rate, made.channel(0)), (48_000, &sound[..]));
        park.retune(48_000);
        assert_eq!(park.get(&take).unwrap().channel(0), &sound[..]);
    }

    #[test]
    fn a_take_lives_here_until_the_history_can_no_longer_reach_it() {
        let mut park = SourcePark::new(48_000);
        park.add_take(1, Source::mono(vec![0.5; 10]));
        park.add_take(2, Source::mono(vec![0.25; 10]));
        assert_eq!(park.held().1, 2);

        let doc = document(vec![clip(1, AudioSource::Take(1))]);

        // Take 2 is not on the timeline — but it is still reachable by undo, so
        // the caller keeps it in the root set and it stays.
        park.collect(&doc, &[1, 2]);
        assert_eq!(park.held().1, 2, "an undoable take is still reachable");

        // Once the redo branch is gone, so is it.
        park.collect(&doc, &[1]);
        assert_eq!(park.held().1, 1);
        assert!(park.get(&AudioSource::Take(1)).is_some());
        assert!(park.get(&AudioSource::Take(2)).is_none());
    }

    #[test]
    fn collecting_drops_files_the_document_no_longer_names() {
        let dir = scratch("collect-files");
        let (a, b) = (dir.join("a.wav"), dir.join("b.wav"));
        applause_audio_file::write(&a, &[0.5; 10], 48_000).expect("write");
        applause_audio_file::write(&b, &[0.5; 10], 48_000).expect("write");

        let mut park = SourcePark::new(48_000);
        let both = document(vec![
            clip(1, AudioSource::File(a.clone())),
            clip(2, AudioSource::File(b.clone())),
        ]);
        park.load(&both);
        assert_eq!(park.held().0, 2);

        park.collect(&document(vec![clip(1, AudioSource::File(a))]), &[]);
        assert_eq!(park.held().0, 1, "the clip that went took its file with it");
    }

    /// The compiler keeps what it made of the audio for as long as the park says
    /// that it is what it was.
    #[test]
    fn a_change_of_what_audio_is_here_is_another_edition() {
        let dir = scratch("edition");
        let path = dir.join("a.wav");
        applause_audio_file::write(&path, &[0.5; 10], 48_000).expect("write");
        let mut c = clip(1, AudioSource::Take(1));
        (c.stretch, c.algo) = (2.0, StretchAlgo::Wsola);
        let doc = document(vec![c, clip(2, AudioSource::File(path.clone()))]);

        let mut park = SourcePark::new(48_000);
        let mut had = vec![park.edition()];
        let mut changed = |park: &mut SourcePark, what: &str, change: &dyn Fn(&mut SourcePark)| {
            change(park);
            assert!(!had.contains(&park.edition()), "{what}");
            had.push(park.edition());
        };
        changed(&mut park, "a take", &|p| p.add_take(1, Source::mono(vec![0.5; 48_000])));
        changed(&mut park, "a file", &|p| drop(p.load(&doc)));
        changed(&mut park, "a warp", &|p| p.render_warps(&doc));
        changed(&mut park, "a take that has a file", &|p| p.bind(1, &dir.join("take.wav")));
        changed(&mut park, "one file fewer", &|p| p.collect(&doc, &[1]));
        changed(&mut park, "a file let go of", &|p| p.forget(&path));
        changed(&mut park, "another rate", &|p| p.retune(44_100));
        changed(&mut park, "another park", &|p| *p = SourcePark::new(48_000));

        // And to have it all already is no change.
        park.add_take(1, Source::mono(vec![0.5; 48_000]));
        park.load(&doc);
        park.render_warps(&doc);
        let settled = park.edition();
        park.load(&doc);
        park.render_warps(&doc);
        park.collect(&doc, &[1]);
        assert_eq!(park.edition(), settled);
    }

    /// Tracks that were gone through are not gone through again, and that must
    /// not hide a file that is wanted.
    #[test]
    fn a_file_is_missed_however_often_the_song_was_loaded() {
        let dir = scratch("load-again");
        let (a, b) = (dir.join("a.wav"), dir.join("b.wav"));
        applause_audio_file::write(&a, &[0.5; 10], 48_000).expect("write");
        let mut doc = document(vec![clip(1, AudioSource::File(a.clone()))]);
        let mut park = SourcePark::new(48_000);
        assert!(park.load(&doc).is_empty() && park.load(&doc).is_empty());

        // Another clip on the track, whose file is not there: said every time.
        doc.tracks[0].audio_clips.push(clip(2, AudioSource::File(b.clone())));
        for _ in 0..3 {
            assert_eq!(park.load(&doc).len(), 1);
        }
        applause_audio_file::write(&b, &[0.5; 10], 48_000).expect("write");
        park.forget(&b);
        assert!(park.load(&doc).is_empty());
        assert_eq!(park.held().0, 2);

        // Let go of, though the track is the one it was.
        park.forget(&a);
        assert!(park.load(&doc).is_empty());
        assert_eq!(park.held().0, 2);
        park.collect(&document(Vec::new()), &[]);
        assert!(park.load(&doc).is_empty());
        assert_eq!(park.held().0, 2);
    }

    #[test]
    fn a_warp_is_rendered_once_and_kept() {
        let mut park = SourcePark::new(48_000);
        park.add_take(
            1,
            Source::mono((0..48_000).map(|i| (i as f32 * 0.001).sin()).collect()),
        );

        let mut c = clip(1, AudioSource::Take(1));
        c.stretch = 2.0;
        c.algo = StretchAlgo::Wsola;
        let doc = document(vec![c.clone()]);

        let source = AudioSource::Take(1);
        let len = doc.tempo.ticks_to_samples(MusicalTime::BEAT, 48_000);
        let req = Warped {
            source: &source,
            offset: 0,
            len,
            warp: Warp {
                stretch: 2.0,
                pitch_semitones: 0.0,
            },
            algo: StretchAlgo::Wsola,
            care: Care::Best,
            timing: &Timing::default(),
        };
        assert!(park.render(&req).is_none(), "nothing rendered yet");

        park.render_warps(&doc);
        let (rendered, from) = park.render(&req).expect("the render landed");
        assert!(rendered.frames() > 0 && from == 0);

        park.render_warps(&doc);
        let (again, _) = park.render(&req).expect("still there");
        assert!(
            Arc::ptr_eq(&rendered, &again),
            "a second pass renders nothing new"
        );
    }

    /// A take of two seconds in a park, and a clip of all of it at half the speed.
    fn at_half_speed(reversed: bool) -> (SourcePark, AudioClip) {
        let mut park = SourcePark::new(48_000);
        let tone = |i| (i as f32 * 0.03).sin() * 0.5;
        park.add_take(1, Source::mono((0..96_000).map(tone).collect()));
        let mut c = clip(1, AudioSource::Take(1));
        c.len = MusicalTime::BEAT * 8;
        (c.stretch, c.algo, c.reversed) = (2.0, StretchAlgo::Spectral, reversed);
        (park, c)
    }

    /// Tend the park until it has nothing more to do, and how often it said that the
    /// song has to be compiled.
    fn wait(park: &mut SourcePark, doc: &Document) -> usize {
        let mut landed = 0;
        while park.stretching() {
            landed += usize::from(park.tend_warps(doc));
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        landed
    }

    /// What `c` is played from, as the compiler asks for it.
    fn played(park: &SourcePark, c: &AudioClip) -> Option<(Arc<Source>, i64)> {
        let samples = |at| TempoMap::default().ticks_to_samples(at, 48_000);
        park.render(&Warped {
            source: &c.source,
            offset: c.offset_samples,
            len: samples(c.start + c.len) - samples(c.start),
            warp: warp_of(c),
            algo: c.algo,
            care: c.resampling.unwrap_or_default(),
            timing: &c.timing,
        })
    }

    #[test]
    fn a_clip_is_stretched_beside_the_song_as_it_is_for_a_file() {
        let (mut park, c) = at_half_speed(false);
        let doc = document(vec![c.clone()]);
        assert!(played(&park, &c).is_none());
        let was = park.edition();
        assert_eq!(wait(&mut park, &doc), 1);
        assert_ne!(park.edition(), was, "what was compiled without it is not good");
        let (beside, _) = played(&park, &c).expect("it is there");

        let (mut other, _) = at_half_speed(false);
        other.settle_warps(&doc);
        let (file, _) = played(&other, &c).expect("it is there");
        assert_eq!(beside.channel(0), file.channel(0));
        // Nothing more is wanted however often it is asked.
        park.load(&doc);
        assert_eq!(wait(&mut park, &doc), 0);
    }

    #[test]
    fn a_clip_that_is_cut_in_two_is_still_stretched_as_one() {
        for reversed in [false, true] {
            let (mut park, whole) = at_half_speed(reversed);
            // Cut after three beats of eight; a beat is 12000 samples of the take.
            let (mut a, mut b) = (whole.clone(), whole.clone());
            (a.len, b.len) = (MusicalTime::BEAT * 3, MusicalTime::BEAT * 5);
            b.start = a.start + a.len;
            match reversed {
                true => a.offset_samples = 60_000,
                false => b.offset_samples = 36_000,
            }
            let doc = document(vec![b.clone(), a.clone()]);
            assert_eq!(wait(&mut park, &doc), 1);
            assert_eq!(park.held().2, 1);
            let ((of_a, at_a), (of_b, at_b)) =
                (played(&park, &a).expect("a"), played(&park, &b).expect("b"));
            assert!(Arc::ptr_eq(&of_a, &of_b));
            let right = if reversed { (120_000, 0) } else { (0, 72_000) };
            assert_eq!((at_a, at_b), right, "{reversed}");
        }
    }

    #[test]
    fn until_it_has_its_own_a_clip_goes_on_from_one_that_has_all_of_it() {
        let (mut park, mut c) = at_half_speed(false);
        wait(&mut park, &document(vec![c.clone()]));
        let (all, _) = played(&park, &c).expect("it is there");
        // The first two beats are cut off.
        (c.start, c.len) = (MusicalTime::BEAT * 2, MusicalTime::BEAT * 6);
        c.offset_samples = 24_000;
        let doc = document(vec![c.clone()]);
        park.load(&doc);
        let (meanwhile, from) = played(&park, &c).expect("it goes on");
        assert!(Arc::ptr_eq(&meanwhile, &all) && from == 48_000);
        assert_eq!(wait(&mut park, &doc), 1);
        let (own, from) = played(&park, &c).expect("its own");
        assert!(!Arc::ptr_eq(&own, &all) && from == 0);
        assert_eq!(park.held().2, 1, "and what nobody plays is let go of");
        // Another speed is another sound: none of these will do.
        c.stretch = 1.5;
        assert!(played(&park, &c).is_none());
    }

    /// A resampling warp is a read rate the engine applies live, so there is
    /// nothing to render — and rendering it anyway would be work whose result
    /// nothing asks for.
    #[test]
    fn a_resampling_warp_is_not_rendered() {
        let mut park = SourcePark::new(48_000);
        park.add_take(1, Source::mono(vec![0.5; 48_000]));

        let mut c = clip(1, AudioSource::Take(1));
        c.stretch = 2.0;
        c.algo = StretchAlgo::Resample;
        park.render_warps(&document(vec![c]));
        assert_eq!(park.held().2, 0);
    }

    #[test]
    fn a_render_does_not_outlive_the_take_it_was_made_from() {
        let mut park = SourcePark::new(48_000);
        park.add_take(1, Source::mono(vec![0.5; 48_000]));
        let mut c = clip(1, AudioSource::Take(1));
        c.stretch = 2.0;
        c.algo = StretchAlgo::Wsola;
        let doc = document(vec![c]);
        park.render_warps(&doc);
        assert_eq!(park.held().2, 1);

        park.collect(&document(vec![]), &[]);
        assert_eq!(park.held(), (0, 0, 0), "the render went with its source");
    }

    /// A take with a click at each of these seconds.
    fn clicks(park: &mut SourcePark, at: &[f64]) {
        let mut x = vec![0.0; 192_000];
        for at in at {
            let at = (at * 48_000.0) as usize;
            for (i, x) in x[at..at + 200].iter_mut().enumerate() {
                *x = if i % 8 < 4 { 0.8 } else { -0.8 };
            }
        }
        park.add_take(1, Source::mono(x));
    }

    /// Where the clicks of `x` are, in seconds.
    fn heard(x: &[f32]) -> Vec<f64> {
        let mut at: Vec<f64> = Vec::new();
        for (i, v) in x.iter().enumerate() {
            let t = i as f64 / 48_000.0;
            if v.abs() > 0.5 && at.last().is_none_or(|last| t - last > 0.05) {
                at.push(t);
            }
        }
        at
    }

    #[test]
    fn a_recording_has_its_moments_moved_beside_the_song_and_then_is_stretched() {
        let held = [(1.1, 1.0), (2.0, 2.0), (2.9, 3.0)];
        let held = held.map(|(at, to)| applause_model::timing::Held { at, to });
        let timing = Timing::of(held.to_vec());
        let near = |x: &[f64], y: &[f64]| {
            assert!(x.len() == y.len() && x.iter().zip(y).all(|(x, y)| (x - y).abs() < 1e-3), "{x:?}");
        };
        for algo in [StretchAlgo::Spectral, StretchAlgo::Wsola] {
            let mut park = SourcePark::new(48_000);
            clicks(&mut park, &[1.1, 2.0, 2.9]);
            let mut c = clip(1, AudioSource::Take(1));
            (c.len, c.timing, c.algo) = (MusicalTime::BEAT * 8, timing.clone(), algo);
            let doc = document(vec![c.clone()]);
            park.load(&doc);
            assert!(!park.ready(&doc, &c));
            assert_eq!(wait(&mut park, &doc), 1);
            assert!(park.ready(&doc, &c));
            let moved = park.retimed(&c.source, &c.timing).expect("it is there");
            near(&heard(moved.channel(0)), &[1.0, 2.0, 3.0]);

            // Stretched as well, its clicks are in proportion.
            c.stretch = 1.5;
            c.offset_samples = 24_000;
            let doc = document(vec![c.clone()]);
            park.load(&doc);
            wait(&mut park, &doc);
            let (both, _) = played(&park, &c).expect("it is there");
            let first = heard(both.channel(0));
            // `Wsola` puts nothing nearer to its place than this.
            let off = if algo == StretchAlgo::Wsola { 0.012 } else { 0.003 };
            let near = |x: f64, y: f64| (x - y).abs() < off;
            assert!(near(first[0], 0.75) && near(first[1], 2.25), "{first:?}");
            // And what no clip asks for is let go.
            park.settle_warps(&document(Vec::new()));
            assert_eq!((park.renders.len(), park.retimed.len()), (0, 0));
        }
    }
}
