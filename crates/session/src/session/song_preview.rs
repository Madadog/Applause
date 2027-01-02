//! **A few seconds of how a project sounds**, kept in its package so that a
//! browser can play it without opening it — see [`applause_model::glance`].
//!
//! # After the save, never during it
//!
//! The audio has to be rendered, and a project with a chain of heavy plugins
//! can take seconds over five of them. So a save writes the package with the
//! preview it already had — an older one is far better than none — and asks for
//! a new one. That is made later, once nobody is using the engine, on a thread
//! of its own, and put in the package by a second, separate write that leaves
//! the saved file alone if anything at all goes wrong.
//!
//! # Borrowing the engine
//!
//! It is rendered by the session's own engine, because a project sounds like
//! its plugins and there is one copy of each: loading every plugin again for
//! this would cost more than the rest of the save put together, and not every
//! plugin survives it. The engine is taken as a bounce takes it, so the device
//! plays silence for the while — which nobody can hear, since the conditions
//! for starting are that nothing is playing, ringing, armed and monitored, or
//! coming in from a keyboard. The moment somebody wants it — play, an edit, a
//! key — it is handed back within a block, and the render is tried again when
//! things are next quiet. What was ringing in the instruments is run out
//! before they are given back, so none of it leaks into the room.
//!
//! An edit calls it off altogether: what is saved is no longer what would be
//! rendered, and the next save will ask again.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use applause_engine::Engine;
use applause_model::glance;
use applause_model::Document;
use applause_time::MusicalTime;

use crate::audio::EngineCell;

use super::Session;

/// How long a preview is, in seconds.
pub const SECONDS: f64 = 5.0;
/// How long the app has to have been quiet before the engine is borrowed.
const QUIET: Duration = Duration::from_millis(1200);
/// Below this, in LUFS, nothing is ringing.
const RINGING: f32 = -70.0;
/// How far into the song a beginning is looked for, in seconds of audio.
const SEARCH: f64 = 180.0;
/// The window a level is measured over, in seconds.
const WINDOW: f64 = 0.02;
/// What counts as having begun, as an RMS level: properly, and — for a song
/// that never gets there — barely.
const AUDIBLE: f32 = 0.016; // -36 dBFS
const FAINT: f32 = 0.001; // -60 dBFS
/// The most that ringing instruments are run out for, in seconds.
const RUN_OUT: f64 = 12.0;

/// The preview this session has, and the making of the next.
#[derive(Default)]
pub(super) struct SongPreview {
    /// Whether projects are given one, where the project does not say.
    on: bool,
    /// What the open project's preview is, and the revision it was made from
    /// (`None` for one that came with the file).
    have: Option<(Arc<Vec<u8>>, Option<u64>)>,
    /// A package saved without one as new as itself.
    due: Option<(PathBuf, u64)>,
    /// When something was last going on.
    busy: Option<Instant>,
    /// Live MIDI messages as of the last look.
    midi: u64,
    making: Option<Making>,
}

impl SongPreview {
    pub fn is_on(&self) -> bool {
        self.on
    }

    /// The same choice, for a project opened beside this one.
    pub fn like(other: &Self) -> Self {
        Self {
            on: other.on,
            ..Self::default()
        }
    }
}

/// A render and the write that follows it, under way.
struct Making {
    revision: u64,
    path: PathBuf,
    /// Give the engine back.
    yield_engine: Arc<AtomicBool>,
    /// Give up, write and all.
    stop: Arc<AtomicBool>,
    made: Arc<Mutex<Outcome>>,
    thread: Option<JoinHandle<()>>,
}

#[derive(Default)]
enum Outcome {
    /// Interrupted, or not finished.
    #[default]
    Unfinished,
    /// A song with nothing in it to hear.
    Silent,
    Made(Arc<Vec<u8>>),
}

impl Drop for Making {
    fn drop(&mut self) {
        self.yield_engine.store(true, Relaxed);
        self.stop.store(true, Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// The preview a save is to put in the package: the one there is.
#[derive(Clone)]
pub(super) struct Wanted {
    /// Whether the project is to have one.
    wanted: bool,
    /// Whether it is of the project as it is saved.
    current: bool,
    have: Option<Arc<Vec<u8>>>,
}

impl Wanted {
    pub fn bytes(&self) -> Option<&[u8]> {
        self.have.as_ref().map(|b| b.as_slice())
    }

    /// A folder keeps whatever is in it, so it has to be told.
    pub fn tell_folder(&self, path: &Path) {
        if path.is_dir() && (!self.wanted || self.current) {
            let _ = glance::write_preview(path, self.bytes(), &|| false);
        }
    }
}

impl Session {
    /// Whether projects saved from here on are given a few seconds of audio
    /// for a browser to play. Off until an app says: a project can override it
    /// for itself ([`SessionPrefs::audio_preview`]).
    ///
    /// [`SessionPrefs::audio_preview`]: applause_model::SessionPrefs::audio_preview
    pub fn set_song_previews(&mut self, on: bool) {
        self.song_preview.on = on;
    }

    /// Whether this project is to have one.
    pub fn saves_song_preview(&self) -> bool {
        self.prefs.audio_preview.unwrap_or(self.song_preview.on)
    }

    /// Whether a saved package is still waiting for its preview, so that an
    /// app which only wakes for input knows to come back.
    pub fn song_preview_due(&self) -> bool {
        self.song_preview.due.is_some() || self.song_preview.making.is_some()
    }

    /// Hand the engine back to whoever is asking, if a preview has it. At most
    /// a block's wait; nothing, when there is none.
    pub(super) fn want_engine(&mut self) {
        // One that is being exported with is not given back for the asking: it
        // is called off, and that is waited for.
        self.hearing = None;
        if self.exporting.take().is_some() {
            self.after_writing();
        }
        let Some(m) = &self.song_preview.making else {
            return;
        };
        if m.thread.as_ref().is_some_and(|t| !t.is_finished()) {
            m.yield_engine.store(true, Relaxed);
            drop(self.cell.take());
        }
        self.song_preview.busy = Some(Instant::now());
    }

    /// Before a save: let go of the engine and of the package, and say what
    /// preview is to go into it. With the thread that may still be at the
    /// package, which has been told to leave it, and is to be waited for by
    /// whoever writes it.
    pub(super) fn before_saving(&mut self) -> (Wanted, Option<JoinHandle<()>>) {
        self.want_engine();
        let at_it = self.song_preview.making.take().and_then(|mut m| {
            m.stop.store(true, Relaxed);
            m.thread.take()
        });
        let wanted = self.saves_song_preview();
        let have = self.song_preview.have.clone().filter(|_| wanted);
        let revision = self.revision();
        let current = have.as_ref().is_some_and(|(_, of)| *of == Some(revision));
        let have = have.map(|(bytes, _)| bytes);
        (Wanted { wanted, current, have }, at_it)
    }

    /// The package at `path` is written, with the project as it was at
    /// `revision`: see to a new preview if there should be one.
    pub(super) fn after_saving(&mut self, path: &Path, revision: u64, was: &Wanted) {
        let due = was.wanted && !was.current;
        self.song_preview.due = due.then(|| (path.to_path_buf(), revision));
        self.song_preview.busy = Some(Instant::now());
    }

    /// Adopt the preview a package came with, or none: the last project's goes
    /// with the last project.
    pub(super) fn load_song_preview(&mut self, folder: Option<&Path>) {
        self.want_engine();
        self.song_preview.making = None;
        self.song_preview.due = None;
        self.song_preview.have = folder
            .and_then(|f| glance::read_preview(f).ok().flatten())
            .map(|b| (Arc::new(b), None));
    }

    /// The once-a-frame part: begin a render when it is due and nobody is
    /// using the engine, and take in one that has finished.
    pub(super) fn tend_song_preview(&mut self) {
        // Not into a package that is being written.
        if !self.song_preview_due() || self.saving_to().is_some() || self.exporting.is_some()
            || self.hearing.is_some()
        {
            return;
        }
        self.finish_making();
        let Some((path, revision)) = self.song_preview.due.clone() else {
            return;
        };
        if self.song_preview.making.is_some() {
            return;
        }
        // What was saved is not what is open any more.
        if revision != self.revision() {
            self.song_preview.due = None;
            return;
        }
        if self.in_use() {
            self.song_preview.busy = Some(Instant::now());
            return;
        }
        // It would be silent where a voice has not found its words yet.
        if !self.plugins.waiting().is_empty() {
            return;
        }
        // With no device there is nobody to be quiet for.
        let quiet = self.song_preview.busy.is_none_or(|b| b.elapsed() > QUIET);
        if self.device.is_none() || quiet {
            self.start_making(path, revision);
        }
    }

    /// Whether anybody would notice the engine being gone.
    fn in_use(&mut self) -> bool {
        let heard = self.shared.health().midi_in;
        let keys = std::mem::replace(&mut self.song_preview.midi, heard) != heard;
        let doc = self.history.document();
        let hears = |t: &applause_model::track::Track| match self.record.monitoring_for(t.id) {
            crate::Monitoring::Off => false,
            crate::Monitoring::Always => true,
            _ => t.arm,
        };
        let monitoring = doc.tracks.iter().any(hears);
        keys || monitoring
            || self.behind
            || self.transient.playing
            || self.transient.recording
            || self.auditioning.is_some()
            || self.previewer.is_playing()
            || (self.device.is_some() && self.shared.loudness().0 > RINGING)
    }

    fn start_making(&mut self, path: PathBuf, revision: u64) {
        let doc = self.history.document();
        let Some(begins) = first_thing(doc) else {
            // Nothing in it to hear, so nothing to keep — or to keep on
            // keeping, if what there was has been deleted.
            self.song_preview.due = None;
            self.song_preview.have = None;
            return;
        };
        let rate = self.cfg.sample_rate;
        let (from, end) = (self.samples(begins), self.samples(self.end()));
        let yield_engine = Arc::new(AtomicBool::new(false));
        let stop = Arc::new(AtomicBool::new(false));
        let made = Arc::new(Mutex::new(Outcome::Unfinished));
        let work = {
            let (cell, path) = (Arc::clone(&self.cell), path.clone());
            let (yield_engine, stop) = (Arc::clone(&yield_engine), Arc::clone(&stop));
            let made = Arc::clone(&made);
            move || {
                let Some(heard) = render(&cell, from, end, rate, &yield_engine) else {
                    return;
                };
                let outcome = match heard {
                    Some((l, r)) => {
                        let same = l == r;
                        let r = if same { &[][..] } else { &r };
                        let Some(bytes) = crate::packed::pack(&l, r, rate as u32) else {
                            return;
                        };
                        let bytes = Arc::new(bytes);
                        // Failing leaves the package as it was saved, which is
                        // a good package: there is nothing to tell anyone.
                        let _ = glance::write_preview(&path, Some(&bytes), &|| stop.load(Relaxed));
                        Outcome::Made(bytes)
                    }
                    None => Outcome::Silent,
                };
                *made.lock().unwrap_or_else(|e| e.into_inner()) = outcome;
            }
        };
        let thread = std::thread::Builder::new()
            .name("applause-song-preview".into())
            .spawn(work)
            .ok();
        self.song_preview.making = Some(Making {
            revision,
            path,
            yield_engine,
            stop,
            made,
            thread,
        });
    }

    /// Take in a render that has finished. One that was interrupted is still
    /// due.
    fn finish_making(&mut self) {
        let done = |m: &Making| m.thread.as_ref().is_none_or(|t| t.is_finished());
        if !self.song_preview.making.as_ref().is_some_and(done) {
            return;
        }
        let Some(m) = self.song_preview.making.take() else {
            return;
        };
        let outcome = std::mem::take(&mut *m.made.lock().unwrap_or_else(|e| e.into_inner()));
        self.song_preview.have = match outcome {
            Outcome::Unfinished => return,
            Outcome::Silent => None,
            Outcome::Made(bytes) => Some((bytes, Some(m.revision))),
        };
        if self.song_preview.due.as_ref() == Some(&(m.path.clone(), m.revision)) {
            self.song_preview.due = None;
        }
    }

    /// Make the preview a save asked for, now, and wait for it. For a test, or
    /// a program with nothing else to do; `false` if none was due or it could
    /// not be made.
    pub fn finish_song_preview(&mut self) -> bool {
        self.finish_writing();
        self.finish_making();
        let Some((path, revision)) = self.song_preview.due.clone() else {
            return false;
        };
        if self.song_preview.making.is_none() {
            let _ = self.get_ready();
            self.start_making(path, revision);
        }
        if let Some(t) = self
            .song_preview
            .making
            .as_mut()
            .and_then(|m| m.thread.take())
        {
            let _ = t.join();
        }
        self.finish_making();
        self.song_preview.due.is_none() && self.song_preview.have.is_some()
    }
}

/// Where the first thing that could be heard is: the first unmuted note or
/// audio on an unmuted track. `None` for a project with neither.
fn first_thing(doc: &Document) -> Option<MusicalTime> {
    let solo = doc.tracks.iter().any(|t| t.solo);
    doc.tracks
        .iter()
        .filter(|t| !t.mute && t.in_song() && (!solo || t.solo || t.solo_isolate))
        .flat_map(|t| {
            let notes = crate::compile::heard(&t.clips, &t.hushed).into_iter().map(|n| n.start);
            let audio = t.audio_clips.iter().filter(|c| !c.muted).map(|c| c.start);
            notes.chain(audio)
        })
        .min()
}

type Stereo = (Vec<f32>, Vec<f32>);

/// Find where the song begins to be heard and render [`SECONDS`] from there.
/// `None` if the engine was wanted first; `Some(None)` for a song that is
/// silent all the way.
fn render(
    cell: &EngineCell,
    from: u64,
    end: u64,
    rate: f32,
    wanted: &AtomicBool,
) -> Option<Option<Stereo>> {
    let mut engine = cell.take();
    // Asked for between the starting of this thread and its getting here, in
    // which case somebody is already using it and not a thing may be touched.
    if wanted.load(Relaxed) {
        return None;
    }
    let home = engine.playhead();
    // The project as it stands, as a bounce makes sure of — but without
    // restarting the plugins, which have been quiet a while already.
    engine.drain_updates();
    engine.drain_control();
    // Twice at most: a song that only ever gets faintly loud is rendered again
    // from the top, to the place the first time through found.
    let mut faint = None;
    let mut out = look(&mut engine, from, end, rate, None, wanted, &mut faint);
    if let (Some(None), Some(at)) = (&out, faint) {
        out = look(&mut engine, from, end, rate, Some(at), wanted, &mut None);
    }
    // Handed back quiet, or as near as there is time for.
    let most = match out {
        Some(_) => RUN_OUT,
        None => 0.1,
    };
    engine.run_out((most * f64::from(rate)) as u64);
    engine.seek(home);
    out
}

/// One pass. With `at` given the preview begins there; otherwise it begins
/// where the song is first [`AUDIBLE`], and the first place it was [`FAINT`]
/// is left in `faint`.
fn look(
    engine: &mut Engine,
    from: u64,
    end: u64,
    rate: f32,
    at: Option<u64>,
    wanted: &AtomicBool,
    faint: &mut Option<u64>,
) -> Option<Option<Stereo>> {
    let rate = f64::from(rate);
    let window = ((WINDOW * rate) as usize).max(1);
    let most = (SECONDS * rate) as usize;
    // A tail is part of the song, and so is an instrument slow to speak.
    let last = (end + (2.0 * rate) as u64).min(from + (SEARCH * rate) as u64);
    let chunk = 1024u64;

    engine.seek(from);
    engine.snap();
    let mut run = engine.offline(from);
    let (mut l, mut r) = (Vec::new(), Vec::new());
    // The timeline sample `l[0]` is, and how much of `l` has been measured.
    let (mut base, mut seen) = (from, 0usize);
    let mut begun = None;
    let mut now = from;
    loop {
        if wanted.load(Relaxed) || run.interrupted() {
            return None;
        }
        if let Some(b) = begun {
            if l.len() - b >= most {
                break;
            }
        }
        if now >= last && (begun.is_none() || now >= end + most as u64) {
            break;
        }
        run.render(chunk, &mut l, &mut r);
        now += chunk;
        if begun.is_some() {
            continue;
        }
        if let Some(at) = at {
            if now > at {
                begun = Some((at.saturating_sub(base)) as usize);
            }
        } else {
            while seen + window <= l.len() && begun.is_none() {
                let level = rms(&l[seen..seen + window], &r[seen..seen + window]);
                if level >= AUDIBLE {
                    begun = Some(seen);
                } else if level >= FAINT && faint.is_none() {
                    *faint = Some(base + seen as u64);
                }
                seen += window;
            }
        }
        // What is behind the search is not wanted.
        if begun.is_none() {
            let done = match at {
                Some(_) => l.len(),
                None => seen,
            };
            l.drain(..done);
            r.drain(..done);
            base += done as u64;
            seen = 0;
        }
    }
    let Some(b) = begun else {
        return Some(None);
    };
    let cut =
        |v: Vec<f32>| -> Vec<f32> { v[b.min(v.len())..].iter().take(most).copied().collect() };
    Some(Some(finish(cut(l), cut(r), rate)))
}

fn rms(l: &[f32], r: &[f32]) -> f32 {
    let sum: f32 = l.iter().chain(r).map(|s| s * s).sum();
    (sum / (l.len() + r.len()).max(1) as f32).sqrt()
}

/// Take off the silence at the end, and round both ends off so that neither is
/// a click.
fn finish(mut l: Vec<f32>, mut r: Vec<f32>, rate: f64) -> Stereo {
    let heard = l
        .iter()
        .zip(&r)
        .rposition(|(a, b)| a.abs().max(b.abs()) > FAINT)
        .map_or(0, |i| i + 1);
    l.truncate(heard);
    r.truncate(heard);
    let (into, out) = ((0.003 * rate) as usize, (0.15 * rate) as usize);
    for c in [&mut l, &mut r] {
        for (i, s) in c.iter_mut().take(into).enumerate() {
            *s *= i as f32 / into as f32;
        }
        for (i, s) in c.iter_mut().rev().take(out).enumerate() {
            *s *= i as f32 / out as f32;
        }
    }
    (l, r)
}
