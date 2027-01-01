//! **What is in a graph and where**: the boxes, the wires between them, and the
//! gaps an effect can be put in, all worked out from the document.
//!
//! Nothing here is kept, and nothing about it is saved. The effects of a channel
//! are one list ([`applause_model::split`]), its output and sends are its own,
//! and a graph is what those say, laid out afresh each time it is drawn. So it
//! cannot disagree with the mixer, and an edit made in it is an edit of the list.

use std::collections::HashMap;

use applause_edit::ops::plugins::Dest;
use applause_model::document::Document;
use applause_model::ids::TrackId;
use applause_model::plugin::{PluginInstance, PluginSlot};
use applause_model::routing::{Route, Send};
use applause_model::split::Within;
use applause_model::track::{Track, TrackKind};
use egui::{pos2, vec2, Color32, Pos2, Rect, Vec2};

use crate::theme;
use crate::visualiser::colour_of;

/// A plugin, a fader: something the sound goes through.
const NODE: Vec2 = vec2(108.0, 40.0);
/// Where it comes from or goes to.
const CHIP: Vec2 = vec2(108.0, 30.0);
/// The name of a part of a split.
const PART: Vec2 = vec2(54.0, 20.0);
/// What works a plugin from the side, under it.
const KEY: Vec2 = vec2(96.0, 18.0);
/// A channel in the graph of the project.
const CHANNEL: Vec2 = vec2(156.0, 44.0);
/// Between a box and the next, which is where the gaps are.
const GAP: f32 = 28.0;
/// Between boxes over one another.
const APART: f32 = 12.0;
/// Between a plugin and what works it from the side.
const UNDER: f32 = 14.0;
/// How far under the output of a channel its sends leave it.
const SENDS: f32 = 14.0;
/// Between the columns of the project.
const COLUMN: f32 = 96.0;
/// What a wire passing through a column has kept for it there.
const PASSING: f32 = 14.0;

/// What a box is.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum What {
    /// The notes of the channel itself.
    Notes,
    /// Its recordings, and its input.
    Audio,
    /// Nothing arrives.
    Nothing,
    /// Another channel, whose sound arrives: by its output, or by a send.
    From { track: TrackId, send: bool },
    /// Another channel, listened to by the plugin over it.
    Key { track: TrackId, slot: PluginSlot },
    /// The trim and the polarity.
    Trim,
    Plugin(PluginSlot),
    Part(Within),
    /// Where the parts of the split at this place in the list meet again.
    Join(usize),
    Shelves,
    Fader,
    /// Where the channel goes.
    To(Route),
    Send(TrackId),
    /// What the master goes to.
    Out,
    /// In the graph of the project, a channel.
    Channel(TrackId),
}

/// A box.
#[derive(Clone, PartialEq, Debug)]
pub struct Node {
    pub what: What,
    pub rect: Rect,
    pub name: String,
    /// The line under the name.
    pub under: String,
    /// In whose colour, for one that is a channel or a part.
    pub colour: Option<Color32>,
    /// Sound goes through it.
    pub on: bool,
}

/// What a wire carries.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Carries {
    Notes,
    Sound,
    /// A copy at a level of its own.
    Send,
    /// Sound that is listened to and not heard.
    Key,
}

/// What is said of a wire from an instrument to a channel that has one of its outputs.
const HEARD: &str = "output";

#[derive(Clone, PartialEq, Debug)]
pub struct Wire {
    /// The corners it goes by, in pairs: straight from the first of a pair to
    /// the second, and in a curve to the next pair.
    pub via: Vec<Pos2>,
    pub carries: Carries,
    pub on: bool,
    pub colour: Option<Color32>,
    /// The channels at its ends, in the graph of the project.
    pub ends: Option<(TrackId, TrackId)>,
    /// It is where several go by together, so nobody's in particular.
    pub shared: bool,
    pub says: String,
}

/// Somewhere in a chain an effect can be put.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Gap {
    pub at: Pos2,
    pub within: Option<Within>,
    /// How many of those in the same chain are before it.
    pub nth: usize,
    /// It is for effects for notes, and else for those for sound.
    pub notes: bool,
    /// The end of a chain, where one is most often added.
    pub last: bool,
}

impl Gap {
    pub fn dest(&self, t: &Track) -> Dest {
        match self.within {
            Some(w) => Dest::In(w, self.nth),
            None => Dest::Before(t.row_of(None).nth(self.nth).unwrap_or(t.fx.len())),
        }
    }
}

/// Where the wires leave the box of a channel in the graph of the project: its
/// output, and under that its sends.
pub fn ports(channel: Rect) -> [Pos2; 2] {
    let at = channel.right_center();
    [at, at + vec2(0.0, SENDS)]
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Plan {
    pub nodes: Vec<Node>,
    pub wires: Vec<Wire>,
    pub gaps: Vec<Gap>,
}

impl Plan {
    pub fn bounds(&self) -> Rect {
        self.nodes.iter().fold(Rect::NOTHING, |all, n| all.union(n.rect))
    }

    pub fn node(&self, what: What) -> Option<&Node> {
        self.nodes.iter().find(|n| n.what == what)
    }

    /// A box with its left side at `x` and its middle at `y`; where it ends.
    fn put(&mut self, what: What, size: Vec2, x: f32, y: f32, name: impl Into<String>) -> &mut Node {
        let rect = Rect::from_min_size(pos2(x, y - size.y * 0.5), size);
        let (name, under) = (name.into(), String::new());
        self.nodes.push(Node { what, rect, name, under, colour: None, on: true });
        self.nodes.last_mut().expect("just put there")
    }

    fn wire(&mut self, via: Vec<Pos2>, carries: Carries, on: bool) -> &mut Wire {
        let says = String::new();
        self.wires.push(Wire { via, carries, on, colour: None, ends: None, shared: false, says });
        self.wires.last_mut().expect("just put there")
    }

    /// Everything that goes on the way from left to right along `y`.
    fn along(&mut self, from: f32, to: f32, y: f32, carries: Carries, on: bool) -> &mut Wire {
        self.wire(vec![pos2(from, y), pos2(to, y)], carries, on)
    }
}

fn db(level: f32) -> String {
    format!("{} dB", applause_model::automation::db_text(f64::from(level)))
}

fn name_of(doc: &Document, id: TrackId) -> String {
    doc.track(id).map_or_else(|| "?".into(), |t| t.name.clone())
}

/// What is said under the name of a plugin.
fn about(p: &PluginInstance) -> String {
    match (p.bypass, crate::plate::oversampled(p)) {
        (true, _) => "off".into(),
        (_, Some(how)) => how,
        _ => String::new(),
    }
}

// -- one channel -----------------------------------------------------------

/// The channel `id` from what arrives to where it goes. Empty if there is none.
pub fn channel(doc: &Document, id: TrackId) -> Plan {
    let mut plan = Plan::default();
    let Some(t) = doc.track(id) else {
        return plan;
    };
    let master = id == TrackId::MASTER;
    let here = if master { Route::Master } else { Route::Track(id) };
    let (shapers, effects): (Vec<usize>, Vec<usize>) =
        t.row_of(None).partition(|i| t.fx[*i].plugin.shapes_notes());
    let notes = t.instrument.is_some() || t.kind == TrackKind::Midi;

    // What arrives, over one another: its own first, and then the others'.
    let mut own = Vec::new();
    if notes {
        own.push((What::Notes, "Notes"));
    }
    if t.kind == TrackKind::Audio && !master || !t.audio_clips.is_empty() {
        own.push((What::Audio, "Recordings and input"));
    }
    let feeds: Vec<(TrackId, bool, String)> = arrivals(doc, here);
    if own.is_empty() && feeds.is_empty() {
        own.push((What::Nothing, "Nothing arrives yet"));
    }
    let step = CHIP.y + APART;
    // Notes are on the line of the chain. Sound for a chain without them is
    // spread either side of it, and else goes under what is done to the notes.
    let sounds = own.len() + feeds.len() - usize::from(notes);
    let first = match notes {
        true => NODE.y * 0.5 + APART + CHIP.y * 0.5,
        false => (sounds as f32 - 1.0) * -0.5 * step,
    };
    let mut row = 0;
    let mut arriving = Vec::new();
    let mut place = |plan: &mut Plan, what, name: String, under: String, colour, on| {
        let y = match what {
            What::Notes => 0.0,
            _ => {
                row += 1;
                first + (row - 1) as f32 * step
            }
        };
        let node = plan.put(what, CHIP, 0.0, y, name);
        (node.under, node.colour, node.on) = (under, colour, on);
        if !matches!(what, What::Notes | What::Nothing) {
            arriving.push((y, colour, on, matches!(what, What::From { send: true, .. })));
        }
    };
    for (what, name) in own {
        place(&mut plan, what, name.into(), String::new(), None, what != What::Nothing);
    }
    for (track, send, under) in feeds {
        let on = doc.track(track).is_some_and(|t| !t.mute);
        let colour = Some(colour_of(doc, track));
        place(&mut plan, What::From { track, send }, name_of(doc, track), under, colour, on);
    }

    // The notes, and what is done to them.
    let mut x = CHIP.x;
    if notes {
        for i in shapers.iter().copied() {
            plan.along(x, x + GAP, 0.0, Carries::Notes, true);
            plan.gap(x + GAP * 0.5, 0.0, (None, nth(t, i)), true, false);
            x = plan.plugin(doc, t, PluginSlot::Fx(i), x + GAP, 0.0, true);
        }
        let at = shapers.last().map_or(0, |i| nth(t, *i) + 1);
        plan.along(x, x + GAP, 0.0, Carries::Notes, true);
        plan.gap(x + GAP * 0.5, 0.0, (None, at), true, false);
        x += GAP;
    }
    // The sound that arrives, through the trim if that does anything.
    let trimmed = t.input_trim_db != 0.0 || t.polarity;
    if !arriving.is_empty() || !notes {
        let y = if notes { first } else { 0.0 };
        let bend = x.max(CHIP.x);
        if trimmed {
            let turned = if t.polarity { ", turned over" } else { "" };
            let node = plan.put(What::Trim, CHIP, bend + GAP, y, "Input");
            node.under = db(t.input_trim_db) + turned;
        }
        let to = if trimmed || !notes { bend + GAP } else { x };
        let from = if trimmed || !notes { bend } else { bend - GAP };
        let all = match arriving.is_empty() {
            true => vec![(0.0, None, false, false)],
            false => arriving,
        };
        for (at, colour, on, send) in all {
            let via = vec![pos2(CHIP.x, at), pos2(from, at), pos2(to, y), pos2(to, y)];
            let carries = if send { Carries::Send } else { Carries::Sound };
            plan.wire(via, carries, on).colour = colour;
        }
        x = to;
        if trimmed {
            let end = bend + GAP + CHIP.x;
            let via = vec![pos2(end, y), pos2(end, y), pos2(end + GAP, 0.0), pos2(end + GAP, 0.0)];
            plan.wire(via, Carries::Sound, true);
            if notes {
                plan.along(bend, end + GAP, 0.0, Carries::Notes, true);
            }
            x = end + GAP;
        }
    }
    if notes {
        x = match &t.instrument {
            Some(_) => plan.plugin(doc, t, PluginSlot::Instrument, x, 0.0, true),
            None => {
                let node = plan.put(What::Plugin(PluginSlot::Instrument), NODE, x, 0.0, "+ instrument");
                (node.under, node.on) = ("nothing plays the notes".into(), false);
                node.rect.max.x
            }
        };
        plan.along(x, x + GAP, 0.0, Carries::Sound, true);
        x += GAP;
    }

    // The chain. `x` is where the wire into it ends.
    x = plan.chain(doc, t, None, &effects, x, 0.0, true);
    if !t.shelves.is_flat() {
        let said = format!("low {}, high {}", signed(t.shelves.low_db), signed(t.shelves.high_db));
        let node = plan.put(What::Shelves, NODE, x, 0.0, "Shelves");
        (node.under, x) = (said, node.rect.max.x);
        plan.along(x, x + GAP, 0.0, Carries::Sound, true);
        x += GAP;
    }
    let tap = x - GAP * 0.5;
    let silenced = doc.silenced_by_solo().contains(&id);
    let on = !t.mute && !silenced;
    let node = plan.put(What::Fader, NODE, x, 0.0, "Fader");
    node.on = on;
    node.under = match (t.mute, silenced, t.vca) {
        (true, ..) => format!("{}, muted", db(t.gain_db)),
        (_, true, _) => "silent: another is soloed".into(),
        (.., Some(vca)) => format!("{}, with {}", db(t.gain_db), name_of(doc, vca)),
        _ => format!("{}{}", db(t.gain_db), panned(t.pan)),
    };
    let left = x;
    x = node.rect.max.x;
    let to = x + GAP * 1.6;
    let (what, name, colour) = match (master, t.route) {
        (true, _) => (What::Out, "What you hear".into(), None),
        _ if !t.in_song() => (What::Out, crate::mixer::past_the_song(t).unwrap_or_default(), None),
        (_, Route::Master) => (What::To(Route::Master), "Master".into(), Some(theme::lane_curve())),
        (_, Route::Track(d)) => (What::To(t.route), name_of(doc, d), Some(colour_of(doc, d))),
    };
    let node = plan.put(what, CHIP, to, 0.0, name);
    node.colour = colour;
    plan.along(x, to, 0.0, Carries::Sound, on);

    // Those from before the fader go under it, so they are the lowest.
    let (pre, post): (Vec<&Send>, Vec<&Send>) = t.sends.iter().partition(|s| s.pre);
    let mut y = NODE.y * 0.5 + APART - step + CHIP.y * 0.5;
    for s in post.into_iter().chain(pre) {
        y += step;
        let node = plan.put(What::Send(s.dest), CHIP, to, y, name_of(doc, s.dest));
        node.colour = Some(colour_of(doc, s.dest));
        node.under = match s.pre {
            true => format!("{}, pre-fader", db(s.level_db)),
            false => db(s.level_db),
        };
        let from = if s.pre { tap } else { x };
        let bend = if s.pre { left + GAP * 0.6 } else { to - GAP * 0.3 };
        let via = vec![pos2(from, 0.0), pos2(from, 0.0), pos2(bend, y), pos2(to, y)];
        let wire = plan.wire(via, Carries::Send, on);
        wire.says = db(s.level_db);
    }
    plan
}

/// What arrives at `here` from other channels: whose, whether by a send, and
/// what there is to say about it.
fn arrivals(doc: &Document, here: Route) -> Vec<(TrackId, bool, String)> {
    let mut out = Vec::new();
    for t in &doc.tracks {
        if t.route == here && t.in_song() {
            out.push((t.id, false, String::new()));
        }
        for s in t.sends.iter().filter(|s| here == Route::Track(s.dest)) {
            out.push((t.id, true, format!("send, {}", db(s.level_db))));
        }
    }
    out
}

/// How many of its own chain are before the effect at `at`.
fn nth(t: &Track, at: usize) -> usize {
    let within = t.fx.get(at).and_then(|p| p.within);
    t.row_of(within).take_while(|i| *i < at).count()
}

fn signed(db: f32) -> String {
    match db {
        0.0 => "0".into(),
        db => format!("{db:+.1}"),
    }
}

fn panned(pan: f32) -> String {
    match (pan * 100.0).round() as i32 {
        0 => String::new(),
        n if n < 0 => format!(", {}% left", -n),
        n => format!(", {n}% right"),
    }
}

/// The parts of the split `p` of `t` that there is something to draw of: those
/// it has, and those it has no more but that something is still on.
fn parts(t: &Track, p: &PluginInstance) -> Vec<(Within, Option<&'static str>)> {
    let all = (0..p.plugin.parts() as u8).map(|part| Within { split: p.id, part });
    all.map(|w| (w, crate::faces::split::part_name(p, w.part)))
        .filter(|(w, name)| name.is_some() || t.row_of(Some(*w)).next().is_some())
        .collect()
}

/// How far a chain reaches up from its line, which is as far as down.
fn reach(t: &Track, within: Option<Within>) -> f32 {
    let all = t.row_of(within).map(|i| {
        let p = &t.fx[i];
        let own = NODE.y * 0.5 + if p.sidechain.is_some() { UNDER + KEY.y } else { 0.0 };
        match p.plugin.parts() {
            0 => own,
            _ => own.max(lanes(t, p).1 * 0.5),
        }
    });
    all.fold(NODE.y * 0.5, f32::max)
}

/// How high the line of each part of a split is over the top of them all, and
/// how high they are together. One that is switched off has a line over them for
/// the sound to pass by on.
fn lanes(t: &Track, p: &PluginInstance) -> (Vec<f32>, f32) {
    let mut y = if p.bypass { APART * 2.0 } else { 0.0 };
    let mut out = Vec::new();
    for (w, _) in parts(t, p) {
        let reach = reach(t, Some(w));
        out.push(y + reach);
        y += 2.0 * reach + APART;
    }
    (out, y - APART)
}

impl Plan {
    fn gap(&mut self, x: f32, y: f32, (within, nth): (Option<Within>, usize), notes: bool, last: bool) {
        self.gaps.push(Gap { at: pos2(x, y), within, nth, notes, last });
    }

    /// The plugin in `slot` at `x`, with what works it from the side; where it
    /// ends.
    fn plugin(&mut self, doc: &Document, t: &Track, slot: PluginSlot, x: f32, y: f32, on: bool) -> f32 {
        let Some(p) = t.slot(slot) else { return x };
        let node = self.put(What::Plugin(slot), NODE, x, y, crate::rack::name(p));
        (node.under, node.on) = (about(p), on && !p.bypass);
        let rect = node.rect;
        if let Some(track) = p.sidechain {
            let at = rect.max.y + UNDER + KEY.y * 0.5;
            let x = rect.center().x;
            let what = What::Key { track, slot };
            let node = self.put(what, KEY, x - KEY.x * 0.5, at, name_of(doc, track));
            node.colour = Some(colour_of(doc, track));
            let via = vec![pos2(x, rect.max.y + UNDER), pos2(x, rect.max.y)];
            self.wire(via, Carries::Key, on && !p.bypass);
        }
        rect.max.x
    }

    /// The effects at `all` of the list, which are those right in `within`, one
    /// after another along `y`. A wire ends at `x` and the last one goes on to
    /// where this says.
    #[allow(clippy::too_many_arguments)]
    fn chain(
        &mut self,
        doc: &Document,
        t: &Track,
        within: Option<Within>,
        all: &[usize],
        mut x: f32,
        y: f32,
        on: bool,
    ) -> f32 {
        let colour = within.map(|w| crate::faces::split::part_colour(w.part));
        for &i in all {
            self.gap(x - GAP * 0.5, y, (within, nth(t, i)), false, false);
            x = self.plugin(doc, t, PluginSlot::Fx(i), x, y, on);
            if t.fx[i].plugin.parts() > 0 {
                x = self.split(doc, t, i, x, y, on);
            }
            self.along(x, x + GAP, y, Carries::Sound, on).colour = colour;
            x += GAP;
        }
        let nth = t.row_of(within).count();
        self.gap(x - GAP * 0.5, y, (within, nth), false, true);
        x
    }

    /// The parts of the split at `at`, each with its chain, and where they meet.
    fn split(&mut self, doc: &Document, t: &Track, at: usize, x: f32, y: f32, on: bool) -> f32 {
        let p = &t.fx[at];
        let (lines, high) = lanes(t, p);
        let top = y - high * 0.5;
        let start = x + GAP;
        let mut ends = Vec::new();
        for ((w, name), line) in parts(t, p).into_iter().zip(lines) {
            let line = top + line;
            let heard = on && !p.bypass && crate::faces::split::part_heard(p, w.part);
            let via = vec![pos2(x, y), pos2(x, y), pos2(start, line), pos2(start, line)];
            let colour = Some(crate::faces::split::part_colour(w.part));
            self.wire(via, Carries::Sound, heard).colour = colour;
            let called = name.map_or_else(|| format!("Part {}", w.part + 1), String::from);
            let node = self.put(What::Part(w), PART, start, line, called);
            (node.colour, node.on) = (colour, heard);
            let from = start + PART.x;
            self.along(from, from + GAP, line, Carries::Sound, heard).colour = colour;
            let all: Vec<usize> = t.row_of(Some(w)).collect();
            let end = self.chain(doc, t, Some(w), &all, from + GAP, line, heard);
            ends.push((end, line, heard, colour));
        }
        let far = ends.iter().map(|e| e.0).fold(start, f32::max);
        let join = far + GAP * 0.7;
        for (end, line, heard, colour) in ends {
            let via = vec![pos2(end, line), pos2(far, line), pos2(join, y), pos2(join, y)];
            self.wire(via, Carries::Sound, heard).colour = colour;
        }
        if p.bypass {
            let via = vec![pos2(x, y), pos2(x, y), pos2(start, top), pos2(far, top), pos2(join, y), pos2(join, y)];
            self.wire(via, Carries::Sound, on);
        }
        let node = self.put(What::Join(at), vec2(8.0, 8.0), join, y, "");
        node.on = on;
        node.rect.max.x
    }
}

// -- the whole project -----------------------------------------------------

/// Every channel, and where each goes: those nothing arrives at on the left in
/// the order of the mixer, then the buses, each right of all that feeds it, and
/// the master last.
pub fn project(doc: &Document) -> Plan {
    let mut plan = Plan::default();
    let n = doc.tracks.len();
    let place: HashMap<TrackId, usize> = doc.tracks.iter().enumerate().map(|(i, t)| (t.id, i)).collect();
    // Where each goes, the master being after the last, and what it says.
    let edges: Vec<(usize, usize, Carries, String)> = (doc.tracks.iter().enumerate())
        .flat_map(|(i, t)| {
            let to = match t.route {
                _ if !t.in_song() => None,
                Route::Master => Some(n),
                Route::Track(d) => place.get(&d).copied(),
            };
            let main = to.map(|to| (i, to, Carries::Sound, String::new()));
            let sends = t.sends.iter().filter_map(|s| {
                let pre = if s.pre { ", pre" } else { "" };
                Some((i, *place.get(&s.dest)?, Carries::Send, db(s.level_db) + pre))
            });
            let hears = t.hears.and_then(|of| {
                Some((*place.get(&of.track)?, i, Carries::Sound, HEARD.to_string()))
            });
            main.into_iter().chain(sends).chain(hears).collect::<Vec<_>>()
        })
        .collect();

    // A column is one more than the last of those that feed it. There are no
    // rings, so it settles in as many goes as the longest way is long.
    let mut column = vec![0usize; n + 1];
    for _ in 0..n {
        let mut same = true;
        for (from, to, ..) in &edges {
            if column[*to] <= column[*from] {
                column[*to] = column[*from] + 1;
                same = false;
            }
        }
        if same {
            break;
        }
    }
    let most = column.iter().copied().max().unwrap_or(0);
    column[n] = most;
    // A bus may be as far right as anything on its own, and the master is alone.
    if column[..n].contains(&most) && n > 0 {
        column[n] = most + 1;
    }
    let last = column[n];

    // What is in a column, top to bottom: a channel, or the wires on the way to
    // one further on, which go by together.
    #[derive(Clone, Copy, PartialEq, Eq, Hash)]
    enum Cell {
        Channel(usize),
        Passing(usize),
    }
    let mut heights: HashMap<(usize, Cell), f32> = HashMap::new();
    let mut y = 0.0;
    for i in (0..n).filter(|i| column[*i] == 0) {
        heights.insert((0, Cell::Channel(i)), y);
        y += CHANNEL.y + APART;
    }
    for c in 1..=last {
        // Each at the middle of what feeds it, and then moved off the others.
        let mut fed: HashMap<Cell, Vec<f32>> = HashMap::new();
        for (from, to, ..) in &edges {
            if column[*from] >= c || column[*to] < c {
                continue;
            }
            let was = match column[*from] == c - 1 {
                true => Cell::Channel(*from),
                false => Cell::Passing(*to),
            };
            let now = match column[*to] == c {
                true => Cell::Channel(*to),
                false => Cell::Passing(*to),
            };
            fed.entry(now).or_default().push(heights[&(c - 1, was)]);
        }
        if c == last {
            fed.entry(Cell::Channel(n)).or_default();
        }
        let mut cells: Vec<(f32, Cell)> = fed
            .into_iter()
            .map(|(cell, all)| (all.iter().sum::<f32>() / all.len().max(1) as f32, cell))
            .collect();
        let order = |cell: &Cell| match cell {
            Cell::Channel(i) => (*i, 0),
            Cell::Passing(i) => (*i, 1),
        };
        cells.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| order(&a.1).cmp(&order(&b.1))));
        let high = |cell: &Cell| match cell {
            Cell::Channel(_) => CHANNEL.y + APART,
            Cell::Passing(_) => PASSING,
        };
        let wanted: f32 = cells.iter().map(|(y, _)| y).sum();
        let mut under = f32::NEG_INFINITY;
        for (y, cell) in &mut cells {
            let half = high(cell) * 0.5;
            *y = y.max(under + half);
            under = *y + half;
        }
        let got: f32 = cells.iter().map(|(y, _)| y).sum();
        let back = (got - wanted) / cells.len().max(1) as f32;
        for (y, cell) in cells {
            heights.insert((c, cell), y - back);
        }
    }

    let x = |c: usize| c as f32 * (CHANNEL.x + COLUMN);
    let silenced = doc.silenced_by_solo();
    let all = doc.tracks.iter().chain(std::iter::once(&doc.master.strip));
    for (i, t) in all.enumerate() {
        let y = heights.get(&(column[i], Cell::Channel(i))).copied().unwrap_or(0.0);
        let node = plan.put(What::Channel(t.id), CHANNEL, x(column[i]), y, &t.name);
        node.colour = Some(colour_of(doc, t.id));
        node.on = !t.mute && !silenced.contains(&t.id);
        node.under = holds(t);
    }
    // How many go by together to each: what they share is in no one's colour.
    let mut together = vec![0; n + 1];
    for (from, to, ..) in &edges {
        together[*to] += usize::from(column[*to] > column[*from] + 1);
    }
    for (from, to, carries, says) in edges {
        let (a, b) = (column[from], column[to]);
        let mut start = pos2(x(a) + CHANNEL.x, heights[&(a, Cell::Channel(from))]);
        if carries == Carries::Send {
            start.y += SENDS;
        }
        let mut via = vec![start, start];
        for c in a + 1..b {
            let y = heights[&(c, Cell::Passing(to))];
            via.extend([pos2(x(c), y), pos2(x(c) + CHANNEL.x, y)]);
        }
        let end = pos2(x(b), heights[&(b, Cell::Channel(to))]);
        via.extend([end, end]);
        let on = plan.nodes[from].on;
        let ids = (plan.nodes[from].what, plan.nodes[to].what);
        let colour = plan.nodes[from].colour;
        let ends = match ids {
            // Nothing to be pulled somewhere else.
            _ if says == HEARD => None,
            (What::Channel(a), What::Channel(b)) => Some((a, b)),
            _ => None,
        };
        if b > a + 1 && together[to] > 1 {
            let trunk = plan.wire(via[2..].to_vec(), Carries::Sound, on);
            (trunk.ends, trunk.shared) = (ends, true);
            via.truncate(3);
            via.push(via[2]);
        }
        let wire = plan.wire(via, carries, on);
        (wire.colour, wire.says, wire.ends) = (colour, says, ends);
    }
    // What is silent is under what is not, where they go by together.
    plan.wires.sort_by_key(|w| w.on);
    // One channel listening to another is no part of the order: what works a
    // compressor may be anywhere, itself included.
    let mut beside = 0.0;
    for (i, t) in doc.strips().enumerate() {
        let mut keys: Vec<TrackId> =
            t.instrument.iter().chain(&t.fx).filter_map(|p| p.sidechain).collect();
        keys.sort_unstable();
        keys.dedup();
        for key in keys {
            let Some(from) = place.get(&key).copied().filter(|from| *from != i) else {
                continue;
            };
            let (a, b) = (plan.nodes[from].rect, plan.nodes[i].rect);
            let (from, to) = (a.center_bottom(), b.center_bottom());
            let low = from.y.max(to.y) + 16.0;
            let via = match from.x == to.x {
                // Down the left of a column, where there are no wires.
                true => {
                    let (from, to) = (a.left_center(), b.left_center());
                    let out = from.x - 26.0 - beside;
                    beside += 7.0;
                    vec![from, from, pos2(out, from.y), pos2(out, to.y), to, to]
                }
                false => vec![from, from, pos2(from.x, low), pos2(to.x, low), to, to],
            };
            let wire = plan.wire(via, Carries::Key, true);
            wire.colour = Some(colour_of(doc, key));
            wire.ends = Some((key, t.id));
        }
    }
    plan
}

/// What a channel has on it, in a line.
fn holds(t: &Track) -> String {
    let all = t.instrument.iter().chain(&t.fx);
    let names: Vec<String> = all.filter(|p| !p.bypass).map(crate::rack::name).collect();
    match names.is_empty() {
        true => "no plugins".into(),
        false => names.join(", "),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_model::ids::ProcessorId;
    use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef};
    use applause_model::routing::RoutingCommand;
    use applause_model::track::TrackCommand;

    const T: TrackId = TrackId(1);
    const BUS: TrackId = TrackId(2);

    fn doc() -> Document {
        let mut d = Document::default();
        for (id, kind) in [(1, TrackKind::Audio), (2, TrackKind::Bus), (3, TrackKind::Midi)] {
            d.apply(TrackCommand::Add { id: TrackId(id), kind, name: format!("t{id}") });
        }
        d.apply(RoutingCommand::SetRoute { id: TrackId(3), route: Route::Track(BUS) });
        d.apply(RoutingCommand::AddSend { id: T, dest: BUS, level_db: -6.0, pre: true });
        d
    }

    /// A gain, a split with a delay on its high band, and a gain.
    fn split() -> Document {
        let mut d = doc();
        use BuiltinId::{Delay, Gain, Split};
        for (i, plugin) in [Gain, Split, Delay, Gain].into_iter().enumerate() {
            let (slot, id) = (PluginSlot::Fx(i), ProcessorId(10 + i as u64));
            d.apply(PluginCommand::Insert { track: T, slot, id, plugin: PluginRef::Builtin(plugin) });
        }
        let within = Some(HIGH);
        d.apply(PluginCommand::PlaceFx { track: T, from: 2, within, to: 0 });
        d
    }

    const HIGH: Within = Within { split: ProcessorId(11), part: 1 };
    const LOW: Within = Within { part: 0, ..HIGH };

    /// Nothing is drawn over anything else.
    fn apart(plan: &Plan) {
        for (i, a) in plan.nodes.iter().enumerate() {
            for b in &plan.nodes[i + 1..] {
                let over = a.rect.shrink(0.5).intersects(b.rect.shrink(0.5));
                assert!(!over, "{:?} is over {:?}", a.what, b.what);
            }
        }
    }

    #[test]
    fn a_split_opens_into_its_parts_and_they_meet_again() {
        let d = split();
        let plan = channel(&d, T);
        apart(&plan);
        let at = |what| plan.node(what).unwrap_or_else(|| panic!("no {what:?}")).rect;
        let fx = |i| at(What::Plugin(PluginSlot::Fx(i)));
        let (low, high) = (at(What::Part(LOW)), at(What::Part(HIGH)));
        assert!(low.max.y < high.min.y && low.min.x > fx(1).max.x);
        assert_eq!(fx(2).center().y, high.center().y);
        assert!(at(What::Join(1)).min.x > fx(2).max.x);
        assert!(fx(3).min.x > at(What::Join(1)).max.x);
        assert_eq!(fx(0).center().y, fx(3).center().y);
        assert!(plan.wires.iter().all(|w| w.via.len() % 2 == 0));
    }

    #[test]
    fn every_place_in_every_chain_has_a_gap() {
        let d = split();
        let t = d.track(T).unwrap();
        let plan = channel(&d, T);
        let gaps: Vec<_> = plan.gaps.iter().map(|g| (g.within, g.nth, g.last)).collect();
        let on = |w: Option<Within>, n, last| (w, n, last);
        assert_eq!(gaps, [
            on(None, 0, false),
            on(None, 1, false),
            on(Some(LOW), 0, true),
            on(Some(HIGH), 0, false),
            on(Some(HIGH), 1, true),
            on(None, 2, false),
            on(None, 3, true),
        ]);
        let dests: Vec<_> = plan.gaps.iter().map(|g| g.dest(t)).collect();
        assert_eq!(dests[1], Dest::Before(1));
        assert_eq!(dests[5], Dest::Before(3));
        assert_eq!(dests[6], Dest::Before(4));
        assert_eq!(dests[4], Dest::In(HIGH, 1));
    }

    #[test]
    fn a_split_that_is_off_is_passed_by() {
        let mut d = split();
        d.apply(PluginCommand::SetBypass { track: T, slot: PluginSlot::Fx(1), bypass: true });
        let plan = channel(&d, T);
        apart(&plan);
        assert!(!plan.node(What::Part(HIGH)).unwrap().on);
        assert!(!plan.node(What::Plugin(PluginSlot::Fx(2))).unwrap().on);
        assert!(plan.node(What::Plugin(PluginSlot::Fx(3))).unwrap().on);
        assert_eq!(plan.wires.iter().filter(|w| w.via.len() == 6 && w.on).count(), 1);
    }

    #[test]
    fn a_bus_is_right_of_what_feeds_it_and_the_master_of_all() {
        let d = doc();
        let plan = project(&d);
        apart(&plan);
        let x = |id| plan.node(What::Channel(id)).unwrap().rect.min.x;
        assert_eq!(x(T), x(TrackId(3)));
        assert!(x(BUS) > x(T) && x(TrackId::MASTER) > x(BUS));
        let ends: Vec<_> = plan.wires.iter().map(|w| (w.ends.unwrap(), w.carries)).collect();
        assert_eq!(ends, [
            ((T, TrackId::MASTER), Carries::Sound),
            ((T, BUS), Carries::Send),
            ((BUS, TrackId::MASTER), Carries::Sound),
            ((TrackId(3), BUS), Carries::Sound),
        ]);
    }

    #[test]
    fn there_is_a_picture_of_anything() {
        apart(&project(&Document::default()));
        let mut d = split();
        for (source, slot) in [(TrackId(3), 1), (BUS, 2)] {
            d.apply(PluginCommand::SetSidechain { track: T, slot: PluginSlot::Fx(slot), source });
        }
        d.apply(TrackCommand::SetInputTrim { id: TrackId(3), db: 3.0 });
        d.apply(TrackCommand::SetInputTrim { id: T, db: 3.0 });
        for id in [T, BUS, TrackId(3), TrackId::MASTER] {
            let plan = channel(&d, id);
            apart(&plan);
            assert!(plan.node(What::Fader).is_some());
        }
        assert_eq!(channel(&d, TrackId(99)), Plan::default());
        assert!(project(&d).wires.iter().any(|w| w.carries == Carries::Key));
    }
}
