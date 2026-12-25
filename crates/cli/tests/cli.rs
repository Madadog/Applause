//! What the `applause` command does, run as a command.
//!
//! The corpus gate next door proves the *audio* is right; this proves the
//! things around it — that a bad argument stops rather than being ignored, that
//! a project which didn't fully load says so and exits non-zero, and that the
//! three verbs agree about what a project is.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

/// `name` in a folder of this test's own, gone when the test is: one per test
/// thread, removed as the thread ends. Asking twice in one test gives the same
/// path; two runs of the suite at once never share one.
fn scratch(name: &str) -> PathBuf {
    thread_local! {
        static ROOT: tempfile::TempDir = tempfile::Builder::new()
            .prefix("applause-cli-")
            .tempdir()
            .expect("a scratch folder");
    }
    ROOT.with(|root| root.path().join(name))
}

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_applause"))
        .args(args)
        // Not by what is chosen on the machine the tests run on.
        .env("XDG_CONFIG_HOME", scratch("config"))
        .output()
        .expect("run applause")
}

fn out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn err(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

fn notes() -> String {
    fixtures().join("notes.json").to_string_lossy().into_owned()
}

// --- render -----------------------------------------------------------------

#[test]
fn a_render_writes_a_wav_and_says_what_it_wrote() {
    let wav = scratch("said.wav");
    let _ = std::fs::remove_file(&wav);
    let o = run(&[
        "render",
        &notes(),
        "--to",
        "1",
        "-o",
        &wav.to_string_lossy(),
    ]);
    assert!(o.status.success(), "{}", err(&o));
    assert!(wav.is_file(), "no file at {}", wav.display());
    let said = out(&o);
    assert!(said.contains("frames"), "{said}");
    assert!(said.contains("dBFS"), "{said}");
}

/// A bounce belongs beside the thing it is a bounce of, and a tool that
/// silently drops files in the working directory is a tool that loses them.
#[test]
fn a_render_with_no_output_names_itself_after_the_project() {
    let dir = scratch("beside");
    std::fs::create_dir_all(&dir).unwrap();
    let project = dir.join("copy.json");
    std::fs::copy(fixtures().join("notes.json"), &project).unwrap();
    let o = run(&["render", &project.to_string_lossy(), "--to", "1"]);
    assert!(o.status.success(), "{}", err(&o));
    assert!(
        dir.join("copy.wav").is_file(),
        "expected copy.wav beside the project"
    );
}

#[test]
fn rendering_nothing_is_an_error_rather_than_an_empty_file() {
    let o = run(&["render", &notes(), "--from", "4", "--to", "2"]);
    assert!(!o.status.success());
    assert!(err(&o).contains("nothing to render"), "{}", err(&o));
}

#[test]
fn an_impossible_rate_is_refused_before_anything_is_opened() {
    let o = run(&["render", "/nowhere/at/all.json", "--rate", "3"]);
    assert!(!o.status.success());
    assert!(err(&o).contains("--rate"), "{}", err(&o));
}

#[test]
fn a_project_that_is_not_there_says_so_with_the_path() {
    let o = run(&["render", "/nowhere/at/all.applause"]);
    assert!(!o.status.success());
    assert!(err(&o).contains("/nowhere/at/all.applause"), "{}", err(&o));
}

/// The failure this exists to prevent: an unattended render that quietly
/// produces silence because a file was on the other machine.
#[test]
fn missing_audio_is_reported_and_fails_the_command() {
    let dir = scratch("no-audio");
    std::fs::create_dir_all(&dir).unwrap();
    let project = dir.join("orphan.json");
    // The audio fixture, minus its audio: the paths resolve against the
    // project's own folder, and there is nothing in this one.
    std::fs::copy(fixtures().join("audio.json"), &project).unwrap();

    let o = run(&[
        "render",
        &project.to_string_lossy(),
        "--to",
        "1",
        "-o",
        &scratch("orphan.wav").to_string_lossy(),
    ]);
    let stderr = err(&o);
    assert!(
        !o.status.success(),
        "a render that lost its audio must not report success"
    );
    assert!(stderr.contains("tone.wav"), "{stderr}");
    assert!(stderr.contains("did not load completely"), "{stderr}");
    // …but it still wrote the file. Ninety-five per cent of a mix beats none of
    // it, as long as nobody is told it was all of it.
    assert!(scratch("orphan.wav").is_file());
}

/// The rate is not just a number in the header: the engine is *built* at it, so
/// a render that ignored `--rate` would come back the right length and the
/// wrong pitch. Both halves are checked — the file says 96 k, and it holds
/// twice as many frames of the same music.
#[test]
fn a_render_happens_at_the_rate_it_was_asked_for() {
    let base = scratch("rate-48.wav");
    let high = scratch("rate-96.wav");
    let o = run(&[
        "render",
        &notes(),
        "--to",
        "2",
        "--rate",
        "96000",
        "-o",
        &high.to_string_lossy(),
    ]);
    assert!(o.status.success(), "{}", err(&o));
    run(&[
        "render",
        &notes(),
        "--to",
        "2",
        "-o",
        &base.to_string_lossy(),
    ]);

    assert_eq!(sample_rate(&high), 96_000);
    assert_eq!(sample_rate(&base), 48_000);
    let (short, long) = (frames(&base), frames(&high));
    assert!(
        (long as f64 / short as f64 - 2.0).abs() < 0.001,
        "96 k should render twice the frames of 48 k: {short} vs {long}"
    );
}

/// The `fmt ` chunk's sample rate, and the frame count from the `data` size.
fn sample_rate(path: &Path) -> u32 {
    let b = std::fs::read(path).unwrap();
    u32::from_le_bytes([b[24], b[25], b[26], b[27]])
}

fn frames(path: &Path) -> usize {
    let b = std::fs::read(path).unwrap();
    let block_align = u16::from_le_bytes([b[32], b[33]]) as usize;
    let data = u32::from_le_bytes([b[40], b[41], b[42], b[43]]) as usize;
    data / block_align.max(1)
}

#[test]
fn a_float_render_is_a_float_file() {
    let pcm = scratch("bits-16.wav");
    let float = scratch("bits-32.wav");
    run(&[
        "render",
        &notes(),
        "--to",
        "1",
        "-o",
        &pcm.to_string_lossy(),
    ]);
    run(&[
        "render",
        &notes(),
        "--to",
        "1",
        "--float",
        "-o",
        &float.to_string_lossy(),
    ]);
    assert_eq!(format_tag(&pcm), 1, "16-bit PCM");
    assert_eq!(format_tag(&float), 3, "IEEE float");
    // Same music, four times the bytes.
    assert!(std::fs::metadata(&float).unwrap().len() > std::fs::metadata(&pcm).unwrap().len());
}

/// The WAVE format tag out of the `fmt ` chunk: 1 is integer PCM, 3 is float.
fn format_tag(path: &Path) -> u16 {
    let b = std::fs::read(path).unwrap();
    u16::from_le_bytes([b[20], b[21]])
}

// --- inspect ----------------------------------------------------------------

#[test]
fn inspect_says_what_the_file_is_and_what_is_in_it() {
    let o = run(&["inspect", &notes()]);
    assert!(o.status.success(), "{}", err(&o));
    let said = out(&o);
    assert!(
        said.contains("Applause 1.0"),
        "the origin should be reported: {said}"
    );
    assert!(said.contains("120 bpm"), "{said}");
    assert!(said.contains("lead"), "the track should be named: {said}");
    assert!(
        said.contains("PolySynth"),
        "the instrument should be named: {said}"
    );
    assert!(said.contains("4 notes"), "{said}");
}

#[test]
fn inspect_reports_audio_it_cannot_find_and_fails() {
    let dir = scratch("inspect-no-audio");
    std::fs::create_dir_all(&dir).unwrap();
    let project = dir.join("orphan.json");
    std::fs::copy(fixtures().join("audio.json"), &project).unwrap();
    let o = run(&["inspect", &project.to_string_lossy()]);
    assert!(!o.status.success());
    assert!(out(&o).contains("tone.wav"), "{}", out(&o));
}

#[test]
fn inspect_finds_the_audio_when_it_is_where_the_project_says() {
    let o = run(&["inspect", &fixtures().join("audio.json").to_string_lossy()]);
    assert!(o.status.success(), "{}", err(&o));
    assert!(out(&o).contains("audio clip"), "{}", out(&o));
}

// --- diff -------------------------------------------------------------------

#[test]
fn a_project_does_not_differ_from_itself() {
    let o = run(&["diff", &notes(), &notes()]);
    assert!(o.status.success(), "{}", err(&o));
    assert_eq!(
        out(&o).trim(),
        "",
        "a project is not different from itself:\n{}",
        out(&o)
    );
    assert!(err(&o).contains("0 change"), "{}", err(&o));
}

#[test]
fn a_diff_names_what_changed() {
    let o = run(&[
        "diff",
        &notes(),
        &fixtures().join("mixer.json").to_string_lossy(),
    ]);
    assert!(o.status.success(), "{}", err(&o));
    let said = out(&o);
    assert!(
        said.contains("Track"),
        "the added tracks should show: {said}"
    );
    assert!(!said.trim().is_empty());
}

/// The count goes to stderr on purpose, so the event stream on stdout can be
/// piped somewhere that counts lines.
#[test]
fn a_json_diff_is_json() {
    let o = run(&[
        "diff",
        &notes(),
        &fixtures().join("mixer.json").to_string_lossy(),
        "--json",
    ]);
    assert!(o.status.success(), "{}", err(&o));
    let parsed: serde_json::Value = serde_json::from_str(&out(&o)).expect("stdout is JSON");
    assert!(parsed.as_array().is_some_and(|a| !a.is_empty()));
}

#[test]
fn diff_needs_two_projects() {
    let o = run(&["diff", &notes()]);
    assert!(!o.status.success());
    assert!(err(&o).contains("two"), "{}", err(&o));
}

// --- the shell around them --------------------------------------------------

#[test]
fn no_arguments_prints_the_usage_and_succeeds() {
    let o = run(&[]);
    assert!(o.status.success());
    assert!(out(&o).contains("USAGE"), "{}", out(&o));
}

#[test]
fn an_unknown_command_says_so() {
    let o = run(&["bounce", "song.applause"]);
    assert!(!o.status.success());
    assert!(err(&o).contains("unknown command"), "{}", err(&o));
}

#[test]
fn an_unknown_option_stops_rather_than_being_ignored() {
    let o = run(&["render", &notes(), "--normalise"]);
    assert!(!o.status.success());
    assert!(err(&o).contains("unknown option"), "{}", err(&o));
}

// --- plugins ----------------------------------------------------------------

/// The scan writes a cache, and a test must not write the *user's*. Every
/// `plugins` test below runs in a cache directory of its own, which also makes
/// each one a cold scan rather than an answer left by the one before.
fn run_plugins(args: &[&str], cache: &str) -> Output {
    let dir = scratch(cache);
    let _ = std::fs::remove_dir_all(&dir);
    let mut argv = vec!["plugins"];
    argv.extend_from_slice(args);
    Command::new(env!("CARGO_BIN_EXE_applause"))
        .args(&argv)
        .env("XDG_CACHE_HOME", &dir)
        .env("XDG_CONFIG_HOME", &dir)
        .output()
        .expect("run applause plugins")
}

#[test]
fn plugins_lists_what_can_be_hosted() {
    // The built-ins are the part that is true on every machine — what else is
    // listed depends on what is installed, and on whether this build was
    // compiled with the hosting features at all.
    let o = run_plugins(&[], "plugins-list");
    assert!(o.status.success(), "{}", err(&o));
    let said = out(&o);
    assert!(said.contains("Reverb"), "{said}");
    assert!(said.contains("plugin(s)"), "{said}");
}

#[test]
fn plugins_rescan_says_what_it_let_out() {
    // Nothing is quarantined in a fresh cache, so this asserts the shape of
    // the answer rather than a number: the point is that the verb exists and
    // reports, because it is the only way out of a plugin that crashed the
    // scanner.
    let o = run_plugins(&["--rescan"], "plugins-rescan");
    assert!(o.status.success(), "{}", err(&o));
    assert!(out(&o).contains("quarantined"), "{}", out(&o));
}

#[test]
fn plugins_takes_no_arguments() {
    let o = run_plugins(&["song.applause"], "plugins-args");
    assert!(!o.status.success());
    assert!(err(&o).contains("unexpected argument"), "{}", err(&o));
}
