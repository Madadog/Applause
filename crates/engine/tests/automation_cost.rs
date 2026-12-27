//! **What automation costs the audio thread**: a mixer of tracks with their
//! faders and pans on lanes, against the same mixer with none.
//!
//! A lane is read at the sample, so a moving one costs something for every
//! sample of every track it is on, where a fader standing still costs
//! nothing. The limit is loose, because a test machine is busy and this is a
//! debug build; the numbers are printed:
//! `cargo test -p applause-engine --test automation_cost -- --nocapture`.

use applause_engine_shared as _;

/// The time this thread was given, which a busy machine does not stretch.
#[path = "../../dsp/tests/measure/clock.rs"]
mod clock;

use std::sync::Arc;

use applause_engine::*;

const TRACKS: u64 = 64;
const BLOCK: usize = 256;
const BLOCKS: usize = 500;

/// A steady source: what the mixer costs is what is being measured.
struct Dc;

impl Plugin for Dc {
    fn kind(&self) -> PluginKind {
        PluginKind::Instrument
    }
    fn name(&self) -> &str {
        "dc"
    }
    fn prepare(&mut self, _sr: f32, _b: usize) {}
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _n: &[NoteEvent]) {
        l.fill(0.01);
        r.fill(0.01);
    }
}

/// A ride that never stands still: a corner every tenth of a second, for as
/// long as the render lasts.
fn ride(low: f64, high: f64) -> Vec<AutoPoint> {
    (0..=(BLOCKS * BLOCK / 4_800) as u64 + 1)
        .map(|i| AutoPoint {
            at: i * 4_800,
            value: if i % 2 == 0 { low } else { high },
        })
        .collect()
}

/// A mixer of [`TRACKS`] tracks with `lanes(track)` on each, ready to be
/// timed: each call renders the whole stretch once and says the nanoseconds
/// a block.
fn rig(lanes: impl Fn(NodeSpec) -> NodeSpec) -> impl FnMut() -> f64 {
    let cfg = Config {
        max_block: BLOCK,
        ..Config::default()
    };
    let (mut engine, mut handle, worker) = Engine::new(cfg);
    let mut builder = ProgramBuilder::new(1);
    for t in 0..TRACKS {
        builder
            .proc(ProcSpec::new(ProcId(100 + t)))
            .node(lanes(NodeSpec::new(NodeId(10 + t)).chain([ProcId(100 + t)])));
    }
    let program: Arc<Program> = builder.master(MasterPlan::default()).build().unwrap();
    let cells = Cells::for_program(&program, &cfg, |_| false, |_| Some(Box::new(Dc) as Box<dyn Plugin>));
    handle
        .publish(ProgramUpdate { program, cells })
        .ok()
        .expect("ring has room");

    let (mut l, mut r) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
    move || {
        let _keep = (&handle, &worker);
        engine.seek(0);
        engine.set_playing(true);
        let began = clock::now();
        for _ in 0..BLOCKS {
            engine.render(&mut l, &mut r);
        }
        let took = began.elapsed().as_nanos() as f64 / BLOCKS as f64;
        engine.set_playing(false);
        assert!(l.iter().any(|s| *s != 0.0), "it rendered silence");
        took
    }
}

/// The best of several passes of each rig, taken turn and turn about, so
/// that a machine that is busy for a moment is busy for every one of them.
fn best<const N: usize>(mut rigs: [Box<dyn FnMut() -> f64>; N]) -> [f64; N] {
    let mut best = [f64::MAX; N];
    // Once through cold, then fifteen rounds, and short ones: the least of
    // five long ones was still 15 % out between two rigs with four busy loops
    // on the two cores this had, and a short pass is more often one that
    // nothing got in the way of. The time is the thread's own (`clock`).
    for round in 0..16 {
        for (rig, best) in rigs.iter_mut().zip(&mut best) {
            let took = rig();
            if round > 0 {
                *best = best.min(took);
            }
        }
    }
    best
}

#[test]
fn a_mixer_of_moving_lanes_costs_little_more_than_one_standing_still() {
    // The same lanes with their rides somewhere else in the song: what most
    // lanes are doing in most blocks.
    let later = |low: f64, high: f64| -> Vec<AutoPoint> {
        let mut ride = ride(low, high);
        ride.iter_mut().for_each(|p| p.at += 1 << 40);
        ride
    };
    let [still, riding, parked] = best([
        Box::new(rig(|node| node)),
        Box::new(rig(|node| {
            node.automate(AutoTargetSpec::Gain, ride(-12.0, 0.0))
                .automate(AutoTargetSpec::Pan, ride(-0.5, 0.5))
        })),
        Box::new(rig(move |node| {
            node.automate(AutoTargetSpec::Gain, later(-12.0, 0.0))
                .automate(AutoTargetSpec::Pan, later(-0.5, 0.5))
        })),
    ]);
    let a_lane = (riding - still) / (TRACKS * 2) as f64;
    println!(
        "{TRACKS} tracks, blocks of {BLOCK}: {:.0} ns a block standing still, {:.0} ns with a \
         fader and a pan riding on every one — {:.0} ns a lane a block, {:.2} ns a sample",
        still,
        riding,
        a_lane,
        a_lane / BLOCK as f64
    );
    println!(
        "and {:.0} ns with the same lanes holding still — {:.0} ns a lane a block",
        parked,
        (parked - still) / (TRACKS * 2) as f64
    );
    // Against the mixer with no lanes, measured in the same breath, so that a
    // busy machine slows both sides of the comparison.
    //
    // Holding still, a lane is one value and no row, and the fader is where it
    // is told to be: the whole block is multiplied by one number, a tenth more
    // than with no lanes at all. Going the way of a lane that moves would be
    // several times as much.
    assert!(
        parked < still * 1.4,
        "128 lanes holding still cost {:.0} ns a block over {:.0}, and moving {:.0}",
        parked - still,
        still,
        riding - still
    );
    // Every one of them moving in every block, which no song does: 0.12 ms of
    // a block 5.3 ms long, most of it the glide from each sample to the next,
    // which has to wait for the one before. That is not quite five times a
    // mixer that costs very little standing still. The bound leaves room for a
    // busy machine.
    assert!(
        riding < still * 8.0,
        "128 moving lanes cost {:.0} ns a block over {:.0}",
        riding - still,
        still
    );
}
