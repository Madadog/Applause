//! **The sampler's verbs**: recordings into it, a clip made one, and a cut-up
//! loop written down as notes.
//!
//! What reads files is a [`Request`], done by `drive`, because this half of the
//! crate reads none. What a sampler's map says can be read from the document,
//! so the notes that play a loop's slices in order are worked out here.

use applause_model::clip::ClipCommand;
use applause_model::command::Category;
use applause_model::document::{Command, Document};
use applause_model::ids::{ClipId, TrackId};
use applause_model::note::NoteCommand;
use applause_model::plugin::{BuiltinId, PluginCommand, PluginInstance, PluginRef, PluginSlot};
use applause_model::track::TrackKind;
use applause_session::sampler::made;
use applause_session::sampler::map::{Map, Zone};
use applause_session::sampler::params::{param, LENGTHS};
use applause_session::samples::{Place, ENDINGS};
use applause_time::MusicalTime;

use crate::action::{Action, ActionParam, Ctx, Outcome, Picking, Registry, Request};
use crate::ops::clips::Kind;

/// What a file with whole instruments in it is called.
const INSTRUMENTS: [&str; 3] = ["sfz", "sf2", "sf3"];

pub fn install(r: &mut Registry) {
    let p = Category::Plugin;
    let ask = |prompt, picking| ActionParam::Path {
        prompt,
        default: None,
        picking,
    };
    r.extend([
        Action::new(
            "plugin.sampler-open",
            "Open a Recording in the Sampler…",
            p,
            |c| sample(c, Place::Anew),
        )
        .needs(is_midi_track, "Select a MIDI track first")
        .asking(ask(
            "A recording (WAV, MP3, FLAC…)",
            Picking::open("Open", &ENDINGS),
        )),
        Action::new(
            "plugin.sampler-add",
            "Add a Recording to the Sampler…",
            p,
            |c| sample(c, Place::Beside),
        )
        .needs(|c| sampler(c).is_some(), "Select a track that plays the sampler")
        .asking(ask(
            "One more recording (WAV, MP3, FLAC…)",
            Picking::open("Add", &ENDINGS),
        )),
        Action::new(
            "plugin.sampler-folder",
            "Open a Folder of Recordings in the Sampler…",
            p,
            |c| sample(c, Place::Anew),
        )
        .needs(is_midi_track, "Select a MIDI track first")
        .asking(ask(
            "A folder, whose files' names say which key each is",
            Picking {
                saving: false,
                directory: true,
                extensions: &[],
                verb: "Open",
                many: false,
            },
        )),
        Action::new(
            "plugin.import-sfz",
            "Open an SFZ or SoundFont in the Sampler…",
            p,
            |c| sample(c, Place::Anew),
        )
        .needs(is_midi_track, "Select a MIDI track first")
        .asking(ask(
            "An instrument for the sampler (.sfz, .sf2, .sf3)",
            Picking::open("Open", &INSTRUMENTS),
        )),
        Action::new(
            "plugin.slices-to-clip",
            "Write the Sampler's Slices as a Clip",
            p,
            slices_to_clip,
        )
        .needs(|c| sampler(c).is_some_and(|i| slices(i).is_some()), "Select a track whose sampler plays a loop in slices"),
        Action::new(
            "plugin.tempo-in-sampler",
            "Follow the Song's Tempo in the Sampler",
            p,
            |c| match c.track().filter(|_| has_its_own(c)) {
                Some(track) => Outcome::request(Request::SamplerInTime { track }),
                None => Outcome::refused("there is no recording in a sampler on this track"),
            },
        )
        .needs(has_its_own, "The selected track has no sampler with a recording of its own"),
        Action::new(
            "clip.to-sampler",
            "Turn This Clip into a Sampler",
            Category::Clip,
            |c| of_a_clip(c, |track, clip| Request::SampleClip { track, clip }),
        )
        .needs(|c| audio_clip(c).is_some(), "Select an audio clip first"),
        Action::new(
            "clip.chop",
            "Chop This Clip into Notes",
            Category::Clip,
            |c| of_a_clip(c, |track, clip| Request::ChopClip { track, clip }),
        )
        .needs(|c| audio_clip(c).is_some(), "Select an audio clip first"),
    ]);
}

fn is_midi_track(c: &Ctx) -> bool {
    let track = c.track().and_then(|t| c.doc.track(t));
    track.is_some_and(|t| t.kind == TrackKind::Midi)
}

/// The sampler on the selected track.
fn sampler<'a>(c: &'a Ctx<'a>) -> Option<&'a PluginInstance> {
    let track = c.track().and_then(|t| c.doc.track(t))?;
    let instrument = track.instrument.as_ref();
    instrument.filter(|i| i.plugin == PluginRef::Builtin(BuiltinId::Sampler))
}

/// Whether the sampler on the selected track has a recording that is not built in.
fn has_its_own(c: &Ctx) -> bool {
    let state = sampler(c).and_then(|i| i.state.as_deref());
    state.and_then(Map::from_bytes).is_some_and(|m| !m.zones.is_empty())
}

/// What has the sampler on `track` play in time with the song, its recording being one at
/// `bpm`, if that is known.
pub fn in_time(track: TrackId, bpm: Option<f64>) -> Vec<Command> {
    let with = LENGTHS.len() as f64 - 1.0;
    let set = |param, value| {
        let slot = PluginSlot::Instrument;
        PluginCommand::SetParam { track, slot, param, value }.into()
    };
    let bpm = bpm.map(|bpm| set(param::RECORDED, bpm));
    bpm.into_iter().chain([set(param::LENGTH, with)]).collect()
}

fn sample(c: &mut Ctx, place: Place) -> Outcome {
    if !is_midi_track(c) {
        return Outcome::refused("select an instrument's track first");
    }
    let path = c.text().map(str::trim).filter(|s| !s.is_empty());
    let (Some(track), Some(path)) = (c.track(), path) else {
        return Outcome::refused("no file given");
    };
    Outcome::request(Request::Sample {
        track,
        paths: vec![path.into()],
        place,
    })
}

fn audio_clip(c: &Ctx) -> Option<(TrackId, ClipId)> {
    let mut selected = super::clips(c).into_iter();
    selected.find_map(|r| matches!(r.kind, Kind::Audio(_)).then_some((r.track, r.id)))
}

fn of_a_clip(c: &mut Ctx, ask: fn(TrackId, ClipId) -> Request) -> Outcome {
    match audio_clip(c) {
        Some((track, clip)) => Outcome::request(ask(track, clip)),
        None => Outcome::refused("select an audio clip first"),
    }
}

/// The slices of a loop that is cut up in `sampler`, in the order they were cut,
/// with how many samples a second their places count and where the last ends.
fn slices(sampler: &PluginInstance) -> Option<(Vec<Zone>, f64, u64)> {
    let kept = sampler.state.as_deref().and_then(Map::from_bytes);
    // With none of its own it plays one that is built in.
    let which = sampler.params.iter().find(|(id, _)| *id == param::SOUND);
    let which = which.map_or(0, |(_, v)| *v as usize);
    let map = kept.filter(|m| !m.zones.is_empty());
    let map = map.or_else(|| made::map(which).cloned())?;
    let first = map.zones.first()?;
    let info = match map.sounds.get(usize::from(first.sound)) {
        Some(info) => info.clone(),
        None => made::info(first.sound)?,
    };
    let one = |z: &Zone| z.sound == first.sound && z.low == z.high;
    let mut cut: Vec<Zone> = map.zones.iter().filter(|z| one(z)).cloned().collect();
    cut.sort_by_key(|z| z.start);
    cut.dedup_by_key(|z| z.start);
    let end = cut.last()?.stops(info.frames);
    (cut.len() > 1 && info.rate > 0).then_some((cut, f64::from(info.rate), end))
}

/// How many bars a loop of `seconds` is: of the lengths loops come in, the one
/// that makes its tempo most like the song's.
fn bars(doc: &Document, at: MusicalTime, seconds: f64) -> f64 {
    let beats = doc.tempo.ticks_per_bar(at).beats();
    let song = doc.tempo.bpm_at_tick(at);
    let lengths = (-2..=5).map(|n| f64::from(n).exp2());
    let off = |bars: f64| (60.0 * bars * beats / seconds / song).log2().abs();
    lengths
        .min_by(|a, b| off(*a).total_cmp(&off(*b)))
        .unwrap_or(1.0)
}

/// Notes that play the slices one after another, as they were, over as many bars
/// as the loop is: at the song's tempo, which may not be the loop's own.
fn slices_to_clip(c: &mut Ctx) -> Outcome {
    let found = sampler(c).and_then(slices);
    let (Some(track), Some((cut, rate, end))) = (c.track(), found) else {
        return Outcome::refused("there is no cut-up loop in a sampler on this track");
    };
    let from = cut[0].start;
    let long = (end - from) as f64;
    let start = c.edit.snap.floor(c.playhead());
    let bars = bars(c.doc, start, long / rate);
    let len = MusicalTime::from_beats(bars * c.doc.tempo.ticks_per_bar(start).beats());
    let clip = c.ids.clip();
    let mut commands: Vec<Command> = vec![ClipCommand::AddMidi {
        track,
        clip,
        start,
        len,
    }
    .into()];
    let place = |at: u64| MusicalTime::from_beats(len.beats() * (at - from) as f64 / long);
    for (k, zone) in cut.iter().enumerate() {
        let here = place(zone.start);
        let next = cut.get(k + 1).map_or(len, |z| place(z.start));
        commands.push(
            NoteCommand::Add {
                track,
                clip,
                note: c.ids.note(),
                pitch: zone.low,
                start: here,
                len: (next - here).max(MusicalTime(1)),
                // As loud as it was recorded.
                velocity: 1.0,
            }
            .into(),
        );
    }
    let mut selection = c.edit.selection.clone();
    selection.select_clip(track, clip);
    Outcome::selecting(commands, selection).saying("Wrote the slices as notes")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_loop_is_as_many_bars_as_bring_it_nearest_the_songs_tempo() {
        let doc = Document::default();
        let bpm = doc.tempo.bpm_at_tick(MusicalTime::ZERO);
        let bar = 4.0 * 60.0 / bpm;
        for (seconds, is) in [
            (bar, 1.0),
            (bar * 2.0, 2.0),
            (bar * 1.8, 2.0),
            (bar * 5.0, 4.0),
        ] {
            assert_eq!(bars(&doc, MusicalTime::ZERO, seconds), is, "{seconds}");
        }
    }
}
