//! Whether the bass and the chords play what somebody who knew the changes
//! would: not that the code runs, but that the notes are right.

use applause_music::grooves::PartKind;
use applause_music::harmony::{progression, Backing, Harmony};
use applause_music::param::Params;
use applause_music::player::{Preset, Role};
use applause_music::{bass, comp, Chord, ChordSpan, Key, Mode, Pattern, PatternNote, PitchClass};
use applause_time::{MusicalTime, PPQN};
use std::collections::{BTreeMap, BTreeSet};

const BAR: i64 = 4 * PPQN;

fn c_major() -> Key {
    Key::new(PitchClass(0), Mode::Major)
}

fn over(id: &str, meter: (u8, u8), bars: u32) -> Backing {
    let p = progression(id).unwrap();
    let key = match p.minor {
        true => Key::new(PitchClass(9), Mode::Minor),
        false => c_major(),
    };
    Backing::new(key, meter, bars).with_chords(p.over(key, meter, bars))
}

fn everybody() -> impl Iterator<Item = &'static Preset> {
    bass::presets().iter().chain(comp::presets())
}

fn played(id: &str, backing: &Backing, knobs: &[(&str, f32)]) -> Pattern {
    let preset = bass::find(id).or(comp::find(id)).expect(id);
    preset.play(backing, &Params::of(knobs))
}

/// With nothing moved off the grid.
const STRAIGHT: [(&str, f32); 2] = [("swing", 50.0), ("humanise", 0.0)];

fn onsets(p: &Pattern) -> BTreeSet<i64> {
    p.notes.iter().map(|n| n.at.0).collect()
}

fn places(p: &Pattern) -> Vec<(i64, i64, u8)> {
    p.notes.iter().map(|n| (n.at.0, n.len.0, n.pitch)).collect()
}

/// The note struck at each chord change, the lowest if there are several, or
/// else the lowest still sounding. (A slide is the old note held into the new
/// one, so what is struck is what counts.)
fn under_each_change(p: &Pattern, harmony: &Harmony) -> Vec<(Chord, Option<PatternNote>)> {
    let at = |t: i64| {
        let struck = |n: &&PatternNote| (n.at.0 - t).abs() <= 60;
        let struck = p.notes.iter().filter(struck).min_by_key(|n| n.pitch);
        let sounding = |n: &&PatternNote| n.at.0 <= t + 60 && n.at.0 + n.len.0 > t + 60;
        struck.or(p.notes.iter().filter(sounding).min_by_key(|n| n.pitch))
    };
    let all = harmony.segments().iter();
    all.map(|s| (s.chord, at(s.at).copied())).collect()
}

#[test]
fn ids_are_unique_and_everything_a_preset_names_exists() {
    let mut seen = BTreeSet::new();
    for p in everybody() {
        assert!(seen.insert(p.id), "{} twice", p.id);
        assert_eq!(p.engine().id, p.engine, "{}: no such engine", p.id);
        let knobs = p.knobs();
        let ids: BTreeSet<&str> = knobs.iter().map(|k| k.id).collect();
        assert_eq!(ids.len(), knobs.len(), "{}: a knob twice", p.id);
        for (id, value) in p.settings() {
            if id == "meter" {
                continue;
            }
            let spec = knobs.iter().find(|k| k.id == id);
            let spec = spec.unwrap_or_else(|| panic!("{}: no knob {id}", p.id));
            assert_eq!(spec.default, value, "{}: {id} out of reach", p.id);
        }
    }
    assert!(bass::presets().len() >= 50 && bass::ENGINES.len() >= 15);
    assert!(comp::presets().len() >= 45);
}

#[test]
fn no_two_presets_play_the_same_thing() {
    let backing = over("pop", (4, 4), 8);
    let mut seen: BTreeMap<Vec<(i64, i64, u8)>, &str> = BTreeMap::new();
    let mut twins = Vec::new();
    for p in everybody() {
        let notes = places(&p.play(&backing, &Params::new()));
        if let Some(other) = seen.insert(notes, p.id) {
            twins.push((p.id, other));
        }
    }
    assert!(twins.is_empty(), "the same by another name: {twins:?}");
}

#[test]
fn every_change_is_met_with_a_note_of_the_new_chord() {
    let mut wrong = Vec::new();
    for id in ["pop", "two-five", "blues", "minor-pop", "salsa"] {
        let backing = over(id, (4, 4), 8);
        let harmony = Harmony::new(backing.key, &backing.chords, backing.len);
        for p in bass::presets() {
            let line = p.play(&backing, &Params::of(&STRAIGHT));
            for (i, (chord, note)) in under_each_change(&line, &harmony).iter().enumerate() {
                // A drone is the one line that does not care.
                if p.tags().any(|t| t == "drone" || t == "pedal") {
                    continue;
                }
                let Some(n) = note else { continue };
                let pc = PitchClass::new(n.pitch as i32);
                if !chord.contains(pc) {
                    let chord = chord.name(None);
                    wrong.push(format!(
                        "{} over {id}: {} under {chord} ({i})",
                        p.id, n.pitch
                    ));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} wrong: {wrong:#?}", wrong.len());
}

#[test]
fn chords_are_made_of_the_notes_of_the_chord() {
    let backing = over("two-five", (4, 4), 8);
    let harmony = Harmony::new(backing.key, &backing.chords, backing.len);
    for p in comp::presets() {
        let part = p.play(&backing, &Params::of(&STRAIGHT));
        assert!(!part.notes.is_empty(), "{} is silent", p.id);
        let wrong = part
            .notes
            .iter()
            .filter(|n| {
                let pc = PitchClass::new(n.pitch as i32);
                // Early notes belong to the chord that is about to come.
                let here = harmony.chord_at(n.at);
                let soon = harmony.chord_at(MusicalTime(n.at.0 + PPQN));
                let ninth = |c: Chord| pc == c.root.up(2);
                let fifth = |c: Chord| pc == c.root.up(7);
                !(here.contains(pc)
                    || soon.contains(pc)
                    || ninth(here)
                    || ninth(soon)
                    || fifth(here))
            })
            .count();
        assert_eq!(wrong, 0, "{} plays {wrong} strangers", p.id);
    }
}

#[test]
fn a_walking_line_moves_by_step_into_every_new_chord() {
    for id in [
        "bass/walking",
        "bass/walking-chromatic",
        "bass/walking-inside",
    ] {
        for over_what in ["two-five", "turnaround", "blues", "pop"] {
            let backing = over(over_what, (4, 4), 12);
            let mut knobs = STRAIGHT.to_vec();
            knobs.extend([("skips", 0.0), ("vary", 0.0)]);
            let line = played(id, &backing, &knobs);
            assert_eq!(line.notes.len(), 48, "{id}: a note on every beat");
            let harmony = Harmony::new(backing.key, &backing.chords, backing.len);
            let mut by_step = 0;
            let changes = &harmony.segments()[1..];
            for s in changes {
                let i = line.notes.iter().position(|n| n.at.0 == s.at).unwrap();
                let d = line.notes[i].pitch.abs_diff(line.notes[i - 1].pitch);
                assert!(
                    matches!(d, 1 | 2 | 5 | 7),
                    "{id} over {over_what}: leaps {d}"
                );
                by_step += (d <= 2) as usize;
            }
            assert!(
                by_step * 10 >= changes.len() * 7,
                "{id} over {over_what}: only {by_step} of {} by step",
                changes.len()
            );
        }
    }
}

#[test]
fn a_slash_chord_gets_the_bass_note_it_asks_for() {
    let spans = vec![
        ChordSpan {
            at: MusicalTime(0),
            len: MusicalTime(BAR),
            chord: Chord::parse("C").unwrap(),
        },
        ChordSpan {
            at: MusicalTime(BAR),
            len: MusicalTime(BAR),
            chord: Chord::parse("G/B").unwrap(),
        },
    ];
    let backing = Backing::new(c_major(), (4, 4), 2).with_chords(spans);
    for id in [
        "bass/two-beat",
        "bass/walking",
        "bass/motown",
        "bass/rock-eighths",
    ] {
        let line = played(id, &backing, &STRAIGHT);
        let there = line.notes.iter().find(|n| n.at.0 == BAR).expect(id);
        assert_eq!(there.pitch % 12, 11, "{id}");
    }
}

#[test]
fn with_no_chords_everybody_plays_the_home_chord() {
    let backing = Backing::new(Key::new(PitchClass(2), Mode::Dorian), (4, 4), 2);
    for p in everybody() {
        let part = p.play(&backing, &Params::of(&STRAIGHT));
        assert!(!part.notes.is_empty(), "{} is silent", p.id);
    }
    let line = played("bass/rock-eighths", &backing, &STRAIGHT);
    assert_eq!(line.notes[0].pitch % 12, 2);
}

#[test]
fn everything_is_inside_the_pattern_and_the_range_in_any_meter() {
    let extreme = [
        Params::new(),
        Params::of(&[
            ("density", 1.0),
            ("syncopation", 1.0),
            ("ghosts", 1.0),
            ("length", 1.5),
        ]),
        Params::of(&[
            ("time", 2.0),
            ("octaves", 2.0),
            ("anticipate", 2.0),
            ("swing", 75.0),
        ]),
        Params::of(&[
            ("time", 0.0),
            ("euclid", 7.0),
            ("euclid_steps", 11.0),
            ("humanise", 1.0),
        ]),
        Params::of(&[("register", 2.0), ("density", -1.0)]),
        Params::of(&[("register", -2.0), ("strum", 90.0), ("push", -1.0)]),
    ];
    for meter in [(4, 4), (3, 4), (6, 8), (7, 8), (12, 8), (5, 4), (2, 4)] {
        let backing = over("pop", meter, 4);
        for p in everybody() {
            for (i, params) in extreme.iter().enumerate() {
                let part = p.play(&backing, params);
                let what = format!("{} in {meter:?}, knobs {i}", p.id);
                assert_eq!(part.len, backing.len, "{what}");
                assert!(!part.notes.is_empty(), "{what}: silent");
                for n in &part.notes {
                    assert!(n.at.0 >= 0 && n.len.0 > 0, "{what}: {n:?}");
                    assert!(n.at.0 + n.len.0 <= part.len.0, "{what}: {n:?}");
                    assert!(n.pitch < 128, "{what}: {n:?}");
                    assert!(n.velocity > 0.0 && n.velocity <= 1.0, "{what}: {n:?}");
                }
                let mut last: BTreeMap<u8, i64> = BTreeMap::new();
                for n in &part.notes {
                    let end = last.insert(n.pitch, n.at.0 + n.len.0).unwrap_or(0);
                    assert!(end <= n.at.0, "{what}: {} struck while held", n.pitch);
                }
            }
        }
    }
}

#[test]
fn a_bass_line_stays_where_a_bass_is() {
    let backing = over("two-five", (4, 4), 8);
    for p in bass::presets() {
        let (low, high) = p.range;
        for n in p.play(&backing, &Params::new()).notes {
            assert!(
                (low..=high).contains(&n.pitch),
                "{}: {} outside {low}..{high}",
                p.id,
                n.pitch
            );
        }
        let up = p.play(&backing, &Params::of(&[("register", 1.0)]));
        assert!(up.notes.iter().all(|n| n.pitch >= low), "{}", p.id);
    }
    let tight = backing.with_range(36, 48);
    let line = played("bass/walking", &tight, &[]);
    assert!(line.notes.iter().all(|n| (36..=48).contains(&n.pitch)));
}

#[test]
fn the_same_seed_gives_the_same_part_and_another_gives_another() {
    let backing = over("turnaround", (4, 4), 8);
    for p in everybody() {
        let of = |seed: f32| p.play(&backing, &Params::of(&[("seed", seed), ("humanise", 0.4)]));
        assert_eq!(of(3.0), of(3.0), "{}", p.id);
        assert_ne!(of(3.0), of(4.0), "{}: the seed does nothing", p.id);
    }
}

#[test]
fn swing_moves_only_the_off_beats() {
    let backing = over("pop", (4, 4), 4);
    for p in bass::presets()
        .iter()
        .filter(|p| !p.tags().any(|t| t == "triplets"))
    {
        let of = |swing: f32| {
            let knobs = [("swing", swing), ("humanise", 0.0), ("swing_unit", 0.0)];
            onsets(&p.play(&backing, &Params::of(&knobs)))
        };
        let on_beat = |s: BTreeSet<i64>| -> BTreeSet<i64> {
            s.into_iter().filter(|t| t % PPQN == 0).collect()
        };
        assert_eq!(on_beat(of(50.0)), on_beat(of(66.0)), "{}", p.id);
    }
    let of = |swing: f32| {
        let knobs = [("swing", swing), ("humanise", 0.0)];
        onsets(&played("bass/rock-eighths", &backing, &knobs))
    };
    assert!(of(50.0).contains(&(PPQN / 2)));
    let late = of(66.0);
    assert!(!late.contains(&(PPQN / 2)));
    assert!(late
        .iter()
        .any(|t| (PPQN * 60 / 100..PPQN * 70 / 100).contains(t)));
}

// ---- the examples this was asked for with ----

#[test]
fn one_knob_doubles_the_stride_bass() {
    let backing = over("pop", (4, 4), 4);
    let of = |stride: f32| {
        let knobs = [("stride", stride), ("vary", 0.0), STRAIGHT[0], STRAIGHT[1]];
        played("bass/stride", &backing, &knobs)
    };
    let on_one = |p: &Pattern| -> Vec<u8> {
        let first = p.notes.iter().filter(|n| n.at.0 == 0);
        first.map(|n| n.pitch).collect()
    };
    let (single, octaves, tenths) = (on_one(&of(0.0)), on_one(&of(1.0)), on_one(&of(2.0)));
    assert_eq!(single.len(), 1);
    assert_eq!(octaves.len(), 2);
    assert_eq!(octaves[1] - octaves[0], 12);
    assert_eq!(tenths.len(), 2);
    assert_eq!(tenths[1] - tenths[0], 16, "a tenth over a major chord");
    // Or twice as fast.
    let quick = played("bass/stride", &backing, &[("time", 2.0), ("vary", 0.0)]);
    let plain = played("bass/stride", &backing, &[("vary", 0.0)]);
    assert!(onsets(&quick).len() * 10 >= onsets(&plain).len() * 17);
}

#[test]
fn the_octave_knob_puts_one_under_or_over_every_note() {
    let backing = over("pop", (4, 4), 2);
    let one = played("bass/rock-eighths", &backing, &STRAIGHT);
    let knobs = [STRAIGHT[0], STRAIGHT[1], ("octaves", 2.0)];
    let two = played("bass/rock-eighths", &backing, &knobs);
    assert_eq!(two.notes.len(), 2 * one.notes.len());
    for t in onsets(&two) {
        let here: Vec<u8> = two
            .notes
            .iter()
            .filter(|n| n.at.0 == t)
            .map(|n| n.pitch)
            .collect();
        assert_eq!(here[0].abs_diff(here[1]), 12);
    }
}

#[test]
fn straight_fourths_can_be_loosened_a_little_at_a_time() {
    let backing = over("three-chord", (4, 4), 8);
    let of = |loosen: f32| {
        let knobs = [("loosen", loosen), STRAIGHT[0], STRAIGHT[1]];
        played("bass/country-fours", &backing, &knobs)
    };
    let mut before = places(&of(0.0));
    let straight: BTreeSet<_> = before.iter().copied().collect();
    let mut strayed = 0;
    for turn in [0.35, 0.7, 1.0] {
        let now = places(&of(turn));
        assert_ne!(now, before, "nothing happened by {turn}");
        let kept = now.iter().filter(|n| straight.contains(n)).count();
        let stray = now.len() - kept;
        assert!(stray >= strayed, "further from the straight one at {turn}");
        strayed = stray;
        before = now;
    }
}

#[test]
fn euclid_puts_any_line_on_the_tresillo() {
    let backing = Backing::new(c_major(), (4, 4), 1);
    let knobs = [
        STRAIGHT[0],
        STRAIGHT[1],
        ("euclid", 3.0),
        ("euclid_steps", 8.0),
    ];
    for id in ["bass/rock-eighths", "comp/piano-eighths"] {
        let here = onsets(&played(id, &backing, &knobs));
        let step = PPQN / 4;
        let want: BTreeSet<i64> = [0, 3, 6, 8, 11, 14].map(|s| s * step).into();
        assert_eq!(here, want, "{id}");
    }
}

// ---- parts ----

#[test]
fn a_bridge_a_break_and_a_fill_are_not_the_main_part() {
    let mut same = Vec::new();
    for p in everybody() {
        let of = |part| {
            let backing = over("pop", (4, 4), 4).with_part(part);
            places(&p.play(&backing, &Params::of(&STRAIGHT)))
        };
        let main = of(PartKind::Main);
        for part in [PartKind::Bridge, PartKind::Break, PartKind::Fill] {
            let other = of(part);
            assert!(!other.is_empty(), "{}: no {part:?}", p.id);
            // Something already holding one note a bar has nowhere to go.
            if main.len() > 24 && other == main {
                same.push((p.id, part));
            }
        }
        assert!(of(PartKind::Break).len() <= main.len(), "{}", p.id);
    }
    assert!(same.is_empty(), "nothing changes in {same:?}");
}

#[test]
fn in_a_break_everybody_hits_with_the_drums() {
    let hits = [0, 3 * PPQN / 2, 3 * PPQN].map(MusicalTime).to_vec();
    let mut backing = over("pop", (4, 4), 1).with_part(PartKind::Break);
    backing.hits = hits.clone();
    let line = played("bass/rock-eighths", &backing, &STRAIGHT);
    assert_eq!(onsets(&line), hits.iter().map(|h| h.0).collect());
}

// ---- voicings ----

#[test]
fn a_strum_goes_down_through_the_strings_and_up_through_fewer() {
    let backing = Backing::new(c_major(), (4, 4), 1);
    let knobs = [STRAIGHT[0], STRAIGHT[1], ("strum", 20.0)];
    let part = played("comp/campfire", &backing, &knobs);
    let stroke = |at: i64| -> Vec<u8> {
        let near = part
            .notes
            .iter()
            .filter(|n| (at..at + 200).contains(&n.at.0));
        near.map(|n| n.pitch).collect()
    };
    let down = stroke(0);
    assert!(
        down.len() >= 5 && down.windows(2).all(|w| w[0] < w[1]),
        "{down:?}"
    );
    let up = stroke(3 * PPQN / 2);
    assert!(
        up.len() == 4 && up.windows(2).all(|w| w[0] > w[1]),
        "{up:?}"
    );
}

#[test]
fn piano_chords_do_not_jump_about() {
    let backing = over("two-five", (4, 4), 8);
    let part = played(
        "comp/piano-quarters",
        &backing,
        &[("left", 0.0), ("humanise", 0.0)],
    );
    let mut tops = BTreeMap::new();
    for n in &part.notes {
        let top = tops.entry(n.at.0).or_insert(0);
        *top = n.pitch.max(*top);
    }
    let tops: Vec<u8> = tops.into_values().collect();
    assert!(
        tops.windows(2).all(|w| w[0].abs_diff(w[1]) <= 5),
        "{tops:?}"
    );
}

#[test]
fn a_role_is_what_the_list_says() {
    assert!(bass::presets().iter().all(|p| p.role == Role::Bass));
    assert!(comp::presets().iter().all(|p| p.role == Role::Comp));
}
