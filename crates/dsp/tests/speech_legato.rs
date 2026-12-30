//! **How one note is sung on into the next, and what is written on one**: which
//! notes one voice goes on through, how the pitch gets there, and the ways of
//! singing that are for a single note.

mod speaking;

use applause_dsp_shared as _;

use applause_dsp::speech::params::param as p;
use applause_dsp::speech::SpeechSynth;
use applause_plugin::{NoteEvent, NoteExpr, Plugin};
use speaking::*;

const RATE: f64 = 48_000.0;

/// It sings, as steadily as it can.
fn with(more: &[(u32, f32)]) -> Vec<(u32, f32)> {
    let steady = [
        (p::MODE, 1.0),
        (p::VIBRATO, 0.0),
        (p::DRIFT, 0.0),
        (p::BREATH, 0.0),
    ];
    steady.iter().chain(more).copied().collect()
}

/// The person, who is no machine.
const PERSON: (u32, f32) = (p::GENERATOR, 13.0);

fn hz(note: f64) -> f64 {
    440.0 * 2f64.powf((note - 69.0) / 12.0)
}

fn at(t: f64) -> usize {
    (t * RATE) as usize
}

fn sing(more: &[(u32, f32)], notes: &[Sung]) -> Vec<f32> {
    Stage::default().play(&with(more), notes)
}

/// The note it is on about `t`, out of those near `near`.
fn note(y: &[f32], t: f64, near: f64) -> f64 {
    let y = &y[at(t - 0.03)..at(t + 0.03)];
    // From the likeliest quarter tone, as finely as can be told.
    let best = (-16..=16)
        .map(|k| near + f64::from(k) * 0.5)
        .max_by(|a, b| fits(y, hz(*a)).total_cmp(&fits(y, hz(*b))))
        .expect("some");
    let fine = (-25..=25).map(|k| best + f64::from(k) * 0.02);
    fine.max_by(|a, b| fits(y, hz(*a)).total_cmp(&fits(y, hz(*b))))
        .expect("some")
}

/// How like itself it is a cycle, and two, later.
fn fits(y: &[f32], hz: f64) -> f64 {
    let of = |cycles: f64| {
        let lag = cycles * RATE / hz;
        let (k, x) = (lag as usize, lag.fract() as f32);
        let n = y.len() - k - 1;
        let (mut ab, mut aa, mut bb) = (0.0, 0.0, 0.0);
        for i in 0..n {
            let b = y[i + k] + (y[i + k + 1] - y[i + k]) * x;
            ab += f64::from(y[i] * b);
            aa += f64::from(y[i] * y[i]);
            bb += f64::from(b * b);
        }
        ab / (aa * bb).sqrt().max(1e-12)
    };
    of(1.0) + of(2.0)
}

/// The loudest and the quietest hundredth of a second.
fn between(y: &[f32]) -> (f32, f32) {
    let all = y.chunks(at(0.01)).map(loud);
    all.fold((0.0, f32::MAX), |(a, b), x| (a.max(x), b.min(x)))
}

#[test]
fn notes_are_joined_or_not_as_it_is_set_and_as_is_written() {
    let gap = |more: &[(u32, f32)], a: Sung, b: &'static str| {
        let y = sing(more, &[a, Sung(1.0, 0.6, 62, b)]);
        let (most, _) = between(&y[at(0.6)..at(1.4)]);
        let (_, least) = between(&y[at(0.85)..at(1.15)]);
        least / most
    };
    for more in [&[][..], &[PERSON]] {
        let has = |set: f32| [more, &[(p::LEGATO, set)]].concat();
        let touching = || Sung(0.5, 0.5, 57, "ah");
        let joined = gap(&has(1.0), touching(), "oh");
        let apart = gap(&has(0.0), touching(), "oh");
        assert!(joined > 0.2, "{joined}");
        assert!(apart < 0.1 * joined, "{apart} of {joined}");
        // One note says otherwise, either way.
        let written = gap(&has(1.0), touching(), "oh /apart");
        assert!(written < 0.1 * joined, "{written}");
        let written = gap(&has(0.0), touching(), "oh /legato");
        assert!(written > 0.5 * joined, "{written}");
        // Over a silence too.
        let written = gap(&has(1.0), Sung(0.5, 0.3, 57, "ah"), "oh /legato");
        assert!(written > 0.5 * joined, "{written}");
        let silence = gap(&has(2.0), Sung(0.5, 0.3, 57, "ah"), "oh");
        assert!(silence < 0.1 * joined, "a rest is a rest: {silence}");
    }
}

#[test]
fn one_vowel_runs_into_the_next_without_a_dip() {
    for more in [&[][..], &[PERSON]] {
        for (a, b) in [("ah", "oh"), ("la", "la"), ("mah", "nee"), ("row", "you")] {
            let y = sing(more, &[Sung(0.5, 0.5, 57, a), Sung(1.0, 0.6, 59, b)]);
            let (most, _) = between(&y[at(0.7)..at(1.4)]);
            let (_, least) = between(&y[at(0.8)..at(1.2)]);
            assert!(least > 0.12 * most, "{a} {b} {more:?}: {least} of {most}");
        }
    }
}

#[test]
fn a_song_that_goes_elsewhere_leaves_nobody_singing() {
    // The next note is past the end of the loop, so it never comes.
    let stage = Stage {
        looping: Some((0.0, 1.0)),
        long: 2.0,
        ..Stage::default()
    };
    for more in [&[][..], &[PERSON]] {
        let notes = [Sung(0.6, 0.4, 57, "ah"), Sung(1.0, 0.5, 60, "oh")];
        let y = stage.play(&with(more), &notes);
        assert!(loud(&y[at(0.7)..at(0.9)]) > 0.005);
        assert!(most(&y[at(1.3)..at(1.5)]) < 1e-4, "{more:?}");
    }
}

#[test]
fn a_note_under_the_next_lets_go_of_it_if_that_is_wanted() {
    let left = |set: f32| {
        let notes = [Sung(0.5, 1.5, 50, "ah"), Sung(1.0, 1.0, 57, "ah")];
        let y = sing(&[(p::LEGATO, set), (p::GLIDE, 0.05)], &notes);
        part(&y[at(1.3)..at(1.8)], hz(50.0), RATE)
    };
    let (both, one) = (left(1.0), left(2.0));
    assert!(one < 0.02 * both, "{one} of {both}");
}

#[test]
fn a_glide_may_take_longer_the_further_it_goes() {
    // How much of the way is left a twentieth of a second in.
    let left = |by: f32, to: u8| {
        let y = sing(
            &[(p::GLIDE, 0.4), (p::GLIDE_BY, by)],
            &[Sung(0.5, 0.5, 48, "ah"), Sung(1.0, 0.8, to, "-")],
        );
        let far = f64::from(to) - 48.0;
        (f64::from(to) - note(&y, 1.1, 48.0 + far / 2.0)) / far
    };
    let (small, large) = (left(1.0, 50), left(1.0, 60));
    assert!(small < 0.1, "a tone is there soon: {small}");
    assert!(large > 0.3, "an octave is not: {large}");
    assert!(left(0.0, 50) > 0.3, "unless they take the same");
}

#[test]
fn a_held_vowel_can_be_half_way_on_the_beat() {
    for more in [&[][..], &[PERSON]] {
        let there = |ahead: f32| {
            let set = [more, &[(p::GLIDE, 0.3), (p::GLIDE_AT, ahead)]].concat();
            let y = sing(&set, &[Sung(0.5, 0.5, 52, "ah"), Sung(1.0, 0.8, 59, "-")]);
            note(&y, 1.0, 55.0)
        };
        let (on, ahead) = (there(0.0), there(1.0));
        assert!(ahead > on + 1.5, "{ahead} and {on}");
        assert!(ahead < 59.0);
    }
}

#[test]
fn a_scoop_a_fall_and_a_slide_are_where_they_are_written() {
    for more in [&[(p::SCATTER, 0.0)][..], &[PERSON]] {
        let y = |mark| sing(more, &[Sung(0.5, 1.0, 57, mark)]);
        let (plain, scoop, fall) = (y("ah"), y("ah /scoop6"), y("ah /fall8"));
        assert!((note(&plain, 0.57, 57.0) - 57.0).abs() < 0.5);
        assert!(note(&scoop, 0.57, 55.0) < 55.5);
        assert!((note(&scoop, 1.1, 57.0) - 57.0).abs() < 0.4);
        assert!((note(&fall, 1.1, 57.0) - 57.0).abs() < 0.4);
        let end = note(&fall, 1.45, 54.0);
        assert!(end < 54.5, "{end}");
        let y = |mark| {
            let notes = [Sung(0.5, 0.5, 52, "ah"), Sung(1.0, 0.8, 59, mark)];
            note(&sing(more, &notes), 1.1, 57.0)
        };
        assert!(y("- /slide600") < y("-") - 1.5);
    }
}

#[test]
fn what_is_written_on_a_note_changes_how_loud_and_long_it_is() {
    for more in [&[][..], &[PERSON]] {
        let y = |mark| sing(more, &[Sung(0.5, 1.0, 57, mark)]);
        let level = |y: &[f32], a: f64, b: f64| loud(&y[at(a)..at(b)]);
        let plain = y("ah");
        let usual = level(&plain, 0.8, 1.2);
        assert!(level(&y("ah /soft"), 0.8, 1.2) < 0.6 * usual);
        assert!(level(&y("ah /loud"), 0.8, 1.2) > 1.2 * usual);
        let short = y("ah /short40");
        assert!(level(&short, 0.6, 0.8) > 0.5 * usual);
        assert!(level(&short, 1.1, 1.4) < 0.01 * usual);
        let ends = |y: &[f32]| level(y, 1.25, 1.35) / level(y, 0.6, 0.7);
        assert!(ends(&y("ah /swell")) > 1.6 * ends(&plain));
        assert!(ends(&y("ah /fade")) < 0.6 * ends(&plain));
    }
}

#[test]
fn a_breath_is_heard_before_the_note_it_is_written_on() {
    let y = |mark| sing(&[PERSON], &[Sung(1.0, 0.5, 57, mark)]);
    let before = |y: &[f32]| loud(&y[at(0.72)..at(0.95)]);
    let (with, without) = (y("ah /breath"), y("ah"));
    assert!(before(&with) > 1e-4 && before(&with) > 10.0 * before(&without));
    assert!(before(&with) < 0.5 * loud(&with[at(1.1)..at(1.4)]));
    let voice = voice_begins(&with, hz(57.0), RATE);
    assert!((voice - 1.0).abs() < 0.03, "{voice}");
}

/// How loud the harmonics of A3 from the twelfth to the eighteenth are, beside
/// the first three.
fn treble(y: &[f32]) -> f64 {
    let of = |k: std::ops::Range<u32>| -> f64 {
        let each = k.map(|k| part(y, hz(57.0) * f64::from(k), RATE).powi(2));
        each.sum::<f64>().sqrt()
    };
    of(12..19) / of(1..4)
}

#[test]
fn the_colour_is_the_notes_own_and_gone_with_it() {
    for more in [&[][..], &[PERSON]] {
        let y = sing(
            more,
            &[
                Sung(0.5, 0.6, 57, "ah"),
                Sung(1.1, 0.6, 57, "- /whisper"),
                Sung(1.7, 0.6, 57, "-"),
            ],
        );
        let tone = |a: f64| part(&y[at(a)..at(a + 0.3)], hz(57.0), RATE);
        let (first, whispered, last) = (tone(0.7), tone(1.35), tone(1.9));
        assert!(whispered < 0.05 * first, "{whispered} of {first}");
        assert!((0.7..1.4).contains(&(last / first)), "{last} {first}");
    }
}

#[test]
fn harder_is_brighter_if_it_is_to_be() {
    let bright = |mark| treble(&sing(&[], &[Sung(0.5, 1.0, 57, mark)])[at(0.8)..at(1.3)]);
    assert!(bright("ah /belt") > 1.15 * bright("ah"));
    // The song's notes are struck at 0.8, so a key is pressed here.
    let y = |velocity: f32| {
        let mut s = synth(&[(p::EFFORT, 100.0), (p::VELOCITY, 0.0)]);
        run(&mut s, 1.0, &[(0.0, on(57, velocity))])
    };
    assert!(treble(&y(1.0)[at(0.5)..]) > 1.15 * treble(&y(0.4)[at(0.5)..]));
}

fn synth(more: &[(u32, f32)]) -> SpeechSynth {
    let mut s = SpeechSynth::new();
    s.prepare(RATE as f32, 256);
    s.load(&with(more), &Default::default());
    s
}

fn on(pitch: u8, velocity: f32) -> NoteEvent {
    NoteEvent::On {
        frame: 0,
        pitch,
        velocity,
        channel: 0,
    }
}

fn off(pitch: u8) -> NoteEvent {
    NoteEvent::Off { frame: 0, pitch, channel: 0 }
}

/// Keys played live, at the block nearest their time.
fn run(s: &mut SpeechSynth, long: f64, events: &[(f64, NoteEvent)]) -> Vec<f32> {
    let mut y = Vec::new();
    while y.len() < at(long) {
        let here = y.len()..y.len() + 128;
        let now: Vec<NoteEvent> = (events.iter())
            .filter(|(t, _)| here.contains(&at(*t)))
            .map(|(_, e)| *e)
            .collect();
        let (mut l, mut r) = ([0.0; 128], [0.0; 128]);
        s.process(&mut l, &mut r, &now);
        y.extend(l);
    }
    y
}

#[test]
fn a_trill_goes_back_to_the_key_that_is_still_down() {
    for set in [(p::VOICES, 1.0), (p::LEGATO, 2.0)] {
        let mut s = synth(&[set, (p::GLIDE, 0.02)]);
        let y = run(
            &mut s,
            2.4,
            &[
                (0.0, on(57, 0.8)),
                (0.5, on(59, 0.8)),
                (0.9, off(59)),
                (1.5, off(57)),
            ],
        );
        for (t, is) in [(0.4, 57.0), (0.8, 59.0), (1.3, 57.0)] {
            let heard = note(&y, t, 58.0);
            assert!((heard - is).abs() < 0.2, "{heard} at {t}");
        }
        assert!(most(&y[at(2.2)..]) < 1e-4, "and lets go in the end");
    }
    // A chord is still one, and each key its own.
    let mut s = synth(&[(p::LEGATO, 2.0)]);
    let events = [
        (0.0, on(48, 0.8)),
        (0.0, on(55, 0.8)),
        (0.5, off(55)),
        (1.4, off(48)),
    ];
    let y = run(&mut s, 1.4, &events);
    let tone = |t: f64, n: f64| part(&y[at(t)..at(t + 0.3)], hz(n), RATE);
    assert!(tone(0.2, 48.0) > 1e-4 && tone(0.2, 55.0) > 1e-4);
    assert!(tone(1.0, 55.0) < 0.05 * tone(0.2, 55.0));
}

#[test]
fn a_bend_on_one_note_is_where_the_next_begins() {
    for more in [&[][..], &[PERSON]] {
        let mut s = synth(&[more, &[(p::VOICES, 1.0), (p::GLIDE, 0.4)]].concat());
        let bend = NoteEvent::Expression {
            frame: 0,
            pitch: 52,
            which: NoteExpr::Tuning,
            value: 7.0,
        };
        let events = [(0.0, on(52, 0.8)), (0.3, bend), (1.0, on(59, 0.8))];
        let y = run(&mut s, 2.0, &events);
        // Bent as far as the note that comes: there is nowhere to go.
        for t in [0.9, 1.1, 1.2, 1.5] {
            let heard = note(&y, t, 57.0);
            assert!((heard - 59.0).abs() < 0.5, "{heard} at {t}");
        }
    }
}

#[test]
fn modulation_does_what_it_is_set_to() {
    let y = |to: f32, by: f32| {
        let mut s = synth(&[(p::MOD_TO, to)]);
        let wheel = NoteEvent::Expression {
            frame: 0,
            pitch: 57,
            which: NoteExpr::Modulation,
            value: by,
        };
        run(&mut s, 1.2, &[(0.0, on(57, 0.8)), (0.2, wheel)])[at(0.6)..].to_vec()
    };
    let plain = y(0.0, 0.0);
    assert!(loud(&y(5.0, 1.0)) > 2.0 * loud(&plain));
    for to in [1.0, 2.0, 3.0, 4.0] {
        let y = y(to, 1.0);
        let off: Vec<f32> = y.iter().zip(&plain).map(|(a, b)| a - b).collect();
        assert!(loud(&off) > 0.1 * loud(&plain), "{to}");
        // And the pitch stays: that was the vibrato.
        // Rough, it is not so sure of it.
        let sure = if to == 3.0 { 0.8 } else { 0.3 };
        assert!((note(&y, 0.3, 57.0) - 57.0).abs() < sure, "{to}");
    }
}
