//! **Comping** — several takes of the same region, one of them audible.
//!
//! A comp group is a set of alternate recordings of one passage. Exactly one of
//! them — the *active* take — lives in the track's normal clip list and reaches
//! the engine; the rest are parked in the track's stash ([`Track::takes`] for
//! audio, [`Track::midi_takes`] for MIDI). That is the whole representation:
//! there is no separate "comp lane" object, so everything that already renders,
//! diffs and saves a clip handles a comp for free.
//!
//! [`Track::takes`]: crate::track::Track::takes
//! [`Track::midi_takes`]: crate::track::Track::midi_takes
//!
//! # One implementation over both kinds
//!
//! The three verbs are subtle — stash moves a clip *out* of the live list and
//! tags two clips, select swaps two clips between lists, delete has to clean up
//! after itself — and getting them right twice is getting them right once and
//! wrong once. They are written against `ClipCommon` and driven over either
//! pair of lists, so audio and MIDI comping cannot diverge.
//!
//! # Why delete cleans up
//!
//! Removing the last stashed alternate leaves the active clip tagged with a
//! group that has no other member. That "lone tag" is unreachable state: the
//! take verbs no-op on a one-member group, and the diff's reconstruction only
//! re-tags clips that *have* a stashed mate — so the tag would silently vanish
//! on a save/load round-trip. Deleting the last alternate therefore clears the
//! tag, which is the state the round-trip can actually reproduce.

use std::sync::Arc;

use applause_time::MusicalTime;
use serde::{Deserialize, Serialize};

use crate::clip::ClipCommon;
use crate::command::Commands;
use crate::document::{reject, Document, Event};
use crate::ids::{ClipId, CompId, TrackId};
use crate::lay::Put;
use crate::list::List;
use crate::track::Track;

/// Comping verbs. They move clips between a track's live list and its stash;
/// nothing else in the document changes.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize, Commands)]
#[commands(domain = "take", category = Take)]
pub enum TakeCommand {
    /// Form or extend a comp group: tag both clips with `comp` and move `stash`
    /// (the previously-active clip) out of the live list, leaving `active` as
    /// the group's audible take.
    Stash {
        track: TrackId,
        comp: CompId,
        stash: ClipId,
        active: ClipId,
    },
    /// Swap which take of `comp` is audible.
    Select {
        track: TrackId,
        comp: CompId,
        take: ClipId,
    },
    /// Drop a stashed alternate. The active take cannot be deleted this way —
    /// select another first, which is also what stops a group going silent.
    Delete { track: TrackId, take: ClipId },
    /// Move every stashed take of `comp`, as the one that is heard moves.
    Shift {
        track: TrackId,
        comp: CompId,
        by: MusicalTime,
    },
    /// Take these clips and takes off the track and put those there, each in
    /// place of the one with its id if there is one. What a take cut in pieces
    /// is told as: see [`crate::lay`].
    Replace {
        track: TrackId,
        gone: Vec<ClipId>,
        put: Vec<Put>,
    },
}

/// What actually changed in a comp group.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum TakeEvent {
    /// `active` stayed live (now tagged `comp`); `stashed` moved to the stash.
    Stashed {
        track: TrackId,
        comp: CompId,
        stashed: ClipId,
        active: ClipId,
    },
    /// `now_active` came out of the stash; `now_stashed` went the other way.
    Selected {
        track: TrackId,
        comp: CompId,
        now_active: ClipId,
        now_stashed: ClipId,
    },
    Deleted {
        track: TrackId,
        take: ClipId,
    },
    Shifted {
        track: TrackId,
        comp: CompId,
        by: MusicalTime,
    },
    Replaced {
        track: TrackId,
        gone: Vec<ClipId>,
        put: Vec<Put>,
    },
}

impl Document {
    pub(crate) fn apply_take(&mut self, cmd: TakeCommand) -> Vec<Event> {
        use TakeCommand as C;
        use TakeEvent as E;
        match cmd {
            C::Stash {
                track,
                comp,
                stash,
                active,
            } => {
                // Stashing a take onto itself would move the group's only live
                // clip into the stash and leave nothing audible — a silent loss,
                // so it is refused before anything is looked up.
                if stash == active {
                    return reject(format!("cannot stash take {stash} onto itself"));
                }
                let Some(t) = self.track_mut(track) else {
                    return reject(format!("no such track {track}"));
                };
                // Ids are unique across kinds, so where `active` lives decides
                // which pair of lists this is about.
                let res = if t.clips.iter().any(|c| c.id == active) {
                    stash_in(&mut t.clips, &mut t.midi_takes, comp, stash, active)
                } else {
                    stash_in(&mut t.audio_clips, &mut t.takes, comp, stash, active)
                };
                match res {
                    Ok(()) => vec![E::Stashed {
                        track,
                        comp,
                        stashed: stash,
                        active,
                    }
                    .into()],
                    Err(e) => reject(format!("{e} on track {track}")),
                }
            }

            C::Select { track, comp, take } => {
                let Some(t) = self.track_mut(track) else {
                    return reject(format!("no such track {track}"));
                };
                // Routed by where the group's *active* take is, for the same
                // reason: it is the one clip the group is guaranteed to have.
                let res = if t.clips.iter().any(|c| c.comp == Some(comp)) {
                    select_in(&mut t.clips, &mut t.midi_takes, comp, take)
                } else {
                    select_in(&mut t.audio_clips, &mut t.takes, comp, take)
                };
                match res {
                    Ok(now_stashed) => {
                        vec![E::Selected {
                            track,
                            comp,
                            now_active: take,
                            now_stashed,
                        }
                        .into()]
                    }
                    Err(e) => reject(format!("{e} on track {track}")),
                }
            }

            C::Shift { track, comp, by } => {
                let Some(t) = self.track_mut(track) else {
                    return reject(format!("no such track {track}"));
                };
                t.shift_takes(comp, by);
                vec![E::Shifted { track, comp, by }.into()]
            }

            C::Replace { track, gone, put } => {
                let others = self.tracks.iter().filter(|t| t.id != track);
                let theirs: Vec<ClipId> = others.flat_map(|t| t.clip_ids()).collect();
                if let Some(p) = put.iter().find(|p| theirs.contains(&p.clip.id())) {
                    return reject(format!("clip {} is on another track", p.clip.id()));
                }
                let Some(t) = self.track_mut(track) else {
                    return reject(format!("no such track {track}"));
                };
                t.replace(&gone, &put);
                vec![E::Replaced { track, gone, put }.into()]
            }

            C::Delete { track, take } => {
                let Some(t) = self.track_mut(track) else {
                    return reject(format!("no such track {track}"));
                };
                if !t.delete_take(take) {
                    return reject(format!("no stashed take {take} on track {track}"));
                }
                vec![E::Deleted { track, take }.into()]
            }
        }
    }

    pub(crate) fn fold_take(&mut self, ev: &TakeEvent) {
        use TakeEvent as E;
        // Every arm routes and mutates exactly as `apply` did, through the same
        // helpers. A replay against a document missing the clip is a guarded
        // no-op rather than a panic: fold is infallible by contract.
        match ev {
            E::Stashed {
                track,
                comp,
                stashed,
                active,
            } => {
                if let Some(t) = self.track_mut(*track) {
                    let _ = if t.clips.iter().any(|c| c.id == *active) {
                        stash_in(&mut t.clips, &mut t.midi_takes, *comp, *stashed, *active)
                    } else {
                        stash_in(&mut t.audio_clips, &mut t.takes, *comp, *stashed, *active)
                    };
                }
            }
            E::Selected {
                track,
                comp,
                now_active,
                ..
            } => {
                if let Some(t) = self.track_mut(*track) {
                    let _ = if t.clips.iter().any(|c| c.comp == Some(*comp)) {
                        select_in(&mut t.clips, &mut t.midi_takes, *comp, *now_active)
                    } else {
                        select_in(&mut t.audio_clips, &mut t.takes, *comp, *now_active)
                    };
                }
            }
            E::Shifted { track, comp, by } => {
                if let Some(t) = self.track_mut(*track) {
                    t.shift_takes(*comp, *by);
                }
            }
            E::Replaced { track, gone, put } => {
                if let Some(t) = self.track_mut(*track) {
                    t.replace(gone, put);
                }
            }
            E::Deleted { track, take } => {
                if let Some(t) = self.track_mut(*track) {
                    t.delete_take(*take);
                }
            }
        }
    }
}

impl Track {
    fn shift_takes(&mut self, comp: CompId, by: MusicalTime) {
        for c in self.midi_takes.filter_mut(|c| c.comp == Some(comp)) {
            c.start = (c.start + by).at_least_zero();
        }
        for c in self.takes.filter_mut(|c| c.comp == Some(comp)) {
            c.start = (c.start + by).at_least_zero();
        }
    }

    /// Drop stashed take `take`, returning whether it was there. Clears a
    /// now-lone `comp` tag on the group's active clip — see the module note.
    ///
    /// Shared by `apply` and `fold`.
    pub(crate) fn delete_take(&mut self, take: ClipId) -> bool {
        if self.takes.iter().any(|c| c.id == take) {
            delete_in(&mut self.takes, &mut self.audio_clips, take)
        } else {
            delete_in(&mut self.midi_takes, &mut self.clips, take)
        }
    }

    /// Remove every stashed alternate of `group`, returning their ids.
    ///
    /// Called when the group's active take is deleted: the alternates are
    /// reached *through* the active one, so they go with it.
    pub(crate) fn drop_comp_group(&mut self, group: CompId) -> Vec<ClipId> {
        let mut dropped: Vec<ClipId> = self
            .takes
            .iter()
            .filter(|c| c.comp == Some(group))
            .map(|c| c.id)
            .collect();
        self.takes.retain(|c| c.comp != Some(group));
        dropped.extend(
            self.midi_takes
                .iter()
                .filter(|c| c.comp == Some(group))
                .map(|c| c.id),
        );
        self.midi_takes.retain(|c| c.comp != Some(group));
        dropped
    }
}

// ---------------------------------------------------------------------------
// The three primitives, generic over clip kind
// ---------------------------------------------------------------------------

/// Move `stash` out of `live` into `stashed`, tagging it and `active` with
/// `comp`. Both must currently be live. The self-stash guard is the caller's.
fn stash_in<T: ClipCommon + Clone>(
    live: &mut List<T>,
    stashed: &mut List<T>,
    comp: CompId,
    stash: ClipId,
    active: ClipId,
) -> Result<(), String> {
    if !live.iter().any(|c| c.id() == active) {
        return Err(format!("no such active clip {active}"));
    }
    let Some(i) = live.iter().position(|c| c.id() == stash) else {
        return Err(format!("no such clip {stash} to stash"));
    };
    if let Some(c) = live.find_mut(|c| c.id() == active) {
        c.set_comp(Some(comp));
    }
    let mut moved = Arc::unwrap_or_clone(live.remove(i));
    moved.set_comp(Some(comp));
    stashed.push(moved);
    Ok(())
}

/// Make stashed `take` the audible member of `comp`, returning the id of the
/// clip it displaced.
fn select_in<T: ClipCommon + Clone>(
    live: &mut List<T>,
    stashed: &mut List<T>,
    comp: CompId,
    take: ClipId,
) -> Result<ClipId, String> {
    let Some(active_i) = live.iter().position(|c| c.comp() == Some(comp)) else {
        return Err(format!("no active take for comp group {comp}"));
    };
    let Some(take_i) = stashed
        .iter()
        .position(|c| c.id() == take && c.comp() == Some(comp))
    else {
        return Err(format!("no stashed take {take} in comp group {comp}"));
    };
    let now_stashed = live[active_i].id();
    // Swapping in place rather than remove-then-push keeps the active take's
    // position in the list, so the arrange view does not jump on a select.
    let new_active = stashed.remove(take_i);
    let old_active = live.replace(active_i, new_active);
    stashed.push(old_active);
    Ok(now_stashed)
}

/// Drop `take` from the stash, clearing a now-lone `comp` tag on the active clip.
fn delete_in<T: ClipCommon + Clone>(
    stashed: &mut List<T>,
    live: &mut List<T>,
    take: ClipId,
) -> bool {
    let Some(i) = stashed.iter().position(|c| c.id() == take) else {
        return false;
    };
    let comp = stashed[i].comp();
    stashed.remove(i);
    if let Some(g) = comp {
        if !stashed.iter().any(|c| c.comp() == Some(g)) {
            if let Some(active) = live.find_mut(|c| c.comp() == Some(g)) {
                active.set_comp(None);
            }
        }
    }
    true
}

// ---------------------------------------------------------------------------
// diff support
// ---------------------------------------------------------------------------

use crate::clip::{emit_clip_meta, rebuild_audio_clip, ClipEvent};
use crate::diff::emit;
use crate::note::NoteEvent;

/// Re-establish a track's audio comp groups on `work`, whose active clips have
/// already been re-added.
///
/// Each stashed take is added as an ordinary clip — which is where an
/// `AudioAdded` always lands — and then stashed onto its group's active take.
/// Going through the forward verbs rather than writing the stash directly is
/// what guarantees a folding client reproduces it exactly.
///
/// Groups with no stashed member are skipped: a lone active take needs no tag,
/// and `apply` only ever tags on a real stash.
pub(crate) fn reconstruct_takes(
    events: &mut Vec<Event>,
    work: &mut Document,
    id: TrackId,
    nt: &Track,
) {
    for take in &nt.takes {
        let Some(comp) = take.comp else { continue };
        let Some(active) = nt
            .audio_clips
            .iter()
            .find(|c| c.comp == Some(comp))
            .map(|c| c.id)
        else {
            continue;
        };
        rebuild_audio_clip(events, work, id, take);
        emit(
            events,
            work,
            TakeEvent::Stashed {
                track: id,
                comp,
                stashed: take.id,
                active,
            }
            .into(),
        );
    }
}

/// The MIDI analogue of [`reconstruct_takes`].
pub(crate) fn reconstruct_midi_takes(
    events: &mut Vec<Event>,
    work: &mut Document,
    id: TrackId,
    nt: &Track,
) {
    for take in &nt.midi_takes {
        let Some(comp) = take.comp else { continue };
        let Some(active) = nt.clips.iter().find(|c| c.comp == Some(comp)).map(|c| c.id) else {
            continue;
        };
        emit(
            events,
            work,
            ClipEvent::MidiAdded {
                track: id,
                clip: take.id,
                start: take.start,
                len: take.len,
            }
            .into(),
        );
        for n in &take.notes {
            emit(
                events,
                work,
                NoteEvent::Added {
                    track: id,
                    clip: take.id,
                    note: n.id,
                    pitch: n.pitch,
                    start: n.start,
                    len: n.len,
                    velocity: n.velocity,
                }
                .into(),
            );
        }
        // While the take is transiently live — which is the only moment the
        // kind-agnostic metadata verbs can reach it.
        emit_clip_meta(events, work, id, take.id, take.muted, &take.name);
        crate::clip::emit_made(events, work, id, take.id, &take.made);
        crate::clip::emit_link(events, work, id, take.id, take.link);
        emit(
            events,
            work,
            TakeEvent::Stashed {
                track: id,
                comp,
                stashed: take.id,
                active,
            }
            .into(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip::{AudioSource, ClipCommand};
    use crate::track::{TrackCommand, TrackKind};

    const T: TrackId = TrackId(1);
    const G: CompId = CompId(7);

    fn doc() -> Document {
        let mut d = Document::default();
        d.apply(TrackCommand::Add {
            id: T,
            kind: TrackKind::Audio,
            name: "vox".into(),
        });
        for clip in [10u64, 11] {
            d.apply(ClipCommand::AddAudio {
                track: T,
                clip: ClipId(clip),
                source: AudioSource::Take(clip),
                start: MusicalTime::ZERO,
                len: MusicalTime::BEAT * 4,
                offset_samples: 0,
            });
        }
        d
    }

    /// A two-take group: 10 stashed, 11 audible.
    fn comped() -> Document {
        let mut d = doc();
        d.apply(TakeCommand::Stash {
            track: T,
            comp: G,
            stash: ClipId(10),
            active: ClipId(11),
        });
        d
    }

    #[test]
    fn stashing_leaves_exactly_one_take_audible() {
        let d = comped();
        let t = d.track(T).unwrap();
        assert_eq!(
            t.audio_clips.iter().map(|c| c.id.0).collect::<Vec<_>>(),
            vec![11]
        );
        assert_eq!(t.takes.iter().map(|c| c.id.0).collect::<Vec<_>>(), vec![10]);
        assert!(t.audio_clips[0].comp == Some(G) && t.takes[0].comp == Some(G));
    }

    #[test]
    fn a_group_can_never_be_emptied_by_stashing_onto_itself() {
        let mut d = doc();
        let evs = d.apply(TakeCommand::Stash {
            track: T,
            comp: G,
            stash: ClipId(10),
            active: ClipId(10),
        });
        assert!(matches!(evs.as_slice(), [Event::Rejected { .. }]));
        assert_eq!(d.track(T).unwrap().audio_clips.len(), 2);
    }

    #[test]
    fn selecting_swaps_the_two_and_keeps_the_position() {
        let mut d = comped();
        d.apply(TakeCommand::Select {
            track: T,
            comp: G,
            take: ClipId(10),
        });
        let t = d.track(T).unwrap();
        assert_eq!(
            t.audio_clips.iter().map(|c| c.id.0).collect::<Vec<_>>(),
            vec![10]
        );
        assert_eq!(t.takes.iter().map(|c| c.id.0).collect::<Vec<_>>(), vec![11]);
    }

    #[test]
    fn deleting_the_last_alternate_clears_the_lone_tag() {
        // Otherwise the tag is unreachable state that a save/load silently loses.
        let mut d = comped();
        d.apply(TakeCommand::Delete {
            track: T,
            take: ClipId(10),
        });
        let t = d.track(T).unwrap();
        assert!(t.takes.is_empty());
        assert_eq!(t.audio_clips[0].comp, None, "no group left, so no tag");
    }

    #[test]
    fn the_audible_take_cannot_be_deleted_out_from_under_the_group() {
        let mut d = comped();
        let evs = d.apply(TakeCommand::Delete {
            track: T,
            take: ClipId(11),
        });
        assert!(matches!(evs.as_slice(), [Event::Rejected { .. }]));
        assert_eq!(d.track(T).unwrap().audio_clips.len(), 1);
    }

    #[test]
    fn removing_the_audible_take_takes_the_whole_group_with_it() {
        let mut d = comped();
        let evs = d.apply(ClipCommand::Remove {
            track: T,
            clip: ClipId(11),
        });
        assert_eq!(
            evs.len(),
            2,
            "the removal plus one Deleted per alternate: {evs:?}"
        );
        let t = d.track(T).unwrap();
        assert!(t.audio_clips.is_empty() && t.takes.is_empty());
    }

    #[test]
    fn midi_comping_behaves_identically() {
        // Same primitives, so this is a check that the routing picks the right
        // pair of lists — not that the logic was written twice.
        let mut d = Document::default();
        d.apply(TrackCommand::Add {
            id: T,
            kind: TrackKind::Midi,
            name: "keys".into(),
        });
        for clip in [20u64, 21] {
            d.apply(ClipCommand::AddMidi {
                track: T,
                clip: ClipId(clip),
                start: MusicalTime::ZERO,
                len: MusicalTime::BEAT * 4,
            });
        }
        d.apply(TakeCommand::Stash {
            track: T,
            comp: G,
            stash: ClipId(20),
            active: ClipId(21),
        });
        d.apply(TakeCommand::Select {
            track: T,
            comp: G,
            take: ClipId(20),
        });
        let t = d.track(T).unwrap();
        assert_eq!(t.clips.iter().map(|c| c.id.0).collect::<Vec<_>>(), vec![20]);
        assert_eq!(
            t.midi_takes.iter().map(|c| c.id.0).collect::<Vec<_>>(),
            vec![21]
        );
    }
}
