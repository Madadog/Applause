//! **The sampler, listened to with instruments**: that a recording is in tune
//! wherever it is played, that nothing folds back that should not, that loops
//! have no seam and slices no gap, and that the right zones play.
//!
//! `cargo test -p applause-dsp --test sampler -- --nocapture` prints the
//! figures.

use applause_dsp_shared as _;

#[allow(dead_code)]
#[path = "measure/mod.rs"]
mod measure;

use std::f64::consts::TAU;
use std::sync::Arc;

use applause_dsp::parts::read::{Kernel, Sound};
use applause_dsp::parts::wide::Path;
use applause_dsp::sampler::kernel::{self, Care, Way, SPAN};
use applause_dsp::sampler::levels::{Levels, Owned};
use applause_dsp::sampler::map::{Group, Info, Looped, Map, Shape, Zone};
use applause_dsp::sampler::matrix::Source;
use applause_dsp::sampler::onsets;
use applause_dsp::sampler::params::param as p;
use applause_dsp::sampler::synth::{watch, Sampler};
use applause_plugin::{NoteEvent, NoteExpr, Plugin, Recording};
use measure::{bend, db, peak, rms};

const RATE: f32 = 48_000.0;

fn on(frame: usize, pitch: u8, velocity: f32) -> NoteEvent {
    NoteEvent::On {
        frame: frame as u32,
        pitch,
        velocity,
        channel: 0,
    }
}

fn off(frame: usize, pitch: u8) -> NoteEvent {
    NoteEvent::Off {
        frame: frame as u32,
        pitch,
        channel: 0,
    }
}

fn cc(frame: usize, controller: u8, value: u8) -> NoteEvent {
    NoteEvent::Cc {
        frame: frame as u32,
        controller,
        value,
        channel: 0,
    }
}

fn sine(n: usize, turns: f64) -> Vec<f32> {
    (0..n)
        .map(|i| (0.5 * (TAU * turns * i as f64).sin()) as f32)
        .collect()
}

fn mono(x: Vec<f32>, rate: f32) -> Option<Arc<dyn Recording>> {
    Some(Arc::new(Owned {
        channels: vec![x],
        rate,
    }))
}

fn put(s: &Sampler, sounds: &[Option<Arc<dyn Recording>>], map: &Map) {
    let desk = s.takes_state().unwrap();
    desk.put_sounds(sounds);
    desk.put_state(Some(&map.to_bytes()));
}

/// One playing `sounds` as `zones` say, as loud as they were recorded.
fn with(sounds: &[Option<Arc<dyn Recording>>], zones: &[Zone]) -> Sampler {
    let map = Map {
        sounds: sounds
            .iter()
            .map(|s| Info {
                name: String::new(),
                rate: s.as_ref().map_or(0, |s| s.rate() as u32),
                frames: s.as_ref().map_or(0, |s| s.frames() as u64),
            })
            .collect(),
        zones: numbered(zones),
        ..Map::default()
    };
    with_map(sounds, &map)
}

fn numbered(zones: &[Zone]) -> Vec<Zone> {
    let number = |(n, z): (usize, &Zone)| Zone {
        id: n as u16,
        ..z.clone()
    };
    zones.iter().enumerate().map(number).collect()
}

fn with_map(sounds: &[Option<Arc<dyn Recording>>], map: &Map) -> Sampler {
    let mut s = Sampler::new();
    s.prepare(RATE, 512);
    s.set_param(p::VOLUME, 0.0);
    s.set_param(p::TOUCH, 0.0);
    put(&s, sounds, map);
    s
}

/// Play `events`, given by their place in the whole, in blocks of `block`.
fn play(s: &mut Sampler, n: usize, block: usize, events: &[NoteEvent]) -> [Vec<f32>; 2] {
    let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
    let mut at = 0;
    for (l, r) in l.chunks_mut(block).zip(r.chunks_mut(block)) {
        let here: Vec<NoteEvent> = events
            .iter()
            .filter(|e| (at..at + l.len()).contains(&(e.frame() as usize)))
            .map(|e| e.on_frame(e.frame() - at as u32))
            .collect();
        s.process(l, r, &here);
        at += l.len();
    }
    [l, r]
}

/// The pitch of a steady tone near `hz`, from how far its phase drifts.
fn exactly(x: &[f32], hz: f64, rate: f64) -> f64 {
    let half = x.len() / 2;
    let angle = |from: usize| {
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (i, x) in x[from..from + half].iter().enumerate() {
            let window = 0.5 - 0.5 * (TAU * i as f64 / half as f64).cos();
            let a = TAU * hz * (from + i) as f64 / rate;
            re += f64::from(*x) * window * a.cos();
            im -= f64::from(*x) * window * a.sin();
        }
        im.atan2(re)
    };
    let mut turn = angle(half) - angle(0);
    turn -= TAU * (turn / TAU).round();
    hz + turn / TAU * rate / half as f64
}

#[test]
fn every_key_is_in_tune_whatever_rate_it_was_recorded_at() {
    let mut worst = 0.0f64;
    for rate in [44_100.0f32, 48_000.0, 96_000.0] {
        // A tone that fits a loop of whole samples, near 440 Hz.
        let turns = 100.0 / (100.0 * f64::from(rate) / 440.0).round();
        let hz = turns * f64::from(rate);
        let n = (1000.0 / turns).round() as usize;
        let zone = Zone {
            root: 69,
            looped: Looped::Forward,
            ..Zone::default()
        };
        let mut s = with(&[mono(sine(n, turns), rate)], &[zone]);
        for key in (21..=117u8).step_by(8) {
            let want = hz * ((f64::from(key) - 69.0) / 12.0).exp2();
            let [l, _] = play(&mut s, 80_000, 256, &[on(0, key, 1.0)]);
            s.all_notes_off();
            play(&mut s, 12_000, 256, &[]);
            let cents = 1200.0 * (exactly(&l[4_000..], want, 48_000.0) / want).log2();
            worst = worst.max(cents.abs());
        }
    }
    println!("worst of eight octaves at three rates: {worst:.5} cents out");
    assert!(worst < 0.01, "{worst} cents");
}

/// `x` read `step` times as fast with one kernel, over a copy `down` halvings
/// down.
fn through(kernel: &Kernel, x: &Levels, down: usize, step: f64, n: usize) -> Vec<f32> {
    let one = (1u64 << down) as f64;
    let mut way = Way {
        at: 400.3 / one,
        step: step / one,
        more: 0.0,
    };
    let mut all = Vec::new();
    while all.len() < n {
        let mut out = [[0.0; SPAN]; 2];
        let sound = Sound::one(x.at(down, 0));
        kernel::read(kernel, sound, &mut way, SPAN, &mut out, Path::Sse2);
        all.extend_from_slice(&out[0]);
    }
    all
}

/// How `kernel` treats tones: where it has fallen by a decibel, in Hz of what
/// is heard at 48 kHz, and the loudest thing under 18 kHz that should not be
/// there.
fn figures(kernel: &Kernel, down: usize, step: f64) -> (f64, f32) {
    let n = 6_000;
    let long = ((n as f64 + 200.0) * step) as usize + 2_000;
    let level = |hz: f64| {
        let turns = hz / 48_000.0 / step;
        let owned = Owned {
            channels: vec![sine(long, turns)],
            rate: 0.0,
        };
        let x = Levels::new(Arc::new(owned), down);
        db(rms(&through(kernel, &x, down, step, n)) / (0.5 / 2f32.sqrt()))
    };
    let mut falls = 24_000.0;
    let mut hz = 8_000.0;
    while hz < 24_000.0 {
        if level(hz) < -1.0 {
            falls = hz;
            break;
        }
        hz += 250.0;
    }
    // What is over 30 kHz folds to under 18.
    let mut worst = -200.0f32;
    let mut hz = 30_000.0;
    while hz < 24_000.0 * step {
        worst = worst.max(level(hz));
        hz *= 1.03;
    }
    (falls, worst)
}

#[test]
fn what_there_is_no_room_for_is_left_out_and_the_rest_is_not_dulled() {
    println!("quality  up by   taps  -1 dB at   folds to under 18 kHz   (with the kernel for no transposition)");
    for (care, flat, folds) in [
        (Care::Eco, 20_000.0, -68.0),
        (Care::Good, 21_000.0, -81.0),
        (Care::Best, 21_500.0, -96.0),
    ] {
        for semis in [0.0f64, 3.0, 7.0, 11.0, 12.0, 19.0, 31.0] {
            let step = (semis / 12.0).exp2();
            let down = (step.log2().ceil() as usize).saturating_sub(1);
            let left = step / (1u64 << down) as f64;
            let k = (12.0 * left.log2()).round() as usize;
            let kernels = kernel::kernels(care);
            let (at, worst) = figures(&kernels[k], down, step);
            // The other way: a copy for each octave, and one kernel for all.
            let near = (semis / 12.0).floor() as usize;
            let (_, copies) = figures(&kernels[0], near, step);
            println!(
                "{:7} {semis:5} st {:5}   {at:7.0} Hz   {worst:6.1} dB               {copies:6.1} dB",
                Care::NAMES[care as usize],
                kernels[k].taps(),
            );
            assert!(at >= flat, "{care:?} {semis}: dull from {at}");
            assert!(worst < folds, "{care:?} {semis}: folds at {worst}");
        }
    }
}

#[test]
fn at_the_key_it_was_recorded_a_recording_is_itself_bit_for_bit() {
    let x = measure::noise(20_000, 0.5);
    let zone = Zone::default();
    for (rate, quality) in [
        (48_000.0, 0.0),
        (48_000.0, 2.0),
        (0.0, 1.0),
        (48_000.0, 3.0),
        (48_000.0, 4.0),
        (48_000.0, 5.0),
    ] {
        let mut s = with(&[mono(x.clone(), rate)], std::slice::from_ref(&zone));
        s.set_param(p::QUALITY, quality);
        let [l, r] = play(&mut s, 21_000, 111, &[on(37, 60, 1.0)]);
        // But for the last sixty-four samples, where it is cut off.
        assert_eq!(l[37..37 + 19_900], x[..19_900]);
        assert_eq!(l, r);
        assert_eq!(peak(&l[20_037 + 16..]), 0.0);
    }
}

#[test]
fn it_sounds_the_same_in_blocks_of_any_size_to_the_last_bit() {
    let sounds = [
        mono(measure::noise(9_000, 0.3), 44_100.0),
        mono(sine(5_000, 0.011), 48_000.0),
    ];
    let zones = [
        Zone {
            low: 0,
            high: 59,
            looped: Looped::Forward,
            loop_start: 3_000,
            loop_end: 6_000,
            cross: 700,
            ..Zone::default()
        },
        Zone {
            sound: 1,
            low: 55,
            looped: Looped::Both,
            loop_start: 1_000,
            loop_end: 1_900,
            ..Zone::default()
        },
    ];
    let mut events: Vec<NoteEvent> = Vec::new();
    for k in 0..30 {
        let key = 36 + (k * 7 % 48) as u8;
        events.push(on(k * 311, key, 0.5));
        events.push(off(k * 311 + 2_345, key));
    }
    events.extend([
        cc(3_000, 1, 100),
        NoteEvent::PitchBend {
            frame: 4_001,
            value: 6_000,
            channel: 0,
        },
        cc(5_000, 64, 127),
        cc(9_000, 64, 0),
    ]);
    events.sort_by_key(|e| e.frame());
    let go = |block: usize, wide: bool| {
        let mut s = with(&sounds, &zones);
        s.set_wide(wide);
        for (id, v) in [
            (p::FILTER, 3.0),
            (p::CUTOFF, 900.0),
            (p::ENV_CUTOFF, 3.0),
            (p::VOICES, 9.0),
            (p::GLIDE, 0.05),
            (p::BITS, 12.0),
            (p::HOLD_RATE, 30_000.0),
            (p::MATRIX + 3, 1.0),
            (p::MATRIX + 4, 6.0),
            (p::MATRIX + 5, 0.4),
        ] {
            s.set_param(id, v);
        }
        play(&mut s, 24_000, block, &events)
    };
    let whole = go(512, true);
    assert!(rms(&whole[0]) > 0.01);
    for block in [1, 7, 16, 64, 100, 256] {
        assert_eq!(go(block, true), whole, "in blocks of {block}");
    }
    // And on a machine that adds up eight at a time or one that does not.
    assert_eq!(go(512, false), whole);
}

#[test]
fn a_loop_has_no_seam_at_any_pitch() {
    // Ten waves are the loop, of 108 samples each.
    let turns = 1.0 / 108.0;
    let long = sine(400_000, turns);
    for (looped, keys) in [
        (Looped::Forward, &[36, 60, 67, 79, 91, 96, 108][..]),
        (Looped::Both, &[60, 71, 84]),
    ] {
        let (start, end) = match looped {
            // There and back is itself only if it turns at the top of a wave.
            Looped::Both => (27 + 1_080, 27 + 1_080 + 5 * 108 + 1),
            _ => (1_000, 2_080),
        };
        let zone = Zone {
            looped,
            loop_start: start,
            loop_end: end,
            ..Zone::default()
        };
        for &key in keys {
            let once = |zone: &Zone, x: &[f32]| {
                let mut s = with(&[mono(x.to_vec(), 48_000.0)], std::slice::from_ref(zone));
                play(&mut s, 20_000, 256, &[on(0, key, 1.0)])[0].clone()
            };
            let round = once(&zone, &long[..3_000]);
            let straight = once(&Zone::default(), &long);
            let n = 20_000.min((390_000.0 / ((f64::from(key) - 60.0) / 12.0).exp2()) as usize);
            let (a, b) = (&round[..n], &straight[..n]);
            let off: Vec<f32> = a.iter().zip(b).map(|(a, b)| a - b).collect();
            println!(
                "{looped:?} at {key}: {:.1} dB from never having looped",
                db(peak(&off))
            );
            assert!(
                db(peak(&off)) < -90.0,
                "{looped:?} at {key}: {}",
                db(peak(&off))
            );
        }
    }
}

#[test]
fn a_crossfade_takes_the_click_out_of_a_loop_that_does_not_fit() {
    let x = sine(20_000, 0.007_3);
    let corner = |cross: u64, looped: Looped| {
        let zone = Zone {
            looped,
            loop_start: 6_000,
            loop_end: 9_050,
            cross,
            ..Zone::default()
        };
        let mut s = with(&[mono(x.clone(), 48_000.0)], &[zone]);
        db(bend(&play(&mut s, 30_000, 256, &[on(0, 64, 1.0)])[0]))
    };
    let smooth = {
        let mut s = with(&[mono(x.clone(), 48_000.0)], &[Zone::default()]);
        db(bend(&play(&mut s, 14_000, 256, &[on(0, 64, 1.0)])[0]))
    };
    let (hard, soft) = (corner(0, Looped::Forward), corner(1_500, Looped::Forward));
    println!(
        "sharpest corner: the tone {smooth:.1} dB, looped {hard:.1} dB, crossfaded {soft:.1} dB"
    );
    assert!(hard > smooth + 20.0);
    assert!(soft < smooth + 1.0);
}

#[test]
fn a_loop_until_released_goes_on_to_its_end_after_that() {
    // A tone, and after the loop a noise.
    let mut x = sine(12_000, 0.01);
    let tail = measure::noise(2_000, 0.4);
    x[10_000..].copy_from_slice(&tail);
    for (from, to) in [(2_000, 9_000), (8_000, 8_100)] {
        let zone = Zone {
            looped: Looped::Held,
            loop_start: from,
            loop_end: to,
            ..Zone::default()
        };
        let mut s = with(&[mono(x.clone(), 48_000.0)], &[zone]);
        s.set_param(p::RELEASE, 30.0);
        s.set_param(p::SUSTAIN, 1.0);
        let [l, _] = play(&mut s, 70_000, 256, &[on(0, 60, 1.0), off(40_000, 60)]);
        let quiet = l.iter().rposition(|x| *x != 0.0).unwrap();
        assert!((40_000..40_000 + 18_000).contains(&quiet), "{quiet}");
        // Round and round it never came to the noise; then it did.
        assert!(bend(&l[..40_000]) < 0.02, "{}", bend(&l[..40_000]));
        assert!(bend(&l[40_000..]) > 0.1);
    }
}

#[test]
fn slices_played_in_order_are_the_loop_they_were_cut_from() {
    let x = measure::noise(32_000, 0.4);
    let zones = onsets::slices(&onsets::evenly(0, 32_000, 8), 32_000, 36, &Zone::default());
    let mut s = with(&[mono(x.clone(), 48_000.0)], &zones);
    let events: Vec<NoteEvent> = (0..8).map(|k| on(k * 4_000, 36 + k as u8, 1.0)).collect();
    let [l, _] = play(&mut s, 33_000, 256, &events);
    let off: Vec<f32> = l[..31_900].iter().zip(&x).map(|(a, b)| a - b).collect();
    println!(
        "eight slices against the loop: {:.1} dB",
        db(rms(&off) / rms(&x))
    );
    // Only where one gives way to the next, a third of a millisecond, is it
    // not the same number.
    let same = off.iter().filter(|x| **x == 0.0).count();
    assert!(same > 31_900 - 8 * 40, "{same}");
    assert!(peak(&off) < 0.2, "{}", peak(&off));
}

/// Which of some recordings are heard: each is a tone of its own.
fn heard(x: &[f32]) -> Vec<usize> {
    (0..6)
        .filter(|k| measure::at(x, 500.0 + 700.0 * *k as f32) > 0.02)
        .collect()
}

fn six() -> Vec<Option<Arc<dyn Recording>>> {
    let tone = |k: usize| sine(40_000, (500.0 + 700.0 * k as f64) / 48_000.0);
    (0..6).map(|k| mono(tone(k), 48_000.0)).collect()
}

fn zone(sound: u16) -> Zone {
    Zone {
        sound,
        follow: 0.0,
        ..Zone::default()
    }
}

#[test]
fn the_right_zones_play_by_key_velocity_turn_and_chance() {
    let zones = [
        Zone {
            high: 40,
            hard: 63,
            ..zone(0)
        },
        Zone {
            high: 40,
            soft: 64,
            ..zone(1)
        },
        Zone {
            low: 50,
            high: 50,
            turn: [1, 2],
            ..zone(2)
        },
        Zone {
            low: 50,
            high: 50,
            turn: [2, 2],
            ..zone(3)
        },
        Zone {
            low: 60,
            chance: [0.0, 0.5],
            ..zone(4)
        },
        Zone {
            low: 60,
            chance: [0.5, 1.0],
            ..zone(5)
        },
    ];
    let mut s = with(&six(), &zones);
    let mut hit = |key: u8, velocity: f32| {
        let [l, _] = play(&mut s, 4_800, 256, &[on(0, key, velocity)]);
        s.all_notes_off();
        play(&mut s, 12_000, 256, &[]);
        heard(&l)
    };
    assert_eq!(hit(40, 0.4), [0]);
    assert_eq!(hit(40, 0.9), [1]);
    assert!(hit(45, 0.9).is_empty());
    let turns: Vec<_> = (0..4).flat_map(|_| hit(50, 0.9)).collect();
    assert_eq!(turns, [2, 3, 2, 3]);
    let drawn: Vec<_> = (0..40).flat_map(|_| hit(70, 0.9)).collect();
    assert_eq!(drawn.len(), 40, "always one of the two");
    let first = drawn.iter().filter(|k| **k == 4).count();
    assert!((8..=32).contains(&first), "{first} of 40");
}

#[test]
fn a_group_stops_another_and_a_key_coming_up_has_its_own_sound() {
    let sounds = six();
    let map = Map {
        zones: numbered(&[
            Zone {
                low: 42,
                high: 42,
                group: 1,
                whole: true,
                ..zone(0)
            },
            Zone {
                low: 46,
                high: 46,
                group: 1,
                whole: true,
                ..zone(1)
            },
            Zone {
                low: 60,
                high: 60,
                ..zone(2)
            },
            Zone {
                low: 60,
                high: 60,
                on_release: true,
                ..zone(3)
            },
        ]),
        groups: vec![
            Group::default(),
            Group {
                choke: 1,
                choked_by: 1,
                ..Group::default()
            },
        ],
        ..Map::default()
    };
    let mut s = with_map(&sounds, &map);
    let [l, _] = play(&mut s, 9_600, 256, &[on(0, 46, 1.0), on(4_800, 42, 1.0)]);
    assert_eq!(heard(&l[..4_800]), [1]);
    assert_eq!(
        heard(&l[5_100..]),
        [0],
        "the open hat goes on under the closed one"
    );
    s.all_notes_off();
    play(&mut s, 12_000, 256, &[]);

    // With the pedal down the key has not come up.
    let events = [
        on(0, 60, 1.0),
        cc(100, 64, 127),
        off(4_800, 60),
        cc(14_400, 64, 0),
    ];
    let [l, _] = play(&mut s, 28_800, 256, &events);
    assert_eq!(heard(&l[..4_800]), [2]);
    assert_eq!(heard(&l[5_000..14_000]), [2]);
    assert_eq!(heard(&l[23_000..]), [3]);
}

#[test]
fn a_crossfade_between_two_layers_is_as_loud_all_the_way() {
    // Two noises that have nothing to do with each other.
    let noise = |k: usize| mono(measure::noise(60_000 + k, 0.3)[k..].to_vec(), 48_000.0);
    let zones = [
        Zone {
            hard: 80,
            vel_fade: [0, 40],
            ..zone(0)
        },
        Zone {
            soft: 40,
            vel_fade: [40, 0],
            ..zone(1)
        },
    ];
    let mut s = with(&[noise(0), noise(7_777)], &zones);
    let mut last = Vec::new();
    for velocity in (20..120).step_by(10) {
        let [l, _] = play(&mut s, 24_000, 256, &[on(0, 60, velocity as f32 / 127.0)]);
        s.all_notes_off();
        play(&mut s, 12_000, 256, &[]);
        last.push(db(rms(&l)));
    }
    let (top, bottom) = last
        .iter()
        .fold((-99.0f32, 99.0f32), |(a, b), x| (a.max(*x), b.min(*x)));
    assert!(top - bottom < 0.5, "{last:?}");
}

#[test]
fn neither_stealing_nor_choking_nor_a_new_map_clicks() {
    // One slow tone, so that any corner in it is somebody's fault.
    let x = sine(200_000, 0.002);
    let sounds = [mono(x, 48_000.0)];
    let looped = |cross: u64, end: u64| Zone {
        looped: Looped::Forward,
        loop_start: 20_000,
        loop_end: end,
        cross,
        ..Zone::default()
    };
    let smooth = {
        let mut s = with(&sounds, &[Zone::default()]);
        bend(&play(&mut s, 20_000, 256, &[on(0, 60, 1.0)])[0])
    };
    let mut s = with(&sounds, &[looped(4_000, 60_000)]);
    s.set_param(p::VOICES, 1.0);
    // Struck where the tone passes nothing, each takes the voice of the last.
    let events: Vec<NoteEvent> = (0..10).map(|k| on(k * 1_777, 60, 1.0)).collect();
    let taken = bend(&play(&mut s, 20_000, 256, &events)[0]);
    println!(
        "corner: smooth {:.1} dB, stolen {:.1} dB",
        db(smooth),
        db(taken)
    );
    // A new tone begins in the middle of its own slope, which is a corner in
    // the recording; a click is ten times that.
    assert!(taken < 0.5 * 0.002 * 7.0 * 1.5, "{taken}");

    // And one that is held while its loop is dragged about.
    let mut s = with(&sounds, &[looped(4_000, 60_000)]);
    let (mut l, mut r) = (vec![0.0; 256], vec![0.0; 256]);
    s.process(&mut l, &mut r, &[on(0, 60, 1.0)]);
    let mut all = Vec::new();
    for k in 0..400u64 {
        if k % 8 == 0 {
            put(
                &s,
                &sounds,
                &Map {
                    zones: vec![Zone {
                        pan: 0.0,
                        ..looped(4_000, 60_000 - k * 80)
                    }],
                    ..Map::default()
                },
            );
        }
        s.process(&mut l, &mut r, &[]);
        all.extend_from_slice(&l);
    }
    println!("dragged about {:.1} dB", db(bend(&all)));
    assert!(bend(&all) < 0.005, "{}", bend(&all));
    assert!(rms(&all[90_000..]) > 0.1, "and it goes on");
}

#[test]
fn one_that_is_missing_leaves_the_rest_playing() {
    let mut sounds = six();
    sounds[1] = None;
    let zones = [
        Zone {
            high: 50,
            ..zone(1)
        },
        Zone { low: 51, ..zone(2) },
    ];
    let mut s = with(&sounds, &zones);
    let [l, _] = play(&mut s, 9_600, 256, &[on(0, 40, 1.0), on(4_800, 60, 1.0)]);
    assert_eq!(peak(&l[..4_800]), 0.0);
    assert_eq!(heard(&l[4_800..]), [2]);
    // One with nothing that can be read is silent, and does not play a sound
    // that came with it instead.
    s.set_param(p::SOUND, 1.0);
    put(
        &s,
        &[None],
        &Map {
            zones: vec![Zone::default()],
            ..Map::default()
        },
    );
    s.all_notes_off();
    play(&mut s, 24_000, 256, &[]);
    assert_eq!(peak(&play(&mut s, 4_800, 256, &[on(0, 60, 1.0)])[0]), 0.0);
}

#[test]
fn one_note_at_a_time_slides_and_goes_back() {
    let x = sine(200_000, 220.0 / 48_000.0);
    let zone = Zone {
        root: 57,
        ..Zone::default()
    };
    let mut s = with(&[mono(x, 48_000.0)], &[zone]);
    s.set_param(p::PLAY, 2.0);
    s.set_param(p::GLIDE, 0.02);
    let events = [
        on(0, 57, 1.0),
        on(9_600, 69, 1.0),
        off(24_000, 69),
        off(36_000, 57),
    ];
    let [l, _] = play(&mut s, 60_000, 256, &events);
    let near = |x: &[f32], hz: f64| {
        let cents = 1200.0 * (exactly(x, hz, 48_000.0) / hz).log2();
        assert!(cents.abs() < 0.1, "{cents} from {hz}");
    };
    near(&l[1_000..9_000], 220.0);
    near(&l[12_000..23_000], 440.0);
    near(&l[26_000..35_000], 220.0);
    assert!(bend(&l[100..60_000]) < 0.003, "{}", bend(&l[100..60_000]));
    assert_eq!(peak(&l[50_000..]), 0.0);
}

#[test]
fn wheels_and_each_notes_own_expression_move_the_pitch() {
    let x = sine(200_000, 440.0 / 48_000.0);
    let zone = Zone {
        root: 69,
        ..Zone::default()
    };
    let mut s = with(&[mono(x, 48_000.0)], &[zone]);
    let semis = |s: &mut Sampler, event: NoteEvent| {
        let [l, _] = play(s, 24_000, 256, &[on(0, 69, 1.0), event]);
        s.all_notes_off();
        play(s, 12_000, 256, &[]);
        l
    };
    let bent = semis(
        &mut s,
        NoteEvent::PitchBend {
            frame: 10,
            value: 8_191,
            channel: 0,
        },
    );
    let hz = 440.0 * (2.0f64 / 12.0).exp2();
    assert!((exactly(&bent[4_000..], hz, 48_000.0) / hz - 1.0).abs() < 2e-5);
    semis(&mut s, NoteEvent::PitchBend { frame: 0, value: 0, channel: 0 });
    let own = semis(
        &mut s,
        NoteEvent::Expression {
            frame: 10,
            pitch: 69,
            which: NoteExpr::Tuning,
            value: -1.0,
        },
    );
    let hz = 440.0 * (-1.0f64 / 12.0).exp2();
    assert!((exactly(&own[4_000..], hz, 48_000.0) / hz - 1.0).abs() < 1e-5);
}

#[test]
fn a_group_dies_its_own_way_and_everything_ends() {
    let x = sine(400_000, 0.01);
    let sounds = [mono(x, 48_000.0)];
    let map = Map {
        zones: numbered(&[
            Zone {
                high: 50,
                group: 1,
                ..Zone::default()
            },
            Zone {
                low: 51,
                whole: true,
                ..Zone::default()
            },
        ]),
        groups: vec![
            Group::default(),
            Group {
                shape: Some(Shape {
                    sustain: 0.0,
                    decay: 0.1,
                    ..Shape::default()
                }),
                ..Group::default()
            },
        ],
        ..Map::default()
    };
    let mut s = with_map(&sounds, &map);
    let [l, _] = play(&mut s, 24_000, 256, &[on(0, 40, 1.0)]);
    assert!(rms(&l[..2_000]) > 0.1 && peak(&l[6_000..]) == 0.0);
    // One that plays to its end whatever the key does still stops with the
    // song.
    let [l, _] = play(&mut s, 24_000, 256, &[on(0, 60, 1.0), off(10, 60)]);
    assert!(rms(&l[20_000..]) > 0.1);
    s.all_notes_off();
    let [l, _] = play(&mut s, 24_000, 256, &[]);
    assert_eq!(peak(&l[12_000..]), 0.0);
    assert_eq!(s.sounding(), 0);
}

#[test]
fn an_editor_is_told_which_keys_and_where_in_the_recording() {
    let sounds = [mono(sine(48_000, 0.01), 48_000.0)];
    let mut s = with(&sounds, &[Zone::default()]);
    let told = s.watch().unwrap();
    told.look(true, 0);
    play(&mut s, 24_000, 256, &[on(0, 60, 1.0)]);
    let (mut seen, mut last) = (0, Vec::new());
    told.read(&mut seen, |r| last = r.to_vec());
    assert_eq!(last[watch::VOICES], 1.0);
    assert_eq!(last[watch::KEYS + 2], (1 << 12) as f32);
    assert_eq!(last[watch::HEADS_AT], 0.0);
    assert!(
        (last[watch::HEADS_AT + 1] - 0.5).abs() < 0.02,
        "{}",
        last[watch::HEADS_AT + 1]
    );
    assert_eq!(last[watch::HEADS_AT + 4], -1.0);
    // And where everything stands that can move something else.
    let at = |from: Source| last[watch::SOURCES + from as usize];
    assert_eq!(at(Source::Key), 0.0);
    assert_eq!(at(Source::Amp), 1.0);
    assert!((at(Source::Velocity) - 1.0).abs() < 1e-6);
}

#[test]
fn a_built_in_sound_whose_zones_are_changed_plays_from_the_changed_ones() {
    use applause_dsp::sampler::made;
    let strike = [on(0, 60, 0.8)];
    let mut picked = with(&[], &[]);
    picked.set_param(p::SOUND, 1.0);
    let as_it_comes = play(&mut picked, 9600, 480, &strike);
    assert!(peak(&as_it_comes[0]) > 0.01);

    let map = made::map(1).unwrap().clone();
    let mut kept = with_map(&[], &map);
    assert_eq!(play(&mut kept, 9600, 480, &strike), as_it_comes);

    let mut softer = map;
    softer.zones.iter_mut().for_each(|z| z.gain -= 6.0);
    let mut kept = with_map(&[], &softer);
    let after = play(&mut kept, 9600, 480, &strike);
    let by = db(peak(&after[0]) / peak(&as_it_comes[0]));
    assert!((by + 6.0).abs() < 0.01, "{by}");
}
