//! Songs small enough to read, and what a musician would call them.

use applause_time::{MusicalTime, TempoMap};

use super::*;
use crate::theory::{Mode, PitchClass, Quality};

const B: i64 = 1920;

/// `at` and `len` in quarter notes.
fn n(at: f64, len: f64, pitch: u8) -> PatternNote {
    PatternNote {
        at: MusicalTime::from_beats(at),
        len: MusicalTime::from_beats(len),
        pitch,
        velocity: 0.8,
    }
}

fn track(name: &str, notes: Vec<PatternNote>) -> TrackNotes {
    TrackNotes {
        name: name.into(),
        notes,
        ..TrackNotes::default()
    }
}

fn song(tracks: Vec<TrackNotes>) -> Input {
    Input {
        tracks,
        tempo: TempoMap::constant(120.0),
        chord_pins: Vec::new(),
        key_pins: Vec::new(),
        said: Vec::new(),
    }
}

fn in_meter(mut input: Input, numer: u8, denom: u8) -> Input {
    input.tempo.set_meter(0.0, numer, denom);
    input
}

/// A chord's notes, closed up from the root at or above `floor`.
fn voiced(name: &str, floor: u8) -> Vec<u8> {
    let c = Chord::parse(name).unwrap();
    let root = floor + PitchClass(c.root.0).above(PitchClass::of(floor));
    let mut out: Vec<u8> = c.quality.intervals().iter().map(|i| root + i).collect();
    if let Some(b) = c.bass {
        out.push(root - 12 + b.above(c.root));
    }
    out
}

/// Block chords, `beats` each, from `start`.
fn blocks(names: &[&str], start: f64, beats: f64, floor: u8) -> Vec<PatternNote> {
    let mut out = Vec::new();
    for (i, name) in names.iter().enumerate() {
        for p in voiced(name, floor) {
            out.push(n(start + i as f64 * beats, beats, p));
        }
    }
    out
}

/// Roots in the bass, `beats` each.
fn roots(names: &[&str], start: f64, beats: f64) -> Vec<PatternNote> {
    names
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let c = Chord::parse(name).unwrap();
            n(start + i as f64 * beats, beats, 36 + c.lowest().0)
        })
        .collect()
}

fn names(a: &Analysis) -> Vec<String> {
    a.chords
        .iter()
        .map(|s| s.chord.name(a.key_at(s.at).map(|k| k.key)))
        .collect()
}

/// The chord in force in the middle of each `beats`.
fn every(a: &Analysis, beats: f64, count: usize) -> Vec<String> {
    (0..count)
        .map(|i| {
            let at = MusicalTime::from_beats((i as f64 + 0.5) * beats);
            match a.at(at) {
                Harmony {
                    chord: Some(c),
                    key,
                } => c.name(key),
                _ => "-".into(),
            }
        })
        .collect()
}

fn keys(a: &Analysis) -> Vec<(i64, String)> {
    a.keys.iter().map(|k| (k.at.0 / B, k.key.name())).collect()
}

fn one_key(a: &Analysis, name: &str) {
    assert_eq!(keys(a), [(0, name.to_string())]);
}

const POP: [&str; 4] = ["C", "G", "Am", "F"];

fn looped<'a>(names: &[&'a str], times: usize) -> Vec<&'a str> {
    names
        .iter()
        .copied()
        .cycle()
        .take(names.len() * times)
        .collect()
}

// --- chords -----------------------------------------------------------------

#[test]
fn block_chords_are_named_where_they_change() {
    let a = analyse(&song(vec![track(
        "",
        blocks(&looped(&POP, 2), 0.0, 4.0, 60),
    )]));
    assert_eq!(names(&a), ["C", "G", "Am", "F", "C", "G", "Am", "F"]);
    let at: Vec<i64> = a.chords.iter().map(|s| s.at.0 / B).collect();
    assert_eq!(at, [0, 4, 8, 12, 16, 20, 24, 28]);
    one_key(&a, "C major");
    assert!(a.tracks[0].used);
}

#[test]
fn every_quality_is_heard_for_what_it_is() {
    for q in Quality::ALL {
        for root in [0u8, 5, 10] {
            let c = Chord::new(PitchClass(root), q);
            let name = c.name(None);
            // Between two plain chords far away from it, and on its own root.
            let mut notes = blocks(&[&name], 0.0, 4.0, 60);
            notes.push(n(0.0, 4.0, 36 + root));
            let a = analyse(&song(vec![track("", notes)]));
            assert_eq!(a.chords.len(), 1, "{name}: {:?}", names(&a));
            assert_eq!(a.chords[0].chord, c, "{name}");
        }
    }
}

#[test]
fn broken_chords_are_the_chords_they_break() {
    // Eighths up and down, one chord a bar, no beat holding a whole triad.
    let mut notes = Vec::new();
    for (bar, name) in looped(&POP, 2).iter().enumerate() {
        let v = voiced(name, 55);
        for (i, k) in [0, 1, 2, 1, 0, 1, 2, 1].iter().enumerate() {
            notes.push(n(bar as f64 * 4.0 + i as f64 * 0.5, 0.5, v[*k]));
        }
    }
    let a = analyse(&song(vec![track("", notes)]));
    assert_eq!(every(&a, 4.0, 8), looped(&POP, 2));
    one_key(&a, "C major");
}

#[test]
fn a_chord_struck_short_lasts_until_the_next() {
    let mut notes = Vec::new();
    for (bar, name) in POP.iter().enumerate() {
        for p in voiced(name, 60) {
            notes.push(n(bar as f64 * 4.0, 0.25, p));
        }
    }
    let a = analyse(&song(vec![track("", notes)]));
    assert_eq!(names(&a), POP);
    assert_eq!(a.chords[0].len.0, 4 * B);
}

#[test]
fn a_chord_is_let_go_in_a_long_rest() {
    let mut notes = blocks(&["C"], 0.0, 2.0, 60);
    notes.extend(blocks(&["C"], 24.0, 4.0, 60));
    let a = analyse(&song(vec![track("", notes)]));
    let spans: Vec<_> = a.chords.iter().map(|s| (s.at.0 / B, s.len.0 / B)).collect();
    assert_eq!(spans, [(0, 4), (24, 4)]);
}

#[test]
fn two_chords_to_a_bar_and_four_to_a_bar() {
    let half = ["Dm7", "G7", "Cmaj7", "Am7", "Dm7", "G7", "C", "C"];
    let a = analyse(&song(vec![track("", blocks(&half, 0.0, 2.0, 55))]));
    assert_eq!(every(&a, 2.0, 8), half);
    let hymn = ["G", "D", "Em", "C", "G", "C", "D", "G"];
    let a = analyse(&song(vec![track("", blocks(&hymn, 0.0, 1.0, 55))]));
    assert_eq!(every(&a, 1.0, 8), hymn);
    one_key(&a, "G major");
}

#[test]
fn the_lowest_note_names_the_inversion() {
    let mut notes = blocks(&["C", "C", "F", "G"], 0.0, 4.0, 60);
    for (bar, p) in [36, 40, 41, 35].iter().enumerate() {
        notes.push(n(bar as f64 * 4.0, 4.0, *p));
    }
    let a = analyse(&song(vec![track("", notes)]));
    assert_eq!(names(&a), ["C", "C/E", "F", "G/B"]);
}

#[test]
fn a_pedal_under_moving_chords_stays_out_of_their_names_but_in_the_bass() {
    let keys = track("keys", blocks(&["C", "F", "G", "C"], 0.0, 4.0, 60));
    let pedal = track("bass", vec![n(0.0, 16.0, 36)]);
    let a = analyse(&song(vec![keys, pedal]));
    assert_eq!(names(&a), ["C", "F/C", "G/C", "C"]);
    assert!(a.tracks[1].used, "{:?}", a.tracks[1]);
}

#[test]
fn a_walking_bass_under_comping_does_not_change_the_chord() {
    let changes = ["Dm7", "G7", "Cmaj7", "Cmaj7"];
    let mut comp = Vec::new();
    for (bar, name) in changes.iter().enumerate() {
        for hit in [0.0, 1.5] {
            for p in voiced(name, 60) {
                comp.push(n(bar as f64 * 4.0 + hit, 0.5, p));
            }
        }
    }
    let walk = [
        38, 41, 45, 44, 43, 47, 50, 49, 48, 47, 45, 43, 36, 40, 43, 45,
    ];
    let bass = walk
        .iter()
        .enumerate()
        .map(|(i, p)| n(i as f64, 0.95, *p))
        .collect();
    let a = analyse(&song(vec![track("", comp), track("", bass)]));
    assert_eq!(every(&a, 4.0, 4), changes);
    one_key(&a, "C major");
    assert!(a.tracks.iter().all(|t| t.used));
}

#[test]
fn too_little_to_go_on_is_no_chord() {
    let a = analyse(&song(vec![track("", vec![n(0.0, 4.0, 60)])]));
    assert!(a.chords.is_empty(), "{:?}", names(&a));
    let scale = (0..16).map(|i| n(i as f64 * 0.5, 0.5, [60, 62, 64, 65, 67, 69, 71, 72][i % 8]));
    let a = analyse(&song(vec![track("", scale.collect())]));
    assert!(
        a.chords.len() <= 2,
        "a scale is not a row of chords: {:?}",
        names(&a)
    );
}

#[test]
fn a_power_chord_is_not_given_a_third() {
    let riff = ["E5", "G5", "A5", "E5"];
    let a = analyse(&song(vec![track("gtr", blocks(&riff, 0.0, 4.0, 40))]));
    assert_eq!(names(&a), riff);
}

// --- meters -----------------------------------------------------------------

#[test]
fn a_waltz_changes_on_its_own_bar_lines() {
    let waltz = ["G", "Em", "C", "D7", "G", "Em", "C", "D7"];
    let mut notes = Vec::new();
    for (bar, name) in waltz.iter().enumerate() {
        let at = bar as f64 * 3.0;
        let v = voiced(name, 59);
        notes.push(n(at, 1.0, v[0] - 12));
        for beat in [1.0, 2.0] {
            for p in &v[1..] {
                notes.push(n(at + beat, 0.5, *p));
            }
        }
    }
    let a = analyse(&in_meter(song(vec![track("", notes)]), 3, 4));
    assert_eq!(every(&a, 3.0, 8), waltz);
    assert!(a.chords.iter().all(|s| s.at.0 % (3 * B) == 0));
    one_key(&a, "G major");
}

#[test]
fn six_eight_is_felt_in_two() {
    // Arpeggios in eighths, two chords a bar.
    let half = ["Am", "Dm", "G", "C", "F", "Bdim", "E7", "Am"];
    let mut notes = Vec::new();
    for (i, name) in half.iter().enumerate() {
        let v = voiced(name, 57);
        for (k, p) in v.iter().take(3).enumerate() {
            notes.push(n(i as f64 * 1.5 + k as f64 * 0.5, 0.5, *p));
        }
        notes.push(n(i as f64 * 1.5, 1.5, v[0] - 24));
        if v.len() > 3 {
            notes.push(n(i as f64 * 1.5, 1.5, v[3]));
        }
    }
    let a = analyse(&in_meter(song(vec![track("", notes)]), 6, 8));
    assert_eq!(every(&a, 1.5, 8), half);
    one_key(&a, "A minor");
}

#[test]
fn seven_eight_is_read_bar_by_bar() {
    let bars = ["Em", "D", "C", "D", "Em", "D", "C", "Em"];
    let a = analyse(&in_meter(
        song(vec![track("", blocks(&bars, 0.0, 3.5, 55))]),
        7,
        8,
    ));
    assert_eq!(every(&a, 3.5, 8), bars);
    one_key(&a, "E minor");
}

// --- keys -------------------------------------------------------------------

#[test]
fn a_twelve_bar_blues_is_in_the_key_of_its_first_chord() {
    let blues = [
        "C7", "C7", "C7", "C7", "F7", "F7", "C7", "C7", "G7", "F7", "C7", "G7",
    ];
    let a = analyse(&song(vec![
        track("", blocks(&blues, 0.0, 4.0, 58)),
        track("", roots(&blues, 0.0, 4.0)),
    ]));
    assert_eq!(every(&a, 4.0, 12), blues);
    assert_eq!(a.keys.len(), 1, "{:?}", keys(&a));
    let key = a.keys[0].key;
    assert_eq!(key.tonic, PitchClass(0));
    assert!(!key.mode.is_minor());
}

#[test]
fn a_raised_leading_note_is_still_minor() {
    let tune = ["Am", "Dm", "E7", "Am", "F", "Dm", "E7", "Am"];
    let a = analyse(&song(vec![track("", blocks(&tune, 0.0, 4.0, 57))]));
    assert_eq!(names(&a), tune);
    one_key(&a, "A minor");
}

#[test]
fn the_same_notes_are_major_or_minor_by_where_they_rest() {
    let major = ["C", "Am", "F", "G7", "C", "Am", "G7", "C"];
    let minor = ["Am", "F", "C", "Em", "Am", "F", "Em", "Am"];
    let of = |names: &[&str]| analyse(&song(vec![track("", blocks(names, 0.0, 4.0, 55))]));
    one_key(&of(&major), "C major");
    one_key(&of(&minor), "A minor");
}

#[test]
fn a_last_chorus_up_a_tone_is_a_new_key() {
    let mut names = looped(&POP, 4);
    names.extend(looped(&["D", "A", "Bm", "G"], 2));
    let a = analyse(&song(vec![
        track("", blocks(&names, 0.0, 4.0, 58)),
        track("", roots(&names, 0.0, 4.0)),
    ]));
    assert_eq!(every(&a, 4.0, 24), names);
    assert_eq!(
        keys(&a),
        [(0, "C major".to_string()), (64, "D major".to_string())]
    );
}

#[test]
fn borrowed_chords_and_secondary_dominants_do_not_change_the_key() {
    let tune = [
        "C", "E7", "Am", "D7", "G7", "C", "Fm", "C", "Ab", "Bb", "C", "C",
    ];
    let a = analyse(&song(vec![track("", blocks(&tune, 0.0, 4.0, 55))]));
    assert_eq!(every(&a, 4.0, 12), tune);
    one_key(&a, "C major");
}

#[test]
fn a_vamp_on_a_mode_is_in_that_mode() {
    let dorian = looped(&["Dm7", "G7"], 6);
    let a = analyse(&song(vec![track("", blocks(&dorian, 0.0, 4.0, 60))]));
    one_key(&a, "D dorian");
    let mixolydian = looped(&["G", "F", "C", "G"], 4);
    let a = analyse(&song(vec![track("", blocks(&mixolydian, 0.0, 4.0, 60))]));
    one_key(&a, "G mixolydian");
}

// --- which tracks count -----------------------------------------------------

/// A kit on any notes: kick, snare, closed and open hat, for `bars`.
fn kit(bars: usize, [kick, snare, hat, open]: [u8; 4], len: f64) -> Vec<PatternNote> {
    let mut out = Vec::new();
    for bar in 0..bars {
        let at = bar as f64 * 4.0;
        for beat in [0.0, 2.0, 2.5] {
            out.push(n(at + beat, len, kick));
        }
        for beat in [1.0, 3.0] {
            out.push(n(at + beat, len, snare));
        }
        for i in 0..7 {
            out.push(n(at + i as f64 * 0.5, len, hat));
        }
        out.push(n(at + 3.5, len, open));
    }
    out
}

const GM: [u8; 4] = [36, 38, 42, 46];

fn band() -> Vec<TrackNotes> {
    let names = looped(&POP, 4);
    vec![
        track("keys", blocks(&names, 0.0, 4.0, 60)),
        track("bass", roots(&names, 0.0, 4.0)),
    ]
}

#[test]
fn drums_are_known_by_what_they_play_whatever_they_are_called() {
    // The usual numbers, one pad after another, pads an octave up, and a kit
    // that happens to spell a chord.
    for pads in [GM, [60, 61, 62, 63], [72, 74, 78, 79], [48, 52, 55, 58]] {
        for len in [0.1, 0.25, 0.5] {
            let mut tracks = band();
            tracks.push(track("Track 7", kit(16, pads, len)));
            let a = analyse(&song(tracks));
            let v = a.tracks[2];
            assert!(!v.used, "{pads:?} at {len}: {v:?}");
            assert_eq!(v.why, Why::DrumNotes, "{pads:?}");
            assert_eq!(every(&a, 4.0, 16), looped(&POP, 4), "{pads:?}");
        }
    }
}

#[test]
fn a_kit_alone_has_no_key() {
    for pads in [GM, [60, 61, 62, 63]] {
        let a = analyse(&song(vec![track("MIDI 1", kit(8, pads, 0.25))]));
        assert!(!a.tracks[0].used, "{:?}", a.tracks[0]);
        assert!(a.chords.is_empty() && a.keys.is_empty());
    }
}

#[test]
fn a_name_or_an_instrument_settles_it() {
    let mut tracks = band();
    tracks.push(track("Perc 2", kit(16, GM, 0.25)));
    let mut kit = track("Track 9", kit(16, GM, 0.25));
    kit.drums = true;
    tracks.push(kit);
    tracks.push(track("Steel Drums", blocks(&looped(&POP, 4), 0.0, 4.0, 72)));
    let a = analyse(&song(tracks));
    assert_eq!(a.tracks[2].why, Why::DrumName);
    assert_eq!(a.tracks[3].why, Why::DrumKit);
    assert!(a.tracks[4].used, "steel drums are tuned");
}

#[test]
fn a_person_overrules_the_guess_both_ways() {
    let mut tracks = band();
    tracks[0].usage = Use::Never;
    let mut drums = track("Drums", kit(16, GM, 0.25));
    drums.usage = Use::Always;
    tracks.push(drums);
    let a = analyse(&song(tracks));
    assert_eq!((a.tracks[0].used, a.tracks[0].why), (false, Why::Told));
    assert_eq!((a.tracks[2].used, a.tracks[2].why), (true, Why::Told));
}

#[test]
fn a_held_note_that_completes_the_chord_counts() {
    // Bass and fifth on one track, the third held on another: without the pad
    // these are power chords.
    let open = track("gtr", blocks(&["C5", "A5", "C5", "A5"], 0.0, 4.0, 48));
    let a = analyse(&song(vec![open.clone()]));
    assert_eq!(names(&a), ["C5", "A5", "C5", "A5"]);
    let pad = track("pad", vec![n(0.0, 16.0, 76)]);
    let a = analyse(&song(vec![open, pad]));
    assert_eq!(a.tracks[1].why, Why::HeldAgrees);
    assert_eq!(every(&a, 4.0, 1), ["C"], "E over C and G is C major");
}

#[test]
fn a_held_note_that_clashes_does_not() {
    let mut tracks = band();
    tracks.push(track("pad", vec![n(0.0, 64.0, 73)]));
    let a = analyse(&song(tracks));
    assert_eq!((a.tracks[2].used, a.tracks[2].why), (false, Why::Clashes));
    assert_eq!(every(&a, 4.0, 16), looped(&POP, 4));
}

#[test]
fn one_struck_note_is_ignored_even_when_it_would_fit() {
    let mut tracks = band();
    let cowbell = (0..64).map(|i| n(i as f64, 0.25, 67)).collect();
    tracks.push(track("Track 3", cowbell));
    let a = analyse(&song(tracks));
    assert_eq!((a.tracks[2].used, a.tracks[2].why), (false, Why::OneNote));
}

#[test]
fn three_tracks_of_one_held_note_are_a_chord() {
    let held = |p: u8| track("pad", (0..4).map(|b| n(b as f64 * 4.0, 4.0, p)).collect());
    let a = analyse(&song(vec![held(48), held(64), held(67)]));
    assert_eq!(names(&a), ["C"]);
    assert!(a.tracks.iter().all(|t| t.used), "{:?}", a.tracks);
}

#[test]
fn a_chromatic_riser_says_nothing() {
    let mut tracks = band();
    let riser = (0..64)
        .map(|i| n(i as f64 * 0.25 + 48.0, 0.25, 40 + i as u8))
        .collect();
    tracks.push(track("riser", riser));
    let a = analyse(&song(tracks));
    assert_eq!((a.tracks[2].used, a.tracks[2].why), (false, Why::Chromatic));
    assert_eq!(every(&a, 4.0, 16), looped(&POP, 4));
}

#[test]
fn a_short_arpeggio_and_a_staccato_bass_are_not_drums() {
    let names = looped(&POP, 4);
    let mut arp = Vec::new();
    let mut bass = Vec::new();
    for (bar, name) in names.iter().enumerate() {
        let v = voiced(name, 72);
        for i in 0..16 {
            arp.push(n(bar as f64 * 4.0 + i as f64 * 0.25, 0.125, v[i % 3]));
        }
        for i in 0..8 {
            let root = 36 + Chord::parse(name).unwrap().root.0;
            bass.push(n(bar as f64 * 4.0 + i as f64 * 0.5, 0.2, root));
        }
    }
    let a = analyse(&song(vec![track("", arp.clone()), track("", bass)]));
    assert!(a.tracks.iter().all(|t| t.used), "{:?}", a.tracks);
    assert_eq!(every(&a, 4.0, 16), names);
    let alone = analyse(&song(vec![track("", arp)]));
    assert!(alone.tracks[0].used, "{:?}", alone.tracks[0]);
}

// --- what a note is ---------------------------------------------------------

fn label_of(a: &Analysis, notes: &[PatternNote], at: f64) -> NoteLabel {
    let i = notes
        .iter()
        .position(|x| x.at == MusicalTime::from_beats(at))
        .unwrap();
    a.label(notes)[i]
}

#[test]
fn ornaments_do_not_disturb_the_chord_and_are_called_what_they_are() {
    let names = looped(&POP, 2);
    let mut tune = vec![
        // A grace note into the third.
        n(0.0, 0.1, 75),
        n(0.1, 1.9, 76),
        // A neighbour turn on G.
        n(2.0, 0.5, 79),
        n(2.5, 0.5, 78),
        n(3.0, 1.0, 79),
        // Passing from B down to G over G.
        n(4.0, 1.0, 83),
        n(5.0, 0.5, 81),
        n(5.5, 2.5, 79),
    ];
    // A trill on C over Am, for a bar.
    for i in 0..16 {
        tune.push(n(8.0 + i as f64 * 0.25, 0.25, 72 + 2 * (i % 2)));
    }
    // An appoggiatura onto the third of F.
    tune.extend([n(12.0, 1.0, 71), n(13.0, 3.0, 69)]);
    let a = analyse(&song(vec![
        track("", blocks(&names, 0.0, 4.0, 60)),
        track("lead", tune.clone()),
    ]));
    assert_eq!(every(&a, 4.0, 8), names);
    let figure = |at| label_of(&a, &tune, at).figure;
    assert_eq!(figure(0.0), Some(Figure::Grace));
    assert_eq!(label_of(&a, &tune, 0.1).tone, Tone::Chord(4));
    assert_eq!(figure(2.5), Some(Figure::Neighbour));
    assert_eq!(label_of(&a, &tune, 2.5).tone, Tone::Outside);
    assert_eq!(figure(5.0), Some(Figure::Passing));
    assert_eq!(label_of(&a, &tune, 5.0).tone, Tone::Scale);
    assert_eq!(figure(8.25), Some(Figure::Neighbour));
    assert_eq!(figure(8.5), None);
    assert_eq!(figure(12.0), Some(Figure::Appoggiatura));
}

#[test]
fn a_suspension_is_held_from_the_chord_before() {
    let chords = ["C", "G", "C", "C"];
    let tune = vec![
        n(0.0, 4.0, 72),
        n(4.0, 2.0, 72),
        n(6.0, 2.0, 71),
        n(8.0, 8.0, 72),
    ];
    let a = analyse(&song(vec![
        track("", blocks(&chords, 0.0, 4.0, 55)),
        track("", roots(&chords, 0.0, 4.0)),
        track("lead", tune.clone()),
    ]));
    let l = label_of(&a, &tune, 4.0);
    // Heard as G with a suspended fourth or as Gsus4 resolving; both are right.
    let sus = matches!(l.figure, Some(Figure::Suspension))
        || a.at(MusicalTime::from_beats(5.0)).chord.unwrap().quality == Quality::Sus4;
    assert!(sus, "{l:?} {:?}", names(&a));
}

#[test]
fn a_note_is_described_in_words() {
    let key = Some(Key::new(PitchClass(10), Mode::Major));
    let chord = Chord::parse("Bb");
    let of = |p| {
        let tone = Tone::of(p, chord, key);
        notes::describe(p, NoteLabel { tone, figure: None }, chord, key)
    };
    assert_eq!(of(62), "D, the 3rd of Bb");
    assert_eq!(of(60), "C, in Bb major but not in Bb");
    assert_eq!(of(61), "Db, outside Bb major");
}

// --- pins -------------------------------------------------------------------

#[test]
fn a_pin_holds_exactly_where_it_was_put() {
    let mut input = song(band());
    let at = MusicalTime::from_beats(5.5);
    input.chord_pins.push(ChordPin {
        at,
        len: MusicalTime::BEAT,
        chord: Chord::parse("Edim"),
    });
    input.chord_pins.push(ChordPin {
        at: MusicalTime::from_beats(8.0),
        len: MusicalTime::BEAT * 4,
        chord: None,
    });
    let a = analyse(&input);
    assert_eq!(a.at(at).chord, Chord::parse("Edim"));
    assert_eq!(a.at(MusicalTime(at.0 - 1)).chord, Chord::parse("G"));
    assert_eq!(a.at(at + MusicalTime::BEAT).chord, Chord::parse("G"));
    assert_eq!(a.at(MusicalTime::from_beats(9.0)).chord, None);
    assert_eq!(a.at(MusicalTime::from_beats(12.0)).chord, Chord::parse("F"));
}

#[test]
fn a_pinned_key_holds_and_one_with_no_notes_under_it_too() {
    let mut input = song(band());
    let key = Key::new(PitchClass(9), Mode::HarmonicMinor);
    input.key_pins.push(KeySpan {
        at: MusicalTime::from_beats(16.0),
        len: MusicalTime::from_beats(16.0),
        key,
    });
    let a = analyse(&input);
    assert_eq!(a.at(MusicalTime::from_beats(20.0)).key, Some(key));
    // The relative of the key around it, which the rest would go over to if it
    // were asked to agree.
    let around = analyse(&song(band()));
    for beat in [0.0, 15.0, 32.0] {
        let t = MusicalTime::from_beats(beat);
        assert_eq!(a.at(t).key, around.at(t).key, "beat {beat}");
    }
    assert_eq!(a.keys.len(), 3, "{:?}", keys(&a));
    let mut input = song(Vec::new());
    input.key_pins.push(KeySpan {
        at: MusicalTime::ZERO,
        len: MusicalTime::BEAT,
        key,
    });
    assert_eq!(analyse(&input).keys.len(), 1);
}

// --- the edges --------------------------------------------------------------

#[test]
fn nothing_is_nothing() {
    let a = analyse(&song(Vec::new()));
    assert_eq!(a, Analysis::default());
    let a = analyse(&song(vec![track("", Vec::new())]));
    assert_eq!(a.tracks[0].why, Why::Empty);
    assert!(a.keys.is_empty());
    assert_eq!(a.at(MusicalTime::ZERO), Harmony::default());
    assert!(a.chords_in(MusicalTime::ZERO, MusicalTime::BEAT).is_empty());
}

#[test]
fn notes_in_any_order_before_zero_or_far_out_are_survived() {
    let mut notes = blocks(&POP, 0.0, 4.0, 60);
    notes.reverse();
    notes.push(n(-4.0, 1.0, 60));
    notes.push(n(0.0, 0.0, 61));
    notes.push(n(4.0e6, 1.0, 61));
    let a = analyse(&song(vec![track("", notes)]));
    assert_eq!(every(&a, 4.0, 4), POP);
}

#[test]
fn spans_in_a_range_are_the_ones_that_touch_it() {
    let a = analyse(&song(vec![track("", blocks(&POP, 0.0, 4.0, 60))]));
    let of = |from: f64, to: f64| {
        a.chords_in(MusicalTime::from_beats(from), MusicalTime::from_beats(to))
            .iter()
            .map(|s| s.chord.name(None))
            .collect::<Vec<_>>()
    };
    assert_eq!(of(4.0, 8.0), ["G"]);
    assert_eq!(of(3.0, 9.0), ["C", "G", "Am"]);
    assert!(of(20.0, 30.0).is_empty());
}

// --- whole arrangements -----------------------------------------------------

/// A row of numbers that looks random and is the same every time.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) as usize % sides
    }

    fn pick<'a, T>(&mut self, of: &'a [T]) -> &'a T {
        &of[self.roll(of.len())]
    }
}

/// A song somebody might write: one progression in some key, played by a
/// rhythm part, a bass, a tune with passing notes and a kit, by hand.
fn arrangement(seed: u64) -> (Input, Vec<Chord>, Key) {
    let d = &mut Dice(seed * 7919 + 13);
    const MAJOR: &[&[&str]] = &[
        &["C", "G", "Am", "F"],
        &["C", "Am", "Dm7", "G7"],
        &["C", "F", "G", "C"],
        &["C", "Em", "F", "G"],
        &["C", "Am", "F", "G"],
        &["Cmaj7", "Am7", "Dm7", "G7"],
    ];
    const MINOR: &[&[&str]] = &[
        &["Am", "F", "Dm", "E"],
        &["Am", "Dm", "E7", "Am"],
        &["Am", "G", "F", "E"],
        &["Am", "Em", "F", "E7"],
    ];
    let minor = d.roll(3) == 0;
    let names = *d.pick(if minor { MINOR } else { MAJOR });
    let up = d.roll(12) as i32;
    let home = Key::new(
        PitchClass(if minor { 9 } else { 0 }).up(up),
        if minor { Mode::Minor } else { Mode::Major },
    );
    let chords: Vec<Chord> = looped(names, 6)
        .iter()
        .map(|n| {
            let c = Chord::parse(n).unwrap();
            Chord::new(c.root.up(up), c.quality)
        })
        .collect();
    let (texture, walking) = (d.roll(4), d.roll(2) == 0);
    let mut rhythm = Vec::new();
    let mut bass = Vec::new();
    let mut tune: Vec<PatternNote> = Vec::new();
    for (bar, c) in chords.iter().enumerate() {
        let at = bar as f64 * 4.0;
        let root = 55 + PitchClass(c.root.0).above(PitchClass(7));
        let v: Vec<u8> = c.quality.intervals().iter().map(|i| root + i).collect();
        match texture {
            0 => v.iter().for_each(|p| rhythm.push(n(at, 4.0, *p))),
            1 => (0..8).for_each(|i| rhythm.push(n(at + i as f64 * 0.5, 0.5, v[i % v.len()]))),
            2 => {
                for hit in [0.0, 1.5, 3.0] {
                    v.iter().for_each(|p| rhythm.push(n(at + hit, 0.4, *p)));
                }
            }
            _ => {
                for i in 0..8 {
                    v[1..]
                        .iter()
                        .for_each(|p| rhythm.push(n(at + i as f64 * 0.5, 0.3, *p)));
                }
            }
        }
        let low = 36 + c.root.0;
        if walking {
            let third = c.quality.intervals()[1];
            for (i, p) in [low, low + third, low + 7, low + 9].iter().enumerate() {
                bass.push(n(at + i as f64, 0.9, *p));
            }
        } else {
            bass.push(n(at, 1.5, low));
            bass.push(n(at + 2.0, 1.5, low));
        }
        // A tune mostly on the chord, walking through the key between.
        let mut step = d.roll(7) as i32;
        let mut t = 0.0;
        while t < 4.0 {
            let len = *d.pick(&[0.5, 0.5, 1.0, 1.0, 2.0]);
            let len = f64::min(len, 4.0 - t);
            let on = t.fract() == 0.0;
            let mut p = 72 + home.tonic.0 as i32 + home.step(step);
            while on && len >= 1.0 && !c.contains(PitchClass::new(p)) {
                step += 1;
                p = 72 + home.tonic.0 as i32 + home.step(step);
            }
            tune.push(n(at + t, len * 0.95, p.min(120) as u8));
            step += *d.pick(&[-2, -1, -1, 1, 1, 2]);
            step = step.clamp(-4, 9);
            t += len;
        }
    }
    // By hand: a sixty-fourth early or late.
    for part in [&mut rhythm, &mut bass, &mut tune] {
        for x in part.iter_mut() {
            x.at.0 = (x.at.0 + d.roll(121) as i64 - 60).max(0);
        }
    }
    let mut tracks = vec![track("", rhythm), track("", bass), track("", tune)];
    if d.roll(2) == 0 {
        tracks.push(track("", kit(chords.len(), GM, 0.2)));
    }
    (song(tracks), chords, home)
}

#[test]
fn whole_arrangements_are_read_bar_by_bar() {
    let (mut bars, mut right, mut homes) = (0, 0, 0);
    let mut wrong = Vec::new();
    for seed in 0..60 {
        let (input, chords, home) = arrangement(seed);
        let a = analyse(&input);
        let same = |k: Key| k.tonic == home.tonic && k.mode.is_minor() == home.mode.is_minor();
        match a.keys.as_slice() {
            [k] if same(k.key) => homes += 1,
            _ => wrong.push(format!("{seed}: {} read as {:?}", home.name(), keys(&a))),
        }
        for (bar, c) in chords.iter().enumerate() {
            let heard = a.at(MusicalTime::from_beats(bar as f64 * 4.0 + 1.0)).chord;
            // The right root, and the right third: a seventh more or less is
            // the tune's doing as often as not.
            let third = |c: Chord| c.contains(c.root.up(4));
            bars += 1;
            if heard.is_some_and(|h| h.root == c.root && third(h) == third(*c)) {
                right += 1;
            } else {
                let heard = heard.map_or("-".into(), |h| h.name(None));
                wrong.push(format!("{seed}/{bar}: {} read as {heard}", c.name(None)));
            }
        }
        assert!(
            a.tracks[..3].iter().all(|t| t.used),
            "{seed}: {:?}",
            a.tracks
        );
        assert!(
            a.tracks.get(3).is_none_or(|t| !t.used),
            "{seed}: {:?}",
            a.tracks[3]
        );
    }
    let shown = &wrong[..wrong.len().min(40)];
    assert!(
        right * 100 >= bars * 98 && homes >= 57,
        "{right} of {bars} bars, {homes} of 60 keys: {shown:#?}"
    );
}

#[test]
fn the_same_song_in_another_key_is_the_same_analysis() {
    for seed in 0..6 {
        let (input, _, _) = arrangement(seed);
        let here = analyse(&input);
        for up in [1, 5, 6] {
            let mut other = input.clone();
            for t in other.tracks.iter_mut().take(3) {
                t.notes.iter_mut().for_each(|n| n.pitch += up);
            }
            let there = analyse(&other);
            let moved: Vec<_> = here
                .chords
                .iter()
                .map(|s| (s.at, s.chord.root.up(up as i32)))
                .collect();
            let got: Vec<_> = there.chords.iter().map(|s| (s.at, s.chord.root)).collect();
            assert_eq!(moved, got, "{seed} up {up}");
        }
    }
}

/// Fifty tracks, ten minutes: a hundred and twenty thousand notes.
fn enormous() -> Input {
    let (one, _, _) = arrangement(3);
    let mut tracks = Vec::new();
    for i in 0..50 {
        let t = &one.tracks[i % 3];
        let mut notes = Vec::new();
        for round in 0..13 {
            let by = MusicalTime::from_beats(96.0) * round;
            notes.extend(t.notes.iter().map(|n| PatternNote {
                at: n.at + by,
                ..*n
            }));
        }
        tracks.push(track("", notes));
    }
    song(tracks)
}

#[test]
fn a_long_song_does_not_take_long() {
    let input = enormous();
    let notes: usize = input.tracks.iter().map(|t| t.notes.len()).sum();
    let from = std::time::Instant::now();
    let a = analyse(&input);
    let took = from.elapsed();
    eprintln!("{notes} notes in {took:?}: {} chords", a.chords.len());
    // Unoptimised, on a machine doing other things. A release build is some
    // twenty times quicker.
    assert!(took.as_millis() < 1500, "{notes} notes took {took:?}");
}
