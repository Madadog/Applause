//! `applause plugins` — what this machine can host, and what it could not be
//! made to say.
//!
//! The scan itself lives two crates down (`applause-scan`): plugins are loaded
//! in a **child process**, one bundle at a time, so one that segfaults costs
//! itself and not the program. That is invisible in a DAW, which is the point
//! — but it leaves two things a user occasionally needs and a GUI is a clumsy
//! place to put:
//!
//! * **why a plugin they installed is not in the picker.** The scan knows; it
//!   is written down. This prints it.
//! * **a way to try again.** A plugin that crashed is not asked again until it
//!   is upgraded, which is right nearly always and wrong when the crash was
//!   really about something else on the machine — a missing library, a dongle
//!   that was not plugged in. `--rescan` is the retry.
//!
//! It is also the honest way to *see* the mechanism work: run it twice and the
//! second is instant, unplug a plugin and it disappears, and a crashing plugin
//! prints one line instead of taking the command down.

use applause_session::{Config, Session};

use crate::{Args, Fail, Run};

pub fn run(argv: &[&str]) -> Run {
    let args = Args::parse(argv, &[])?;
    args.deny_unknown(&["rescan"])?;
    if let [extra, ..] = args.positional.as_slice() {
        return Err(Fail(format!("unexpected argument `{extra}`")));
    }

    let mut session = Session::new(Config::default());
    // The one command here that is about this machine rather than a project:
    // what it lists is what the application would offer, hidden plugins and all.
    session.adopt_machine();
    if args.switch("rescan") {
        let freed = session.rescan_plugins();
        println!("let {freed} quarantined plugin(s) out; looking again");
    }
    // Blocking on purpose: a command line has nothing else to be doing, and
    // the wait *is* the information — the second run of this command returns
    // at once, which is the cache working.
    session.scan_plugins();

    let formats = applause_session::hostable_formats();
    if formats.is_empty() {
        println!(
            "this build hosts no plugin formats — the built-ins are all there is\n\
             (build with --features clap,lv2,vst3 to look for installed plugins)"
        );
    }

    let catalogue = session.catalogue();
    for offer in catalogue.offers() {
        // Hidden plugins are listed and *marked*, not left out. This is the
        // command someone runs to find out why a plugin is not in the picker,
        // and "because you hid it" is one of the two answers it exists to give
        // — the other being the skipped list below.
        println!(
            "  {:<5} {:<40} {}{}",
            offer.format.tag(),
            offer.name,
            offer.vendor,
            if offer.ignored { "  (hidden)" } else { "" }
        );
    }
    let hidden = catalogue.ignored();
    println!(
        "{} plugin(s){}{}",
        catalogue.offers().len(),
        if hidden > 0 {
            format!(", {hidden} hidden")
        } else {
            String::new()
        },
        if formats.is_empty() {
            String::new()
        } else {
            format!(", hosting {}", formats.join(" / "))
        }
    );

    if !catalogue.skipped().is_empty() {
        println!(
            "\n{} installed plugin(s) could not be loaded — they are skipped until they \
             change on disk, or until `applause plugins --rescan`:",
            catalogue.skipped().len()
        );
        for s in catalogue.skipped() {
            println!("  {:<40} {}", s.name, s.why);
        }
    }
    Ok(())
}
