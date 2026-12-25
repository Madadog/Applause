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
//! process that wrote it is gone ([`orphans`]).
//!
//! # Sealed in tests
//!
//! Nothing here runs unless the binary asks (`App::enable_autosave`), so no
//! test writes into the user's state directory or finds their crashed work.

use std::path::{Path, PathBuf};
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

/// This process's copy aside, and when it was last written.
pub struct Autosave {
    dir: PathBuf,
    /// When the last copy was written, if one has been.
    last: Option<Instant>,
    /// The session revision the copy holds.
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
        Self {
            dir: root.join(format!("{}-{stamp}-{nth}", std::process::id())),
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
    /// would otherwise wait for the next mouse move to be written. The error,
    /// if writing failed, is for a status line: losing an autosave is worth
    /// saying, never worth stopping for.
    pub fn tick(
        &mut self,
        session: &mut Session,
        now: Instant,
    ) -> (Option<Duration>, Option<String>) {
        if !session.is_dirty() {
            self.clear();
            return (None, None);
        }
        if self.revision == Some(session.revision()) {
            return (None, None);
        }
        if let Some(last) = self.last {
            let since = now.duration_since(last);
            if since < EVERY {
                return (Some(EVERY - since), None);
            }
        }
        self.last = Some(now);
        match session.autosave(&self.dir) {
            Ok(()) => {
                self.revision = Some(session.revision());
                (None, None)
            }
            Err(e) => (Some(EVERY), Some(format!("could not autosave: {e}"))),
        }
    }

    /// Remove the copy: the work it held is saved, or was deliberately thrown
    /// away.
    pub fn clear(&mut self) {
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
        .filter(|dir| owner(dir).is_some_and(|pid| !alive(pid)))
        .filter_map(|dir| Recoverable::read(&dir))
        .collect();
    found.sort_by_key(|f| std::cmp::Reverse(f.when));
    found
}

/// Throw a copy away.
pub fn discard(found: &Recoverable) {
    let _ = std::fs::remove_dir_all(&found.dir);
}

/// The process that wrote a copy, from the folder's name.
fn owner(dir: &Path) -> Option<u32> {
    dir.file_name()?.to_str()?.split('-').next()?.parse().ok()
}

/// Whether a process is still running. This one always is.
fn alive(pid: u32) -> bool {
    pid == std::process::id() || Path::new("/proc").join(pid.to_string()).exists()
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
    fn ago_reads_like_a_person_wrote_it() {
        let now = SystemTime::now();
        assert_eq!(ago(now), "just now");
        assert_eq!(ago(now - Duration::from_secs(5 * 60)), "5 minutes ago");
        assert_eq!(ago(now - Duration::from_secs(3 * 3600)), "3 hours ago");
    }
}
