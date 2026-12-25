//! Say or sing something with a voice from a file, into a WAV:
//!
//! ```text
//! say VOICE out.wav "Hello, world."
//! say VOICE out.wav "60:500 S AA | 62:500 K UW | 64:900 R AA"
//! ```
//!
//! A key and milliseconds make a note of the sounds after them, in ARPABET, kana or
//! IPA, sung on from the last; `-:200` is a rest. Settings of the voice's own
//! follow as numbers, and `hz=110` is the pitch to speak at.

use std::path::Path;
use std::time::{Duration, Instant};

use applause_speech::{voice::OWN, Body, Coming, Line, Phone, Phoneme, Stress};

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [voice, out, text, rest @ ..] = &args[..] else {
        return Err("say VOICE OUT.wav TEXT [SETTING...]".into());
    };
    let began = Instant::now();
    let bank = applause_voices::open(Path::new(voice))?;
    println!("{} opened in {:.0?}", bank.name(), began.elapsed());
    if !bank.speakers().is_empty() {
        println!("{} speakers", bank.speakers().len());
    }
    let mut own = [0.0; OWN];
    for (i, s) in bank.settings().iter().enumerate() {
        own[i] = rest.get(i).and_then(|v| v.parse().ok()).unwrap_or(s.usual);
        println!("  {} {}..{} = {}", s.name, s.least, s.most, own[i]);
    }
    let hz = rest
        .iter()
        .find_map(|a| a.strip_prefix("hz=")?.parse().ok());
    let lines = match text.contains(':') {
        true => notes(text)?,
        false => vec![Coming {
            line: applause_speech::say(text),
            hz: hz.or(bank.pitch()).unwrap_or(120.0),
            gap: 0.05,
            free: true,
        }],
    };
    let began = Instant::now();
    let wait = Duration::from_secs(300);
    let played = applause_voices::play::play(bank.as_ref(), &lines, &Body::default(), &own, wait)?;
    let seconds = played.samples.len() as f32 / played.rate;
    println!("{seconds:.2} s in {:.0?}", began.elapsed());
    // With room over the peaks, as there is in the instrument.
    let quieter: Vec<f32> = played.samples.iter().map(|s| 0.5 * s).collect();
    applause_audio_file::write(Path::new(out), &quieter, played.rate as u32)
        .map_err(|e| e.to_string())
}

fn notes(text: &str) -> Result<Vec<Coming>, String> {
    let mut out: Vec<Coming> = Vec::new();
    let mut gap = 0.05;
    for note in text.split('|') {
        let mut words = note.split_whitespace();
        let (key, ms) = words
            .next()
            .and_then(|w| w.split_once(':'))
            .ok_or("a note is KEY:MS")?;
        let long = ms.parse::<f32>().map_err(|e| e.to_string())? / 1000.0;
        let Ok(key) = key.parse::<f32>() else {
            gap += long;
            continue;
        };
        let mut phones: Vec<Phone> = Vec::new();
        for word in words {
            if word.chars().all(|c| ('ぁ'..='ー').contains(&c)) {
                phones.extend(applause_speech::say(word).phones);
                continue;
            }
            let name = word.trim_end_matches(['0', '1', '2']);
            let what = Phoneme::from_arpa(name)
                .or_else(|| Phoneme::from_ipa(name).map(|(p, _)| p))
                .ok_or(format!("no sound is called {word}"))?;
            let stress = match word.as_bytes()[word.len() - 1] {
                b'2' => Stress::Second,
                _ if !what.is_vowel() || word.ends_with('0') => Stress::None,
                _ => Stress::First,
            };
            phones.push(Phone::new(what).stressed(stress));
        }
        if let Some(p) = phones.first_mut() {
            p.begins = Phone::WORD | Phone::SYLLABLE;
        }
        // The vowel has what the consonants leave of the note.
        let others = phones
            .iter()
            .filter(|p| !p.what.is_vowel())
            .map(|p| p.long)
            .sum::<f32>();
        for p in phones.iter_mut().filter(|p| p.what.is_vowel()) {
            p.long = (long - others).max(0.05);
        }
        out.push(Coming {
            line: Line {
                phones,
                ..Line::default()
            },
            hz: 440.0 * 2f32.powf((key - 69.0) / 12.0),
            gap: std::mem::take(&mut gap),
            free: false,
        });
    }
    Ok(out)
}
