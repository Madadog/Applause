//! **The window of the noise remover**: the noise is learned from it, and seen in it.

mod rig;

use applause_studio_shared as _;

use applause_model::clip::{AudioSource, ClipCommand};
use applause_model::ids::{ClipId, TrackId};
use applause_model::plugin::BuiltinId;
use applause_model::track::{TrackCommand, TrackKind};
use applause_session::effects::denoise::Noise;
use applause_studio::theme::Theme;
use applause_studio::App;
use applause_time::MusicalTime;
use egui_kittest::kittest::Queryable;
use rig::Rig;

const TRACK: TrackId = TrackId(1);

/// A plucked note a second over hiss and a hum, with a rest before the first.
fn song() -> App {
    let mut app = App::new();
    let mut seed = 1u32;
    let sound = (0..48_000 * 6).map(|k| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let t = k as f32 / 48_000.0;
        let wave = |hz: f32| (std::f32::consts::TAU * hz * t).sin();
        let hiss = 0.006 * ((seed >> 8) as f32 / (1 << 23) as f32 - 1.0);
        let since = (t - 2.0).rem_euclid(1.0);
        let pluck = if t < 2.0 { 0.0 } else { (-4.0 * since).exp() * (since * 400.0).min(1.0) };
        let note: f32 = (1..14).map(|h| wave(196.0 * h as f32) / (h * h) as f32).sum();
        hiss + 0.008 * wave(50.0) + 0.004 * wave(150.0) + 0.3 * pluck * note
    });
    app.session.adopt_take(41, vec![sound.collect()]);
    app.session.edit(TrackCommand::Add { id: TRACK, kind: TrackKind::Audio, name: "Guitar".into() });
    app.session.edit(ClipCommand::AddAudio {
        track: TRACK,
        clip: ClipId(10),
        source: AudioSource::Take(41),
        start: MusicalTime::ZERO,
        len: MusicalTime::BEAT * 12,
        offset_samples: 0,
    });
    let doc = app.session.document().clone();
    app.session.ids().observe(&doc);
    app
}

#[test]
fn the_noise_is_learned_from_the_window() {
    let mut rig = Rig::within(song(), TRACK, BuiltinId::NoiseRemover, &[], Theme::Dark);
    let learned = |rig: &Rig| {
        let fx = &rig.h.state().session.document().track(TRACK).unwrap().fx;
        assert_eq!(fx.len(), 1);
        fx[0].state.as_ref().and_then(|s| Noise::from_bytes(s))
    };
    assert_eq!(learned(&rig), None);
    rig.h.get_by_label("None is learned yet");
    rig.h.get_by_label("Learn the Noise").click();
    rig.h.run_steps(3);
    let noise = learned(&rig).unwrap_or_else(|| panic!("{}", rig.h.state().status));
    assert!((-46.0..-41.0).contains(&noise.loud()), "{}", noise.loud());
    rig.play(3.4);
    rig.picture();
    rig.h.snapshot("face-denoise-dark");
}
