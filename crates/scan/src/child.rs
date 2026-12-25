//! **The parent's end of the pipe** — one spawned child, read with a clock
//! running.
//!
//! Two things make this more than `Command::output()`:
//!
//! * **A read must be able to give up.** A plugin that hangs on load hangs the
//!   child, and a parent blocked in `read_line` would then hang the DAW — the
//!   exact failure the scan was moved out of process to avoid. So the reading
//!   happens on a thread of its own and the parent waits on a channel, which
//!   is the only wait in `std` that has a deadline.
//! * **The end of the pipe is information.** EOF here does not mean "finished",
//!   it means "the child is gone", and *when* it went is the diagnosis. So the
//!   difference between a clean exit and a signal is reported rather than
//!   collapsed into an error.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::Duration;

use crate::unit::Unit;
use crate::wire::Record;
use crate::worker::CHILD_ENV;
use crate::Worker;

/// A running worker process and the lines it has sent.
pub(crate) struct Session {
    child: Child,
    lines: Receiver<String>,
}

/// What happened while waiting for the child to say something.
#[derive(Debug)]
pub(crate) enum Step {
    /// It said this.
    Record(Record),
    /// It said nothing for long enough that we stopped waiting. Whatever it is
    /// holding, it is not letting go.
    Silence,
    /// It is gone, and this is how it went — "exited with status 0", "killed by
    /// signal 11". The note is what ends up quoted in the cache file and in the
    /// picker, so it is written for a person.
    Ended(String),
}

impl Session {
    /// Start a worker on this list of units.
    ///
    /// stdin and stdout are pipes; **stderr is inherited on purpose**. Plugins
    /// complain loudly on load, and their complaints belong in the terminal
    /// where the user (or the developer chasing a quarantine) can see them —
    /// out of the way of the one stream this protocol needs to be clean.
    pub(crate) fn start(worker: &Worker, units: &[Unit]) -> std::io::Result<Session> {
        let mut child = Command::new(&worker.program)
            .args(&worker.args)
            // Marks this process as a scan worker even if its `main` never
            // asks — see `worker::CHILD_ENV`.
            .env(CHILD_ENV, "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()?;

        // The work list, then EOF. Written in full before anything is read,
        // which is safe because the child reads its whole list before it
        // replies (see `worker::run`) — and it is why the child is given the
        // list on stdin rather than in argv, where a machine with a thousand
        // plugins would meet the argument-length limit.
        if let Some(mut stdin) = child.stdin.take() {
            for u in units {
                let _ = writeln!(stdin, "{}", u.id());
            }
            // Dropping it closes the pipe. Without this the child waits for a
            // work list that is already complete.
        }

        let stdout = child.stdout.take().expect("stdout was piped");
        let (tx, lines) = mpsc::channel();
        std::thread::Builder::new()
            .name("plugin-scan-read".into())
            .spawn(move || {
                let mut reader = BufReader::new(stdout);
                let mut raw = Vec::new();
                loop {
                    raw.clear();
                    // Bytes, not `lines()`: a plugin is free to print
                    // something that is not UTF-8, and a decode error must not
                    // end the scan the way a broken iterator would.
                    match reader.read_until(b'\n', &mut raw) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {}
                    }
                    if tx.send(String::from_utf8_lossy(&raw).into_owned()).is_err() {
                        break; // the parent has stopped listening
                    }
                }
            })
            .expect("spawn the scan reader thread");

        Ok(Session { child, lines })
    }

    /// Wait up to `patience` for the child's next record.
    ///
    /// Unmarked lines — the plugin's own chatter — are skipped without
    /// resetting the clock's *purpose* but do consume time; that is
    /// deliberate. A plugin printing a progress bar forever is a plugin that
    /// never finished loading.
    pub(crate) fn next(&mut self, patience: Duration) -> Step {
        let deadline = std::time::Instant::now() + patience;
        loop {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            match self.lines.recv_timeout(left) {
                Ok(line) => {
                    if let Some(r) = Record::parse(&line) {
                        return Step::Record(r);
                    }
                    // Noise. Keep reading until the deadline.
                }
                Err(RecvTimeoutError::Timeout) => return Step::Silence,
                Err(RecvTimeoutError::Disconnected) => return Step::Ended(self.epitaph()),
            }
        }
    }

    /// How the child ended, in words. Reaped here, so no worker is left a
    /// zombie by a scan that gave up on it.
    fn epitaph(&mut self) -> String {
        match self.child.wait() {
            Ok(status) => {
                #[cfg(unix)]
                {
                    use std::os::unix::process::ExitStatusExt;
                    if let Some(sig) = status.signal() {
                        return format!("killed by signal {sig}");
                    }
                }
                match status.code() {
                    Some(0) => "exited".to_string(),
                    Some(c) => format!("exited with status {c}"),
                    None => "ended".to_string(),
                }
            }
            Err(e) => format!("could not be waited for ({e})"),
        }
    }

    /// Stop the child and reap it. For the hang: nothing else will.
    pub(crate) fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
