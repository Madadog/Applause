//! A processor run faster than the song is the same one, a known time late.

use applause_dsp_shared as _;

use std::f64::consts::TAU;
use std::sync::{Arc, Mutex};

use applause_dsp::oversampled::{fitting, latency, Home, Oversampled, TIMES};
use applause_plugin::{BuiltinId, NoteEvent, Plugin, PluginKind, SongPosition, MAX_BLOCK};

const RATE: f32 = 48_000.0;

/// A processor made of a few lines, and what it was told.
struct Lines {
    kind: PluginKind,
    does: fn(f32) -> f32,
    inside: u32,
    at: u64,
    told: Arc<Mutex<Told>>,
}

#[derive(Default)]
struct Told {
    /// By the samples it has had: of the notes, and of what came in and in the
    /// key when they were not nothing.
    notes: Vec<u64>,
    sound: Vec<u64>,
    key: Vec<u64>,
    /// The sample it is at, by the song, less the one it is at.
    song: Vec<i64>,
    lengths: Vec<u32>,
}

impl Plugin for Lines {
    fn kind(&self) -> PluginKind {
        self.kind
    }
    fn name(&self) -> &str {
        "lines"
    }
    fn prepare(&mut self, _: f32, _: usize) {
        self.at = 0;
    }
    fn set_sidechain(&mut self, key: &[f32]) {
        let mut told = self.told.lock().unwrap();
        let loud = key.iter().position(|x| x.abs() > 0.99);
        told.key.extend(loud.map(|k| self.at + k as u64));
    }
    fn follows_song(&self) -> bool {
        true
    }
    fn set_song(&mut self, song: &[SongPosition]) {
        let mut told = self.told.lock().unwrap();
        assert_eq!(song[0].frame, 0);
        for s in song {
            told.song
                .push(s.sample - (self.at + u64::from(s.frame)) as i64);
        }
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], notes: &[NoteEvent]) {
        assert!(l.len() <= MAX_BLOCK);
        let mut told = self.told.lock().unwrap();
        let loud = l.iter().position(|x| x.abs() > 0.99);
        told.sound.extend(loud.map(|k| self.at + k as u64));
        for n in notes {
            assert!((n.frame() as usize) < l.len());
            match n {
                NoteEvent::On { frame, .. } => told.notes.push(self.at + u64::from(*frame)),
                NoteEvent::Length { samples, .. } => told.lengths.push(*samples),
                _ => {}
            }
        }
        l.iter_mut().chain(r).for_each(|x| *x = (self.does)(*x));
        self.at += l.len() as u64;
    }
    fn latency(&self) -> u32 {
        self.inside
    }
}

fn lines(does: fn(f32) -> f32) -> (Box<Lines>, Arc<Mutex<Told>>) {
    let told = Arc::new(Mutex::new(Told::default()));
    let kind = PluginKind::Effect;
    (
        Box::new(Lines {
            kind,
            does,
            inside: 0,
            at: 0,
            told: told.clone(),
        }),
        told,
    )
}

fn sine(hz: f64, n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| (0.5 * (TAU * hz * i as f64 / f64::from(RATE)).sin()) as f32)
        .collect()
}

fn run(p: &mut dyn Plugin, x: &[f32], blocks: &[usize]) -> Vec<f32> {
    let (mut l, mut r) = (x.to_vec(), x.to_vec());
    let (mut at, mut b) = (0, blocks.iter().cycle());
    while at < l.len() {
        let end = l.len().min(at + b.next().unwrap());
        p.process(&mut l[at..end], &mut r[at..end], &[]);
        at = end;
    }
    assert_eq!(l, r);
    l
}

/// How loud `hz` is in `x`.
fn level(x: &[f32], hz: f64) -> f64 {
    let (mut re, mut im, mut all) = (0.0, 0.0, 0.0);
    for (i, &s) in x.iter().enumerate() {
        let t = i as f64 / x.len() as f64;
        let w = 0.42 - 0.5 * (TAU * t).cos() + 0.08 * (2.0 * TAU * t).cos();
        let a = TAU * hz * i as f64 / f64::from(RATE);
        re += w * f64::from(s) * a.cos();
        im += w * f64::from(s) * a.sin();
        all += w;
    }
    2.0 * re.hypot(im) / all
}

#[test]
fn what_does_nothing_changes_nothing_but_the_time() {
    for times in TIMES {
        for hz in [50.0, 1_000.0, 12_000.0, 20_000.0] {
            let x = sine(hz, 8_000);
            let mut p = Oversampled::new(lines(|x| x).0, times, RATE);
            let late = p.latency() as usize;
            let y = run(&mut p, &x, &[256]);
            let off = (1_000..7_000).map(|i| (y[i + late] - x[i]).abs());
            let worst = off.fold(0.0, f32::max);
            assert!(worst < 5e-5, "{times} times, {hz} Hz: {worst}");
        }
    }
}

#[test]
fn a_latency_inside_is_counted_and_the_whole_is_a_whole_number() {
    assert_eq!(
        TIMES.map(|t| latency(t, PluginKind::Effect, 0)),
        [69, 77, 79]
    );
    assert_eq!(latency(1, PluginKind::Effect, 5), 5);
    struct Late(std::collections::VecDeque<f32>);
    impl Plugin for Late {
        fn kind(&self) -> PluginKind {
            PluginKind::Effect
        }
        fn name(&self) -> &str {
            "late"
        }
        fn prepare(&mut self, _: f32, _: usize) {}
        fn process(&mut self, l: &mut [f32], r: &mut [f32], _: &[NoteEvent]) {
            for (l, r) in l.iter_mut().zip(r) {
                self.0.push_back(*l);
                *l = self.0.pop_front().unwrap();
                *r = *l;
            }
        }
        fn latency(&self) -> u32 {
            self.0.len() as u32
        }
    }
    for inside in [1, 6, 11] {
        let late = Late(vec![0.0; inside].into());
        let mut p = Oversampled::new(Box::new(late), 4, RATE);
        let x = sine(3_000.0, 4_000);
        let at = p.latency() as usize;
        let y = run(&mut p, &x, &[200]);
        let worst = (500..3_500)
            .map(|i| (y[i + at] - x[i]).abs())
            .fold(0.0, f32::max);
        assert!(worst < 5e-5, "{inside}: {worst}");
    }
}

#[test]
fn a_clipped_tone_folds_back_less_the_faster_it_is_clipped() {
    // What there may be is 5 and 15 kHz; the rest is harmonics that came back.
    let clip = |x: f32| (x * 8.0).clamp(-0.5, 0.5);
    let x = sine(5_000.0, 24_000);
    let false_tone = |y: &[f32]| {
        let y = &y[4_800..];
        let all: f64 = y.iter().map(|&y| f64::from(y).powi(2)).sum::<f64>() / y.len() as f64;
        let of_it = [5_000.0, 15_000.0].map(|hz| level(y, hz).powi(2) / 2.0);
        (all - of_it[0] - of_it[1]).max(0.0).sqrt()
    };
    let mut last = false_tone(&run(&mut *lines(clip).0, &x, &[512]));
    assert!(last > 0.05, "{last}");
    for times in TIMES {
        let y = run(
            &mut Oversampled::new(lines(clip).0, times, RATE),
            &x,
            &[512],
        );
        let now = false_tone(&y);
        println!("{times}: {now}");
        assert!(now < last * 0.7, "{times} times: {now} after {last}");
        // And the tone itself is there.
        assert!(level(&y[4_000..], 5_000.0) > 0.55);
        last = now;
    }
}

#[test]
fn it_is_the_same_to_the_bit_however_it_is_cut_up() {
    let bend = |x: f32| (x * 3.0).tanh();
    let x = sine(777.0, 6_000);
    for times in TIMES {
        let made = || Oversampled::new(lines(bend).0, times, RATE);
        let whole = run(&mut made(), &x, &[512]);
        let cut = run(&mut made(), &x, &[1, 37, 300, 64, 511]);
        assert!(whole == cut, "{times}");
        // And after it has been started over.
        let mut again = made();
        run(&mut again, &x[..999], &[100]);
        again.prepare(RATE, 512);
        assert!(run(&mut again, &x, &[512]) == whole, "{times}, again");
    }
}

/// A click in the sound and in the key, and a note, on one sample.
#[test]
fn what_goes_with_the_sound_comes_with_it() {
    for times in TIMES {
        let (inner, told) = lines(|x| x);
        let mut p = Oversampled::new(inner, times, RATE);
        let place = |sample: i64| SongPosition {
            frame: 0,
            playing: true,
            recording: false,
            sample,
            beat: sample as f64 / 24_000.0,
            tempo: 120.0,
            meter: (4, 4),
            bar: 0,
            bar_start: 0.0,
            looping: None,
        };
        for b in 0..10i64 {
            let mut l = [0.0; 200];
            let mut key = [0.0; 200];
            let mut notes = Vec::new();
            if b == 3 {
                (l[199], key[199]) = (1.0, 1.0);
                let (frame, pitch) = (199, 60);
                notes.push(NoteEvent::Length {
                    frame,
                    pitch,
                    samples: 10,
                });
                notes.push(NoteEvent::On {
                    frame,
                    pitch,
                    velocity: 1.0,
                    channel: 0,
                });
            }
            p.set_sidechain(&key);
            p.set_song(&[place(b * 200)]);
            p.process(&mut l, &mut [0.0; 200], &notes);
        }
        let told = told.lock().unwrap();
        assert_eq!(told.notes, told.sound, "{times}");
        assert_eq!(told.notes, told.key, "{times}");
        assert_eq!(told.lengths, [10 * times as u32]);
        let on = told.notes[0] as i64;
        // Everything is where it was in the song.
        assert!(
            told.song.iter().all(|s| on + s == 799 * times as i64),
            "{times}"
        );
    }
}

#[test]
fn it_is_left_at_home_and_not_ended() {
    let home = Home::default();
    let p = Oversampled::new(lines(|x| x).0, 1, RATE).with_home(home.clone());
    assert_eq!(p.latency(), 0);
    assert!(home.lock().unwrap().is_none());
    drop(p);
    assert_eq!(home.lock().unwrap().as_ref().unwrap().name(), "lines");
}

#[test]
fn nothing_is_run_faster_than_there_is_a_point_in() {
    assert_eq!([1, 2, 4, 8].map(|t| fitting(t, 48_000.0)), [1, 2, 4, 8]);
    assert_eq!([1, 2, 4, 8].map(|t| fitting(t, 96_000.0)), [1, 2, 4, 4]);
    assert_eq!(fitting(8, 44_100.0), 8);
    assert_eq!(fitting(8, 384_000.0), 1);
}

/// Every built-in there is sounds about as it does, run faster.
#[test]
fn every_built_in_is_itself() {
    let mut odd = Vec::new();
    for id in BuiltinId::ALL {
        if id.shapes_notes() {
            continue;
        }
        let loud = |times: usize| {
            let mut p = applause_dsp::make(id);
            for (param, value) in applause_dsp::fresh(id) {
                p.set_param(param, value);
            }
            p.prepare(RATE * times as f32, MAX_BLOCK);
            let mut p = Oversampled::new(p, times, RATE);
            let x = sine(220.0, 48_000);
            let (mut l, mut r) = (x.clone(), x);
            for (k, (l, r)) in l.chunks_mut(480).zip(r.chunks_mut(480)).enumerate() {
                let (frame, pitch, channel) = (0, 57, 0);
                let notes = match k {
                    0 => vec![NoteEvent::On {
                        frame,
                        pitch,
                        velocity: 0.8,
                        channel,
                    }],
                    60 => vec![NoteEvent::Off {
                        frame,
                        pitch,
                        channel,
                    }],
                    _ => vec![],
                };
                p.process(l, r, &notes);
            }
            assert!(
                l.iter().chain(&r).all(|x| x.is_finite()),
                "{id:?} at {times}"
            );
            let sum: f64 = l.iter().chain(&r).map(|x| f64::from(x * x)).sum();
            10.0 * (sum / 96_000.0 + 1e-9).log10()
        };
        let (plain, fast) = (loud(1), loud(4));
        println!("{id:?}: {plain:.1} dB, {fast:.1} dB");
        if (plain - fast).abs() > 1.5 {
            odd.push((id, plain, fast));
        }
    }
    assert!(odd.is_empty(), "{odd:#?}");
}

/// Where the window offers a side-chain it does something, and where it does not it is
/// not missed: each built-in with many of its settings, beside something loud and beside
/// nothing.
#[test]
fn what_is_said_to_hear_another_track_is_what_does() {
    let mut seed = 7u32;
    let mut roll = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as f32 / (1u32 << 24) as f32
    };
    for id in BuiltinId::ALL {
        if id.shapes_notes() {
            continue;
        }
        let infos = applause_dsp::make(id).params();
        let tries = if id.hears_another() { 60 } else { 4 };
        let moved = (0..tries).any(|_| {
            let sets: Vec<_> = infos.iter().map(|i| (i.id, i.min + roll() * (i.max - i.min))).collect();
            let play = |key: f32| {
                let mut p = applause_dsp::make(id);
                p.prepare(RATE, 480);
                sets.iter().for_each(|(id, v)| p.set_param(*id, *v));
                let (mut l, mut r) = (sine(220.0, 9_600), sine(330.0, 9_600));
                let aside: Vec<f32> = sine(150.0, 480).iter().map(|x| x * key).collect();
                for (l, r) in l.chunks_mut(480).zip(r.chunks_mut(480)) {
                    p.set_sidechain(&aside);
                    p.process(l, r, &[]);
                }
                (l, r)
            };
            // One that plays by chance says nothing by being different.
            let quiet = play(0.0);
            quiet == play(0.0) && quiet != play(1.0)
        });
        let notes = applause_dsp::make(id).hears_notes();
        assert!(moved == id.hears_another() || (notes && id.hears_another()), "{id:?}");
    }
}
