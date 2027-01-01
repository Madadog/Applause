//! **A keyboard that bends every note by itself**, from what it sends to what is heard and
//! what is written down.

use applause_session_shared as _;

use applause_midi::mpe::Reader;
use applause_model::ids::{ProcessorId, TrackId};
use applause_model::note::Note;
use applause_model::plugin::{PluginCommand, PluginRef, PluginSlot};
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::{Command, TransientCommand};
use applause_plugin::BuiltinId;
use applause_session::{Config, RawMidi, Session};
use applause_time::MusicalTime;

const KEYS: TrackId = TrackId(1);
const BLOCK: usize = 256;

struct Rig {
    s: Session,
    reader: Reader,
    heard: Vec<f32>,
}

impl Rig {
    fn new() -> Self {
        let mut s = Session::new(Config::default());
        s.edit_all([
            Command::from(TrackCommand::Add {
                id: KEYS,
                kind: TrackKind::Midi,
                name: "Keys".into(),
            }),
            PluginCommand::Insert {
                track: KEYS,
                slot: PluginSlot::Instrument,
                id: ProcessorId(1),
                plugin: PluginRef::Builtin(BuiltinId::PolySynth),
            }
            .into(),
            TrackCommand::SetArm { id: KEYS, arm: true }.into(),
        ]);
        let mut rig = Self { s, reader: Reader::default(), heard: Vec::new() };
        // What it says as it is plugged in: fifteen notes at once, a channel each.
        for data in [[0xB0, 101, 0], [0xB0, 100, 6], [0xB0, 6, 15]] {
            rig.say(data);
        }
        rig
    }

    fn say(&mut self, data: [u8; 3]) {
        let s = &mut self.s;
        self.reader.hear(RawMidi { frame: 0, data, len: 3 }, |raw| s.write_midi(raw));
    }

    fn run(&mut self, seconds: f64) {
        let (mut l, mut r) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
        for _ in 0..(seconds * 48_000.0 / BLOCK as f64).round() as usize {
            self.s.render(&mut l, &mut r);
            self.s.poll();
            self.heard.extend(&l);
        }
    }

    /// Bend what is on `channel` by so many semitones.
    fn bend(&mut self, channel: u8, semitones: f64) {
        let v = (8192.0 + semitones / 48.0 * 8192.0).round() as u16;
        self.say([0xE0 | channel, v as u8 & 0x7f, (v >> 7) as u8]);
    }
}

/// How strongly `x` has `hz` in it.
fn has(x: &[f32], hz: f64) -> f64 {
    let (mut re, mut im) = (0.0, 0.0);
    let n = x.len().max(1) as f64;
    for (i, x) in x.iter().enumerate() {
        let i = i as f64;
        let window = (std::f64::consts::PI * i / n).sin().powi(2);
        let at = std::f64::consts::TAU * hz * i / 48_000.0;
        (re, im) = (re + f64::from(*x) * window * at.cos(), im + f64::from(*x) * window * at.sin());
    }
    re.hypot(im) / n
}

fn hz(pitch: f64) -> f64 {
    440.0 * 2f64.powf((pitch - 69.0) / 12.0)
}

#[test]
fn a_finger_bends_its_own_note_and_no_other() {
    let mut rig = Rig::new();
    rig.say([0x91, 60, 100]);
    rig.say([0x92, 67, 100]);
    rig.run(0.2);
    rig.bend(2, 1.0);
    rig.run(0.2);
    rig.heard.clear();
    rig.run(0.4);
    let [low, was, now] = [60.0, 67.0, 68.0].map(|p| has(&rig.heard, hz(p)));
    assert!(low > was * 20.0 && now > was * 20.0, "{low} {was} {now}");
}

#[test]
fn what_the_fingers_did_is_written_on_their_notes() {
    let mut rig = Rig::new();
    rig.s.transport(TransientCommand::SetRecording { recording: true });
    rig.run(0.05);
    rig.s.transport(TransientCommand::Play);
    rig.run(0.5);
    rig.say([0xB1, 74, 30]);
    rig.say([0x91, 60, 100]);
    rig.say([0x92, 67, 100]);
    rig.run(0.5);
    // Two semitones up in half a second, a hundred messages; the other leans on its key.
    for k in 1..=90 {
        rig.bend(1, f64::from(k) / 45.0);
        rig.say([0xD2, k, 0]);
        rig.run(0.00534);
    }
    rig.say([0xB1, 74, 127]);
    rig.run(0.25);
    rig.say([0x81, 60, 0]);
    rig.say([0x82, 67, 0]);
    rig.run(0.25);
    rig.s.finish_recording();
    rig.s.poll();

    let track = rig.s.document().track(KEYS).unwrap();
    assert!(track.lanes.is_empty(), "nothing of it is the whole track's");
    let notes: Vec<Note> = track.clips[0].notes.iter().cloned().collect();
    let by = |pitch| notes.iter().find(|n| n.pitch == pitch).expect("it was played");
    let (bent, leant) = (by(60), by(67));
    assert!(notes.len() == 2 && bent.expression.channel == 0);

    let line = &bent.expression.pitch;
    assert!((3..12).contains(&line.len()), "{line:?}");
    assert_eq!(line[0].value, 0.0);
    assert!((line.last().unwrap().value - 2.0).abs() < 0.01);
    // It was at one semitone three quarters of a second in, a beat and a half.
    let at = MusicalTime(MusicalTime::BEAT.0 * 3 / 2);
    let k = line.iter().position(|p| p.at > at).expect("it goes on");
    let (a, b) = (line[k - 1], line[k]);
    let on = a.value + (b.value - a.value) * (at - a.at).0 as f32 / (b.at - a.at).0 as f32;
    assert!((on - 1.0).abs() < 0.12, "{on}: {line:?}");
    assert!((bent.expression.modulation.last().unwrap().value - 1.0).abs() < 0.01);
    assert!(bent.expression.pressure.is_empty());
    assert!(leant.expression.pitch.is_empty() && leant.expression.pressure.len() > 20);
}
