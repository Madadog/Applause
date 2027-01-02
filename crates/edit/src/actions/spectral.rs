//! **`plugin.take-apart-sound`**: a short sound with a pitch, taken apart
//! into the spectral synth on the selected track, for a layer to play.
//!
//! A file is asked for, so this is an action like `plugin.load-soundfont`;
//! reading it is a [`Request`], done by `drive` ([`taken_apart`]), because
//! this half of the crate reads no files.

use std::path::Path;

use applause_model::command::Category;
use applause_model::document::{Command, Document};
use applause_model::ids::TrackId;
use applause_model::plugin::{BuiltinId, Patch, PluginCommand, PluginRef, PluginSlot};
use applause_session::samples::ENDINGS;
use applause_session::spectral::params::param as p;
use applause_session::spectral::sources::Kind;

use crate::action::{Action, ActionParam, Ctx, Outcome, Picking, Registry, Request};

pub fn install(r: &mut Registry) {
    r.extend([Action::new(
        "plugin.take-apart-sound",
        "Take a Sound Apart…",
        Category::Plugin,
        take_apart,
    )
    .needs(has_spectral, "The selected track does not play the Spectral synth")
    .asking(ActionParam::Path {
        prompt: "A short sound with a pitch (WAV, MP3, FLAC…)",
        default: None,
        picking: Picking::open("Take apart", &ENDINGS),
    })]);
}

fn has_spectral(c: &Ctx) -> bool {
    let track = c.track().and_then(|t| c.doc.track(t));
    let instrument = track.and_then(|t| t.instrument.as_ref());
    instrument.is_some_and(|i| i.plugin == PluginRef::Builtin(BuiltinId::Spectral))
}

fn take_apart(c: &mut Ctx) -> Outcome {
    if !has_spectral(c) {
        return Outcome::refused("there is no spectral synth on this track");
    }
    let (Some(track), Some(path)) = (c.track(), c.text().map(str::trim)) else {
        return Outcome::refused("no file given");
    };
    if path.is_empty() {
        return Outcome::refused("no file given");
    }
    Outcome::request(Request::TakeSoundApart {
        track,
        path: path.into(),
    })
}

/// The command that puts the sound at `path`, taken apart, into the spectral
/// synth on `track`. If no layer that is heard plays a sound, the first does
/// from now on.
pub fn taken_apart(doc: &Document, track: TrackId, path: &Path) -> Result<Command, String> {
    let synth = doc.track(track).and_then(|t| t.instrument.as_ref());
    let synth = synth
        .filter(|i| i.plugin == PluginRef::Builtin(BuiltinId::Spectral))
        .ok_or("there is no spectral synth on this track")?;
    let state = applause_session::take_apart::into_state(path, synth.state.as_deref())?;
    let mut params = synth.params.clone();
    let get = |id: u32| params.iter().find(|(i, _)| *i == id).map(|(_, v)| *v);
    let layers = [1, 2, 4][(get(p::LAYERS).unwrap_or(0.0) as usize).min(2)];
    let sound = Kind::Sound as usize as f64;
    let heard = (0..layers).any(|n| get(p::layer(n, p::KIND)) == Some(sound));
    if !heard {
        let kind = p::layer(0, p::KIND);
        params.retain(|(i, _)| *i != kind);
        params.push((kind, sound));
    }
    Ok(PluginCommand::SetPatch {
        track,
        slot: PluginSlot::Instrument,
        patch: Patch {
            params,
            state: Some(state.into()),
            ..Patch::default()
        },
    }
    .into())
}
