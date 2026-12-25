//! The same with real voices, for whoever has some: every file and folder in
//! `APPLAUSE_VOICES` is opened, speaks and sings, and what came out is measured.
//!
//! ```text
//! APPLAUSE_VOICES=/some/folder CARGO_PROFILE_TEST_OPT_LEVEL=3 \
//!     cargo test -p applause-voices --test real -- --ignored --nocapture
//! ```

use std::path::PathBuf;
use std::time::{Duration, Instant};

use applause_speech::{voice::OWN, Bank, Body, Coming, Line, Phone, Phoneme as P, Stress};
use applause_voices::play::{play, Played};

fn voices() -> Vec<PathBuf> {
    let folder = std::env::var_os("APPLAUSE_VOICES").expect("APPLAUSE_VOICES is not set");
    let all = std::fs::read_dir(folder).expect("a folder of voices");
    let mut out: Vec<PathBuf> = all
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            !matches!(
                p.extension().and_then(|e| e.to_str()),
                Some("json" | "bin" | "txt")
            )
        })
        .collect();
    out.sort();
    out
}

fn usual(bank: &dyn Bank) -> [f32; OWN] {
    let mut own = [0.0; OWN];
    for (o, s) in own.iter_mut().zip(bank.settings()) {
        *o = s.usual;
    }
    own
}

fn said(bank: &dyn Bank, lines: &[Coming]) -> Played {
    play(
        bank,
        lines,
        &Body::default(),
        &usual(bank),
        Duration::from_secs(300),
    )
    .unwrap()
}

fn syllable(consonant: P, vowel: P, long: f32) -> Line {
    let c = Phone::new(consonant);
    let mut v = Phone::new(vowel).stressed(Stress::First);
    v.long = long;
    Line {
        phones: vec![c, v],
        ..Line::default()
    }
}

/// How periodic a stretch of it is at this pitch, 0 to 1, times how loud.
fn voiced(s: &[f32], rate: f32, hz: f32) -> f32 {
    let lag = (rate / hz).round() as usize;
    let n = s.len().saturating_sub(lag);
    let dot = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f32>();
    let (a, b) = (&s[..n], &s[lag..lag + n]);
    let like = dot(a, b) / (dot(a, a) * dot(b, b)).sqrt().max(1e-9);
    like.max(0.0) * (dot(a, a) / n.max(1) as f32).sqrt()
}

#[test]
#[ignore = "needs voices: see the top of the file"]
fn a_sung_vowel_begins_on_its_beat() {
    for path in voices() {
        let bank = applause_voices::open(&path).unwrap();
        let mut off = Vec::new();
        for c in [P::S, P::SH, P::F, P::T, P::K, P::P, P::CH] {
            for v in [P::AA, P::IY, P::OW, P::EH] {
                let lines: Vec<Coming> = (0..4)
                    .map(|i| Coming {
                        line: syllable(c, v, 0.45),
                        hz: 200.0,
                        gap: if i == 0 { 0.1 } else { 0.0 },
                        free: false,
                    })
                    .collect();
                let out = said(bank.as_ref(), &lines);
                let n = (out.rate * 0.02) as usize;
                for starts in &out.starts {
                    // Looked for from the middle of the vowel backwards.
                    let middle = (starts[1] + starts[2]) / 2;
                    let loud = voiced(&out.samples[middle..middle + n], out.rate, 200.0);
                    let mut at = middle;
                    while at > starts[0]
                        && voiced(&out.samples[at - n / 2..at + n / 2], out.rate, 200.0)
                            > 0.3 * loud
                    {
                        at -= n / 10;
                    }
                    let late = (at as f32 - starts[1] as f32) * 1000.0 / out.rate;
                    if late.abs() > 60.0 {
                        println!(
                            "  {c:?} {v:?} {late:+.0} ms at {:.2} s",
                            at as f32 / out.rate
                        );
                    }
                    off.push(late);
                }
            }
        }
        off.sort_by(f32::total_cmp);
        let q = |f: f32| off[((off.len() - 1) as f32 * f) as usize];
        println!(
            "{}: the voice comes in {:+.0} ms from the beat in the middle, {:+.0} to {:+.0} for eight in ten",
            bank.name(),
            q(0.5),
            q(0.1),
            q(0.9)
        );
    }
}

#[test]
#[ignore = "needs voices: see the top of the file"]
fn what_it_costs() {
    let text =
        "The birch canoe slid on the smooth planks, and then it went back to the river again.";
    for path in voices() {
        let began = Instant::now();
        let bank = applause_voices::open(&path).unwrap();
        let opened = began.elapsed();
        let line = Coming {
            line: applause_speech::say(text),
            hz: bank.pitch().unwrap_or(150.0),
            gap: 0.0,
            free: true,
        };
        let began = Instant::now();
        bank.expect(
            std::slice::from_ref(&line),
            &Body::default(),
            &usual(bank.as_ref()),
        );
        while bank.waiting() > 0 {
            std::thread::sleep(Duration::from_micros(200));
        }
        let ready = began.elapsed();
        // Once it is ready, playing it is all there is to it.
        let began = Instant::now();
        let out = said(bank.as_ref(), &[line]);
        let played = began.elapsed();
        let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
        let memory = status
            .lines()
            .filter(|l| l.starts_with("VmHWM") || l.starts_with("VmRSS"));
        println!(
            "{}: opened in {opened:.0?}, {:.1} s of speech ready in {ready:.0?}, played at {:.0} ns a sample; {}",
            bank.name(),
            out.samples.len() as f32 / out.rate,
            played.as_nanos() as f32 / out.samples.len() as f32,
            memory.collect::<Vec<_>>().join(", ").replace(['\t', ' '], "")
        );
    }
}
