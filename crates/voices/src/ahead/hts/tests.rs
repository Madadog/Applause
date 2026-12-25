use std::time::Duration;

use applause_speech::{voice::OWN, Body, Phoneme};

use super::*;
use crate::kit::{pitch_of, rms, statistics, sung, vowel_of, worst_corner};
use crate::play::play;
use Phoneme as P;

#[test]
fn patterns_are_looked_for_as_they_are_written() {
    let text = b"k^ae-p+t=ax@3_1/A:-12+2+14/J:6+5-2";
    for yes in [
        "*-p+*",
        "k^*",
        "*/A:-??+*",
        "*",
        "*-2",
        "*@?_1/*",
        "k*2",
        "*+1?/J:*",
    ] {
        assert!(alike(text, yes.as_bytes()), "{yes}");
    }
    for no in ["*-t+*", "ae^*", "*/A:-?+*", "", "p", "*-2?", "*=a@*"] {
        assert!(!alike(text, no.as_bytes()), "{no}");
    }
    assert!(alike(b"", b"**") && !alike(b"", b"?"));
}

#[test]
fn more_time_goes_where_there_is_most_room_for_it() {
    let usual = [[10.0, 4.0], [12.0, 40.0], [10.0, 4.0]];
    assert_eq!(fit(&usual, 32.0), [10.0, 12.0, 10.0]);
    assert_eq!(fit(&usual, 80.0), [14.0, 52.0, 14.0]);
    assert_eq!(fit(&usual, 16.0), [5.0, 6.0, 5.0]);
}

#[test]
fn both_languages_speak_and_sing_in_tune_and_in_time() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("nobody.htsvoice");
    for japanese in [false, true] {
        std::fs::write(&path, statistics::hts(japanese)).unwrap();
        let bank = crate::open(&path).unwrap();
        assert_eq!(bank.name(), "nobody");
        let pitch = bank.pitch().unwrap();
        assert!((pitch - 130.0).abs() < 1.0, "{pitch}");
        let notes = sung(&[
            (&[(P::S, 0.08), (P::AA, 0.8)], 220.0),
            (&[(P::N, 0.06), (P::IY, 0.8)], 330.0),
        ]);
        let own = [0.0; OWN];
        let patience = Duration::from_secs(60);
        let out = play(&*bank, &notes, &Body::default(), &own, patience).unwrap();
        let rate = out.rate;
        let at = |s: f32| &out.samples[(s * rate) as usize..((s + 0.3) * rate) as usize];
        let first = out.starts[0][0] as f32 / rate;
        for (from, hz, vowel) in [(first + 0.4, 220.0, 0), (first + 1.3, 330.0, 1)] {
            let found = pitch_of(at(from), rate);
            assert!((found / hz - 1.0).abs() < 0.008, "{found} for {hz}");
            assert_eq!(vowel_of(at(from), rate), vowel);
            assert!(rms(at(from)) > 0.05);
        }
        assert!(worst_corner(&out.samples).0 < 6.0);
    }
}

#[test]
fn how_long_it_takes_is_its_own_or_as_told() {
    for japanese in [false, true] {
        let voice = read(&statistics::hts(japanese)).unwrap().unwrap();
        let mut phrase = Phrase::of([P::S, P::AY, P::N].map(Phone::new).to_vec(), [0.0; OWN]);
        phrase.phones.iter_mut().for_each(|p| p.long = 0.2);
        let free = voice.phrase(&phrase, &|| true).unwrap();
        let rate = voice.rate;
        let long = |said: &Said, k: usize| (said.starts[k + 1] - said.starts[k]) as f32 / rate;
        let all: f32 = (0..3).map(|k| long(&free, k)).sum();
        assert!((all - 0.6).abs() < 0.011, "{all}");
        phrase.free = false;
        phrase.phones[1].long = 1.0;
        phrase.hz = vec![[200.0, 200.0], [200.0, 300.0], [300.0, 300.0]];
        let sung = voice.phrase(&phrase, &|| true).unwrap();
        for (k, want) in [0.2, 1.0, 0.2].into_iter().enumerate() {
            assert!((long(&sung, k) - want).abs() < 0.011, "{}", long(&sung, k));
        }
        let pitch = sung.pitch.unwrap();
        let at = |s: usize| pitch[(s as f32 / rate / crate::sound::HOP) as usize];
        assert_eq!(at(sung.starts[0] + 800), 0.0);
        let middle = at(sung.starts[1] + (0.5 * rate) as usize);
        assert!((middle - 250.0).abs() < 2.0, "{middle}");
        assert!(voice.phrase(&phrase, &|| false).is_none());
        for phones in [vec![], vec![Phone::new(P::SIL); 3], vec![Phone::new(P::ZH)]] {
            let one = voice
                .phrase(&Phrase::of(phones, [0.0; OWN]), &|| true)
                .unwrap();
            assert!(one.samples.iter().all(|s| s.is_finite()));
        }
    }
}

#[test]
fn bad_files_are_refused_or_do_no_harm() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("bad.htsvoice");
    let refused = |data: &[u8]| {
        std::fs::write(&path, data).unwrap();
        crate::open(&path).err().unwrap_or_default()
    };
    assert_eq!(refused(b"RIFF"), "bad.htsvoice is not an HTS voice");
    let good = statistics::hts(false);
    for cut in (10..good.len() - 1).step_by(211) {
        assert_eq!(
            refused(&good[..cut]),
            "bad.htsvoice is damaged, or cut short"
        );
    }
    let instead = |from: &str, to: &str| {
        let text: Vec<u8> = good.clone();
        let at = text
            .windows(from.len())
            .position(|w| w == from.as_bytes())
            .unwrap();
        [&text[..at], to.as_bytes(), &text[at + from.len()..]].concat()
    };
    let other = refused(&instead("HTS_TTS_ENG", "HTS_TTS_POR"));
    assert!(other.contains("neither English nor Japanese"), "{other}");
    let other = refused(&instead("ALPHA=0.42", "ALPHA=0.42,GAMMA=3"));
    assert!(other.contains("line spectral pairs"), "{other}");

    let mut seed = 7u32;
    let mut random = move |n: usize| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as usize % n
    };
    let mut phrase = Phrase::of([P::S, P::AA, P::N].map(Phone::new).to_vec(), [0.0; OWN]);
    phrase.phones.iter_mut().for_each(|p| p.long = 0.1);
    let head = good.windows(7).position(|w| w == b"[DATA]\n").unwrap();
    let mut opened = 0;
    for i in 0..6000 {
        let mut bad = good.clone();
        for _ in 0..=random(3) {
            let at = if i % 3 == 0 {
                random(head)
            } else {
                random(bad.len())
            };
            bad[at] = match random(3) {
                0 => random(256) as u8,
                _ => b"0123456789-,{}\"* \n"[random(18)],
            };
        }
        let Some(Ok(voice)) = read(&bad) else {
            continue;
        };
        opened += 1;
        if opened % 20 == 0 {
            let said = voice.phrase(&phrase, &|| true).unwrap();
            assert!(said.samples.len() < 2_000_000, "{}", said.samples.len());
        }
    }
    assert!(opened > 1000, "{opened}");
}
