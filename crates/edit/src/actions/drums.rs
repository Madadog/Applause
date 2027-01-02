//! **`drums.*`** — everything a drum roll does to a kit, its maps and its hits.
//!
//! A verb here is about the kit in front of the user: the one open in the piano
//! roll when that has the keyboard, else the selected track's. What a menu on a
//! lane passes is that lane, as `track/note`; a person can type its name.

use std::collections::BTreeSet;
use std::path::PathBuf;

use applause_model::command::Category;
use applause_model::document::Document;
use applause_model::drums::MapRef;
use applause_model::ids::TrackId;
use applause_model::track::{TrackCommand, TrackKind};
use applause_music::drums::{guess, map, DrumMap, Family, Lane as MapLane};
use applause_time::MusicalTime;

use super::*;
use crate::action::{Action, ActionParam, Ctx, Edit, Outcome, Picking, Registry, Request};
use crate::drums::{map_named, Kit};
use crate::focus::{Focus, PianoTarget};
use crate::ops::drums::{self as ops_drums, Split};
use crate::selection::Selection;
use crate::snap::SHORTEST;

/// What a drum map file may be called: our own and REAPER's note names, and
/// Cubase's maps.
const FILES: &[&str] = &["txt", "drm"];

/// Verbs that copy an instrument, so the driver asks it for its state first.
pub(crate) fn copies_plugins(id: &str) -> bool {
    id.starts_with("drums.split") || id.starts_with("drums.merge") || id == "drums.move-lane-out"
}

/// How a menu names a lane in a verb's value.
pub fn lane_ref(track: TrackId, note: u8) -> String {
    format!("{}/{note}", track.0)
}

pub fn install(r: &mut Registry) {
    let (t, n) = (Category::Track, Category::Note);
    let lanes = |prompt| ActionParam::Text {
        prompt,
        default: Some(selected_lanes),
    };
    let a_map = |prompt| ActionParam::Text {
        prompt,
        default: Some(|c| {
            let map = here(c).and_then(|id| crate::drums::map_of(c.doc.track(id)?));
            map.map_or(String::new(), |m| m.get().name.clone())
        }),
    };
    r.extend([
        Action::new("drums.toggle-roll", "Show as Drum Roll", t, |c| {
            let tracks = kit_tracks(c);
            let drums = here(c).is_some_and(|id| Kit::shown(c.doc, id).is_some());
            Outcome::commands(ops_drums::set_piano(c.doc, c.ids, &tracks, drums))
        })
        .needs(|c| midi_here(c).is_some(), "Select a MIDI track first")
        .switch(|c| here(c).is_some_and(|id| Kit::shown(c.doc, id).is_some())),
        // Maps.
        Action::new("drums.set-map", "Set Drum Map…", t, |c| {
            match named_map(c) {
                Ok(map) => {
                    let tracks = same_map(c);
                    let cmds = ops_drums::set_map(c.doc, c.ids, &tracks, &map);
                    Outcome::commands(cmds).saying(format!("Drum map: {}", map.get().name))
                }
                Err(why) => Outcome::refused(why),
            }
        })
        .needs(|c| midi_here(c).is_some(), "Select a MIDI track first")
        .asking(a_map("Read the notes as which kit's")),
        Action::new(
            "drums.retarget",
            "Retarget Drum Map…",
            t,
            |c| match named_map(c) {
                Ok(map) => {
                    let tracks = same_map(c);
                    let (cmds, left) = ops_drums::retarget(c.doc, c.ids, &tracks, &map);
                    Outcome::commands(cmds).saying(retargeted(&map, left))
                }
                Err(why) => Outcome::refused(why),
            },
        )
        .needs(|c| midi_here(c).is_some(), "Select a MIDI track first")
        .asking(a_map("Rewrite the notes to play the same drums on")),
        Action::new(
            "drums.retarget-selected",
            "Rewrite Selected Hits for Another Drum Map…",
            n,
            |c| match named_map(c) {
                Ok(map) => {
                    let (mut cmds, mut left) = (Vec::new(), 0);
                    for g in notes(c) {
                        let from = (c.doc.track(g.track)).and_then(crate::drums::map_of);
                        let from = from.unwrap_or_else(|| MapRef::builtin("gm"));
                        let (moved, lost) = ops_drums::renumber(
                            g.track,
                            g.clip,
                            g.notes.iter(),
                            from.get(),
                            map.get(),
                        );
                        cmds.extend(moved);
                        left += lost;
                    }
                    Outcome::commands(cmds).saying(retargeted(&map, left))
                }
                Err(why) => Outcome::refused(why),
            },
        )
        .needs(|c| has_notes(c) && has_kit(c), "Select notes on a track that is shown as drums")
        .asking(a_map("Rewrite these hits to play the same drums on")),
        Action::new(
            "drums.learn-map",
            "Make a Drum Map of the Notes Played",
            t,
            learn_map,
        )
        .needs(|c| lanes_played(c) > 0, "Select a track of drums with notes on it"),
        Action::new(
            "drums.plugin-map",
            "Use the Plugin's Own Drum Names",
            t,
            |c| match hosted(c) {
                Some((of, name)) => Outcome::request(Request::PluginDrumMap {
                    tracks: here(c).into_iter().collect(),
                    of,
                    name,
                }),
                None => Outcome::refused("that track has no plugin to ask"),
            },
        )
        .needs(|c| hosted(c).is_some(), "The plugin on the selected track has no names for its notes"),
        Action::new("drums.import-map", "Import Drum Map…", t, |c| {
            match c.text().map(PathBuf::from) {
                Some(path) => Outcome::request(Request::ImportDrumMap {
                    tracks: same_map(c),
                    path,
                }),
                None => Outcome::refused("no file"),
            }
        })
        .needs(|c| midi_here(c).is_some(), "Select a MIDI track first")
        .asking(ActionParam::Path {
            prompt: "A drum map: REAPER note names (.txt) or Cubase (.drm)",
            default: None,
            picking: Picking::open("Import", FILES),
        }),
        Action::new("drums.export-map", "Export Drum Map…", t, |c| {
            let map = here(c).and_then(|id| crate::drums::map_of(c.doc.track(id)?));
            match (c.text().map(PathBuf::from), map) {
                (Some(mut path), Some(map)) => {
                    if path.extension().is_none() {
                        path.set_extension("txt");
                    }
                    let text = map.get().write();
                    Outcome::request(Request::ExportDrumMap { path, text })
                }
                _ => Outcome::refused("that track has no drum map"),
            }
        })
        .needs(has_kit, "Select a track that is shown as drums first")
        .asking(ActionParam::Path {
            prompt: "Save the drum map as REAPER note names",
            default: None,
            picking: Picking::save("Export", &["txt"]),
        }),
        // Lanes.
        Action::new("drums.rename-lane", "Rename Drum Lane…", t, |c| {
            let text = c.text().unwrap_or_default().to_string();
            let Some((lane, name)) = text.split_once('=') else {
                return Outcome::refused("say which lane, = and its name");
            };
            let name = name.trim().to_string();
            if name.is_empty() {
                return Outcome::refused("a lane has a name");
            }
            on_lanes(c, lane, move |map, note| {
                let mut l = lane_in(map, note);
                l.name = name.clone();
                // A name that says which drum it is, says so.
                if let Some((piece, alt)) = guess(&l.name) {
                    (l.piece, l.alt) = (Some(piece), alt);
                }
                map.put(l);
                Ok(())
            })
        })
        .needs(has_kit, "Select a track that is shown as drums first")
        .asking(ActionParam::Text {
            prompt: "Lane = new name",
            default: Some(|c| format!("{} = ", selected_lanes(c))),
        }),
        Action::new("drums.add-lane", "Add Drum Lane…", t, add_lane)
            .needs(has_kit, "Select a track that is shown as drums first")
            .asking(ActionParam::Text {
                prompt: "Note number and name",
                default: None,
            }),
        Action::new("drums.hide-lane", "Hide or Show Drum Lane…", t, |c| {
            let text = c.text().unwrap_or_default().to_string();
            on_lanes(c, &text, |map, note| {
                let mut l = lane_in(map, note);
                l.hidden = !l.hidden;
                map.put(l);
                Ok(())
            })
        })
        .needs(has_kit, "Select a track that is shown as drums first")
        .asking(lanes("Lanes to hide while nothing plays them")),
        Action::new("drums.remove-lane", "Remove Drum Lane…", t, |c| {
            let text = c.text().unwrap_or_default().to_string();
            on_lanes(c, &text, |map, note| {
                map.lanes.retain(|l| l.note != note);
                Ok(())
            })
        })
        .needs(has_kit, "Select a track that is shown as drums first")
        .asking(lanes("Lanes to take out of the drum map")),
        Action::new("drums.lane-up", "Move Drum Lane Up…", t, |c| {
            shift(c, true)
        })
        .needs(has_kit, "Select a track that is shown as drums first")
        .asking(lanes("Lane to move up")),
        Action::new("drums.lane-down", "Move Drum Lane Down…", t, |c| {
            shift(c, false)
        })
        .needs(has_kit, "Select a track that is shown as drums first")
        .asking(lanes("Lane to move down")),
        // Heard or not, as the tracks of a mixer are.
        Action::new("drums.mute-lane", "Mute or Unmute Drum Lane…", t, |c| {
            hush(c, |lanes, track, now| {
                let on = lanes.iter().filter(|l| l.0 == track).map(|l| l.1);
                let all = lanes.iter().all(|(t, n)| *t != track || now.contains(n));
                let on: BTreeSet<u8> = on.collect();
                match all {
                    true => now - &on,
                    false => now | &on,
                }
            })
        })
        .needs(has_kit, "Select a track that is shown as drums first")
        .asking(lanes("Lanes to mute, or to hear again")),
        Action::new("drums.solo-lane", "Hear Only This Drum Lane…", t, |c| {
            hush(c, |lanes, track, _| {
                (0..128).filter(|n| !lanes.contains(&(track, *n))).collect()
            })
        })
        .needs(has_kit, "Select a track that is shown as drums first")
        .asking(lanes("Lanes to hear without the others")),
        Action::new("drums.hear-all", "Hear All Drum Lanes", t, |c| {
            hush(c, |_, _, _| BTreeSet::new())
        })
        .needs(|c| kit_tracks(c).iter().filter_map(|t| c.doc.track(*t)).any(|t| !t.hushed.is_empty()), "No drum lane is muted"),
        // One track and many.
        Action::new(
            "drums.split-each",
            "Split Drums to Tracks, One per Drum",
            t,
            |c| split(c, Split::Each),
        )
        .needs(|c| makes_tracks(c, &Split::Each), "Select a track with more than one drum on it"),
        Action::new(
            "drums.split-families",
            "Split Drums to Tracks, One per Family",
            t,
            |c| split(c, Split::Family),
        )
        .needs(|c| makes_tracks(c, &Split::Family), "Select a track with more than one kind of drum on it"),
        Action::new(
            "drums.split",
            "Split Drums to Tracks…",
            t,
            |c| match groups(c) {
                Ok(by) => split(c, Split::Groups(by)),
                Err(why) => Outcome::refused(why),
            },
        )
        .needs(|c| makes_tracks(c, &Split::Each), "Select a track with more than one drum on it")
        .asking(ActionParam::Text {
            prompt: "Tracks to make, the rest on one more (kick, snare + clap, hats)",
            default: Some(|_| "kick, snare, hats".into()),
        }),
        Action::new(
            "drums.move-lane-out",
            "Move Drum Lane to Own Track…",
            t,
            move_out,
        )
        .needs(|c| lanes_played(c) > 1, "Select a track with more than one drum on it")
        .asking(lanes("Lanes for a track of their own")),
        Action::new("drums.merge", "Merge Drum Tracks", t, |c| merge(c, None)).needs(mergeable, "Select the tracks of a drum kit to put together first"),
        Action::new(
            "drums.merge-keeping",
            "Merge Drum Tracks, Keeping…",
            t,
            |c| match c.text().and_then(|s| track_named(c.doc, s)) {
                Some(id) => merge(c, Some(id)),
                None => Outcome::refused("no such track"),
            },
        )
        .needs(mergeable, "Select the tracks of a drum kit to put together first")
        .asking(ActionParam::Text {
            prompt: "Keep the instrument of which track",
            default: Some(|c| {
                let first = to_merge(c).first().and_then(|id| c.doc.track(*id));
                first.map_or(String::new(), |t| t.name.clone())
            }),
        }),
        Action::new("drums.group", "Group as Drum Kit", t, |c| {
            let chosen = midi(c.doc, tracks(c));
            let n = chosen.len();
            let cmds = ops_drums::group(c.doc, c.ids, &chosen);
            Outcome::commands(cmds).saying(format!("{n} tracks are one drum kit"))
        })
        .needs(|c| {
            let chosen = midi(c.doc, tracks(c));
            let kit = |id: &TrackId| c.doc.track(*id).and_then(|t| Some(t.drums.as_ref()?.kit));
            let first = chosen.first().and_then(kit);
            chosen.len() > 1 && (first.is_none() || chosen.iter().any(|id| kit(id) != first))
        }, "Select several MIDI tracks that are not one kit already"),
        Action::new("drums.ungroup", "Ungroup Drum Kit", t, |c| {
            let kits = kits_of_selected(c);
            let cmds = ops_drums::ungroup(c.doc, c.ids, &kits);
            Outcome::commands(cmds).saying("Each track is a kit of its own")
        })
        .needs(|c| kits_of_selected(c).len() > 1, "Select a track of a drum kit that is on several"),
        Action::new("drums.leave-kit", "Take Track Out of Drum Kit", t, |c| {
            let chosen = tracks(c);
            Outcome::commands(ops_drums::ungroup(c.doc, c.ids, &chosen))
        })
        .needs(|c| {
            let whole = kits_of_selected(c).len();
            whole > 1 && tracks(c).len() < whole
        }, "Select some, but not all, of the tracks of a drum kit"),
        Action::new("drums.select-kit", "Select Tracks of Drum Kit", t, |c| {
            let mut selection = Selection::new();
            for id in kits_of_selected(c) {
                selection.add_track(id);
            }
            Outcome::edit(Edit::Selection(selection))
        })
        .needs(|c| kits_of_selected(c).len() > 1, "Select a track of a drum kit that is on several"),
        // Hits.
        Action::new("drums.accent", "Accent Hits", n, |c| strength(c, 1.0)).needs(has_notes, "Select some notes first"),
        Action::new("drums.ghost", "Ghost Hits", n, |c| strength(c, 0.3)).needs(has_notes, "Select some notes first"),
        Action::new("drums.flam", "Flam", n, |c| {
            let sel = notes(c);
            match ops_drums::flam(&sel, c.ids) {
                cmds if cmds.is_empty() => Outcome::refused("no room ahead of the hit"),
                cmds => Outcome::commands(cmds),
            }
        })
        .needs(|c| has_notes(c) && has_kit(c), "Select notes on a track that is shown as drums"),
        Action::new("drums.fill", "Roll to the Next Hit", n, |c| {
            let sel = notes(c);
            // Twice as fast as the grid, where that is not too fast to write.
            let (step, half) = (c.note_step(), MusicalTime(c.note_step().0 / 2));
            let step = if half < SHORTEST { step } else { half };
            match ops_drums::roll(c.doc, &sel, step, c.ids) {
                cmds if cmds.is_empty() => Outcome::refused("the next hit is too near"),
                cmds => Outcome::commands(cmds),
            }
        })
        .needs(|c| has_notes(c) && has_kit(c), "Select notes on a track that is shown as drums"),
    ]);
}

/// The track in front of the user.
fn here(c: &Ctx) -> Option<TrackId> {
    let open = c.edit.focus.piano().map(|t| t.track);
    open.filter(|id| c.doc.track(*id).is_some())
        .or_else(|| c.track())
}

fn midi_here(c: &Ctx) -> Option<TrackId> {
    here(c).filter(|id| c.doc.track(*id).is_some_and(|t| t.kind == TrackKind::Midi))
}

fn has_kit(c: &Ctx) -> bool {
    kit(c).is_some()
}

fn has_notes(c: &Ctx) -> bool {
    c.edit.selection.note_count() > 0
}

/// How many lanes of the track in front of the user have anything on them.
fn lanes_played(c: &Ctx) -> usize {
    let here = here(c);
    let mine = |k: Kit| {
        (k.lanes.iter())
            .filter(|l| Some(l.track) == here && l.hits > 0)
            .count()
    };
    kit(c).map_or(0, mine)
}

/// Whether splitting the track would come to more than one.
fn makes_tracks(c: &Ctx, how: &Split) -> bool {
    has_kit(c) && here(c).is_some_and(|id| ops_drums::plan(c.doc, id, how).len() > 1)
}

fn kit(c: &Ctx) -> Option<Kit> {
    Kit::of(c.doc, here(c)?)
}

/// Every track of the kit in front of the user, shown as one or not.
fn kit_tracks(c: &Ctx) -> Vec<TrackId> {
    let Some(id) = here(c) else { return Vec::new() };
    match c.doc.track(id).and_then(|t| t.drums.as_ref()) {
        Some(d) => Kit::shared(c.doc, d.kit).tracks().collect(),
        None => vec![id],
    }
}

/// Those of them that read their notes by the same map: in a kit made of
/// separate tracks each may have its own, and another one's is none of a
/// change's business.
fn same_map(c: &Ctx) -> Vec<TrackId> {
    let map = |id: TrackId| c.doc.track(id).and_then(crate::drums::map_of);
    let mine = here(c).and_then(map);
    let mut tracks = kit_tracks(c);
    tracks.retain(|id| map(*id) == mine);
    tracks
}

fn midi(doc: &Document, mut tracks: Vec<TrackId>) -> Vec<TrackId> {
    tracks.retain(|id| doc.track(*id).is_some_and(|t| t.kind == TrackKind::Midi));
    tracks
}

/// The selected tracks, and every other track of their kits.
fn kits_of_selected(c: &Ctx) -> Vec<TrackId> {
    let chosen = tracks(c);
    let kit = |t: &applause_model::Track| t.drums.as_ref().map(|d| d.kit);
    let kits: Vec<_> = (chosen.iter().filter_map(|id| kit(c.doc.track(*id)?))).collect();
    (c.doc.tracks.iter())
        .filter(|t| chosen.contains(&t.id) || kit(t).is_some_and(|k| kits.contains(&k)))
        .map(|t| t.id)
        .collect()
}

/// What Merge merges: the selected tracks, or the kit when only one is.
fn to_merge(c: &Ctx) -> Vec<TrackId> {
    let chosen = midi(c.doc, tracks(c));
    match chosen.len() > 1 && c.edit.focus.piano().is_none() {
        true => chosen,
        false => kit_tracks(c),
    }
}

fn mergeable(c: &Ctx) -> bool {
    to_merge(c).len() > 1
}

fn named_map(c: &Ctx) -> Result<MapRef, String> {
    let typed = c.text().unwrap_or_default();
    // One of the song's own, or one that comes with the program.
    let own = (c.doc.tracks.iter().filter_map(|t| t.drums.as_ref()))
        .map(|d| &d.map)
        .find(|m| matches!(m, MapRef::Own(_)) && m.get().name.eq_ignore_ascii_case(typed.trim()));
    own.cloned().or_else(|| map_named(typed)).ok_or_else(|| {
        let names: Vec<&str> = map::builtins().iter().map(|b| b.id).collect();
        format!("no drum map `{typed}`; there is {}", names.join(", "))
    })
}

fn retargeted(map: &MapRef, left: usize) -> String {
    let name = &map.get().name;
    match left {
        0 => format!("Now played on {name}"),
        n => format!("Now played on {name}; {n} notes it has nothing for were left"),
    }
}

/// The lanes of the selected hits, by name.
fn selected_lanes(c: &Ctx) -> String {
    let Some(kit) = kit(c) else {
        return String::new();
    };
    let mut names: Vec<&str> = Vec::new();
    for g in notes(c) {
        for n in &g.notes {
            let name = kit.lane(g.track, n.pitch).map(|l| &l.name[..]);
            if let Some(name) = name.filter(|n| !names.contains(n)) {
                names.push(name);
            }
        }
    }
    names.join(", ")
}

/// Lanes by name, or as [`lane_ref`] writes them, with commas between.
fn parse_lanes(c: &Ctx, text: &str) -> Result<Vec<(TrackId, u8)>, String> {
    let kit = kit(c).ok_or("that track is not drums")?;
    let one = |s: &str| -> Option<(TrackId, u8)> {
        if let Some((track, note)) = s.split_once('/') {
            let (track, note) = (
                TrackId(track.trim().parse().ok()?),
                note.trim().parse().ok()?,
            );
            return c.doc.track(track).map(|_| (track, note));
        }
        let same = |l: &&crate::drums::Lane| l.name.eq_ignore_ascii_case(s);
        kit.lanes.iter().find(same).map(|l| (l.track, l.note))
    };
    let found: Result<Vec<_>, String> = (text.split(',').map(str::trim))
        .filter(|s| !s.is_empty())
        .map(|s| one(s).ok_or_else(|| format!("no drum lane `{s}`")))
        .collect();
    match found {
        Ok(v) if v.is_empty() => Err("no lane said".into()),
        found => found,
    }
}

/// Change the map for each lane in `text`.
fn on_lanes(
    c: &mut Ctx,
    text: &str,
    change: impl Fn(&mut DrumMap, u8) -> Result<(), String>,
) -> Outcome {
    let lanes = match parse_lanes(c, text) {
        Ok(v) => v,
        Err(why) => return Outcome::refused(why),
    };
    // One map for each track that has lanes here. Two tracks on one map are
    // changed together, so the second finds nothing left to do.
    let track = lanes[0].0;
    let notes: Vec<u8> = (lanes.iter().filter(|l| l.0 == track).map(|l| l.1)).collect();
    let done = ops_drums::edit_map(c.doc, c.ids, track, |map| {
        notes.iter().try_for_each(|n| change(map, *n))
    });
    match done {
        Ok(cmds) => Outcome::commands(cmds),
        Err(why) => Outcome::refused(why),
    }
}

/// Say of each track of the kit which keys are not heard, from the lanes that are
/// meant, the track, and what it is now.
fn hush(
    c: &mut Ctx,
    keys: impl Fn(&[(TrackId, u8)], TrackId, &BTreeSet<u8>) -> BTreeSet<u8>,
) -> Outcome {
    let text = c.text().unwrap_or_default().to_string();
    let lanes = match text.is_empty() {
        true => Vec::new(),
        false => match parse_lanes(c, &text) {
            Ok(v) => v,
            Err(why) => return Outcome::refused(why),
        },
    };
    let tracks = kit_tracks(c);
    let cmds = tracks.iter().filter_map(|t| c.doc.track(*t)).filter_map(|t| {
        let keys = keys(&lanes, t.id, &t.hushed);
        (keys != t.hushed).then(|| TrackCommand::SetHushed { id: t.id, keys }.into())
    });
    Outcome::commands(cmds.collect())
}

/// The map's lane for a note, or the one it would get: a note that only turned
/// up becomes a lane by being given a name.
fn lane_in(map: &DrumMap, note: u8) -> MapLane {
    map.lane(note).cloned().unwrap_or_else(|| {
        let mut l = MapLane::named(note, crate::ops::notes::pitch_name(note));
        (l.piece, l.alt) = (None, false);
        l
    })
}

fn shift(c: &mut Ctx, up: bool) -> Outcome {
    let text = c.text().unwrap_or_default().to_string();
    let lanes = parse_lanes(c, &text);
    let kit = kit(c);
    // Past the next lane the track shows, not past one it has nothing to do
    // with.
    let next = lanes.ok().and_then(|v| v.first().copied()).zip(kit);
    let next = next.and_then(|((track, note), kit)| {
        let own: Vec<u8> = (kit.lanes.iter())
            .filter(|l| l.track == track && l.known && l.shows(false))
            .map(|l| l.note)
            .collect();
        let i = own.iter().position(|n| *n == note)?;
        let to = if up { i.checked_sub(1)? } else { i + 1 };
        own.get(to).copied()
    });
    let Some(next) = next else {
        return Outcome::refused("it can go no further");
    };
    on_lanes(c, &text, |map, note| {
        let at = |map: &DrumMap, n: u8| map.lanes.iter().position(|l| l.note == n);
        let (Some(from), Some(to)) = (at(map, note), at(map, next)) else {
            return Err("that lane is not in the map".into());
        };
        let l = map.lanes.remove(from);
        map.lanes.insert(to, l);
        Ok(())
    })
}

fn add_lane(c: &mut Ctx) -> Outcome {
    let text = c.text().unwrap_or_default().trim().to_string();
    let (number, name) = text.split_once(char::is_whitespace).unwrap_or((&text, ""));
    let Some(note) = number.parse::<u8>().ok().filter(|n| *n < 128) else {
        return Outcome::refused("a lane starts with its note number, 0 to 127");
    };
    let name = match name.trim() {
        "" => map::general()
            .lane(note)
            .map_or_else(|| crate::ops::notes::pitch_name(note), |l| l.name.clone()),
        name => name.to_string(),
    };
    let Some(track) = here(c) else {
        return Outcome::refused("no track");
    };
    let lane = MapLane::named(note, name);
    let added = ops_drums::edit_map(c.doc, c.ids, track, |map| {
        map.put(lane);
        Ok(())
    });
    let mut cmds = match added {
        Ok(cmds) => cmds,
        Err(why) => return Outcome::refused(why),
    };
    // A track of a few lanes has to be given the new one as well.
    for cmd in &mut cmds {
        use applause_model::track::TrackCommand;
        if let applause_model::Command::Track(TrackCommand::SetDrums { id, drums: Some(d) }) = cmd {
            if let Some(own) = d
                .lanes
                .as_mut()
                .filter(|own| *id == track && !own.contains(&note))
            {
                own.push(note);
                own.sort_unstable();
            }
        }
    }
    Outcome::commands(cmds)
}

/// The notes that are played, named as they are now, and nothing else: what is
/// left to do is to call them what they are.
/// The CLAP instrument of the track in front of the user: the one format with a
/// way to say what each note is.
fn hosted(c: &Ctx) -> Option<(applause_model::ids::ProcessorId, String)> {
    let t = c.doc.track(midi_here(c)?)?;
    let plugin = t.instrument.as_ref()?;
    let clap = matches!(
        plugin.plugin,
        applause_model::plugin::PluginRef::Clap { .. }
    );
    clap.then(|| (plugin.id, t.name.clone()))
}

fn learn_map(c: &mut Ctx) -> Outcome {
    let (Some(track), Some(kit)) = (here(c), kit(c)) else {
        return Outcome::refused("that track is not drums");
    };
    let played: Vec<MapLane> = (kit.lanes.iter())
        .filter(|l| l.track == track && l.hits > 0)
        .map(|l| MapLane {
            note: l.note,
            name: l.name.clone(),
            piece: l.piece,
            alt: l.alt,
            hidden: false,
        })
        .collect();
    if played.is_empty() {
        return Outcome::refused("nothing is played yet");
    }
    let name = c.doc.track(track).map_or(String::new(), |t| t.name.clone());
    let n = played.len();
    let map = MapRef::own(DrumMap {
        name,
        lanes: played,
    });
    let mut cmds = ops_drums::set_map(c.doc, c.ids, &[track], &map);
    for cmd in &mut cmds {
        use applause_model::track::TrackCommand;
        if let applause_model::Command::Track(TrackCommand::SetDrums { drums: Some(d), .. }) = cmd {
            d.lanes = None;
        }
    }
    Outcome::commands(cmds).saying(format!("A drum map of the {n} notes played"))
}

/// The groups somebody typed: "kick, snare + clap, hats".
fn groups(c: &Ctx) -> Result<Vec<(String, Vec<u8>)>, String> {
    let track = here(c).ok_or("no track")?;
    let kit = kit(c).ok_or("that track is not drums")?;
    let mut out = Vec::new();
    for g in c.text().unwrap_or_default().split([',', ';']) {
        let g = g.trim();
        if g.is_empty() {
            continue;
        }
        let mut notes = Vec::new();
        for word in g.split('+').map(str::trim) {
            let family = |f: Family| {
                f.name().eq_ignore_ascii_case(word)
                    || f.name().trim_end_matches('s').eq_ignore_ascii_case(word)
            };
            let piece = guess(word).map(|(p, _)| p);
            let before = notes.len();
            for l in kit.lanes.iter().filter(|l| l.track == track) {
                let named = l.name.eq_ignore_ascii_case(word);
                let is = named
                    || l.family().is_some_and(family)
                    || (piece.is_some() && l.piece == piece);
                if is {
                    notes.push(l.note);
                }
            }
            if notes.len() == before {
                return Err(format!("no drum called `{word}`"));
            }
        }
        let mut name = g.to_string();
        if let Some(first) = name.get_mut(..1) {
            first.make_ascii_uppercase();
        }
        out.push((name, notes));
    }
    Ok(out)
}

fn split(c: &mut Ctx, how: Split) -> Outcome {
    let Some(track) = here(c) else {
        return Outcome::refused("no track");
    };
    let name = c.doc.track(track).map_or(String::new(), |t| t.name.clone());
    match ops_drums::split(c.doc, c.ids, track, &how) {
        Err(why) => Outcome::refused(why),
        Ok((cmds, made)) => {
            let n = made.len();
            let out = holding(c, cmds, &made);
            out.saying(format!("{n} tracks, feeding {name}, which is a bus now"))
        }
    }
}

fn move_out(c: &mut Ctx) -> Outcome {
    let text = c.text().unwrap_or_default().to_string();
    let lanes = match parse_lanes(c, &text) {
        Ok(v) => v,
        Err(why) => return Outcome::refused(why),
    };
    let track = lanes[0].0;
    if lanes.iter().any(|l| l.0 != track) {
        return Outcome::refused("those lanes are on different tracks already");
    }
    let notes: Vec<u8> = lanes.iter().map(|l| l.1).collect();
    match ops_drums::move_out(c.doc, c.ids, track, &notes) {
        Err(why) => Outcome::refused(why),
        Ok((cmds, new)) => {
            let mut selection = Selection::new();
            selection.select_track(new);
            Outcome::selecting(cmds, selection).saying("A track of its own, with the same strip")
        }
    }
}

fn merge(c: &mut Ctx, keep: Option<TrackId>) -> Outcome {
    let chosen = to_merge(c);
    match ops_drums::merge(c.doc, c.ids, &chosen, keep) {
        Err(why) => Outcome::refused(why),
        Ok(m) => {
            let n = chosen.len();
            let mut said = format!("{n} tracks merged");
            if !m.lost.is_empty() {
                said += &format!("; their own {} are gone", m.lost.join(", "));
            }
            holding(c, m.commands, &[m.onto]).saying(said)
        }
    }
}

/// Leave `tracks` selected, and the piano roll open on the first of their new
/// clips if it was open on one that is gone.
fn holding(c: &Ctx, cmds: Vec<applause_model::Command>, tracks: &[TrackId]) -> Outcome {
    use applause_model::clip::ClipCommand;
    use applause_model::track::TrackCommand;
    use applause_model::Command;
    let mut selection = Selection::new();
    for id in tracks {
        selection.add_track(*id);
    }
    let first = cmds.iter().find_map(|cmd| match cmd {
        Command::Track(TrackCommand::Insert { track, .. }) => {
            let clip = track.clips.first()?;
            Some((track.id, clip.id))
        }
        Command::Clip(ClipCommand::AddMidi { track, clip, .. }) => Some((*track, *clip)),
        _ => None,
    });
    let out = Outcome::selecting(cmds, selection);
    match first.filter(|_| c.edit.focus.piano().is_some()) {
        Some((track, clip)) => out.with(Edit::Focus(Focus::Piano(PianoTarget { track, clip }))),
        None => out,
    }
}

/// All the selected hits this strong, or back to an ordinary stroke when they
/// all are.
fn strength(c: &mut Ctx, velocity: f32) -> Outcome {
    let sel = notes(c);
    let already = (sel.iter().flat_map(|g| &g.notes)).all(|n| (n.velocity - velocity).abs() < 0.01);
    let to = if already { 0.8 } else { velocity };
    Outcome::commands(crate::ops::notes::set_velocity(&sel, to))
}

// ---------------------------------------------------------------------------
// What the note verbs mean on a kit
// ---------------------------------------------------------------------------

/// The selected hits `by` lanes down (or up), which is what nudging a hit up
/// means: a semitone from a kick is whatever that kit has there. `None` when
/// the notes are not all of one kit, or are on a keyboard, and are to be treated
/// as notes.
pub(super) fn step_lanes(c: &mut Ctx, by: isize) -> Option<Outcome> {
    let sel = notes(c);
    let kit = Kit::shown(c.doc, sel.first()?.track)?;
    let lanes: Vec<(TrackId, u8)> = (kit.lanes.iter().filter(|l| l.shows(false)))
        .map(|l| (l.track, l.note))
        .collect();
    let mut held = Vec::new();
    for g in &sel {
        let start = (c.doc.track(g.track)?.clips.iter())
            .find(|x| x.id == g.clip)?
            .start;
        for n in &g.notes {
            let at = lanes.iter().position(|l| *l == (g.track, n.pitch))?;
            held.push(((g.track, g.clip, n.id), at, start + n.start));
        }
    }
    // All of them, or the shape of the beat would change at the edge.
    let to = |at: usize| usize::try_from(at as isize + by).ok();
    let hits: Option<Vec<ops_drums::Carried>> = (held.into_iter())
        .map(|(from, lane, at)| {
            let to = *lanes.get(to(lane)?)?;
            Some(ops_drums::Carried { from, to, at })
        })
        .collect();
    let Some(hits) = hits else {
        return Some(Outcome::refused("there is no lane there"));
    };
    let tracks: Vec<TrackId> = kit.tracks().collect();
    let (cmds, now) = ops_drums::carry_hits(c.doc, c.ids, &tracks, &hits, false);
    Some(Outcome::selecting(cmds, holding_hits(c, &now)))
}

fn holding_hits(
    c: &Ctx,
    hits: &[(applause_model::ids::ClipId, applause_model::ids::NoteId)],
) -> Selection {
    let mut selection = c.edit.selection.clone();
    selection.clear_notes();
    for (clip, id) in hits {
        selection.add_note(*clip, *id);
    }
    selection
}

/// The kit the roll is open on, when it is more than one track.
pub(super) fn several(c: &Ctx) -> Option<Kit> {
    let open = c.edit.focus.piano()?;
    Kit::shown(c.doc, open.track).filter(|k| k.parts.len() > 1)
}

/// Every hit of `kit` in the bars the open clip covers.
pub(super) fn all_hits(c: &Ctx, kit: &Kit) -> Selection {
    let mut selection = c.edit.selection.clone();
    let Some(open) = c.edit.focus.piano() else {
        return selection;
    };
    let tracks: Vec<_> = kit.tracks().filter_map(|id| c.doc.track(id)).collect();
    let clips = || tracks.iter().flat_map(|t| &t.clips);
    let Some(this) = clips().find(|x| x.id == open.clip) else {
        return selection;
    };
    let over = |x: &&applause_model::clip::Clip| {
        x.id == this.id
            || (!x.muted && x.start < this.start + this.len && this.start < x.start + x.len)
    };
    for x in clips().filter(over) {
        for n in &x.notes {
            selection.add_note(x.id, n.id);
        }
    }
    selection
}

/// Copied hits put back at a place in the song, each on the track whose lane it
/// is: the open one's if it has one for that note, else the first that does.
pub(super) fn paste(
    c: &mut Ctx,
    kit: &Kit,
    copied: &[crate::clipboard::CopiedNote],
    at: applause_time::MusicalTime,
) -> Outcome {
    let Some(open) = c.edit.focus.piano() else {
        return Outcome::refused("no clip to paste into");
    };
    let has = |track: TrackId, note: u8| kit.lane(track, note).is_some_and(|l| l.known);
    let mut room = ops_drums::Room::new(c.doc, kit.tracks()).preferring(&[open.clip]);
    let mut now = Vec::new();
    for n in copied {
        let others = kit.tracks().find(|t| has(*t, n.pitch));
        let track = match has(open.track, n.pitch) {
            true => open.track,
            false => others.unwrap_or(open.track),
        };
        let hit = applause_model::note::Note {
            id: applause_model::ids::NoteId(0),
            pitch: n.pitch,
            start: at + n.at,
            len: n.len,
            velocity: n.velocity,
            expression: n.expression.clone(),
        };
        now.extend(room.add(c.ids, track, &hit));
    }
    let cmds = room.commands;
    match now.len() {
        0 => Outcome::refused("no clip there to paste into"),
        n if n < copied.len() => Outcome::selecting(cmds, holding_hits(c, &now)).saying(format!(
            "{} hits were past the end of the clips",
            copied.len() - n
        )),
        _ => Outcome::selecting(cmds, holding_hits(c, &now)),
    }
}
