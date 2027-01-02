//! **Hearing a thing before it is in the song** — the session's half of the
//! preview player.
//!
//! A browser asks for a [`Preview`]: a [`Sound`] (a WAV, a MIDI file, a
//! project's own audio preview, or notes it already has in hand), what to play
//! it [through](Through), and [when to begin](Start). Everything slow — reading
//! the disk, decoding, resampling, building and preparing an instrument — is
//! done on a thread of this module's own, started by the first preview there
//! is; what it makes goes to the engine as one finished object
//! ([`applause_engine::preview`]) without waiting for anybody's next frame.
//!
//! # Quick to start
//!
//! The first few seconds of a file are read and played, and the rest — up to
//! [`LONGEST`] — is read while they play and slipped in under them. So a
//! ten-minute recording starts as fast as a drum hit. What has been read is
//! kept, within a bound, so going back to a row does not read it again.
//!
//! A request made while an earlier one is still being read overtakes it: only
//! the newest is ever heard, which is what running a pointer down a list wants.
//!
//! # Notes
//!
//! Through [`Through::Own`], an instrument picked for the notes — the drum
//! machine for what looks like drums ([`Phrase::drums`]), the synth for
//! anything else — or the one the caller names. Through [`Through::Track`],
//! the track's own running instrument and its whole chain, **in context**.
//! Either way at the song's tempo, which is what it will be once it is dropped
//! there, and with [`Start::Beat`] or [`Start::Bar`] in step with the song
//! while the transport rolls, wherever the tempo map takes it.
//!
//! # Several parts at once
//!
//! A [`Band`] is drums, a bass and chords together, each [`BandPlayer`] through an
//! instrument of its own or a track's. Its notes are written along the **whole
//! timeline**, so that a bass line that follows the song's chords follows them
//! wherever the transport goes, and [`Band::lap`] is the stretch to go round
//! while it is stopped. They are made on the loading thread, by a function the
//! caller gives, because writing a bass line along a long song is more than a
//! frame's work.
//!
//! One that is playing can be [revised](applause_engine::preview::PreviewHandle::revise):
//! the same instruments, other notes, from the next sixteenth on. That is what
//! a knob being turned sends.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::SystemTime;

use applause_audio_file::{resample, WavReader};
use applause_dsp::soundfont::{param::PRESET, SoundFontPlayer};
use applause_dsp::{pan_gains, PanLaw};
use applause_engine::preview::{
    Alone, PreviewBody, PreviewCell, PreviewClock, PreviewGrid, PreviewHandle, PreviewPart,
    PreviewPattern, PreviewState, PreviewVoice, PREVIEW_ID_MASK,
};
use applause_engine::{Config, NodeId, NoteEvent, Shared, Source};
use applause_midi::smf::SmfSong;
use applause_model::curve::{Breakpoint, BreakpointCurve, Interp};
use applause_model::note::{Expr, Expression};
use applause_plugin::{mark_events, BuiltinId, EVERY_CHANNEL};
use applause_time::{MusicalTime, TempoMap, PPQN};

use crate::own_tempo::{self, Fit, OwnTempo, Was};
use crate::banks::{self, Inside};

/// The most of a file that is ever played, in seconds.
pub const LONGEST: f64 = 60.0;
/// How much of it is read before any of it is played.
const FIRST: f64 = 2.0;
/// How long a file cut off at [`LONGEST`] takes to fade, in seconds.
const CUT: f64 = 1.0;
/// Samples of decoded audio kept for next time: 64 MB of them.
const KEEP: usize = 16 << 20;
/// How far ahead of the playhead a line has to be to be started on, in
/// samples: the block being rendered now, and the device's own buffer.
const AHEAD: u64 = 2048;
/// The notes the drum machine has a sound for.
const DRUMS: std::ops::RangeInclusive<u8> = 35..=82;

/// One note of a [`Phrase`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PhraseNote {
    pub pitch: u8,
    pub velocity: f32,
    pub start: MusicalTime,
    pub len: MusicalTime,
    /// The MIDI channel, counted from 0: for where it is put or written, and not
    /// for how it sounds here.
    pub channel: u8,
}

/// Notes with no track, no clip and no ids: what a MIDI file or a loop is
/// before it is in a song.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Phrase {
    pub notes: Vec<PhraseNote>,
    /// How long it is, which is where a loop comes round: usually longer than
    /// its last note.
    pub len: MusicalTime,
    /// Whether the pitches name drums rather than notes.
    pub drums: bool,
}

impl Phrase {
    /// `notes`, as long as the whole number of 4/4 bars that holds them, and
    /// drums if they [look like it](looks_like_drums).
    pub fn new(notes: Vec<PhraseNote>) -> Self {
        let bar = MusicalTime::BEAT * 4;
        let end = notes.iter().map(|n| n.start + n.len).max();
        let len = end.unwrap_or_default().ceil_to(bar).max(bar);
        let drums = looks_like_drums(&notes);
        Self { notes, len, drums }
    }

    /// A MIDI file's tracks, merged: what dropping it on a track would put
    /// there.
    pub fn of_file(bytes: &[u8]) -> Result<Self, String> {
        let song = applause_midi::smf::read(bytes)?;
        let mut phrase = Self::new(notes_of(&song));
        if applause_midi::smf::on_drum_channel(bytes) {
            phrase.drums = true;
        }
        match phrase.notes.is_empty() {
            true => Err("no notes in it".into()),
            false => Ok(phrase),
        }
    }

    /// The same as a MIDI file: one track called `name`, at `bpm`.
    pub fn to_file(&self, name: &str, bpm: f64) -> Vec<u8> {
        use applause_midi::smf::{SmfNote, SmfTempo, SmfTrack};
        let notes = self.notes.iter().map(|n| SmfNote {
            pitch: n.pitch,
            start_beats: n.start.beats(),
            len_beats: n.len.beats(),
            velocity: n.velocity,
            channel: n.channel,
            ..SmfNote::default()
        });
        let song = SmfSong {
            tracks: vec![SmfTrack {
                name: name.into(),
                notes: notes.collect(),
                lyrics: Vec::new(),
                controls: Vec::new(),
            }],
            tempo: vec![SmfTempo {
                start_beats: 0.0,
                bpm,
                numer: 4,
                denom: 4,
            }],
        };
        applause_midi::smf::write(&song, crate::midi_file::FILE_PPQ)
    }
}

fn notes_of(song: &SmfSong) -> Vec<PhraseNote> {
    let mut notes: Vec<PhraseNote> = song
        .tracks
        .iter()
        .flat_map(|t| &t.notes)
        .map(|n| PhraseNote {
            pitch: n.pitch,
            velocity: n.velocity,
            channel: n.channel,
            start: MusicalTime::from_beats(n.start_beats),
            len: MusicalTime::from_beats(n.len_beats).max(MusicalTime(1)),
        })
        .collect();
    notes.sort_by_key(|n| (n.start, n.pitch));
    notes
}

/// Whether these notes are a drum part, going by the notes alone — for a file
/// that does not say, which is most of them.
///
/// A kit is a few pitches, all of them General MIDI percussion, struck
/// together: a bass line keeps to the same few keys but plays one at a time,
/// and a piano part strikes keys no kit has.
pub fn looks_like_drums(notes: &[PhraseNote]) -> bool {
    // Kicks, snares, claps, sticks, hats, crash, ride.
    const KIT: [u8; 13] = [35, 36, 37, 38, 39, 40, 42, 44, 46, 49, 51, 54, 57];
    if notes.is_empty() || !notes.iter().all(|n| DRUMS.contains(&n.pitch)) {
        return false;
    }
    let kit = notes.iter().filter(|n| KIT.contains(&n.pitch)).count();
    if kit * 10 < notes.len() * 7 {
        return false;
    }
    let mut starts: Vec<(MusicalTime, u8)> = notes.iter().map(|n| (n.start, n.pitch)).collect();
    starts.sort_unstable();
    let together = starts.windows(2).filter(|w| w[0].0 == w[1].0).count();
    let hats = notes.iter().any(|n| matches!(n.pitch, 42 | 44 | 46));
    let kick = notes.iter().any(|n| matches!(n.pitch, 35 | 36));
    together * 8 >= notes.len() || (hats && !kick)
}

/// One player in a [`Band`].
#[derive(Clone, Debug, PartialEq)]
pub struct BandPlayer {
    /// Whether the pitches name drums rather than notes.
    pub drums: bool,
    pub through: Through,
    /// How loud beside the others and where between left and right, as a track
    /// with its fader and its pan there would be. Through an instrument of the
    /// preview's own only.
    pub gain_db: f32,
    pub pan: f32,
}

/// What one player in a [`Band`] plays.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BandPart {
    pub notes: Vec<PhraseNote>,
    /// What is done to each of the notes, in the same order, or nothing at all.
    pub how: Vec<Expression>,
    /// The modulation wheel, as the points of a lane for it.
    pub wheel: Vec<Breakpoint>,
}

impl From<Vec<PhraseNote>> for BandPart {
    fn from(notes: Vec<PhraseNote>) -> Self {
        Self {
            notes,
            ..Self::default()
        }
    }
}

/// Several parts at once: see the [module](self).
#[derive(Clone)]
pub struct Band {
    /// What it is. A band being heard is known by this and nothing else, so
    /// whatever is drawn while it plays asks with the same name.
    pub name: Arc<str>,
    pub players: Vec<BandPlayer>,
    /// Where the stretch to go round begins, and how long it is. It begins at
    /// the top of the part, and is what [`Previewing::position`] is a place in.
    pub lap: (MusicalTime, MusicalTime),
    /// How far along the timeline the notes go.
    pub end: MusicalTime,
    /// What each of the players plays, positioned on the timeline. One with
    /// nothing to play is silent, and may have something again when the band is
    /// revised.
    pub notes: Arc<dyn Fn() -> Vec<BandPart> + Send + Sync>,
}

impl Band {
    /// Something by this name and no more: for asking whether it is playing.
    pub fn named(name: &str) -> Self {
        Self {
            name: name.into(),
            players: Vec::new(),
            lap: Default::default(),
            end: MusicalTime::ZERO,
            notes: Arc::new(Vec::new),
        }
    }
}

impl PartialEq for Band {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
    }
}

impl std::fmt::Debug for Band {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Band({}, {:?})", self.name, self.lap)
    }
}

/// What to play.
#[derive(Clone, Debug, PartialEq)]
pub enum Sound {
    /// A recording, of any kind there is a reader for, or one in a SoundFont
    /// ([`banks::place`]). That one is held for a few seconds if it goes round.
    Audio(PathBuf),
    /// An instrument in a SoundFont, by a few notes that suit it, whatever
    /// notes would otherwise be played through.
    Instrument(PathBuf),
    /// A Standard MIDI File.
    Midi(PathBuf),
    /// A project, by the few seconds of audio saved in it — see
    /// [`applause_model::glance`].
    Project(PathBuf),
    /// Notes the caller already has.
    Phrase(Arc<Phrase>),
    /// Several parts, through what each of them says.
    Band(Arc<Band>),
}

/// What notes are played through.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Through {
    /// An instrument of the preview's own, picked to suit the notes, straight
    /// to the output.
    #[default]
    Own,
    /// This built-in instrument, with these parameters set — a kit for a
    /// groove, say.
    Built(BuiltinId, Vec<(u32, f32)>),
    /// The same, given a state of its own first: a preset that comes with
    /// tables it has drawn itself.
    Drawn(BuiltinId, Vec<(u32, f32)>, Arc<[u8]>),
    /// A SoundFont, with these parameters set: which of its presets, above
    /// all. One that cannot be read is as good as [`Through::Own`].
    Font(PathBuf, Vec<(u32, f32)>),
    /// The instrument on this track, heard through its chain and fader. A
    /// track with no instrument is as good as [`Through::Own`].
    Track {
        track: applause_model::TrackId,
        /// Hold the track's own notes back meanwhile.
        alone: bool,
    },
}

/// When to begin, if the transport is rolling. Stopped, everything begins now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Start {
    /// Now, and take no more notice of the transport.
    #[default]
    Now,
    /// On the next beat, and in step with the song from then on.
    Beat,
    /// On the next bar, likewise.
    Bar,
}

/// One request to hear something.
#[derive(Clone, Debug, PartialEq)]
pub struct Preview {
    pub sound: Sound,
    pub through: Through,
    pub start: Start,
    /// Go round, at [`Phrase::len`]. Notes only.
    pub looped: bool,
    /// What to bring a recording to that is a loop ([`crate::own_tempo`]). Brought to
    /// anything, it goes round and round.
    pub fit: Fit,
    /// How loud. What is heard through a track is as loud as the track.
    pub gain_db: f32,
}

impl Preview {
    /// `sound`, once, now, through something suitable.
    pub fn of(sound: Sound) -> Self {
        Self {
            sound,
            through: Through::Own,
            start: Start::Now,
            looped: false,
            fit: Fit::No,
            gain_db: 0.0,
        }
    }
}

/// What has become of the last request.
#[derive(Clone, Debug, PartialEq)]
pub enum Stage {
    /// Being read. Over in milliseconds, usually.
    Loading,
    /// Ready, and holding for its beat or bar.
    Waiting,
    Playing,
    /// It could not be, and why.
    Failed(String),
}

/// What is being previewed, for whoever is drawing it.
#[derive(Clone, Debug, PartialEq)]
pub struct Previewing {
    pub sound: Sound,
    pub stage: Stage,
    /// How far through the *whole* file or phrase it has got, `0..=1` — for a
    /// line over a picture of all of it, even where only the first minute of
    /// it is played.
    pub position: f32,
    /// What it is of its own, if it is played as it suits the song instead.
    pub was: Option<Was>,
}

/// What the loading thread found out about the request it is on.
#[derive(Clone, Debug, Default)]
struct Found {
    serial: u64,
    failed: Option<String>,
    /// How a reading from the player becomes a place in the whole: where it
    /// began, and the share one unit of the reading is.
    from: f32,
    scale: f32,
    /// Where its top is on the timeline, if it is in step with that.
    origin: Option<MusicalTime>,
    /// The line it was to begin on, in its own time.
    line: MusicalTime,
    /// For a [`Band`]: how far its notes go, and which stretch of them is the
    /// whole that a position is a place in.
    band: Option<(MusicalTime, (MusicalTime, MusicalTime))>,
    /// Where a recording goes round, in shares of the whole.
    turn: Option<(f32, f32)>,
    was: Option<Was>,
}

/// Everything the loading thread needs, taken when the request was made.
struct Job {
    serial: u64,
    preview: Preview,
    /// Only other notes for the one that is playing.
    revises: bool,
    /// The nodes of the tracks that it may play through, once the session has
    /// said they have instruments.
    nodes: Vec<(applause_model::TrackId, NodeId)>,
    cfg: Config,
    tempo: TempoMap,
    /// The song has no tempo yet but what a loop would give it.
    free: bool,
    pan_law: PanLaw,
    loop_region: Option<(MusicalTime, MusicalTime)>,
    end: MusicalTime,
    /// Where the transport is, if the engine is not being asked.
    playhead: MusicalTime,
    shared: Arc<Shared>,
}

/// The session's previewer: what was last asked for, and the thread that
/// fetches it.
pub(crate) struct Previewer {
    wire: Arc<Wire>,
    jobs: Option<Sender<Job>>,
    thread: Option<JoinHandle<()>>,
    serial: u64,
    now: Option<Now>,
}

struct Now {
    serial: u64,
    preview: Preview,
    /// The tempo map its clock was made from.
    tempo: TempoMap,
}

/// What the session and the loading thread share. Neither is the audio thread,
/// so a lock is all right.
struct Wire {
    handle: Mutex<Option<PreviewHandle>>,
    found: Mutex<Found>,
    /// The newest request, or 0 once it has been called off.
    wanted: AtomicU64,
    /// Requests sent and not yet dealt with.
    busy: AtomicU64,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Previewer {
    pub fn new(handle: Option<PreviewHandle>) -> Self {
        Self {
            wire: Arc::new(Wire {
                handle: Mutex::new(handle),
                found: Mutex::default(),
                wanted: AtomicU64::new(0),
                busy: AtomicU64::new(0),
            }),
            jobs: None,
            thread: None,
            serial: 0,
            now: None,
        }
    }

    /// Talk to another engine from here on. What was playing went with the old
    /// one.
    pub fn rewire(&mut self, handle: Option<PreviewHandle>) {
        self.wire.wanted.store(0, Relaxed);
        self.now = None;
        *lock(&self.wire.handle) = handle;
    }

    #[allow(clippy::too_many_arguments)]
    pub fn play(
        &mut self,
        preview: Preview,
        nodes: Vec<(applause_model::TrackId, NodeId)>,
        cfg: Config,
        doc: &applause_model::Document,
        playhead: MusicalTime,
        end: MusicalTime,
        shared: &Arc<Shared>,
        revises: bool,
    ) {
        // A revision is of what is playing, and keeps its name with the player.
        self.serial += !revises as u64;
        let serial = self.serial;
        self.wire.wanted.store(serial, Relaxed);
        let jobs = self.jobs.get_or_insert_with(|| {
            let (tx, rx) = std::sync::mpsc::channel();
            let wire = Arc::clone(&self.wire);
            self.thread = std::thread::Builder::new()
                .name("applause-preview".into())
                .spawn(move || fetch(&rx, &wire))
                .ok();
            tx
        });
        self.wire.busy.fetch_add(1, Relaxed);
        let sent = jobs.send(Job {
            serial,
            preview: preview.clone(),
            revises,
            nodes,
            cfg,
            tempo: doc.tempo.clone(),
            free: own_tempo::is_free(doc),
            pan_law: doc.master.pan_law,
            loop_region: doc.loop_region,
            end,
            playhead,
            shared: Arc::clone(shared),
        });
        if sent.is_err() {
            self.wire.busy.fetch_sub(1, Relaxed);
        }
        self.now = Some(Now {
            serial,
            preview,
            tempo: doc.tempo.clone(),
        });
    }

    pub fn stop(&mut self) {
        if self.now.take().is_none() {
            return;
        }
        self.wire.wanted.store(0, Relaxed);
        if let Some(h) = lock(&self.wire.handle).as_mut() {
            h.stop();
        }
    }

    pub fn set_gain(&mut self, db: f32) {
        if let Some(now) = &mut self.now {
            now.preview.gain_db = db;
        }
        if let Some(h) = lock(&self.wire.handle).as_mut() {
            h.set_gain(db_to_lin(db));
        }
    }

    pub fn now(&self) -> Option<Previewing> {
        let now = self.now.as_ref()?;
        let found = lock(&self.wire.found).clone();
        let at = |stage, position| {
            Some(Previewing {
                sound: now.preview.sound.clone(),
                stage,
                position,
                was: found.was,
            })
        };
        if found.serial != now.serial {
            return at(Stage::Loading, 0.0);
        }
        if let Some(why) = found.failed {
            return at(Stage::Failed(why), 0.0);
        }
        let reading = lock(&self.wire.handle).as_ref()?.reading();
        if reading.id != now.serial & PREVIEW_ID_MASK {
            return at(Stage::Loading, 0.0);
        }
        let position = match found.band {
            Some((end, (from, long))) => {
                let at = f64::from(reading.position) * end.0 as f64 - from.0 as f64;
                let long = long.0.max(1) as f64;
                // A hair short of the line it is on is on it.
                ((at + 1.0).rem_euclid(long) / long) as f32
            }
            None => {
                let at = found.from + reading.position * found.scale;
                match found.turn {
                    Some((from, to)) if at > to => from + (at - to) % (to - from),
                    _ => at.clamp(0.0, 1.0),
                }
            }
        };
        match reading.state {
            PreviewState::Idle => None,
            PreviewState::Waiting => at(Stage::Waiting, found.from),
            PreviewState::Playing => at(Stage::Playing, position),
        }
    }

    /// Whether anything has ever been asked of it, so that a session nobody
    /// previews in spends nothing on it.
    pub fn is_used(&self) -> bool {
        self.jobs.is_some()
    }

    /// Whether something is being heard, or is about to be.
    pub fn is_playing(&self) -> bool {
        self.now()
            .is_some_and(|n| !matches!(n.stage, Stage::Failed(_)))
    }

    /// The once-a-frame housekeeping: drop what the player has finished with,
    /// notice that it has ended, and put a loop that is following the song on
    /// the song's new tempo if that has been edited.
    pub fn tend(&mut self, cfg: Config, doc: &applause_model::Document, end: MusicalTime) {
        if let Some(h) = lock(&self.wire.handle).as_mut() {
            h.tidy();
        }
        // `None` is a preview that has played itself out.
        if self.now.is_some() && self.now().is_none() {
            self.now = None;
        }
        let Some(now) = &mut self.now else { return };
        if now.tempo == doc.tempo {
            return;
        }
        let found = lock(&self.wire.found).clone();
        if found.serial != now.serial {
            return; // still loading; it will be looked at again next frame
        }
        let rate = cfg.sample_rate as u32;
        let told = match (found.origin, lock(&self.wire.handle).as_mut()) {
            (Some(origin), Some(h)) => {
                let end = end.max(found.band.map_or(origin, |(to, _)| to));
                let at = found.band.map_or(origin, |(_, lap)| lap.0);
                let mut clock = clock(&doc.tempo, rate, at, origin, end, true);
                if let Some(grid) = &mut clock.grid {
                    grid.line = found.line.0 as f64;
                }
                h.retime(now.serial, clock)
            }
            _ => true,
        };
        if told {
            now.tempo = doc.tempo.clone();
        }
    }

    /// Wait for the loading thread to have nothing left to do, or give up.
    /// For a test, and for nothing else.
    pub fn settle(&self) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while self.wire.busy.load(Relaxed) > 0 && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_micros(200));
        }
    }
}

impl Drop for Previewer {
    fn drop(&mut self) {
        self.wire.wanted.store(0, Relaxed);
        self.jobs = None;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Wire {
    /// Hand the player something made for `serial`, unless that has been
    /// overtaken meanwhile. `false` if it has.
    fn give(&self, serial: u64, f: impl FnOnce(&mut PreviewHandle)) -> bool {
        let mut handle = lock(&self.handle);
        // Asked with the lock held, so that a stop cannot come between the
        // asking and the giving and be overtaken by what it was meant to stop.
        if self.wanted.load(Relaxed) != serial {
            return false;
        }
        if let Some(h) = handle.as_mut() {
            f(h);
        }
        true
    }
}

/// The loading thread.
fn fetch(jobs: &Receiver<Job>, wire: &Wire) {
    let mut cache = Cache::default();
    while let Ok(mut job) = jobs.recv() {
        // Only the newest matters: but a revision of something that has not
        // been started yet is started as what it says, in that one's place.
        let mut skipped = 0;
        while let Ok(newer) = jobs.try_recv() {
            let begins = !job.revises || !newer.revises;
            job = newer;
            job.revises &= !begins;
            skipped += 1;
        }
        wire.busy.fetch_sub(skipped, Relaxed);
        if wire.wanted.load(Relaxed) == job.serial {
            if let Err(why) = serve(&job, wire, &mut cache) {
                // Whatever was playing stops all the same: the row that was
                // clicked is not the one that is sounding.
                wire.give(job.serial, |h| h.stop());
                *lock(&wire.found) = Found {
                    serial: job.serial,
                    failed: Some(why),
                    ..Found::default()
                };
            }
        }
        wire.busy.fetch_sub(1, Relaxed);
    }
}

fn serve(job: &Job, wire: &Wire, cache: &mut Cache) -> Result<(), String> {
    let rate = job.cfg.sample_rate as u32;
    let say = |path: &Path, e: &dyn std::fmt::Display| {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        format!("could not play {name}: {e}")
    };
    match &job.preview.sound {
        Sound::Audio(path) if banks::inside(path).is_some() => {
            let held = of_bank(path).map_err(|e| say(path, &e))?;
            let channels = held.channels.iter().take(2);
            let source = Source::new(channels.map(|c| resample(c, held.rate, rate)).collect());
            play_whole(job, wire, source, held.seconds, held.turn, None);
            Ok(())
        }
        Sound::Instrument(path) => {
            let (font, at, number) = banks::instrument(path)?;
            // Something else in its place would be a lie.
            let bank = applause_dsp::soundfont::load(font.path()).map_err(|e| say(path, &e))?;
            cache.font = Some(bank);
            let of_it = vec![(PRESET, number as f32)];
            let through = Through::Font(font.path().to_path_buf(), of_it);
            play_notes(job, wire, &banks::tune(&font, at), &through, cache);
            Ok(())
        }
        Sound::Audio(path) => {
            let key = Key::of(path, rate);
            if let Some((source, seconds)) = cache.get(&key) {
                match job.preview.fit {
                    Fit::No => play_audio(job, wire, source, seconds),
                    _ => play_fitted(job, wire, source, seconds, path),
                };
                return Ok(());
            }
            let mut wav = WavReader::open(path).map_err(|e| say(path, &e))?;
            let seconds = wav.info().seconds();
            if wav.info().frames == 0 {
                return Err(say(path, &"there is no audio in it"));
            }
            let wanted = || wire.wanted.load(Relaxed) == job.serial;
            if job.preview.fit != Fit::No && seconds <= own_tempo::LONGEST {
                // All of it has to be there to know what it is.
                let whole = decode(&mut wav, LONGEST, rate, &wanted).map_err(|e| say(path, &e))?;
                let Some(whole) = whole else { return Ok(()) };
                cache.keep(key, Arc::clone(&whole), seconds);
                play_fitted(job, wire, whole, seconds, path);
                return Ok(());
            }
            let first = decode(&mut wav, FIRST, rate, &wanted).map_err(|e| say(path, &e))?;
            let Some(first) = first else { return Ok(()) };
            if !play_audio(job, wire, Arc::clone(&first), seconds) || seconds <= FIRST {
                cache.keep(key, first, seconds);
                return Ok(());
            }
            // The next click does not wait for the rest of this one.
            let whole = decode(&mut wav, LONGEST, rate, &wanted).map_err(|e| say(path, &e))?;
            let Some(whole) = whole else { return Ok(()) };
            wire.give(job.serial, |h| {
                h.extend(job.serial, Arc::clone(&whole));
            });
            cache.keep(key, whole, seconds);
            Ok(())
        }
        Sound::Project(path) => {
            let key = Key::of(path, rate);
            let (source, seconds) = match cache.get(&key) {
                Some(had) => had,
                None => {
                    let bytes = applause_model::glance::read_preview(path)
                        .map_err(|e| say(path, &e))?
                        .ok_or_else(|| say(path, &"it was saved without an audio preview"))?;
                    let (channels, was) =
                        crate::packed::unpack(&bytes, LONGEST).map_err(|e| say(path, &e))?;
                    let seconds = channels[0].len() as f64 / f64::from(was.max(1));
                    let heard = channels.iter().take(2);
                    let source = Source::new(heard.map(|c| resample(c, was, rate)).collect());
                    cache.keep(key, Arc::clone(&source), seconds);
                    (source, seconds)
                }
            };
            play_audio(job, wire, source, seconds);
            Ok(())
        }
        Sound::Midi(path) => {
            let bytes = std::fs::read(path).map_err(|e| say(path, &e))?;
            let phrase = Phrase::of_file(&bytes).map_err(|e| say(path, &e))?;
            play_notes(job, wire, &phrase, &job.preview.through, cache);
            Ok(())
        }
        Sound::Phrase(phrase) => {
            play_notes(job, wire, phrase, &job.preview.through, cache);
            Ok(())
        }
        Sound::Band(band) => {
            play_band(job, wire, band, cache);
            Ok(())
        }
    }
}

/// A recording in a SoundFont, held if it goes round.
fn of_bank(path: &Path) -> Result<banks::Held, String> {
    let Some((bank, Inside::Sound(n))) = banks::inside(path) else {
        return Err("it is not a recording".into());
    };
    let font = banks::open(&bank)?;
    let sound = banks::sound(&font, n).ok_or("it is not in the bank")?;
    banks::held(&font, sound).map_err(|e| e.to_string())
}

/// How far apart the lines are on which other notes may take over, in ticks: a
/// sixteenth.
const REVISE: f64 = PPQN as f64 / 4.0;

/// How often a curve of a note's is read, in ticks: some eight milliseconds at
/// 120 to the minute, which the instruments smooth over.
const CURVE: usize = PPQN as usize / 64;

/// What is done to a note, as events beside the ones that begin and end it.
fn touched(n: &PhraseNote, pitch: u8, how: &Expression, out: &mut Vec<(f64, NoteEvent)>) {
    let start = n.start.0;
    out.extend(mark_events(pitch, &how.mark).map(|ev| (start as f64, ev)));
    for which in Expr::ALL.into_iter().filter(|w| how.says(*w)) {
        let kind = which.told();
        let mut last = None;
        for at in (0..n.len.0.max(1)).step_by(CURVE) {
            let value = how.told(which, MusicalTime(at));
            if last.replace(value) != Some(value) {
                let ev = NoteEvent::Expression {
                    frame: 0,
                    pitch,
                    which: kind,
                    value,
                };
                out.push(((start + at) as f64, ev));
            }
        }
    }
}

/// The wheel as events, wherever it comes to another value.
fn turned(wheel: &[Breakpoint], out: &mut Vec<(f64, NoteEvent)>) {
    let mut curve = BreakpointCurve::new(0.0);
    for p in wheel {
        curve.put(*p);
    }
    let mut last = None;
    let points = curve.points();
    for (i, p) in points.iter().enumerate() {
        let to = points.get(i + 1).map_or(p.at.0 + 1, |next| next.at.0);
        let step = match p.interp {
            Interp::Hold => usize::MAX,
            _ => CURVE,
        };
        for at in (p.at.0..to).step_by(step) {
            let value = curve.value_at(MusicalTime(at)).round().clamp(0.0, 127.0) as u8;
            if last.replace(value) != Some(value) {
                let ev = NoteEvent::Cc {
                    frame: 0,
                    controller: 1,
                    value,
                    channel: EVERY_CHANNEL,
                };
                out.push((at as f64, ev));
            }
        }
    }
}

/// One part as the player takes it.
fn pattern_of(part: &BandPart, own_drums: bool, band: &Band) -> PreviewPattern {
    let end = band.end.0 as f64;
    let mut events = Vec::with_capacity(part.notes.len() * 2);
    turned(&part.wheel, &mut events);
    for (i, n) in part.notes.iter().enumerate() {
        if n.start >= band.end {
            continue;
        }
        let pitch = match own_drums {
            true => onto_the_kit(n.pitch),
            false => n.pitch,
        };
        let on = NoteEvent::On {
            frame: 0,
            pitch,
            velocity: n.velocity,
            channel: 0,
        };
        events.push((n.start.0 as f64, on));
        if let Some(how) = part.how.get(i) {
            touched(n, pitch, how, &mut events);
        }
        let off = (n.start + n.len).0 as f64;
        events.push((off, NoteEvent::Off { frame: 0, pitch, channel: 0 }));
    }
    let (from, long) = band.lap;
    PreviewPattern::new(events, end, true)
        .resting(from.0 as f64, (from + long).0 as f64)
        .with_step(REVISE)
}

/// What a track that is as loud as `p` and where `p` is does to the left and to
/// the right of its instrument.
fn sides(p: &BandPlayer, law: PanLaw) -> (f32, f32) {
    let (l, r) = pan_gains(p.pan, law);
    let gain = db_to_lin(p.gain_db);
    (l * gain, r * gain)
}

fn play_band(job: &Job, wire: &Wire, band: &Band, cache: &mut Cache) {
    let notes = (band.notes)();
    let node = |p: &BandPlayer| match &p.through {
        Through::Track { track, .. } => {
            let mine = job.nodes.iter().find(|(t, _)| t == track);
            mine.map(|(_, n)| *n)
        }
        _ => None,
    };
    let patterns: Vec<PreviewPattern> = band
        .players
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let nothing = BandPart::default();
            let mine = notes.get(i).unwrap_or(&nothing);
            pattern_of(mine, p.drums && node(p).is_none(), band)
        })
        .collect();
    let whole = Some((band.end, band.lap));
    if job.revises {
        let told = wire.give(job.serial, |h| h.revise(job.serial, patterns));
        let mut found = lock(&wire.found);
        if told && found.serial == job.serial {
            found.band = whole;
        }
        return;
    }
    let parts = band
        .players
        .iter()
        .zip(patterns)
        .map(|(p, pattern)| PreviewPart {
            pattern,
            voice: voice(job, &p.through, node(p), p.drums, cache),
            sides: sides(p, job.pan_law),
        })
        .collect::<Vec<PreviewPart>>();
    // Asked for now that everything else is ready: the line is the next one.
    let rolling = job.shared.playing() && job.preview.start != Start::Now;
    let line = match rolling {
        true => line(job).unwrap_or_default(),
        false => MusicalTime::ZERO,
    };
    let rate = job.cfg.sample_rate as u32;
    let follows = job.preview.start != Start::Now;
    let end = job.end.max(band.end);
    let mut clock = clock(
        &job.tempo,
        rate,
        band.lap.0,
        MusicalTime::ZERO,
        end,
        follows,
    );
    if let Some(grid) = &mut clock.grid {
        grid.line = line.0 as f64;
    }
    *lock(&wire.found) = Found {
        serial: job.serial,
        origin: follows.then_some(MusicalTime::ZERO),
        line,
        band: whole,
        ..Found::default()
    };
    let body = PreviewBody::Band { parts, clock };
    let meter = job.tempo.time_sig_at_tick(band.lap.0);
    let meter = (u16::from(meter.0), u16::from(meter.1));
    let cell = PreviewCell::new(job.serial, body).counting(PPQN as f64, meter);
    wire.give(job.serial, |h| {
        h.set_gain(db_to_lin(job.preview.gain_db));
        h.play(cell);
    });
}

/// What plays notes: the track's own instrument, the one that was asked for,
/// or one that suits them.
fn voice(
    job: &Job,
    through: &Through,
    node: Option<NodeId>,
    drums: bool,
    cache: &mut Cache,
) -> PreviewVoice {
    if let (Through::Track { alone, .. }, Some(node)) = (through, node) {
        let alone = match alone {
            true => Alone::Yes,
            false => Alone::No,
        };
        return PreviewVoice::Node(node, alone);
    }
    let fresh = applause_dsp::fresh(suits(drums));
    let (mut plugin, params): (Box<dyn applause_plugin::Plugin>, &[(u32, f32)]) = match through {
        Through::Built(id, params) => (applause_dsp::make(*id), params),
        Through::Drawn(id, params, state) => {
            let plugin = applause_dsp::make(*id);
            if let Some(desk) = plugin.takes_state() {
                desk.put_state(Some(state));
            }
            (plugin, params)
        }
        Through::Font(path, params) => match applause_dsp::soundfont::load(path) {
            Ok(bank) => {
                cache.font = Some(Arc::clone(&bank));
                (Box::new(SoundFontPlayer::new(bank)), params)
            }
            Err(_) => (applause_dsp::make(suits(drums)), &fresh),
        },
        _ => (applause_dsp::make(suits(drums)), &fresh),
    };
    plugin.prepare(job.cfg.sample_rate, job.cfg.max_block);
    for &(param, value) in params {
        plugin.set_param(param, value);
    }
    PreviewVoice::Own(plugin)
}

fn suits(drums: bool) -> BuiltinId {
    match drums {
        true => BuiltinId::DrumMachine,
        false => BuiltinId::PolySynth,
    }
}

/// The first `seconds` of a recording at the engine's rate, faded out if that is not
/// all of it. `None` if it was no longer `wanted` before it was done, which is
/// asked every second of audio.
fn decode(
    wav: &mut WavReader<'_>,
    seconds: f64,
    rate: u32,
    wanted: &dyn Fn() -> bool,
) -> std::io::Result<Option<Arc<Source>>> {
    let info = wav.info();
    let frames = (seconds * f64::from(info.sample_rate)) as u64;
    let end = frames.min(info.frames);
    // What is past the second channel is never heard.
    let width = usize::from(info.channels.min(2));
    let mut channels = vec![Vec::with_capacity(end as usize); width];
    let mut at = 0;
    while at < end {
        if !wanted() {
            return Ok(None);
        }
        let n = (end - at).min(u64::from(info.sample_rate).max(1));
        for (all, piece) in channels.iter_mut().zip(wav.read(at, n as usize)?) {
            all.extend(piece);
        }
        at += n;
    }
    let mut channels: Vec<Vec<f32>> = channels
        .into_iter()
        .map(|c| match info.sample_rate == rate {
            true => c,
            false => resample(&c, info.sample_rate, rate),
        })
        .collect();
    if info.frames > frames && seconds >= LONGEST {
        let fade = (CUT * f64::from(rate)) as usize;
        for c in &mut channels {
            let from = c.len().saturating_sub(fade);
            for (i, s) in c[from..].iter_mut().enumerate() {
                *s *= 1.0 - i as f32 / fade as f32;
            }
        }
    }
    Ok(Some(Source::new(channels)))
}

fn play_audio(job: &Job, wire: &Wire, source: Arc<Source>, seconds: f64) -> bool {
    play_whole(job, wire, source, seconds, None, None)
}

/// Play a file at the song's tempo, if it is a loop, and as it is if not.
fn play_fitted(job: &Job, wire: &Wire, source: Arc<Source>, seconds: f64, path: &Path) -> bool {
    let rate = f64::from(job.cfg.sample_rate);
    let song = job.tempo.bpm_at_tick(line(job).unwrap_or(job.playhead)).max(1.0);
    let channels: Vec<&[f32]> = (0..source.channels().min(2)).map(|c| source.channel(c)).collect();
    match own_tempo::of(path, &channels, rate, song) {
        None => play_audio(job, wire, source, seconds),
        Some(own) => {
            let moved = job.preview.fit.semitones(path, &channels, rate);
            let song = if job.free && !job.shared.playing() { own.bpm } else { song };
            let source = Source::new(own_tempo::brought_to(&channels, rate, own, song, moved));
            play_whole(job, wire, source, seconds, None, Some((own, moved)))
        }
    }
}

/// The same for one that goes round, `turn` being where, in shares of it. One that has an
/// `own` tempo has been brought to the song's, and goes round as a whole.
fn play_whole(
    job: &Job,
    wire: &Wire,
    source: Arc<Source>,
    seconds: f64,
    turn: Option<(f32, f32)>,
    own: Option<(OwnTempo, i32)>,
) -> bool {
    let rate = f64::from(job.cfg.sample_rate);
    let start = match job.preview.start {
        Start::Now => None,
        _ => line(job).map(|at| job.tempo.ticks_to_samples(at, rate as u32)),
    };
    *lock(&wire.found) = Found {
        serial: job.serial,
        scale: match own {
            Some((own, _)) => (own.seconds() / seconds / source.frames().max(1) as f64) as f32,
            None => (1.0 / (seconds * rate).max(1.0)) as f32,
        },
        turn,
        was: own.map(|(own, moved)| Was { bpm: own.bpm, moved }),
        ..Found::default()
    };
    let cell = PreviewCell::new(job.serial, PreviewBody::Audio { source, start, looped: own.is_some() });
    wire.give(job.serial, |h| {
        h.set_gain(db_to_lin(job.preview.gain_db));
        h.play(cell);
    })
}

fn play_notes(job: &Job, wire: &Wire, phrase: &Phrase, through: &Through, cache: &mut Cache) {
    let rate = job.cfg.sample_rate as u32;
    let bar = MusicalTime::BEAT * 4;
    // A file that opens with empty bars is heard from its first note's: nobody
    // previews a rest. A loop is heard as it goes round.
    let lead = match job.preview.looped {
        true => MusicalTime::ZERO,
        false => phrase
            .notes
            .iter()
            .map(|n| n.start)
            .min()
            .unwrap_or_default()
            .floor_to(bar),
    };
    let len = (phrase.len - lead).max(MusicalTime(1));

    let drums = phrase.drums;
    let node = job.nodes.first().map(|(_, n)| *n);
    let voice = voice(job, through, node, drums, cache);
    let own_drums = matches!(&voice, PreviewVoice::Own(_)) && drums;

    let mut events = Vec::with_capacity(phrase.notes.len() * 2);
    for n in &phrase.notes {
        let pitch = match own_drums {
            true => onto_the_kit(n.pitch),
            false => n.pitch,
        };
        let start = (n.start - lead).0 as f64;
        events.push((
            start,
            NoteEvent::On {
                frame: 0,
                pitch,
                velocity: n.velocity,
                channel: 0,
            },
        ));
        events.push((start + n.len.0 as f64, NoteEvent::Off { frame: 0, pitch, channel: 0 }));
    }
    let pattern = PreviewPattern::new(events, len.0 as f64, job.preview.looped);

    let origin = match job.preview.start {
        Start::Now => None,
        _ => line(job),
    };
    let at = origin.unwrap_or(job.playhead);
    let clock = clock(&job.tempo, rate, at, at, job.end, origin.is_some());
    let whole = phrase.len.0.max(1) as f32;
    *lock(&wire.found) = Found {
        serial: job.serial,
        failed: None,
        from: lead.0 as f32 / whole,
        scale: len.0 as f32 / whole,
        origin,
        ..Found::default()
    };
    let cell = PreviewCell::new(
        job.serial,
        PreviewBody::Notes {
            pattern,
            voice,
            clock,
        },
    );
    wire.give(job.serial, |h| {
        h.set_gain(db_to_lin(job.preview.gain_db));
        h.play(cell);
    });
}

/// The line a preview asked for now begins on: the next beat or bar while the
/// transport rolls, the one the playhead is in while it does not — which is
/// where a loop joins the song if play is pressed under it.
///
/// Read off the engine rather than taken from the request, because the file
/// may have taken a while to read.
fn line(job: &Job) -> Option<MusicalTime> {
    let rate = job.cfg.sample_rate as u32;
    let beat = MusicalTime::BEAT;
    let whole_bars = job.preview.start == Start::Bar;
    if !job.shared.playing() {
        return Some(match whole_bars {
            true => job
                .tempo
                .start_of_bar(job.tempo.bar_beat_at(job.playhead).bar),
            false => job.playhead.floor_to(beat),
        });
    }
    let now = job.shared.playhead() + AHEAD;
    let now = job.tempo.samples_to_ticks(now, rate);
    let next = match whole_bars {
        true if now == job.tempo.start_of_bar(job.tempo.bar_beat_at(now).bar) => now,
        true => job.tempo.next_bar(now),
        false => now.ceil_to(beat),
    };
    // The transport's own loop may come round before that line does. Then the
    // line is the one it comes round to — said as one past the loop's end that
    // is in phase with its start, so that a pattern's top falls there.
    match job.loop_region {
        Some((from, to)) if to > from && now < to && next >= to => {
            let len = match &job.preview.sound {
                Sound::Phrase(p) if job.preview.looped => p.len.max(MusicalTime(1)),
                // Written along the timeline, it is in phase with everything:
                // the line is the start of the region itself, and a jump back
                // to it is where this comes in.
                Sound::Band(_) => return Some(to),
                _ => to - from,
            };
            let rounds = (to - from).0.div_euclid(len.0) + 1;
            Some(from + len * rounds)
        }
        _ => Some(next),
    }
}

/// A pattern's clock: ticks, at the tempo there is `at` a place on the
/// timeline and — if it `follows` — by the tempo map while the transport rolls,
/// its top being at `origin`.
fn clock(
    tempo: &TempoMap,
    rate: u32,
    at: MusicalTime,
    origin: MusicalTime,
    end: MusicalTime,
    follows: bool,
) -> PreviewClock {
    // A step a sixteenth, some way past the end of the song: a pattern left
    // going past that keeps the last tempo there was.
    const PAST: i64 = 1024;
    const MOST: i64 = 1 << 18;
    let step = MusicalTime::BEAT.0 / 4;
    PreviewClock {
        per_unit: f64::from(rate) * 60.0 / tempo.bpm_at_tick(at).max(1.0) / PPQN as f64,
        grid: follows.then(|| {
            let steps = (end.max(origin).0 / step + PAST).min(MOST);
            PreviewGrid {
                step: step as f64,
                at: (0..=steps)
                    .map(|k| tempo.ticks_to_samples(MusicalTime(k * step), rate))
                    .collect(),
                origin: origin.0 as f64,
                line: 0.0,
            }
        }),
    }
}

/// A drum file's pitch as one the drum machine has a sound for: the same key
/// some octaves off, for the few outside the General MIDI kit.
fn onto_the_kit(pitch: u8) -> u8 {
    let mut p = pitch;
    while p < *DRUMS.start() {
        p += 12;
    }
    while p > *DRUMS.end() {
        p -= 12;
    }
    p
}

fn db_to_lin(db: f32) -> f32 {
    applause_dsp::db_to_lin(db)
}

/// A file as it was when it was read.
#[derive(Clone, Debug, PartialEq)]
struct Key {
    path: PathBuf,
    rate: u32,
    size: u64,
    modified: Option<SystemTime>,
}

impl Key {
    fn of(path: &Path, rate: u32) -> Self {
        let meta = std::fs::metadata(path).ok();
        Self {
            path: path.to_path_buf(),
            rate,
            size: meta.as_ref().map_or(0, |m| m.len()),
            modified: meta.and_then(|m| m.modified().ok()),
        }
    }
}

/// What has been read lately, newest last.
#[derive(Default)]
struct Cache {
    files: VecDeque<(Key, Arc<Source>, f64)>,
    /// The last SoundFont, which may take a second to read and is as likely as
    /// not what the next preview wants too.
    font: Option<Arc<applause_dsp::soundfont::Bank>>,
}

impl Cache {
    fn get(&mut self, key: &Key) -> Option<(Arc<Source>, f64)> {
        let i = self.files.iter().position(|(k, ..)| k == key)?;
        let had = self.files.remove(i)?;
        let out = (Arc::clone(&had.1), had.2);
        self.files.push_back(had);
        Some(out)
    }

    /// Keep a file that has been read — whole, or as much of it as is ever
    /// played. A file given up on part-way is not kept as if it were all there.
    fn keep(&mut self, key: Key, source: Arc<Source>, seconds: f64) {
        let rate = f64::from(key.rate);
        if (source.frames() as f64) < seconds.min(LONGEST) * rate - 2.0 {
            return;
        }
        self.files.push_back((key, source, seconds));
        let size = |s: &Source| s.frames() * s.channels();
        while self.files.len() > 1
            && self.files.iter().map(|(_, s, _)| size(s)).sum::<usize>() > KEEP
        {
            self.files.pop_front();
        }
    }
}
