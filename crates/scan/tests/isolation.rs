//! **The promise, held to** — a plugin that crashes, hangs or lies does not
//! take the scan down with it.
//!
//! These tests are the reason this crate exists, so they are written against
//! the failure and not against the happy path. The difficulty is getting hold
//! of a plugin that segfaults on load: the real ones are somebody else's
//! machine's, they are not in this repository, and a test that needed one
//! would be a test that never ran.
//!
//! So the *worker* is the fixture. `APPLAUSE_SCAN_WORKER` — the same door a
//! packager would use to point the DAW at a separate scanner binary — points
//! here at a shell script that speaks the protocol and misbehaves on command:
//! a unit whose name contains `crash` gets a `SIGSEGV`, one containing `hang`
//! gets a `sleep`, `noisy` gets a plugin's chatter printed over the report,
//! and `atexit` dies *after* answering, which is the Cardinal-shaped bug this
//! codebase already had a hand-maintained denylist for.
//!
//! Everything else is real: real processes, real pipes, real signals, the real
//! restart loop, the real cache file.

use std::path::{Path, PathBuf};
use std::time::Duration;

use applause_scan::{Cache, Health, Scanner, Unit, Worker};

// --- the fixtures -----------------------------------------------------------

/// Prepended to every script here: `env printf` — the *external* one — rather
/// than the shell's builtin.
///
/// A builtin writes through the shell's own stdio, which buffers when stdout is
/// a pipe and is **erased** by a `SIGSEGV`; a separate process flushes when it
/// exits. Getting this wrong makes the fixture lose the lines it had already
/// sent before crashing — which is exactly the bug the real worker's
/// flush-per-line (`worker::say`) exists to prevent, so a fixture that had it
/// too would be testing the wrong thing and passing.
const SAY: &str = "say() { env printf '%s\\n' \"$1\"; }\n";

/// A worker that answers correctly, unless the unit's name tells it not to.
///
/// POSIX `sh`, so it is the same fixture on any machine that can run the test
/// suite at all. Each plugin it "finds" is named after its file, so a test can
/// assert on names it chose itself.
const MISBEHAVING_WORKER: &str = r#"#!/bin/sh
say '@applause-scan@ {"r":"hello","v":1}'
while IFS= read -r unit; do
  # The bundle's own name, never the whole path: the fixture directory is
  # named after the test, so matching the path would make every unit in the
  # crash test a crasher — including the neighbours it exists to protect.
  name=$(basename "$unit")
  say "@applause-scan@ {\"r\":\"begin\",\"unit\":\"$unit\"}"
  case "$name" in
    *crash*) kill -SEGV $$ ;;
    *hang*)  sleep 60 ;;
    *noisy*) env printf 'JUCE v6.1.2 -- licence check\nALSA lib pcm.c: no such device' ;;
  esac
  say "@applause-scan@ {\"r\":\"found\",\"unit\":\"$unit\",\"found\":{\"plugin\":{\"Lv2\":{\"uri\":\"urn:$name\"}},\"name\":\"$name\",\"vendor\":\"Test\",\"instrument\":false}}"
  say "@applause-scan@ {\"r\":\"done\",\"unit\":\"$unit\"}"
  case "$name" in
    *atexit*) kill -SEGV $$ ;;
  esac
done
"#;

/// A program that is not a worker at all: it never greets. What an application
/// that forgot `worker::run_if_worker()` looks like from out here — except
/// that one would be opening a window.
const SILENT_PROGRAM: &str = r#"#!/bin/sh
sleep 60
"#;

/// A worker from a different build, speaking a protocol this one does not.
const FUTURE_WORKER: &str = r#"#!/bin/sh
say '@applause-scan@ {"r":"hello","v":99}'
sleep 60
"#;

/// For a worker that will never answer: the test pays this wait itself.
const IMPATIENT: Duration = Duration::from_millis(600);

struct Fixture {
    dir: PathBuf,
}

impl Fixture {
    fn new(what: &str) -> Fixture {
        let dir = std::env::temp_dir().join(format!(
            "applause-scan-{what}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).expect("make a fixture dir");
        Fixture { dir }
    }

    /// A worker built from one of the scripts above. Run through `sh` rather
    /// than made executable, so the fixture needs no permission bits.
    fn worker(&self, script: &str) -> Worker {
        let path = self.dir.join("worker.sh");
        std::fs::write(&path, format!("{SAY}{script}")).expect("write the worker script");
        Worker {
            program: "sh".into(),
            args: vec![path.into_os_string()],
        }
    }

    /// A plugin bundle that exists on disk (so it has a real fingerprint) and
    /// whose *name* tells the fixture worker how to behave.
    fn bundle(&self, name: &str) -> Unit {
        let path = self.dir.join(format!("{name}.clap"));
        std::fs::write(&path, b"not really a plugin").expect("write a bundle");
        Unit::Clap(path)
    }

    fn cache(&self) -> PathBuf {
        self.dir.join("plugins.json")
    }

    fn scanner(&self, script: &str, units: &[Unit]) -> Scanner {
        Scanner::new()
            .cache_at(self.cache())
            .with_worker(Some(self.worker(script)))
            .units(units.to_vec())
            // Long, and nobody waits it out: a worker that crashed is over
            // once the system has written its core dump, which on a busy
            // machine has taken more than a second. A test that does wait for
            // silence says [`IMPATIENT`] instead.
            .patience(Duration::from_secs(30), Duration::from_secs(30))
            // A test must never fall back to loading this machine's real
            // plugins — that would be slow, unpredictable, and a way for a
            // failure here to be reported as a pass.
            .fallback_in_process(false)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.dir).ok();
    }
}

fn names(report: &applause_scan::Report) -> Vec<String> {
    report.descs.iter().map(|d| d.name.clone()).collect()
}

fn cached_outcome(path: &Path, unit: &Unit) -> Option<applause_scan::Outcome> {
    let cache = Cache::load(path);
    let fingerprint = unit.fingerprint();
    cache.get(&unit.id(), &fingerprint).cloned()
}

// --- the tests --------------------------------------------------------------

#[test]
fn a_plugin_that_crashes_the_scanner_is_the_only_thing_that_is_lost() {
    // The headline. One bundle in the middle of the list kills the process
    // that loads it; the two either side must still be in the picker, and the
    // one that did it must be named.
    let f = Fixture::new("crash");
    let units = [
        f.bundle("good-one"),
        f.bundle("crash-me"),
        f.bundle("good-two"),
    ];
    let report = f.scanner(MISBEHAVING_WORKER, &units).scan();

    assert_eq!(
        names(&report),
        ["good-one.clap", "good-two.clap"],
        "a neighbour of the crashing plugin went missing"
    );
    assert_eq!(report.skipped.len(), 1, "{:?}", report.skipped);
    let skipped = &report.skipped[0];
    assert_eq!(skipped.label, "crash-me");
    assert!(
        skipped.why.contains("signal 11"),
        "the report should say how it died, got {:?}",
        skipped.why
    );
    assert!(skipped.fresh, "this crash happened just now");
    assert!(
        report.unscanned.is_empty(),
        "the scan stopped early: {:?}",
        report.unscanned
    );
    // One extra worker: the first died on `crash-me`, the second finished the
    // list. That is the restart, and it is the whole mechanism.
    assert_eq!(report.health, Health::Used { restarts: 1 });
}

#[test]
fn every_plugin_crashing_still_leaves_every_other_plugin_scanned() {
    // The pathological machine. Each crash costs a worker, so this is also
    // what the restart cap is sized for: it must be generous enough that a
    // list of nothing but crashers is still fully diagnosed.
    let f = Fixture::new("all-crash");
    let units = [
        f.bundle("crash-a"),
        f.bundle("crash-b"),
        f.bundle("fine"),
        f.bundle("crash-c"),
    ];
    let report = f.scanner(MISBEHAVING_WORKER, &units).scan();

    assert_eq!(names(&report), ["fine.clap"]);
    assert_eq!(report.skipped.len(), 3);
    assert!(report.unscanned.is_empty(), "{:?}", report.unscanned);
}

#[test]
fn a_plugin_that_hangs_is_given_up_on_rather_than_waited_for() {
    // Worse than a crash live: nothing happens, and nothing explains why. The
    // parent's deadline is the only thing that ends it.
    let f = Fixture::new("hang");
    // The second bundle's name must not itself contain "hang" — the fixture
    // worker dispatches on the name, and a test whose control case triggers
    // the fault it is controlling for proves nothing.
    let units = [f.bundle("hang-forever"), f.bundle("the-next-one")];

    let started = std::time::Instant::now();
    let report = f
        .scanner(MISBEHAVING_WORKER, &units)
        .patience(IMPATIENT, IMPATIENT)
        .scan();
    let took = started.elapsed();

    assert!(
        took < Duration::from_secs(20),
        "the scan waited for the hang instead of giving up on it ({took:?})"
    );
    assert_eq!(
        names(&report),
        ["the-next-one.clap"],
        "the units after the hang were abandoned with it"
    );
    assert_eq!(report.skipped.len(), 1);
    assert_eq!(report.skipped[0].label, "hang-forever");
    assert_eq!(
        cached_outcome(&f.cache(), &units[0]),
        Some(applause_scan::Outcome::TimedOut)
    );
}

#[test]
fn a_plugin_that_dies_after_it_answers_costs_nothing_at_all() {
    // The exit-crasher (this repo carried a hand-written denylist of these).
    // It has already reported what it is by the time it takes the process
    // down, so nobody is quarantined — and because the answer is cached, no
    // later scan ever loads it again.
    let f = Fixture::new("atexit");
    // "atexit", not "crash": the fixture checks for a crash first, and a
    // bundle called both would die *before* answering — which is a different
    // test, and one that already passes above.
    let units = [f.bundle("atexit-thing"), f.bundle("innocent")];
    let report = f.scanner(MISBEHAVING_WORKER, &units).scan();

    assert_eq!(names(&report), ["atexit-thing.clap", "innocent.clap"]);
    assert!(
        report.skipped.is_empty(),
        "a plugin that answered before dying was blamed for it: {:?}",
        report.skipped
    );
    assert_eq!(report.health, Health::Used { restarts: 1 });
}

#[test]
fn a_plugin_that_will_not_let_the_process_end_is_not_waited_for() {
    // Vitalium: its destructors hang, after everything has been said.
    let f = Fixture::new("exit-hang");
    let script = format!("{MISBEHAVING_WORKER}sleep 60\n");
    let units = [f.bundle("fine")];
    let patience = Duration::from_secs(30);
    let scanner = f.scanner(&script, &units).patience(patience, patience);
    let from = std::time::Instant::now();
    assert_eq!(names(&scanner.scan()), ["fine.clap"]);
    assert!(
        from.elapsed() < Duration::from_secs(10),
        "it was waited for"
    );
}

#[test]
fn a_plugin_printing_over_the_report_does_not_lose_it() {
    let f = Fixture::new("noisy");
    let units = [f.bundle("noisy-thing")];
    let report = f.scanner(MISBEHAVING_WORKER, &units).scan();
    assert_eq!(names(&report), ["noisy-thing.clap"]);
    assert!(report.skipped.is_empty());
}

#[test]
fn what_crashed_is_remembered_so_it_is_never_loaded_again() {
    // The other half of the design: without this, every launch meets the
    // crashing plugin again, and the DAW is slow *and* incomplete forever.
    let f = Fixture::new("remembered");
    let units = [f.bundle("crash-me"), f.bundle("good")];

    let first = f.scanner(MISBEHAVING_WORKER, &units).scan();
    assert_eq!(first.skipped.len(), 1);
    assert!(first.skipped[0].fresh);
    assert_eq!(first.probed, 2);

    // Same disk, second launch. Nothing is loaded — no worker is even started
    // — and the answer is the same one.
    let again = f.scanner(MISBEHAVING_WORKER, &units).scan();
    assert_eq!(names(&again), names(&first));
    assert_eq!(again.health, Health::NotNeeded, "it went looking again");
    assert_eq!(again.cached, 2);
    assert_eq!(again.probed, 0);
    assert_eq!(again.skipped.len(), 1);
    assert!(
        !again.skipped[0].fresh,
        "a remembered crash should not be reported as news"
    );
}

#[test]
fn an_upgraded_plugin_gets_another_chance() {
    // Quarantine is not a life sentence: it is keyed to the bytes on disk, so
    // the fix its author shipped is scanned like anything else.
    let f = Fixture::new("upgraded");
    let crasher = f.bundle("crash-me");
    let units = [crasher.clone()];
    assert_eq!(
        f.scanner(MISBEHAVING_WORKER, &units).scan().skipped.len(),
        1
    );

    // The "upgrade" — same path, different file, and a name the fixture
    // worker no longer crashes on is not available, so this asserts about the
    // *cache*: the entry no longer answers for what is on disk now.
    let Unit::Clap(path) = &crasher else {
        unreachable!()
    };
    std::fs::write(path, b"a whole new plugin, allegedly").expect("upgrade");
    assert_eq!(
        cached_outcome(&f.cache(), &crasher),
        None,
        "the upgraded plugin is still being answered for by the old crash"
    );

    // And the scan does load it again — it crashes again, but it was *asked*.
    let after = f.scanner(MISBEHAVING_WORKER, &units).scan();
    assert_eq!(after.probed, 1, "the upgrade was not rescanned");
    assert!(after.skipped[0].fresh);
}

#[test]
fn quarantine_can_be_let_out_by_hand() {
    // For the crash that was not the plugin's fault — a missing library, a
    // display that was not there. `forget_bad` is what the CLI and the picker
    // offer, and this is it working end to end.
    let f = Fixture::new("forget");
    let units = [f.bundle("crash-me")];
    assert_eq!(
        f.scanner(MISBEHAVING_WORKER, &units).scan().skipped.len(),
        1
    );

    let mut cache = Cache::load(&f.cache());
    assert_eq!(cache.forget_bad(), 1);
    cache.save(&f.cache()).expect("save");

    // Whatever was wrong is no longer wrong: a worker that does not crash on
    // it finds it.
    const WELL_BEHAVED: &str = r#"#!/bin/sh
say '@applause-scan@ {"r":"hello","v":1}'
while IFS= read -r unit; do
  say "@applause-scan@ {\"r\":\"begin\",\"unit\":\"$unit\"}"
  say "@applause-scan@ {\"r\":\"found\",\"unit\":\"$unit\",\"found\":{\"plugin\":{\"Lv2\":{\"uri\":\"urn:x\"}},\"name\":\"Recovered\",\"vendor\":\"Test\",\"instrument\":true}}"
  say "@applause-scan@ {\"r\":\"done\",\"unit\":\"$unit\"}"
done
"#;
    let after = f.scanner(WELL_BEHAVED, &units).scan();
    assert_eq!(names(&after), ["Recovered"]);
    assert!(after.skipped.is_empty());
}

#[test]
fn a_program_that_is_not_a_worker_is_noticed_and_not_waited_for() {
    // The misconfiguration: an app whose `main` never called
    // `run_if_worker`. It must be caught by the greeting — the alternative is
    // a DAW that spawns copies of itself and waits for them.
    let f = Fixture::new("no-hook");
    let units = [f.bundle("anything")];

    let started = std::time::Instant::now();
    let report = f
        .scanner(SILENT_PROGRAM, &units)
        .patience(IMPATIENT, IMPATIENT)
        .scan();
    assert!(started.elapsed() < Duration::from_secs(10));

    match &report.health {
        Health::Unusable { why, fell_back } => {
            assert!(
                why.contains("run_if_worker"),
                "the message must say how to fix it: {why}"
            );
            assert!(!fell_back, "this scanner was told not to");
        }
        other => panic!("expected an unusable worker, got {other:?}"),
    }
    assert!(report.descs.is_empty());
    // Nothing was learned, so nothing is remembered: the next launch (of a
    // fixed build) scans properly rather than trusting an empty answer.
    assert_eq!(cached_outcome(&f.cache(), &units[0]), None);
    assert_eq!(report.unscanned.len(), 1);
}

#[test]
fn a_worker_from_another_build_is_refused_rather_than_half_understood() {
    let f = Fixture::new("protocol");
    let units = [f.bundle("anything")];
    let report = f.scanner(FUTURE_WORKER, &units).scan();
    match &report.health {
        Health::Unusable { why, .. } => assert!(why.contains("protocol 99"), "{why}"),
        other => panic!("expected an unusable worker, got {other:?}"),
    }
}

#[test]
fn a_worker_that_cannot_be_started_is_a_report_and_not_a_panic() {
    let f = Fixture::new("missing");
    let units = [f.bundle("anything")];
    let report = Scanner::new()
        .cache_at(f.cache())
        .units(units.to_vec())
        .fallback_in_process(false)
        .with_worker(Some(Worker {
            program: "/nonexistent/scan-worker".into(),
            args: Vec::new(),
        }))
        .scan();
    assert!(matches!(report.health, Health::Unusable { .. }));
    assert!(report.descs.is_empty());
}

#[test]
fn progress_is_reported_as_each_plugin_is_reached() {
    // What the picker draws while it waits. It must count the units that are
    // actually being loaded, and it must name them — "scanning 3 of 4" with no
    // name is no more informative than a spinner.
    let f = Fixture::new("progress");
    let units = [f.bundle("first"), f.bundle("second")];
    let mut seen: Vec<(usize, usize, String)> = Vec::new();
    let report = f
        .scanner(MISBEHAVING_WORKER, &units)
        .scan_with(&mut |p| seen.push((p.done, p.total, p.now.clone())));

    assert_eq!(report.descs.len(), 2);
    assert!(seen.iter().all(|(_, total, _)| *total == 2));
    assert!(
        seen.iter().any(|(_, _, now)| now == "first"),
        "no progress line named the plugin being loaded: {seen:?}"
    );
    assert_eq!(
        seen.last().map(|(done, _, _)| *done),
        Some(2),
        "the last thing a progress bar says must be that it is finished"
    );
}

#[test]
fn a_background_scan_hands_back_the_same_report_the_blocking_one_would() {
    // The frontend path. Polled from a frame loop, so what is asserted is that
    // polling before it finishes is *not* an answer, and that the answer, when
    // it comes, is the whole one.
    let f = Fixture::new("background");
    let units = [f.bundle("one"), f.bundle("crash-me"), f.bundle("two")];
    let mut running = f.scanner(MISBEHAVING_WORKER, &units).spawn();

    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    let report = loop {
        if let Some(r) = running.poll() {
            break r;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the background scan never finished"
        );
        std::thread::sleep(Duration::from_millis(10));
    };

    assert_eq!(names(&report), ["one.clap", "two.clap"]);
    assert_eq!(report.skipped.len(), 1);
    assert!(running.is_finished());
    assert!(running.poll().is_none(), "the report was handed over twice");
}

/// What ended a worker once is not loaded in this process when there is no
/// worker to be had: it would end this one.
#[test]
fn without_a_worker_a_plugin_that_crashed_one_is_still_left_out() {
    let f = Fixture::new("known");
    let units = [f.bundle("first"), f.bundle("crash")];
    let before = f.scanner(MISBEHAVING_WORKER, &units).scan();
    assert_eq!(names(&before).len(), 1);
    assert_eq!(before.skipped.len(), 1);

    let new = f.bundle("new"); // tried here, and there is nothing in it
    let after = Scanner::new()
        .cache_at(f.cache())
        .units(vec![units[0].clone(), units[1].clone(), new])
        .with_worker(None)
        .scan();
    let fell_back = matches!(
        after.health,
        Health::Unusable {
            fell_back: true,
            ..
        }
    );
    assert!(fell_back);
    assert_eq!(names(&after), names(&before), "what is known is kept");
    assert_eq!(after.skipped.len(), 1);
    assert_eq!((after.cached, after.probed), (2, 1));
    assert!(after.unscanned.is_empty());
}
