//! **Drum kit ops** — a kit taken apart into tracks and put together again, and
//! hits that go from one lane to another whichever tracks the lanes are on.
//!
//! # Taking a kit apart without changing the mix
//!
//! [`split`] makes the track the kit was on into the bus its drums now feed. It
//! keeps its identity, so its fader, effects, sends, VCA, and whatever is
//! keyed from it or automates it are all still right, and each drum arrives at
//! them as it did. The new tracks are at 0 dB in the centre. A centred strip is
//! below unity under most pan laws, and the bus's input trim makes that up.
//!
//! Each drum has an instrument of its own, so whatever the instrument does to
//! the whole kit at once (a room, a compressor, one drum choking another) it
//! now does to each alone. Drums that choke each other are therefore kept on
//! one track: see [`Split::Each`].

use std::collections::HashMap;

use applause_model::automation::{AutomationCommand, AutomationLane, AutomationTarget};
use applause_model::clip::{Clip, ClipCommand};
use applause_model::document::{Command, Document};
use applause_model::drums::{Drums, MapRef};
use applause_model::ids::{ClipId, CompId, IdAlloc, KitId, NoteId, ProcessorId, TrackId};
use applause_model::note::{Note, NoteCommand};
use applause_model::plugin::{PluginCommand, PluginInstance, PluginSlot};
use applause_model::routing::{PanLaw, Route};
use applause_model::track::{Track, TrackCommand, TrackKind};
use applause_music::drums::{guess, DrumMap, Family, Lane as MapLane, Piece};
use applause_time::MusicalTime;

use super::notes::Group;
use super::plugins;
use crate::drums::{declared, hits, Kit, Lane};

// ---------------------------------------------------------------------------
// Maps
// ---------------------------------------------------------------------------

/// Say that `tracks` are drums on `map`, each keeping its kit if it has one.
pub fn set_map(
    doc: &Document,
    ids: &mut IdAlloc,
    tracks: &[TrackId],
    map: &MapRef,
) -> Vec<Command> {
    each(doc, tracks, |t| {
        let mut d = declared(t, || ids.kit());
        // Its lanes were notes of the old map. A track that was a few lanes of
        // a kit is still those drums, whatever their numbers are now.
        d.lanes = d.lanes.map(|own| carried(&own, d.map.get(), map.get()));
        d.map = map.clone();
        d.piano = false;
        d
    })
}

/// Play the same drums on a kit with another map: every note goes to the number
/// `map` has for what it was, or for the nearest thing, and the map changes
/// with them. Also says how many notes had nowhere to go and were left.
pub fn retarget(
    doc: &Document,
    ids: &mut IdAlloc,
    tracks: &[TrackId],
    map: &MapRef,
) -> (Vec<Command>, usize) {
    let mut cmds = set_map(doc, ids, tracks, map);
    let mut left = 0;
    for t in tracks.iter().filter_map(|id| doc.track(*id)) {
        let from = declared(t, || KitId(0)).map;
        for c in &t.clips {
            let notes = c.notes.iter();
            let (moved, lost) = renumber(t.id, c.id, notes, from.get(), map.get());
            cmds.extend(moved);
            left += lost;
        }
    }
    (cmds, left)
}

/// The same for some notes of a clip, the map staying what it is.
pub fn renumber<'a>(
    track: TrackId,
    clip: ClipId,
    notes: impl Iterator<Item = &'a Note>,
    from: &DrumMap,
    to: &DrumMap,
) -> (Vec<Command>, usize) {
    use applause_music::drums::Landing;
    let table: Vec<Landing> = (0..128).map(|n| from.translate(n, to)).collect();
    let mut cmds = Vec::new();
    let mut left = 0;
    for n in notes {
        let landing = table[n.pitch as usize & 127];
        left += matches!(landing, Landing::Kept(_)) as usize;
        if landing.note() != n.pitch {
            cmds.push(
                NoteCommand::Move {
                    track,
                    clip,
                    note: n.id,
                    pitch: landing.note(),
                    start: n.start,
                }
                .into(),
            );
        }
    }
    (cmds, left)
}

fn carried(own: &[u8], from: &DrumMap, to: &DrumMap) -> Vec<u8> {
    let mut out: Vec<u8> = own.iter().map(|n| from.translate(*n, to).note()).collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// Change the map of `track`, and of every other track of its kit that uses the
/// same one. A built-in map becomes the song's own.
pub fn edit_map(
    doc: &Document,
    ids: &mut IdAlloc,
    track: TrackId,
    change: impl FnOnce(&mut DrumMap) -> Result<(), String>,
) -> Result<Vec<Command>, String> {
    let t = doc.track(track).ok_or("that track is gone")?;
    let mine = declared(t, || ids.kit());
    let mut map = mine.map.edited();
    change(&mut map)?;
    let map = MapRef::own(map);
    let with = |d: &Drums| {
        Box::new(Drums {
            map: map.clone(),
            ..d.clone()
        })
    };
    let mut cmds = vec![set(track, Some(with(&mine)))];
    for o in doc.tracks.iter().filter(|o| o.id != track) {
        if let Some(d) = &o.drums {
            if d.kit == mine.kit && d.map == mine.map {
                cmds.push(set(o.id, Some(with(d))));
            }
        }
    }
    Ok(cmds)
}

/// Show `tracks` as a piano roll, or as drums again.
pub fn set_piano(
    doc: &Document,
    ids: &mut IdAlloc,
    tracks: &[TrackId],
    piano: bool,
) -> Vec<Command> {
    each(doc, tracks, |t| Drums {
        piano,
        ..declared(t, || ids.kit())
    })
}

fn set(id: TrackId, drums: Option<Box<Drums>>) -> Command {
    TrackCommand::SetDrums { id, drums }.into()
}

/// What `change` makes of each track's drum data, where that is anything new.
fn each(
    doc: &Document,
    tracks: &[TrackId],
    mut change: impl FnMut(&Track) -> Drums,
) -> Vec<Command> {
    (tracks.iter().filter_map(|id| doc.track(*id)))
        .filter_map(|t| {
            let d = Box::new(change(t));
            (t.drums.as_ref() != Some(&d)).then(|| set(t.id, Some(d)))
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Grouping
// ---------------------------------------------------------------------------

/// Make `tracks` one kit. A track that is not drums by any sign is one lane of
/// it: the whole track, at the note it plays.
pub fn group(doc: &Document, ids: &mut IdAlloc, tracks: &[TrackId]) -> Vec<Command> {
    // A kit that is already there takes the others in.
    let kit = (tracks.iter().filter_map(|id| doc.track(*id)))
        .find_map(|t| t.drums.as_ref().map(|d| d.kit))
        .unwrap_or_else(|| ids.kit());
    each(doc, tracks, |t| {
        let mut d = match (&t.drums, crate::drums::map_of(t)) {
            (Some(d), _) => (**d).clone(),
            (None, Some(map)) => Drums::new(kit, map),
            (None, None) => Drums::new(kit, as_one(t)),
        };
        d.kit = kit;
        d.piano = false;
        d
    })
}

/// A track that is not known for drums, as lanes: each note it plays.
fn as_one(t: &Track) -> MapRef {
    let hits = hits(t);
    let played: Vec<u8> = (0..128).filter(|n| hits[*n as usize] > 0).collect();
    match played[..] {
        [] => {
            let note = guess(&t.name).map_or(Piece::Kick.gm(), |(p, _)| p.gm());
            crate::drums::single(t, note)
        }
        [note] => crate::drums::single(t, note),
        _ => MapRef::own(DrumMap {
            name: t.name.clone(),
            lanes: (played.iter().rev())
                .map(|n| {
                    let name = format!("{} {}", t.name, super::notes::pitch_name(*n));
                    MapLane::named(*n, name)
                })
                .collect(),
        }),
    }
}

/// Let `tracks` go their own ways: each is still drums, in a kit of its own.
pub fn ungroup(doc: &Document, ids: &mut IdAlloc, tracks: &[TrackId]) -> Vec<Command> {
    each(doc, tracks, |t| Drums {
        kit: ids.kit(),
        ..declared(t, || KitId(0))
    })
}

/// Tracks copied together are a kit together: give every kit among `copies` a
/// new id, unless part of it was left behind in the same song (`stays` says
/// which kits have), in which case the copy is one more track of it.
pub fn regroup(copies: &mut [Track], ids: &mut IdAlloc, stays: impl Fn(KitId) -> bool) {
    let mut now: HashMap<KitId, KitId> = HashMap::new();
    for d in copies.iter_mut().filter_map(|t| t.drums.as_mut()) {
        if !stays(d.kit) {
            d.kit = *now.entry(d.kit).or_insert_with(|| ids.kit());
        }
    }
}

/// Whether `kit` has a track in `doc` that is not one of `chosen`.
pub fn left_behind(doc: &Document, chosen: &[TrackId], kit: KitId) -> bool {
    doc.tracks
        .iter()
        .any(|t| !chosen.contains(&t.id) && t.drums.as_ref().is_some_and(|d| d.kit == kit))
}

// ---------------------------------------------------------------------------
// One track to many
// ---------------------------------------------------------------------------

/// Which drums share a track.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Split {
    /// A track to each drum. Ways of striking one drum stay together, and so do
    /// drums that choke each other: an open hat alone on a track would ring on
    /// through the closed one.
    Each,
    /// Kick, snare, hats, toms, cymbals, percussion.
    Family,
    /// By hand: what each track is called and which notes it gets. Whatever is
    /// in none of them is together on one more.
    Groups(Vec<(String, Vec<u8>)>),
}

/// The tracks a split would make of the notes of `track`: a name, and which
/// notes. Only drums that are played get one, and each takes along the lanes of
/// its own kind that are not.
pub fn plan(doc: &Document, track: TrackId, how: &Split) -> Vec<(String, Vec<u8>)> {
    let Some(t) = doc.track(track) else {
        return Vec::new();
    };
    let map = crate::drums::map_of(t).unwrap_or_else(|| MapRef::builtin("gm"));
    let kit = Kit::of(doc, track).unwrap_or(Kit {
        id: None,
        parts: Vec::new(),
        lanes: Vec::new(),
    });
    let mut lanes: Vec<Lane> = (kit.lanes.into_iter().filter(|l| l.track == track)).collect();
    // A take nobody is hearing may play drums the one in use does not.
    let parked = t.midi_takes.iter().flat_map(|c| &c.notes);
    for n in parked.map(|n| n.pitch) {
        match lanes.iter_mut().find(|l| l.note == n) {
            Some(l) => l.hits += 1,
            None => lanes.push(Lane {
                track,
                note: n,
                name: super::notes::pitch_name(n),
                piece: map.get().piece(n),
                alt: false,
                hidden: false,
                known: false,
                hits: 1,
            }),
        }
    }
    let mut out: Vec<(String, Vec<u8>, u32)> = Vec::new();
    for l in &lanes {
        let name = match (how, l.piece) {
            (Split::Groups(by), _) => by
                .iter()
                .find(|(_, notes)| notes.contains(&l.note))
                .map_or("Rest".to_string(), |(name, _)| name.clone()),
            (Split::Each, Some(p)) => match p.choke() {
                Some(_) if p.family() == Family::Hats => Family::Hats.name().into(),
                Some(group) => lanes
                    .iter()
                    .filter_map(|o| o.piece)
                    .find(|o| o.choke() == Some(group))
                    .map_or(p.name(), Piece::name)
                    .into(),
                None => p.name().into(),
            },
            (Split::Each, None) => l.name.clone(),
            (Split::Family, _) => l.family().map_or("Other", Family::name).into(),
        };
        match out.iter_mut().find(|(n, ..)| *n == name) {
            Some((_, notes, hits)) => {
                notes.push(l.note);
                *hits += l.hits;
            }
            None => out.push((name, vec![l.note], l.hits)),
        }
    }
    out.retain(|(.., hits)| *hits > 0);
    out.into_iter()
        .map(|(name, notes, _)| (name, notes))
        .collect()
}

/// The commands that give each drum of `track` a track of its own, feeding what
/// was the kit's track; and the new tracks. See the module note.
pub fn split(
    doc: &Document,
    ids: &mut IdAlloc,
    track: TrackId,
    how: &Split,
) -> Result<(Vec<Command>, Vec<TrackId>), String> {
    let t = doc.track(track).ok_or("that track is gone")?;
    if t.kind != TrackKind::Midi {
        return Err(format!("{} has no notes to split", t.name));
    }
    if !t.audio_clips.is_empty() {
        return Err(format!("{} has audio on it as well", t.name));
    }
    let groups = plan(doc, track, how);
    if groups.len() < 2 {
        return Err(format!("{} is one drum already", t.name));
    }

    let drums = declared(t, || ids.kit());
    let children: Vec<Track> = groups
        .into_iter()
        .map(|(name, notes)| {
            let mut c = part_of(t, ids, name, &|n| notes.contains(&n));
            c.route = Route::Track(track);
            c.drums = Some(Box::new(Drums {
                lanes: Some(sorted(notes)),
                piano: false,
                ..drums.clone()
            }));
            c
        })
        .collect();
    let made = children.iter().map(|c| c.id).collect();

    let mut cmds: Vec<Command> = Vec::new();
    let clips = t.clips.iter().map(|c| c.id);
    cmds.extend(clips.map(|clip| ClipCommand::Remove { track, clip }.into()));
    for l in t.lanes.iter().filter(|l| is_played(&l.target)) {
        cmds.push(AutomationCommand::RemoveLane { track, lane: l.id }.into());
    }
    if t.instrument.is_some() {
        let slot = PluginSlot::Instrument;
        cmds.push(PluginCommand::Remove { track, slot }.into());
    }
    if t.arm {
        cmds.push(
            TrackCommand::SetArm {
                id: track,
                arm: false,
            }
            .into(),
        );
    }
    // What was set here trimmed what came in ahead of the instrument, which was
    // nothing. Now it is everything.
    if t.polarity {
        cmds.push(
            TrackCommand::SetPolarity {
                id: track,
                invert: false,
            }
            .into(),
        );
    }
    cmds.push(
        TrackCommand::SetInputTrim {
            id: track,
            db: makeup_db(doc.master.pan_law),
        }
        .into(),
    );
    if t.drums.is_some() {
        cmds.push(set(track, None));
    }
    cmds.push(
        TrackCommand::SetKind {
            id: track,
            kind: TrackKind::Bus,
        }
        .into(),
    );
    let at = doc.tracks.iter().position(|o| o.id == track).unwrap_or(0) + 1;
    cmds.extend(super::foreign::inserts(children, at));
    Ok((cmds, made))
}

/// Give some lanes of a track one of their own, beside it. The new track has a
/// copy of the whole strip: instrument, effects, sends, fader and automation.
pub fn move_out(
    doc: &Document,
    ids: &mut IdAlloc,
    track: TrackId,
    notes: &[u8],
) -> Result<(Vec<Command>, TrackId), String> {
    let t = doc.track(track).ok_or("that track is gone")?;
    let drums = declared(t, || ids.kit());
    let kit = Kit::of(doc, track).ok_or_else(|| format!("{} is not drums", t.name))?;
    let mine: Vec<&Lane> = (kit.lanes.iter().filter(|l| l.track == track)).collect();
    let (go, stay): (Vec<&&Lane>, Vec<&&Lane>) = mine.iter().partition(|l| notes.contains(&l.note));
    if go.is_empty() {
        return Err("no lane selected".into());
    }
    if stay.iter().all(|l| l.hits == 0) {
        return Err(format!("that is all {} plays", t.name));
    }
    let family = go[0]
        .family()
        .filter(|f| go.iter().all(|l| l.family() == Some(*f)));
    let name = match (&go[..], family) {
        ([one], _) => one.name.clone(),
        (_, Some(f)) => f.name().to_string(),
        _ => format!("{} parts", t.name),
    };

    let mut new = part_of(t, ids, name, &|n| notes.contains(&n));
    let processors = match (&t.instrument, &new.instrument) {
        (Some(a), Some(b)) => HashMap::from([(a.id, b.id)]),
        _ => HashMap::new(),
    };
    copy_strip(t, &mut new, ids, processors);
    new.drums = Some(Box::new(Drums {
        lanes: Some(sorted(go.iter().map(|l| l.note).collect())),
        ..drums.clone()
    }));

    let mut cmds: Vec<Command> = Vec::new();
    for c in &t.clips {
        let going = c.notes.iter().filter(|n| notes.contains(&n.pitch));
        cmds.extend(going.map(|n| {
            NoteCommand::Remove {
                track,
                clip: c.id,
                note: n.id,
            }
            .into()
        }));
    }
    cmds.push(set(
        track,
        Some(Box::new(Drums {
            lanes: Some(sorted(stay.iter().map(|l| l.note).collect())),
            ..drums
        })),
    ));
    let id = new.id;
    let at = doc.tracks.iter().position(|o| o.id == track).unwrap_or(0) + 1;
    cmds.extend(super::foreign::inserts(vec![new], at));
    Ok((cmds, id))
}

fn sorted(mut notes: Vec<u8>) -> Vec<u8> {
    notes.sort_unstable();
    notes.dedup();
    notes
}

/// Whether a lane drives what makes the sound, rather than the strip it goes
/// through: the MIDI it plays, whose meaning is the instrument's.
fn is_played(target: &AutomationTarget) -> bool {
    target.midi().is_some()
}

/// A track that plays some of the notes of `t` on a copy of its instrument. Its
/// strip is a new one: 0 dB, centred, no effects.
fn part_of(t: &Track, ids: &mut IdAlloc, name: String, keep: &dyn Fn(u8) -> bool) -> Track {
    let mut out = Track::new(ids.track(), TrackKind::Midi, name);
    out.colour = t.colour;
    out.harmony = t.harmony;
    out.instrument = t.instrument.clone().map(|p| PluginInstance {
        id: ids.processor(),
        ..p
    });
    let (from, to) = (
        t.instrument.as_ref().map(|p| p.id),
        out.instrument.as_ref().map(|p| p.id),
    );
    for l in &t.lanes {
        let target = match l.target {
            AutomationTarget::PluginParam { processor, param } if Some(processor) == from => {
                let processor = to.unwrap_or(processor);
                AutomationTarget::PluginParam { processor, param }
            }
            target if is_played(&target) => target,
            _ => continue,
        };
        out.lanes.push(again(l, target, ids));
    }

    // A comp group goes with its alternates, or not at all.
    let some = |c: &Clip| c.notes.iter().any(|n| keep(n.pitch));
    let mut comps: HashMap<CompId, CompId> = HashMap::new();
    for c in t.clips.iter().chain(&t.midi_takes).filter(|c| some(c)) {
        if let Some(g) = c.comp {
            comps.entry(g).or_insert_with(|| ids.comp());
        }
    }
    let mut copy = |c: &Clip| -> Option<Clip> {
        let comp = c.comp.and_then(|g| comps.get(&g)).copied();
        if comp.is_none() && !some(c) {
            return None;
        }
        let id = ids.clip();
        let notes = c.notes.iter().filter(|n| keep(n.pitch));
        let notes = notes
            .map(|n| Note {
                id: ids.note(),
                ..n.clone()
            })
            .collect();
        Some(Clip {
            id,
            start: c.start,
            len: c.len,
            notes,
            comp,
            muted: c.muted,
            name: c.name.clone(),
            // One drum of a beat is not the beat.
            made: None,
            link: None,
        })
    };
    out.clips = t.clips.iter().filter_map(&mut copy).collect();
    out.midi_takes = t.midi_takes.iter().filter_map(&mut copy).collect();
    out
}

/// `lane` with new ids, driving `target`.
fn again(lane: &AutomationLane, target: AutomationTarget, ids: &mut IdAlloc) -> AutomationLane {
    let mut lane = AutomationLane {
        id: ids.lane(),
        target,
        ..lane.clone()
    };
    for c in &mut lane.clips {
        c.id = ids.clip();
    }
    lane
}

/// Everything of `from`'s strip that is not what plays into it.
fn copy_strip(
    from: &Track,
    to: &mut Track,
    ids: &mut IdAlloc,
    mut processors: HashMap<ProcessorId, ProcessorId>,
) {
    to.gain_db = from.gain_db;
    to.pan = from.pan;
    to.width = from.width;
    to.shelves = from.shelves;
    to.mute = from.mute;
    to.solo = from.solo;
    to.solo_isolate = from.solo_isolate;
    to.input_trim_db = from.input_trim_db;
    to.polarity = from.polarity;
    to.vca = from.vca;
    to.route = from.route;
    to.sends = from.sends.clone();
    to.fx = from.fx.clone();
    for p in &mut to.fx {
        let fresh = ids.processor();
        processors.insert(p.id, fresh);
        p.id = fresh;
    }
    for w in to.fx.iter_mut().filter_map(|p| p.within.as_mut()) {
        w.split = processors.get(&w.split).copied().unwrap_or(w.split);
    }
    for l in &from.lanes {
        let target = match l.target {
            AutomationTarget::PluginParam { processor, param } => {
                match processors.get(&processor) {
                    // The instrument's are there already.
                    Some(p) if to.instrument.as_ref().is_some_and(|i| i.id == *p) => continue,
                    Some(p) => AutomationTarget::PluginParam {
                        processor: *p,
                        param,
                    },
                    None => continue,
                }
            }
            AutomationTarget::PluginBypass { processor } => match processors.get(&processor) {
                Some(p) if to.instrument.as_ref().is_some_and(|i| i.id == *p) => continue,
                Some(p) => AutomationTarget::PluginBypass { processor: *p },
                None => continue,
            },
            target if is_played(&target) => continue,
            target => target,
        };
        to.lanes.push(again(l, target, ids));
    }
}

/// What a centred strip takes off, in dB.
pub(super) fn makeup_db(law: PanLaw) -> f32 {
    let centre = match law {
        PanLaw::ZeroDb => 1.0,
        PanLaw::Minus3dB => 0.5f32.sqrt(),
        PanLaw::Minus4_5dB => 0.5f32.powf(0.75),
        PanLaw::Minus6dB => 0.5,
    };
    -20.0 * centre.log10()
}

// ---------------------------------------------------------------------------
// Many tracks to one
// ---------------------------------------------------------------------------

/// A merge worked out.
#[derive(Clone, Debug)]
pub struct Merged {
    pub commands: Vec<Command>,
    /// The track that has everything now.
    pub onto: TrackId,
    /// What the other tracks had that one track cannot, for the status line.
    pub lost: Vec<String>,
}

/// Put the notes of `tracks` on one track. They must all play the same
/// instrument, set the same; or `keep` says whose to keep, and the others' hits
/// go to the notes its map has for them.
///
/// The drums of a kit [`split`] took apart go back where they came from.
/// Otherwise the first track (or `keep`) takes the rest in, through its own
/// fader and effects.
pub fn merge(
    doc: &Document,
    ids: &mut IdAlloc,
    tracks: &[TrackId],
    keep: Option<TrackId>,
) -> Result<Merged, String> {
    let parts: Vec<&Track> = (doc.tracks.iter())
        .filter(|t| tracks.contains(&t.id) && t.kind == TrackKind::Midi)
        .collect();
    if parts.len() < 2 {
        return Err("select two or more drum tracks to merge".into());
    }
    let main = match keep {
        Some(id) => *(parts.iter().find(|t| t.id == id)).ok_or("that track is not one of them")?,
        None => parts[0],
    };
    let alike = |t: &Track| same_sound(t.instrument.as_ref(), main.instrument.as_ref());
    if keep.is_none() {
        if let Some(odd) = parts.iter().find(|t| !alike(t)) {
            return Err(format!(
                "{} and {} play different sounds: say whose to keep",
                main.name, odd.name
            ));
        }
    }

    // One map for all of it, and each track's notes as that map has them.
    let mine = declared(main, || ids.kit());
    let mut map = mine.map.clone();
    let mut numbers: Vec<Option<MapRef>> = Vec::new();
    for t in &parts {
        let theirs = declared(t, || KitId(0)).map;
        let translate = !alike(t) && theirs != mine.map;
        if !translate && theirs != mine.map {
            let mut own = match &map {
                MapRef::Own(m) => (**m).clone(),
                MapRef::Builtin(_) => map.edited(),
            };
            let new = theirs.get().lanes.iter();
            for l in new.filter(|l| mine.map.get().lane(l.note).is_none()) {
                if own.lane(l.note).is_none() {
                    own.lanes.push(l.clone());
                }
            }
            if own.lanes != map.get().lanes {
                map = MapRef::own(own);
            }
        }
        numbers.push(translate.then_some(theirs));
    }
    let drums = Drums {
        lanes: None,
        piano: false,
        map,
        kit: mine.kit,
    };

    let clips = union(&parts, |i, pitch| match &numbers[i] {
        Some(theirs) => theirs.get().translate(pitch, drums.map.get()).note(),
        None => pitch,
    });
    let bus = home_bus(doc, &parts);

    let mut cmds: Vec<Command> = Vec::new();
    let onto = match bus {
        None => {
            let clips = main.clips.iter().map(|c| c.id);
            let track = main.id;
            cmds.extend(clips.map(|clip| ClipCommand::Remove { track, clip }.into()));
            track
        }
        Some(bus) => {
            let track = bus.id;
            let kind = TrackKind::Midi;
            cmds.push(TrackCommand::SetKind { id: track, kind }.into());
            cmds.push(TrackCommand::SetInputTrim { id: track, db: 0.0 }.into());
            let processor = ids.processor();
            if let Some(p) = &main.instrument {
                cmds.extend(plugins::install(
                    track,
                    PluginSlot::Instrument,
                    processor,
                    p,
                ));
            }
            let inst = main.instrument.as_ref().map(|p| p.id);
            for l in &main.lanes {
                let target = match l.target {
                    AutomationTarget::PluginParam {
                        processor: p,
                        param,
                    } if Some(p) == inst => AutomationTarget::PluginParam { processor, param },
                    t if is_played(&t) => t,
                    _ => continue,
                };
                cmds.extend(plugins::lay(&again(l, target, ids), track));
            }
            track
        }
    };
    let gone = parts.iter().filter(|t| t.id != onto);
    cmds.extend(gone.map(|t| TrackCommand::Remove { id: t.id }.into()));
    cmds.push(set(onto, Some(Box::new(drums))));
    for mut c in clips {
        c.id = ids.clip();
        cmds.extend(put(onto, &c, ids));
    }
    let mut lost: Vec<String> = Vec::new();
    let others = || parts.iter().filter(|t| t.id != onto);
    let plain = |t: &Track| (t.gain_db, t.pan, t.width) == (0.0, 0.0, 1.0) && t.shelves.is_flat() && !t.mute;
    if others().any(|t| !plain(t)) {
        lost.push("fader settings".into());
    }
    if others().any(|t| !t.fx.is_empty()) {
        lost.push("effects".into());
    }
    if others().any(|t| !t.sends.is_empty()) {
        lost.push("sends".into());
    }
    if others().any(|t| !t.midi_takes.is_empty()) {
        lost.push("other takes".into());
    }
    if others().any(|t| !t.versions.is_empty()) {
        lost.push("other versions".into());
    }
    Ok(Merged {
        commands: cmds,
        onto,
        lost,
    })
}

/// Whether two slots make the same sound: the same plugin, set the same.
fn same_sound(a: Option<&PluginInstance>, b: Option<&PluginInstance>) -> bool {
    let set = |p: &PluginInstance| {
        let mut params = p.params.clone();
        params.sort_by_key(|p| p.0);
        params
    };
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => a.plugin == b.plugin && set(a) == set(b) && a.state == b.state,
        _ => false,
    }
}

/// The bus [`split`] made of the track these were, if it is still only theirs.
/// Its trim is the sign: any other bus may be somebody's own, with a level they
/// chose, and is left as it is.
fn home_bus<'a>(doc: &'a Document, parts: &[&Track]) -> Option<&'a Track> {
    let Route::Track(id) = parts[0].route else {
        return None;
    };
    let bus = doc.track(id)?;
    let ours = |t: &Track| parts.iter().any(|p| p.id == t.id);
    let fed_by = |t: &&Track| t.route == Route::Track(id) || t.sends.iter().any(|s| s.dest == id);
    let empty = bus.instrument.is_none() && bus.clips.is_empty() && bus.audio_clips.is_empty();
    (bus.kind == TrackKind::Bus
        && empty
        && (bus.input_trim_db - makeup_db(doc.master.pan_law)).abs() < 0.01
        && parts.iter().all(|t| t.route == Route::Track(id))
        && doc.tracks.iter().filter(fed_by).all(ours))
    .then_some(bus)
}

/// The clips of several tracks as the clips of one: those that overlap become
/// one over them all, and a muted clip is only joined to other muted ones.
fn union(parts: &[&Track], number: impl Fn(usize, u8) -> u8) -> Vec<Clip> {
    let mut all: Vec<(usize, &Clip)> = Vec::new();
    for (i, t) in parts.iter().enumerate() {
        all.extend(t.clips.iter().map(|c| (i, c)));
    }
    all.sort_by_key(|(i, c)| (c.muted, c.start, *i));
    let mut out: Vec<Clip> = Vec::new();
    for (i, c) in all {
        // What hangs over the end of a clip is not heard, and must not start
        // to be because another clip is longer.
        let sounding = c.notes.iter().filter(|n| n.start < c.len);
        let notes = sounding.map(|n| Note {
            pitch: number(i, n.pitch),
            len: n.len.min(c.len - n.start),
            ..n.clone()
        });
        match out.last_mut() {
            Some(o) if o.muted == c.muted && c.start < o.start + o.len => {
                let by = c.start - o.start;
                o.len = o.len.max(by + c.len);
                o.name = o.name.take().or_else(|| c.name.clone());
                o.notes.extend(notes.map(|n| Note {
                    start: n.start + by,
                    ..n
                }));
            }
            _ => out.push(Clip {
                notes: notes.collect(),
                comp: None,
                ..c.clone()
            }),
        }
    }
    // Two tracks that played the same hit play it once now.
    for c in &mut out {
        c.notes.sort_by(|a, b| {
            (a.start, a.pitch)
                .cmp(&(b.start, b.pitch))
                .then(b.velocity.total_cmp(&a.velocity))
        });
        c.notes.dedup_by_key(|n| (n.start, n.pitch));
    }
    out
}

/// The commands that make `c` on `track`, its notes with new ids.
fn put(track: TrackId, c: &Clip, ids: &mut IdAlloc) -> Vec<Command> {
    let clip = c.id;
    let mut cmds: Vec<Command> = vec![ClipCommand::AddMidi {
        track,
        clip,
        start: c.start,
        len: c.len,
    }
    .into()];
    if c.muted {
        let muted = true;
        cmds.push(ClipCommand::SetMuted { track, clip, muted }.into());
    }
    if c.name.is_some() {
        let name = c.name.clone();
        cmds.push(ClipCommand::SetName { track, clip, name }.into());
    }
    if c.made.is_some() {
        let made = c.made.clone();
        cmds.push(ClipCommand::SetRecipe { track, clip, made }.into());
    }
    for n in &c.notes {
        cmds.extend(hit(track, clip, ids.note(), n));
    }
    cmds
}

/// The commands that put `n` in a clip, curves and all.
fn hit(track: TrackId, clip: ClipId, note: NoteId, n: &Note) -> Vec<Command> {
    let mut cmds = vec![NoteCommand::Add {
        track,
        clip,
        note,
        pitch: n.pitch,
        start: n.start,
        len: n.len,
        velocity: n.velocity,
    }
    .into()];
    cmds.extend(n.expression.commands(track, clip, note));
    cmds
}

// ---------------------------------------------------------------------------
// Hits
// ---------------------------------------------------------------------------

/// Finds the clip a hit goes in, and makes or lengthens one when there is none.
///
/// The clips of a kit's tracks belong together: where one track has a clip, a
/// hit on a lane of another that has none there starts a clip over the same
/// bars, or brings the one it has up to them. After the last of them the one
/// before is brought up to the end of the hit's bar, as a note written there in
/// a piano roll does it; before the first nothing is made.
pub struct Room<'a> {
    doc: &'a Document,
    kit: Vec<TrackId>,
    /// Clips made or changed so far: where they are now.
    now: Vec<(TrackId, ClipId, MusicalTime, MusicalTime)>,
    pub commands: Vec<Command>,
}

impl<'a> Room<'a> {
    pub fn new(doc: &'a Document, kit: impl IntoIterator<Item = TrackId>) -> Self {
        let kit: Vec<TrackId> = kit.into_iter().collect();
        let mut now = Vec::new();
        for t in kit.iter().filter_map(|id| doc.track(*id)) {
            // A muted clip is another version of the same bars, not a place to
            // write to while there is one that sounds.
            let (muted, heard): (Vec<_>, Vec<_>) = t.clips.iter().partition(|c| c.muted);
            let all = heard.into_iter().chain(muted);
            now.extend(all.map(|c| (t.id, c.id, c.start, c.start + c.len)));
        }
        Self {
            doc,
            kit,
            now,
            commands: Vec::new(),
        }
    }

    /// Where a track has several clips at one place, these before the others:
    /// the ones somebody has open.
    pub fn preferring(mut self, open: &[ClipId]) -> Self {
        self.now.sort_by_key(|c| !open.contains(&c.1));
        self
    }

    /// The clip of `track` at `at`, and where it starts.
    pub fn clip(
        &mut self,
        ids: &mut IdAlloc,
        track: TrackId,
        at: MusicalTime,
    ) -> Option<(ClipId, MusicalTime)> {
        let there = |c: &&(TrackId, ClipId, MusicalTime, MusicalTime)| c.2 <= at && at < c.3;
        let mine = || self.now.iter().filter(|c| c.0 == track);
        if let Some(c) = mine().find(there) {
            return Some((c.1, c.2));
        }
        if !self.kit.contains(&track) {
            return None;
        }
        let before = mine().map(|c| c.3).filter(|end| *end <= at).max();
        let (from, to) = match self.now.iter().find(there) {
            Some(c) => (c.2, c.3),
            None => {
                let last = self.now.iter().map(|c| c.3).filter(|end| *end <= at).max()?;
                let tempo = &self.doc.tempo;
                let bar = tempo.start_of_bar(tempo.bar_beat_at(at).bar);
                let from = before.map_or(bar.max(last), |b| MusicalTime(b.0 - 1));
                (from, tempo.next_bar(at))
            }
        };
        let after = mine().map(|c| c.2).filter(|start| *start > at).min();
        let to = after.map_or(to, |a| a.min(to));
        // One that reaches into these bars and stops short of `at`.
        let short =
            (self.now.iter_mut()).find(|c| c.0 == track && Some(c.3) == before && c.3 > from);
        if let Some(c) = short {
            c.3 = to;
            let (clip, start) = (c.1, c.2);
            self.commands.push(
                ClipCommand::Resize {
                    track,
                    clip,
                    len: to - start,
                }
                .into(),
            );
            return Some((clip, start));
        }
        let from = before.map_or(from, |b| b.max(from));
        let clip = ids.clip();
        self.now.push((track, clip, from, to));
        self.commands.push(
            ClipCommand::AddMidi {
                track,
                clip,
                start: from,
                len: to - from,
            }
            .into(),
        );
        Some((clip, from))
    }

    /// Put a hit on a lane. `n.start` is in song time.
    pub fn add(&mut self, ids: &mut IdAlloc, track: TrackId, n: &Note) -> Option<(ClipId, NoteId)> {
        let (clip, start) = self.clip(ids, track, n.start)?;
        let id = ids.note();
        let local = Note {
            start: n.start - start,
            ..n.clone()
        };
        self.commands.extend(hit(track, clip, id, &local));
        Some((clip, id))
    }

    fn note(&self, track: TrackId, clip: ClipId, note: NoteId) -> Option<(&'a Clip, &'a Note)> {
        let t = self.doc.track(track)?;
        let c = t.clips.iter().find(|c| c.id == clip)?;
        Some((c, c.notes.iter().find(|n| n.id == note)?))
    }
}

/// A hit on its way to another lane or another time.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Carried {
    pub from: (TrackId, ClipId, NoteId),
    pub to: (TrackId, u8),
    /// Where it starts now, in song time.
    pub at: MusicalTime,
}

/// Move or copy hits to where they say, across tracks if that is where the lane
/// is. Also what they are now, to keep them selected.
///
/// On its own track a hit stays in its clip, as a note moved in a piano roll
/// does. One that goes where its new track can have no clip stays where it was.
pub fn carry_hits(
    doc: &Document,
    ids: &mut IdAlloc,
    kit: &[TrackId],
    hits: &[Carried],
    copy: bool,
) -> (Vec<Command>, Vec<(ClipId, NoteId)>) {
    let mut room = Room::new(doc, kit.iter().copied());
    let mut now = Vec::new();
    let mut grown: HashMap<(TrackId, ClipId), MusicalTime> = HashMap::new();
    for h in hits {
        let (track, clip, id) = h.from;
        let Some((c, n)) = room.note(track, clip, id) else {
            continue;
        };
        let (start, note) = (c.start, n.clone());
        let local = MusicalTime((h.at - start).0.max(0));
        let moved = Note {
            pitch: h.to.1,
            start: h.at,
            ..note
        };
        if h.to.0 == track {
            // Past the end of its clip a copy would not be heard: it goes in
            // the clip that is there, or this one grows as the piano roll's
            // does.
            if copy && local >= c.len {
                if let Some(new) = room.add(ids, track, &moved) {
                    now.push(new);
                    continue;
                }
                let end = local + n.len;
                let was = grown.entry((track, clip)).or_insert(end);
                *was = end.max(*was);
            }
            if copy {
                let id = ids.note();
                let moved = Note {
                    start: local,
                    ..moved
                };
                room.commands.extend(hit(track, clip, id, &moved));
                now.push((clip, id));
            } else {
                room.commands.push(
                    NoteCommand::Move {
                        track,
                        clip,
                        note: id,
                        pitch: h.to.1,
                        start: local,
                    }
                    .into(),
                );
                now.push((clip, id));
            }
            continue;
        }
        match room.add(ids, h.to.0, &moved) {
            None => now.push((clip, id)),
            Some(new) => {
                if !copy {
                    let note = id;
                    room.commands
                        .push(NoteCommand::Remove { track, clip, note }.into());
                }
                now.push(new);
            }
        }
    }
    for ((track, clip), end) in grown {
        room.commands
            .extend(super::notes::grow(doc, track, clip, end));
    }
    (room.commands, now)
}

/// A soft stroke just ahead of each hit. One too near the start of its clip to
/// have room for it goes without.
pub fn flam(groups: &[Group], ids: &mut IdAlloc) -> Vec<Command> {
    /// About 25 ms at 120 bpm.
    const AHEAD: MusicalTime = MusicalTime(96);
    let mut cmds = Vec::new();
    for g in groups {
        for n in g.notes.iter().filter(|n| n.start >= AHEAD) {
            let grace = Note {
                id: n.id,
                pitch: n.pitch,
                start: n.start - AHEAD,
                len: AHEAD,
                velocity: n.velocity * 0.45,
                expression: Default::default(),
            };
            cmds.extend(hit(g.track, g.clip, ids.note(), &grace));
        }
    }
    cmds
}

/// Fill from each hit to the next one on its lane, or for a beat if that is
/// sooner, with strokes `step` apart, every other one lighter.
pub fn roll(
    doc: &Document,
    groups: &[Group],
    step: MusicalTime,
    ids: &mut IdAlloc,
) -> Vec<Command> {
    let step = MusicalTime(step.0.max(1));
    let mut cmds = Vec::new();
    for g in groups {
        let clip = doc
            .track(g.track)
            .and_then(|t| t.clips.iter().find(|c| c.id == g.clip));
        let Some(clip) = clip else { continue };
        for n in &g.notes {
            let next = (clip.notes.iter())
                .filter(|o| o.pitch == n.pitch && o.start > n.start)
                .map(|o| o.start)
                .min();
            let end = (n.start + MusicalTime::BEAT).min(next.unwrap_or(clip.len).min(clip.len));
            if n.len > step {
                cmds.push(
                    NoteCommand::Resize {
                        track: g.track,
                        clip: g.clip,
                        note: n.id,
                        len: step,
                    }
                    .into(),
                );
            }
            let mut at = n.start + step;
            let mut light = true;
            while at < end {
                let stroke = Note {
                    id: n.id,
                    pitch: n.pitch,
                    start: at,
                    len: step.min(n.len),
                    velocity: n.velocity * if light { 0.72 } else { 0.9 },
                    expression: Default::default(),
                };
                cmds.extend(hit(g.track, g.clip, ids.note(), &stroke));
                at += step;
                light = !light;
            }
        }
    }
    cmds
}
