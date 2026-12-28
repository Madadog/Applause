//! **Putting a part in the song**, and writing it again.
//!
//! What arrives is an ordinary MIDI clip for each player, on a track that can
//! play it: the one it was dropped on, one that already has such a part, or a
//! new one with an instrument that suits. Drums go through the track's own drum
//! map. The clip knows its recipe ([`applause_model::recipe`]), so the same
//! notes can be made again with a knob turned, or over other chords.
//!
//! # Trying one after another
//!
//! Somebody choosing a beat puts one in, and then another at the same place. A
//! part that nobody has touched since it was written gives way to the next one;
//! anything that has been worked on stays, and the new part lies beside it.

use std::collections::HashSet;

use applause_model::clip::{Clip, ClipCommand};
use applause_model::document::{Command, Document};
use applause_model::drums::DrumMap;
use applause_model::ids::{ClipId, IdAlloc, TrackId};
use applause_model::note::{Note, NoteCommand};
use applause_model::recipe::Made;
use applause_model::track::{Track, TrackCommand, TrackKind};
use applause_music::drums::map;
use applause_time::MusicalTime;

use super::sound::{voice, Sounds, Voice};
use super::{recipe::total, Chair, Form, Ground, PatternNote, Recipe};

/// Where a part was put.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Onto {
    /// This track, which has been pointed at.
    Track(TrackId),
    /// Tracks of its own.
    New,
    /// This one if it can play the part, or whichever has one like it, or a new
    /// one.
    Best(Option<TrackId>),
}

/// What [`place`] came to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Placed {
    pub commands: Vec<Command>,
    pub clips: Vec<(TrackId, ClipId)>,
}

/// Whether a track plays drums, as far as anybody can tell.
pub fn is_drums(t: &Track) -> bool {
    crate::drums::map_of(t).is_some()
}

/// Whether `t` can take `chair`'s part. A track with no instrument and no notes
/// can be anything.
pub fn takes(t: &Track, chair: Chair) -> bool {
    let blank = t.instrument.is_none() && t.clips.iter().all(|c| c.notes.is_empty());
    t.kind == TrackKind::Midi && (blank || is_drums(t) == (chair == Chair::Drums))
}

/// Whether `t` can take any of `recipe`.
pub fn takes_any(t: &Track, recipe: &Recipe) -> bool {
    recipe.chairs().into_iter().any(|c| takes(t, c))
}

fn chair_of(made: &Made) -> Option<Chair> {
    match made.recipe.chairs()[..] {
        [one] => Some(one),
        _ => None,
    }
}

fn has_part(t: &Track, chair: Chair) -> bool {
    (t.clips.iter())
        .filter_map(|c| c.made.as_ref())
        .any(|m| chair_of(m) == Some(chair))
}

/// What in `at..at + len` would give way to a new part for `chair`.
fn gives_way(c: &Clip, chair: Chair, at: MusicalTime, len: MusicalTime) -> bool {
    let inside = c.start == at || (c.start >= at && c.start + c.len <= at + len);
    inside
        && c.comp.is_none()
        && (c.made.as_ref()).is_some_and(|m| chair_of(m) == Some(chair) && m.is_as_written(c))
}

fn is_free(t: &Track, chair: Chair, at: MusicalTime, len: MusicalTime) -> bool {
    (t.clips.iter())
        .filter(|c| c.start < at + len && c.start + c.len > at)
        .all(|c| gives_way(c, chair, at, len))
}

/// Who plays what: the track for each chair, or `None` for a new one.
fn seats(
    doc: &Document,
    recipe: &Recipe,
    onto: Onto,
    at: MusicalTime,
    len: MusicalTime,
) -> Vec<(Chair, Option<TrackId>)> {
    let chairs = recipe.chairs();
    let alone = chairs.len() == 1;
    let pointed = match onto {
        Onto::Track(t) | Onto::Best(Some(t)) => doc.track(t),
        _ => None,
    };
    // Of a section, the track gets what it looks like it is for.
    let theirs = pointed.and_then(|t| {
        let can = |c: &&Chair| takes(t, **c);
        let like = |c: &&Chair| has_part(t, **c);
        let called = |c: &&Chair| match t.name.to_lowercase().contains("bass") {
            true => **c == Chair::Bass,
            false => **c != Chair::Bass,
        };
        let mut fit = chairs.iter().filter(can);
        (fit.clone().find(like))
            .or_else(|| fit.clone().find(called))
            .or_else(|| fit.next())
            .copied()
    });
    let mut taken: HashSet<TrackId> = HashSet::new();
    let mut out = Vec::new();
    for &chair in &chairs {
        let mine = pointed.filter(|t| {
            let asked = matches!(onto, Onto::Track(_)) || is_free(t, chair, at, len);
            theirs == Some(chair) && asked
        });
        let mine = mine.or_else(|| {
            if matches!(onto, Onto::New) || (alone && matches!(onto, Onto::Track(_))) {
                return None;
            }
            doc.tracks.iter().find(|t| {
                !taken.contains(&t.id)
                    && has_part(t, chair)
                    && takes(t, chair)
                    && is_free(t, chair, at, len)
            })
        });
        taken.extend(mine.map(|t| t.id));
        out.push((chair, mine.map(|t| t.id)));
    }
    out
}

/// What an entry that is on `t` brought for an instrument.
fn brought<'a>(t: &'a Track, chair: Chair, sounds: &'a Sounds) -> impl Iterator<Item = Voice> + 'a {
    let made = t.clips.iter().filter_map(|c| c.made.as_ref());
    let recipes = made.filter(move |m| chair_of(m) == Some(chair));
    recipes.map(move |m| voice(&m.recipe, chair, sounds))
}

/// Whether a part that is put on `t` brings its instrument along: onto a track
/// with none, and onto one where everything there is gives way to it, if the
/// instrument is as the part before brought it. Somebody trying one after
/// another hears each on what it was heard on in the browser.
fn wants(t: &Track, chair: Chair, (at, len): (MusicalTime, MusicalTime), sounds: &Sounds) -> bool {
    if t.instrument.is_none() {
        return !is_drums(t);
    }
    let all = !t.clips.is_empty() && t.clips.iter().all(|c| gives_way(c, chair, at, len));
    all && brought(t, chair, sounds).any(|v| v.is_on(t))
}

/// Whether nobody has moved `t`'s fader or its pan.
fn at_rest(t: &Track) -> bool {
    (t.gain_db, t.pan) == (0.0, 0.0)
}

/// Whether `t`'s fader and pan are where the part before this one put them.
fn mixed_as_brought(t: &Track, chair: Chair, sounds: &Sounds) -> bool {
    brought(t, chair, sounds).any(|v| v.is_mixed_on(t))
}

/// The commands that put `recipe` in the song with its first bar at `at`, for
/// `len`: what its players play there, each on a track of their own. An error
/// is a sentence for the user.
pub fn place(
    doc: &Document,
    ground: &Ground,
    recipe: &Recipe,
    (at, len): (MusicalTime, MusicalTime),
    onto: Onto,
    sounds: &Sounds,
    ids: &mut IdAlloc,
) -> Result<Placed, String> {
    if let Onto::Track(t) = onto {
        let t = doc.track(t).ok_or("that track is gone")?;
        if !takes_any(t, recipe) {
            return Err(match (t.kind, recipe.chairs().first()) {
                (TrackKind::Midi, Some(Chair::Drums)) => format!("{} is not a drum track", t.name),
                (TrackKind::Midi, _) => format!("{} is a drum track", t.name),
                _ => format!("{} does not play notes", t.name),
            });
        }
    }
    let mut written = ground.write(recipe, at, at, at + len);
    let mut out = Placed::default();
    let mut names: HashSet<String> = doc.tracks.iter().map(|t| t.name.clone()).collect();
    for (chair, seat) in seats(doc, recipe, onto, at, len) {
        let i = written.iter().position(|(c, _)| *c == chair);
        let notes = i.map_or(vec![], |i| std::mem::take(&mut written[i].1));
        let sound = voice(recipe, chair, sounds);
        let there = seat.and_then(|id| doc.track(id));
        let track = seat.unwrap_or_else(|| ids.track());
        if there.is_none() {
            let name = unused(&mut names, sound.name);
            let kind = TrackKind::Midi;
            out.commands.push(
                TrackCommand::Add {
                    id: track,
                    kind,
                    name,
                }
                .into(),
            );
        }
        let brings = there.is_none_or(|t| wants(t, chair, (at, len), sounds));
        if brings {
            out.commands.extend(sound.put(track, ids.processor()));
            if there.is_none_or(|t| at_rest(t) || mixed_as_brought(t, chair, sounds)) {
                out.commands.extend(sound.mix(track));
            }
        }
        for c in there.iter().flat_map(|t| &t.clips) {
            if gives_way(c, chair, at, len) {
                out.commands
                    .push(ClipCommand::Remove { track, clip: c.id }.into());
            }
        }
        let clip = ids.clip();
        let mut own = recipe.clone();
        if recipe.players().len() > 1 {
            own.chair = Some(chair);
        }
        out.commands.push(
            ClipCommand::AddMidi {
                track,
                clip,
                start: at,
                len,
            }
            .into(),
        );
        let name = Some(title(recipe));
        out.commands
            .push(ClipCommand::SetName { track, clip, name }.into());
        let notes = landed(&notes, at, there.filter(|_| !brings), ids);
        out.commands.extend(fill(track, clip, &notes));
        let made = Some(Box::new(Made::new(own, MusicalTime::ZERO, &notes)));
        out.commands
            .push(ClipCommand::SetRecipe { track, clip, made }.into());
        out.clips.push((track, clip));
    }
    if out.clips.is_empty() {
        return Err("that is not in the library any more".into());
    }
    Ok(out)
}

/// Notes of the timeline as notes of a clip that starts at `start`, on the
/// drums `track` has. Two drums that are one on this kit are struck once.
fn landed(
    notes: &[PatternNote],
    start: MusicalTime,
    track: Option<&Track>,
    ids: &mut IdAlloc,
) -> Vec<Note> {
    let map = track.and_then(crate::drums::map_of);
    let to: Option<&DrumMap> = map.as_ref().map(|m| m.get());
    let mut out: Vec<Note> = Vec::with_capacity(notes.len());
    for n in notes {
        let pitch = to.map_or(n.pitch, |to| map::general().translate(n.pitch, to).note());
        let at = n.at - start;
        let mut here = out.iter_mut().rev().take_while(|o| o.start == at);
        match here.find(|o| o.pitch == pitch).filter(|_| to.is_some()) {
            Some(same) => same.velocity = same.velocity.max(n.velocity),
            None => out.push(Note::plain(ids.note(), pitch, at, n.len, n.velocity)),
        }
    }
    out
}

fn fill(track: TrackId, clip: ClipId, notes: &[Note]) -> Vec<Command> {
    (notes.iter())
        .map(|n| {
            NoteCommand::Add {
                track,
                clip,
                note: n.id,
                pitch: n.pitch,
                start: n.start,
                len: n.len,
                velocity: n.velocity,
            }
            .into()
        })
        .collect()
}

fn unused(names: &mut HashSet<String>, name: &str) -> String {
    let mut n = 1;
    let mut own = name.to_string();
    while !names.insert(own.clone()) {
        n += 1;
        own = format!("{name} {n}");
    }
    own
}

/// What a clip of it is called.
pub fn title(recipe: &Recipe) -> String {
    let Form::Only(kind, nth) = &recipe.form else {
        return recipe.name().to_string();
    };
    let several = (recipe.parts().iter())
        .find(|(k, _)| k == kind)
        .is_some_and(|(_, names)| names.len() > 1);
    match several {
        true => format!("{}, {} {}", recipe.name(), kind.name(), nth + 1),
        false => format!("{}, {}", recipe.name(), kind.name()),
    }
}

/// The clips that were made with this one, itself included: the other players
/// of its section, over the same bars.
pub fn made_with(doc: &Document, track: TrackId, clip: ClipId) -> Vec<(TrackId, ClipId)> {
    let Some(one) = find(doc, track, clip) else {
        return vec![];
    };
    let Some(made) = one.made.as_ref().filter(|m| m.recipe.chair.is_some()) else {
        return vec![(track, clip)];
    };
    let mut out = vec![(track, clip)];
    for t in doc.tracks.iter().filter(|t| t.id != track) {
        let same = t.clips.iter().find(|c| {
            (c.start, c.len) == (one.start, one.len)
                && c.made.as_ref().is_some_and(|m| {
                    m.from == made.from
                        && m.recipe.chair != made.recipe.chair
                        && m.recipe.same_take(&made.recipe)
                })
        });
        out.extend(same.map(|c| (t.id, c.id)));
    }
    out
}

pub fn find(doc: &Document, track: TrackId, clip: ClipId) -> Option<&Clip> {
    let t = doc.track(track)?;
    t.clips.iter().find(|c| c.id == clip)
}

/// Write some clips again, from `recipe`: each the part of the player it was.
/// Whatever is in them goes. A clip that was once round the recipe is once
/// round the new one; any other stays as long as it is.
pub fn rewrite(
    doc: &Document,
    ground: &Ground,
    clips: &[(TrackId, ClipId)],
    recipe: &Recipe,
    ids: &mut IdAlloc,
) -> Vec<Command> {
    let mut cmds: Vec<Command> = Vec::new();
    for &(track, clip) in clips {
        let Some((t, c)) = doc.track(track).zip(find(doc, track, clip)) else {
            continue;
        };
        let Some(made) = &c.made else { continue };
        let mut own = recipe.clone();
        own.chair = made.recipe.chair;
        let origin = c.start - made.from;
        let round = |r: &Recipe| ground.bars(origin, total(&ground.lap(r, origin)));
        let whole = made.from == MusicalTime::ZERO && round(&made.recipe) == c.len;
        let len = if whole { round(&own) } else { c.len };
        let written = ground.write(&own, origin, c.start, c.start + len);
        let Some((_, notes)) = written.into_iter().next() else {
            continue;
        };
        let notes = landed(&notes, c.start, Some(t), ids);
        let next = Made::new(own, made.from, &notes);
        if next == **made && next.is_as_written(c) && len == c.len {
            continue;
        }
        if len != c.len {
            cmds.push(ClipCommand::Resize { track, clip, len }.into());
        }
        if !next.is_as_written(c) {
            cmds.extend(c.notes.iter().map(|n| {
                let note = n.id;
                Command::from(NoteCommand::Remove { track, clip, note })
            }));
            cmds.extend(fill(track, clip, &notes));
        }
        if c.name.as_ref() == Some(&title(&made.recipe)) && title(recipe) != title(&made.recipe) {
            let name = Some(title(recipe));
            cmds.push(ClipCommand::SetName { track, clip, name }.into());
        }
        let made = Some(Box::new(next));
        cmds.push(ClipCommand::SetRecipe { track, clip, made }.into());
    }
    cmds
}
