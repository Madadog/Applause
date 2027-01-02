//! **`outputs.*`**: what goes straight to other outputs of the sound card, and not into the
//! song: a mix for a singer's headphones above all.
//!
//! Such a mix is a bus that goes to a pair of outputs
//! ([`Track::outputs`](applause_model::track::Track::outputs)), and a send from everything
//! that goes to the master, taken before its fader: so what is done at the desk while
//! somebody sings does not change what they hear.

use applause_model::command::Category;
use applause_model::document::{Command, Document};
use applause_model::ids::TrackId;
use applause_model::prefs::PrefsCommand;
use applause_model::routing::{Route, RoutingCommand};
use applause_model::track::{pair_name, Track, TrackCommand, TrackKind, LAST_PAIR};

use crate::action::{Action, ActionParam, Ctx, Outcome, Registry, Request};
use crate::selection::Selection;

pub fn install(r: &mut Registry) {
    let t = Category::Track;
    r.extend([
        Action::new("outputs.add-headphones", "Add a Headphone Mix", t, add)
            .when(|c| free(c.doc).is_some())
            .or_say(|_| Some("Every pair of outputs has something on it")),
        Action::new("outputs.as-the-song", "Make the Headphone Mix Like the Song", t, |c| {
            let cmds: Vec<Command> =
                phones(c).iter().flat_map(|id| like_the_song(c.doc, *id)).collect();
            match cmds.is_empty() {
                true => Outcome::refused("it is like the song already"),
                false => Outcome::commands(cmds),
            }
        })
        .when(|c| !phones(c).is_empty())
        .or_say(|_| Some("There is no headphone mix")),
        Action::new("outputs.click", "Metronome in the Headphones Only", t, |c| {
            let on = !c.prefs.click_in_phones;
            Outcome::request(Request::Prefs(PrefsCommand::SetClickInPhones { on }))
        })
        .switch(|c| c.prefs.click_in_phones),
        Action::new("outputs.set", "Send the Track Straight to Outputs…", t, |c| {
            let last = 2 * u32::from(LAST_PAIR) + 1;
            let pair = match c.number().map(|n| n as u32) {
                Some(1 | 2) => None,
                Some(n) if (3..=last + 1).contains(&n) => Some(((n - 1) / 2) as u8),
                _ => return Outcome::refused(format!("that is not between 1 and {}", last + 1)),
            };
            let tracks = c.edit.selection.tracks();
            let those = c.doc.tracks.iter().filter(|t| tracks.contains(t.id) && t.outputs != pair);
            let cmds = those.map(|t| TrackCommand::SetOutputs { id: t.id, pair }.into());
            Outcome::commands(cmds.collect())
        })
        .needs(|c| c.doc.tracks.iter().any(|t| c.edit.selection.tracks().contains(t.id)), "Select a track first")
        .asking(ActionParam::Number {
            prompt: "The first of the two: 3 for outputs 3 and 4, or 1 to be in the song",
            default: Some(|c| {
                let tracks = c.edit.selection.tracks();
                let one = c.doc.tracks.iter().find(|t| tracks.contains(t.id));
                f64::from(one.and_then(|t| t.outputs).map_or(3, |p| 2 * p + 1))
            }),
        }),
    ]);
}

/// The first pair that nothing goes to.
fn free(doc: &Document) -> Option<u8> {
    (1..=LAST_PAIR).find(|p| doc.tracks.iter().all(|t| t.outputs != Some(*p)))
}

fn is_phones(t: &Track) -> bool {
    t.kind == TrackKind::Bus && t.outputs.is_some()
}

/// The headphone mixes that are selected, or all there are if none is.
fn phones(c: &Ctx) -> Vec<TrackId> {
    let tracks = c.edit.selection.tracks();
    let all = || c.doc.tracks.iter().filter(|t| is_phones(t)).map(|t| t.id);
    let some: Vec<TrackId> = all().filter(|id| tracks.contains(*id)).collect();
    if some.is_empty() { all().collect() } else { some }
}

/// What sends everything that is in the song to `bus`, each as loud as it is in the song.
/// What is in the song by way of another track gets there by way of it too.
fn like_the_song(doc: &Document, bus: TrackId) -> Vec<Command> {
    let mut out: Vec<Command> = Vec::new();
    let those = doc.tracks.iter().filter(|t| t.in_song() && t.route == Route::Master);
    for t in those.filter(|t| t.id != bus) {
        let (id, dest, level_db, pre) = (t.id, bus, t.gain_db, true);
        match t.sends.iter().find(|s| s.dest == bus) {
            None => out.push(RoutingCommand::AddSend { id, dest, level_db, pre }.into()),
            Some(s) => {
                if s.level_db != level_db {
                    out.push(RoutingCommand::SetSendLevel { id, dest, level_db }.into());
                }
                if !s.pre {
                    out.push(RoutingCommand::SetSendPre { id, dest, pre }.into());
                }
            }
        }
    }
    out
}

fn add(c: &mut Ctx) -> Outcome {
    let Some(pair) = free(c.doc) else {
        return Outcome::refused("every pair of outputs has something on it");
    };
    let id = c.ids.track();
    let many = c.doc.tracks.iter().filter(|t| is_phones(t)).count();
    let name = match many {
        0 => "Headphones".to_string(),
        n => format!("Headphones {}", n + 1),
    };
    let mut cmds: Vec<Command> = vec![
        TrackCommand::Add { id, kind: TrackKind::Bus, name }.into(),
        TrackCommand::SetOutputs { id, pair: Some(pair) }.into(),
    ];
    cmds.extend(like_the_song(c.doc, id));
    let mut selection = Selection::new();
    selection.select_track(id);
    Outcome {
        status: Some(format!(
            "{}: the sends to it are the mix in the headphones",
            pair_name(pair)
        )),
        ..Outcome::selecting(cmds, selection)
    }
}
