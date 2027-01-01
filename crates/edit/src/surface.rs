//! **A mixer with motor faders**, and what each thing on it is for.
//!
//! The boxes themselves, and the messages, are [`applause_session::surfaces`]'s. Here a fader
//! that is pushed is the same command the fader on the screen makes, so undo, a pass being
//! recorded and a ride being trimmed need to know nothing of it. And because these faders
//! move by themselves, one always stands where the song has it: what is put on a box each
//! time is worked out from the document alone ([`Surface::face`]), and what of that is new is
//! all that is sent.
//!
//! # Fingers
//!
//! A fader that says when it is touched is held for as long as it is, whether or not it moves:
//! a pass in Touch goes on until the finger is off. And a move from such a box with no finger
//! on it is the motor's own, and is not listened to. A box that cannot tell is taken to let go
//! [`HOLD`] ticks after the last move, as a knob is ([`crate::learn`]).

use applause_model::automation::{AutoMode, AutomationCommand, AutomationTarget, GAIN_OFF};
use applause_model::document::{Command, Document};
use applause_model::ids::{ProcessorId, TrackId};
use applause_model::plugin::PluginInstance;
use applause_model::routing::RoutingCommand;
use applause_model::track::{Shelf, Track, TrackCommand, TrackKind};
use applause_session::surfaces::desk::{self, button, Face, Heard, Ring, Tint, LETTERS, MASTER, STRIPS};
use applause_session::surfaces::Surfaces;
use applause_session::{ParamInfo, Session};
use applause_time::{MusicalTime, PPQN};

use crate::action::{Edit, Outcome, Request};
use crate::drive::{Done, Driver};
use crate::learn::HOLD;
use crate::ops::groups::Shown;

/// Ticks a number stays under a fader that was let go of.
const LINGERS: u32 = 60;
/// Ticks between two bars while Rewind or Fast Forward is held, and before the second.
const WIND: u32 = 6;
const WIND_AFTER: u32 = 24;
/// Ticks between two looks at the meters, which fall by themselves in between.
const METER: u32 = 3;
/// How much of its way one click of a dial is, and with Shift.
const CLICK: f64 = 0.01;
const FINE: f64 = 0.002;

/// What the dials are for.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Dials {
    #[default]
    Pan,
    Width,
    Shelf(Shelf),
    /// The sends that are at this place among each track's.
    Send(usize),
    /// The plugins of the selected track: one is pressed to have its parameters.
    Chain(usize),
    /// Those, from the one at this page on.
    Plugin(ProcessorId, usize),
}

/// Which strips there are.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum Only {
    #[default]
    Every,
    Kind(TrackKind),
}

/// Something a fader or a dial moves.
#[derive(Clone, Copy)]
struct Control<'a> {
    strip: &'a Track,
    target: AutomationTarget,
    /// What a plugin says of it.
    info: Option<&'a ParamInfo>,
}

impl Control<'_> {
    fn key(&self) -> (TrackId, AutomationTarget) {
        (self.strip.id, self.target)
    }

    fn value(&self, at: MusicalTime) -> f64 {
        let reads = self.strip.reads(self.target, at).map(|(v, _)| v);
        reads.or(self.info.map(|i| f64::from(i.value))).unwrap_or(0.0)
    }

    fn travel(&self, value: f64) -> f64 {
        match self.info {
            Some(info) => f64::from(info.travel(value as f32)),
            None => self.target.travel(value),
        }
    }

    fn at(&self, travel: f64) -> f64 {
        match (self.info, self.target) {
            (Some(info), _) => f64::from(info.at(travel as f32)),
            // A motor is not so fine that one could find these by hand.
            (None, AutomationTarget::TrackGain | AutomationTarget::SendLevel { .. }) => {
                let db = self.target.value(travel);
                if db.abs() < 0.15 { 0.0 } else { db }
            }
            _ => self.target.value(travel),
        }
    }

    /// Where `by` clicks of a dial take it from `value`.
    fn turned(&self, value: f64, by: i32, fine: bool) -> f64 {
        if let Some(info) = self.info {
            if !info.choices.is_empty() {
                let is = info.choices.iter().rposition(|(v, _)| f64::from(*v) <= value).unwrap_or(0);
                let to = is.saturating_add_signed(by as isize).min(info.choices.len() - 1);
                return f64::from(info.choices[to].0);
            }
            if info.stepped {
                return (value + f64::from(by)).clamp(f64::from(info.min), f64::from(info.max));
            }
        }
        let click = if fine { FINE } else { CLICK };
        let to = (self.travel(value) + f64::from(by) * click).clamp(0.0, 1.0);
        match self.target {
            // The middle is a place one wants to find again.
            AutomationTarget::TrackPan => (self.target.value(to) * 100.0).round() / 100.0,
            _ => self.at(to),
        }
    }

    /// What pressing the dial puts it back to.
    fn plain(&self) -> f64 {
        match (self.info, self.target) {
            (Some(info), _) => f64::from(info.default),
            (None, AutomationTarget::TrackWidth) => 1.0,
            _ => 0.0,
        }
    }

    fn text(&self, value: f64) -> String {
        if let Some(info) = self.info {
            return match info.choice_at(value as f32) {
                Some((_, name)) => short(name),
                None if info.stepped => format!("{value:.0}"),
                None => three(value),
            };
        }
        match self.target {
            AutomationTarget::TrackGain if value <= GAIN_OFF => "off".into(),
            AutomationTarget::TrackPan => match (value * 100.0).round() as i32 {
                0 => "C".into(),
                v if v < 0 => format!("L{}", -v),
                v => format!("R{v}"),
            },
            AutomationTarget::TrackWidth => format!("{:.0}%", value * 100.0),
            _ => format!("{value:+.1}"),
        }
    }

    fn ring(&self, value: f64) -> Ring {
        let at = self.travel(value) as f32;
        match (self.info, self.target) {
            (Some(info), _) if !info.choices.is_empty() => Ring::Dot(at),
            (_, AutomationTarget::TrackPan | AutomationTarget::TrackShelf { .. }) => Ring::Middle(at),
            _ => Ring::Fill(at),
        }
    }
}

/// The boxes of a client, and what is going on on them.
#[derive(Default)]
pub struct Surface {
    pub boxes: Surfaces,
    /// The track on the first strip.
    first: usize,
    only: Only,
    pub dials: Dials,
    /// The faders do what the dials did, and the other way round.
    pub flip: bool,
    /// The clock shows minutes, and not bars.
    time: bool,
    shift: bool,
    /// The faders that have a finger on them, for each box, and whether it ever said so.
    fingers: Vec<(u16, bool)>,
    /// The faders that were moved without, and for how long that still counts.
    pushed: Vec<(usize, usize, u32)>,
    /// What a hand is on, and where it has it. One gesture is one step to undo, however many
    /// faders are in it.
    holding: Vec<(TrackId, AutomationTarget, f64, u32)>,
    /// Something else was done since, so what is moved next is another step.
    broken: bool,
    /// The strips whose lower line says where the fader is.
    says: Vec<(usize, usize, u32)>,
    /// A wind key that is down, and for how many ticks.
    wind: Option<(bool, u32)>,
    tick: u32,
    /// Strips whose red lamp is lit.
    red: Vec<(usize, usize)>,
    rolled: bool,
}

impl Surface {
    /// The tracks there are strips for, the folded ones apart.
    fn strips(&self, session: &Session) -> Vec<TrackId> {
        let doc = session.document();
        let shown = Shown::of(doc, &session.prefs().folded);
        let fits = |id: &TrackId| match self.only {
            Only::Every => true,
            Only::Kind(kind) => doc.track(*id).is_some_and(|t| t.kind == kind),
        };
        shown.order().iter().copied().filter(fits).collect()
    }

    fn wide(&self) -> usize {
        self.boxes.len() * STRIPS
    }

    /// As far along as there is anything to see.
    fn settle(&mut self, strips: usize) {
        self.first = self.first.min(strips.saturating_sub(self.wide()));
    }

    /// Whether the faders go by another page than that of the tracks.
    fn of_a_plugin(&self) -> bool {
        matches!(self.dials, Dials::Chain(_) | Dials::Plugin(..))
    }

    /// What the dial at `place`, of all the boxes', moves.
    fn dial<'a>(&self, session: &'a Session, strips: &[TrackId], place: usize) -> Option<Control<'a>> {
        let doc = session.document();
        if let Dials::Plugin(id, page) = self.dials {
            let strip = doc.strips().find(|t| chain(t).any(|p| p.id == id))?;
            let info = session.params(id).get(page * self.wide() + place)?;
            let target = AutomationTarget::PluginParam { processor: id, param: info.id };
            return Some(Control { strip, target, info: Some(info) });
        }
        let strip = doc.track(*strips.get(self.first + place)?)?;
        let target = match self.dials {
            Dials::Pan => AutomationTarget::TrackPan,
            Dials::Width => AutomationTarget::TrackWidth,
            Dials::Shelf(shelf) => AutomationTarget::TrackShelf { shelf },
            Dials::Send(k) => AutomationTarget::SendLevel { dest: strip.sends.get(k)?.dest },
            Dials::Chain(_) | Dials::Plugin(..) => return None,
        };
        Some(Control { strip, target, info: None })
    }

    /// What the fader of `strip` on box `unit` moves, flipped or not.
    fn fader<'a>(&self, session: &'a Session, strips: &[TrackId], unit: usize, strip: usize) -> Option<Control<'a>> {
        let place = unit * STRIPS + strip;
        if strip < MASTER && self.flip {
            return self.dial(session, strips, place);
        }
        self.level(session, strips, unit, strip)
    }

    fn level<'a>(&self, session: &'a Session, strips: &[TrackId], unit: usize, strip: usize) -> Option<Control<'a>> {
        let id = match strip {
            MASTER => TrackId::MASTER,
            _ => *strips.get(self.first + unit * STRIPS + strip)?,
        };
        let strip = session.document().track(id)?;
        Some(Control { strip, target: AutomationTarget::TrackGain, info: None })
    }

    fn turning<'a>(&self, session: &'a Session, strips: &[TrackId], unit: usize, strip: usize) -> Option<Control<'a>> {
        match self.flip {
            true => self.level(session, strips, unit, strip),
            false => self.dial(session, strips, unit * STRIPS + strip),
        }
    }

    /// The plugins the dials stand for while one is to be picked.
    fn picks<'a>(&self, doc: &'a Document, of: Option<TrackId>, page: usize, place: usize) -> Option<&'a PluginInstance> {
        chain(doc.track(of?)?).nth(page * self.wide() + place)
    }

    /// Everything there is to see on box `unit`.
    pub fn face(&self, session: &Session, selection: &crate::Selection, unit: usize) -> Face {
        let doc = session.document();
        let now = session.transient().playhead;
        let strips = self.strips(session);
        let mut face = Face::default();
        for k in 0..STRIPS {
            let track = strips.get(self.first + unit * STRIPS + k).and_then(|id| doc.track(*id));
            if let Some(t) = track {
                face.text[0][k] = short(&t.name);
                face.tints[k] = t.colour.map_or(Tint::WHITE, |c| Tint::near([c.0, c.1, c.2]));
                let muted = t.reads(AutomationTarget::TrackMute, now).is_some_and(|(v, _)| v >= 0.5);
                let lamps = [
                    (button::ARM, t.arm),
                    (button::SOLO, t.solo),
                    (button::MUTE, muted),
                    (button::SELECT, selection.has_strip(t.id)),
                ];
                for (first, on) in lamps {
                    face.lamps[usize::from(first) + k] = on;
                }
            }
            if let Dials::Chain(page) = self.dials {
                let plugin = self.picks(doc, selection.strip(), page, unit * STRIPS + k);
                face.text[1][k] = plugin.map(|p| short(&p.plugin.called())).unwrap_or_default();
            }
            if let Some(c) = self.turning(session, &strips, unit, k) {
                let value = c.value(now);
                face.rings[k] = c.ring(value);
                face.text[1][k] = c.text(value);
            }
            if let (Dials::Plugin(..), Some(c)) = (self.dials, self.dial(session, &strips, unit * STRIPS + k)) {
                face.text[0][k] = c.info.map(|i| short(&i.name)).unwrap_or_default();
            } else if matches!(self.dials, Dials::Plugin(..)) {
                face.text[0][k].clear();
            }
            if let Some(c) = self.fader(session, &strips, unit, k) {
                let value = c.value(now);
                face.faders[k] = c.travel(value) as f32;
                if self.says.iter().any(|(u, s, _)| (*u, *s) == (unit, k)) {
                    face.text[1][k] = c.text(value);
                }
            }
        }
        if let Some(c) = self.level(session, &strips, unit, MASTER) {
            face.faders[MASTER] = c.travel(c.value(now)) as f32;
        }
        self.rest_of(session, selection, &mut face);
        face
    }

    /// What is not a strip's: the transport, the modes and the clock.
    fn rest_of(&self, session: &Session, selection: &crate::Selection, face: &mut Face) {
        let (doc, is) = (session.document(), session.transient());
        let any_solo = doc.tracks.iter().any(|t| t.solo);
        let mode = selection.strip().and_then(|t| mode_of(doc, t));
        let dials = match self.dials {
            Dials::Pan => button::PAN,
            Dials::Width => button::TRACK,
            Dials::Shelf(_) => button::EQ,
            Dials::Send(_) => button::SEND,
            Dials::Chain(_) => button::PLUGIN,
            Dials::Plugin(id, _) => match doc.tracks.iter().any(|t| t.instrument.as_ref().is_some_and(|p| p.id == id)) {
                true => button::INSTRUMENT,
                false => button::PLUGIN,
            },
        };
        let lamps = [
            (dials, true),
            (button::FLIP, self.flip),
            (button::EVERY, self.only == Only::Every),
            (button::MIDI_TRACKS, self.only == Only::Kind(TrackKind::Midi)),
            (button::AUDIO_TRACKS, self.only == Only::Kind(TrackKind::Audio)),
            (button::BUSES, self.only == Only::Kind(TrackKind::Bus)),
            (button::SHIFT, self.shift),
            (button::READ, mode == Some(AutoMode::Read)),
            (button::WRITE, mode == Some(AutoMode::Write)),
            (button::TOUCH, mode == Some(AutoMode::Touch)),
            (button::LATCH, mode == Some(AutoMode::Latch)),
            (button::CYCLE, doc.loop_region.is_some()),
            (button::CLICK, session.prefs().metronome),
            (button::SOLOS, any_solo),
            (button::ANY_SOLO, any_solo),
            (button::PLAY, is.playing),
            (button::STOP, !is.playing),
            (button::RECORD, is.recording),
            (button::REWIND, self.wind.is_some_and(|(on, _)| !on)),
            (button::FORWARD, self.wind.is_some_and(|(on, _)| on)),
            (button::SHOWS_TIME, self.time),
            (button::SHOWS_BARS, !self.time),
        ];
        for (which, on) in lamps.into_iter().filter(|(_, on)| *on) {
            face.lamps[usize::from(which)] = on;
        }
        let (clock, dots) = match self.time {
            true => {
                let ms = doc.tempo.ticks_to_samples(is.playhead, 1000);
                let (s, m, h) = (ms / 1000, ms / 60_000, ms / 3_600_000);
                (format!("{:>3}{:02}{:02}{:03}", h % 1000, m % 60, s % 60, ms % 1000), 0b001_0101_0100)
            }
            false => {
                let at = doc.tempo.bar_beat_at(is.playhead);
                let part = PPQN as u32 / 4;
                let (sub, tick) = (at.tick / part + 1, at.tick % part);
                (format!("{:>3}{:>2}{:>2}{:03}", at.bar % 1000, at.beat, sub, tick), 0b001_0101_0100)
            }
        };
        for (to, c) in face.clock.iter_mut().zip(clock.chars()) {
            *to = c;
        }
        face.dots = dots;
        let digit = |k: usize| char::from_digit((k as u32 + 1) % 10, 10).unwrap_or(' ');
        face.page = match self.dials {
            Dials::Pan => ['P', 'N'],
            Dials::Width => ['W', 'D'],
            Dials::Shelf(Shelf::Low) => ['L', 'O'],
            Dials::Shelf(Shelf::High) => ['H', 'I'],
            Dials::Send(k) => ['S', digit(k)],
            Dials::Chain(page) => ['F', digit(page)],
            Dials::Plugin(_, page) => ['P', digit(page)],
        };
    }

    /// The faders on box `unit` that are not to be moved by themselves now.
    fn held(&self, unit: usize) -> u16 {
        let fingers = self.fingers.get(unit).map_or(0, |f| f.0);
        let pushed = self.pushed.iter().filter(|(u, ..)| *u == unit);
        pushed.fold(fingers, |held, (_, strip, _)| held | 1 << strip)
    }

    /// Say where a fader is, under it, for a while.
    fn tell(&mut self, unit: usize, strip: usize) {
        self.says.retain(|(u, s, _)| (*u, *s) != (unit, strip));
        self.says.push((unit, strip, LINGERS));
    }

    /// Whether there is something that ends by itself, and has to be seen to until then.
    pub fn busy(&self) -> bool {
        self.wind.is_some() || !(self.holding.is_empty() && self.says.is_empty() && self.pushed.is_empty())
    }

    /// Time goes by.
    fn age(&mut self) {
        self.tick = self.tick.wrapping_add(1);
        let fingers = self.fingers.clone();
        let down = |unit: usize, strip: usize| fingers.get(unit).is_some_and(|f| f.0 >> strip & 1 == 1);
        self.says.retain_mut(|(unit, strip, left)| {
            *left -= 1;
            if down(*unit, *strip) {
                *left = LINGERS;
            }
            *left > 0
        });
        self.pushed.retain_mut(|(.., left)| {
            *left -= 1;
            *left > 0
        });
        if let Some((_, ticks)) = &mut self.wind {
            *ticks += 1;
        }
    }
}

/// What a strip plays and then goes through.
fn chain(t: &Track) -> impl Iterator<Item = &PluginInstance> {
    t.instrument.iter().chain(&t.fx)
}

/// How the lanes of `track` are armed, if all are alike.
fn mode_of(doc: &Document, track: TrackId) -> Option<AutoMode> {
    let lanes = &doc.track(track)?.lanes;
    let first = lanes.iter().next()?.mode;
    lanes.iter().all(|l| l.mode == first).then_some(first)
}

/// A name in the few letters there are, one left over for the gap to the next: what is no
/// letter goes first, and then the vowels, from the end, for a word is read by its beginning.
fn short(name: &str) -> String {
    let room = LETTERS - 1;
    let mut letters: Vec<char> = name.trim().chars().collect();
    for goes in [|c: char| !c.is_alphanumeric(), |c: char| "aeiou".contains(c)] {
        for at in (1..letters.len()).rev() {
            if letters.len() > room && goes(letters[at]) {
                letters.remove(at);
            }
        }
    }
    letters.truncate(room);
    letters.into_iter().collect()
}

/// A number in three figures or so.
fn three(value: f64) -> String {
    match value.abs() {
        a if a >= 1000.0 => format!("{:.1}k", value / 1000.0),
        a if a >= 100.0 => format!("{value:.0}"),
        a if a >= 10.0 => format!("{value:.1}"),
        _ => format!("{value:.2}"),
    }
}

impl Driver {
    /// One tick of the boxes, once a frame as [`cc_tick`](Self::cc_tick) is: do what was done
    /// on them, and have them show what there is. `loud` is how loud each track is now, in
    /// decibels, for the meters.
    pub fn surface_tick(&mut self, session: &mut Session, loud: impl Fn(TrackId) -> f32) -> Done {
        let mut done = Done::default();
        if self.surface.boxes.is_empty() {
            return done;
        }
        if self.surface.boxes.tend() {
            // One that is unplugged has nobody's finger on it.
            self.surface.fingers.clear();
            self.surface.wind = None;
            self.surface.shift = false;
        }
        let wide = self.surface.boxes.len();
        self.surface.fingers.resize(wide, (0, false));
        let strips = self.surface.strips(session);
        self.surface.settle(strips.len());
        self.surface.age();

        // Each control at most once, where it ended up: a fader sends far more often than
        // there are ticks.
        let mut moved: Vec<(TrackId, AutomationTarget, f64)> = Vec::new();
        for (unit, message) in self.surface.boxes.take() {
            let Some(heard) = desk::heard(message) else { continue };
            match heard {
                Heard::Button { which, down } => {
                    let moves = std::mem::take(&mut moved);
                    self.moves(session, moves, &mut done);
                    self.pressed(session, unit, which, down, &mut done);
                }
                Heard::Wheel(by) => {
                    let id = match by > 0 {
                        true => "transport.nudge-playhead-right",
                        false => "transport.nudge-playhead-left",
                    };
                    for _ in 0..by.unsigned_abs().min(8) {
                        self.does(session, id, &mut done);
                    }
                }
                _ => self.felt(session, unit, heard, &mut moved),
            }
        }
        self.moves(session, moved, &mut done);
        self.hold_on(session.document());
        self.winds(session, &mut done);

        for unit in 0..wide {
            let face = self.surface.face(session, &self.edit.selection, unit);
            let held = self.surface.held(unit);
            self.surface.boxes.show(unit, &face, held);
        }
        self.meters(session, loud);
        done
    }

    /// A fader or a dial: where it takes what it is for.
    fn felt(&mut self, session: &Session, unit: usize, heard: Heard, moved: &mut Vec<(TrackId, AutomationTarget, f64)>) {
        let strips = self.surface.strips(session);
        let now = session.transient().playhead;
        let (key, value) = match heard {
            Heard::Finger { strip, on } => {
                let bit = 1 << strip;
                let (fingers, tells) = &mut self.surface.fingers[unit];
                *fingers = if on { *fingers | bit } else { *fingers & !bit };
                *tells = true;
                self.surface.tell(unit, strip);
                // Off it, and that is the end of it.
                let key = self.surface.fader(session, &strips, unit, strip).map(|c| c.key());
                for (track, target, _, left) in &mut self.surface.holding {
                    if !on && key == Some((*track, *target)) {
                        *left = 1;
                    }
                }
                return;
            }
            Heard::Fader { strip, at } => {
                let (fingers, tells) = self.surface.fingers[unit];
                if tells && fingers >> strip & 1 == 0 {
                    return;
                }
                let Some(c) = self.surface.fader(session, &strips, unit, strip) else { return };
                let found = (c.key(), c.at(f64::from(at)));
                if !tells {
                    self.surface.pushed.retain(|(u, s, _)| (*u, *s) != (unit, strip));
                    self.surface.pushed.push((unit, strip, HOLD));
                }
                self.surface.tell(unit, strip);
                found
            }
            Heard::Dial { strip, by } => {
                let Some(c) = self.surface.turning(session, &strips, unit, strip) else { return };
                let (track, target) = c.key();
                let before = moved.iter().find(|(t, g, _)| (*t, *g) == (track, target));
                let from = before.map_or_else(|| c.value(now), |(.., v)| *v);
                (c.key(), c.turned(from, by, self.surface.shift))
            }
            Heard::Button { .. } | Heard::Wheel(_) => return,
        };
        moved.retain(|(t, g, _)| (*t, *g) != key);
        moved.push((key.0, key.1, value));
    }

    /// Move what was moved, as one gesture with what is still being held.
    fn moves(&mut self, session: &mut Session, moved: Vec<(TrackId, AutomationTarget, f64)>, done: &mut Done) {
        let doc = session.document();
        let commands: Vec<Command> = (moved.iter())
            .filter_map(|(track, target, value)| crate::pass::move_to(doc, *track, *target, *value))
            .collect();
        if commands.is_empty() {
            return;
        }
        let opens = self.surface.holding.is_empty() || std::mem::take(&mut self.surface.broken);
        for (track, target, value) in moved {
            self.surface.holding.retain(|(t, g, ..)| (*t, *g) != (track, target));
            self.surface.holding.push((track, target, value, HOLD));
        }
        let out = Outcome::commands(commands);
        let did = match opens {
            true => self.apply(session, out),
            false => self.amend(session, out),
        };
        add(done, did);
    }

    /// What is held is still held, so that a pass goes on, and what is not is let go of.
    fn hold_on(&mut self, doc: &Document) {
        let fingers = self.surface.fingers.iter().any(|f| f.0 != 0);
        self.surface.holding.retain_mut(|(.., left)| {
            *left -= 1;
            *left > 0 || fingers
        });
        // A finger that is down keeps them all: which control was under it may have changed.
        for (.., left) in &mut self.surface.holding {
            *left = (*left).max(1);
        }
        if self.surface.holding.is_empty() {
            return;
        }
        let armed = crate::pass::armed(doc);
        for (track, target, value, _) in self.surface.holding.clone() {
            self.pass.touch(&armed, track, target, value);
        }
    }

    fn does(&mut self, session: &mut Session, id: &str, done: &mut Done) {
        if let Some(did) = self.run(session, id, None) {
            add(done, did);
        }
    }

    fn go(&mut self, session: &mut Session, at: MusicalTime, done: &mut Done) {
        let did = self.apply(session, Outcome::request(Request::Locate(at)));
        add(done, did);
    }

    /// Another bar, and another, for as long as the key is down.
    fn winds(&mut self, session: &mut Session, done: &mut Done) {
        let Some((on, ticks)) = self.surface.wind else { return };
        if ticks >= WIND_AFTER && ticks % WIND == 0 {
            self.wind(session, on, done);
        }
    }

    fn wind(&mut self, session: &mut Session, on: bool, done: &mut Done) {
        let (tempo, now) = (&session.document().tempo, session.transient().playhead);
        let to = match on {
            true => tempo.next_bar(now),
            false => {
                let begins = tempo.start_of_bar(tempo.bar_beat_at(now).bar);
                // While it plays the bar it is in has always just begun.
                let close = now - begins < MusicalTime(PPQN);
                match close {
                    true => tempo.start_of_bar(tempo.bar_beat_at(now).bar.saturating_sub(1).max(1)),
                    false => begins,
                }
            }
        };
        self.go(session, to, done);
    }

    fn pressed(&mut self, session: &mut Session, unit: usize, which: u8, down: bool, done: &mut Done) {
        self.surface.broken = true;
        // The three that are for as long as they are held.
        match which {
            button::SHIFT => return self.surface.shift = down,
            button::REWIND | button::FORWARD if !(down && self.surface.shift) => {
                let on = which == button::FORWARD;
                self.surface.wind = down.then_some((on, 0));
                if down {
                    self.wind(session, on, done);
                }
                return;
            }
            _ if !down => return,
            _ => {}
        }
        let shift = self.surface.shift;
        let strips = self.surface.strips(session);
        let wide = self.surface.wide();
        let most = strips.len().saturating_sub(wide);
        let action = match which {
            0..=39 => return self.pressed_strip(session, unit, which, done),
            button::BANK_LEFT => return self.surface.first = self.surface.first.saturating_sub(wide),
            button::BANK_RIGHT => return self.surface.first = (self.surface.first + wide).min(most),
            button::STRIP_LEFT => return self.surface.first = self.surface.first.saturating_sub(1),
            button::STRIP_RIGHT => return self.surface.first = (self.surface.first + 1).min(most),
            button::FLIP => return self.surface.flip = !self.surface.flip,
            button::CLOCK => return self.surface.time = !self.surface.time,
            button::EVERY => return self.surface.only = Only::Every,
            button::MIDI_TRACKS => return self.surface.only = Only::Kind(TrackKind::Midi),
            button::AUDIO_TRACKS => return self.surface.only = Only::Kind(TrackKind::Audio),
            button::BUSES => return self.surface.only = Only::Kind(TrackKind::Bus),
            button::PAN | button::TRACK | button::EQ | button::SEND | button::PLUGIN | button::INSTRUMENT => {
                done.status = Some(self.have_dials(session, which));
                return;
            }
            button::READ | button::WRITE | button::TOUCH | button::LATCH => {
                let mode = match which {
                    button::READ => AutoMode::Read,
                    button::WRITE => AutoMode::Write,
                    button::TOUCH => AutoMode::Touch,
                    _ => AutoMode::Latch,
                };
                return self.arm_lanes(session, mode, done);
            }
            button::F1..=61 => {
                let k = usize::from(which - button::F1);
                return self.recall(session, k, shift, done);
            }
            button::LEFT | button::RIGHT if self.surface.of_a_plugin() => {
                return self.turn_page(session, which == button::RIGHT);
            }
            button::SAVE => "project.save",
            button::UNDO if shift => "edit.redo",
            button::UNDO => "edit.undo",
            button::MARKER => "marker.add-at-playhead",
            button::CYCLE => "transport.toggle-loop",
            button::CLICK => "transport.toggle-metronome",
            button::SOLOS => "track.clear-all-solos",
            button::REWIND => "marker.go-to-previous",
            button::FORWARD => "marker.go-to-next",
            button::STOP => "transport.stop",
            button::PLAY => "transport.play",
            button::RECORD => "transport.record",
            button::UP => "track.select-previous",
            button::DOWN => "track.select-next",
            button::LEFT => "transport.nudge-playhead-left",
            button::RIGHT => "transport.nudge-playhead-right",
            button::FOOT => "transport.play-stop",
            103 => "transport.record",
            _ => return,
        };
        self.does(session, action, done);
        // What was gone to is to be seen.
        if let (button::UP | button::DOWN, Some(track)) = (which, self.edit.selection.track()) {
            if let Some(at) = strips.iter().position(|t| *t == track) {
                let first = self.surface.first;
                self.surface.first = first.clamp((at + 1).saturating_sub(wide), at);
            }
        }
    }

    /// Arm, solo, mute, select, or the dial pressed.
    fn pressed_strip(&mut self, session: &mut Session, unit: usize, which: u8, done: &mut Done) {
        let (kind, k) = (which - which % 8, usize::from(which % 8));
        let strips = self.surface.strips(session);
        let now = session.transient().playhead;
        let place = unit * STRIPS + k;
        if kind == button::DIAL {
            if let Dials::Chain(page) = self.surface.dials {
                let of = self.edit.selection.strip();
                if let Some(p) = self.surface.picks(session.document(), of, page, place) {
                    self.surface.dials = Dials::Plugin(p.id, 0);
                }
                return;
            }
            if let Some(c) = self.surface.turning(session, &strips, unit, k) {
                let (track, target) = c.key();
                let back = vec![(track, target, c.plain())];
                self.moves(session, back, done);
            }
            return;
        }
        let track = strips.get(self.surface.first + place).and_then(|id| session.document().track(*id));
        let Some(t) = track else { return };
        let id = t.id;
        let command: Command = match kind {
            button::ARM if t.kind == TrackKind::Bus => return,
            button::ARM => TrackCommand::SetArm { id, arm: !t.arm }.into(),
            button::SOLO => TrackCommand::SetSolo { id, solo: !t.solo }.into(),
            button::MUTE => {
                let muted = t.reads(AutomationTarget::TrackMute, now).is_some_and(|(v, _)| v >= 0.5);
                TrackCommand::SetMute { id, mute: !muted }.into()
            }
            _ => {
                let mut selection = self.edit.selection.clone();
                match self.surface.shift {
                    true => selection.toggle_track(id),
                    false => selection.select_track(id),
                }
                add(done, self.apply(session, Outcome::edit(Edit::Selection(selection))));
                return;
            }
        };
        add(done, self.apply(session, Outcome::command(command)));
    }

    /// Give the dials to what the button `which` is for. What they are for now, in words.
    fn have_dials(&mut self, session: &Session, which: u8) -> String {
        let doc = session.document();
        let track = self.edit.selection.strip().and_then(|t| doc.track(t));
        let name = track.map_or("no track", |t| t.name.as_str());
        let (dials, says) = match (which, self.surface.dials) {
            (button::TRACK, _) => (Dials::Width, "Dials: width".into()),
            (button::EQ, Dials::Shelf(Shelf::Low)) => (Dials::Shelf(Shelf::High), "Dials: high shelf".into()),
            (button::EQ, _) => (Dials::Shelf(Shelf::Low), "Dials: low shelf".into()),
            (button::SEND, was) => {
                let most = doc.tracks.iter().map(|t| t.sends.len()).max().unwrap_or(0).max(1);
                let k = if let Dials::Send(k) = was { (k + 1) % most } else { 0 };
                (Dials::Send(k), format!("Dials: send {} of each track", k + 1))
            }
            (button::PLUGIN, _) => (Dials::Chain(0), format!("Dials: press one for a plugin of {name}")),
            (button::INSTRUMENT, was) => match track.and_then(|t| t.instrument.as_ref()) {
                Some(p) => (Dials::Plugin(p.id, 0), format!("Dials: {} of {name}", p.plugin.called())),
                None => (was, format!("There is no instrument on {name}")),
            },
            _ => (Dials::Pan, "Dials: pan".into()),
        };
        self.surface.dials = dials;
        says
    }

    /// The next eight of what a plugin has, or of the plugins.
    fn turn_page(&mut self, session: &Session, on: bool) {
        let wide = self.surface.wide().max(1);
        let doc = session.document();
        let strip = self.edit.selection.strip().and_then(|t| doc.track(t));
        let (Dials::Chain(page) | Dials::Plugin(_, page)) = self.surface.dials else { return };
        let all = match self.surface.dials {
            Dials::Plugin(id, _) => session.params(id).len(),
            _ => strip.map_or(0, |t| chain(t).count()),
        };
        let last = all.saturating_sub(1) / wide;
        let to = if on { (page + 1).min(last) } else { page.saturating_sub(1) };
        self.surface.dials = match self.surface.dials {
            Dials::Plugin(id, _) => Dials::Plugin(id, to),
            _ => Dials::Chain(to),
        };
    }

    fn arm_lanes(&mut self, session: &mut Session, mode: AutoMode, done: &mut Done) {
        let doc = session.document();
        let Some(track) = self.edit.selection.strip().and_then(|t| doc.track(t)) else {
            done.status = Some("Select a track, whose lanes this is for".into());
            return;
        };
        let commands: Vec<Command> = (track.lanes.iter())
            .filter(|l| l.mode != mode)
            .map(|l| AutomationCommand::SetLaneMode { track: track.id, lane: l.id, mode }.into())
            .collect();
        let says = match track.lanes.iter().next() {
            None => format!("There are no lanes on {}", track.name),
            Some(_) => format!("The lanes of {} are on {mode:?}", track.name),
        };
        add(done, self.apply(session, Outcome::commands(commands).saying(says)));
    }

    /// The marker of this number along the song, or the mixer scene.
    fn recall(&mut self, session: &mut Session, k: usize, scene: bool, done: &mut Done) {
        let doc = session.document();
        let out = match scene {
            true if k < doc.scenes.len() => Outcome::command(RoutingCommand::RecallScene { index: k }),
            true => Outcome::refused(format!("There is no mixer scene {}", k + 1)),
            false => {
                let mut places: Vec<MusicalTime> = doc.markers.iter().map(|m| m.at).collect();
                places.sort();
                match places.get(k) {
                    Some(at) => Outcome::request(Request::Locate(*at)),
                    None => Outcome::refused(format!("There is no marker {}", k + 1)),
                }
            }
        };
        add(done, self.apply(session, out));
    }

    fn meters(&mut self, session: &Session, loud: impl Fn(TrackId) -> f32) {
        let rolls = session.transient().playing;
        let s = &mut self.surface;
        // A new take is forgiven the last one's sins.
        if rolls && !s.rolled {
            for (unit, strip) in std::mem::take(&mut s.red) {
                s.boxes.say(unit, &desk::forgive(strip));
            }
        }
        s.rolled = rolls;
        if s.tick % METER != 0 {
            return;
        }
        let strips = s.strips(session);
        for (place, track) in strips.iter().skip(s.first).take(s.wide()).enumerate() {
            let (unit, strip) = (place / STRIPS, place % STRIPS);
            let db = loud(*track);
            // It falls by itself, and there is nothing to say of silence.
            if db >= -50.0 {
                s.boxes.say(unit, &desk::meter(strip, db));
            }
            if db >= 0.0 && !s.red.contains(&(unit, strip)) {
                s.red.push((unit, strip));
            }
        }
    }
}

/// What was done besides.
fn add(done: &mut Done, more: Done) {
    done.events.extend(more.events);
    done.unavailable.extend(more.unavailable);
    done.open_gui.extend(more.open_gui);
    done.status = more.status.or(done.status.take());
    done.choose = more.choose.or(done.choose.take());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_short_and_still_itself() {
        assert_eq!(short("Bass"), "Bass");
        assert_eq!(short("Lead Vocal"), "LedVcl");
        assert_eq!(short("Keys 1"), "Keys 1");
        assert_eq!(short("Overheads"), "Ovrhds");
        assert!(short("Mmmmmmmmmm 12").chars().count() <= 6);
    }
}
