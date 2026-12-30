//! **What a phrase sounds like**: a note that is slurred is reached by the voice
//! that has the one before it, and is not struck, whatever the instrument is set
//! to do with notes played on their own.

use applause_dsp_shared as _;

use applause_plugin::{BuiltinId, NoteEvent, Plugin};

const RATE: f64 = 48_000.0;
const BLOCK: usize = 64;

/// `events` at their times in seconds, played for `len` seconds: both sides
/// added up.
fn play(
    mut p: Box<dyn Plugin>,
    sets: &[(u32, f32)],
    events: &[(f64, NoteEvent)],
    len: f64,
) -> Vec<f32> {
    p.prepare(RATE as f32, BLOCK);
    sets.iter().for_each(|(id, v)| p.set_param(*id, *v));
    let mut out = Vec::new();
    let mut rest = events.iter().peekable();
    while out.len() < at(len) {
        let end = out.len() + BLOCK;
        let mut due = Vec::new();
        while let Some((t, e)) = rest.next_if(|(t, _)| at(*t) < end) {
            due.push(e.on_frame((at(*t) - out.len()) as u32));
        }
        let (mut l, mut r) = ([0.0; BLOCK], [0.0; BLOCK]);
        p.process(&mut l, &mut r, &due);
        out.extend(l.iter().zip(&r).map(|(l, r)| l + r));
    }
    out
}

fn at(t: f64) -> usize {
    (t * RATE).round() as usize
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

/// `to` begins as `from` ends, slurred or not.
fn next(t: f64, from: u8, to: u8, slurred: bool) -> Vec<(f64, NoteEvent)> {
    let slur = NoteEvent::Slur {
        frame: 0,
        pitch: to,
        from,
    };
    let all = [slur, off(from), on(to)].map(|e| (t, e));
    all[usize::from(!slurred)..].to_vec()
}

fn level(y: &[f32]) -> f64 {
    (y.iter().map(|v| f64::from(v * v)).sum::<f64>() / y.len() as f64).sqrt()
}

/// How much of `y` repeats at the pitch of a key.
fn fits(y: &[f32], key: u8) -> f64 {
    let lag = (RATE / (440.0 * 2f64.powf((f64::from(key) - 69.0) / 12.0))).round() as usize;
    let (a, b) = (&y[lag..], &y[..y.len() - lag]);
    let of = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| f64::from(a * b)).sum::<f64>();
    of(a, b) / (of(a, a) * of(b, b)).sqrt().max(1e-12)
}

/// A sound of every instrument that slurs, which is loud as it is struck and dies
/// away: what of it is struck again is plainly louder than what goes on.
fn dying() -> Vec<(BuiltinId, &'static str, Vec<(u32, f32)>)> {
    use applause_dsp::{modular, retro, shelf, spectral, strings, synth};
    let of = |id: BuiltinId, name: &'static str| {
        let sets = match id {
            BuiltinId::PolySynth => synth::presets::all()
                .iter()
                .find(|p| p.name == name)
                .map(|p| p.sets.clone()),
            BuiltinId::Modular => modular::presets::all()
                .iter()
                .find(|p| p.name == name)
                .map(|p| p.sets.clone()),
            BuiltinId::Spectral => spectral::presets::PRESETS
                .iter()
                .find(|p| p.name == name)
                .map(|p| p.sets.clone()),
            BuiltinId::Retro => retro::presets::SOUNDS
                .iter()
                .find(|p| p.name == name)
                .map(|p| p.params()),
            BuiltinId::Strings => {
                let mut all = strings::instruments::INSTRUMENTS.iter();
                all.find(|p| p.name == name).map(|p| p.params())
            }
            _ => shelf::presets(id)
                .iter()
                .find(|p| p.name == name)
                .map(|p| p.sets.clone()),
        };
        (id, name, sets.expect("the sound is there"))
    };
    vec![
        of(BuiltinId::PolySynth, "Harp"),
        of(BuiltinId::Fm, "Nylon"),
        of(BuiltinId::Wavetable, "Tin Piano"),
        of(BuiltinId::Modular, "Acid Squelch"),
        of(BuiltinId::Spectral, "Kalimba"),
        of(BuiltinId::Retro, "SCC bass"),
        of(BuiltinId::Strings, "Steel Guitar"),
    ]
}

/// How loud it is just after the second note begins, against just before, and
/// how much of the end of it is at the second note's pitch.
fn joint(id: BuiltinId, sets: &[(u32, f32)], slurred: bool) -> (f64, f64) {
    let mut events = vec![(0.05, on(60))];
    events.extend(next(0.55, 60, 67, slurred));
    let y = play(applause_dsp::make(id), sets, &events, 1.05);
    let after = level(&y[at(0.56)..at(0.61)]);
    (
        after / level(&y[at(0.5)..at(0.55)]),
        fits(&y[at(0.9)..at(1.04)], 67),
    )
}

#[test]
fn a_slurred_note_is_reached_and_not_struck() {
    for (id, name, sets) in dying() {
        let ((slurred, pitch), (struck, _)) = (joint(id, &sets, true), joint(id, &sets, false));
        let what = format!(
            "{} {name}: {slurred:.2} and struck {struck:.2}",
            id.display_name()
        );
        assert!(slurred < 1.3 && 1.5 * slurred < struck, "{what}");
        assert!(0.8 < pitch, "{what}: at the pitch by {pitch:.2}");
    }
}

/// What has nothing to slur by plays the notes of a phrase as it plays any.
#[test]
fn a_drum_a_piano_and_an_organ_take_no_notice() {
    for id in [
        BuiltinId::DrumMachine,
        BuiltinId::ElectricPiano,
        BuiltinId::Organ,
    ] {
        let run = |slurred| {
            let mut events = vec![(0.05, on(40))];
            events.extend(next(0.3, 40, 43, slurred));
            events.push((0.5, off(43)));
            play(applause_dsp::make(id), &[], &events, 0.6)
        };
        assert!(run(true) == run(false), "{}", id.display_name());
    }
}

/// A phrase over a note that is held leaves that one sounding, and does not take
/// it for its own, though the instrument is played in Poly.
#[test]
fn a_phrase_has_a_voice_of_its_own() {
    for (id, name, sets) in dying() {
        if !matches!(
            id,
            BuiltinId::PolySynth | BuiltinId::Fm | BuiltinId::Spectral
        ) {
            continue;
        }
        let mut events = vec![(0.05, on(48)), (0.1, on(72))];
        events.extend(next(0.3, 72, 76, true));
        events.extend(next(0.5, 76, 74, true));
        // The line is let go, and what is left is the note under it.
        events.push((0.55, off(74)));
        let y = play(applause_dsp::make(id), &sets, &events, 1.2);
        let low = fits(&y[at(1.05)..at(1.19)], 48);
        assert!(0.7 < low, "{name}: {low:.2}");
        assert!(1e-4 < level(&y[at(1.05)..at(1.19)]), "{name} is gone");
    }
}
