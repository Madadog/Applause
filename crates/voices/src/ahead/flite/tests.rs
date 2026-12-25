use std::time::Duration;

use applause_speech::{voice::OWN, Body, Phone};

use super::*;
use crate::kit::{pitch_of, rms, statistics, sung, vowel_of, worst_corner};
use crate::play::play;
use Phoneme as P;

fn voice(bands: bool) -> Voice {
    read(&statistics::flite(bands)).unwrap().unwrap()
}

#[test]
fn every_question_is_understood() {
    let asks = |path: &str| Asks::read(path);
    let state = asks("R:mcep_link.parent.R:segstate.p.lisp_cg_duration");
    assert_eq!(
        (state.what, state.state, state.within),
        (What::StateLong, -1, true)
    );
    let other = asks("R:mcep_link.parent.R:HMMstate.nn.name");
    assert_eq!(
        (other.what, other.state, other.within),
        (What::StateName, 2, false)
    );
    let sound = asks("R:mcep_link.parent.R:segstate.parent.pp.ph_cplace");
    assert_eq!((sound.what, sound.sound), (What::Sound(6), -2));
    let word =
        asks("R:mcep_link.parent.R:segstate.parent.R:SylStructure.parent.parent.R:Word.n.gpos");
    assert_eq!((word.what, word.word), (What::Class, 1));
    // The questions about how long a sound is start from its third.
    let syllable = asks("R:segstate.parent.R:SylStructure.parent.R:Syllable.p.syl_codasize");
    assert_eq!((syllable.what, syllable.syllable), (What::CodaSize, -1));
    for strange in ["", "name.name", "R:Nothing.parent.name", "n.n.n.unheard"] {
        assert_eq!(asks(strange).what, What::Unknown, "{strange}");
    }
}

#[test]
fn answers_come_from_where_the_sound_is() {
    let voice = voice(true);
    let phones = [P::S, P::IY, P::N, P::AA, P::T].map(Phone::new);
    let mut phones = phones.to_vec();
    phones[1].stress = Stress::First;
    phones[2].begins = Phone::SYLLABLE;
    let prose = Prose::of(&phones);
    let mut told = Told::new(&voice, &prose, false);
    told.set(&[0.05; 21]);
    // The middle of "n", of which there are ten moments to a third.
    let at = |path: &str| match told.answer(10, 104, Asks::read(path)) {
        Answer::Text(t) => t.to_owned(),
        Answer::Number(n) => format!("{n:.2}"),
    };
    let sound = "R:mcep_link.parent.R:segstate.parent.";
    let syllable = "R:mcep_link.parent.R:segstate.parent.R:SylStructure.parent.";
    for (path, answer) in [
        ("R:mcep_link.parent.name".to_owned(), "n_2"),
        ("R:mcep_link.parent.R:HMMstate.nn.name".into(), "aa_1"),
        ("R:mcep_link.parent.lisp_cg_duration".into(), "0.05"),
        ("lisp_cg_state_index".into(), "4.00"),
        ("lisp_cg_state_pos".into(), "m"),
        ("lisp_cg_phone_index".into(), "14.00"),
        (format!("{sound}p.name"), "iy"),
        (format!("{sound}pp.ph_ctype"), "f"),
        (format!("{sound}seg_onsetcoda"), "onset"),
        (format!("{sound}syl_initial"), "1"),
        (format!("{syllable}R:Syllable.p.stress"), "1"),
        (format!("{syllable}position_type"), "final"),
        (format!("{syllable}lisp_cg_break"), "4"),
        (format!("{syllable}syl_codasize"), "2.00"),
        (format!("{syllable}R:Syllable.n.stress"), "0"),
        (format!("{syllable}parent.R:Word.p.gpos"), "0"),
        (format!("{syllable}parent.gpos"), "content"),
        ("lisp_cg_position_in_phrase".into(), "0.49"),
    ] {
        assert_eq!(at(&path), answer, "{path}");
    }
}

#[test]
fn it_speaks_and_sings_in_tune_and_in_time() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("small.flitevox");
    for bands in [true, false] {
        std::fs::write(&path, statistics::flite(bands)).unwrap();
        let bank = crate::open(&path).unwrap();
        assert_eq!(bank.name(), "stand-in");
        let pitch = bank.pitch().unwrap();
        assert!((118.0..152.0).contains(&pitch), "{pitch}");
        let notes = sung(&[
            (&[(P::S, 0.08), (P::AA, 0.8)], 220.0),
            (&[(P::N, 0.06), (P::IY, 0.8)], 330.0),
        ]);
        let own = [1.0; OWN];
        let patience = Duration::from_secs(60);
        let out = play(&*bank, &notes, &Body::default(), &own, patience).unwrap();
        let rate = out.rate;
        let at = |s: f32| &out.samples[(s * rate) as usize..((s + 0.3) * rate) as usize];
        let first = out.starts[0][0] as f32 / rate;
        for (from, hz, vowel) in [(first + 0.4, 220.0, 0), (first + 1.3, 330.0, 1)] {
            let found = pitch_of(at(from), rate);
            assert!((found / hz - 1.0).abs() < 0.008, "{found} for {hz}");
            assert_eq!(vowel_of(at(from), rate), vowel);
        }
        assert!(rms(at(first + 0.4)) > 0.05);
        assert!(worst_corner(&out.samples).0 < 6.0);
    }
}

#[test]
fn how_long_it_takes_is_its_own_or_as_told() {
    let voice = voice(true);
    let mut phrase = Phrase::of([P::S, P::AA, P::T].map(Phone::new).to_vec(), [0.0; OWN]);
    phrase.phones.iter_mut().for_each(|p| p.long = 0.15);
    let free = voice.phrase(&phrase, &|| true).unwrap();
    let mut told = phrase.clone();
    told.free = false;
    told.phones[1].long = 1.0;
    told.hz = vec![[200.0, 200.0], [200.0, 200.0], [200.0, 300.0]];
    let sung = voice.phrase(&told, &|| true).unwrap();
    let long = |said: &Said, k: usize| (said.starts[k + 1] - said.starts[k]) as f32 / voice.rate;
    assert!((0..3).all(|k| (long(&free, k) - 0.15).abs() < 0.006));
    assert!((long(&sung, 0) - 0.15).abs() < 0.006 && (long(&sung, 1) - 1.0).abs() < 0.006);
    // A voice says nothing of the pitch where it has none.
    let pitch = sung.pitch.unwrap();
    let at =
        |k: usize| pitch[((sung.starts[k] + 400) as f32 / voice.rate / crate::sound::HOP) as usize];
    assert_eq!((at(0), at(1), at(2)), (0.0, 200.0, 0.0));
    assert!(voice.phrase(&phrase, &|| false).is_none());
    // Nothing to say, and something it has no sound for.
    for phones in [vec![], vec![Phone::new(P::ZH)], vec![Phone::new(P::SIL); 3]] {
        let one = voice
            .phrase(&Phrase::of(phones, [0.0; OWN]), &|| true)
            .unwrap();
        assert!(one.samples.iter().all(|s| s.is_finite()));
    }
}

#[test]
fn bad_files_are_refused_or_do_no_harm() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("bad.flitevox");
    let refused = |data: &[u8]| {
        std::fs::write(&path, data).unwrap();
        crate::open(&path).err().unwrap_or_default()
    };
    assert_eq!(refused(b"RIFF"), "bad.flitevox is not a Flite voice");
    let good = statistics::flite(true);
    for cut in (30..good.len() - 4).step_by(997) {
        assert_eq!(
            refused(&good[..cut]),
            "bad.flitevox is damaged, or cut short"
        );
    }
    // A voice for another language has sounds of its own.
    let mut other = good.clone();
    let states = other
        .windows(8)
        .rposition(|w| w == b"\x04\0\0\0iy\0\0")
        .unwrap();
    other[states + 4..states + 6].copy_from_slice(b"i:");
    assert!(refused(&other).contains("does not speak English"));
    let mut seed = 7u32;
    let mut random = move |n: usize| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as usize % n
    };
    let mut phrase = Phrase::of([P::S, P::AA, P::N].map(Phone::new).to_vec(), [0.0; OWN]);
    phrase.phones.iter_mut().for_each(|p| p.long = 0.1);
    let mut opened = 0;
    for _ in 0..4000 {
        let mut bad = good.clone();
        for _ in 0..=random(4) {
            let at = random(bad.len());
            bad[at] = random(256) as u8;
        }
        let Some(Ok(voice)) = read(&bad) else {
            continue;
        };
        opened += 1;
        if opened % 20 == 0 {
            let said = voice.phrase(&phrase, &|| true).unwrap();
            assert!(said.samples.len() < 100_000);
        }
    }
    assert!(opened > 1000, "{opened}");
}
