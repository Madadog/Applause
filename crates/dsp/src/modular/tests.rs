//! The instrument as a whole: notes in, sound out.

use super::jacks::{inp, out};
use super::*;

fn note(frame: u32, pitch: u8) -> NoteEvent {
    NoteEvent::On {
        frame,
        pitch,
        velocity: 0.8,
        channel: 0,
    }
}

fn off(frame: u32, pitch: u8) -> NoteEvent {
    NoteEvent::Off { frame, pitch, channel: 0 }
}

fn play(m: &mut Modular, blocks: usize, notes: &[NoteEvent]) -> Vec<f32> {
    let mut all = Vec::new();
    for b in 0..blocks {
        let mut l = [0.0; 256];
        let mut r = [0.0; 256];
        let here: Vec<NoteEvent> = notes
            .iter()
            .filter(|e| e.frame() as usize / 256 == b)
            .map(|e| {
                let mut e = *e;
                match &mut e {
                    NoteEvent::On { frame, .. } | NoteEvent::Off { frame, .. } => *frame %= 256,
                    _ => {}
                }
                e
            })
            .collect();
        m.process(&mut l, &mut r, &here);
        all.extend(l.iter().zip(&r).map(|(a, b)| 0.5 * (a + b)));
    }
    all
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

fn made() -> Modular {
    // The same chances whatever else was made before it.
    let mut m = Modular::with_chances(1);
    m.prepare(48_000.0, 256);
    m
}

#[test]
fn it_sounds_with_no_cables_and_stops_when_let_go() {
    let mut m = made();
    let y = play(&mut m, 800, &[note(0, 48), off(24_000, 48)]);
    assert!(rms(&y[4800..20_000]) > 0.02, "{}", rms(&y[4800..20_000]));
    assert!(rms(&y[48_000..]) < 1e-3, "{}", rms(&y[48_000..]));
    // Then nothing at all, not even what the VCA bleeds: it is at rest.
    assert!(y[180_000..].iter().all(|v| *v == 0.0));
}

#[test]
fn a_sound_through_a_reverb_rests_once_the_reverb_has_died_away() {
    let mut m = made();
    m.load(&presets::named("Glass Pad").unwrap().sets);
    let y = play(&mut m, 2500, &[note(0, 60), off(24_000, 60)]);
    // The voices fall silent after about five seconds, the reverb's tail
    // (2.6 s) after that, and then it is not run at all.
    assert!(
        rms(&y[96_000..120_000]) > 1e-5,
        "{}",
        rms(&y[96_000..120_000])
    );
    let last = y.iter().rposition(|v| *v != 0.0).unwrap();
    assert!((300_000..450_000).contains(&last), "{last}");
}

#[test]
fn every_quality_sounds_alike() {
    let mut levels = Vec::new();
    for q in 0..3 {
        let mut m = made();
        m.set_param(p::QUALITY, q as f32);
        let y = play(&mut m, 60, &[note(0, 57)]);
        levels.push(rms(&y[4800..]));
    }
    for l in &levels {
        assert!((l / levels[1] - 1.0).abs() < 0.15, "{levels:?}");
    }
}

#[test]
fn a_cable_into_the_vca_takes_the_place_of_the_envelope() {
    // An LFO at 2 Hz into the VCA's CV: the level comes and goes with it.
    let mut m = made();
    m.load(&[
        (p::cable_from(0), out::LFO1 as f32),
        (p::cable_to(0), inp::VCA_CV as f32),
        (p::LFO1, 2.0),
        (p::LFO1 + 1, 4.0),
    ]);
    assert!(
        m.plan.patch.patched(inp::VCA_CV) || {
            m.apply();
            m.plan.patch.patched(inp::VCA_CV)
        }
    );
    let y = play(&mut m, 200, &[note(0, 48)]);
    let quiet = y.chunks(2400).filter(|c| rms(c) < 1e-3).count();
    let loud = y.chunks(2400).filter(|c| rms(c) > 0.01).count();
    assert!(quiet > 3 && loud > 3, "{quiet} {loud}");
}

#[test]
fn a_cable_back_up_the_chain_makes_the_voice_go_a_sample_at_a_time() {
    let mut m = made();
    play(&mut m, 1, &[]);
    assert!(!m.feeds_back());
    m.load(&[
        (p::cable_from(0), out::FILTER as f32),
        (p::cable_to(0), (inp::VCO1 + inp::LIN_FM) as f32),
        (p::vco(0, p::LIN_FM), 0.5),
    ]);
    let y = play(&mut m, 20, &[note(0, 48)]);
    assert!(m.feeds_back());
    assert!(y.iter().all(|v| v.is_finite()));
    // The mixer's feedback channel reads the VCA, normalled.
    let mut m = made();
    m.set_param(p::MIX + 5, 0.5);
    play(&mut m, 1, &[]);
    assert!(m.feeds_back());
}

#[test]
fn what_nothing_listens_to_is_not_made() {
    let mut m = made();
    play(&mut m, 1, &[]);
    use super::voice::Module;
    assert!(!m.plan.needs(Module::Ring));
    assert!(!m.plan.needs(Module::Func));
    assert!(m.plan.needs(Module::Vco1) && m.plan.needs(Module::Env2));
    // Only the saw of each oscillator.
    assert_eq!(m.plan.wants, [1, 1]);
}

#[test]
fn one_voice_glides_from_note_to_note_and_holds_on_to_the_first_key_let_go() {
    let mut m = made();
    m.load(&[(p::VOICES, 1.0), (p::GLIDE, 0.2), (p::LEGATO, 1.0)]);
    play(&mut m, 4, &[note(0, 48)]);
    let before = m.voices[0].pitch;
    play(&mut m, 1, &[note(0, 60)]);
    let during = m.voices[0].pitch;
    assert!(during > before && during < 0.0, "{before} {during}");
    play(&mut m, 200, &[]);
    assert!(m.voices[0].pitch.abs() < 1e-3);
    // Let go of the newer key: back to the one still held.
    play(&mut m, 200, &[off(0, 60)]);
    assert!(
        (m.voices[0].pitch + 1.0).abs() < 1e-3,
        "{}",
        m.voices[0].pitch
    );
    // Low note priority: the lowest held wins.
    m.set_param(p::PRIORITY, 1.0);
    m.set_param(p::GLIDE, 0.0);
    play(&mut m, 2, &[note(0, 40), note(10, 70)]);
    assert_eq!(m.voices[0].key, 40);
}

#[test]
fn an_rc_glide_and_a_linear_one_take_the_time_they_say() {
    for kind in [0.0, 1.0] {
        let mut m = made();
        m.load(&[(p::VOICES, 1.0), (p::GLIDE, 0.1), (p::GLIDE_KIND, kind)]);
        play(&mut m, 2, &[note(0, 48)]);
        play(&mut m, 1, &[note(0, 60)]);
        // 0.1 s is 4800 samples: linear arrives, RC is within 5%.
        play(&mut m, 18, &[]);
        let left = m.voices[0].pitch.abs();
        assert!(left < 0.06, "{kind}: {left}");
        let mut m2 = made();
        m2.load(&[(p::VOICES, 1.0), (p::GLIDE, 0.1), (p::GLIDE_KIND, kind)]);
        play(&mut m2, 2, &[note(0, 48)]);
        play(&mut m2, 1, &[note(0, 60)]);
        play(&mut m2, 8, &[]);
        assert!(m2.voices[0].pitch.abs() > 0.1, "{kind}");
    }
}

#[test]
fn eight_voices_play_a_chord_and_each_is_tuned_its_own_way() {
    let mut m = made();
    m.set_param(p::ANALOG, 1.0);
    let chord: Vec<NoteEvent> = [48, 52, 55, 59, 62, 65, 69, 72]
        .iter()
        .map(|&k| note(0, k))
        .collect();
    play(&mut m, 10, &chord);
    let sounding = m.voices.iter().filter(|v| v.gate).count();
    assert_eq!(sounding, 8);
    let hz: Vec<f32> = m.voices[..2].iter().map(|v| v.vco[0].hz(0.0)).collect();
    assert!(hz[0] != hz[1]);
}

#[test]
fn every_preset_plays() {
    for preset in presets::all() {
        let mut m = made();
        m.load(&preset.sets);
        let y = play(&mut m, 300, &[note(0, 52)]);
        // The loudest tenth of a second.
        let r = y.chunks(4800).map(rms).fold(0.0, f32::max);
        assert!(
            r > 1e-3 && r < 1.0 && y.iter().all(|v| v.is_finite()),
            "{}: {r}",
            preset.name
        );
    }
}

/// `blocks` of 256 with what happens in each.
fn blocks(m: &mut Modular, each: &[&[NoteEvent]], then: usize) -> Vec<f32> {
    let mut all = Vec::new();
    let none: &[NoteEvent] = &[];
    for here in each.iter().copied().chain(std::iter::repeat_n(none, then)) {
        let (mut l, mut r) = ([0.0; 256], [0.0; 256]);
        m.process(&mut l, &mut r, here);
        all.extend(l.iter().zip(&r).map(|(a, b)| 0.5 * (a + b)));
    }
    all
}

fn cc(controller: u8, value: u8) -> NoteEvent {
    NoteEvent::Cc {
        frame: 0,
        controller,
        value,
        channel: 0,
    }
}

#[test]
fn a_keyboards_panic_button_lets_every_note_go() {
    for panic in [120, 123] {
        let mut m = made();
        let chord = [note(0, 48), note(0, 52), note(0, 55)];
        let y = blocks(&mut m, &[&chord, &[], &[], &[cc(panic, 0)]], 400);
        assert!(rms(&y[256..768]) > 0.02, "{}", rms(&y[256..768]));
        assert!(rms(&y[48_000..]) < 1e-4, "{panic}: {}", rms(&y[48_000..]));
    }
}

#[test]
fn all_notes_off_forgets_the_pedal_whose_release_will_not_come() {
    let mut m = made();
    blocks(&mut m, &[&[cc(64, 127), note(0, 48)], &[off(0, 48)]], 10);
    m.all_notes_off();
    let y = blocks(&mut m, &[&[note(0, 50)], &[], &[off(0, 50)]], 400);
    assert!(rms(&y[..512]) > 0.02);
    assert!(rms(&y[48_000..]) < 1e-4, "{}", rms(&y[48_000..]));
}

#[test]
fn a_key_struck_again_on_the_sample_it_is_let_go_sounds_again() {
    for count in [1.0, 8.0] {
        let mut m = made();
        for &(id, v) in &presets::named("Pluck").unwrap().sets {
            m.set_param(id, v);
        }
        m.set_param(p::VOICES, count);
        let mut each: Vec<&[NoteEvent]> = vec![&[]; 200];
        let (first, again) = ([note(0, 48)], [off(0, 48), note(0, 48)]);
        each[0] = &first;
        // A second note of one pitch over the first, as a sequencer has it.
        let over = [note(0, 48)];
        each[100] = &again;
        each[150] = &over;
        let y = blocks(&mut m, &each, 0);
        let (hit, gone) = (rms(&y[..2560]), rms(&y[24_000..25_600]));
        assert!(gone < hit * 0.05, "it has died away: {gone} {hit}");
        let again = rms(&y[25_600..28_160]);
        assert!(again > hit * 0.5, "{count} voices: {again} {hit}");
        let over = rms(&y[38_400..40_960]);
        assert!(over > hit * 0.5, "{count} voices: {over} {hit}");
    }
}
