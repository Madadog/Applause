//! **A recording on disk before it is one.**
//!
//! What is recorded is in memory until it is finished, and in no document. So
//! while one is made the engine writes it to a file as it comes
//! ([`EngineHandle::keep_takes_in`](applause_engine::EngineHandle::keep_takes_in)),
//! in a folder beside the autosave, with a list here of what those files are.
//! [`Session::recover`] puts what it finds of them on the timeline, as it would
//! have been had somebody pressed Stop at that moment.
//!
//! Sound only. What is played on a keyboard is in memory until its pass is over.

use std::collections::BTreeMap;
use std::path::Path;

use applause_engine::Source;
use applause_model::document::Command;
use applause_model::ids::TrackId;
use applause_model::track::{TrackCommand, TrackKind};

use super::{filing, Session};

/// Where the recordings are, in an autosave's folder.
const FOLDER: &str = "recording";
/// The list of them: the sample rate, and then a line for each with its number,
/// its track, and where in the song it begins, in samples. A pass that had not
/// begun when this was written has a `-` there: the numbers for those are given
/// out beforehand, and a window nobody looks at writes nothing down.
const LIST: &str = "list";

impl Session {
    /// Have what is recorded written into an autosave's folder as it comes.
    /// Whether there is a recording being made that is, or will be: `dir` has
    /// to have an [`autosave`](Self::autosave) in it for it to be found by.
    ///
    /// To be called again and again, as [`poll`](Self::poll) is.
    pub fn record_aside(&mut self, dir: &Path) -> bool {
        let folder = dir.join(FOLDER);
        self.handle.keep_takes_in(Some(&folder));
        let begun: BTreeMap<u64, (u64, u64)> = (self.handle.growing())
            .filter(|t| !t.midi)
            .map(|t| (t.id.0, (t.node.0, t.start)))
            .collect();
        if begun.is_empty() {
            self.aside.clear();
            return false;
        }
        let mut list = format!("{}\n", self.cfg.sample_rate as u32);
        for (track, takes) in &self.record.takes {
            for take in takes.iter().filter(|t| !begun.contains_key(t)) {
                list.push_str(&format!("{take} {} -\n", track.get()));
            }
        }
        for (take, (track, start)) in &begun {
            list.push_str(&format!("{take} {track} {start}\n"));
        }
        if list != self.aside {
            // Through a second file: a list cut short names nothing.
            let (to, tmp) = (folder.join(LIST), folder.join("list.tmp"));
            let written = std::fs::create_dir_all(&folder)
                .and_then(|()| std::fs::write(&tmp, &list))
                .and_then(|()| std::fs::rename(&tmp, &to));
            if written.is_ok() {
                self.aside = list;
            }
        }
        true
    }

    /// The document in `dir` has every take now that is finished: the copies of
    /// those can go.
    pub(super) fn forget_aside(&self, dir: &Path) {
        let growing: Vec<u64> = self.handle.growing().map(|t| t.id.0).collect();
        let Ok(files) = std::fs::read_dir(dir.join(FOLDER)) else {
            return;
        };
        for file in files.flatten() {
            let take = file.file_name().to_str().and_then(|n| n.parse().ok());
            if take.is_some_and(|take: u64| !growing.contains(&take)) {
                let _ = std::fs::remove_file(file.path());
            }
        }
    }

    /// Put the recordings in an autosave's folder that its document has not got
    /// on the timeline.
    pub(super) fn recover_aside(&mut self, dir: &Path) {
        let folder = dir.join(FOLDER);
        let Ok(list) = std::fs::read_to_string(folder.join(LIST)) else {
            return;
        };
        let mut lines = list.lines();
        let Some(rate) = lines.next().and_then(|l| l.parse::<u32>().ok()) else {
            return;
        };
        let ours = self.cfg.sample_rate as u32;
        let scaled = |at: u64| (at as f64 * f64::from(ours) / f64::from(rate.max(1))) as u64;
        // By number, which is the order they were recorded in.
        let mut all: BTreeMap<u64, (TrackId, Option<u64>)> = BTreeMap::new();
        for line in lines {
            let mut said = line.split(' ');
            let mut number = || said.next()?.parse::<u64>().ok();
            if let (Some(take), Some(track)) = (number(), number()) {
                all.insert(take, (TrackId(track), number()));
            }
        }
        let round = self.history.document().loop_region;
        let round = round.map(|(from, _)| self.samples(from));
        let mut cmds: Vec<Command> = Vec::new();
        let mut doc = self.history.document().clone();
        for (take, (track, start)) in all {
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
            if doc.track(track).is_none() {
                let add = TrackCommand::Add {
                    id: track,
                    kind: TrackKind::Audio,
                    name: "Recovered".into(),
                };
                doc.apply(Command::from(add.clone()));
                cmds.push(add.into());
            }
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
