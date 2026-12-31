//! **Every face, with sound in it**, as a picture: the mix playing through it,
//! in two themes or three, with nothing of the window around it.
//!
//! One test for all of them, because each harness here makes a graphics device
//! of its own and two at once is one too many for the Vulkan loader (see
//! `tests/snapshot.rs`).

mod rig;

use applause_studio_shared as _;

use applause_model::plugin::BuiltinId;
use applause_studio::theme::Theme;

use rig::{Rig, BASS, CHORDS, DRUMS, TUNE};

#[test]
fn every_face_with_sound_in_it() {
    use applause_session::effects::eq::{param, Field as F};
    let mut seen = egui_kittest::SnapshotResults::new();
    let mut shoot = |name: String, rig: &mut Rig| {
        rig.picture();
        seen.add(rig.h.try_snapshot(name));
    };

    for theme in [Theme::Dark, Theme::Light, Theme::Midnight] {
        let named = |what: &str| format!("face-{what}-{}", theme.name().to_lowercase());
        let eq = [
            (param(3, F::On), 1.0),
            (param(3, F::Kind), 3.0),
            (param(3, F::Freq), 70.0),
            (param(3, F::Slope), 3.0),
            (param(1, F::Freq), 520.0),
            (param(1, F::Gain), -6.5),
            (param(2, F::Gain), 4.0),
            (param(4, F::On), 1.0),
            (param(4, F::Freq), 2_400.0),
            (param(4, F::Gain), 5.0),
            (param(4, F::Range), -9.0),
            (param(4, F::Threshold), -60.0),
        ];
        let mut rig = Rig::new(CHORDS, BuiltinId::Eq, &eq, theme);
        let id = rig.processor;
        let state = rig.h.state_mut().faces.state(id);
        state.eq.picked = Some(4);
        state.eq.beside = Some(TUNE);
        rig.play(2.5);
        shoot(named("eq"), &mut rig);

        if theme == Theme::Midnight {
            continue;
        }
        use applause_session::effects::{Compressor as C, Gate as G};
        let pump = [
            (C::THRESHOLD, -30.0),
            (C::RATIO, 5.0),
            (C::KNEE, 9.0),
            (C::RELEASE, 160.0),
            (C::MAKEUP, 3.0),
        ];
        let mut rig = Rig::new(BASS, BuiltinId::Compressor, &pump, theme);
        rig.key(DRUMS);
        rig.play(5.0);
        shoot(named("compressor"), &mut rig);

        let tight = [
            (G::THRESHOLD, -30.0),
            (G::HYSTERESIS, 8.0),
            (G::RANGE, -24.0),
            (G::HOLD, 40.0),
        ];
        let mut rig = Rig::new(DRUMS, BuiltinId::Gate, &tight, theme);
        rig.play(5.0);
        shoot(named("gate"), &mut rig);

        use applause_session::effects::Delay as D;
        let ping = [
            (D::SYNC, 1.0),
            (D::DIVISION, 7.0),
            (D::PATTERN, 1.0),
            (D::FEEDBACK, 0.62),
            (D::LOW_CUT, 180.0),
            (D::HIGH_CUT, 5_500.0),
            (D::DUCK, 6.0),
        ];
        let mut rig = Rig::new(DRUMS, BuiltinId::Delay, &ping, theme);
        rig.play(3.0);
        shoot(named("delay"), &mut rig);
        for (name, morph) in [("delay-blurred", 0.3), ("delay-reverb", 1.0)] {
            let set = [&ping[..], &[(D::MORPH, morph)]].concat();
            let mut rig = Rig::new(DRUMS, BuiltinId::Delay, &set, theme);
            rig.play(3.0);
            shoot(named(name), &mut rig);
        }

        use applause_session::effects::Reverb as R;
        let hall = [
            (R::MODE, 2.0),
            (R::ROOM, 0.6),
            (R::DECAY, 2.4),
            (R::BASS, 1.3),
            (R::DAMP, 0.55),
            (R::PRE_DELAY, 60.0),
        ];
        let mut rig = Rig::new(DRUMS, BuiltinId::Reverb, &hall, theme);
        rig.play(2.1);
        shoot(named("reverb"), &mut rig);
        let rooms = [
            (R::MODE, 5.0),
            (R::DECAY, 0.8),
            (R::BEYOND, 5.0),
            (R::DOOR, 0.5),
        ];
        let mut rig = Rig::new(DRUMS, BuiltinId::Reverb, &rooms, theme);
        rig.play(2.1);
        shoot(named("reverb-rooms"), &mut rig);
        let walls = [(R::MODE, 6.0), (R::DECAY, 1.2), (R::ROUGH, 0.7)];
        let mut rig = Rig::new(DRUMS, BuiltinId::Reverb, &walls, theme);
        rig.play(2.1);
        shoot(named("reverb-box"), &mut rig);

        use applause_session::effects::Saturator as S;
        let tube = [
            (S::CURVE, 2.0),
            (S::DRIVE, 5.0),
            (S::MIX, 0.8),
            (S::CLEAN, 1.0),
            (S::ABOVE, 110.0),
        ];
        let mut rig = Rig::new(BASS, BuiltinId::Saturator, &tube, theme);
        rig.play(2.1);
        shoot(named("saturator"), &mut rig);

        use applause_session::effects::Filter as Sweep;
        let sweep = [
            (Sweep::CUTOFF, 900.0),
            (Sweep::Q, 3.0),
            (Sweep::SLOPE, 1.0),
            (Sweep::SWEEP, 1.5),
            (Sweep::RATE, 0.7),
            (Sweep::SPREAD, 60.0),
            (Sweep::FOLLOW, 0.8),
        ];
        let mut rig = Rig::new(CHORDS, BuiltinId::Filter, &sweep, theme);
        rig.play(2.1);
        shoot(named("filter"), &mut rig);

        use applause_session::effects::Chorus;
        let three = [
            (Chorus::VOICES, 3.0),
            (Chorus::DEPTH, 6.0),
            (Chorus::RATE, 0.6),
        ];
        let mut rig = Rig::new(CHORDS, BuiltinId::Chorus, &three, theme);
        rig.play(4.6);
        shoot(named("chorus"), &mut rig);
        use applause_session::effects::Flanger;
        let jet = [(Flanger::DEPTH, 2.5), (Flanger::FEEDBACK, 0.65)];
        let mut rig = Rig::new(CHORDS, BuiltinId::Flanger, &jet, theme);
        rig.play(4.6);
        shoot(named("flanger"), &mut rig);

        use applause_session::effects::StereoUtil;
        let wide = [
            (StereoUtil::WIDTH, 1.5),
            (StereoUtil::BASS, 120.0),
            (StereoUtil::SIDE, 2.0),
        ];
        let mut rig = Rig::new(CHORDS, BuiltinId::StereoUtil, &wide, theme);
        rig.play(2.1);
        shoot(named("stereo"), &mut rig);
        let mut rig = Rig::new(CHORDS, BuiltinId::Gain, &[(0, -6.0)], theme);
        rig.play(2.1);
        shoot(named("gain"), &mut rig);

        use applause_model::plugin::MachineId;
        let id = BuiltinId::Machine(MachineId::TapeEcho);
        let mut rig = Rig::new(CHORDS, id, &[(2, 60.0)], theme);
        rig.play(2.1);
        shoot(named("tape-echo"), &mut rig);
        let mut rig = Rig::new(BASS, BuiltinId::GuitarAmp, &[], theme);
        rig.play(2.1);
        shoot(named("guitar-amp"), &mut rig);
        let mut rig = Rig::new(DRUMS, BuiltinId::Room, &[], theme);
        rig.play(2.1);
        shoot(named("room"), &mut rig);
        let mut rig = Rig::new(DRUMS, BuiltinId::DrumBus, &[(2, 40.0)], theme);
        rig.play(2.1);
        shoot(named("drum-bus"), &mut rig);
        // As it is when it is chosen from the list: all of it, and not only
        // what it has that others have not.
        use applause_session::strings::{instruments::Instrument, params::Values};
        let mut v = Values::default();
        for (id, x) in Instrument::named("String Orchestra").unwrap().params() {
            v.set(id, x);
        }
        let sets: Vec<_> = v.infos().iter().map(|i| (i.id, i.value)).collect();
        let mut rig = Rig::playing(CHORDS, BuiltinId::Strings, &sets, theme);
        rig.play(2.1);
        shoot(named("string-orchestra"), &mut rig);
    }
}
