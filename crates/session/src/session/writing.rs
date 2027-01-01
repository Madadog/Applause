//! **Writing the project down without holding anybody up.**
//!
//! A project can be gigabytes of recordings, and the disk may be a slow one. So
//! a save and an autosave are in three parts:
//!
//! 1. Here and now ([`Session::begin`]): the plugins are asked for what they
//!    keep to themselves, which their standards allow on this thread alone, and
//!    a [`Paper`] is made of the project as it stands. That is cheap: the
//!    tracks and the sounds are shared, not copied.
//! 2. On a thread of its own ([`Paper::write`]): everything that touches the
//!    disk. Recordings are given files, the document is turned into text, and
//!    the package is packed.
//! 3. Here again, from [`Session::poll`] ([`Session::finish`]): what was
//!    written is taken note of.
//!
//! The project may be played and edited meanwhile. What is written is what
//! there was at the first part, and what has been done since is unsaved.
//!
//! **One at a time**, for each session: a save asked for while something is
//! being written has its turn after it, with the project as it is by then.
//! Whatever puts another document in place waits for all of it first
//! ([`Session::finish_writing`]), or it would be taken for that one's.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::Arc;
use std::thread::JoinHandle;

use applause_engine::Source;
use applause_model::clip::AudioSource;
use applause_model::package;
use applause_model::track::Track;
use applause_model::{Document, Origin, PackageError, SaveReport, SessionPrefs};

use super::{aside, song_preview, Home, Session, BELONGS_TO, IMPORTED};

/// How a save that was [begun](Session::begin_save) went.
#[derive(Debug)]
pub struct Saved {
    pub path: PathBuf,
    /// As [`Session::save`] returns it.
    pub result: Result<SaveReport, PackageError>,
}

/// What a session is writing, will write, and has written.
#[derive(Default)]
pub(super) struct Writing {
    job: Option<Job>,
    /// Saves that wait for it.
    queue: VecDeque<PathBuf>,
    /// Saves nobody has been told of yet.
    saved: Vec<Saved>,
    /// The last autosave, likewise: the revision it holds.
    aside: Option<Result<u64, PackageError>>,
}

impl Drop for Writing {
    /// Not cut short: what was asked for is on the disk when the session goes,
    /// and the files it is made from are there until then.
    fn drop(&mut self) {
        if let Some(thread) = self.job.as_mut().and_then(|j| j.thread.take()) {
            let _ = thread.join();
        }
    }
}

/// Something being written.
struct Job {
    to: To,
    /// Of the project, when it was begun.
    revision: u64,
    /// The takes it was given, to tell whether they are still the same.
    takes: Vec<(u64, Arc<Source>)>,
    preview: Option<song_preview::Wanted>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<Written>>,
}

#[derive(Clone)]
enum To {
    /// A package, by Save or Save As.
    Package(PathBuf),
    /// An autosave's folder, and the takes the document has all of, whose
    /// copies there can go once it is written.
    Aside(PathBuf, HashSet<u64>),
}

/// What came of it.
struct Written {
    /// Takes that have a file now, whether or not the rest went well.
    bound: Vec<(u64, PathBuf)>,
    kept: HashMap<PathBuf, PathBuf>,
    /// The report, and whether the package is a single file.
    result: Result<(SaveReport, bool), PackageError>,
}

/// A take in a [`Paper`].
struct Take {
    /// Its file, if it had one that was there when last looked.
    file: Option<PathBuf>,
    /// How it was made, and at what rate, if the session has it still.
    made: Option<(u32, Arc<Source>)>,
    /// Where to write it.
    path: PathBuf,
}

/// The project as it stood, with all that is needed to write it.
struct Paper {
    document: Document,
    prefs: SessionPrefs,
    takes: BTreeMap<u64, Take>,
    takes_dir: PathBuf,
    stamp: String,
    packed: HashMap<PathBuf, PathBuf>,
    kept: HashMap<PathBuf, PathBuf>,
    home: Option<Home>,
}

/// Write a take to `path`: all of it, or nothing. Two threads may be doing the
/// same one, a save and a clip copied into another project.
pub(super) fn write_take(path: &Path, rate: u32, source: &Source) -> std::io::Result<()> {
    static NTH: AtomicU64 = AtomicU64::new(0);
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(".part-{}", NTH.fetch_add(1, Relaxed)));
    let tmp = PathBuf::from(tmp);
    let channels: Vec<&[f32]> = (0..source.channels()).map(|c| source.channel(c)).collect();
    let written = applause_audio_file::write_f32(&tmp, &channels, rate)
        .and_then(|()| std::fs::rename(&tmp, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

/// The takes a document names.
fn takes_of(document: &Document) -> BTreeSet<u64> {
    let sources = document.audio_sources();
    let takes = sources.filter_map(|s| match s {
        AudioSource::Take(id) => Some(*id),
        _ => None,
    });
    takes.collect()
}

/// Name the files takes have in place of the takes.
fn name_files(document: &mut Document, files: &BTreeMap<u64, PathBuf>) {
    // Only the tracks that have one: to write to a track is to copy it, while
    // there is a state to go back to that has it as well.
    let has = |t: &Track| {
        t.audio_sources()
            .any(|s| matches!(s, AudioSource::Take(id) if files.contains_key(id)))
    };
    let master = std::iter::once(&mut document.master.strip);
    let played = document.tracks.filter_mut(has).chain(master).flat_map(|t| t.audio_sources_mut());
    let mixes = document.scenes.iter_mut().chain(document.other_mix.iter_mut().map(|o| &mut o.mix));
    for source in played.chain(mixes.flat_map(|m| m.sounds_mut())) {
        if let AudioSource::Take(id) = source {
            if let Some(path) = files.get(id) {
                *source = AudioSource::File(path.clone());
            }
        }
    }
}

impl Paper {
    /// All of the writing. On a thread of its own.
    fn write(
        mut self,
        to: &To,
        preview: Option<&song_preview::Wanted>,
        stop: &AtomicBool,
    ) -> Written {
        let mut bound = Vec::new();
        let result = self.write_down(to, preview, stop, &mut bound);
        Written {
            bound,
            kept: self.kept,
            result,
        }
    }

    fn write_down(
        &mut self,
        to: &To,
        preview: Option<&song_preview::Wanted>,
        stop: &AtomicBool,
        bound: &mut Vec<(u64, PathBuf)>,
    ) -> Result<(SaveReport, bool), PackageError> {
        self.write_takes(stop, bound)?;
        self.name_copies();
        called_off(stop)?;
        match to {
            To::Aside(dir, finished) => {
                self.write_aside(dir)?;
                aside::remove(dir, finished);
                Ok((SaveReport::default(), false))
            }
            To::Package(path) => {
                let bytes = preview.and_then(|p| p.bytes());
                // A package is an archive unless the path is already a folder —
                // the single-file form is the default, and opting out is done
                // by having a folder there.
                let report = match package::classify(path) {
                    package::Kind::Folder => {
                        package::save_folder(&self.document, &self.prefs, path)?
                    }
                    _ => package::save_archive_with(&self.document, &self.prefs, bytes, path)?,
                };
                if let Some(preview) = preview {
                    preview.tell_folder(path);
                }
                Ok((report, package::is_archive(path)))
            }
        }
    }

    /// Give every take the document plays a file, so a save can package it.
    ///
    /// A take is audio the session made — recorded, or rendered by a freeze —
    /// and holds in memory, and a package can only copy files. So each is
    /// written once, as a float WAV in this machine's cache, and the package
    /// copies that in like any other.
    fn write_takes(
        &mut self,
        stop: &AtomicBool,
        bound: &mut Vec<(u64, PathBuf)>,
    ) -> Result<(), PackageError> {
        let mut files = BTreeMap::new();
        for (&id, take) in &self.takes {
            called_off(stop)?;
            // Written once, and again if somebody has emptied the cache since.
            if let Some(file) = take.file.as_ref().filter(|p| p.exists()) {
                files.insert(id, file.clone());
                continue;
            }
            // One the session no longer holds cannot be written; the package
            // reports it as unpackaged, which is the truth.
            let Some((rate, source)) = &take.made else {
                continue;
            };
            write_take(&take.path, *rate, source)?;
            bound.push((id, take.path.clone()));
            files.insert(id, take.path.clone());
        }
        name_files(&mut self.document, &files);
        Ok(())
    }

    /// Where audio cannot be read where the document names it, or cannot be
    /// named in a file, name where a copy of it is.
    ///
    /// A project keeps what it was saved with. The document goes on naming the
    /// file a sound was imported from, and once that has gone the package is
    /// all there is of it, about to be written over.
    ///
    /// Only what is written: the session's own document, and every one its
    /// history has, name what it holds the sound under.
    fn name_copies(&mut self) {
        let mut document = std::mem::take(&mut self.document);
        for source in document.audio_sources_mut() {
            if let AudioSource::File(path) = source {
                if path.to_str().is_none() || !path.exists() {
                    if let Some(copy) = self.kept_copy(path) {
                        *path = copy;
                    }
                }
            }
        }
        self.document = document;
    }

    /// A copy of `path` among the session's own files, made if there is none:
    /// of the file, or of what the project was last saved with of it.
    fn kept_copy(&mut self, path: &Path) -> Option<PathBuf> {
        if let Some(copy) = self.kept.get(path).filter(|c| c.exists()) {
            return Some(copy.clone());
        }
        // In a folder each, so that it is called what it was.
        let folder = (0u32..)
            .map(|n| self.takes_dir.join(format!("kept-{}-{n}", self.stamp)))
            .find(|d| !d.exists())?;
        let copy = folder.join(path.file_name()?.to_string_lossy().as_ref());
        let made = (|| {
            if path.exists() {
                std::fs::create_dir_all(&folder).ok()?;
                return std::fs::copy(path, &copy).ok();
            }
            let inside = self.packed.get(path)?;
            let home = self.home.as_ref()?;
            std::fs::create_dir_all(&folder).ok()?;
            match package::is_archive(&home.path) {
                true => package::unzip_one(&home.path, inside, &copy).ok(),
                false => std::fs::copy(home.folder.join(inside), &copy).ok(),
            }
        })();
        if made.is_none() {
            let _ = std::fs::remove_dir_all(&folder);
            return None;
        }
        self.kept.insert(path.to_path_buf(), copy.clone());
        Some(copy)
    }

    /// The document and the preferences, no audio copied, and a note of which
    /// project it is.
    fn write_aside(&self, dir: &Path) -> Result<(), PackageError> {
        package::write_bare(&self.document, &self.prefs, dir)?;
        let note = match &self.home {
            Some(h) => {
                let from = match h.origin {
                    Origin::Native => String::new(),
                    Origin::Imported { version } => format!("{IMPORTED}{version}\n"),
                };
                format!("{}\n{}\n{from}", h.path.display(), h.folder.display())
            }
            None => String::new(),
        };
        std::fs::write(dir.join(BELONGS_TO), note)?;
        Ok(())
    }
}

fn called_off(stop: &AtomicBool) -> Result<(), PackageError> {
    match stop.load(Relaxed) {
        true => Err(PackageError::Io(std::io::Error::other("called off"))),
        false => Ok(()),
    }
}

impl Session {
    /// Save the project, capturing every live plugin's patch first, and wait
    /// for it. A window [begins](Self::begin_save) one instead.
    ///
    /// The report is not an error — the save succeeded — but a non-empty one is
    /// the single thing worth telling the user about, because it is exactly the
    /// list of reasons the project will not open somewhere else.
    pub fn save(&mut self, path: &Path) -> Result<SaveReport, PackageError> {
        self.finish_writing();
        self.begin(To::Package(path.to_path_buf()));
        self.finish();
        match self.writes.saved.pop() {
            Some(saved) => saved.result,
            None => Err(broken_off()),
        }
    }

    /// Save the project as it stands, and go on meanwhile. [`poll`](Self::poll)
    /// sees to the end of it, and [`take_saved`](Self::take_saved) says how it
    /// went. Until then the project is as unsaved as it was.
    ///
    /// While something else is being written this waits for it, and is of the
    /// project as it is by then.
    pub fn begin_save(&mut self, path: &Path) {
        if self.writes.job.is_none() {
            self.begin(To::Package(path.to_path_buf()));
        } else if self.writes.queue.back().is_none_or(|last| last != path) {
            self.writes.queue.push_back(path.to_path_buf());
        }
    }

    /// The saves that have ended since this was last asked, in order.
    pub fn take_saved(&mut self) -> Vec<Saved> {
        std::mem::take(&mut self.writes.saved)
    }

    /// Where the project is being saved, if it is: the last place asked for.
    pub fn saving_to(&self) -> Option<&Path> {
        let now = self.writes.job.as_ref().and_then(|j| match &j.to {
            To::Package(path) => Some(path),
            To::Aside(..) => None,
        });
        self.writes.queue.back().or(now).map(PathBuf::as_path)
    }

    /// Whether anything is being written, a save or an autosave, so that an app
    /// which only wakes for input knows to come back.
    pub fn writes_pending(&self) -> bool {
        self.writes.job.is_some()
    }

    /// Write the project as it stands into `dir`, to be recovered after a
    /// crash: the document and preferences, with plugins' patches captured and
    /// takes given files first, but no audio copied — and a note of which
    /// project it is. The project's own file is untouched, and the work stays
    /// unsaved. Waits for it, as [`save`](Self::save) does.
    pub fn autosave(&mut self, dir: &Path) -> Result<(), PackageError> {
        self.finish_writing();
        self.begin_autosave(dir);
        self.finish();
        self.take_autosaved()
            .unwrap_or_else(|| Err(broken_off()))
            .map(|_| ())
    }

    /// [`autosave`](Self::autosave), going on meanwhile. Whether it was begun:
    /// not while something else is being written.
    pub fn begin_autosave(&mut self, dir: &Path) -> bool {
        if self.writes_pending() {
            return false;
        }
        let finished = self.finished_aside();
        self.begin(To::Aside(dir.to_path_buf(), finished));
        true
    }

    /// How the last autosave went, if one has ended since this was last asked:
    /// the [revision](Self::revision) it holds.
    pub fn take_autosaved(&mut self) -> Option<Result<u64, PackageError>> {
        self.writes.aside.take()
    }

    /// Have no autosave under way: what it is of is being thrown away. One that
    /// is gets no further than the file it is at, and nobody is told of it.
    pub fn call_off_autosave(&mut self) {
        let aside = |j: &Job| matches!(j.to, To::Aside(..));
        if let Some(job) = self.writes.job.as_ref().filter(|j| aside(j)) {
            job.stop.store(true, Relaxed);
            self.finish();
            self.next_save();
        }
        self.writes.aside = None;
    }

    /// Wait until all that was asked for is written.
    pub fn finish_writing(&mut self) {
        while self.writes.job.is_some() {
            self.finish();
            self.next_save();
        }
    }

    /// The once-a-frame part: take note of what has been written, and begin
    /// what waited for it.
    pub(super) fn tend_writing(&mut self) {
        let done = |j: &Job| j.thread.as_ref().is_none_or(|t| t.is_finished());
        if self.writes.job.as_ref().is_some_and(done) {
            self.finish();
            self.next_save();
        }
    }

    fn next_save(&mut self) {
        if let Some(path) = self.writes.queue.pop_front() {
            self.begin(To::Package(path));
        }
    }

    /// The first part.
    fn begin(&mut self, to: To) {
        // A plugin's own state blob lives only inside the plugin, so this is
        // the moment it enters the document. Amended rather than commanded: the
        // user did not do this, so it is not undoable, and a state blob is
        // kilobytes, so it must not be snapshotted.
        self.capture_plugins();
        self.history.state_rate(self.cfg.sample_rate as u32);
        let paper = self.paper(self.history.document().clone());
        let held = |(id, t): (&u64, &Take)| Some((*id, Arc::clone(&t.made.as_ref()?.1)));
        let (preview, before) = match &to {
            To::Package(_) => {
                let (wanted, before) = self.before_saving();
                (Some(wanted), before)
            }
            To::Aside(..) => (None, None),
        };
        let mut job = Job {
            to: to.clone(),
            revision: self.revision(),
            takes: paper.takes.iter().filter_map(held).collect(),
            preview: preview.clone(),
            stop: Arc::default(),
            thread: None,
        };
        let stop = Arc::clone(&job.stop);
        let work = move || {
            // A preview may be on its way into the same package.
            if let Some(thread) = before {
                let _ = thread.join();
            }
            paper.write(&to, preview.as_ref(), &stop)
        };
        job.thread = std::thread::Builder::new()
            .name("applause-save".into())
            .spawn(work)
            .ok();
        self.writes.job = Some(job);
    }

    /// What it takes to write `document`, which is this project or a part of it.
    fn paper(&self, document: Document) -> Paper {
        let takes = takes_of(&document).into_iter().map(|id| {
            let take = Take {
                file: self.bound.get(&id).cloned(),
                made: self.sources.as_made(id),
                path: self.take_path(id),
            };
            (id, take)
        });
        Paper {
            takes: takes.collect(),
            document,
            prefs: self.prefs.clone(),
            takes_dir: self.takes_dir.clone(),
            stamp: self.stamp.clone(),
            packed: self.packed.clone(),
            kept: self.kept.clone(),
            home: self.home.clone(),
        }
    }

    /// Write what `part` makes of the project into a package of its own at
    /// `path`, with the recordings that part plays: some of its tracks, to have
    /// in other songs, or all of it, to begin others from. The project is no
    /// more saved than it was, and stays where it is. Waits for it.
    pub fn save_part(
        &mut self,
        path: &Path,
        part: impl FnOnce(&Document) -> Document,
    ) -> Result<SaveReport, PackageError> {
        self.finish_writing();
        // As in `begin`: a plugin's own state is only in the plugin until now.
        self.capture_plugins();
        self.history.state_rate(self.cfg.sample_rate as u32);
        let paper = self.paper(part(self.history.document()));
        let held = |(id, t): (&u64, &Take)| Some((*id, Arc::clone(&t.made.as_ref()?.1)));
        let takes: Vec<_> = paper.takes.iter().filter_map(held).collect();
        let to = To::Package(path.to_path_buf());
        let written = paper.write(&to, None, &AtomicBool::new(false));
        self.kept = written.kept;
        self.bind_takes(&takes, written.bound);
        written.result.map(|(report, _)| report)
    }

    /// The last part, waiting for the one before it.
    fn finish(&mut self) {
        let Some(mut job) = self.writes.job.take() else {
            return;
        };
        let written = job.thread.take().and_then(|t| t.join().ok());
        // No thread to be had, or it came to grief.
        let written = written.unwrap_or_else(|| Written {
            bound: Vec::new(),
            kept: self.kept.clone(),
            result: Err(broken_off()),
        });
        self.kept = written.kept;
        self.bind_takes(&job.takes, written.bound);
        match job.to {
            To::Aside(_, finished) => {
                if written.result.is_ok() {
                    self.forget_aside(&finished);
                }
                self.writes.aside = Some(written.result.map(|_| job.revision));
            }
            To::Package(path) => {
                let result = written.result.map(|(report, archive)| {
                    self.saved_as(&path, job.revision, &report, archive);
                    if let Some(preview) = job.preview {
                        self.after_saving(&path, job.revision, &preview);
                    }
                    report
                });
                self.writes.saved.push(Saved { path, result });
            }
        }
    }

    /// The project as it was at `revision` is in the package at `path`.
    fn saved_as(&mut self, path: &Path, revision: u64, report: &SaveReport, archive: bool) {
        self.history.mark_saved_at(revision);
        // What the package has of what the document names, by the names the
        // document has for it.
        self.packed = report.packed.iter().cloned().collect();
        for (named, copy) in &self.kept {
            if let Some(inside) = self.packed.get(copy).cloned() {
                self.packed.insert(named.clone(), inside);
            }
        }
        let was = self.home.as_ref().filter(|_| archive);
        self.home = Some(Home {
            path: path.to_path_buf(),
            folder: was.map_or_else(|| path.to_path_buf(), |h| h.folder.clone()),
            origin: Origin::Native,
        });
    }

    /// Takes have been given files: name those in the document. Amended rather
    /// than commanded, like a plugin's state: the user did nothing, and the
    /// sound is the same.
    ///
    /// `given` are the takes as they were then. One that has become longer
    /// since, as a recording does that is heard before it is finished, is not
    /// what is in the file.
    fn bind_takes(&mut self, given: &[(u64, Arc<Source>)], files: Vec<(u64, PathBuf)>) {
        for (take, path) in files {
            let now = self.sources.as_made(take);
            let was = given.iter().find(|(id, _)| *id == take);
            if matches!((&now, was), (Some((_, a)), Some((_, b))) if Arc::ptr_eq(a, b)) {
                self.sources.bind(take, &path);
                self.bound.insert(take, path);
            }
        }
        let named = takes_of(self.history.document());
        if named.iter().any(|take| self.bound.contains_key(take)) {
            let bound = &self.bound;
            self.history.amend(|document| name_files(document, bound));
            self.publish();
        }
    }

    /// Where the file of a take goes.
    fn take_path(&self, take: u64) -> PathBuf {
        self.takes_dir
            .join(format!("take-{}-{take}.wav", self.stamp))
    }

    /// A file holding `take`, written if it has none yet: how audio this
    /// session has only in memory leaves it. `None` if there is no such audio.
    ///
    /// The file is where a save would put it (see [`Paper::write_takes`]), and
    /// lasts as long as the takes folder does.
    pub fn take_file(&mut self, take: u64) -> std::io::Result<Option<PathBuf>> {
        // Written once, and again if somebody has emptied the cache since.
        if let Some(path) = self.bound.get(&take).filter(|p| p.exists()) {
            return Ok(Some(path.clone()));
        }
        let Some((rate, source)) = self.sources.as_made(take) else {
            return Ok(None);
        };
        let path = self.take_path(take);
        write_take(&path, rate, &source)?;
        self.sources.bind(take, &path);
        self.bound.insert(take, path.clone());
        Ok(Some(path))
    }
}

fn broken_off() -> PackageError {
    PackageError::Io(std::io::Error::other("the writing broke off"))
}
