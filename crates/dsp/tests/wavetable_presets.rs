//! **Every sound that comes with the wavetable synthesiser, played and
//! measured**: as loud as the next, at the pitch it says, never over the top,
//! and never stuck or silent.
//!
//! `print_the_levels` says what each one's volume should be for that, and
//! `record_them_all` plays a phrase of each into a WAV file, to listen to.

use applause_dsp_shared as _;

use applause_dsp::shelf::Preset;
use applause_dsp::wavetable::params::{self, Module};
use applause_dsp::wavetable::{board, presets, source, WavetableSynth, FAMILIES};
use applause_dsp::LoudnessMeter;
use applause_plugin::{NoteEvent, Plugin, SongPosition};

const RATE: f32 = 48_000.0;
const BLOCK: usize = 256;

/// The synth, a song going by at 120, and everything it has said.
struct Player {
    synth: WavetableSynth,
    l: Vec<f32>,
    r: Vec<f32>,
}

impl Player {
    fn new(preset: &Preset) -> Self {
        let mut synth = WavetableSynth::new();
        for &(id, v) in &preset.sets {
            synth.set_param(id, v);
        }
        synth.prepare(RATE, BLOCK);
        if preset.state.is_some() {
            let desk = synth.takes_state().unwrap();
            desk.put_state(preset.state.as_deref());
        }
        let (l, r) = Default::default();
        Self { synth, l, r }
    }

    fn strike(&mut self, pitch: u8, velocity: f32) {
        let on = NoteEvent::On {
            frame: 0,
            pitch,
            velocity,
            channel: 0,
        };
        self.block(&[on]);
    }

    fn block(&mut self, events: &[NoteEvent]) {
        let at = self.l.len();
        self.synth.set_song(&[SongPosition {
            frame: 0,
            playing: true,
            recording: false,
            sample: at as i64,
            beat: at as f64 / f64::from(RATE) * 2.0,
            tempo: 120.0,
            meter: (4, 4),
            bar: 0,
            bar_start: 0.0,
            looping: None,
        }]);
        self.l.resize(at + BLOCK, 0.0);
        self.r.resize(at + BLOCK, 0.0);
        let (l, r) = (&mut self.l[at..], &mut self.r[at..]);
        self.synth.process(l, r, events);
    }

    fn run(&mut self, seconds: f32) {
        for _ in 0..(seconds * RATE / BLOCK as f32) as usize {
            self.block(&[]);
        }
    }

    fn peak(&self) -> f32 {
        let all = self.l.iter().chain(&self.r);
        all.fold(0.0, |m, x| m.max(x.abs()))
    }

    /// The loudest 400 ms there is in it.
    fn loudest(&self) -> f32 {
        let mut meter = LoudnessMeter::new();
        meter.prepare(RATE);
        let mut most = f32::MIN;
        for (k, (l, r)) in self.l.iter().zip(&self.r).enumerate() {
            meter.push(*l, *r);
            if k % 4_800 == 4_799 {
                most = most.max(meter.lufs());
            }
        }
        most
    }
}

const EFFECTS: &str = "Effects";
const GROWLS: &str = "Growls and voices";

fn is_drum(preset: &Preset) -> bool {
    ["Static Kick", "Paper Snare"].contains(&preset.name)
}

/// Whether it is for one note at a time.
fn alone(preset: &Preset) -> bool {
    let mono = |s: &(u32, f32)| s.0 == params::PLAY && s.1 > 0.0;
    preset.sets.iter().any(mono) || [EFFECTS, GROWLS, "Basses", "Leads"].contains(&preset.family)
}

fn chord(preset: &Preset) -> [u8; 4] {
    match preset.family {
        "Basses" | GROWLS => [36, 43, 48, 52],
        "Bells" | "Plucks" | "Leads" | "For arpeggios" => [60, 64, 67, 72],
        _ => [48, 55, 60, 64],
    }
}

/// What is struck at once to see that it is not over the top: nobody plays four
/// kicks.
fn most(preset: &Preset) -> Vec<u8> {
    let few = if is_drum(preset) { 2 } else { 4 };
    chord(preset)[..few].to_vec()
}

/// How loud a sound is to be, played as it is meant to be: what the other
/// instruments' are held to.
const CHORD: f32 = -17.0;
const NOTE: f32 = -20.0;

/// A drum is over before the meter has got to it, and is held to its peak where
/// that comes first: in dB, of one note.
const DRUM_PEAK: f32 = -7.0;

/// How many dB louder it is than it should be.
fn over(preset: &Preset) -> f32 {
    let (loudness, peak) = loudness(preset);
    let target = if alone(preset) { NOTE } else { CHORD };
    match is_drum(preset) {
        true => (loudness - target).max(peak - DRUM_PEAK),
        false => loudness - target,
    }
}

fn loudness(preset: &Preset) -> (f32, f32) {
    let mut p = Player::new(preset);
    let notes = chord(preset);
    let notes = if alone(preset) { &notes[..1] } else { &notes };
    for n in notes {
        p.strike(*n, 0.8);
    }
    p.run(2.0);
    (p.loudest(), 20.0 * p.peak().log10())
}

#[test]
fn every_sound_is_as_loud_as_the_next() {
    for preset in presets() {
        let over = over(preset);
        assert!(over.abs() < 1.0, "{} by {over:.1} dB", preset.name);
    }
}

#[test]
fn a_chord_of_any_is_not_over_the_top_and_dies_away() {
    let mut wrong = Vec::new();
    for preset in presets() {
        let name = preset.name;
        let mut p = Player::new(preset);
        for n in most(preset) {
            p.strike(n, 1.0);
        }
        p.run(4.0);
        let peak = p.peak();
        if !(0.05..0.99).contains(&peak) {
            wrong.push(format!("{name} is {peak} high"));
        }
        // Held, it is there for a while; let go, it goes.
        let early = p.l[..24_000].iter().fold(0.0f32, |m, x| m.max(x.abs()));
        if early < 0.02 {
            wrong.push(format!("{name} is a long time coming: {early}"));
        }
        for pitch in most(preset) {
            p.block(&[NoteEvent::Off { frame: 0, pitch, channel: 0 }]);
        }
        p.run(6.0);
        let left = |p: &Player| {
            let tail = &p.l[p.l.len() - 4_800..];
            tail.iter().fold(0.0f32, |m, x| m.max(x.abs()))
        };
        if left(&p) > 3e-3 {
            wrong.push(format!("{name} rings on: {:e}", left(&p)));
        }
        // An echo gets softer for ever, and is to be let go of all the same.
        let mut more = 0;
        while left(&p) > 0.0 && more < 20 {
            p.run(1.0);
            more += 1;
        }
        if left(&p) > 0.0 {
            wrong.push(format!("{name} does not stop: {:e}", left(&p)));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// How strong each frequency from `from` to `to` is, a step at a time.
fn look(x: &[f32], from: f64, to: f64, step: f64) -> Vec<(f64, f64)> {
    let n = x.len() as f64;
    let mut out = Vec::new();
    let mut hz = from;
    while hz <= to {
        let turn = std::f64::consts::TAU * hz / f64::from(RATE);
        let (mut re, mut im) = (0.0, 0.0);
        for (k, x) in x.iter().enumerate() {
            let k = k as f64;
            let w = 0.5 - 0.5 * (std::f64::consts::TAU * k / n).cos();
            re += f64::from(*x) * w * (turn * k).cos();
            im += f64::from(*x) * w * (turn * k).sin();
        }
        out.push((hz, (re * re + im * im).sqrt() * 4.0 / n));
        hz += step;
    }
    out
}

/// Middle C, or the one two octaves under it for a bass, is what is heard: the
/// tone there, or an octave or two up, is within a few hundredths of a semitone,
/// and is not lost under the rest: it is no more than 25 dB under all of it
/// together, which is where it is in what has as much noise in it as note.
#[test]
fn a_sound_with_a_pitch_is_at_it() {
    let mut wrong = Vec::new();
    for preset in presets().iter().filter(|p| p.family != EFFECTS) {
        let low = chord(preset)[0] == 36;
        let pitch = if low { 48 } else { 60 };
        let hz = 440.0 * 2f64.powf((f64::from(pitch) - 69.0) / 12.0);
        let mut p = Player::new(preset);
        p.strike(pitch, 0.8);
        p.run(1.6);
        // Both sides, since copies are on one or the other.
        let x: Vec<f32> = p.l.iter().zip(&p.r).map(|(l, r)| l + 0.98 * r).collect();
        let x = &x[4_800..72_000];
        // Some are an octave or two up, and in a mouth the first harmonic is
        // the faintest.
        let near = |times: f64| {
            let hz = hz * times;
            (hz, look(x, hz * 0.975, hz * 1.026, hz * 0.0005))
        };
        let strongest = |a: &(f64, Vec<(f64, f64)>)| a.1.iter().fold(0.0f64, |m, n| m.max(n.1));
        let all = [1.0, 2.0, 4.0].map(near);
        let best = all
            .into_iter()
            .max_by(|a, b| strongest(a).total_cmp(&strongest(b)));
        let (hz, near) = best.unwrap();
        // The middle of what is there, since copies and a vibrato are on both
        // sides of it.
        let all: f64 = near.iter().map(|n| n.1 * n.1).sum();
        let middle = near.iter().map(|n| n.0 * n.1 * n.1).sum::<f64>() / all;
        let cents = 1_200.0 * (middle / hz).log2();
        let most = near.iter().fold(0.0f64, |m, n| m.max(n.1));
        let whole = x.iter().map(|x| f64::from(x * x)).sum::<f64>() / x.len() as f64;
        let share = 20.0 * (most / (2.0 * whole).sqrt()).log10();
        println!(
            "{:20} {hz:6.1} Hz {cents:6.1} ct {share:6.1} dB",
            preset.name
        );
        if cents.abs() > 8.0 || share < -25.0 {
            wrong.push(preset.name);
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

#[test]
fn they_are_named_once_and_set_what_there_is() {
    let infos = params::all();
    let mut names: Vec<&str> = presets().iter().map(|p| p.name).collect();
    assert!(names.len() >= 60, "{}", names.len());
    for preset in presets() {
        assert_eq!(preset.sets[0].0, params::VOLUME, "{}", preset.name);
        for (k, (id, v)) in preset.sets.iter().enumerate() {
            let info = infos.iter().find(|p| p.id == *id).unwrap();
            let name = (preset.name, &info.name);
            assert!((info.min..=info.max).contains(v), "{name:?}: {v}");
            assert!(!info.stepped || *v == v.round(), "{name:?}: {v}");
            let before = &preset.sets[..k];
            assert!(before.iter().all(|s| s.0 != *id), "{name:?} twice");
        }
    }
    for family in FAMILIES {
        assert!(presets().iter().any(|p| p.family == family), "{family:?}");
    }
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), presets().len());
}

/// Between them they show what there is.
#[test]
fn every_kind_of_oscillator_is_in_some_and_so_is_what_can_be_drawn() {
    let all = presets();
    let is = |p: &Preset, id: u32, v: f32| p.sets.iter().any(|s| *s == (id, v));
    for m in Module::ALL.into_iter().skip(1) {
        let at = |n: usize| params::osc(n, params::knob::MODULE);
        let with = all.iter().filter(|p| (0..3).any(|n| is(p, at(n), m as u8 as f32)));
        assert!(with.count() >= 3, "{m:?}");
    }
    let sources = (0..params::SLOTS as u32).map(|n| board().source(n));
    let sources: Vec<u32> = sources.collect();
    let quick = |s: &(u32, f32)| sources.contains(&s.0) && s.1 >= source::OSC as f32;
    let pushed = |p: &&Preset| p.sets.iter().any(quick);
    assert!(all.iter().filter(pushed).count() >= 8);
    assert!(all.iter().filter(|p| p.state.is_some()).count() >= 6);
}

#[test]
#[ignore = "prints a table; run it after changing a sound"]
fn print_the_levels() {
    let rest = Preset {
        family: "Keys",
        ..Preset::default()
    };
    println!("as it starts: {:.1}", loudness(&rest).0);
    for preset in presets() {
        let (over, is) = (over(preset), loudness(preset));
        let volume = preset.sets[0].1 - over;
        let mut p = Player::new(preset);
        for n in most(preset) {
            p.strike(n, 1.0);
        }
        p.run(4.0);
        let peak = 20.0 * p.peak().log10() - over;
        println!(
            "level|{}|{volume:.1}|{:.1}|{:.1}|{peak:.1}",
            preset.name, is.0, is.1
        );
    }
}

/// Notes as pitch, when, and how long, in beats.
fn phrase(preset: &Preset) -> Vec<(u8, f32, f32)> {
    let line = |from: i32, long: f32, notes: &[(i32, f32)]| {
        let mut at = 0.0;
        let mut out = Vec::new();
        for (n, step) in notes {
            out.push(((from + n) as u8, at, step * long));
            at += step;
        }
        out
    };
    let chords = |long: f32| {
        let both = [[48u8, 60, 63, 67], [44, 60, 63, 68]]
            .into_iter()
            .enumerate();
        let each = |(k, c): (usize, [u8; 4])| c.map(|n| (n, k as f32 * 4.0, long));
        both.flat_map(each).collect::<Vec<_>>()
    };
    let low = chord(preset)[0] == 36;
    match preset.family {
        _ if low => line(
            36,
            0.85,
            &[
                (0, 1.0),
                (0, 0.5),
                (12, 0.5),
                (7, 1.0),
                (10, 0.5),
                (12, 0.5),
                (-2, 1.5),
                (0, 2.5),
            ],
        ),
        _ if is_drum(preset) => line(60, 0.9, &[(0, 1.0), (0, 1.0), (0, 0.5), (0, 0.5), (0, 1.0)]),
        EFFECTS | "Drones and textures" => vec![(48, 0.0, 8.0), (55, 0.0, 8.0)],
        "Leads" => line(
            60,
            1.02,
            &[
                (0, 1.0),
                (3, 0.5),
                (5, 0.5),
                (7, 1.5),
                (10, 0.5),
                (12, 1.0),
                (10, 0.5),
                (7, 2.5),
            ],
        ),
        "Bells" | "Plucks" | "For arpeggios" => line(
            60,
            0.9,
            &[
                (0, 0.5),
                (7, 0.5),
                (12, 0.5),
                (15, 0.5),
                (19, 0.5),
                (15, 0.5),
                (12, 0.5),
                (7, 0.5),
                (-4, 0.5),
                (3, 0.5),
                (8, 0.5),
                (15, 2.0),
            ],
        ),
        "Pads" => chords(3.9),
        _ => chords(3.0),
    }
}

fn play(preset: &Preset) -> Player {
    let mut p = Player::new(preset);
    let beat = RATE / 2.0 / BLOCK as f32;
    let notes = phrase(preset);
    let end = notes.iter().fold(0.0f32, |m, n| m.max(n.1 + n.2));
    for block in 0..((end + 2.0) * beat) as usize {
        let at = |beats: f32| (beats * beat).round() as usize == block;
        let mut events: Vec<NoteEvent> = Vec::new();
        for &(pitch, _, _) in notes.iter().filter(|n| at(n.1 + n.2)) {
            events.push(NoteEvent::Off { frame: 0, pitch, channel: 0 });
        }
        for &(pitch, _, _) in notes.iter().filter(|n| at(n.1)) {
            events.push(NoteEvent::On {
                frame: 0,
                pitch,
                velocity: 0.8,
                channel: 0,
            });
        }
        p.block(&events);
    }
    p
}

/// `WAVETABLE_WAVS=<folder> cargo test -p applause-dsp --test wavetable_presets -- --ignored record`
#[test]
#[ignore = "writes a file to listen to"]
fn record_them_all() {
    let Ok(to) = std::env::var("WAVETABLE_WAVS") else {
        return;
    };
    let mut index = String::from("The wavetable synthesiser's sounds, a phrase of each.\n");
    let mut pcm: Vec<u8> = Vec::new();
    for preset in presets() {
        let at = pcm.len() / 4 / RATE as usize;
        index += &format!(
            "{}:{:02}  {} ({})\n",
            at / 60,
            at % 60,
            preset.name,
            preset.family
        );
        let p = play(preset);
        for x in p.l.iter().zip(&p.r).flat_map(|(l, r)| [l, r]) {
            pcm.extend(((x.clamp(-1.0, 1.0) * 32_767.0) as i16).to_le_bytes());
        }
    }
    let mut wav: Vec<u8> = Vec::new();
    wav.extend(b"RIFF");
    wav.extend((36 + pcm.len() as u32).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend([1u8, 0, 2, 0]);
    wav.extend((RATE as u32).to_le_bytes());
    wav.extend((RATE as u32 * 4).to_le_bytes());
    wav.extend([4u8, 0, 16, 0]);
    wav.extend(b"data");
    wav.extend((pcm.len() as u32).to_le_bytes());
    wav.extend(pcm);
    std::fs::write(format!("{to}/wavetable-tour.wav"), wav).unwrap();
    std::fs::write(format!("{to}/wavetable-tour.txt"), index).unwrap();
}
