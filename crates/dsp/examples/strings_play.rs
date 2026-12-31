//! **Play the string instrument into a file**, or say what every instrument
//! plays as one number each.
//!
//! ```text
//! strings_play render "Grand Piano" piece.txt out.wav rate=44100 tail=4 33=9
//! strings_play note "Grand Piano" 60 0.7 6 out.wav
//! strings_play hashes
//! strings_play list
//! strings_play cost "Grand Piano" 29,36,41,48 pedal=1 33=0
//! ```
//!
//! `cost` says what part of a core the instrument takes for a second and a
//! half after those keys go down, as `dsp/tests/strings_realtime.rs` measures
//! it, and with `N=V` what it would with something turned another way: how to
//! find out what a part of it costs.
//!
//! A line of `piece.txt` is when in seconds, which key, how hard (0 to 1), how
//! long, and what is written on the note if anything is; or a controller, the
//! pitch wheel or pressure:
//!
//! ```text
//! 0.0  cc 64 127
//! 0.5  60 0.8 1.2
//! 1.0  64 0.6 1.0 snap
//! 2.0  bend 4096
//! 2.5  pressure 90
//! ```
//!
//! `NUMBER=VALUE` after the file moves a parameter away from where the
//! instrument has it, `rate=` and `tail=` say how many samples a second and
//! how many seconds are left to ring after the last note, and `mono=1` writes
//! one channel, and `tempo=` that the song goes, at so many quarter notes a
//! minute from the first sample: what a hand that strums in the song's time
//! needs. The file is 24 bits, as loud as it came out.
//!
//! `hashes` plays every instrument through a fixed piece that has chords,
//! notes into each other, pedal, wheel and ways of playing in it, and prints a
//! number for each that is the same exactly when every sample is. It is how a
//! change is shown to have left the old sounds alone: run it before and after
//! and compare.

mod playing;

use applause_dsp::strings::instruments::INSTRUMENTS;
use applause_dsp::strings::params::{param as p, Hands, Values};
use applause_dsp::strings::StringPlayer;
use applause_plugin::NoteEvent;
use playing::{note, Events, Shelf};

/// What every instrument is asked to play for its number: a chord, a line
/// whose notes run into each other, the same key again and again, the pedal,
/// the wheel, the bend and a few ways of playing, soft and loud.
fn piece(params: &[(u32, f32)]) -> Events {
    let v = values(params);
    let (lo, hi) = match v.hands() {
        Hands::Neck => {
            let top = v.strings().played().iter().fold(0.0f32, |a, b| a.max(*b));
            (v.lowest(), top as u8 + 12)
        }
        _ => (v.get(p::LOWEST) as u8, v.get(p::HIGHEST) as u8),
    };
    let wide = f32::from(hi.saturating_sub(lo));
    let at = |x: f32| lo + (wide * x) as u8;
    let mut e = Vec::new();
    let base = at(0.2);
    for (n, k) in [0, 7, 12, 16].into_iter().enumerate() {
        note(&mut e, 0.0, base + k, 0.5 + 0.1 * n as f32, 0.9, "");
    }
    // A line, each note begun before the last is let go.
    for (n, k) in [0, 2, 4, 5, 7, 5, 4].into_iter().enumerate() {
        note(&mut e, 1.0 + 0.16 * n as f64, at(0.45) + k, 0.7, 0.2, "");
    }
    // One key four times, and then harder.
    for n in 0..4 {
        note(
            &mut e,
            2.3 + 0.11 * f64::from(n),
            at(0.6),
            0.4 + 0.2 * n as f32,
            0.08,
            "",
        );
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
    e.push(cc(2.9, 64, 127));
    note(&mut e, 3.0, at(0.1), 1.0, 0.1, "");
    note(&mut e, 3.1, at(0.5), 0.3, 0.1, "");
    note(&mut e, 3.2, at(0.9), 0.8, 0.1, "");
    e.push(cc(3.9, 64, 0));
    e.push(cc(4.0, 1, 100));
    note(&mut e, 4.0, at(0.4), 0.8, 0.5, "");
    let bend = NoteEvent::PitchBend {
        frame: 0,
        value: 4000,
        channel: 0,
    };
    e.push((4.2, 1, bend));
    let level = NoteEvent::PitchBend { frame: 0, value: 0, channel: 0 };
    e.push((4.6, 1, level));
    e.push(cc(4.6, 1, 0));
    for (n, mark) in [
        "mute",
        "harmonic",
        "snap",
        "slide",
        "tremolo",
        "bridge soft",
        "ring",
    ]
    .into_iter()
    .enumerate()
    {
        note(
            &mut e,
            4.7 + 0.2 * n as f64,
            at(0.3) + 2 * n as u8,
            0.75,
            0.15,
            mark,
        );
    }
    e
}

fn values(params: &[(u32, f32)]) -> Values {
    let mut v = Values::default();
    for &(id, x) in params {
        v.set(id, x);
    }
    v
}

fn main() {
    playing::main(&Shelf {
        called: "strings_play",
        all: INSTRUMENTS
            .iter()
            .map(|i| (i.family, i.name, i.params()))
            .collect(),
        make: |params| {
            let mut s = StringPlayer::new();
            s.load(params);
            Box::new(s)
        },
        piece,
    });
}
