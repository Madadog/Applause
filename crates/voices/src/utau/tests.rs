use std::path::Path;
use std::time::Duration;

use applause_speech::{voice::OWN, Body, Phoneme as P};

use super::*;
use crate::kit::{loud_from, pitch_of, rms, sing, sung, vowel_of, worst_corner, Part};
use crate::play::play;

const RATE: f32 = 44_100.0;

/// A bank of single syllables, in kana, its lists in Shift-JIS.
fn single_syllables(folder: &Path) {
    let mut oto = Vec::new();
    let kana = |s: &str| {
        // Enough of Shift-JIS for hiragana.
        s.chars()
            .flat_map(|c| [0x82u8, (c as u32 - 0x3041 + 0x9f) as u8])
            .collect::<Vec<u8>>()
    };
    let rows = [
        ("あいうえお", None),
        ("さすせそ", Some(Part::Hiss)),
        ("まみむめも", Some(Part::Hum)),
        ("かきくけこ", Some(Part::Burst)),
    ];
    for (r, (row, start)) in rows.into_iter().enumerate() {
        for c in row.chars() {
            let v = "あいうえお"
                .chars()
                .zip(row.chars())
                .position(|(_, k)| k == c)
                .unwrap();
            // There is no "si" among them.
            let v = if r == 1 && v > 0 { v + 1 } else { v };
            let mut parts = vec![(Part::Shut, 0.05)];
            let lead = match start {
                None => 0.01,
                Some(Part::Burst) => {
                    parts.extend([(Part::Shut, 0.05), (Part::Burst, 0.02)]);
                    0.07
                }
                Some(p) => {
                    parts.push((p, 0.1));
                    0.1
                }
            };
            parts.push((Part::Vowel(v), 0.6));
            let wave = sing(RATE, 170.0 + 10.0 * v as f32, &parts);
            let file = format!("{r}{v}.wav");
            applause_audio_file::write(&folder.join(&file), &wave, RATE as u32).unwrap();
            oto.extend(format!("{file}=").bytes());
            oto.extend(kana(&c.to_string()));
            oto.extend(
                format!(
                    ",50,{},-{},{},20\r\n",
                    lead * 1000.0 + 80.0,
                    lead * 1000.0 + 560.0,
                    lead * 1000.0
                )
                .bytes(),
            );
        }
    }
    std::fs::write(folder.join("oto.ini"), oto).unwrap();
    std::fs::write(folder.join("character.txt"), b"name=\x82\xa9\x82\xe7\r\n").unwrap();
}

fn patience() -> Duration {
    Duration::from_secs(60)
}

#[test]
fn any_file_of_a_bank_stands_for_the_bank() {
    let folder = tempfile::tempdir().unwrap();
    single_syllables(folder.path());
    for file in ["oto.ini", "Character.txt", "r0.wav"] {
        let path = folder.path().join(file);
        if !path.exists() {
            std::fs::write(&path, b"").unwrap();
        }
        assert_eq!(crate::open(&path).unwrap().name(), "から", "{file}");
    }
    // And not where there is no bank.
    let other = tempfile::tempdir().unwrap();
    let path = other.path().join("notes.txt");
    std::fs::write(&path, b"").unwrap();
    let said = crate::open(&path).err().unwrap();
    assert_eq!(said, "notes.txt is not a voice of a kind known here");
}

#[test]
fn a_bank_of_syllables_sings_in_tune_and_in_time() {
    let folder = tempfile::tempdir().unwrap();
    single_syllables(folder.path());
    let bank = crate::open(&folder.path().join("oto.ini")).unwrap();
    assert_eq!(bank.name(), "から");
    let notes = sung(&[
        (&[(P::S, 0.12), (P::AA, 0.4)], 220.0),
        (&[(P::K, 0.08), (P::UW, 0.4)], 246.94),
        (&[(P::M, 0.1), (P::IY, 0.4)], 293.66),
        (&[(P::EH, 0.5)], 440.0),
        (&[(P::OW, 1.4)], 196.0),
    ]);
    let out = play(
        bank.as_ref(),
        &notes,
        &Body::default(),
        &[0.0; OWN],
        patience(),
    )
    .unwrap();
    let s = &out.samples;
    for (i, (vowel, hz)) in [(0, 220.0), (2, 246.94), (1, 293.66), (3, 440.0), (4, 196.0)]
        .into_iter()
        .enumerate()
    {
        let from = out.starts[i][out.starts[i].len() - 2];
        let middle = &s[from + 5000..from + 14_000];
        let cents = 1200.0 * (pitch_of(middle, out.rate) / hz).log2();
        assert!(cents.abs() < 6.0, "note {i} is {cents} cents off");
        assert_eq!(vowel_of(middle, out.rate), vowel, "note {i}");
        let level = rms(middle) / crate::sound::LEVEL;
        assert!((0.6..1.6).contains(&level), "note {i}: {level}");
    }
    // The second half of the last vowel, which is two.
    let end = s.len();
    assert_eq!(vowel_of(&s[end - 5000..end - 1500], out.rate), 2);
    // k: shut, and then the vowel on the beat.
    let k = out.starts[1][0];
    assert!(
        rms(&s[k + 1500..k + 2500]) < 0.03,
        "{}",
        rms(&s[k + 1500..k + 2500])
    );
    let late = loud_from(s, out.rate, k + 1200) as f32 - out.starts[1][1] as f32;
    assert!(
        (late / out.rate).abs() < 0.012,
        "{} ms",
        late * 1000.0 / out.rate
    );
    let (worst, at) = worst_corner(s);
    assert!(worst < 8.0, "a click {worst} at {at}");
}

#[test]
fn what_was_recorded_after_a_vowel_is_used_after_it() {
    let folder = tempfile::tempdir().unwrap();
    let wave = sing(
        RATE,
        200.0,
        &[
            (Part::Vowel(0), 0.5),
            (Part::Hum, 0.1),
            (Part::Vowel(1), 0.5),
        ],
    );
    applause_audio_file::write(&folder.path().join("_ami.wav"), &wave, RATE as u32).unwrap();
    std::fs::write(
        folder.path().join("oto.ini"),
        "_ami.wav=- a,0,50,-400,10,10\n_ami.wav=a mi,300,400,-700,300,80\n\
         _ami.wav=- mi,500,200,-500,100,10\n_ami.wav=a -,400,90,-100,90,10\n\
         _ami.wav=- ma,0,50,-400,10,10\n_ami.wav=- mo,0,50,-400,10,10\n",
    )
    .unwrap();
    let bank = open(folder.path()).unwrap();
    let lines = sung(&[
        (&[(P::AA, 0.4)], 200.0),
        (&[(P::M, 0.09), (P::IY, 0.4)], 200.0),
    ]);
    let phones = |i: usize| &lines[i].line.phones;
    let list: Vec<_> = oto::read(&std::fs::read_to_string(folder.path().join("oto.ini")).unwrap());
    let (_, by_key) = registers(HashMap::new());
    let names = list
        .iter()
        .enumerate()
        .map(|(i, e)| (e.name.clone(), i as u32))
        .collect();
    let singer = Singer {
        rate: RATE,
        units: vec![Unit::default(); 6],
        files: vec![],
        recordings: Shelf::new(1, 1),
        registers: vec![Register::new(&names, &Default::default())],
        by_key,
    };
    assert_eq!(singer.pick(phones(0), 0, None, 0).unwrap().unit, 0);
    let mi = singer.pick(phones(1), 1, Some(P::AA), 0).unwrap();
    assert_eq!((mi.unit, mi.whole, mi.reaches), (1, 1, true));
    assert_eq!(singer.pick(phones(1), 1, None, 0).unwrap().unit, 2);
    assert_eq!(singer.pick(phones(0), 1, None, 0).unwrap().unit, 3);
    let out = play(
        bank.as_ref(),
        &lines,
        &Body::default(),
        &[0.0; OWN],
        patience(),
    )
    .unwrap();
    let mi = out.starts[1][1];
    assert_eq!(vowel_of(&out.samples[mi + 5000..mi + 12_000], RATE), 1);
    assert!(worst_corner(&out.samples).0 < 8.0);
}

#[test]
fn a_bank_with_something_wrong_says_what() {
    let folder = tempfile::tempdir().unwrap();
    let said = |r: Result<Arc<dyn Bank>, String>| r.err().expect("should not open");
    assert!(said(crate::open(&folder.path().join("nothing"))).contains("cannot be opened"));
    assert!(said(crate::open(folder.path())).contains("no voice"));
    let ini = folder.path().join("oto.ini");
    std::fs::write(&ini, "").unwrap();
    assert!(said(crate::open(folder.path())).contains("no oto.ini that lists"));
    std::fs::write(&ini, "a.wav=あ,0,0,0,0,0").unwrap();
    assert!(said(crate::open(folder.path())).contains("recordings"));
    std::fs::write(folder.path().join("a.wav"), b"RIFF").unwrap();
    assert!(said(crate::open(folder.path())).contains("can be read"));
    let wave = sing(RATE, 200.0, &[(Part::Vowel(0), 0.3)]);
    applause_audio_file::write(&folder.path().join("a.wav"), &wave, 44_100).unwrap();
    assert!(said(crate::open(folder.path())).contains("not known here"));
    // Numbers from nowhere are no reason to fall over.
    let mut wild = String::new();
    for (i, name) in "あいうえおかきくけこ".chars().enumerate() {
        wild += &format!(
            "a.wav={name},{},{},{},{},{}\n",
            i * 900,
            -50,
            5 * i,
            3000,
            -1e3
        );
    }
    std::fs::write(&ini, wild).unwrap();
    let bank = crate::open(&ini).unwrap();
    let notes = sung(&[
        (
            &[(P::K, 0.0), (P::AA, 0.3), (P::SIL, 0.1), (P::T, 0.02)],
            5.0,
        ),
        (&[(P::ER, 0.001)], 9000.0),
    ]);
    let out = play(
        bank.as_ref(),
        &notes,
        &Body::default(),
        &[0.0; OWN],
        patience(),
    )
    .unwrap();
    assert!(out.samples.iter().all(|s| s.is_finite()));
}

#[test]
fn a_damaged_bank_does_no_harm() {
    let folder = tempfile::tempdir().unwrap();
    let wave = sing(RATE, 170.0, &[(Part::Hum, 0.1), (Part::Vowel(0), 0.4)]);
    let at = |name: &str| folder.path().join(name);
    applause_audio_file::write(&at("a.wav"), &wave, RATE as u32).unwrap();
    let mut frq = b"FREQ0003".to_vec();
    frq.extend(256i32.to_le_bytes());
    frq.extend(170f64.to_le_bytes());
    frq.extend([0; 16]);
    frq.extend(86i32.to_le_bytes());
    frq.extend(
        (0..86)
            .flat_map(|_| [170f64, 0.5])
            .flat_map(f64::to_le_bytes),
    );
    let files: [(&str, Vec<u8>); 4] = [
        ("a.wav", std::fs::read(at("a.wav")).unwrap()),
        ("a_wav.frq", frq),
        (
            "oto.ini",
"a.wav=ま,50,120,-450,60,30\na.wav=- あ,100,90,100,40,20\na.wav=a あ,120,90,-300,60,30\n\
             a.wav=い,100,90,100,40,20\na.wav=う,90,90,100,40,20\na.wav=え,80,90,100,40,20\n"
                .into(),
        ),
        ("prefix.map", b"C4\t\t_high\nC3\t\t\n".to_vec()),
    ];
    let mut seed = 7u32;
    let mut random = move |n: usize| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as usize % n
    };
    let notes = sung(&[
        (&[(P::M, 0.05), (P::AA, 0.1)], 200.0),
        (&[(P::AA, 0.1)], 400.0),
    ]);
    let mut opened = 0;
    for i in 0..120 {
        let which = i % files.len();
        for (f, (name, good)) in files.iter().enumerate() {
            let mut bad = good.clone();
            if f == which {
                match random(4) {
                    0 => bad.truncate(random(good.len())),
                    _ => {
                        // Mostly near the beginning, where the sizes are.
                        for _ in 0..=random(4) {
                            let most = if random(2) == 0 { 48 } else { bad.len() };
                            let at = random(most.min(bad.len()));
                            bad[at] = match random(2) {
                                0 => random(256) as u8,
                                _ => b"0123456789-,=.\n"[random(15)],
                            };
                        }
                    }
                }
            }
            std::fs::write(at(name), bad).unwrap();
        }
        let Ok(bank) = crate::open(folder.path()) else {
            continue;
        };
        opened += 1;
        let own = [0.0; OWN];
        let out = play(&*bank, &notes, &Body::default(), &own, patience()).unwrap();
        assert!(out.samples.iter().all(|s| s.is_finite()));
    }
    assert!(opened > 60, "{opened}");
}
