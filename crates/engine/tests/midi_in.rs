//! **Live MIDI** — a hardware port's notes reaching an instrument.
//!
//! The thing this makes possible is playing: press a key, hear the synth, with
//! the transport stopped. Everything here is about *who* hears it and *when*,
//! because those are the two decisions and both of them are silent when wrong —
//! a note delivered to the wrong track sounds like the wrong instrument, and a
//! note delivered during a bounce lands in the render nobody was watching.

use applause_engine_shared as _;

use std::sync::{Arc, Mutex};

use applause_engine::*;
use applause_midi::RawMidi;
use rtrb::{Producer, RingBuffer};

/// An instrument that keeps every event it was handed, so "who heard what" is
/// readable from the test rather than inferred from a level.
struct Ears {
    heard: Arc<Mutex<Vec<NoteEvent>>>,
}

impl Plugin for Ears {
    fn kind(&self) -> PluginKind {
        PluginKind::Instrument
    }
    fn name(&self) -> &str {
        "ears"
    }
    fn prepare(&mut self, _sr: f32, _block: usize) {}
    fn process(&mut self, l: &mut [f32], r: &mut [f32], notes: &[NoteEvent]) {
        self.heard.lock().unwrap().extend_from_slice(notes);
        l.fill(0.0);
        r.fill(0.0);
    }
}

fn note_on(pitch: u8) -> RawMidi {
    RawMidi {
        frame: 0,
        data: [0x90, pitch, 100],
        len: 3,
    }
}

/// Two nodes, each with an instrument. Node 1 is armed; node 2 is not.
fn two_tracks(armed: bool) -> Arc<Program> {
    let mut one = NodeSpec::new(NodeId(1)).chain([ProcId(1)]);
    if armed {
        one = one.capture(CaptureSpec::armed([0]));
    }
    ProgramBuilder::new(1)
        .proc(ProcSpec::new(ProcId(1)))
        .proc(ProcSpec::new(ProcId(2)))
        .node(one)
        .node(NodeSpec::new(NodeId(2)).chain([ProcId(2)]))
        .master(MasterPlan {
            pan_law: PanLaw::ZeroDb,
            ..MasterPlan::default()
        })
        .build()
        .unwrap()
}

struct Rig {
    engine: Engine,
    _worker: DisposalWorker,
    tx: Producer<RawMidi>,
    /// What each node's instrument heard, indexed by `ProcId - 1`.
    heard: Vec<Arc<Mutex<Vec<NoteEvent>>>>,
}

impl Rig {
    fn new(armed: bool) -> Self {
        let cfg = Config::default();
        let (mut engine, mut handle, worker) = Engine::new(cfg);
        let program = two_tracks(armed);
        let heard: Vec<Arc<Mutex<Vec<NoteEvent>>>> =
            (0..2).map(|_| Arc::new(Mutex::new(Vec::new()))).collect();
        let ears = heard.clone();
        let cells = Cells::for_program(
            &program,
            &cfg,
            |_| false,
            move |p: ProcId| {
                Some(Box::new(Ears {
                    heard: Arc::clone(&ears[p.0 as usize - 1]),
                }) as Box<dyn Plugin>)
            },
        );
        handle
            .publish(ProgramUpdate { program, cells })
            .ok()
            .expect("ring has room");
        let (tx, rx) = RingBuffer::<RawMidi>::new(64);
        engine.set_midi_input(Some(rx));
        Self {
            engine,
            _worker: worker,
            tx,
            heard,
        }
    }

    fn play(&mut self, blocks: usize) {
        let (mut l, mut r) = ([0.0f32; 64], [0.0f32; 64]);
        for _ in 0..blocks {
            self.engine.render(&mut l, &mut r);
        }
    }

    fn heard_by(&self, node: usize) -> Vec<NoteEvent> {
        self.heard[node - 1].lock().unwrap().clone()
    }
}

#[test]
fn a_key_pressed_with_the_transport_stopped_reaches_the_armed_track() {
    // The whole feature in one assertion. Note the transport is *not* rolling:
    // playing an instrument with the tape stopped is most of what a MIDI
    // keyboard is for, and gating live input on `playing` — which is what the
    // timeline's events are gated on, one line away — would be the obvious bug.
    let mut rig = Rig::new(true);
    rig.tx.push(note_on(60)).unwrap();
    rig.play(1);

    assert_eq!(
        rig.heard_by(1),
        vec![NoteEvent::On {
            frame: 0,
            pitch: 60,
            velocity: 100.0 / 127.0,
            channel: 0,
        }],
        "the armed track heard nothing"
    );
    assert!(
        rig.heard_by(2).is_empty(),
        "an unarmed track was fed live MIDI"
    );
    assert_eq!(rig.engine.stats().midi_in, 1);
}

#[test]
fn a_key_is_heard_on_the_channel_it_was_played_on() {
    let mut rig = Rig::new(true);
    let midi = |data| RawMidi { frame: 0, data, len: 3 };
    rig.tx.push(midi([0x92, 60, 127])).unwrap();
    rig.tx.push(midi([0x99, 60, 127])).unwrap();
    rig.tx.push(midi([0x82, 60, 0])).unwrap();
    rig.play(1);
    let (frame, pitch, velocity) = (0, 60, 1.0);
    let on = |channel| NoteEvent::On { frame, pitch, velocity, channel };
    let off = NoteEvent::Off { frame, pitch, channel: 2 };
    assert_eq!(rig.heard_by(1), [on(2), on(9), off]);
}

#[test]
fn nothing_is_armed_so_nothing_is_played() {
    // Arming *is* the routing. A build that fed every track would sound like
    // every instrument at once, which is a fault users describe as "it played
    // the wrong sound".
    let mut rig = Rig::new(false);
    rig.tx.push(note_on(60)).unwrap();
    rig.play(1);

    assert!(rig.heard_by(1).is_empty());
    assert!(rig.heard_by(2).is_empty());
    // Decoded, though — the counter is what tells a user their keyboard is
    // sending and their track is not armed, which is a different fix from
    // "the port is not open".
    assert_eq!(
        rig.engine.stats().midi_in,
        1,
        "the message was never decoded"
    );
}

#[test]
fn a_bounce_does_not_record_what_was_touched_while_it_ran() {
    // The same rule the input capture states: offline renders the project, not
    // the room. A bounce that included live MIDI would be irreproducible — the
    // second render of the same project would differ, and the difference would
    // be whatever was leaning on the keyboard.
    let mut rig = Rig::new(true);
    rig.tx.push(note_on(60)).unwrap();
    let (mut l, mut r) = (Vec::new(), Vec::new());
    rig.engine.render_offline(0, 64, &mut l, &mut r);

    assert!(rig.heard_by(1).is_empty(), "a bounce heard the keyboard");
}

#[test]
fn a_message_is_only_delivered_once() {
    // A drain that peeked rather than popped, or one that ran per node, would
    // repeat the note — as a stuck chord in the first case and as a doubled
    // attack in the second.
    let mut rig = Rig::new(true);
    rig.tx.push(note_on(60)).unwrap();
    rig.play(8);

    assert_eq!(
        rig.heard_by(1).len(),
        1,
        "one key press was heard {} times",
        rig.heard_by(1).len()
    );
}

#[test]
fn a_burst_bigger_than_the_block_can_hold_waits_rather_than_being_lost() {
    // `Config::max_events` is the reserved capacity, and the drain is bounded by
    // it so the audio thread never grows a `Vec`. What must *not* happen is the
    // excess being dropped: a two-handed chord on a sustain pedal is a real
    // burst, and losing the note-offs in it is a stuck chord.
    let cap = Config::default().max_events;
    let mut rig = Rig::new(true);
    let mut sent = 0;
    // The ring is 64 slots; fill it, drain a block, fill it again — more
    // messages than one block's scratch can hold, delivered across blocks.
    for _ in 0..3 {
        while rig.tx.push(note_on(60)).is_ok() {
            sent += 1;
        }
        rig.play(1);
    }
    assert!(sent > 64, "the burst was not big enough to be a burst");
    assert!(
        sent <= cap * 3,
        "the test outgrew the scratch it is checking"
    );
    assert_eq!(
        rig.heard_by(1).len(),
        sent,
        "{} of {sent} messages went missing",
        rig.heard_by(1).len()
    );
}

#[test]
fn the_port_closing_does_not_leave_a_key_held_down() {
    // A note-on whose note-off is never coming, because the port that would
    // have sent it is gone. The engine releases every voice on a port change
    // for exactly this; without it the only way out is Panic, and a user who
    // has to find Panic has already decided the program is broken.
    struct Counter(Arc<std::sync::atomic::AtomicUsize>);
    impl Plugin for Counter {
        fn kind(&self) -> PluginKind {
            PluginKind::Instrument
        }
        fn name(&self) -> &str {
            "counter"
        }
        fn prepare(&mut self, _sr: f32, _block: usize) {}
        fn process(&mut self, l: &mut [f32], r: &mut [f32], _: &[NoteEvent]) {
            l.fill(0.0);
            r.fill(0.0);
        }
        fn all_notes_off(&mut self) {
            self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
    }

    let cfg = Config::default();
    let (mut engine, mut handle, _w) = Engine::new(cfg);
    let released = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let program = two_tracks(true);
    let seen = Arc::clone(&released);
    let cells = Cells::for_program(
        &program,
        &cfg,
        |_| false,
        move |_| Some(Box::new(Counter(Arc::clone(&seen))) as Box<dyn Plugin>),
    );
    handle
        .publish(ProgramUpdate { program, cells })
        .ok()
        .unwrap();
    let (mut l, mut r) = ([0.0f32; 64], [0.0f32; 64]);
    engine.render(&mut l, &mut r);

    let before = released.load(std::sync::atomic::Ordering::Relaxed);
    engine.set_midi_input(None);
    assert!(
        released.load(std::sync::atomic::Ordering::Relaxed) > before,
        "closing the port left every sounding voice held"
    );
    assert!(!engine.has_midi_input());
}

#[test]
fn the_messages_a_keyboard_really_sends_are_decoded_the_way_it_means_them() {
    // The decode table, exercised through the ring rather than directly,
    // because the two facts worth asserting are both about what a *controller*
    // does rather than about what the spec says:
    //
    // * A note-on with velocity 0 is a note-off. Keyboards send it constantly —
    //   it is how running status keeps a stream to one status byte — and a host
    //   that takes it literally holds every note down forever.
    // * Pitch bend is 14-bit **LSB first**, centred at 8192. Getting the halves
    //   the wrong way round is a bend that jumps in coarse steps and never
    //   quite returns to centre.
    let mut rig = Rig::new(true);
    for m in [
        RawMidi {
            frame: 0,
            data: [0x90, 64, 0],
            len: 3,
        }, // on, velocity 0
        RawMidi {
            frame: 0,
            data: [0xB0, 7, 90],
            len: 3,
        }, // CC 7
        RawMidi {
            frame: 0,
            data: [0xE0, 0x00, 0x60],
            len: 3,
        }, // bend, MSB 0x60
        RawMidi {
            frame: 0,
            data: [0xF8, 0, 0],
            len: 1,
        }, // clock
        RawMidi {
            frame: 0,
            data: [0xD0, 55, 0],
            len: 2,
        }, // aftertouch
    ] {
        rig.tx.push(m).unwrap();
    }
    rig.play(1);

    assert_eq!(
        rig.heard_by(1),
        vec![
            NoteEvent::Off {
                frame: 0,
                pitch: 64,
                channel: 0,
            },
            NoteEvent::Cc {
                frame: 0,
                controller: 7,
                value: 90,
                channel: 0,
            },
            NoteEvent::PitchBend {
                frame: 0,
                value: (0x60 << 7) - 8192,
                channel: 0,
            },
            NoteEvent::ChannelPressure {
                frame: 0,
                value: 55,
                channel: 0,
            },
        ]
    );
    // The clock never became an event — a transport message decoded as a note
    // is a note at 24 per beat.
    assert_eq!(
        rig.engine.stats().midi_in,
        4,
        "something was decoded that should not have been"
    );
}
