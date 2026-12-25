use std::path::PathBuf;
use std::time::Duration;

use applause_speech::{Body, Coming, Line};
use serde_json::json;

use super::*;
use crate::kit::{onnx, rms, sung};
use crate::play::play;

fn config() -> Json {
    let letters = "abdefhijklmnoprstuvwzæðŋɐɑɔəɚɛɜɡɪɹʃʊʌʒˈˌː ,.?^$_";
    let map = letters.chars().enumerate();
    let map: serde_json::Map<_, _> = map.map(|(i, c)| (c.to_string(), json!([i + 1]))).collect();
    json!({
        "audio": {"sample_rate": 22050},
        "espeak": {"voice": "en-us"},
        "language": {"family": "en", "name_english": "English"},
        "phoneme_type": "espeak",
        "phoneme_id_map": map,
    })
}

fn voice(folder: &Path, network: &[u8], config: &str) -> PathBuf {
    let path = folder.join("en_US-nobody-low.onnx");
    std::fs::write(&path, network).unwrap();
    std::fs::write(folder.join("en_US-nobody-low.onnx.json"), config).unwrap();
    path
}

fn refused(path: &Path) -> String {
    crate::open(path).err().expect("it should not open")
}

#[test]
fn a_network_in_this_form_speaks_and_sings() {
    let folder = tempfile::tempdir().unwrap();
    let path = voice(folder.path(), &onnx::piper(), &config().to_string());
    let bank = crate::open(&path).unwrap();
    assert_eq!(bank.name(), "nobody (English, low)");
    assert!(bank.speakers().is_empty());
    let names: Vec<&str> = bank.settings().iter().map(|s| s.name).collect();
    assert_eq!(names, ["Variation", "Rhythm variation", "Own melody"]);
    assert!(
        (bank.pitch().unwrap() - 172.3).abs() < 1.0,
        "{:?}",
        bank.pitch()
    );

    let mut own = [0.0; OWN];
    own[2] = 1.0;
    let patience = Duration::from_secs(60);
    let hello = Coming {
        line: applause_speech::say("Hello there."),
        hz: 172.0,
        gap: 0.0,
        free: true,
    };
    let said = play(
        &*bank,
        std::slice::from_ref(&hello),
        &Body::default(),
        &own,
        patience,
    )
    .unwrap();
    assert!(rms(&said.samples) > 0.05);
    assert!((said.samples.len() as f32 / said.rate - hello.line.seconds()).abs() < 0.02);

    // The beside file does as well as the network.
    let beside = path.with_file_name("en_US-nobody-low.onnx.json");
    let again = crate::open(&beside).unwrap();
    let notes = sung(&[(&[(Phoneme::S, 0.1), (Phoneme::AA, 0.5)], 220.0)]);
    let one = play(&*bank, &notes, &Body::default(), &own, patience).unwrap();
    let two = play(&*again, &notes, &Body::default(), &own, patience).unwrap();
    assert!(rms(&one.samples) > 0.05);
    assert!(one.samples == two.samples, "the same song twice");
    assert_eq!(bank.waiting(), 0);
}

#[test]
fn what_is_wrong_with_a_voice_is_said() {
    let folder = tempfile::tempdir().unwrap();
    let (good, right) = (onnx::piper(), config().to_string());
    let open = |network: &[u8], config: &str| refused(&voice(folder.path(), network, config));
    assert!(open(&good, "{").contains("damaged"));
    assert!(open(&good, "{}").contains("letters"));
    assert!(open(b"", &right).contains("damaged or cut short"));
    assert!(open(&good[..good.len() / 2], &right).contains("damaged or cut short"));
    assert!(open(&onnx::kokoro(), &right).contains("not a Piper voice"));
    let mut strange = config();
    strange["audio"]["sample_rate"] = json!(3);
    assert!(open(&good, &strange.to_string()).contains("sample rate"));
    let mut spelled = config();
    spelled["phoneme_type"] = json!("text");
    assert!(open(&good, &spelled.to_string()).contains("reads letters"));
    let alone = folder.path().join("alone.onnx");
    std::fs::write(&alone, &good).unwrap();
    assert!(refused(&alone).contains("alone.onnx.json"));
    assert!(refused(&folder.path().join("gone.onnx.json")).contains("gone"));
}

#[test]
fn a_damaged_network_is_refused_or_silent_and_nothing_worse() {
    let folder = tempfile::tempdir().unwrap();
    let good = onnx::piper();
    let right = config().to_string();
    let mut seed = 1u32;
    let mut random = move |n: usize| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as usize % n
    };
    for round in 0..1000 {
        let mut bad = good.clone();
        match round % 3 {
            0 => bad.truncate(random(good.len())),
            1 => {
                for _ in 0..1 + random(6) {
                    let at = random(bad.len());
                    bad[at] = random(256) as u8;
                }
            }
            _ => {
                let (from, n) = (random(bad.len() - 40), random(40));
                bad.drain(from..from + n);
            }
        }
        let Ok(bank) = crate::open(&voice(folder.path(), &bad, &right)) else {
            continue;
        };
        let notes = sung(&[(&[(Phoneme::S, 0.1), (Phoneme::AA, 0.2)], 220.0)]);
        let patience = Duration::from_secs(60);
        let played = play(&*bank, &notes, &Body::default(), &[0.0; OWN], patience).unwrap();
        assert!(played.samples.iter().all(|s| s.is_finite()));
    }
}

#[test]
fn letters_are_written_as_the_voice_learned_them() {
    let letters = Letters::read(&config()).unwrap();
    let name = |id: i32| {
        let of = |(l, ids): (&String, &Vec<i32>)| (ids[0] == id).then(|| l.clone());
        letters.ids.iter().find_map(of).unwrap()
    };
    let spell = |line: &Line| {
        let spelled = letters.spell(&Phrase::of(line.phones.clone(), [0.0; OWN]));
        assert_eq!(spelled.ids.len(), spelled.of.len());
        spelled
            .ids
            .iter()
            .map(|&i| name(i))
            .filter(|l| l != "_")
            .collect::<String>()
    };
    assert_eq!(spell(&applause_speech::say("The bird.")), "^ðə bˈɜːd.$");
    let mut german = config();
    german["espeak"]["voice"] = json!("de");
    german["language"]["family"] = json!("de");
    let letters = Letters::read(&german).unwrap();
    assert_eq!(letters.accent, Accent::Long);
    let e = Phone::new(Phoneme::E).stressed(Stress::First);
    assert_eq!(letters.accent.written(&e), "eː");
}
