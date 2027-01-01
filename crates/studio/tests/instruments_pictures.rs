//! **The instruments' faces, with notes in them**, as pictures. One test for all
//! of them, for the reason `faces_pictures.rs` gives.

mod rig;

use applause_studio_shared as _;

use applause_model::plugin::BuiltinId;
use applause_session::synth::graph::{self, Sketch};
use applause_session::synth::matrix::{Dest, Source};
use applause_session::synth::param as p;
use applause_studio::theme::Theme;

use rig::{Rig, CHORDS, DRUMS};

#[test]
fn the_instruments_with_notes_in_them() {
    let mut seen = egui_kittest::SnapshotResults::new();
    let mut shoot = |name: String, rig: &mut Rig| {
        rig.picture();
        seen.add(rig.h.try_snapshot(name));
    };
    for theme in [Theme::Dark, Theme::Light] {
        let named = |what: &str| format!("face-{what}-{}", theme.name().to_lowercase());
        let cord = |n: u32, from: Source, to: Dest, by: f32| {
            [
                (p::source(n), from as u8 as f32),
                (p::dest(n), to as u8 as f32),
                (p::amount(n), to.amount(by)),
            ]
        };
        let mut sets = vec![
            (p::MORPH, 0.35),
            (p::WAVE_2, 4.0),
            (p::PWM_2, 0.3),
            (p::FINE_2, 8.0),
            (p::OSC_LEVEL_2, 0.8),
            (p::SUB_LEVEL, 0.4),
            (p::UNISON, 5.0),
            (p::FILTER, 2.0),
            (p::CUTOFF, 900.0),
            (p::RESONANCE, 3.0),
            (p::DRIVE, 0.3),
            (p::ENV_AMOUNT, 1.5),
            (p::FENV_ATTACK, 0.05),
            (p::FENV_DECAY, 1.2),
            (p::FENV_SUSTAIN, 0.3),
            (p::FENV_CURVE, 0.5),
            (p::RELEASE, 0.8),
            (p::LFO_PITCH, 0.15),
            (p::LFO_2_RATE, 0.8),
            (p::LFO_2_SHAPE, 1.0),
            (p::CHORUS, 0.4),
            (p::LEVEL, 0.35),
        ];
        sets.extend(cord(0, Source::Lfo2, Dest::Width2, 0.25));
        sets.extend(cord(1, Source::Velocity, Dest::Cutoff, 1.5));
        sets.extend(cord(2, Source::FreeEnv, Dest::Wave, 1.0));
        sets.extend(cord(3, Source::Key, Dest::Detune, -0.3));
        let mut rig = Rig::playing(CHORDS, BuiltinId::PolySynth, &sets, theme);
        let id = rig.processor;
        rig.h.state_mut().faces.state(id).synth.tab = 1;
        rig.play(2.6);
        shoot(named("synth"), &mut rig);

        // And the graph inside a note of it.
        let mut drawn = Sketch::empty(&graph::SHAPE);
        drawn.insert_before(graph::AMP, graph::Kind::Fold);
        drawn.insert_before(graph::OUT, graph::Kind::Comb);
        drawn.also(graph::OSC_2, graph::AMP);
        drawn.send(graph::SUB, graph::AMP);
        let mut with = sets.clone();
        with.extend(drawn.changes());
        with.extend(cord(4, Source::FreeEnv, Dest::Fx1, 0.4));
        let mut rig = Rig::playing(CHORDS, BuiltinId::PolySynth, &with, theme);
        let id = rig.processor;
        rig.h.state_mut().faces.state(id).synth.graph = true;
        rig.play(2.6);
        shoot(named("synth-graph"), &mut rig);

        // A struck kit, its snare hit off the middle and one drum muted.
        use applause_session::drums::{param, Slot};
        let sets = [
            (param::KIT, 20.0),
            (param::of(Slot::Snare, param::STRIKE), 45.0),
            (param::of(Slot::Snare, param::SIZE), 30.0),
            (param::of(Slot::Snare, param::SLOT_TUNE), -2.0),
            (param::of(Slot::Crash, param::MUTE), 1.0),
            (param::of(Slot::ClosedHat, param::LEVEL), -4.0),
            (param::ROOM, 20.0),
        ];
        let mut rig = Rig::playing(DRUMS, BuiltinId::DrumMachine, &sets, theme);
        let id = rig.processor;
        rig.h.state_mut().faces.state(id).drums.slot = Slot::Snare as usize;
        // Just after the snare.
        rig.play(2.5);
        shoot(named("drums"), &mut rig);
    }
}
