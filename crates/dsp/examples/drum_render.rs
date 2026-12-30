//! **Play the drum machine from a script**, one render to a line:
//!
//! ```text
//! out=/tmp/kick.f32 secs=1.5 set=0:16,6:-100 hits=0:36:1.0,24000:38:0.5
//! ```
//!
//! `set` is parameter ids and values, `hits` is `sample:note:velocity`. What is
//! written is 32-bit float, left and right interleaved; with no `out` the line
//! is answered with a checksum of it instead, which is how two builds are
//! shown to make the same sound. `sr` and `block` are there for the same kind
//! of question, and `times=n` asks what the line costs, in nanoseconds a
//! sample, the best of `n`.
//!
//! `crates/dsp/tools/drum_score.py` drives this to hold the drums up against recordings.

use applause_dsp::drums::DrumMachine;
use applause_plugin::{NoteEvent, Plugin};
use std::io::{BufRead, Write};

fn main() {
    for line in std::io::stdin().lock().lines() {
        let line = line.expect("a line of text");
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let said = |key: &str| {
            let mut words = line.split_whitespace();
            words.find_map(|w| w.strip_prefix(key)?.strip_prefix('='))
        };
        let number = |key: &str, or: f32| said(key).map_or(or, |v| v.parse().expect("a number"));
        let sr = number("sr", 48_000.0);
        let block = number("block", 512.0) as usize;
        let len = (number("secs", 1.0) * sr) as usize;
        let list = |key: &str| -> Vec<Vec<f32>> {
            let all = said(key).unwrap_or("").split(',').filter(|s| !s.is_empty());
            all.map(|s| s.split(':').map(|n| n.parse().expect("a number")).collect())
                .collect()
        };
        let (set, hits) = (list("set"), list("hits"));
        let render = || {
            let mut d = DrumMachine::new();
            d.prepare(sr, block);
            for s in &set {
                d.set_param(s[0] as u32, s[1]);
            }
            let (mut l, mut r) = (vec![0.0f32; len], vec![0.0f32; len]);
            let t = std::time::Instant::now();
            for at in (0..len).step_by(block) {
                let end = (at + block).min(len);
                let events: Vec<NoteEvent> = hits
                    .iter()
                    .filter(|h| (at..end).contains(&(h[0] as usize)))
                    .map(|h| NoteEvent::On {
                        frame: (h[0] as usize - at) as u32,
                        pitch: h[1] as u8,
                        velocity: h[2],
                        channel: 0,
                    })
                    .collect();
                d.process(&mut l[at..end], &mut r[at..end], &events);
            }
            (t.elapsed(), l, r)
        };
        let (_, l, r) = render();
        let both = l.iter().zip(&r).flat_map(|(l, r)| [*l, *r]);
        let name = said("name").unwrap_or("-");
        if let Some(times) = said("times") {
            let times: usize = times.parse().expect("how many times");
            let best = (0..times).map(|_| render().0).min().expect("at least one");
            println!("{name} {:.1}", best.as_nanos() as f64 / len as f64);
        } else if let Some(out) = said("out") {
            let bytes: Vec<u8> = both.flat_map(f32::to_le_bytes).collect();
            std::fs::File::create(out)
                .and_then(|mut f| f.write_all(&bytes))
                .expect("somewhere to write");
        } else {
            let sum = both.fold(0xcbf2_9ce4_8422_2325u64, |h, x| {
                (h ^ x.to_bits() as u64).wrapping_mul(0x100_0000_01b3)
            });
            println!("{name} {sum:016x}");
        }
    }
}
