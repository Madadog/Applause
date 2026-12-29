//! Every recording of a bank as files, which can take a while and is done on a
//! thread of its own.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::Arc;
use std::thread::JoinHandle;

use super::{open, unpack_all, SoundFont};
use crate::samples::called;

/// Files being written. They stop being if this is let go of.
pub struct Unpacking {
    bank: PathBuf,
    all: usize,
    done: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<Result<PathBuf, String>>>,
}

impl Unpacking {
    /// Begin to, in a folder in `into` that is called what the bank is.
    pub fn begin(bank: &Path, into: &Path) -> Result<Self, String> {
        let font = open(bank)?;
        let all = font.sounds().len();
        let (done, stop) = (Arc::default(), Arc::default());
        let (into, counts, stops) = (into.to_path_buf(), Arc::clone(&done), Arc::clone(&stop));
        let thread = std::thread::Builder::new()
            .name("applause-unpack".into())
            .spawn(move || write_all(&font, &into, &counts, &stops))
            .map_err(|e| e.to_string())?;
        Ok(Self {
            bank: bank.to_path_buf(),
            all,
            done,
            stop,
            thread: Some(thread),
        })
    }

    /// How far it has got, in words.
    pub fn says(&self) -> String {
        let done = self.done.load(Relaxed);
        format!("Unpacking {}: {done} of {}", called(&self.bank), self.all)
    }

    /// What became of it, in words, once there is no more to come.
    pub fn over(&mut self) -> Option<String> {
        if !self.thread.as_ref()?.is_finished() {
            return None;
        }
        let end = self.thread.take()?.join();
        let done = self.done.load(Relaxed);
        Some(match end {
            Ok(Ok(folder)) => format!("{done} recordings are in {}", folder.display()),
            Ok(Err(why)) => format!("{done} of {} were unpacked: {why}", self.all),
            Err(_) => format!("{done} of {} were unpacked", self.all),
        })
    }

    /// Wait until it is over. For tests.
    #[doc(hidden)]
    pub fn settle(&self) {
        while self.thread.as_ref().is_some_and(|t| !t.is_finished()) {
            std::thread::yield_now();
        }
    }
}

impl Drop for Unpacking {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

fn write_all(
    font: &SoundFont,
    into: &Path,
    done: &AtomicUsize,
    stop: &AtomicBool,
) -> Result<PathBuf, String> {
    let mut folder = into.to_path_buf();
    for sound in font.sounds() {
        if stop.load(Relaxed) {
            break;
        }
        let files = unpack_all(font, &[*sound], Some(into))?;
        if let Some(own) = files.first().and_then(|f| f.parent()) {
            folder = own.to_path_buf();
        }
        done.fetch_add(1, Relaxed);
    }
    Ok(folder)
}
