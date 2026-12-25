//! **Try other numbers in a drum**, without building it into a kit. A line in,
//! raw 32-bit stereo out, for a script to measure:
//!
//! ```text
//! spec=crash vel=1 secs=2 tune=1 decay=1 ring.3=-20 slap.secs.2=0.1 hz=90
//! ```

use applause_dsp::drums::specs::NAMED;
use applause_dsp::drums::struck::{Noise, Shape, Spec, Struck, Touch};
use applause_dsp::drums::voice::Live;
use std::io::{BufRead, Write};

fn noise(n: &mut Noise, path: &[&str], v: f32) -> bool {
    let i = || path[1].parse::<usize>().expect("which band");
    match path[0] {
        "level" => n.level[i()] = v,
        "secs" => n.secs[i()] = v,
        "rise" => n.rise = v,
        "long" => n.tail.0 = v,
        "tail" => n.tail.1 = v,
        _ => return false,
    }
    true
}

fn set(s: &mut Spec, key: &str, v: f32) -> bool {
    let path: Vec<&str> = key.split('.').collect();
    let i = || path[1].parse::<usize>().expect("which octave");
    match path[0] {
        "ring" => s.ring.0[i()] = v,
        "secs" => s.secs.0[i()] = v,
        "bloom" => s.bloom.0[i()] = v,
        "soft" => s.soft.0[i()] = v,
        "hz" => s.hz = v,
        "modes" => s.modes = v as usize,
        "seed" => s.seed = v as u32,
        "uneven" => s.uneven.0 = v,
        "ragged" => s.ragged = v,
        "vary" => s.uneven.1 = v,
        "contact" => s.contact.0 = v,
        "give" => s.contact.1 = v,
        "strike" => s.strike = v,
        "bend" => s.bend.0 = v,
        "bendtime" => s.bend.1 = v,
        "under" => s.under.0 = v,
        "undershare" => s.under.1 = v,
        "open" => [&mut s.open.0, &mut s.open.1, &mut s.open.2][i()].clone_from(&v),
        "chatter" => s.chatter = v,
        "wide" => s.wide = v,
        "air" | "pairs" | "low" | "high" | "lean" => match (&mut s.shape, path[0]) {
            (Shape::Skin { air, .. }, "air") => *air = v,
            (Shape::Skin { pairs, .. }, "pairs") => *pairs = v,
            (Shape::Plate { low, .. } | Shape::Bar { low, .. }, "low") => *low = v,
            (Shape::Plate { high, .. } | Shape::Bar { high, .. }, "high") => *high = v,
            (Shape::Plate { lean, .. }, "lean") => *lean = v,
            _ => return false,
        },
        "slap" => return noise(&mut s.slap, &path[1..], v),
        "wires" => return noise(&mut s.wires, &path[1..], v),
        _ => return false,
    }
    true
}

/// Every number of a spec, by the names [`set`] knows it by.
fn list(s: &Spec) {
    let say = |name: &str, v: f32| println!("{name}={v}");
    let curve = |name: &str, v: &[f32]| {
        v.iter()
            .enumerate()
            .for_each(|(i, v)| say(&format!("{name}.{i}"), *v));
    };
    curve("ring", &s.ring.0);
    curve("secs", &s.secs.0);
    curve("bloom", &s.bloom.0);
    curve("open", &[s.open.0, s.open.1, s.open.2]);
    for (name, n) in [("slap", &s.slap), ("wires", &s.wires)] {
        curve(&format!("{name}.level"), &n.level);
        curve(&format!("{name}.secs"), &n.secs);
        for (what, v) in [("rise", n.rise), ("long", n.tail.0), ("tail", n.tail.1)] {
            say(&format!("{name}.{what}"), v);
        }
    }
    for (name, v) in [
        ("hz", s.hz),
        ("modes", s.modes as f32),
        ("seed", s.seed as f32),
        ("uneven", s.uneven.0),
        ("vary", s.uneven.1),
        ("ragged", s.ragged),
        ("contact", s.contact.0),
        ("give", s.contact.1),
        ("strike", s.strike),
        ("bend", s.bend.0),
        ("bendtime", s.bend.1),
        ("under", s.under.0),
        ("undershare", s.under.1),
        ("chatter", s.chatter),
        ("wide", s.wide),
    ] {
        say(name, v);
    }
    match s.shape {
        Shape::Skin { air, pairs } => [("air", air), ("pairs", pairs)]
            .map(|(n, v)| say(n, v))
            .to_vec(),
        Shape::Plate { low, high, lean } => [("low", low), ("high", high), ("lean", lean)]
            .map(|(n, v)| say(n, v))
            .to_vec(),
        Shape::Bar { low, high, .. } => [("low", low), ("high", high)]
            .map(|(n, v)| say(n, v))
            .to_vec(),
    };
}

fn main() {
    let mut args = std::env::args().skip(1);
    if let (Some("--list"), Some(name)) = (args.next().as_deref(), args.next()) {
        return list(&NAMED.iter().find(|n| n.0 == name).expect("a drum").1);
    }
    let mut voice = Box::new(Struck::OFF);
    let mut stdout = std::io::stdout().lock();
    for line in std::io::stdin().lock().lines() {
        let line = line.expect("a line of text");
        let (mut spec, mut secs, mut sr, mut seed) = (NAMED[0].1, 1.0f32, 48_000.0f32, 1u32);
        let mut touch = Touch {
            velocity: 1.0,
            tune: 1.0,
            decay: 1.0,
            tilt: 0.0,
        };
        let mut times = 0;
        for word in line.split_whitespace() {
            let (key, value) = word.split_once('=').expect("key=value");
            if key == "spec" {
                spec = NAMED.iter().find(|n| n.0 == value).expect("a drum").1;
                continue;
            }
            let v: f32 = value.parse().expect("a number");
            match key {
                "vel" => touch.velocity = v,
                "tune" => touch.tune = v,
                "decay" => touch.decay = v,
                "tilt" => touch.tilt = v,
                "secs_" | "for" => secs = v,
                "sr" => sr = v,
                "hit" => seed = v as u32,
                "times" => times = v as usize,
                _ => assert!(set(&mut spec, key, v), "no such number: {key}"),
            }
        }
        let len = (secs * sr) as usize;
        let mut play = || {
            let (mut l, mut r, mut send) = (vec![0.0; len], vec![0.0; len], vec![0.0; len]);
            let t = std::time::Instant::now();
            voice.strike(&spec, &touch, sr, seed);
            let struck = t.elapsed();
            let live = Live {
                gain: 1.0,
                pan: 0.0,
                bend: 1.0,
            };
            voice.add([&mut l, &mut r], &mut send, live);
            (struck, t.elapsed(), l, r)
        };
        let (_, _, l, r) = play();
        if times > 0 {
            let runs: Vec<_> = (0..times).map(|_| play()).collect();
            let strike = runs.iter().map(|r| r.0).min().unwrap().as_nanos();
            let all = runs.iter().map(|r| r.1).min().unwrap().as_nanos();
            eprintln!(
                "strike {strike} ns, {:.1} ns a sample",
                all as f64 / len as f64
            );
            continue;
        }
        let both: Vec<u8> = l
            .iter()
            .zip(&r)
            .flat_map(|(l, r)| [*l, *r])
            .flat_map(f32::to_le_bytes)
            .collect();
        stdout
            .write_all(&(both.len() as u32).to_le_bytes())
            .unwrap();
        stdout.write_all(&both).unwrap();
        stdout.flush().unwrap();
    }
}
