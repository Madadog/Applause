//! **The allocation gate, with an empty allowlist.**
//!
//! Every assertion in this file is `assert_eq!(report.count, 0)` — not
//! "small", not "amortized" — including the ones that swap the whole graph out
//! mid-block. That is what the compiled-`Program` design buys.
//!
//! Two rules for the harness:
//!
//! * **Nothing of the harness's own may be inside the counted region**, or a
//!   buffer it allocates is reported as the *engine's* cost.
//! * **Counters are thread-local**, so these tests run under the default
//!   `cargo test` parallelism and the disposal thread's `drop`s — which do
//!   free memory, on purpose, off this thread — cannot be mistaken for ours.

use std::collections::HashSet;
use std::sync::{Arc, OnceLock};

use applause_engine::*;
use applause_rt::alloc::{count_allocs, AllocReport, CountingAllocator};

#[global_allocator]
static ALLOC: CountingAllocator = CountingAllocator::system();

/// A silent, stateless effect — enough to be a real processor in a chain
/// without any of its own behaviour clouding the measurement.
struct Nop;

impl Plugin for Nop {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }
    fn name(&self) -> &str {
        "nop"
    }
    fn prepare(&mut self, _sr: f32, _b: usize) {}
    fn process(&mut self, _l: &mut [f32], _r: &mut [f32], _n: &[NoteEvent]) {}
}

/// An instrument that writes a constant, so events and chains are exercised.
struct Tone;

impl Plugin for Tone {
    fn kind(&self) -> PluginKind {
        PluginKind::Instrument
    }
    fn name(&self) -> &str {
        "tone"
    }
    fn prepare(&mut self, _sr: f32, _b: usize) {}
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _n: &[NoteEvent]) {
        l.fill(0.25);
        r.fill(0.25);
    }
}

#[track_caller]
fn assert_none(what: &str, report: AllocReport) {
    println!("  {what}: {report}");
    assert_eq!(
        report.count, 0,
        "{what} allocated on the audio thread: {report}.\n\
         This crate's allowlist is empty and stays empty. Whatever needs \
         allocating belongs in the compiler, not here.",
    );
}

/// Stands in for the session: tracks live ids so `Cells` can be built with
/// holes where the engine is already running something.
struct Compiler {
    cfg: Config,
    live_nodes: HashSet<u64>,
    live_procs: HashSet<u64>,
}

impl Compiler {
    fn new(cfg: Config) -> Self {
        Self {
            cfg,
            live_nodes: HashSet::new(),
            live_procs: HashSet::new(),
        }
    }

    fn update(&mut self, program: Arc<Program>) -> ProgramUpdate {
        let cells = Cells::for_program(
            &program,
            &self.cfg,
            |id| self.live_nodes.contains(&id.0),
            |id| {
                (!self.live_procs.contains(&id.0)).then(|| -> Box<dyn Plugin> {
                    if id.0 % 2 == 0 {
                        Box::new(Tone)
                    } else {
                        Box::new(Nop)
                    }
                })
            },
        );
        self.live_nodes = program.nodes().iter().map(|n| n.id.0).collect();
        self.live_procs = program.procs().iter().map(|p| p.id.0).collect();
        ProgramUpdate { program, cells }
    }
}

/// A stereo source, shared by every clip in the fixture. Built once and cloned
/// by `Arc`, which is the point being made: recompiling a program that
/// references a recording must not copy its samples.
fn source() -> Arc<Source> {
    static SRC: OnceLock<Arc<Source>> = OnceLock::new();
    Arc::clone(SRC.get_or_init(|| Source::stereo(vec![0.1; 8192], vec![-0.1; 8192])))
}

/// A graph shaped like something someone would actually build, and
/// deliberately exercising every path the executor has: an instrument and an
/// effect per track, half routed through a bus and half straight to master,
/// aux sends both pre and post fader, a reverb return keyed off a sidechain,
/// VCA-scaled faders, automation on gain, pan and a plugin parameter, reported
/// latency so the PDC delay lines are live, and a stack of overlapping audio
/// clips including a varispeed one so both the 1:1 and the interpolating read
/// are measured.
///
/// Every one of those is a place a `Vec` could quietly appear, which is why
/// they are all inside the measured region rather than in a simpler fixture.
fn graph(generation: u64, tracks: u64, events_per_track: usize) -> Arc<Program> {
    graph_at(120.0, generation, tracks, events_per_track)
}

/// The same in a song of this tempo.
fn graph_at(
    tempo: f64,
    generation: u64,
    tracks: u64,
    events_per_track: usize,
) -> Arc<Program> {
    let bus = NodeId(1);
    let aux = NodeId(2);
    let vca = NodeId(3);
    let mut b = ProgramBuilder::new(generation);
    let stretch = SongStretch {
        start: 0,
        beat: 0.0,
        tempo,
        meter: (4, 4),
        bar: 0,
        bar_start: 0.0,
    };
    b.song(SongMap::new(48_000, 1920, vec![stretch]));
    b.node(NodeSpec::new(bus));
    b.node(NodeSpec::new(aux));
    b.node(NodeSpec::new(vca).unrouted().gain_db(-3.0));

    for t in 0..tracks {
        let inst = ProcId(1000 + t * 2);
        let fx = ProcId(1001 + t * 2);
        b.proc(ProcSpec::new(inst));
        b.proc(
            // A third of the effects are latent, so the compiler has real PDC
            // to plan and the delay lines actually run.
            ProcSpec::new(fx)
                .latency(if t % 3 == 0 {
                    64 * (t as u32 % 5 + 1)
                } else {
                    0
                })
                // ...and a third key off the bus, so `set_sidechain` is on the
                // measured path too.
                .sidechain(if t % 3 == 1 { bus } else { aux }),
        );
        // Every other one is not in twelve equal steps, which makes two events
        // of every note.
        let tuned = (t % 2 == 1).then(|| {
            let steps = 12.0 / 19.0;
            Arc::new(Tuned::new(|k| Some(60.0 + (f32::from(k) - 60.0) * steps)))
        });
        let events: Vec<Event> = (0..events_per_track)
            .map(|k| Event {
                at: (k as u64) * 512,
                ev: NoteEvent::On {
                    frame: 0,
                    pitch: 60,
                    velocity: 1.0,
                    channel: 0,
                },
            })
            .collect();
        // Dense automation on the fader, the pan and a plugin parameter, so
        // every lane kind is evaluated on the measured path.
        let fader: Vec<AutoPoint> = (0..256u64)
            .map(|k| AutoPoint {
                at: k * 257,
                value: -((k % 24) as f64),
            })
            .collect();
        let pan: Vec<AutoPoint> = (0..128)
            .map(|k| AutoPoint {
                at: k * 611,
                value: (k % 3) as f64 - 1.0,
            })
            .collect();
        let param: Vec<AutoPoint> = (0..512)
            .map(|k| AutoPoint {
                at: k * 97,
                value: (k % 7) as f64 / 7.0,
            })
            .collect();

        // A stack that genuinely overlaps, so flattening has work to do and the
        // per-block span search runs over more than one entry.
        let base = t * 373;
        let clips = vec![
            ClipSpec::new(source(), base, 2048).fades(64, 64),
            ClipSpec::new(source(), base + 1024, 2048).gain_db(-3.0),
            ClipSpec::new(source(), base + 3000, 1024).rate(1.5),
            ClipSpec::new(source(), base + 3500, 512).muted(true),
            ClipSpec::new(source(), base + 4096, 1024).reversed(true),
        ];

        let spec = NodeSpec::new(NodeId(100 + t))
            .chain([inst, fx])
            .events(events)
            .clips(clips)
            .vca(vca)
            .tuned(tuned)
            .send(aux, -12.0, t % 2 == 0) // alternating pre- and post-fader
            .automate(AutoTargetSpec::Gain, fader)
            .automate(AutoTargetSpec::Pan, pan)
            .automate(AutoTargetSpec::Param { proc: fx, param: 0 }, param);
        b.node(if t % 2 == 0 {
            spec.into_node(bus)
        } else {
            spec
        });
    }
    b.build().unwrap()
}

fn pump(engine: &mut Engine, l: &mut [f32], r: &mut [f32], blocks: usize) {
    for _ in 0..blocks {
        engine.render(l, r);
    }
}

/// **Steady playback.** The baseline every other assertion here builds on.
#[test]
fn rendering_does_not_allocate() {
    let cfg = Config::default();
    let (mut engine, mut handle, _w) = Engine::new(cfg);
    let mut c = Compiler::new(cfg);
    let (mut l, mut r) = (vec![0.0; 256], vec![0.0; 256]);

    handle.publish(c.update(graph(1, 16, 64))).ok().unwrap();
    engine.set_playing(true);
    pump(&mut engine, &mut l, &mut r, 32); // warm up: land the program

    let (_, report) = count_allocs(|| pump(&mut engine, &mut l, &mut r, 512));
    assert_none(
        "512 blocks, 16 tracks, 32 processors, sends + sidechains + PDC",
        report,
    );
}

/// **The one that matters.** A whole-graph swap, applied inside the callback:
/// the entire graph is replaced — different node set, different processor
/// set, new routing — for nothing.
#[test]
fn swapping_the_whole_graph_does_not_allocate() {
    let cfg = Config::default();
    let (mut engine, mut handle, _w) = Engine::new(cfg);
    let mut c = Compiler::new(cfg);
    let (mut l, mut r) = (vec![0.0; 256], vec![0.0; 256]);

    handle.publish(c.update(graph(1, 16, 64))).ok().unwrap();
    engine.set_playing(true);
    pump(&mut engine, &mut l, &mut r, 32);

    // Build the update OUTSIDE the region: the compiler allocates, that is its
    // job, and measuring it here would be measuring the harness again.
    let update = c.update(graph(2, 24, 64));
    handle.publish(update).ok().unwrap();

    let (_, report) = count_allocs(|| pump(&mut engine, &mut l, &mut r, 1));
    assert_none(
        "16 tracks -> 24 tracks (routing, sends and PDC all change), on RT",
        report,
    );
    assert_eq!(engine.stats().swaps, 2);
    assert_eq!(engine.stats().faults, 0);
}

/// Many swaps back to back — a fader drag that recompiles every block, which
/// is the worst thing a frontend can reasonably do.
#[test]
fn a_burst_of_swaps_does_not_allocate() {
    let cfg = Config::default();
    let (mut engine, mut handle, _w) = Engine::new(cfg);
    let mut c = Compiler::new(cfg);
    let (mut l, mut r) = (vec![0.0; 128], vec![0.0; 128]);

    handle.publish(c.update(graph(1, 8, 32))).ok().unwrap();
    engine.set_playing(true);
    pump(&mut engine, &mut l, &mut r, 32);

    // Pre-build all of them, then feed them in one per block.
    let updates: Vec<ProgramUpdate> = (0..8).map(|g| c.update(graph(g + 2, 8, 32))).collect();

    let (_, report) = count_allocs(|| {
        for u in updates {
            handle.publish(u).ok().unwrap();
            pump(&mut engine, &mut l, &mut r, 1);
        }
    });
    assert_none("8 consecutive whole-graph swaps", report);
    assert_eq!(engine.stats().swaps, 9);
}

/// A tempo dragged while the song rolls: the playhead is put where the music
/// was, and the song as it was is heard on for a moment and then let go of.
#[test]
fn changing_the_tempo_under_a_rolling_song_does_not_allocate() {
    let cfg = Config::default();
    let (mut engine, mut handle, _w) = Engine::new(cfg);
    let mut c = Compiler::new(cfg);
    let (mut l, mut r) = (vec![0.0; 128], vec![0.0; 128]);

    handle.publish(c.update(graph(1, 8, 32))).ok().unwrap();
    engine.set_playing(true);
    pump(&mut engine, &mut l, &mut r, 16);
    let at = engine.playhead();

    let faster = |g: u64| graph_at(120.0 + g as f64, g + 2, 8, 32);
    let updates: Vec<ProgramUpdate> = (0..4).map(|g| c.update(faster(g * 10))).collect();
    let (_, report) = count_allocs(|| {
        for u in updates {
            handle.publish(u).ok().unwrap();
            pump(&mut engine, &mut l, &mut r, 4);
        }
    });
    assert_none("4 changes of tempo in a rolling song", report);
    assert_eq!(engine.stats().swaps, 5);
    assert!(engine.playhead() < at + 16 * 128, "it did not move");
}

/// A recording that is to be read in another way while it sounds: the song as it was is
/// heard on for a moment here too.
#[test]
fn changing_how_a_sounding_clip_is_read_does_not_allocate() {
    let cfg = Config::default();
    let (mut engine, mut handle, _w) = Engine::new(cfg);
    let mut c = Compiler::new(cfg);
    let (mut l, mut r) = (vec![0.0; 128], vec![0.0; 128]);
    let song = |generation: usize, care: Care| {
        let clip = ClipSpec::new(source(), 0, 8_000).rate(1.02).care(care);
        let node = NodeSpec::new(NodeId(1)).clips(vec![clip]);
        let mut b = ProgramBuilder::new(generation as u64);
        b.node(node);
        b.build().unwrap()
    };

    handle.publish(c.update(song(1, Care::Best))).ok().unwrap();
    engine.set_playing(true);
    pump(&mut engine, &mut l, &mut r, 4);
    let updates: Vec<ProgramUpdate> = (Care::ALL.into_iter().enumerate())
        .map(|(k, care)| c.update(song(k + 2, care)))
        .collect();
    let (_, report) = count_allocs(|| {
        for u in updates {
            handle.publish(u).ok().unwrap();
            pump(&mut engine, &mut l, &mut r, 4);
        }
    });
    assert_none("6 changes of how a clip is read", report);
    assert_eq!(engine.stats().swaps, 7);
}

/// Growing the graph, one track at a time.
#[test]
fn adding_tracks_does_not_allocate() {
    let cfg = Config::default();
    let (mut engine, mut handle, _w) = Engine::new(cfg);
    let mut c = Compiler::new(cfg);
    let (mut l, mut r) = (vec![0.0; 128], vec![0.0; 128]);

    handle.publish(c.update(graph(1, 1, 8))).ok().unwrap();
    pump(&mut engine, &mut l, &mut r, 4);

    let updates: Vec<ProgramUpdate> = (1..9).map(|t| c.update(graph(t + 1, t + 1, 8))).collect();

    let (_, report) = count_allocs(|| {
        for u in updates {
            handle.publish(u).ok().unwrap();
            pump(&mut engine, &mut l, &mut r, 1);
        }
    });
    assert_none("8 AddTrack-equivalents applied on RT", report);
}

/// Handing the engine a *dense* event list: flattening one in the callback
/// would cost in proportion to the project rather than to the edit.
#[test]
fn a_dense_event_list_does_not_allocate_when_it_lands_or_when_it_plays() {
    let cfg = Config::default();
    let (mut engine, mut handle, _w) = Engine::new(cfg);
    let mut c = Compiler::new(cfg);
    let (mut l, mut r) = (vec![0.0; 64], vec![0.0; 64]);

    handle.publish(c.update(graph(1, 4, 16))).ok().unwrap();
    engine.set_playing(true);
    pump(&mut engine, &mut l, &mut r, 8);

    let update = c.update(graph(2, 4, 4096));
    handle.publish(update).ok().unwrap();

    let (_, report) = count_allocs(|| pump(&mut engine, &mut l, &mut r, 64));
    assert_none("4 tracks x 4096 events, landed and then played", report);
}

/// Transport operations, which re-seek every cursor by binary search.
#[test]
fn seeking_and_transport_do_not_allocate() {
    let cfg = Config::default();
    let (mut engine, mut handle, _w) = Engine::new(cfg);
    let mut c = Compiler::new(cfg);
    let (mut l, mut r) = (vec![0.0; 64], vec![0.0; 64]);

    handle.publish(c.update(graph(1, 16, 1024))).ok().unwrap();
    pump(&mut engine, &mut l, &mut r, 4);

    let (_, report) = count_allocs(|| {
        for k in 0..64u64 {
            engine.set_playing(k % 2 == 0);
            engine.seek(k * 7919);
            pump(&mut engine, &mut l, &mut r, 1);
        }
    });
    assert_none("64 seeks across 16 tracks x 1024 events", report);
}

/// **Setting a parameter.** The one message that carries a value to a plugin
/// the engine is already running, and the only one with a *buffer* behind it:
/// a value can arrive before the program that names its processor, so there is
/// a fixed-size `Vec` on the audio thread and a retry after every swap. Both
/// are exactly the shape that grows a heap allocation if it is written the
/// obvious way.
#[test]
fn setting_a_parameter_does_not_allocate() {
    let cfg = Config::default();
    let (mut engine, mut handle, _w) = Engine::new(cfg);
    let mut c = Compiler::new(cfg);
    let (mut l, mut r) = (vec![0.0; 64], vec![0.0; 64]);

    let program = ProgramBuilder::new(1)
        .proc(ProcSpec::new(ProcId(1)))
        .proc(ProcSpec::new(ProcId(2)))
        .node(NodeSpec::new(NodeId(1)).chain([ProcId(1), ProcId(2)]))
        .build()
        .unwrap();
    handle.publish(c.update(program)).ok().unwrap();
    pump(&mut engine, &mut l, &mut r, 4);

    let (_, report) = count_allocs(|| {
        // More than `PENDING_PARAMS`, so the buffer really fills and really
        // evicts — at exactly its capacity nothing is ever thrown away and the
        // eviction path would go unmeasured.
        for k in 0..96 {
            // Values that land...
            handle.control(Control::SetParam {
                proc: ProcId(1),
                param: 0,
                value: k as f32,
            });
            handle.control(Control::SetParam {
                proc: ProcId(2),
                param: 1,
                value: k as f32,
            });
            // ...and values that have to wait, then be evicted. The pending
            // buffer's whole lifecycle is inside the counted region.
            handle.control(Control::SetParam {
                proc: ProcId(9999),
                param: 0,
                value: 1.0,
            });
            engine.render(&mut l, &mut r);
        }
    });
    assert_none("288 parameter moves, a third of them pending", report);
    assert!(
        engine.stats().param_sets_lost > 0,
        "the eviction path really ran"
    );
}

/// **The loop.** A wrap is a seek the engine gives itself, from inside the
/// block loop, without anyone asking — so unlike a locate there is no user at
/// the other end whose click could absorb a millisecond. It closes every take,
/// releases every voice, re-derives every cursor and clears every delay line,
/// several times a second on a short loop.
///
/// `seeking_and_transport_do_not_allocate` measures that work when a *caller*
/// asks for it. This measures it happening on its own, mid-callback, with
/// recording live — which is the arrangement where a `Vec` push would hide.
#[test]
fn looping_does_not_allocate() {
    let cfg = Config::default();
    let (mut engine, mut handle, _w) = Engine::new(cfg);
    let mut c = Compiler::new(cfg);
    let (mut l, mut r) = (vec![0.0; 64], vec![0.0; 64]);

    // A 100-frame loop against 64-frame buffers: every buffer is cut in two and
    // most of them wrap, which is the worst case rather than a typical one.
    let takes = (0..64).map(TakeId).collect::<Vec<_>>();
    let program = ProgramBuilder::new(1)
        .proc(ProcSpec::new(ProcId(1)))
        .node(
            NodeSpec::new(NodeId(1))
                .chain([ProcId(1)])
                .capture(CaptureSpec::recording([0], takes)),
        )
        .node(NodeSpec::new(NodeId(2)).events([Event {
            at: 10,
            ev: NoteEvent::On {
                frame: 0,
                pitch: 60,
                velocity: 1.0,
                channel: 0,
            },
        }]))
        .looping(Some((0, 100)))
        .build()
        .unwrap();
    handle.publish(c.update(program)).ok().unwrap();
    engine.set_playing(true);
    pump(&mut engine, &mut l, &mut r, 4);

    let input = vec![0.5; 64];
    let (_, report) = count_allocs(|| {
        for _ in 0..64 {
            engine.write_input(&input, 1);
            engine.render(&mut l, &mut r);
        }
    });
    assert_none("64 buffers over a 100-frame loop, recording", report);
    assert_eq!(engine.stats().capture_dropped, 0);
    assert!(engine.playhead() < 100, "and it really was looping");
}

/// **Recording.** Samples stream to the capture worker rather than into a take
/// buffer grown in the callback (whose worst case is doubling a minutes-long
/// allocation behind a microsecond deadline). Opening, closing and re-opening
/// takes — punch, stop, loop wrap — is on the measured path too, along with the
/// metadata handoff to the session.
#[test]
fn recording_does_not_allocate() {
    let cfg = Config::default();
    let (mut engine, mut handle, _w) = Engine::new(cfg);
    let mut c = Compiler::new(cfg);
    let (mut l, mut r) = (vec![0.0; 64], vec![0.0; 64]);

    // Two armed nodes: one stereo, one mono, with several passes queued.
    let takes = |base: u64| (0..16).map(|k| TakeId(base + k)).collect::<Vec<_>>();
    let program = ProgramBuilder::new(1)
        .node(NodeSpec::new(NodeId(1)).capture(CaptureSpec::recording([0, 1], takes(100))))
        .node(NodeSpec::new(NodeId(2)).capture(CaptureSpec::recording([0], takes(200))))
        // And two that print: the first node's output, and the master's.
        .node(NodeSpec::new(NodeId(3)).capture(
            CaptureSpec::recording([], takes(300)).print(PrintFrom::Node(NodeId(1))),
        ))
        .node(
            NodeSpec::new(NodeId(4))
                .capture(CaptureSpec::recording([], takes(400)).print(PrintFrom::Master)),
        )
        .build()
        .unwrap();
    handle.publish(c.update(program)).ok().unwrap();
    engine.set_playing(true);
    pump(&mut engine, &mut l, &mut r, 4);

    let input: Vec<f32> = (0..64)
        .flat_map(|k| [k as f32 * 0.01, -(k as f32) * 0.01])
        .collect();
    let (_, report) = count_allocs(|| {
        for pass in 0..8u64 {
            for _ in 0..16 {
                engine.write_input(&input, 2);
                engine.render(&mut l, &mut r);
            }
            engine.seek(0); // the loop wrap: close both takes, open the next two
            let _ = pass;
        }
    });
    assert_none(
        "8 recording passes on 4 nodes, two of them printing, wrapped between each",
        report,
    );
    assert_eq!(engine.stats().capture_dropped, 0);
    assert_eq!(engine.stats().takes_lost, 0);
}

/// **Monitoring.** The AFL/PFL listen bus and the R128 meter both run per
/// block, and neither may keep per-track buffers that a track count change
/// would have to resize.
#[test]
fn the_listen_bus_and_the_loudness_meter_do_not_allocate() {
    let cfg = Config::default();
    let (mut engine, mut handle, _w) = Engine::new(cfg);
    let mut c = Compiler::new(cfg);
    let (mut l, mut r) = (vec![0.0; 256], vec![0.0; 256]);

    // The meter runs while the mix is what is monitored...
    handle.publish(c.update(graph(1, 16, 64))).ok().unwrap();
    engine.set_playing(true);
    pump(&mut engine, &mut l, &mut r, 32);
    let (_, report) = count_allocs(|| pump(&mut engine, &mut l, &mut r, 256));
    assert_none("256 blocks with the loudness meter running", report);

    // ...and the listen bus takes over when something is soloed in AFL.
    let mut b = ProgramBuilder::new(2);
    b.proc(ProcSpec::new(ProcId(10)));
    b.proc(ProcSpec::new(ProcId(11)));
    b.node(NodeSpec::new(NodeId(1)).chain([ProcId(10)]).soloed(true));
    b.node(
        NodeSpec::new(NodeId(2))
            .chain([ProcId(11)])
            .solo_isolated(true),
    );
    b.master(MasterPlan {
        solo_mode: SoloMode::Pfl,
        ..MasterPlan::default()
    });
    let update = c.update(b.build().unwrap());
    handle.publish(update).ok().unwrap();
    pump(&mut engine, &mut l, &mut r, 4);

    let (_, report) = count_allocs(|| pump(&mut engine, &mut l, &mut r, 256));
    assert_none(
        "256 blocks with a PFL listen pass replacing the monitor",
        report,
    );
}

/// **The metronome, a count-in and the monitor section.** The click is one
/// voice and a walk over a grid the compiler laid out; a count-in is a field
/// the transport consults; the monitor is arithmetic over the master. None of
/// them has anywhere to put an allocation, and this keeps it that way.
#[test]
fn the_click_a_count_in_and_the_monitor_section_do_not_allocate() {
    let cfg = Config::default();
    let (mut engine, mut handle, _w) = Engine::new(cfg);
    let mut c = Compiler::new(cfg);
    let (mut l, mut r) = (vec![0.0; 256], vec![0.0; 256]);

    let mut b = ProgramBuilder::new(1);
    b.proc(ProcSpec::new(ProcId(2)))
        .node(NodeSpec::new(NodeId(1)).chain([ProcId(2)]))
        .click(vec![
            ClickSpan::new(0, 6000.0, 4),
            ClickSpan::new(48_000, 4000.0, 3),
        ])
        .monitor(Monitor {
            click_in_phones: true,
            mono: true,
            dim: true,
            reference: false,
            cut: false,
        });
    handle.publish(c.update(b.build().unwrap())).ok().unwrap();
    pump(&mut engine, &mut l, &mut r, 4);

    // Two bars of count, handing over to the grid — and across its change of
    // tempo — inside the measured stretch.
    handle.control(Control::CountIn(CountIn {
        beats: 8,
        period: 6000.0,
        accent_every: 4,
    }));
    let (_, report) = count_allocs(|| pump(&mut engine, &mut l, &mut r, 512));
    assert!(engine.playing(), "the count handed over inside the window");
    assert_none(
        "a count-in into the metronome, through a dimmed mono monitor",
        report,
    );
}

/// A buffer larger than `max_block` is rendered in chunks. Worth its own
/// assertion because "handle the awkward size" is where a scratch `Vec` gets
/// added by someone in a hurry.
#[test]
fn an_oversized_buffer_does_not_allocate() {
    let cfg = Config::default();
    let (mut engine, mut handle, _w) = Engine::new(cfg);
    let mut c = Compiler::new(cfg);
    let big = cfg.max_block * 4 + 17;
    let (mut l, mut r) = (vec![0.0; big], vec![0.0; big]);

    handle.publish(c.update(graph(1, 4, 64))).ok().unwrap();
    engine.set_playing(true);
    pump(&mut engine, &mut l, &mut r, 4);

    let (_, report) = count_allocs(|| pump(&mut engine, &mut l, &mut r, 32));
    assert_none("32 blocks of max_block*4+17 frames", report);

    let mut inter = vec![0.0; big * 2];
    let (_, report) = count_allocs(|| {
        for _ in 0..32 {
            engine.render_interleaved(&mut inter, 2);
        }
    });
    assert_none("32 interleaved device blocks", report);
}

/// **Live MIDI.** A hardware port's messages, decoded and delivered inside the
/// callback.
///
/// The drain pops into a scratch reserved at construction and stops at its
/// capacity, so the failure this catches is the obvious implementation: a
/// `Vec` that grows to hold whatever arrived. A dense burst — a chord released
/// under a sustain pedal, or the backlog after a stall — is exactly when it
/// would grow, and exactly when the callback can least afford it.
#[test]
fn draining_a_midi_port_does_not_allocate() {
    use applause_midi::RawMidi;

    let cfg = Config::default();
    let (mut engine, mut handle, _w) = Engine::new(cfg);
    let mut c = Compiler::new(cfg);
    let (mut l, mut r) = (vec![0.0; 256], vec![0.0; 256]);

    handle.publish(c.update(graph(1, 16, 64))).ok().unwrap();
    engine.set_playing(true);
    pump(&mut engine, &mut l, &mut r, 32);

    // The ring and the install happen outside the region: opening a port is the
    // session's business and allocates once, by design.
    // Deeper than `Config::max_events`, so the burst below is bigger than one
    // block's scratch can hold — which is the case the bound exists for and the
    // only one where an unbounded drain would grow a `Vec` on this thread.
    let (mut tx, rx) = rtrb::RingBuffer::<RawMidi>::new(4096);
    engine.set_midi_input(Some(rx));
    assert!(
        4096 > cfg.max_events,
        "the ring must be able to hold more than one block's worth"
    );

    let burst = cfg.max_events * 2;
    let (_, report) = count_allocs(|| {
        for block in 0..64 {
            // One block in eight gets a burst larger than the scratch — a
            // chord released under a sustain pedal, or the backlog after a
            // stall. The rest get an ordinary eight.
            let n = if block % 8 == 0 { burst } else { 8 };
            for i in 0..n {
                let _ = tx.push(RawMidi {
                    frame: 0,
                    data: [
                        0x90,
                        40 + (i % 40) as u8,
                        if block % 2 == 0 { 100 } else { 0 },
                    ],
                    len: 3,
                });
            }
            pump(&mut engine, &mut l, &mut r, 1);
        }
    });
    assert_none(
        "64 blocks of live MIDI, including bursts past the scratch, decoded",
        report,
    );
}

/// **Recording MIDI.** The same messages again, this time also written to a
/// take.
///
/// The failure it catches: pairing note-ons with note-offs *here*, into a
/// per-take `Vec<Note>` that grows as the performance does. The audio thread
/// pushes fixed-size events into a ring and the session does the pairing, so
/// there is nothing to reserve and nothing to outgrow.
#[test]
fn recording_a_performance_does_not_allocate() {
    use applause_midi::RawMidi;

    let cfg = Config::default();
    let (mut engine, mut handle, _w) = Engine::new(cfg);
    let (mut l, mut r) = (vec![0.0; 256], vec![0.0; 256]);

    // Two passes' worth of ids, so a loop wrap inside the region — closing one
    // take and opening the next — is measured too.
    let cap = CaptureSpec::recording([], vec![TakeId(1), TakeId(2)]).midi(true);
    let program = ProgramBuilder::new(1)
        .node(NodeSpec::new(NodeId(1)).capture(cap))
        .master(MasterPlan::default())
        .build()
        .unwrap();
    let cells = Cells::for_program(&program, &cfg, |_| false, |_| None);
    handle
        .publish(ProgramUpdate { program, cells })
        .ok()
        .unwrap();
    engine.set_playing(true);
    pump(&mut engine, &mut l, &mut r, 4);

    let (mut tx, rx) = rtrb::RingBuffer::<RawMidi>::new(4096);
    engine.set_midi_input(Some(rx));

    let (_, report) = count_allocs(|| {
        for block in 0..64 {
            for i in 0..16u8 {
                let _ = tx.push(RawMidi {
                    frame: 0,
                    data: [0x90, 40 + i, if block % 2 == 0 { 100 } else { 0 }],
                    len: 3,
                });
            }
            pump(&mut engine, &mut l, &mut r, 1);
            if block == 32 {
                engine.seek(0); // the loop wrap
            }
        }
        engine.set_playing(false); // and the punch-out that files the pass
    });
    assert_none(
        "64 blocks of MIDI recorded to a take, across a loop wrap",
        report,
    );
}

/// **A plugin reporting its own parameter moves.** The knob-in-the-editor path,
/// measured on the thread it runs on.
///
/// The shape being defended is the one the trait's signature chose: the plugin
/// reports through a `&mut dyn FnMut` out of a buffer it already owns, and the
/// engine pushes fixed-size records into a ring. A `Vec<(u32, f32)>` returned
/// per block instead — the obvious API — would be an allocation per plugin per
/// block for a feature almost nobody has open.
#[test]
fn a_plugin_reporting_its_own_parameter_moves_does_not_allocate() {
    /// Reports a handful of moves every block, for ever.
    struct Chatty(Vec<(u32, f32)>);

    impl Plugin for Chatty {
        fn kind(&self) -> PluginKind {
            PluginKind::Effect
        }
        fn name(&self) -> &str {
            "chatty"
        }
        fn prepare(&mut self, _sr: f32, _b: usize) {}
        fn process(&mut self, _l: &mut [f32], _r: &mut [f32], _n: &[NoteEvent]) {}
        fn take_param_edits(&mut self, report: &mut dyn FnMut(u32, f32)) {
            // Reported *out of* the buffer without draining it, so the plugin
            // itself allocates nothing either and every block is identical.
            for &(id, value) in &self.0 {
                report(id, value);
            }
        }
    }

    let cfg = Config::default();
    let (mut engine, mut handle, _w) = Engine::new(cfg);
    let (mut l, mut r) = (vec![0.0; 256], vec![0.0; 256]);

    let program = ProgramBuilder::new(1)
        .proc(ProcSpec::new(ProcId(7)))
        .node(NodeSpec::new(NodeId(1)).chain([ProcId(7)]))
        .master(MasterPlan::default())
        .build()
        .unwrap();
    let cells = Cells::for_program(
        &program,
        &cfg,
        |_| false,
        |_| -> Option<Box<dyn Plugin>> {
            Some(Box::new(Chatty(
                (0..8).map(|i| (i, i as f32 * 0.1)).collect(),
            )))
        },
    );
    handle
        .publish(ProgramUpdate { program, cells })
        .ok()
        .unwrap();
    pump(&mut engine, &mut l, &mut r, 4);

    // The **audio thread's** half only. Draining is the session's, and it
    // allocates a `Vec` to hand back — off this thread in the live case, and
    // outside the counted region here, which is this file's first rule.
    let (_, report) = count_allocs(|| {
        for _ in 0..1100 {
            pump(&mut engine, &mut l, &mut r, 1);
        }
    });
    assert_none(
        "1100 blocks of a plugin reporting eight parameter moves each",
        report,
    );

    // And both paths were really taken: 1100 blocks of eight moves is more than
    // the ring holds, so this covers the push *and* the refusal.
    assert!(
        !handle.pop_param_edits().is_empty(),
        "nothing was reported at all"
    );
    assert!(
        engine.stats().param_edits_dropped > 0,
        "the overflow path was never reached"
    );
}

/// **Auditioning.** A pointer sliding down a piano-roll gutter sends a new
/// level every frame, and each one that changes the note costs the engine a
/// note-off and a note-on into a scratch it must not grow.
///
/// Two frames a block here, and 64 different pitches, so the scratch is
/// rewritten more often than the block it feeds — which is the case where an
/// edge list built per message rather than per block would show up.
#[test]
fn auditioning_does_not_allocate() {
    let cfg = Config::default();
    let (mut engine, mut handle, _w) = Engine::new(cfg);
    let mut c = Compiler::new(cfg);
    let (mut l, mut r) = (vec![0.0; 64], vec![0.0; 64]);

    handle.publish(c.update(graph(1, 16, 64))).ok().unwrap();
    pump(&mut engine, &mut l, &mut r, 4);

    let (_, report) = count_allocs(|| {
        for k in 0..64u64 {
            handle.control(Control::Audition(Some(Audition {
                node: NodeId(1 + k % 16),
                pitch: 40 + (k % 40) as u8,
                velocity: 0.8,
                channel: 0,
            })));
            handle.control(Control::Audition(Some(Audition {
                node: NodeId(1 + k % 16),
                pitch: 41 + (k % 40) as u8,
                velocity: 0.8,
                channel: 0,
            })));
            // And a chord with it, as full as one can be.
            let chord: [u8; With::MOST] = std::array::from_fn(|i| 50 + i as u8 * 3 + (k % 5) as u8);
            handle.control(Control::AuditionWith(With::of(&chord)));
            pump(&mut engine, &mut l, &mut r, 1);
            handle.control(Control::Audition(None));
            pump(&mut engine, &mut l, &mut r, 1);
        }
    });
    assert_none(
        "128 audition levels across 16 tracks, held and let go",
        report,
    );
}

/// **A wide interface, looked at and remembered.** Eighteen inputs measured
/// for a window of meters, kept in the memory of what was played, and one of
/// them heard like a tape machine through a punch: all of it stores into
/// arrays that were there already.
#[test]
fn watching_and_remembering_every_input_does_not_allocate() {
    const WIDE: usize = 18;
    let cfg = Config {
        max_in_channels: WIDE,
        ..Config::default()
    };
    let (mut engine, mut handle, _w) = Engine::new(cfg);
    let capture = CaptureSpec::recording(vec![3, 17], vec![TakeId(1)])
        .monitoring(true)
        .tape(true)
        .punch(20_000, 60_000);
    let program = ProgramBuilder::new(1)
        .node(NodeSpec::new(NodeId(1)).capture(capture))
        .build()
        .unwrap();
    let cells = Cells::for_program(&program, &cfg, |_| false, |_| None);
    handle.publish(ProgramUpdate { program, cells }).ok().unwrap();
    let memory = Arc::new(memory::Memory::new(WIDE, 2.0, cfg.sample_rate));
    let spare = Arc::new(memory::Memory::new(WIDE, 1.0, cfg.sample_rate));
    engine.set_memory(Some(memory.clone()));
    handle.shared().watch_inputs(true);
    engine.set_playing(true);
    let input = vec![0.25f32; 256 * WIDE];
    let (mut l, mut r) = (vec![0.0; 256], vec![0.0; 256]);
    let mut turn = |engine: &mut Engine, blocks: usize| {
        for _ in 0..blocks {
            engine.write_input(&input, WIDE);
            engine.render(&mut l, &mut r);
        }
    };
    turn(&mut engine, 8);

    // Twice round the memory, through the punch, with the memory changed for
    // another on the way and nobody looking for a while.
    let (old, report) = count_allocs(|| {
        turn(&mut engine, 400);
        handle.shared().watch_inputs(false);
        let old = engine.set_memory(Some(spare.clone()));
        turn(&mut engine, 100);
        handle.shared().watch_inputs(true);
        turn(&mut engine, 100);
        old
    });
    assert_none("600 blocks of 18 inputs, metered, remembered and monitored", report);
    drop(old);
    assert!(memory.now() > 0 && spare.now() > 0, "they were written to");
    let levels = handle.shared().take_inputs();
    assert_eq!(levels.len(), WIDE);
    assert!(levels.iter().all(|(peak, _)| (*peak - 0.25).abs() < 1e-6));
}

