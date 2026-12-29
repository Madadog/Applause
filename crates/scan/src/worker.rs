//! **The child** — the process that is allowed to die.
//!
//! Everything here runs on the other side of the pipe. It reads a work list of
//! [`Unit`] ids, loads them one at a time, and reports what it found in the
//! protocol [`crate::wire`] defines. It is deliberately tiny: the less this
//! does, the more certain it is that a death means "the plugin killed us"
//! rather than "the scanner has a bug".
//!
//! # Who this process is
//!
//! Not a separate program. The worker is **the host application re-executed**
//! with [`FLAG`] as its first argument, so it is by construction the same
//! build, with the same hosting features, looking at the same plugins as the
//! app that asked. A separate helper binary would have to be found, installed,
//! kept in step and feature-matched; `current_exe()` is none of those problems.
//!
//! The cost is one line in every frontend's `main` — the *first* line, before
//! any window, device or logger exists:
//!
//! ```no_run
//! applause_scan::worker::run_if_worker(); // may not return
//! // … open the DAW …
//! ```
//!
//! and an app that forgets it does not silently scan in a window-opening
//! child — the handshake catches it (see [`crate::Scanner`]).

use std::io::{BufRead, Write};

use applause_hosts::PluginDesc;

use crate::unit::Unit;
use crate::wire::{Finding, Record, PROTOCOL};

/// The argument that turns this program into a scan worker. Checked as
/// `argv[1]` exactly, so it cannot be reached by a file that happens to be
/// named after it.
pub const FLAG: &str = "--applause-scan-worker";

/// Set in the child's environment. Its job is to stop the recursion: a worker
/// never scans out-of-process, so a build whose `main` forgot [`run_if_worker`]
/// cannot fork-bomb the machine by re-executing itself forever.
pub const CHILD_ENV: &str = "APPLAUSE_SCAN_CHILD";

/// Be the worker, if this process was started as one — then exit.
///
/// Call it as the first statement of `main`, before any window, audio device
/// or logger exists: a worker must be able to say hello in milliseconds, and
/// anything set up before this point is set up in every scan.
pub fn run_if_worker() {
    if std::env::args().nth(1).as_deref() != Some(FLAG) {
        return;
    }
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    run(stdin.lock(), &mut stdout);
    // Rather than returning: the caller's `main` must not resume and open a
    // DAW. And without the plugins' destructors, which can hang or crash.
    applause_hosts::leave(0);
}

/// The worker loop, over any pipe. Split from [`run_if_worker`] so the
/// protocol can be exercised without spawning anything.
///
/// Reads the whole work list first and only then starts loading: the parent
/// writes the list and closes its end, so nothing is waiting on us, and a
/// child that read lazily could deadlock a parent that is trying to write.
pub fn run(input: impl BufRead, out: &mut impl Write) {
    say(out, Record::Hello { v: PROTOCOL });

    let mut units: Vec<Unit> = input
        .lines()
        .map_while(Result::ok)
        .filter_map(|l| Unit::from_id(l.trim()))
        .collect();
    // Not even begun: with nowhere to open it, nothing is learned about an
    // editor, and the parent writes nothing down.
    let is_editor = |u: &Unit| matches!(u, Unit::Editor(_));
    if units.iter().any(is_editor) && !can_try_editors() {
        units.retain(|u| !is_editor(u));
    }

    for unit in units {
        let id = unit.id();
        // Announced *before* the load, and flushed. This line is the only
        // reason the parent can name the plugin that killed us.
        say(out, Record::Begin { unit: id.clone() });

        for desc in probe(&unit) {
            say(
                out,
                Record::Found {
                    unit: id.clone(),
                    found: Finding::of(&desc),
                },
            );
        }
        say(out, Record::Done { unit: id });
    }
}

/// One line, flushed. Unflushed output is output that a segfault erases.
fn say(out: &mut impl Write, r: Record) {
    let _ = writeln!(out, "{}", r.line());
    let _ = out.flush();
}

#[cfg(any(feature = "clap", feature = "lv2", feature = "vst3"))]
use applause_hosts::trial::can_try_editors;
#[cfg(not(any(feature = "clap", feature = "lv2", feature = "vst3")))]
fn can_try_editors() -> bool {
    false
}

/// Load one unit. Third-party code runs here and nowhere else in this crate.
///
/// A *panic* is caught and reported as "found nothing", which is what it
/// means: the load failed in a way Rust could see. The interesting failures —
/// `abort`, a segfault, a hang — are not catchable by anybody, which is the
/// reason this function is in a process of its own, but for when there is none
/// to be had.
pub(crate) fn probe(unit: &Unit) -> Vec<PluginDesc> {
    let found = std::panic::catch_unwind(|| match unit {
        #[cfg(feature = "clap")]
        Unit::Clap(path) => applause_hosts::clap_host::scan_clap_bundle(path),
        #[cfg(feature = "vst3")]
        Unit::Vst3(path) => applause_hosts::vst3_host::scan_vst3_bundle(path),
        #[cfg(feature = "lv2")]
        Unit::Lv2 => applause_hosts::lv2_host::scan_lv2(),
        #[cfg(any(feature = "clap", feature = "lv2", feature = "vst3"))]
        Unit::Editor(plugin) => {
            if let Err(why) = applause_hosts::trial::try_editor(plugin) {
                eprintln!("trying an editor: {why}");
            }
            Vec::new()
        }
        #[allow(unreachable_patterns)] // every arm is a feature away
        _ => Vec::new(),
    });
    found.unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The worker's whole contract, without a process: it greets first, it
    /// brackets every unit it was given, and it does it in order.
    #[test]
    fn the_worker_greets_and_brackets_every_unit_it_is_given() {
        let work = "clap:/nowhere/a.clap\nvst3:/nowhere/b.vst3\n";
        let mut out = Vec::new();
        run(work.as_bytes(), &mut out);

        let records: Vec<Record> = String::from_utf8(out)
            .expect("utf8")
            .lines()
            .filter_map(Record::parse)
            .collect();

        assert_eq!(records.first(), Some(&Record::Hello { v: PROTOCOL }));
        // Paths that do not exist find nothing, which is exactly what a
        // Begin/Done pair with nothing between them says.
        assert_eq!(
            records[1..],
            [
                Record::Begin {
                    unit: "clap:/nowhere/a.clap".into()
                },
                Record::Done {
                    unit: "clap:/nowhere/a.clap".into()
                },
                Record::Begin {
                    unit: "vst3:/nowhere/b.vst3".into()
                },
                Record::Done {
                    unit: "vst3:/nowhere/b.vst3".into()
                },
            ]
        );
    }

    #[test]
    fn nonsense_in_the_work_list_is_not_work() {
        // The parent writes this list, so a bad line is our own bug — but a
        // worker that tried to *interpret* one would be a worker that could
        // scan something nobody asked it to.
        let mut out = Vec::new();
        run("\nnot-a-unit\nladspa:/x\n".as_bytes(), &mut out);
        let records: Vec<Record> = String::from_utf8(out)
            .expect("utf8")
            .lines()
            .filter_map(Record::parse)
            .collect();
        assert_eq!(records, [Record::Hello { v: PROTOCOL }]);
    }
}
