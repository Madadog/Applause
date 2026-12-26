//! **The wavetable synth's window, with notes in it**, a picture of each page:
//! two of them kept, the others only drawn, since what they show changes with
//! every sound there is.

mod rig;

use applause_studio_shared as _;

use applause_model::ids::TrackId;
use applause_model::plugin::{BuiltinId, Patch, PluginCommand, PluginSlot};
use applause_session::wavetable::presets;
use applause_studio::theme::Theme;
use egui_kittest::kittest::Queryable;

use rig::Rig;

/// The synth on `track` with one of its own sounds.
fn sounding(track: TrackId, name: &str, theme: Theme) -> Rig {
    let mut rig = Rig::playing(track, BuiltinId::Wavetable, &[], theme);
    let one = presets().iter().find(|p| p.name == name).unwrap();
    let patch = Patch {
        params: one.sets.iter().map(|s| (s.0, s.1.into())).collect(),
        state: one.state.clone().map(Into::into),
        sounds: Default::default(),
    };
    let slot = PluginSlot::Instrument;
    let set = PluginCommand::SetPatch { track, slot, patch };
    rig.h.state_mut().session.edit_all([set.into()]);
    rig
}

fn press(rig: &mut Rig, names: &[&str]) {
    for name in names {
        rig.h.get_by_label(name).click();
        rig.run(0.6);
    }
}

#[test]
fn it_looks_like_this() {
    let mut seen = egui_kittest::SnapshotResults::new();
    let pages: [(&str, &str, Theme, &[&str]); 9] = [
        ("wavetable-dark", "Half Time", Theme::Dark, &[]),
        (
            "wavetable-light",
            "Half Time",
            Theme::Light,
            &["Tables page"],
        ),
        ("wt-env", "Half Time", Theme::Dark, &["Envelopes"]),
        ("wt-lfo", "Half Time", Theme::Light, &["LFOs"]),
        ("wt-low", "Half Time", Theme::Dark, &["Sub and noise"]),
        ("wt-play", "Half Time", Theme::Dark, &["Playing"]),
        ("wt-routes", "Half Time", Theme::Dark, &["Modulation page"]),
        ("wt-audio", "Half Time", Theme::Dark, &["Audio rate page"]),
        ("wt-effects", "Half Time", Theme::Dark, &["Effects page"]),
    ];
    let only = std::env::var("ONLY").ok();
    for (name, sound, theme, press_these) in pages {
        if only.as_ref().is_some_and(|o| !name.contains(o.as_str())) {
            continue;
        }
        let sound = std::env::var("SOUND").unwrap_or(sound.into());
        let mut rig = sounding(rig::CHORDS, &sound, theme);
        press(&mut rig, press_these);
        rig.play(2.6);
        rig.picture();
        seen.add(rig.h.try_snapshot(name));
    }
}
