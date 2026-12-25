//! **One loop, opened**: what it plays, drawn; who plays it; which part of a
//! song it is; and every knob it has.
//!
//! The same window is for something in the library, which is heard and then put
//! in the song, and for clips that came from there ([`Link`]), which are
//! written again as the knobs turn. It changes its [`Recipe`] in place, like
//! the preferences do theirs, and says that it did: [`Ask::Turned`]. What
//! follows from that (the preview playing other notes from the next sixteenth
//! on, the clips written again in one step of the history) is the app's.
//!
//! The picture is of one time round, over the chords there are where it would
//! go: the notes it draws are the notes that are heard and the notes that are
//! put in the song. Nothing is worked out while nothing changes.

use egui::{
    pos2, vec2, Align2, Color32, FontId, Id, Mesh, Rect, RichText, Sense, Shape, Stroke, Ui,
};

use applause_edit::loops::hear::Mix;
use applause_edit::loops::recipe::{comes_first, euclid, total, EUCLID, TAKES};
use applause_edit::loops::{
    Chair, Family, Form, Ground, Kind, ParamSpec, PartKind, PatternNote, Piece, Recipe,
};
use applause_model::document::Document;
use applause_model::ids::{ClipId, TrackId};
use applause_model::track::TrackKind;
use applause_session::{Previewing, Stage};
use applause_time::MusicalTime;

use super::{Ask, Memory};
use crate::clicks::Twice as _;
use crate::intent::Intent;
use crate::sidebar::{Dragged, Onto};
use crate::theme;

/// The names of the drums, down the left of the picture.
const GUTTER: f32 = 92.0;
/// What each stretch of bars is for, along the top of it.
const STRIP: f32 = 15.0;
/// The line over each player's notes: who it is, and how they are heard.
const WHO: f32 = 20.0;

/// What a clip's loop goes by while it is heard.
pub const CLIP: &str = "clip";

/// The clips that are being written again as the knobs turn.
#[derive(Clone)]
pub struct Link {
    /// Which project they are in, and which document of it: see
    /// [`applause_session::Session::documents`].
    pub of: (u64, u64),
    /// The one it was opened on, and the rest of its band.
    pub clips: Vec<(TrackId, ClipId)>,
    /// The revision after the last of our own edits. Any other is somebody
    /// else's, and the clips are to be looked at again.
    pub seen: u64,
    /// One of them is not as it was written.
    pub by_hand: bool,
    /// The song without them, and what tells that from another: worked out
    /// when it is wanted.
    pub around: Option<(u64, Ground)>,
}

/// A loop in the window.
#[derive(Clone)]
pub struct Editing {
    /// What it goes by while it is heard.
    pub id: String,
    pub title: String,
    pub recipe: Recipe,
    /// As it was opened.
    opened: Recipe,
    pub link: Option<Link>,
    pub mix: Mix,
    /// Whose knobs are showing, of a band.
    whose: Option<Chair>,
    more: bool,
    /// A name being typed, to keep it by.
    keeping: Option<String>,
    drawn: Option<Drawn>,
    /// A control has been held since the first change it made.
    turning: bool,
}

/// What the picture is of, worked out.
#[derive(Clone)]
struct Drawn {
    of: Recipe,
    ground: u64,
    at: MusicalTime,
    plan: Vec<(PartKind, u32)>,
    len: MusicalTime,
    parts: Vec<(Chair, Vec<PatternNote>)>,
    pieces: Vec<Piece>,
    chords: Vec<(f32, String)>,
}

/// What it is drawn against.
pub struct Live<'a> {
    pub ground: &'a Ground,
    /// Which ground that is.
    pub version: u64,
    /// Where its first bar would be.
    pub at: MusicalTime,
    pub now: Option<&'a Previewing>,
    /// How far the song is past its first bar, if the song is playing it.
    pub playhead: Option<MusicalTime>,
    pub doc: &'a Document,
    pub memory: &'a mut Memory,
}

impl Editing {
    pub fn new(id: &str, title: &str, recipe: Recipe) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            opened: recipe.clone(),
            recipe,
            link: None,
            mix: Mix::default(),
            whose: None,
            more: false,
            keeping: None,
            drawn: None,
            turning: false,
        }
    }

    /// The same window on a clip, and what was made with it.
    pub fn on(title: &str, recipe: Recipe, link: Link) -> Self {
        let mut this = Self::new(CLIP, title, recipe);
        this.whose = this.recipe.chair.filter(|_| link.clips.len() == 1);
        this.link = Some(link);
        this
    }

    pub fn is_linked(&self) -> bool {
        self.link.is_some()
    }

    /// Whether it is not what was opened any more.
    pub fn is_changed(&self) -> bool {
        self.recipe != self.opened
    }

    /// This is how it stands now, whatever it was: for a clip that was changed
    /// from somewhere else.
    pub fn take(&mut self, recipe: Recipe) {
        self.opened = recipe.clone();
        self.recipe = recipe;
    }

    /// What the window is called.
    pub fn heading(&self) -> &'static str {
        match self.link {
            Some(_) => "Edit Loop in the Song",
            None => "Loop",
        }
    }

    /// Draw it.
    pub fn show(&mut self, ui: &mut Ui, mut live: Live<'_>, out: &mut Vec<Intent>) {
        let before = self.recipe.clone();
        let mix = self.mix.clone();
        self.top(ui, &mut live, out);
        ui.add_space(4.0);
        self.draw(&live);
        self.parts(ui);
        self.arrangement(ui);
        ui.add_space(4.0);
        self.picture(ui, &live, out);
        self.drums(ui);
        ui.separator();
        self.knobs(ui);

        if self.recipe != before {
            out.push(Intent::Loop(Ask::Turned(self.turning)));
            self.turning = ui.input(|i| i.pointer.any_down());
        } else if !ui.input(|i| i.pointer.any_down()) {
            self.turning = false;
        }
        if self.mix != mix {
            out.push(Intent::Loop(Ask::Mixed));
        }
    }

    /// What it is, and everything that is done with the whole of it.
    fn top(&mut self, ui: &mut Ui, live: &mut Live<'_>, out: &mut Vec<Intent>) {
        let heard = (live.now).is_some_and(|n| {
            matches!(&n.sound, applause_session::Sound::Band(b) if *b.name == *self.id)
                && !matches!(n.stage, Stage::Failed(_))
        });
        ui.horizontal(|ui| {
            let play = if heard { "Stop" } else { "Play" };
            if ui
                .add(egui::Button::new(play).min_size(vec2(48.0, 0.0)))
                .on_hover_text("Hear it, with the song if that is playing")
                .clicked()
            {
                out.push(Intent::Loop(Ask::HearEdited(!heard)));
            }
            ui.label(RichText::new(&self.title).strong().size(15.0));
            let mut about = self.recipe.genre().to_string();
            if self.title != self.recipe.name() {
                about = format!("{}, {about}", self.recipe.name());
            }
            if let Some((a, b)) = self.recipe.tempo() {
                about += &format!(", {a} to {b} bpm");
            }
            ui.label(RichText::new(about).small().color(theme::text_dim()));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                self.others(ui, out);
                if self.link.is_none() {
                    self.insert(ui, out);
                }
            });
        });
        self.linked(ui, live, out);
        ui.horizontal(|ui| {
            // Drums go over anything.
            if self.recipe.chairs().iter().any(|c| *c != Chair::Drums) {
                ui.label(RichText::new("Over").small());
                let follows = live.ground.has_chords();
                let mut own = self.recipe.changes.clone();
                let over = match self.link {
                    Some(_) => &mut own,
                    None => &mut live.memory.over,
                };
                let changed = super::over(ui, over, follows);
                if self.link.is_some() {
                    self.recipe.changes = own;
                } else if changed {
                    out.push(Intent::Loop(Ask::Turned(false)));
                }
            }
            let mut take = self.recipe.seed();
            let drag = egui::DragValue::new(&mut take)
                .range(0..=TAKES)
                .prefix("Take ");
            if ui
                .add(drag)
                .on_hover_text("The same knobs, another answer: drag, or type a number")
                .changed()
            {
                self.recipe.reseed(take);
            }
            let dice = ui.input(|i| (i.time * 1000.0) as u32);
            if ui
                .small_button("Randomise")
                .on_hover_text("Turn the knobs at random, not too far")
                .clicked()
            {
                self.recipe.randomise(dice);
            }
            let back = egui::Button::new("Back to Preset").small();
            if ui
                .add_enabled(self.recipe.is_changed(), back)
                .on_hover_text("Every knob and every drum as it comes")
                .clicked()
            {
                self.recipe.restore();
            }
            self.tempo(ui, live, out);
        });
        self.keep(ui, out);
    }

    fn put(&self, onto: Onto, apart: bool) -> Intent {
        Intent::Loop(Ask::Put {
            recipe: Box::new(self.recipe.clone()),
            onto,
            apart,
        })
    }

    /// What is done less often.
    fn others(&mut self, ui: &mut Ui, out: &mut Vec<Intent>) {
        let menu = ui.menu_button("...", |ui| {
            if self.link.is_none() {
                let new = Onto::NewTrack { at: None };
                if ui.button("Insert on New Tracks").clicked() {
                    out.push(self.put(new, false));
                    ui.close();
                }
                let drums = self.recipe.chairs().contains(&Chair::Drums);
                let apart = egui::Button::new("Insert with a Track for Each Drum");
                if ui.add_enabled(drums, apart).clicked() {
                    out.push(self.put(new, true));
                    ui.close();
                }
                ui.separator();
            }
            let window = "In a Window of Its Own, or Back";
            if ui.button(window).clicked() {
                out.push(Intent::act("view.detach-loop"));
                ui.close();
            }
        });
        crate::a11y::button(&menu.response, "Other things to do with the loop");
        menu.response
            .on_hover_text("Other ways to put it in the song, and where this window is");
    }

    fn insert(&mut self, ui: &mut Ui, out: &mut Vec<Intent>) {
        if ui
            .button("Insert")
            .on_hover_text("At the playhead, or filling the loop region")
            .clicked()
        {
            out.push(self.put(Onto::Selected, false));
        }
        if ui
            .button("Keep…")
            .on_hover_text("Keep this version of it, under a name of your own")
            .clicked()
        {
            self.keeping = Some(self.title.clone());
        }
    }

    /// For clips in the song: which, and how they stand.
    fn linked(&mut self, ui: &mut Ui, live: &Live<'_>, out: &mut Vec<Intent>) {
        let Some(link) = &self.link else { return };
        let names: Vec<&str> = (link.clips.iter())
            .filter_map(|(t, _)| Some(live.doc.track(*t)?.name.as_str()))
            .collect();
        ui.horizontal(|ui| {
            let where_ = format!("in the song, on {}", names.join(", "));
            ui.label(RichText::new(where_).small().color(theme::text_dim()));
            if link.by_hand {
                ui.label(RichText::new("edited by hand").small().color(theme::trim()))
                    .on_hover_text("Turning a knob writes it again, and what was changed by hand goes. Undo brings it back");
            }
            let pitched = self.recipe.chairs().iter().any(|c| *c != Chair::Drums);
            if pitched
                && ui
                    .small_button("Follow the Chords Again")
                    .on_hover_text("Write it again over the chords the song has now")
                    .clicked()
            {
                out.push(Intent::Loop(Ask::Follow));
            }
            if ui.small_button("Keep…").clicked() {
                self.keeping = Some(self.title.clone());
            }
        });
    }

    /// Offered where the song is not at a speed, or not in the meter, that it
    /// was written for.
    fn tempo(&mut self, ui: &mut Ui, live: &Live<'_>, out: &mut Vec<Intent>) {
        let bpm = live.doc.tempo.bpm_at_tick(live.at);
        if let Some((a, b)) = self.recipe.tempo() {
            let (a, b) = (f64::from(a), f64::from(b));
            // Half as fast and twice as fast are the same thing to dance to.
            let fits = [bpm, bpm * 2.0, bpm / 2.0]
                .iter()
                .any(|t| (a - 8.0..=b + 8.0).contains(t));
            let mid = ((a + b) / 2.0).round();
            if !fits
                && ui
                    .small_button(format!("Play at {mid:.0}"))
                    .on_hover_text(format!(
                        "It is for {a:.0} to {b:.0} beats a minute, and the song goes at {bpm:.0}"
                    ))
                    .clicked()
            {
                out.push(Intent::Loop(Ask::Tempo(mid)));
            }
        }
        let meter = live.ground.meter(live.at);
        if let Some((n, d)) = self.recipe.meter().filter(|m| *m != meter) {
            if ui
                .small_button(format!("Play in {n}/{d}"))
                .on_hover_text(format!(
                    "It is in {n}/{d}, and the song is in {}/{} here: it is bent to fit",
                    meter.0, meter.1
                ))
                .clicked()
            {
                out.push(Intent::Loop(Ask::Meter(n, d)));
            }
        }
    }

    fn keep(&mut self, ui: &mut Ui, out: &mut Vec<Intent>) {
        let Some(name) = &mut self.keeping else {
            return;
        };
        let mut done = None;
        ui.horizontal(|ui| {
            ui.label(RichText::new("Keep it as").small());
            let field = egui::TextEdit::singleline(name).desired_width(180.0);
            let resp = ui.add(field);
            let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if !resp.has_focus() && !resp.lost_focus() {
                resp.request_focus();
            }
            if ui.small_button("Keep").clicked() || enter {
                done = Some(true);
            }
            if ui.small_button("Cancel").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape))
            {
                done = Some(false);
            }
        });
        match done {
            Some(true) => {
                let name = self.keeping.take().unwrap_or_default();
                out.push(Intent::Loop(Ask::Keep(name)));
            }
            Some(false) => self.keeping = None,
            None => {}
        }
    }

    /// Work out what the picture is of, if it is of something else now.
    fn draw(&mut self, live: &Live<'_>) {
        let mut of = super::fitted(&self.recipe, &live.memory.over, live.ground, live.at);
        if self.link.is_some() {
            of.changes = self.recipe.changes.clone();
        }
        let same = |d: &Drawn| d.ground == live.version && d.at == live.at && d.of == of;
        if self.drawn.as_ref().is_some_and(same) {
            return;
        }
        let g = live.ground;
        let plan = g.lap(&of, live.at);
        let len = g.bars(live.at, total(&plan).max(1));
        // Everybody, with all their drums: who is left out is drawn faintly.
        let whole = Recipe {
            chair: None,
            without: vec![],
            ..of.clone()
        };
        let mut parts = g.write(&whole, live.at, live.at, live.at + len);
        for n in parts.iter_mut().flat_map(|p| &mut p.1) {
            n.at -= live.at;
        }
        let spans = match &of.changes {
            Some(c) => c.over(g.meter(live.at), 0, total(&plan)),
            None => g.chords(live.at, live.at + len),
        };
        let key = match &of.changes {
            Some(c) => Some(c.key()),
            None => g.key(live.at),
        };
        // The kit from the floor up, as it stands: kick, snare, hats and so on.
        let mut pieces = of.pieces();
        pieces.sort_by_key(|p| (Family::ALL.iter().position(|f| *f == p.family()), p.gm()));
        self.drawn = Some(Drawn {
            ground: live.version,
            at: live.at,
            plan,
            len,
            parts,
            pieces,
            chords: (spans.iter())
                .map(|c| (c.at.0 as f32 / len.0 as f32, c.chord.name(key)))
                .collect(),
            of,
        });
    }

    /// A chip for each part of a song it has.
    fn parts(&mut self, ui: &mut Ui) {
        let all = self.recipe.parts();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            let chip = |ui: &mut Ui, text: &str, on: bool, hover: &str| {
                ui.selectable_label(on, RichText::new(text).size(11.5))
                    .on_hover_text(hover)
            };
            let on = self.recipe.form == Form::Main;
            if chip(ui, "Loop", on, "The main part going round, with its fills").clicked() {
                self.recipe.form = Form::Main;
            }
            for (kind, names) in &all {
                for (i, name) in names.iter().enumerate() {
                    let form = Form::Only(*kind, i as u8);
                    let text = match (i, names.len()) {
                        (0, _) => kind.name().to_string(),
                        (i, _) => format!("{}", i + 1),
                    };
                    let on = self.recipe.form == form;
                    let hover =
                        format!("{name}: click to hear only this, drag to put it in the song");
                    let resp = ui
                        .push_id((kind.name(), i), |ui| {
                            let label = RichText::new(&text).size(11.5);
                            ui.add(
                                egui::Button::selectable(on, label).sense(Sense::click_and_drag()),
                            )
                        })
                        .inner
                        .on_hover_text(hover);
                    crate::a11y::toggle(&resp, format!("{} {}", kind.name(), i + 1), on);
                    let one = |r: &Recipe| Recipe {
                        form: form.clone(),
                        ..r.clone()
                    };
                    self.draggable(ui, &resp, one, |title| format!("{title}, {name}"));
                    if resp.clicked() {
                        self.recipe.form = form;
                    }
                }
            }
            let arranged = matches!(self.recipe.form, Form::Song(_));
            let hint = "So many bars of each, one after another";
            let resp = chip(ui, "Arrange", arranged, hint);
            crate::a11y::toggle(&resp, "Arrange the loop", arranged);
            if resp.clicked() && !arranged {
                let has = |k: PartKind| all.iter().any(|(p, _)| *p == k);
                let plan = [
                    (PartKind::Intro, 2),
                    (PartKind::Main, 8),
                    (PartKind::Fill, 1),
                    (PartKind::Bridge, 4),
                    (PartKind::Main, 8),
                    (PartKind::Outro, 2),
                ];
                self.recipe.form = Form::Song(plan.into_iter().filter(|p| has(p.0)).collect());
            }
        });
    }

    /// The plan, as blocks to change.
    fn arrangement(&mut self, ui: &mut Ui) {
        let has: Vec<PartKind> = self.recipe.parts().into_iter().map(|p| p.0).collect();
        let Form::Song(plan) = &mut self.recipe.form else {
            return;
        };
        let mut gone = None;
        let mut moved = None;
        let last = plan.len().saturating_sub(1);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
            for (i, (kind, bars)) in plan.iter_mut().enumerate() {
                let frame = egui::Frame::new()
                    .fill(colour(*kind).gamma_multiply(0.35))
                    .corner_radius(3.0)
                    .inner_margin(vec2(4.0, 1.0));
                frame.show(ui, |ui| {
                    ui.spacing_mut().item_spacing.x = 3.0;
                    ui.menu_button(RichText::new(kind.name()).small(), |ui| {
                        for k in &has {
                            if ui.selectable_label(kind == k, k.name()).clicked() {
                                *kind = *k;
                                ui.close();
                            }
                        }
                        ui.separator();
                        if ui
                            .add_enabled(i > 0, egui::Button::new("Earlier"))
                            .clicked()
                        {
                            moved = Some((i, i - 1));
                            ui.close();
                        }
                        if ui
                            .add_enabled(i < last, egui::Button::new("Later"))
                            .clicked()
                        {
                            moved = Some((i, i + 1));
                            ui.close();
                        }
                        if ui.button("Remove").clicked() {
                            gone = Some(i);
                            ui.close();
                        }
                    });
                    let bars = egui::DragValue::new(bars).range(1..=64).speed(0.1);
                    ui.add(bars).on_hover_text("Bars");
                });
            }
            ui.menu_button(RichText::new("+").small(), |ui| {
                for k in &has {
                    if ui.button(k.name()).clicked() {
                        let bars = match k {
                            PartKind::Main => 8,
                            PartKind::Fill | PartKind::Break => 1,
                            PartKind::Bridge => 4,
                            _ => 2,
                        };
                        plan.push((*k, bars));
                        ui.close();
                    }
                }
            })
            .response
            .on_hover_text("Add a part at the end");
            let all = total(plan);
            let text = format!("{all} bars");
            ui.label(RichText::new(text).small().color(theme::text_dim()));
        });
        if let Some((a, b)) = moved {
            plan.swap(a, b);
        }
        if let Some(i) = gone {
            plan.remove(i);
        }
        if plan.is_empty() {
            self.recipe.form = Form::Main;
        }
    }

    /// Let something be dragged out of the window: `what`, called `name`.
    /// Neither is worked out unless it is.
    fn draggable(
        &self,
        ui: &Ui,
        resp: &egui::Response,
        what: impl FnOnce(&Recipe) -> Recipe,
        name: impl Fn(&str) -> String,
    ) {
        if resp.drag_started() {
            resp.dnd_set_drag_payload(Dragged::Loop {
                id: self.id.clone(),
                recipe: Some(Box::new(what(&self.recipe))),
                name: name(&self.title),
            });
        }
        if resp.dragged() {
            crate::sidebar::carry(ui, resp.id, &name(&self.title));
        }
    }

    /// What it plays, with a line where it has got to.
    fn picture(&mut self, ui: &mut Ui, live: &Live<'_>, out: &mut Vec<Intent>) {
        let Some(drawn) = self.drawn.take() else {
            return;
        };
        let several = drawn.parts.len() > 1;
        let lanes = drawn.pieces.len().max(1) as f32;
        let row = if several { 11.0 } else { 15.0 };
        let tall = |chair: Chair| match chair {
            Chair::Drums => lanes * row,
            _ if several => 62.0,
            _ => 150.0,
        };
        let above = match several || drawn.parts.iter().any(|p| p.0 != Chair::Drums) {
            true => STRIP * 2.0,
            false => STRIP,
        };
        let height = above
            + drawn
                .parts
                .iter()
                .map(|p| tall(p.0) + WHO + 3.0)
                .sum::<f32>();
        let wide = ui.available_width();
        let (area, whole) = ui.allocate_exact_size(vec2(wide, height), Sense::hover());
        crate::a11y::button(&whole, "Loop picture");
        let left = area.left() + GUTTER;
        let field = Rect::from_min_max(pos2(left, area.top()), area.max);
        let x = |at: f32| field.left() + field.width() * at;
        let bars = total(&drawn.plan).max(1) as f32;

        self.strip(ui, &drawn, field, bars);
        let heard = live.now.filter(|n| {
            matches!(&n.sound, applause_session::Sound::Band(b) if *b.name == *self.id)
                && n.stage == Stage::Playing
        });
        let gone = |t: MusicalTime| (t.0 >= 0).then(|| (t.0 % drawn.len.0.max(1)) as f32);
        let at = match live.playhead {
            Some(t) => gone(t).map(|t| t / drawn.len.0.max(1) as f32),
            None => heard.map(|n| n.position.clamp(0.0, 1.0)),
        };
        let mut top = area.top() + above;
        for (chair, notes) in &drawn.parts {
            let line = Rect::from_min_size(pos2(area.left(), top), vec2(wide, WHO));
            self.who(ui, line, *chair, several, live.doc);
            let body =
                Rect::from_min_size(pos2(left, top + WHO), vec2(field.width(), tall(*chair)));
            let is_in = self.recipe.chair.is_none_or(|c| c == *chair);
            let loud = is_in && self.mix.hears(*chair);
            self.body(ui, body, (*chair, notes), &drawn, (bars, loud), out);
            top = body.bottom() + 3.0;
        }
        if let Some(at) = at {
            let x = x(at);
            ui.painter().line_segment(
                [pos2(x, area.top() + STRIP), pos2(x, area.bottom())],
                Stroke::new(1.5, theme::playhead()),
            );
        }
        self.drawn = Some(drawn);
    }

    /// The parts, the bars and the chords, along the top.
    fn strip(&self, ui: &Ui, drawn: &Drawn, field: Rect, bars: f32) {
        let p = ui.painter().with_clip_rect(field);
        let mut at = 0.0;
        for (kind, n) in &drawn.plan {
            let x = |b: f32| field.left() + field.width() * b / bars;
            let r = Rect::from_min_max(
                pos2(x(at), field.top()),
                pos2(x(at + *n as f32) - 1.0, field.top() + STRIP - 2.0),
            );
            p.rect_filled(r, 2.0, colour(*kind).gamma_multiply(0.45));
            let text = p.layout_no_wrap(
                kind.name().to_string(),
                FontId::proportional(10.0),
                theme::text(),
            );
            if text.size().x + 6.0 < r.width() {
                let at = Align2::LEFT_CENTER.align_size_within_rect(text.size(), r.shrink(3.0));
                p.galley(at.min, text, theme::text());
            }
            at += *n as f32;
        }
        let mut free = field.left();
        let drums_only = drawn.parts.iter().all(|p| p.0 == Chair::Drums);
        for (at, name) in drawn.chords.iter().filter(|_| !drums_only) {
            let x = field.left() + field.width() * at;
            let text =
                p.layout_no_wrap(name.clone(), FontId::proportional(10.5), theme::text_dim());
            if x < free {
                continue;
            }
            free = x + text.size().x + 4.0;
            p.galley(pos2(x + 2.0, field.top() + STRIP), text, theme::text_dim());
        }
    }

    /// Who is playing, whether they are heard, and through what.
    fn who(&mut self, ui: &mut Ui, line: Rect, chair: Chair, several: bool, doc: &Document) {
        let mut ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(line)
                .layout(egui::Layout::left_to_right(egui::Align::Center))
                .id_salt(("who", chair.name())),
        );
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.spacing_mut().button_padding = vec2(4.0, 0.0);
        let name = RichText::new(chair.name()).size(11.5).strong();
        let label = ui.add(
            egui::Label::new(name)
                .selectable(false)
                .sense(Sense::click_and_drag()),
        );
        let only = |r: &Recipe| Recipe {
            chair: several.then_some(chair).or(r.chair),
            ..r.clone()
        };
        let name = |title: &str| format!("{title}, {}", chair.name());
        self.draggable(&ui, &label, only, name);
        label.on_hover_text("Drag to put only this in the song");
        if several {
            for (text, solo) in [("M", false), ("S", true)] {
                let list = match solo {
                    true => &mut self.mix.solo,
                    false => &mut self.mix.muted,
                };
                let on = list.contains(&chair);
                let resp = ui.selectable_label(on, RichText::new(text).size(10.5));
                let what = if solo { "Solo" } else { "Mute" };
                crate::a11y::toggle(&resp, format!("{what} {}", chair.name()), on);
                if resp
                    .on_hover_text(format!("{what} while listening"))
                    .clicked()
                {
                    match on {
                        true => list.retain(|c| *c != chair),
                        false => list.push(chair),
                    }
                }
            }
        }
        // Its own sound, or a track's.
        let plays = |t: &applause_model::track::Track| {
            t.kind == TrackKind::Midi
                && t.instrument.is_some()
                && applause_edit::loops::place::takes(t, chair)
        };
        let through = self
            .mix
            .track(chair)
            .and_then(|t| doc.track(t))
            .filter(|t| plays(t));
        let shown = through.map_or("a sound of its own", |t| t.name.as_str());
        let mut chosen = through.map(|t| t.id);
        let before = chosen;
        egui::ComboBox::from_id_salt(("through", chair.name()))
            .width(130.0)
            .truncate()
            .selected_text(RichText::new(shown).size(10.5))
            .show_ui(&mut ui, |ui| {
                ui.selectable_value(&mut chosen, None, "A sound of its own");
                for t in doc.tracks.iter().filter(|t| plays(t)) {
                    ui.selectable_value(&mut chosen, Some(t.id), &t.name);
                }
            })
            .response
            .on_hover_text("What it is heard through: a track's instrument, with its effects, or one of its own");
        if chosen != before {
            self.mix.through.retain(|(c, _)| *c != chair);
            self.mix.through.extend(chosen.map(|t| (chair, t)));
        }
    }

    /// One player's notes.
    fn body(
        &mut self,
        ui: &mut Ui,
        r: Rect,
        (chair, notes): (Chair, &[PatternNote]),
        drawn: &Drawn,
        (bars, loud): (f32, bool),
        out: &mut Vec<Intent>,
    ) {
        let resp = ui.interact(
            r,
            Id::new(("loop body", chair.name())),
            Sense::click_and_drag(),
        );
        self.draggable(ui, &resp, Recipe::clone, str::to_string);
        if resp.clicked() {
            out.push(Intent::Loop(Ask::HearEdited(true)));
        }
        resp.on_hover_text("Click to hear it, drag it to a track or to the space under them");
        let p = ui.painter().clone();
        p.rect_filled(r, 2.0, theme::roll_white());
        let beats = drawn.len.beats() as f32;
        let mut x = 0.0;
        while x <= beats && beats / bars > 0.0 && r.width() / beats > 5.0 {
            let at = r.left() + r.width() * x / beats;
            p.vline(at, r.y_range(), Stroke::new(1.0, theme::grid()));
            x += 1.0;
        }
        for b in 0..=bars as i32 {
            let at = r.left() + r.width() * b as f32 / bars;
            p.vline(at, r.y_range(), Stroke::new(1.0, theme::grid_bar()));
        }
        let whole = drawn.len.0.max(1) as f32;
        let mut mesh = Mesh::default();
        let mut put = |x: f32, w: f32, y: f32, h: f32, velocity: f32, dim: bool| {
            let strong = 0.4 + 0.6 * velocity;
            let colour = theme::roll_note().gamma_multiply(if dim { 0.15 } else { strong });
            let x2 = (x + w).min(r.right());
            mesh.add_colored_rect(Rect::from_min_max(pos2(x, y), pos2(x2, y + h)), colour);
        };
        if chair == Chair::Drums {
            let row = r.height() / drawn.pieces.len().max(1) as f32;
            // A hit is a sixteenth wide, or what is left of one.
            let w = (r.width() / beats / 4.0 * 0.7).clamp(2.0, 14.0);
            for (i, piece) in drawn.pieces.iter().rev().enumerate() {
                let y = r.top() + i as f32 * row;
                if i % 2 == 1 {
                    let back = Rect::from_min_size(pos2(r.left(), y), vec2(r.width(), row));
                    p.rect_filled(back, 0.0, theme::grid().gamma_multiply(0.35));
                }
                let out_ = self.recipe.without.contains(piece);
                for n in notes.iter().filter(|n| n.pitch == piece.gm()) {
                    let x = r.left() + r.width() * n.at.0 as f32 / whole;
                    put(x, w, y + 1.5, row - 3.0, n.velocity, out_ || !loud);
                }
                self.lane(
                    ui,
                    Rect::from_min_size(pos2(r.left() - GUTTER, y), vec2(GUTTER - 4.0, row)),
                    *piece,
                );
            }
        } else if !notes.is_empty() {
            let low = notes.iter().map(|n| n.pitch).min().unwrap_or(60);
            let high = notes.iter().map(|n| n.pitch).max().unwrap_or(60);
            let span = f32::from(high - low).max(12.0) + 1.0;
            let row = (r.height() - 6.0) / span;
            let thick = (row * 0.9).clamp(2.0, 9.0);
            for n in notes {
                let y = r.bottom() - 3.0 - (f32::from(n.pitch - low) + 0.5) * row - thick * 0.5;
                let x = r.left() + r.width() * n.at.0 as f32 / whole;
                let w = (r.width() * n.len.0 as f32 / whole - 1.0).max(2.0);
                put(x, w, y, thick, n.velocity, !loud);
            }
            let dim = theme::text_dim();
            let font = FontId::proportional(9.5);
            for (pitch, y, a) in [
                (high, r.top() + 1.0, Align2::RIGHT_TOP),
                (low, r.bottom() - 1.0, Align2::RIGHT_BOTTOM),
            ] {
                let name = applause_edit::ops::notes::pitch_name(pitch);
                p.text(pos2(r.left() - 6.0, y), a, name, font.clone(), dim);
            }
        }
        ui.painter().add(Shape::mesh(mesh));
    }

    /// A drum's name: whether it is in, and something to drag.
    fn lane(&mut self, ui: &mut Ui, r: Rect, piece: Piece) {
        let resp = ui.interact(
            r,
            Id::new(("loop drum", piece.name())),
            Sense::click_and_drag(),
        );
        let on = !self.recipe.without.contains(&piece);
        crate::a11y::toggle(&resp, format!("Play {}", piece.name()), on);
        let alone = |r: &Recipe| Recipe {
            chair: (r.players().len() > 1).then_some(Chair::Drums),
            without: r.pieces().into_iter().filter(|p| *p != piece).collect(),
            ..r.clone()
        };
        let name = |title: &str| format!("{title}, {}", piece.name());
        self.draggable(ui, &resp, alone, name);
        if resp.clicked() {
            match ui.input(|i| i.modifiers.command || i.modifiers.shift) {
                true => self.only(&[piece]),
                false => self.toggle(&[piece]),
            }
        }
        let hot = resp.hovered();
        let p = ui.painter();
        let box_ = Rect::from_center_size(pos2(r.left() + 6.0, r.center().y), vec2(7.0, 7.0));
        let colour = match (on, hot) {
            (true, _) => theme::roll_note(),
            (false, _) => theme::text_dim(),
        };
        match on {
            true => p.rect_filled(box_, 1.5, colour),
            false => p.rect_stroke(
                box_,
                1.5,
                Stroke::new(1.0, colour),
                egui::StrokeKind::Inside,
            ),
        };
        let text = if hot || on {
            theme::text()
        } else {
            theme::text_dim()
        };
        let font = FontId::proportional((r.height() - 1.5).clamp(9.0, 11.0));
        p.with_clip_rect(r).text(
            pos2(r.left() + 14.0, r.center().y),
            Align2::LEFT_CENTER,
            piece.name(),
            font,
            text,
        );
        resp.on_hover_text(
            "Click to leave it out, or Ctrl+click for nothing else. Drag to put only this in the song",
        );
    }

    fn toggle(&mut self, pieces: &[Piece]) {
        let without = &mut self.recipe.without;
        // All of them in, unless they all are.
        let all_in = pieces.iter().all(|p| !without.contains(p));
        without.retain(|p| !pieces.contains(p));
        if all_in {
            without.extend(pieces);
        }
        without.sort_unstable();
    }

    fn only(&mut self, pieces: &[Piece]) {
        let mut without = self.recipe.pieces();
        without.retain(|p| !pieces.contains(p));
        without.sort_unstable();
        // Asked for again, everything is back.
        self.recipe.without = match self.recipe.without == without {
            true => vec![],
            false => without,
        };
    }

    /// The drums by the handful.
    fn drums(&mut self, ui: &mut Ui) {
        let pieces = self.drawn.as_ref().map(|d| d.pieces.clone());
        let Some(pieces) = pieces.filter(|p| p.len() > 1) else {
            return;
        };
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            ui.label(RichText::new("Hear").small().color(theme::text_dim()));
            if ui.small_button("Everything").clicked() {
                self.recipe.without.clear();
            }
            for family in Family::ALL {
                let of: Vec<Piece> = (pieces.iter().copied())
                    .filter(|p| p.family() == family)
                    .collect();
                if of.is_empty() {
                    continue;
                }
                let on = of.iter().any(|p| !self.recipe.without.contains(p));
                let label = RichText::new(family.name()).small();
                let resp = ui.selectable_label(on, label);
                let hint = format!(
                    "{}: click to leave it out or have it back, Ctrl+click for nothing else",
                    family.name()
                );
                if resp.on_hover_text(hint).clicked() {
                    match ui.input(|i| i.modifiers.command || i.modifiers.shift) {
                        true => self.only(&of),
                        false => self.toggle(&of),
                    }
                }
            }
        });
    }

    /// The knobs: whoever's are asked for, the ones that matter first.
    fn knobs(&mut self, ui: &mut Ui) {
        let players = self.recipe.players();
        if players.len() > 1 {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                for who in std::iter::once(None).chain(players.iter().map(|c| Some(*c))) {
                    let name = who.map_or("Everybody", |c| c.name());
                    let turned = !self.recipe.params(who).is_empty();
                    let mut text = RichText::new(name).size(11.5);
                    if turned {
                        text = text.color(theme::roll_note());
                    }
                    // "Drums" is also what is heard, above.
                    let resp = ui.selectable_label(self.whose == who, text);
                    crate::a11y::toggle(&resp, format!("{name}'s knobs"), self.whose == who);
                    if resp.clicked() {
                        self.whose = who;
                    }
                }
            });
        }
        let whose = self.whose.filter(|_| players.len() > 1);
        let kind = match whose {
            Some(Chair::Drums) => Kind::Groove,
            Some(Chair::Bass) => Kind::Bass,
            Some(Chair::Chords) => Kind::Comp,
            None => self.recipe.kind().unwrap_or(Kind::Groove),
        };
        let specs = self.recipe.specs(whose);
        let own = |s: &ParamSpec| s.id == "seed" || EUCLID.contains(&s.id);
        let (first, rest): (Vec<_>, Vec<_>) = (specs.iter().copied())
            .filter(|s| !own(s))
            .partition(|s| comes_first(s, kind));
        let (rows, first): (Vec<_>, Vec<_>) = first.into_iter().partition(|s| is_row(s.id));
        self.circles(ui, whose, &rows);
        self.grid(ui, "first", whose, &first);
        let circle: Vec<ParamSpec> = specs
            .iter()
            .copied()
            .filter(|s| EUCLID.contains(&s.id))
            .collect();
        if circle.len() == 3 {
            self.euclid(ui, whose, &circle);
        }
        let turned = rest
            .iter()
            .any(|s| self.recipe.params(whose).get(s.id).is_some());
        let label = match (self.more, turned) {
            (true, _) => "Less",
            (false, true) => "More (some are turned)",
            (false, false) => "More",
        };
        if ui.small_button(label).clicked() {
            self.more = !self.more;
        }
        if self.more {
            self.grid(ui, "rest", whose, &rest);
        }
    }

    fn grid(&mut self, ui: &mut Ui, salt: &str, whose: Option<Chair>, specs: &[ParamSpec]) {
        let across = ((ui.available_width() / 250.0) as usize).max(1);
        egui::Grid::new(("loop knobs", salt))
            .num_columns(across * 2)
            .spacing(vec2(8.0, 4.0))
            .show(ui, |ui| {
                for (i, s) in specs.iter().enumerate() {
                    self.knob(ui, whose, s);
                    if (i + 1) % across == 0 {
                        ui.end_row();
                    }
                }
            });
    }

    /// One knob: its name, and whatever it takes to turn it.
    fn knob(&mut self, ui: &mut Ui, whose: Option<Chair>, spec: &ParamSpec) {
        // One player's knob rests where everybody's is.
        let mut spec = *spec;
        if whose.is_some() {
            if let Some(all) = self.recipe.params(None).get(spec.id) {
                spec = spec.with_default(all);
            }
        }
        let params = self.recipe.params_mut(whose);
        let turned = params.get(spec.id).is_some();
        let mut v = params.value(&spec);
        let was = v;
        let name = match turned {
            true => format!("{} •", spec.name),
            false => spec.name.to_string(),
        };
        let name = RichText::new(name).size(11.5).color(match turned {
            true => theme::roll_note(),
            false => theme::text(),
        });
        let label = ui.add(
            egui::Label::new(name)
                .selectable(false)
                .sense(Sense::click()),
        );
        let help = match turned {
            true => format!("{}\nDouble-click to put it back", spec.help),
            false => spec.help.to_string(),
        };
        let mut reset = label.twice();
        label.on_hover_text(&help);
        ui.horizontal(|ui| {
            if spec.is_switch() {
                let mut on = v >= 0.5;
                let resp = ui.checkbox(&mut on, "");
                crate::a11y::toggle(&resp, spec.name, on);
                resp.on_hover_text(&help);
                v = on as u8 as f32;
            } else if !spec.choices.is_empty() {
                let combo = egui::ComboBox::from_id_salt(("knob", spec.id))
                    .width(124.0)
                    .height(420.0)
                    .truncate()
                    .selected_text(RichText::new(spec.show(v)).size(11.5));
                let resp = combo
                    .show_ui(ui, |ui| {
                        for (i, name) in spec.choices.iter().enumerate() {
                            ui.selectable_value(&mut v, i as f32, *name);
                        }
                    })
                    .response;
                resp.on_hover_text(&help);
            } else {
                ui.spacing_mut().slider_width = 92.0;
                let slider = egui::Slider::new(&mut v, spec.min..=spec.max)
                    .step_by(f64::from(spec.step))
                    .show_value(false);
                let resp = ui.add(slider);
                crate::a11y::slider(&resp, spec.name, f64::from(v));
                reset |= resp.twice();
                resp.on_hover_text(&help);
                let text = RichText::new(spec.show(v)).small().color(theme::text_dim());
                ui.add_sized(vec2(28.0, 14.0), egui::Label::new(text).selectable(false));
            }
        });
        if reset {
            params.reset(spec.id);
        } else if v != was {
            params.set(spec.id, spec.fit(v));
        }
    }

    /// A line of its own for the Euclidean rhythm of a part: so many hits, as
    /// even as they go, in so many steps, starting so far round.
    fn euclid(&mut self, ui: &mut Ui, whose: Option<Chair>, specs: &[ParamSpec]) {
        ui.horizontal(|ui| {
            let v: Vec<f32> = (specs.iter())
                .map(|s| self.recipe.params(whose).value(s))
                .collect();
            let on = v[0] >= 1.0;
            let name = RichText::new("Euclidean").size(11.5).color(match on {
                true => theme::roll_note(),
                false => theme::text(),
            });
            ui.label(name).on_hover_text(
                "So many hits as evenly as they go in so many steps, in place of its own rhythm. \
                 No hits is its own rhythm",
            );
            for (s, what) in specs.iter().zip(["hits", "in", "turned by"]) {
                self.number(ui, whose, s, what);
            }
            if on {
                steps(ui, v[0] as u32, v[1] as u32, v[2] as i64);
            }
        });
    }

    fn number(&mut self, ui: &mut Ui, whose: Option<Chair>, s: &ParamSpec, what: &str) {
        let params = self.recipe.params_mut(whose);
        let mut v = params.value(s);
        let was = v;
        ui.label(RichText::new(what).small().color(theme::text_dim()));
        let drag = egui::DragValue::new(&mut v)
            .range(s.min..=s.max)
            .speed(0.08)
            .fixed_decimals(0);
        let resp = ui.add(drag);
        crate::a11y::slider(&resp, s.name, f64::from(v));
        resp.on_hover_text(format!("{}: drag, or type a number", s.name));
        if v != was {
            params.set(s.id, s.fit(v));
        }
    }

    /// The generator's table: hits, steps and turn for each drum, and what
    /// that comes to.
    fn circles(&mut self, ui: &mut Ui, whose: Option<Chair>, specs: &[ParamSpec]) {
        if specs.is_empty() {
            return;
        }
        egui::Grid::new("loop circles")
            .spacing(vec2(8.0, 4.0))
            .show(ui, |ui| {
                for three in specs.chunks(3) {
                    let name = three[0].name.split(' ').next().unwrap_or("");
                    ui.label(RichText::new(name).size(11.5));
                    for (s, what) in three.iter().zip(["hits", "in", "turned by"]) {
                        ui.horizontal(|ui| self.number(ui, whose, s, what));
                    }
                    let v: Vec<f32> = (three.iter())
                        .map(|s| self.recipe.params(whose).value(s))
                        .collect();
                    if let [hits, n, turn] = v[..] {
                        steps(ui, hits as u32, n as u32, turn as i64);
                    }
                    ui.end_row();
                }
            });
    }
}

/// The generator's knobs that come in threes: "kick_k", "kick_n", "kick_r".
fn is_row(id: &str) -> bool {
    matches!(id.rsplit_once('_'), Some((_, "k" | "n" | "r")))
}

/// A Euclidean rhythm, as a row of dots.
fn steps(ui: &mut Ui, hits: u32, n: u32, turn: i64) {
    let on = euclid(hits, n, turn);
    let (r, _) = ui.allocate_exact_size(vec2(on.len() as f32 * 9.0, 12.0), Sense::hover());
    for (i, on) in on.iter().enumerate() {
        let at = pos2(r.left() + i as f32 * 9.0 + 4.5, r.center().y);
        match on {
            true => ui.painter().circle_filled(at, 3.6, theme::roll_note()),
            false => ui
                .painter()
                .circle_stroke(at, 2.6, Stroke::new(1.0, theme::text_dim())),
        };
    }
}

/// A part of a song, told from the others.
fn colour(kind: PartKind) -> Color32 {
    match kind {
        PartKind::Main => theme::clip_midi(),
        PartKind::Variation => theme::wave(),
        PartKind::Fill => theme::trim(),
        PartKind::Break => theme::marker(),
        PartKind::Bridge => theme::tempo(),
        PartKind::Build => theme::loop_bar(),
        PartKind::Intro | PartKind::Outro => theme::send(),
    }
}
