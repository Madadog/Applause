//! **A `project.xml` as tracks of this program.**
//!
//! A timeline there is clips in clips, each with a time of its own, in beats or in seconds,
//! that begins somewhere in what it holds and can go round. Here it is laid out flat: what
//! is heard of each, where it is heard ([`Frame`]). What is not understood is left out and
//! the rest read all the same, as the format asks.

use std::collections::HashMap;

use applause_model::automation::{
    AutomationLane, AutomationTarget, Message, Scale, GAIN_MAX, GAIN_OFF,
};
use applause_model::clip::{AudioClip, AudioSource, Clip, StretchAlgo};
use applause_model::curve::{Breakpoint, Interp};
use applause_model::ids::{IdAlloc, ProcessorId, TrackId};
use applause_model::levels::{Level, Levels};
use applause_model::note::{Expr, ExprPoint, Join, Note};
use applause_model::plugin::PluginInstance;
use applause_model::routing::{Route, Send};
use applause_model::timing::{Held, Timing};
use applause_model::track::{Colour, Track, TrackKind};
use applause_plugin::PluginRef;
use applause_time::{MusicalTime, TempoMap};

use super::presets;
use super::xml::Element;

/// A plugin that the song names.
pub struct Named<'a> {
    pub vst3: bool,
    pub id: &'a str,
}

/// What only the session knows.
pub struct Outside<'a> {
    /// The plugin that is installed here, if it is.
    pub installed: &'a dyn Fn(&Named<'_>) -> Option<PluginRef>,
    /// What a file in the archive has in it.
    pub file: &'a mut dyn FnMut(&str) -> Option<Vec<u8>>,
    /// The rate places in recordings are counted at.
    pub rate: u32,
    /// The song it is put into, if there is one: its tempo stays.
    pub into: Option<&'a TempoMap>,
}

/// What was in it.
#[derive(Debug, Default)]
pub struct Found {
    /// A recording is called `Take(k)`, and is the `k`th of [`audio`](Self::audio).
    pub tracks: Vec<Track>,
    /// The master channel, for its fader and its plugins.
    pub master: Option<Track>,
    pub tempo: TempoMap,
    pub markers: Vec<(MusicalTime, String)>,
    /// Where each recording is, and whether that is outside of the archive.
    pub audio: Vec<(String, bool)>,
    /// What is not here: plugins by name, and the like.
    pub missing: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Unit {
    Beats,
    Seconds,
}

impl Unit {
    fn of(e: &Element, key: &str) -> Option<Unit> {
        match e.get(key)? {
            "beats" => Some(Unit::Beats),
            "seconds" => Some(Unit::Seconds),
            _ => None,
        }
    }
}

/// How the time in something goes with the song: at the beat `from` it is `play`.
#[derive(Clone, Copy, Debug)]
struct Frame {
    from: f64,
    play: f64,
    unit: Unit,
}

/// What has a line drawn for it.
#[derive(Clone, Copy, Debug)]
enum Control {
    Gain,
    Pan,
    Mute,
    Send(TrackId),
    Param(ProcessorId, u32),
    On(ProcessorId),
}

/// A control, whose it is, and how its values are to be read.
#[derive(Clone, Copy, Debug)]
struct Known {
    track: usize,
    control: Control,
    unit: Kind,
    span: (f64, f64),
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Linear,
    Normalized,
    Percent,
    Decibel,
}

/// What is at the bottom of a clip: notes, a recording or a line of values.
struct Leaf<'a> {
    what: &'a Element,
    warps: Option<&'a Element>,
    frame: Frame,
    /// From which beat of the song to which it is heard.
    window: (f64, f64),
    /// Whether it comes round again, or has before.
    round: bool,
}

/// The most clips may be in one another, and the most one may go round.
const DEEPEST: usize = 16;
const ROUNDS: usize = 4096;

/// A straight line there that is this far from straight here has points between, in decibels.
const NEAR: f64 = 0.5;

pub fn song(root: &Element, ids: &mut IdAlloc, mut out: Outside<'_>) -> Result<Found, String> {
    if root.name != "Project" {
        return Err("there is no song in it".into());
    }
    let mut r = Reader {
        ids,
        found: Found::default(),
        known: HashMap::new(),
        places: HashMap::new(),
        rate: out.rate,
        sends: Vec::new(),
        routes: Vec::new(),
        channels: HashMap::new(),
        tempo: match out.into {
            Some(tempo) => tempo.clone(),
            None => tempo(root),
        },
    };
    let none = Element::default();
    let structure = root.child("Structure").unwrap_or(&none);
    let arrangement = root.child("Arrangement").unwrap_or(&none);
    for t in &structure.children {
        r.track(t, arrangement, &mut out);
    }
    r.join_up();
    r.arrangement(arrangement);
    r.launcher(root);
    r.found.tempo = r.tempo;
    Ok(r.found)
}

/// The tempo and the meter of the song, and where they change.
fn tempo(root: &Element) -> TempoMap {
    let none = Element::default();
    let transport = root.child("Transport").unwrap_or(&none);
    let value = |e: Option<&Element>, key| e.and_then(|e| e.number(key));
    let bpm = value(transport.child("Tempo"), "value").unwrap_or(120.0);
    let arrangement = root.child("Arrangement").unwrap_or(&none);
    let points = |name: &str| arrangement.child(name).map_or(&[][..], |p| &p.children);
    let sane = |bpm: f64| bpm.clamp(10.0, 999.0);
    let changes: Vec<(f64, f64, bool)> = points("TempoAutomation")
        .iter()
        .filter(|p| p.name == "RealPoint")
        .filter_map(|p| {
            let held = p.get("interpolation") != Some("linear");
            Some((p.number("time")?.max(0.0), sane(p.number("value")?), !held))
        })
        .collect();
    // Before the first change it is as it is there.
    let mut map = TempoMap::constant(changes.first().map_or(sane(bpm), |c| c.1));
    for (at, bpm, _) in &changes {
        map.set_tempo(*at, *bpm);
    }
    for (at, _, ramp) in changes.iter().filter(|c| c.2) {
        map.set_ramp_at(MusicalTime::from_beats(*at), *ramp);
    }
    let meter = |e: &Element| {
        let part = |key| e.number(key).filter(|x| (1.0..=32.0).contains(x));
        Some((part("numerator")? as u8, part("denominator")? as u8))
    };
    if let Some((numer, denom)) = transport.child("TimeSignature").and_then(meter) {
        map.set_meter(0.0, numer, denom);
    }
    for p in points("TimeSignatureAutomation") {
        if let (Some(at), Some((numer, denom))) = (p.number("time"), meter(p)) {
            map.set_meter(at.max(0.0), numer, denom);
        }
    }
    map
}

struct Reader<'a> {
    ids: &'a mut IdAlloc,
    found: Found,
    known: HashMap<String, Known>,
    /// Where in `found.tracks` each track is that is named there: for its notes, and for its
    /// recordings.
    places: HashMap<String, (usize, usize)>,
    channels: HashMap<String, TrackId>,
    /// Who goes where, until all of them are there.
    routes: Vec<(usize, String)>,
    sends: Vec<(usize, String, Send, Option<(String, Kind, (f64, f64))>)>,
    rate: u32,
    tempo: TempoMap,
}

/// Whether there is such an element in this one, at any depth.
fn holds(e: &Element, name: &str) -> bool {
    e.children.iter().any(|c| c.name == name || holds(c, name))
}

/// The lanes of a track, wherever in the arrangement they are.
fn lanes_of<'a>(e: &'a Element, track: &str, out: &mut Vec<&'a Element>) {
    for c in &e.children {
        match c.get("track") == Some(track) {
            true => out.push(c),
            false if c.name == "Lanes" => lanes_of(c, track, out),
            false => {}
        }
    }
}

fn colour(text: &str) -> Option<Colour> {
    // With how much is seen through it at the end, sometimes.
    Colour::parse(text.trim().get(..7)?)
}

fn kind(e: &Element) -> Kind {
    match e.get("unit") {
        Some("normalized") => Kind::Normalized,
        Some("percent") => Kind::Percent,
        Some("decibel") => Kind::Decibel,
        _ => Kind::Linear,
    }
}

fn span(e: &Element, without: (f64, f64)) -> (f64, f64) {
    let (min, max) = (e.number("min"), e.number("max"));
    let (min, max) = (min.unwrap_or(without.0), max.unwrap_or(without.1));
    if max > min { (min, max) } else { without }
}

/// A level there, in decibels.
fn decibels(value: f64, kind: Kind) -> f64 {
    let factor = match kind {
        Kind::Decibel => return value.clamp(GAIN_OFF, GAIN_MAX),
        Kind::Percent => value / 100.0,
        Kind::Linear | Kind::Normalized => value,
    };
    match factor > 0.0 {
        true => (20.0 * factor.log10()).clamp(GAIN_OFF, GAIN_MAX),
        false => GAIN_OFF,
    }
}

/// A place between the speakers there, from −1 to 1.
fn place(value: f64, (min, max): (f64, f64)) -> f64 {
    ((value - min) / (max - min) * 2.0 - 1.0).clamp(-1.0, 1.0)
}

fn pan_span(e: &Element) -> (f64, f64) {
    let whole = match kind(e) {
        Kind::Normalized => (0.0, 1.0),
        Kind::Percent => (-100.0, 100.0),
        _ => (-1.0, 1.0),
    };
    span(e, whole)
}

/// To a hundredth, which is as near as a level here is said.
fn hundredth(x: f64) -> f32 {
    ((x * 100.0).round() / 100.0) as f32
}

impl Reader<'_> {
    fn track(&mut self, e: &Element, arrangement: &Element, out: &mut Outside<'_>) {
        // A channel can stand there without a track.
        let none = Element::default();
        let channel = match e.name.as_str() {
            "Track" => e.child("Channel").unwrap_or(&none),
            "Channel" => e,
            _ => return,
        };
        let role = channel.get("role").unwrap_or("regular");
        let types = e.get("contentType").or(e.get("contentTypes")).unwrap_or_default();
        let is = |what: &str| types.split_whitespace().any(|t| t == what);
        let id = e.get("id").unwrap_or_default();
        let mut lanes = Vec::new();
        lanes_of(arrangement, id, &mut lanes);
        let notes = lanes.iter().any(|l| l.name == "Notes" || holds(l, "Notes"));
        let sound = lanes.iter().any(|l| l.name == "Audio" || holds(l, "Audio"));
        let kinds: &[TrackKind] = match (notes, sound) {
            (true, true) => &[TrackKind::Midi, TrackKind::Audio],
            (true, false) => &[TrackKind::Midi],
            (false, true) => &[TrackKind::Audio],
            _ if role != "regular" || is("tracks") || e.name == "Channel" => &[TrackKind::Bus],
            _ if is("notes") => &[TrackKind::Midi],
            _ => &[TrackKind::Audio],
        };
        let master = role == "master" && !is("tracks");
        // A fader that moves others and a lane of nothing but automation have no sound.
        if !master && role != "vca" {
            let first = self.found.tracks.len();
            for kind in kinds {
                self.line(e, channel, *kind, out);
            }
            let last = self.found.tracks.len() - 1;
            self.places.insert(id.into(), (first, last));
            if let Some(c) = channel.get("id") {
                self.channels.insert(c.into(), self.found.tracks[first].id);
            }
        } else if master && self.found.master.is_none() {
            let index = self.found.tracks.len();
            self.line(e, channel, TrackKind::Bus, out);
            // It is known by the place after the last there can be.
            self.known.values_mut().filter(|k| k.track == index).for_each(|k| k.track = MASTER);
            self.routes.retain(|r| r.0 != index);
            self.sends.retain(|s| s.0 != index);
            self.found.master = self.found.tracks.pop();
            self.places.insert(id.into(), (MASTER, MASTER));
        }
        for inner in e.children.iter().filter(|c| c.name == "Track") {
            self.track(inner, arrangement, out);
        }
    }

    /// One track here.
    fn line(&mut self, e: &Element, channel: &Element, kind: TrackKind, out: &mut Outside<'_>) {
        let index = self.found.tracks.len();
        fn named(e: &Element) -> Option<&str> {
            e.get("name").map(str::trim).filter(|n| !n.is_empty())
        }
        let name = named(e).or_else(|| named(channel)).map_or_else(
            || format!("Track {}", index + 1),
            String::from,
        );
        let mut t = Track::new(self.ids.track(), kind, name);
        t.colour = e.get("color").or(channel.get("color")).and_then(colour);
        t.solo = channel.is("solo").unwrap_or(false);
        let mut know = |p: &Element, control, span| {
            if let Some(id) = p.get("id") {
                let unit = self::kind(p);
                self.known.insert(id.into(), Known { track: index, control, unit, span });
            }
        };
        if let Some(p) = channel.child("Volume") {
            let value = p.number("value").unwrap_or(1.0);
            t.gain_db = hundredth(decibels(value, self::kind(p)));
            know(p, Control::Gain, (0.0, 1.0));
        }
        if let Some(p) = channel.child("Pan") {
            let span = pan_span(p);
            let value = p.number("value").unwrap_or((span.0 + span.1) / 2.0);
            t.pan = hundredth(place(value, span));
            know(p, Control::Pan, span);
        }
        if let Some(p) = channel.child("Mute") {
            t.mute = p.is("value").unwrap_or(false);
            know(p, Control::Mute, (0.0, 1.0));
        }
        if let Some(to) = channel.get("destination") {
            self.routes.push((index, to.into()));
        }
        let sends = channel.child("Sends").map_or(&[][..], |s| &s.children);
        for s in sends.iter().filter(|s| s.name == "Send") {
            let Some(to) = s.get("destination") else {
                continue;
            };
            let level = s.child("Volume");
            let db = level.and_then(|p| Some(decibels(p.number("value")?, self::kind(p))));
            let on = s.child("Enable").and_then(|e| e.is("value")) != Some(false);
            let send = Send {
                dest: TrackId::MASTER,
                level_db: if on { hundredth(db.unwrap_or(0.0)) } else { GAIN_OFF as f32 },
                pre: s.get("type") == Some("pre"),
            };
            let line = level.and_then(|p| Some((p.get("id")?.into(), self::kind(p), (0.0, 1.0))));
            self.sends.push((index, to.into(), send, line));
        }
        let devices = channel.child("Devices").map_or(&[][..], |d| &d.children);
        for d in devices {
            self.device(d, index, &mut t, out);
        }
        self.found.tracks.push(t);
    }

    fn device(&mut self, d: &Element, index: usize, t: &mut Track, out: &mut Outside<'_>) {
        let plays = d.get("deviceRole") == Some("instrument");
        // What plays notes has nothing to do where there are none.
        if plays && t.kind != TrackKind::Midi {
            return;
        }
        let vst3 = d.name == "Vst3Plugin";
        let id = d.get("deviceID").unwrap_or_default();
        let known = (vst3 || d.name == "ClapPlugin").then_some(Named { vst3, id });
        let Some(plugin) = known.and_then(|n| (out.installed)(&n)) else {
            let name = d.get("deviceName").or(d.get("name")).unwrap_or("a plugin");
            let said = format!("{name} on {}", t.name);
            if !self.found.missing.contains(&said) {
                self.found.missing.push(said);
            }
            return;
        };
        let mut p = PluginInstance::new(self.ids.processor(), plugin);
        let state = d.child("State").and_then(|s| (out.file)(s.get("path")?));
        p.state = state
            .and_then(|s| if vst3 { presets::vst3_of_file(&s) } else { Some(presets::clap_of_file(&s)) })
            .map(Into::into);
        if let Some(on) = d.child("Enabled") {
            p.bypass = on.is("value") == Some(false);
            if let Some(id) = on.get("id") {
                let control = Control::On(p.id);
                let known =
                    Known { track: index, control, unit: Kind::Linear, span: (0.0, 1.0) };
                self.known.insert(id.into(), known);
            }
        }
        for e in d.child("Parameters").map_or(&[][..], |p| &p.children) {
            let (Some(id), Some(number)) = (e.get("id"), e.number("parameterID")) else {
                continue;
            };
            // Signed there and unsigned here.
            let number = number as i64 as u32;
            let whole = if e.name == "BoolParameter" { (0.0, 1.0) } else { span(e, (0.0, 1.0)) };
            let known = Known {
                track: index,
                control: Control::Param(p.id, number),
                unit: kind(e),
                span: whole,
            };
            self.known.insert(id.into(), known);
        }
        match plays && t.instrument.is_none() {
            true => t.instrument = Some(p),
            false => t.fx.push(p),
        }
    }

    /// Name the tracks where there were channels, now that all of them are there.
    fn join_up(&mut self) {
        for (index, to) in std::mem::take(&mut self.routes) {
            let to = self.channels.get(&to).filter(|to| **to != self.found.tracks[index].id);
            self.found.tracks[index].route = to.map_or(Route::Master, |to| Route::Track(*to));
        }
        for (index, to, send, line) in std::mem::take(&mut self.sends) {
            let Some(&dest) = self.channels.get(&to) else {
                continue;
            };
            let t = &mut self.found.tracks[index];
            if dest == t.id || t.sends.iter().any(|s| s.dest == dest) {
                continue;
            }
            // Some write down a send to everywhere, most of them shut.
            if let Some((id, unit, span)) = line {
                let control = Control::Send(dest);
                self.known.insert(id, Known { track: index, control, unit, span });
            }
            t.sends.push(Send { dest, ..send });
        }
    }

    fn at(&mut self, place: usize) -> Option<&mut Track> {
        match place {
            MASTER => self.found.master.as_mut(),
            place => self.found.tracks.get_mut(place),
        }
    }

    fn arrangement(&mut self, e: &Element) {
        let all = Frame { from: 0.0, play: 0.0, unit: Unit::Beats };
        for c in &e.children {
            match c.name.as_str() {
                "Lanes" => self.lanes(c, all, None, 0),
                "Markers" | "markers" => self.markers(c, all),
                _ => {}
            }
        }
        // A send that is shut and stays so is not one.
        for t in &mut self.found.tracks {
            let drawn = |dest| {
                let of_it = AutomationTarget::SendLevel { dest };
                t.lanes.iter().any(|l| l.target == of_it)
            };
            let shut: Vec<TrackId> = t
                .sends
                .iter()
                .filter(|s| f64::from(s.level_db) <= GAIN_OFF && !drawn(s.dest))
                .map(|s| s.dest)
                .collect();
            t.sends.retain(|s| !shut.contains(&s.dest));
        }
    }

    fn markers(&mut self, e: &Element, frame: Frame) {
        let frame = self.within(frame, Unit::of(e, "timeUnit"));
        for m in e.children.iter().filter(|m| m.name == "Marker") {
            let at = self.beat(frame, m.number("time").unwrap_or(0.0));
            let name = m.get("name").unwrap_or("Marker").to_string();
            self.found.markers.push((MusicalTime::from_beats(at.max(0.0)), name));
        }
    }

    fn lanes(&mut self, e: &Element, frame: Frame, track: Option<(usize, usize)>, deep: usize) {
        let track = e.get("track").and_then(|t| self.places.get(t).copied()).or(track);
        let frame = self.within(frame, Unit::of(e, "timeUnit"));
        if deep > DEEPEST {
            return;
        }
        match e.name.as_str() {
            "Lanes" => e.children.iter().for_each(|c| self.lanes(c, frame, track, deep + 1)),
            "Markers" | "markers" => self.markers(e, frame),
            "Points" => self.drawn(e, frame, None, track.map(|t| t.0)),
            "Clips" => {
                for c in e.children.iter().filter(|c| c.name == "Clip") {
                    if let Some(track) = track {
                        self.clip(c, frame, track);
                    }
                }
            }
            // Notes that are in no clip.
            "Notes" => {
                let end = |n: &Element| Some(n.number("time")? + n.number("duration")?);
                let end = e.children.iter().filter_map(end).fold(0.0, f64::max);
                let window = (0.0, self.beat(frame, end).ceil());
                let leaf = Leaf { what: e, warps: None, frame, window, round: false };
                if let Some((t, _)) = track {
                    self.notes(&Element::default(), t, window, &[leaf]);
                }
            }
            _ => {}
        }
    }

    /// The same place in time, counted in another unit.
    fn within(&self, f: Frame, unit: Option<Unit>) -> Frame {
        let Some(unit) = unit.filter(|u| *u != f.unit) else {
            return f;
        };
        let second = self.tempo.bpm_at(f.from) / 60.0;
        let play = match unit {
            Unit::Beats => f.play * second,
            Unit::Seconds => f.play / second,
        };
        Frame { unit, play, ..f }
    }

    fn seconds(&self, beat: f64) -> f64 {
        self.tempo.seconds_at(MusicalTime::from_beats(beat.max(0.0)))
    }

    /// Which beat of the song the time `at` is at.
    fn beat(&self, f: Frame, at: f64) -> f64 {
        match f.unit {
            Unit::Beats => f.from + (at - f.play),
            Unit::Seconds => self.tempo.beat_at_seconds(self.seconds(f.from) + (at - f.play)),
        }
    }

    /// Which time it is there at a beat of the song.
    fn there(&self, f: Frame, beat: f64) -> f64 {
        match f.unit {
            Unit::Beats => f.play + (beat - f.from),
            Unit::Seconds => f.play + (self.seconds(beat) - self.seconds(f.from)),
        }
    }

    /// From which beat to which a clip is, and what is in it.
    fn inside<'e>(&self, c: &'e Element, frame: Frame, deep: usize) -> Clipped<'e> {
        let start = self.beat(frame, c.number("time").unwrap_or(0.0)).max(0.0);
        let content = Unit::of(c, "contentTimeUnit").unwrap_or(frame.unit);
        let play = c.number("playStart").unwrap_or(0.0);
        let whole = Frame { from: start, play, unit: content };
        let end = match (c.number("duration"), c.number("playStop")) {
            (Some(long), _) => {
                let from = c.number("time").unwrap_or(0.0);
                self.beat(frame, from + long)
            }
            (None, Some(stop)) => self.beat(whole, stop),
            (None, None) => f64::INFINITY,
        };
        let mut out = Clipped { window: (start, end), leaves: Vec::new() };
        let round = c.number("loopStart").zip(c.number("loopEnd"));
        let round = round.filter(|(from, to)| to - from > 1e-4 && end.is_finite());
        let mut passes = Vec::new();
        match round {
            // It is played up to the end of the loop, and from then on from its beginning.
            Some((from, to)) if self.beat(whole, to) < end - 1e-6 && play < to => {
                let mut pass = whole;
                while pass.from < end - 1e-6 && passes.len() < ROUNDS {
                    let stop = self.beat(pass, to);
                    passes.push((pass, (pass.from, stop.min(end))));
                    pass = Frame { from: stop, play: from, ..whole };
                }
            }
            _ => passes.push((whole, (start, end))),
        }
        let many = passes.len() > 1;
        for (frame, window) in passes {
            for e in &c.children {
                self.leaves(e, None, (frame, window, many), deep + 1, &mut out.leaves);
            }
        }
        out
    }

    /// What is heard of `e`, which goes by this frame, within this window.
    fn leaves<'e>(
        &self,
        e: &'e Element,
        warps: Option<&'e Element>,
        (frame, window, round): (Frame, (f64, f64), bool),
        deep: usize,
        out: &mut Vec<Leaf<'e>>,
    ) {
        let frame = self.within(frame, Unit::of(e, "timeUnit"));
        if deep > DEEPEST {
            return;
        }
        match e.name.as_str() {
            "Notes" | "Audio" | "Points" => {
                out.push(Leaf { what: e, warps, frame, window, round });
            }
            "Lanes" => e.children.iter().for_each(|c| {
                self.leaves(c, None, (frame, window, round), deep + 1, out);
            }),
            "Warps" => e.children.iter().filter(|c| c.name != "Warp").for_each(|c| {
                out.extend((c.name == "Audio").then_some(Leaf {
                    what: c,
                    warps: Some(e),
                    frame,
                    window,
                    round,
                }));
            }),
            "Clips" => {
                for c in e.children.iter().filter(|c| c.name == "Clip") {
                    let inner = self.inside(c, frame, deep + 1);
                    if c.is("enable") == Some(false) {
                        continue;
                    }
                    for mut leaf in inner.leaves {
                        leaf.window.0 = leaf.window.0.max(window.0);
                        leaf.window.1 = leaf.window.1.min(window.1);
                        leaf.round |= round;
                        if leaf.window.0 < leaf.window.1 - 1e-6 {
                            out.push(leaf);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// A clip on the timeline of a track.
    fn clip(&mut self, c: &Element, frame: Frame, (notes, sound): (usize, usize)) {
        let Clipped { window, leaves } = self.inside(c, frame, 0);
        if leaves.iter().any(|l| l.what.name == "Notes") {
            self.notes(c, notes, window, &leaves);
        }
        if leaves.iter().any(|l| l.what.name == "Audio") {
            self.sounds(c, frame, sound, &leaves);
        }
        // A wheel or a pedal in a clip of notes, or a fader in one of its own.
        for l in leaves.iter().filter(|l| l.what.name == "Points") {
            self.drawn(l.what, l.frame, Some(l.window), Some(notes));
        }
    }

    fn notes(&mut self, c: &Element, track: usize, window: (f64, f64), leaves: &[Leaf<'_>]) {
        let start = MusicalTime::from_beats(window.0);
        let mut notes = Vec::new();
        for l in leaves.iter().filter(|l| l.what.name == "Notes") {
            for n in l.what.children.iter().filter(|n| n.name == "Note") {
                let (Some(at), Some(key)) = (n.number("time"), n.number("key")) else {
                    continue;
                };
                let long = n.number("duration").unwrap_or(0.0);
                let (from, to) = (self.beat(l.frame, at), self.beat(l.frame, at + long));
                // One that began before the clip does is not struck in it; one after its end
                // is there to be had, if the clip does not go round.
                let past = from >= l.window.1 - 1e-6;
                if from < l.window.0 - 1e-6 || past && l.round || !(0.0..128.0).contains(&key) {
                    continue;
                }
                let to = if past { to } else { to.min(l.window.1) };
                let from = MusicalTime::from_beats(from);
                let len = (MusicalTime::from_beats(to) - from).max(MusicalTime(1));
                let velocity = n.number("vel").unwrap_or(0.8).clamp(0.0, 1.0) as f32;
                let id = self.ids.note();
                let mut note = Note::plain(id, key as u8, from - start, len, velocity);
                note.expression.release = n.number("rel").unwrap_or(0.0).clamp(0.0, 1.0) as f32;
                let channel = n.number("channel").unwrap_or(0.0).clamp(0.0, 15.0);
                note.expression.channel = channel as u8;
                self.expression(n, l.frame.unit, from, &mut note);
                notes.push(note);
            }
        }
        let end = match window.1.is_finite() {
            true => MusicalTime::from_beats(window.1),
            // It says nowhere how long it is.
            false => notes.iter().map(|n| start + n.start + n.len).max().unwrap_or(start),
        };
        if end <= start {
            return;
        }
        let mut clip = Clip::new(self.ids.clip(), start, end - start);
        clip.notes = notes;
        clip.muted = c.is("enable") == Some(false);
        clip.name = c.get("name").filter(|n| !n.is_empty()).map(String::from);
        if let Some(t) = self.at(track) {
            t.clips.push(clip);
        }
    }

    /// The lines one note has.
    fn expression(&self, n: &Element, unit: Unit, from: MusicalTime, note: &mut Note) {
        let mut lines = Vec::new();
        for e in &n.children {
            match e.name.as_str() {
                "Points" => lines.push(e),
                "Lanes" => lines.extend(e.children.iter().filter(|c| c.name == "Points")),
                _ => {}
            }
        }
        for line in lines {
            let what = line.child("Target").and_then(|t| t.get("expression"));
            let which = match what {
                Some("transpose") => Expr::Pitch,
                Some("timbre") => Expr::Modulation,
                Some("pressure" | "polyPressure") => Expr::Pressure,
                _ => continue,
            };
            let unit = Unit::of(line, "timeUnit").unwrap_or(unit);
            let frame = Frame { from: from.beats(), play: 0.0, unit };
            let (least, most) = which.range();
            let point = |p: &Element| {
                let at = MusicalTime::from_beats(self.beat(frame, p.number("time")?));
                let value = (p.number("value")? as f32).clamp(least, most);
                let held = p.get("interpolation") == Some("hold");
                let interp = if held { Interp::Hold } else { Interp::Linear };
                let join = Join { interp, ..Join::STRAIGHT };
                Some(ExprPoint::new((at - from).at_least_zero(), value).joined(join))
            };
            let mut points: Vec<ExprPoint> = line.children.iter().filter_map(point).collect();
            points.sort_by_key(|p| p.at);
            points.dedup_by_key(|p| p.at);
            // At rest throughout is nothing.
            if points.iter().all(|p| p.value == which.rest()) {
                points.clear();
            }
            match which {
                Expr::Pitch => note.expression.pitch = points,
                Expr::Modulation => note.expression.modulation = points,
                Expr::Pressure => note.expression.pressure = points,
            }
        }
    }

    fn sounds(&mut self, c: &Element, frame: Frame, track: usize, leaves: &[Leaf<'_>]) {
        let line = |what: &str| {
            leaves.iter().find(|l| {
                let target = l.what.child("Target").and_then(|t| t.get("expression"));
                l.what.name == "Points" && target == Some(what)
            })
        };
        let pitch = line("transpose").and_then(|l| {
            l.what.children.iter().find_map(|p| p.number("value"))
        });
        let gain = line("gain");
        let sounds: Vec<&Leaf> = leaves.iter().filter(|l| l.what.name == "Audio").collect();
        let count = sounds.len();
        for (i, l) in sounds.into_iter().enumerate() {
            let Some(file) = l.what.child("File").filter(|f| f.get("path").is_some()) else {
                continue;
            };
            let named = (
                file.get("path").unwrap_or_default().to_string(),
                file.is("external") == Some(true),
            );
            let long = l.what.number("duration").filter(|d| *d > 0.0);
            let moments = Moments::of(l);
            let (from, mut to) = l.window;
            let begins = moments.played(self.there(l.frame, from));
            if let Some(long) = long.filter(|_| to.is_infinite()) {
                to = self.beat(l.frame, moments.there(long));
            }
            let ends = moments.played(self.there(l.frame, to));
            if !(to > from && ends > begins && to.is_finite()) {
                continue;
            }
            let at = self.found.audio.iter().position(|a| *a == named).unwrap_or_else(|| {
                self.found.audio.push(named);
                self.found.audio.len() - 1
            });
            let (start, stop) = (MusicalTime::from_beats(from), MusicalTime::from_beats(to));
            let heard = self.seconds(to) - self.seconds(from);
            let stretch = heard / (ends - begins);
            let offset = (begins * f64::from(self.rate)).round() as i64;
            let source = AudioSource::Take(at as u64);
            let mut a = AudioClip::new(self.ids.clip(), source, start, stop - start, offset);
            a.name = c.get("name").filter(|n| !n.is_empty()).map(String::from);
            a.muted = c.is("enable") == Some(false);
            // As on a tape, where the pitch goes with the speed, or at its own pitch.
            let tape = l.what.get("algorithm").is_some_and(|how| how.contains("repitch"));
            let stretched = if tape { StretchAlgo::Resample } else { StretchAlgo::Spectral };
            if (stretch - 1.0).abs() > 1e-4 {
                (a.stretch, a.algo) = (stretch, stretched);
            }
            // Where it is not stretched the same all the way through.
            let inner = moments.0.iter().map(|m| m.1).filter(|m| *m > begins && *m < ends);
            let held = [begins].into_iter().chain(inner).chain([ends]).map(|at| {
                let when = self.seconds(self.beat(l.frame, moments.there(at)));
                Held { at, to: begins + (when - self.seconds(from)) / stretch }
            });
            let held: Vec<Held> = held.collect();
            if !tape && held.iter().any(|h| (h.at - h.to).abs() > 0.003) {
                a.timing = Timing::of(held);
                a.algo = stretched;
            }
            if let Some(by) = pitch.filter(|by| *by != 0.0) {
                // On a tape the pitch is said already, by the speed.
                if !tape {
                    (a.pitch_semitones, a.algo) = (by.clamp(-48.0, 48.0), stretched);
                }
            }
            let unit = Unit::of(c, "fadeTimeUnit").unwrap_or(frame.unit);
            let fade = |key: &str, edge: f64| {
                let long = c.number(key).filter(|x| *x > 0.0).unwrap_or(0.0);
                let beats = match unit {
                    Unit::Beats => long,
                    Unit::Seconds => long * self.tempo.bpm_at(edge) / 60.0,
                };
                MusicalTime::from_beats(beats).min(a.len)
            };
            let fades = (fade("fadeInTime", from), fade("fadeOutTime", to));
            a.fade_in = if i == 0 { fades.0 } else { MusicalTime::ZERO };
            a.fade_out = if i + 1 == count { fades.1 } else { MusicalTime::ZERO };
            if let Some(line) = gain {
                let unit = kind(line.what);
                let point = |p: &Element| {
                    let beat = self.beat(line.frame, p.number("time")?);
                    let at = moments.played(self.there(l.frame, beat));
                    Some(Level { at, db: hundredth(decibels(p.number("value")?, unit)) })
                };
                let points: Vec<Level> = line.what.children.iter().filter_map(point).collect();
                match points.first() {
                    Some(first) if points.iter().all(|p| p.db == first.db) => a.gain_db = first.db,
                    _ => a.levels = Levels::of(points),
                }
            }
            if let Some(t) = self.at(track) {
                t.audio_clips.push(a);
            }
        }
    }

    /// A line of values, for a control or as messages to an instrument.
    fn drawn(&mut self, e: &Element, f: Frame, window: Option<(f64, f64)>, track: Option<usize>) {
        let Some(target) = e.child("Target") else {
            return;
        };
        let frame = self.within(f, Unit::of(e, "timeUnit"));
        let known = target.get("parameter").and_then(|p| self.known.get(p)).copied();
        let unit = match e.get("unit") {
            Some(_) => kind(e),
            None => known.map_or(Kind::Normalized, |k| k.unit),
        };
        let on = target.number("channel").filter(|c| *c > 0.0).map(|c| c as u8 & 15);
        let message = match target.get("expression") {
            _ if known.is_some() => None,
            Some("channelController") => target
                .number("controller")
                .map(|c| Message::Cc { controller: c.clamp(0.0, 127.0) as u8 }),
            Some("channelPressure") => Some(Message::Aftertouch),
            Some("pitchBend") => Some(Message::PitchBend),
            Some("programChange") => Some(Message::Program),
            _ => None,
        };
        let (place, target) = match (known, message, track) {
            (Some(k), ..) => {
                let target = match k.control {
                    Control::Gain => AutomationTarget::TrackGain,
                    Control::Pan => AutomationTarget::TrackPan,
                    Control::Mute => AutomationTarget::TrackMute,
                    Control::Send(dest) => AutomationTarget::SendLevel { dest },
                    Control::On(processor) => AutomationTarget::PluginBypass { processor },
                    Control::Param(processor, param) => {
                        AutomationTarget::PluginParam { processor, param }
                    }
                };
                (k.track, target)
            }
            (None, Some(m), Some(track)) => (track, m.on(on)),
            _ => return,
        };
        let level =
            matches!(target, AutomationTarget::TrackGain | AutomationTarget::SendLevel { .. });
        let whole = known.map_or((0.0, 1.0), |k| k.span);
        let say = |p: &Element| -> Option<f64> {
            let value = match p.is("value") {
                Some(on) if p.name == "BoolPoint" => f64::from(u8::from(on)),
                _ => p.number("value")?,
            };
            Some(match target {
                _ if level => decibels(value, unit),
                AutomationTarget::TrackPan => self::place(value, whole),
                AutomationTarget::PluginBypass { .. } => 1.0 - value,
                _ if message.is_some() => {
                    let m = message?;
                    let (least, most) = m.range();
                    match unit {
                        Kind::Normalized => least + value * (most - least),
                        Kind::Percent => least + value / 100.0 * (most - least),
                        _ => value,
                    }
                }
                _ => value,
            })
        };
        let mut points: Vec<Breakpoint> = Vec::new();
        for p in e.children.iter().filter(|p| p.name.ends_with("Point")) {
            let (Some(at), Some(value)) = (p.number("time"), say(p)) else {
                continue;
            };
            let at = self.beat(frame, at);
            if window.is_some_and(|w| at < w.0 - 1e-6 || at > w.1 + 1e-6) {
                continue;
            }
            let straight = p.get("interpolation") == Some("linear") && p.name == "RealPoint";
            let interp = if straight { Interp::Linear } else { Interp::Hold };
            let here = Breakpoint::new(MusicalTime::from_beats(at.max(0.0)), value, interp);
            if let Some(last) = points.last().filter(|l| level && l.interp == Interp::Linear) {
                points.extend(between(*last, here));
            }
            points.push(here);
        }
        let (Some(first), Some(t)) = (points.first().map(|p| p.value), self.at(place)) else {
            return;
        };
        // Another clip of the same, or the same said twice.
        if let Some(lane) = t.lanes.iter_mut().find(|l| l.target == target) {
            points.into_iter().for_each(|p| {
                lane.curve.put(p);
            });
            return;
        }
        let id = self.ids.lane();
        let mut lane = AutomationLane::new(id, target, first);
        if target.needs_scale() {
            lane = lane.scaled(Scale::new(whole.0, whole.1));
        }
        for mut p in points {
            p.value = lane.clamp(p.value);
            lane.curve.put(p);
        }
        if let Some(t) = self.at(place) {
            t.lanes.push(lane);
        }
    }

    /// Clips that are not in the song but there to be launched have no place here.
    fn launcher(&mut self, root: &Element) {
        let count = |e: &Element| {
            fn all(e: &Element) -> usize {
                let here = usize::from(e.name == "ClipSlot" && e.child("Clip").is_some());
                here + e.children.iter().map(all).sum::<usize>()
            }
            all(e)
        };
        let waiting = root.child("Scenes").map_or(0, count);
        if waiting > 0 {
            self.found.missing.push(format!("{waiting} clip(s) of the launcher"));
        }
    }
}

/// Where the master is, among the tracks.
const MASTER: usize = usize::MAX;

struct Clipped<'a> {
    window: (f64, f64),
    leaves: Vec<Leaf<'a>>,
}

/// Which moment of a recording is heard at which time of its clip, in order: both go on at
/// the same pace before the first and after the last of them.
struct Moments(Vec<(f64, f64)>);

impl Moments {
    fn of(l: &Leaf<'_>) -> Self {
        let all = l.warps.map_or(&[][..], |w| &w.children);
        let mut out: Vec<(f64, f64)> = all
            .iter()
            .filter(|w| w.name == "Warp")
            .filter_map(|w| Some((w.number("time")?, w.number("contentTime")?)))
            .collect();
        out.sort_by(|a, b| a.0.total_cmp(&b.0));
        out.dedup_by(|b, a| b.0 - a.0 < 1e-6 || b.1 - a.1 < 1e-6);
        Self(out)
    }

    fn across(&self, x: f64, way: impl Fn(&(f64, f64)) -> (f64, f64)) -> f64 {
        let all = &self.0;
        let (Some(first), true) = (all.first(), all.len() > 1) else {
            // One is where they meet, and none is that they begin together.
            return all.first().map_or(x, |p| x - way(p).0 + way(p).1);
        };
        let _ = first;
        let next = all.partition_point(|p| way(p).0 <= x).clamp(1, all.len() - 1);
        let (a, b) = (way(&all[next - 1]), way(&all[next]));
        a.1 + (x - a.0) / (b.0 - a.0) * (b.1 - a.1)
    }

    fn played(&self, at: f64) -> f64 {
        self.across(at, |p| *p)
    }

    fn there(&self, played: f64) -> f64 {
        self.across(played, |p| (p.1, p.0))
    }
}

/// What is between two points of a fader that goes straight by its factor and not by its
/// decibels, where that is another way.
fn between(a: Breakpoint, b: Breakpoint) -> Vec<Breakpoint> {
    let factor = |db: f64| if db <= GAIN_OFF { 0.0 } else { 10f64.powf(db / 20.0) };
    let (x, y) = (factor(a.value), factor(b.value));
    let on = |u: f64| decibels(x + (y - x) * u, Kind::Linear);
    if (on(0.5) - (a.value + b.value) / 2.0).abs() < NEAR {
        return Vec::new();
    }
    let long = (b.at - a.at).0;
    let step = |k: i64| {
        let at = a.at + MusicalTime(long * k / 16);
        Breakpoint::new(at, on(k as f64 / 16.0), Interp::Linear)
    };
    (1..16).map(step).collect()
}
