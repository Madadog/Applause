//! **The folders somebody keeps at hand**: whether each is there, and which of
//! the browsers would find something in it.
//!
//! A sample folder may be on a disk that has gone to sleep or is in a drawer,
//! so both are found out on a thread of its own, and until they are nothing is
//! said against a folder. Whether it is there is asked again every few seconds
//! for as long as anybody asks, so a disk that is plugged in is noticed. What
//! is in it is looked for once, and only as far as the first of each kind.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

use crate::banks::is_bank;
use crate::library::Shelf;

/// How often it is asked whether they are still there.
pub const EVERY: Duration = Duration::from_secs(4);
/// How many things in one folder are looked at, and how many folders down.
/// Past that it is taken to have some of everything.
const MOST: usize = 5_000;
const DEEPEST: usize = 6;

/// What is known of a folder.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Found {
    /// Nobody has looked yet.
    #[default]
    Unknown,
    /// It is not there, or cannot be read: its disk may not be plugged in.
    Gone,
    There(Holds),
}

impl Found {
    /// Whether there is, as far as is known, something in it for `shelf`. A
    /// folder with nothing for any of them suits them all: it was given its
    /// star for a reason, and may be filled yet.
    pub fn suits(self, shelf: Shelf) -> bool {
        match self {
            Found::Unknown | Found::Gone => true,
            Found::There(h) => h.any(shelf) || h == Holds::default(),
        }
    }
}

/// Which kinds of file are somewhere in a folder.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Holds {
    pub projects: bool,
    pub samples: bool,
    pub midi: bool,
}

impl Holds {
    const ALL: Holds = Holds {
        projects: true,
        samples: true,
        midi: true,
    };

    pub fn any(self, shelf: Shelf) -> bool {
        match shelf {
            Shelf::Projects => self.projects,
            Shelf::Samples => self.samples,
            Shelf::Midi => self.midi,
        }
    }
}

/// A folder, and what is in it if somebody has looked before.
type Question = (PathBuf, Option<Holds>);
type Wires = (Sender<Vec<Question>>, Receiver<(PathBuf, Found)>);

/// What is known of them all. Starts its thread at the first folder.
#[derive(Default)]
pub struct Stars {
    known: HashMap<PathBuf, Found>,
    wires: Option<Wires>,
    /// The folders last asked about, and when.
    asked: (Vec<PathBuf>, Option<Instant>),
    /// How many answers are still to come.
    waiting: usize,
    /// Whether to look into them all again, and not only for whether they are
    /// there.
    afresh: bool,
}

impl Stars {
    /// These are the folders. To be called as often as they are drawn: it
    /// looks only when there is another one, or a while has passed.
    pub fn keep(&mut self, dirs: &[PathBuf]) {
        self.poll();
        let (of, when) = &self.asked;
        let lately = when.is_some_and(|t| t.elapsed() < EVERY);
        let settled = of == dirs && (lately || self.waiting > 0);
        if dirs.is_empty() || (settled && !self.afresh) {
            return;
        }
        let ask: Vec<Question> = dirs
            .iter()
            .map(|d| match self.of(d) {
                Found::There(h) if !self.afresh => (d.clone(), Some(h)),
                _ => (d.clone(), None),
            })
            .collect();
        let count = ask.len();
        let (tx, _) = self.wires.get_or_insert_with(|| {
            let (tx, questions) = std::sync::mpsc::channel();
            let (found, rx) = std::sync::mpsc::channel();
            let _ = std::thread::Builder::new()
                .name("applause-stars".into())
                .spawn(move || look(&questions, &found));
            (tx, rx)
        });
        if tx.send(ask).is_ok() {
            self.waiting += count;
        }
        self.asked = (dirs.to_vec(), Some(Instant::now()));
        self.afresh = false;
    }

    /// Look into them all again. What was known holds until then.
    pub fn again(&mut self) {
        self.afresh = true;
    }

    pub fn of(&self, dir: &Path) -> Found {
        self.known.get(dir).copied().unwrap_or_default()
    }

    /// Whether there are answers to come.
    pub fn is_busy(&self) -> bool {
        self.waiting > 0
    }

    fn poll(&mut self) {
        let Some((_, rx)) = &self.wires else { return };
        for (dir, found) in rx.try_iter() {
            self.waiting = self.waiting.saturating_sub(1);
            self.known.insert(dir, found);
        }
    }
}

fn look(questions: &Receiver<Vec<Question>>, found: &Sender<(PathBuf, Found)>) {
    while let Ok(all) = questions.recv() {
        for (dir, holds) in all {
            let sounds = Holds {
                samples: true,
                ..Holds::default()
            };
            let is = match std::fs::read_dir(&dir) {
                // It is as good as a folder.
                _ if is_bank(&dir) && dir.is_file() => Found::There(sounds),
                Err(_) => Found::Gone,
                Ok(_) => Found::There(holds.unwrap_or_else(|| inside(&dir))),
            };
            if found.send((dir, is)).is_err() {
                return;
            }
        }
    }
}

/// What is in `dir`, as far as the first of each kind: what is directly in it,
/// then what is in the folders in it, and so on down.
fn inside(dir: &Path) -> Holds {
    let mut holds = Holds::default();
    let mut seen = 0;
    let mut level = vec![dir.to_path_buf()];
    for _ in 0..=DEEPEST {
        let mut below = Vec::new();
        for dir in level {
            let Ok(read) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in read.flatten() {
                seen += 1;
                if seen > MOST {
                    return Holds::ALL;
                }
                if entry.file_name().to_string_lossy().starts_with('.') {
                    continue;
                }
                let path = entry.path();
                holds.projects |= Shelf::Projects.takes(&path);
                if path.is_dir() {
                    // A project saved as a folder is a project, and the sounds
                    // in it are its own.
                    if !Shelf::Projects.takes(&path) {
                        below.push(path);
                    }
                    continue;
                }
                holds.samples |= Shelf::Samples.takes(&path);
                holds.midi |= Shelf::Midi.takes(&path);
            }
            if holds == Holds::ALL {
                return holds;
            }
        }
        if below.is_empty() {
            return holds;
        }
        level = below;
    }
    Holds::ALL
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settled(stars: &mut Stars, dirs: &[PathBuf]) {
        let until = Instant::now() + Duration::from_secs(20);
        stars.asked = Default::default();
        while Instant::now() < until {
            stars.keep(dirs);
            if !stars.is_busy() {
                return;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("never finished")
    }

    #[test]
    fn a_folder_is_there_or_gone_and_suits_the_browsers_it_has_something_for() {
        let dir = tempfile::tempdir().unwrap();
        let at = |p: &str| dir.path().join(p);
        for file in [
            "kits/909/kick.mp3",
            "kits/read me.txt",
            "songs/One.applause",
            "songs/Two.applause/audio/take.wav",
            "phrases/riff.mid",
            "Small.sf2",
        ] {
            std::fs::create_dir_all(at(file).parent().unwrap()).unwrap();
            std::fs::write(at(file), b"").unwrap();
        }
        std::fs::create_dir_all(at("empty")).unwrap();
        let dirs: Vec<_> = [
            "kits",
            "songs",
            "phrases",
            "empty",
            "unplugged",
            "Small.sf2",
        ]
        .map(at)
        .to_vec();
        let mut stars = Stars::default();
        assert_eq!(stars.of(&dirs[0]), Found::Unknown);
        assert!(stars.of(&dirs[0]).suits(Shelf::Midi), "nothing is known");
        settled(&mut stars, &dirs);
        let suits = |stars: &Stars, i: usize| {
            [Shelf::Projects, Shelf::Samples, Shelf::Midi].map(|s| stars.of(&dirs[i]).suits(s))
        };
        assert_eq!(suits(&stars, 0), [false, true, false]);
        assert_eq!(suits(&stars, 1), [true, false, false]);
        assert_eq!(suits(&stars, 2), [false, false, true]);
        assert_eq!(suits(&stars, 3), [true; 3], "it may be filled yet");
        assert_eq!(stars.of(&dirs[4]), Found::Gone);
        assert_eq!(suits(&stars, 5), [false, true, false], "it opens too");

        // The disk is plugged in, and another taken out.
        std::fs::create_dir_all(at("unplugged")).unwrap();
        std::fs::write(at("unplugged/a.flac"), b"").unwrap();
        std::fs::rename(at("kits"), at("elsewhere")).unwrap();
        settled(&mut stars, &dirs);
        assert_eq!(suits(&stars, 4), [false, true, false]);
        assert_eq!(stars.of(&dirs[0]), Found::Gone);

        // What is in one is looked for again when that is asked.
        std::fs::write(at("empty/new.mid"), b"").unwrap();
        settled(&mut stars, &dirs);
        assert_eq!(suits(&stars, 3), [true; 3]);
        stars.again();
        assert_eq!(suits(&stars, 1), [true, false, false], "until it is known");
        settled(&mut stars, &dirs);
        assert_eq!(suits(&stars, 3), [false, false, true]);
    }
}
