//! **Every sound that comes with the synth, played and measured**: as loud as
//! the next, never over the top, and never stuck or silent.
//!
//! `print_the_levels` says what each one's level should be for that, and
//! `record_them_all` plays a phrase of each into a WAV file a family, to listen
//! to.

use applause_dsp_shared as _;

use applause_dsp::synth::param;
use applause_dsp::synth::presets::{all, Family, Preset};
use applause_dsp::{LoudnessMeter, PolySynth};
use applause_plugin::{NoteEvent, Plugin, SongPosition};

const SR: f32 = 48_000.0;
const BLOCK: usize = 256;

/// The synth, a song going by at 120, and everything it has said.
struct Player {
    synth: PolySynth,
    l: Vec<f32>,
    r: Vec<f32>,
}

impl Player {
    fn new(preset: &Preset) -> Self {
        let mut synth = PolySynth::new();
        for &(id, v) in &preset.sets {
            synth.set_param(id, v);
        }
        synth.prepare(SR, BLOCK);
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

    fn let_go(&mut self, pitch: u8) {
        self.block(&[NoteEvent::Off { frame: 0, pitch, channel: 0 }]);
    }

    fn block(&mut self, events: &[NoteEvent]) {
        let at = self.l.len();
        self.synth.set_song(&[SongPosition {
            frame: 0,
            playing: true,
            recording: false,
            sample: at as i64,
            beat: at as f64 / f64::from(SR) * 2.0,
            tempo: 120.0,
            meter: (4, 4),
            bar: 0,
            bar_start: 0.0,
            looping: None,
        }]);
        self.l.resize(at + BLOCK, 0.0);
        self.r.resize(at + BLOCK, 0.0);
        self.synth
            .process(&mut self.l[at..], &mut self.r[at..], events);
    }

    fn run(&mut self, seconds: f32) {
        for _ in 0..(seconds * SR / BLOCK as f32) as usize {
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
        meter.prepare(SR);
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

/// Whether it is for one key at a time.
fn alone(preset: &Preset) -> bool {
    let mono = |s: &(u32, f32)| s.0 == param::PLAY && (s.1 == 1.0 || s.1 == 2.0);
    let mono = preset.sets.iter().any(mono);
    mono || matches!(preset.family, Family::Bass | Family::Lead)
}

fn chord(family: Family) -> [u8; 4] {
    match family {
        Family::Bass => [36, 43, 48, 52],
        Family::Lead | Family::Bell | Family::Pluck => [60, 64, 67, 72],
        _ => [48, 55, 60, 64],
    }
}

/// How loud a sound is to be, played as it is meant to be: a chord of the one
/// the synth starts with, or near to that for a note by itself and for an
/// effect, which is not to be over the music.
const CHORD: f32 = -17.0;
const NOTE: f32 = -20.0;

fn loudness(preset: &Preset) -> f32 {
    let mut p = Player::new(preset);
    let notes = chord(preset.family);
    let notes = if alone(preset) { &notes[..1] } else { &notes };
    for n in notes {
        p.strike(*n, 0.8);
    }
    p.run(2.0);
    p.loudest()
}

fn target(preset: &Preset) -> f32 {
    // An arpeggio is a note at a time, however many keys are down.
    if alone(preset) || matches!(preset.family, Family::Effect | Family::Arp) {
        NOTE
    } else {
        CHORD
    }
}

#[test]
fn every_sound_is_as_loud_as_the_next() {
    for preset in all() {
        let (is, to_be) = (loudness(preset), target(preset));
        assert!(
            (is - to_be).abs() < 1.0,
            "{}: {is:.1}, and not {to_be}",
            preset.name
        );
    }
}

#[test]
fn a_chord_of_any_is_not_over_the_top_and_dies_away() {
    for preset in all() {
        let name = preset.name;
        let mut p = Player::new(preset);
        for n in chord(preset.family) {
            p.strike(n, 1.0);
        }
        p.run(5.0);
        let peak = p.peak();
        assert!((0.05..0.99).contains(&peak), "{name}: {peak}");
        // Held, it is there for a while; let go, it goes.
        let early = p.l[..24_000].iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(early > 0.02, "{name} is a long time coming: {early}");
        for n in chord(preset.family) {
            p.let_go(n);
        }
        p.run(6.0);
        let tail = &p.l[p.l.len() - 4_800..];
        assert!(tail.iter().all(|x| *x == 0.0), "{name} does not stop");
    }
}

#[test]
fn they_are_named_once_and_set_what_there_is() {
    let infos = PolySynth::new().params();
    let mut names: Vec<&str> = all().iter().map(|p| p.name).collect();
    assert!(names.len() >= 40, "{}", names.len());
    for preset in all() {
        for (k, (id, v)) in preset.sets.iter().enumerate() {
            let info = infos.iter().find(|p| p.id == *id).unwrap();
            let name = (preset.name, &info.name);
            assert!((info.min..=info.max).contains(v), "{name:?}: {v}");
            assert!(!info.stepped || *v == v.round(), "{name:?}: {v}");
            assert!(
                preset.sets[..k].iter().all(|s| s.0 != *id),
                "{name:?} twice"
            );
        }
    }
    for family in Family::ALL {
        assert!(all().iter().any(|p| p.family == family), "{family:?}");
    }
    names.sort();
    names.dedup();
    assert_eq!(names.len(), all().len());
}

#[test]
#[ignore = "prints a table; run it after changing a sound"]
fn print_the_levels() {
    let mut plain = all()[0].clone();
    plain.sets.clear();
    plain.family = Family::Keys;
    println!("as it starts: {:.1}", loudness(&plain));
    for preset in all() {
        let is = loudness(preset);
        let level = preset.sets[0].1 * 10f32.powf((target(preset) - is) / 20.0);
        println!("level|{}|{level:.3}|{is:.1}", preset.name);
    }
}

/// A phrase for each family: notes as pitch, when, and how long, in beats.
fn phrase(family: Family) -> Vec<(u8, f32, f32)> {
    let chords = |low: [[u8; 4]; 2], long: f32| {
        let each = low.into_iter().enumerate();
        each.flat_map(|(k, c)| c.map(|n| (n, k as f32 * 4.0, long)))
            .collect()
    };
    let line = |notes: &[(i32, f32)], from: i32, long: f32| {
        let mut at = 0.0;
        let mut out = Vec::new();
        for (n, step) in notes {
            if *n > -90 {
                out.push(((from + n) as u8, at, step * long));
            }
            at += step;
        }
        out
    };
    match family {
        Family::Bass => line(
            &[
                (0, 1.0),
                (0, 0.5),
                (12, 0.5),
                (7, 1.0),
                (10, 0.5),
                (12, 0.5),
                (-2, 1.0),
                (-2, 0.5),
                (10, 0.5),
                (5, 1.0),
                (0, 1.0),
            ],
            36,
            0.8,
        ),
        Family::Lead => line(
            &[
                (0, 1.0),
                (3, 0.5),
                (5, 0.5),
                (7, 1.5),
                (10, 0.5),
                (12, 1.0),
                (10, 0.5),
                (7, 0.5),
                (5, 2.0),
            ],
            60,
            1.02,
        ),
        Family::Pluck | Family::Bell => line(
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
                (12, 0.5),
                (15, 2.0),
            ],
            60,
            0.9,
        ),
        Family::Keys => chords([[48, 60, 63, 67], [44, 60, 63, 68]], 3.0),
        Family::Brass => chords([[53, 60, 65, 69], [51, 58, 63, 67]], 2.0),
        Family::Pad | Family::Strings => chords([[48, 60, 63, 67], [44, 60, 63, 68]], 3.9),
        Family::Arp => chords([[48, 55, 60, 63], [44, 51, 56, 60]], 3.9),
        Family::Effect => vec![(60, 0.0, 6.0)],
    }
}

fn play(preset: &Preset) -> Player {
    let mut p = Player::new(preset);
    let beat = SR / 2.0 / BLOCK as f32;
    let notes = phrase(preset.family);
    let end = notes.iter().fold(0.0f32, |m, n| m.max(n.1 + n.2));
    for block in 0..((end + 3.0) * beat) as usize {
        let at = |beats: f32| (beats * beat).round() as usize == block;
        let mut events: Vec<NoteEvent> = Vec::new();
        for &(pitch, from, long) in &notes {
            if at(from + long) {
                events.push(NoteEvent::Off { frame: 0, pitch, channel: 0 });
            }
        }
        for &(pitch, from, _) in &notes {
            if at(from) {
                events.push(NoteEvent::On {
                    frame: 0,
                    pitch,
                    velocity: 0.8,
                    channel: 0,
                });
            }
        }
        p.block(&events);
    }
    p
}

/// `POLY_WAVS=<folder> cargo test -p applause-dsp --test synth_presets -- --ignored record`
#[test]
#[ignore = "writes files to listen to"]
fn record_them_all() {
    let Ok(to) = std::env::var("POLY_WAVS") else {
        return;
    };
    let mut index = String::from("The synth's sounds, a phrase of each, a file a family.\n");
    for (n, family) in Family::ALL.into_iter().enumerate() {
        let file = format!("{:02}-{}.wav", n + 1, family.name().to_lowercase());
        index += &format!("\n{file}\n");
        let mut pcm: Vec<u8> = Vec::new();
        for preset in all().iter().filter(|p| p.family == family) {
            let at = pcm.len() as f32 / 4.0 / SR;
            let (minutes, seconds) = (at as u32 / 60, at as u32 % 60);
            index += &format!("  {minutes}:{seconds:02}  {}\n", preset.name);
            let p = play(preset);
            for (l, r) in p.l.iter().zip(&p.r) {
                for x in [l, r] {
                    let v = (x.clamp(-1.0, 1.0) * 32_767.0) as i16;
                    pcm.extend(v.to_le_bytes());
                }
            }
        }
        let mut wav: Vec<u8> = Vec::new();
        wav.extend(b"RIFF");
        wav.extend((36 + pcm.len() as u32).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16u32.to_le_bytes());
        wav.extend([1u8, 0, 2, 0]);
        wav.extend((SR as u32).to_le_bytes());
        wav.extend((SR as u32 * 4).to_le_bytes());
        wav.extend([4u8, 0, 16, 0]);
        wav.extend(b"data");
        wav.extend((pcm.len() as u32).to_le_bytes());
        wav.extend(pcm);
        std::fs::write(format!("{to}/{file}"), wav).unwrap();
    }
    std::fs::write(format!("{to}/index.txt"), index).unwrap();
}
