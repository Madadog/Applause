//! **A crate's test files link one shared library, not a copy of the crate
//! each.**
//!
//! Every file in a crate's `tests/` is a program of its own, and cargo links
//! each of them against the crate and everything under it: fifty-one copies of
//! the GUI, the GPU stack and the engine at 180 MB apiece, all linked again
//! after any edit to any crate below. That was 16 GB of a 22 GB build folder
//! and nine tenths of the time between an edit and its tests.
//!
//! So the five crates with the most test files each have a neighbour,
//! `<crate>-shared`: the crate and what its tests need, built once as a shared
//! library. A test file that opens with
//!
//! ```text
//! use applause_studio_shared as _;
//! ```
//!
//! is linked against that instead, in half a second, into a few megabytes.
//! Nothing else about the file changes — its name, its `--test` flag, its own
//! process. The line is the whole mechanism (rustc links a library only when
//! something names it), which is also its weakness: **a file without it still
//! builds and still passes**, statically and at full size, and nobody notices.
//! This holds every file to it.
//!
//! **And one kind of file to the opposite.** A `#[global_allocator]` in a test
//! file replaces the allocator of that program only: code inside a shared
//! library goes on allocating through the standard library's own. The tests
//! that prove the audio thread allocates nothing count with exactly such an
//! allocator, so linked this way they would count nothing and pass whatever
//! the engine did. Those files must stay statically linked, and this fails if
//! one of them ever names the shared library.
//!
//! Release builds and the programs themselves are not touched: nothing outside
//! `tests/` names a `-shared` crate, which this checks too.

use std::fs;
use std::path::{Path, PathBuf};

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

/// The crates that have a `-shared` neighbour, by folder name.
fn shared_crates() -> Vec<String> {
    let mut out = Vec::new();
    for entry in fs::read_dir(workspace_root().join("crates")).expect("crates/ exists") {
        let name = entry.unwrap().file_name().to_string_lossy().into_owned();
        if let Some(of) = name.strip_suffix("-shared") {
            out.push(of.to_string());
        }
    }
    out.sort();
    assert!(!out.is_empty(), "expected to find the -shared crates");
    out
}

/// What a test file of `krate` says to be linked against its shared library.
fn line_for(krate: &str) -> String {
    format!("use applause_{}_shared as _;", krate.replace('-', "_"))
}

/// Every `.rs` under `dir`, at any depth.
fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn every_test_file_links_the_shared_library_or_counts_allocations() {
    let root = workspace_root();
    let mut wrong = Vec::new();
    for krate in shared_crates() {
        let line = line_for(&krate);
        let tests = root.join("crates").join(&krate).join("tests");
        let mut files: Vec<PathBuf> = fs::read_dir(&tests)
            .unwrap_or_else(|e| panic!("{}: {e}", tests.display()))
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|e| e == "rs"))
            .collect();
        files.sort();
        assert!(!files.is_empty(), "{} has no test files", tests.display());

        for file in files {
            let text = fs::read_to_string(&file).unwrap();
            let shared = text.lines().any(|l| l.trim() == line);
            let counts = text.contains("#[global_allocator]");
            let name = file.strip_prefix(&root).unwrap().display().to_string();
            match (shared, counts) {
                (true, false) | (false, true) => {}
                (false, false) => wrong.push(format!(
                    "  {name}\n      is linked against a whole copy of the crate. Add, above its \
                     other `use` lines:\n      {line}"
                )),
                (true, true) => wrong.push(format!(
                    "  {name}\n      has an allocator of its own, which code in a shared library \
                     does not use:\n      it would count nothing. Take out `{line}`."
                )),
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "test files and the shared libraries (see crates/boundaries/tests/shared.rs):\n{}",
        wrong.join("\n")
    );
}

/// The shared libraries are for tests. A program or a library that named one
/// would ship needing a `.so` beside it.
#[test]
fn nothing_but_a_test_names_a_shared_library() {
    let root = workspace_root();
    let mut wrong = Vec::new();
    for entry in fs::read_dir(root.join("crates")).unwrap() {
        let dir = entry.unwrap().path();
        let mut files = Vec::new();
        for part in ["src", "examples", "benches"] {
            sources(&dir.join(part), &mut files);
        }
        for file in files {
            let text = fs::read_to_string(&file).unwrap();
            if text.lines().any(|l| {
                let l = l.trim();
                l.starts_with("use applause_") && l.contains("_shared")
            }) {
                wrong.push(format!(
                    "  {}",
                    file.strip_prefix(&root).unwrap().display()
                ));
            }
        }

        // …and only as a dev-dependency.
        let Ok(manifest) = fs::read_to_string(dir.join("Cargo.toml")) else {
            continue;
        };
        let mut section = String::new();
        for line in manifest.lines() {
            let line = line.trim();
            if line.starts_with('[') {
                section = line.to_string();
            } else if section.contains("dependencies")
                && section != "[dev-dependencies]"
                && line.starts_with("applause-")
                && line.split(' ').next().unwrap().ends_with("-shared")
            {
                wrong.push(format!(
                    "  {} names `{}` under {section}",
                    dir.join("Cargo.toml").strip_prefix(&root).unwrap().display(),
                    line.split(' ').next().unwrap()
                ));
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "a shared library is a dev-dependency, named by test files only:\n{}",
        wrong.join("\n")
    );
}

/// A shared library holds its crate and nothing of its own: the one line per
/// crate that puts it in the library.
#[test]
fn a_shared_library_is_only_its_crate() {
    let root = workspace_root();
    for krate in shared_crates() {
        let dir = root.join("crates").join(format!("{krate}-shared"));
        let manifest = fs::read_to_string(dir.join("Cargo.toml")).unwrap();
        assert!(
            manifest.contains("crate-type = [\"dylib\"]"),
            "{krate}-shared must be a `dylib` and nothing else: with an `rlib` beside it rustc \
             links the static one, and every test is back to full size"
        );
        assert!(
            manifest.contains(&format!("applause-{krate} = {{ path = \"../{krate}\" }}")),
            "{krate}-shared must depend on applause-{krate}"
        );
        let lib = fs::read_to_string(dir.join("src/lib.rs")).unwrap();
        for line in lib.lines() {
            let line = line.trim();
            assert!(
                line.is_empty() || line.starts_with("//") || line.starts_with("pub use "),
                "{krate}-shared/src/lib.rs holds re-exports only, not `{line}`"
            );
        }
    }
}
