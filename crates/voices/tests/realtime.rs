//! **Nothing is allocated where the sound is made**, and what it all costs: the
//! limits are many times what was measured, so that only something gone badly
//! wrong trips them.
//!
//! Its own binary, because it installs a counting global allocator. The voices
//! are stand-ins made here: one of each way of making sound, joined up
//! recordings and phrases worked out beforehand.

#[path = "../src/kit/statistics.rs"]
mod statistics;

use std::path::Path;
use std::time::{Duration, Instant};

use applause_rt::alloc::{count_allocs, CountingAllocator};
use applause_speech::{voice::OWN, Body, Coming, Line, Now, Phone, Phoneme as P};

#[global_allocator]
static ALLOC: CountingAllocator = CountingAllocator::system();

/// The resonances of the five Japanese vowels.
const VOWELS: [[f32; 3]; 5] = [
    [800.0, 1250.0, 2600.0],
    [300.0, 2300.0, 3000.0],
    [340.0, 1150.0, 2300.0],
    [480.0, 1950.0, 2600.0],
    [480.0, 820.0, 2500.0],
];

/// A folder of a few syllables, all the same hum.
fn syllables(folder: &Path) {
    let hum: Vec<f32> = (0..44_100)
        .map(|i| 0.4 * (1.0 - 2.0 * (i as f32 * 220.0 / 44_100.0).fract()))
        .collect();
    applause_audio_file::write(&folder.join("a.wav"), &hum, 44_100).unwrap();
    let each = "あいうえおまさたなら".chars();
    let list: String = each
        .map(|c| format!("a.wav={c},50,120,100,60,30\n"))
        .collect();
    std::fs::write(folder.join("oto.ini"), list).unwrap();
}

fn song(notes: usize) -> Vec<Coming> {
    let one = |i: usize| {
        let consonant = [P::M, P::S, P::T, P::N, P::L][i % 5];
        let vowel = [P::AA, P::IY, P::UW][i % 3];
        let mut phones = vec![Phone::new(consonant), Phone::new(vowel)];
        phones[0].long = 0.08;
        phones[1].long = 0.32;
        Coming {
            line: Line {
                phones,
                ..Line::default()
            },
            hz: 200.0 * 2f32.powf((i % 8) as f32 / 12.0),
            gap: 0.0,
            free: false,
        }
    };
    (0..notes).map(one).collect()
}

#[test]
fn speaking_allocates_nothing_and_costs_next_to_nothing() {
    let folder = tempfile::tempdir().unwrap();
    let flite = folder.path().join("small.flitevox");
    let hts = folder.path().join("small.htsvoice");
    let bank = folder.path().join("bank");
    std::fs::create_dir(&bank).unwrap();
    syllables(&bank);
    std::fs::write(&flite, statistics::flite(true)).unwrap();
    std::fs::write(&hts, statistics::hts(false)).unwrap();
    for path in [bank, flite, hts] {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let began = Instant::now();
        let bank = applause_voices::open(&path).unwrap();
        let opened = began.elapsed();
        let song = song(40);
        let own = [0.5; OWN];
        let began = Instant::now();
        bank.expect(&song, &Body::default(), &own);
        while bank.waiting() > 0 {
            assert!(
                began.elapsed() < Duration::from_secs(120),
                "{name} is never ready"
            );
            std::thread::sleep(Duration::from_micros(200));
        }
        let ready = began.elapsed();
        let mut speaker = bank.speaker();
        let rate = speaker.rate(&Body::default(), &own);
        let mut out = vec![0.0f32; (0.0025 * rate) as usize];
        let (mut spent, mut samples, mut loudest) = (Duration::ZERO, 0, 0.0f32);
        speaker.begin();
        for (i, coming) in song.iter().enumerate() {
            let key = coming.line.key();
            let body = Body {
                breath: (i % 3) as f32 * 0.3,
                rough: (i % 4) as f32 * 0.2,
                size: 0.8 + (i % 5) as f32 * 0.1,
                ..Body::default()
            };
            for piece in 0..160 {
                let t = piece as f32 * 0.0025;
                let at = usize::from(t >= 0.08);
                let begins = at as f32 * 0.08;
                let now = Now {
                    phones: &coming.line.phones,
                    melody: &coming.line.melody,
                    key,
                    joined: i > 0,
                    free: false,
                    at,
                    into: t - begins,
                    left: if at == 0 { 0.08 - t } else { 0.4 - t },
                    hz: [coming.hz; 2],
                    loud: [1.0; 2],
                    body,
                    own: &own,
                };
                let began = Instant::now();
                let ((), report) = count_allocs(|| speaker.speak(&now, &mut out));
                spent += began.elapsed();
                samples += out.len();
                assert_eq!(report.count, 0, "{name} allocated: {report}");
                loudest = out.iter().fold(loudest, |m, s| m.max(s.abs()));
            }
        }
        let each = spent.as_nanos() as f32 / samples as f32;
        println!("{name}: open {opened:?}, 16 s worked out in {ready:?}, {each:.0} ns a sample");
        assert!(loudest > 0.05, "{name} is silent");
        assert!(opened < Duration::from_secs(5) && ready < Duration::from_secs(60));
        assert!(each < 10_000.0, "{name}: {each} ns a sample");
    }
}
