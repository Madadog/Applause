//! The real binary, run by a script, with no display to open a window on.

use applause_studio_shared as _;

use std::path::Path;
use std::process::{Command, Output};

/// Run `script` in the binary. The display it is told of does not exist, so a
/// run that reached for one would fail here rather than land on a screen.
fn run(dir: &Path, script: &str) -> Output {
    let file = dir.join("script.txt");
    std::fs::write(&file, script).unwrap();
    Command::new(env!("CARGO_BIN_EXE_studio"))
        .args(["--demo", "--silent", "--script"])
        .arg(&file)
        .env("DISPLAY", ":no-such-display")
        .env("WAYLAND_DISPLAY", "no-such-display")
        .output()
        .unwrap()
}

#[test]
fn a_script_drives_the_app_and_photographs_it_without_a_window() {
    let dir = tempfile::tempdir().unwrap();
    let at = |name: &str| dir.path().join(name).display().to_string();
    let out = run(
        dir.path(),
        &format!(
            r#"
            resize 800 500
            shot "{}"
            act view.detach-mixer
            frames 3
            click "Mute Keys 1" in mixer
            shot "{}" in mixer
            dump "{}"
            time 5
            expect label "Dock" in mixer
            "#,
            at("main.png"),
            at("mixer.png"),
            at("state.json"),
        ),
    );
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{said}");
    assert!(said.contains("5 frames: median"), "{said}");

    // The popped-out mixer took the click, in a window that is not there.
    let state = std::fs::read_to_string(at("state.json")).unwrap();
    let state: serde_json::Value = serde_json::from_str(&state).unwrap();
    assert_eq!(state["document"]["tracks"][0]["mute"], true);
    assert_eq!(state["windows"]["mixer_detached"], true);

    // Width and height, from the PNG's header: the size asked for, at 1.5.
    let size = |name: &str| {
        let png = std::fs::read(at(name)).unwrap();
        let word = |i: usize| u32::from_be_bytes(png[i..i + 4].try_into().unwrap());
        (word(16), word(20))
    };
    assert_eq!(size("main.png"), (1200, 750));
    assert!(size("mixer.png").0 > 0);
}

#[test]
fn a_failed_check_is_the_exit_status() {
    let dir = tempfile::tempdir().unwrap();
    let out = run(dir.path(), "expect label \"nothing is called this\"\nquit");
    assert_eq!(out.status.code(), Some(1));
}

/// Nothing opens for a command line that is not understood: no window, and no
/// soundcard.
#[test]
fn a_flag_there_is_not_is_refused_before_anything_opens() {
    let run = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_studio"))
            .args(args)
            .env("DISPLAY", ":no-such-display")
            .env("WAYLAND_DISPLAY", "no-such-display")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        (out.status.code(), said)
    };
    for (args, want) in [
        (
            &["--demo", "--no-sound"][..],
            "\"--no-sound\" is not a flag",
        ),
        (&["--demo", "--script"][..], "--script takes <file>"),
        (&["song.applause"][..], "there is no file \"song.applause\""),
    ] {
        let (code, said) = run(args);
        assert_eq!(code, Some(2), "{said}");
        assert!(said.starts_with(want), "{said}");
        assert_eq!(said.lines().count(), 1, "{said}");
    }
    let (code, said) = run(&["--demo", "--help"]);
    assert_eq!(code, Some(0));
    // As many as the crate's docs list.
    let docs = include_str!("../src/lib.rs");
    let listed = docs.lines().filter(|l| l.starts_with("//! | `--"));
    for flag in listed.flat_map(|l| l.split('`').filter(|w| w.starts_with("--"))) {
        assert!(said.contains(&format!("  {flag} ")), "{flag}: {said}");
    }
}
