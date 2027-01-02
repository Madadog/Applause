//! **The two wires** — control in, telemetry out.
//!
//! What these pin down is that an engine on the far side of a device callback
//! is still reachable and still legible. Everything here is what a session can
//! do once it has given the engine away: press play, locate, panic, and read
//! back where the transport got to and how loud it was.
//!
//! The failures are quiet ones. A control command that is silently dropped
//! looks like a key that didn't register. A meter published against the wrong
//! node looks like a mixing desk that lies. Both are the kind of thing you stop
//! trusting rather than report.

use applause_engine_shared as _;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use applause_engine::*;

/// A tone at a fixed level, so a meter has something unambiguous to read, and a
/// note counter so a panic is observable.
struct Tone {
    level: f32,
    held: usize,
    releases: Arc<AtomicUsize>,
}

impl Plugin for Tone {
    fn kind(&self) -> PluginKind {
        PluginKind::Instrument
    }
    fn name(&self) -> &str {
        "tone"
    }
    fn prepare(&mut self, _sr: f32, _block: usize) {}
    fn process(&mut self, l: &mut [f32], r: &mut [f32], notes: &[NoteEvent]) {
        for ev in notes {
            match ev {
                NoteEvent::On { .. } => self.held += 1,
                NoteEvent::Off { .. } => self.held = self.held.saturating_sub(1),
                _ => {}
            }
        }
        let v = if self.held > 0 { self.level } else { 0.0 };
        l.fill(v);
        r.fill(v);
    }
    fn all_notes_off(&mut self) {
        self.held = 0;
        self.releases.fetch_add(1, Ordering::Relaxed);
    }
}

fn flat_master() -> MasterPlan {
    MasterPlan {
        pan_law: PanLaw::ZeroDb,
        ..MasterPlan::default()
    }
}

/// `n` nodes, ids 1..=n, each with its own instrument, a note on at 0 and its
/// off out of reach.
fn tracks(generation: u64, n: u64) -> Arc<Program> {
    let mut b = ProgramBuilder::new(generation);
    b.master(flat_master());
    for i in 1..=n {
        b.proc(ProcSpec::new(ProcId(i)))
            .node(NodeSpec::new(NodeId(i)).chain([ProcId(i)]).events([
                Event {
                    at: 0,
                    ev: NoteEvent::On {
                        frame: 0,
                        pitch: 60,
                        velocity: 1.0,
                        channel: 0,
                    },
                },
                Event {
                    at: 1_000_000,
                    ev: NoteEvent::Off {
                        frame: 0,
                        pitch: 60,
                        channel: 0,
                    },
                },
            ]));
    }
    b.build().unwrap()
}

struct Rig {
    cfg: Config,
    engine: Engine,
    handle: EngineHandle,
    _worker: DisposalWorker,
    releases: Arc<AtomicUsize>,
    levels: Vec<f32>,
    started: bool,
}

impl Rig {
    fn new(levels: &[f32]) -> Self {
        let cfg = Config::default();
        let (engine, handle, worker) = Engine::new(cfg);
        Self {
            cfg,
            engine,
            handle,
            _worker: worker,
            releases: Arc::new(AtomicUsize::new(0)),
            levels: levels.to_vec(),
            started: false,
        }
    }

    fn load(&mut self, program: Arc<Program>) {
        let carry = self.started;
        let releases = Arc::clone(&self.releases);
        let levels = self.levels.clone();
        let cells = Cells::for_program(
            &program,
            &self.cfg,
            |_| carry,
            |id| {
                (!carry).then(|| {
                    let level = levels.get(id.0 as usize - 1).copied().unwrap_or(0.5);
                    Box::new(Tone {
                        level,
                        held: 0,
                        releases: Arc::clone(&releases),
                    }) as Box<dyn Plugin>
                })
            },
        );
        self.started = true;
        self.handle
            .publish(ProgramUpdate { program, cells })
            .ok()
            .expect("ring has room");
    }

    fn play(&mut self, blocks: usize) {
        let (mut l, mut r) = ([0.0f32; 64], [0.0f32; 64]);
        for _ in 0..blocks {
            self.engine.render(&mut l, &mut r);
        }
    }

    /// Long enough for a node's fader to finish its fade-in. A new node starts
    /// from silence and ramps, so a meter read two blocks in reads the ramp
    /// rather than the signal.
    fn settle(&mut self) {
        self.play(40);
    }

    fn shared(&self) -> Arc<Shared> {
        Arc::clone(self.engine.shared())
    }
}

// ---------------------------------------------------------------------------
// Control in
// ---------------------------------------------------------------------------

/// Transport over the ring does what the method call did.
///
/// This is the whole point of the ring: once the engine is parked in a device
/// callback the session cannot call `set_playing`, so if the message didn't
/// carry the same meaning the play button would work only in the tests.
#[test]
fn play_over_the_ring_rolls_the_transport() {
    let mut rig = Rig::new(&[0.5]);
    rig.load(tracks(1, 1));
    rig.play(1);
    assert_eq!(rig.engine.playhead(), 0, "stopped is stopped");

    rig.handle.control(Control::Play(true));
    rig.play(2);
    assert_eq!(rig.engine.playhead(), 128, "two blocks of 64 rolled");

    rig.handle.control(Control::Play(false));
    rig.play(3);
    assert_eq!(rig.engine.playhead(), 128, "and stop stops it");
}

/// A locate arrives as a message and moves the transport, once.
#[test]
fn a_locate_over_the_ring_moves_the_playhead() {
    let mut rig = Rig::new(&[0.5]);
    rig.load(tracks(1, 1));
    rig.handle.control(Control::Play(true));
    rig.play(4);
    assert_eq!(rig.engine.playhead(), 256);

    rig.handle.control(Control::Locate(48_000));
    rig.play(1);
    assert_eq!(
        rig.engine.playhead(),
        48_064,
        "located, then rolled one block on"
    );
}

/// Several commands in one gap are all applied, in order.
///
/// A ring rather than a cell is what buys this: "locate to 0, then play" is two
/// facts, and a design that only kept the newest would start playing from
/// wherever it happened to be.
#[test]
fn queued_commands_all_arrive_in_order() {
    let mut rig = Rig::new(&[0.5]);
    rig.load(tracks(1, 1));
    rig.handle.control(Control::Play(true));
    rig.handle.control(Control::Locate(10_000));
    rig.handle.control(Control::Play(false));
    rig.handle.control(Control::Locate(20_000));
    rig.play(2);
    assert_eq!(
        rig.engine.playhead(),
        20_000,
        "the last locate wins and the stop stuck"
    );
    assert!(!rig.engine.playing());
}

/// Panic releases a sounding voice without touching the transport.
///
/// The hung note is otherwise unreachable: the note-off that would end it is an
/// event on a timeline, and the thing that has gone wrong is precisely that
/// nothing is consuming events at that position any more.
#[test]
fn panic_releases_a_hung_note_but_keeps_rolling() {
    let mut rig = Rig::new(&[0.5]);
    rig.load(tracks(1, 1));
    rig.handle.control(Control::Play(true));
    rig.settle();
    assert!(
        (rig.shared().take_peak(NodeId(1)) - 0.5).abs() < 1e-4,
        "the note is sounding"
    );

    rig.handle.control(Control::Panic);
    rig.play(2);
    assert!(rig.releases.load(Ordering::Relaxed) > 0);
    assert_eq!(rig.shared().take_peak(NodeId(1)), 0.0, "silenced");
    assert!(rig.engine.playing(), "and the transport did not stop");
}

/// A control command applies once per callback, not once per block inside it.
///
/// A locate is a thing that happened at a point in time. Applying it to every
/// 512-frame chunk of a long period would jump the transport back several times
/// and leave the playhead short by a whole callback.
#[test]
fn a_long_callback_applies_a_locate_once() {
    let mut rig = Rig::new(&[0.5]);
    rig.load(tracks(1, 1));
    rig.handle.control(Control::Play(true));
    rig.play(1);

    // Four times `max_block`, so `render` chunks it internally.
    let frames = rig.cfg.max_block * 4;
    let (mut l, mut r) = (vec![0.0f32; frames], vec![0.0f32; frames]);
    rig.handle.control(Control::Locate(1_000));
    rig.engine.render(&mut l, &mut r);
    assert_eq!(rig.engine.playhead(), 1_000 + frames as u64);
}

/// A full ring counts the loss rather than hiding it: an uncounted dropped
/// transport command is indistinguishable from a key that never registered.
/// The count is incremented by the *sender*, because the reading end cannot
/// see it happen.
#[test]
fn a_control_the_ring_refused_is_counted() {
    let mut rig = Rig::new(&[0.5]);
    rig.load(tracks(1, 1));
    for _ in 0..10_000 {
        rig.handle.control(Control::Panic);
    }
    let dropped = rig.shared().health().control_dropped;
    assert!(
        dropped > 0,
        "ten thousand commands with nothing draining must overflow the ring"
    );
    rig.play(1);
    rig.handle.control(Control::Panic);
    assert_eq!(
        rig.shared().health().control_dropped,
        dropped,
        "and a drained ring accepts again"
    );
}

// ---------------------------------------------------------------------------
// Telemetry out
// ---------------------------------------------------------------------------

/// The playhead is readable without holding the engine.
#[test]
fn the_playhead_is_published_every_block() {
    let mut rig = Rig::new(&[0.5]);
    let shared = rig.shared();
    rig.load(tracks(1, 1));
    rig.handle.control(Control::Play(true));
    rig.play(3);
    assert_eq!(shared.playhead(), 192);
    assert!(shared.playing());
}

/// Meters name the node they belong to, so a program swap cannot misattribute
/// one.
///
/// Published by index, with a separate view saying what the indices meant, a
/// track would show its neighbour's level between the two arriving. Here the
/// id travels with the level.
#[test]
fn meters_are_published_per_node() {
    let mut rig = Rig::new(&[0.25, 0.75]);
    let shared = rig.shared();
    rig.load(tracks(1, 2));
    rig.handle.control(Control::Play(true));
    rig.settle();

    let mut meters = shared.take_meters();
    meters.sort_by_key(|m| m.node.0);
    assert_eq!(meters.len(), 2);
    assert_eq!(meters[0].node, NodeId(1));
    assert!((meters[0].out.max_peak() - 0.25).abs() < 1e-4);
    assert_eq!(meters[1].node, NodeId(2));
    assert!((meters[1].out.max_peak() - 0.75).abs() < 1e-4);
    // Both channels, and an RMS beside the peak: a steady source settles to
    // an average no higher than its peak.
    assert_eq!(meters[1].out.channels, 2);
    assert!(meters[1].out.rms[0] > 0.0 && meters[1].out.rms[0] <= 0.75 + 1e-4);
    assert_eq!(meters[1].input.channels, 0, "nothing is capturing");
    assert!(
        shared.take_meters().iter().all(|m| m.out.max_peak() == 0.0),
        "reading clears"
    );
}

/// A meter holds the loudest block since it was last read.
///
/// The alternative — the most recent block — means a display polling at frame
/// rate misses every transient shorter than a frame, which is most of them.
#[test]
fn a_peak_survives_until_something_reads_it() {
    let mut rig = Rig::new(&[0.9]);
    let shared = rig.shared();
    rig.load(tracks(1, 1));
    rig.handle.control(Control::Play(true));
    rig.settle();
    // Silence the source and keep rendering: the peak must not decay to it.
    rig.handle.control(Control::Panic);
    rig.play(20);
    assert!((shared.take_peak(NodeId(1)) - 0.9).abs() < 1e-4);
}

/// A node that goes away stops being metered, rather than freezing at its last
/// level.
#[test]
fn removing_a_track_removes_its_meter() {
    let mut rig = Rig::new(&[0.5, 0.5]);
    let shared = rig.shared();
    rig.load(tracks(1, 2));
    rig.handle.control(Control::Play(true));
    rig.play(2);
    assert_eq!(shared.take_meters().len(), 2);

    rig.load(tracks(2, 1));
    rig.play(2);
    let meters = shared.take_meters();
    assert_eq!(meters.len(), 1, "one node, one meter");
    assert_eq!(meters[0].node, NodeId(1));
}

/// The generation of the program actually running comes back, which is how a
/// session knows its edit has been heard — the only synchronisation available
/// once the engine is on the other side of a callback.
#[test]
fn the_running_generation_comes_back() {
    let mut rig = Rig::new(&[0.5]);
    let shared = rig.shared();
    rig.load(tracks(7, 1));
    assert_eq!(shared.health().generation, 0, "published, not yet taken");
    rig.play(1);
    assert_eq!(shared.health().generation, 7);
    assert_eq!(shared.health().swaps, 1);
}

/// A bounce publishes nothing.
///
/// An offline render has no observer and no deadline. Letting it write here
/// would jump the displayed playhead to wherever the bounce reached and leave
/// the loudness reading describing a burst of audio nobody heard.
#[test]
fn an_offline_render_does_not_move_the_meters() {
    let mut rig = Rig::new(&[0.5]);
    let shared = rig.shared();
    rig.load(tracks(1, 1));
    rig.handle.control(Control::Play(true));
    rig.play(2);
    let (before, _) = (shared.playhead(), shared.take_meters());

    let (mut l, mut r) = (Vec::new(), Vec::new());
    rig.engine.render_offline(0, 4_096, &mut l, &mut r);
    assert!(
        l.iter().any(|&s| s != 0.0),
        "the bounce did render something"
    );
    assert_eq!(
        shared.playhead(),
        before,
        "but the live readout did not follow it"
    );
    assert!(shared.take_meters().iter().all(|m| m.out.max_peak() == 0.0));
}

/// Nor does it once the engine is playing to its device again: what the
/// render came to was held by each track until the next block told of it.
#[test]
fn an_offline_render_leaves_nothing_for_the_meters_to_show_afterwards() {
    let mut rig = Rig::new(&[0.5]);
    let shared = rig.shared();
    rig.load(tracks(1, 1));
    rig.play(2);

    let (mut l, mut r) = (Vec::new(), Vec::new());
    rig.engine.render_offline(0, 4_096, &mut l, &mut r);
    assert!(l.iter().any(|&s| s != 0.0), "something was rendered");
    rig.engine.run_out(48_000);
    shared.take_meters();

    rig.play(1);
    let told = shared.take_meters();
    assert!(!told.is_empty());
    assert!(told.iter().all(|m| m.out.max_peak() == 0.0), "{told:?}");
}
