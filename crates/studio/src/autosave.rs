//! **Autosave and recovery** — unsaved work written aside every half minute,
//! and offered back after a crash.
//!
//! A hosted plugin that crashes takes the whole app with it, so "save often"
//! is not advice this program can lean on. While the project has unsaved
//! changes, [`Autosave::tick`] has the session write a copy into a folder of
//! this process's own ([`Session::autosave`]: the document and preferences,
//! takes given files, no audio copied). Saving, starting a new project or
//! closing the app normally clears it; a crash does not, and the next start
//! finds it.
//!
//! # Whose copy is whose
//!
//! Each running app writes under its own process id, so two open at once never
//! offer each other's work. A folder is offered for recovery only when the
//! process that wrote it is gone ([`orphans`]). Its number does not tell: after
//! the machine was started again another program has it. So the app holds a lock
//! on a file beside its folders, which goes when it does, however that is.
//!
//! # A recording
//!
//! is written there as it is made ([`Session::record_aside`]), into the folder
//! of a copy, which there is then whether or not anything else is unsaved.
//!
//! # Sealed in tests
//!
//! Nothing here runs unless the binary asks (`App::enable_autosave`), so no
//! test writes into the user's state directory or finds their crashed work.

use std::collections::BTreeSet;
use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use applause_session::{Recoverable, Session};

/// How long unsaved work may go without a copy aside.
pub const EVERY: Duration = Duration::from_secs(30);

/// `$XDG_STATE_HOME/applause/autosave`, else `~/.local/state/applause/autosave`,
/// else the temp directory.
pub fn root() -> PathBuf {
    let xdg = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute());
    let home = std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state"));
    xdg.or(home)
        .unwrap_or_else(std::env::temp_dir)
        .join("applause")
        .join("autosave")
}

/// The folders this process has written into or will, and the locks that say it
/// is running, one for each root there was.
static OURS: Mutex<(BTreeSet<PathBuf>, Vec<(PathBuf, File)>)> =
    Mutex::new((BTreeSet::new(), Vec::new()));

fn lock_of(root: &Path, pid: u32) -> PathBuf {
    root.join(format!("{pid}.lock"))
}

/// Say that `dir`, under `root`, is of a process that is running.
fn claim(root: &Path, dir: &Path) {
    let mut ours = OURS.lock().unwrap_or_else(PoisonError::into_inner);
    ours.0.insert(dir.to_path_buf());
    if ours.1.iter().any(|(of, _)| of == root) {
        return;
    }
    let held = std::fs::create_dir_all(root)
        .and_then(|()| File::create(lock_of(root, std::process::id())))
        .and_then(|file| file.try_lock().map(|()| file).map_err(std::io::Error::from));
    // Without one it goes by the process's number, as it used to.
    if let Ok(file) = held {
        ours.1.push((root.to_path_buf(), file));
    }
}

/// This process's copy aside, and when it was last written.
pub struct Autosave {
    dir: PathBuf,
    /// When the last copy was written, if one has been.
    last: Option<Instant>,
    /// The session revision the copy holds, or will once it is written.
    revision: Option<u64>,
}

impl Autosave {
    /// A copy for this process, under `root`.
    pub fn new(root: &Path) -> Self {
        // One for each open project, so the time alone may not tell two apart.
        static MADE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let nth = MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let stamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = root.join(format!("{}-{stamp}-{nth}", std::process::id()));
        claim(root, &dir);
        Self {
            dir,
            last: None,
            revision: None,
        }
    }

    /// Where the copy goes.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Write a copy if there is unsaved work newer than the last one and the
    /// last one is old enough; clear it if there is no unsaved work at all.
    ///
    /// Returns how long until another copy could be due, so an app that is not
    /// drawing still wakes for it — work done just before the app went idle
    /// would otherwise wait for the next mouse move to be written.
    ///
    /// It is written on a thread of its own, so this only begins it. The error,
    /// if the last one failed, is for a status line: losing an autosave is worth
    /// saying, never worth stopping for.
    pub fn tick(
        &mut self,
        session: &mut Session,
        now: Instant,
    ) -> (Option<Duration>, Option<String>) {
        if let Some(Err(e)) = session.take_autosaved() {
            self.revision = None;
            return (Some(EVERY), Some(format!("could not autosave: {e}")));
        }
        // A recording is found by the copy it is in, so there has to be one.
        let first = session.record_aside(&self.dir) && self.revision.is_none();
        // One is on its way to the disk, or a save is: whoever waits for that
        // looks again.
        if session.writes_pending() {
            return (None, None);
        }
        if !session.is_dirty() && !session.take_due() {
            self.clear(session);
            return (None, None);
        }
        if !session.is_dirty() && !first {
            return (None, None);
        }
        if self.revision == Some(session.revision()) {
            return (None, None);
        }
        if let Some(last) = self.last {
            let since = now.duration_since(last);
            if since < EVERY && !first {
                return (Some(EVERY - since), None);
            }
        }
        self.last = Some(now);
        if session.begin_autosave(&self.dir) {
            self.revision = Some(session.revision());
        }
        (None, None)
    }

    /// Remove the copy: the work it held is saved, or was deliberately thrown
    /// away.
    pub fn clear(&mut self, session: &mut Session) {
        session.call_off_autosave();
        if self.revision.take().is_some() || self.dir.exists() {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }
}

/// Every copy under `root` whose process is gone, newest first.
pub fn orphans(root: &Path) -> Vec<Recoverable> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut found: Vec<Recoverable> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|dir| owner(dir).is_some_and(|pid| !alive(root, dir, pid)))
        .filter_map(|dir| Recoverable::read(&dir))
        .collect();
    found.sort_by_key(|f| std::cmp::Reverse(f.when));
    sweep(root);
    found
}

/// Remove the locks of processes that are gone.
fn sweep(root: &Path) {
    let files = std::fs::read_dir(root).into_iter().flatten().flatten();
    for path in files.map(|e| e.path()) {
        let lock = path.extension().is_some_and(|e| e == "lock");
        let pid = path
            .file_stem()
            .and_then(|s| s.to_str()?.parse::<u32>().ok());
        let gone = |pid: &u32| !Path::new("/proc").join(pid.to_string()).exists();
        if lock && pid.as_ref().is_some_and(gone) {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// How long something in the cache is kept that nothing names any more.
const KEPT: Duration = Duration::from_secs(30 * 86_400);

/// Clear `cache` of what was left there more than a month ago: recordings that
/// were given files to be saved from, and the folders projects were unpacked in.
/// A saved project has its own copy of all of it.
///
/// What a copy under `root` names is kept, however old: work that has not been
/// recovered yet plays from there. And nothing is touched while another of this
/// program is running, since what it has open is there as well.
pub fn tidy(root: &Path, cache: &Path, now: SystemTime) {
    let inside = |dir: &Path| -> Vec<PathBuf> {
        let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
        entries.map(|e| e.path()).collect()
    };
    let us = std::process::id();
    let locks = inside(root);
    let locks = locks
        .iter()
        .filter(|p| p.extension().is_some_and(|e| e == "lock"));
    let mut pids = locks.filter_map(|p| p.file_stem()?.to_str()?.parse::<u32>().ok());
    if pids.any(|pid| pid != us && alive(root, Path::new(""), pid)) {
        return;
    }
    let old = |path: &PathBuf| {
        let changed = std::fs::symlink_metadata(path).and_then(|m| m.modified());
        let since = changed.ok().and_then(|at| now.duration_since(at).ok());
        since.is_some_and(|age| age > KEPT)
    };
    let open = |path: &PathBuf| {
        owner(path).is_some_and(|pid| {
            // One that keeps no copies has no lock.
            Path::new("/proc").join(pid.to_string()).exists()
        })
    };
    let takes = inside(&cache.join("takes")).into_iter();
    let unpacked = inside(&cache.join("open")).into_iter().filter(|p| !open(p));
    let stale: Vec<PathBuf> = takes.chain(unpacked).filter(old).collect();
    if stale.is_empty() {
        return;
    }
    let copies = inside(root).into_iter().filter(|p| p.is_dir());
    let names: Vec<Vec<u8>> = copies
        .flat_map(|dir| inside(&dir))
        .filter(|p| p.is_file() && p.extension().is_none_or(|e| e != "wav"))
        .filter_map(|p| std::fs::read(p).ok())
        .collect();
    for path in stale {
        let Some(name) = path.file_name().map(|n| n.as_encoded_bytes()) else {
            continue;
        };
        let named = |text: &Vec<u8>| text.windows(name.len()).any(|w| w == name);
        if names.iter().any(named) {
            continue;
        }
        let _ = match path.is_dir() {
            true => std::fs::remove_dir_all(&path),
            false => std::fs::remove_file(&path),
        };
    }
}

/// Throw a copy away.
pub fn discard(found: &Recoverable) {
    let _ = std::fs::remove_dir_all(&found.dir);
}

/// The process that wrote a copy, from the folder's name.
fn owner(dir: &Path) -> Option<u32> {
    dir.file_name()?.to_str()?.split('-').next()?.parse().ok()
}

/// Whether the process that wrote `dir` is still running.
fn alive(root: &Path, dir: &Path, pid: u32) -> bool {
    if pid == std::process::id() {
        // Or it is one that had the same number before this did.
        let ours = OURS.lock().unwrap_or_else(PoisonError::into_inner);
        return ours.0.contains(dir);
    }
    if !Path::new("/proc").join(pid.to_string()).exists() {
        return false;
    }
    match File::open(lock_of(root, pid)).map(|file| file.try_lock()) {
        // Nobody has it, so what has the number now is something else.
        Ok(Ok(())) => false,
        Ok(Err(TryLockError::WouldBlock)) => true,
        // From before there were locks, or where there are none.
        Ok(Err(_)) | Err(_) => true,
    }
}

/// What is in a copy, by the names of its `tracks`: as many as a line has room for.
pub fn holds(tracks: &[String]) -> String {
    const ROOM: usize = 44;
    if tracks.is_empty() {
        return "no tracks".into();
    }
    let mut said = String::new();
    for (k, name) in tracks.iter().enumerate() {
        let next = match k {
            0 => name.chars().take(ROOM).collect(),
            _ => format!("{said}, {name}"),
        };
        if k > 0 && next.chars().count() > ROOM {
            return format!("{said} and {} more", tracks.len() - k);
        }
        said = next;
    }
    said
}

/// "3 minutes ago", for the list a copy is offered from.
pub fn ago(when: SystemTime) -> String {
    let secs = SystemTime::now()
        .duration_since(when)
        .map_or(0, |d| d.as_secs());
    match secs {
        0..=59 => "just now".into(),
        60..=119 => "a minute ago".into(),
        120..=3599 => format!("{} minutes ago", secs / 60),
        3600..=7199 => "an hour ago".into(),
        7200..=86_399 => format!("{} hours ago", secs / 3600),
        _ => format!("{} days ago", secs / 86_400),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_is_known_by_its_tracks() {
        let of = |names: &[&str]| holds(&names.iter().map(|n| n.to_string()).collect::<Vec<_>>());
        assert_eq!(of(&[]), "no tracks");
        assert_eq!(of(&["Guitar", "Voice"]), "Guitar, Voice");
        let many = of(&["Lead Vocal", "Backing Vocals", "Acoustic Guitar", "Bass", "Drums"]);
        assert_eq!(many, "Lead Vocal, Backing Vocals, Acoustic Guitar and 2 more");
    }

    use applause_model::track::{TrackCommand, TrackKind};
    use applause_session::Config;

    /// A folder of this test's own, removed as its thread ends.
    fn scratch(tag: &str) -> PathBuf {
        thread_local! {
            static ROOT: tempfile::TempDir = tempfile::Builder::new()
                .prefix("applause-autosave-")
                .tempdir()
                .expect("a scratch folder");
        }
        let dir = ROOT.with(|root| root.path().join(tag));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn edit(session: &mut Session, id: u64) {
        session.edit(TrackCommand::Add {
            id: applause_model::ids::TrackId(id),
            kind: TrackKind::Midi,
            name: format!("t{id}"),
        });
    }

    #[test]
    fn unsaved_work_is_written_aside_at_most_every_half_minute() {
        let root = scratch("tick");
        let mut a = Autosave::new(&root);
        let mut s = Session::new(Config::default());
        let t0 = Instant::now();

        assert_eq!(a.tick(&mut s, t0), (None, None), "nothing unsaved");
        assert!(!a.dir().exists());

        edit(&mut s, 1);
        a.tick(&mut s, t0);
        s.finish_writing();
        assert!(
            a.dir().join("project.json").exists(),
            "the first change is written"
        );

        edit(&mut s, 2);
        let (wait, _) = a.tick(&mut s, t0 + Duration::from_secs(10));
        assert_eq!(
            wait,
            Some(Duration::from_secs(20)),
            "and the next is due later"
        );
        let first = Recoverable::read(a.dir()).unwrap().when;

        a.tick(&mut s, t0 + EVERY);
        s.finish_writing();
        let found = orphans(&root);
        assert!(
            found.is_empty(),
            "this process is alive, so nothing is offered"
        );
        assert!(Recoverable::read(a.dir()).unwrap().when >= first);

        // Saved: the copy goes.
        s.save(&root.join("Saved.applause")).unwrap();
        a.tick(&mut s, t0 + EVERY * 2);
        assert!(!a.dir().exists(), "saved work leaves nothing aside");
    }

    #[test]
    fn a_copy_whose_process_is_gone_is_offered() {
        let root = scratch("orphans");
        let mut s = Session::new(Config::default());
        edit(&mut s, 1);
        // A process id no system hands out, standing in for one that crashed.
        let gone = root.join("4294967-1");
        s.autosave(&gone).unwrap();
        let mine = Autosave::new(&root);
        s.autosave(mine.dir()).unwrap();

        let found = orphans(&root);
        assert_eq!(found.len(), 1, "only the dead process's copy");
        assert_eq!(found[0].dir, gone);
        discard(&found[0]);
        assert!(orphans(&root).is_empty());
    }

    #[test]
    fn what_was_left_in_the_cache_goes_unless_somebody_may_want_it() {
        let (root, cache) = (scratch("tidy-root"), scratch("tidy-cache"));
        let make = |name: &str| {
            let path = cache.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, b"x").unwrap();
        };
        make("takes/take-old-1.wav");
        make("takes/take-named-1.wav");
        make("open/4294967-5/audio/a.wav");
        make(&format!("open/{}-5/audio/a.wav", std::process::id()));
        make("scan.json");
        let copy = root.join("4294967-1");
        std::fs::create_dir_all(&copy).unwrap();
        std::fs::write(copy.join("project.json"), "…/takes/take-named-1.wav").unwrap();
        let there = |name: &str| cache.join(name).exists();

        tidy(&root, &cache, SystemTime::now());
        assert!(there("takes/take-old-1.wav"), "it is not old yet");
        let later = SystemTime::now() + KEPT * 2;
        let lock = File::create(lock_of(&root, 1)).unwrap();
        lock.try_lock().unwrap();
        tidy(&root, &cache, later);
        assert!(there("takes/take-old-1.wav"), "another one is running");
        drop(lock);
        tidy(&root, &cache, later);
        assert!(!there("takes/take-old-1.wav") && !there("open/4294967-5"));
        assert!(there("takes/take-named-1.wav") && there("scan.json"));
        assert!(there(&format!("open/{}-5", std::process::id())));
    }

    /// After a restart of the machine, the number is somebody else's.
    #[test]
    fn a_copy_is_offered_though_another_program_has_its_number() {
        let root = scratch("reused");
        let mut s = Session::new(Config::default());
        edit(&mut s, 1);
        // One that is running, and not us: the first there is.
        let theirs = root.join("1-17-0");
        s.autosave(&theirs).unwrap();
        assert!(
            orphans(&root).is_empty(),
            "with no lock there is no telling"
        );
        let lock = File::create(lock_of(&root, 1)).unwrap();
        lock.try_lock().unwrap();
        assert!(orphans(&root).is_empty(), "it is running");
        drop(lock);
        assert_eq!(orphans(&root).len(), 1);
        // And the number is ours now.
        let before = root.join(format!("{}-17-0", std::process::id()));
        s.autosave(&before).unwrap();
        let mine = Autosave::new(&root);
        s.autosave(mine.dir()).unwrap();
        let found: Vec<_> = orphans(&root).into_iter().map(|f| f.dir).collect();
        assert_eq!(found.len(), 2);
        assert!(found.contains(&before) && found.contains(&theirs));
        assert!(lock_of(&root, std::process::id()).exists());
    }

    #[test]
    fn ago_reads_like_a_person_wrote_it() {
        let now = SystemTime::now();
        assert_eq!(ago(now), "just now");
        assert_eq!(ago(now - Duration::from_secs(5 * 60)), "5 minutes ago");
        assert_eq!(ago(now - Duration::from_secs(3 * 3600)), "3 hours ago");
    }
}
