//! **What automation sounds like**: how smoothly a lane moves a fader, how
//! close what is heard is to what is drawn, and whether any of it depends on
//! the size of the blocks the engine happens to be asked for.
//!
//! The source is a steady 1.0, so the level of the left channel *is* the gain
//! the mixer applied at that sample, and every number here is read straight
//! off a bounce. They are printed:
//! `cargo test -p applause-session --test automation_sound -- --nocapture`.
//!
//! Zipper noise is a fader moving in jumps: each jump is a little click, and a
//! row of them a buzz at the rate of the jumps. So the measure is the largest
//! jump between two samples next to each other, against what the drawn line
//! itself moves in one sample.

use applause_session_shared as _;

use applause_model::automation::{AutomationCommand, AutomationTarget};
use applause_model::clip::{AudioSource, ClipCommand};
use applause_model::curve::Interp;
use applause_model::ids::{ClipId, LaneId, TrackId};
use applause_model::tempo::TempoCommand;
use applause_model::track::{TrackCommand, TrackKind};
use applause_session::{Config, Session};
use applause_time::MusicalTime;

const TRACK: TrackId = TrackId(1);
const LANE: LaneId = LaneId(5);
/// Frames in a beat at 120 bpm and 48 kHz.
const BEAT: usize = 24_000;

/// One audio track playing a steady 1.0 for four beats, rendered `block`
/// frames at a time, with a lane on `target` holding `points`.
fn bounce(block: usize, target: AutomationTarget, points: &[(f64, f64, Interp)]) -> (Vec<f32>, Vec<f32>) {
    let mut s = Session::new(Config {
        sample_rate: 48_000.0,
        max_block: block,
        ..Config::default()
    });
    let mut take = vec![vec![1.0; BEAT * 5]];
    if target == AutomationTarget::TrackWidth {
        // Which has something to do only where the sides differ.
        take.push(vec![0.25; BEAT * 5]);
    }
    s.adopt_take(7, take);
    s.edit(TempoCommand::Set { bpm: 120.0 });
    s.edit(TrackCommand::Add {
        id: TRACK,
        kind: TrackKind::Audio,
        name: "dc".into(),
    });
    s.edit(ClipCommand::AddAudio {
        track: TRACK,
        clip: ClipId(2),
        source: AudioSource::Take(7),
        start: MusicalTime::ZERO,
        len: MusicalTime::BEAT * 5,
        offset_samples: 0,
    });
    if let AutomationTarget::ShelfFrequency { shelf } = target {
        // With no gain there is nothing to hear of where it is.
        s.edit(TrackCommand::SetShelf { id: TRACK, shelf, db: 9.0 });
    }
    s.edit(AutomationCommand::AddLane {
        track: TRACK,
        lane: LANE,
        target,
        default: 0.0,
        scale: None,
    });
    for (beat, value, interp) in points {
        s.edit(AutomationCommand::SetPoint {
            track: TRACK,
            lane: LANE,
            at: MusicalTime((beat * MusicalTime::BEAT.0 as f64) as i64),
            value: *value,
            interp: *interp,
            tension: 0.0,
        });
    }
    s.bounce(MusicalTime::ZERO, MusicalTime::BEAT * 4)
}

fn db(x: f32) -> f64 {
    20.0 * f64::from(x.abs().max(1e-9)).log10()
}

/// A fade: unity to −24 dB over two beats, then held.
fn fade() -> Vec<(f64, f64, Interp)> {
    vec![(0.0, 0.0, Interp::Linear), (2.0, -24.0, Interp::Linear)]
}

/// A gate: open and shut every sixteenth of the first two beats.
fn gate() -> Vec<(f64, f64, Interp)> {
    (0..8)
        .map(|i| (f64::from(i) * 0.25, if i % 2 == 0 { 0.0 } else { -60.0 }, Interp::Hold))
        .collect()
}

/// The largest jump between neighbouring samples over `span`, in decibels for
/// a level that is always well above nothing, and as a plain difference.
fn roughest(x: &[f32], span: std::ops::Range<usize>) -> (f64, f32) {
    let (mut in_db, mut plain) = (0.0f64, 0.0f32);
    for w in x[span].windows(2) {
        in_db = in_db.max((db(w[1]) - db(w[0])).abs());
        plain = plain.max((w[1] - w[0]).abs());
    }
    (in_db, plain)
}

#[test]
fn a_fade_is_heard_as_a_fade_and_not_as_a_staircase() {
    let (l, _) = bounce(256, AutomationTarget::TrackGain, &fade());
    let unity = l[10];
    let level: Vec<f32> = l.iter().map(|s| s / unity).collect();

    // What the line itself moves in a sample: 24 dB over two beats.
    let drawn = 24.0 / (2.0 * BEAT as f64);
    let (step, _) = roughest(&level, 200..2 * BEAT - 200);
    // And how far what is heard is from what is drawn, anywhere on the way.
    let worst = (200..2 * BEAT - 200)
        .map(|n| (db(level[n]) - -24.0 * n as f64 / (2.0 * BEAT as f64)).abs())
        .fold(0.0f64, f64::max);
    println!(
        "fade: the roughest step is {:.5} dB, {:.1} times what the line moves in a sample; \
         never more than {worst:.3} dB from the line",
        step,
        step / drawn
    );
    assert!(
        step < drawn * 3.0,
        "a fade moves in jumps of {step:.5} dB where the line moves {drawn:.5} a sample"
    );
    assert!(worst < 0.1, "a fade is heard {worst:.3} dB from where it is drawn");
    assert!((db(level[3 * BEAT]) - -24.0).abs() < 0.01, "and it ends where it was drawn to");
}

#[test]
fn a_gate_opens_and_shuts_without_a_click_and_on_time() {
    let (l, _) = bounce(256, AutomationTarget::TrackGain, &gate());
    let unity = l[10];
    let level: Vec<f32> = l.iter().map(|s| s / unity).collect();

    // A hard step would be a jump of the whole level in one sample.
    let (_, jump) = roughest(&level, 100..2 * BEAT);
    // How long the second step (shut → open, at half a beat) takes to get
    // from a tenth of the way to nine tenths, and where its middle falls.
    let edge = BEAT / 2;
    let around = edge - 600..edge + 600;
    let first = |over: f32| around.clone().find(|n| level[*n] >= over).unwrap_or(around.end);
    let (tenth, half, most) = (first(0.1), first(0.5), first(0.9));
    println!(
        "gate: the largest jump in one sample is {:.4} of the level; an edge takes {} samples \
         ({:.2} ms) and its middle is {} samples from where it is drawn",
        jump,
        most - tenth,
        (most - tenth) as f64 / 48.0,
        half as i64 - edge as i64
    );
    assert!(jump < 0.08, "a step is heard as a click: {jump} of the level in one sample");
    assert!(most - tenth < 240, "and it is still a step: {} samples", most - tenth);
    assert!(
        (half as i64 - edge as i64).abs() < 48,
        "an edge lands {} samples from where it is drawn",
        half as i64 - edge as i64
    );
    // Shut is shut, and open is open.
    assert!(level[edge - 2_000].abs() < 0.002 && (level[edge + 2_000] - 1.0).abs() < 0.002);
}

#[test]
fn a_pan_sweep_moves_without_steps() {
    let sweep = [(0.0, -0.8, Interp::Linear), (2.0, 0.8, Interp::Linear)];
    let (l, r) = bounce(256, AutomationTarget::TrackPan, &sweep);
    let (step_l, _) = roughest(&l, 200..2 * BEAT - 200);
    let (step_r, _) = roughest(&r, 200..2 * BEAT - 200);
    // The whole sweep moves either channel some tens of decibels over
    // 48 000 samples; a block of it at once would be a hundred times this.
    println!("pan: the roughest step is {step_l:.5} dB on the left and {step_r:.5} dB on the right");
    assert!(step_l < 0.01 && step_r < 0.01, "a pan sweep moves in jumps: {step_l} / {step_r} dB");
    assert!(l[100] > r[100] * 2.0 && r[2 * BEAT + 100] > l[2 * BEAT + 100] * 2.0);
}

#[test]
fn what_is_bounced_does_not_depend_on_the_size_of_the_blocks() {
    for (name, target, points) in [
        ("fade", AutomationTarget::TrackGain, fade()),
        ("gate", AutomationTarget::TrackGain, gate()),
        (
            "pan",
            AutomationTarget::TrackPan,
            vec![(0.0, -0.8, Interp::Linear), (2.0, 0.8, Interp::Linear)],
        ),
        (
            "low shelf",
            AutomationTarget::TrackShelf { shelf: applause_model::track::Shelf::Low },
            vec![(0.0, 0.0, Interp::Linear), (2.0, 9.0, Interp::Hold), (3.0, 0.0, Interp::Hold)],
        ),
        (
            "low shelf frequency",
            AutomationTarget::ShelfFrequency { shelf: applause_model::track::Shelf::Low },
            vec![(0.0, 20.0, Interp::Linear), (2.0, 90.0, Interp::Hold), (3.0, 900.0, Interp::Hold)],
        ),
        (
            "width",
            AutomationTarget::TrackWidth,
            vec![(0.0, 0.0, Interp::Linear), (2.0, 1.7, Interp::Hold), (3.0, 1.0, Interp::Hold)],
        ),
    ] {
        let (small, _) = bounce(32, target, &points);
        let heard = |x: &f32| (x - small[0]).abs() > 1e-3;
        assert!(small.iter().any(heard), "{name}: the lane does nothing");
        let mut worst = 0.0f32;
        for block in [100, 256, 1000] {
            let (other, _) = bounce(block, target, &points);
            assert_eq!(small.len(), other.len());
            let apart = small.iter().zip(&other).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
            worst = worst.max(apart);
        }
        println!("{name}: blocks of 32, 100, 256 and 1000 are at most {worst:e} apart");
        assert!(
            worst == 0.0,
            "{name}: the same lane bounced in different blocks is {worst:e} apart"
        );
    }
}

/// The steady 1.0 through a utility set 20 dB down, with a lane on its bypass
/// that takes it out for the second beat.
fn switched(block: usize) -> Vec<f32> {
    use applause_model::ids::ProcessorId;
    use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
    let mut s = Session::new(Config {
        sample_rate: 48_000.0,
        max_block: block,
        ..Config::default()
    });
    s.adopt_take(7, vec![vec![1.0; BEAT * 5]]);
    s.edit(TempoCommand::Set { bpm: 120.0 });
    s.edit(TrackCommand::Add {
        id: TRACK,
        kind: TrackKind::Audio,
        name: "dc".into(),
    });
    s.edit(ClipCommand::AddAudio {
        track: TRACK,
        clip: ClipId(2),
        source: AudioSource::Take(7),
        start: MusicalTime::ZERO,
        len: MusicalTime::BEAT * 5,
        offset_samples: 0,
    });
    s.edit(PluginCommand::Insert {
        track: TRACK,
        slot: PluginSlot::Fx(0),
        id: ProcessorId(9),
        plugin: PluginRef::Builtin(BuiltinId::Gain),
    });
    s.edit(PluginCommand::SetParam {
        track: TRACK,
        slot: PluginSlot::Fx(0),
        param: 0,
        value: -20.0,
    });
    s.edit(AutomationCommand::AddLane {
        track: TRACK,
        lane: LANE,
        target: AutomationTarget::PluginBypass { processor: ProcessorId(9) },
        default: 0.0,
        scale: None,
    });
    for (beat, value) in [(0, 0.0), (1, 1.0), (2, 0.0)] {
        s.edit(AutomationCommand::SetPoint {
            track: TRACK,
            lane: LANE,
            at: MusicalTime::BEAT * beat,
            value,
            interp: Interp::Hold,
            tension: 0.0,
        });
    }
    s.bounce(MusicalTime::ZERO, MusicalTime::BEAT * 4).0
}

#[test]
fn a_lane_on_a_plugins_bypass_takes_it_out_and_puts_it_back_on_the_sample() {
    let l = switched(256);
    let unity = l[BEAT + 2_000];
    let down = l[2_000] / unity;
    assert!((db(down) - -20.0).abs() < 0.05, "in circuit it is 20 dB down: {}", db(down));
    // Out on the very sample the lane says, and back in on the one it says.
    let (out, back) = (BEAT, 2 * BEAT);
    assert!((l[out - 1] / unity - down).abs() < 1e-3 && (l[out] / unity - 1.0).abs() < 1e-3);
    assert!((l[back - 1] / unity - 1.0).abs() < 1e-3 && (l[back] / unity - down).abs() < 1e-3);
    // And the same to the bit however the song is cut into blocks.
    for block in [32, 100, 1000] {
        assert!(switched(block) == l, "blocks of {block} switch somewhere else");
    }
}

#[test]
fn the_foot_of_a_fader_is_silence_and_sixty_down_is_what_it_was() {
    use applause_model::automation::{GAIN_MIN, GAIN_OFF};
    // A lane that goes to the foot ends in nothing at all.
    let fade = [(0.0, 0.0, Interp::Linear), (2.0, GAIN_OFF, Interp::Linear)];
    let (l, _) = bounce(256, AutomationTarget::TrackGain, &fade);
    assert!(l[BEAT] != 0.0, "half way down it is still heard");
    assert!(
        // (The fader's own glide gets there as a glide does: never quite.)
        l[2 * BEAT + 2_000..].iter().all(|s| s.abs() < 1e-12),
        "the foot of a gain lane still lets {} through",
        l[3 * BEAT]
    );
    // Where an older project's fader could go no lower, it is as loud as it was.
    let (unity, _) = bounce(256, AutomationTarget::TrackGain, &[(0.0, 0.0, Interp::Hold)]);
    let (low, _) = bounce(256, AutomationTarget::TrackGain, &[(0.0, GAIN_MIN, Interp::Hold)]);
    assert!((db(low[BEAT] / unity[BEAT]) - GAIN_MIN).abs() < 0.01);
}
