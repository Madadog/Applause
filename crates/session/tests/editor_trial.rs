//! **An editor that would end the program is opened somewhere else first.**
//!
//! The worker is a shell script that dies when it is asked about a plugin whose
//! name says to, and writes down whatever it was asked, for the reasons
//! `plugin_scan.rs` gives. What a real editor does in a real worker is
//! `studio`'s business: `studio --applause-scan-worker`, on a display.

use applause_session_shared as _;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use applause_model::plugin::{PluginCommand, PluginSlot};
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::{ProcessorId, TrackId};
use applause_plugin::PluginRef;
use applause_scan::Worker;
use applause_session::{Config, Scanner, Session, Trial};

const WORKER: &str = r#"
say() { env printf '%s\n' "$1"; }
say '@applause-scan@ {"r":"hello","v":1}'
[ -e "$1/no-display" ] && exit 0
while IFS= read -r unit; do
  echo "$unit" >> "$1/asked"
  quoted=$(env printf '%s' "$unit" | sed 's/"/\\"/g')
  say "@applause-scan@ {\"r\":\"begin\",\"unit\":\"$quoted\"}"
  case "$unit" in *crash*) kill -FPE $$ ;; esac
  say "@applause-scan@ {\"r\":\"done\",\"unit\":\"$quoted\"}"
done
"#;

struct Machine {
    dir: tempfile::TempDir,
}

impl Machine {
    fn new() -> Machine {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("worker.sh"), WORKER).unwrap();
        Machine { dir }
    }

    fn at(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// A session as it is when the program starts, with `bundle` on a track.
    fn start(&self, bundle: &Path) -> Session {
        let mut s = Session::new(Config::default());
        s.set_plugin_scanner(
            Scanner::new()
                .cache_at(self.at("plugins.json"))
                .with_worker(Some(Worker {
                    program: "sh".into(),
                    args: vec![self.at("worker.sh").into(), self.dir.path().into()],
                }))
                .patience(Duration::from_secs(5), Duration::from_secs(5)),
        );
        let plugin = PluginRef::Clap {
            bundle: bundle.into(),
            id: "the.plugin".into(),
        };
        let track = TrackId(1);
        s.edit(TrackCommand::Add {
            id: track,
            kind: TrackKind::Audio,
            name: "A".into(),
        });
        s.edit(PluginCommand::Insert {
            track,
            slot: PluginSlot::Fx(0),
            id: ONE,
            plugin,
        });
        s
    }

    fn times_asked(&self) -> usize {
        std::fs::read_to_string(self.at("asked")).map_or(0, |t| t.lines().count())
    }
}

const ONE: ProcessorId = ProcessorId(1_000);

/// As a frontend waits for it: a frame at a time.
fn settled(s: &mut Session) -> Trial {
    let by = Instant::now() + Duration::from_secs(20);
    loop {
        match s.try_plugin_editor(ONE) {
            Trial::Running => assert!(Instant::now() < by, "it never came back"),
            said => return said,
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn an_editor_that_kills_the_process_it_is_tried_in_is_refused_and_remembered() {
    let m = Machine::new();
    let bundle = m.at("crash.clap");
    std::fs::write(&bundle, "one").unwrap();

    let mut s = m.start(&bundle);
    s.try_editors_out();
    let Trial::Refused(why) = settled(&mut s) else {
        panic!("it was let through");
    };
    assert!(why.contains("signal 8"), "{why}");
    settled(&mut s);
    assert_eq!(m.times_asked(), 1);

    // The next start of the program knows without trying it.
    let mut s = m.start(&bundle);
    s.try_editors_out();
    assert!(matches!(settled(&mut s), Trial::Refused(_)));
    assert_eq!(m.times_asked(), 1);

    // Asking to have everything looked at again counts for editors too...
    assert_eq!(s.rescan_plugins(), 1);
    assert!(matches!(settled(&mut s), Trial::Refused(_)));
    assert_eq!(m.times_asked(), 2);

    // ...and a new version of it is another plugin.
    std::fs::write(&bundle, "a newer one").unwrap();
    let mut s = m.start(&bundle);
    s.try_editors_out();
    settled(&mut s);
    assert_eq!(m.times_asked(), 3);
}

#[test]
fn an_editor_that_lives_is_opened_and_is_not_tried_again() {
    let m = Machine::new();
    let bundle = m.at("fine.clap");
    std::fs::write(&bundle, "one").unwrap();
    for _ in 0..2 {
        let mut s = m.start(&bundle);
        s.try_editors_out();
        assert_eq!(settled(&mut s), Trial::Fine);
    }
    assert_eq!(m.times_asked(), 1);
}

#[test]
fn nothing_is_learned_where_there_is_no_display_to_try_it_on() {
    let m = Machine::new();
    let bundle = m.at("crash.clap");
    std::fs::write(&bundle, "one").unwrap();
    std::fs::write(m.at("no-display"), "").unwrap();
    let mut s = m.start(&bundle);
    s.try_editors_out();
    assert_eq!(settled(&mut s), Trial::Fine, "there is no window either");

    std::fs::remove_file(m.at("no-display")).unwrap();
    let mut s = m.start(&bundle);
    s.try_editors_out();
    assert!(matches!(settled(&mut s), Trial::Refused(_)));
}

#[test]
fn a_session_that_was_not_told_to_starts_no_process() {
    let m = Machine::new();
    let bundle = m.at("crash.clap");
    std::fs::write(&bundle, "one").unwrap();
    let mut s = m.start(&bundle);
    assert_eq!(s.try_plugin_editor(ONE), Trial::Fine);
    assert_eq!(s.try_plugin_editor(ProcessorId(9)), Trial::Fine);
    assert_eq!(m.times_asked(), 0);
}
