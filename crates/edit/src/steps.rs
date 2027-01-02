//! **What each step of the history was**, in a few words.
//!
//! Nothing is written down when an edit is made: a step is what is different
//! between the song before it and the song after, and [`diff`] already says that
//! for undo. So the words are true of a drag that went on for a while, of one
//! that ended where it began, and of whatever is done by a command nobody has
//! written yet. An edit is often several things at once (a new track, and the
//! instrument on it), and is called by the largest of them.
//!
//! [`diff`]: fn@applause_model::diff

use std::collections::{BTreeSet, HashMap};

use applause_model::automation::AutomationEvent;
use applause_model::clip::ClipEvent;
use applause_model::diff;
use applause_model::document::{Document, Event};
use applause_model::history::{History, Step};
use applause_model::ids::{ClipId, MarkerId, NoteId, TrackId};
use applause_model::note::{Note, NoteEvent};
use applause_model::plugin::{PluginEvent, PluginSlot};
use applause_model::routing::RoutingEvent;
use applause_model::track::TrackEvent;

/// What a change is called: how large a thing it is to do (less is larger), of
/// how many of what, and what was done.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
struct Kind {
    size: u8,
    /// "note", which is counted, or nothing.
    of: &'static str,
    done: String,
}

fn kind(size: u8, of: &'static str, done: impl Into<String>) -> Kind {
    let done = done.into();
    Kind { size, of, done }
}

/// What took `before` to `after`.
pub fn what(before: &Document, after: &Document) -> String {
    let named = |id: TrackId| {
        let strip = |doc: &Document| doc.strips().find(|t| t.id == id).map(|t| t.name.clone());
        strip(after).or_else(|| strip(before)).unwrap_or_default()
    };
    let events = diff(before, after);
    if let Some(said) = of_sections(&events, before, after) {
        return said;
    }
    let put_back: BTreeSet<(TrackId, ClipId)> = events
        .iter()
        .filter_map(|e| match e {
            Event::Note(NoteEvent::Added { track, clip, .. } | NoteEvent::Removed { track, clip, .. }) => {
                Some((*track, *clip))
            }
            _ => None,
        })
        .collect();
    let of_notes = put_back.iter().flat_map(|(track, clip)| {
        let kinds = each_note(notes_of(before, *track, *clip), notes_of(after, *track, *clip));
        kinds.into_iter().map(|k| (k, Some(*track)))
    });
    let clips: BTreeSet<ClipId> = put_back.iter().map(|(_, clip)| *clip).collect();
    let others = events
        .iter()
        .filter(|e| !matches!(e, Event::Note(n) if clips.contains(&n.clip())))
        .filter_map(|e| told(e, before, after));
    let mut kinds: Vec<(Kind, usize, BTreeSet<TrackId>)> = Vec::new();
    for (kind, track) in others.chain(of_notes) {
        let at = kinds.iter().position(|k| k.0 == kind).unwrap_or_else(|| {
            kinds.push((kind, 0, BTreeSet::new()));
            kinds.len() - 1
        });
        kinds[at].1 += 1;
        kinds[at].2.extend(track);
    }
    let largest = kinds.into_iter().min_by(|a, b| a.0.cmp(&b.0));
    let Some((kind, n, tracks)) = largest else {
        return "A change".into();
    };
    let said = match (kind.of, n) {
        ("", _) => kind.done,
        (of, 1) => format!("{} {}", capital(of), kind.done),
        (of, n) => format!("{n} {of}s {}", kind.done),
    };
    match tracks.len() {
        0 => said,
        1 => format!("{said}: {}", named(*tracks.first().expect("one"))),
        n => format!("{said}, on {n} tracks"),
    }
}

/// What was done to whole parts of the song: markers that came, went or changed places,
/// and the clips with them. A marker by itself is no such thing.
fn of_sections(events: &[Event], before: &Document, after: &Document) -> Option<String> {
    // A song brought in has tracks as well, which are the larger thing.
    let larger = |e: &Event| {
        use TrackEvent as T;
        matches!(e, Event::Track(T::Added { .. } | T::Inserted { .. } | T::Removed { .. }))
    };
    if !events.iter().any(|e| matches!(e, Event::Clip(_))) || events.iter().any(larger) {
        return None;
    }
    let order = |doc: &Document| {
        let mut markers: Vec<_> = doc.markers.iter().collect();
        markers.sort_by_key(|m| (m.at, m.id));
        markers.into_iter().map(|m| (m.id, m.name.clone())).collect::<Vec<_>>()
    };
    let (was, is) = (order(before), order(after));
    let only = |of: &[(MarkerId, String)], not: &[(MarkerId, String)]| -> Vec<String> {
        let here = of.iter().filter(|m| !not.iter().any(|n| n.0 == m.0));
        here.map(|m| m.1.clone()).collect()
    };
    let said = |names: Vec<String>, done: &str| match &names[..] {
        [name] => format!("Section {done}: {name}"),
        _ => format!("{} sections {done}", names.len()),
    };
    match (only(&is, &was), only(&was, &is)) {
        (new, gone) if new.is_empty() && gone.is_empty() => {
            let moved = was.iter().zip(&is).any(|(a, b)| a.0 != b.0);
            moved.then(|| "Sections put in another order".into())
        }
        (new, gone) if gone.is_empty() => Some(said(new, "added")),
        (new, gone) if new.is_empty() => Some(said(gone, "taken out")),
        _ => None,
    }
}

fn notes_of(doc: &Document, track: TrackId, clip: ClipId) -> &[Note] {
    let clip = doc.track(track).and_then(|t| t.clips.iter().find(|c| c.id == clip));
    clip.map_or(&[], |c| &c.notes)
}

/// What was done to each note of a clip whose notes are told of as all taken out and put
/// back, which is how one note more or less is told of.
fn each_note(before: &[Note], after: &[Note]) -> Vec<Kind> {
    let mut was: HashMap<NoteId, &Note> = before.iter().map(|n| (n.id, n)).collect();
    let mut out = Vec::new();
    for is in after {
        out.push(match was.remove(&is.id) {
            None => kind(4, "note", "added"),
            Some(was) if was == is => continue,
            Some(was) if (was.start, was.pitch) != (is.start, is.pitch) => kind(5, "note", "moved"),
            Some(was) if was.len != is.len => kind(6, "note", "made longer or shorter"),
            Some(_) => kind(6, "note", "changed"),
        });
    }
    out.extend(was.values().map(|_| kind(5, "note", "removed")));
    out
}

fn capital(s: &str) -> String {
    let mut chars = s.chars();
    let first = chars.next().map(|c| c.to_ascii_uppercase());
    first.into_iter().chain(chars).collect()
}

fn told(e: &Event, before: &Document, after: &Document) -> Option<(Kind, Option<TrackId>)> {
    let on = |k: Kind, t: &TrackId| Some((k, Some(*t)));
    let song = |k: Kind| Some((k, None));
    let on_off = |on: bool| if on { "on" } else { "off" };
    Some(match e {
        Event::Track(e) => {
            use TrackEvent as T;
            let (k, id) = match e {
                T::Added { id, .. } => (kind(0, "track", "added"), id),
                T::Inserted { track, .. } => (kind(0, "track", "added"), &track.id),
                T::Removed { id } => (kind(0, "track", "removed"), id),
                T::Renamed { id, .. } => (kind(4, "track", "renamed"), id),
                T::Reordered { id, .. } => (kind(8, "", "Tracks put in another order"), id),
                T::ColourChanged { id, .. } => (kind(5, "track", "coloured"), id),
                T::DrumsChanged { id, .. } => (kind(5, "", "Drum map"), id),
                T::GainChanged { id, .. } => (kind(5, "", "Fader"), id),
                T::InputTrimChanged { id, .. } => (kind(5, "", "Trim"), id),
                T::PanChanged { id, .. } => (kind(5, "", "Pan"), id),
                T::WidthChanged { id, .. } => (kind(5, "", "Width"), id),
                T::ShelfChanged { id, .. } | T::ShelfMoved { id, .. } => {
                    (kind(5, "", "Shelf EQ"), id)
                }
                T::PolarityChanged { id, .. } => (kind(5, "", "Polarity"), id),
                T::MuteChanged { id, mute } => (kind(5, "", format!("Mute {}", on_off(*mute))), id),
                T::SoloChanged { id, solo } => (kind(5, "", format!("Solo {}", on_off(*solo))), id),
                T::ArmChanged { id, arm } => {
                    (kind(5, "", format!("Record arm {}", on_off(*arm))), id)
                }
                T::ReferenceChanged { id, on } => {
                    (kind(5, "", format!("Reference {}", on_off(*on))), id)
                }
                T::OutputsChanged { id, .. } => (kind(5, "", "Output"), id),
                T::VcaAssigned { id, .. } => (kind(5, "", "VCA"), id),
                T::HarmonyUseChanged { id, .. }
                | T::TunedChanged { id, .. }
                | T::HushedChanged { id, .. }
                | T::KindChanged { id, .. }
                | T::SoloIsolateChanged { id, .. } => (kind(5, "track", "changed"), id),
            };
            // One moved is all the others renumbered: it is not about any.
            if let T::Reordered { .. } = e {
                return song(k);
            }
            return on(k, id);
        }
        Event::Routing(e) => {
            use RoutingEvent as R;
            let (k, id) = match e {
                R::RouteChanged { id, .. } => (kind(5, "", "Output"), id),
                R::HearsChanged { id, .. } => (kind(5, "", "What it hears"), id),
                R::SendAdded { id, .. } => (kind(5, "send", "added"), id),
                R::SendRemoved { id, .. } => (kind(5, "send", "removed"), id),
                R::SendLevelChanged { id, .. } => (kind(5, "", "Send level"), id),
                R::SendPreChanged { id, .. } => (kind(5, "", "Send before or after the fader"), id),
                R::OtherMixChanged { other: Some(_) } => return song(kind(0, "", "The other mix")),
                R::OtherMixChanged { other: None } => return song(kind(0, "", "This mix kept")),
                R::SceneSaved { .. } => return song(kind(5, "scene", "saved")),
                R::SceneDeleted { .. } => return song(kind(5, "scene", "deleted")),
                R::SceneRenamed { .. } => return song(kind(5, "scene", "renamed")),
                R::MasterGainChanged { .. } => return song(kind(5, "", "Master fader")),
                R::MasterPanChanged { .. } => return song(kind(5, "", "Master pan")),
                R::MasterMuteChanged { .. } => return song(kind(5, "", "Master mute")),
                R::PanLawChanged { .. } | R::SoloModeChanged { .. } => {
                    return song(kind(6, "", "Mixer setting"))
                }
            };
            return on(k, id);
        }
        Event::Plugin(e) => {
            use PluginEvent as P;
            let name = |doc: &Document, t: &TrackId, slot| {
                let strip = doc.strips().find(|s| s.id == *t);
                let plugin = strip.and_then(|s| s.slot(slot));
                plugin.map_or_else(|| "Plugin".into(), |p| p.plugin.called())
            };
            let (k, t) = match e {
                P::Inserted { track, slot, .. } => (
                    kind(1, "", format!("{} added", name(after, track, *slot))),
                    track,
                ),
                P::Removed { track, slot } => (
                    kind(1, "", format!("{} removed", name(before, track, *slot))),
                    track,
                ),
                P::Repointed { track, slot, .. } => {
                    let to = name(after, track, *slot);
                    (kind(1, "", format!("Changed to {to}")), track)
                }
                P::BypassChanged {
                    track,
                    slot,
                    bypass,
                } => {
                    let done = if *bypass { "bypassed" } else { "back in" };
                    (
                        kind(6, "", format!("{} {done}", name(after, track, *slot))),
                        track,
                    )
                }
                P::FxReordered { track, .. } => {
                    (kind(6, "", "Effects put in another order"), track)
                }
                P::FxPlaced {
                    track,
                    from,
                    within,
                    ..
                } => {
                    let slot = PluginSlot::Fx(*from);
                    let done = if within.is_some() { "put in a split" } else { "moved" };
                    (kind(6, "", format!("{} {done}", name(before, track, slot))), track)
                }
                P::SidechainChanged { track, slot, .. } => (
                    kind(6, "", format!("{} side-chain", name(after, track, *slot))),
                    track,
                ),
                P::OversamplingChanged {
                    track,
                    slot,
                    oversampling,
                } => {
                    let how = match (oversampling.times, oversampling.only_exporting) {
                        (0 | 1, _) => "not oversampled".into(),
                        (n, false) => format!("oversampled {n}×"),
                        (n, true) => format!("oversampled {n}× in exports"),
                    };
                    (kind(6, "", format!("{} {how}", name(after, track, *slot))), track)
                }
                P::ParamChanged { track, slot, .. }
                | P::ParamsReplaced { track, slot, .. }
                | P::StateCaptured { track, slot, .. }
                | P::SoundsReplaced { track, slot, .. } => (
                    kind(6, "", format!("{} adjusted", name(after, track, *slot))),
                    track,
                ),
            };
            return on(k, t);
        }
        Event::Clip(e) => {
            use ClipEvent as C;
            let (k, t) = match e {
                C::MidiAdded { track, .. } | C::AudioAdded { track, .. } => {
                    (kind(2, "clip", "added"), track)
                }
                C::Removed { track, .. } => (kind(3, "clip", "removed"), track),
                C::Moved { track, .. } => (kind(4, "clip", "moved"), track),
                C::Resized { track, .. } | C::AudioOffsetChanged { track, .. } => {
                    (kind(5, "clip", "trimmed"), track)
                }
                C::AudioSourceChanged { track, .. } => {
                    (kind(3, "clip", "given another recording"), track)
                }
                C::MutedChanged { track, muted, .. } => {
                    let done = if *muted { "muted" } else { "unmuted" };
                    (kind(5, "clip", done), track)
                }
                C::NameChanged { track, .. } => (kind(5, "clip", "renamed"), track),
                C::LinkChanged { track, link, .. } => {
                    let done = if link.is_some() { "linked" } else { "on its own again" };
                    (kind(5, "clip", done), track)
                }
                C::AudioMixChanged { track, .. } => (kind(6, "", "Clip level or fades"), track),
                C::AudioWarpChanged { track, .. } => (kind(4, "clip", "stretched or tuned"), track),
                C::AudioReverseChanged { track, .. } => (kind(5, "clip", "turned round"), track),
                C::RecipeChanged { track, .. }
                | C::AudioSoftChanged { track, .. }
                | C::AudioStretchAlgoChanged { track, .. }
                | C::AudioResamplingChanged { track, .. }
                | C::AudioTimingChanged { track, .. }
                | C::AudioLevelsChanged { track, .. } => (kind(7, "clip", "changed"), track),
                C::ResamplingChanged { .. } => return song(kind(7, "", "Resampling")),
            };
            return on(k, t);
        }
        Event::Note(e) => {
            use NoteEvent as N;
            let (k, t) = match e {
                N::Added { track, .. } => (kind(4, "note", "added"), track),
                N::Removed { track, .. } => (kind(5, "note", "removed"), track),
                N::Moved { track, .. } => (kind(5, "note", "moved"), track),
                N::Resized { track, .. } => (kind(6, "note", "made longer or shorter"), track),
                N::VelocityChanged { track, .. } => (kind(6, "", "Velocity"), track),
                N::ExpressionChanged { track, .. } => (kind(6, "note", "bent or modulated"), track),
                N::MutedChanged { track, muted, .. } => {
                    let done = if *muted { "muted" } else { "unmuted" };
                    (kind(6, "note", done), track)
                }
                N::TuneChanged { track, .. } => (kind(6, "note", "tuned"), track),
                N::MarkChanged { track, .. }
                | N::PhraseChanged { track, .. }
                | N::ReleaseChanged { track, .. }
                | N::StringChanged { track, .. }
                | N::ChannelChanged { track, .. } => (kind(6, "note", "changed"), track),
            };
            return on(k, t);
        }
        Event::Automation(e) => {
            use AutomationEvent as A;
            let (k, t) = match e {
                A::LaneAdded { track, .. } => (kind(5, "", "Automation added"), track),
                A::LaneRemoved { track, .. } => (kind(5, "", "Automation removed"), track),
                A::LaneModeChanged { track, .. } | A::LaneBypassed { track, .. } => {
                    (kind(7, "", "Automation switched"), track)
                }
                A::MoveChanged { track, .. } => (kind(6, "", "What moves a control"), track),
                A::PointSet { track, .. }
                | A::PointMoved { track, .. }
                | A::PointRemoved { track, .. } => (kind(6, "", "Automation drawn"), track),
            };
            return on(k, t);
        }
        Event::Marker(e) => {
            use applause_model::marker::MarkerEvent as M;
            let done = match e {
                M::Added { .. } => "added",
                M::Removed { .. } => "removed",
                M::Moved { .. } => "moved",
                M::Renamed { .. } => "renamed",
            };
            (kind(6, "marker", done), None)
        }
        Event::Tempo(_) => (kind(3, "", "Tempo or time signature"), None),
        Event::Transport(e) => {
            use applause_model::transport::TransportEvent as T;
            match e {
                T::LoopChanged { region: Some(_) } => (kind(8, "", "Loop region"), None),
                T::LoopChanged { region: None } => (kind(8, "", "Loop off"), None),
                T::PunchChanged { .. } => (kind(8, "", "Punch in and out"), None),
                T::RateStated { .. } => return None,
            }
        }
        Event::Learn(_) => (kind(7, "", "Controller assigned"), None),
        Event::Mover(_) => (kind(4, "", "LFO or macro"), None),
        Event::Words(_) => (kind(3, "", "Notepad"), None),
        Event::Tuning(_) => (kind(3, "", "Tuning"), None),
        Event::Harmony(_) => (kind(6, "", "Chords or key"), None),
        Event::Take(_) => (kind(5, "", "Takes"), None),
        Event::Loop(_) => (kind(5, "", "Looper"), None),
        Event::Version(_) => (kind(3, "", "Track version"), None),
        Event::Rejected { .. } => return None,
    })
}

/// The names of the steps, kept: a song has hundreds, and between two looks one
/// of them has changed.
#[derive(Clone, Debug, Default)]
pub struct Named {
    revision: Option<u64>,
    project: u64,
    known: HashMap<u64, String>,
    list: Vec<String>,
    now: usize,
}

impl Named {
    /// Every step there is, oldest first, and how many of them are done: the
    /// rest were undone and can be done again. `project` tells one history from
    /// another.
    pub fn of(&mut self, history: &History, project: u64) -> (&[String], usize) {
        if self.project != project {
            *self = Self {
                project,
                ..Self::default()
            };
        }
        if self.revision != Some(history.revision()) {
            self.revision = Some(history.revision());
            let (states, now) = history.states();
            // The one that was made last may be a drag that is going on still.
            if let Some(Step { made, .. }) = states.get(now) {
                self.known.remove(made);
            }
            let mut known = HashMap::new();
            let steps = states.windows(2).map(|w| {
                let was = self.known.remove(&w[1].made);
                let name = was.unwrap_or_else(|| what(w[0].document, w[1].document));
                known.insert(w[1].made, name.clone());
                name
            });
            self.list = steps.collect();
            self.known = known;
            self.now = now;
        }
        (&self.list, self.now)
    }
}
