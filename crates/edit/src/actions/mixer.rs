//! **`master.*`, `scene.*`, `plugin.*`, `monitor.*`** — the console.
//!
//! # Why scenes take a name and not a selection
//!
//! Everything else in this crate addresses its target through
//! [`Selection`](crate::Selection). A mixer scene has no id — it is an index
//! into a `Vec` — so there is nothing for a selection to hold that survives
//! deleting the scene above it. Its *name* is the stable, user-facing handle, so
//! that is the parameter.
//!
//! # What is not here
//!
//! `plugin.insert`. Choosing a plugin is a browser: a list of what the hosts
//! scanned, filtered, with categories. That is a surface, and a surface builds
//! its own [`PluginCommand::Insert`] — see the note on parameters in
//! [`crate::action`]. Everything you can do to a plugin *once it is in a slot*
//! is here.
//!
//! The one exception is `plugin.load-soundfont`, because a SoundFont is chosen
//! the way a *file* is chosen, and a path is a parameter an action can ask for.

use applause_model::command::Category;
use applause_model::document::Command;
use applause_model::plugin::{BuiltinId, Oversampling, Patch, PluginCommand, PluginInstance, PluginRef};
use applause_model::prefs::PrefsCommand;
use applause_model::routing::RoutingCommand;
use applause_session::apart::hosted;
use applause_session::banks::{self, Inside};
use applause_session::soundfont::param::PRESET;
use applause_session::speech::params::param;
use applause_session::speech::{script::Script, throat::FROM_FILE};

use super::*;
use crate::ops::duck;
use crate::ops::plugins::{carry, Dest};
use crate::action::{Action, ActionParam, Ctx, Outcome, Picking, Registry, Request, Value};

pub fn install(r: &mut Registry) {
    let t = Category::Track;
    let p = Category::Plugin;
    let routing = Category::Routing;
    r.extend([
        // --- master ---------------------------------------------------------
        Action::new("master.set-gain", "Set Master Gain…", t, |c| {
            match c.number() {
                Some(db) => Outcome::command(RoutingCommand::SetMasterGain {
                    db: db.clamp(applause_model::automation::GAIN_OFF, 12.0) as f32,
                }),
                None => Outcome::refused("no gain given"),
            }
        })
        .asking(ActionParam::Number {
            prompt: "Master gain (dB)",
            default: Some(|c| c.doc.master.strip.gain_db as f64),
        }),
        Action::new("master.set-pan", "Set Master Pan…", t, |c| {
            match c.number() {
                Some(pan) => Outcome::command(RoutingCommand::SetMasterPan {
                    pan: pan.clamp(-1.0, 1.0) as f32,
                }),
                None => Outcome::refused("no pan given"),
            }
        })
        .asking(ActionParam::Number {
            prompt: "Master pan (-1 … 1)",
            default: Some(|c| c.doc.master.strip.pan as f64),
        }),
        Action::new("master.toggle-mute", "Master Mute", t, |c| {
            Outcome::command(RoutingCommand::SetMasterMute {
                mute: !c.doc.master.strip.mute,
            })
        })
        .switch(|c| c.doc.master.strip.mute),
        Action::new("master.fade-out", "Fade Out the End of the Song…", t, |c| fade(c, true))
            .needs(has_a_song, "There is nothing in the song yet")
            .asking(ActionParam::Number {
                prompt: "Over how many bars",
                default: Some(|_| 4.0),
            }),
        Action::new("master.fade-in", "Fade In the Beginning of the Song…", t, |c| fade(c, false))
            .needs(has_a_song, "There is nothing in the song yet")
            .asking(ActionParam::Number {
                prompt: "Over how many bars",
                default: Some(|_| 4.0),
            }),
        Action::new("master.set-pan-law", "Set Pan Law…", t, |c| {
            match c.text().and_then(pan_law_named) {
                Some(law) => Outcome::command(RoutingCommand::SetPanLaw { law }),
                None => Outcome::refused("pan law: 0dB, -3dB, -4.5dB or -6dB"),
            }
        })
        .asking(ActionParam::Text {
            prompt: "Pan law (0dB / -3dB / -4.5dB / -6dB)",
            default: None,
        }),
        Action::new("master.set-solo-mode", "Set Solo Mode…", t, |c| {
            match c.text().and_then(solo_mode_named) {
                Some(mode) => Outcome::command(RoutingCommand::SetSoloMode { mode }),
                None => Outcome::refused("solo mode: SIP, AFL or PFL"),
            }
        })
        .asking(ActionParam::Text {
            prompt: "Solo mode (SIP / AFL / PFL)",
            default: None,
        }),
        Action::new("master.reset-loudness", "Reset Loudness Meter", t, |_| {
            Outcome::request(Request::ResetLoudness)
        }),
        Action::new("mixer.rough-levels", "Set Rough Levels", routing, |_| {
            Outcome::request(Request::RoughLevels)
        })
        .needs(has_a_song, "There is nothing in the song yet"),
        // --- two mixes, and scenes ------------------------------------------
        Action::new("scene.compare", "Hear the Other Mix (A/B)", routing, |_| {
            Outcome::command(RoutingCommand::SwapMix)
        })
        .needs(has_tracks_at_all, "There are no tracks yet")
        .switch(|c| c.doc.other_mix.as_ref().is_some_and(|o| o.hears_b)),
        Action::new("scene.compare-even", "Make This Mix as Loud as the Other", routing, |_| {
            Outcome::request(Request::EvenMixes)
        })
        .when(|c| c.doc.other_mix.is_some() && !has_gain_lane(&c.doc.master.strip))
        .or_say(|c| match c.doc.other_mix.is_some() {
            true => Some("The master's fader goes by its automation"),
            false => Some("There is only one mix"),
        }),
        Action::new("scene.compare-end", "Keep This Mix, Drop the Other", routing, |_| {
            Outcome::command(RoutingCommand::DropOtherMix)
        })
        .when(|c| c.doc.other_mix.is_some())
        .or_say(|_| Some("There is only one mix")),
        Action::new("scene.save", "Save Mixer Scene…", routing, |c| {
            match c.text().map(str::trim).filter(|s| !s.is_empty()) {
                Some(name) => Outcome::command(RoutingCommand::SaveScene { name: name.into() }),
                None => Outcome::refused("a scene needs a name"),
            }
        })
        .needs(has_tracks_at_all, "There are no tracks yet")
        .asking(ActionParam::Text {
            prompt: "Scene name",
            default: Some(|c| format!("Scene {}", c.doc.scenes.len() + 1)),
        }),
        Action::new(
            "scene.recall",
            "Recall Mixer Scene…",
            routing,
            |c| match scene_named(c) {
                Some(index) => Outcome::command(RoutingCommand::RecallScene { index }),
                None => Outcome::refused("no such scene"),
            },
        )
        .needs(has_scene, "No mixer scene has been kept yet")
        .asking(ActionParam::Text {
            prompt: "Scene name",
            default: None,
        }),
        Action::new(
            "scene.delete",
            "Delete Mixer Scene…",
            routing,
            |c| match scene_named(c) {
                Some(index) => Outcome::command(RoutingCommand::DeleteScene { index }),
                None => Outcome::refused("no such scene"),
            },
        )
        .needs(has_scene, "No mixer scene has been kept yet")
        .asking(ActionParam::Text {
            prompt: "Scene name",
            default: None,
        }),
        // **compound** — a scene has no id, so renaming names both ends.
        Action::new("scene.rename", "Rename Mixer Scene…", routing, rename_scene)
            .needs(has_scene, "No mixer scene has been kept yet")
            .asking(ActionParam::Text {
                prompt: "Scene name, new name",
                default: None,
            }),
        // --- plugins --------------------------------------------------------
        //
        // On the selected *strip* (`Ctx::strip`): the master channel's are the
        // same slots.
        //
        // Takes no context and refuses nothing: it is the way out of a plugin
        // that crashed the scanner. The scan loads plugins in a child process
        // and writes down the ones that killed it, so a broken plugin costs
        // one scan rather than every launch — and this is the other half of
        // that bargain, for the user who has since fixed whatever was wrong
        // (the missing library, the dongle) and needs to say so. Without it
        // the only cure is a file in `~/.cache` nobody knows about.
        Action::new("plugin.rescan", "Rescan Plugins", p, |_| {
            Outcome::request(Request::RescanPlugins)
        }),
        // A SoundFont is a file, so it is asked for as one: on a track already
        // playing one, it changes the file and keeps the patch; on any other
        // MIDI track it puts a player in the instrument slot.
        Action::new(
            "plugin.load-soundfont",
            "Load SoundFont…",
            p,
            load_soundfont,
        )
        .needs(is_midi_track, "Select a MIDI track first")
        .asking(ActionParam::Path {
            prompt: "SoundFont (.sf2, .sf3)",
            default: Some(|c| match soundfont_of(c) {
                Some(path) => path.display().to_string(),
                None => String::new(),
            }),
            picking: Picking::open("Load", &applause_session::banks::ENDINGS),
        }),
        // Its window has a list of them.
        Action::new("plugin.external-port", "Plug the External Instrument Into…", p, plug_in)
            .needs(|c| outside(c).is_some(), "Select a track that plays an external instrument")
            .asking(ActionParam::Text {
                prompt: "MIDI port",
                default: Some(|c| {
                    let port = outside(c).and_then(crate::ops::external::port);
                    port.unwrap_or_default().to_string()
                }),
            }),
        // A voice for the speech synth, which keeps everything else it has.
        Action::new("plugin.load-voice", "Load Voice File…", p, load_voice)
            .needs(|c| speech_of(c).is_some(), "Select a track that plays the speech synth")
            .asking(ActionParam::Path {
                prompt: "Voice (.onnx, .flitevox, .htsvoice, or any file of a voice's folder)",
                default: Some(|c| {
                    let script = speech_of(c).map(script_of);
                    let voice = script.and_then(|s| s.voice);
                    voice.map_or(String::new(), |v| v.display().to_string())
                }),
                picking: Picking::open(
                    "Load",
                    &[
                        "onnx", "flitevox", "htsvoice", "json", "ini", "txt", "yaml", "map",
                    ],
                ),
            }),
        Action::new(
            "plugin.open-gui",
            "Open Plugin Editor…",
            p,
            |c| match processor(c) {
                Some(id) => Outcome::request(Request::OpenPluginGui(id)),
                None => Outcome::refused("that slot is empty"),
            },
        )
        .needs(has_plugin, "The selected track has no plugin on it")
        .asking(ActionParam::Text {
            prompt: "Slot (instrument, or fx 1)",
            default: Some(|_| "instrument".into()),
        }),
        // The one plugin, wherever it is used: which of them crash here is a fact
        // about what is installed.
        Action::new(
            "plugin.run-apart",
            "Run Plugin in a Process of Its Own…",
            p,
            |c| {
                let slot = c.text().and_then(slot_named);
                match slot.and_then(|slot| instance(c, slot)) {
                    Some(p) if hosted(&p.plugin) => {
                        Outcome::request(Request::RunApart(p.plugin.clone()))
                    }
                    Some(_) => Outcome::refused("that is one of Applause's own, and stays here"),
                    None => Outcome::refused("that slot is empty"),
                }
            },
        )
        .needs(has_hosted, "The selected track has no plugin that is not one of Applause's own")
        .asking(ActionParam::Text {
            prompt: "Slot (instrument, or fx 1)",
            default: Some(|_| "instrument".into()),
        }),
        Action::new(
            "plugin.run-all-apart",
            "Run Every Plugin in a Process of Its Own",
            p,
            |_| Outcome::request(Request::RunAllApart),
        ),
        Action::new(
            "plugin.restart",
            "Restart Plugin…",
            p,
            |c| match processor(c) {
                Some(id) => Outcome::request(Request::RestartPlugin(id)),
                None => Outcome::refused("that slot is empty"),
            },
        )
        .needs(has_hosted, "The selected track has no plugin that is not one of Applause's own")
        .asking(ActionParam::Text {
            prompt: "Slot (instrument, or fx 1)",
            default: Some(|_| "instrument".into()),
        }),
        Action::new(
            "plugin.toggle-bypass",
            "Toggle Plugin Bypass…",
            p,
            toggle_bypass,
        )
        .needs(has_plugin, "The selected track has no plugin on it")
        .asking(ActionParam::Text {
            prompt: "Slot (instrument, or fx 1)",
            default: Some(|_| "fx 1".into()),
        }),
        Action::new("plugin.duplicate", "Duplicate Plugin…", p, duplicate_plugin)
            .needs(|c| {
                c.strip()
                    .and_then(|id| c.doc.track(id))
                    .is_some_and(|t| !t.fx.is_empty())
            }, "The selected track has no effects")
            .asking(ActionParam::Text {
                prompt: "Effect slot (fx 1, fx 2…)",
                default: Some(|_| "fx 1".into()),
            }),
        Action::new("plugin.remove", "Remove Plugin…", p, |c| {
            let Some(track) = c.strip() else {
                return Outcome::refused("no track selected");
            };
            match c.text().and_then(slot_named).filter(|s| filled(c, *s)) {
                Some(slot) => Outcome::command(PluginCommand::Remove { track, slot }),
                None => Outcome::refused("that slot is empty"),
            }
        })
        .needs(has_plugin, "The selected track has no plugin on it")
        .asking(ActionParam::Text {
            prompt: "Slot (instrument, or fx 1)",
            default: Some(|_| "fx 1".into()),
        }),
        Action::new(
            "plugin.set-oversampling",
            "Set Plugin Oversampling…",
            p,
            set_oversampling,
        )
        .needs(has_sounding, "The selected track has no plugin that makes or changes sound")
        .asking(ActionParam::Text {
            prompt: "Slot, times: 1, 2, 4 or 8 (fx 1, 4 or fx 1, 4, export)",
            default: Some(|_| "fx 1, 4".into()),
        }),
        Action::new(
            "plugin.write-notes",
            "Write Down What the Note Effects Play",
            p,
            write_notes,
        )
        .needs(|c| shaped_tracks(c).next().is_some(), "The selected track has no effect for its notes"),
        // **compound** — a side-chain names a slot *and* a source track.
        Action::new(
            "plugin.set-sidechain-selected",
            "Set Side-chain Source…",
            p,
            set_sidechain,
        )
        .needs(has_plugin, "The selected track has no plugin on it")
        .asking(ActionParam::Text {
            prompt: "Slot, source track",
            default: None,
        }),
        Action::new("plugin.duck-under", "Duck Under Another Track…", p, duck_under)
            .needs(|c| c.strip().is_some() && c.doc.tracks.len() > 1, "Select a track first, with another to duck under")
            .asking(ActionParam::Text {
                prompt: "The track to make room for",
                default: Some(|c| {
                    let other = |t: &&applause_model::track::Track| Some(t.id) != c.strip();
                    let kit = |t: &&applause_model::track::Track| duck::by_its_kick(t);
                    let mut all = c.doc.tracks.iter().filter(other);
                    let first = all.clone().find(kit).or_else(|| all.next());
                    first.map_or(String::new(), |t| t.name.clone())
                }),
            }),
        Action::new(
            "plugin.clear-sidechain-selected",
            "Clear Side-chain…",
            p,
            |c| {
                let Some(track) = c.strip() else {
                    return Outcome::refused("no track selected");
                };
                match c.text().and_then(slot_named).filter(|s| filled(c, *s)) {
                    Some(slot) => Outcome::command(PluginCommand::ClearSidechain { track, slot }),
                    None => Outcome::refused("that slot is empty"),
                }
            },
        )
        .needs(has_plugin, "The selected track has no plugin on it")
        .asking(ActionParam::Text {
            prompt: "Slot (instrument, or fx 1)",
            default: Some(|_| "fx 1".into()),
        }),
        // --- monitor section ------------------------------------------------
        Action::new("monitor.toggle-mono", "Monitor: Mono", t, |c| {
            Outcome::request(Request::Prefs(PrefsCommand::SetMonitorMono {
                on: !c.prefs.monitor_mono,
            }))
        })
        .switch(|c| c.prefs.monitor_mono),
        Action::new("monitor.toggle-dim", "Monitor: Dim", t, |c| {
            Outcome::request(Request::Prefs(PrefsCommand::SetMonitorDim {
                on: !c.prefs.monitor_dim,
            }))
        })
        .switch(|c| c.prefs.monitor_dim),
        Action::new("monitor.toggle-mute", "Monitor: Mute", t, |c| {
            Outcome::request(Request::Prefs(PrefsCommand::SetMonitorMute {
                on: !c.prefs.monitor_mute,
            }))
        })
        .switch(|c| c.prefs.monitor_mute),
    ]);
}

/// The selected tracks with an effect for notes on them that does something.
fn shaped_tracks<'a>(c: &'a Ctx) -> impl Iterator<Item = TrackId> + 'a {
    let tracks = c.edit.selection.tracks();
    (c.doc.tracks.iter())
        .filter(move |t| tracks.contains(t.id) && applause_session::shaped::shapes(t))
        .map(|t| t.id)
}

/// The notes of the selected tracks become what their effects for notes make of
/// them, and those are switched out.
fn write_notes(c: &mut Ctx) -> Outcome {
    let tracks: Vec<TrackId> = shaped_tracks(c).collect();
    let end = song_end(c.doc);
    let (mut cmds, mut many) = (Vec::new(), 0);
    for track in tracks {
        let (all, notes) = ops::shaped::write(c.doc, track, end, c.ids);
        many += notes;
        cmds.extend(all);
    }
    match many {
        0 => Outcome::refused("they make no notes of what is on this track"),
        n => Outcome::commands(cmds).saying(format!(
            "{n} notes written, and the effects that made them are switched off"
        )),
    }
}

/// Where the first clip begins and the last one ends, if there is any.
fn sounding(doc: &applause_model::Document) -> Option<(MusicalTime, MusicalTime)> {
    let starts = |t: &applause_model::Track| {
        let notes = t.clips.iter().map(|c| c.start).min();
        notes.into_iter().chain(t.audio_clips.iter().map(|c| c.start)).min()
    };
    let from = doc.tracks.iter().filter_map(starts).min()?;
    let to = song_end(doc);
    (to > from).then_some((from, to))
}

fn has_a_song(c: &Ctx) -> bool {
    sounding(c.doc).is_some()
}

/// The master's fader down to nothing over the last bars, or up over the first.
fn fade(c: &mut Ctx, out: bool) -> Outcome {
    let Some((start, end)) = sounding(c.doc) else {
        return Outcome::refused("there is nothing in the song to fade yet");
    };
    let Some(bars) = c.number().filter(|b| *b > 0.0 && b.is_finite()) else {
        return Outcome::refused("over how many bars? More than none");
    };
    let bar = c.doc.tempo.ticks_per_bar(if out { end } else { start }).0 as f64;
    let len = MusicalTime((bars * bar).round().clamp(1.0, (end - start).0 as f64) as i64);
    let over = if out { (end - len, end) } else { (start, start + len) };
    let fresh = c.ids.lane();
    let cmds = crate::ops::lanes::fade_mix(c.doc, over, out, fresh);
    Outcome::commands(cmds).saying(match out {
        true => "The song fades out, on the master's volume lane under the tracks",
        false => "The song fades in, on the master's volume lane under the tracks",
    })
}

// ---------------------------------------------------------------------------

fn has_gain_lane(strip: &applause_model::track::Track) -> bool {
    strip.lanes.iter().any(|l| l.target == applause_model::automation::AutomationTarget::TrackGain)
}

fn has_scene(c: &Ctx) -> bool {
    !c.doc.scenes.is_empty()
}

fn scene_named(c: &Ctx) -> Option<usize> {
    let name = c.text()?.trim();
    c.doc
        .scenes
        .iter()
        .position(|s| s.name.eq_ignore_ascii_case(name))
}

fn rename_scene(c: &mut Ctx) -> Outcome {
    let value = c
        .value
        .clone()
        .unwrap_or_else(|| Value::Text(String::new()));
    let fields = value.fields();
    let [old, new] = fields.as_slice() else {
        return Outcome::refused("write it as: scene name, new name");
    };
    let Some(index) = c
        .doc
        .scenes
        .iter()
        .position(|s| s.name.eq_ignore_ascii_case(old))
    else {
        return Outcome::refused(format!("no scene called `{old}`"));
    };
    match new.trim().is_empty() {
        true => Outcome::refused("a scene needs a name"),
        false => Outcome::command(RoutingCommand::RenameScene {
            index,
            name: (*new).into(),
        }),
    }
}

fn is_midi_track(c: &Ctx) -> bool {
    c.track()
        .and_then(|id| c.doc.track(id))
        .is_some_and(|t| t.kind == applause_model::track::TrackKind::Midi)
}

/// The file the selected track's SoundFont player is playing, if it has one.
fn soundfont_of<'a>(c: &'a Ctx<'a>) -> Option<&'a std::path::Path> {
    match &instance(c, PluginSlot::Instrument)?.plugin {
        PluginRef::SoundFont { path } => Some(path),
        _ => None,
    }
}

fn load_soundfont(c: &mut Ctx) -> Outcome {
    let Some(track) = c.track() else {
        return Outcome::refused("no track selected");
    };
    let Some(path) = c.text().map(str::trim).filter(|s| !s.is_empty()) else {
        return Outcome::refused("no file given");
    };
    let path = std::path::PathBuf::from(path);
    // One instrument of a bank is the bank, playing that.
    let (path, preset) = match banks::inside(&path) {
        Some((bank, Inside::Instrument(n))) => (bank, Some(n)),
        Some(_) => return Outcome::refused("that is a recording, and not an instrument"),
        None => (path, None),
    };
    let slot = PluginSlot::Instrument;
    let is_there = soundfont_of(c).is_some();
    let mut commands: Vec<Command> = vec![match is_there {
        true => PluginCommand::SetSoundFont { track, slot, path },
        false => PluginCommand::Insert {
            track,
            slot,
            id: c.ids.processor(),
            plugin: PluginRef::SoundFont { path },
        },
    }
    .into()];
    if let Some(n) = preset {
        let set = PluginCommand::SetParam {
            track,
            slot,
            param: PRESET,
            value: f64::from(n),
        };
        commands.push(set.into());
    }
    Outcome::commands(commands).saying(match is_there {
        true => "Changed the SoundFont",
        false => "Loaded a SoundFont player",
    })
}

/// The instrument outside the computer that the selected track plays, if it does.
fn outside<'a>(c: &'a Ctx<'a>) -> Option<&'a PluginInstance> {
    instance(c, PluginSlot::Instrument).filter(|i| i.plugin.is_outside())
}

fn plug_in(c: &mut Ctx) -> Outcome {
    let Some(port) = c.text().map(str::trim) else {
        return Outcome::refused("which port?");
    };
    match (c.track(), outside(c)) {
        (Some(track), Some(i)) => Outcome::command(crate::ops::external::plug(track, i, port)),
        _ => Outcome::refused("this track does not play an external instrument"),
    }
}

/// The speech synth on the selected track, if it has one.
fn speech_of<'a>(c: &'a Ctx<'a>) -> Option<&'a PluginInstance> {
    let speech = PluginRef::Builtin(BuiltinId::Speech);
    instance(c, PluginSlot::Instrument).filter(|i| i.plugin == speech)
}

fn script_of(speech: &PluginInstance) -> Script {
    let kept = speech.state.as_deref().and_then(Script::from_bytes);
    kept.unwrap_or_default()
}

fn load_voice(c: &mut Ctx) -> Outcome {
    let Some(path) = c.text().map(str::trim).filter(|s| !s.is_empty()) else {
        return Outcome::refused("no file given");
    };
    let (Some(track), Some(speech)) = (c.track(), speech_of(c)) else {
        return Outcome::refused("there is no speech synth on this track");
    };
    let mut script = script_of(speech);
    script.voice = Some(path.into());
    let mut params = speech.params.clone();
    // From the file, and its settings as that has them.
    let own = param::OWN_FIRST + param::OWN_EACH * FROM_FILE as u32;
    params.retain(|(id, _)| *id != param::GENERATOR && !(own..own + param::OWN_EACH).contains(id));
    params.push((param::GENERATOR, FROM_FILE as f64));
    Outcome::command(PluginCommand::SetPatch {
        track,
        slot: PluginSlot::Instrument,
        patch: Patch {
            params,
            state: Some(script.to_bytes().into()),
            ..Patch::default()
        },
    })
    .saying("Loaded a voice")
}

/// Whether the selected track has anything in the slot the prompt named. Used
/// as an `enabled` test *before* the prompt exists, so it asks the weaker
/// question "is there any plugin at all" — the specific slot is checked when
/// the value arrives.
fn has_plugin(c: &Ctx) -> bool {
    c.strip()
        .and_then(|id| c.doc.track(id))
        .is_some_and(|t| t.instrument.is_some() || !t.fx.is_empty())
}

/// One that makes or changes a sound, and not only notes.
fn has_sounding(c: &Ctx) -> bool {
    let track = c.strip().and_then(|id| c.doc.track(id));
    track.is_some_and(|t| {
        let mut all = t.instrument.iter().chain(&t.fx);
        all.any(|p| !p.plugin.shapes_notes())
    })
}

/// One that is somebody else's code, and can be run apart.
fn has_hosted(c: &Ctx) -> bool {
    let track = c.strip().and_then(|id| c.doc.track(id));
    track.is_some_and(|t| {
        let mut all = t.instrument.iter().chain(&t.fx);
        all.any(|p| hosted(&p.plugin))
    })
}

fn filled(c: &Ctx, slot: PluginSlot) -> bool {
    instance(c, slot).is_some()
}

fn instance<'a>(
    c: &'a Ctx<'a>,
    slot: PluginSlot,
) -> Option<&'a applause_model::plugin::PluginInstance> {
    let track = c.doc.track(c.strip()?)?;
    match slot {
        PluginSlot::Instrument => track.instrument.as_ref(),
        PluginSlot::Fx(i) => track.fx.get(i),
    }
}

fn processor(c: &Ctx) -> Option<applause_model::ids::ProcessorId> {
    let slot = slot_named(c.text()?)?;
    instance(c, slot).map(|p| p.id)
}

/// A copy of the effect in a slot, straight after it in the chain: the same
/// plugin with the same parameters, state, bypass and side-chain. An
/// instrument has no second slot to go in, so it is refused.
fn duplicate_plugin(c: &mut Ctx) -> Outcome {
    let Some(track) = c.strip() else {
        return Outcome::refused("no track selected");
    };
    let Some(PluginSlot::Fx(i)) = c.text().and_then(slot_named) else {
        return Outcome::refused("an effect slot: fx 1, fx 2…");
    };
    let Some(to) = (c.doc.track(track)).filter(|t| i < t.fx.len()).map(|t| Dest::after(t, i)) else {
        return Outcome::refused("that slot is empty");
    };
    let cmds = match carry(c.doc, c.ids, track, PluginSlot::Fx(i), track, to, true) {
        Ok(cmds) => cmds,
        Err(why) => return Outcome::refused(why),
    };
    Outcome::commands(cmds).saying("Duplicated the plugin")
}

fn toggle_bypass(c: &mut Ctx) -> Outcome {
    let Some(track) = c.strip() else {
        return Outcome::refused("no track selected");
    };
    let Some(slot) = c.text().and_then(slot_named) else {
        return Outcome::refused("slot: instrument, or fx 1");
    };
    match instance(c, slot) {
        Some(p) => Outcome::command(PluginCommand::SetBypass {
            track,
            slot,
            bypass: !p.bypass,
        }),
        None => Outcome::refused("that slot is empty"),
    }
}

/// A third word, whatever it is that begins with "ex", has it only in an export.
fn set_oversampling(c: &mut Ctx) -> Outcome {
    let Some(track) = c.strip() else {
        return Outcome::refused("no track selected");
    };
    let value = (c.value.clone()).unwrap_or_else(|| Value::Text(String::new()));
    let fields = value.fields();
    let (slot, times, when) = match fields.as_slice() {
        [slot, times] => (slot, times, None),
        [slot, times, when] => (slot, times, Some(when)),
        _ => return Outcome::refused("write it as: slot, times"),
    };
    let Some(slot) = slot_named(slot).filter(|s| filled(c, *s)) else {
        return Outcome::refused("that slot is empty");
    };
    if instance(c, slot).is_some_and(|p| p.plugin.shapes_notes()) {
        return Outcome::refused("an effect for notes has no sound to oversample");
    }
    let only_exporting = match when {
        None => false,
        Some(w) if w.trim().to_lowercase().starts_with("ex") => true,
        Some(w) => return Outcome::refused(format!("`{w}` is not `export`")),
    };
    let times = times.trim().trim_end_matches(['x', '×']).parse();
    match times {
        Ok(times) if Oversampling::TIMES.contains(&times) => {
            Outcome::command(PluginCommand::SetOversampling {
                track,
                slot,
                times,
                only_exporting,
            })
        }
        _ => Outcome::refused("1, 2, 4 or 8 times"),
    }
}

/// Have the selected tracks make room for another one.
fn duck_under(c: &mut Ctx) -> Outcome {
    let name = c.text().unwrap_or_default().to_string();
    let Some(source) = track_named(c.doc, &name) else {
        return Outcome::refused(format!("no track called `{name}`"));
    };
    let mut tracks: Vec<TrackId> = c.edit.selection.tracks().sorted().collect();
    if tracks.is_empty() {
        tracks.extend(c.strip());
    }
    if tracks == [source] {
        return Outcome::refused("a track cannot make room for itself");
    }
    let under = |t: TrackId| duck::under(c.doc, c.ids, t, source);
    let cmds: Vec<Command> = tracks.into_iter().flat_map(under).collect();
    let Some(s) = c.doc.track(source) else { return Outcome::nothing() };
    if cmds.is_empty() {
        return Outcome::refused(format!("that makes room for {} already", s.name));
    }
    let what = if duck::by_its_kick(s) { "the kick of " } else { "" };
    Outcome::commands(cmds).saying(format!("It makes room for {what}{} now: how much is in its Compressor", s.name))
}

fn set_sidechain(c: &mut Ctx) -> Outcome {
    let Some(track) = c.strip() else {
        return Outcome::refused("no track selected");
    };
    let value = c
        .value
        .clone()
        .unwrap_or_else(|| Value::Text(String::new()));
    let fields = value.fields();
    let [slot, src] = fields.as_slice() else {
        return Outcome::refused("write it as: slot, source track");
    };
    let Some(slot) = slot_named(slot).filter(|s| filled(c, *s)) else {
        return Outcome::refused("that slot is empty");
    };
    let Some(source) = track_named(c.doc, src) else {
        return Outcome::refused(format!("no track called `{src}`"));
    };
    Outcome::command(PluginCommand::SetSidechain {
        track,
        slot,
        source,
    })
}
