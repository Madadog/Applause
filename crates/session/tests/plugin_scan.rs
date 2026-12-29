//! **The picker's list, filled in from another process.**
//!
//! `applause-scan` holds itself to the hard part — a plugin that segfaults on
//! load does not take the scanner with it — in its own tests, with its own
//! fixtures. What is left to prove here is the wiring: that a session started
//! with only the built-ins ends up with what a scan found, that the crash
//! survives the crossing as something a picker can *say*, and that a frontend
//! polling once a frame is told when to stop waiting.
//!
//! The worker is a shell script, for the same reason it is one there: a test
//! that needed a genuinely crashing plugin installed would be a test nobody
//! ever ran.

use applause_session_shared as _;

use std::path::PathBuf;
use std::time::Duration;

use applause_scan::{Unit, Worker};
use applause_session::{Catalogue, Config, PluginScan, Scanner, Session};

/// A worker that finds one plugin per bundle, and dies on any bundle whose
/// name says to. `env printf` because a shell builtin's buffered output is
/// erased by the signal — see the same note in `applause-scan`'s tests.
const WORKER: &str = r#"#!/bin/sh
say() { env printf '%s\n' "$1"; }
say '@applause-scan@ {"r":"hello","v":1}'
while IFS= read -r unit; do
  name=$(basename "$unit")
  say "@applause-scan@ {\"r\":\"begin\",\"unit\":\"$unit\"}"
  case "$name" in
    *crash*) kill -SEGV $$ ;;
  esac
  say "@applause-scan@ {\"r\":\"found\",\"unit\":\"$unit\",\"found\":{\"plugin\":{\"Clap\":{\"bundle\":\"$unit\",\"id\":\"test.$name\"}},\"name\":\"$name\",\"vendor\":\"Fixture\",\"instrument\":false}}"
  say "@applause-scan@ {\"r\":\"done\",\"unit\":\"$unit\"}"
done
"#;

struct Fixture {
    dir: PathBuf,
}

impl Fixture {
    fn new() -> Fixture {
        // Per *thread*, not per process: these tests run beside each other in
        // one binary, and a shared fixture directory means a shared cache —
        // one test answering the other's scan out of it, and neither one
        // testing anything.
        let dir = std::env::temp_dir().join(format!(
            "applause-session-scan-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).expect("make a fixture dir");
        std::fs::write(dir.join("worker.sh"), WORKER).expect("write the worker");
        Fixture { dir }
    }

    /// A scanner pointed at this fixture's own plugin folder, cache and
    /// worker — so the test says nothing about the machine it runs on.
    fn scanner(&self, bundles: &[&str]) -> Scanner {
        let units = bundles
            .iter()
            .map(|name| {
                let path = self.dir.join(format!("{name}.clap"));
                std::fs::write(&path, b"not really a plugin").expect("write a bundle");
                Unit::Clap(path)
            })
            .collect();
        Scanner::new()
            .cache_at(self.dir.join("plugins.json"))
            .with_worker(Some(Worker {
                program: "sh".into(),
                args: vec![self.dir.join("worker.sh").into_os_string()],
            }))
            .units(units)
            .patience(Duration::from_millis(600), Duration::from_millis(600))
            .fallback_in_process(false)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.dir).ok();
    }
}

fn session(f: &Fixture, bundles: &[&str]) -> Session {
    let mut s = Session::new(Config::default());
    // The starting point every frontend has: the built-ins, and nothing looked
    // at yet.
    s.set_catalogue(Catalogue::builtins());
    s.set_plugin_scanner(f.scanner(bundles));
    s
}

#[test]
fn a_background_scan_fills_the_picker_and_says_when_it_is_done() {
    let f = Fixture::new();
    let mut s = session(&f, &["Reverberator", "crash-me"]);

    let builtins = s.catalogue().offers().len();
    assert!(!s.catalogue().is_scanned());
    assert_eq!(s.poll_plugin_scan(), PluginScan::Idle, "nobody asked yet");

    s.begin_plugin_scan();
    s.begin_plugin_scan(); // idempotent: a picker calls this every frame

    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    let mut counted = None;
    while !s.catalogue().is_scanned() {
        if let PluginScan::Scanning { total, .. } = s.poll_plugin_scan() {
            counted = Some(total);
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the scan never landed"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    // Whether a frame lands *during* a two-plugin scan is a race, so this is
    // only asserted when one did. (What progress reports, in detail, is
    // `applause-scan`'s own test — this one is about the wiring.)
    if let Some(total) = counted {
        assert_eq!(total, 2, "the count under the filter box was wrong");
    }

    // The found plugin is offered, next to the built-ins rather than instead
    // of them.
    let names: Vec<&str> = s
        .catalogue()
        .offers()
        .iter()
        .map(|o| o.name.as_str())
        .collect();
    assert!(names.contains(&"Reverberator.clap"), "{names:?}");
    assert_eq!(
        s.catalogue().offers().len(),
        builtins + 1,
        "the built-in shelf was disturbed by a scan"
    );

    // And the one that crashed is something the picker can say out loud.
    let skipped = s.catalogue().skipped();
    assert_eq!(skipped.len(), 1, "{skipped:?}");
    assert_eq!(skipped[0].name, "crash-me");
    assert!(skipped[0].why.contains("crashed"), "{}", skipped[0].why);

    // Finished means finished: no more polling, and no second scan.
    assert_eq!(s.poll_plugin_scan(), PluginScan::Idle);
    s.begin_plugin_scan();
    assert_eq!(s.poll_plugin_scan(), PluginScan::Idle);
}

#[test]
fn rescanning_lets_the_quarantined_plugin_try_again() {
    let f = Fixture::new();
    let mut s = session(&f, &["crash-me"]);
    s.scan_plugins();
    assert_eq!(s.catalogue().skipped().len(), 1);

    // "Rescan plugins": the quarantine is emptied and the catalogue goes back
    // to not having looked, so the next scan really does look.
    assert_eq!(s.rescan_plugins(), 1);
    assert!(!s.catalogue().is_scanned());
    assert!(s.catalogue().skipped().is_empty());

    // It crashes again — it is the same plugin — but it was *asked* again,
    // which is what the user pressed the button for.
    s.scan_plugins();
    assert_eq!(s.catalogue().skipped().len(), 1);
}

/// Installing what a project lacks and looking for plugins is enough: it does
/// not have to be opened again.
#[test]
fn a_plugin_that_could_not_be_loaded_is_tried_again_when_a_scan_finds_it() {
    use applause_model::ids::{ProcessorId, TrackId};
    use applause_model::plugin::{PluginCommand, PluginRef, PluginSlot};
    use applause_model::track::{TrackCommand, TrackKind};
    let f = Fixture::new();
    let mut s = Session::new(Config::default());
    let track = TrackId(1);
    s.edit(TrackCommand::Add {
        id: track,
        kind: TrackKind::Audio,
        name: "a".into(),
    });
    // The fixture's worker names a bundle by the whole of what it was asked.
    let bundle = format!("clap:{}", f.dir.join("Late.clap").display());
    let plugins = [
        (bundle.as_str(), "test.Late.clap"),
        ("/no.clap", "test.gone"),
    ];
    for (n, (bundle, id)) in plugins.into_iter().enumerate() {
        s.edit(PluginCommand::Insert {
            track,
            slot: PluginSlot::Fx(n),
            id: ProcessorId(n as u64 + 1),
            plugin: PluginRef::Clap {
                bundle: bundle.into(),
                id: id.into(),
            },
        });
    }
    let failed = |s: &Session| s.missing_plugins().len();
    assert_eq!(failed(&s), 2);
    let tries = s.plugin_tries();
    s.set_plugin_scanner(f.scanner(&["Late"]));
    s.scan_plugins();
    assert_eq!(s.plugin_tries(), tries + 1, "the one that was found");
    assert_eq!(failed(&s), 2, "it is not really a plugin");
}
