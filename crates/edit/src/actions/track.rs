//! **`track.*`** — the strip, from the keyboard.
//!
//! Every verb here acts on the whole **selection**: a [`crate::Selection`]
//! holds a set of tracks, so muting six tracks is one action.
//!
//! The exceptions are the ones that take a *value*: a prompt prefills from the
//! lead track (the one you touched last), and then applies to all of them.

use applause_model::command::Category;
use applause_model::document::Command;
use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef};
use applause_model::prefs::PrefsCommand;
use applause_model::routing::{Route, RoutingCommand};
use applause_model::track::{Colour, Shelf, Track, TrackCommand, TrackKind};
use applause_session::effects::{Delay, Reverb};

use super::*;
use crate::ops::{groups, outs};
use crate::action::{Action, ActionParam, Ctx, Edit, Outcome, Picking, Registry, Request, Value};
use crate::{Clipboard, Selection};

pub fn install(r: &mut Registry) {
    let t = Category::Track;
    r.extend([
        Action::new("track.add-midi", "Add MIDI Track", t, |c| {
            add(c, TrackKind::Midi)
        }),
        Action::new("track.add-audio", "Add Audio Track", t, |c| {
            add(c, TrackKind::Audio)
        }),
        Action::new("track.add-drums", "Add Drum Track", t, |c| {
            add_playing(c, "Drums", BuiltinId::DrumMachine)
        }),
        Action::new("track.add-external", "Add External Instrument Track", t, |c| {
            add_playing(c, "External", BuiltinId::External)
        }),
        Action::new("track.add-bus", "Add Bus", t, |c| add(c, TrackKind::Bus)),
        Action::new("track.remove-selected", "Remove Tracks", t, |c| {
            // No selection edit: `EditState::prune` takes the ids out when the
            // document comes back without them, which is the same path an undo
            // and another client's delete arrive on. See `crate::drive`.
            Outcome::commands(
                tracks(c)
                    .into_iter()
                    .map(|id| TrackCommand::Remove { id }.into())
                    .collect(),
            )
        })
        .needs(has_track, "Select a track first"),
        Action::new("track.rename-selected", "Rename Track…", t, |c| {
            let Some(name) = c.text().map(str::trim).filter(|s| !s.is_empty()) else {
                return Outcome::refused("a track needs a name");
            };
            // Renaming is the one strip verb that stays singular: N tracks with
            // the same name is worse than N renames.
            match c.track() {
                Some(id) => Outcome::command(TrackCommand::Rename {
                    id,
                    name: name.into(),
                }),
                None => Outcome::refused("no track selected"),
            }
        })
        .needs(has_track, "Select a track first")
        .asking(ActionParam::Text {
            prompt: "Track name",
            default: Some(|c| lead(c).map(|t| t.name.clone()).unwrap_or_default()),
        }),
        Action::new("track.set-gain-selected", "Set Track Gain…", t, |c| {
            let Some(db) = c.number() else {
                return Outcome::refused("no gain given");
            };
            let db = db.clamp(applause_model::automation::GAIN_OFF, 12.0) as f32;
            each(c, |id| TrackCommand::SetGain { id, db }.into())
        })
        .needs(has_track, "Select a track first")
        .asking(ActionParam::Number {
            prompt: "Gain (dB)",
            default: Some(|c| lead(c).map_or(0.0, |t| t.gain_db as f64)),
        }),
        Action::new("track.set-pan-selected", "Set Track Pan…", t, |c| {
            let Some(pan) = c.number() else {
                return Outcome::refused("no pan given");
            };
            let pan = pan.clamp(-1.0, 1.0) as f32;
            each(c, |id| TrackCommand::SetPan { id, pan }.into())
        })
        .needs(has_track, "Select a track first")
        .asking(ActionParam::Number {
            prompt: "Pan (-1 left … 1 right)",
            default: Some(|c| lead(c).map_or(0.0, |t| t.pan as f64)),
        }),
        Action::new("track.set-width-selected", "Set Track Width…", t, |c| {
            let Some(percent) = c.number() else {
                return Outcome::refused("no width given");
            };
            let most = f64::from(applause_model::track::WIDTH_MAX);
            let width = (percent / 100.0).clamp(0.0, most) as f32;
            each(c, |id| TrackCommand::SetWidth { id, width }.into())
        })
        .needs(has_track, "Select a track first")
        .asking(ActionParam::Number {
            prompt: "Stereo width (0% mono, 100% as it is, 200% widest)",
            default: Some(|c| lead(c).map_or(100.0, |t| f64::from(t.width) * 100.0)),
        }),
        Action::new("track.set-low-shelf-selected", "Set Low Shelf…", t, |c| {
            shelf(c, Shelf::Low)
        })
        .needs(has_track, "Select a track first")
        .asking(ActionParam::Number {
            prompt: "Low shelf (dB, -12 to 12)",
            default: Some(|c| lead(c).map_or(0.0, |t| f64::from(t.shelves.low_db))),
        }),
        Action::new("track.set-high-shelf-selected", "Set High Shelf…", t, |c| {
            shelf(c, Shelf::High)
        })
        .needs(has_track, "Select a track first")
        .asking(ActionParam::Number {
            prompt: "High shelf (dB, -12 to 12)",
            default: Some(|c| lead(c).map_or(0.0, |t| f64::from(t.shelves.high_db))),
        }),
        Action::new("track.set-low-shelf-frequency-selected", "Set Low Shelf Frequency…", t, |c| {
            shelf_frequency(c, Shelf::Low)
        })
        .needs(has_track, "Select a track first")
        .asking(ActionParam::Number {
            prompt: "Low shelf (Hz, 20 to 2000)",
            default: Some(|c| {
                lead(c).map_or(150.0, |t| f64::from(t.shelves.low_hz).round())
            }),
        }),
        Action::new("track.set-high-shelf-frequency-selected", "Set High Shelf Frequency…", t, |c| {
            shelf_frequency(c, Shelf::High)
        })
        .needs(has_track, "Select a track first")
        .asking(ActionParam::Number {
            prompt: "High shelf (Hz, 500 to 20000)",
            default: Some(|c| {
                lead(c).map_or(6000.0, |t| f64::from(t.shelves.high_hz).round())
            }),
        }),
        Action::new(
            "track.set-input-trim-selected",
            "Set Input Trim…",
            t,
            |c| {
                let Some(db) = c.number() else {
                    return Outcome::refused("no trim given");
                };
                let db = db.clamp(-24.0, 24.0) as f32;
                each(c, |id| TrackCommand::SetInputTrim { id, db }.into())
            },
        )
        .needs(has_track, "Select a track first")
        .asking(ActionParam::Number {
            prompt: "Input trim (dB)",
            default: Some(|c| lead(c).map_or(0.0, |t| t.input_trim_db as f64)),
        }),
        // The toggles read the *lead* track and apply its opposite to all of
        // them, so a mixed selection ends up agreeing rather than each track
        // inverting (which would never converge).
        Action::new("track.toggle-mute-selected", "Mute", t, |c| {
            let mute = !lead(c).is_some_and(|t| t.mute);
            each(c, |id| TrackCommand::SetMute { id, mute }.into())
        })
        .needs(has_track, "Select a track first")
        .switch(|c| lead(c).is_some_and(|t| t.mute)),
        Action::new("track.toggle-solo-selected", "Solo", t, |c| {
            let solo = !lead(c).is_some_and(|t| t.solo);
            each(c, |id| TrackCommand::SetSolo { id, solo }.into())
        })
        .needs(has_track, "Select a track first")
        .switch(|c| lead(c).is_some_and(|t| t.solo)),
        // Exclusive solo: these on, every other track's off.
        Action::new(
            "track.solo-exclusive-selected",
            "Solo Only Selected Tracks",
            t,
            |c| {
                let chosen = tracks(c);
                Outcome::commands(
                    c.doc
                        .tracks
                        .iter()
                        .filter(|t| t.solo != chosen.contains(&t.id))
                        .map(|t| {
                            TrackCommand::SetSolo {
                                id: t.id,
                                solo: !t.solo,
                            }
                            .into()
                        })
                        .collect(),
                )
            },
        )
        .needs(|c| {
            let chosen = tracks(c);
            !chosen.is_empty()
                && c.doc
                    .tracks
                    .iter()
                    .any(|t| t.solo != chosen.contains(&t.id))
        }, "Select the tracks to hear first"),
        Action::new("track.toggle-arm-selected", "Record Arm", t, |c| {
            let arm = !lead(c).is_some_and(|t| t.arm);
            each(c, |id| TrackCommand::SetArm { id, arm }.into())
        })
        .needs(has_track, "Select a track first")
        .switch(|c| lead(c).is_some_and(|t| t.arm)),
        Action::new(
            "track.toggle-polarity-selected",
            "Invert Polarity",
            t,
            |c| {
                let invert = !lead(c).is_some_and(|t| t.polarity);
                each(c, |id| TrackCommand::SetPolarity { id, invert }.into())
            },
        )
        .needs(has_track, "Select a track first")
        .switch(|c| lead(c).is_some_and(|t| t.polarity)),
        Action::new(
            "track.toggle-solo-isolate-selected",
            "Solo Isolate",
            t,
            |c| {
                let isolate = !lead(c).is_some_and(|t| t.solo_isolate);
                each(c, |id| TrackCommand::SetSoloIsolate { id, isolate }.into())
            },
        )
        .needs(has_track, "Select a track first")
        .switch(|c| lead(c).is_some_and(|t| t.solo_isolate)),
        Action::new("track.clear-all-solos", "Clear All Solos", t, |c| {
            all(
                c,
                |t| t.solo,
                |id| TrackCommand::SetSolo { id, solo: false }.into(),
            )
        })
        .needs(|c| c.doc.tracks.iter().any(|t| t.solo), "No track is soloed"),
        Action::new("track.clear-all-mutes", "Clear All Mutes", t, |c| {
            all(
                c,
                |t| t.mute,
                |id| TrackCommand::SetMute { id, mute: false }.into(),
            )
        })
        .needs(|c| c.doc.tracks.iter().any(|t| t.mute), "No track is muted"),
        Action::new("track.clear-all-arms", "Disarm All Tracks", t, |c| {
            all(
                c,
                |t| t.arm,
                |id| TrackCommand::SetArm { id, arm: false }.into(),
            )
        })
        .needs(|c| c.doc.tracks.iter().any(|t| t.arm), "No track is armed"),
        Action::new("track.assign-vca-selected", "Assign VCA…", t, assign_vca)
            .needs(has_track, "Select a track first")
            .asking(ActionParam::Text {
                prompt: "VCA master track",
                default: None,
            }),
        Action::new("track.clear-vca-selected", "Clear VCA", t, |c| {
            each(c, |id| TrackCommand::ClearVca { id }.into())
        })
        .needs(|c| {
            tracks(c)
                .iter()
                .any(|id| c.doc.track(*id).is_some_and(|t| t.vca.is_some()))
        }, "The selected track follows no VCA"),
        Action::new("track.set-route", "Route Output To…", t, set_route)
            .needs(has_track, "Select a track first")
            .asking(ActionParam::Text {
                prompt: "Destination (a track name, or master)",
                default: Some(|c| match lead(c).map(|t| t.route) {
                    Some(Route::Track(id)) => {
                        c.doc.track(id).map_or_else(String::new, |t| t.name.clone())
                    }
                    _ => "master".into(),
                }),
            }),
        Action::new("track.send-to-new-reverb", "Send to a New Reverb", Category::Routing, |c| {
            send_to_new(c, "Reverb", Some((BuiltinId::Reverb, Reverb::MIX)))
        })
        .needs(has_track, "Select a track first"),
        Action::new("track.send-to-new-delay", "Send to a New Delay", Category::Routing, |c| {
            send_to_new(c, "Delay", Some((BuiltinId::Delay, Delay::MIX)))
        })
        .needs(has_track, "Select a track first"),
        Action::new("track.send-to-new-bus", "Send to a New Bus", Category::Routing, |c| {
            send_to_new(c, "Bus", None)
        })
        .needs(has_track, "Select a track first"),
        // **compound** — "destination, level". Two targets, so a scalar prompt
        // cannot express it; see the note in `super`.
        Action::new(
            "track.set-send-level",
            "Set Send Level…",
            Category::Routing,
            set_send_level,
        )
        .needs(has_track, "Select a track first")
        .asking(ActionParam::Text {
            prompt: "Destination, level dB",
            default: None,
        }),
        Action::new(
            "track.toggle-send-pre",
            "Toggle Send Pre/Post…",
            Category::Routing,
            |c| {
                let Some(dest) = c.text().and_then(|s| track_named(c.doc, s)) else {
                    return Outcome::refused("no such destination track");
                };
                let Some(id) = c.track() else {
                    return Outcome::refused("no track selected");
                };
                let Some(send) = c
                    .doc
                    .track(id)
                    .and_then(|t| t.sends.iter().find(|s| s.dest == dest))
                else {
                    return Outcome::refused("that track has no send there");
                };
                Outcome::command(RoutingCommand::SetSendPre {
                    id,
                    dest,
                    pre: !send.pre,
                })
            },
        )
        .needs(has_send, "The selected track has no sends")
        .asking(ActionParam::Text {
            prompt: "Destination track",
            default: None,
        }),
        Action::new(
            "track.remove-send",
            "Remove Send…",
            Category::Routing,
            |c| {
                let Some(dest) = c.text().and_then(|s| track_named(c.doc, s)) else {
                    return Outcome::refused("no such destination track");
                };
                match c.track() {
                    Some(id) => Outcome::command(RoutingCommand::RemoveSend { id, dest }),
                    None => Outcome::refused("no track selected"),
                }
            },
        )
        .needs(has_send, "The selected track has no sends")
        .asking(ActionParam::Text {
            prompt: "Destination track",
            default: None,
        }),
        Action::new("track.freeze-selected", "Freeze Track", t, |c| {
            match c.track() {
                Some(id) => Outcome::request(Request::Freeze(id)),
                None => Outcome::refused("no track selected"),
            }
        })
        .needs(has_track, "Select a track first"),
        Action::new("track.duplicate-selected", "Duplicate Tracks", t, duplicate).needs(has_track, "Select a track first"),
        Action::new("track.save-selected", "Save Tracks for Other Songs…", t, |c| {
            match c.text().map(str::trim).filter(|s| !s.is_empty()) {
                Some(path) => Outcome::request(Request::SaveTracks {
                    tracks: tracks(c),
                    path: path.into(),
                }),
                None => Outcome::refused("no path given"),
            }
        })
        .needs(has_track, "Select a track first")
        .asking(ActionParam::Path {
            prompt: "Save tracks to (.applause)",
            default: Some(|c| lead(c).map(|t| t.name.clone()).unwrap_or_default()),
            picking: Picking::save("Save Tracks", super::project::PROJECT),
        }),
        Action::new("track.add-saved", "Add Tracks from a File…", t, |c| {
            match c.text().map(str::trim).filter(|s| !s.is_empty()) {
                Some(path) => Outcome::request(Request::AddTracks {
                    path: path.into(),
                    after: tracks(c),
                }),
                None => Outcome::refused("no path given"),
            }
        })
        .asking(ActionParam::Path {
            prompt: "Saved tracks, or a project",
            default: None,
            picking: Picking::open("Add Tracks", super::project::PROJECT),
        }),
        Action::new("track.move-up-selected", "Move Tracks Up", t, |c| {
            shift(c, true)
        })
        .needs(|c| can_shift(c, true), "They are at the top"),
        Action::new("track.move-down-selected", "Move Tracks Down", t, |c| {
            shift(c, false)
        })
        .needs(|c| can_shift(c, false), "They are at the bottom"),
        Action::new("track.group-selected", "Group Tracks", t, group).needs(has_track, "Select a track first"),
        Action::new("track.ungroup-selected", "Ungroup Tracks", t, ungroup).needs(|c| {
            (c.doc.tracks.iter()).any(|t| c.edit.selection.tracks().contains(t.id) && is_group(c, t))
        }, "Select the bus of a group first"),
        Action::new("track.toggle-fold-selected", "Fold Group", t, fold)
            .needs(|c| !foldable(c).is_empty(), "Select a bus that other tracks play into")
            .switch(|c| foldable(c).first().is_some_and(|t| c.prefs.folded.contains(t))),
        Action::new("track.sounds-apart", "Give Each Drum or Pad Its Own Track", t, |c| {
            sounds_apart(c, None)
        })
        .when(|c| {
            offers(c).is_some_and(|t| {
                outs::played(t, c.offers).iter().any(|o| outs::on(c.doc, t.id, o.id).is_none())
            })
        })
        .or_say(|c| match offers(c) {
            Some(t) if outs::played(t, c.offers).is_empty() => Some("Nothing is played on it yet"),
            Some(_) => Some("Each of them has a track of its own already"),
            None if c.track().is_none() => Some("Select a track first"),
            None => Some("Its instrument plays no sounds that can be had apart"),
        }),
        Action::new("track.sound-apart", "A Sound of It on a Track of Its Own…", t, |c| {
            let Some(name) = c.text().map(str::trim).filter(|s| !s.is_empty()) else {
                return Outcome::refused("which sound?");
            };
            let name = name.to_owned();
            sounds_apart(c, Some(&name))
        })
        .needs(|c| offers(c).is_some(), "The instrument of the selected track has no sounds to be had apart")
        .asking(ActionParam::Text {
            prompt: "Which sound (Snare; again to put it back)",
            default: Some(|c| {
                let first = |t: &Track| {
                    let all = t.instrument.as_ref().map(|i| outs::offered(i, c.offers));
                    outs::played(t, c.offers).into_iter().chain(all.unwrap_or_default()).next()
                };
                let out = offers(c).and_then(first);
                out.map_or_else(String::new, |o| o.name)
            }),
        }),
        Action::new("track.select-next", "Select Next Track", t, |c| {
            neighbour(c, 1)
        })
        .needs(has_tracks_at_all, "There are no tracks yet"),
        Action::new("track.select-previous", "Select Previous Track", t, |c| {
            neighbour(c, -1)
        })
        .needs(has_tracks_at_all, "There are no tracks yet"),
        Action::new(
            "track.extend-down",
            "Select Down to the Next Track",
            t,
            |c| extend(c, 1),
        )
        .needs(has_tracks_at_all, "There are no tracks yet"),
        Action::new(
            "track.extend-up",
            "Select Up to the Previous Track",
            t,
            |c| extend(c, -1),
        )
        .needs(has_tracks_at_all, "There are no tracks yet"),
        Action::new(
            "track.set-colour-selected",
            "Set Track Colour…",
            t,
            |c| match colour(c.text().unwrap_or_default()) {
                Ok(colour) => each(c, |id| TrackCommand::SetColour { id, colour }.into()),
                Err(why) => Outcome::refused(why),
            },
        )
        .needs(has_track, "Select a track first")
        .asking(ActionParam::Text {
            prompt: "Colour: a name (red, teal…) or #rrggbb",
            default: Some(|c| {
                lead(c)
                    .and_then(|t| t.colour)
                    .map(colour_name)
                    .unwrap_or_default()
            }),
        }),
        Action::new(
            "track.clear-colour-selected",
            "Clear Track Colour",
            t,
            |c| each(c, |id| TrackCommand::SetColour { id, colour: None }.into()),
        )
        .needs(|c| {
            tracks(c)
                .into_iter()
                .any(|id| c.doc.track(id).is_some_and(|t| t.colour.is_some()))
        }, "The selected track has no colour of its own"),
    ]);
}

/// A copy of every selected track, each right after its original, in one undo
/// step; the copies are selected after, so a second press copies the copies.
pub(crate) fn duplicate(c: &mut Ctx) -> Outcome {
    let chosen = tracks(c);
    let mut cmds = Vec::new();
    let mut selection = Selection::new();
    let of = |(_, t): &(usize, &Track)| chosen.contains(&t.id);
    let (at, mut copies): (Vec<usize>, Vec<Track>) = (c.doc.tracks.iter().enumerate())
        .filter(of)
        .map(|(i, t)| (i, crate::ops::tracks::duplicate(t, c.ids)))
        .unzip();
    crate::ops::drums::regroup(&mut copies, c.ids, |kit| {
        crate::ops::drums::left_behind(c.doc, &chosen, kit)
    });
    for (i, copy) in at.into_iter().zip(copies) {
        selection.add_track(copy.id);
        // After the original, counting the copies already put in above it.
        let index = i + 1 + cmds.len();
        cmds.push(
            TrackCommand::Insert {
                track: Box::new(copy),
                index,
            }
            .into(),
        );
    }
    let n = cmds.len();
    match n {
        0 => Outcome::refused("no track selected"),
        _ => Outcome::selecting(cmds, selection).saying(match n {
            1 => "Duplicated the track".to_string(),
            n => format!("Duplicated {n} tracks"),
        }),
    }
}

/// What is said to a Copy with the master channel picked: it is what was
/// pointed at last, so what was picked before it is not taken instead.
const NOT_A_TRACK: &str = "the master channel is not a track to copy; its effects can be";

/// The selected tracks, whole, onto the clipboard.
///
/// What each plugin is doing *now* is already in the document: the driver asks
/// the running ones before it resolves this (`Driver::run`).
pub(crate) fn copy(c: &mut Ctx) -> Outcome {
    let held = held(c);
    let n = held.len();
    if n == 0 {
        return Outcome::refused(NOT_A_TRACK);
    }
    Outcome::edit(Edit::Clipboard(Clipboard::Tracks(held))).saying(match n {
        1 => "Copied the track".to_string(),
        n => format!("Copied {n} tracks"),
    })
}

pub(crate) fn cut(c: &mut Ctx) -> Outcome {
    let held = held(c);
    let n = held.len();
    if n == 0 {
        return Outcome::refused(NOT_A_TRACK);
    }
    let remove = |t: &Track| TrackCommand::Remove { id: t.id }.into();
    Outcome::commands(held.iter().map(remove).collect())
        .with(Edit::Clipboard(Clipboard::Tracks(held)))
        .saying(match n {
            1 => "Cut the track".to_string(),
            n => format!("Cut {n} tracks"),
        })
}

/// The selected tracks, in the document's order.
fn held(c: &Ctx) -> Vec<Track> {
    let chosen = tracks(c);
    let chosen = |t: &&Track| chosen.contains(&t.id);
    c.doc.tracks.iter().filter(chosen).cloned().collect()
}

/// Copied tracks, after the last one selected — or at the end. In the project
/// they came from that is a duplicate, made later and somewhere else; in
/// another they keep their names, play as much of their recordings as they
/// did, and go to the master if what they were wired to did not come too (see
/// [`crate::ops::foreign`]).
pub(crate) fn paste_clipboard(c: &mut Ctx) -> Outcome {
    let Clipboard::Tracks(held) = &c.edit.clipboard else {
        return Outcome::refused("the clipboard has no tracks");
    };
    let was: Vec<TrackId> = held.iter().map(|t| t.id).collect();
    let mut copies: Vec<Track> = held
        .iter()
        .map(|t| {
            let mut copy = crate::ops::tracks::duplicate(t, c.ids);
            // A duplicate is told from its original by name. With the
            // original in another project, or cut, there is nothing to tell it
            // from.
            if c.from.is_some() || c.doc.track(t.id).is_none() {
                copy.name = t.name.clone();
            }
            if let Some(from) = c.from {
                copy.solo = false;
                crate::ops::foreign::retime(
                    &mut copy,
                    (&from.tempo, from.rate),
                    (&c.doc.tempo, c.sample_rate),
                );
            }
            copy
        })
        .collect();
    let foreign = c.from.is_some();
    crate::ops::foreign::rewire(&mut copies, &was, |id| {
        !foreign && c.doc.track(id).is_some()
    });
    if foreign {
        crate::ops::foreign::still(&mut copies);
    }
    crate::ops::drums::regroup(&mut copies, c.ids, |kit| {
        !foreign && crate::ops::drums::left_behind(c.doc, &was, kit)
    });

    let chosen = tracks(c);
    let after = c.doc.tracks.iter().rposition(|t| chosen.contains(&t.id));
    let at = after.map_or(c.doc.tracks.len(), |i| i + 1);
    let mut selection = Selection::new();
    for copy in &copies {
        selection.add_track(copy.id);
    }
    let n = copies.len();
    let cmds = crate::ops::foreign::inserts(copies, at);
    Outcome::selecting(cmds, selection).saying(match n {
        1 => "Pasted the track".to_string(),
        n => format!("Pasted {n} tracks"),
    })
}

/// The document's track order.
fn shown(c: &Ctx) -> groups::Shown {
    groups::Shown::of(c.doc, &c.prefs.folded)
}

/// The selected tracks that others play into, and can be folded; or of a
/// selection with none, what the track last touched plays into.
fn foldable(c: &Ctx) -> Vec<TrackId> {
    let chosen = tracks(c).into_iter().filter(|t| c.doc.gathers(*t));
    let chosen: Vec<TrackId> = chosen.collect();
    match (chosen.is_empty(), lead(c).map(|t| t.route)) {
        (true, Some(Route::Track(to))) => vec![to],
        _ => chosen,
    }
}

/// Fold the groups, or unfold them if the first is folded.
fn fold(c: &mut Ctx) -> Outcome {
    let groups = foldable(c);
    let Some(first) = groups.first() else {
        return Outcome::refused("no other track plays into this one");
    };
    let on = !c.prefs.folded.contains(first);
    let mut out = Outcome::nothing();
    for &track in &groups {
        out = out.asking(Request::Prefs(PrefsCommand::SetFolded { track, on }));
    }
    // What is folded away is not left selected, out of sight.
    if on && !tracks(c).iter().any(|t| groups.contains(t)) {
        let mut selection = Selection::new();
        selection.select_track(*first);
        out = out.with(Edit::Selection(selection));
    }
    out
}

/// The selected track, if its instrument has sounds to be had apart.
fn offers<'a>(c: &'a Ctx<'a>) -> Option<&'a Track> {
    lead(c).filter(|t| t.instrument.as_ref().is_some_and(|i| !outs::offered(i, c.offers).is_empty()))
}

/// Give what the selected track plays tracks of its own: every sound in its clips, or the
/// one called `name`, which goes back where it was if it had one already.
fn sounds_apart(c: &mut Ctx, name: Option<&str>) -> Outcome {
    let Some(t) = offers(c).cloned() else {
        return Outcome::refused("its instrument plays no sounds that can be had apart");
    };
    let these = match name {
        None => outs::played(&t, c.offers),
        Some(name) => {
            let all = t.instrument.iter().flat_map(|i| outs::offered(i, c.offers));
            let found = all.into_iter().find(|o| o.name.eq_ignore_ascii_case(name));
            let Some(out) = found else {
                return Outcome::refused(format!("{} has no {name}", t.name));
            };
            if let Some(there) = outs::on(c.doc, t.id, out.id) {
                let gone = TrackCommand::Remove { id: there.id };
                let said = format!("{} is heard on {} again", out.name, t.name);
                return Outcome::commands(vec![gone.into()]).saying(said);
            }
            vec![out]
        }
    };
    if these.is_empty() {
        return Outcome::refused("nothing is played on it yet");
    }
    let (cmds, made) = outs::apart(c.doc, &t, &these, c.ids);
    if made.is_empty() {
        return Outcome::refused("each of them has a track of its own already");
    }
    let mut selection = Selection::new();
    made.iter().for_each(|id| selection.add_track(*id));
    let out = Outcome::selecting(cmds, selection);
    match t.fx.iter().any(|p| !p.bypass) {
        true => out.saying(format!("the effects on {} are for the rest of it", t.name)),
        false => out,
    }
}

fn group(c: &mut Ctx) -> Outcome {
    let taken = |name: &str| c.doc.tracks.iter().any(|t| t.name == name);
    let chosen = tracks(c);
    let of = c.doc.tracks.iter().filter(|t| chosen.contains(&t.id)).map(|t| t.name.as_str());
    let kind = crate::ops::form::named_together(of).filter(|n| !taken(n));
    let name = kind.map(str::to_string).or_else(|| (1..).map(|n| format!("Group {n}")).find(|n| !taken(n)));
    let bus = c.ids.track();
    let mut selection = Selection::new();
    selection.select_track(bus);
    let cmds = groups::group(c.doc, &chosen, bus, name.unwrap_or_default());
    Outcome::selecting(cmds, selection)
}

fn ungroup(c: &mut Ctx) -> Outcome {
    let buses: Vec<&Track> = (c.doc.tracks.iter())
        .filter(|t| tracks(c).contains(&t.id) && is_group(c, t))
        .collect();
    if buses.is_empty() {
        return Outcome::refused("select the bus that the tracks play into");
    }
    let had = |t: &&&Track| !t.fx.is_empty() || !t.sends.is_empty() || !t.lanes.is_empty();
    let ids: Vec<TrackId> = buses.iter().map(|t| t.id).collect();
    let out = Outcome::commands(groups::ungroup(c.doc, &ids));
    match buses.iter().find(had) {
        Some(bus) => out.saying(format!("the effects and lanes of {} went with it", bus.name)),
        None => out,
    }
}

/// A bus with nothing of its own on the timeline, and tracks that play into it.
fn is_group(c: &Ctx, t: &Track) -> bool {
    t.kind == TrackKind::Bus && t.clips.is_empty() && t.audio_clips.is_empty() && c.doc.gathers(t.id)
}

fn can_shift(c: &Ctx, up: bool) -> bool {
    !shown(c).shift(&tracks(c), up).is_empty()
}

/// The selected tracks one place up or down, as a block.
fn shift(c: &mut Ctx, up: bool) -> Outcome {
    match shown(c).shift(&tracks(c), up) {
        cmds if cmds.is_empty() => Outcome::refused(match up {
            true => "already at the top",
            false => "already at the bottom",
        }),
        cmds => Outcome::commands(cmds),
    }
}

/// Select the track `step` places from the one last touched — or the first
/// track, when none is — stopping at either end.
fn neighbour(c: &mut Ctx, step: isize) -> Outcome {
    let shown = shown(c);
    let now = shown.order();
    let here = c.track().map(|id| shown.stands(id)).and_then(|id| now.iter().position(|t| *t == id));
    let next = match here {
        Some(i) => (i as isize + step).clamp(0, now.len() as isize - 1) as usize,
        None => 0,
    };
    let mut selection = Selection::new();
    selection.select_track(now[next]);
    Outcome::edit(crate::action::Edit::Selection(selection))
}

/// What Shift does to [`neighbour`]: the tracks on the way stay selected.
fn extend(c: &mut Ctx, step: isize) -> Outcome {
    let selection = crate::ops::reach::step(shown(c).order(), &c.edit.selection, step);
    Outcome::edit(crate::action::Edit::Selection(selection))
}

/// The colours a track can be given by name, in the order a menu offers them.
///
/// Dark enough to carry light text and light enough to stand off a dark row,
/// like the two the clips wear when a track has none — which are among them,
/// as `blue` and `teal`.
pub const SWATCHES: &[(&str, Colour)] = &[
    ("red", Colour(0xb0, 0x4a, 0x4a)),
    ("orange", Colour(0xb8, 0x70, 0x3a)),
    ("yellow", Colour(0xa0, 0x8a, 0x2e)),
    ("olive", Colour(0x7a, 0x8c, 0x36)),
    ("green", Colour(0x3f, 0x8f, 0x4f)),
    ("teal", Colour(0x3f, 0x8f, 0x76)),
    ("cyan", Colour(0x3a, 0x86, 0x9c)),
    ("blue", Colour(0x3f, 0x6d, 0xa8)),
    ("indigo", Colour(0x5a, 0x5f, 0xb0)),
    ("purple", Colour(0x7f, 0x55, 0xa8)),
    ("pink", Colour(0xa4, 0x4f, 0x8c)),
    ("grey", Colour(0x6b, 0x6f, 0x78)),
];

/// What a new track's colour is picked from: every swatch but the last, the
/// grey, which is what a muted clip looks like.
pub const NEW_TRACKS: &[Colour] = &{
    let mut out = [Colour(0, 0, 0); SWATCHES.len() - 1];
    let mut i = 0;
    while i < out.len() {
        out[i] = SWATCHES[i].1;
        i += 1;
    }
    out
};

/// A colour a person typed: a swatch's name, `#rrggbb`, or nothing (or
/// `none`) for no colour at all.
pub fn colour(typed: &str) -> Result<Option<Colour>, String> {
    let typed = typed.trim();
    if typed.is_empty() || typed.eq_ignore_ascii_case("none") {
        return Ok(None);
    }
    if let Some((_, c)) = SWATCHES
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(typed))
    {
        return Ok(Some(*c));
    }
    Colour::parse(typed).map(Some).ok_or_else(|| {
        format!("`{typed}` is not a colour: try a name like red or teal, or #rrggbb")
    })
}

/// What a colour is called: its swatch's name, else its hex.
pub fn colour_name(c: Colour) -> String {
    SWATCHES
        .iter()
        .find(|(_, s)| *s == c)
        .map_or_else(|| c.hex(), |(name, _)| (*name).to_string())
}

// ---------------------------------------------------------------------------

/// The track a prompt prefills from: the last one you touched.
fn lead<'a>(c: &'a Ctx<'a>) -> Option<&'a applause_model::track::Track> {
    c.track().and_then(|id| c.doc.track(id))
}

fn has_send(c: &Ctx) -> bool {
    c.track()
        .and_then(|id| c.doc.track(id))
        .is_some_and(|t| !t.sends.is_empty())
}

/// One command per selected track.
fn each(c: &Ctx, f: impl Fn(TrackId) -> applause_model::document::Command) -> Outcome {
    Outcome::commands(tracks(c).into_iter().map(f).collect())
}

/// One command per track in the *document* that matches — the "clear all"
/// shape. Only the tracks that are actually set are touched, so the undo step
/// is the change and not a no-op per track.
fn all(
    c: &Ctx,
    matches: impl Fn(&applause_model::track::Track) -> bool,
    f: impl Fn(TrackId) -> applause_model::document::Command,
) -> Outcome {
    Outcome::commands(
        c.doc
            .tracks
            .iter()
            .filter(|t| matches(t))
            .map(|t| f(t.id))
            .collect(),
    )
}

fn add(c: &mut Ctx, kind: TrackKind) -> Outcome {
    let id = c.ids.track();
    let n = c.doc.tracks.len() + 1;
    let name = match kind {
        TrackKind::Midi => format!("MIDI {n}"),
        TrackKind::Audio => format!("Audio {n}"),
        TrackKind::Bus => format!("Bus {n}"),
    };
    // The new track is what you are now holding — otherwise the next verb you
    // press lands on whatever was selected before.
    let mut selection = Selection::new();
    selection.select_track(id);
    Outcome::selecting(vec![TrackCommand::Add { id, kind, name }.into()], selection)
}

/// `name`, or that and a number if a track has it.
pub(super) fn free_name(c: &Ctx, name: &str) -> String {
    let taken = |name: &str| c.doc.tracks.iter().any(|t| t.name == name);
    (1..)
        .map(|n| match n {
            1 => name.to_string(),
            n => format!("{name} {n}"),
        })
        .find(|name| !taken(name))
        .unwrap_or_default()
}

/// A bus that the selected tracks send to, with an effect on it that gives back
/// only what it makes, since the tracks are heard without it already. They stay
/// selected.
fn send_to_new(c: &mut Ctx, name: &str, effect: Option<(BuiltinId, u32)>) -> Outcome {
    let bus = c.ids.track();
    let name = free_name(c, name);
    let mut cmds: Vec<Command> = vec![
        TrackCommand::Add { id: bus, kind: TrackKind::Bus, name: name.clone() }.into(),
    ];
    if let Some((plugin, mix)) = effect {
        let slot = PluginSlot::Fx(0);
        let (id, plugin) = (c.ids.processor(), PluginRef::Builtin(plugin));
        cmds.push(PluginCommand::Insert { track: bus, slot, id, plugin }.into());
        cmds.push(PluginCommand::SetParam { track: bus, slot, param: mix, value: 1.0 }.into());
    }
    // A reverb as loud as the track would be far too much of one.
    let level_db = if effect.is_some() { -12.0 } else { 0.0 };
    let send = |id| RoutingCommand::AddSend { id, dest: bus, level_db, pre: false }.into();
    cmds.extend(tracks(c).into_iter().map(send));
    Outcome::commands(cmds).saying(format!("Sent to {name}, a bus of its own"))
}

/// A MIDI track with the drum machine already on it, in one step. (A plain MIDI
/// track gets this machine's default instrument, which only fills an empty
/// slot, so it leaves this one alone.)
/// A new track called `name`, or that and a number, with `plays` on it.
fn add_playing(c: &mut Ctx, name: &str, plays: BuiltinId) -> Outcome {
    let id = c.ids.track();
    let name = free_name(c, name);
    let mut selection = Selection::new();
    selection.select_track(id);
    Outcome::selecting(
        vec![
            TrackCommand::Add {
                id,
                kind: TrackKind::Midi,
                name,
            }
            .into(),
            PluginCommand::Insert {
                track: id,
                slot: PluginSlot::Instrument,
                id: c.ids.processor(),
                plugin: PluginRef::Builtin(plays),
            }
            .into(),
        ],
        selection,
    )
}

fn assign_vca(c: &mut Ctx) -> Outcome {
    let Some(vca) = c.text().and_then(|s| track_named(c.doc, s)) else {
        return Outcome::refused("no such track");
    };
    let targets = tracks(c);
    if targets.contains(&vca) {
        return Outcome::refused("a track cannot be its own VCA master");
    }
    Outcome::commands(
        targets
            .into_iter()
            .map(|id| TrackCommand::AssignVca { id, vca }.into())
            .collect(),
    )
}

fn set_route(c: &mut Ctx) -> Outcome {
    let Some(route) = c.text().and_then(|s| route_named(c.doc, s)) else {
        return Outcome::refused("no such destination");
    };
    // A cycle is refused by the model, which is the right place for it: this
    // action does not have to know the routing graph.
    Outcome::commands(
        tracks(c)
            .into_iter()
            .map(|id| RoutingCommand::SetRoute { id, route }.into())
            .collect(),
    )
}

fn set_send_level(c: &mut Ctx) -> Outcome {
    let Some(id) = c.track() else {
        return Outcome::refused("no track selected");
    };
    let value = c
        .value
        .clone()
        .unwrap_or_else(|| Value::Text(String::new()));
    let fields = value.fields();
    let [dest, level] = fields.as_slice() else {
        return Outcome::refused("write it as: destination, level dB");
    };
    let Some(dest) = track_named(c.doc, dest) else {
        return Outcome::refused(format!("no track called `{dest}`"));
    };
    let Ok(level_db) = level.parse::<f32>() else {
        return Outcome::refused(format!("`{level}` is not a level in dB"));
    };
    let level_db = level_db.clamp(-60.0, 12.0);
    // Add or set, depending on whether the send is already there: one verb.
    let existing = c
        .doc
        .track(id)
        .is_some_and(|t| t.sends.iter().any(|s| s.dest == dest));
    match existing {
        true => Outcome::command(RoutingCommand::SetSendLevel { id, dest, level_db }),
        false => Outcome::command(RoutingCommand::AddSend {
            id,
            dest,
            level_db,
            pre: false,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colour_is_typed_by_name_or_by_hex_and_read_back_the_same_way() {
        assert_eq!(colour(" Teal "), Ok(Some(Colour(0x3f, 0x8f, 0x76))));
        assert_eq!(colour("#102030"), Ok(Some(Colour(0x10, 0x20, 0x30))));
        assert_eq!(colour("A0B0C0"), Ok(Some(Colour(0xa0, 0xb0, 0xc0))));
        assert_eq!(colour(""), Ok(None), "nothing is no colour");
        assert_eq!(colour("none"), Ok(None));
        assert!(colour("mauve").is_err());
        assert_eq!(SWATCHES[NEW_TRACKS.len()].0, "grey");
        assert!(colour("#12345").is_err());

        assert_eq!(colour_name(Colour(0x3f, 0x8f, 0x76)), "teal");
        assert_eq!(colour_name(Colour(0x10, 0x20, 0x30)), "#102030");
    }

    #[test]
    fn every_swatch_has_its_own_name_and_colour() {
        for (i, (name, c)) in SWATCHES.iter().enumerate() {
            for (other, d) in &SWATCHES[i + 1..] {
                assert_ne!(name, other);
                assert_ne!(c, d, "{name} and {other}");
            }
        }
    }
}

/// Set one shelf of every selected track to the number given.
fn shelf(c: &Ctx, shelf: Shelf) -> Outcome {
    let Some(db) = c.number() else {
        return Outcome::refused("no gain given");
    };
    let most = f64::from(applause_model::track::SHELF_DB);
    let db = db.clamp(-most, most) as f32;
    each(c, |id| TrackCommand::SetShelf { id, shelf, db }.into())
}

/// Put one shelf of every selected track at the frequency given.
fn shelf_frequency(c: &Ctx, shelf: Shelf) -> Outcome {
    let Some(hz) = c.number() else {
        return Outcome::refused("no frequency given");
    };
    let (lo, hi) = shelf.reach();
    let hz = (hz as f32).clamp(lo, hi);
    each(c, |id| TrackCommand::SetShelfFrequency { id, shelf, hz }.into())
}
