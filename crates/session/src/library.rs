//! **What is in the folders** — the files a browser lists, found on a thread of
//! its own.
//!
//! A sample folder can hold ten thousand files on a disk that has gone to
//! sleep, so nothing here is ever done while a frame is being drawn: a
//! [`Request`] goes in, and [`Listing`]s come out when there are any — more
//! than one, for a folder big or slow enough that some of it is worth showing
//! before the rest is found. Asking again gives up on the last answer.
//!
//! Nothing is read until something is asked.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::banks::{self, Inside};
use crate::samples::is_recording;
use crate::thumbs::{seconds_of, Which};

/// The most files one listing holds. Past it the listing says it is
/// [cut short](Listing::capped).
pub const MOST: usize = 20_000;
/// How many folders down a search goes, which is also what stops a link that
/// leads back up.
const DEEPEST: usize = 10;
/// How long a long search is left before what it has so far is shown.
const PATIENCE: Duration = Duration::from_millis(200);
/// How many lengths are remembered.
const LENGTHS: usize = 50_000;

/// The kinds of file there is a browser for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Shelf {
    Projects,
    Samples,
    Midi,
}

impl Shelf {
    /// Whether a file of this name belongs on it.
    pub fn takes(self, path: &Path) -> bool {
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            return false;
        };
        let is = |s: &str| ext.eq_ignore_ascii_case(s);
        match self {
            Shelf::Projects => is("applause"),
            Shelf::Samples => is_recording(path) || banks::is_bank(path),
            Shelf::Midi => is("mid") || is("midi"),
        }
    }
}

/// What to look for, and where.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub shelf: Shelf,
    /// A folder, or a SoundFont, which is as good as one: see
    /// [`banks`](crate::banks).
    pub dir: PathBuf,
    /// Everything below the folder, rather than what is in it and the folders
    /// that lead further.
    pub deep: bool,
    /// Files to list as well, wherever they are: the recent projects.
    pub also: Vec<PathBuf>,
    /// Find out how long each one is. It means opening every file, so the
    /// listing is shown first and the lengths follow.
    pub lengths: bool,
}

/// One thing in a folder.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub which: Which,
    /// Its file name, without the extension for a file that can be used.
    pub name: String,
    /// The folder it is in, below the one that was searched: empty for one
    /// directly in it.
    pub below: String,
    /// Whether it is a folder to go into, or a SoundFont, which is as good as
    /// one.
    pub folder: bool,
    /// How long it lasts, once somebody has looked — see [`Request::lengths`].
    pub seconds: Option<f32>,
    /// What it is of the SoundFont it is in.
    pub part: Option<Part>,
}

/// What there is in a SoundFont, in the order it is listed in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Part {
    /// By where it is in the bank.
    Instrument(usize),
    /// The key it was recorded at, and whether it goes round.
    Recording { key: u8, goes_round: bool },
}

/// What was found.
#[derive(Clone, Debug, PartialEq)]
pub struct Listing {
    pub request: Request,
    pub items: Vec<Item>,
    /// There was more than [`MOST`], and this is not all of it.
    pub capped: bool,
    /// Whether the search has finished.
    pub done: bool,
    /// The folder is not there, or cannot be read.
    pub gone: bool,
    /// Why there is nothing in it, for a SoundFont that cannot be read.
    pub wrong: Option<String>,
}

/// To the thread and back, each message with the number of the question.
type Wires = (Sender<(u64, Request)>, Receiver<(u64, Listing)>);

/// The searcher. Starts its thread at the first request.
#[derive(Default)]
pub struct Library {
    newest: Arc<AtomicU64>,
    wires: Option<Wires>,
    waiting: bool,
}

impl Library {
    /// Look for something, instead of whatever was being looked for.
    pub fn ask(&mut self, request: Request) {
        let serial = self.newest.fetch_add(1, Relaxed) + 1;
        let newest = &self.newest;
        let (tx, _) = self.wires.get_or_insert_with(|| {
            let (tx, requests) = std::sync::mpsc::channel();
            let (found, rx) = std::sync::mpsc::channel();
            let newest = Arc::clone(newest);
            let _ = std::thread::Builder::new()
                .name("applause-library".into())
                .spawn(move || search(&requests, &found, &newest));
            (tx, rx)
        });
        self.waiting = tx.send((serial, request)).is_ok();
    }

    /// The newest answer to the newest question, if one has arrived.
    pub fn poll(&mut self) -> Option<Listing> {
        let (_, rx) = self.wires.as_ref()?;
        let newest = self.newest.load(Relaxed);
        let last = rx.try_iter().filter(|(s, _)| *s == newest).last();
        let (_, listing) = last?;
        self.waiting = !listing.done;
        Some(listing)
    }

    /// Whether there is more to come.
    pub fn is_busy(&self) -> bool {
        self.waiting
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        // Anything under way notices and stops.
        self.newest.fetch_add(1, Relaxed);
    }
}

fn search(requests: &Receiver<(u64, Request)>, found: &Sender<(u64, Listing)>, newest: &AtomicU64) {
    let mut lengths: HashMap<Which, Option<f32>> = HashMap::new();
    while let Ok((serial, request)) = requests.recv() {
        let current = || newest.load(Relaxed) == serial;
        if !current() {
            continue;
        }
        let is_bank = banks::is_bank(&request.dir) && request.dir.is_file();
        let mut listing = Listing {
            items: Vec::new(),
            capped: false,
            done: false,
            gone: !is_bank && std::fs::read_dir(&request.dir).is_err(),
            wrong: None,
            request,
        };
        let mut shown = Instant::now();
        let dir = listing.request.dir.clone();
        if is_bank {
            match of_bank(&dir) {
                Ok(items) => listing.items = items,
                Err(why) => listing.wrong = Some(why),
            }
        } else {
            walk(&dir, &dir, 0, &mut listing, &mut |l| {
                if shown.elapsed() > PATIENCE {
                    shown = Instant::now();
                    let _ = found.send((serial, l.clone()));
                }
                current()
            });
        }
        let also = listing.request.also.clone();
        for path in also {
            let there = listing.items.iter().any(|i| i.which.path == path);
            if !there && listing.request.shelf.takes(&path) && path.exists() {
                listing.items.push(item(&path, &dir, false));
            }
        }
        if !current() {
            continue;
        }
        if listing.request.lengths {
            let _ = found.send((serial, listing.clone()));
            if lengths.len() > LENGTHS {
                lengths.clear();
            }
            shown = Instant::now();
            for i in 0..listing.items.len() {
                if !current() {
                    break;
                }
                let it = &mut listing.items[i];
                if !it.folder && it.part.is_none() {
                    it.seconds = *lengths
                        .entry(it.which.clone())
                        .or_insert_with(|| seconds_of(&it.which.path));
                }
                if shown.elapsed() > PATIENCE {
                    shown = Instant::now();
                    let _ = found.send((serial, listing.clone()));
                }
            }
        }
        listing.done = true;
        if found.send((serial, listing)).is_err() {
            return;
        }
    }
}

/// What is in a SoundFont: its instruments as they are numbered, and then its
/// recordings by name.
pub fn of_bank(bank: &Path) -> Result<Vec<Item>, String> {
    let font = banks::open(bank)?;
    let file = Which::of(bank);
    let one = |what, name: String, part, seconds| Item {
        which: Which {
            path: banks::place(bank, what, &name),
            ..file.clone()
        },
        name,
        below: String::new(),
        folder: false,
        seconds,
        part: Some(part),
    };
    let presets = font.presets.iter().enumerate();
    let mut items: Vec<Item> = presets
        .map(|(at, p)| {
            let what = Inside::Instrument(p.number());
            one(what, p.name.clone(), Part::Instrument(at), None)
        })
        .collect();
    let sounds = font.sounds().iter().map(|sound| {
        let sample = &font.samples[sound.first()];
        let part = Part::Recording {
            key: sample.root,
            goes_round: sample.looped.is_some(),
        };
        let seconds = Some(sample.seconds() as f32);
        one(
            Inside::Sound(sound.first()),
            font.called(*sound),
            part,
            seconds,
        )
    });
    let mut sounds: Vec<Item> = sounds.collect();
    sounds.sort_by_cached_key(|it| it.name.to_lowercase());
    items.extend(sounds);
    items.truncate(MOST);
    Ok(items)
}

/// Add what is in `dir` to the listing, and below it if that was asked.
/// `carry_on` is asked between files, and is shown what there is.
fn walk(
    root: &Path,
    dir: &Path,
    depth: usize,
    listing: &mut Listing,
    carry_on: &mut dyn FnMut(&Listing) -> bool,
) -> bool {
    let Ok(read) = std::fs::read_dir(dir) else {
        return true;
    };
    let mut below = Vec::new();
    for entry in read.flatten() {
        if !carry_on(listing) {
            return false;
        }
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let path = entry.path();
        let shelf = listing.request.shelf;
        // Through a link, which is how people keep samples on another disk.
        let folder = match entry.file_type() {
            Ok(t) if t.is_symlink() => path.is_dir(),
            Ok(t) => t.is_dir(),
            Err(_) => continue,
        };
        // A project saved as a folder is a project, not a folder.
        let usable = shelf.takes(&path) && (!folder || shelf == Shelf::Projects);
        match (usable, folder) {
            (true, _) => {
                if listing.items.len() >= MOST {
                    listing.capped = true;
                    return false;
                }
                let opens = !folder && banks::is_bank(&path);
                listing.items.push(item(&path, root, opens));
            }
            (false, true) if listing.request.deep => below.push(path),
            (false, true) => listing.items.push(item(&path, root, true)),
            (false, false) => {}
        }
    }
    if depth < DEEPEST {
        below.sort();
        for dir in below {
            if !walk(root, &dir, depth + 1, listing, carry_on) {
                return false;
            }
        }
    }
    true
}

fn item(path: &Path, root: &Path, folder: bool) -> Item {
    let name = match folder && !banks::is_bank(path) {
        true => path.file_name(),
        false => path.file_stem(),
    };
    let parent = path.parent().unwrap_or(Path::new(""));
    Item {
        which: Which::of(path),
        name: name.unwrap_or_default().to_string_lossy().into_owned(),
        below: match parent.strip_prefix(root) {
            Ok(rel) => rel.to_string_lossy().into_owned(),
            Err(_) => parent.to_string_lossy().into_owned(),
        },
        folder,
        seconds: None,
        part: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wait(l: &mut Library) -> Listing {
        let until = Instant::now() + Duration::from_secs(20);
        while Instant::now() < until {
            match l.poll() {
                Some(listing) if listing.done => return listing,
                _ => std::thread::sleep(Duration::from_millis(1)),
            }
        }
        panic!("never finished")
    }

    fn names(l: &Listing) -> Vec<(String, String, bool)> {
        let mut v: Vec<_> = l
            .items
            .iter()
            .map(|i| (i.name.clone(), i.below.clone(), i.folder))
            .collect();
        v.sort();
        v
    }

    fn tree() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for f in [
            "kick.wav",
            "notes.txt",
            ".hidden.wav",
            "Snares/tight.WAV",
            "Snares/Old/flam.wav",
            "Beats/rock.mid",
            "Song.applause",
            "As Folder.applause/audio/take.wav",
        ] {
            let path = dir.path().join(f);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"x").unwrap();
        }
        dir
    }

    fn ask(dir: &Path, shelf: Shelf, deep: bool) -> Request {
        Request {
            shelf,
            dir: dir.to_path_buf(),
            deep,
            also: Vec::new(),
            lengths: false,
        }
    }

    #[test]
    fn a_folder_at_a_time_or_everything_below_it() {
        let dir = tree();
        let mut l = Library::default();
        assert!(l.poll().is_none() && !l.is_busy(), "nothing until asked");
        l.ask(ask(dir.path(), Shelf::Samples, false));
        assert!(l.is_busy());
        let s = |a: &str, b: &str, f| (a.to_string(), b.to_string(), f);
        assert_eq!(
            names(&wait(&mut l)),
            [
                s("As Folder.applause", "", true),
                s("Beats", "", true),
                s("Snares", "", true),
                s("kick", "", false),
            ]
        );
        assert!(!l.is_busy());
        l.ask(ask(dir.path(), Shelf::Projects, true));
        assert_eq!(
            names(&wait(&mut l)),
            [s("As Folder", "", false), s("Song", "", false)],
            "and a project that is a folder is not looked inside"
        );
        l.ask(ask(dir.path(), Shelf::Samples, true));
        let deep = wait(&mut l);
        assert!(names(&deep).contains(&s("flam", "Snares/Old", false)));
        l.ask(ask(&dir.path().join("gone"), Shelf::Samples, true));
        assert_eq!(wait(&mut l).items, []);
    }

    #[test]
    fn recent_projects_are_listed_with_the_folders_and_not_twice() {
        let (dir, away) = (tree(), tree());
        let also = vec![
            dir.path().join("Song.applause"),
            away.path().join("Song.applause"),
            away.path().join("deleted.applause"),
        ];
        let mut l = Library::default();
        l.ask(Request {
            also,
            ..ask(dir.path(), Shelf::Projects, true)
        });
        let got = wait(&mut l);
        assert_eq!(got.items.len(), 3);
        let far = got.items.last().unwrap();
        assert_eq!(far.below, away.path().to_string_lossy(), "says where it is");
    }

    #[test]
    fn lengths_are_found_when_they_are_asked_for() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.wav");
        applause_audio_file::write(&path, &vec![0.0; 4000], 8000).unwrap();
        std::fs::write(dir.path().join("b.wav"), b"rubbish").unwrap();
        let mut l = Library::default();
        l.ask(ask(dir.path(), Shelf::Samples, true));
        assert!(wait(&mut l).items.iter().all(|i| i.seconds.is_none()));
        l.ask(Request {
            lengths: true,
            ..ask(dir.path(), Shelf::Samples, true)
        });
        let got = wait(&mut l);
        let of = |n: &str| got.items.iter().find(|i| i.name == n).unwrap().seconds;
        assert_eq!((of("a"), of("b")), (Some(0.5), None));
    }

    #[test]
    #[cfg(unix)]
    fn a_link_that_leads_back_up_is_not_followed_for_ever() {
        let dir = tree();
        std::os::unix::fs::symlink(dir.path(), dir.path().join("Beats/up")).unwrap();
        let mut l = Library::default();
        l.ask(ask(dir.path(), Shelf::Midi, true));
        assert!(wait(&mut l).items.len() <= DEEPEST);
    }
}
