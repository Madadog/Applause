//! **Whether the tempo of a recording is heard**: of beats of several kinds on the drum
//! machine, with chords and a bass over them and without, tight and loose, at every tempo
//! that is used; and that there is none in what has none.

use applause_dsp_shared as _;

use applause_dsp::beat::{beat, Beat};
use applause_dsp::drums::DrumMachine;
use applause_dsp::PolySynth;
use applause_plugin::{NoteEvent, Plugin};

const RATE: f32 = 48_000.0;
const BLOCK: usize = 256;

/// Chance, the same every time.
struct Dice(u64);
impl Dice {
    /// From −1 to 1.
    fn roll(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(0x1405_7b7e_f767_814f);
        (self.0 >> 40) as f64 / (1u64 << 23) as f64 - 1.0
    }
}

/// A bar: which drum or key, when in quarters, how hard.
type Bar = &'static [(u8, f64, f32)];

const ROCK: Bar = &[
    (36, 0.0, 0.9), (42, 0.0, 0.6), (42, 0.5, 0.4), (38, 1.0, 0.9), (42, 1.0, 0.6), (42, 1.5, 0.4),
    (36, 2.0, 0.8), (36, 2.5, 0.7), (42, 2.0, 0.6), (42, 2.5, 0.4), (38, 3.0, 0.9), (42, 3.0, 0.6), (42, 3.5, 0.4),
];
const HOUSE: Bar = &[
    (36, 0.0, 0.9), (36, 1.0, 0.9), (36, 2.0, 0.9), (36, 3.0, 0.9), (46, 0.5, 0.6), (46, 1.5, 0.6),
    (46, 2.5, 0.6), (46, 3.5, 0.6), (39, 1.0, 0.7), (39, 3.0, 0.7),
];
const FUNK: Bar = &[
    (36, 0.0, 0.9), (36, 0.75, 0.6), (38, 1.0, 0.9), (38, 1.75, 0.3), (36, 2.25, 0.3), (36, 2.5, 0.8),
    (38, 3.0, 0.9), (36, 3.75, 0.5), (42, 0.0, 0.5), (42, 0.5, 0.5), (42, 1.0, 0.5), (42, 1.5, 0.5),
    (42, 2.0, 0.5), (42, 2.5, 0.5), (42, 3.0, 0.5), (42, 3.5, 0.5), (42, 0.25, 0.3), (42, 2.75, 0.3),
];
const SPARSE: Bar = &[(36, 0.0, 0.9), (38, 1.0, 0.8), (36, 1.5, 0.6), (36, 2.5, 0.8), (38, 3.0, 0.8)];

struct Song {
    bpm: f64,
    bars: usize,
    drums: Bar,
    chords: bool,
    /// How far from where they belong the hits are, in seconds, and how long it is
    /// quiet before it begins.
    loose: f64,
    before: f64,
}

fn played(song: &Song) -> Vec<f32> {
    let long = song.before + song.bars as f64 * 240.0 / song.bpm;
    let frames = (long * f64::from(RATE)).round() as usize;
    let mut dice = Dice(7 + song.bpm as u64);
    let mut drums = DrumMachine::new();
    let mut keys = PolySynth::new();
    drums.prepare(RATE, BLOCK);
    keys.prepare(RATE, BLOCK);
    let mut events: Vec<(usize, bool, NoteEvent)> = Vec::new();
    let at = |beats: f64| ((song.before + beats * 60.0 / song.bpm) * f64::from(RATE)).max(0.0) as usize;
    let on = |pitch, velocity| NoteEvent::On { frame: 0, pitch, velocity, channel: 0 };
    for bar in 0..song.bars {
        for (pitch, beat, hard) in song.drums {
            let late = song.loose * dice.roll();
            let frame = at(4.0 * bar as f64 + beat + late * song.bpm / 60.0);
            events.push((frame, true, on(*pitch, *hard)));
        }
        if song.chords {
            let root = [45, 41, 48, 43][bar % 4];
            for (pitch, from, to) in [
                (root + 12, 0.0, 3.9), (root + 15, 0.0, 3.9), (root + 19, 0.0, 3.9),
                (root - 12, 0.0, 0.9), (root - 12, 1.5, 1.9), (root - 5, 2.5, 3.9),
            ] {
                events.push((at(4.0 * bar as f64 + from), false, on(pitch, 0.5)));
                let off = NoteEvent::Off { frame: 0, pitch, channel: 0 };
                events.push((at(4.0 * bar as f64 + to), false, off));
            }
        }
    }
    events.sort_by_key(|e| e.0);
    let mut out = vec![0.0; frames];
    for (k, block) in out.chunks_mut(BLOCK).enumerate() {
        let mine = |drum: bool| -> Vec<NoteEvent> {
            let here = events.iter().filter(|e| e.1 == drum && e.0 / BLOCK == k);
            here.map(|e| match e.2 {
                NoteEvent::On { pitch, velocity, channel, .. } => {
                    NoteEvent::On { frame: (e.0 % BLOCK) as _, pitch, velocity, channel }
                }
                NoteEvent::Off { pitch, channel, .. } => {
                    NoteEvent::Off { frame: (e.0 % BLOCK) as _, pitch, channel }
                }
                other => other,
            })
            .collect()
        };
        for (plugin, drum) in [(&mut drums as &mut dyn Plugin, true), (&mut keys, false)] {
            let (mut l, mut r) = ([0.0f32; BLOCK], [0.0f32; BLOCK]);
            plugin.process(&mut l, &mut r, &mine(drum));
            block.iter_mut().zip(l.iter().zip(&r)).for_each(|(o, (l, r))| *o += 0.5 * (l + r));
        }
    }
    out
}

/// How far `b` is from the beats of `song`, in seconds, if it has its tempo or half or
/// twice that.
fn off(song: &Song, b: &Beat) -> Option<(f64, f64)> {
    let times = [1.0, 2.0, 0.5].into_iter().find(|t| (b.bpm / song.bpm / t - 1.0).abs() < 0.01)?;
    let each = 60.0 / (song.bpm * times);
    let phase = (b.first - song.before) / each;
    Some((times, (phase - phase.round()) * each))
}

#[test]
fn the_tempo_of_a_beat_is_heard() {
    let (mut wrong, mut all, mut same) = (Vec::new(), 0, 0);
    for (name, drums) in [("rock", ROCK), ("house", HOUSE), ("funk", FUNK), ("sparse", SPARSE)] {
        for bpm in [72.0, 86.5, 98.0, 110.0, 124.0, 140.0, 174.0] {
            for (bars, chords, loose, before) in [(2, false, 0.0, 0.0), (8, true, 0.006, 0.37)] {
                let song = Song { bpm, bars, drums, chords, loose, before };
                let heard = beat(&played(&song), RATE);
                all += 1;
                let good = heard.as_ref().and_then(|b| off(&song, b));
                println!("{name:7} {bpm:5} {bars} bars: {heard:?} {good:?}");
                match good {
                    Some((times, off)) if off.abs() < 0.015 => {
                        same += usize::from(times == 1.0);
                        let bpm = heard.unwrap().bpm / times;
                        let close = if loose == 0.0 { 1e-4 } else { 2e-3 };
                        if (bpm / song.bpm - 1.0).abs() > close {
                            wrong.push(format!("{name} {} {bars}: {bpm}", song.bpm));
                        }
                    }
                    _ => wrong.push(format!("{name} {bpm} {bars}: {heard:?}")),
                }
            }
        }
    }
    println!("{same} of {all} at the tempo itself");
    assert!(wrong.is_empty(), "{} of {all}: {wrong:#?}", wrong.len());
}

/// A drummer who gets faster: the mean of it, and that it was not even.
#[test]
fn a_loose_hand_is_followed_and_said_to_be_loose() {
    let even = Song { bpm: 100.0, bars: 16, drums: ROCK, chords: false, loose: 0.0, before: 0.0 };
    let x = played(&even);
    // As long as before in all, and up to forty milliseconds out on the way.
    let long = x.len() as f64;
    let bent: Vec<f32> = (0..x.len())
        .map(|k| {
            let at = k as f64 + 0.04 * f64::from(RATE) * (std::f64::consts::TAU * k as f64 / long).sin();
            x.get(at.max(0.0) as usize).copied().unwrap_or(0.0)
        })
        .collect();
    let (even, bent) = (beat(&x, RATE).unwrap(), beat(&bent, RATE).unwrap());
    println!("{even:?} {bent:?}");
    assert!(even.drift < 0.003 && bent.drift > 0.008);
    assert!((bent.bpm - 100.0).abs() < 1.0);
}

#[test]
fn what_has_no_beat_has_none() {
    let frames = 8 * RATE as usize;
    let mut dice = Dice(3);
    let noise: Vec<f32> = (0..frames).map(|_| 0.3 * dice.roll() as f32).collect();
    let tone = |k: usize| (k as f32 * std::f32::consts::TAU * 220.0 / RATE).sin();
    let held: Vec<f32> = (0..frames).map(|k| 0.3 * tone(k) * (k as f32 / 9_000.0).min(1.0)).collect();
    let hum: Vec<f32> = (0..300_000).map(|k| 0.3 * (k as f32 * 0.03).sin()).collect();
    // Hits at any time at all.
    let mut strewn = vec![0.0f32; frames];
    for _ in 0..24 {
        let at = ((dice.roll() + 1.0) * 0.49 * frames as f64) as usize;
        for k in 0..4_000.min(frames - at) {
            strewn[at + k] += 0.5 * tone(k) * (-(k as f32) / 800.0).exp();
        }
    }
    for (name, x) in [("noise", noise), ("held", held), ("hum", hum), ("strewn", strewn), ("nothing", vec![0.0; frames]), ("short", vec![0.5; 999])] {
        let heard = beat(&x, RATE);
        println!("{name}: {heard:?}");
        assert!(heard.is_none(), "{name}: {heard:?}");
    }
}
