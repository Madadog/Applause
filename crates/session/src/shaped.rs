//! **What the effects for notes make of a track's notes**, worked out without
//! playing it: for writing it down as notes.
//!
//! The effects themselves are run, on the events the engine would give them and
//! with the song going by, so that what is written is what was heard. Only the
//! rate is higher than a device's: a tick of the song is then more than a sample
//! at any tempo somebody would write, and a note made on a beat comes back on it.

use std::collections::BTreeMap;

use applause_dsp::shapers;
use applause_model::automation::{AutomationLane, AutomationTarget};
use applause_model::ids::TrackId;
use applause_model::note::Expression;
use applause_model::plugin::{PluginInstance, PluginRef};
use applause_model::{Document, Track};
use applause_plugin::{BuiltinId, NoteEvent, Plugin, ShaperId};
use applause_time::MusicalTime;

use crate::compile::{events, heard, Heard, Reads};
use crate::notes::{assemble, Played};
use crate::song::song_map;

const RATE: u32 = 192_000;
/// As often as the engine moves a knob that has a lane, and oftener.
const BLOCK: u32 = 256;
/// How long repeats may go on after the last note of the song, in bars.
const AFTER: i64 = 8;

/// A note as an instrument is given it.
#[derive(Clone, Debug, PartialEq)]
pub struct Shaped {
    pub pitch: u8,
    pub velocity: f32,
    pub start: MusicalTime,
    pub len: MusicalTime,
    /// What is written on the note it was made of, where that is one and it
    /// begins where this does; and its channel in any case.
    pub expression: Expression,
}

/// Whether anything on `track` changes its notes.
pub fn shapes(track: &Track) -> bool {
    shaping(track).next().is_some()
}

/// The effects for notes that are in, or that a lane puts in now and then.
pub fn shaping(track: &Track) -> impl Iterator<Item = &PluginInstance> {
    track.fx.iter().filter(move |p| {
        p.plugin.shapes_notes() && (!p.bypass || bypass_lane(track, p).is_some())
    })
}

fn bypass_lane<'a>(track: &'a Track, p: &PluginInstance) -> Option<&'a AutomationLane> {
    let target = AutomationTarget::PluginBypass { processor: p.id };
    track.lanes.iter().find(|l| l.target == target && l.drives())
}

/// One of them, running.
struct Running<'a> {
    it: Box<dyn Plugin>,
    bypass: bool,
    bypass_lane: Option<&'a AutomationLane>,
    lanes: Vec<(u32, &'a AutomationLane)>,
}

impl<'a> Running<'a> {
    fn new(track: &'a Track, p: &PluginInstance, id: ShaperId) -> Self {
        let mut it = shapers::make(id);
        it.prepare(RATE as f32, BLOCK as usize);
        for (param, value) in &p.params {
            it.set_param(*param, *value as f32);
        }
        let of = |l: &'a AutomationLane| match l.target {
            AutomationTarget::PluginParam { processor, param } if processor == p.id => {
                Some((param, l))
            }
            _ => None,
        };
        Self {
            it,
            bypass: p.bypass,
            bypass_lane: bypass_lane(track, p),
            lanes: track.lanes.iter().filter(|l| l.drives()).filter_map(of).collect(),
        }
    }

    /// Set its knobs to what their lanes read at `at`; whether it is out.
    fn told(&mut self, at: MusicalTime) -> bool {
        for (param, lane) in &self.lanes {
            if let Some(value) = lane.value_at(at) {
                self.it.set_param(*param, value as f32);
            }
        }
        let lane = self.bypass_lane.and_then(|l| l.value_at(at));
        lane.map_or(self.bypass, |v| v >= 0.5)
    }
}

/// Whether it goes on for as long as the song does once it has heard a chord.
fn holds(p: &PluginInstance, track: &Track) -> bool {
    use applause_dsp::shapers::arpeggiator::param::HOLD;
    let knob = AutomationTarget::PluginParam { processor: p.id, param: HOLD };
    p.plugin == PluginRef::Builtin(BuiltinId::Shaper(ShaperId::Arpeggiator))
        && (p.params.iter().any(|(id, v)| *id == HOLD && *v >= 0.5)
            || track.lanes.iter().any(|l| l.target == knob && l.drives()))
}

/// What the instrument of `track` is told to play from its clips, in order of
/// time. Empty if nothing on it changes its notes.
///
/// It is heard until `end`, where the song ends. Repeats go on a little longer;
/// an arpeggio that is held does not, since it would for ever.
pub fn shaped(doc: &Document, track: TrackId, end: MusicalTime) -> Vec<Shaped> {
    let doc = &*crate::moved::moved(doc, &mut Default::default());
    let Some(track) = doc.track(track) else {
        return Vec::new();
    };
    let mut chain: Vec<Running> = (shaping(track))
        .filter_map(|p| match p.plugin {
            PluginRef::Builtin(BuiltinId::Shaper(id)) => Some(Running::new(track, p, id)),
            _ => None,
        })
        .collect();
    if chain.is_empty() {
        return Vec::new();
    }
    let tempo = &doc.tempo;
    let map = song_map(tempo, RATE);
    let none = Default::default();
    let given = events((&track.clips, &track.hushed), &none, Reads::of(track), tempo, RATE);
    let held = shaping(track).any(|p| holds(p, track));
    let until = match held {
        true => end,
        false => end + tempo.ticks_per_bar(end) * AFTER,
    };
    let last = given.last().map_or(0, |e| e.at);
    let (until, over) = (tempo.ticks_to_samples(until, RATE), tempo.ticks_to_samples(end, RATE));

    let mut out: Vec<(u64, NoteEvent)> = Vec::new();
    // More than is ever made in a block that short; what is over comes in the next.
    let mut notes: Vec<NoteEvent> = Vec::with_capacity(4096);
    let mut made: Vec<NoteEvent> = Vec::with_capacity(4096);
    let mut next = 0;
    // Nothing is made before anything is played.
    let first = given.first().map_or(0, |e| e.at);
    let mut at = first - first % u64::from(BLOCK);
    // How long nothing has happened, and how long that is before nothing will: no
    // two repeats are more than a bar apart.
    let patience = {
        let bar = tempo.ticks_per_bar(end);
        2 * (tempo.ticks_to_samples(end + bar, RATE) - over)
    };
    let mut quiet = 0;
    // Where a knob's line turns and where the tempo does, a block ends, so that what
    // is made there is made by what holds from there on.
    let corners = (chain.iter())
        .flat_map(|r| r.lanes.iter().map(|(_, l)| *l).chain(r.bypass_lane))
        .flat_map(|l| l.curve.points().iter().map(|p| p.at));
    let steps = tempo.steps().iter().map(|s| MusicalTime::from_beats(s.start_beat));
    let mut cuts: Vec<u64> = corners.chain(steps).map(|t| tempo.ticks_to_samples(t, RATE)).collect();
    cuts.sort_unstable();
    while at < until {
        let here = tempo.samples_to_ticks(at, RATE);
        let cut = cuts.get(cuts.partition_point(|c| *c <= at)).copied();
        let to = (at + u64::from(BLOCK)).min(until).min(cut.unwrap_or(until));
        let frames = (to - at) as u32;
        notes.clear();
        while let Some(e) = given.get(next).filter(|e| e.at < to) {
            notes.push(e.ev.on_frame((e.at - at) as u32));
            next += 1;
        }
        let mut song = map.at(at as i64);
        song.playing = true;
        for shaper in &mut chain {
            let out = shaper.told(here);
            shaper.it.set_song(&[song]);
            made.clear();
            shaper.it.shape(&notes, &mut made, frames, out);
            std::mem::swap(&mut notes, &mut made);
        }
        out.extend(notes.iter().map(|ev| (at + u64::from(ev.frame()), *ev)));
        at = to;
        quiet = if notes.is_empty() { quiet + u64::from(frames) } else { 0 };
        if at > last.max(over) && quiet > patience {
            break;
        }
    }

    let arpeggio = shaping(track)
        .any(|p| p.plugin == PluginRef::Builtin(BuiltinId::Shaper(ShaperId::Arpeggiator)));
    let sources = if arpeggio { Vec::new() } else { heard(&track.clips, &track.hushed) };
    written(doc, &assemble(&out, 0, at.min(until)), &sources)
}

/// Notes played, as they are written: each with what was on the note it comes
/// from, where it begins with it.
fn written(doc: &Document, played: &[Played], sources: &[Heard]) -> Vec<Shaped> {
    let tick = |at: u64| doc.tempo.samples_to_ticks(at, RATE);
    let mut by_start: BTreeMap<(u64, u8), Vec<&Heard>> = BTreeMap::new();
    for h in sources.iter().filter(|h| !h.expression.is_empty() && h.start == h.from) {
        let at = doc.tempo.ticks_to_samples(h.start, RATE);
        by_start.entry((at, h.expression.channel)).or_default().push(h);
    }
    let mut out: Vec<Shaped> = Vec::with_capacity(played.len());
    for p in played {
        let (start, end) = (tick(p.start), tick(p.start + p.len));
        let mut expression = Expression::default();
        if let Some(here) = by_start.get(&(p.start, p.channel)) {
            // The one it is, or else the nearest there is.
            let near = (0..here.len()).min_by_key(|k| here[*k].pitch.abs_diff(p.pitch));
            if let Some(k) = near {
                expression = here[k].expression.clone();
                // A chord on a word, or on a note of a phrase, has one of each.
                let again = |s: &Shaped| {
                    s.start == start
                        && s.expression.channel == p.channel
                        && s.expression.phrase == expression.phrase
                        && s.expression.mark == expression.mark
                };
                if out.iter().rev().take_while(|s| s.start == start).any(again) {
                    expression.phrase = None;
                    expression.mark.clear();
                }
            }
        }
        expression.channel = p.channel;
        expression.release = p.release;
        out.push(Shaped {
            pitch: p.pitch,
            velocity: p.velocity,
            start,
            len: (end - start).max(MusicalTime(1)),
            expression,
        });
    }
    out.sort_by_key(|s| (s.start, s.pitch));
    out
}
