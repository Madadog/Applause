//! **Find the plugins on this machine without trusting any of them.**
//!
//! Scanning for plugins means running third-party native code — a `dlopen` per
//! bundle, whatever the author put in their initialiser, on a machine whose
//! plugin folder nobody audited. In-process, that gives every installed plugin
//! a veto over the DAW starting: one segfault and the picker never opens, and
//! the user cannot even find out which plugin did it, because the process that
//! would have told them is the one that died.
//!
//! So the loading happens somewhere else:
//!
//! ```text
//!   parent (the DAW)                       child (this binary, re-executed)
//!   ────────────────                       ────────────────────────────────
//!   enumerate bundles   ── work list ──▶   hello
//!   (read_dir only)                        begin  clap:/…/Surge XT.clap
//!   read the cache      ◀── findings ──    found  Surge XT
//!                                          done   clap:/…/Surge XT.clap
//!                                          begin  vst3:/…/Broken.vst3
//!   ✝ child died        ◀───── EOF ─────   ☠ SIGSEGV
//!   blame Broken.vst3,
//!   remember it, respawn, carry on
//! ```
//!
//! The parent never loads anything. It walks directories (which cannot crash),
//! spawns a worker, and reads a line-per-event report ([`wire`]) in which every
//! unit is announced *before* it is loaded — so when the pipe ends early, the
//! last thing announced is the culprit's name. That unit is written to the
//! cache as quarantined, the worker is restarted on what is left, and the scan
//! finishes. The user gets every working plugin, plus a list of the ones that
//! misbehaved; the DAW never sees the crash at all.
//!
//! # Three properties this crate is for
//!
//! * **A crashing plugin cannot stop the DAW** — it is a row in a report.
//! * **A hanging plugin cannot freeze it either.** The parent waits with a
//!   deadline; a worker that stops talking is killed and its unit quarantined.
//!   (Hangs are worse than crashes live: nothing appears to happen.)
//! * **It is paid for once.** Answers are cached by file size and mtime
//!   ([`cache`]), so the second launch spawns nothing at all, and a quarantined
//!   plugin is not asked to crash anything again until it is upgraded.
//!
//! # Using it
//!
//! ```no_run
//! // In the app's `main`, before anything else — this is what makes the
//! // process able to *be* the worker.
//! applause_scan::worker::run_if_worker();
//!
//! // Anywhere the plugin list is wanted, off the startup path:
//! let report = applause_scan::Scanner::new().scan();
//! for desc in &report.descs {
//!     println!("{} — {}", desc.name, desc.vendor);
//! }
//! for skipped in &report.skipped {
//!     eprintln!("skipped {}: {}", skipped.label, skipped.why);
//! }
//! ```
//!
//! or, for a frontend that must not block for a second and a half:
//! [`Scanner::spawn`], then [`Running::poll`] each frame.
//!
//! # What this crate is not
//!
//! Not a sandbox. The child is an ordinary process with the user's own
//! permissions; what is contained is *crashing*, not misbehaviour. Sandboxed
//! **hosting** — running a live plugin out of process, with its audio crossing
//! back — is a much larger thing and is not here.

// Named for its manifest alone: see `crates/one-build/Cargo.toml`.
use applause_one_build as _;

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Duration;

use applause_hosts::PluginDesc;

pub mod apart;
pub mod cache;
mod child;
pub mod ignore;
pub mod unit;
pub mod wire;
pub mod worker;

pub use apart::Apart;
pub use cache::{Cache, Outcome};
pub use ignore::Ignored;
pub use unit::Unit;

use crate::child::{Session, Step};
use crate::wire::{Record, PROTOCOL};

/// How long the parent waits for one unit to be loaded before deciding the
/// worker is stuck in it. Generous: a big sampler with a slow disk is not a
/// hang, and the cost of being wrong is a working plugin quarantined.
const UNIT_PATIENCE: Duration = Duration::from_secs(30);

/// How long the parent waits for a worker to say hello. Short, because a real
/// worker greets before it does anything at all — this is the timeout that
/// catches an app whose `main` never called [`worker::run_if_worker`], and
/// that app is meanwhile busy starting a *DAW*.
const HELLO_PATIENCE: Duration = Duration::from_secs(10);

/// How to start a worker process.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Worker {
    pub program: OsString,
    pub args: Vec<OsString>,
}

impl Worker {
    /// This program, re-executed as a worker — the normal answer. Same build,
    /// same hosting features, same view of the disk as the app that asked.
    pub fn this_program() -> Option<Worker> {
        Some(Worker {
            program: applause_hosts::apart::Program::default().path.into(),
            args: vec![worker::FLAG.into()],
        })
    }

    /// `$APPLAUSE_SCAN_WORKER`, split on whitespace: a command line to run
    /// instead. For a build that ships a separate scanner binary, and for the
    /// tests here, which need a worker that crashes, hangs or lies on demand
    /// and cannot get one by installing plugins that do.
    pub fn from_env() -> Option<Worker> {
        let cmd = std::env::var("APPLAUSE_SCAN_WORKER").ok()?;
        let mut words = cmd.split_whitespace().map(OsString::from);
        Some(Worker {
            program: words.next()?,
            args: words.collect(),
        })
    }

    /// The worker to use here, or `None` if this process must not spawn one.
    ///
    /// The `None` case is the recursion guard: a process that is *itself* a
    /// worker never starts another. Without it, a build whose `main` ignored
    /// [`worker::run_if_worker`] would re-execute itself once per scan, and
    /// each copy would do the same.
    pub fn detect() -> Option<Worker> {
        if std::env::var_os(worker::CHILD_ENV).is_some() {
            return None;
        }
        Worker::from_env().or_else(Worker::this_program)
    }
}

/// How far along a running scan is — for a progress line, and for the frontend
/// to know it should keep repainting.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Progress {
    /// Units finished, of those that had to be loaded this time.
    pub done: usize,
    pub total: usize,
    /// What is being loaded right now, named as the user would name it.
    pub now: String,
}

/// A unit the scan refused to load, or could not.
#[derive(Clone, PartialEq, Debug)]
pub struct Skipped {
    pub unit: String,
    /// The plugin's name as a person would say it.
    pub label: String,
    /// What it did, in words fit for a UI.
    pub why: String,
    /// Whether it did it *this* scan, or is being remembered from an earlier
    /// one. A picker shows the first as news and the second as a footnote.
    pub fresh: bool,
}

/// Whether the out-of-process path was actually taken.
#[derive(Clone, PartialEq, Debug)]
pub enum Health {
    /// It was, and this many extra workers were spawned to get past crashes.
    Used { restarts: usize },
    /// Everything was already known; no process was started at all.
    NotNeeded,
    /// No usable worker. `fell_back` says whether the plugins in this report
    /// were therefore loaded **in this process** — a scan that can crash the
    /// caller, taken because a DAW with no plugin list is worse.
    Unusable { why: String, fell_back: bool },
}

/// What a scan found, and what it refused.
#[derive(Clone, PartialEq, Debug)]
pub struct Report {
    /// Every plugin found, in a stable order. Built-ins are **not** here —
    /// they need no scanning and their list is a fact about the build
    /// ([`applause_hosts::builtins`]).
    pub descs: Vec<PluginDesc>,
    /// Units answered from the cache, and units loaded this time.
    pub cached: usize,
    pub probed: usize,
    /// Quarantined units: this scan's casualties and the remembered ones.
    pub skipped: Vec<Skipped>,
    /// Units the scan never reached — it gave up restarting first. Not
    /// remembered, so the next scan tries them again.
    pub unscanned: Vec<String>,
    pub health: Health,
}

impl Report {
    /// A one-line summary for a log or a status bar.
    pub fn summary(&self) -> String {
        let mut s = format!(
            "{} plugin(s): {} cached, {} scanned",
            self.descs.len(),
            self.cached,
            self.probed
        );
        if !self.skipped.is_empty() {
            s += &format!(", {} skipped", self.skipped.len());
        }
        if let Health::Unusable { why, fell_back } = &self.health {
            s += &format!(
                ", no scan worker ({why}) — {}",
                if *fell_back {
                    "scanned in this process"
                } else {
                    "not scanned"
                }
            );
        }
        s
    }
}

/// The scan itself: where to cache, who to spawn, how long to wait.
#[derive(Clone, Debug)]
pub struct Scanner {
    cache_path: PathBuf,
    worker: Option<Worker>,
    units: Option<Vec<Unit>>,
    unit_patience: Duration,
    hello_patience: Duration,
    fallback: bool,
}

impl Default for Scanner {
    fn default() -> Self {
        Scanner::new()
    }
}

impl Scanner {
    /// The ordinary scanner: the XDG cache, this program as its own worker.
    pub fn new() -> Scanner {
        Scanner {
            cache_path: cache::default_path(),
            worker: Worker::detect(),
            units: None,
            unit_patience: UNIT_PATIENCE,
            hello_patience: HELLO_PATIENCE,
            fallback: true,
        }
    }

    /// Scan exactly these units instead of everything installed.
    ///
    /// Two callers: a rescan of the one plugin the user just installed, and
    /// every test in this crate — which must be about a plugin folder it built
    /// itself, not about whatever the machine running the test happens to have
    /// on it.
    pub fn units(mut self, units: Vec<Unit>) -> Scanner {
        self.units = Some(units);
        self
    }

    /// Cache somewhere else — a test, or an app keeping its plugin list beside
    /// its own state.
    pub fn cache_at(mut self, path: impl Into<PathBuf>) -> Scanner {
        self.cache_path = path.into();
        self
    }

    /// Use this worker instead of the detected one.
    pub fn with_worker(mut self, worker: Option<Worker>) -> Scanner {
        self.worker = worker;
        self
    }

    /// How long one unit may take, and how long a worker has to greet.
    pub fn patience(mut self, per_unit: Duration, hello: Duration) -> Scanner {
        self.unit_patience = per_unit;
        self.hello_patience = hello;
        self
    }

    /// Whether a missing or broken worker may be answered by loading plugins
    /// **in this process**. On by default — a DAW with no plugins is a worse
    /// outcome than the risk we started with — but a caller that would rather
    /// have an empty list than a crash can say so, and the tests do.
    pub fn fallback_in_process(mut self, allow: bool) -> Scanner {
        self.fallback = allow;
        self
    }

    pub fn cache_path(&self) -> &std::path::Path {
        &self.cache_path
    }

    /// Scan, blocking until it is done.
    pub fn scan(&self) -> Report {
        self.scan_with(&mut |_| {})
    }

    /// Scan, calling `on` as each unit is reached — the same work as
    /// [`scan`](Self::scan), with somewhere to put a progress bar.
    pub fn scan_with(&self, on: &mut dyn FnMut(&Progress)) -> Report {
        let units = self.units.clone().unwrap_or_else(unit::enumerate);
        let mut cache = Cache::load(&self.cache_path);

        // An uninstalled plugin is not a problem, and should not be listed as
        // one. Done before anything else so the report is about this machine
        // as it is now — but only when this scan is *about* the whole machine:
        // a scan of a chosen few units knows nothing about the rest, and one
        // that pruned them would make a rescan of one plugin forget the others.
        if self.units.is_none() {
            let live: std::collections::HashSet<String> = units.iter().map(|u| u.id()).collect();
            cache.retain(|id| live.contains(id) || id.starts_with(unit::EDITOR));
        }

        // What is not already known. The fingerprint is computed once, here,
        // and carried: it is a `stat` per file and this is the one place that
        // needs to pay for it.
        let stamped: Vec<(Unit, String)> = units
            .into_iter()
            .map(|u| {
                let f = u.fingerprint();
                (u, f)
            })
            .collect();
        let pending: Vec<(Unit, String)> = stamped
            .iter()
            .filter(|(u, f)| cache.get(&u.id(), f).is_none())
            .cloned()
            .collect();

        let health = if pending.is_empty() {
            Health::NotNeeded
        } else {
            match &self.worker {
                Some(w) => self.drive(w, &pending, &mut cache, on),
                None => Health::Unusable {
                    why: "no worker for this process".into(),
                    fell_back: false,
                },
            }
        };

        let _ = cache.save(&self.cache_path);

        // The report is read back out of the cache rather than accumulated
        // along the way, so it comes out in unit order however many times the
        // worker was restarted — a plugin list whose rows move when an
        // unrelated plugin crashes is a plugin list nobody can learn.
        let probed: std::collections::HashSet<String> =
            pending.iter().map(|(u, _)| u.id()).collect();
        let mut report = Report {
            descs: Vec::new(),
            cached: 0,
            probed: 0,
            skipped: Vec::new(),
            unscanned: Vec::new(),
            health,
        };
        for (u, f) in &stamped {
            let id = u.id();
            let fresh = probed.contains(&id);
            match cache.get(&id, f) {
                Some(Outcome::Ok(found)) => {
                    report.descs.extend(found.iter().map(|f| f.desc()));
                    if fresh {
                        report.probed += 1;
                    } else {
                        report.cached += 1;
                    }
                }
                Some(bad) => {
                    if fresh {
                        report.probed += 1;
                    } else {
                        report.cached += 1;
                    }
                    report.skipped.push(Skipped {
                        unit: id,
                        label: u.label(),
                        why: bad.why(),
                        fresh,
                    });
                }
                None => report.unscanned.push(id),
            }
        }

        if let Health::Unusable { why, .. } = &report.health {
            if self.fallback {
                eprintln!(
                    "plugin scan: {why}; loading plugins in this process instead \
                     (a crashing plugin will take the application with it)"
                );
                // Only those nothing is known of. One that ended a worker
                // before would end this process too.
                let unknown = std::mem::take(&mut report.unscanned);
                let unknown: std::collections::HashSet<String> = unknown.into_iter().collect();
                for (u, _) in &stamped {
                    if unknown.contains(&u.id()) && !matches!(u, Unit::Editor(_)) {
                        report.descs.extend(worker::probe(u));
                        report.probed += 1;
                    }
                }
                report.health = Health::Unusable {
                    why: why.clone(),
                    fell_back: true,
                };
            }
        }
        // SoundFonts are files, not code: listing them is a directory walk in
        // this process, with nothing to crash and nothing worth caching. Only
        // for a scan of everything installed — one of chosen units (a test's)
        // knows nothing about the rest of the disk.
        if self.units.is_none() {
            report.descs.extend(applause_hosts::soundfonts());
        }
        report
    }

    /// Run the worker over `pending` until every unit has an answer or the
    /// scan gives up, writing what it learns into `cache` as it goes.
    ///
    /// Restarting is the whole of this function. A child that dies is not an
    /// error — it is one unit's answer, and the remaining units still deserve
    /// theirs, so the loop spawns another worker and hands it what is left.
    fn drive(
        &self,
        worker: &Worker,
        pending: &[(Unit, String)],
        cache: &mut Cache,
        on: &mut dyn FnMut(&Progress),
    ) -> Health {
        let index: std::collections::HashMap<String, usize> = pending
            .iter()
            .enumerate()
            .map(|(i, (u, _))| (u.id(), i))
            .collect();
        let mut settled = vec![false; pending.len()];
        let mut progress = Progress {
            done: 0,
            total: pending.len(),
            now: String::new(),
        };
        // Said before the first worker is even started, so a caller polling
        // from a frame loop learns how much there is to do at the first
        // opportunity rather than showing "0 of 0" until the first plugin has
        // finished loading — which, when the first plugin is a slow one, is
        // exactly when the count is worth having.
        on(&progress);
        // Two ways this ends badly: a worker that dies before saying anything,
        // over and over, and one that dies after every single unit. The cap
        // covers both, and is generous enough that the second — a machine
        // where every plugin crashes — still gets every plugin tried once.
        let cap = pending.len() + 2;
        // Workers started. One is the normal case; the count a report carries
        // is how many *extra* were needed, which is the same number as the
        // crashes survived.
        let mut spawns: usize = 0;
        let mut stalls = 0;

        loop {
            let left: Vec<Unit> = pending
                .iter()
                .zip(&settled)
                .filter(|(_, done)| !**done)
                .map(|((u, _), _)| u.clone())
                .collect();
            if left.is_empty() || spawns > cap || stalls >= 2 {
                // Giving up leaves the unfinished units *out* of the cache on
                // purpose: nothing was learned about them, and a scan that
                // wrote "unknown" would be one that never tried them again.
                return Health::Used {
                    restarts: spawns.saturating_sub(1),
                };
            }

            let mut session = match Session::start(worker, &left) {
                Ok(s) => s,
                Err(e) => {
                    return Health::Unusable {
                        why: format!("could not start {:?} ({e})", worker.program),
                        fell_back: false,
                    }
                }
            };
            if let Some(why) = self.greet(&mut session) {
                session.kill();
                return Health::Unusable {
                    why,
                    fell_back: false,
                };
            }

            let mut inflight: Option<usize> = None;
            let mut found = Vec::new();
            let mut settled_here = 0;

            loop {
                match session.next(self.unit_patience) {
                    Step::Record(Record::Begin { unit }) => {
                        inflight = index.get(&unit).copied();
                        found.clear();
                        if let Some(i) = inflight {
                            progress.now = pending[i].0.label();
                            on(&progress);
                        }
                    }
                    Step::Record(Record::Found { found: f, .. }) => found.push(f),
                    Step::Record(Record::Done { unit }) => {
                        if let Some(i) = index.get(&unit).copied() {
                            settle(
                                cache,
                                pending,
                                &mut settled,
                                i,
                                Outcome::Ok(std::mem::take(&mut found)),
                                &self.cache_path,
                            );
                            settled_here += 1;
                            progress.done += 1;
                            on(&progress);
                        }
                        inflight = None;
                        // It has said everything it was asked for. Leaving runs
                        // the plugins' destructors, and those can hang.
                        if settled.iter().all(|s| *s) {
                            session.kill();
                            break;
                        }
                    }
                    Step::Record(Record::Hello { .. }) => {}
                    Step::Silence => {
                        // Nothing for `unit_patience`. Whatever it is holding,
                        // it is not coming back — and the parent is not going
                        // to wait for it, which is the point of the deadline.
                        session.kill();
                        if let Some(i) = inflight {
                            settle(
                                cache,
                                pending,
                                &mut settled,
                                i,
                                Outcome::TimedOut,
                                &self.cache_path,
                            );
                            settled_here += 1;
                            progress.done += 1;
                            on(&progress);
                        }
                        break;
                    }
                    Step::Ended(note) => {
                        // Died with a plugin open: that plugin did it.
                        //
                        // Died *between* units and this does nothing, which is
                        // the right answer: the classic case is a plugin that
                        // crashes in a destructor or at exit, after it has been
                        // scanned successfully. Nobody is to blame for the
                        // units still on the list, and the plugin that did it
                        // has already been believed — its findings are in the
                        // cache, and no future scan will load it again.
                        if let Some(i) = inflight {
                            settle(
                                cache,
                                pending,
                                &mut settled,
                                i,
                                Outcome::Crashed { note },
                                &self.cache_path,
                            );
                            settled_here += 1;
                            progress.done += 1;
                            on(&progress);
                        }
                        break;
                    }
                }
            }

            spawns += 1;
            stalls = if settled_here == 0 { stalls + 1 } else { 0 };
        }
    }

    /// Wait for the worker's greeting. `Some(why)` if this is not a worker.
    fn greet(&self, session: &mut Session) -> Option<String> {
        match session.next(self.hello_patience) {
            Step::Record(Record::Hello { v }) if v == PROTOCOL => None,
            Step::Record(Record::Hello { v }) => {
                Some(format!("worker speaks protocol {v}, this is {PROTOCOL}"))
            }
            Step::Record(_) => Some("worker started talking without greeting".into()),
            Step::Silence => Some(
                "the worker never greeted — is `applause_scan::worker::run_if_worker()` \
                 the first thing in main?"
                    .into(),
            ),
            Step::Ended(note) => Some(format!("the worker {note} before greeting")),
        }
    }
}

/// Record one unit's answer, and write the cache down at once if it was a bad
/// one.
///
/// The immediate save is not tidiness. The scan runs in the background while
/// the user works, and if they quit — or something else crashes — before it
/// finishes, everything learned is lost and the next launch meets the same
/// crashing plugin again. The one fact worth an fsync-shaped cost is "this
/// killed us"; the good answers can wait for the end of the scan.
fn settle(
    cache: &mut Cache,
    pending: &[(Unit, String)],
    settled: &mut [bool],
    i: usize,
    outcome: Outcome,
    path: &std::path::Path,
) {
    let bad = outcome.is_bad();
    let (unit, fingerprint) = &pending[i];
    cache.put(&unit.id(), fingerprint, outcome);
    settled[i] = true;
    if bad {
        let _ = cache.save(path);
    }
}

/// The plugin formats this build was compiled to host, by name.
///
/// Empty is a real answer and a common one: the format backends are cargo
/// features, and a build with none of them scans nothing however many plugins
/// are installed. Worth being able to *say*, because "no plugins found" and
/// "this build cannot look for plugins" are the same empty list to a user
/// staring at an empty picker.
// A push per format rather than a list: each one is a `#[cfg]` away from not
// being there at all.
#[allow(clippy::vec_init_then_push)]
pub fn formats() -> Vec<&'static str> {
    #[allow(unused_mut)]
    let mut out = Vec::new();
    #[cfg(feature = "clap")]
    out.push("CLAP");
    #[cfg(feature = "lv2")]
    out.push("LV2");
    #[cfg(feature = "vst3")]
    out.push("VST3");
    out
}

/// A scan running on a thread of its own, polled from a frame loop.
///
/// The blocking [`Scanner::scan`] is right for a CLI and wrong for a GUI: even
/// a fully cached scan `stat`s every installed plugin, and an uncached one
/// loads them. Neither belongs between two frames.
pub struct Running {
    rx: Receiver<Update>,
    progress: Progress,
    finished: bool,
}

enum Update {
    At(Progress),
    Finished(Box<Report>),
}

impl Scanner {
    /// Start scanning on a background thread.
    pub fn spawn(self) -> Running {
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("plugin-scan".into())
            .spawn(move || {
                let tx2 = tx.clone();
                let report = self.scan_with(&mut move |p| {
                    let _ = tx2.send(Update::At(p.clone()));
                });
                let _ = tx.send(Update::Finished(Box::new(report)));
            })
            .expect("spawn the plugin scan thread");
        Running {
            rx,
            progress: Progress::default(),
            finished: false,
        }
    }
}

impl Running {
    /// Take the report, if the scan has finished. Returns it **once**; after
    /// that the scan is over and there is nothing to poll for.
    ///
    /// Cheap enough to call every frame, which is how it is meant to be
    /// called: it drains what the thread has said and returns.
    pub fn poll(&mut self) -> Option<Report> {
        loop {
            match self.rx.try_recv() {
                Ok(Update::At(p)) => self.progress = p,
                Ok(Update::Finished(r)) => {
                    self.finished = true;
                    return Some(*r);
                }
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => {
                    // The thread is gone without a report. Only reachable if
                    // the scan itself panicked; treat it as "finished, found
                    // nothing" rather than leaving a picker waiting forever.
                    if !self.finished {
                        self.finished = true;
                        return Some(Report {
                            descs: Vec::new(),
                            cached: 0,
                            probed: 0,
                            skipped: Vec::new(),
                            unscanned: Vec::new(),
                            health: Health::Unusable {
                                why: "the scan thread stopped".into(),
                                fell_back: false,
                            },
                        });
                    }
                    return None;
                }
            }
        }
    }

    /// How far it has got, for the line under the filter box.
    pub fn progress(&self) -> &Progress {
        &self.progress
    }

    pub fn is_finished(&self) -> bool {
        self.finished
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_worker_never_spawns_a_worker() {
        // The recursion guard. A build whose `main` forgot the hook would
        // otherwise re-execute itself once per scan — and so would each copy.
        // Asserted through `detect` because that is the door every caller
        // comes through.
        let restore = std::env::var_os(worker::CHILD_ENV);
        std::env::set_var(worker::CHILD_ENV, "1");
        assert_eq!(Worker::detect(), None);
        match restore {
            Some(v) => std::env::set_var(worker::CHILD_ENV, v),
            None => std::env::remove_var(worker::CHILD_ENV),
        }
    }

    #[test]
    fn the_summary_says_what_happened() {
        let r = Report {
            descs: Vec::new(),
            cached: 3,
            probed: 1,
            skipped: vec![Skipped {
                unit: "vst3:/x/b.vst3".into(),
                label: "b".into(),
                why: "crashed the scanner (killed by signal 11)".into(),
                fresh: true,
            }],
            unscanned: Vec::new(),
            health: Health::Used { restarts: 1 },
        };
        assert_eq!(r.summary(), "0 plugin(s): 3 cached, 1 scanned, 1 skipped");
    }
}
