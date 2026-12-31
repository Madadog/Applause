//! **Singing is in time and in tune**: the vowel is on the beat and the
//! consonants before it, the pitch is the note's, one syllable runs on into the
//! next, and it ends when it ends, at any sample rate and block size.

mod speaking;

use applause_dsp_shared as _;

use applause_dsp::speech::params::param as p;
use speaking::*;

/// It sings, as steadily as it can.
const SINGS: &[(u32, f32)] = &[
    (p::MODE, 1.0),
    (p::VIBRATO, 0.0),
    (p::DRIFT, 0.0),
    (p::BREATH, 0.0),
];

fn with(more: &[(u32, f32)]) -> Vec<(u32, f32)> {
    SINGS.iter().chain(more).copied().collect()
}

fn hz(note: u8) -> f64 {
    440.0 * 2f64.powf((f64::from(note) - 69.0) / 12.0)
}

#[test]
fn the_pitch_is_the_notes() {
    for rate in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
        let stage = Stage {
            rate,
            long: 1.6,
            ..Stage::default()
        };
        for note in [40, 52, 60, 67, 76] {
            let y = stage.play(SINGS, &[Sung(0.4, 1.0, note, "la")]);
            let y = &y[(0.6 * rate) as usize..(1.2 * rate) as usize];
            let off = cents(pitch(y, hz(note), rate), hz(note));
            assert!(off.abs() < 4.0, "{note} at {rate}: {off:.2} cents");
        }
    }
}

#[test]
fn the_vowel_is_on_the_beat_and_the_consonant_before_it() {
    for (rate, block) in [(44_100.0, 64), (48_000.0, 512), (96_000.0, 333)] {
        let stage = Stage {
            rate,
            blocks: vec![block, 100],
            ..Stage::default()
        };
        for mark in ["sa", "ta", "sta", "pa", "ka", "fa", "cha", "ha"] {
            let y = stage.play(SINGS, &[Sung(1.0, 0.8, 57, mark)]);
            let voice = voice_begins(&y, hz(57), rate);
            assert!(
                (voice - 1.0).abs() < 0.012,
                "{mark} at {rate}: the voice is there at {voice:.4}"
            );
            let first = begins(&y, 0.01, rate);
            assert!(
                first < 0.985 && first > 0.6,
                "{mark}: the consonant is there at {first:.4}"
            );
        }
        // On the beat, if that is what is wanted.
        let y = stage.play(&with(&[(p::EARLY, 0.0)]), &[Sung(1.0, 0.8, 57, "sa")]);
        let first = begins(&y, 0.001, rate);
        assert!((0.999..1.02).contains(&first), "{first}");
        // Nobody can know of a note that is played live.
        let live = Stage {
            told: false,
            ..stage
        };
        let y = live.play(SINGS, &[Sung(1.0, 0.8, 57, "sta")]);
        let first = begins(&y, 0.001, rate);
        let voice = voice_begins(&y, hz(57), rate);
        assert!(first >= 1.0 && voice < 1.085, "{first} {voice}");
    }
}

#[test]
fn it_does_not_matter_how_the_blocks_fall() {
    let notes = [
        Sung(0.5, 0.45, 60, "dai-"),
        Sung(1.0, 0.45, 57, "sy"),
        Sung(1.5, 0.9, 53, "bell"),
    ];
    let of = |blocks: &[usize]| {
        Stage {
            blocks: blocks.to_vec(),
            ..Stage::default()
        }
        .play(SINGS, &notes)
    };
    let one = of(&[512]);
    for blocks in [&[64][..], &[1, 511], &[100, 37, 250]] {
        let y = of(blocks);
        let n = one.len().min(y.len());
        // The generator is told where it is at other moments: near enough.
        let off: Vec<f32> = y[..n].iter().zip(&one).map(|(a, b)| a - b).collect();
        assert!(
            loud(&off) < 0.05 * loud(&one),
            "{blocks:?}: {} of {}",
            loud(&off),
            loud(&one)
        );
    }
}

#[test]
fn it_is_silent_when_it_is_over() {
    for mark in ["la", "sun", "stops", "ah", "-", "[S]", "mm"] {
        let stage = Stage {
            long: 3.0,
            ..Stage::default()
        };
        let y = stage.play(SINGS, &[Sung(0.5, 1.0, 57, mark)]);
        let at = |t: f64| (t * stage.rate) as usize;
        assert!(loud(&y[at(0.8)..at(1.2)]) > 0.005, "{mark} is heard");
        assert!(
            y[at(2.2)..].iter().all(|y| y.abs() < 1e-7),
            "{mark}: {} is left",
            most(&y[at(2.2)..])
        );
    }
}

#[test]
fn what_comes_after_the_vowel_is_over_with_the_note() {
    // "sun": the hum is inside the note. The next note's consonant takes its
    // time from this one.
    let stage = Stage::default();
    let y = stage.play(SINGS, &[Sung(0.5, 1.0, 57, "sut")]);
    let at = |t: f64| (t * stage.rate) as usize;
    let voice = bass(&y, 260.0, stage.rate);
    // The stop before the end, and hardly anything after.
    assert!(most(&voice[at(1.45)..at(1.5)]) < 0.15 * most(&voice));
    assert!(most(&y[at(1.6)..]) < 0.02 * most(&y));
}

#[test]
fn one_voice_sings_a_line_and_glides() {
    let notes = [Sung(0.5, 0.5, 57, "la"), Sung(1.0, 0.8, 64, "-")];
    let stage = Stage::default();
    let y = stage.play(&with(&[(p::GLIDE, 0.2)]), &notes);
    let at = |t: f64| (t * stage.rate) as usize;
    // There is no gap between them.
    let quietest = y[at(0.8)..at(1.4)]
        .chunks(960)
        .map(loud)
        .fold(f32::MAX, f32::min);
    assert!(quietest > 0.3 * loud(&y[at(0.8)..at(1.4)]));
    // It is on its way a little after the beat, and there later.
    let half = pitch(&y[at(1.03)..at(1.13)], hz(60), stage.rate);
    assert!(half > hz(58) && half < hz(63), "{half}");
    let there = pitch(&y[at(1.4)..at(1.7)], hz(64), stage.rate);
    assert!(cents(there, hz(64)).abs() < 6.0, "{there}");
}

#[test]
fn round_a_loop_the_first_consonant_is_early_too() {
    let stage = Stage {
        looping: Some((1.0, 2.0)),
        from: 1.0,
        long: 3.0,
        ..Stage::default()
    };
    // The first note is on the loop's first sample: its "s" is at the end of
    // the round before.
    let y = stage.play(SINGS, &[Sung(1.0, 0.4, 57, "sa"), Sung(2.0, 0.5, 60, "no")]);
    let rate = stage.rate;
    let at = |t: f64| (t * rate) as usize;
    for round in [1.0, 2.0] {
        let here = &y[at(round - 0.3)..at(round + 0.4)];
        let voice = voice_begins(here, hz(57), rate) - 0.3;
        assert!(voice.abs() < 0.012, "round {round}: {voice}");
        let first = begins(here, 0.01, rate) - 0.3;
        assert!(first < -0.04, "round {round}: {first}");
    }
    // "no" is past the end of the loop, and nobody has got that far.
    assert!(most(&y[at(0.57)..at(0.8)]) < 1e-4);
}

#[test]
fn a_bend_and_the_wheel_are_followed() {
    use applause_dsp::speech::SpeechSynth;
    use applause_plugin::{NoteEvent, NoteExpr, Plugin};
    let rate = 48_000.0;
    let mut s = SpeechSynth::new();
    s.prepare(rate as f32, 512);
    s.load(SINGS, &Default::default());
    let on = |pitch| NoteEvent::On {
        frame: 0,
        pitch,
        velocity: 0.8,
        channel: 0,
    };
    let bend = NoteEvent::Expression {
        frame: 0,
        pitch: 57,
        which: NoteExpr::Tuning,
        value: 3.0,
    };
    let mut y = Vec::new();
    for block in 0..200 {
        let (mut l, mut r) = ([0.0; 256], [0.0; 256]);
        let events: &[NoteEvent] = match block {
            0 => &[on(57)],
            80 => &[bend],
            _ => &[],
        };
        s.process(&mut l, &mut r, events);
        y.extend(l);
    }
    let a = pitch(&y[10_000..20_000], hz(57), rate);
    let b = pitch(&y[30_000..45_000], hz(60), rate);
    assert!(cents(a, hz(57)).abs() < 5.0, "{a}");
    assert!(cents(b, hz(60)).abs() < 5.0, "{b}");
}

#[test]
fn several_singers_are_several_people() {
    let stage = Stage::default();
    let one = stage.play(SINGS, &[Sung(0.5, 2.0, 57, "ah")]);
    let many = stage.play(
        &with(&[(p::SINGERS, 8.0), (p::SCATTER, 100.0)]),
        &[Sung(0.5, 2.0, 57, "ah")],
    );
    let at = |t: f64| (t * stage.rate) as usize;
    let (a, b) = (loud(&one[at(1.0)..at(2.0)]), loud(&many[at(1.0)..at(2.0)]));
    assert!((0.5..2.0).contains(&(b / a)), "about as loud: {a} {b}");
    // They beat against each other, as one does not.
    let shakes = |y: &[f32]| {
        let levels: Vec<f32> = y[at(1.0)..at(2.2)].chunks(1200).map(loud).collect();
        let mean = levels.iter().sum::<f32>() / levels.len() as f32;
        levels.iter().map(|l| (l - mean).abs()).sum::<f32>() / levels.len() as f32 / mean
    };
    assert!(shakes(&many) > 3.0 * shakes(&one));
}

/// `S=200` on a note is two tenths of a second of s, before a vowel that is on
/// the beat all the same.
#[test]
fn a_consonant_is_as_long_as_the_note_says() {
    let stage = Stage {
        long: 2.5,
        ..Stage::default()
    };
    let sings = SINGS;
    let of = |mark| {
        let y = stage.play(sings, &[Sung(1.0, 1.0, 57, mark)]);
        (begins(&y, 0.02, stage.rate), voice_begins(&y, 220.0, stage.rate))
    };
    let (short, long) = (of("[S=60 AA1]"), of("[S=400 AA1]"));
    assert!((short.0 - 0.94).abs() < 0.03, "{short:?}");
    assert!((long.0 - 0.6).abs() < 0.03, "{long:?}");
    assert!((short.1 - long.1).abs() < 0.02, "{short:?} {long:?}");
}
