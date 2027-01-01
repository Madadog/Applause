//! **Audition** — a note a pointer is holding down, outside the timeline.
//!
//! Clicking a key in a piano roll has to sound the instrument of the track that
//! roll is editing, and stop when the key is let go. That is the whole feature,
//! and every test here is about one of the three ways it goes wrong silently: a
//! note that reaches the wrong instrument, a note that never stops, and a note
//! that ends up somewhere it was never meant to be — a take, or a bounce.
//!
//! The message is a **level** ([`Control::Audition`]), not a pair of edges, so
//! most of this file is about the edges the engine derives from it: exactly one
//! note-on for a key held over a hundred blocks, an off before the on when the
//! pointer slides to the next key, and the off addressed to the node the
//! pointer *left* rather than the one it arrived at.

use applause_engine_shared as _;

use std::sync::{Arc, Mutex};

use applause_engine::*;

/// An instrument that keeps every event it was handed and counts how often it
/// was hushed, so "who heard what" is readable from the test rather than
/// inferred from a level.
#[derive(Default)]
struct Heard {
    events: Vec<NoteEvent>,
    /// Calls to `all_notes_off` — how a release that emits no event is seen.
    hushed: usize,
}

struct Ears {
    heard: Arc<Mutex<Heard>>,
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
        self.heard.lock().unwrap().events.extend_from_slice(notes);
        l.fill(0.0);
        r.fill(0.0);
    }
    fn all_notes_off(&mut self) {
        self.heard.lock().unwrap().hushed += 1;
    }
}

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

/// What a roll asks for: this pitch, on this node, at the drawing velocity.
fn hold(node: u64, pitch: u8) -> Control {
    Control::Audition(Some(Audition {
        node: NodeId(node),
        pitch,
        velocity: 0.8,
        channel: 0,
    }))
}

const LET_GO: Control = Control::Audition(None);

fn flat_master() -> MasterPlan {
    MasterPlan {
        pan_law: PanLaw::ZeroDb,
        ..MasterPlan::default()
    }
}

/// Two nodes with an instrument each. Node 1 is armed; node 2 is not, and is
/// the one the pointer is over — which is the ordinary case, since the track
/// being edited is rarely the track being recorded.
fn two_tracks() -> Arc<Program> {
    ProgramBuilder::new(1)
        .proc(ProcSpec::new(ProcId(1)))
        .proc(ProcSpec::new(ProcId(2)))
        .node(
            NodeSpec::new(NodeId(1))
                .chain([ProcId(1)])
                .capture(CaptureSpec::armed([0])),
        )
        .node(NodeSpec::new(NodeId(2)).chain([ProcId(2)]))
        .master(flat_master())
        .build()
        .unwrap()
}

struct Rig {
    cfg: Config,
    engine: Engine,
    handle: EngineHandle,
    _worker: DisposalWorker,
    /// What each node's instrument heard, indexed by `ProcId - 1`.
    heard: Vec<Arc<Mutex<Heard>>>,
}

impl Rig {
    fn new() -> Self {
        let cfg = Config::default();
        let (engine, mut handle, worker) = Engine::new(cfg);
        let heard: Vec<Arc<Mutex<Heard>>> = (0..2)
            .map(|_| Arc::new(Mutex::new(Heard::default())))
            .collect();
        let program = two_tracks();
        let cells = cells_for(&program, &cfg, &heard, |_| false);
        handle
            .publish(ProgramUpdate { program, cells })
            .ok()
            .expect("ring has room");
        Self {
            cfg,
            engine,
            handle,
            _worker: worker,
            heard,
        }
    }

    fn control(&mut self, cmd: Control) {
        self.handle.control(cmd);
    }

    fn blocks(&mut self, count: usize) {
        let (mut l, mut r) = ([0.0f32; 64], [0.0f32; 64]);
        for _ in 0..count {
            self.engine.render(&mut l, &mut r);
        }
    }

    /// Publish an *edit*: every processor keeps the instance it is running, as
    /// an ordinary recompile does.
    fn edit(&mut self, program: Arc<Program>) {
        let cells = cells_for(&program, &self.cfg, &self.heard, |_| true);
        self.handle
            .publish(ProgramUpdate { program, cells })
            .ok()
            .expect("ring has room");
    }

    fn heard_by(&self, node: usize) -> Vec<NoteEvent> {
        self.heard[node - 1].lock().unwrap().events.clone()
    }

    fn hushed(&self, node: usize) -> usize {
        self.heard[node - 1].lock().unwrap().hushed
    }
}

fn cells_for(
    program: &Program,
    cfg: &Config,
    heard: &[Arc<Mutex<Heard>>],
    running: impl Fn(NodeId) -> bool,
) -> Cells {
    let ears: Vec<Arc<Mutex<Heard>>> = heard.to_vec();
    Cells::for_program(program, cfg, running, move |p: ProcId| {
        Some(Box::new(Ears {
            heard: Arc::clone(&ears[p.0 as usize - 1]),
        }) as Box<dyn Plugin>)
    })
}

// ---------------------------------------------------------------------------
// Where it goes
// ---------------------------------------------------------------------------

#[test]
fn a_key_held_in_a_roll_sounds_on_the_track_that_roll_is_editing() {
    // The whole feature in one assertion, and note what is *not* in it: the
    // transport is stopped and node 2 is not armed. Both are deliberate. A
    // preview you can only hear by arming a track is a preview that changes
    // what the next take contains, and one you can only hear while rolling is
    // useless for the thing it is for — editing.
    let mut rig = Rig::new();
    rig.control(hold(2, 60));
    rig.blocks(1);

    assert_eq!(rig.heard_by(2), vec![on(60)]);
    assert!(
        rig.heard_by(1).is_empty(),
        "the armed track heard a preview meant for another"
    );
}

#[test]
fn holding_it_does_not_play_it_again() {
    // The level is re-sent every frame a surface draws — sixty times a second
    // — and the engine must hear that as one note still being held. Deriving
    // the note-on from the *change* rather than from the message is what makes
    // that true; acting on each message would be a machine gun.
    let mut rig = Rig::new();
    for _ in 0..30 {
        rig.control(hold(2, 60));
        rig.blocks(1);
    }
    assert_eq!(rig.heard_by(2), vec![on(60)], "a held key retriggered");
}

#[test]
fn a_velocity_that_moves_under_a_held_note_is_the_same_note() {
    // A surface reporting the pointer's velocity as it moves must not restart
    // the note it is already holding. Velocity is read when the note starts.
    let mut rig = Rig::new();
    rig.control(hold(2, 60));
    rig.blocks(1);
    rig.control(Control::Audition(Some(Audition {
        node: NodeId(2),
        pitch: 60,
        velocity: 0.2,
        channel: 0,
    })));
    rig.blocks(1);

    assert_eq!(rig.heard_by(2), vec![on(60)]);
}

#[test]
fn letting_go_stops_it() {
    let mut rig = Rig::new();
    rig.control(hold(2, 60));
    rig.blocks(1);
    rig.control(LET_GO);
    rig.blocks(1);

    assert_eq!(rig.heard_by(2), vec![on(60), off(60)]);
}

#[test]
fn sliding_to_the_next_key_releases_the_one_before_it() {
    // A glissando down a gutter, and the order is the assertion: the off has to
    // come before the on, in the same block, or a run down the keyboard leaves
    // a chord of everything it passed over sounding.
    let mut rig = Rig::new();
    rig.control(hold(2, 60));
    rig.blocks(1);
    rig.control(hold(2, 62));
    rig.blocks(1);

    assert_eq!(rig.heard_by(2), vec![on(60), off(60), on(62)]);
}

#[test]
fn moving_to_another_track_leaves_nothing_ringing_on_the_first() {
    // The off is addressed to the node the pointer *left*. Sending both edges
    // to the node it arrived at would leave the first instrument holding a note
    // nothing will ever end — the hung note this design exists to prevent.
    let mut rig = Rig::new();
    rig.control(hold(1, 60));
    rig.blocks(1);
    rig.control(hold(2, 60));
    rig.blocks(1);

    assert_eq!(rig.heard_by(1), vec![on(60), off(60)]);
    assert_eq!(rig.heard_by(2), vec![on(60)]);
}

#[test]
fn several_levels_between_two_blocks_cost_one_note() {
    // A surface that drew four frames while the audio thread rendered one block
    // has said four things, and only the last of them is true. Resolving the
    // edges per block rather than per message is what keeps the intervening
    // pitches from all sounding for zero samples each.
    let mut rig = Rig::new();
    rig.control(hold(2, 60));
    rig.control(hold(2, 61));
    rig.control(hold(2, 62));
    rig.control(hold(2, 63));
    rig.blocks(1);

    assert_eq!(
        rig.heard_by(2),
        vec![on(63)],
        "a pitch the pointer passed over sounded"
    );
}

// ---------------------------------------------------------------------------
// Where it must not go
// ---------------------------------------------------------------------------

/// One armed node, recording MIDI into a take, with an instrument on it.
fn recording(take: u64) -> Arc<Program> {
    let cap = CaptureSpec::recording([], vec![TakeId(take)]).midi(true);
    ProgramBuilder::new(2)
        .proc(ProcSpec::new(ProcId(1)))
        .proc(ProcSpec::new(ProcId(2)))
        .node(NodeSpec::new(NodeId(1)).chain([ProcId(1)]).capture(cap))
        .node(NodeSpec::new(NodeId(2)).chain([ProcId(2)]))
        .master(flat_master())
        .build()
        .unwrap()
}

#[test]
fn what_a_pointer_clicks_does_not_end_up_in_the_take() {
    // Drawing a note while a pass is running must not put a *second* one in
    // the recording underneath it — a bug findable only by opening the take
    // afterwards and wondering. A preview is not a performance: the tape
    // records what arrives from outside.
    let mut rig = Rig::new();
    rig.edit(recording(7));
    rig.control(Control::Play(true));
    rig.blocks(1);
    rig.control(hold(1, 60)); // the armed, recording node — the worst case
    rig.blocks(4);
    rig.control(LET_GO);
    rig.blocks(1);
    rig.control(Control::Play(false));
    rig.blocks(1);

    // It sounded — this is not a test of a broken audition.
    assert_eq!(rig.heard_by(1), vec![on(60), off(60)]);

    let take = rig
        .handle
        .pop_midi_take()
        .expect("the pass was never delivered");
    assert!(
        take.events.is_empty(),
        "a previewed note was recorded: {:?}",
        take.events
    );
}

#[test]
fn a_bounce_does_not_render_what_was_clicked_while_it_ran() {
    // Same rule as live MIDI: an offline render is of the project, not of
    // whatever the operator's hand was doing while it went past.
    let mut rig = Rig::new();
    rig.control(hold(2, 60));
    rig.engine.drain_control();

    let (mut l, mut r) = (Vec::new(), Vec::new());
    rig.engine.render_offline(0, 512, &mut l, &mut r);
    assert!(rig.heard_by(2).is_empty(), "a bounce rendered a preview");

    // Deferred, not lost: the key is still held, so it sounds the moment the
    // engine is driving a device again. Nothing re-sent it.
    rig.blocks(1);
    assert_eq!(rig.heard_by(2), vec![on(60)]);
}

// ---------------------------------------------------------------------------
// What stops it
// ---------------------------------------------------------------------------

#[test]
fn panic_silences_it_and_it_does_not_come_back() {
    // Panic is the escape hatch for a note nothing else can reach, so a preview
    // that resumed by itself afterwards would make the button a lie — even
    // though the client is still, as far as it knows, holding the key down.
    let mut rig = Rig::new();
    rig.control(hold(2, 60));
    rig.blocks(1);
    rig.control(Control::Panic);
    rig.blocks(4);

    assert_eq!(rig.hushed(2), 1, "panic did not reach the instrument");
    assert_eq!(
        rig.heard_by(2),
        vec![on(60)],
        "the preview came back after a panic"
    );
}

#[test]
fn the_transport_stopping_takes_the_preview_with_it() {
    // Everything that releases every voice releases this one, by the preview
    // being an ordinary voice rather than by a list of transport verbs each
    // remembering to. And, like a panic, it does not re-articulate afterwards:
    // a key held across a loop wrap would otherwise stutter once per wrap.
    let mut rig = Rig::new();
    rig.control(Control::Play(true));
    rig.control(hold(2, 60));
    rig.blocks(1);
    rig.control(Control::Play(false));
    rig.blocks(4);

    assert_eq!(rig.hushed(2), 1);
    assert_eq!(rig.heard_by(2), vec![on(60)]);
}

#[test]
fn pressing_the_key_again_after_a_stop_sounds_it_again() {
    // The other half of the rule above, and the reason it is safe: the client
    // sends a level, so it does not have to know the engine stopped listening.
    // Letting go and pressing again is a change, and a change is heard.
    let mut rig = Rig::new();
    rig.control(hold(2, 60));
    rig.blocks(1);
    rig.control(Control::Play(false));
    rig.blocks(1);
    rig.control(LET_GO);
    rig.blocks(1);
    rig.control(hold(2, 60));
    rig.blocks(1);

    assert_eq!(rig.heard_by(2), vec![on(60), off(60), on(60)]);
}

#[test]
fn an_edit_made_while_a_key_is_held_does_not_cut_it_off() {
    // Previewing *is* editing — the note is held precisely while the other hand
    // changes something — so a program swap must leave it alone. It does
    // because the instrument is the same instance across the swap and the level
    // did not change, which is to say: because nothing here has to do anything.
    let mut rig = Rig::new();
    rig.control(hold(2, 60));
    rig.blocks(1);
    rig.edit(two_tracks());
    rig.blocks(2);

    assert_eq!(rig.heard_by(2), vec![on(60)]);
    assert_eq!(rig.hushed(2), 0, "a recompile hushed a held preview");
}

#[test]
fn a_key_held_on_a_track_that_is_deleted_hangs_nothing() {
    // The off is addressed to a node that is no longer in the program, so it is
    // delivered to nobody — and that is correct, because the instrument it
    // would have reached went with the node. What matters is that the *engine*
    // does not go on believing something is sounding.
    let mut rig = Rig::new();
    rig.control(hold(2, 60));
    rig.blocks(1);

    let alone = ProgramBuilder::new(3)
        .proc(ProcSpec::new(ProcId(1)))
        .node(NodeSpec::new(NodeId(1)).chain([ProcId(1)]))
        .master(flat_master())
        .build()
        .unwrap();
    rig.edit(alone);
    rig.blocks(1);
    rig.control(LET_GO);
    rig.control(hold(1, 64));
    rig.blocks(1);

    assert_eq!(
        rig.heard_by(1),
        vec![on(64)],
        "the next preview did not sound"
    );
    assert_eq!(rig.heard_by(2), vec![on(60)]);
}

#[test]
fn a_line_drawn_on_the_note_is_heard_as_it_changes_and_not_said_again() {
    let mut rig = Rig::new();
    let own = |tuning, modulation| Control::AuditionOwn(Own {
        tuning,
        modulation,
        ..Own::default()
    });
    let says = |pitch, which, value| NoteEvent::Expression {
        frame: 0,
        pitch,
        which,
        value,
    };
    use applause_plugin::NoteExpr::{Modulation, Tuning};
    // Said before there is a note, it waits for one, and comes after its on.
    rig.control(own(2.0, 0.0));
    rig.control(hold(2, 60));
    rig.blocks(3);
    assert_eq!(rig.heard_by(2), [on(60), says(60, Tuning, 2.0)]);
    rig.control(own(3.0, 0.5));
    rig.blocks(3);
    let more = [says(60, Tuning, 3.0), says(60, Modulation, 0.5)];
    assert_eq!(rig.heard_by(2)[2..], more);
    // Another note is struck with nothing of its own, and told what it has.
    rig.control(hold(2, 64));
    rig.blocks(1);
    let next = [off(60), on(64), says(64, Tuning, 3.0), says(64, Modulation, 0.5)];
    assert_eq!(rig.heard_by(2)[4..], next);
    // Back at nothing it is told so, and let go of it is only let go.
    rig.control(own(0.0, 0.0));
    rig.blocks(1);
    rig.control(LET_GO);
    rig.blocks(1);
    let last = [says(64, Tuning, 0.0), says(64, Modulation, 0.0), off(64)];
    assert_eq!(rig.heard_by(2)[8..], last);
}

#[test]
fn notes_of_a_chord_can_each_be_off_their_keys() {
    use applause_engine::Tunes;
    let mut rig = Rig::new();
    let says = |pitch, value| NoteEvent::Expression {
        frame: 0,
        pitch,
        which: applause_plugin::NoteExpr::Tuning,
        value,
    };
    let own = |tuning, tunes: &[(u8, f32)]| Control::AuditionOwn(Own {
        tuning,
        tunes: Tunes::new(tunes.iter().copied()),
        ..Own::default()
    });
    rig.control(own(0.0, &[(64, -0.14), (67, 0.02)]));
    rig.control(Control::AuditionWith(With::of(&[64, 67])));
    rig.control(hold(2, 60));
    rig.blocks(1);
    let first = [on(60), on(64), on(67), says(64, -0.14), says(67, 0.02)];
    assert_eq!(rig.heard_by(2), first);
    // Only what changes is said again.
    rig.control(own(0.0, &[(64, -0.14)]));
    rig.blocks(1);
    assert_eq!(rig.heard_by(2)[5..], [says(67, 0.0)]);
}
