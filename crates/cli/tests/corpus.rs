//! **The 1.0 bounce-compare gate.**
//!
//! `tests/fixtures/` holds five projects written by Applause 1.0, the audio
//! they reference, and 1.0's own master bounce of each. This test opens each
//! one with 2.0 — through the `applause` binary, not a private path arranged to
//! pass — renders the same musical window, and compares the result with what
//! 1.0 produced.
//!
//! # What "the same" means here, and why it isn't `assert_eq!`
//!
//! The two engines are separate implementations. They share the DSP (a builtin
//! is the same `applause_dsp::make` on both sides) and the tempo map, and
//! nothing else: 1.0 recomputed the render order, the solo set, the VCA walk
//! and the PDC plan inside the callback, and 2.0 compiles all four off-thread.
//! Two float pipelines that agree to a hundredth of a decibel are the same
//! mixer; demanding bit-equality would be demanding they be the same *program*,
//! which is precisely what the rebuild wasn't.
//!
//! So the comparison is stated in the units the question is asked in — how far
//! apart, in dB, and where — and the tolerance is tight enough that any
//! *semantic* difference fails it. A dropped send, a mute that leaks, an
//! automation point read a block late, a fade in the wrong shape: none of those
//! land within a hundredth of a dB. See `fixtures/README.md` for the deviations
//! that are known and deliberate.

use std::path::{Path, PathBuf};
use std::process::Command;

/// The reference renders are dithered 16-bit, so the noise floor of the
/// comparison is one LSB — about 3e-5. Anything below that is the dither.
const LSB: f32 = 1.0 / 32_768.0;

/// How far the two mixes may be apart at any one sample, as a fraction of full
/// scale. Three LSBs of 16-bit: comfortably above the dither, and about −80
/// dBFS, which is four orders of magnitude below anything either engine is
/// trying to do.
const TOLERANCE: f32 = 3.0 * LSB;

/// The head of the render, where 1.0's faders are still gliding up from silence
/// and 2.0's are already at their target — see
/// [`a_1_0_bounce_fades_in_where_a_2_0_bounce_does_not`], which is where that
/// window is actually asserted about. 1024 frames is 21 ms at 48 kHz, and the
/// glide is over by about 700.
const SETTLE: usize = 1_024;

/// The one fixture whose faders move for the whole of its render, and so the
/// one where **when** a lane's value reaches the mixer can be heard — see
/// [`automation_lands_where_it_is_drawn_and_1_0_s_landed_late`].
const MOVING: &str = "automation.json";

/// How far that fixture may be from 1.0's bounce at any one sample: about −44
/// dBFS, under a peak of −24. It is what ten milliseconds of a 48 dB/s fade
/// comes to, and no more.
const MOVING_TOLERANCE: f32 = 0.006;

/// The one fixture with a clip played at another speed, and so the one where
/// it can be heard how a clip is read between its samples — see
/// [`a_clip_at_another_speed_is_what_was_recorded_and_1_0_s_was_straight_lines`].
const VARISPEED: &str = "audio.json";

/// How far that clip may be from 1.0's at any one sample: about −44 dBFS, under
/// a peak of −5. Most of it is what a straight line leaves out of a sweep that
/// reaches 2 kHz, and the rest is the fiftieth of a decibel to which the reading
/// is flat; and no more.
const VARISPEED_TOLERANCE: f32 = 0.006;

struct Fixture {
    project: String,
    end_beats: f64,
    sample_rate: u32,
    frames: usize,
    peak: f32,
}

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

/// Read the frozen manifest — the corpus describes itself, so neither this test
/// nor the generator holds a table the other could drift from.
fn corpus() -> Vec<Fixture> {
    let path = fixtures_dir().join("renders/manifest.txt");
    let text =
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    let mut out = Vec::new();
    for line in text
        .lines()
        .filter(|l| !l.trim_start().starts_with('#') && !l.trim().is_empty())
    {
        let f: Vec<&str> = line.split_whitespace().collect();
        assert_eq!(f.len(), 5, "malformed manifest line: {line}");
        out.push(Fixture {
            project: f[0].to_string(),
            end_beats: f[1].parse().unwrap(),
            sample_rate: f[2].parse().unwrap(),
            frames: f[3].parse().unwrap(),
            peak: f[4].parse().unwrap(),
        });
    }
    assert!(!out.is_empty(), "the render corpus is empty");
    out
}

/// Run the actual binary. The exit criterion is about `applause render`, so the
/// thing under test is the command, including its argument handling and its
/// exit status.
fn render(project: &Path, end_beats: f64, rate: u32, out: &Path) -> String {
    let result = Command::new(env!("CARGO_BIN_EXE_applause"))
        .arg("render")
        .arg(project)
        .args(["--from", "0"])
        .args(["--to", &end_beats.to_string()])
        .args(["--rate", &rate.to_string()])
        .arg("--float")
        .arg("-o")
        .arg(out)
        .env("XDG_CONFIG_HOME", "/nowhere")
        .output()
        .expect("run the applause binary");
    let stderr = String::from_utf8_lossy(&result.stderr).into_owned();
    assert!(
        result.status.success(),
        "`applause render {}` failed:\n{stderr}",
        project.display()
    );
    stderr
}

/// Somewhere to put a render, under a directory of this test's own.
///
/// Per-test, because cargo runs them in parallel and two tests rendering
/// `notes.wav` over each other is a race whose symptom is a half-written file —
/// which reads as a corpus that has changed.
///
/// And per *run*: the folder is this test thread's own and is removed as the
/// thread ends, so two checkouts running the gate at once do not render over
/// each other either.
fn scratch(test: &str, name: &str) -> PathBuf {
    thread_local! {
        static ROOT: tempfile::TempDir = tempfile::Builder::new()
            .prefix("applause-corpus-gate-")
            .tempdir()
            .expect("a scratch folder");
    }
    let dir = ROOT.with(|root| root.path().join(test));
    std::fs::create_dir_all(&dir).unwrap();
    dir.join(name)
}

struct Deviation {
    /// The largest absolute difference, and the sample it is at.
    worst: f32,
    at: usize,
    /// Root-mean-square of the difference across the whole render.
    rms: f64,
    /// How many samples differ by more than the dither floor.
    beyond_dither: usize,
}

fn compare(reference: &[Vec<f32>], ours: &[Vec<f32>], from: usize) -> Deviation {
    let (mut worst, mut at, mut sum, mut beyond) = (0.0f32, 0usize, 0.0f64, 0usize);
    let mut n = 0usize;
    for (a, b) in reference.iter().zip(ours) {
        for (i, (x, y)) in a.iter().zip(b).enumerate().skip(from) {
            let d = (x - y).abs();
            if d > worst {
                (worst, at) = (d, i);
            }
            if d > LSB {
                beyond += 1;
            }
            sum += (d as f64) * (d as f64);
            n += 1;
        }
    }
    Deviation {
        worst,
        at,
        rms: (sum / n.max(1) as f64).sqrt(),
        beyond_dither: beyond,
    }
}

/// **The gate.** Every fixture, rendered by the 2.0 command line, against the
/// bounce 1.0 made of the same project over the same bars.
#[test]
fn every_1_0_project_bounces_the_way_1_0_bounced_it() {
    let mut report = String::new();
    let mut failed = Vec::new();
    for fixture in corpus() {
        let out = scratch("bounce-compare", &fixture.project.replace(".json", ".wav"));
        render(
            &fixtures_dir().join(&fixture.project),
            fixture.end_beats,
            fixture.sample_rate,
            &out,
        );

        let want = fixtures_dir()
            .join("renders")
            .join(fixture.project.replace(".json", ".wav"));
        let (reference, ref_rate) = applause_audio_file::read_channels(&want).unwrap();
        let (ours, our_rate) = applause_audio_file::read_channels(&out).unwrap();

        assert_eq!(our_rate, ref_rate, "{}: rate", fixture.project);
        assert_eq!(
            ours.len(),
            2,
            "{}: a master bounce is stereo",
            fixture.project
        );
        assert_eq!(
            ours[0].len(),
            reference[0].len(),
            "{}: 2.0 rendered {} frames where 1.0 rendered {} — the same musical \
             window through the same tempo map must be the same number of samples",
            fixture.project,
            ours[0].len(),
            reference[0].len()
        );
        assert_eq!(
            reference[0].len(),
            fixture.frames,
            "{}: manifest",
            fixture.project
        );

        let d = compare(&reference, &ours, SETTLE);
        report.push_str(&format!(
            "  {:<16} worst {:>8.2} dBFS at frame {:<7} rms {:>8.2} dBFS  beyond dither: {}/{}\n",
            fixture.project,
            db(d.worst),
            d.at,
            db(d.rms as f32),
            d.beyond_dither,
            (fixture.frames - SETTLE) * 2
        ));
        let tolerance = match fixture.project.as_str() {
            MOVING => MOVING_TOLERANCE,
            VARISPEED => VARISPEED_TOLERANCE,
            _ => TOLERANCE,
        };
        if d.worst > tolerance {
            failed.push(fixture.project.clone());
        }
    }

    println!("1.0 vs 2.0, per fixture:\n{report}");
    assert!(
        failed.is_empty(),
        "these projects no longer bounce the way 1.0 bounced them: {}\n{report}\n\
         The renders are in {}, next to the frozen references in {} — listen to both.",
        failed.join(", "),
        scratch("bounce-compare", "").display(),
        fixtures_dir().join("renders").display()
    );
}

/// **What is inside the settle window** — the other deliberate difference, and
/// the reason [`every_1_0_project_bounces_the_way_1_0_bounced_it`] starts
/// comparing at [`SETTLE`] rather than at zero.
///
/// A 1.0 bounce built a fresh engine and rendered it immediately, so every
/// fader in it glides up from silence over the first ~15 ms. Every master WAV
/// 1.0 ever wrote therefore opens with a short fade-in that is not in the
/// project. 2.0 settles the engine before it renders, deliberately — a bounce
/// should be a function of the project and not of what state the mixer happened
/// to be in — so it starts at level.
///
/// This test says exactly that, and no more: inside the window the two renders
/// are the *same signal at a different gain*, and the gain rises to unity. Which
/// means a genuinely wrong start — a missed first note, a bad seek, a chain that
/// isn't primed — still fails here, because the shapes would stop matching.
#[test]
fn a_1_0_bounce_fades_in_where_a_2_0_bounce_does_not() {
    for fixture in corpus() {
        let out = scratch("fade-in", &fixture.project.replace(".json", ".wav"));
        render(
            &fixtures_dir().join(&fixture.project),
            fixture.end_beats,
            fixture.sample_rate,
            &out,
        );
        let (theirs, _) = applause_audio_file::read_channels(
            &fixtures_dir()
                .join("renders")
                .join(fixture.project.replace(".json", ".wav")),
        )
        .unwrap();
        let (ours, _) = applause_audio_file::read_channels(&out).unwrap();

        // A gain, however it ramps, never changes a sample's sign. A different
        // note, a shifted attack or an unprimed chain does — so agreeing on
        // every sign in the window is the scale-free way to say "the same
        // waveform, quieter", which is exactly what is being permitted.
        let (mut checked, mut agreed) = (0usize, 0usize);
        for (a, b) in theirs.iter().zip(&ours) {
            for (x, y) in a[..SETTLE].iter().zip(&b[..SETTLE]) {
                if y.abs() < 20.0 * LSB {
                    continue; // near the dither floor a sign means nothing
                }
                checked += 1;
                agreed += usize::from(x.signum() == y.signum());
            }
        }
        assert!(
            checked > 200,
            "{}: nothing audible in the window",
            fixture.project
        );
        assert!(
            agreed * 100 >= checked * 99,
            "{}: only {agreed}/{checked} samples in the settle window share a sign \
             with 1.0's — a level ramp is the only difference this window is \
             allowed to hold",
            fixture.project
        );

        // And the level itself, block by block: 1.0's local RMS against 2.0's.
        const W: usize = 64;
        let mut gains = Vec::new();
        for start in (0..SETTLE).step_by(W) {
            let (mut xx, mut yy, mut peak) = (0.0f64, 0.0f64, 0.0f32);
            for (a, b) in theirs.iter().zip(&ours) {
                for (x, y) in a[start..start + W].iter().zip(&b[start..start + W]) {
                    xx += (*x as f64) * (*x as f64);
                    yy += (*y as f64) * (*y as f64);
                    peak = peak.max(y.abs());
                }
            }
            if peak >= 20.0 * LSB {
                gains.push((start, (xx.sqrt() / yy.sqrt().max(1e-30)) as f32));
            }
        }

        assert!(
            gains.len() > 4,
            "{}: too little of the window is audible",
            fixture.project
        );
        let (_, first) = gains[0];
        let (_, last) = *gains.last().unwrap();
        // How far below level the first block sits depends on how much of the
        // glide it spans and on where the fader was heading — a lane that opens
        // at −24 dB has less distance to travel than one at unity — so the
        // claim is only that it *is* below, and reaches level by the end.
        assert!(
            first < 0.8,
            "{}: 1.0's bounce should open below level, and opened at {first:.3}",
            fixture.project
        );
        // Where a fader is on its way up through the window, 1.0 is also
        // still that much behind it: a decibel, at the rate this one moves.
        let behind = match fixture.project == MOVING {
            true => 0.12,
            false => 0.02,
        };
        assert!(
            (last - 1.0).abs() < behind,
            "{}: 1.0's fade-in should be over by frame {SETTLE}, and reached {last:.3}",
            fixture.project
        );
    }
}

/// **A clip played at another speed is what was recorded; 1.0's was that in
/// straight lines from sample to sample.** The fourth deliberate difference.
///
/// A straight line is short of the top of what it is drawn through, and what it
/// has instead was never there: 3 dB down at 15 kHz, with a tone beside it only
/// 14 dB under. 2.0 reads what was between the samples when they were recorded.
///
/// So this says that everything before that clip is as 1.0 had it; that 1.0's
/// clip is its recording in straight lines and nothing else; and that 2.0's is
/// louder the higher it goes, by the little a straight line takes off.
#[test]
fn a_clip_at_another_speed_is_what_was_recorded_and_1_0_s_was_straight_lines() {
    let fixture = corpus()
        .into_iter()
        .find(|f| f.project == VARISPEED)
        .expect("the audio fixture");
    let out = scratch("varispeed", "audio.wav");
    render(
        &fixtures_dir().join(&fixture.project),
        fixture.end_beats,
        fixture.sample_rate,
        &out,
    );
    let (theirs, _) =
        applause_audio_file::read_channels(&fixtures_dir().join("renders/audio.wav")).unwrap();
    let (ours, _) = applause_audio_file::read_channels(&out).unwrap();
    let (sweep, _) =
        applause_audio_file::read_channels(&fixtures_dir().join("audio/sweep.wav")).unwrap();

    // From beat 2.5, a sweep stretched by 1.35 as a tape is.
    const FROM: usize = 60_000;
    let head = |x: &[Vec<f32>]| -> Vec<_> { x.iter().map(|c| c[..FROM].to_vec()).collect() };
    let before = compare(&head(&theirs), &head(&ours), SETTLE);
    assert!(before.worst <= TOLERANCE, "{} before it", db(before.worst));

    // What its track makes of it: 3 dB up and upside down as it comes in, 2 dB
    // down at the fader, and in the middle.
    let gain = -(10.0f32.powf((3.0 - 2.0) / 20.0)) * std::f32::consts::FRAC_1_SQRT_2;
    let line = |k: usize| {
        let at = k as f64 / 1.35;
        let (i, part) = (at as usize, at.fract() as f32);
        gain * (sweep[0][i] + (sweep[0][i + 1] - sweep[0][i]) * part)
    };
    let end = theirs[0].len() - FROM;
    let straight = (0..end)
        .map(|k| (theirs[0][FROM + k] - line(k)).abs())
        .fold(0.0, f32::max);
    assert!(
        straight <= TOLERANCE,
        "{} from straight lines",
        db(straight)
    );

    let louder = |from: usize, to: usize| {
        let power = |c: &[f32]| {
            c[FROM + from..FROM + to]
                .iter()
                .map(|s| f64::from(*s).powi(2))
                .sum::<f64>()
        };
        10.0 * (power(&ours[0]) / power(&theirs[0])).log10()
    };
    let (low, high) = (louder(0, end / 4), louder(end * 3 / 4, end));
    println!(
        "2.0 against 1.0: {low:+.3} dB where the sweep is low, {high:+.3} dB where it is high"
    );
    assert!(low.abs() < 0.01, "{low}");
    assert!((0.02..0.08).contains(&high), "{high}");
}

/// **Automation lands where it is drawn; 1.0's landed about ten milliseconds
/// late.** Another deliberate difference, pinned as the others are.
///
/// 1.0 read a lane once per block and let the fader glide to what it read, so
/// what was heard trailed what was drawn by half a block and the glide — and by
/// a different amount at another buffer size. 2.0 reads lanes at the sample
/// and takes its own smoothing off the front, so a ride is heard where it is
/// drawn and a bounce is the same at every block size
/// (`crates/engine/tests/automation.rs`).
///
/// So against 1.0's bounce of the one fixture whose faders move throughout, a
/// 2.0 render is the same ride a little earlier, and this says that and no
/// more: a little louder while the fader climbs, a little quieter while it
/// falls, by what ten milliseconds of the slope comes to — and never by
/// enough to be a different ride.
#[test]
fn automation_lands_where_it_is_drawn_and_1_0_s_landed_late() {
    let fixture = corpus()
        .into_iter()
        .find(|f| f.project == MOVING)
        .expect("the automation fixture");
    let out = scratch("lands", "automation.wav");
    render(
        &fixtures_dir().join(&fixture.project),
        fixture.end_beats,
        fixture.sample_rate,
        &out,
    );
    let (theirs, _) =
        applause_audio_file::read_channels(&fixtures_dir().join("renders/automation.wav")).unwrap();
    let (ours, _) = applause_audio_file::read_channels(&out).unwrap();

    // How much louder 2.0 is than 1.0 over a stretch, in decibels, both
    // channels together.
    let louder = |from: usize, to: usize| {
        let power = |c: &[Vec<f32>]| {
            c.iter()
                .flat_map(|ch| &ch[from..to])
                .map(|s| f64::from(*s) * f64::from(*s))
                .sum::<f64>()
        };
        10.0 * (power(&ours) / power(&theirs).max(1e-30)).log10()
    };
    // The fixture's fader climbs 24 dB over its first beat (24 000 frames)
    // and falls 12 dB over its second.
    let (climbing, falling) = (louder(2_400, 21_600), louder(26_400, 45_600));
    println!("2.0 against 1.0: {climbing:+.2} dB while the fader climbs, {falling:+.2} dB while it falls");
    // 48 dB a second, heard 5 to 15 ms sooner.
    assert!(
        (0.24..0.72).contains(&climbing),
        "a climbing fader should be heard a little sooner than 1.0's, and is {climbing:+.2} dB off"
    );
    // 24 dB a second the other way.
    assert!(
        (-0.36..-0.12).contains(&falling),
        "a falling fader should be heard a little sooner than 1.0's, and is {falling:+.2} dB off"
    );
    // And once the fader holds, the levels agree again (the pan and the
    // filter are still on their way, which is the tenth of a decibel left).
    let held = louder(52_800, 69_600);
    assert!(held.abs() < 0.12, "with the fader held the levels agree; {held:+.2} dB");
}

/// **The one difference 2.0 makes on purpose**, pinned so that changing it back
/// — or changing it further — has to be a decision.
///
/// 1.0 rendered a track's instrument outside its fx chain and applied the input
/// stage to the *result*, so trim and polarity scaled what the instrument
/// produced. 2.0 has one chain with the instrument at its head, which puts the
/// instrument downstream of the input stage: trim scales what arrives at the
/// node, and an instrument's own output is not that.
///
/// The fixture is one instrument track with a +4.5 dB trim and a polarity
/// invert, straight to the master with no processing, so the whole difference
/// is a single factor and the assertion can be exact rather than approximate.
/// What it costs an imported project is stated here as a number: a 1.0 session
/// that used either control on an instrument track plays back at a different
/// level, and in the polarity case cancels where it used to reinforce.
#[test]
fn the_input_stage_moved_and_this_is_what_it_costs() {
    let project = fixtures_dir().join("deviations/input-stage.json");
    let out = scratch("input-stage", "input-stage.wav");
    render(&project, 3.0, 48_000, &out);

    let (theirs, _) =
        applause_audio_file::read_channels(&fixtures_dir().join("deviations/input-stage.wav"))
            .unwrap();
    let (ours, _) = applause_audio_file::read_channels(&out).unwrap();

    // 1.0 = −10^(4.5/20) × 2.0, exactly: the trim's sign is the polarity and
    // its magnitude is the trim, and there is nothing else in the signal path
    // to make the relationship anything but linear. Past the settle window, for
    // the same reason every other comparison here starts there.
    let k = -10f32.powf(4.5 / 20.0);
    let worst = theirs
        .iter()
        .zip(&ours)
        .flat_map(|(a, b)| a.iter().zip(b).skip(SETTLE).map(|(x, y)| (x - k * y).abs()))
        .fold(0.0f32, f32::max);
    assert!(
        worst < 4.0 * LSB,
        "the input stage should differ by exactly the trim and its sign; \
         worst residual {:.2} dBFS",
        db(worst)
    );

    // And it really is a difference: without it the two would simply match.
    let differs = theirs
        .iter()
        .zip(&ours)
        .flat_map(|(a, b)| a.iter().zip(b).skip(SETTLE).map(|(x, y)| (x - y).abs()))
        .fold(0.0f32, f32::max);
    assert!(
        differs > 0.01,
        "this fixture is meant to diverge, and it did not"
    );
}

/// A fixture that renders silence gates nothing, and silence is exactly what a
/// broken open produces — so the corpus asserts it is audible before it asserts
/// anything about *what* it sounds like.
#[test]
fn every_reference_render_is_audible() {
    for fixture in corpus() {
        let want = fixtures_dir()
            .join("renders")
            .join(fixture.project.replace(".json", ".wav"));
        let (channels, _) = applause_audio_file::read_channels(&want).unwrap();
        let peak = channels
            .iter()
            .flatten()
            .fold(0.0f32, |a, s| a.max(s.abs()));
        assert!(peak > 0.01, "{}: the reference is silent", fixture.project);
        assert!(
            (peak - fixture.peak).abs() < 2.0 * LSB,
            "{}: the reference render has changed since the manifest was written \
             ({peak} vs {}) — a frozen fixture must not be regenerated",
            fixture.project,
            fixture.peak
        );
    }
}

/// The corpus and the manifest describe each other. A project checked in with
/// no reference, or a reference with no project, is a fixture that gates
/// nothing and would go unnoticed.
#[test]
fn the_corpus_is_fully_covered() {
    let listed: Vec<String> = corpus().into_iter().map(|f| f.project).collect();
    let mut on_disk: Vec<String> = std::fs::read_dir(fixtures_dir())
        .unwrap()
        .filter_map(|e| {
            let name = e.unwrap().file_name().to_string_lossy().into_owned();
            name.ends_with(".json").then_some(name)
        })
        .collect();
    on_disk.sort();
    let mut want = listed.clone();
    want.sort();
    assert_eq!(
        on_disk, want,
        "every project in tests/fixtures must be in the manifest"
    );

    for project in &listed {
        let render = fixtures_dir()
            .join("renders")
            .join(project.replace(".json", ".wav"));
        assert!(
            render.is_file(),
            "{project} has no reference render at {}",
            render.display()
        );
    }
}

fn db(v: f32) -> f32 {
    20.0 * v.max(1e-12).log10()
}
