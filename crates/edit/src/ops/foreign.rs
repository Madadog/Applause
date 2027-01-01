//! **Pasting into a project the clipboard did not come from.**
//!
//! Three things a clipboard leans on stop being true in another project:
//!
//! * **Its ids.** A copied clip names its track, and ids are handed out from 1
//!   in every project — so the id is not refused, it names somebody else's
//!   track. [`land`] works out which track of *this* project each one goes to.
//! * **Its tempo.** Positions are musical and stay so: a part lands on the same
//!   bars and plays at the new tempo. An audio clip's *material* is in seconds,
//!   so its length is worked out again — it starts on the same bar and plays
//!   the same stretch of recording ([`same_seconds`]).
//! * **Its wiring.** A track's output, sends, VCA and side-chains name other
//!   tracks. Those copied along with it are followed to their copies; the rest
//!   are not here, so the track goes to the master and the send is dropped
//!   ([`rewire`]).
//!
//! The audio itself is not this module's: by the time a clipboard reaches
//! another project everything in it names a file (`Driver::carry`).

use std::collections::HashMap;

use applause_model::automation::AutomationTarget;
use applause_model::document::{Command, Document};
use applause_model::ids::{IdAlloc, KitId, TrackId};
use applause_model::clip::recount;
use applause_model::looper::Material;
use applause_model::routing::{OutOf, Route};
use applause_model::track::{Track, TrackCommand, TrackKind};
use applause_time::{MusicalTime, TempoMap};

use crate::clipboard::{CopiedClip, CopiedContent, Origin};

/// What [`land`] worked out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Landed {
    /// The tracks to make first, for clips with nowhere to go.
    pub commands: Vec<Command>,
    /// The clips, each naming a track of this project.
    pub clips: Vec<CopiedClip>,
    /// Automation that was left behind, because it moves a plugin of the
    /// project it came from.
    pub left_out: usize,
}

/// Say where each of `clips` goes, for a paste at `at` with `chosen` tracks
/// selected.
///
/// The tracks they came from are taken in order, and each goes to the first
/// selected track of its own kind that nothing else has gone to; one that is
/// left over gets a new track with its name and colour. So a copied bass line
/// lands on the MIDI track that is selected, three parts land on the three
/// tracks that are selected, and with nothing selected everything arrives on
/// tracks of its own.
///
/// `rate` is what this project counts offsets into recordings at.
pub fn land(
    doc: &Document,
    clips: &[CopiedClip],
    from: &Origin,
    at: MusicalTime,
    chosen: &[TrackId],
    ids: &mut IdAlloc,
    rate: u32,
) -> Landed {
    let mut out = Landed::default();
    let mut free: Vec<(TrackId, TrackKind)> = doc
        .tracks
        .iter()
        .filter(|t| chosen.contains(&t.id))
        .map(|t| (t.id, t.kind))
        .collect();

    let kept: Vec<&CopiedClip> = clips.iter().collect();

    let mut goes: HashMap<TrackId, TrackId> = HashMap::new();
    let mut kits: HashMap<KitId, KitId> = HashMap::new();
    for source in &from.tracks {
        if !kept.iter().any(|c| c.track == source.id) {
            continue;
        }
        let onto = match free.iter().position(|(_, kind)| *kind == source.kind) {
            Some(i) => free.remove(i).0,
            None => {
                let id = ids.track();
                out.commands.push(
                    TrackCommand::Add {
                        id,
                        kind: source.kind,
                        name: source.name.clone(),
                    }
                    .into(),
                );
                if source.colour.is_some() {
                    out.commands.push(
                        TrackCommand::SetColour {
                            id,
                            colour: source.colour,
                        }
                        .into(),
                    );
                }
                // Still drums, and still one kit if they were.
                if let Some(mut d) = source.drums.clone() {
                    d.kit = match d.kit {
                        KitId(0) => ids.kit(),
                        was => *kits.entry(was).or_insert_with(|| ids.kit()),
                    };
                    let drums = Some(d);
                    out.commands
                        .push(TrackCommand::SetDrums { id, drums }.into());
                }
                id
            }
        };
        goes.insert(source.id, onto);
    }

    for c in kept {
        let Some(&track) = goes.get(&c.track) else {
            // Its track was gone before it was copied, which a selection does
            // not allow. Nothing is known about it, not even its kind.
            out.left_out += 1;
            continue;
        };
        let mut c = c.clone();
        c.track = track;
        if let CopiedContent::Audio {
            fade_in,
            fade_out,
            offset_samples,
            ..
        } = &mut c.content
        {
            *offset_samples = recount(*offset_samples, from.rate, rate);
            let was = c.len;
            c.len = same_seconds((&from.tempo, c.start), was, (&doc.tempo, at + c.at));
            *fade_in = in_proportion(*fade_in, was, c.len);
            *fade_out = in_proportion(*fade_out, was, c.len);
        }
        out.clips.push(c);
    }
    out
}

/// How long `len` at `there` has to be `here` to last as many seconds.
///
/// Unchanged if the two come to the same within a tick or two, so that
/// carrying a clip between projects at one tempo does not shave it.
pub fn same_seconds(
    (then, there): (&TempoMap, MusicalTime),
    len: MusicalTime,
    (now, here): (&TempoMap, MusicalTime),
) -> MusicalTime {
    // Any rate does, as long as it is finer than a tick.
    const RATE: u32 = 192_000;
    let lasted = then.ticks_to_samples(there + len, RATE) - then.ticks_to_samples(there, RATE);
    let until = now.samples_to_ticks(now.ticks_to_samples(here, RATE) + lasted, RATE);
    let new = until - here;
    match (new - len).0.abs() <= 2 {
        true => len,
        false => MusicalTime(new.0.max(1)),
    }
}

/// `part` of `was`, as the same share of `now`.
fn in_proportion(part: MusicalTime, was: MusicalTime, now: MusicalTime) -> MusicalTime {
    if was == now || was.0 <= 0 {
        return part;
    }
    MusicalTime((part.0 as f64 * now.0 as f64 / was.0 as f64).round() as i64)
}

/// Give a whole track's audio the lengths that last as long in `now` as they
/// did in `then`, and count where it begins in its recordings at this
/// project's rate and not at the other's.
pub fn retime(
    t: &mut Track,
    (then, there): (&TempoMap, u32),
    (now, here): (&TempoMap, u32),
) {
    for layer in t.loops.iter_mut().flat_map(|l| &mut l.layers) {
        if let Material::Audio { offset_samples, .. } = &mut layer.material {
            *offset_samples = recount(*offset_samples as i64, there, here) as u64;
        }
    }
    let parked = t.versions.iter_mut();
    let parked = parked.flat_map(|v| v.audio_clips.iter_mut().chain(&mut v.takes));
    for c in t.audio_clips.iter_mut().chain(&mut t.takes).chain(parked) {
        c.offset_samples = recount(c.offset_samples, there, here);
        let was = c.len;
        c.len = same_seconds((then, c.start), was, (now, c.start));
        c.fade_in = in_proportion(c.fade_in, was, c.len);
        c.fade_out = in_proportion(c.fade_out, was, c.len);
    }
}

/// Point the wiring of tracks copied together at each other's copies, and at
/// nothing that is not here: `copies[i]` was made from `was[i]`, and `stays`
/// answers for any other track they name.
pub fn rewire(copies: &mut [Track], was: &[TrackId], stays: impl Fn(TrackId) -> bool) {
    let to: HashMap<TrackId, TrackId> = was
        .iter()
        .copied()
        .zip(copies.iter().map(|t| t.id))
        .collect();
    let now = |id: TrackId| to.get(&id).copied().or_else(|| stays(id).then_some(id));
    for t in copies {
        if let Route::Track(id) = t.route {
            t.route = now(id).map_or(Route::Master, Route::Track);
        }
        t.sends.retain_mut(|s| match now(s.dest) {
            Some(id) => {
                s.dest = id;
                true
            }
            None => false,
        });
        t.hears = t.hears.and_then(|of| Some(OutOf { track: now(of.track)?, ..of }));
        let parked = t.versions.iter_mut().map(|v| &mut v.lanes);
        for lanes in parked.chain([&mut t.lanes]) {
            lanes.retain(|l| match l.target {
                AutomationTarget::SendLevel { dest } => now(dest).is_some(),
                _ => true,
            });
            for l in lanes {
                if let AutomationTarget::SendLevel { dest } = &mut l.target {
                    *dest = now(*dest).unwrap_or(*dest);
                }
            }
        }
        t.vca = t.vca.and_then(now);
        for p in t.instrument.iter_mut().chain(&mut t.fx) {
            p.sidechain = p.sidechain.and_then(now);
        }
    }
}

/// Have nothing move the controls of tracks that came from another project: the LFOs
/// and macros that did are there. A lane that was only there for them goes too.
pub fn still(copies: &mut [Track]) {
    for t in copies {
        let parked = t.versions.iter_mut().map(|v| &mut v.lanes);
        for lanes in parked.chain([&mut t.lanes]) {
            lanes.retain(|l| l.moves.is_empty() || !l.curve.points().is_empty());
            if lanes.iter().any(|l| !l.moves.is_empty()) {
                lanes.iter_mut().for_each(|l| l.moves.clear());
            }
        }
    }
}

/// The inserts that put `copies` in a row starting at `at`, in an order the
/// document will take: a track may only point at one that is already there, so
/// a group goes in before whatever feeds it, and each still ends up where it
/// stands in `copies`.
pub fn inserts(copies: Vec<Track>, at: usize) -> Vec<Command> {
    let mut waiting: Vec<(usize, Track)> = copies.into_iter().enumerate().collect();
    let mut placed: Vec<usize> = Vec::new();
    let mut out = Vec::new();
    while !waiting.is_empty() {
        let ready = waiting
            .iter()
            .position(|(_, t)| {
                let needs = points_at(t);
                !waiting.iter().any(|(_, w)| needs.contains(&w.id))
            })
            // Tracks that all point at each other: the document they came from
            // cannot have held any.
            .unwrap_or(0);
        let (place, track) = waiting.remove(ready);
        let before = placed.iter().filter(|p| **p < place).count();
        placed.push(place);
        out.push(
            TrackCommand::Insert {
                track: Box::new(track),
                index: at + before,
            }
            .into(),
        );
    }
    out
}

/// Every other track `t` names.
fn points_at(t: &Track) -> Vec<TrackId> {
    let route = match t.route {
        Route::Track(id) => Some(id),
        Route::Master => None,
    };
    let sidechains = t.instrument.iter().chain(&t.fx).filter_map(|p| p.sidechain);
    route
        .into_iter()
        .chain(t.sends.iter().map(|s| s.dest))
        .chain(t.vca)
        .chain(t.hears.map(|of| of.track))
        .chain(sidechains)
        .filter(|id| *id != t.id)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_model::clip::AudioSource;

    const BEAT: MusicalTime = MusicalTime::BEAT;

    fn doc_at(bpm: f64, tracks: &[(u64, TrackKind)]) -> Document {
        let mut doc = Document {
            tempo: TempoMap::constant(bpm),
            ..Document::default()
        };
        for (id, kind) in tracks {
            doc.apply(TrackCommand::Add {
                id: TrackId(*id),
                kind: *kind,
                name: format!("t{id}"),
            });
        }
        doc
    }

    fn part(track: u64) -> CopiedClip {
        CopiedClip {
            track: TrackId(track),
            start: BEAT * 4,
            at: MusicalTime::ZERO,
            len: BEAT * 4,
            content: CopiedContent::Midi { notes: vec![] },
            muted: false,
            made: None,
            name: None,
        }
    }

    fn from(doc: &Document) -> Origin {
        Origin::of(7, doc, 48_000)
    }

    #[test]
    fn a_part_goes_to_the_selected_track_of_its_kind() {
        let there = doc_at(120.0, &[(1, TrackKind::Midi)]);
        let here = doc_at(120.0, &[(1, TrackKind::Audio), (2, TrackKind::Midi)]);
        let mut ids = IdAlloc::new();
        ids.observe(&here);
        let chosen = [TrackId(1), TrackId(2)];
        let out = land(
            &here,
            &[part(1)],
            &from(&there),
            MusicalTime::ZERO,
            &chosen,
            &mut ids,
            48_000,
        );
        // Not to track 1, which is the id it names.
        assert!(out.commands.is_empty());
        assert_eq!(out.clips[0].track, TrackId(2));
    }

    #[test]
    fn parts_with_nowhere_to_go_bring_their_tracks() {
        let mut there = doc_at(120.0, &[(1, TrackKind::Midi), (2, TrackKind::Midi)]);
        there.tracks[1].name = "Bass".into();
        there.tracks[1].colour = Some(applause_model::track::Colour(1, 2, 3));
        let here = doc_at(120.0, &[(1, TrackKind::Midi)]);
        let mut ids = IdAlloc::new();
        ids.observe(&here);
        let out = land(
            &here,
            &[part(2), part(1), part(2)],
            &from(&there),
            MusicalTime::ZERO,
            &[TrackId(1)],
            &mut ids,
            48_000,
        );
        // The first track takes the one that is selected; Bass, both clips of
        // it, gets one of its own.
        let bass = TrackId(2);
        let on: Vec<TrackId> = out.clips.iter().map(|c| c.track).collect();
        assert_eq!(on, [bass, TrackId(1), bass]);
        assert_eq!(out.commands.len(), 2, "{:?}", out.commands);
        assert_eq!(
            out.commands[0],
            TrackCommand::Add {
                id: bass,
                kind: TrackKind::Midi,
                name: "Bass".into()
            }
            .into()
        );
    }

    #[test]
    fn audio_plays_as_much_of_the_recording_at_another_tempo() {
        let there = doc_at(120.0, &[(1, TrackKind::Audio)]);
        let mut clip = part(1);
        clip.content = CopiedContent::Audio {
            source: AudioSource::Take(1),
            offset_samples: 0,
            gain_db: 0.0,
            fade_in: BEAT,
            fade_out: MusicalTime::ZERO,
            stretch: 1.0,
            pitch_semitones: 0.0,
            reversed: false,
            algo: Default::default(),
            soft: false,
            resampling: None,
            timing: Default::default(),
            levels: Default::default(),
        };
        let land_at = |bpm: f64| {
            let here = doc_at(bpm, &[]);
            let mut ids = IdAlloc::new();
            let clips = [clip.clone()];
            land(&here, &clips, &from(&there), BEAT * 8, &[], &mut ids, 48_000).clips[0].clone()
        };
        // Four beats at 120 are two seconds, which is two beats at 60.
        let slow = land_at(60.0);
        assert_eq!(slow.len, BEAT * 2);
        let CopiedContent::Audio { fade_in, .. } = slow.content else {
            unreachable!()
        };
        assert_eq!(fade_in, BEAT / 2, "and the fade lasts as long as it did");
        assert_eq!(land_at(120.0).len, BEAT * 4, "to the tick, at one tempo");
    }

    #[test]
    fn wiring_follows_the_copies_and_otherwise_goes_to_the_master() {
        let mut doc = doc_at(
            120.0,
            &[
                (1, TrackKind::Midi),
                (2, TrackKind::Bus),
                (3, TrackKind::Bus),
            ],
        );
        doc.tracks[0].route = Route::Track(TrackId(2));
        doc.tracks[0].sends = vec![
            applause_model::routing::Send {
                dest: TrackId(2),
                level_db: 0.0,
                pre: false,
            },
            applause_model::routing::Send {
                dest: TrackId(3),
                level_db: 0.0,
                pre: false,
            },
        ];
        doc.tracks[1].route = Route::Track(TrackId(3));
        let mut copies = vec![doc.tracks[0].clone(), doc.tracks[1].clone()];
        copies[0].id = TrackId(11);
        copies[1].id = TrackId(12);
        rewire(&mut copies, &[TrackId(1), TrackId(2)], |_| false);
        assert_eq!(copies[0].route, Route::Track(TrackId(12)));
        assert_eq!(copies[0].sends.len(), 1);
        assert_eq!(copies[0].sends[0].dest, TrackId(12));
        assert_eq!(copies[1].route, Route::Master);
    }

    #[test]
    fn a_sends_automation_follows_the_send() {
        use applause_model::automation::AutomationLane;
        use applause_model::ids::LaneId;
        let mut doc = doc_at(120.0, &[(1, TrackKind::Audio), (2, TrackKind::Bus)]);
        doc.tracks[0].sends = vec![applause_model::routing::Send {
            dest: TrackId(2),
            level_db: 0.0,
            pre: false,
        }];
        for (lane, dest) in [(5, 2), (6, 3)] {
            let target = AutomationTarget::SendLevel { dest: TrackId(dest) };
            doc.tracks[0].lanes.push(AutomationLane::new(LaneId(lane), target, 0.0));
        }
        let mut copies: Vec<_> = doc.tracks.iter().cloned().collect();
        copies[0].id = TrackId(11);
        copies[1].id = TrackId(12);
        rewire(&mut copies, &[TrackId(1), TrackId(2)], |_| false);
        let on: Vec<_> = copies[0].lanes.iter().map(|l| l.target).collect();
        assert_eq!(on, [AutomationTarget::SendLevel { dest: TrackId(12) }]);
    }
}
