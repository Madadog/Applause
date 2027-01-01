//! **Instruments outside the machine**: what is on the track comes out of the port.

use applause_session_shared as _;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use applause_model::clip::ClipCommand;
use applause_model::ids::{ClipId, NoteId, ProcessorId, TrackId};
use applause_model::note::NoteCommand;
use applause_model::plugin::{BuiltinId, Patch, PluginCommand, PluginRef, PluginSlot};
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::TransientCommand;
use applause_session::outside::{Out, Ports};
use applause_session::{Config, Session};
use applause_time::MusicalTime;

const TRACK: TrackId = TrackId(1);
const BEAT: MusicalTime = MusicalTime::BEAT;

/// What came out, of which port.
#[derive(Clone, Default)]
struct Rack {
    there: Arc<Mutex<Vec<String>>>,
    heard: Arc<Mutex<Vec<(String, Vec<u8>)>>>,
}

struct Plug(String, Rack);

impl Out for Plug {
    fn send(&mut self, message: &[u8]) {
        self.1.heard.lock().unwrap().push((self.0.clone(), message.to_vec()));
    }
}

impl Ports for Rack {
    fn list(&self) -> Vec<String> {
        self.there.lock().unwrap().clone()
    }

    fn open(&self, name: &str) -> Option<Box<dyn Out>> {
        Some(Box::new(Plug(name.into(), self.clone())))
    }
}

impl Rack {
    /// What has come out of `port` once it satisfies `enough`.
    fn until(&self, port: &str, enough: impl Fn(&[Vec<u8>]) -> bool) -> Vec<Vec<u8>> {
        let end = Instant::now() + Duration::from_secs(5);
        loop {
            let heard = self.heard.lock().unwrap();
            let of: Vec<_> = heard.iter().filter(|h| h.0 == port).map(|h| h.1.clone()).collect();
            drop(heard);
            if enough(&of) || Instant::now() > end {
                assert!(enough(&of), "{port}: {of:?}");
                return of;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn clear(&self) {
        self.heard.lock().unwrap().clear();
    }
}

/// A note of two beats on a synth plugged into `port`.
fn studio(port: &str) -> (Session, Rack) {
    let mut s = Session::new(Config::default());
    let rack = Rack::default();
    *rack.there.lock().unwrap() = vec!["Synth 28:0".into(), "Drums 30:0".into()];
    s.pretend_midi_outs(Box::new(rack.clone()));
    s.edit(TrackCommand::Add { id: TRACK, kind: TrackKind::Midi, name: "Synth".into() });
    let (track, slot, clip) = (TRACK, PluginSlot::Instrument, ClipId(7));
    let plugin = PluginRef::Builtin(BuiltinId::External);
    s.edit(PluginCommand::Insert { track, slot, id: ProcessorId(50), plugin });
    plug(&mut s, port);
    s.edit(ClipCommand::AddMidi { track, clip, start: MusicalTime::ZERO, len: BEAT * 4 });
    let (note, start, len) = (NoteId(1), MusicalTime::ZERO, BEAT * 2);
    s.edit(NoteCommand::Add { track, clip, note, pitch: 60, start, len, velocity: 1.0 });
    (s, rack)
}

fn plug(s: &mut Session, port: &str) {
    let patch = Patch { state: Some(port.as_bytes().into()), ..Patch::default() };
    s.edit(PluginCommand::SetPatch { track: TRACK, slot: PluginSlot::Instrument, patch });
}

fn play(s: &mut Session, on: bool) {
    s.transport(if on { TransientCommand::Play } else { TransientCommand::Stop });
}

fn run(s: &mut Session, seconds: f32) {
    let (mut l, mut r) = ([0.0; 480], [0.0; 480]);
    for _ in 0..(seconds * 100.0) as usize {
        s.render(&mut l, &mut r);
        assert!(l.iter().chain(&r).all(|x| *x == 0.0), "it makes no sound here");
    }
}

const ON: [u8; 3] = [0x90, 60, 127];
const OFF: [u8; 3] = [0x80, 60, 64];

#[test]
fn a_note_comes_out_of_the_port_and_ends() {
    // By the name it had before the machine was restarted.
    let (mut s, rack) = studio("Synth 20:0");
    assert!(s.midi_out_is_open("Synth 20:0"));
    play(&mut s, true);
    run(&mut s, 1.5);
    let heard = rack.until("Synth 28:0", |h| h.len() >= 2);
    assert_eq!(heard, [ON, OFF]);
}

#[test]
fn what_is_down_is_let_go_of_whatever_happens() {
    type Happens = fn(&mut Session);
    let things: [(&str, Happens); 6] = [
        ("stopped", |s| play(s, false)),
        ("muted", |s| _ = s.edit(TrackCommand::SetMute { id: TRACK, mute: true })),
        ("plugged in elsewhere", |s| plug(s, "Drums 30:0")),
        ("taken off", |s| _ = s.edit(TrackCommand::Remove { id: TRACK })),
        ("bounced", |s| _ = s.bounce(MusicalTime::ZERO, BEAT * 4)),
        ("panic", |s| s.panic()),
    ];
    for (what, happens) in things {
        let (mut s, rack) = studio("Synth 28:0");
        play(&mut s, true);
        run(&mut s, 0.5);
        rack.until("Synth 28:0", |h| h == [ON]);
        happens(&mut s);
        run(&mut s, 0.1);
        let heard = rack.until("Synth 28:0", |h| h.iter().any(|m| *m == OFF));
        assert_eq!(heard.iter().filter(|m| **m == ON).count(), 1, "{what}: {heard:?}");
    }
    // The project closed, too.
    let (mut s, rack) = studio("Synth 28:0");
    play(&mut s, true);
    run(&mut s, 0.5);
    rack.until("Synth 28:0", |h| h == [ON]);
    drop(s);
    rack.until("Synth 28:0", |h| h == [ON, OFF]);
}

#[test]
fn one_plugged_in_later_is_found_and_told_its_sound() {
    let (mut s, rack) = studio("Synth 28:0");
    run(&mut s, 0.1);
    *rack.there.lock().unwrap() = Vec::new();
    std::thread::sleep(Duration::from_millis(2100));
    s.poll();
    assert!(!s.midi_out_is_open("Synth 28:0"));
    let (track, slot) = (TRACK, PluginSlot::Instrument);
    s.edit(PluginCommand::SetParam { track, slot, param: 2, value: 5.0 });
    run(&mut s, 0.1);
    std::thread::sleep(Duration::from_millis(20));
    rack.clear();
    *rack.there.lock().unwrap() = vec!["Synth 31:0".into()];
    std::thread::sleep(Duration::from_millis(2100));
    s.poll();
    assert!(s.midi_out_is_open("Synth 28:0"));
    rack.until("Synth 31:0", |h| h == [[0xC0, 4]]);
}

#[test]
fn a_drum_machine_is_sent_the_clock_and_no_notes() {
    let (mut s, rack) = studio("Synth 28:0");
    s.set_midi_clocks(vec!["Drums 30:0".into()]);
    play(&mut s, true);
    run(&mut s, 1.0);
    play(&mut s, false);
    run(&mut s, 0.01);
    let heard = rack.until("Drums 30:0", |h| h.iter().any(|m| *m == [0xFC]));
    let from = heard.iter().position(|m| *m == [0xFA]).expect("it starts");
    let ticks = heard[from..].iter().take_while(|m| **m != [0xFC]).filter(|m| **m == [0xF8]);
    assert_eq!(ticks.count(), 48, "a second at 120");
    assert!(heard.iter().all(|m| m[0] >= 0xF8));
}
