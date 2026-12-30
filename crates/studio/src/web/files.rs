//! **Files in and out of the browser.**
//!
//! The app's folders are the page's own: the browser keeps them between visits
//! and shows them to nobody else. So the file window has two things more here.
//! What it opens can be fetched from the computer first, and what it saves is
//! handed over as a download once it is written. (A file dropped on the page
//! arrives without either, see `web/window.js`.)

use std::ffi::{c_char, CStr, CString};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

use crate::App;

extern "C" {
    /// Let the user choose files with one of `endings`, a line each, and write
    /// them into `dir`. `done` hears their names, a line each.
    fn applause_files_fetch(
        dir: *const c_char,
        endings: *const c_char,
        done: extern "C" fn(*const c_char),
    );
    fn applause_files_give(path: *const c_char);
}

/// How long a file may take to be written before nobody waits for it.
const PATIENCE: Duration = Duration::from_secs(600);

/// The names of what has just been fetched.
static FETCHED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// What is to be handed over once it is there, and since when.
static OWED: Mutex<Vec<(PathBuf, SystemTime, Instant)>> = Mutex::new(Vec::new());

fn c(path: &Path) -> CString {
    CString::new(path.as_os_str().as_encoded_bytes()).unwrap_or_default()
}

extern "C" fn fetched(names: *const c_char) {
    // SAFETY: a string of `window.js`'s, there until this returns.
    let names = unsafe { CStr::from_ptr(names) }.to_string_lossy();
    if let Ok(mut all) = FETCHED.lock() {
        all.extend(names.lines().map(String::from));
    }
    super::WANTED.store(0, Ordering::Relaxed);
}

/// Ask for files from this computer, to be put in `dir`.
pub fn fetch(dir: &Path, endings: &[&str]) {
    let endings = CString::new(endings.join("\n")).unwrap_or_default();
    // SAFETY: strings that are read before this returns.
    unsafe { applause_files_fetch(c(dir).as_ptr(), endings.as_ptr(), fetched) };
}

/// The names of what has been fetched since this was last asked.
pub fn arrived() -> Vec<String> {
    FETCHED
        .lock()
        .map(|mut all| std::mem::take(&mut *all))
        .unwrap_or_default()
}

/// Download a file there is.
pub fn give(path: &Path) {
    // SAFETY: a string that is read before this returns.
    unsafe { applause_files_give(c(path).as_ptr()) };
}

/// Download the file that is about to be written at `path`, or if that is a
/// folder, those that are about to be written in it.
pub fn owe(path: &Path) {
    if let Ok(mut owed) = OWED.lock() {
        owed.retain(|(other, ..)| other != path);
        owed.push((path.to_path_buf(), SystemTime::now(), Instant::now()));
    }
}

/// Hand over what has been written since. After each frame: a save goes on on a
/// thread of its own, and has the app drawn until it ends.
pub(super) fn tend(app: &App) {
    let Ok(mut owed) = OWED.lock() else { return };
    if owed.is_empty() || app.session.writes_pending() {
        return;
    }
    owed.retain(|(path, asked, since)| {
        // A clock that counts in whole milliseconds, and one that does not.
        let asked = *asked - Duration::from_millis(2);
        let written = |path: &Path| {
            std::fs::metadata(path)
                .is_ok_and(|m| m.is_file() && m.modified().is_ok_and(|at| at >= asked))
        };
        let mut found = match std::fs::read_dir(path) {
            Ok(inside) => inside.flatten().map(|entry| entry.path()).collect(),
            Err(_) => vec![path.clone()],
        };
        found.retain(|path| written(path));
        found.sort();
        found.iter().for_each(|path| give(path));
        found.is_empty() && since.elapsed() < PATIENCE
    });
}
