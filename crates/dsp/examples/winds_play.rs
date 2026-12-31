//! **Play the wind instrument into a file**, or say what every instrument plays
//! as one number each.
//!
//! ```text
//! winds_play render "French Horn" piece.txt out.wav rate=44100 tail=4 41=90
//! winds_play note "French Horn" 60 0.7 6 out.wav
//! winds_play hashes
//! winds_play list
//! winds_play cost "Wind Band" 41,48,55,60
//! ```
//!
//! The same as `strings_play`, where it is said how a piece is written down and
//! what the rest of it is.

mod playing;

use applause_dsp::winds::instruments::INSTRUMENTS;
use applause_dsp::winds::params::Values;
use applause_dsp::winds::WindPlayer;
use applause_plugin::NoteEvent;
use playing::{note, Events, Shelf};

/// What every instrument is asked to play for its number: a chord, a line that
/// is slurred and one that is tongued, the pedal, the wheel, a controller that
/// is blown into and a few ways of playing, soft and loud.
fn piece(params: &[(u32, f32)]) -> Events {
    let (lo, hi) = Values::of(params).range();
    let wide = f32::from(hi - lo);
    let at = |x: f32| lo + (wide * x) as u8;
    let mut e = Vec::new();
    for (n, k) in [0, 7, 12, 16].into_iter().enumerate() {
        note(&mut e, 0.0, at(0.2) + k, 0.5 + 0.1 * n as f32, 0.9, "");
    }
    for (n, k) in [0, 2, 4, 5, 7, 5, 4].into_iter().enumerate() {
        note(&mut e, 1.0 + 0.16 * n as f64, at(0.45) + k, 0.7, 0.2, "");
        note(&mut e, 2.4 + 0.12 * n as f64, at(0.3) + k, 0.9, 0.09, "");
    }
    let cc = |at: f64, controller: u8, value: u8| {
        let e = NoteEvent::Cc {
            frame: 0,
            controller,
            value,
            channel: 0,
        };
        (at, 1, e)
    };
    e.push(cc(3.4, 64, 127));
    note(&mut e, 3.5, at(0.1), 1.0, 0.1, "");
    note(&mut e, 3.7, at(0.9), 0.8, 0.1, "");
    e.push(cc(4.1, 64, 0));
    e.push(cc(4.2, 1, 100));
    note(&mut e, 4.2, at(0.4), 0.8, 0.6, "");
    e.push(cc(4.5, 1, 0));
    e.push(cc(4.6, 2, 110));
    for (n, mark) in [
        "scoop", "flutter", "growl", "trill", "slap", "fall", "subtone",
    ]
    .into_iter()
    .enumerate()
    {
        let when = 4.9 + 0.25 * n as f64;
        note(&mut e, when, at(0.3) + 2 * n as u8, 0.75, 0.2, mark);
    }
    e
}

fn main() {
    playing::main(&Shelf {
        called: "winds_play",
        all: INSTRUMENTS
            .iter()
            .map(|i| (i.family, i.name, i.params()))
            .collect(),
        make: |params| {
            let mut s = WindPlayer::new();
            s.load(params);
            Box::new(s)
        },
        piece,
    });
}
