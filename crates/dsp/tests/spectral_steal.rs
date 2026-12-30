//! **A voice taken for a new note does not click**: the note it was playing
//! fades away under the new one in a few milliseconds instead of stopping
//! dead, so a chord that runs out of voices is heard as notes, not ticks.

use applause_dsp_shared as _;

use applause_dsp::spectral::params::param as p;
use applause_dsp::spectral::SpectralSynth;
use applause_plugin::{NoteEvent, Plugin};

const RATE: f32 = 48_000.0;
const BLOCK: usize = 256;

/// A plain sound that starts quickly: three partials of a sine's formula,
/// five milliseconds to come in, and one voice, so that every note takes it.
fn synth() -> SpectralSynth {
    let mut s = SpectralSynth::new();
    s.prepare(RATE, BLOCK);
    for (id, v) in [
        (p::layer(0, p::KIND), 0.0),
        (p::layer(0, p::FORMULA), 0.0),
        (p::PARTIALS, 3.0),
        // Every note's partials begin at the same phase, so that a note is
        // the same wherever it is played.
        (p::PHASES, 0.0),
        (p::ATTACK, 0.005),
        (p::SUSTAIN, 1.0),
        (p::RELEASE, 0.2),
        (p::VOICES, 1.0),
        (p::PLAY, 0.0),
    ] {
        s.set_param(id, v);
    }
    s
}

/// The left side of `seconds` of what it plays, with each note struck at its
/// sample.
fn play(s: &mut SpectralSynth, notes: &[(usize, u8)], seconds: f32) -> Vec<f32> {
    let total = (seconds * RATE) as usize;
    let (mut out, mut bl, mut br) = (Vec::new(), vec![0.0; BLOCK], vec![0.0; BLOCK]);
    let mut start = 0;
    while start < total {
        let events: Vec<NoteEvent> = notes
            .iter()
            .filter(|(at, _)| (start..start + BLOCK).contains(at))
            .map(|&(at, pitch)| NoteEvent::On {
                frame: (at - start) as u32,
                pitch,
                velocity: 0.8,
                channel: 0,
            })
            .collect();
        s.process(&mut bl, &mut br, &events);
        out.extend_from_slice(&bl);
        start += BLOCK;
    }
    out.truncate(total);
    out
}

fn largest_step(x: &[f32]) -> f32 {
    x.windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0, f32::max)
}

fn at(seconds: f32) -> usize {
    (seconds * RATE) as usize
}

#[test]
fn a_stolen_voice_fades_under_the_new_note_without_a_step() {
    // How far the sound moves in a sample by itself: the old note going
    // steadily, and the new one starting from nothing and going on.
    let old = play(&mut synth(), &[(0, 48)], 0.5);
    let steady = largest_step(&old[at(0.2)..]);
    let new = play(&mut synth(), &[(0, 55)], 0.3);
    let starting = largest_step(&new);
    let bound = 1.1 * (steady + starting);
    let peak = old[at(0.2)..].iter().fold(0.0f32, |m, x| m.max(x.abs()));
    assert!(peak > 0.05, "it is heard: {peak}");
    assert!(bound < 0.5 * peak, "the steps are small beside the sound");
    // Taken at five places across a period of the old note, so that it is
    // never only that the old one happened to be near nothing.
    let period = RATE / 130.81;
    for k in 0..5 {
        let steal = at(0.3) + (k as f32 * period / 5.0) as usize;
        let both = play(&mut synth(), &[(0, 48), (steal, 55)], 0.45);
        let around = &both[steal - at(0.01)..steal + at(0.05)];
        let step = largest_step(around);
        eprintln!("taken {k}/5 of a period in: the largest step {step:.4} of {bound:.4}");
        assert!(
            step <= bound,
            "taken {k}/5 of a period in: a step of {step:.4}, more than {bound:.4} \
             (steady {steady:.4}, a new note {starting:.4})"
        );
        // After the fade only the new note is left, as it would be alone.
        let after = at(0.02);
        let worst = both[steal + after..]
            .iter()
            .zip(&new[after..])
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(worst < 1e-3 * peak, "the old note is gone: {worst}");
    }
}

/// A block: the parameters set before it, and what it is told.
type Step<'a> = (&'a [(u32, f32)], &'a [NoteEvent]);

/// Blocks, each with what is done before it and what it is told.
fn steps(s: &mut SpectralSynth, each: &[Step], then: usize) -> Vec<f32> {
    let (mut out, mut bl, mut br) = (Vec::new(), vec![0.0; BLOCK], vec![0.0; BLOCK]);
    let rest: Step = (&[], &[]);
    for (sets, events) in each.iter().copied().chain(std::iter::repeat_n(rest, then)) {
        for &(id, v) in sets {
            s.set_param(id, v);
        }
        s.process(&mut bl, &mut br, events);
        out.extend_from_slice(&bl);
    }
    out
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
    NoteEvent::Off { frame: 0, pitch, channel: 0 }
}

fn peak(y: &[f32]) -> f32 {
    y.iter().fold(0.0, |a, v| a.max(v.abs()))
}

#[test]
fn a_chord_let_go_after_the_sound_turned_mono_ends() {
    let mut s = synth();
    let (poly, mono) = ([(p::VOICES, 8.0), (p::PLAY, 0.0)], [(p::PLAY, 1.0)]);
    let chord = [on(60), on(64), on(67)];
    let up = [off(60), off(64), off(67)];
    let y = steps(
        &mut s,
        &[(&poly, &chord), (&[], &[]), (&mono, &[]), (&[], &up)],
        400,
    );
    assert!(peak(&y[256..512]) > 0.05);
    assert!(peak(&y[48_000..]) < 1e-4, "{}", peak(&y[48_000..]));
}

#[test]
fn a_key_let_go_while_it_played_poly_is_not_gone_back_to() {
    let mut s = synth();
    let (poly, mono) = ([(p::PLAY, 0.0)], [(p::PLAY, 1.0)]);
    let y = steps(
        &mut s,
        &[
            (&mono, &[on(60)]),
            (&poly, &[]),
            (&[], &[off(60)]),
            (&mono, &[]),
            (&[], &[on(62)]),
            (&[], &[off(62)]),
        ],
        400,
    );
    assert!(peak(&y[1280..1536]) > 0.05);
    assert!(peak(&y[48_000..]) < 1e-4, "{}", peak(&y[48_000..]));
}
