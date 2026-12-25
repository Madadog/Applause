//! **Voices from real files, through the whole instrument**, beside the
//! generators it has of its own: for whoever has some. Every file and folder in
//! `APPLAUSE_VOICES` sings a line at the same level as the others, in tune and in
//! time. With `APPLAUSE_LISTEN` set to a folder, what they sang is written there.
//!
//! ```text
//! APPLAUSE_VOICES=/some/folder CARGO_PROFILE_TEST_OPT_LEVEL=3 \
//!     cargo test -p applause-dsp --test speech_voices -- --ignored --nocapture
//! ```

mod speaking;
#[path = "../../voices/src/kit/statistics.rs"]
mod statistics;

use applause_dsp_shared as _;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use applause_dsp::speech::params::param as p;
use applause_dsp::speech::script::Script;
use applause_dsp::speech::throat::{FROM_FILE, GENERATORS};
use applause_dsp::speech::SpeechSynth;
use applause_plugin::Plugin;
use speaking::{cents, loud, pitch, Stage, Sung};

const RATE: f64 = 48_000.0;

/// The resonances of the five Japanese vowels, for the stand-ins.
const VOWELS: [[f32; 3]; 5] = [
    [800.0, 1250.0, 2600.0],
    [300.0, 2300.0, 3000.0],
    [340.0, 1150.0, 2300.0],
    [480.0, 1950.0, 2600.0],
    [480.0, 820.0, 2500.0],
];

/// Each syllable with a held vowel, so that there is something to measure.
fn line() -> [Sung; 6] {
    [
        Sung(0.5, 0.5, 57, "lo-"),
        Sung(1.0, 0.5, 59, "ver"),
        Sung(1.5, 1.0, 61, "come"),
        Sung(2.5, 0.5, 64, "home"),
        Sung(3.0, 0.5, 62, "to"),
        Sung(3.5, 1.5, 57, "me"),
    ]
}

/// The whole line, as a session has it played.
fn whole() -> Stage {
    Stage {
        long: 5.5,
        ..Stage::default()
    }
}

/// The line as it is played on `stage`, by a voice that has been told of all of
/// it and is ready.
fn sing(
    line: &[Sung],
    generator: usize,
    file: Option<&PathBuf>,
    stage: &Stage,
) -> (Vec<f32>, Duration) {
    let mut s = SpeechSynth::new();
    s.prepare(RATE as f32, 256);
    let mut script = Script::default();
    script.voice = file.cloned();
    let sets = [(p::GENERATOR, generator as f32), (p::MODE, 1.0)];
    s.load(&sets, &script);
    let began = Instant::now();
    if file.is_some() {
        // Once to be told what is coming, and then for real.
        whole().play_on(&mut s, line);
        let desk = s.takes_state().unwrap();
        while desk.waiting() > 0 {
            assert!(began.elapsed() < Duration::from_secs(300), "never ready");
            std::thread::sleep(Duration::from_millis(5));
        }
        s.all_notes_off();
    }
    let ready = began.elapsed();
    (stage.play_on(&mut s, line), ready)
}

/// The middle of a note, where its vowel is.
fn held<'a>(out: &'a [f32], n: &Sung) -> &'a [f32] {
    let at = |s: f64| (s * RATE) as usize;
    &out[at(n.0 + 0.45 * n.1)..at(n.0 + 0.85 * n.1)]
}

/// Whatever voice comes from a file, every syllable of a song is heard from it:
/// the first, those that are sung on from another, and those after a rest. With
/// a stand-in of each kind, so that it needs no voice.
#[test]
fn every_note_of_a_song_is_heard_from_a_file() {
    let folder = tempfile::tempdir().unwrap();
    let flite = folder.path().join("small.flitevox");
    let hts = folder.path().join("small.htsvoice");
    std::fs::write(&flite, statistics::flite(true)).unwrap();
    std::fs::write(&hts, statistics::hts(false)).unwrap();
    // They have five sounds.
    let line = [
        Sung(0.5, 0.5, 57, "not"),
        Sung(1.0, 0.5, 59, "see"),
        Sung(1.5, 1.0, 61, "knee"),
        Sung(2.5, 0.5, 62, "tee"),
        Sung(3.5, 1.5, 57, "neat"),
    ];
    for file in [flite, hts] {
        // As a song, by hand, and as a song from the middle of it.
        for (told, from) in [(true, 0.0), (false, 0.0), (true, 2.2)] {
            let stage = Stage {
                told,
                from,
                ..whole()
            };
            let (out, _) = sing(&line, FROM_FILE, Some(&file), &stage);
            let silent: Vec<_> = (line.iter())
                .filter(|n| n.0 > from)
                .map(|n| Sung(n.0 - from, n.1, n.2, n.3))
                .filter(|n| loud(held(&out, n)) < 0.01)
                .map(|n| n.3)
                .collect();
            let name = file.file_name();
            assert!(
                silent.is_empty(),
                "{name:?}, told {told}, from {from}: {silent:?} silent"
            );
        }
    }
}

#[test]
#[ignore = "needs voices: see the top of the file"]
fn voices_from_files_are_as_loud_as_the_others_and_in_tune() {
    let folder = std::env::var_os("APPLAUSE_VOICES").expect("APPLAUSE_VOICES is not set");
    let listen = std::env::var_os("APPLAUSE_LISTEN").map(PathBuf::from);
    let mut files: Vec<PathBuf> = std::fs::read_dir(folder)
        .expect("a folder of voices")
        .flatten()
        .map(|e| e.path())
        .filter(|p| !p.to_string_lossy().ends_with(".json"))
        .collect();
    files.sort();
    let own = GENERATORS
        .iter()
        .enumerate()
        .map(|(g, its)| (its.name.to_owned(), g, None));
    let from_files = files.iter().map(|f| {
        let name = f.file_stem().unwrap().to_string_lossy().into_owned();
        (name, FROM_FILE, Some(f))
    });
    let mut levels: Vec<(String, f32, bool)> = Vec::new();
    for (name, generator, file) in own.chain(from_files) {
        let (out, ready) = sing(&line(), generator, file, &whole());
        let mut each: Vec<f32> = line().iter().map(|n| loud(held(&out, n))).collect();
        each.sort_by(f32::total_cmp);
        let level = 20.0 * ((each[2] + each[3]) / 2.0).max(1e-6).log10();
        let off = line().map(|n| {
            let hz = 440.0 * 2f64.powf((f64::from(n.2) - 69.0) / 12.0);
            cents(pitch(held(&out, &n), hz, RATE), hz).abs()
        });
        let mut sorted = off;
        sorted.sort_by(f64::total_cmp);
        println!(
            "{level:6.1} dB, {:5.1} cents off in the middle, {:5.1} at worst, ready in {ready:.1?}: \
             {name}",
            sorted[2], sorted[5]
        );
        if let Some(to) = &listen {
            let name: String = name.replace(' ', "-").to_lowercase();
            applause_audio_file::write(&to.join(format!("{name}.wav")), &out, RATE as u32).unwrap();
        }
        if file.is_some() {
            assert!(sorted[2] < 12.0, "{name} is {off:?} cents off");
        }
        levels.push((name, level, file.is_some()));
    }
    let mut own: Vec<f32> = levels.iter().filter(|l| !l.2).map(|l| l.1).collect();
    own.sort_by(f32::total_cmp);
    let usual = own[own.len() / 2];
    for (name, level, _) in levels.iter().filter(|l| l.2) {
        assert!(
            (level - usual).abs() < 8.0,
            "{name}: {level} dB against {usual} dB"
        );
    }
}
