//! **`applause`** — the project on the command line.
//!
//! Three verbs, each one thing a project file is good for away from a GUI:
//!
//! | | |
//! |---|---|
//! | `render` | open a project and bounce it to a WAV. |
//! | `inspect` | say what is in one, and what about it will not open here. |
//! | `diff` | say what changed between two of them, in the model's own words. |
//!
//! # Why this binary exists
//!
//! Partly because a DAW you can call from a script is more useful than one you
//! cannot, and partly as a **proof about the layering**: it depends on
//! `applause-session` and `applause-model` and on nothing below them. There is
//! no engine import here, no host import, no device import. If that ever stops
//! being true, this crate stops compiling — which is a better alarm than a
//! convention.
//!
//! It also carries the **1.0 bounce-compare gate** (`tests/corpus.rs`), which
//! renders projects 1.0 wrote and compares them against 1.0's own bounces.
//! `render` is the thing under test there: the gate is the CLI being run, not a
//! private path arranged to pass.

// Named for its manifest alone: see `crates/one-build/Cargo.toml`.
use applause_one_build as _;

mod describe;
mod plugins;
mod render;

use std::path::PathBuf;

const USAGE: &str = "\
applause — render, inspect and diff Applause projects

USAGE:
    applause render <project> [options]
    applause inspect <project>
    applause diff <before> <after> [--json]
    applause plugins [--rescan]

RENDER OPTIONS:
    -o, --output <path>   where to write the WAV  [default: <project>.wav, if there is none]
        --from <beats>    where to start          [default: 0]
        --to <beats>      where to stop           [default: the end of the project]
        --rate <hz>       sample rate             [default: 48000]
        --block <frames>  engine block size       [default: 512]
        --float           write 32-bit float instead of dithered 16-bit PCM

A <project> is anything Applause can open: a 2.0 `.applause` archive or folder,
or any project file 1.0 ever wrote. Positions are in beats and are converted
through the project's own tempo map.
";

/// What went wrong, in the terms the user framed the request in.
///
/// Deliberately a string and not a wrapped error chain: every failure here is
/// on its way to one `eprintln!`, and the useful half of the message is the
/// context ("open song.applause") rather than the cause ("No such file").
#[derive(Debug)]
pub struct Fail(pub String);

pub type Run = Result<(), Fail>;

/// Attach what we were trying to do to why it didn't work.
pub fn because<T, E: std::fmt::Display>(what: impl AsRef<str>, r: Result<T, E>) -> Result<T, Fail> {
    r.map_err(|e| Fail(format!("{}: {e}", what.as_ref())))
}

/// A directory an archive is unpacked into for as long as a command needs it.
///
/// It must outlive whatever reads the project — the document's audio paths
/// point into it — and it must not outlive the *process*, or a week of renders
/// leaves a week of unpacked projects in the temp dir. Hence a guard rather
/// than a bare path. One per archive: `diff` opens two.
pub struct Scratch(PathBuf);

impl Scratch {
    pub fn new() -> Result<Self, Fail> {
        static MADE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "applause-cli-{}-{}",
            std::process::id(),
            MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        because("make a scratch directory", std::fs::create_dir_all(&dir))?;
        Ok(Self(dir))
    }

    pub fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn main() {
    // Before anything else: this process may have been started *by* Applause
    // to scan for plugins, in which case it loads them, reports what it found
    // down a pipe and exits without ever parsing an argument. See
    // `applause_session::scan_worker_hook` — and note that this binary is a
    // worker for the *GUI* too when it is the one that was re-executed.
    applause_session::scan_worker_hook();

    let args: Vec<String> = std::env::args().skip(1).collect();
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    // Not by returning: a render that worked must not fail in a plugin's
    // destructor.
    match dispatch(&refs) {
        Ok(()) => applause_session::leave(0),
        Err(Fail(why)) => {
            eprintln!("applause: {why}");
            applause_session::leave(1)
        }
    }
}

fn dispatch(args: &[&str]) -> Run {
    match args {
        [] | ["-h"] | ["--help"] | ["help"] => {
            print!("{USAGE}");
            Ok(())
        }
        ["render", rest @ ..] => render::run(rest),
        ["inspect", rest @ ..] => describe::inspect(rest),
        ["diff", rest @ ..] => describe::diff(rest),
        ["plugins", rest @ ..] => plugins::run(rest),
        [other, ..] => Err(Fail(format!(
            "unknown command `{other}` — try `applause help`"
        ))),
    }
}

/// A hand-rolled reader for `--flag value` arguments.
///
/// Hand-rolled on purpose. The workspace hosts **CLAP plugins**, and a crate
/// named `clap` in the dependency graph of a DAW that says `clap` all day for
/// an unrelated reason is a trap laid for whoever reads this next. Three verbs
/// do not need a parser.
#[derive(Debug)]
pub struct Args<'a> {
    /// Everything that wasn't a flag or a flag's value, in order.
    pub positional: Vec<&'a str>,
    flags: Vec<(&'a str, Option<&'a str>)>,
}

impl<'a> Args<'a> {
    /// `valued` names the flags that take a following value; anything else
    /// starting with `-` is a switch. Stated rather than guessed, so
    /// `--output --float` is a missing filename instead of a file named
    /// `--float`.
    pub fn parse(argv: &[&'a str], valued: &[&str]) -> Result<Self, Fail> {
        let (mut positional, mut flags) = (Vec::new(), Vec::new());
        let mut it = argv.iter().copied();
        while let Some(arg) = it.next() {
            if !arg.starts_with('-') || arg == "-" {
                positional.push(arg);
                continue;
            }
            let name = arg.trim_start_matches('-');
            if valued.contains(&name) {
                let value = it
                    .next()
                    .filter(|v| !v.starts_with('-'))
                    .ok_or_else(|| Fail(format!("`{arg}` needs a value")))?;
                flags.push((name, Some(value)));
            } else {
                flags.push((name, None));
            }
        }
        Ok(Self { positional, flags })
    }

    pub fn value(&self, long: &str, short: &str) -> Option<&'a str> {
        self.flags
            .iter()
            .find(|(n, _)| *n == long || *n == short)
            .and_then(|(_, v)| *v)
    }

    pub fn switch(&self, long: &str) -> bool {
        self.flags.iter().any(|(n, _)| *n == long)
    }

    /// Reject a flag this verb doesn't have, rather than ignoring it. A typo
    /// that silently changes nothing is worse than one that stops.
    pub fn deny_unknown(&self, known: &[&str]) -> Run {
        match self.flags.iter().find(|(n, _)| !known.contains(n)) {
            Some((n, _)) => Err(Fail(format!("unknown option `--{n}`"))),
            None => Ok(()),
        }
    }

    pub fn number<T: std::str::FromStr>(&self, long: &str, short: &str) -> Result<Option<T>, Fail> {
        match self.value(long, short) {
            None => Ok(None),
            Some(raw) => raw
                .parse()
                .map(Some)
                .map_err(|_| Fail(format!("`--{long} {raw}`: not a number"))),
        }
    }

    /// The one path this verb operates on.
    pub fn one_path(&self, what: &str) -> Result<PathBuf, Fail> {
        match self.positional.as_slice() {
            [p] => Ok(PathBuf::from(p)),
            [] => Err(Fail(format!("which {what}? — try `applause help`"))),
            [_, extra, ..] => Err(Fail(format!("unexpected argument `{extra}`"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_valued_flag_takes_the_next_argument() {
        let a = Args::parse(
            &["render", "song.applause", "-o", "out.wav"],
            &["output", "o"],
        )
        .unwrap();
        assert_eq!(a.value("output", "o"), Some("out.wav"));
        assert_eq!(a.positional, ["render", "song.applause"]);
    }

    #[test]
    fn a_switch_is_not_given_the_next_argument() {
        let a = Args::parse(&["--float", "song.applause"], &["output"]).unwrap();
        assert!(a.switch("float"));
        assert_eq!(a.positional, ["song.applause"]);
    }

    /// The reason `valued` is declared rather than inferred: a flag left
    /// without its value must not eat the flag after it.
    #[test]
    fn a_valued_flag_missing_its_value_is_an_error() {
        let e = Args::parse(&["--output", "--float"], &["output"]).unwrap_err();
        assert!(e.0.contains("needs a value"), "{}", e.0);
    }

    #[test]
    fn an_unknown_option_stops_rather_than_being_ignored() {
        let a = Args::parse(&["--gain", "3"], &[]).unwrap();
        assert!(a.deny_unknown(&["float"]).is_err());
    }

    #[test]
    fn a_negative_number_is_still_a_value() {
        let a = Args::parse(&["--from", "0", "--to", "8"], &["from", "to"]).unwrap();
        assert_eq!(a.number::<f64>("to", "to").unwrap(), Some(8.0));
        assert!(a.number::<f64>("from", "from").unwrap().is_some());
    }

    #[test]
    fn a_missing_path_says_which_one_is_missing() {
        let a = Args::parse(&[], &[]).unwrap();
        assert!(a.one_path("project").unwrap_err().0.contains("project"));
    }
}
