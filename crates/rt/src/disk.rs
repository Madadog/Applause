//! Off-thread disk I/O for the audio engine.
//!
//! The realtime audio thread must never write files. It hands finished work to
//! a [`DiskWorker`] over a channel; a background thread does the WAV writes,
//! file deletions (GC), and session saves. Cheap `Arc` clones cross the
//! boundary, never the audio samples themselves.
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender, SyncSender};
use std::sync::Arc;
use std::thread::JoinHandle;

enum DiskMsg {
    Write {
        path: PathBuf,
        samples: Arc<Vec<f32>>,
        sample_rate: u32,
    },
    Delete(Vec<PathBuf>),
    SaveText {
        path: PathBuf,
        contents: String,
    },
    Barrier(SyncSender<()>),
}

pub struct DiskWorker {
    tx: Sender<DiskMsg>,
    _handle: JoinHandle<()>,
}

impl DiskWorker {
    pub fn spawn() -> Self {
        let (tx, rx) = mpsc::channel::<DiskMsg>();
        let handle = std::thread::spawn(move || {
            while let Ok(msg) = rx.recv() {
                match msg {
                    DiskMsg::Write {
                        path,
                        samples,
                        sample_rate,
                    } => {
                        ensure_parent(&path);
                        let _ = applause_audio_file::write(&path, samples.as_slice(), sample_rate);
                    }
                    DiskMsg::Delete(paths) => {
                        for p in paths {
                            let _ = std::fs::remove_file(p);
                        }
                    }
                    DiskMsg::SaveText { path, contents } => {
                        ensure_parent(&path);
                        let _ = std::fs::write(path, contents);
                    }
                    DiskMsg::Barrier(ack) => {
                        let _ = ack.send(());
                    }
                }
            }
        });
        Self {
            tx,
            _handle: handle,
        }
    }

    /// Persist a recording's samples as a WAV (fire and forget).
    pub fn write(&self, path: PathBuf, samples: Arc<Vec<f32>>, sample_rate: u32) {
        let _ = self.tx.send(DiskMsg::Write {
            path,
            samples,
            sample_rate,
        });
    }

    /// Delete orphaned recording files (GC).
    pub fn delete(&self, paths: Vec<PathBuf>) {
        if !paths.is_empty() {
            let _ = self.tx.send(DiskMsg::Delete(paths));
        }
    }

    /// Write a text file (e.g. the session document).
    pub fn save_text(&self, path: PathBuf, contents: String) {
        let _ = self.tx.send(DiskMsg::SaveText { path, contents });
    }

    /// Block until all previously queued work has been processed (for tests and
    /// clean shutdown).
    pub fn sync(&self) {
        let (ack, done) = mpsc::sync_channel(0);
        if self.tx.send(DiskMsg::Barrier(ack)).is_ok() {
            let _ = done.recv();
        }
    }
}

fn ensure_parent(path: &Path) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_then_deletes_files_off_thread() {
        let dir = tempfile::tempdir().expect("a scratch folder");
        let path = dir.path().join("made-on-the-way").join("rec.wav");

        let disk = DiskWorker::spawn();
        disk.write(path.clone(), Arc::new(vec![0.1, -0.2, 0.3]), 48_000);
        disk.sync();
        assert!(path.exists(), "WAV should be written by the worker");

        disk.delete(vec![path.clone()]);
        disk.sync();
        assert!(!path.exists(), "file should be deleted by the worker");
    }

    #[test]
    fn saves_text_documents() {
        let dir = tempfile::tempdir().expect("a scratch folder");
        let path = dir.path().join("made-on-the-way").join("session.json");

        let disk = DiskWorker::spawn();
        disk.save_text(path.clone(), "{\"ok\":true}".to_string());
        disk.sync();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{\"ok\":true}");
    }
}
