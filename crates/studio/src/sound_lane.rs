//! **Follow a Sound**: a window in which a lane is drawn from what a track, or
//! the mix, sounds like.
//!
//! Where the sound comes from, what about it is followed, and what the lane reads
//! where there is little of that and where there is much. The two pictures are
//! what is heard and what would be written, and the second changes as anything is
//! set, so there is nothing to try out: *Write* puts it down as one edit, and what
//! is there then is points like any others.
//!
//! What the sound does is found out by the session, on a thread
//! ([`Session::begin_hearing`](applause_session::Session::begin_hearing)), as soon
//! as the song is not playing; how it becomes a curve is
//! [`applause_edit::ops::follow`].

use std::sync::Arc;
use std::thread::JoinHandle;

use egui::{pos2, vec2, Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, Ui};

use applause_edit::ops::follow::{self, Follow, Follows};
use applause_edit::ops::lanes;
use applause_edit::Selection;
use applause_model::automation::{AutomationLane, AutomationTarget};
use applause_model::curve::{Breakpoint, BreakpointCurve};
use applause_model::document::{Command, Document};
use applause_model::ids::{LaneId, TrackId};
use applause_model::track::Track;
use applause_session::{Listen, Overheard};
use applause_time::MusicalTime;

use crate::faces::plot;
use crate::{a11y, auto, theme};

/// Which part of the song.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Part {
    #[default]
    Song,
    Loop,
    /// The stretch picked out on the lane, or of the song.
    Selected,
}

/// How closely the curve is drawn, and as how wide a beat that is.
const DETAIL: [(f64, &str, &str); 3] = [
    (40.0, "Loosely", "As few points as show the way it goes: the easiest to edit"),
    (160.0, "Closely", "Every hit and every note, in a few points each"),
    (640.0, "Exactly", "Every tremble as well, in a great many points"),
];

const WIDTH: f32 = 440.0;
/// Seconds between one try to listen and the next, where something else has had
/// the engine.
const AGAIN: f64 = 0.4;

/// What the window reads.
pub struct Live<'a> {
    pub doc: &'a Document,
    pub sel: &'a Selection,
    /// The song plays, or a loop does.
    pub playing: bool,
    pub revision: u64,
    /// How far the listening under way is.
    pub progress: Option<f32>,
    /// What the plugins call the parameters that have lanes.
    pub names: &'a std::collections::BTreeMap<LaneId, String>,
}

/// What was asked for in it.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Asked {
    #[default]
    Nothing,
    Listen(Listen),
    /// Stop the song first.
    StopAndListen,
    /// Look for something else on this track to write to.
    Pick(TrackId, Pos2),
    /// So many points, over this stretch of this lane.
    Write(Command, usize, applause_edit::LaneRange),
}

/// What a curve is worked out from: how, for what, and which listening it was.
type Of = (Follow, AutomationTarget, TrackId, u64);

/// A curve, and what of.
struct Drawn {
    of: Of,
    points: Vec<Breakpoint>,
}

/// What was read off the sound, on its own scale, and what of.
struct Read {
    of: (Follows, u64),
    /// Nothing, where there is nothing to be read.
    trace: Vec<f64>,
}

/// The window's own state.
pub struct Window {
    pub open: bool,
    /// The track listened to, or the mix.
    pub from: Option<TrackId>,
    /// What is written to.
    pub onto: Option<(TrackId, AutomationTarget)>,
    pub part: Part,
    pub follow: Follow,
    pub heard: Option<Arc<Overheard>>,
    /// Counts what was heard, so that a picture knows it is of another.
    takes: u64,
    /// The project as it was when it was heard, or as this window left it.
    as_of: u64,
    /// Why this could not be listened to.
    refused: Option<(Listen, String)>,
    /// When it was last tried.
    tried: f64,
    /// What the two places were last taken from by themselves. They are again
    /// when it is something else, and are otherwise the hand's.
    fitted: Option<(Follows, Option<TrackId>, Part)>,
    read: Option<Read>,
    drawn: Option<Drawn>,
    /// The next curve, being worked out.
    drawing: Option<JoinHandle<Drawn>>,
    /// The track that something else to write to is being looked for on.
    pub awaited: Option<TrackId>,
}

impl Default for Window {
    fn default() -> Self {
        Self {
            open: false,
            from: None,
            onto: None,
            part: Part::Song,
            follow: Follow {
                follows: Follows::Loudness,
                between: (-40.0, -10.0),
                gives: (0.0, 1.0),
                rise: 0.01,
                fall: 0.12,
                detail: DETAIL[1].0,
            },
            heard: None,
            takes: 0,
            as_of: 0,
            refused: None,
            tried: f64::NEG_INFINITY,
            fitted: None,
            read: None,
            drawn: None,
            drawing: None,
            awaited: None,
        }
    }
}

fn name(follows: Follows) -> (&'static str, &'static str) {
    match follows {
        Follows::Loudness => ("Loudness", "How loud all of it is"),
        Follows::Lows => ("Lows", "How loud what is under 150 Hz is: the kick of a whole drum loop"),
        Follows::Mids => ("Mids", "How loud what is between 150 Hz and 4 kHz is"),
        Follows::Highs => ("Highs", "How loud what is over 4 kHz is: hats, breath, the pick"),
        Follows::Brightness => ("Brightness", "Whether the sound is dull or bright, however loud"),
        Follows::Pitch => ("Pitch", "How high the note is, of a voice or an instrument that plays one at a time"),
    }
}

/// What the two ends of its scale are called.
fn ends(follows: Follows) -> (&'static str, &'static str) {
    match follows {
        Follows::Brightness => ("Dull", "Bright"),
        Follows::Pitch => ("Low", "High"),
        _ => ("Quiet", "Loud"),
    }
}

/// A place on its scale, as people say it.
fn said(follows: Follows, v: f64) -> String {
    match follows {
        Follows::Pitch => {
            const NAMES: [&str; 12] =
                ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
            let key = v.round() as i64;
            format!("{}{}", NAMES[key.rem_euclid(12) as usize], key.div_euclid(12) - 1)
        }
        Follows::Brightness => match follow::hz_of(v) {
            hz if hz < 1_000.0 => format!("{hz:.0} Hz"),
            hz => format!("{:.2} kHz", hz / 1_000.0),
        },
        _ => format!("{v:.0} dB"),
    }
}

/// Such a place typed: a number in its unit, or the name of a note.
fn typed(follows: Follows, text: &str) -> Option<f64> {
    let s = text.trim().to_lowercase().replace('−', "-");
    let number = |s: &str| s.trim().parse::<f64>().ok().filter(|v| v.is_finite());
    match follows {
        Follows::Pitch => {
            if let Some(key) = number(&s) {
                return Some(key);
            }
            let mut chars = s.chars();
            let step = match chars.next()? {
                'c' => 0,
                'd' => 2,
                'e' => 4,
                'f' => 5,
                'g' => 7,
                'a' => 9,
                'b' => 11,
                _ => return None,
            };
            let rest = chars.as_str();
            let (by, octave) = match rest.strip_prefix(['#', '♯']) {
                Some(octave) => (1, octave),
                None => match rest.strip_prefix(['b', '♭']) {
                    Some(octave) => (-1, octave),
                    None => (0, rest),
                },
            };
            Some(f64::from(step + by) + 12.0 * (number(octave)? + 1.0))
        }
        Follows::Brightness => {
            let hz = match s.strip_suffix("khz").or(s.strip_suffix('k')) {
                Some(k) => number(k)? * 1_000.0,
                None => number(s.trim_end_matches("hz"))?,
            };
            (hz > 0.0).then(|| follow::note_of(hz))
        }
        _ => number(s.trim_end_matches("db")),
    }
}

/// Whether there is anything on it to be heard, as far as can be seen.
fn plays(t: &Track) -> bool {
    !t.clips.is_empty() || !t.audio_clips.is_empty()
}

/// Where the last clip ends. A lane can go on after it, by as little as the point
/// that ends what was written here, and there is nothing to be heard there.
fn end_of_clips(doc: &Document) -> MusicalTime {
    let ends = doc.tracks.iter().flat_map(|t| {
        let notes = t.clips.iter().map(|c| c.start + c.len);
        notes.chain(t.audio_clips.iter().map(|c| c.start + c.len))
    });
    ends.max().unwrap_or(MusicalTime::ZERO)
}

impl Window {
    /// Open it, on this lane if one was pointed at.
    pub fn open_on(
        &mut self,
        doc: &Document,
        sel: &Selection,
        onto: Option<(TrackId, AutomationTarget)>,
    ) {
        self.open = true;
        self.refused = None;
        let onto = onto.or(self.onto).filter(|(t, target)| lanes::on(doc, *t, *target).is_some());
        let first = || {
            let each = |t: &Track| t.lanes.iter().map(|l| (t.id, l.target)).collect::<Vec<_>>();
            doc.strips().flat_map(each).find(|(_, target)| follow::can_follow(*target))
        };
        self.write_to(doc, onto.or_else(first));
        self.part = match self.stretch(sel, doc, Part::Selected) {
            Some(_) => Part::Selected,
            None if doc.loop_region.is_some() => Part::Loop,
            None => Part::Song,
        };
        // What was listened to before, if it is there; else some other track that
        // plays, and rather not the one that is written to.
        let onto = self.onto.map(|(t, _)| t);
        if self.from.is_none_or(|t| doc.track(t).is_none() || Some(t) == onto) {
            let others = || doc.tracks.iter().filter(|t| Some(t.id) != onto);
            let other = others().find(|t| plays(t)).or_else(|| others().next());
            self.listen_to(other.map(|t| t.id).or(onto));
        }
    }

    /// Write to something else.
    pub fn write_to(&mut self, doc: &Document, onto: Option<(TrackId, AutomationTarget)>) {
        let different = self.onto != onto;
        self.onto = onto;
        if let Some((track, lane)) = self.lane(doc).filter(|_| different) {
            self.follow.gives = follow::likely_values(doc, track, lane);
        }
    }

    fn listen_to(&mut self, from: Option<TrackId>) {
        self.from = from;
    }

    fn lane<'a>(&self, doc: &'a Document) -> Option<(TrackId, &'a AutomationLane)> {
        let (track, target) = self.onto?;
        let lane = doc.track(track)?.lanes.iter().find(|l| l.target == target)?;
        Some((track, lane))
    }

    fn stretch(
        &self,
        sel: &Selection,
        doc: &Document,
        part: Part,
    ) -> Option<(MusicalTime, MusicalTime)> {
        match part {
            Part::Song => Some((MusicalTime::ZERO, end_of_clips(doc))),
            Part::Loop => doc.loop_region,
            Part::Selected => (self.lane(doc))
                .and_then(|(_, l)| sel.range_on(l.id))
                .map(|r| (r.from, r.to))
                .filter(|(from, until)| until > from)
                .or(sel.span()),
        }
        .filter(|(from, until)| until > from)
    }

    /// What came of listening.
    pub fn came(&mut self, came: Result<Overheard, String>, wanted: Option<Listen>) {
        match came {
            Ok(heard) => {
                self.as_of = heard.revision;
                self.takes += 1;
                self.heard = Some(Arc::new(heard));
                self.refused = None;
            }
            Err(why) => self.refused = wanted.map(|w| (w, why)),
        }
    }

    /// What was asked for could not be begun.
    pub fn refuse(&mut self, of: Listen, why: String) {
        self.refused = Some((of, why));
    }

    /// The project is at `revision` because of what this window wrote, so what was
    /// heard is still good.
    pub fn wrote(&mut self, before: u64, revision: u64) {
        if self.as_of == before {
            self.as_of = revision;
        }
    }

    /// What is to be listened to, as things are set.
    pub fn wanted(&self, live: &Live<'_>) -> Option<Listen> {
        let (from, until) = self.stretch(live.sel, live.doc, self.part)?;
        let to = self.from;
        Some(Listen { to, from, until })
    }

    pub fn show(&mut self, ui: &Ui, live: &Live<'_>) -> Asked {
        if !self.open {
            return Asked::Nothing;
        }
        // What was chosen can go away while the window is open.
        if self.from.is_some_and(|t| live.doc.track(t).is_none()) {
            self.listen_to(None);
        }
        if self.stretch(live.sel, live.doc, self.part).is_none() {
            self.part = Part::Song;
        }
        let mut open = true;
        let mut asked = Asked::Nothing;
        let screen = ui.ctx().content_rect();
        egui::Window::new("Follow a Sound")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .pivot(Align2::CENTER_CENTER)
            .default_pos(screen.center())
            .show(ui.ctx(), |ui| {
                ui.set_width(WIDTH);
                asked = self.body(ui, live);
            });
        self.open &= open;
        if !self.open || asked != Asked::Nothing {
            return asked;
        }
        // Listen as soon as there is something to and nobody minds.
        let now = ui.input(|i| i.time);
        match self.wanted(live) {
            Some(of)
                if !live.playing
                    && live.progress.is_none()
                    && self.heard.as_ref().is_none_or(|h| h.of != of)
                    && self.refused.as_ref().is_none_or(|(was, _)| *was != of) =>
            {
                let wait = self.tried + AGAIN - now;
                if wait > 0.0 {
                    ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(wait));
                    return Asked::Nothing;
                }
                self.tried = now;
                Asked::Listen(of)
            }
            _ => Asked::Nothing,
        }
    }

    fn body(&mut self, ui: &mut Ui, live: &Live<'_>) -> Asked {
        let mut asked = Asked::Nothing;
        ui.spacing_mut().item_spacing.y = 8.0;
        row(ui, "Listen to", |ui| self.choose_source(ui, live));
        row(ui, "Part", |ui| self.choose_part(ui, live));
        row(ui, "Follow", |ui| {
            for follows in Follows::ALL {
                let (name, tip) = name(follows);
                let on = self.follow.follows == follows;
                if ui.selectable_label(on, name).on_hover_text(tip).clicked() {
                    self.follow.follows = follows;
                }
            }
        });
        row(ui, "Write to", |ui| {
            if let Some(pick) = self.choose_lane(ui, live) {
                asked = pick;
            }
        });

        // What there is of it: of this part, and of this sound.
        let wanted = self.wanted(live);
        let lane = self.lane(live.doc);
        self.read_off(wanted);
        self.draw(ui, live, lane);

        self.picture_of_sound(ui, live, wanted);
        if let Some((track, lane)) = lane {
            self.values(ui, live.doc, track, lane);
            let colour = live.doc.track(track).and_then(|t| t.colour);
            let colour = colour.map_or_else(theme::selected, theme::rgb);
            self.picture_of_lane(ui, lane, colour, wanted);
        } else {
            let text = "Nothing in this song has a lane yet: press + and choose what the sound \
                        is to move.";
            ui.add(egui::Label::new(RichText::new(text).color(theme::text_dim())).wrap());
        }
        ui.separator();
        match self.foot(ui, live, wanted, lane) {
            Asked::Nothing => asked,
            foot => foot,
        }
    }

    /// Read what is followed off what was heard, if that is what is `wanted`, and
    /// put the two places where they are likely meant to be.
    fn read_off(&mut self, wanted: Option<Listen>) {
        let Some(heard) = self.heard.as_ref().filter(|h| Some(h.of) == wanted) else {
            self.read = None;
            return;
        };
        let follows = self.follow.follows;
        let of = (follows, self.takes);
        if self.read.as_ref().is_none_or(|r| r.of != of) {
            let trace = follow::trace(&heard.traces, follows).unwrap_or_default();
            self.read = Some(Read { of, trace });
        }
        let trace = self.read.as_ref().map_or(&[][..], |r| &r.trace);
        let from = (follows, self.from, self.part);
        if self.fitted != Some(from) && !trace.is_empty() {
            self.follow.between = follow::likely(trace, follows);
            self.fitted = Some(from);
        }
    }

    /// What the curve that is wanted is of, as things are set.
    fn of(&self, lane: Option<(TrackId, &AutomationLane)>) -> Option<Of> {
        self.read.as_ref().filter(|r| !r.trace.is_empty())?;
        let (track, lane) = lane?;
        Some((self.follow, lane.target, track, self.takes))
    }

    /// The curve as it would be written, if it has been worked out.
    fn ready(&self, lane: Option<(TrackId, &AutomationLane)>) -> Option<&Drawn> {
        let of = self.of(lane)?;
        self.drawn.as_ref().filter(|d| d.of == of && !d.points.is_empty())
    }

    /// See to it that the curve is worked out, beside the window: one at a time,
    /// and the one before stays in the picture until there is another.
    fn draw(&mut self, ui: &Ui, live: &Live<'_>, lane: Option<(TrackId, &AutomationLane)>) {
        if self.drawing.as_ref().is_some_and(|d| d.is_finished()) {
            // One that fell over is a curve with nothing in it.
            self.drawn = self.drawing.take().and_then(|d| d.join().ok());
        }
        let of = self.of(lane);
        if of.map(|o| (o.1, o.2, o.3)) != self.drawn.as_ref().map(|d| (d.of.1, d.of.2, d.of.3)) {
            self.drawn = None;
        }
        let (Some(of), Some((_, lane)), Some(heard)) = (of, lane, &self.heard) else {
            return;
        };
        if self.drawing.is_none() && self.drawn.as_ref().is_none_or(|d| d.of != of) {
            let (tempo, lane, heard) = (live.doc.tempo.clone(), lane.clone(), Arc::clone(heard));
            let work = move || Drawn {
                points: follow::curve(&tempo, &lane, &heard, &of.0).unwrap_or_default(),
                of,
            };
            let thread = std::thread::Builder::new().name("applause-drawing".into());
            self.drawing = thread.spawn(work).ok();
        }
        if self.drawing.is_some() {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(10));
        }
    }

    fn choose_source(&mut self, ui: &mut Ui, live: &Live<'_>) {
        const MIX: &str = "The whole mix";
        let now = self.from.and_then(|t| live.doc.track(t));
        let now = now.map_or(MIX, |t| t.name.as_str());
        let mut from = self.from;
        let shown = egui::ComboBox::from_id_salt("follow-from")
            .selected_text(theme::elide(now, 34))
            .width(230.0)
            .show_ui(ui, |ui| {
                for t in &live.doc.tracks {
                    ui.selectable_value(&mut from, Some(t.id), &t.name);
                }
                ui.selectable_value(&mut from, None, MIX);
            });
        name_choice(&shown.response, "Listen to", now);
        shown.response.on_hover_text(
            "Heard after its effects and before its fader, so it may be muted or turned down",
        );
        self.listen_to(from);
    }

    fn choose_part(&mut self, ui: &mut Ui, live: &Live<'_>) {
        for (part, name, none) in [
            (Part::Song, "The whole song", "The song is empty"),
            (Part::Loop, "The loop", "There is no loop: alt-drag along the ruler"),
            (
                Part::Selected,
                "What is picked out",
                "Nothing is: drag across the lane, or over an empty stretch of the timeline",
            ),
        ] {
            let there = self.stretch(live.sel, live.doc, part);
            let at = |t| live.doc.tempo.bar_beat_at(t).to_string();
            let tip = match there {
                Some((from, until)) => format!("{} to {}", at(from), at(until)),
                None => none.to_string(),
            };
            let button = egui::Button::selectable(self.part == part, name);
            let button = ui.add_enabled(there.is_some(), button);
            if button.on_hover_text(&tip).on_disabled_hover_text(tip).clicked() {
                self.part = part;
            }
        }
    }

    fn choose_lane(&mut self, ui: &mut Ui, live: &Live<'_>) -> Option<Asked> {
        let called = |t: &Track, l: &AutomationLane| {
            let own = auto::name_of(live.doc, l, live.names);
            format!("{} · {}", t.name, auto::label(l.target, own.as_deref()))
        };
        let now = self.lane(live.doc);
        let now = now.and_then(|(track, l)| Some(called(live.doc.track(track)?, l)));
        let now = now.unwrap_or_else(|| "choose a lane".into());
        let mut onto = self.onto;
        let shown = egui::ComboBox::from_id_salt("follow-onto")
            .selected_text(theme::elide(&now, 34))
            .width(230.0)
            .show_ui(ui, |ui| {
                for t in live.doc.strips() {
                    for l in t.lanes.iter().filter(|l| follow::can_follow(l.target)) {
                        ui.selectable_value(&mut onto, Some((t.id, l.target)), called(t, l));
                    }
                }
            });
        name_choice(&shown.response, "Write to", &now);
        if onto != self.onto {
            self.write_to(live.doc, onto);
        }
        let mut asked = None;
        let more = ui.menu_button("+", |ui| {
            ui.label(RichText::new("Something else on").small().color(theme::text_dim()));
            for t in live.doc.strips() {
                if ui.button(&t.name).clicked() {
                    let at = ui.ctx().content_rect().center() - vec2(125.0, 165.0);
                    asked = Some(Asked::Pick(t.id, at));
                    ui.close();
                }
            }
        });
        a11y::button(&more.response, "Write to something else");
        more.response.on_hover_text("Give something else a lane, and write to that");
        asked
    }

    /// What was heard, with the two places as lines that can be dragged.
    fn picture_of_sound(&mut self, ui: &mut Ui, live: &Live<'_>, wanted: Option<Listen>) {
        let (rect, resp) = ui.allocate_exact_size(vec2(WIDTH, 92.0), Sense::click_and_drag());
        a11y::button(&resp, "What is heard");
        let p = ui.painter_at(rect);
        plot::sink(&p, rect);
        let follows = self.follow.follows;
        let (foot, top) = follows.scale();
        let y = |v: f64| {
            let t = ((v - foot) / (top - foot)).clamp(0.0, 1.0) as f32;
            rect.max.y - 5.0 - t * (rect.height() - 10.0)
        };
        let middle = |text: &str| {
            let font = FontId::proportional(12.0);
            p.text(rect.center(), Align2::CENTER_CENTER, text, font, theme::text_dim());
        };
        let refused = self.refused.as_ref().filter(|(of, _)| Some(*of) == wanted);
        if let Some(part) = live.progress {
            let mut done = rect;
            done.set_width(rect.width() * part);
            p.rect_filled(done, 4.0, theme::selected().gamma_multiply(0.18));
            middle("Listening…");
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
        } else if let Some((_, why)) = refused {
            middle(why);
        } else if let Some(read) = self.read.as_ref().map(|r| &r.trace) {
            if read.is_empty() {
                middle(match follows {
                    Follows::Pitch => "There is no one pitch in it",
                    _ => "There is nothing to be heard there",
                });
            } else {
                let grey = theme::text_dim();
                let line = crowded(read, rect).map(|(x, v)| pos2(x, y(v)));
                plot::area(&p, &line.collect::<Vec<_>>(), rect.max.y, grey.gamma_multiply(0.45));
                self.places(ui, &p, rect, &resp, y);
            }
        } else if live.playing {
            middle("It listens when the song has stopped");
        } else if wanted.is_none() {
            middle("There is nothing there to listen to");
        }
        plot::rim(&p, rect);
    }

    fn places(
        &mut self,
        ui: &Ui,
        p: &egui::Painter,
        rect: Rect,
        resp: &egui::Response,
        y: impl Fn(f64) -> f32,
    ) {
        let follows = self.follow.follows;
        let (low, high) = self.follow.between;
        let key = resp.id.with("held");
        // The nearer of the two is taken hold of, and kept.
        let nearer = |at: Pos2| (at.y - y(high)).abs() < (at.y - y(low)).abs();
        if resp.drag_started() {
            let at = ui.input(|i| i.pointer.press_origin());
            if let Some(at) = at {
                ui.data_mut(|d| d.insert_temp(key, nearer(at)));
            }
        }
        if let (true, Some(at)) = (resp.dragged(), resp.interact_pointer_pos()) {
            let (foot, top) = follows.scale();
            let t = f64::from((rect.max.y - 5.0 - at.y) / (rect.height() - 10.0)).clamp(0.0, 1.0);
            let v = foot + t * (top - foot);
            let v = if follows.is_level() { v.round() } else { (v * 10.0).round() / 10.0 };
            match ui.data(|d| d.get_temp(key)).unwrap_or(false) {
                true => self.follow.between.1 = v.max(low + 1.0),
                false => self.follow.between.0 = v.min(high - 1.0),
            }
        }
        if resp.hovered() || resp.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
        }
        let names = ends(follows);
        let font = FontId::proportional(10.0);
        for (v, name, side) in [
            (self.follow.between.0, names.0, Align2::LEFT_TOP),
            (self.follow.between.1, names.1, Align2::LEFT_BOTTOM),
        ] {
            let line = [pos2(rect.min.x, y(v)), pos2(rect.max.x, y(v))];
            p.line_segment(line, Stroke::new(1.0, theme::selected()));
            // Inside the picture, wherever the line is.
            let side = match side {
                Align2::LEFT_TOP if y(v) > rect.max.y - 16.0 => Align2::LEFT_BOTTOM,
                Align2::LEFT_BOTTOM if y(v) < rect.min.y + 16.0 => Align2::LEFT_TOP,
                side => side,
            };
            let at = pos2(rect.min.x + 6.0, y(v));
            p.text(at, side, format!("{name}  {}", said(follows, v)), font.clone(), theme::text());
        }
    }

    /// What the lane reads at the one place and at the other, and how fast it gets
    /// there.
    fn values(&mut self, ui: &mut Ui, doc: &Document, track: TrackId, lane: &AutomationLane) {
        let follows = self.follow.follows;
        let names = ends(follows);
        let scale = follows.scale();
        for (upper, name) in [(false, names.0), (true, names.1)] {
            row(ui, name, |ui| {
                let (low, high) = self.follow.between;
                let mut at = if upper { high } else { low };
                let range = if upper { low + 1.0..=scale.1 } else { scale.0..=high - 1.0 };
                let place = egui::DragValue::new(&mut at)
                    .speed(0.25)
                    .range(range)
                    .custom_formatter(move |v, _| said(follows, v))
                    .custom_parser(move |s| typed(follows, s));
                let place = ui.add_sized(vec2(76.0, 20.0), place);
                a11y::slider(&place, format!("{name} is"), at);
                if place.changed() {
                    match upper {
                        true => self.follow.between.1 = at,
                        false => self.follow.between.0 = at,
                    }
                }
                ui.label(RichText::new("sets it to").color(theme::text_dim()));
                let gives = match upper {
                    true => &mut self.follow.gives.1,
                    false => &mut self.follow.gives.0,
                };
                if lane.target.is_switch() {
                    ui.label(auto::readout(lane, *gives));
                } else {
                    // Along the lane's own travel, as its picture is.
                    let mut travel = lane.travel(*gives);
                    let value = egui::DragValue::new(&mut travel)
                        .speed(0.004)
                        .range(0.0..=1.0)
                        .max_decimals(6)
                        .custom_formatter(|t, _| auto::readout(lane, lane.value(t)))
                        .custom_parser(|s| auto::parse(lane, s).map(|v| lane.travel(v)));
                    let value = ui.add_sized(vec2(90.0, 20.0), value);
                    a11y::slider(&value, format!("{name} sets it to"), *gives);
                    if value.changed() {
                        *gives = lane.value(travel);
                    }
                }
                if !upper {
                    if ui.button("Swap").on_hover_text("Upside down").clicked() {
                        let (a, b) = self.follow.gives;
                        self.follow.gives = (b, a);
                    }
                    let by_itself = ui.button("Automatic").on_hover_text(
                        "Take the quietest and the loudest from the sound, and what they set \
                         from the control",
                    );
                    if by_itself.clicked() {
                        self.fitted = None;
                        self.follow.gives = follow::likely_values(doc, track, lane);
                    }
                }
            });
        }
        row(ui, "Speed", |ui| {
            for (name, seconds, tip) in [
                ("up in", &mut self.follow.rise, "How long it takes to follow a sound that grows"),
                ("back in", &mut self.follow.fall, "And how long to come back when it is over"),
            ] {
                ui.label(RichText::new(name).color(theme::text_dim()));
                let mut ms = *seconds * 1_000.0;
                let speed = (ms * 0.01).max(0.2);
                let time = egui::DragValue::new(&mut ms).speed(speed).range(0.0..=5_000.0);
                let time = ui.add_sized(vec2(68.0, 20.0), time.max_decimals(0).suffix(" ms"));
                a11y::slider(&time, name, ms);
                if time.on_hover_text(tip).changed() {
                    *seconds = ms / 1_000.0;
                }
            }
        });
        if !lane.target.is_switch() {
            row(ui, "Drawn", |ui| {
                for (detail, name, tip) in DETAIL {
                    ui.selectable_value(&mut self.follow.detail, detail, name).on_hover_text(tip);
                }
            });
        }
    }

    /// What would be written.
    fn picture_of_lane(
        &self,
        ui: &mut Ui,
        lane: &AutomationLane,
        colour: Color32,
        wanted: Option<Listen>,
    ) {
        let (rect, resp) = ui.allocate_exact_size(vec2(WIDTH, 92.0), Sense::hover());
        let p = ui.painter_at(rect);
        plot::sink(&p, rect);
        let drawn = self.drawn.as_ref().filter(|d| !d.points.is_empty());
        if let (Some(d), Some(of)) = (drawn, wanted) {
            let mut curve = BreakpointCurve::new(lane.default);
            for point in &d.points {
                curve.put(*point);
            }
            let long = (of.until - of.from).0 as f64;
            let line = |x: f32| {
                let t = f64::from((x - rect.min.x) / rect.width());
                let at = of.from + MusicalTime((t * long) as i64);
                pos2(x, auto::y_of(lane, rect, curve.value_at(at)))
            };
            // Twice to every point of the screen, or a short dip is missed.
            let wide = (rect.width() * 2.0) as usize;
            let points: Vec<Pos2> = (0..=wide).map(|i| line(rect.min.x + i as f32 / 2.0)).collect();
            plot::fine_line(&p, points, Stroke::new(1.5, colour));
            if d.points.len() <= 120 {
                for point in &d.points {
                    let t = (point.at - of.from).0 as f64 / long;
                    let x = rect.min.x + t as f32 * rect.width();
                    p.circle_filled(pos2(x, auto::y_of(lane, rect, point.value)), 2.0, colour);
                }
            }
            let (low, high) = lane.range();
            let font = FontId::proportional(10.0);
            for (v, side, y) in [
                (high, Align2::RIGHT_TOP, rect.min.y + 3.0),
                (low, Align2::RIGHT_BOTTOM, rect.max.y - 3.0),
            ] {
                let at = pos2(rect.max.x - 5.0, y);
                p.text(at, side, auto::readout(lane, v), font.clone(), theme::text_dim());
            }
        }
        plot::rim(&p, rect);
        resp.on_hover_text("What Write puts on the lane");
    }

    fn foot(
        &mut self,
        ui: &mut Ui,
        live: &Live<'_>,
        wanted: Option<Listen>,
        lane: Option<(TrackId, &AutomationLane)>,
    ) -> Asked {
        let mut asked = Asked::Nothing;
        let points = self.ready(lane).map_or(0, |d| d.points.len());
        ui.horizontal(|ui| {
            if ui.add_enabled(points > 0, egui::Button::new("Write")).clicked() {
                let drawn = self.ready(lane).map(|d| d.points.clone());
                if let (Some((track, lane)), Some(h), Some(p)) = (lane, &self.heard, drawn) {
                    let range =
                        applause_edit::LaneRange::new(track, lane.id, h.of.from, h.of.until);
                    if let Some(cmd) = follow::write(live.doc, track, lane, h, p) {
                        asked = Asked::Write(cmd, points, range);
                    }
                }
            }
            if live.playing {
                let stop = ui.button("Stop and Listen");
                if stop.on_hover_text("The song has to stop for it").clicked() {
                    asked = Asked::StopAndListen;
                }
            } else if let Some(of) = wanted {
                let again = egui::Button::new("Listen Again");
                if ui.add_enabled(live.progress.is_none(), again).clicked() {
                    self.refused = None;
                    asked = Asked::Listen(of);
                }
            }
            if ui.button("Close").clicked() {
                self.open = false;
            }
            let said = match points {
                0 => String::new(),
                1 => "1 point".into(),
                n => format!("{n} points"),
            };
            ui.label(RichText::new(said).color(theme::text_dim()));
        });
        if self.read.is_some() && live.revision != self.as_of {
            let old = "The song has changed since it was heard.";
            ui.label(RichText::new(old).color(theme::text_dim()));
        }
        asked
    }
}

/// The highest of `read` at every point across `rect`, so that a short hit in a
/// long song is seen.
fn crowded(read: &[f64], rect: Rect) -> impl Iterator<Item = (f32, f64)> + '_ {
    let wide = rect.width().max(1.0) as usize;
    let many = read.len();
    (0..=wide).map(move |i| {
        let from = (i * many / (wide + 1)).min(many - 1);
        let to = ((i + 1) * many / (wide + 1)).clamp(from + 1, many);
        let most = read[from..to].iter().copied().fold(f64::MIN, f64::max);
        (rect.min.x + i as f32, most)
    })
}

/// A box to choose from says what it is for as well as what is chosen.
fn name_choice(resp: &egui::Response, what: &str, now: &str) {
    let text = format!("{what}: {now}");
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::ComboBox, true, text.clone())
    });
}

/// A name, and what there is to set after it.
fn row(ui: &mut Ui, name: &str, what: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(58.0, 20.0), Sense::hover());
        let font = egui::TextStyle::Body.resolve(ui.style());
        ui.painter().text(rect.left_center(), Align2::LEFT_CENTER, name, font, theme::text_dim());
        what(ui);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_is_typed_as_it_is_said() {
        for (follows, text, v) in [
            (Follows::Loudness, "−24 dB", -24.0),
            (Follows::Pitch, "A4", 69.0),
            (Follows::Pitch, "c♯3", 49.0),
            (Follows::Pitch, "Bb2", 46.0),
            (Follows::Brightness, "440 Hz", 69.0),
            (Follows::Brightness, "1.76 kHz", 93.0),
        ] {
            assert_eq!(typed(follows, text), Some(v), "{text}");
            assert_eq!(typed(follows, &said(follows, v)), Some(v), "{text}");
        }
        assert_eq!(typed(Follows::Pitch, "loud"), None);
        assert_eq!(typed(Follows::Brightness, "-3"), None);
    }
}
