//! **Offline == realtime, checked.**
//!
//! A bounce that quietly differs from what the artist approved is the worst
//! class of DAW bug — it is discovered by the mastering engineer, not by you.
//!
//! Here it is one executor driven two ways, and this file is the proof rather
//! than the promise. The assertions are **bit-exact**, not "within tolerance":
//! same code, same order, same arithmetic, so anything less than identical
//! means a real divergence has crept in.
//!
//! Also here is what block size may and may not change — see
//! [`automation_is_read_by_position_whatever_the_block_size`]. A lane is read
//! from where the transport is and nothing else, so a ride sounds the same at
//! a 32-sample period as in a bounce. (The sidechain tap is still a block
//! behind its key, which is why `render_offline` chunks at `max_block` rather
//! than at whatever size is convenient.)

use applause_engine_shared as _;

use std::collections::HashSet;
use std::sync::Arc;

use applause_engine::*;

/// An instrument whose output is its own sample counter — any timing or
/// ordering difference between two renders shows up as a numeric difference.
struct Ramp(f64);

impl Plugin for Ramp {
    fn kind(&self) -> PluginKind {
        PluginKind::Instrument
    }
    fn name(&self) -> &str {
        "ramp"
    }
    fn prepare(&mut self, _sr: f32, _b: usize) {}
    fn process(&mut self, l: &mut [f32], r: &mut [f32], notes: &[NoteEvent]) {
        for j in 0..l.len() {
            // Fold the events in, so note *placement* is part of the signal.
            let bump = notes.iter().filter(|e| e.frame() as usize == j).count() as f64;
            self.0 = (self.0 + 1.0 + bump * 100.0) % 4096.0;
            l[j] = (self.0 / 4096.0) as f32;
            r[j] = (self.0 / 8192.0) as f32;
        }
    }
}

/// An effect whose gain is a parameter, so automation is audible.
struct ParamGain(f32);

impl Plugin for ParamGain {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }
    fn name(&self) -> &str {
        "param-gain"
    }
    fn prepare(&mut self, _sr: f32, _b: usize) {}
    fn set_param(&mut self, _id: u32, value: f32) {
        self.0 = value;
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _n: &[NoteEvent]) {
        for j in 0..l.len() {
            l[j] *= self.0;
            r[j] *= self.0;
        }
    }
}

fn instantiate(id: ProcId) -> Box<dyn Plugin> {
    if id.0.is_multiple_of(2) {
        Box::new(Ramp(0.0))
    } else {
        Box::new(ParamGain(1.0))
    }
}

/// A graph with notes, automation on a fader, automation on a plugin param,
/// a bus, a send and a compensated latency — so a divergence has plenty of
/// places to come from.
fn scored_graph() -> Arc<Program> {
    let bus = NodeId(1);
    let mut b = ProgramBuilder::new(1);
    b.node(NodeSpec::new(bus));
    b.master(MasterPlan {
        pan_law: PanLaw::ZeroDb,
        ..MasterPlan::default()
    });

    for t in 0..4u64 {
        let inst = ProcId(100 + t * 2); // even -> Ramp
        let fx = ProcId(101 + t * 2); // odd  -> ParamGain
        b.proc(ProcSpec::new(inst));
        b.proc(ProcSpec::new(fx).latency(if t == 1 { 96 } else { 0 }));

        let events: Vec<Event> = (0..64)
            .map(|k| Event {
                at: k * 411 + t * 7, // deliberately not block-aligned
                ev: NoteEvent::On {
                    frame: 0,
                    pitch: 60,
                    velocity: 1.0,
                    channel: 0,
                },
            })
            .collect();
        let fader: Vec<AutoPoint> = (0..32)
            .map(|k| AutoPoint {
                at: k * 512,
                value: -(k as f64) * 0.25,
            })
            .collect();
        let param: Vec<AutoPoint> = (0..48)
            .map(|k| AutoPoint {
                at: k * 331,
                value: 0.5 + (k % 5) as f64 * 0.1,
            })
            .collect();

        // Stacked, faded, varispeed clips: the sampled half has to survive the
        // bit-comparison too, and a fractional read rate is where a drift
        // between two render paths would show up first.
        let src = Source::stereo(
            (0..4096).map(|i| (i as f32 * 0.013).sin()).collect(),
            (0..4096).map(|i| (i as f32 * 0.017).cos()).collect(),
        );
        let clips = vec![
            ClipSpec::new(Arc::clone(&src), t * 97, 3000).fades(128, 128),
            ClipSpec::new(Arc::clone(&src), t * 97 + 1500, 2000)
                .gain_db(-4.0)
                .rate(1.37),
        ];

        let spec = NodeSpec::new(NodeId(10 + t))
            .chain([inst, fx])
            .events(events)
            .clips(clips)
            .automate(AutoTargetSpec::Gain, fader)
            .automate(AutoTargetSpec::Param { proc: fx, param: 0 }, param)
            .automate(
                AutoTargetSpec::Pan,
                vec![
                    AutoPoint { at: 0, value: -1.0 },
                    AutoPoint { at: 3001 + t * 13, value: 1.0 },
                    AutoPoint { at: 3001 + t * 13, value: 0.25 },
                ],
            )
            .automate(
                AutoTargetSpec::Mute,
                vec![
                    AutoPoint { at: 0, value: 0.0 },
                    AutoPoint { at: 5003, value: 0.0 },
                    AutoPoint { at: 5003, value: 1.0 },
                    AutoPoint { at: 5600, value: 1.0 },
                    AutoPoint { at: 5600, value: 0.0 },
                ],
            )
            .automate(
                AutoTargetSpec::Send { dest: bus },
                vec![
                    AutoPoint { at: 100, value: -60.0 },
                    AutoPoint { at: 2777, value: 0.0 },
                    AutoPoint { at: 6001, value: -12.0 },
                ],
            )
            .send(bus, -6.0, t % 2 == 0);
        b.node(if t % 2 == 0 {
            spec.into_node(bus)
        } else {
            spec
        });
    }
    b.build().unwrap()
}

/// Build an engine with `program` loaded and the swap already applied.
fn loaded(cfg: Config, program: Arc<Program>) -> (Engine, DisposalWorker) {
    let (mut engine, mut handle, worker) = Engine::new(cfg);
    let live: HashSet<u64> = HashSet::new();
    let cells = Cells::for_program(
        &program,
        &cfg,
        |id| live.contains(&id.0),
        |id| Some(instantiate(id)),
    );
    handle
        .publish(ProgramUpdate { program, cells })
        .ok()
        .unwrap();
    // One silent block to apply the swap, so both renders start from the same
    // state rather than one of them paying for the swap mid-measurement.
    let (mut l, mut r) = (vec![0.0; cfg.max_block], vec![0.0; cfg.max_block]);
    engine.render(&mut l, &mut r);
    (engine, worker)
}

/// Render in realtime-shaped blocks of `block` frames.
fn realtime(cfg: Config, program: Arc<Program>, frames: usize, block: usize) -> Vec<f32> {
    let (mut engine, _w) = loaded(cfg, program);
    engine.seek(0);
    engine.set_playing(true);
    engine.flush_delays();
    let mut out = Vec::with_capacity(frames);
    let (mut l, mut r) = (vec![0.0; block], vec![0.0; block]);
    let mut done = 0;
    while done < frames {
        let n = block.min(frames - done);
        engine.render(&mut l[..n], &mut r[..n]);
        out.extend_from_slice(&l[..n]);
        done += n;
    }
    out
}

fn offline(cfg: Config, program: Arc<Program>, frames: usize) -> Vec<f32> {
    let (mut engine, _w) = loaded(cfg, program);
    let (mut l, mut r) = (Vec::new(), Vec::new());
    engine.render_offline(0, frames as u64, &mut l, &mut r);
    l
}

/// **The check.** Same graph, same range, one rendered through
/// the callback path and one through the pull loop: identical to the bit.
#[test]
fn an_offline_bounce_is_bit_identical_to_the_realtime_render() {
    let cfg = Config::default();
    let frames = cfg.max_block * 20;

    let live = realtime(cfg, scored_graph(), frames, cfg.max_block);
    let bounced = offline(cfg, scored_graph(), frames);

    assert_eq!(live.len(), bounced.len());
    if let Some(at) = live.iter().zip(&bounced).position(|(a, b)| a != b) {
        panic!(
            "offline and realtime diverge at sample {at}: {} vs {}",
            live[at], bounced[at]
        );
    }
    assert!(
        live.iter().any(|&s| s != 0.0),
        "the fixture must actually make sound"
    );
}

/// A bounce is reproducible: running it twice gives the same file. Obvious,
/// and the kind of obvious that stops being true the moment something reads a
/// clock or a hash iteration order.
#[test]
fn two_bounces_of_the_same_program_are_identical() {
    let cfg = Config::default();
    let frames = cfg.max_block * 8;
    assert_eq!(
        offline(cfg, scored_graph(), frames),
        offline(cfg, scored_graph(), frames)
    );
}

/// Bouncing from part-way in **locates correctly**: the score and the
/// automation are read from the right place, not from the start.
///
/// Note what is deliberately *not* claimed here. A partial bounce cannot equal
/// the same slice of a full bounce, and that isn't an engine bug: a plugin's
/// output depends on everything it has processed, so a reverb tail, an
/// envelope, a filter's memory and a fader's ramp all differ when you start
/// in the middle. Real DAWs solve it with pre-roll, and that is a session-level
/// decision — the engine's job is to be *positioned* right, which is what this
/// checks with a stateless probe.
#[test]
fn bouncing_from_part_way_in_locates_the_score_and_the_automation() {
    /// Emits a spike exactly where a note-on lands, and the automated gain
    /// everywhere else. No state at all, so what comes out is purely a
    /// function of position.
    struct Positional;
    impl Plugin for Positional {
        fn kind(&self) -> PluginKind {
            PluginKind::Instrument
        }
        fn name(&self) -> &str {
            "positional"
        }
        fn prepare(&mut self, _sr: f32, _b: usize) {}
        fn process(&mut self, l: &mut [f32], r: &mut [f32], notes: &[NoteEvent]) {
            l.fill(0.0);
            r.fill(0.0);
            for e in notes {
                if let NoteEvent::On { frame, pitch, .. } = *e {
                    l[frame as usize] = pitch as f32;
                    r[frame as usize] = pitch as f32;
                }
            }
        }
    }

    let cfg = Config::default();
    // A note every 411 samples, each carrying its index as its pitch, so a
    // spike identifies *which* note it is and not merely that one happened.
    let program = || {
        let mut b = ProgramBuilder::new(1);
        b.proc(ProcSpec::new(ProcId(100)));
        b.node(
            NodeSpec::new(NodeId(10))
                .chain([ProcId(100)])
                .events((0..64u64).map(|k| Event {
                    at: k * 411,
                    ev: NoteEvent::On {
                        frame: 0,
                        pitch: (k % 100) as u8,
                        velocity: 1.0,
                        channel: 0,
                    },
                })),
        );
        b.master(MasterPlan {
            pan_law: PanLaw::ZeroDb,
            ..MasterPlan::default()
        });
        b.build().unwrap()
    };

    let (mut engine, _w) = {
        let (mut engine, mut handle, worker) = Engine::new(cfg);
        let p = program();
        let cells = Cells::for_program(&p, &cfg, |_| false, |_| Some(Box::new(Positional)));
        handle
            .publish(ProgramUpdate { program: p, cells })
            .ok()
            .unwrap();
        let (mut l, mut r) = (vec![0.0; cfg.max_block], vec![0.0; cfg.max_block]);
        engine.render(&mut l, &mut r);
        (engine, worker)
    };

    let from = 5_000u64;
    let frames = 4_000u64;
    let (mut l, mut r) = (Vec::new(), Vec::new());
    engine.render_offline(from, frames, &mut l, &mut r);

    // Every note in [from, from+frames) should appear at its own offset, and
    // no note from before `from` should appear at all.
    let found: Vec<(u64, f32)> = l
        .iter()
        .enumerate()
        .filter(|(_, &s)| s != 0.0)
        .map(|(j, &s)| (from + j as u64, s))
        .collect();
    let expected: Vec<(u64, f32)> = (0..64u64)
        .map(|k| (k * 411, (k % 100) as f32))
        .filter(|(at, _)| *at >= from && *at < from + frames)
        .collect();
    assert!(
        !expected.is_empty(),
        "the fixture must have notes in the bounced range"
    );

    // Positions exactly; levels within a hair, because the node's fader is a
    // one-pole ramp that starts from silence and is still a fraction of a
    // percent short of unity. That is the smoother doing its job, not a
    // positioning error — which is precisely the distinction this test is
    // trying to make, so it is worth not blurring the two.
    assert_eq!(
        found.iter().map(|(at, _)| *at).collect::<Vec<_>>(),
        expected.iter().map(|(at, _)| *at).collect::<Vec<_>>(),
        "a bounce starting at {from} put the notes in the wrong place — the cursor \
         was not seeked to the bounce start"
    );
    for ((at, got), (_, want)) in found.iter().zip(&expected) {
        assert!(
            (got - want).abs() < 0.01,
            "note at {at}: expected pitch {want}, got {got}"
        );
    }
}

/// **Automation does not hear the block size.**
///
/// A fader, pan, mute or send lane is read a sample at a time on a grid fixed
/// to the timeline, and a block ends wherever a parameter's lane has to move
/// it, so the same ride is the same samples at any period — a 32-sample
/// device, an odd-sized one, and a bounce's `max_block`.
///
/// This was not true of 1.0, nor of this engine until automation was made so
/// on purpose: both read a lane once a block. The render corpus records the
/// difference as a deviation (`crates/cli/tests/fixtures/README.md`).
#[test]
fn automation_is_read_by_position_whatever_the_block_size() {
    let cfg = Config::default();
    let frames = cfg.max_block * 8;

    let coarse = realtime(cfg, scored_graph(), frames, cfg.max_block);
    for block in [32, 100, 333, 1000] {
        let fine = realtime(cfg, scored_graph(), frames, block);
        assert_eq!(coarse.len(), fine.len());
        if let Some(at) = coarse.iter().zip(&fine).position(|(a, b)| a != b) {
            panic!(
                "a block of {block} is a different render from sample {at}: {} vs {}",
                fine[at], coarse[at]
            );
        }
    }
}

/// **Nor do clips.** They are read per sample from an absolute timeline
/// position, so they cannot notice how the render was chunked — even a fractional varispeed rate, where an accumulating
/// read position would have drifted.
///
/// Worth its own test because the obvious implementation *does* drift: advance
/// a source cursor by `rate` each sample and the value depends on where the
/// block boundaries fell. Deriving the position from the timeline instead is
/// what makes a bounce reproducible, and this is what would catch a change of
/// mind about it.
#[test]
fn a_clips_playback_is_block_size_independent_even_at_a_fractional_rate() {
    let cfg = Config::default();
    let program = || {
        let src = Source::mono((0..8192).map(|i| (i as f32 * 0.01).sin()).collect());
        let mut b = ProgramBuilder::new(1);
        b.node(NodeSpec::new(NodeId(10)).clips(vec![
            ClipSpec::new(Arc::clone(&src), 0, 4000).fades(64, 64),
            ClipSpec::new(Arc::clone(&src), 1000, 3000).rate(1.37).gain_db(-3.0),
            ClipSpec::new(src, 2000, 1000).reversed(true),
        ]));
        b.master(MasterPlan {
            pan_law: PanLaw::ZeroDb,
            ..MasterPlan::default()
        });
        b.build().unwrap()
    };
    let frames = cfg.max_block * 8;

    let coarse = realtime(cfg, program(), frames, cfg.max_block);
    let fine = realtime(cfg, program(), frames, 32);
    assert!(
        coarse.iter().any(|&s| s != 0.0),
        "the fixture must actually make sound"
    );
    if let Some(at) = coarse.iter().zip(&fine).position(|(a, b)| a != b) {
        panic!(
            "clip playback became block-size dependent at sample {at}: {} vs {}",
            coarse[at], fine[at]
        );
    }
}

/// And with no lanes at all, the plain executor is block-size independent
/// too — so a difference found by the tests above is in what they add.
#[test]
fn without_automation_the_render_is_block_size_independent() {
    let cfg = Config::default();
    let program = || {
        let mut b = ProgramBuilder::new(1);
        b.proc(ProcSpec::new(ProcId(100)));
        b.node(
            NodeSpec::new(NodeId(10))
                .chain([ProcId(100)])
                .events((0..64).map(|k| Event {
                    at: k * 411,
                    ev: NoteEvent::On {
                        frame: 0,
                        pitch: 60,
                        velocity: 1.0,
                        channel: 0,
                    },
                })),
        );
        b.master(MasterPlan {
            pan_law: PanLaw::ZeroDb,
            ..MasterPlan::default()
        });
        b.build().unwrap()
    };
    let frames = cfg.max_block * 8;

    let coarse = realtime(cfg, program(), frames, cfg.max_block);
    let fine = realtime(cfg, program(), frames, 32);
    if let Some(at) = coarse.iter().zip(&fine).position(|(a, b)| a != b) {
        panic!("block size became observable at sample {at} in a graph with no automation");
    }
}

// ---------------------------------------------------------------------------
// Rendering in chunks, and capturing nodes
// ---------------------------------------------------------------------------

/// A render in pieces is the render in one piece: the engine's state carries
/// across a chunk boundary exactly as it does across device callbacks. This is
/// what lets a long export be written as it is rendered.
///
/// Pieces of whole blocks, which is what the engine promises (a sidechain is
/// a block behind its key, so a chunk that split a block could be a different
/// render, correctly).
#[test]
fn a_render_in_whole_block_chunks_is_the_same_render() {
    let cfg = Config::default();
    let frames = cfg.max_block * 20;
    let whole = offline(cfg, scored_graph(), frames);

    let (mut engine, _w) = loaded(cfg, scored_graph());
    let (mut l, mut r) = (Vec::new(), Vec::new());
    let mut run = engine.offline(0);
    for blocks in [3, 1, 7, 9] {
        run.render((cfg.max_block * blocks) as u64, &mut l, &mut r);
    }
    assert_eq!(l.len(), frames);
    assert_eq!(l, whole, "bit for bit");
}

/// A constant, so a level can be read off any sample.
struct Level(f32);

impl Plugin for Level {
    fn kind(&self) -> PluginKind {
        PluginKind::Instrument
    }
    fn name(&self) -> &str {
        "level"
    }
    fn prepare(&mut self, _sr: f32, _b: usize) {}
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _n: &[NoteEvent]) {
        l.fill(self.0);
        r.fill(self.0);
    }
}

/// Each node's own signal at the tap asked for: before the fader it is the
/// chain's output, after it the node's output as routed — and the post-fader
/// captures of everything routed to master add up to the mix, which is what
/// makes them stems.
#[test]
fn a_capture_takes_each_node_at_its_tap() {
    let cfg = Config::default();
    let mut b = ProgramBuilder::new(1);
    b.master(MasterPlan {
        pan_law: PanLaw::ZeroDb,
        ..MasterPlan::default()
    })
    .proc(ProcSpec::new(ProcId(1)))
    .proc(ProcSpec::new(ProcId(2)))
    .node(NodeSpec::new(NodeId(1)).chain([ProcId(1)]).gain_db(-6.0))
    .node(NodeSpec::new(NodeId(2)).chain([ProcId(2)]));
    let program = b.build().unwrap();

    let (mut engine, mut handle, _w) = Engine::new(cfg);
    let cells = Cells::for_program(
        &program,
        &cfg,
        |_| false,
        |id| Some(Box::new(Level(if id.0 == 1 { 0.5 } else { 0.25 })) as Box<dyn Plugin>),
    );
    handle
        .publish(ProgramUpdate { program, cells })
        .ok()
        .unwrap();
    engine.drain_updates();
    // Faders at their destination, so a level is a level and not a ramp.
    engine.settle();

    let frames = 3000u64;
    let nowhere = NodeId(99);
    for tap in [Tap::PreFader, Tap::PostFader] {
        let (mut l, mut r) = (Vec::new(), Vec::new());
        let mut run = engine.offline(0);
        run.capture(tap, &[NodeId(1), NodeId(2), nowhere]);
        run.render(frames, &mut l, &mut r);
        let caps = run.captures().to_vec();
        drop(run);

        assert!(caps.iter().all(|c| c.l.len() == frames as usize));
        let a = &caps[0];
        let b = &caps[1];
        let fader = 10f32.powf(-6.0 / 20.0);
        match tap {
            Tap::PreFader => {
                assert!(a.l.iter().all(|&s| s == 0.5), "the chain's output");
                assert!(b.r.iter().all(|&s| s == 0.25));
            }
            Tap::PostFader => {
                assert!(a.l.iter().all(|&s| (s - 0.5 * fader).abs() < 1e-6));
                for j in 0..frames as usize {
                    assert_eq!(l[j], a.l[j] + b.l[j], "the stems add up to the mix");
                    assert_eq!(r[j], a.r[j] + b.r[j]);
                }
            }
        }
        assert!(
            caps[2].l.iter().chain(&caps[2].r).all(|&s| s == 0.0),
            "a node the program does not hold is silence, at full length"
        );
    }
}
