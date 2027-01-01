//! **How long reading the harmony takes**, for a sketch, a song, and more than
//! anybody has written.
//!
//! `cargo test -p applause-music --test detect_speed -- --ignored --nocapture`
//! prints the numbers; `CARGO_PROFILE_TEST_OPT_LEVEL=3` in front, the ones an
//! optimised build gets.

/// The time this thread was given, which a busy machine does not stretch.
#[path = "../../dsp/tests/measure/clock.rs"]
mod clock;

use std::time::Duration;

use applause_music::detect::{analyse, Input, TrackNotes};
use applause_music::PatternNote;
use applause_time::{MusicalTime, TempoMap};

/// `tracks` tracks of `bars` bars, going round chords in comping, arpeggios,
/// bass, a tune, a pad and drums: every way a track is judged.
fn song(tracks: usize, bars: i64) -> Input {
    let chords = [[0u8, 4, 7], [9, 12, 16], [5, 9, 12], [7, 11, 14]];
    let s = MusicalTime::BEAT / 4;
    let mut out = Vec::new();
    for t in 0..tracks {
        let mut notes = Vec::new();
        let mut put = |at: i64, len: i64, pitch: u8| {
            notes.push(PatternNote {
                at: s * at,
                len: s * len,
                pitch,
                velocity: 0.8,
            })
        };
        for bar in 0..bars {
            let at = bar * 16;
            // Up a tone every thirty-two bars, so the key is not one key.
            let up = (bar / 32 % 6 * 2) as u8;
            let c = chords[bar as usize % 4].map(|p| p + up);
            match t % 6 {
                0 => (0..4).for_each(|b| c.iter().for_each(|p| put(at + b * 4, 3, 60 + p))),
                1 => (0..16).for_each(|i| put(at + i, 1, 60 + c[i as usize % 3])),
                2 => (0..8).for_each(|i| put(at + i * 2, 2, 36 + c[0])),
                3 => (0..8).for_each(|i| {
                    let step = [0, 1, 0, 2, 2, 1, 0, 0][i as usize];
                    put(at + i * 2, 2, 72 + c[step] + (i as u8 % 4 == 3) as u8)
                }),
                4 => put(at, 16, 67 + up),
                _ => (0..16).for_each(|i| put(at + i, 1, [36, 42, 38, 42][i as usize / 2 % 4])),
            }
        }
        out.push(TrackNotes {
            name: format!("Track {t}"),
            notes,
            ..TrackNotes::default()
        });
    }
    Input {
        tracks: out,
        tempo: TempoMap::constant(120.0),
        chord_pins: Vec::new(),
        key_pins: Vec::new(),
        said: Vec::new(),
    }
}

const SIZES: [(&str, usize, i64); 3] = [
    ("sketch, 5 tracks x 32 s", 5, 16),
    ("song, 12 tracks x 4 min", 12, 120),
    ("huge, 50 tracks x 10 min", 50, 300),
];

/// The median of a few runs.
fn time(mut f: impl FnMut()) -> Duration {
    let mut took: Vec<Duration> = (0..9)
        .map(|_| {
            let from = clock::now();
            f();
            from.elapsed()
        })
        .collect();
    took.sort();
    took[4]
}

#[test]
#[ignore = "a benchmark: prints, proves nothing"]
fn how_long_it_takes() {
    for (name, tracks, bars) in SIZES {
        let input = song(tracks, bars);
        let notes: usize = input.tracks.iter().map(|t| t.notes.len()).sum();
        let whole = time(|| drop(analyse(&input)));
        let heard = analyse(&input);
        let label = time(|| drop(heard.label(&input.tracks[1].notes)));
        let copy = time(|| drop(input.clone()));
        println!(
            "{name}: {notes} notes, {} chords: analyse {whole:?}, label one track {label:?}, \
             copy the notes {copy:?}",
            heard.chords.len()
        );
    }
}
