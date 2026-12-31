//! The tracker's player: what a note does after it has been struck, heard from
//! outside. And that none of it depends on how the sound is cut into blocks.

use applause_plugin::{NoteEvent, NoteExpr, Plugin, SongPosition};

use super::super::draw::{Drawing, Lane, Sequence, Wave};
use super::super::params::{param as p, wave as w};
use super::super::presets::SOUNDS;
use super::super::{ChipSynth, CHANNELS};

const SR: f64 = 44_100.0;
/// A tick of the 60 Hz clock, to the sample.
const TICK: usize = 735;

/// A plain pulse in tune, loud at once and gone at once.
const PLAIN: &[(u32, f32)] = &[
    (p::COUNTER, 0.0),
    (p::VELOCITY, 0.0),
    (p::LOW_CUT, 5.0),
    (p::ONE_SIDED, 0.0),
];

fn synth(sets: &[(u32, f32)], drawing: &Drawing) -> ChipSynth {
    let mut s = ChipSynth::new();
    let all: Vec<_> = PLAIN.iter().chain(sets).copied().collect();
    s.load(&all, drawing);
    s.prepare(SR as f32, 512);
    s
}

fn on(at: usize, pitch: u8) -> (usize, NoteEvent) {
    let velocity = 1.0;
    (
        at,
        NoteEvent::On {
            frame: 0,
            pitch,
            velocity,
            channel: 0,
        },
    )
}

fn off(at: usize, pitch: u8) -> (usize, NoteEvent) {
    (at, NoteEvent::Off { frame: 0, pitch, channel: 0 })
}

fn at_frame(e: &NoteEvent, to: u32) -> NoteEvent {
    e.on_frame(to)
}

/// Both sides, in blocks of whatever lengths `cut` says.
fn play(
    s: &mut ChipSynth,
    n: usize,
    events: &[(usize, NoteEvent)],
    mut cut: impl FnMut() -> usize,
) -> (Vec<f32>, Vec<f32>) {
    let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
    let mut now = 0;
    while now < n {
        let to = (now + cut()).min(n);
        let due: Vec<NoteEvent> = events
            .iter()
            .filter(|(at, _)| (now..to).contains(at))
            .map(|(at, e)| at_frame(e, (at - now) as u32))
            .collect();
        s.process(&mut l[now..to], &mut r[now..to], &due);
        now = to;
    }
    (l, r)
}

fn heard(s: &mut ChipSynth, n: usize, events: &[(usize, NoteEvent)]) -> Vec<f32> {
    play(s, n, events, || 512).0
}

/// The note sounding between two ticks, or none.
fn note(y: &[f32], from: usize, to: usize) -> Option<f64> {
    // Clear of the jumps at either end.
    let y = &y[from * TICK + 90..to * TICK - 40];
    let mut ups = Vec::new();
    for (i, w) in y.windows(2).enumerate() {
        if w[0] < 0.0 && w[1] >= 0.0 && y[i..].iter().take(6).any(|y| *y > 0.02) {
            ups.push(i as f64 + f64::from(w[0] / (w[0] - w[1])));
        }
    }
    let n = ups.len().checked_sub(2)? + 1;
    let hz = n as f64 / (ups[n] - ups[0]) * SR;
    Some(69.0 + 12.0 * (hz / 440.0).log2())
}

fn notes(y: &[f32], ticks: &[usize]) -> Vec<i32> {
    ticks
        .iter()
        .map(|t| note(y, *t, t + 1).map_or(-1, |n| n.round() as i32))
        .collect()
}

fn loud(y: &[f32], tick: usize) -> f32 {
    let y = &y[tick * TICK + 60..(tick + 1) * TICK - 20];
    (y.iter().map(|y| y * y).sum::<f32>() / y.len() as f32).sqrt()
}

#[test]
fn held_notes_take_turns_a_tick_each() {
    let all = [on(0, 72), on(0, 76), on(0, 79)];
    let go = |order: f32, octaves: f32| {
        let sets = [
            (p::PLAY, 2.0),
            (p::ARP_ORDER, order),
            (p::ARP_OCTAVES, octaves),
        ];
        let mut s = synth(&sets, &Drawing::default());
        let y = heard(&mut s, TICK * 9, &all);
        notes(&y, &[0, 1, 2, 3, 4, 5, 6])
    };
    assert_eq!(go(0.0, 1.0), [72, 76, 79, 72, 76, 79, 72]);
    assert_eq!(go(1.0, 1.0), [79, 76, 72, 79, 76, 72, 79]);
    assert_eq!(go(2.0, 1.0), [72, 76, 79, 76, 72, 76, 79]);
    assert_eq!(go(0.0, 2.0), [72, 76, 79, 84, 88, 91, 72]);
}

#[test]
fn a_drawn_arpeggio_loops_and_steps_at_its_own_speed() {
    let mut d = Drawing::default();
    *d.lane_mut(Lane::Arpeggio) = Sequence::of(&[12, 0, 3, 7]).repeat(1).speed(2);
    let mut s = synth(&[], &d);
    let y = heard(&mut s, TICK * 12, &[on(0, 72)]);
    let at = notes(&y, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9]);
    assert_eq!(at, [84, 84, 72, 72, 75, 75, 79, 79, 72, 72]);
}

#[test]
fn a_volume_sequence_waits_at_its_release_point_for_the_key() {
    let mut d = Drawing::default();
    *d.lane_mut(Lane::Volume) = Sequence::of(&[64, 32, 16, 0]).release(2);
    let mut s = synth(&[(p::LEVELS, 0.0), (p::RELEASE, 2.0)], &d);
    let y = heard(&mut s, TICK * 12, &[on(0, 72), off(TICK * 6, 72)]);
    let first = loud(&y, 0);
    assert!((loud(&y, 1) / first - 0.5).abs() < 0.03);
    assert!((loud(&y, 5) / first - 0.5).abs() < 0.03, "it waits");
    assert!((loud(&y, 6) / first - 0.25).abs() < 0.03, "and goes on");
    assert!(loud(&y, 8) < 0.01 * first);
}

#[test]
fn a_wave_sequence_goes_through_the_drawn_waves() {
    // Two drawn waves an octave apart.
    let one = |k: usize| if k < 16 { 1.0 } else { -1.0 };
    let two = |k: usize| if k % 16 < 8 { 1.0 } else { -1.0 };
    let wave = |f: &dyn Fn(usize) -> f32| Wave::of(32, 4, |x| f((x * 32.0) as usize));
    let mut d = Drawing {
        waves: vec![wave(&one), wave(&two)],
        ..Drawing::default()
    };
    *d.lane_mut(Lane::Wave) = Sequence::of(&[0, 1]).repeat(0);
    let mut s = synth(&[(p::OSC_A + p::WAVE, f32::from(w::DRAWN))], &d);
    let y = heard(&mut s, TICK * 6, &[on(0, 72)]);
    assert_eq!(notes(&y, &[0, 1, 2, 3]), [72, 84, 72, 84]);
}

#[test]
fn drums_come_out_of_one_channel_taking_turns() {
    // Noise for a tick, then a falling tone: the pitch is the note's own
    // when the sequence says a note and not a distance.
    let mut d = Drawing::default();
    *d.lane_mut(Lane::Mix) = Sequence::of(&[4, 1]);
    *d.lane_mut(Lane::Arpeggio) = Sequence::of(&[0, 0, -5, -12]);
    let sets = [(p::NOISE, 1.0), (p::NOISE_LEVEL, 70.0)];
    let mut s = synth(&sets, &d);
    let y = heard(&mut s, TICK * 6, &[on(0, 84)]);
    assert!(loud(&y, 0) > 0.05);
    assert_eq!(notes(&y, &[1, 2, 3, 4]), [84, 79, 72, 72]);
}

#[test]
fn a_glide_takes_its_time_and_legato_does_not_strike_again() {
    let sets = [
        (p::PLAY, 1.0),
        (p::LEGATO, 1.0),
        (p::GLIDE, 0.2),
        (p::MOTION, 1.0),
        (p::DECAY, 0.5),
        (p::SUSTAIN, 0.0),
        (p::LEVELS, 0.0),
    ];
    let mut s = synth(&sets, &Drawing::default());
    let y = heard(
        &mut s,
        TICK * 24,
        &[on(0, 60), on(TICK * 6, 72), off(TICK * 6, 60)],
    );
    let early = note(&y, 2, 5).unwrap();
    let middle = note(&y, 11, 13).unwrap();
    let late = note(&y, 20, 23).unwrap();
    assert!((early - 60.0).abs() < 0.05, "{early}");
    assert!((63.0..69.0).contains(&middle), "{middle}");
    assert!((late - 72.0).abs() < 0.05, "{late}");
    assert!(loud(&y, 12) < loud(&y, 2), "the envelope went on falling");
}

#[test]
fn one_key_at_a_time_goes_back_to_the_one_still_held() {
    let go = |priority: f32| {
        let sets = [(p::PLAY, 1.0), (p::PRIORITY, priority)];
        let mut s = synth(&sets, &Drawing::default());
        let keys = [
            on(0, 72),
            on(TICK * 2, 79),
            on(TICK * 4, 76),
            off(TICK * 6, 76),
            off(TICK * 8, 79),
        ];
        let y = heard(&mut s, TICK * 11, &keys);
        notes(&y, &[1, 3, 5, 7, 9])
    };
    assert_eq!(go(0.0), [72, 79, 76, 79, 72]);
    assert_eq!(go(1.0), [72, 79, 79, 79, 72]);
    assert_eq!(go(2.0), [72, 72, 72, 72, 72]);
}

#[test]
fn notes_are_cut_delayed_and_struck_again_by_the_tick() {
    let held = [on(0, 72)];
    let mut s = synth(&[(p::CUT, 3.0)], &Drawing::default());
    let y = heard(&mut s, TICK * 6, &held);
    assert!(loud(&y, 2) > 0.05 && loud(&y, 4) < 1e-3);

    let mut s = synth(&[(p::LATE, 2.0)], &Drawing::default());
    let y = heard(&mut s, TICK * 6, &held);
    assert!(loud(&y, 1) < 1e-6 && loud(&y, 2) > 0.05);

    let sets = [
        (p::RETRIGGER, 4.0),
        (p::RETRIGGER_FADE, 50.0),
        (p::DECAY, 0.03),
        (p::SUSTAIN, 0.0),
        (p::LEVELS, 0.0),
    ];
    let mut s = synth(&sets, &Drawing::default());
    let y = heard(&mut s, TICK * 14, &held);
    let (a, b, c) = (loud(&y, 0), loud(&y, 4), loud(&y, 8));
    assert!(loud(&y, 3) < 0.02 * a);
    assert!(
        (b / a - 0.5).abs() < 0.05 && (c / b - 0.5).abs() < 0.05,
        "{a} {b} {c}"
    );
}

#[test]
fn an_echo_is_quieter_and_gives_way_to_the_tune() {
    let sets = [
        (p::PLAY, 1.0),
        (p::ECHO, 6.0),
        (p::ECHO_LEVEL, 50.0),
        (p::ECHOES, 2.0),
        (p::LEVELS, 0.0),
    ];
    let mut s = synth(&sets, &Drawing::default());
    let keys = [
        on(0, 72),
        off(TICK * 2, 72),
        // Here when its second echo would have been.
        on(TICK * 11, 79),
        off(TICK * 15, 79),
    ];
    let y = heard(&mut s, TICK * 24, &keys);
    assert!(loud(&y, 4) < 1e-3);
    assert!((loud(&y, 6) / loud(&y, 0) - 0.5).abs() < 0.05);
    assert_eq!(notes(&y, &[1, 7, 12, 13, 14]), [72, 72, 79, 79, 79]);
    assert_eq!(notes(&y, &[18]), [79]);
}

#[test]
fn chords_stop_at_the_channels_there_are() {
    let keys: Vec<_> = (0..5).map(|k| on(k * TICK, 60 + k as u8)).collect();
    let mut s = synth(&[(p::CHANNELS, 3.0)], &Drawing::default());
    heard(&mut s, TICK * 6, &keys);
    let sounding: Vec<u8> = s
        .voices
        .iter()
        .filter(|v| v.is_active())
        .map(|v| v.pitch)
        .collect();
    assert_eq!(sounding.len(), 3);
    // The last three: the oldest were given up.
    assert!((62..65).all(|k| sounding.contains(&k)), "{sounding:?}");
}

#[test]
fn the_player_keeps_time_with_the_song_when_asked() {
    // Four ticks a beat at 150 to the minute: a tenth of a second each.
    let mut d = Drawing::default();
    *d.lane_mut(Lane::Arpeggio) = Sequence::of(&[0, 12]).repeat(0);
    let mut s = synth(&[(p::TICK, 7.0)], &d);
    assert!(s.follows_song());
    s.set_song(&[SongPosition {
        frame: 0,
        playing: true,
        recording: false,
        sample: 0,
        beat: 0.0,
        tempo: 150.0,
        meter: (4, 4),
        bar: 0,
        bar_start: 0.0,
        looping: None,
    }]);
    let y = heard(&mut s, 4410 * 5, &[on(0, 72)]);
    let at = |from: f64| note(&y, (from * 60.0) as usize, (from * 60.0) as usize + 4).unwrap();
    assert!((at(0.01) - 72.0).abs() < 0.1);
    assert!((at(0.117) - 84.0).abs() < 0.1);
    assert!((at(0.217) - 72.0).abs() < 0.1);
}

#[test]
fn a_bend_and_a_notes_own_bend_are_both_heard() {
    let bend = (
        TICK * 2,
        NoteEvent::PitchBend {
            frame: 0,
            value: 8191,
            channel: 0,
        },
    );
    let own = NoteEvent::Expression {
        frame: 0,
        pitch: 72,
        which: NoteExpr::Tuning,
        value: 5.0,
    };
    let mut s = synth(&[(p::MOTION, 1.0)], &Drawing::default());
    let y = heard(&mut s, TICK * 8, &[on(0, 72), bend, (TICK * 4, own)]);
    assert!((note(&y, 2, 4).unwrap() - 74.0).abs() < 0.05);
    assert!((note(&y, 4, 7).unwrap() - 79.0).abs() < 0.05);
}

#[test]
fn a_new_drawing_is_heard_at_the_next_block_and_the_note_goes_on() {
    let one = Drawing {
        waves: vec![Wave::of(32, 4, |x| if x < 0.5 { 1.0 } else { -1.0 })],
        ..Drawing::default()
    };
    let two = Drawing {
        waves: vec![Wave::of(32, 4, |x| if x % 0.5 < 0.25 { 1.0 } else { -1.0 })],
        ..Drawing::default()
    };
    let mut s = synth(
        &[(p::OSC_A + p::WAVE, f32::from(w::DRAWN))],
        &Drawing::default(),
    );
    let desk = s.takes_state().unwrap();
    desk.put_state(Some(&one.to_bytes()));
    let y = heard(&mut s, TICK * 4, &[on(0, 72)]);
    assert_eq!(notes(&y, &[1, 2]), [72, 72]);
    desk.put_state(Some(&two.to_bytes()));
    let y = heard(&mut s, TICK * 4, &[]);
    assert_eq!(notes(&y, &[1, 2]), [84, 84]);
    // Nothing at all, or nonsense, is the waves it comes with.
    for none in [None, Some(&b"nonsense"[..])] {
        desk.put_state(none);
        let y = heard(&mut s, TICK * 4, &[]);
        assert!(loud(&y, 2) > 0.01);
    }
}

/// Everything there is to do, for a second and a half.
fn busy() -> Vec<(usize, NoteEvent)> {
    let cc = |at, controller, value| {
        (
            at,
            NoteEvent::Cc {
                frame: 0,
                controller,
                value,
                channel: 0,
            },
        )
    };
    let mut all = vec![
        cc(20_000, 1, 100),
        cc(21_000, 64, 127),
        (
            22_222,
            NoteEvent::PitchBend {
                frame: 0,
                value: -3000,
                channel: 0,
            },
        ),
        cc(41_001, 64, 0),
    ];
    for k in 0..24usize {
        let pitch = 36 + (k * 29 % 60) as u8;
        all.push(on(k * 1931, pitch));
        all.push(off(k * 1931 + 5003, pitch));
    }
    all.sort_by_key(|(at, _)| *at);
    all
}

#[test]
fn every_sound_is_the_same_to_the_bit_however_it_is_cut_up() {
    let events = busy();
    let n = 66_150;
    for sound in SOUNDS {
        let fresh = || {
            let mut s = ChipSynth::new();
            s.load(&sound.params(), &sound.drawing());
            s.prepare(SR as f32, 4096);
            s
        };
        let whole = play(&mut fresh(), n, &events, || 4096);
        let mut dice = 7u32;
        let mut any = || {
            dice = dice.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            1 + (dice >> 22) as usize
        };
        let cut = play(&mut fresh(), n, &events, &mut any);
        let first = whole
            .0
            .iter()
            .zip(&cut.0)
            .position(|(a, b)| a.to_bits() != b.to_bits());
        assert_eq!(first, None, "{}", sound.name);
        assert!(whole.1 == cut.1, "{}", sound.name);
        assert!(whole.0.iter().all(|y| y.is_finite() && y.abs() < 4.0));

        // And played again after a stop it is the same again.
        let mut s = fresh();
        for again in 0..2 {
            s.all_notes_off();
            // Long enough for all of it to die away.
            play(&mut s, 2 * n, &[], || 4096);
            let y = play(&mut s, n, &events[..1.max(events.len() / 3)], || 4096);
            let z = play(&mut fresh(), n, &events[..1.max(events.len() / 3)], || 4096);
            let most =
                y.0.iter()
                    .zip(&z.0)
                    .map(|(a, b)| (a - b).abs())
                    .fold(0.0, f32::max);
            assert!(most < 1e-6, "{} time {again}: {most}", sound.name);
        }
    }
}

#[test]
fn nothing_small_is_left_running_when_it_is_quiet() {
    for sound in SOUNDS {
        let mut s = ChipSynth::new();
        s.load(&sound.params(), &sound.drawing());
        s.prepare(SR as f32, 512);
        let mut events = vec![on(0, 60), off(4000, 60)];
        events.push(on(6000, 67));
        events.push(off(9000, 67));
        let (l, r) = play(&mut s, 44_100 * 6, &events, || 512);
        for y in l.iter().chain(&r) {
            assert!(*y == 0.0 || y.is_normal(), "{}: {y:e}", sound.name);
        }
        assert!(l[44_100 * 5..].iter().all(|y| *y == 0.0), "{}", sound.name);
        assert_eq!(s.voices.iter().filter(|v| v.is_active()).count(), 0);
        assert_eq!(s.voices.len(), CHANNELS);
    }
}

#[test]
fn a_key_struck_twice_and_let_go_once_ends_and_so_do_its_echoes() {
    let sets = [
        (p::ECHO, 6.0),
        (p::ECHO_LEVEL, 50.0),
        (p::ECHOES, 2.0),
        (p::SUSTAIN, 100.0),
        (p::RELEASE, 0.0),
    ];
    let mut s = synth(&sets, &Drawing::default());
    // As a sequencer says two notes of one pitch that overlap, the second
    // ending where the first does.
    let keys = [on(0, 72), on(TICK, 72), off(TICK * 3, 72)];
    let y = heard(&mut s, TICK * 30, &keys);
    assert!(loud(&y, 1) > 0.01);
    assert!(loud(&y, 28) < 1e-4, "{}", loud(&y, 28));
    assert!(s.voices.iter().all(|v| !v.is_active() || v.released));
}

#[test]
fn echoes_begun_before_the_sound_is_changed_end_as_they_began() {
    let sets = [
        (p::ECHO, 6.0),
        (p::ECHO_LEVEL, 50.0),
        (p::ECHOES, 2.0),
        (p::SUSTAIN, 100.0),
        (p::RELEASE, 0.0),
    ];
    let mut s = synth(&sets, &Drawing::default());
    let chord = [60, 64, 67];
    let downs: Vec<_> = chord.iter().map(|k| on(0, *k)).collect();
    heard(&mut s, TICK * 2, &downs);
    // Another sound, with no echo, while the keys are down: the echoes the
    // keys asked for are still to come, and their ends are not.
    s.set_param(p::ECHO_LEVEL, 0.0);
    let ups: Vec<_> = chord.iter().map(|k| off(TICK, *k)).collect();
    let y = heard(&mut s, TICK * 40, &ups);
    assert!(loud(&y, 10) > 0.01, "the echoes come");
    assert!(loud(&y, 38) < 1e-4, "{}", loud(&y, 38));
    assert!(s.voices.iter().all(|v| !v.is_active() || v.released));
}
