//! **Everything arrives together**, whatever is late on the way: what is sent somewhere, before
//! the fader or after it, and what an effect is keyed by.
//!
//! One noise goes two ways, and one is taken from the other. If they are a sample apart there
//! is noise left, and if not there is nothing at all.

use applause_engine_shared as _;

use std::collections::{HashSet, VecDeque};
use std::sync::Arc;

use applause_engine::{
    Cells, Config, Engine, MasterPlan, NodeId, NodeSpec, PanLaw, ProcId, ProcSpec, Program,
    ProgramBuilder, ProgramUpdate,
};
use applause_plugin::{NoteEvent, Plugin, PluginKind};

/// The same noise from every one of them, that never comes round.
struct Noise(u64);

impl Plugin for Noise {
    fn kind(&self) -> PluginKind {
        PluginKind::Instrument
    }
    fn prepare(&mut self, _sr: f32, _max: usize) {}
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _e: &[NoteEvent]) {
        for (l, r) in l.iter_mut().zip(r) {
            self.0 += 1;
            let mixed = (self.0.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 29).wrapping_mul(0xBF58_476D);
            *l = (mixed >> 16 & 0xffff) as f32 / 65536.0 - 0.5;
            *r = *l;
        }
    }
    fn name(&self) -> &str {
        "test"
    }
}

/// As late as it says it is.
struct Late(VecDeque<[f32; 2]>);

impl Late {
    fn by(samples: usize) -> Box<dyn Plugin> {
        Box::new(Self(vec![[0.0; 2]; samples].into()))
    }
}

impl Plugin for Late {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }
    fn prepare(&mut self, _sr: f32, _max: usize) {}
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _e: &[NoteEvent]) {
        for (l, r) in l.iter_mut().zip(r) {
            self.0.push_back([*l, *r]);
            [*l, *r] = self.0.pop_front().unwrap();
        }
    }
    fn name(&self) -> &str {
        "test"
    }
}

/// What it gets less what it is keyed by.
struct Less(Vec<f32>);

impl Plugin for Less {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }
    fn prepare(&mut self, _sr: f32, _max: usize) {}
    fn set_sidechain(&mut self, key: &[f32]) {
        self.0 = key.to_vec();
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _e: &[NoteEvent]) {
        for (k, key) in self.0.iter().enumerate() {
            l[k] -= key;
            r[k] -= key;
        }
    }
    fn name(&self) -> &str {
        "test"
    }
}

const NOISE: ProcId = ProcId(1);
const NOISE_TOO: ProcId = ProcId(2);
const LESS: ProcId = ProcId(3);
/// From here on, those that are late by what is over this.
const LATE: u64 = 1000;

fn late(by: u64) -> ProcId {
    ProcId(LATE + by)
}

fn upside_down(mut node: NodeSpec) -> NodeSpec {
    node.polarity = true;
    node
}

fn with(nodes: impl IntoIterator<Item = NodeSpec>, key: Option<NodeId>) -> ProgramBuilder {
    let nodes: Vec<NodeSpec> = nodes.into_iter().collect();
    let mut b = ProgramBuilder::new(1);
    for id in nodes.iter().flat_map(|n| &n.chain) {
        let mut p = ProcSpec::new(*id).plays([NOISE, NOISE_TOO].contains(id));
        if let Some(by) = id.0.checked_sub(LATE) {
            p = p.latency(by as u32);
        }
        b.proc(match (*id == LESS, key) {
            (true, Some(from)) => p.sidechain(from),
            _ => p,
        });
    }
    nodes.into_iter().for_each(|n| {
        b.node(n);
    });
    b.master(MasterPlan { pan_law: PanLaw::ZeroDb, ..MasterPlan::default() });
    b
}

/// How loud what is left is once all faders are where they are to be, in blocks of any size.
fn left(program: Arc<Program>) -> f32 {
    let cfg = Config::default();
    let (mut engine, mut handle, _worker) = Engine::new(cfg);
    let none: HashSet<u64> = HashSet::new();
    let cells = Cells::for_program(&program, &cfg, |id| none.contains(&id.0), |id| {
        Some(match id {
            NOISE | NOISE_TOO => Box::new(Noise(0)),
            LESS => Box::new(Less(Vec::new())),
            ProcId(late) => Late::by((late - LATE) as usize),
        })
    });
    assert!(handle.publish(ProgramUpdate { program, cells }).is_ok());
    let (mut l, mut r, mut most) = ([0.0; 700], [0.0; 700], 0.0f32);
    for k in 0..600usize {
        let n = 1 + k * 211 % 700;
        engine.render(&mut l[..n], &mut r[..n]);
        if k > 300 {
            most = l[..n].iter().fold(most, |m, x| m.max(x.abs()));
        }
    }
    most
}

/// A bus where something late goes, and that is late itself, has the same noise upside down:
/// so the one that goes by it and the one that does not are gone if they are together.
#[test]
fn what_is_sent_arrives_with_what_else_there_is() {
    for pre in [false, true] {
        for (there, bus) in [(500, 300), (0, 300), (500, 0), (77, 1)] {
            let (one, other, aux) = (NodeId(10), NodeId(11), NodeId(12));
            let mut program = with(
                [
                    NodeSpec::new(one).chain([NOISE]).send(aux, 0.0, pre),
                    NodeSpec::new(other).chain([late(there)]).into_node(aux),
                    upside_down(NodeSpec::new(aux).chain([late(bus + 2000)])),
                ],
                None,
            );
            let left = left(program.build().unwrap());
            assert!(left < 1e-4, "before the fader {pre}, {there} and {bus} late: {left}");
        }
    }
}

/// It goes without saying that there is something to hear if it is sent from elsewhere.
#[test]
fn the_noise_is_there_to_begin_with() {
    let mut program = with([NodeSpec::new(NodeId(10)).chain([NOISE])], None);
    assert!(left(program.build().unwrap()) > 0.3);
}

#[test]
fn what_an_effect_is_keyed_by_is_of_the_same_moment() {
    // How late the key is, and how late what is keyed is before and after the instrument's
    // first effect. The key is made after the other by number, or before.
    for (key_late, own) in [(0, 0), (200, 0), (0, 200), (1300, 200), (200, 1300), (5, 6)] {
        for (key, keyed) in [(NodeId(10), NodeId(20)), (NodeId(20), NodeId(10))] {
            let mut program = with(
                [
                    NodeSpec::new(key).chain([NOISE, late(key_late)]).unrouted(),
                    NodeSpec::new(keyed).chain([NOISE_TOO, late(own + 2000), LESS]),
                ],
                Some(key),
            );
            let program = program.build().unwrap();
            let left = left(program);
            assert!(left < 1e-4, "{key_late} and {own} late, {key:?} first: {left}");
        }
    }
}

/// The one that waits for its key is waited for by the rest of the song, and its instrument
/// is played when it always was.
#[test]
fn what_waits_for_its_key_is_waited_for() {
    let (key, keyed, other) = (NodeId(10), NodeId(20), NodeId(30));
    let mut program = with(
        [
            NodeSpec::new(key).chain([late(400)]).unrouted(),
            NodeSpec::new(keyed).chain([NOISE, LESS]),
            NodeSpec::new(other).chain([NOISE_TOO]).send(keyed, -200.0, false),
        ],
        Some(key),
    );
    let program = program.build().unwrap();
    let plan = |id| &program.nodes()[program.node_index(id).unwrap()];
    assert_eq!((plan(keyed).hold, plan(keyed).spent, plan(other).delay), ((1, 400), 400, 400));
    let proc = |id| program.procs().iter().find(|p| p.id == id).unwrap();
    assert_eq!((proc(NOISE).late, proc(LESS).late), (0, 400));
}
