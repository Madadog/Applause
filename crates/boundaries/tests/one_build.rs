//! **One build, not two.**
//!
//! Cargo compiles a dependency once per *set of features it is asked for*, and
//! which features it is asked for depends on the command: `cargo build` leaves
//! out what only the tests need, `-p applause-studio` leaves out what only the
//! tracker needs. When two commands disagree about a crate low in the graph —
//! one feature of `serde_core`, two of `rustix` — every crate above it is
//! compiled again for each, silently, and the build folder holds both.
//!
//! That happened here three times before anybody looked: going from `cargo
//! build` to `cargo test` recompiled about 130 crates, going from `--workspace`
//! to `-p applause-studio` recompiled winit and everything on it, and `-p` any
//! other crate recompiled most of what is under that crate (thirty crates and
//! six minutes for `-p applause-dsp`, with a second copy of each on disk). Each
//! is a line to fix — on `serde` and `x11rb` in the workspace manifest, and in
//! `crates/one-build/Cargo.toml`, which every member depends on for no other
//! reason — and each is one new dependency away from coming back.
//!
//! So the commands people actually type are held to one rule: **whatever the
//! smaller command builds, the larger one builds the same way.**
//!
//! ```text
//!   build -p applause-studio   ⊆   build --workspace
//!            ⊆                               ⊆
//!   test  -p applause-studio   ⊆   test  --workspace
//!
//!   build -p <any member>,  test -p <any member>   ⊆   test --workspace
//! ```
//!
//! Unlike `layering.rs` this cannot be read off the manifests: features are
//! resolved, not written down. It asks cargo (`cargo tree --offline`), which
//! takes a few hundred milliseconds and no build lock. If cargo cannot answer —
//! no registry cache, no `cargo` at all — the test says so and passes: it is a
//! check on the dependency graph, not on the machine.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

/// A crate at a version, and every feature set it is built with in one graph
/// (a crate used both by a build script and by the program can have two).
type Graph = BTreeMap<(String, String), BTreeSet<String>>;

fn workspace_root() -> PathBuf {
    // CARGO_MANIFEST_DIR is <root>/crates/boundaries
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn cargo() -> Command {
    // Cargo sets `CARGO` for the tests it runs; the fallback is for a harness
    // that does not.
    let mut c = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    c.current_dir(workspace_root());
    c
}

/// `cargo tree`'s output, or why there is none.
fn tree(args: &[&str]) -> Result<String, String> {
    let out = cargo()
        .args(["tree", "--offline", "--prefix", "none"])
        .args(args)
        .output()
        .map_err(|e| format!("could not run cargo: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The graph one command resolves: `scope` picks the packages, `tests` adds
/// what only their tests need.
fn graph(scope: &[&str], tests: bool) -> Result<Graph, String> {
    let edges = if tests {
        "normal,build,dev"
    } else {
        "normal,build"
    };
    let mut args = scope.to_vec();
    args.extend(["-e", edges, "-f", "{p} [{f}]"]);
    let text = tree(&args)?;

    let mut graph = Graph::new();
    for line in text.lines() {
        // `name v1.2.3 (proc-macro) (/a/path) [feat,feat] (*)`
        let line = line.trim().trim_end_matches(" (*)");
        let mut words = line.split(' ');
        let (Some(name), Some(version)) = (words.next(), words.next()) else {
            continue;
        };
        let Some(version) = version.strip_prefix('v') else {
            continue;
        };
        let Some(features) = line.rsplit_once('[').and_then(|(_, f)| f.strip_suffix(']')) else {
            continue;
        };
        graph
            .entry((name.to_string(), version.to_string()))
            .or_default()
            .insert(features.to_string());
    }
    if graph.is_empty() {
        return Err("cargo tree printed nothing this test can read".into());
    }
    Ok(graph)
}

/// Every way `small` builds a crate that `large` builds differently.
fn rebuilt(small: &Graph, large: &Graph) -> Vec<String> {
    let mut out = Vec::new();
    for (krate, wanted) in small {
        let Some(built) = large.get(krate) else {
            continue;
        };
        for features in wanted.difference(built) {
            let other: Vec<&str> = built.iter().map(String::as_str).collect();
            out.push(format!(
                "    {} {}\n        here:  [{features}]\n        there: [{}]",
                krate.0,
                krate.1,
                other.join("] or [")
            ));
        }
    }
    out
}

const STUDIO: &[&str] = &["-p", "applause-studio"];
const WORKSPACE: &[&str] = &["--workspace"];

#[test]
fn the_usual_commands_share_one_build_of_every_dependency() {
    let graphs = (|| {
        Ok::<_, String>([
            ("build -p applause-studio", graph(STUDIO, false)?),
            ("test -p applause-studio", graph(STUDIO, true)?),
            ("build --workspace", graph(WORKSPACE, false)?),
            ("test --workspace", graph(WORKSPACE, true)?),
        ])
    })();
    let graphs = match graphs {
        Ok(g) => g,
        Err(why) => {
            eprintln!("skipped — cargo could not describe the dependency graph: {why}");
            return;
        }
    };
    let [studio_build, studio_test, all_build, all_test] = &graphs;

    let mut report = String::new();
    for (small, large) in [
        (studio_build, all_build),
        (studio_build, studio_test),
        (all_build, all_test),
        (studio_test, all_test),
    ] {
        let differs = rebuilt(&small.1, &large.1);
        if !differs.is_empty() {
            report.push_str(&format!(
                "\n  `cargo {}` and `cargo {}` want different builds of:\n{}\n",
                small.0,
                large.0,
                differs.join("\n")
            ));
        }
    }
    assert!(
        report.is_empty(),
        "two cargo commands disagree about a dependency's features, so every \
         crate above it is compiled once for each (see this file's docs).\n{report}\n  \
         The usual fix is to name the missing feature where the smaller command \
         can see it: on the dependency itself if it is ours to declare, or as a \
         commented line in the crate whose graph lacks it."
    );
}

/// Every member's package name, from the manifests the workspace lists.
fn members() -> Vec<String> {
    let root = workspace_root();
    let manifest = std::fs::read_to_string(root.join("Cargo.toml")).expect("workspace manifest");
    let members = manifest
        .split("members = [")
        .nth(1)
        .and_then(|rest| rest.split(']').next())
        .expect("the workspace lists its members");
    members
        .lines()
        .filter_map(|l| l.trim().strip_prefix('"'))
        .filter_map(|l| l.split('"').next())
        .map(|dir| {
            let text = std::fs::read_to_string(root.join(dir).join("Cargo.toml"))
                .unwrap_or_else(|e| panic!("{dir}/Cargo.toml: {e}"));
            text.lines()
                .find_map(|l| l.strip_prefix("name = "))
                .unwrap_or_else(|| panic!("{dir}/Cargo.toml names no package"))
                .trim_matches('"')
                .to_string()
        })
        .collect()
}

/// A graph without our own crates. Three of them have features of their own
/// (the plugin formats, which only the GUI turns on), so `-p applause-session`
/// is honestly a different build of *those* — a few seconds — and what this
/// file is about is the three hundred crates under them.
fn theirs(graph: &Graph) -> Graph {
    graph
        .iter()
        .filter(|((name, _), _)| !name.starts_with("applause-"))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

/// **Any one crate, built or tested on its own, uses the workspace's build of
/// everything under it.**
///
/// `cargo test -p applause-dsp --test eq` is what is typed all day, and it was
/// a different build from `cargo test --workspace` for every crate but the GUI:
/// ten low crates disagreed (`num-traits` with and without `libm`, `syn` with
/// and without `full`, …), so the transforms, the networks, the DSP and its
/// tests were all compiled a second time and kept a second time on disk. The
/// same again for `-p applause-engine`, `-p applause-session`, and each other.
///
/// `applause-one-build` is the fix (see its manifest): every member depends on
/// it, and it asks for the workspace's features of each crate the commands
/// disagreed about.
#[test]
fn a_single_crate_builds_what_the_workspace_builds() {
    let all = match graph(WORKSPACE, true) {
        Ok(g) => theirs(&g),
        Err(why) => {
            eprintln!("skipped — cargo could not describe the dependency graph: {why}");
            return;
        }
    };

    let mut report = String::new();
    for member in members() {
        for (verb, tests) in [("build", false), ("test", true)] {
            let one = match graph(&["-p", &member], tests) {
                Ok(g) => theirs(&g),
                // A member with no dependencies at all prints nothing to read.
                Err(_) => continue,
            };
            let differs = rebuilt(&one, &all);
            if !differs.is_empty() {
                report.push_str(&format!(
                    "\n  `cargo {verb} -p {member}` and `cargo test --workspace` want different \
                     builds of:\n{}\n",
                    differs.join("\n")
                ));
            }
        }
    }
    assert!(
        report.is_empty(),
        "a crate built on its own disagrees with the workspace about a dependency's \
         features, so that dependency and everything above it is compiled again for \
         that command (see this file's docs).\n{report}\n  The fix is a line in \
         crates/one-build/Cargo.toml asking for the `there:` features — under \
         [build-dependencies] if the crate is one a derive or a build script uses — \
         and, for a new member, a dependency on `applause-one-build`."
    );
}

/// The other direction: a line in `applause-one-build` that nothing else in the
/// workspace uses any more only adds a crate to every build.
#[test]
fn every_line_of_one_build_is_still_doing_something() {
    let manifest = std::fs::read_to_string(workspace_root().join("crates/one-build/Cargo.toml"))
        .expect("crates/one-build/Cargo.toml");
    let ours = match tree(&[
        "-p",
        "applause-one-build",
        "-e",
        "normal,build",
        "--depth",
        "1",
    ]) {
        Ok(t) => t,
        Err(why) => {
            eprintln!("skipped — cargo could not describe the dependency graph: {why}");
            return;
        }
    };
    let mut in_deps = false;
    let mut idle = Vec::new();
    for line in manifest.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_deps = line.ends_with("dependencies]");
            continue;
        }
        let Some((name, _)) = line.split_once(" = ").filter(|_| in_deps) else {
            continue;
        };
        // Who uses it, one level up. `-i` wants one version when the graph has
        // two of a crate, so ask about the one this crate itself resolves to.
        let Some(version) = ours.lines().find_map(|l| {
            let mut words = l.split(' ');
            (words.next() == Some(name)).then(|| words.next().unwrap_or("").to_string())
        }) else {
            panic!("applause-one-build names `{name}` but cargo does not list it under it");
        };
        let spec = format!("{name}@{}", version.trim_start_matches('v'));
        let users = match tree(&[
            "--workspace",
            "-e",
            "normal,build,dev",
            "-i",
            &spec,
            "--depth",
            "1",
        ]) {
            Ok(u) => u,
            Err(why) => {
                eprintln!("skipped — cargo could not describe the dependency graph: {why}");
                return;
            }
        };
        let others = users
            .lines()
            .skip(1) // the crate itself
            .filter(|l| !l.trim().is_empty() && !l.starts_with("applause-one-build "))
            .count();
        if others == 0 {
            idle.push(format!("  {name}"));
        }
    }
    assert!(
        idle.is_empty(),
        "nothing else in the workspace uses these any more, so their lines in \
         crates/one-build/Cargo.toml only add a crate to every build. Remove them — \
         the test above says whether one was still needed.\n{}",
        idle.join("\n")
    );
}
