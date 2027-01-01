//! **Notes between the keys**: a note that is told its tuning as it begins is at
//! that pitch from its first moment, on every instrument that can play one note
//! out of tune with the rest, and the next one on the same key is not.

use applause_dsp_shared as _;

use applause_plugin::{BuiltinId, NoteEvent, NoteExpr, Plugin, PluginKind};

const RATE: f64 = 48_000.0;
const BLOCK: usize = 64;

/// `events` at their times in seconds, played for `len` seconds: both sides
/// added up.
fn play(mut p: Box<dyn Plugin>, events: &[(f64, NoteEvent)], len: f64) -> Vec<f32> {
    p.prepare(RATE as f32, BLOCK);
    let mut out = Vec::new();
    let mut rest = events.iter().peekable();
    while out.len() < at(len) {
        let end = out.len() + BLOCK;
        let mut due = Vec::new();
        while let Some((t, e)) = rest.next_if(|(t, _)| at(*t) < end) {
            due.push(e.on_frame((at(*t) - out.len()) as u32));
        }
        let (mut l, mut r) = ([0.0; BLOCK], [0.0; BLOCK]);
        p.process(&mut l, &mut r, &due);
        out.extend(l.iter().zip(&r).map(|(l, r)| l + r));
    }
    out
}

fn at(t: f64) -> usize {
    (t * RATE).round() as usize
}

fn on(pitch: u8) -> NoteEvent {
    NoteEvent::On {
        frame: 0,
        pitch,
        velocity: 0.8,
        channel: 0,
    }
}

fn off(pitch: u8) -> NoteEvent {
    NoteEvent::Off {
        frame: 0,
        pitch,
        channel: 0,
    }
}

fn tuned(pitch: u8, value: f32) -> NoteEvent {
    NoteEvent::Expression {
        frame: 0,
        pitch,
        which: NoteExpr::Tuning,
        value,
    }
}

/// How alike `y` is to itself `lag` samples later.
fn alike(y: &[f32], lag: usize) -> f64 {
    let (a, b) = (&y[lag..], &y[..y.len() - lag]);
    let of = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| f64::from(a * b)).sum::<f64>();
    of(a, b) / (of(a, a) * of(b, b)).sqrt().max(1e-12)
}

/// The key `y` sounds, looked for within a whole tone of `near`: over four
/// periods, so that a cent is a tenth of a sample or so.
fn key_of(y: &[f32], near: f64) -> f64 {
    let lag = |key: f64| 4.0 * RATE / (440.0 * 2f64.powf((key - 69.0) / 12.0));
    let (from, to) = (lag(near + 1.6) as usize, lag(near - 1.6) as usize);
    let all: Vec<f64> = (from..=to).map(|l| alike(y, l)).collect();
    let i = (1..all.len() - 1)
        .max_by(|a, b| all[*a].total_cmp(&all[*b]))
        .unwrap();
    let (a, b, c) = (all[i - 1], all[i], all[i + 1]);
    let top = (from + i) as f64 + 0.5 * (a - c) / (a - 2.0 * b + c).min(-1e-12);
    69.0 + 12.0 * (4.0 * RATE / top / 440.0).log2()
}

/// Those that play one note out of tune with the rest. An organ's wheels turn
/// together and cannot. Left out besides are a sampler, which has nothing to play
/// before it is given something, a voice, which is never at one pitch for long
/// (`sampler.rs` and `speech_sings.rs` have those), and the one whose sound is made
/// outside the computer.
fn all() -> Vec<BuiltinId> {
    let mut all = BuiltinId::ALL.to_vec();
    all.retain(|id| {
        let plays = applause_dsp::make(*id).kind() == PluginKind::Instrument;
        let outside = *id == BuiltinId::External;
        let others = [BuiltinId::DrumMachine, BuiltinId::Organ, BuiltinId::Sampler, BuiltinId::Speech];
        plays && !outside && !others.contains(id)
    });
    all
}

/// The key heard as a note begins, while it is held, and of the next on the same
/// key.
fn heard(id: BuiltinId, value: f32) -> [f64; 3] {
    let events = [
        (0.02, on(60)),
        (0.02, tuned(60, value)),
        (0.6, off(60)),
        (0.9, on(60)),
    ];
    let y = play(applause_dsp::make(id), &events, 1.5);
    [(0.05, 0.12), (0.35, 0.5), (1.3, 1.45)].map(|(a, b)| key_of(&y[at(a)..at(b)], 60.0))
}

#[test]
fn a_note_is_in_its_tuning_from_its_first_moment() {
    for id in all() {
        // A string or a bar that has just been struck is a little off by itself.
        let plain = heard(id, 0.0);
        for value in [0.5f32, -0.31] {
            let moved: Vec<f64> = heard(id, value).iter().zip(plain).map(|(a, b)| a - b).collect();
            for (got, want) in moved.iter().zip([value, value, 0.0]) {
                assert!((got - f64::from(want)).abs() < 0.05, "{id:?} {value}: {moved:.3?}");
            }
        }
    }
}
