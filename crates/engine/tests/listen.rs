//! **The AFL/PFL listen bus, and program loudness.**
//!
//! Both are *monitoring* functions, and the thread running through this file is
//! that a monitoring function must not leak into the mix. A bounce renders what
//! the session contains, not what the operator happens to be listening to; a
//! loudness number describes the programme, not a soloed channel.
//!
//! Two rules follow, each pinned by a test: solo in a listen mode does not gate
//! the mix, and the AFL tap sits before the compensating delay rather than
//! after it.

use applause_engine_shared as _;

use std::collections::HashSet;
use std::sync::Arc;

use applause_engine::*;

/// Writes a constant into both channels.
struct Dc(f32);

impl Plugin for Dc {
    fn kind(&self) -> PluginKind {
        PluginKind::Instrument
    }
    fn name(&self) -> &str {
        "dc"
    }
    fn prepare(&mut self, _sr: f32, _b: usize) {}
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _n: &[NoteEvent]) {
        l.fill(self.0);
        r.fill(self.0);
    }
}

/// A 1 kHz sine, for the loudness tests.
///
/// DC will not do there, and the reason is worth stating: BS.1770's K-weighting
/// begins with an RLB high-pass at 38 Hz, so a constant measures −70 LUFS —
/// correctly, because a constant is not audible. A DC-based loudness test would
/// be measuring nothing and passing.
struct Tone {
    amp: f32,
    phase: f32,
}

impl Tone {
    fn boxed(amp: f32) -> Box<dyn Plugin> {
        Box::new(Tone { amp, phase: 0.0 })
    }
}

impl Plugin for Tone {
    fn kind(&self) -> PluginKind {
        PluginKind::Instrument
    }
    fn name(&self) -> &str {
        "tone"
    }
    fn prepare(&mut self, _sr: f32, _b: usize) {}
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _n: &[NoteEvent]) {
        for j in 0..l.len() {
            let v = self.amp * (self.phase * std::f32::consts::TAU).sin();
            l[j] = v;
            r[j] = v;
            self.phase = (self.phase + 1000.0 / 48_000.0).fract();
        }
    }
}

/// Reports latency but passes audio through, so PDC has something to compensate
/// without the signal itself changing.
struct Latent(u32);

impl Plugin for Latent {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }
    fn name(&self) -> &str {
        "latent"
    }
    fn prepare(&mut self, _sr: f32, _b: usize) {}
    fn process(&mut self, _l: &mut [f32], _r: &mut [f32], _n: &[NoteEvent]) {}
    fn latency(&self) -> u32 {
        self.0
    }
}

struct Rig {
    cfg: Config,
    engine: Engine,
    handle: EngineHandle,
    _worker: DisposalWorker,
    live: HashSet<u64>,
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
            live: HashSet::new(),
        }
    }

    fn load(&mut self, program: Arc<Program>, mut make: impl FnMut(ProcId) -> Box<dyn Plugin>) {
        let cells = Cells::for_program(
            &program,
            &self.cfg,
            |_| false,
            |id| (!self.live.contains(&id.0)).then(|| make(id)),
        );
        self.live = program.procs().iter().map(|p| p.id.0).collect();
        self.handle
            .publish(ProgramUpdate { program, cells })
            .ok()
            .expect("ring has room");
    }

    /// The settled monitor level.
    fn level(&mut self) -> f32 {
        let (mut l, mut r) = (vec![0.0; 64], vec![0.0; 64]);
        for _ in 0..600 {
            self.engine.render(&mut l, &mut r);
        }
        l[63]
    }

    /// The first sample of a bounce of `frames` from the top.
    fn bounce(&mut self, frames: u64) -> Vec<f32> {
        let (mut l, mut r) = (Vec::new(), Vec::new());
        self.engine.render_offline(0, frames, &mut l, &mut r);
        l
    }
}

fn master(mode: SoloMode) -> MasterPlan {
    MasterPlan {
        pan_law: PanLaw::ZeroDb,
        solo_mode: mode,
        ..MasterPlan::default()
    }
}

/// A soloed channel at −6 dB and an unsoloed one at unity, so the three modes
/// give three different numbers:
///
/// | | monitor | mix |
/// |---|---|---|
/// | SIP | 0.5 (only the soloed channel) | 0.5 |
/// | AFL | 0.5 (soloed, after its fader) | **1.5** |
/// | PFL | 1.0 (soloed, before its fader) | **1.5** |
fn desk(mode: SoloMode) -> Arc<Program> {
    ProgramBuilder::new(1)
        .proc(ProcSpec::new(ProcId(10)))
        .proc(ProcSpec::new(ProcId(20)))
        .node(
            NodeSpec::new(NodeId(1))
                .chain([ProcId(10)])
                .gain_db(-6.0206)
                .soloed(true),
        )
        .node(NodeSpec::new(NodeId(2)).chain([ProcId(20)]))
        .master(master(mode))
        .build()
        .unwrap()
}

// ---------------------------------------------------------------------------
// The three modes
// ---------------------------------------------------------------------------

#[test]
fn sip_silences_what_is_not_soloed_in_the_mix_itself() {
    let mut rig = Rig::new();
    rig.load(desk(SoloMode::Sip), |_| Box::new(Dc(1.0)));
    assert!((rig.level() - 0.5).abs() < 1e-3, "got {}", rig.level());
}

#[test]
fn afl_replaces_the_monitor_with_the_soloed_channel_after_its_fader() {
    let mut rig = Rig::new();
    rig.load(desk(SoloMode::Afl), |_| Box::new(Dc(1.0)));
    assert!(
        (rig.level() - 0.5).abs() < 1e-3,
        "after fader is -6 dB, got {}",
        rig.level()
    );
}

#[test]
fn pfl_taps_before_the_fader_so_the_listen_level_ignores_it() {
    let mut rig = Rig::new();
    rig.load(desk(SoloMode::Pfl), |_| Box::new(Dc(1.0)));
    assert!(
        (rig.level() - 1.0).abs() < 1e-3,
        "before fader is unity, got {}",
        rig.level()
    );
}

#[test]
fn with_nothing_soloed_a_listen_mode_changes_nothing() {
    let mut rig = Rig::new();
    let p = ProgramBuilder::new(1)
        .proc(ProcSpec::new(ProcId(10)))
        .node(NodeSpec::new(NodeId(1)).chain([ProcId(10)]))
        .master(master(SoloMode::Pfl))
        .build()
        .unwrap();
    assert!(
        !p.listening(),
        "a listen mode with nothing soloed is not listening"
    );
    rig.load(p, |_| Box::new(Dc(1.0)));
    assert!((rig.level() - 1.0).abs() < 1e-3);
}

#[test]
fn solo_isolated_channels_feed_the_listen_bus_too() {
    // Isolate means "stay audible while others are soloed". In AFL/PFL the
    // monitor bus IS where audible happens, so an isolated aux return has to be
    // summed there or isolate would mean nothing in two of the three modes.
    let mut rig = Rig::new();
    let p = ProgramBuilder::new(1)
        .proc(ProcSpec::new(ProcId(10)))
        .proc(ProcSpec::new(ProcId(20)))
        .node(NodeSpec::new(NodeId(1)).chain([ProcId(10)]).soloed(true))
        .node(
            NodeSpec::new(NodeId(2))
                .chain([ProcId(20)])
                .solo_isolated(true),
        )
        .node(NodeSpec::new(NodeId(3))) // neither: must stay out of the listen bus
        .master(master(SoloMode::Afl))
        .build()
        .unwrap();
    rig.load(p, |_| Box::new(Dc(1.0)));
    assert!(
        (rig.level() - 2.0).abs() < 1e-3,
        "soloed + isolated, got {}",
        rig.level()
    );
}

// ---------------------------------------------------------------------------
// Monitoring must not reach the mix
// ---------------------------------------------------------------------------

/// **A listen mode does not gate the mix.** Gating it by solo and then
/// overwriting the master with the listen bus would be inaudible live — the
/// mix is discarded anyway — but a bounce taken while AFL happened to be
/// engaged would silently contain only the soloed track. AFL and PFL are
/// monitor-path functions; a desk's listen buttons don't touch the mix bus,
/// and neither do these.
#[test]
fn a_listen_mode_leaves_the_mix_alone_so_a_bounce_is_the_whole_session() {
    let mut rig = Rig::new();
    rig.load(desk(SoloMode::Afl), |_| Box::new(Dc(1.0)));
    rig.level(); // settle the faders

    let out = rig.bounce(512);
    assert!(
        (out[511] - 1.5).abs() < 1e-3,
        "both channels belong in the bounce: 0.5 + 1.0, got {}",
        out[511]
    );
}

#[test]
fn solo_in_place_does_reach_a_bounce_because_it_is_a_mix_operation() {
    let mut rig = Rig::new();
    rig.load(desk(SoloMode::Sip), |_| Box::new(Dc(1.0)));
    rig.level();

    let out = rig.bounce(512);
    assert!(
        (out[511] - 0.5).abs() < 1e-3,
        "SIP is the one mode that shapes the mix"
    );
}

/// **AFL taps before the compensating delay.** Tapped after it, a soloed track
/// routed through a higher-latency sibling would reach the monitor shifted by
/// that sibling's compensation, which has nothing to do with the track you
/// asked to hear. Tapping before the alignment gives the channel its own
/// timing.
#[test]
fn the_afl_tap_is_not_shifted_by_a_sibling_tracks_latency() {
    let clip = ClipSpec::new(Source::mono(vec![1.0; 400]), 0, 400);
    let build = |mode: SoloMode, solo: bool| {
        ProgramBuilder::new(1)
            .proc(ProcSpec::new(ProcId(20)).latency(100))
            // The soloed track has no latency of its own, so PDC delays it by
            // 100 to meet its sibling at the bus.
            .node(
                NodeSpec::new(NodeId(1))
                    .clip(clip.clone())
                    .soloed(solo)
                    .into_node(NodeId(3)),
            )
            .node(
                NodeSpec::new(NodeId(2))
                    .chain([ProcId(20)])
                    .into_node(NodeId(3)),
            )
            .node(NodeSpec::new(NodeId(3)))
            .master(master(mode))
            .build()
            .unwrap()
    };

    // The mix: the clip arrives 100 samples late, by design.
    let mut rig = Rig::new();
    rig.load(build(SoloMode::Sip, false), |_| Box::new(Latent(100)));
    rig.level();
    rig.engine.set_playing(true);
    rig.engine.seek(0);
    let (mut l, mut r) = (vec![0.0; 256], vec![0.0; 256]);
    rig.engine.render(&mut l, &mut r);
    assert_eq!(l[0], 0.0, "the compensating delay is doing its job");
    assert!(
        (l[100] - 1.0).abs() < 1e-3,
        "and the clip lands at 100, got {}",
        l[100]
    );

    // The listen bus: the channel as it is, not as its destination needs it.
    let mut rig = Rig::new();
    rig.load(build(SoloMode::Afl, true), |_| Box::new(Latent(100)));
    rig.level();
    rig.engine.set_playing(true);
    rig.engine.seek(0);
    let (mut l, mut r) = (vec![0.0; 256], vec![0.0; 256]);
    rig.engine.render(&mut l, &mut r);
    assert!(
        (l[0] - 1.0).abs() < 1e-3,
        "AFL hears the channel undelayed, got {}",
        l[0]
    );
}

// ---------------------------------------------------------------------------
// Loudness
// ---------------------------------------------------------------------------

/// Two seconds of audio, so both the 400 ms and 3 s windows are full and the
/// gating histogram has blocks in it.
fn measure(rig: &mut Rig) -> (f32, f32, f32) {
    let (mut l, mut r) = (vec![0.0; 512], vec![0.0; 512]);
    for _ in 0..((48_000 * 4) / 512) {
        rig.engine.render(&mut l, &mut r);
    }
    rig.engine.loudness()
}

/// One node making a tone, straight to master.
fn tone_desk(master_db: f32) -> Arc<Program> {
    ProgramBuilder::new(1)
        .proc(ProcSpec::new(ProcId(10)))
        .node(NodeSpec::new(NodeId(1)).chain([ProcId(10)]))
        .master(MasterPlan {
            gain_db: master_db,
            ..master(SoloMode::Sip)
        })
        .build()
        .unwrap()
}

#[test]
fn the_master_is_measured_after_its_fader() {
    let (mut unity, mut pulled) = (Rig::new(), Rig::new());
    unity.load(tone_desk(0.0), |_| Tone::boxed(0.5));
    pulled.load(tone_desk(-6.0206), |_| Tone::boxed(0.5));

    let (full, _, _) = measure(&mut unity);
    let (halved, _, _) = measure(&mut pulled);
    assert!(
        (full - halved - 6.0).abs() < 0.5,
        "pulling the master fader 6 dB should drop the reading 6 LU: {full} -> {halved}"
    );
}

#[test]
fn a_bounce_does_not_disturb_the_live_reading() {
    let mut rig = Rig::new();
    rig.load(tone_desk(0.0), |_| Tone::boxed(0.5));
    let (before, _, _) = measure(&mut rig);
    assert!(
        before > -30.0,
        "there is a real reading to disturb, got {before}"
    );

    // A bounce runs faster than realtime, so its whole burst would land inside
    // the meter's 400 ms window and sit in the live reading afterwards —
    // describing a render nobody was listening to.
    let (mut l, mut r) = (Vec::new(), Vec::new());
    rig.engine.render_offline(0, 48_000 * 4, &mut l, &mut r);
    let (after, _, _) = rig.engine.loudness();
    assert_eq!(
        before, after,
        "an offline render is not part of the measurement"
    );
}

#[test]
fn a_listen_pass_is_excluded_because_a_soloed_channel_is_not_the_programme() {
    let mut rig = Rig::new();
    rig.load(desk(SoloMode::Afl), |_| Tone::boxed(0.5));
    let (m, s, i) = measure(&mut rig);
    assert_eq!(
        (m, s, i),
        (-70.0, -70.0, -70.0),
        "nothing was measured at all"
    );
}

#[test]
fn resetting_starts_a_fresh_measurement() {
    let mut rig = Rig::new();
    rig.load(tone_desk(0.0), |_| Tone::boxed(0.5));
    assert!(measure(&mut rig).0 > -30.0);
    rig.engine.reset_loudness();
    assert_eq!(rig.engine.loudness().0, -70.0);
}

#[test]
fn the_integrated_reading_survives_silence_that_the_momentary_one_forgets() {
    // R128's gate: quiet passages don't drag the programme's integrated
    // loudness down, which is the entire reason integrated loudness is gated.
    let mut rig = Rig::new();
    rig.load(tone_desk(0.0), |_| Tone::boxed(0.5));
    let (_, _, loud) = measure(&mut rig);
    assert!(loud > -30.0, "got {loud}");

    let silent = ProgramBuilder::new(2)
        .master(master(SoloMode::Sip))
        .build()
        .unwrap();
    let cells = Cells::for_program(&silent, &rig.cfg, |_| false, |_| None);
    rig.handle
        .publish(ProgramUpdate {
            program: silent,
            cells,
        })
        .ok()
        .unwrap();
    let (momentary, _, integrated) = measure(&mut rig);

    assert!(
        momentary <= -70.0 + 1e-3,
        "the momentary window empties out, got {momentary}"
    );
    assert!(
        (integrated - loud).abs() < 1.0,
        "the gated integrated value holds at {loud}, got {integrated}"
    );
}
