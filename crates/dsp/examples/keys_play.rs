//! **Play the electric piano and the organ into a file**, or say what each of
//! their sounds plays as one number.
//!
//! ```text
//! keys_play render "Barking tines" piece.txt out.wav rate=44100 tail=4 33=0.8
//! keys_play note "The first three" 60 0.8 4 out.wav 145=2
//! keys_play hashes
//! keys_play list
//! keys_play cost "Everything out" 41,48,55,60
//! ```
//!
//! The same as `strings_play`, where it is said how a piece is written down and
//! what the rest of it is.

mod playing;

use applause_dsp::keys::electric::{self, ElectricPiano};
use applause_dsp::keys::organ::{self, Organ};
use applause_plugin::{NoteEvent, Plugin};
use playing::{note, Events, Shelf};

/// A parameter that neither of them has, by which an organ's sounds are told
/// from a piano's.
const ORGAN: u32 = 1_000;

/// What every sound is asked to play for its number: a chord, a line, keys
/// struck again under the pedal, the wheel and the expression, soft and loud.
fn piece(_: &[(u32, f32)]) -> Events {
    let mut e = Vec::new();
    for (n, key) in [36, 48, 55, 60, 64].into_iter().enumerate() {
        note(&mut e, 0.0, key, 0.4 + 0.1 * n as f32, 0.9, "");
    }
    for (n, key) in [67, 70, 72, 74, 77, 79, 82, 84].into_iter().enumerate() {
        let hard = 0.2 + 0.1 * n as f32;
        note(&mut e, 1.0 + 0.14 * n as f64, key, hard, 0.12, "");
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
    e.push(cc(2.2, 64, 127));
    for n in 0..6 {
        note(&mut e, 2.3 + 0.2 * f64::from(n), 57, 0.9, 0.1, "");
    }
    e.push(cc(3.0, 1, 127));
    e.push(cc(3.6, 11, 60));
    e.push(cc(4.0, 64, 0));
    e
}

fn main() {
    let pianos = electric::presets().iter();
    let organs = organ::presets().iter();
    let pianos = pianos.map(|p| (p.family, p.name, p.sets.clone()));
    let organs = organs.map(|p| {
        let mut sets = p.sets.clone();
        sets.push((ORGAN, 1.0));
        (p.family, p.name, sets)
    });
    playing::main(&Shelf {
        called: "keys_play",
        all: pianos.chain(organs).collect(),
        make: |params| {
            let organ = params.iter().any(|(id, _)| *id == ORGAN);
            let mut p: Box<dyn Plugin> = match organ {
                true => Box::new(Organ::new()),
                false => Box::new(ElectricPiano::new()),
            };
            for (id, v) in params {
                p.set_param(*id, *v);
            }
            p
        },
        piece,
    });
}
