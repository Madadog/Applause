//! **Every note the engine begins, it ends.** Whatever is done to the song
//! while a note sounds (its clip deleted, muted, cut short or moved, the tempo
//! changed), however short the note is, and whatever a controller was made to
//! do while it was held, the instrument hears the end of everything it heard
//! begin.

use applause_engine_shared as _;

use std::sync::{Arc, Mutex};

use applause_engine::preview::*;
use applause_engine::*;
use applause_midi::RawMidi;
use applause_plugin::NoteExpr;

type Log = Arc<Mutex<Vec<(u64, NoteEvent)>>>;

/// An instrument that writes down what it is told, and when.
struct Keys {
    at: u64,
    log: Log,
}

impl Keys {
    fn logging(log: &Log) -> Box<dyn Plugin> {
        Box::new(Keys {
            at: 0,
            log: Arc::clone(log),
        })
    }
}

impl Plugin for Keys {
    fn kind(&self) -> PluginKind {
        PluginKind::Instrument
    }
    fn name(&self) -> &str {
        "keys"
    }
    fn prepare(&mut self, _sr: f32, _b: usize) {}
    fn all_notes_off(&mut self) {
        let ends = down(&self.log).into_iter().map(|p| (self.at, NoteEvent::Off { frame: 0, pitch: p, channel: 0 }));
        let ends: Vec<_> = ends.collect();
        self.log.lock().unwrap().extend(ends);
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], notes: &[NoteEvent]) {
        let mut log = self.log.lock().unwrap();
        log.extend(
            notes
                .iter()
                .map(|ev| (self.at + u64::from(ev.frame()), *ev)),
        );
        self.at += l.len() as u64;
        l.fill(0.0);
        r.fill(0.0);
    }
}

/// The pitches a log leaves down, as an instrument that hears it in order
/// would have them.
fn down(log: &Log) -> Vec<u8> {
    let mut held = [false; 128];
    for (_, ev) in log.lock().unwrap().iter() {
        match *ev {
            NoteEvent::On { pitch, .. } => held[usize::from(pitch)] = true,
            NoteEvent::Off { pitch, .. } => held[usize::from(pitch)] = false,
            _ => {}
        }
    }
    (0..128u8).filter(|p| held[usize::from(*p)]).collect()
}

fn ends(log: &Log) -> Vec<(u64, u8)> {
    let log = log.lock().unwrap();
    let offs = log.iter().filter_map(|(at, ev)| match ev {
        NoteEvent::Off { pitch, .. } => Some((*at, *pitch)),
        _ => None,
    });
    offs.collect()
}

fn note(at: u64, until: u64, pitch: u8) -> [Event; 2] {
    let on = NoteEvent::On {
        frame: 0,
        pitch,
        velocity: 0.8,
        channel: 0,
    };
    let off = NoteEvent::Off { frame: 0, pitch, channel: 0 };
    [Event { at, ev: on }, Event { at: until, ev: off }]
}

struct Rig {
    cfg: Config,
    engine: Engine,
    handle: EngineHandle,
    _worker: DisposalWorker,
    log: Log,
    generation: u64,
}

impl Rig {
    fn new() -> Self {
        let cfg = Config::default();
        let (engine, handle, _worker) = Engine::new(cfg);
        Self {
            cfg,
            engine,
            handle,
            _worker,
            log: Log::default(),
            generation: 0,
        }
    }

    /// One track (node 1, processor 1), playing `events`, armed or not.
    fn song(&mut self, events: &[Event], armed: bool) {
        self.round(events, armed, None);
    }

    /// The same round a loop.
    fn round(&mut self, events: &[Event], armed: bool, looped: Option<(u64, u64)>) {
        self.generation += 1;
        let mut node = NodeSpec::new(NodeId(1))
            .chain([ProcId(1)])
            .events(events.to_vec());
        if armed {
            node = node.capture(CaptureSpec::armed([0]));
        }
        let program = ProgramBuilder::new(self.generation)
            .proc(ProcSpec::new(ProcId(1)))
            .node(node)
            .looping(looped)
            .build()
            .unwrap();
        let fresh = self.generation == 1;
        let log = Arc::clone(&self.log);
        let cells = Cells::for_program(
            &program,
            &self.cfg,
            |_| !fresh,
            |_| fresh.then(|| Keys::logging(&log)),
        );
        let update = ProgramUpdate { program, cells };
        self.handle.publish(update).ok().expect("room");
    }

    fn run(&mut self, frames: usize) {
        let (mut l, mut r) = (vec![0.0; 256], vec![0.0; 256]);
        let mut done = 0;
        while done < frames {
            let n = 256.min(frames - done);
            self.engine.render(&mut l[..n], &mut r[..n]);
            done += n;
        }
    }
}

// ---------------------------------------------------------------------------
// The song changed under a sounding note
// ---------------------------------------------------------------------------

/// The song plays a note from 1,000 to 100,000, and is changed to `after` at
/// 20,000: what the instrument then holds, and when it was told what ended.
fn changed_at_20_000(after: &[Event]) -> (Vec<u8>, Vec<(u64, u8)>) {
    let mut rig = Rig::new();
    rig.song(&note(1_000, 100_000, 60), false);
    rig.engine.set_playing(true);
    rig.run(20_000);
    assert_eq!(down(&rig.log), [60], "the note is sounding");
    rig.song(after, false);
    rig.run(100_000);
    (down(&rig.log), ends(&rig.log))
}

#[test]
fn a_note_whose_clip_is_deleted_or_muted_while_it_sounds_ends_there() {
    let (held, ends) = changed_at_20_000(&[]);
    assert!(held.is_empty(), "{held:?}");
    assert_eq!(ends.len(), 1);
    // The block the new song arrived in.
    assert!(ends[0].0.abs_diff(20_000) <= 256, "{ends:?}");
}

#[test]
fn a_note_cut_short_to_before_the_playhead_ends_there() {
    let (held, ends) = changed_at_20_000(&note(1_000, 10_000, 60));
    assert!(held.is_empty(), "{held:?}");
    assert!(ends[0].0.abs_diff(20_000) <= 256, "{ends:?}");
}

#[test]
fn a_note_moved_to_before_the_playhead_ends_there() {
    let (held, ends) = changed_at_20_000(&note(0, 5_000, 60));
    assert!(held.is_empty(), "{held:?}");
    assert!(ends[0].0.abs_diff(20_000) <= 256, "{ends:?}");
}

#[test]
fn a_note_moved_later_ends_and_is_struck_where_it_now_begins() {
    let (held, ends) = changed_at_20_000(&note(40_000, 60_000, 60));
    assert!(held.is_empty(), "{held:?}");
    assert_eq!(ends.len(), 2);
    assert!(ends[0].0.abs_diff(20_000) <= 256, "{ends:?}");
    assert_eq!(ends[1], (60_000, 60));
}

#[test]
fn a_note_the_new_song_still_has_sounding_goes_on_to_its_new_end() {
    // Made longer, and made shorter but not by as much as has been played.
    for until in [110_000, 50_000] {
        let (held, ends) = changed_at_20_000(&note(1_000, until, 60));
        assert!(held.is_empty(), "{held:?}");
        assert_eq!(ends, [(until, 60)]);
    }
}

#[test]
fn a_change_to_the_tempo_that_leaves_the_note_behind_ends_it() {
    // Twice as fast: everything is where half of it was.
    let (held, ends) = changed_at_20_000(&note(500, 50_000, 60));
    assert!(held.is_empty(), "{held:?}");
    assert_eq!(ends, [(50_000, 60)], "still ahead, so it ends there");
    // Four times as fast: its end is behind the playhead now.
    let (held, ends) = changed_at_20_000(&note(250, 15_000, 60));
    assert!(held.is_empty(), "{held:?}");
    assert!(ends[0].0.abs_diff(20_000) <= 256, "{ends:?}");
}

#[test]
fn a_note_the_change_does_not_touch_goes_on_to_its_end() {
    let (held, ends) = changed_at_20_000(&note(1_000, 100_000, 60));
    assert!(held.is_empty(), "{held:?}");
    assert_eq!(ends, [(100_000, 60)]);
}

// ---------------------------------------------------------------------------
// A controller made a button while it is held
// ---------------------------------------------------------------------------

fn midi(data: [u8; 3]) -> RawMidi {
    RawMidi {
        frame: 0,
        data,
        len: 3,
    }
}

#[test]
fn a_pedal_made_a_button_while_it_is_down_still_comes_up() {
    let mut rig = Rig::new();
    let (mut tx, rx) = rtrb::RingBuffer::new(64);
    rig.engine.set_midi_input(Some(rx));
    rig.song(&[], true);
    rig.run(1_000);
    tx.push(midi([0xB0, 64, 127])).unwrap();
    rig.run(1_000);
    rig.engine.shared().set_buttons(&[Trigger::Cc(64)]);
    tx.push(midi([0xB0, 64, 0])).unwrap();
    rig.run(1_000);
    // And from now on it is a button: neither way reaches the instrument.
    tx.push(midi([0xB0, 64, 127])).unwrap();
    tx.push(midi([0xB0, 64, 0])).unwrap();
    rig.run(1_000);
    let pedal: Vec<u8> = (rig.log.lock().unwrap().iter())
        .filter_map(|(_, ev)| match *ev {
            NoteEvent::Cc {
                controller: 64,
                value,
                ..
            } => Some(value),
            _ => None,
        })
        .collect();
    assert_eq!(pedal, [127, 0]);
}

#[test]
fn a_key_made_a_button_while_it_is_down_still_ends_and_a_button_is_never_played() {
    let mut rig = Rig::new();
    let (mut tx, rx) = rtrb::RingBuffer::new(64);
    rig.engine.set_midi_input(Some(rx));
    rig.song(&[], true);
    rig.run(1_000);
    tx.push(midi([0x90, 60, 100])).unwrap();
    rig.run(1_000);
    rig.engine.shared().set_buttons(&[Trigger::Note(60)]);
    tx.push(midi([0x80, 60, 0])).unwrap();
    // A tap on the button, and one on a key, each on one frame.
    tx.push(midi([0x90, 60, 100])).unwrap();
    tx.push(midi([0x90, 60, 0])).unwrap();
    tx.push(midi([0x90, 62, 100])).unwrap();
    tx.push(midi([0x80, 62, 0])).unwrap();
    rig.run(1_000);
    let log = rig.log.lock().unwrap();
    let keys: Vec<(u8, bool)> = (log.iter())
        .filter_map(|(_, ev)| match *ev {
            NoteEvent::On { pitch, .. } => Some((pitch, true)),
            NoteEvent::Off { pitch, .. } => Some((pitch, false)),
            _ => None,
        })
        .collect();
    assert_eq!(keys, [(60, true), (60, false), (62, true), (62, false)]);
}

// ---------------------------------------------------------------------------
// Notes of no length
// ---------------------------------------------------------------------------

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

/// What a pattern played through an instrument of its own at ten samples a
/// unit, once or round and round, did to it over `frames`.
fn previewed(pattern: PreviewPattern, frames: usize) -> Log {
    let mut rig = Rig::new();
    let mut preview = rig.handle.take_preview().unwrap();
    rig.song(&[], false);
    let log = Log::default();
    let body = PreviewBody::Notes {
        pattern,
        voice: PreviewVoice::Own(Keys::logging(&log)),
        clock: PreviewClock {
            per_unit: 10.0,
            grid: None,
        },
    };
    preview.play(PreviewCell::new(1, body));
    rig.run(frames);
    log
}

#[test]
fn a_note_of_no_length_in_a_preview_ends_where_it_begins() {
    for looped in [false, true] {
        // A tap at 100, a note from 200 to 300 that is struck again where it
        // ends, by a tap.
        let events = vec![
            (100.0, on(60)),
            (100.0, off(60)),
            (200.0, on(62)),
            (300.0, off(62)),
            (300.0, on(62)),
            (300.0, off(62)),
        ];
        let log = previewed(PreviewPattern::new(events, 1_000.0, looped), 9_000);
        let log = log.lock().unwrap();
        let heard: Vec<(u64, bool, u8)> = (log.iter())
            .filter_map(|(at, ev)| match *ev {
                NoteEvent::On { pitch, .. } => Some((*at, true, pitch)),
                NoteEvent::Off { pitch, .. } => Some((*at, false, pitch)),
                _ => None,
            })
            .collect();
        assert_eq!(
            heard,
            [
                (1_000, true, 60),
                (1_000, false, 60),
                (2_000, true, 62),
                (3_000, false, 62),
                (3_000, true, 62),
                (3_000, false, 62),
            ],
            "looped: {looped}"
        );
    }
}

#[test]
fn keys_and_a_pedal_held_while_the_track_is_disarmed_still_come_up_there() {
    let mut rig = Rig::new();
    let (mut tx, rx) = rtrb::RingBuffer::new(64);
    rig.engine.set_midi_input(Some(rx));
    rig.song(&[], true);
    rig.run(1_000);
    tx.push(midi([0xB0, 64, 127])).unwrap();
    tx.push(midi([0x90, 60, 100])).unwrap();
    tx.push(midi([0x90, 64, 100])).unwrap();
    rig.run(1_000);
    // Another track armed instead, say.
    rig.song(&[], false);
    rig.run(1_000);
    tx.push(midi([0x80, 60, 0])).unwrap();
    // Not armed: a key struck now is not this track's.
    tx.push(midi([0x90, 67, 100])).unwrap();
    tx.push(midi([0xB0, 64, 0])).unwrap();
    tx.push(midi([0x80, 64, 0])).unwrap();
    tx.push(midi([0x80, 67, 0])).unwrap();
    rig.run(1_000);
    let log = rig.log.lock().unwrap().clone();
    let heard: Vec<NoteEvent> = log.iter().map(|(_, ev)| *ev).collect();
    let off = |pitch| NoteEvent::Off { frame: 0, pitch, channel: 0 };
    let pedal = |value| NoteEvent::Cc {
        frame: 0,
        controller: 64,
        value,
        channel: 0,
    };
    let on = |pitch| NoteEvent::On {
        frame: 0,
        pitch,
        velocity: 100.0 / 127.0,
        channel: 0,
    };
    assert_eq!(
        heard,
        [pedal(127), on(60), on(64), off(60), pedal(0), off(64)]
    );
}

/// A loop coming round ends what the song was playing, and not what somebody is
/// playing to it: a first note struck a little early is held over the join.
#[test]
fn a_key_held_while_a_loop_comes_round_sounds_on() {
    let mut rig = Rig::new();
    let (mut tx, rx) = rtrb::RingBuffer::new(64);
    rig.engine.set_midi_input(Some(rx));
    rig.round(&note(2_000, 40_000, 40), true, Some((0, 10_240)));
    rig.engine.set_playing(true);
    rig.run(9_728);
    tx.push(midi([0x90, 60, 100])).unwrap();
    rig.run(1_024);
    assert_eq!(down(&rig.log), [60], "the song's own note has ended");
    tx.push(midi([0x80, 60, 0])).unwrap();
    rig.run(1_024);
    assert_eq!(down(&rig.log), [0u8; 0]);
    assert_eq!(ends(&rig.log).iter().map(|e| e.1).collect::<Vec<_>>(), [40, 60]);
    // Pressing stop ends everything, held or not.
    tx.push(midi([0x90, 62, 100])).unwrap();
    rig.run(1_024);
    rig.engine.set_playing(false);
    assert!(down(&rig.log).is_empty());
}

#[test]
fn one_of_two_notes_of_a_key_on_two_channels_is_ended_when_the_change_takes_it() {
    let on = |at, channel| {
        let (frame, pitch, velocity) = (0, 60, 0.8);
        let ev = NoteEvent::On { frame, pitch, velocity, channel };
        Event { at, ev }
    };
    let off = |at, channel| {
        let ev = NoteEvent::Off { frame: 0, pitch: 60, channel };
        Event { at, ev }
    };
    // The one on the first channel is over by the change, which takes the other.
    let mut rig = Rig::new();
    rig.song(&[on(1_000, 0), on(1_000, 9), off(10_000, 0), off(90_000, 9)], false);
    rig.engine.set_playing(true);
    rig.run(20_000);
    rig.song(&[on(1_000, 0), off(10_000, 0)], false);
    rig.run(20_000);
    let log = rig.log.lock().unwrap();
    let last = log.last().expect("something was played").1;
    assert_eq!(last, NoteEvent::Off { frame: 0, pitch: 60, channel: 9 });
}

// ---------------------------------------------------------------------------
// The other messages
// ---------------------------------------------------------------------------

#[test]
fn every_message_of_a_keyboard_arrives_with_its_channel() {
    let mut rig = Rig::new();
    let (mut tx, rx) = rtrb::RingBuffer::new(64);
    rig.engine.set_midi_input(Some(rx));
    rig.song(&[], true);
    rig.run(1_000);
    let sent = [
        [0xC3, 9, 0],
        [0xB3, 74, 20],
        [0xE4, 0, 0x60],
        [0xD5, 30, 0],
        [0x93, 60, 127],
        [0xA3, 60, 127],
        [0x83, 60, 127],
        // One that says 64 is one that does not know.
        [0x93, 61, 127],
        [0x83, 61, 64],
    ];
    sent.into_iter().for_each(|m| tx.push(midi(m)).unwrap());
    rig.run(1_000);
    let (frame, velocity, channel) = (0, 1.0, 3);
    let which = NoteExpr::Pressure;
    let heard: Vec<_> = rig.log.lock().unwrap().iter().map(|(_, e)| *e).collect();
    assert_eq!(
        heard,
        [
            NoteEvent::ProgramChange { frame, program: 9, channel },
            NoteEvent::Cc { frame, controller: 74, value: 20, channel },
            NoteEvent::PitchBend { frame, value: 4096, channel: 4 },
            NoteEvent::ChannelPressure { frame, value: 30, channel: 5 },
            NoteEvent::On { frame, pitch: 60, velocity, channel },
            NoteEvent::Expression { frame, pitch: 60, which, value: 1.0 },
            NoteEvent::Lift { frame, pitch: 60, velocity, channel },
            NoteEvent::Off { frame, pitch: 60, channel },
            NoteEvent::On { frame, pitch: 61, velocity, channel },
            NoteEvent::Off { frame, pitch: 61, channel },
        ]
    );
}

/// What a pedal, a wheel and a program said before the playhead still holds
/// after a jump over them, on the channel it was said for.
#[test]
fn a_jump_past_a_controller_leaves_it_where_the_song_has_it() {
    let (frame, channel) = (0, 2);
    let program = |program| NoteEvent::ProgramChange { frame, program, channel };
    let wheel = |value| NoteEvent::Cc { frame, controller: 1, value, channel };
    let song: Vec<Event> = [
        (0, program(5)),
        (0, wheel(10)),
        (20_000, wheel(90)),
        (30_000, program(6)),
        (90_000, wheel(127)),
    ]
    .map(|(at, ev)| Event { at, ev })
    .into();
    let mut rig = Rig::new();
    rig.song(&song, false);
    rig.engine.set_playing(true);
    rig.run(1_000);
    rig.log.lock().unwrap().clear();
    rig.handle.control(Control::Locate(50_000));
    rig.run(1_000);
    let said: Vec<_> = rig.log.lock().unwrap().iter().map(|(_, e)| *e).collect();
    assert!(said.contains(&program(6)), "{said:?}");
    assert!(said.contains(&wheel(90)), "{said:?}");
    assert_eq!(said.len(), 2, "each once, and nothing it has gone past: {said:?}");

    // Back again to where the other sound was.
    rig.log.lock().unwrap().clear();
    rig.handle.control(Control::Locate(10_000));
    rig.run(1_000);
    let said: Vec<_> = rig.log.lock().unwrap().iter().map(|(_, e)| *e).collect();
    assert!(said.contains(&program(5)) && said.contains(&wheel(10)), "{said:?}");
}
