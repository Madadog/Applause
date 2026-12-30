//! **Hold a string instrument against a recording of a real one.**
//!
//! ```text
//! string_fit play "Electric, Bridge Pickup" notes.txt out.wav 33=9 3=20
//! string_fit compare recording.wav notes.txt "Electric, Bridge Pickup" 33=9
//! ```
//!
//! A line of `notes.txt` is when, which key, how hard (0 to 1), how long, and
//! what is written on the note if anything is: `1.13 40 0.8 2.3 palm`.
//!
//! The first writes what it plays, with any parameters moved, for something
//! else to measure. The second plays the same notes as the recording and says
//! how far off every partial is, in decibels, at four times after the pluck:
//! one line for a note, and then what is off in the same direction over all of
//! them. Each note has one gain for all of it, so how loud the recording is
//! does not matter. Notes to be judged by should not be the ones that settings
//! were found with.

use std::path::Path;

use applause_dsp::strings::instruments::Instrument;
use applause_dsp::strings::StringPlayer;
use applause_plugin::{mark_events, NoteEvent, Plugin};

const RATE: u32 = 48_000;
const BLOCK: usize = 128;

struct Note {
    at: f64,
    key: u8,
    velocity: f32,
    long: f64,
    mark: String,
}

fn notes(file: &str) -> Vec<Note> {
    let text = std::fs::read_to_string(file).expect("a list of notes");
    let lines = text.lines().filter(|l| !l.trim().is_empty());
    lines
        .map(|l| {
            let mut w = l.split_whitespace();
            let mut next = || w.next().unwrap_or_else(|| panic!("too short: {l}"));
            Note {
                at: next().parse().expect("when"),
                key: next().parse().expect("which key"),
                velocity: next().parse().expect("how hard"),
                long: next().parse().expect("how long"),
                mark: w.collect::<Vec<_>>().join(" "),
            }
        })
        .collect()
}

fn play(name: &str, notes: &[Note], sets: &[(u32, f32)]) -> Vec<f32> {
    let mut s = StringPlayer::new();
    let i = Instrument::named(name).unwrap_or_else(|| panic!("no {name}"));
    let mut params = i.params();
    params.extend_from_slice(sets);
    s.load(&params);
    s.prepare(RATE as f32, BLOCK);
    let mut events = Vec::new();
    for n in notes {
        let at = (n.at * f64::from(RATE)) as usize;
        let on = NoteEvent::On {
            frame: 0,
            pitch: n.key,
            velocity: n.velocity,
            channel: 0,
        };
        for mark in mark_events(n.key, &n.mark) {
            events.push((at, 1, mark));
        }
        events.push((at, 2, on));
        let off = NoteEvent::Off {
            frame: 0,
            pitch: n.key,
            channel: 0,
        };
        events.push((at + (n.long * f64::from(RATE)) as usize, 0, off));
    }
    events.sort_by_key(|e| (e.0, e.1));
    let end = events.last().map_or(0, |e| e.0) + RATE as usize / 2;
    let mut out = vec![0.0; end.next_multiple_of(BLOCK)];
    let mut events = events.into_iter().peekable();
    for (n, out) in out.chunks_mut(BLOCK).enumerate() {
        let mut due = Vec::new();
        while let Some((at, _, mut e)) = events.next_if(|e| e.0 < (n + 1) * BLOCK) {
            let to = (at - n * BLOCK) as u32;
            match &mut e {
                NoteEvent::On { frame, .. }
                | NoteEvent::Off { frame, .. }
                | NoteEvent::Mark { frame, .. } => *frame = to,
                _ => {}
            }
            due.push(e);
        }
        let (mut l, mut r) = ([0.0; BLOCK], [0.0; BLOCK]);
        s.process(&mut l, &mut r, &due);
        for (y, (l, r)) in out.iter_mut().zip(l.iter().zip(&r)) {
            *y = 0.5 * (l + r);
        }
    }
    out
}

/// After the pluck, in seconds: what is looked at.
const WHEN: [(f64, f64); 4] = [(0.0, 0.05), (0.05, 0.15), (0.3, 0.5), (0.9, 1.1)];
const PARTIALS: usize = 24;
/// This far under the loudest partial of a note there is only noise.
const FLOOR: f64 = -55.0;

/// How strong `x` is at `hz`.
fn at(x: &[f32], hz: f64) -> f64 {
    let w = std::f64::consts::TAU * hz / f64::from(RATE);
    let lobe = std::f64::consts::TAU / x.len() as f64;
    let (mut re, mut im) = (0.0, 0.0);
    for (n, x) in x.iter().enumerate() {
        let x = f64::from(*x) * (0.5 - 0.5 * (lobe * n as f64).cos());
        let (s, c) = (w * n as f64).sin_cos();
        re += x * c;
        im += x * s;
    }
    4.0 * re.hypot(im) / x.len() as f64
}

/// Where the strongest of a few frequencies from `lo` to `hi` is.
fn strongest(x: &[f32], lo: f64, hi: f64) -> (f64, f64) {
    let by = 0.25 * f64::from(RATE) / x.len() as f64;
    let many = ((hi - lo) / by).ceil().max(1.0) as usize;
    (0..=many)
        .map(|n| lo + (hi - lo) * n as f64 / many as f64)
        .map(|hz| (hz, at(x, hz)))
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .expect("at least one")
}

/// The sample a note begins at: the first that is an eighth of its peak.
fn begins(x: &[f32], about: f64) -> usize {
    let from = ((about - 0.03).max(0.0) * f64::from(RATE)) as usize;
    let x = &x[from.min(x.len())..];
    let x = &x[..x.len().min(RATE as usize / 10)];
    let peak = x.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    from + x.iter().position(|x| x.abs() > 0.12 * peak).unwrap_or(0)
}

/// Every partial of a note in decibels, at each time in [`WHEN`] that it lasts
/// for.
fn partials(x: &[f32], n: &Note) -> [Option<[f64; PARTIALS]>; 4] {
    let from = begins(x, n.at);
    let piece = |(a, b): (f64, f64)| {
        let at = |t: f64| from + (t * f64::from(RATE)) as usize;
        (b <= n.long).then(|| x.get(at(a)..at(b))).flatten()
    };
    let hz = 440.0 * 2f64.powf((f64::from(n.key) - 69.0) / 12.0);
    let first = piece((0.05, 0.25)).map_or(hz, |x| strongest(x, 0.96 * hz, 1.04 * hz).0);
    WHEN.map(|when| {
        let x = piece(when)?;
        Some(std::array::from_fn(|i| {
            // A stiff string's are above where they would be, the more the
            // higher.
            let k = (i + 1) as f64;
            let least = k * first;
            let hz = strongest(x, 0.995 * least, least * (1.005 + 1.5e-4 * k * k).min(1.1));
            match hz {
                (hz, v) if hz < 0.45 * f64::from(RATE) => 20.0 * v.max(1e-9).log10(),
                _ => -180.0,
            }
        }))
    })
}

fn compare(real: &[f32], ours: &[f32], notes: &[Note]) {
    // What is off, at each time, for each partial: the sum, and how many.
    let mut off = [[(0.0f64, 0usize); PARTIALS]; 4];
    println!("   when key    0-50 ms  50-150 ms      0.4 s        1 s    dB off");
    for n in notes {
        let (a, b) = (partials(real, n), partials(ours, n));
        let loudest = |p: &[Option<[f64; PARTIALS]>; 4]| {
            let all = p.iter().flatten().flatten();
            all.fold(-180.0f64, |m, v| m.max(*v))
        };
        let (top, our_top) = (loudest(&a), loudest(&b));
        let heard = |x: f64, y: f64| x > top + FLOOR || y > our_top + FLOOR;
        let pairs = |w: usize| {
            let (a, b) = (a[w]?, b[w]?);
            let pairs = a.into_iter().zip(b).enumerate();
            let pairs = pairs.filter(|(_, (x, y))| heard(*x, *y));
            // What is under the floor counts as the floor.
            let pairs =
                pairs.map(|(i, (x, y))| (i, (x - top).max(FLOOR), (y - our_top).max(FLOOR)));
            Some(pairs.collect::<Vec<_>>())
        };
        let begin: Vec<_> = [0, 1].into_iter().filter_map(pairs).flatten().collect();
        let gain = begin.iter().map(|(_, x, y)| x - y).sum::<f64>() / begin.len().max(1) as f64;
        print!("{:7.2} {:3} ", n.at, n.key);
        for (w, off) in off.iter_mut().enumerate() {
            match pairs(w).filter(|p| !p.is_empty()) {
                Some(p) => {
                    let mean = p.iter().map(|(_, x, y)| (y + gain - x).abs()).sum::<f64>();
                    print!("{:11.1}", mean / p.len() as f64);
                    for (i, x, y) in p {
                        off[i].0 += y + gain - x;
                        off[i].1 += 1;
                    }
                }
                None => print!("{:>11}", "-"),
            }
        }
        println!();
    }
    println!("\npartial    0-50 ms  50-150 ms      0.4 s        1 s    ours less theirs, dB");
    for i in 0..PARTIALS {
        print!("{:7}", i + 1);
        for off in &off {
            match off[i] {
                (_, 0) => print!("{:>11}", "-"),
                (sum, many) => print!("{:+11.1}", sum / many as f64),
            }
        }
        println!();
    }
}

fn settings(sets: &[&str]) -> Vec<(u32, f32)> {
    let sets = sets.iter().map(|s| {
        let (id, v) = s.split_once('=').expect("number=value");
        (id.parse().expect("a number"), v.parse().expect("a value"))
    });
    sets.collect()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["play", name, file, out, sets @ ..] => {
            let y = play(name, &notes(file), &settings(sets));
            applause_audio_file::write_f32(Path::new(out), &[&y], RATE)
                .expect("somewhere to write");
        }
        ["compare", recording, file, name, sets @ ..] => {
            let (x, rate) =
                applause_audio_file::read_mono(Path::new(recording)).expect("a recording");
            let x = applause_audio_file::resample(&x, rate, RATE);
            let notes = notes(file);
            compare(&x, &play(name, &notes, &settings(sets)), &notes);
        }
        _ => {
            eprintln!("string_fit play INSTRUMENT notes.txt out.wav [number=value ...]");
            eprintln!("string_fit compare recording.wav notes.txt INSTRUMENT [number=value ...]");
        }
    }
}
