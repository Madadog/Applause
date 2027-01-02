//! **A recording on disk before it is one.**
//!
//! What is recorded is in memory until it is finished, and in no document. So
//! while one is made the engine writes it to a file as it comes
//! ([`EngineHandle::keep_takes_in`](applause_engine::EngineHandle::keep_takes_in)),
//! in a folder beside the autosave, with a list here of what those files are.
//! [`Session::recover`] puts what it finds of them on the timeline, as it would
//! have been had somebody pressed Stop at that moment.
//!
//! What is played on a keyboard is written there as well, each take in a file
//! that says itself which track it is of and where it begins
//! ([`read_noted`](applause_engine::read_noted)): the list is of sound only.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use applause_engine::{FinishedMidi, Source, TakeId};
use applause_model::document::{Command, Document};
use applause_model::ids::TrackId;
use applause_model::track::{TrackCommand, TrackKind};

use super::{filing, Session};

/// Where the recordings are, in an autosave's folder.
const FOLDER: &str = "recording";
/// The list of them: the sample rate, and then a line for each with its number,
/// its track, where in the song it begins, in samples, and the rate those are
/// at if it is another: one from before the device was changed. A pass that had not
/// begun when this was written has a `-` there: the numbers for those are given
/// out beforehand, and a window nobody looks at writes nothing down.
const LIST: &str = "list";

/// What the session knows of the files there are.
#[derive(Default)]
pub(super) struct Aside {
    /// The autosave's folder.
    dir: Option<PathBuf>,
    /// What the list says, if it has been written since there last was nothing
    /// being recorded.
    list: String,
    /// The recordings of sound that have begun, by number: the track, and where
    /// in the song, at which rate. One that is over stays until an autosave has
    /// it.
    begun: BTreeMap<u64, (u64, u64, u32)>,
    /// Every take that was heard of. A file of one that was not is of one that
    /// has begun just now.
    known: HashSet<u64>,
}

/// A recording that was found.
enum Found {
    /// Where it begins, and the rate that is at, as far as the list says.
    Sound(TrackId, Option<u64>, Option<u32>),
    Notes(FinishedMidi),
}

/// The take a file in the folder is of.
fn number(path: &Path) -> Option<u64> {
    path.file_stem()?.to_str()?.parse().ok()
}

/// Remove the copies in an autosave's folder of `these` takes, once the
/// document there has them.
pub(super) fn remove(dir: &Path, these: &HashSet<u64>) {
    let files = std::fs::read_dir(dir.join(FOLDER));
    for file in files.into_iter().flatten().flatten() {
        if number(&file.path()).is_some_and(|take| these.contains(&take)) {
            let _ = std::fs::remove_file(file.path());
        }
    }
}

impl Session {
    /// Have what is recorded written into an autosave's folder as it comes.
    /// Whether there is a recording being made that is, or will be: `dir` has
    /// to have an [`autosave`](Self::autosave) in it for it to be found by.
    ///
    /// To be called again and again, as [`poll`](Self::poll) is.
    pub fn record_aside(&mut self, dir: &Path) -> bool {
        let folder = dir.join(FOLDER);
        self.handle.keep_takes_in(Some(&folder));
        if self.aside.dir.as_deref() != Some(dir) {
            self.aside.dir = Some(dir.to_path_buf());
        }
        let rate = self.cfg.sample_rate as u32;
        let mut any = false;
        for take in self.handle.growing() {
            any = true;
            self.aside.known.insert(take.id.0);
            if !take.midi {
                let begun = (take.node.0, take.start, rate);
                self.aside.begun.entry(take.id.0).or_insert(begun);
            }
        }
        if !any {
            self.aside.list.clear();
            return false;
        }
        let begun = &self.aside.begun;
        let mut list = format!("{rate}\n");
        for (track, takes) in &self.record.takes {
            for take in takes.iter().filter(|t| !begun.contains_key(t)) {
                list.push_str(&format!("{take} {} -\n", track.get()));
            }
        }
        for (take, (track, start, rate)) in begun {
            list.push_str(&format!("{take} {track} {start} {rate}\n"));
        }
        if list != self.aside.list {
            // Through a second file: a list cut short names nothing.
            let (to, tmp) = (folder.join(LIST), folder.join("list.tmp"));
            let written = std::fs::create_dir_all(&folder)
                .and_then(|()| std::fs::write(&tmp, &list))
                .and_then(|()| std::fs::rename(&tmp, &to));
            if written.is_ok() {
                self.aside.list = list;
            }
        }
        true
    }

    /// A take is in the document, or has come to nothing.
    pub(super) fn heard_of(&mut self, take: TakeId) {
        self.aside.known.insert(take.0);
    }

    /// The takes that are finished: the document has every one of them, as it
    /// is now.
    pub(super) fn finished_aside(&self) -> HashSet<u64> {
        let mut finished = self.aside.known.clone();
        for take in self.handle.growing() {
            finished.remove(&take.id.0);
        }
        finished
    }

    /// The copies of `these` are gone.
    pub(super) fn forget_aside(&mut self, these: &HashSet<u64>) {
        self.aside.begun.retain(|take, _| !these.contains(take));
    }

    /// Another project is in this one's place: none of what was recorded is
    /// to turn up in that.
    pub(super) fn drop_aside(&mut self) {
        if let Some(dir) = self.aside.dir.take() {
            let finished = self.finished_aside();
            remove(&dir, &finished);
            // One that was over just now may not be written yet.
            self.handle.remove_kept_in(&dir.join(FOLDER), finished.iter().copied());
            self.forget_aside(&finished);
        }
        self.aside.list.clear();
    }

    /// Put the recordings in an autosave's folder that its document has not got
    /// on the timeline.
    pub(super) fn recover_aside(&mut self, dir: &Path) {
        let folder = dir.join(FOLDER);
        let list = std::fs::read_to_string(folder.join(LIST)).unwrap_or_default();
        let mut lines = list.lines();
        let ours = self.cfg.sample_rate as u32;
        let rate = lines.next().and_then(|l| l.parse::<u32>().ok());
        let usual = rate.unwrap_or(ours);
        // By number, which is the order they were recorded in.
        let mut all: BTreeMap<u64, Found> = BTreeMap::new();
        for line in lines {
            let mut said = line.split(' ');
            let mut number = || said.next()?.parse::<u64>().ok();
            if let (Some(take), Some(track)) = (number(), number()) {
                let sound = Found::Sound(TrackId(track), number(), number().map(|r| r as u32));
                all.insert(take, sound);
            }
        }
        for file in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            let path = file.path();
            let Some(take) = number(&path) else { continue };
            if applause_rt::notes_beside(&path) != path {
                continue;
            }
            if let Ok(notes) = applause_engine::read_noted(&path, TakeId(take), self.cfg.sample_rate) {
                all.insert(take, Found::Notes(notes));
            }
        }
        let round = self.history.document().loop_region;
        let round = round.map(|(from, _)| self.samples(from));
        let mut cmds: Vec<Command> = Vec::new();
        let mut doc = self.history.document().clone();
        // One whose track was made since the last autosave has one made for it.
        let on = |track: TrackId, kind, doc: &mut Document, cmds: &mut Vec<Command>| {
            if doc.track(track).is_none() {
                let name = "Recovered".into();
                let add = Command::from(TrackCommand::Add { id: track, kind, name });
                doc.apply(add.clone());
                cmds.push(add);
            }
        };
        for (take, found) in all {
            let (track, start, rate) = match found {
                Found::Sound(track, start, rate) => (track, start, rate.unwrap_or(usual).max(1)),
                Found::Notes(notes) => {
                    if !notes.events.is_empty() {
                        let track = TrackId(notes.node.0);
                        on(track, TrackKind::Midi, &mut doc, &mut cmds);
                        let broken_off = self.broken_off(track, notes.start, notes.frames);
                        self.file(&mut doc, filing::Pass::Notes(notes), broken_off, &mut cmds);
                    }
                    continue;
                }
            };
            let scaled = |at: u64| (at as f64 * f64::from(ours) / f64::from(rate)) as u64;
            let Ok((samples, channels)) = applause_rt::read_aside(&folder.join(take.to_string()))
            else {
                continue;
            };
            // One that is not known to have begun did so when the loop did.
            let Some(start) = start.map(scaled).or(round) else {
                continue;
            };
            let mut sound = Source::from_interleaved(&samples, channels);
            if rate != ours {
                let each = (0..sound.channels())
                    .map(|c| applause_audio_file::resample(sound.channel(c), rate, ours));
                sound = Source::new(each.collect());
            }
            if sound.frames() == 0 {
                continue;
            }
            on(track, TrackKind::Audio, &mut doc, &mut cmds);
            let frames = sound.frames() as u64;
            let take = self.mint_take();
            self.sources.add_take(take, sound);
            let pass = filing::Pass::Sound(filing::Sound {
                track,
                take,
                start,
                frames,
            });
            let broken_off = self.broken_off(track, start, frames);
            self.file(&mut doc, pass, broken_off, &mut cmds);
        }
        if !cmds.is_empty() {
            let events = self.history.edit_all(cmds);
            self.after(events);
        }
    }
}
