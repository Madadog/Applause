//! The layering rules from `ARCHITECTURE.md`, as tests.
//!
//! These read the workspace manifests directly rather than shelling out to
//! `cargo metadata`: the manifests are the thing being asserted about, they are
//! ours and uniform, and a test that cannot deadlock on cargo's package lock is
//! one that keeps getting run.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Tier ranks. See this crate's module docs for the picture.
const FOUNDATION: u8 = 0;
const DOMAIN: u8 = 1;
const SESSION: u8 = 2;
const CLIENT: u8 = 3;
const APPS: u8 = 4;

/// Every crate in the workspace, and the tier it belongs to.
const RANKS: &[(&str, u8)] = &[
    // foundation — DAW-agnostic, publishable, MIT OR Apache-2.0
    ("applause-one-build", FOUNDATION), // no code; see its manifest
    ("applause-time", FOUNDATION),
    ("applause-midi", FOUNDATION),
    ("applause-music", FOUNDATION),
    ("applause-speech", FOUNDATION),
    ("applause-voices", FOUNDATION),
    ("applause-audio-file", FOUNDATION),
    ("applause-stretch", FOUNDATION),
    ("applause-plugin", FOUNDATION),
    ("applause-dsp", FOUNDATION),
    ("applause-dsp-shared", FOUNDATION),
    ("applause-hosts", FOUNDATION),
    ("applause-scan", FOUNDATION),
    ("applause-rt", FOUNDATION),
    ("applause-io", FOUNDATION),
    // domain
    ("applause-model", DOMAIN),
    ("applause-model-derive", DOMAIN), // the model's own derive, so the model's tier
    ("applause-engine", DOMAIN),
    ("applause-engine-shared", DOMAIN),
    // session — the headless DAW
    ("applause-session", SESSION),
    ("applause-session-shared", SESSION),
    // client — selection, focus, actions
    ("applause-edit", CLIENT),
    ("applause-edit-shared", CLIENT),
    // apps
    ("applause-studio", APPS),
    ("applause-studio-shared", APPS),
    ("applause-tracker", APPS),
    ("applause-cli", APPS),
    // the rules themselves
    ("applause-boundaries", APPS),
];

/// The licence the foundation tier must carry, so that anything can depend on
/// it. Everything else is GPL.
const DUAL_LICENSE: &str = "MIT OR Apache-2.0";
const COPYLEFT: &str = "GPL-3.0-or-later";

struct Crate {
    name: String,
    rank: u8,
    /// Internal (`applause-*`) dependencies, from any dependency table.
    deps: Vec<String>,
    /// The `license = "…"` this manifest declares, if it declares one inline
    /// (a `license.workspace = true` inherits [`COPYLEFT`]).
    license: String,
    dir: String,
}

fn workspace_root() -> PathBuf {
    // CARGO_MANIFEST_DIR is <root>/crates/boundaries
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

/// A deliberately small manifest reader: enough for our own uniform manifests,
/// and nothing that could disagree with them about what a dependency is.
fn read_crates() -> Vec<Crate> {
    let root = workspace_root();
    let mut out = Vec::new();
    for entry in fs::read_dir(root.join("crates")).expect("crates/ exists") {
        let dir = entry.expect("readable dir entry").path();
        let manifest = dir.join("Cargo.toml");
        if !manifest.is_file() {
            continue;
        }
        let text = fs::read_to_string(&manifest).expect("readable manifest");

        let mut name = String::new();
        let mut license = COPYLEFT.to_string();
        let mut deps = Vec::new();
        // Section tracking matters: `[[bin]]` and `[[example]]` carry a `name`
        // too, and taking one of those as the package name is a silent wrong
        // answer rather than an error.
        let (mut in_package, mut in_deps) = (false, false);
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('[') {
                in_package = line == "[package]";
                // any of [dependencies], [dev-dependencies], [build-dependencies],
                // [target.'…'.dependencies]
                in_deps = line.contains("dependencies]");
                continue;
            }
            if in_package {
                if let Some(v) = line.strip_prefix("name = ") {
                    name = v.trim_matches('"').to_string();
                }
                if let Some(v) = line.strip_prefix("license = ") {
                    license = v.trim_matches('"').to_string();
                }
            }
            if in_deps {
                if let Some(dep) = line.split_once(" = ").map(|(k, _)| k) {
                    if dep.starts_with("applause-") {
                        deps.push(dep.to_string());
                    }
                }
            }
        }
        assert!(
            !name.is_empty(),
            "{} declares no package name",
            manifest.display()
        );

        let rank = RANKS
            .iter()
            .find(|(n, _)| *n == name)
            .unwrap_or_else(|| {
                panic!(
                    "crate `{name}` has no declared tier.\n\
                     Adding a crate is the moment to decide what it may depend on — \
                     give it a rank in crates/boundaries/tests/layering.rs."
                )
            })
            .1;

        out.push(Crate {
            name,
            rank,
            deps,
            license,
            dir: dir.file_name().unwrap().to_string_lossy().into_owned(),
        });
    }
    assert!(out.len() > 1, "expected to find the workspace crates");
    out
}

/// **Law 1: arrows point down only.** No crate may depend on one from a higher
/// tier — that is the whole boundary, and it's the one a refactor breaks by
/// accident. Same-tier deps are allowed (`dsp` -> `plugin`, `hosts` -> `dsp`);
/// cargo already rejects cycles among them.
#[test]
fn no_dependency_points_upward() {
    let crates = read_crates();
    let rank: BTreeMap<&str, u8> = crates.iter().map(|c| (c.name.as_str(), c.rank)).collect();

    let mut violations = Vec::new();
    for c in &crates {
        for dep in &c.deps {
            let Some(&dr) = rank.get(dep.as_str()) else {
                panic!("`{}` depends on unknown crate `{dep}`", c.name);
            };
            if dr > c.rank {
                violations.push(format!(
                    "  {} (tier {}) -> {dep} (tier {dr})",
                    c.name, c.rank
                ));
            }
        }
    }
    assert!(
        violations.is_empty(),
        "dependency arrows must point down (ARCHITECTURE.md, law 1):\n{}",
        violations.join("\n")
    );
}

/// **Law 2: a frontend talks to the session, not around it.**
///
/// Law 1 alone would let an app depend on `applause-engine` directly.
/// `applause-session` is where the engine, the plugin hosts and the devices are
/// assembled into a DAW, once; an app that reaches past it has started building
/// a second one.
///
/// **Everything at or above [`CLIENT`]**, not just the apps. `applause-edit` is
/// the crate most tempted: an action that wants the device's sample rate, or
/// to start a bounce, has an engine one `use` away. It takes them as inputs and
/// emits `Request`s instead.
#[test]
fn a_frontend_goes_through_the_session() {
    // `applause-scan` is here for the same reason `applause-hosts` is: a
    // frontend that scanned for itself would own a plugin list the session
    // knows nothing about. A frontend that needs to be a scan worker calls
    // `applause_session::scan_worker_hook` instead.
    const OFF_LIMITS: &[&str] = &[
        "applause-engine",
        "applause-hosts",
        "applause-io",
        "applause-scan",
    ];

    let mut violations = Vec::new();
    for c in read_crates().iter().filter(|c| c.rank >= CLIENT) {
        for dep in c.deps.iter().filter(|d| OFF_LIMITS.contains(&d.as_str())) {
            violations.push(format!(
                "  {} -> {dep} (go through applause-session, or give the session \
                 what it is missing)",
                c.name
            ));
        }
    }
    assert!(
        violations.is_empty(),
        "a frontend assembles nothing (ARCHITECTURE.md, law 2):\n{}",
        violations.join("\n")
    );
}

/// The foundation tier is dual-licensed so anything can depend on it; the
/// domain tier and above stay GPL. A licence is not something to discover was
/// wrong at publish time.
#[test]
fn licences_match_the_declared_tier() {
    for c in read_crates() {
        let want = if c.rank == FOUNDATION {
            DUAL_LICENSE
        } else {
            COPYLEFT
        };
        assert_eq!(
            c.license, want,
            "`{}` is tier {} so it must be licensed `{want}`, not `{}`",
            c.name, c.rank, c.license
        );
    }
}

/// A crate that exists but isn't a workspace member builds for nobody and is
/// tested by nothing — the failure mode is silence, so assert against it.
#[test]
fn every_crate_dir_is_a_workspace_member() {
    let root = workspace_root();
    let manifest = fs::read_to_string(root.join("Cargo.toml")).expect("workspace manifest");
    let members: Vec<&str> = manifest
        .lines()
        .filter_map(|l| l.trim().strip_prefix("\"crates/"))
        .filter_map(|l| l.split('"').next())
        .collect();

    for c in read_crates() {
        assert!(
            members.contains(&c.dir.as_str()),
            "crates/{} is not listed in the workspace `members` (or, for a `-shared` \
             library, in `exclude`)",
            c.dir
        );
    }
}
