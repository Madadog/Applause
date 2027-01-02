//! **`reference.*`**: a finished song to hold this one up to.
//!
//! It is an audio track that is not in the mix
//! ([`Track::reference`](applause_model::track::Track::reference)): it goes past the
//! master, is heard only instead of the song, and is in nothing that is exported. What is
//! louder sounds better, so the first thing to do with one is to make it as loud as the
//! song is, and adding one does.

use applause_model::command::Category;
use applause_model::ids::TrackId;
use applause_model::prefs::PrefsCommand;
use applause_model::track::{TrackCommand, TrackKind};
use applause_session::samples::ENDINGS;
use applause_time::MusicalTime;

use crate::action::{Action, ActionParam, Ctx, Outcome, Picking, Registry, Request};

pub fn install(r: &mut Registry) {
    let t = Category::Track;
    r.extend([
        Action::new("reference.toggle", "Hear the Reference, Not the Song", t, |c| {
            let on = !c.prefs.monitor_reference;
            Outcome::request(Request::Prefs(PrefsCommand::SetMonitorReference { on }))
        })
        .when(|c| has_one(c) || c.prefs.monitor_reference)
        .or_say(|_| Some("There is no reference track to hear"))
        .switch(|c| c.prefs.monitor_reference),
        Action::new("reference.add", "Add a Reference Song…", t, add).asking(ActionParam::Path {
            prompt: "A finished song to compare this one with",
            default: None,
            picking: Picking::open("Add", &ENDINGS),
        }),
        Action::new("reference.track", "Use the Track as a Reference", t, |c| {
            let on = !audio(c).any(|(_, on)| on);
            let cmds = audio(c).map(|(id, _)| TrackCommand::SetReference { id, on }.into());
            Outcome::commands(cmds.collect())
        })
        .needs(|c| audio(c).next().is_some(), "Select an audio track first")
        .switch(|c| audio(c).any(|(_, on)| on)),
        Action::new("reference.match", "Make the Reference as Loud as the Song", t, |_| {
            Outcome::request(Request::MatchReference { asked: true })
        })
        .when(has_one)
        .or_say(|_| Some("There is no reference track")),
        Action::new("reference.match-tone", "Match the Tone of the Reference…", t, |c| {
            match c.number() {
                Some(n) if (0.0..=100.0).contains(&n) => {
                    Outcome::request(Request::MatchTone { part: n as f32 / 100.0 })
                }
                _ => Outcome::refused("that is not between 0 and 100 %"),
            }
        })
        .when(has_one)
        .or_say(|_| Some("There is no reference track"))
        .asking(ActionParam::Number {
            prompt: "How far of the way to the reference, in %",
            default: Some(|_| 50.0),
        }),
    ]);
}

fn has_one(c: &Ctx) -> bool {
    c.doc.tracks.iter().any(|t| t.reference)
}

/// The selected audio tracks, and which of them are references.
fn audio<'a>(c: &'a Ctx) -> impl Iterator<Item = (TrackId, bool)> + 'a {
    let tracks = c.edit.selection.tracks();
    let those = c.doc.tracks.iter().filter(move |t| tracks.contains(t.id));
    those.filter(|t| t.kind == TrackKind::Audio).map(|t| (t.id, t.reference))
}

fn add(c: &mut Ctx) -> Outcome {
    let Some(path) = c.text().map(str::trim).filter(|s| !s.is_empty()) else {
        return Outcome::refused("no file given");
    };
    let path = std::path::PathBuf::from(path);
    let name = path.file_stem().map_or("Reference".into(), |s| s.to_string_lossy().into_owned());
    let id = c.ids.track();
    Outcome {
        commands: vec![
            TrackCommand::Add { id, kind: TrackKind::Audio, name }.into(),
            TrackCommand::SetReference { id, on: true }.into(),
        ],
        requests: vec![
            Request::ImportAudio { track: id, path, at: MusicalTime::ZERO, fit: Default::default() },
            Request::MatchReference { asked: false },
        ],
        ..Outcome::nothing()
    }
}
