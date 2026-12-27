//! **An old project sounds as it did, through the whole engine**: one for every
//! built-in effect and one for the synth, compiled from a document and played
//! twice, once with the code it had before it learned anything new and once with
//! what it has now. `applause-dsp`'s `unchanged` and `synth_unchanged` hold each
//! of them to that alone; this holds the way the engine and they meet.
//!
//! Bounced after it was played, it is what the old code makes of it from new
//! ([`Anew`]). The old chorus and flanger began a bounce with their LFOs
//! wherever playing had left them, so no two were alike: that is not kept.

#[path = "../../dsp/tests/before/mod.rs"]
mod before;

use applause_session_shared as _;

use std::sync::Arc;

use applause_engine::Source;
use applause_engine::{Cells, Config, Control, Engine, Plugin, ProcId, Program, ProgramUpdate};
use applause_model::automation::{AutomationLane, AutomationTarget};
use applause_model::clip::{AudioSource, Clip};
use applause_model::curve::{BreakpointCurve, Interp};
use applause_model::ids::{ClipId, LaneId, NoteId, ProcessorId, TrackId};
use applause_model::note::Note;
use applause_model::plugin::{PluginInstance, PluginRef};
use applause_model::track::{Track, TrackKind};
use applause_model::Document;
use applause_plugin::{BuiltinId, NoteEvent, ParamInfo, PluginKind, SongPosition};
use applause_session::{compile, Compile, Resources};
use applause_time::MusicalTime;

const SYNTH: ProcessorId = ProcessorId(100);
const EFFECT: ProcessorId = ProcessorId(101);
/// A bar at 120 to the minute.
const LENGTH: usize = 96_000;

struct Nothing;

impl Resources for Nothing {
    fn source(&self, _: &AudioSource) -> Option<Arc<Source>> {
        None
    }
}

fn synth(id: u64, pitches: &[u8]) -> Track {
    let mut t = Track::new(TrackId(id), TrackKind::Midi, format!("t{id}"));
    let plugin = PluginRef::Builtin(BuiltinId::PolySynth);
    t.instrument = Some(PluginInstance::new(ProcessorId(SYNTH.get() * id), plugin));
    let mut c = Clip::new(ClipId(id), MusicalTime::ZERO, MusicalTime::BEAT * 8);
    for (k, &pitch) in pitches.iter().cycle().take(14).enumerate() {
        c.notes.push(Note {
            expression: Default::default(),
            id: NoteId(id * 100 + k as u64),
            pitch,
            start: MusicalTime::note(8) * k as i64,
            len: MusicalTime::note(8 + 8 * (k as u32 % 2)),
            velocity: 0.6 + 0.4 * (k % 3) as f32 / 2.0,
        });
    }
    t.clips.push(c);
    t
}

/// Bass and chords through the effect, or played by it if it is an instrument,
/// with a lane on those of its parameters `lanes` picks: held steps on one,
/// lines on the next.
fn project(id: BuiltinId, knobs: &[ParamInfo], lanes: impl Fn(usize) -> bool) -> Document {
    let mut t = synth(1, &[36, 48, 55, 63]);
    let mut fx = PluginInstance::new(EFFECT, PluginRef::Builtin(id));
    if matches!(id, BuiltinId::Compressor | BuiltinId::Gate) {
        fx.sidechain = Some(TrackId(2));
    }
    match id.kind() {
        PluginKind::Instrument => t.instrument = Some(fx),
        PluginKind::Effect => t.fx.push(fx),
    }
    for (k, info) in knobs.iter().enumerate().filter(|(k, _)| lanes(*k)) {
        let interp = [Interp::Hold, Interp::Linear][k % 2];
        let mut curve = BreakpointCurve::new(info.default.into());
        for n in 0..16 {
            let travel = ((n * 37 + k * 11) % 23) as f32 / 22.0;
            let at = MusicalTime::note(16) * n as i64;
            curve.set(at, info.at(travel).into(), interp);
        }
        let target = AutomationTarget::PluginParam {
            processor: EFFECT,
            param: info.id,
        };
        let mut lane = AutomationLane::new(LaneId(10 + k as u64), target, info.default.into())
            .scaled(info.scale());
        lane.curve = curve;
        t.lanes.push(lane);
    }
    Document {
        tracks: vec![t, synth(2, &[40])].into(),
        ..Document::default()
    }
}

/// What the code before made, made again whenever it is started over: with the
/// knobs where they are, and nothing else of what it has played.
struct Anew {
    make: fn() -> Box<dyn Plugin>,
    now: Box<dyn Plugin>,
    set: Vec<(u32, f32)>,
}

impl Anew {
    fn new(make: fn() -> Box<dyn Plugin>) -> Box<dyn Plugin> {
        Box::new(Self {
            make,
            now: make(),
            set: Vec::new(),
        })
    }
}

impl Plugin for Anew {
    fn kind(&self) -> PluginKind {
        self.now.kind()
    }
    fn name(&self) -> &str {
        self.now.name()
    }
    fn prepare(&mut self, sample_rate: f32, max_block: usize) {
        self.now = (self.make)();
        for &(id, value) in &self.set {
            self.now.set_param(id, value);
        }
        self.now.prepare(sample_rate, max_block);
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], notes: &[NoteEvent]) {
        self.now.process(l, r, notes);
    }
    fn params(&self) -> Vec<ParamInfo> {
        self.now.params()
    }
    fn set_param(&mut self, id: u32, value: f32) {
        self.set.retain(|s| s.0 != id);
        self.set.push((id, value));
        self.now.set_param(id, value);
    }
    fn set_sidechain(&mut self, detector: &[f32]) {
        self.now.set_sidechain(detector);
    }
    fn follows_song(&self) -> bool {
        self.now.follows_song()
    }
    fn set_song(&mut self, song: &[SongPosition]) {
        self.now.set_song(song);
    }
    fn latency(&self) -> u32 {
        self.now.latency()
    }
    fn all_notes_off(&mut self) {
        self.now.all_notes_off();
    }
}

/// Play `program` with `effect` in it, live in blocks of `block` and then as a
/// bounce. The parameters `told` are moved by message meanwhile, as an undo, a
/// preset or a bound controller moves them.
fn play(
    program: &Arc<Program>,
    effect: Box<dyn Plugin>,
    block: usize,
    told: &[ParamInfo],
) -> [Vec<f32>; 4] {
    let cfg = Config {
        max_block: block,
        ..Config::default()
    };
    let (mut engine, mut handle, _worker) = Engine::new(cfg);
    let mut effect = Some(effect);
    let cells = Cells::for_program(
        program,
        &cfg,
        |_| false,
        |id| {
            let mut p = match id.0 == EFFECT.get() {
                true => effect.take().expect("there is one of it"),
                false => applause_dsp::make(BuiltinId::PolySynth),
            };
            p.prepare(cfg.sample_rate, cfg.max_block);
            Some(p)
        },
    );
    let program = Arc::clone(program);
    let sent = handle.publish(ProgramUpdate { program, cells });
    sent.ok().expect("ring has room");
    engine.set_playing(true);
    let (mut l, mut r) = (vec![0.0; LENGTH], vec![0.0; LENGTH]);
    for (k, (l, r)) in l.chunks_mut(block).zip(r.chunks_mut(block)).enumerate() {
        for (i, info) in told.iter().enumerate() {
            if k * block / 4_096 % 3 == i % 3 {
                handle.control(Control::SetParam {
                    proc: ProcId(EFFECT.get()),
                    param: info.id,
                    value: info.at((k * 37 % 101) as f32 / 100.0),
                });
            }
        }
        engine.render(l, r);
    }
    engine.settle();
    let (mut bl, mut br) = (Vec::new(), Vec::new());
    engine.render_offline(0, LENGTH as u64, &mut bl, &mut br);
    [l, r, bl, br]
}

#[test]
fn a_project_with_any_effect_or_the_synth_moving_sounds_as_it_did_live_and_bounced() {
    for (id, old) in before::ALL.into_iter().chain([before::SYNTH]) {
        let knobs = old().params();
        // Every parameter in a lane; then one half in lanes and the other told,
        // both ways about.
        let ways: [fn(usize) -> bool; 3] = [|_| true, |k| k % 2 == 0, |k| k % 2 == 1];
        for lanes in ways {
            let doc = project(id, &knobs, lanes);
            let program = compile(&doc, &Compile::new(48_000, 1, &Nothing)).unwrap();
            let told: Vec<ParamInfo> = (knobs.iter().enumerate())
                .filter(|(k, _)| !lanes(*k))
                .map(|(_, info)| info.clone())
                .collect();
            for block in [64, 256, 512] {
                let was = play(&program, Anew::new(old), block, &told);
                let is = play(&program, applause_dsp::make(id), block, &told);
                let heard = was[0].iter().fold(0.0f32, |m, x| m.max(x.abs()));
                assert!(heard > 0.01, "{id:?}: there is nothing to compare");
                for (what, (was, is)) in ["left", "right", "bounce left", "bounce right"]
                    .iter()
                    .zip(was.iter().zip(&is))
                {
                    assert_eq!(was.len(), is.len());
                    let off = (was.iter().zip(is)).position(|(a, b)| a.to_bits() != b.to_bits());
                    assert_eq!(off, None, "{id:?}, {what}, blocks of {block}");
                }
            }
        }
    }
}
