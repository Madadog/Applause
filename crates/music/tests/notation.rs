//! What a score says about notes that were only played: every case here is a
//! few notes in, and a line of text out.

use std::sync::Arc;

use applause_music::notation::kit::general_midi;
use applause_music::notation::write::{Item, Voice};
use applause_music::notation::{bars, feel, Bar, NoteRef, Options, Part, Played, Setting};
use applause_music::theory::{Chord, ChordSpan, Key, KeySpan};
use applause_time::{MusicalTime, TempoMap, PPQN};

/// `(beat, beats, pitch)`.
type N = (f64, f64, u8);

fn ticks(beats: f64) -> MusicalTime {
    MusicalTime((beats * PPQN as f64).round() as i64)
}

fn played(notes: &[N]) -> Vec<Played> {
    let mut out: Vec<Played> = (notes.iter().enumerate())
        .map(|(i, (at, len, pitch))| Played {
            id: NoteRef {
                clip: 1,
                note: i as u64,
            },
            at: ticks(*at),
            len: ticks(*len),
            pitch: *pitch,
            string: None,
        })
        .collect();
    out.sort_by_key(|n| (n.at, n.pitch));
    out
}

struct Song {
    tempo: TempoMap,
    keys: Vec<KeySpan>,
    chords: Vec<ChordSpan>,
    how: Options,
}

impl Song {
    fn new(numer: u8, denom: u8, key: &str) -> Self {
        let mut tempo = TempoMap::constant(120.0);
        tempo.set_meter_at(MusicalTime::ZERO, numer, denom);
        Self {
            tempo,
            keys: vec![KeySpan {
                at: MusicalTime::ZERO,
                len: ticks(10_000.0),
                key: Key::parse(key).unwrap(),
            }],
            chords: Vec::new(),
            how: Options {
                setting: Setting::One(applause_music::notation::Clef::Treble),
                ..Default::default()
            },
        }
    }

    fn bars(&self, notes: &[Played]) -> Vec<Bar> {
        let end = notes.iter().map(|n| n.at + n.len).max().unwrap_or_default();
        bars(&self.tempo, &self.keys, end)
    }

    fn part(&self, notes: &[N]) -> (Part, Vec<Bar>) {
        let notes = played(notes);
        let bars = self.bars(&notes);
        let mut part = Part::default();
        part.read(&notes, &bars, &self.chords, &self.how);
        (part, bars)
    }

    /// Every bar, `|` between them and `/` between voices.
    fn says(&self, notes: &[N]) -> String {
        let (mut part, bars) = self.part(notes);
        let mut out = Vec::new();
        for b in 0..bars.len() {
            for staff in 0..part.clefs().len() {
                let bar = part.bar(b, staff, &bars);
                let voices: Vec<String> = bar.written.voices.iter().map(voice).collect();
                out.push(voices.join(" / "));
            }
        }
        out.join(" | ")
    }
}

fn voice(v: &Voice) -> String {
    let items: Vec<String> = (v.items.iter().enumerate())
        .map(|(i, item)| {
            let bracket = v.brackets.iter().find(|b| b.items.contains(&i));
            format!(
                "{}{}",
                one(item),
                bracket.map_or(String::new(), |b| format!(":{}", b.n))
            )
        })
        .collect();
    items.join(" ")
}

/// `C#5+E5.8~`: the notes, the value, and a tie.
fn one(i: &Item) -> String {
    let value = i.value.name().replace("1/", "");
    if i.whole_bar {
        return "r".into();
    }
    if i.is_rest() {
        return format!("r{value}");
    }
    let heads: Vec<String> = (i.heads.iter())
        .map(|h| {
            let sign = match h.sign {
                None => String::new(),
                Some(s) => {
                    let mark = ["bb", "b", "n", "#", "##"][(s.alter + 2) as usize];
                    match s.courtesy {
                        true => format!("({mark})"),
                        false => mark.into(),
                    }
                }
            };
            format!("{}{sign}{}", h.name.letter(), h.name.octave())
        })
        .collect();
    let grace = "'".repeat(i.graces.len());
    let tie = if i.heads.iter().any(|h| h.tied_out) {
        "~"
    } else {
        ""
    };
    let short = if i.short { "!" } else { "" };
    format!("{grace}{}.{value}{short}{tie}", heads.join("+"))
}

fn four(notes: &[N]) -> String {
    Song::new(4, 4, "C major").says(notes)
}

#[test]
fn what_is_exactly_on_the_grid_is_written_as_it_stands() {
    assert_eq!(
        four(&[
            (0.0, 1.0, 60),
            (1.0, 0.5, 62),
            (1.5, 0.5, 64),
            (2.0, 1.5, 65),
            (3.5, 0.5, 67)
        ]),
        "C4.4 D4.8 E4.8 F4.4. G4.8"
    );
    // An eighth and then nothing is an eighth and a rest: somebody put it so.
    assert_eq!(four(&[(0.0, 0.5, 60), (1.0, 1.0, 62)]), "C4.8 r8 D4.4 r2");
}

#[test]
fn sloppy_playing_reads_as_what_was_meant() {
    // Up to forty milliseconds out either way, gaps and overlaps of any kind.
    assert_eq!(
        four(&[
            (0.04, 0.85, 60),
            (0.96, 0.52, 62),
            (1.46, 0.38, 64),
            (2.05, 1.5, 65),
            (3.47, 0.44, 67)
        ]),
        "C4.4 D4.8 E4.8 F4.4. G4.8"
    );
    // A chord rolled over fifty milliseconds is a chord.
    assert_eq!(
        four(&[
            (0.0, 1.95, 60),
            (0.05, 1.9, 64),
            (0.1, 1.8, 67),
            (2.03, 1.8, 60)
        ]),
        "C4+E4+G4.2 C4.2"
    );
}

#[test]
fn a_note_cut_short_has_a_dot_and_not_a_rest() {
    let short: Vec<N> = (0..4).map(|i| (i as f64 + 0.01, 0.3, 60)).collect();
    assert_eq!(four(&short), "C4.4! C4.4! C4.4! C4.4!");
}

#[test]
fn triplets_are_heard_among_straight_notes() {
    let third = 1.0 / 3.0;
    assert_eq!(
        four(&[
            (0.0, third, 60),
            (third, third, 62),
            (2.0 * third, third, 64),
            (1.0, 0.5, 65),
            (1.5, 0.5, 64),
            (2.0, 2.0, 62)
        ]),
        "C4.8:3 D4.8:3 E4.8:3 F4.8 E4.8 D4.2"
    );
    // Played by a person, with the middle one late.
    assert_eq!(
        four(&[
            (0.01, 0.3, 60),
            (0.36, 0.3, 62),
            (0.65, 0.3, 64),
            (1.0, 2.9, 65)
        ]),
        "C4.8:3 D4.8:3 E4.8:3 F4.2."
    );
    // Three quarters in the time of two.
    assert_eq!(
        four(&[
            (0.0, 2.0 * third, 60),
            (2.0 * third, 2.0 * third, 62),
            (4.0 * third, 2.0 * third, 64),
            (2.0, 2.0, 65)
        ]),
        "C4.4:3 D4.4:3 E4.4:3 F4.2"
    );
    // A long and a short one.
    assert_eq!(
        four(&[
            (0.0, 2.0 * third, 60),
            (2.0 * third, third, 62),
            (1.0, 3.0, 64)
        ]),
        "C4.4:3 D4.8:3 E4.2."
    );
}

#[test]
fn fast_notes_have_to_be_proved() {
    // Eight thirty-seconds are eight thirty-seconds...
    let fast: Vec<N> = (0..8)
        .map(|i| (i as f64 / 8.0, 0.125, [60, 62, 64, 65, 67][i % 5]))
        .collect();
    assert!(four(&fast).starts_with("C4.32 D4.32 E4.32 F4.32 G4.32 C4.32 D4.32 E4.32 r4"));
    // ...but one sixteenth a little late is a sixteenth.
    assert_eq!(
        four(&[
            (0.0, 0.25, 60),
            (0.32, 0.2, 62),
            (0.5, 0.5, 64),
            (1.0, 3.0, 65)
        ]),
        "C4.16 D4.16 E4.8 F4.2."
    );
}

#[test]
fn a_quick_decoration_is_a_grace_note() {
    assert_eq!(
        four(&[(0.93, 0.06, 62), (1.0, 1.0, 64), (2.0, 2.0, 60)]),
        "r4 'E4.4 C4.2"
    );
}

#[test]
fn swing_is_written_straight_and_says_so() {
    let mut notes: Vec<N> = Vec::new();
    for b in 0..8 {
        let b = b as f64;
        notes.push((b, 0.6, 60));
        notes.push((b + 0.66, 0.3, 62));
    }
    let mut song = Song::new(4, 4, "C major");
    let p = played(&notes);
    let heard = feel(&p, &song.bars(&p));
    song.how.swing = heard.swing();
    assert!(song.how.swing.is_some(), "{heard:?}");
    let bar = "C4.8 D4.8 C4.8 D4.8 C4.8 D4.8 C4.8 D4.8";
    assert_eq!(song.says(&notes), format!("{bar} | {bar}"));

    // Straight eighths are not a swing, and neither are triplets.
    let even: Vec<N> = (0..16).map(|i| (i as f64 * 0.5, 0.5, 60)).collect();
    let p = played(&even);
    assert_eq!(feel(&p, &song.bars(&p)).swing(), None);
    let threes: Vec<N> = (0..24).map(|i| (i as f64 / 3.0, 0.33, 60)).collect();
    let p = played(&threes);
    assert_eq!(feel(&p, &song.bars(&p)).swing(), None);
}

#[test]
fn held_notes_under_a_tune_are_a_second_voice() {
    assert_eq!(
        four(&[
            (0.0, 4.0, 60),
            (0.0, 1.0, 72),
            (1.0, 1.0, 74),
            (2.0, 2.0, 76)
        ]),
        "C5.4 D5.4 E5.2 / C4.1"
    );
    // But notes that only overlap a little are one.
    assert_eq!(
        four(&[(0.0, 1.06, 72), (1.0, 1.08, 74), (2.0, 2.0, 76)]),
        "C5.4 D5.4 E5.2"
    );
}

#[test]
fn notes_are_tied_over_bar_lines_and_beats() {
    assert_eq!(
        four(&[(0.0, 3.0, 60), (3.0, 2.0, 62), (5.0, 3.0, 64)]),
        "C4.2. D4.4~ | D4.4 E4.2."
    );
    assert_eq!(
        four(&[(0.0, 1.5, 60), (1.5, 1.0, 62), (2.5, 1.5, 64)]),
        "C4.4. D4.8~ D4.8 E4.4."
    );
}

#[test]
fn accidentals_last_a_bar_and_are_recalled_in_the_next() {
    assert_eq!(
        Song::new(4, 4, "G major").says(&[
            (0.0, 1.0, 66),
            (1.0, 1.0, 65),
            (2.0, 1.0, 65),
            (3.0, 1.0, 66),
            (4.0, 2.0, 66),
            (6.0, 2.0, 67)
        ]),
        "F4.4 E#4.4 E4.4 F4.4 | F4.2 G4.2"
    );
    let blue = four(&[(0.0, 2.0, 63), (2.0, 2.0, 62), (4.0, 4.0, 64)]);
    assert_eq!(blue, "Eb4.2 D4.2 | E(n)4.1");
}

#[test]
fn a_chord_decides_how_its_notes_are_spelled() {
    let mut song = Song::new(4, 4, "C major");
    song.chords = vec![ChordSpan {
        at: MusicalTime::ZERO,
        len: ticks(4.0),
        chord: Chord::parse("E7").unwrap(),
    }];
    assert_eq!(song.says(&[(0.0, 4.0, 68)]), "G#4.1");
    song.chords[0].chord = Chord::parse("Fm").unwrap();
    assert_eq!(song.says(&[(0.0, 4.0, 68)]), "Ab4.1");
}

#[test]
fn compound_and_uneven_meters_keep_their_beats() {
    let six: Vec<N> = (0..6).map(|i| (i as f64 * 0.5, 0.5, 60)).collect();
    let song = Song::new(6, 8, "C major");
    let (mut part, bars) = song.part(&six);
    let bar = part.bar(0, 0, &bars);
    assert_eq!(bar.written.voices[0].beams, [0..3, 3..6]);

    let seven: Vec<N> = (0..7).map(|i| (i as f64 * 0.5, 0.5, 60)).collect();
    let (mut part, bars) = Song::new(7, 8, "C major").part(&seven);
    let bar = part.bar(0, 0, &bars);
    assert_eq!(bar.written.voices[0].beams, [0..2, 2..4, 4..7]);

    // Eighths in 4/4 go in fours, and sixteenths by the beat.
    let (mut part, bars) = Song::new(4, 4, "C major").part(
        &[
            (0.0, 0.5, 60),
            (0.5, 0.5, 60),
            (1.0, 0.5, 60),
            (1.5, 0.5, 60),
        ]
        .into_iter()
        .chain((0..8).map(|i| (2.0 + i as f64 * 0.25, 0.25, 60)))
        .collect::<Vec<N>>(),
    );
    let bar = part.bar(0, 0, &bars);
    assert_eq!(bar.written.voices[0].beams, [0..4, 4..8, 8..12]);
}

#[test]
fn a_part_that_spans_the_keyboard_gets_both_staves() {
    let mut song = Song::new(4, 4, "C major");
    song.how.setting = Setting::Auto;
    let mut notes: Vec<N> = Vec::new();
    for b in 0..4 {
        let b = b as f64;
        notes.extend([(b, 1.0, 43), (b, 1.0, 67), (b, 1.0, 76)]);
    }
    let (part, _) = song.part(&notes);
    assert_eq!(part.clefs().len(), 2);
    // The bass line alone needs one, and a guitar's lowest strings another.
    let (part, _) = song.part(&[(0.0, 1.0, 45), (1.0, 1.0, 52), (2.0, 1.0, 57)]);
    assert_eq!(part.clefs(), [applause_music::notation::Clef::Bass]);
    let (part, _) = song.part(&[(0.0, 1.0, 28), (1.0, 1.0, 33), (2.0, 1.0, 40)]);
    assert_eq!(part.clefs(), [applause_music::notation::Clef::BassLow]);
}

#[test]
fn drums_are_hands_over_feet_and_have_no_lengths() {
    let mut song = Song::new(4, 4, "C major");
    song.how.kit = Some(Arc::new(general_midi()));
    let mut notes: Vec<N> = (0..8).map(|i| (i as f64 * 0.5, 0.1, 42)).collect();
    notes.extend([
        (0.0, 0.1, 36),
        (2.0, 3.0, 36),
        (1.0, 0.1, 38),
        (3.0, 0.1, 38),
    ]);
    let (mut part, bars) = song.part(&notes);
    let bar = part.bar(0, 0, &bars);
    let [hands, feet] = &bar.written.voices[..] else {
        panic!("two voices");
    };
    assert_eq!(hands.items.len(), 8);
    assert!(hands.items.iter().all(|i| !i.down && i.value.log == 3));
    assert_eq!(hands.items[2].heads.len(), 2, "the snare is under the hat");
    let kicks: Vec<_> = feet.items.iter().filter(|i| !i.is_rest()).collect();
    assert_eq!(kicks.len(), 2);
    assert!(kicks.iter().all(|i| i.down && i.value.log == 2));
    assert!(feet.items.iter().filter(|i| i.is_rest()).all(|i| i.hidden));
}

#[test]
fn an_edit_writes_out_only_the_bars_it_touched() {
    let song = Song::new(4, 4, "C major");
    let mut notes: Vec<N> = (0..400)
        .map(|i| (i as f64 * 0.5, 0.5, 60 + (i % 12) as u8))
        .collect();
    let (mut part, bars) = song.part(&notes);
    for b in 0..bars.len() {
        part.bar(b, 0, &bars);
    }
    assert_eq!(part.written, bars.len());
    notes[100].2 += 2;
    part.read(&played(&notes), &bars, &song.chords, &song.how);
    for b in 0..bars.len() {
        part.bar(b, 0, &bars);
    }
    assert!(
        part.written - bars.len() <= 2,
        "{} bars",
        part.written - bars.len()
    );
}

#[test]
fn every_bar_is_full_whatever_is_thrown_at_it() {
    // A small generator of nonsense: every voice of every bar must still add
    // up, and every note must be somewhere.
    let mut seed = 7u32;
    let mut dice = |n: u32| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) % n
    };
    for (numer, denom) in [
        (4, 4),
        (3, 4),
        (6, 8),
        (7, 8),
        (5, 4),
        (12, 8),
        (2, 2),
        (5, 16),
    ] {
        let mut song = Song::new(numer, denom, "Eb major");
        song.how.setting = Setting::Auto;
        for drums in [false, true] {
            song.how.kit = drums.then(|| Arc::new(general_midi()));
            let notes: Vec<N> = (0..300)
                .map(|_| {
                    let at = dice(64_000) as f64 / 1000.0;
                    (at, 0.02 + dice(3000) as f64 / 1000.0, 30 + dice(60) as u8)
                })
                .collect();
            let (mut part, bars) = song.part(&notes);
            let mut seen = std::collections::BTreeSet::new();
            for b in 0..bars.len() {
                for staff in 0..part.clefs().len() {
                    let bar = part.bar(b, staff, &bars);
                    for v in &bar.written.voices {
                        let mut at = 0;
                        for i in &v.items {
                            assert!(
                                (i.at - at).abs() <= 2,
                                "{numer}/{denom} bar {b}: {}",
                                voice(v)
                            );
                            at = if i.whole_bar { bars[b].len } else { i.end() };
                            seen.extend(i.heads.iter().chain(&i.graces).map(|h| h.id));
                        }
                        assert!(
                            (at - bars[b].len).abs() <= 2,
                            "{numer}/{denom} bar {b}: {}",
                            voice(v)
                        );
                    }
                }
            }
            assert_eq!(seen.len(), notes.len(), "{numer}/{denom} drums {drums}");
        }
    }
}
