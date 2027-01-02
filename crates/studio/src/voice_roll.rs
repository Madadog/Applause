//! **The notes of a recorded voice, where the piano roll is**: what is shown there while
//! an audio clip is selected and no MIDI clip is.
//!
//! Each note that is heard is a bar on the row of the pitch it is sung at, with the pitch
//! as it really goes drawn through it. Dragged up or down it lands on a key, and the
//! recording is sung so: see [`applause_edit::ops::voice`] for what that changes. When it
//! was sung is not this one's: see [`crate::arrange::moments`].
//!
//! A voice is soon cut into many clips, so the notes of the track's other clips are there
//! too, paler. A press on one of them goes over to its clip, and can go on as a drag.
//!
//! What is picked here, and where notes were cut in two before anything was done to them,
//! is nobody else's, and is forgotten with the window.

use std::sync::Arc;

use egui::{pos2, vec2, Align2, CursorIcon, FontId, Key, Pos2, Rect, Response, Sense, Stroke, Ui};

use applause_edit::action::{Edit, Value};
use applause_edit::focus::{Focus, PanelId};
use applause_edit::ops::tonal::Tones;
use applause_edit::ops::voice::{self, Note};
use applause_edit::ops::tighten;
use applause_edit::{Selection, Snap};
use applause_model::clip::AudioClip;
use applause_model::document::Document;
use applause_model::ids::{ClipId, TrackId};
use applause_model::prefs::Scale;
use applause_model::transport::TransientCommand;
use applause_session::Voice;
use applause_time::MusicalTime;

use crate::clicks::Twice as _;
use crate::hold;
use crate::intent::Intent;
use crate::piano::{KEYS_W, RULER_H, SCROLL_W};
use crate::pitch::{self, Pitch};
use crate::theme;
use crate::view::View;
use crate::{beside, grid};

/// What has the keyboard while it is here.
pub const PANEL: PanelId = PanelId("voice");
/// A note is as easy to take hold of as one this high and this wide.
const LEAST_H: f32 = 9.0;
const LEAST_W: f32 = 4.0;
/// How far apart the points of the drawn pitch are, at least.
const STEP: f32 = 1.5;
/// Two moments nearer than this are the same one, in seconds.
const SAME: f64 = 1e-4;

/// What this window knows of it.
#[derive(Default)]
pub struct State {
    pub pitch: Pitch,
    /// The clip whose notes it was last framed on.
    framed: Option<ClipId>,
    /// Where the picked notes begin in the recording.
    picked: Vec<f64>,
    /// Where notes were cut in two by hand.
    splits: Vec<f64>,
    /// What the steadiness is being dragged to.
    steady: Option<f32>,
    /// Where a menu was asked for.
    menu: Option<Pos2>,
    /// What is drawn over the notes this frame: a band, and what a drag has come to.
    band: Option<Rect>,
    words: Option<(Pos2, String)>,
}

impl State {
    fn has(&self, n: &Note) -> bool {
        self.picked.iter().any(|at| (at - n.from).abs() < SAME)
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Grab {
    /// The note that begins there, held so far over its middle, in semitones.
    Note(f64, f32),
    /// A band, from there on the canvas.
    Band(Pos2),
}

/// A note as it is on the canvas.
struct Shown {
    note: Note,
    rect: Rect,
}

impl Shown {
    /// Whether `p` is near enough to it to be meant for it.
    fn holds(&self, p: Pos2) -> bool {
        let size = self.rect.size().max(vec2(LEAST_W, LEAST_H));
        Rect::from_center_size(self.rect.center(), size).contains(p)
    }
}

pub struct VoiceRoll<'a> {
    pub doc: &'a Document,
    pub rate: u32,
    pub playhead: MusicalTime,
    pub track: TrackId,
    pub clip: &'a AudioClip,
    /// What is sung in its recording, once that is known.
    pub voice: Option<&'a Voice>,
    /// The other clips of the track that are in sight, with what is sung in each.
    pub others: &'a [(AudioClip, Arc<Voice>)],
    /// How many recordings are selected, and whether a note of one of them was changed.
    /// What is done to no note in particular is done to all those clips.
    pub clips: usize,
    pub changed: bool,
    /// Whether there is a recording to listen to.
    pub there: bool,
    pub view: &'a mut View,
    pub state: &'a mut State,
    pub scale: Option<Scale>,
    pub snap: Snap,
    pub gutter: f32,
    /// Whether it has the keyboard.
    pub focused: bool,
}

impl VoiceRoll<'_> {
    pub fn show(mut self, ui: &mut Ui, rect: Rect) -> Vec<Intent> {
        let mut out = Vec::new();
        let canvas = Rect::from_min_max(
            pos2(rect.min.x + self.gutter, rect.min.y + RULER_H),
            pos2((rect.max.x - SCROLL_W).max(rect.min.x + self.gutter + 1.0), rect.max.y),
        );
        let all = match self.voice {
            Some(voice) => voice::notes(voice, &self.clip.timing, &self.state.splits),
            None => Vec::new(),
        };
        let (from, to) = voice::played(self.doc, self.rate, self.clip);
        let here = |n: &Note| n.from < to && n.to > from;
        if self.voice.is_some() && self.state.framed != Some(self.clip.id) {
            self.state.framed = Some(self.clip.id);
            self.state.picked.clear();
            self.state.splits.clear();
            self.frame(all.iter().filter(|n| here(n)), canvas.height());
        }

        let resp = ui.interact(canvas, ui.id().with("voice-roll"), Sense::click_and_drag());
        crate::a11y::button(&resp, "Notes of the recording");
        self.navigate(ui, &resp, canvas);
        if resp.is_pointer_button_down_on() && !self.focused {
            out.push(Intent::cursor(Edit::Focus(Focus::Panel(PANEL))));
        }

        let others = self.beside(canvas);
        out.extend(self.cross(ui, &resp, canvas, &all, &others));
        let dragged = self.dragging(ui, &resp, canvas, &all);
        let mut now = dragged.clone().unwrap_or_else(|| all.clone());
        if let Some(steady) = self.state.steady {
            let any = self.any_picked(&all);
            for n in now.iter_mut().filter(|n| here(n)) {
                if !any || self.state.has(n) {
                    n.steady = steady;
                }
            }
        }
        let shown: Vec<Shown> = (now.iter().filter(|n| here(n)))
            .map(|n| Shown { note: *n, rect: self.rect_of(n, canvas) })
            .collect();

        self.paint(ui, canvas, &shown, &others);
        if let Some(band) = self.state.band.take() {
            let tint = theme::selected().gamma_multiply(0.15);
            ui.painter_at(canvas).rect_filled(band, 0.0, tint);
        }
        if let Some((p, words)) = self.state.words.take() {
            beside::show(ui, canvas, p, &words);
        }
        out.extend(self.ruler(ui, Rect::from_min_max(pos2(canvas.min.x, rect.min.y), pos2(canvas.max.x, canvas.min.y))));
        out.extend(self.column(ui, Rect::from_min_max(rect.min, pos2(canvas.min.x, rect.max.y)), &all, here));
        out.extend(self.clicks(ui, &resp, canvas, &shown, &all));
        out.extend(self.keys(ui, &all));
        if resp.drag_stopped() {
            if let Some(now) = dragged {
                out.extend(self.sing(&now));
            }
            ui.data_mut(|d| d.remove::<Grab>(grab_id(ui)));
        }
        out
    }

    /// As high as the notes are, whatever it was before.
    fn frame<'n>(&mut self, notes: impl Iterator<Item = &'n Note>, h: f32) {
        let raised = voice::raised(self.clip);
        let ends = notes.map(|n| n.now() + raised).fold(None, |ends: Option<(f32, f32)>, x| {
            Some(ends.map_or((x, x), |(lo, hi)| (lo.min(x), hi.max(x))))
        });
        if let Some((lo, hi)) = ends {
            let key = |x: f32| x.round().clamp(0.0, 127.0) as u8;
            self.state.pitch.fit(key(lo), key(hi), h, 16, 2);
        }
    }

    /// The notes of the other clips, each with which clip it is of.
    fn beside(&self, canvas: Rect) -> Vec<(ClipId, Shown)> {
        let mut out = Vec::new();
        for (clip, voice) in self.others {
            let part = voice::played(self.doc, self.rate, clip);
            for note in voice::notes_in(voice, &clip.timing, &[], part) {
                let rect = self.rect_in(clip, &note, canvas);
                out.push((clip.id, Shown { note, rect }));
            }
        }
        out
    }

    /// Over to another clip, for a press on a note of it.
    fn cross(
        &mut self,
        ui: &Ui,
        resp: &Response,
        canvas: Rect,
        all: &[Note],
        others: &[(ClipId, Shown)],
    ) -> Option<Intent> {
        let p = ui.input(|i| i.pointer.interact_pos()).filter(|_| resp.contains_pointer())?;
        // One of its own is in front.
        if all.iter().any(|n| self.rect_of(n, canvas).contains(p)) {
            return None;
        }
        let (clip, note) = others.iter().rev().find(|(_, s)| s.holds(p))?;
        if !resp.dragged() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        let pressed = ui.input(|i| i.pointer.any_pressed());
        if !pressed || !resp.is_pointer_button_down_on() {
            return None;
        }
        // The view stays as it is: what was pressed stays under the pointer.
        self.state.framed = Some(*clip);
        self.state.splits.clear();
        self.state.picked = vec![note.note.from];
        let mut sel = Selection::new();
        sel.select_clip(self.track, *clip);
        Some(Intent::cursor(Edit::Selection(sel)))
    }

    /// Where the moment `at` of the recording is on the canvas.
    fn x_of(&self, at: f64) -> f32 {
        self.x_in(self.clip, at)
    }

    fn x_in(&self, clip: &AudioClip, at: f64) -> f32 {
        let heard = tighten::heard_at(self.doc, self.rate, clip, at);
        self.view.x_of(MusicalTime::from_beats(self.doc.tempo.beat_at_seconds(heard)))
    }

    /// Which moment of it is at `x`.
    fn moment_at(&self, x: f32) -> f64 {
        let heard = self.doc.tempo.seconds_at(self.view.tick_at(x));
        tighten::moment_at(self.doc, self.rate, self.clip, heard)
    }

    fn y_of(&self, pitch: f32, canvas: Rect) -> f32 {
        self.y_in(self.clip, pitch, canvas)
    }

    fn y_in(&self, clip: &AudioClip, pitch: f32, canvas: Rect) -> f32 {
        let pitch = pitch + voice::raised(clip);
        canvas.min.y + self.state.pitch.y_sounding(pitch, canvas.height())
    }

    fn rect_of(&self, n: &Note, canvas: Rect) -> Rect {
        self.rect_in(self.clip, n, canvas)
    }

    fn rect_in(&self, clip: &AudioClip, n: &Note, canvas: Rect) -> Rect {
        let (a, b) = (self.x_in(clip, n.from), self.x_in(clip, n.to));
        let (a, b) = (a.min(b) + canvas.min.x, a.max(b) + canvas.min.x);
        // No further than the clip goes.
        let edge = |at| canvas.min.x + self.view.x_of(at);
        let (left, right) = (edge(clip.start), edge(clip.start + clip.len));
        let (a, b) = (a.max(left), b.min(right));
        let h = (self.state.pitch.key_h - 1.0).max(3.0);
        let middle = pos2((a + b) * 0.5, self.y_in(clip, n.now(), canvas));
        Rect::from_center_size(middle, vec2((b - a - 1.0).max(2.0), h))
    }

    fn any_picked(&self, all: &[Note]) -> bool {
        all.iter().any(|n| self.state.has(n))
    }

    fn tones(&self) -> Tones {
        self.scale.map_or(Tones::ALL, Tones::of_scale)
    }

    /// The edit that has the recording sung as `now` says.
    fn sing(&self, now: &[Note]) -> Vec<Intent> {
        let timing = voice::sung(&self.clip.timing, now);
        let run = tighten::with_its_run(self.doc, self.rate, self.track, self.clip.id);
        let cmds = voice::set(&run, &timing);
        match cmds.is_empty() {
            true => Vec::new(),
            false => vec![Intent::Command(cmds)],
        }
    }

    /// `all`, with `way` done to the picked ones, or where none is to those `here`.
    fn changed(
        &self,
        all: &[Note],
        here: impl Fn(&Note) -> bool,
        way: impl Fn(&mut Note),
    ) -> Vec<Intent> {
        let any = self.any_picked(all);
        let mut now = all.to_vec();
        let these = |n: &&mut Note| if any { self.state.has(n) } else { here(n) };
        now.iter_mut().filter(these).for_each(way);
        self.sing(&now)
    }

    /// Onto the nearest note of the song's scale.
    fn meant(&self, n: &mut Note) {
        n.by = voice::onto(self.tones(), n.pitch, voice::raised(self.clip));
    }

    // -- the hand ------------------------------------------------------------

    /// The roll's own wheel and middle button.
    fn navigate(&mut self, ui: &Ui, resp: &Response, canvas: Rect) {
        if !resp.hovered() && !resp.dragged() {
            return;
        }
        let (scroll, zoom, mods, pointer) = ui.input(|i| {
            (i.smooth_scroll_delta, i.zoom_delta(), i.modifiers, i.pointer.hover_pos())
        });
        let at = pointer.map_or(canvas.size() * 0.5, |p| p - canvas.min);
        let (w, h) = (canvas.width(), canvas.height());
        let wheel = 1.0015f32.powf(scroll.y);
        if zoom != 1.0 {
            self.view.zoom_at(at.x, zoom, w);
        } else if mods.command {
            if scroll.y != 0.0 {
                self.view.zoom_at(at.x, wheel, w);
            }
        } else if mods.alt {
            if scroll.y != 0.0 {
                self.state.pitch.zoom(at.y, h, wheel);
            }
        } else if mods.shift {
            self.view.pan(-scroll.y - scroll.x);
        } else {
            self.view.pan(-scroll.x);
            self.state.pitch.scroll(scroll.y, h);
        }
        if resp.dragged_by(egui::PointerButton::Middle) {
            let d = resp.drag_delta();
            self.view.pan(-d.x);
            self.state.pitch.scroll(d.y, h);
        }
    }

    /// The note at `p`, the last one that is drawn first.
    fn at<'s>(shown: &'s [Shown], p: Pos2) -> Option<&'s Shown> {
        shown.iter().rev().find(|s| s.holds(p))
    }

    /// The drag under way: every note as it is to be, if notes are what is dragged.
    fn dragging(&mut self, ui: &Ui, resp: &Response, canvas: Rect, all: &[Note]) -> Option<Vec<Note>> {
        let id = grab_id(ui);
        let p = resp.interact_pointer_pos()?;
        if resp.drag_started_by(egui::PointerButton::Primary) {
            // Where it was pressed, and not where it has got to since.
            let from = ui.input(|i| i.pointer.press_origin()).unwrap_or(p);
            let shown: Vec<Shown> =
                all.iter().map(|n| Shown { note: *n, rect: self.rect_of(n, canvas) }).collect();
            let grab = match Self::at(&shown, from) {
                Some(s) => {
                    let n = s.note;
                    if !self.state.has(&n) {
                        self.state.picked = vec![n.from];
                    }
                    let held = self.pitch_at(from, canvas) - n.now();
                    Grab::Note(n.from, held)
                }
                None => Grab::Band(from),
            };
            ui.data_mut(|d| d.insert_temp(id, grab));
        }
        if !(resp.dragged_by(egui::PointerButton::Primary) || resp.drag_stopped()) {
            return None;
        }
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            ui.data_mut(|d| d.remove::<Grab>(id));
        }
        match ui.data(|d| d.get_temp::<Grab>(id))? {
            Grab::Band(from) => {
                let band = Rect::from_two_pos(from, p);
                let under = all.iter().filter(|n| self.rect_of(n, canvas).intersects(band));
                self.state.picked = under.map(|n| n.from).collect();
                self.state.band = Some(band).filter(|_| !resp.drag_stopped());
                None
            }
            Grab::Note(at, held) => {
                let first = all.iter().find(|n| (n.from - at).abs() < SAME)?;
                let raised = voice::raised(self.clip);
                let free = ui.input(|i| i.modifiers.alt);
                let to = self.pitch_at(p, canvas) - held + raised;
                let to = if free { to } else { to.round() };
                let by = to - raised - first.now();
                ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical);
                let mut now = all.to_vec();
                // One that has not been moved off the key it was on stays as it is.
                let still = (self.pitch_at(p, canvas) - held - first.now()).abs() < 1e-3;
                if !still {
                    now.iter_mut().filter(|n| self.state.has(n)).for_each(|n| n.by += by);
                }
                if !resp.drag_stopped() {
                    hold::say(ui, canvas, &[(hold::FREE.0, "between the keys")]);
                    self.state.words = Some((p, self.said(first.pitch, first.by + by)));
                }
                Some(now)
            }
        }
    }

    fn pitch_at(&self, p: Pos2, canvas: Rect) -> f32 {
        self.state.pitch.sounding_at(p.y - canvas.min.y, canvas.height()) - voice::raised(self.clip)
    }

    /// A note in words: where it is, and how far that is from where it was sung.
    fn said(&self, pitch: f32, by: f32) -> String {
        let to = pitch + by + voice::raised(self.clip);
        let key = to.round();
        let cents = ((to - key) * 100.0).round();
        let name = pitch::name(key.clamp(0.0, 127.0) as u8);
        let off = match cents == 0.0 {
            true => String::new(),
            false => format!(" {cents:+.0} cents"),
        };
        format!("{name}{off}  ({by:+.2} semitones)").replace('-', "−")
    }

    fn clicks(
        &mut self,
        ui: &Ui,
        resp: &Response,
        canvas: Rect,
        shown: &[Shown],
        all: &[Note],
    ) -> Vec<Intent> {
        let over = ui.input(|i| i.pointer.hover_pos()).filter(|_| resp.hovered());
        if let Some(s) = over.and_then(|p| Self::at(shown, p)).filter(|_| !resp.dragged()) {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical);
            let words = match s.note.is_changed() {
                true => self.said(s.note.pitch, s.note.by),
                false => self.said(s.note.pitch, 0.0).replace("  (+0.00 semitones)", ""),
            };
            beside::show(ui, canvas, s.rect.right_top(), &words);
        }
        let mut out = Vec::new();
        if let Some(p) = resp.interact_pointer_pos() {
            let hit = Self::at(shown, p).map(|s| s.note);
            if resp.twice() {
                if let Some(n) = hit {
                    self.state.picked = vec![n.from];
                    return self.changed(all, |_| false, |n| match n.is_changed() {
                        true => (n.by, n.steady) = (0.0, 0.0),
                        false => self.meant(n),
                    });
                }
            } else if resp.clicked() {
                let more = ui.input(|i| i.modifiers.shift || i.modifiers.command);
                match hit {
                    Some(n) if more && self.state.has(&n) => {
                        self.state.picked.retain(|at| (at - n.from).abs() >= SAME);
                    }
                    Some(n) if more => self.state.picked.push(n.from),
                    Some(n) => self.state.picked = vec![n.from],
                    None if more => {}
                    None => self.state.picked.clear(),
                }
            } else if resp.secondary_clicked() {
                self.state.menu = Some(p);
                if let Some(n) = hit.filter(|n| !self.state.has(n)) {
                    self.state.picked = vec![n.from];
                }
            }
        }
        let mut cut = None;
        resp.context_menu(|ui| {
            let Some(p) = self.state.menu else { return };
            let hit = Self::at(shown, p).map(|s| s.note);
            ui.add_enabled_ui(self.any_picked(all), |ui| {
                if ui.button(self.nearest_said()).clicked() {
                    out.extend(self.changed(all, |_| false, |n| self.meant(n)));
                    ui.close();
                }
                for (words, steady) in [("Half as Wavering", 0.5), ("Hold It Steady", 1.0)] {
                    if ui.button(words).clicked() {
                        out.extend(self.changed(all, |_| false, |n| n.steady = steady));
                        ui.close();
                    }
                }
                if ui.button("As It Was Sung").clicked() {
                    out.extend(self.changed(all, |_| false, |n| (n.by, n.steady) = (0.0, 0.0)));
                    ui.close();
                }
            });
            ui.separator();
            if ui.add_enabled(hit.is_some(), egui::Button::new("Cut in Two Here")).clicked() {
                cut = hit.map(|n| (n, self.moment_at(p.x - canvas.min.x)));
                ui.close();
            }
        });
        if let Some((n, at)) = cut.filter(|(n, at)| *at > n.from && *at < n.to) {
            out.extend(self.cut(all, &n, at));
        }
        out
    }

    /// One note made two at `at`, each as it was.
    fn cut(&mut self, all: &[Note], n: &Note, at: f64) -> Vec<Intent> {
        self.state.splits.push(at);
        self.state.picked = vec![at];
        if !n.is_changed() {
            return Vec::new();
        }
        let mut now = all.to_vec();
        if let Some(first) = now.iter_mut().find(|o| (o.from - n.from).abs() < SAME) {
            first.to = at;
        }
        now.push(Note { from: at, ..*n });
        self.sing(&now)
    }

    fn nearest_said(&self) -> &'static str {
        match self.scale {
            Some(_) => "Onto the Scale",
            None => "Onto the Keys",
        }
    }

    /// The arrow keys move what is picked, Delete puts it back.
    fn keys(&mut self, ui: &Ui, all: &[Note]) -> Vec<Intent> {
        if !self.focused || ui.ctx().egui_wants_keyboard_input() {
            return Vec::new();
        }
        let pressed = |key| ui.input(|i| i.key_pressed(key));
        let mods = ui.input(|i| i.modifiers);
        if mods.command && pressed(Key::A) {
            self.state.picked = all.iter().map(|n| n.from).collect();
        }
        if !self.any_picked(all) || mods.command {
            return Vec::new();
        }
        let way = f32::from(i8::from(pressed(Key::ArrowUp)) - i8::from(pressed(Key::ArrowDown)));
        let step = match (mods.alt, mods.shift) {
            (true, _) => 0.1,
            (_, true) => 12.0,
            _ => 1.0,
        };
        if way != 0.0 {
            return self.changed(all, |_| false, |n| n.by += way * step);
        }
        if pressed(Key::Delete) || pressed(Key::Backspace) {
            return self.changed(all, |_| false, |n| (n.by, n.steady) = (0.0, 0.0));
        }
        Vec::new()
    }

    // -- what is seen --------------------------------------------------------

    /// What is beside the notes: the keys, and what can be done to all of them.
    fn column(&mut self, ui: &mut Ui, column: Rect, all: &[Note], here: impl Fn(&Note) -> bool) -> Vec<Intent> {
        let mut out = Vec::new();
        let p = ui.painter_at(column);
        p.rect_filled(column, 0.0, theme::void());
        let top = column.min.y + RULER_H;
        let keys = Rect::from_min_max(pos2(column.max.x - KEYS_W, top), column.max);
        paint_keys(&p.with_clip_rect(keys), keys, &self.state.pitch);

        let room = Rect::from_min_max(column.min + vec2(6.0, 4.0), pos2(keys.min.x - 6.0, column.max.y));
        if room.width() < 60.0 {
            return out;
        }
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(room).id_salt("voice-column"));
        ui.set_clip_rect(room.intersect(ui.clip_rect()));
        ui.spacing_mut().item_spacing.y = 5.0;
        let name = self.clip.name.clone().or_else(|| self.doc.track(self.track).map(|t| t.name.clone()));
        ui.add(egui::Label::new(egui::RichText::new(name.unwrap_or_default()).strong()).truncate());
        let any = self.any_picked(all);
        let these: Vec<&Note> =
            all.iter().filter(|n| if any { self.state.has(n) } else { here(n) }).collect();
        // All the selected clips, as long as no notes are picked out of this one.
        let whole = !any && self.clips > 1;
        let many = match (any, these.len()) {
            _ if whole => format!("{} clips", self.clips),
            (true, 1) => "1 note picked".into(),
            (true, n) => format!("{n} notes picked"),
            (false, 1) => "1 note".into(),
            (false, n) => format!("{n} notes"),
        };
        ui.label(egui::RichText::new(many).color(theme::text_dim()).size(10.5));
        if these.is_empty() && !whole {
            return out;
        }
        let wide = vec2(room.width(), 18.0);
        let onto = egui::Button::new(self.nearest_said()).min_size(wide);
        if ui.add(onto).on_hover_text("Put each note in the middle of the nearest key").clicked() {
            match whole {
                true => out.push(Intent::act("clip.tune-voice")),
                false => out.extend(self.changed(all, &here, |n| self.meant(n))),
            }
        }
        let mean = these.iter().map(|n| n.steady).sum::<f32>() / these.len().max(1) as f32;
        let mut steady = self.state.steady.unwrap_or(mean) * 100.0;
        ui.label(egui::RichText::new("Steadier").color(theme::text_dim()).size(10.5));
        ui.spacing_mut().slider_width = (room.width() - 44.0).max(20.0);
        let slider = egui::Slider::new(&mut steady, 0.0..=100.0).fixed_decimals(0).suffix("%");
        let slid = ui
            .add(slider)
            .on_hover_text("How much of the wavering within a note is taken out");
        if slid.changed() {
            self.state.steady = Some(steady / 100.0);
        }
        // One edit for the whole drag.
        if let Some(steady) = self.state.steady.filter(|_| !slid.dragged() && !slid.has_focus()) {
            self.state.steady = None;
            match whole {
                true => {
                    let much = Value::Number(f64::from(steady) * 100.0);
                    out.push(Intent::act_with("clip.steady-voice", much));
                }
                false => out.extend(self.changed(all, &here, |n| n.steady = steady)),
            }
        }
        let back = egui::Button::new("As It Was Sung").min_size(wide);
        let changed = if whole { self.changed } else { these.iter().any(|n| n.is_changed()) };
        if ui.add_enabled(changed, back).clicked() {
            match whole {
                true => out.push(Intent::act("clip.as-sung")),
                false => out.extend(self.changed(all, &here, |n| (n.by, n.steady) = (0.0, 0.0))),
            }
        }
        out
    }

    fn paint(&self, ui: &Ui, canvas: Rect, shown: &[Shown], others: &[(ClipId, Shown)]) {
        let p = ui.painter_at(canvas);
        p.rect_filled(canvas, 0.0, theme::roll_white());
        let (h, row) = (canvas.height(), self.state.pitch.key_h);
        for n in self.state.pitch.shown(h) {
            let shade = match self.scale {
                Some(s) if s.root % 12 == n % 12 => Some(theme::roll_root()),
                Some(s) => (!s.contains(n)).then_some(theme::roll_black()),
                None => pitch::is_black(n).then_some(theme::roll_black()),
            };
            let y = canvas.min.y + self.state.pitch.y_of(n, h);
            if let Some(shade) = shade {
                let r = Rect::from_min_size(pos2(canvas.min.x, y), vec2(canvas.width(), row));
                p.rect_filled(r, 0.0, shade);
            }
            if pitch::is_c(n) {
                let y = (y + row).round();
                let line = Stroke::new(1.0, theme::grid_bar());
                p.line_segment([pos2(canvas.min.x, y), pos2(canvas.max.x, y)], line);
            }
        }
        let vis = self.view.visible(canvas.width());
        let lines = grid::lines(&self.doc.tempo, &vis, self.view);
        let subs = grid::subdivisions(&self.doc.tempo, &vis, self.view, self.snap);
        grid::paint(&p, canvas, self.view, &lines, &subs);

        // What is beside the clip is not of it.
        let edge = |at| (canvas.min.x + self.view.x_of(at)).clamp(canvas.min.x, canvas.max.x);
        let (left, right) = (edge(self.clip.start), edge(self.clip.start + self.clip.len));
        for (a, b) in [(canvas.min.x, left), (right, canvas.max.x)] {
            let r = Rect::from_min_max(pos2(a, canvas.min.y), pos2(b, canvas.max.y));
            p.rect_filled(r, 0.0, theme::outside());
        }

        for (_, s) in others.iter().filter(|(_, s)| s.rect.intersects(canvas)) {
            p.rect_filled(s.rect, 3.0, theme::clip_audio().gamma_multiply(0.35));
        }
        for s in shown.iter().filter(|s| s.rect.intersects(canvas)) {
            let picked = self.state.has(&s.note);
            let fill = if picked { theme::note_selected() } else { theme::clip_audio() };
            let strength = if s.note.is_changed() { 1.0 } else { 0.7 };
            p.rect_filled(s.rect, 3.0, fill.gamma_multiply(strength));
            if s.note.by != 0.0 {
                // Where it was sung.
                let y = self.y_of(s.note.pitch, canvas);
                let was = s.rect.translate(vec2(0.0, y - s.rect.center().y));
                let line = Stroke::new(1.0, theme::text_dim().gamma_multiply(0.6));
                p.rect_stroke(was, 3.0, line, egui::StrokeKind::Inside);
            }
        }
        self.paint_line(&p, canvas, shown, (left, right));

        let words = match (self.there, self.voice) {
            (false, _) => Some("There is no sound for this clip"),
            (true, None) => Some("Listening to the recording…"),
            (true, Some(_)) => shown.is_empty().then_some("No voice, or anything else with one pitch at a time, is heard in this clip"),
        };
        if let Some(words) = words {
            let font = FontId::proportional(13.0);
            p.text(canvas.center(), Align2::CENTER_CENTER, words, font, theme::text_dim());
        }
        let x = canvas.min.x + self.view.x_of(self.playhead);
        if canvas.x_range().contains(x) {
            let line = Stroke::new(1.5, theme::playhead());
            p.line_segment([pos2(x, canvas.min.y), pos2(x, canvas.max.y)], line);
        }
    }

    /// The pitch as it goes, where it is now.
    fn paint_line(&self, p: &egui::Painter, canvas: Rect, shown: &[Shown], (left, right): (f32, f32)) {
        let Some(voice) = self.voice.filter(|v| v.step > 0.0 && right > left) else {
            return;
        };
        let (a, b) = (self.moment_at(left - canvas.min.x), self.moment_at(right - canvas.min.x));
        let (from, to) = (a.min(b).max(0.0), a.max(b).max(0.0));
        let (first, last) = ((from / voice.step) as usize, (to / voice.step) as usize);
        let last = last.min(voice.line.len());
        // No more points than can be told apart.
        let apart = (last.saturating_sub(first)) as f32 / (right - left);
        let every = ((apart * STEP) as usize).max(1);
        let ink = Stroke::new(1.5, theme::text());
        let mut run: Vec<Pos2> = Vec::new();
        let mut notes = shown.iter().peekable();
        for k in (first..last).step_by(every) {
            let (at, sung) = (k as f64 * voice.step, voice.line[k]);
            while notes.peek().is_some_and(|s| s.note.to <= at) {
                notes.next();
            }
            if sung.is_nan() {
                if run.len() > 1 {
                    p.line(std::mem::take(&mut run), ink);
                }
                run.clear();
                continue;
            }
            let n = notes.peek().filter(|s| s.note.from <= at).map(|s| &s.note);
            let off = n.map_or(0.0, |n| n.by + n.steady * (n.pitch - sung));
            run.push(pos2(canvas.min.x + self.x_of(at), self.y_of(sung + off, canvas)));
        }
        if run.len() > 1 {
            p.line(run, ink);
        }
    }

    /// The bars over it. A press on it sends the playhead there.
    fn ruler(&self, ui: &Ui, rect: Rect) -> Vec<Intent> {
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, theme::row_alt());
        let mut last = f32::NEG_INFINITY;
        for line in grid::lines(&self.doc.tempo, &self.view.visible(rect.width()), self.view) {
            let x = (rect.min.x + self.view.x_of(line.at)).round();
            let tall = if line.is_bar() { 6.0 } else { 3.0 };
            let ink = Stroke::new(1.0, theme::grid_bar());
            p.line_segment([pos2(x, rect.max.y - tall), pos2(x, rect.max.y)], ink);
            if let Some(n) = line.bar.filter(|_| x - last >= 28.0) {
                let at = pos2(x + 3.0, rect.min.y + 1.0);
                let font = FontId::monospace(10.0);
                p.text(at, Align2::LEFT_TOP, n.to_string(), font, theme::text_dim());
                last = x;
            }
        }
        let x = rect.min.x + self.view.x_of(self.playhead);
        if rect.x_range().contains(x) {
            let line = Stroke::new(1.5, theme::playhead());
            p.line_segment([pos2(x, rect.min.y), pos2(x, rect.max.y)], line);
        }
        let strip = ui.interact(rect, ui.id().with("voice-ruler"), Sense::click_and_drag());
        crate::a11y::button(&strip, "Ruler over the recording");
        let at = strip.interact_pointer_pos().filter(|_| strip.clicked() || strip.dragged());
        let at = at.map(|p| self.view.tick_at(p.x - rect.min.x));
        at.map(|at| Intent::Live(TransientCommand::Locate { at })).into_iter().collect()
    }
}

fn paint_keys(p: &egui::Painter, rect: Rect, view: &Pitch) {
    let h = rect.height();
    for n in view.shown(h) {
        let black = pitch::is_black(n);
        let w = rect.width() * if black { 0.62 } else { 1.0 };
        let y = rect.min.y + view.y_of(n, h);
        let r = Rect::from_min_size(pos2(rect.min.x, y), vec2(w, (view.key_h - 1.0).max(1.0)));
        let fill = if black { theme::key_black() } else { theme::key_white() };
        p.rect_filled(r, 1.0, fill);
        if pitch::is_c(n) && view.key_h >= 7.0 {
            let ink = egui::Color32::from_gray(24);
            let font = FontId::proportional((view.key_h - 2.0).clamp(7.0, 9.5));
            let at = pos2(rect.max.x - 3.0, r.center().y);
            p.text(at, Align2::RIGHT_CENTER, pitch::name(n), font, ink);
        }
    }
}

fn grab_id(ui: &Ui) -> egui::Id {
    ui.id().with("voice-grab")
}
