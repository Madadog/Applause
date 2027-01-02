//! **`version.*`** — other timelines for a track: all its clips, their takes and
//! its automation at once. See [`applause_model::versions`].

use applause_model::command::Category;
use applause_model::document::Command;
use applause_model::ids::IdAlloc;
use applause_model::track::Track;
use applause_model::versions::{Version, VersionCommand};

use super::*;
use crate::action::{Action, ActionParam, Ctx, Outcome, Registry};

pub fn install(r: &mut Registry) {
    let t = Category::Track;
    r.extend([
        Action::new("version.new", "New Empty Version", t, |c| add(c, false)).needs(has_track, "Select a track first"),
        Action::new("version.duplicate", "Duplicate Version", t, |c| add(c, true)).needs(has_track, "Select a track first"),
        Action::new("version.next", "Next Version", t, |c| step(c, 1)).needs(has_versions, "The selected track has only one version"),
        Action::new("version.previous", "Previous Version", t, |c| step(c, -1)).needs(has_versions, "The selected track has only one version"),
        Action::new("version.choose", "Go to Version…", t, |c| {
            let n = c.number().unwrap_or(0.0) as usize;
            to(c, |t| n.checked_sub(1).filter(|i| *i < t.versions.len()))
        })
        .needs(has_versions, "The selected track has only one version")
        .asking(ActionParam::Number {
            prompt: "Version number",
            // The next one: this one is there already.
            default: Some(|c| {
                current(c).map_or(1.0, |(t, i)| ((i + 1) % t.versions.len()) as f64 + 1.0)
            }),
        }),
        Action::new("version.rename", "Rename Version…", t, rename)
            .needs(has_versions, "The selected track has only one version")
            .asking(ActionParam::Text {
                prompt: "Version name",
                default: Some(|c| {
                    current(c).map_or_else(String::new, |(t, i)| t.versions[i].name.clone())
                }),
            }),
        Action::new("version.delete", "Delete Version", t, delete).needs(has_versions, "The selected track has only one version"),
    ]);
}

fn of(t: &Track) -> Option<usize> {
    t.versions.iter().position(|v| Some(v.id) == t.version)
}

/// The lead track, and which version it is on.
fn current<'a>(c: &'a Ctx) -> Option<(&'a Track, usize)> {
    let t = c.doc.track(c.track()?)?;
    Some((t, of(t)?))
}

fn has_versions(c: &Ctx) -> bool {
    current(c).is_some()
}

const RECORDING: &str = "stop recording first: the take goes to the version it was played on";

/// The selected tracks. None if one of them is being recorded.
fn free(c: &Ctx) -> Option<Vec<Track>> {
    let rolling = c.transient.playing && c.transient.recording;
    let all = c.edit.selection.tracks().sorted().filter_map(|id| c.doc.tracks.iter().find(|t| t.id == id));
    let all: Vec<Track> = all.cloned().collect();
    (!(rolling && all.iter().any(|t| t.arm))).then_some(all)
}

/// The first number no version has for a name.
fn name(t: &Track, taken: usize) -> String {
    (taken + 1..)
        .map(|n| format!("Version {n}"))
        .find(|n| t.versions.iter().all(|v| v.name != *n))
        .unwrap_or_default()
}

fn copy_of(t: &Track, ids: &mut IdAlloc, into: &mut Version) {
    let mut t = t.clone();
    // Whatever else it has is not what is copied.
    t.versions.clear();
    crate::ops::tracks::renumber(&mut t, ids);
    into.clips = t.clips;
    into.midi_takes = t.midi_takes;
    into.audio_clips = t.audio_clips;
    into.takes = t.takes;
    into.lanes = t.lanes;
}

fn add(c: &mut Ctx, copied: bool) -> Outcome {
    let Some(tracks) = free(c) else {
        return Outcome::refused(RECORDING);
    };
    let mut cmds: Vec<Command> = Vec::new();
    let mut last = String::new();
    for t in &tracks {
        let track = t.id;
        let mut taken = t.versions.len();
        if t.versions.is_empty() {
            let (version, name) = (c.ids.version(), "Version 1".to_string());
            cmds.push(VersionCommand::Begin { track, version, name }.into());
            taken = 1;
        }
        let mut version = Version::new(c.ids.version(), name(t, taken));
        if copied {
            copy_of(t, c.ids, &mut version);
        }
        last = version.name.clone();
        let (id, index) = (version.id, of(t).unwrap_or(0) + 1);
        let version = Box::new(version);
        cmds.push(VersionCommand::Insert { track, version, index }.into());
        cmds.push(VersionCommand::Select { track, version: id }.into());
    }
    let is = if copied { "a copy of what was there" } else { "empty" };
    match tracks.len() {
        0 => Outcome::refused("no track selected"),
        1 => Outcome::commands(cmds).saying(format!("{last} of {}: {is}", tracks[0].name)),
        n => Outcome::commands(cmds).saying(format!("A new version of {n} tracks: {is}")),
    }
}

fn to(c: &mut Ctx, which: impl Fn(&Track) -> Option<usize>) -> Outcome {
    let Some(tracks) = free(c) else {
        return Outcome::refused(RECORDING);
    };
    let mut cmds: Vec<Command> = Vec::new();
    let mut said = Vec::new();
    for t in tracks.iter().filter(|t| t.version.is_some()) {
        let Some(i) = which(t) else { continue };
        let v = &t.versions[i];
        said.push(format!("{}: {} ({} of {})", t.name, v.name, i + 1, t.versions.len()));
        if Some(v.id) != t.version {
            let (track, version) = (t.id, v.id);
            cmds.push(VersionCommand::Select { track, version }.into());
        }
    }
    match said.is_empty() {
        true => Outcome::refused("there is no such version"),
        false => Outcome::commands(cmds).saying(said.join(", ")),
    }
}

fn step(c: &mut Ctx, by: isize) -> Outcome {
    to(c, |t| Some((of(t)? as isize + by).rem_euclid(t.versions.len() as isize) as usize))
}

fn rename(c: &mut Ctx) -> Outcome {
    let name = c.text().unwrap_or_default().trim().to_string();
    if name.is_empty() {
        return Outcome::refused("no name given");
    }
    let Some((t, i)) = current(c) else {
        return Outcome::refused("this track has no versions");
    };
    let (track, version) = (t.id, t.versions[i].id);
    Outcome::command(VersionCommand::Rename { track, version, name })
}

/// Throw away the one on the timeline, and have the one before it there.
fn delete(c: &mut Ctx) -> Outcome {
    if free(c).is_none() {
        return Outcome::refused(RECORDING);
    }
    let Some((t, i)) = current(c) else {
        return Outcome::refused("this track has no versions");
    };
    let next = if i == 0 { 1 } else { i - 1 };
    let Some(other) = t.versions.get(next) else {
        return Outcome::refused("it is the only one");
    };
    let (track, version) = (t.id, t.versions[i].id);
    let said = format!("Deleted {} of {}: now {}", t.versions[i].name, t.name, other.name);
    Outcome::commands(vec![
        VersionCommand::Select { track, version: other.id }.into(),
        VersionCommand::Remove { track, version }.into(),
    ])
    .saying(said)
}
