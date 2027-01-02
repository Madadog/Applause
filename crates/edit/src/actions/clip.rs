//! **`clip.*`** — the arrangement.
//!
//! These are the thinnest actions in the crate, and deliberately: the work is in
//! [`ops::clips`], which is already pure and already tested. An action's job
//! here is to resolve *what* — the selection, the playhead, the grid — and hand
//! it over.
//!
//! The audio-only verbs (`set-gain`, the fades, warp, reverse, the stretch
//! algorithm, the offset) are enabled only when the selection actually holds an
//! audio clip, so the palette greys them rather than accepting a value and
//! emitting nothing.

use crate::many;
use applause_model::clip::ClipCommand;
use applause_model::command::Category;
use applause_model::track::TrackKind;
use applause_session::samples::ENDINGS;
use applause_time::MusicalTime;

use super::*;
use crate::action::{Action, ActionParam, Ctx, Outcome, Picking, Registry, Request};
use crate::clipboard::Clipboard;
use crate::ops::{clips, links, notes};
use crate::Selection;

pub fn install(r: &mut Registry) {
    let k = Category::Clip;
    r.extend([
        Action::new("clip.add-midi", "Add MIDI Clip", k, add_midi).needs(is_midi_track, "Select a MIDI track first"),
        Action::new("clip.split-at-playhead", "Split at Playhead", k, split)
            .when(splittable)
            .or_say(|_| Some("The playhead is not in the selected clip")),
        Action::new("clip.snap-to-grid", "Snap Clips to Grid", k, |c| {
            let cmds: Vec<_> = clips(c)
                .iter()
                .filter_map(|r| {
                    let to = c.edit.snap.nearest(r.start);
                    (to != r.start).then(|| clips::move_by(std::slice::from_ref(r), to - r.start))
                })
                .flatten()
                .collect();
            if !cmds.is_empty() {
                return Outcome::commands(cmds);
            }
            // The clips are where they should be, so it is what is in them that is meant.
            let (groups, grid) = (notes::all_of(c.doc, &c.edit.selection), c.edit.notes.grid);
            let grid_is = crate::snap::label(grid);
            match notes::off_grid(&groups, grid) {
                0 => Outcome::refused("the selected clips and their notes are on the grid already"),
                n => Outcome::commands(notes::quantize(c.doc, &groups, grid, false)).saying(format!(
                    "{} put on the {grid_is} note grid: the clips were on theirs already",
                    crate::many(n, "note")
                )),
            }
        })
        .needs(|c| {
            let off = clips(c).iter().any(|r| c.edit.snap.nearest(r.start) != r.start);
            off || notes::off_grid(&notes::all_of(c.doc, &c.edit.selection), c.edit.notes.grid) > 0
        }, "The selected clips and their notes are on the grid already, or there are none"),
        Action::new(
            "clip.trim-start-to-playhead",
            "Trim Clip Start to Playhead",
            k,
            |c| trim(c, true),
        )
        .needs(splittable, "Put the playhead over a selected clip first"),
        Action::new(
            "clip.trim-end-to-playhead",
            "Trim Clip End to Playhead",
            k,
            |c| trim(c, false),
        )
        .needs(splittable, "Put the playhead over a selected clip first"),
        Action::new("clip.paste-at-bar", "Paste Clips at Bar…", k, paste_at_bar)
            .needs(|c| matches!(c.edit.clipboard, Clipboard::Clips(_)), "No clips have been copied")
            .asking(ActionParam::Number {
                prompt: "Bar to paste at",
                default: Some(|c| f64::from(c.doc.tempo.bar_beat_at(c.playhead()).bar)),
            }),
        Action::new("clip.merge-selected", "Glue Clips", k, merge)
            .when(|c| {
                // Two of a kind on one track is the least that can be glued.
                let sel = clips(c);
                let with = |a: &clips::Ref, b: &clips::Ref| {
                    b.track == a.track && b.id != a.id && b.is_midi() == a.is_midi()
                };
                sel.iter().any(|a| sel.iter().any(|b| with(a, b)))
            })
            .or_say(|_| Some("Select two or more clips on one track to glue them")),
        Action::new("clip.repeat-to-end", "Repeat to the Song's End", k, |c| {
            let sel = clips(c);
            let by = room_after(c, &sel);
            if by <= MusicalTime::ZERO {
                return Outcome::refused("there is no room after it, up to the next clip or the song's end");
            }
            let (cmds, made) = links::repeats(c.doc, &sel, by, false, c.ids);
            holding(cmds, made)
        })
        .when(|c| room_after(c, &clips(c)) > MusicalTime::ZERO)
        .or_say(|_| Some("The song goes no further than the selected clips, or another clip follows")),
        Action::new("clip.vary", "Make Variations…", k, |c| {
            let Some(many) = c.number() else {
                return Outcome::refused("no number given");
            };
            let many = many.round().clamp(1.0, 100.0) as usize;
            let sel = clips(c);
            let all = crate::ops::vary::varied(c.doc, &sel, many, c.rand());
            // What there was is held with them: together they are what goes out as files.
            let mut made: Vec<_> = sel.iter().map(|r| (r.track, r.id)).collect();
            let mut cmds = Vec::new();
            for (at, copies) in all {
                let (more, ids) = clips::paste(c.doc, &copies, at, c.ids);
                cmds.extend(more);
                made.extend(copies.iter().map(|c| c.track).zip(ids));
            }
            holding(cmds, made).saying(format!(
                "{} more, each a little different. Export Each Sound as a File has one from each",
                many
            ))
        })
        .needs(|c| !clips(c).is_empty(), "Select the clips of one sound first")
        .asking(ActionParam::Number {
            prompt: "How many more of this sound, each a little different",
            default: Some(|_| 4.0),
        }),
        Action::new("clip.duplicate-linked", "Duplicate as Linked Clips", k, |c| {
            let sel = clips(c);
            let (cmds, created) = links::duplicate(c.doc, &sel, (clips::span(&sel), 0), c.ids);
            holding(cmds, created)
        })
        .when(|c| clips(c).iter().any(clips::Ref::is_midi))
        .or_say(|_| Some("Only MIDI clips are linked")),
        Action::new("clip.unlink", "Unlink Clips", k, |c| {
            Outcome::commands(links::unlink(c.doc, &clips(c)))
                .saying("Its notes are its own from now on")
        })
        .when(is_linked)
        .or_say(|_| Some("The selected clips are not linked to others")),
        Action::new("clip.select-linked", "Select Linked Clips", k, |c| {
            let mut held = c.edit.selection.clone();
            for r in clips(c) {
                (c.doc.linked(r.id).into_iter()).for_each(|(track, clip)| held.add_clip(track, clip));
            }
            Outcome::selecting(Vec::new(), held)
        })
        .when(is_linked)
        .or_say(|_| Some("The selected clips are not linked to others")),
        Action::new("clip.toggle-mute-selected", "Mute Clips", k, |c| {
            let sel = clips(c);
            // Same rule as the track toggles: the lead decides, so a mixed
            // selection converges instead of inverting into two halves.
            let muted = !sel.first().is_some_and(|r| r.muted);
            Outcome::commands(clips::set_muted(&sel, muted))
        })
        .needs(has_clip, "Select a clip first")
        .switch(|c| clips(c).first().is_some_and(|r| r.muted)),
        Action::new("clip.rename-selected", "Rename Clip…", k, |c| {
            let Some(r) = clips(c).into_iter().next() else {
                return Outcome::refused("no clip selected");
            };
            let name = c
                .text()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            Outcome::command(ClipCommand::SetName {
                track: r.track,
                clip: r.id,
                name,
            })
        })
        .needs(has_clip, "Select a clip first")
        .asking(ActionParam::Text {
            prompt: "Clip name (empty to clear)",
            default: Some(|c| {
                clips(c)
                    .first()
                    .and_then(|r| r.name.clone())
                    .unwrap_or_default()
            }),
        }),
        Action::new("clip.nudge-left", "Nudge Clips Left", k, |c| {
            moved(c, MusicalTime::ZERO - c.step())
        })
        .needs(has_clip, "Select a clip first"),
        Action::new("clip.nudge-right", "Nudge Clips Right", k, |c| {
            moved(c, c.step())
        })
        .needs(has_clip, "Select a clip first"),
        Action::new(
            "clip.toggle-lanes-follow",
            "Automation Follows Clips",
            k,
            |c| {
                let on = !c.prefs.lanes_follow;
                let set = applause_model::prefs::PrefsCommand::SetLanesFollow { on };
                Outcome::request(Request::Prefs(set)).saying(match on {
                    true => {
                        "A clip moved, copied or sent to another track takes its automation with it"
                    }
                    false => "Automation stays where it is when clips move",
                })
            },
        )
        .switch(|c| c.prefs.lanes_follow),
        Action::new("clip.move-to-playhead", "Move Clips to Playhead", k, |c| {
            let sel = clips(c);
            let anchor = sel
                .iter()
                .map(|r| r.start)
                .min()
                .unwrap_or(MusicalTime::ZERO);
            moved(c, c.playhead() - anchor)
        })
        .needs(has_clip, "Select a clip first"),
        // --- audio-only -----------------------------------------------------
        Action::new("clip.set-gain-selected", "Set Clip Gain…", k, |c| {
            let Some(db) = c.number() else {
                return Outcome::refused("no gain given");
            };
            audio_mix(c, |m| m.gain_db = db.clamp(-60.0, 12.0) as f32)
        })
        .needs(has_audio, "Select an audio clip first")
        .asking(ActionParam::Number {
            prompt: "Clip gain (dB)",
            default: Some(|c| first_audio(c).map_or(0.0, |m| m.gain_db as f64)),
        }),
        Action::new("clip.fade-in-to-playhead", "Fade In to Playhead", k, |c| {
            fade_to_playhead(c, true)
        })
        .needs(audio_under_playhead, "Put the playhead over a selected audio clip first"),
        Action::new(
            "clip.fade-out-from-playhead",
            "Fade Out from Playhead",
            k,
            |c| fade_to_playhead(c, false),
        )
        .needs(audio_under_playhead, "Put the playhead over a selected audio clip first"),
        Action::new("clip.set-fade-in-selected", "Set Fade In…", k, |c| {
            let Some(beats) = c.number() else {
                return Outcome::refused("no length given");
            };
            let len = MusicalTime::from_beats(beats.max(0.0));
            audio_mix(c, |m| m.fade_in = len)
        })
        .needs(has_audio, "Select an audio clip first")
        .asking(ActionParam::Number {
            prompt: "Fade in (beats)",
            default: Some(|c| first_audio(c).map_or(0.0, |m| m.fade_in.beats())),
        }),
        Action::new("clip.set-fade-out-selected", "Set Fade Out…", k, |c| {
            let Some(beats) = c.number() else {
                return Outcome::refused("no length given");
            };
            let len = MusicalTime::from_beats(beats.max(0.0));
            audio_mix(c, |m| m.fade_out = len)
        })
        .needs(has_audio, "Select an audio clip first")
        .asking(ActionParam::Number {
            prompt: "Fade out (beats)",
            default: Some(|c| first_audio(c).map_or(0.0, |m| m.fade_out.beats())),
        }),
        Action::new(
            "clip.crossfade-selected",
            "Crossfade Clips",
            k,
            crossfade::cross,
        )
        .when(crossfade::can)
        .or_say(|_| Some("Select two audio clips that meet or overlap on one track")),
        Action::new("clip.normalise-selected", "Normalise Clips…", k, |c| {
            let Some(to) = c.number() else {
                return Outcome::refused("no level given");
            };
            let to = applause_session::ClipLevel::Peak((to as f32).clamp(-60.0, 0.0));
            Outcome::request(Request::LevelClips {
                clips: audio(c),
                to,
            })
        })
        .needs(has_audio, "Select an audio clip first")
        .asking(ActionParam::Number {
            prompt: "Highest peak (dB)",
            default: Some(|_| -1.0),
        }),
        Action::new("clip.even-out-selected", "Even Out Loudness", k, |c| {
            let to = applause_session::ClipLevel::Alike;
            Outcome::request(Request::LevelClips {
                clips: audio(c),
                to,
            })
        })
        .needs(|c| audio(c).len() > 1, "Select several audio clips: for one, use Volume Line > Even Out Inside Clips"),
        Action::new("clip.shorten-pauses", "Shorten Pauses…", k, |c| {
            let Some(longest) = c.number() else {
                return Outcome::refused("no length given");
            };
            let longest = longest.clamp(0.05, 60.0);
            Outcome::request(Request::ShortenPauses { clips: audio(c), longest })
        })
        .needs(has_audio, "Select the voices first")
        .asking(ActionParam::Number {
            prompt: "The longest pause to leave, in seconds (the other tracks stay)",
            default: Some(|_| 0.8),
        }),
        Action::new("clip.ride-levels", "Even Out Inside Clips…", k, |c| {
            let Some(much) = c.number() else {
                return Outcome::refused("no amount given");
            };
            let much = (much as f32 / 100.0).clamp(0.0, 1.0);
            Outcome::request(Request::RideClips { clips: audio(c), much })
        })
        .needs(has_audio, "Select an audio clip first")
        .asking(ActionParam::Number {
            prompt: "How much of the way to all of it as loud (%)",
            default: Some(|_| 70.0),
        }),
        Action::new("clip.clear-levels", "Clear Volume Lines", k, |c| {
            let cmds = lined(c).into_iter().map(|(track, clip)| {
                let levels = applause_model::levels::Levels::default();
                ClipCommand::SetAudioLevels { track, clip, levels }.into()
            });
            Outcome::commands(cmds.collect())
        })
        .when(|c| !lined(c).is_empty())
        .or_say(|_| Some("No selected clip has a volume line")),
        Action::new("clip.cut-silence-selected", "Cut Out Silence…", k, |c| {
            let Some(below) = c.number() else {
                return Outcome::refused("no level given");
            };
            let below = (below as f32).clamp(-90.0, -6.0);
            Outcome::request(Request::CutSilence {
                clips: audio(c),
                below,
            })
        })
        .needs(has_audio, "Select an audio clip first")
        .asking(ActionParam::Number {
            prompt: "Silence is under (dB)",
            default: Some(|_| -45.0),
        }),
        Action::new("clip.melody-to-notes", "Write the Melody as Notes", k, |c| {
            Outcome::request(Request::WriteNotes { clips: audio(c), drums: false })
        })
        .needs(has_audio, "Select an audio clip first"),
        Action::new("clip.drums-to-notes", "Write the Drums as Notes", k, |c| {
            Outcome::request(Request::WriteNotes { clips: audio(c), drums: true })
        })
        .needs(has_audio, "Select an audio clip first"),
        // **compound** — a warp is two independent numbers, and setting one
        // without the other is what makes a clip drift out of time.
        Action::new("clip.set-warp-selected", "Set Length and Pitch…", k, stretch::set)
            .needs(has_audio, "Select an audio clip first")
            .asking(ActionParam::Text {
                prompt: "How many times as long as recorded, semitones higher",
                default: Some(|c| {
                    first_audio(c).map_or_else(
                        || "1, 0".into(),
                        |m| {
                            format!(
                                "{}, {}",
                                crate::action::tidy(m.stretch),
                                crate::action::tidy(m.pitch)
                            )
                        },
                    )
                }),
            }),
        Action::new("clip.toggle-reverse-selected", "Reverse Clips", k, |c| {
            let reversed = !first_audio(c).is_some_and(|m| m.reversed);
            each_audio(c, |track, clip| {
                ClipCommand::SetAudioReverse {
                    track,
                    clip,
                    reversed,
                }
                .into()
            })
        })
        .needs(has_audio, "Select an audio clip first")
        .switch(|c| first_audio(c).is_some_and(|m| m.reversed)),
        Action::new(
            "clip.set-stretch-algo-selected",
            "Set Stretch Algorithm…",
            k,
            |c| {
                let Some(algo) = c.text().and_then(algo_named) else {
                    return Outcome::refused("algorithm: resample, spectral, voice or wsola");
                };
                stretch::set_way(c, algo)
            },
        )
        .needs(has_audio, "Select an audio clip first")
        .asking(ActionParam::Text {
            prompt: "Stretch algorithm (resample / spectral / voice / wsola)",
            default: Some(|_| "resample".into()),
        }),
        // The one choice most people want: whether a clip that is made longer is also
        // lower, as a tape is. Which way it is kept is for the action above.
        Action::new(
            "clip.toggle-keep-pitch",
            "Keep the Pitch When Stretched",
            k,
            |c| {
                stretch::set_way(c, match stretch::keeps_pitch(c) {
                    true => StretchAlgo::Resample,
                    false => StretchAlgo::Spectral,
                })
            },
        )
        .needs(has_audio, "Select an audio clip first")
        .switch(stretch::keeps_pitch),
        Action::new("clip.set-offset-selected", "Set Audio Offset…", k, |c| {
            let Some(n) = c.number() else {
                return Outcome::refused("no offset given");
            };
            let offset_samples = n as i64;
            each_audio(c, |track, clip| {
                ClipCommand::SetAudioOffset {
                    track,
                    clip,
                    offset_samples,
                }
                .into()
            })
        })
        .needs(has_audio, "Select an audio clip first")
        .asking(ActionParam::Number {
            prompt: "Offset into the file (samples)",
            default: Some(|c| first_audio(c).map_or(0.0, |m| m.offset as f64)),
        }),
        Action::new("clip.import-wav", "Import Audio Files…", k, |c| {
            let lines = c.text().unwrap_or_default().lines().map(str::trim);
            let paths: Vec<std::path::PathBuf> = lines.filter(|l| !l.is_empty()).map(Into::into).collect();
            let at = c.edit.snap.floor(c.playhead());
            // A request, not a command: the clip's length is the file's, and
            // only something that can open the file knows it.
            let fit = Default::default();
            let onto = c.track().filter(|t| clips::takes_sound(c.doc, *t, at));
            match (&paths[..], onto) {
                ([], _) => Outcome::refused("no file given"),
                ([path], Some(track)) => {
                    Outcome::request(Request::ImportAudio { track, path: path.clone(), at, fit })
                }
                // Each on a track of its own, all beginning here: the parts of one song.
                _ => Outcome::request(Request::ImportFiles { track: None, paths, at, fit }),
            }
        })
        .asking(ActionParam::Path {
            prompt: "Audio files (WAV, MP3, FLAC…)",
            default: None,
            picking: Picking::open("Import", &ENDINGS).many(),
        }),
    ]);
}

/// Move the selected clips by `delta`, and the stretch of time selected with
/// them, if there is one.
fn moved(c: &Ctx, delta: MusicalTime) -> Outcome {
    let sel = clips(c);
    let cmds = clips::move_by(&sel, delta);
    if cmds.is_empty() || c.edit.selection.span().is_none() {
        return Outcome::commands(cmds);
    }
    let mut selection = c.edit.selection.clone();
    selection.carry_span(clips::travel(&sel, delta));
    Outcome::selecting(cmds, selection)
}

// ---------------------------------------------------------------------------

/// The selected recordings that have a volume line.
fn lined(c: &Ctx) -> Vec<(TrackId, applause_model::ids::ClipId)> {
    let has = |(track, clip): &(TrackId, applause_model::ids::ClipId)| {
        let mut clips = c.doc.track(*track).into_iter().flat_map(|t| &t.audio_clips);
        clips.any(|c| c.id == *clip && !c.levels.is_empty())
    };
    audio(c).into_iter().filter(has).collect()
}

pub(super) fn has_audio(c: &Ctx) -> bool {
    clips(c)
        .iter()
        .any(|r| matches!(r.kind, clips::Kind::Audio(_)))
}

/// The audio clips that are selected.
fn audio(c: &Ctx) -> Vec<(applause_model::ids::TrackId, applause_model::ids::ClipId)> {
    let all = clips(c).into_iter();
    all.filter(|r| matches!(r.kind, clips::Kind::Audio(_)))
        .map(|r| (r.track, r.id))
        .collect()
}

fn is_midi_track(c: &Ctx) -> bool {
    c.track()
        .and_then(|id| c.doc.track(id))
        .is_some_and(|t| t.kind == TrackKind::Midi)
}

/// A new, empty MIDI clip one bar long at the playhead — the keyboard's way to
/// make a clip.
///
/// There is deliberately no audio counterpart. An audio clip needs a file, and
/// measuring one is [`Request::ImportAudio`] — a request, not a command.
fn add_midi(c: &mut Ctx) -> Outcome {
    let Some(track) = c.track() else {
        return Outcome::refused("no track selected");
    };
    // Floor rather than nearest: a clip created at the playhead starts at or
    // before it, never after — otherwise pressing play immediately after
    // creating one plays silence.
    let start = c.edit.snap.floor(c.playhead());
    let len = c.doc.tempo.ticks_per_bar(start);
    let clip = c.ids.clip();

    let mut sel = c.edit.selection.clone();
    sel.select_clip(track, clip);
    Outcome::selecting(
        vec![ClipCommand::AddMidi {
            track,
            clip,
            start,
            len,
        }
        .into()],
        sel,
    )
    .saying("Added a MIDI clip")
}

fn splittable(c: &Ctx) -> bool {
    let at = c.playhead();
    clips(c).iter().any(|r| r.start < at && at < r.end())
}

/// The audio settings of the first selected audio clip — what a prompt
/// prefills from.
struct Mix {
    gain_db: f32,
    fade_in: MusicalTime,
    fade_out: MusicalTime,
    stretch: f64,
    pitch: f64,
    reversed: bool,
    offset: i64,
}

fn first_audio(c: &Ctx) -> Option<Mix> {
    clips(c).into_iter().find_map(|r| match r.kind {
        clips::Kind::Audio(a) => Some(Mix {
            gain_db: a.gain_db,
            fade_in: a.fade_in,
            fade_out: a.fade_out,
            stretch: a.stretch,
            pitch: a.pitch_semitones,
            reversed: a.reversed,
            offset: a.offset_samples,
        }),
        _ => None,
    })
}

fn each_audio(
    c: &Ctx,
    f: impl Fn(TrackId, applause_model::ids::ClipId) -> applause_model::document::Command,
) -> Outcome {
    Outcome::commands(
        clips(c)
            .iter()
            .filter(|r| matches!(r.kind, clips::Kind::Audio(_)))
            .map(|r| f(r.track, r.id))
            .collect(),
    )
}

/// `SetAudioMix` carries gain **and** both fades at once, so changing one means
/// re-sending the other two. Each clip keeps its own — a shared fade would make
/// "set the gain" quietly flatten every fade in the selection.
fn audio_under_playhead(c: &Ctx) -> bool {
    let at = c.playhead();
    clips(c)
        .iter()
        .any(|r| matches!(r.kind, clips::Kind::Audio(_)) && r.start < at && at < r.end())
}

/// Each selected audio clip the playhead is inside fades in from its start to
/// the playhead, or out from the playhead to its end. The other fade gives way
/// if the two would overlap.
fn fade_to_playhead(c: &mut Ctx, fade_in: bool) -> Outcome {
    let at = c.playhead();
    let mut cmds = Vec::new();
    for r in clips(c) {
        let clips::Kind::Audio(a) = &r.kind else {
            continue;
        };
        if !(r.start < at && at < r.end()) {
            continue;
        }
        let (into, left) = (at - r.start, r.end() - at);
        let (fade_in, fade_out) = match fade_in {
            true => (into, a.fade_out.min(left)),
            false => (a.fade_in.min(into), left),
        };
        cmds.push(
            ClipCommand::SetAudioMix {
                track: r.track,
                clip: r.id,
                gain_db: a.gain_db,
                fade_in,
                fade_out,
            }
            .into(),
        );
    }
    match cmds.is_empty() {
        true => Outcome::refused("the playhead is not inside a selected audio clip"),
        false => Outcome::commands(cmds),
    }
}

fn audio_mix(c: &Ctx, change: impl Fn(&mut Mix)) -> Outcome {
    let mut cmds = Vec::new();
    for r in clips(c) {
        let clips::Kind::Audio(a) = &r.kind else {
            continue;
        };
        let mut m = Mix {
            gain_db: a.gain_db,
            fade_in: a.fade_in,
            fade_out: a.fade_out,
            stretch: a.stretch,
            pitch: a.pitch_semitones,
            reversed: a.reversed,
            offset: a.offset_samples,
        };
        change(&mut m);
        cmds.push(
            ClipCommand::SetAudioMix {
                track: r.track,
                clip: r.id,
                gain_db: m.gain_db,
                fade_in: m.fade_in,
                fade_out: m.fade_out,
            }
            .into(),
        );
    }
    Outcome::commands(cmds)
}

fn split(c: &mut Ctx) -> Outcome {
    let at = c.playhead();
    let targets: Vec<_> = clips(c)
        .into_iter()
        .filter(|r| r.start < at && at < r.end())
        .collect();
    if targets.is_empty() {
        return Outcome::refused("the playhead is not inside a selected clip");
    }
    let mut cmds = Vec::new();
    let mut selection = c.edit.selection.clone();
    for r in targets {
        let new_id = c.ids.clip();
        let rate = c.sample_rate;
        let tempo = &c.doc.tempo;
        let samples = |t| tempo.ticks_to_samples(t, rate);
        let batch = crate::ops::takes::split(c.doc, r.id, at, new_id, c.ids, samples);
        if batch.is_empty() {
            continue;
        }
        cmds.extend(batch);
        // Both halves stay selected: the next verb after a split is usually
        // aimed at one of them, and having neither is the worst answer.
        selection.add_clip(r.track, new_id);
    }
    match cmds.is_empty() {
        true => Outcome::refused("that clip cannot be split here"),
        false => Outcome::selecting(cmds, selection),
    }
}

/// Cut each selected clip the playhead is inside at the playhead, and throw
/// away the part before it (`start`) or after it. The clip that is left is the
/// one that was there, with its other takes.
fn trim(c: &mut Ctx, start: bool) -> Outcome {
    let at = c.playhead();
    let targets: Vec<_> = clips(c)
        .into_iter()
        .filter(|r| r.start < at && at < r.end())
        .collect();
    let mut cmds = Vec::new();
    let mut selection = c.edit.selection.clone();
    for r in targets {
        let rate = c.sample_rate;
        let tempo = &c.doc.tempo;
        // The same as its left side dragged, so it stays the clip it was: the
        // half a split leaves on the right is a new one, and the other takes
        // of the old one would go with the half thrown away.
        if start {
            let by = at - r.start;
            let least = MusicalTime(1);
            cmds.extend(clips::drag_side(std::slice::from_ref(&r), true, by, least, tempo, rate));
            continue;
        }
        let new_id = c.ids.clip();
        let batch = clips::split(c.doc, r.id, at, new_id, |t| tempo.ticks_to_samples(t, rate));
        if batch.is_empty() {
            continue;
        }
        cmds.extend(batch);
        // A split leaves the original id on the left half.
        cmds.push(
            ClipCommand::Remove {
                track: r.track,
                clip: new_id,
            }
            .into(),
        );
        selection.add_clip(r.track, r.id);
    }
    match cmds.is_empty() {
        true => Outcome::refused("the playhead is not inside a selected clip"),
        false => Outcome::selecting(cmds, selection),
    }
}

/// Some selected clip has its notes in common with another.
fn is_linked(c: &Ctx) -> bool {
    clips(c).iter().any(|r| !c.doc.linked(r.id).is_empty())
}

/// A batch that made clips, with those held after it.
/// From where the selected clips end to the next clip on one of their tracks, or else to
/// where the song ends.
fn room_after(c: &Ctx, sel: &[clips::Ref]) -> MusicalTime {
    let Some(end) = sel.iter().map(clips::Ref::end).max() else {
        return MusicalTime::ZERO;
    };
    let on = c.doc.tracks.iter().filter(|t| sel.iter().any(|r| r.track == t.id));
    let starts = on.flat_map(|t| {
        let notes = t.clips.iter().map(|c| c.start);
        notes.chain(t.audio_clips.iter().map(|c| c.start))
    });
    let next = starts.filter(|at| *at >= end).min();
    next.unwrap_or_else(|| super::song_end(c.doc)) - end
}

fn holding(cmds: Vec<applause_model::document::Command>, made: Vec<(applause_model::ids::TrackId, applause_model::ids::ClipId)>) -> Outcome {
    if cmds.is_empty() {
        return Outcome::refused("nothing to duplicate");
    }
    let mut held = Selection::new();
    made.into_iter().for_each(|(track, clip)| held.add_clip(track, clip));
    Outcome::selecting(cmds, held)
}

pub(crate) fn duplicate_selection(c: &mut Ctx) -> Outcome {
    let sel = clips(c);
    let offset = clips::span(&sel);
    let (cmds, created) = clips::duplicate(c.doc, &sel, offset, c.ids);
    if cmds.is_empty() {
        return Outcome::refused("nothing to duplicate");
    }
    // Select the copy, not the original — that is what makes pressing it twice
    // lay down three in a row rather than two on top of each other.
    let mut selection = Selection::new();
    for (r, id) in sel.iter().zip(&created) {
        selection.add_clip(r.track, *id);
    }
    Outcome::selecting(cmds, selection)
}

/// Glue the selected clips of each track into one.
///
/// The glued clip is what you end up holding — the originals are gone, so
/// leaving them selected would leave the cursor naming three clips that no
/// longer exist until the next prune.
fn merge(c: &mut Ctx) -> Outcome {
    let (tempo, rate) = (&c.doc.tempo, c.sample_rate);
    let runs = clips::runs(c.doc, &clips(c));
    let out = clips::merge(&runs, c.ids, |t| tempo.ticks_to_samples(t, rate));
    if out.created.is_empty() {
        return Outcome::refused("glue needs two or more clips on one track that are heard");
    }
    let mut selection = c.edit.selection.clone();
    for (track, id) in &out.created {
        selection.add_clip(*track, *id);
    }
    let takes = runs.iter().flatten().any(|r| match &r.kind {
        clips::Kind::Midi(m) => m.comp.is_some(),
        clips::Kind::Audio(a) => a.comp.is_some(),
    });
    let n: usize = runs.iter().map(Vec::len).sum();
    let made = match (out.created.len(), out.record.is_empty()) {
        (1, true) => "one".to_string(),
        (1, false) => "one new recording".to_string(),
        (many, _) => format!("{many}, one on each track"),
    };
    let gone = match takes {
        true => ". The takes behind them went with them",
        false => "",
    };
    let (record, with) = (out.record, out.commands);
    let done = match record.is_empty() {
        true => Outcome::selecting(with, selection),
        false => Outcome::selecting(Vec::new(), selection)
            .asking(Request::GlueAudio { record, with }),
    };
    done.saying(format!("Glued {n} clips into {made}{gone}"))
}

pub(crate) fn paste_clipboard(c: &mut Ctx) -> Outcome {
    let at = c.edit.snap.floor(c.playhead());
    paste_at(c, at)
}

/// `at` as "Paste at Bar…" takes it.
pub fn bar_number(tempo: &applause_time::TempoMap, at: MusicalTime) -> f64 {
    let bar = tempo.bar_beat_at(at).bar;
    let into = at - tempo.start_of_bar(bar);
    f64::from(bar) + into.0 as f64 / tempo.ticks_per_bar(at).0.max(1) as f64
}

/// "Paste at Bar…": the clipboard's clips with the first of them there. A bar
/// is counted as the clock does, from 1, and 2.5 is halfway through the second.
fn paste_at_bar(c: &mut Ctx) -> Outcome {
    let bar = c.number().unwrap_or(1.0);
    if !(1.0..=100_000.0).contains(&bar) {
        return Outcome::refused("bars are counted from 1");
    }
    let start = c.doc.tempo.start_of_bar(bar as u32);
    let into = c.doc.tempo.ticks_per_bar(start).0 as f64 * bar.fract();
    paste_at(c, start + MusicalTime(into.round() as i64))
}

fn paste_at(c: &mut Ctx, at: MusicalTime) -> Outcome {
    let Clipboard::Clips(cb) = c.edit.clipboard.clone() else {
        return Outcome::refused("the clipboard has no clips");
    };
    // Copied in another project: work out which tracks of this one they are
    // for, and make any that are missing in the same undo step.
    let Some(from) = c.from else {
        let cb = onto_selected(c, cb);
        return pasted(c, Vec::new(), &cb, at);
    };
    let chosen = super::tracks(c);
    let landed = crate::ops::foreign::land(c.doc, &cb, from, at, &chosen, c.ids, c.sample_rate);
    let left = landed.left_out;
    if landed.clips.is_empty() {
        return Outcome::refused("that automation moves a plugin of the project it came from");
    }
    let out = pasted(c, landed.commands, &landed.clips, at);
    match left {
        0 => out,
        n => out.saying(format!(
            "Left out {}, which move a plugin of the project they came from",
            many(n, "automation clip")
        )),
    }
}

/// The copied clips on the track that is selected now, and those under it if
/// they were copied from several.
///
/// As they are if a track they came from is among the selected ones, which is
/// what is so after a copy; if none is; or if one of them would land on a
/// track of another kind.
fn onto_selected(
    c: &Ctx,
    clips: Vec<crate::clipboard::CopiedClip>,
) -> Vec<crate::clipboard::CopiedClip> {
    let row = |id| c.doc.tracks.iter().position(|t| t.id == id);
    let chosen = super::tracks(c);
    let onto = chosen.iter().filter_map(|t| row(*t)).min();
    let first = clips.iter().filter_map(|k| row(k.track)).min();
    let (Some(onto), Some(first)) = (onto, first) else {
        return clips;
    };
    if clips.iter().any(|k| chosen.contains(&k.track)) {
        return clips;
    }
    let landing = |k: &crate::clipboard::CopiedClip| {
        let from = row(k.track)?;
        let to = c.doc.tracks.get(from - first + onto)?;
        (to.kind == c.doc.tracks[from].kind).then_some(to.id)
    };
    match clips.iter().map(landing).collect::<Option<Vec<_>>>() {
        Some(to) => (clips.into_iter().zip(to))
            .map(|(k, track)| crate::clipboard::CopiedClip { track, ..k })
            .collect(),
        None => clips,
    }
}

/// How many of the clips that are heard have one of `clips`, put at `at`, lie
/// over them.
fn under(
    doc: &applause_model::document::Document,
    clips: &[crate::clipboard::CopiedClip],
    at: MusicalTime,
) -> usize {
    let covered = |track, from: MusicalTime, len: MusicalTime| {
        let over = |k: &&crate::clipboard::CopiedClip| k.track == track && !k.muted;
        (clips.iter().filter(over)).any(|k| from < at + k.at + k.len && at + k.at < from + len)
    };
    doc.tracks
        .iter()
        .map(|t| {
            let midi = t.clips.iter().filter(|c| !c.muted && covered(t.id, c.start, c.len));
            let audio = t.audio_clips.iter().filter(|c| !c.muted && covered(t.id, c.start, c.len));
            midi.count() + audio.count()
        })
        .sum()
}

/// `clips` at `at` after `first`, with the copies selected.
fn pasted(
    c: &mut Ctx,
    first: Vec<applause_model::Command>,
    clips: &[crate::clipboard::CopiedClip],
    at: MusicalTime,
) -> Outcome {
    let (cmds, created) = clips::paste(c.doc, clips, at, c.ids);
    let mut selection = Selection::new();
    for (clip, id) in clips.iter().zip(&created) {
        selection.add_clip(clip.track, *id);
    }
    // What was there is still there, and is not heard where these lie over it.
    let over = under(c.doc, clips, at);
    let n = created.len();
    let out = Outcome::selecting(first.into_iter().chain(cmds).collect(), selection);
    match over {
        0 => out,
        over => out.saying(format!(
            "Pasted {} over {over} already there: only the top one is heard",
            many(n, "clip")
        )),
    }
}
