//! **Transport semantics** — what stop, locate and "start a bounce" mean.
//!
//! These are the operations with no signal of their own: they don't change the
//! graph, they change *where it has got to*. Which is why their failures are
//! the quiet kind — a note that never stops, a render that inherits the last
//! one, a bounce of the project as it was two edits ago.

use applause_engine_shared as _;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use applause_engine::*;

/// Holds a level while a note is down and drops it on note-off — so "is a voice
/// still sounding?" is readable straight off the output.
struct Sustain {
    held: usize,
    releases: Arc<AtomicUsize>,
    /// A counter that advances while processing and is cleared **only** by
    /// `prepare` — standing in for the filter memory, delay line or oscillator
    /// phase every real processor carries. Tiny, so it changes no level; but a
    /// bit-exact comparison sees it, which is what makes "did the render start
    /// from a defined state?" answerable.
    carry: f32,
}

impl Plugin for Sustain {
    fn kind(&self) -> PluginKind {
        PluginKind::Instrument
    }
    fn name(&self) -> &str {
        "sustain"
    }
    fn prepare(&mut self, _sr: f32, _b: usize) {
        self.carry = 0.0;
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], notes: &[NoteEvent]) {
        for ev in notes {
            match ev {
                NoteEvent::On { .. } => self.held += 1,
                NoteEvent::Off { .. } => self.held = self.held.saturating_sub(1),
                _ => {}
            }
        }
        let level = if self.held > 0 { 1.0 } else { 0.0 };
        for j in 0..l.len() {
            self.carry = (self.carry + 1.0) % 997.0;
            let sample = level + self.carry * 1e-6;
            l[j] = sample;
            r[j] = sample;
        }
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

/// One node with a sustaining instrument, a note on at 0 and its off far away.
fn holding_note(generation: u64) -> Arc<Program> {
    ProgramBuilder::new(generation)
        .proc(ProcSpec::new(ProcId(1)))
        .node(NodeSpec::new(NodeId(1)).chain([ProcId(1)]).events([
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
        ]))
        .master(flat_master())
        .build()
        .unwrap()
}

struct Rig {
    cfg: Config,
    engine: Engine,
    handle: EngineHandle,
    _worker: DisposalWorker,
    releases: Arc<AtomicUsize>,
    started: bool,
}

impl Rig {
    fn new() -> Self {
        let cfg = Config::default();
        let (engine, handle, worker) = Engine::new(cfg);
        Self {
            cfg,
            engine,
            handle,
            _worker: worker,
            releases: Arc::new(AtomicUsize::new(0)),
            started: false,
        }
    }

    fn load(&mut self, program: Arc<Program>) {
        let carry = self.started;
        let releases = Arc::clone(&self.releases);
        let cells = Cells::for_program(
            &program,
            &self.cfg,
            |_| carry,
            |_| {
                (!carry).then(|| {
                    Box::new(Sustain {
                        held: 0,
                        releases: Arc::clone(&releases),
                        carry: 0.0,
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

    /// Render `blocks` blocks and return the last sample of the last one.
    fn play(&mut self, blocks: usize) -> f32 {
        let (mut l, mut r) = ([0.0f32; 64], [0.0f32; 64]);
        for _ in 0..blocks {
            self.engine.render(&mut l, &mut r);
        }
        l[63]
    }
}

// ---------------------------------------------------------------------------
// A note does not outlive the transport
// ---------------------------------------------------------------------------

/// Pressing stop releases whatever is sounding.
///
/// A note-off is an event on the timeline, and a stopped transport does not
/// consume events — so without an explicit release the note sounds until the
/// transport is rolled past its off, which may be never. The `Plugin` trait
/// documented this contract from the beginning; nothing called it.
#[test]
fn stopping_releases_a_sounding_note() {
    let mut rig = Rig::new();
    rig.load(holding_note(1));
    rig.engine.set_playing(true);
    assert!(rig.play(600) > 0.9, "the note should be sounding");

    rig.engine.set_playing(false);
    assert_eq!(
        rig.releases.load(Ordering::Relaxed),
        1,
        "stop released the voice"
    );
    assert!(
        rig.play(600).abs() < 0.01,
        "and it is silent: the note is not hanging"
    );
}

/// A locate does the same, for the same reason: the jump skips over the offs of
/// everything currently down.
#[test]
fn a_locate_releases_what_was_sounding() {
    let mut rig = Rig::new();
    rig.load(holding_note(1));
    rig.engine.set_playing(true);
    assert!(rig.play(600) > 0.9);

    // Somewhere after the note-on and long before its off, so the re-seeked
    // cursor won't re-trigger it. The note was playing there and is not now,
    // which is the honest answer for a DAW that doesn't chase.
    rig.engine.seek(500_000);
    assert!(
        rig.play(600).abs() < 0.01,
        "the voice did not survive the jump"
    );
}

// ---------------------------------------------------------------------------
// A render can be made independent of what came before it
// ---------------------------------------------------------------------------

/// `settle` puts the engine where it would be if nothing had ever played.
///
/// The observable difference is the fader: a fresh node starts at silence and
/// ramps up, so the first milliseconds of a render are a fade-in that has
/// nothing to do with the mix. After a settle, the first sample is already at
/// the level the fader is set to.
#[test]
fn settle_starts_a_render_at_the_level_the_fader_is_set_to() {
    let mut rig = Rig::new();
    rig.load(holding_note(1));
    rig.engine.set_playing(true);

    // Straight in: the first block is the fade-in, not the mix.
    let (mut l, mut r) = ([0.0f32; 64], [0.0f32; 64]);
    rig.engine.render(&mut l, &mut r);
    assert!(
        l[0].abs() < 0.05,
        "a new node fades in rather than popping: {}",
        l[0]
    );

    let mut rig = Rig::new();
    rig.load(holding_note(1));
    rig.engine.set_playing(true);
    rig.engine.drain_updates();
    rig.engine.settle();
    let (mut l, mut r) = ([0.0f32; 64], [0.0f32; 64]);
    rig.engine.render(&mut l, &mut r);
    assert!(
        l[0] > 0.9,
        "settled, the first sample is already the mix: {}",
        l[0]
    );
}

/// Two offline renders of one program, with a settle in front of each, are
/// identical — which is the property a reference-render regression test needs
/// and the one this whole mechanism exists for.
#[test]
fn settling_makes_two_renders_of_the_same_program_identical() {
    let mut rig = Rig::new();
    rig.load(holding_note(1));

    let render = |rig: &mut Rig| {
        rig.engine.drain_updates();
        rig.engine.seek(0);
        rig.engine.settle();
        let (mut l, mut r) = (Vec::new(), Vec::new());
        rig.engine.render_offline(0, 4_000, &mut l, &mut r);
        l
    };

    let first = render(&mut rig);
    let second = render(&mut rig);
    assert_eq!(
        first, second,
        "a settled render does not depend on the last one"
    );
    assert!(first.iter().any(|s| s.abs() > 0.5), "…and it isn't silence");
}

// ---------------------------------------------------------------------------
// Getting the current program
// ---------------------------------------------------------------------------

/// The engine takes one program per block on purpose. A caller that isn't the
/// audio thread — one about to render offline — needs the newest one, and
/// `drain_updates` is how it says so.
#[test]
fn drain_updates_takes_every_queued_program_at_once() {
    let mut rig = Rig::new();
    rig.load(holding_note(1));
    for generation in 2..=5 {
        rig.load(holding_note(generation));
    }
    assert_eq!(rig.engine.stats().swaps, 0, "nothing has been rendered yet");

    rig.engine.drain_updates();
    assert_eq!(
        rig.engine.stats().swaps,
        5,
        "all five landed without a block"
    );
    assert_eq!(
        rig.engine.program().generation(),
        5,
        "and the newest is the live one"
    );
}

/// Without it, one block is one program — the bound that keeps a callback's
/// worst case flat however fast someone drags a fader.
#[test]
fn a_block_still_takes_at_most_one_program() {
    let mut rig = Rig::new();
    rig.load(holding_note(1));
    for generation in 2..=5 {
        rig.load(holding_note(generation));
    }
    rig.play(1);
    assert_eq!(rig.engine.stats().swaps, 1);
    assert_eq!(rig.engine.program().generation(), 1);
}
