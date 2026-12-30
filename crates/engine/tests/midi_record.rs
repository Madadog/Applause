//! **MIDI recording** — what was played, kept.
//!
//! The audio side of this is `record.rs`, and the two share every decision about
//! *when* a pass runs: arming, punch, loop wraps, and a take outliving the
//! arming that started it. What differs is the material, and with it the shape
//! of the delivery — an audio take is joined with samples an assembly worker
//! hands over some milliseconds later, while a MIDI take is complete the moment
//! it closes. Getting that wrong is the failure this file is mostly about: a
//! MIDI pass filed as an audio one waits forever for audio nobody is recording,
//! and the recording is simply never seen again.

use applause_engine_shared as _;

use std::sync::Arc;
use std::time::Duration;

use applause_engine::*;
use applause_midi::RawMidi;
use rtrb::{Producer, RingBuffer};

fn note_on(pitch: u8) -> RawMidi {
    RawMidi {
        frame: 0,
        data: [0x90, pitch, 100],
        len: 3,
    }
}

fn note_off(pitch: u8) -> RawMidi {
    RawMidi {
        frame: 0,
        data: [0x80, pitch, 0],
        len: 3,
    }
}

struct Rig {
    cfg: Config,
    engine: Engine,
    handle: EngineHandle,
    _worker: DisposalWorker,
    tx: Producer<RawMidi>,
}

impl Rig {
    fn new() -> Self {
        Self::with_port(256)
    }

    fn with_port(slots: usize) -> Self {
        let cfg = Config::default();
        let (mut engine, handle, worker) = Engine::new(cfg);
        let (tx, rx) = RingBuffer::<RawMidi>::new(slots);
        engine.set_midi_input(Some(rx));
        Self {
            cfg,
            engine,
            handle,
            _worker: worker,
            tx,
        }
    }

    fn load(&mut self, program: Arc<Program>) {
        let cells = Cells::for_program(&program, &self.cfg, |_| false, |_| None);
        self.handle
            .publish(ProgramUpdate { program, cells })
            .ok()
            .expect("ring has room");
    }

    /// Publish an *edit*: every node carries its running cell, which is what an
    /// ordinary recompile does and the only way a take survives one.
    fn edit(&mut self, program: Arc<Program>) {
        let cells = Cells::for_program(&program, &self.cfg, |_| true, |_| None);
        self.handle
            .publish(ProgramUpdate { program, cells })
            .ok()
            .expect("ring has room");
    }

    fn blocks(&mut self, count: usize) {
        let (mut l, mut r) = (vec![0.0; 64], vec![0.0; 64]);
        for _ in 0..count {
            self.engine.render(&mut l, &mut r);
        }
    }

    fn play(&mut self, pitch: u8) {
        self.tx.push(note_on(pitch)).expect("port ring has room");
    }

    fn release(&mut self, pitch: u8) {
        self.tx.push(note_off(pitch)).expect("port ring has room");
    }

    fn take(&mut self) -> FinishedMidi {
        self.handle.pop_midi_take().expect("no MIDI take came back")
    }

    /// Nothing has been delivered *yet*. A pass may still be open.
    fn nothing_yet(&mut self) {
        assert!(
            self.handle.pop_midi_take().is_none(),
            "a pass arrived early"
        );
    }

    /// Nothing was ever recorded — take the arming away first, which closes
    /// any pass that was open.
    ///
    /// The distinction matters: a pass that is wrongly *opened* is not
    /// delivered until something closes it, so "nothing came back" on its own
    /// passes just as happily for a node quietly recording into a take nobody
    /// will ever see.
    fn never_recorded(&mut self) {
        let unarmed = ProgramBuilder::new(99)
            .node(NodeSpec::new(NodeId(1)))
            .master(flat_master())
            .build()
            .unwrap();
        self.edit(unarmed);
        self.blocks(1);
        assert!(
            self.handle.pop_midi_take().is_none(),
            "a pass was open that should never have been"
        );
    }
}

fn flat_master() -> MasterPlan {
    MasterPlan {
        pan_law: PanLaw::ZeroDb,
        ..MasterPlan::default()
    }
}

/// One node, armed to record MIDI into `takes`.
fn recording(takes: Vec<TakeId>) -> Arc<Program> {
    let cap = CaptureSpec::recording([], takes).midi(true);
    ProgramBuilder::new(1)
        .node(NodeSpec::new(NodeId(1)).capture(cap))
        .master(flat_master())
        .build()
        .unwrap()
}

// ---------------------------------------------------------------------------
// A pass
// ---------------------------------------------------------------------------

#[test]
fn a_note_played_while_rolling_comes_back_as_a_pass() {
    let mut rig = Rig::new();
    rig.load(recording(vec![TakeId(7)]));
    rig.engine.set_playing(true);

    rig.play(60);
    rig.blocks(1);
    rig.release(60);
    rig.blocks(1);
    rig.engine.set_playing(false);

    let take = rig.take();
    assert_eq!(take.id, TakeId(7));
    assert_eq!(take.node, NodeId(1));
    assert_eq!(take.start, 0);
    assert_eq!(take.frames, 128, "the pass covered two blocks");
    assert_eq!(
        take.events,
        vec![
            (
                0,
                NoteEvent::On {
                    frame: 0,
                    pitch: 60,
                    velocity: 100.0 / 127.0,
                    channel: 0,
                }
            ),
            (
                64,
                NoteEvent::Off {
                    frame: 0,
                    pitch: 60,
                    channel: 0,
                }
            ),
        ],
        "each event is stamped with the timeline frame it landed on"
    );
    assert_eq!(take.dropped, 0);
}

#[test]
fn a_pass_is_not_delivered_until_it_closes() {
    // Mid-take there is nothing to hand over: the length isn't known and a note
    // still held has no end. What there is so far can be looked at, as a thing
    // of its own: see `growing.rs`.
    let mut rig = Rig::new();
    rig.load(recording(vec![TakeId(1)]));
    rig.engine.set_playing(true);
    rig.play(60);
    rig.blocks(4);

    rig.nothing_yet();
    rig.engine.set_playing(false);
    assert_eq!(rig.take().events.len(), 1, "stop is what ends a recording");
}

#[test]
fn a_pass_nobody_played_into_is_still_a_pass() {
    // Empty, and delivered. What to do about it is a policy — the session
    // discards it — and a policy needs something to decide *about*. Swallowing
    // it here would also hide "armed the wrong track" behind "nothing happened".
    let mut rig = Rig::new();
    rig.load(recording(vec![TakeId(1)]));
    rig.engine.set_playing(true);
    rig.blocks(3);
    rig.engine.set_playing(false);

    let take = rig.take();
    assert!(take.events.is_empty());
    assert_eq!(take.frames, 192);
}

#[test]
fn a_recording_never_waits_for_audio_that_is_not_coming() {
    // The trap this whole delivery path exists to avoid. A MIDI pass filed
    // through the audio route sits in `pending_meta` forever, matched against
    // samples no worker was ever asked to assemble — the recording is simply
    // never seen again, and nothing anywhere reports a fault.
    let mut rig = Rig::new();
    rig.load(recording(vec![TakeId(1)]));
    rig.engine.set_playing(true);
    rig.play(60);
    rig.blocks(2);
    rig.engine.set_playing(false);

    std::thread::sleep(Duration::from_millis(50));
    assert!(
        rig.handle.pop_take().is_none(),
        "a MIDI pass was filed as an audio take"
    );
    assert_eq!(
        rig.engine.stats().takes_lost,
        0,
        "the pass was counted lost"
    );
    assert_eq!(rig.take().events.len(), 1);
}

// ---------------------------------------------------------------------------
// Who records, and when
// ---------------------------------------------------------------------------

#[test]
fn nothing_is_recorded_with_the_transport_stopped() {
    // The asymmetry that makes MIDI different from audio-in: the note still
    // *sounds* while stopped (that is most of what a keyboard is for), but
    // recording is a transport function. Practising over a stopped
    // timeline must not accumulate clips.
    let mut rig = Rig::new();
    rig.load(recording(vec![TakeId(1)]));

    rig.play(60);
    rig.blocks(4);
    rig.never_recorded();
}

#[test]
fn an_unarmed_node_records_nothing() {
    let mut rig = Rig::new();
    let program = ProgramBuilder::new(1)
        .node(NodeSpec::new(NodeId(1)))
        .master(flat_master())
        .build()
        .unwrap();
    rig.load(program);
    rig.engine.set_playing(true);
    rig.play(60);
    rig.blocks(2);
    rig.engine.set_playing(false);
    rig.never_recorded();
}

#[test]
fn arming_without_take_ids_plays_but_records_nothing() {
    // Arm-to-play. The note reaches the instrument (`plan.capture.is_some()`)
    // and no pass opens, because the session minted no identity for one.
    let mut rig = Rig::new();
    rig.load(recording(Vec::new()));
    rig.engine.set_playing(true);
    rig.play(60);
    rig.blocks(2);
    rig.engine.set_playing(false);
    rig.never_recorded();
}

#[test]
fn a_bounce_records_nothing_it_was_played_during() {
    // Same rule the audio capture states, for the same reason: a render must be
    // a function of the project. A bounce that filed a take would also *edit*
    // the project it was rendering.
    let mut rig = Rig::new();
    rig.load(recording(vec![TakeId(1)]));
    rig.play(60);
    let (mut l, mut r) = (Vec::new(), Vec::new());
    rig.engine.render_offline(0, 256, &mut l, &mut r);
    rig.never_recorded();
}

#[test]
fn punch_bounds_the_pass() {
    let mut rig = Rig::new();
    let cap = CaptureSpec::recording([], vec![TakeId(1)])
        .midi(true)
        .punch(6_400, 6_528);
    let program = ProgramBuilder::new(1)
        .node(NodeSpec::new(NodeId(1)).capture(cap))
        .master(flat_master())
        .build()
        .unwrap();
    rig.load(program);
    rig.engine.set_playing(true);

    rig.play(60); // long before the punch-in
    rig.blocks(100);
    rig.nothing_yet();
    rig.play(64); // inside
    rig.blocks(2);
    rig.play(67); // block 102 ends at 6592, past the punch-out
    rig.blocks(2);

    let take = rig.take();
    assert_eq!(take.start, 6_400);
    assert_eq!(take.frames, 128);
    assert_eq!(
        take.events.iter().map(|(at, _)| *at).collect::<Vec<_>>(),
        vec![6_400],
        "only what was played inside the window"
    );
}

// ---------------------------------------------------------------------------
// Loop recording
// ---------------------------------------------------------------------------

#[test]
fn a_loop_wrap_starts_the_next_pass_and_splits_the_notes_between_them() {
    // Why the ring is keyed by take and not by node: both passes are the same
    // node, and the note either side of the wrap belongs to a different clip.
    let mut rig = Rig::new();
    rig.load(recording(vec![TakeId(1), TakeId(2)]));
    rig.engine.set_playing(true);

    rig.play(60);
    rig.blocks(60);
    // A wrap: locate backwards without stopping. The engine closes the pass at
    // the old position and opens the next take at the new one.
    rig.engine.seek(0);
    rig.play(64);
    rig.blocks(2);
    rig.engine.set_playing(false);

    let first = rig.take();
    assert_eq!(first.id, TakeId(1));
    assert_eq!(first.events.len(), 1);
    assert!(matches!(first.events[0].1, NoteEvent::On { pitch: 60, .. }));

    let second = rig.take();
    assert_eq!(
        second.id,
        TakeId(2),
        "the second pass reused the first take's id"
    );
    assert_eq!(second.events.len(), 1);
    assert!(matches!(
        second.events[0].1,
        NoteEvent::On { pitch: 64, .. }
    ));
}

#[test]
fn a_pass_outlives_the_arming_that_started_it() {
    // Disarming stops the next pass; it does not un-record this one. The take
    // has to be closed and filed rather than abandoned on a node nobody is
    // looking at any more.
    let mut rig = Rig::new();
    rig.load(recording(vec![TakeId(1)]));
    rig.engine.set_playing(true);
    rig.play(60);
    rig.blocks(2);

    let unarmed = ProgramBuilder::new(2)
        .node(NodeSpec::new(NodeId(1)))
        .master(flat_master())
        .build()
        .unwrap();
    rig.edit(unarmed);
    rig.blocks(1);

    let take = rig.take();
    assert_eq!(take.events.len(), 1);
    assert_eq!(take.frames, 128, "the pass ended where the arming did");
}

#[test]
fn a_new_list_of_takes_begins_at_its_beginning() {
    // Every time recording is switched on the session mints a new list, as
    // long as the last one was. The passes before it are no place in it.
    let mut rig = Rig::new();
    rig.load(recording(vec![]));
    for on in 0..4 {
        let first = 1 + 2 * on;
        rig.edit(recording(vec![TakeId(first), TakeId(first + 1)]));
        for id in [first, first + 1] {
            rig.engine.set_playing(true);
            rig.blocks(2);
            rig.engine.set_playing(false);
            rig.blocks(1);
            assert_eq!(rig.take().id, TakeId(id));
        }
        // And past the end of it there is none, and the first is not used again.
        rig.engine.set_playing(true);
        rig.blocks(2);
        rig.engine.set_playing(false);
        rig.blocks(1);
        rig.nothing_yet();
        rig.edit(recording(vec![]));
        rig.blocks(1);
    }
}

// ---------------------------------------------------------------------------
// A MIDI node is not an audio input
// ---------------------------------------------------------------------------

#[test]
fn a_midi_pass_neither_meters_nor_monitors_the_audio_input() {
    // A keyboard is not a microphone. Before the plan said which kind a pass
    // was, an armed MIDI track was handed the device's input channels and would
    // meter a level it had no connection to — which reads, at exactly the wrong
    // moment, as "the synth is silent".
    let mut rig = Rig::new();
    let cap = CaptureSpec::recording([0], vec![TakeId(1)])
        .midi(true)
        .monitoring(true);
    let program = ProgramBuilder::new(1)
        .node(NodeSpec::new(NodeId(1)).capture(cap))
        .master(flat_master())
        .build()
        .unwrap();
    rig.load(program);

    rig.engine.write_input(&vec![0.9; 64], 1);
    let (mut l, mut r) = (vec![0.0; 64], vec![0.0; 64]);
    rig.engine.render(&mut l, &mut r);

    assert_eq!(
        rig.engine.take_input_peak(0),
        0.0,
        "a MIDI track metered an audio input"
    );
    assert!(
        l.iter().all(|s| *s == 0.0),
        "a MIDI track monitored an audio input"
    );
}

// ---------------------------------------------------------------------------
// When it goes wrong
// ---------------------------------------------------------------------------

#[test]
fn events_the_ring_refuses_are_counted_rather_than_lost_quietly() {
    // The trade the audio path makes for samples, made again for notes: drop
    // the overflow rather than block the callback, and say so. A hole in a
    // recording that nothing reports is the same bug as a hole in a recording,
    // plus a support case.
    let mut rig = Rig::with_port(8192);
    rig.load(recording(vec![TakeId(1)]));
    rig.engine.set_playing(true);

    // A block delivers at most `max_events`, so overflowing the *delivery* ring
    // takes more than one of them — this is the session having stopped polling
    // for a quarter of a second while someone leans on a keyboard.
    let per_block = rig.cfg.max_events;
    let blocks = 12;
    for _ in 0..blocks {
        for i in 0..per_block {
            rig.tx
                .push(note_on((i % 128) as u8))
                .expect("port ring has room");
        }
        rig.blocks(1);
    }
    rig.engine.set_playing(false);

    let sent = (per_block * blocks) as u64;
    let take = rig.take();
    assert!(
        take.dropped > 0,
        "the ring swallowed events without counting them"
    );
    assert_eq!(
        take.events.len() as u64 + take.dropped,
        sent,
        "every event either arrived or was counted"
    );
    assert_eq!(rig.engine.stats().events_dropped, take.dropped);
}

// --- when it was played -------------------------------------------------------

/// What a pass has of notes: each pitch, and where it begins and ends in it.
fn notes(take: &FinishedMidi) -> Vec<(u8, u64, Option<u64>)> {
    let mut out: Vec<(u8, u64, Option<u64>)> = Vec::new();
    for &(at, ev) in &take.events {
        let at = at - take.start;
        match ev {
            NoteEvent::On { pitch, .. } => out.push((pitch, at, None)),
            NoteEvent::Off { pitch, .. } => {
                let note = out.iter_mut().rfind(|n| n.0 == pitch && n.2.is_none());
                note.expect("struck before it is let go").2 = Some(at);
            }
            _ => {}
        }
    }
    out
}

/// A run of notes at one distance comes back at that distance, whatever the
/// buffer: a device that asks for 1024 samples at a time, a little late as
/// devices are, and a hand that takes no notice.
#[test]
fn notes_are_written_down_as_far_apart_as_they_were_played() {
    let mut rig = Rig::new();
    rig.load(recording(vec![TakeId(1)]));
    rig.blocks(1);
    rig.engine.set_playing(true);
    let (mut l, mut r) = (vec![0.0; 1024], vec![0.0; 1024]);
    let us = |samples: u64| 5_000_000 + (samples as f64 / 0.048) as u32;
    let played: Vec<u64> = (0..18).map(|k| 2_000 + k * 3_000).collect();
    let mut keys = (30u8..)
        .zip(&played)
        .flat_map(|(pitch, at)| [(*at, note_on(pitch)), (at + 300, note_off(pitch))])
        .peekable();
    for k in 0..60u64 {
        let now = k * 1024;
        while let Some((at, mut raw)) = keys.next_if(|(at, _)| *at < now) {
            raw.frame = us(at);
            rig.tx.push(raw).unwrap();
        }
        rig.engine.called(us(now) + (k as u32 * 7919) % 900, 1024);
        rig.engine.render(&mut l, &mut r);
    }
    rig.engine.set_playing(false);
    rig.blocks(1);
    let take = rig.take();
    let notes = notes(&take);
    assert_eq!(notes.len(), played.len());
    for (n, was) in notes.iter().zip(&played) {
        // Half a buffer later, as it was heard, taking one with another.
        let out = n.1 as i64 - (*was as i64 + 512);
        assert!(out.abs() < 48, "{n:?}, played at {was}: {out} samples out");
        let len = n.2.unwrap() - n.1;
        assert!((295..=305).contains(&len), "{n:?}: and as long as they were");
    }
}

/// A beat is 24000 samples here, and a note may be an eighth of one early.
#[test]
fn a_first_note_a_little_early_is_the_first_note() {
    let mut rig = Rig::new();
    rig.load(recording(vec![TakeId(1)]));
    rig.play(50);
    rig.blocks(1);
    rig.release(50);
    rig.blocks(60);
    // Three thousand samples before the start and no more: held, and let go.
    rig.play(60);
    rig.play(64);
    rig.blocks(10);
    rig.release(64);
    rig.blocks(10);
    rig.engine.set_playing(true);
    rig.blocks(10);
    rig.release(60);
    rig.blocks(10);
    rig.engine.set_playing(false);
    rig.blocks(1);
    let take = rig.take();
    assert_eq!(notes(&take), [(60, 0, Some(640)), (64, 0, Some(640))]);
}

#[test]
fn a_note_a_little_before_the_punch_is_in_it() {
    let mut rig = Rig::new();
    let cap = CaptureSpec::recording([], vec![TakeId(1)]).midi(true).punch(5_000, 20_000);
    let program = ProgramBuilder::new(1)
        .node(NodeSpec::new(NodeId(1)).capture(cap))
        .master(flat_master())
        .build()
        .unwrap();
    rig.load(program);
    rig.blocks(1);
    rig.engine.set_playing(true);
    rig.blocks(10);
    rig.play(40);
    rig.blocks(60);
    rig.play(60);
    // Into the block the punch begins in the middle of.
    rig.blocks(8);
    rig.play(62);
    rig.blocks(10);
    rig.engine.set_playing(false);
    rig.blocks(1);
    let take = rig.take();
    assert_eq!(take.start, 5_000);
    let began: Vec<_> = notes(&take).iter().map(|n| (n.0, n.1)).collect();
    assert_eq!(began, [(60, 0), (62, 0)]);
}

/// Round a loop, a note that is still held was meant for the beginning; one
/// that was let go before the end was meant for the end.
#[test]
fn a_note_held_over_the_end_of_a_loop_begins_the_next_pass() {
    let mut rig = Rig::new();
    let cap = CaptureSpec::recording([], vec![TakeId(1), TakeId(2)]).midi(true);
    let mut builder = ProgramBuilder::new(1);
    builder.node(NodeSpec::new(NodeId(1)).capture(cap)).master(flat_master());
    builder.looping(Some((0, 6_400)));
    let program = builder.build().unwrap();
    rig.load(program);
    rig.blocks(1);
    rig.engine.set_playing(true);
    rig.blocks(80);
    rig.play(60);
    rig.blocks(5);
    rig.release(60);
    rig.play(64);
    rig.blocks(25);
    rig.release(64);
    rig.blocks(10);
    rig.engine.set_playing(false);
    rig.blocks(1);
    let first = rig.take();
    assert_eq!(notes(&first), [(60, 5_120, Some(5_440)), (64, 5_440, None)]);
    let second = rig.take();
    assert_eq!(notes(&second), [(64, 0, Some(640))]);
}
