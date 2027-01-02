//! **Only a program's `main` knows what machine it is on.**
//!
//! Everything below `main` — the session, the edit layer, the app's own
//! `App::new` — is also what the tests run, and a test must come out the same
//! on a laptop, in a container and beside a second copy of itself. Each of
//! these was false once, and none of them was visible from the machine it was
//! written on:
//!
//! * every `Session` read the user's hidden-plugin list and wrote its takes
//!   into `~/.cache/applause` — sixteen megabytes per run of the GUI's tests,
//!   for months;
//! * the Preferences window worked out where the settings file was, so its
//!   snapshot had one developer's home directory in it;
//! * every archive was unpacked into `<tmp>/applause-open`, by every window
//!   and every test at once, and a project's audio is read from where it was
//!   unpacked for as long as it is open;
//! * test folders had one name each for everybody (`<tmp>/applause-session-…`),
//!   so two checkouts running the suite deleted each other's files.
//!
//! The fixes are in the code. These are the three rules that keep them there,
//! checked by reading the sources — which is crude, and is enough: each rule
//! is about *where a name appears*, not about what the code does with it.
//!
//! 1. **Asking the environment is done in a short list of files**, each with
//!    its reason. A new `env::var` anywhere else fails until somebody decides
//!    whether a test can reach it.
//! 2. **This machine's folders are named in one function each**: the session's
//!    in `Session::adopt_machine`, the app's in `App::adopt_machine` and
//!    `App::enable_autosave`. Nothing else in those files may mention them.
//! 3. **Nothing in the temp directory has a name everyone shares.** A fixed
//!    string joined straight onto `temp_dir()` is a folder two processes will
//!    both use.

use std::fs;
use std::path::{Path, PathBuf};

fn workspace_root() -> PathBuf {
    // CARGO_MANIFEST_DIR is <root>/crates/boundaries
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

/// One source file: where it is, and its text.
struct Source {
    /// Relative to the workspace root, with `/` — `crates/session/src/session.rs`.
    path: String,
    text: String,
}

impl Source {
    /// Whether the whole file is test code.
    fn is_a_test(&self) -> bool {
        ["/tests/", "/examples/", "/benches/"]
            .iter()
            .any(|dir| self.path.contains(dir))
            || self.path.ends_with("/tests.rs") // `#[cfg(test)] mod tests;`
    }

    /// The lines a shipped program runs: everything above the file's test
    /// module, comments left out. `(line number, text)`.
    fn program(&self) -> Vec<(usize, &str)> {
        if self.is_a_test() {
            return Vec::new();
        }
        self.text
            .lines()
            .enumerate()
            .take_while(|(_, l)| !l.starts_with("#[cfg(test)]") && !l.starts_with("#[cfg(all(test"))
            .filter(|(_, l)| !l.trim_start().starts_with("//"))
            .map(|(i, l)| (i + 1, l))
            .collect()
    }
}

/// Every `.rs` file under `crates/`.
fn sources() -> Vec<Source> {
    fn walk(dir: &Path, root: &Path, out: &mut Vec<Source>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, root, out);
            } else if path.extension().is_some_and(|x| x == "rs") {
                let rel = path.strip_prefix(root).expect("under the root");
                out.push(Source {
                    path: rel.to_string_lossy().replace('\\', "/"),
                    text: fs::read_to_string(&path).expect("readable source"),
                });
            }
        }
    }
    let root = workspace_root();
    let mut out = Vec::new();
    walk(&root.join("crates"), &root, &mut out);
    assert!(out.len() > 50, "found only {} sources", out.len());
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

// --- 1 -----------------------------------------------------------------------

/// The ways of asking. `env::args`, `current_exe` and `temp_dir` are not here:
/// the first two say nothing about the machine, and the third has rule 3.
const ASKING: &[&str] = &[
    "env::var(",
    "env::var_os(",
    "env::vars(",
    "env::set_var(",
    "env::remove_var(",
    "env::home_dir(",
];

/// The program code that asks the environment anything, and what for.
///
/// Before adding a line: can a test reach the code? If it can, the answer
/// should be handed in by whoever *is* allowed to ask (see rule 2) rather than
/// asked for again here.
const ASKERS: &[(&str, &str)] = &[
    // --- where plugins are installed: a fact about the machine by definition
    (
        "crates/hosts/src/search_path.rs",
        "the variables inside LV2_PATH / CLAP_PATH",
    ),
    ("crates/hosts/src/lv2_host.rs", "LV2_PATH"),
    ("crates/hosts/src/vst3_host.rs", "HOME, for ~/.vst3"),
    (
        "crates/hosts/src/soundfonts.rs",
        "HOME and the XDG data folders, where .sf2 banks are installed",
    ),
    // --- the scanner's worker and its cache
    (
        "crates/scan/src/lib.rs",
        "APPLAUSE_SCAN_WORKER, and whether this process is a worker",
    ),
    ("crates/scan/src/cache.rs", "where the scan cache is (XDG)"),
    (
        "crates/scan/src/ignore.rs",
        "where the hidden-plugin list is (XDG)",
    ),
    // --- the audio backend
    ("crates/io/src/lib.rs", "APPLAUSE_FORCE_ALSA"),
    // --- this machine's folders, each defined once and called under rule 2
    (
        "crates/session/src/sources.rs",
        "the cache: takes, unpacked archives",
    ),
    (
        "crates/session/src/banks.rs",
        "where recordings out of SoundFonts are unpacked (XDG)",
    ),
    ("crates/studio/src/settings.rs", "the settings file"),
    ("crates/studio/src/presets.rs", "the preset library"),
    ("crates/studio/src/autosave.rs", "the autosave folder"),
    // --- the GUI binary and what only it calls
    (
        "crates/studio/src/desktop.rs",
        "the QA sandbox, which points the XDG variables at a folder of its own",
    ),
    (
        "crates/studio/src/backend.rs",
        "Wayland or X11, decided before the window exists",
    ),
    (
        "crates/studio/src/app.rs",
        "HOME, to write the settings path as ~/…, and the country, for its paper (App::adopt_machine)",
    ),
    (
        "crates/studio/src/files.rs",
        "HOME, where the file browser starts when there is no project",
    ),
];

#[test]
fn the_environment_is_asked_only_where_the_list_says() {
    let mut strangers = Vec::new();
    let mut asked = Vec::new();
    for source in sources() {
        let hits: Vec<usize> = source
            .program()
            .iter()
            .filter(|(_, l)| ASKING.iter().any(|a| l.contains(a)))
            .map(|(n, _)| *n)
            .collect();
        if hits.is_empty() {
            continue;
        }
        if ASKERS.iter().any(|(path, _)| *path == source.path) {
            asked.push(source.path.clone());
        } else {
            strangers.push(format!("    {}: line {:?}", source.path, hits));
        }
    }
    assert!(
        strangers.is_empty(),
        "program code asks the environment something, outside the files listed for it:\n{}\n  \
         If a test can reach that code, it now depends on the machine it runs on: take the \
         answer as an argument and let a binary's `main` do the asking. If only a binary can \
         reach it, add the file to ASKERS in {} with what it asks.",
        strangers.join("\n"),
        file!()
    );

    // And the list is the truth, not a history of it.
    let idle: Vec<&str> = ASKERS
        .iter()
        .map(|(path, _)| *path)
        .filter(|path| !asked.iter().any(|a| a == path))
        .collect();
    assert!(
        idle.is_empty(),
        "these files are listed as asking the environment and no longer do — take them off \
         ASKERS: {idle:?}"
    );
}

// --- 2 -----------------------------------------------------------------------

/// A file, the calls that name this machine's folders, and the functions they
/// are allowed in.
struct Places {
    file: &'static str,
    names: &'static [&'static str],
    only_in: &'static [&'static str],
}

const PLACES: &[Places] = &[
    Places {
        file: "crates/session/src/session.rs",
        names: &[
            "takes_dir()",
            "cache_dir()",
            "unpack_dir()",
            "banks::folder()",
            "default_path()",
        ],
        only_in: &["pub fn adopt_machine("],
    },
    // What a render takes up of this machine, and the application with the rest.
    Places {
        file: "crates/session/src/session/apart.rs",
        names: &["default_path()"],
        only_in: &["pub fn adopt_apart("],
    },
    Places {
        file: "crates/studio/src/app.rs",
        names: &[
            "settings::path()",
            "presets::root()",
            "autosave::root()",
            "unpack_dir()",
            "takes_dir()",
            "cache_dir()",
        ],
        only_in: &["pub fn adopt_machine(", "pub fn enable_autosave("],
    },
    // The edit layer is handed a folder (`Driver::set_work_dir`) and makes up
    // a temp one of its own otherwise; it names none of the machine's.
    Places {
        file: "crates/edit/src/drive.rs",
        names: &[
            "takes_dir()",
            "cache_dir()",
            "unpack_dir()",
            "default_path()",
        ],
        only_in: &[],
    },
];

/// The line numbers of each function in `only_in`: from its `fn` line to the
/// line that closes it (the next one indented exactly as far, starting `}`).
fn bodies(lines: &[(usize, &str)], only_in: &[&str], file: &str) -> Vec<(usize, usize)> {
    only_in
        .iter()
        .map(|signature| {
            let (at, (start, open)) = lines
                .iter()
                .enumerate()
                .find(|(_, (_, l))| l.contains(signature))
                .unwrap_or_else(|| panic!("{file} has no `{signature}…` any more"));
            let indent = open.len() - open.trim_start().len();
            let close = format!("{}}}", " ".repeat(indent));
            let end = lines[at..]
                .iter()
                .find(|(_, l)| *l == close)
                .map(|(n, _)| *n)
                .unwrap_or_else(|| panic!("{file}: `{signature}…` never closes"));
            (*start, end)
        })
        .collect()
}

#[test]
fn this_machines_folders_are_named_in_one_function_each() {
    let sources = sources();
    let mut report = Vec::new();
    for places in PLACES {
        let source = sources
            .iter()
            .find(|s| s.path == places.file)
            .unwrap_or_else(|| panic!("{} is gone — update PLACES", places.file));
        let lines = source.program();
        let allowed = bodies(&lines, places.only_in, places.file);
        for (n, line) in &lines {
            let Some(name) = places.names.iter().find(|name| line.contains(*name)) else {
                continue;
            };
            if !allowed.iter().any(|(from, to)| (from..=to).contains(&n)) {
                report.push(format!("    {}:{n}: {name}", places.file));
            }
        }
    }
    assert!(
        report.is_empty(),
        "a folder of this machine's is named outside the one function that may name it:\n{}\n  \
         Whatever runs that line is now reading or writing the developer's own files — and so \
         is every test that gets there. `Session::new` and `App::new` keep to themselves; a \
         binary's `main` opts in with `adopt_machine`. Put the call there, or pass the folder in.",
        report.join("\n")
    );
}

// --- 3 -----------------------------------------------------------------------

/// `temp_dir()` with a string literal joined straight on, whitespace aside.
/// Returns the literal.
fn shared_temp_name(text: &str) -> Option<&str> {
    let mut rest = text;
    while let Some(at) = rest.find("temp_dir()") {
        rest = &rest[at + "temp_dir()".len()..];
        let after = rest.trim_start();
        let Some(arg) = after.strip_prefix(".join(") else {
            continue;
        };
        let arg = arg.trim_start();
        if let Some(literal) = arg.strip_prefix('"') {
            if let Some(end) = literal.find('"') {
                // `.join("x")` exactly: a literal that is the whole argument.
                if literal[end + 1..].trim_start().starts_with(')') {
                    return Some(&literal[..end]);
                }
            }
        }
    }
    None
}

#[test]
fn nothing_in_the_temp_directory_has_a_name_everyone_shares() {
    // The rule reads itself correctly first.
    assert_eq!(
        shared_temp_name("std::env::temp_dir()\n    .join(\"applause-open\")"),
        Some("applause-open")
    );
    assert_eq!(
        shared_temp_name("temp_dir().join(format!(\"applause-{}\", id))"),
        None
    );

    let this_file = file!().replace('\\', "/");
    let shared: Vec<String> = sources()
        .iter()
        // Tests too: they are who collided.
        .filter(|s| !this_file.ends_with(&s.path))
        .filter_map(|s| shared_temp_name(&s.text).map(|name| format!("    {}: {name:?}", s.path)))
        .collect();
    assert!(
        shared.is_empty(),
        "a fixed name in the temp directory, which every process that runs this code will \
         share:\n{}\n  Two test runs at once (two checkouts, two people on one machine) then \
         read and delete each other's files. In a test use `tempfile` — see `scratch` in \
         crates/session/tests/session.rs; in a program put the process id and a count in the name.",
        shared.join("\n")
    );
}
