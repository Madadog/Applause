//! The panel that reshapes a phrase by ear: quantize by some strength and
//! swing, loosen, join up, give a crescendo, strum, break into a pattern, slide
//! from note to note, scoop, shake and swell.
//!
//! It is live. The notes change in the document as a slider moves, so what
//! is on screen and what plays is the result and not a picture of it, and
//! the outlines left behind show where the notes were. The whole visit is
//! one undo step, however many sliders were moved: the first change opens
//! it and the rest amend it, each worked out again from the notes as they
//! were when the panel opened (see [`applause_edit::ops::phrase`]). Cancel
//! is that one undo.
//!
//! If anything else edits the song meanwhile (an undo, a note dragged) the
//! panel closes and leaves the notes as they then are, since its beginning
//! is no longer the document's.

use std::sync::Arc;

use egui::{pos2, vec2, Rect, Stroke, Ui};

use applause_edit::action::Edit;
use applause_edit::ops::chords::{Arp, Order};
use applause_edit::ops::gestures::{Ends, Slides, Swell, Vibrato, Way};
use applause_edit::ops::groove::{Groove, Put};
use applause_edit::ops::notes::{self, Group};
use applause_edit::ops::phrase::{self, Humanize, Lengths, Quantize, Shape, Velocity};
use applause_edit::snap::{label as label_of, Feel, SHORTEST, SIZES};
use applause_model::note::Expr;
use applause_time::{MusicalTime, PPQN};

use super::{Part, Roll};
use crate::intent::Intent;
use crate::theme;

/// Which panel: what a verb or the strip's menu asks for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Quantize,
    Humanize,
    Lengths,
    Velocity,
    Strum,
    Arpeggio,
    Slides,
    Ends,
    Vibrato,
    Swell,
    Groove,
}

impl Kind {
    pub const ALL: [Kind; 11] = [
        Kind::Quantize,
        Kind::Humanize,
        Kind::Lengths,
        Kind::Velocity,
        Kind::Strum,
        Kind::Arpeggio,
        Kind::Slides,
        Kind::Ends,
        Kind::Vibrato,
        Kind::Swell,
        Kind::Groove,
    ];

    /// The frontend verb that opens it.
    pub fn verb(self) -> &'static str {
        match self {
            Kind::Quantize => "roll.shape-quantize",
            Kind::Humanize => "roll.shape-humanize",
            Kind::Lengths => "roll.shape-lengths",
            Kind::Velocity => "roll.shape-velocity",
            Kind::Strum => "roll.shape-strum",
            Kind::Arpeggio => "roll.shape-arpeggio",
            Kind::Slides => "roll.shape-slides",
            Kind::Ends => "roll.shape-ends",
            Kind::Vibrato => "roll.shape-vibrato",
            Kind::Swell => "roll.shape-swell",
            Kind::Groove => "roll.shape-groove",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::Quantize => "Quantize…",
            Kind::Humanize => "Humanize…",
            Kind::Lengths => "Lengths and legato…",
            Kind::Velocity => "Velocities and crescendo…",
            Kind::Strum => "Strum chords…",
            Kind::Arpeggio => "Arpeggiate chords…",
            Kind::Slides => "Slides between notes…",
            Kind::Ends => "Scoops and falls…",
            Kind::Vibrato => "Vibrato…",
            Kind::Swell => "Modulation…",
            Kind::Groove => "Copied groove…",
        }
    }

    /// Its key in the roll, with Shift.
    pub fn key(self) -> char {
        match self {
            Kind::Quantize => 'q',
            Kind::Humanize => 'h',
            Kind::Lengths => 'l',
            Kind::Velocity => 'v',
            Kind::Strum => 's',
            Kind::Arpeggio => 'p',
            Kind::Slides => 'j',
            Kind::Ends => 'k',
            Kind::Vibrato => 'o',
            Kind::Swell => 'm',
            Kind::Groove => 'u',
        }
    }

    /// `None` for the groove while none was copied.
    fn begin(self, grid: MusicalTime, groove: Option<Groove>) -> Option<Shape> {
        Some(match self {
            Kind::Quantize => Shape::Quantize(Quantize::to(grid)),
            Kind::Humanize => Shape::Humanize(Humanize::default()),
            Kind::Lengths => Shape::Lengths(Lengths::default()),
            Kind::Velocity => Shape::Velocity(Velocity::default()),
            Kind::Strum => Shape::Strum(PPQN / 32),
            Kind::Arpeggio => Shape::Arpeggio(Arp::default()),
            Kind::Slides => Shape::Slides(Slides::default()),
            Kind::Ends => Shape::Ends(Ends::default()),
            Kind::Vibrato => Shape::Vibrato(Vibrato::default()),
            Kind::Swell => Shape::Swell(Swell::default()),
            Kind::Groove => Shape::Groove(Put { groove: groove?, time: 1.0, loud: 0.5 }),
        })
    }
}

/// A visit to the panel, from its opening.
#[derive(Clone)]
struct Live {
    shape: Shape,
    /// The notes as they were.
    base: Arc<Vec<Group>>,
    /// The notes as the document was last told to have them.
    now: Arc<Vec<Group>>,
    /// Whether anything has been sent: the undo step is open.
    sent: bool,
    /// Something was sent last frame, so the revision seen now is this
    /// panel's own doing.
    pending: bool,
    revision: u64,
    /// Nothing was selected: it is the whole clip.
    whole: bool,
}

const PANEL_W: f32 = 250.0;

/// The grids and rates a panel offers: every size of the grid under a bar, each
/// with its triplets after it.
pub(super) fn rates() -> impl Iterator<Item = MusicalTime> {
    let under = SIZES.iter().filter(|s| **s < MusicalTime(4 * PPQN));
    under.flat_map(|s| [Feel::Straight, Feel::Triplet].map(|f| f.of_straight(*s)))
}

impl Roll<'_> {
    fn shape_key(&self) -> egui::Id {
        crate::pane::id(("roll-shape", self.key()))
    }

    /// Whether the panel is open on this roll.
    pub(super) fn shaping_now(&self, ui: &Ui) -> bool {
        let live: Option<Option<Live>> = ui.data(|d| d.get_temp(self.shape_key()));
        live.flatten().is_some()
    }

    /// Open the panel if one was asked for, run the one that is open, and
    /// draw where its notes were.
    pub(super) fn shaping(&mut self, ui: &mut Ui, canvas: Rect, parts: &[Part]) -> Vec<Intent> {
        let key = self.shape_key();
        let mut live: Option<Live> = ui.data(|d| d.get_temp::<Option<Live>>(key)).flatten();
        let mut out = Vec::new();
        let mut dirty = false;

        if let Some(kind) = self.more.ask.take() {
            // One at a time: a panel already open keeps what it did.
            let mut base: Vec<Group> = notes::of(self.doc, self.sel)
                .into_iter()
                .filter(|g| parts.iter().any(|p| p.clip == g.clip))
                .collect();
            let whole = base.is_empty();
            if whole {
                base = (parts.iter())
                    .filter_map(|p| notes::all_in(self.doc, p.track, p.clip))
                    .filter(|g| !g.notes.is_empty())
                    .collect();
            }
            let begun = kind.begin(self.snap.grid, self.more.groove);
            live = begun.filter(|_| !base.is_empty()).map(|shape| {
                let base = Arc::new(base);
                Live {
                    shape,
                    now: base.clone(),
                    base,
                    sent: false,
                    pending: false,
                    revision: self.more.revision,
                    whole,
                }
            });
            dirty = live.is_some();
        }
        let Some(mut state) = live else {
            ui.data_mut(|d| d.insert_temp(key, None::<Live>));
            return out;
        };
        // Somebody else's edit: this is no longer the song it began from.
        match state.pending {
            true => (state.revision, state.pending) = (self.more.revision, false),
            false if state.revision != self.more.revision => {
                ui.data_mut(|d| d.insert_temp(key, None::<Live>));
                return out;
            }
            false => {}
        }

        // (Not in a drum roll, whose rows are lanes and not pitches.)
        if self.kit.is_none() {
            self.outlines(ui, canvas, parts, &state);
        }
        let was = state.shape;
        let mut verdict = self.panel(ui, canvas, &mut state);
        // Enter and Escape, which the app took before any shortcut saw them
        // because this said last frame that a panel was open.
        ui.data_mut(|d| {
            if let Some(said) = d.remove_temp::<bool>(verdict_id()) {
                verdict = verdict.or(Some(said));
            }
            d.insert_temp(open_id(), d.get_temp::<u64>(frame_id()).unwrap_or(0));
        });
        dirty |= state.shape != was;

        if dirty && verdict != Some(false) {
            let tuning = self.tuning();
            let tempo = &self.doc.tempo;
            let mut next =
                phrase::shaped(&state.base, state.shape, SHORTEST, tempo, tuning, self.ids);
            // One that is pulled to a line before its clip has the clip begin
            // there; what the panel began from is counted from there as well.
            let mut cmds = notes::room_before(self.doc, &mut next, |clip, by| {
                for was in [&mut state.base, &mut state.now] {
                    notes::later(Arc::<Vec<_>>::make_mut(was), clip, by);
                }
            });
            cmds.extend(phrase::diff(&state.now, &next));
            if !cmds.is_empty() {
                out.push(match state.sent {
                    true => Intent::Amend(cmds),
                    false => Intent::Command(cmds),
                });
                (state.sent, state.pending) = (true, true);
                // An arpeggio's notes are new ones: they are what is held. And
                // of notes made one, those that came back when they are not.
                if matches!(state.shape, Shape::Arpeggio(_)) || !state.whole && fewer(&state.now, &next) {
                    let mut sel = self.sel.clone();
                    sel.clear_notes();
                    for g in &next {
                        for n in &g.notes {
                            sel.add_note(g.clip, n.id);
                        }
                    }
                    out.push(Intent::cursor(Edit::Selection(sel)));
                }
                state.now = Arc::new(next);
            }
        }
        // Cancel is the one undo step the visit was.
        if verdict == Some(false) && state.sent {
            out.push(Intent::act("edit.undo"));
        }
        let keep = verdict.is_none().then_some(state);
        ui.data_mut(|d| d.insert_temp(key, keep));
        out
    }

    /// Where the notes were when the panel opened, as outlines.
    fn outlines(&self, ui: &Ui, canvas: Rect, parts: &[Part], state: &Live) {
        let p = ui.painter_at(canvas);
        let stroke = Stroke::new(1.0, theme::text_dim().gamma_multiply(0.75));
        let vis = self.view.visible(canvas.width());
        let rows = self.state.pitch.visible(canvas.height());
        // Outlines are a hint; past a screenful of them they are a fog.
        let mut left = 1500;
        for g in state.base.iter() {
            let Some(part) = parts.iter().find(|p| p.clip == g.clip) else {
                continue;
            };
            for n in &g.notes {
                let at = part.start + n.start;
                if !Self::in_view(&rows, n) || !self.view.spans(&vis, at, n.len) {
                    continue;
                }
                p.rect_stroke(
                    self.note_rect(canvas, at, n.len, n),
                    1.0,
                    stroke,
                    egui::StrokeKind::Inside,
                );
                left -= 1;
                if left == 0 {
                    return;
                }
            }
        }
    }

    /// The panel itself. `Some(true)` for Done, `Some(false)` for Cancel.
    fn panel(&self, ui: &mut Ui, canvas: Rect, state: &mut Live) -> Option<bool> {
        let w = PANEL_W.min(canvas.width() - 16.0);
        if w < 120.0 {
            return Some(true);
        }
        let at = pos2(canvas.max.x - w - 14.0, canvas.min.y + 8.0);
        let notes: usize = state.base.iter().map(|g| g.notes.len()).sum();
        let mut verdict = None;
        egui::Area::new(self.shape_key().with("panel"))
            .order(egui::Order::Foreground)
            .fixed_pos(at)
            .constrain_to(ui.ctx().content_rect())
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_width(w);
                    ui.style_mut().override_text_style = Some(egui::TextStyle::Small);
                    ui.spacing_mut().slider_width = (w - 130.0).max(40.0);
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(state.shape.name()).strong().size(12.5));
                        let of = match (state.whole, notes) {
                            (true, n) => format!("every note of the clip ({n})"),
                            (false, 1) => "1 selected note".to_owned(),
                            (false, n) => format!("{n} selected notes"),
                        };
                        ui.label(egui::RichText::new(of).color(theme::text_dim()));
                    });
                    ui.add_space(2.0);
                    controls(ui, &mut state.shape);
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new("Play to hear it. One undo.")
                                .color(theme::text_dim()),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let done = ui.button("Done");
                            crate::a11y::button(&done, "Keep the reshaped notes");
                            if done.clicked() {
                                verdict = Some(true);
                            }
                            let cancel = ui.button("Cancel");
                            crate::a11y::button(&cancel, "Put the notes back");
                            if cancel.clicked() {
                                verdict = Some(false);
                            }
                        });
                    });
                });
            });
        verdict
    }
}

/// Whether one of them has notes the other has not.
fn fewer(a: &[Group], b: &[Group]) -> bool {
    a.iter().zip(b).any(|(a, b)| a.notes.len() != b.notes.len())
}

fn verdict_id() -> egui::Id {
    egui::Id::new("roll-shape-verdict")
}

fn open_id() -> egui::Id {
    egui::Id::new("roll-shape-open")
}

fn frame_id() -> egui::Id {
    egui::Id::new("roll-shape-frame")
}

/// Enter keeps what an open panel has done and Escape puts the notes back.
/// Called before the keymap reads the keys, which would otherwise close the
/// roll on Escape with the panel still in it. Whether a key was taken.
pub fn keys(ctx: &egui::Context) -> bool {
    // A panel is open if a roll said so on the last frame drawn.
    let frame = ctx.cumulative_pass_nr();
    let open = ctx.data_mut(|d| {
        let last = d.get_temp::<u64>(open_id());
        d.insert_temp(frame_id(), frame);
        last.is_some_and(|l| l + 1 >= frame)
    });
    if !open {
        return false;
    }
    let none = egui::Modifiers::NONE;
    let said = ctx.input_mut(|i| {
        if i.consume_key(none, egui::Key::Enter) {
            Some(true)
        } else if i.consume_key(none, egui::Key::Escape) {
            Some(false)
        } else {
            None
        }
    });
    if let Some(said) = said {
        ctx.data_mut(|d| d.insert_temp(verdict_id(), said));
    }
    said.is_some()
}

/// A slider in semitones, to a hundredth of one.
fn semitones(ui: &mut Ui, label: &str, v: &mut f32, range: std::ops::RangeInclusive<f32>) {
    let slider = egui::Slider::new(v, range).fixed_decimals(2).suffix(" st");
    let r = ui.add(slider.text(label));
    crate::a11y::slider(&r, label, f64::from(*v));
}

fn percent(ui: &mut Ui, label: &str, v: &mut f32, range: std::ops::RangeInclusive<f32>) {
    let mut pc = *v * 100.0;
    let (lo, hi) = (*range.start() * 100.0, *range.end() * 100.0);
    let r = ui.add(
        egui::Slider::new(&mut pc, lo..=hi)
            .fixed_decimals(0)
            .suffix("%")
            .text(label),
    );
    crate::a11y::slider(&r, label, pc as f64);
    *v = pc / 100.0;
}

fn ticks(ui: &mut Ui, label: &str, v: &mut i64, range: std::ops::RangeInclusive<i64>) {
    let r = ui.add(egui::Slider::new(v, range).suffix(" ticks").text(label));
    crate::a11y::slider(&r, label, *v as f64);
}

/// A velocity as the lane and every MIDI device counts it, 1 to 127.
fn midi(ui: &mut Ui, label: &str, v: &mut f32, range: std::ops::RangeInclusive<i32>) {
    let mut n = (*v * 127.0).round() as i32;
    let r = ui.add(egui::Slider::new(&mut n, range).text(label));
    crate::a11y::slider(&r, label, n as f64);
    *v = n as f32 / 127.0;
}

fn rate(ui: &mut Ui, label: &str, t: &mut MusicalTime) {
    ui.horizontal(|ui| {
        egui::ComboBox::from_id_salt(("roll-shape-rate", label))
            .selected_text(label_of(*t))
            .width(110.0)
            .show_ui(ui, |ui| {
                for r in rates() {
                    ui.selectable_value(t, r, label_of(r));
                }
            });
        ui.label(label);
    });
}

fn controls(ui: &mut Ui, shape: &mut Shape) {
    match shape {
        Shape::Quantize(q) => {
            rate(ui, "Grid", &mut q.grid);
            percent(ui, "Strength", &mut q.strength, 0.0..=1.0);
            percent(ui, "Swing", &mut q.swing, 0.0..=0.75);
            ui.checkbox(&mut q.ends, "The ends of notes too");
        }
        Shape::Humanize(h) => {
            ticks(ui, "Timing", &mut h.time.0, 0..=PPQN / 8);
            midi(ui, "Velocity", &mut h.velocity, 0..=40);
            if ui
                .button("Roll again")
                .on_hover_text("The same amounts, a different throw of the dice")
                .clicked()
            {
                h.seed = h.seed.wrapping_add(1);
            }
        }
        Shape::Lengths(l) => {
            ui.horizontal(|ui| {
                ui.radio_value(&mut l.legato, true, "Reach the next note");
                ui.radio_value(&mut l.legato, false, "Scale");
            });
            match l.legato {
                true => {
                    ticks(ui, "Gap", &mut l.gap, -(PPQN / 4)..=PPQN / 4);
                    let said = match l.gap {
                        0 => "Each note ends as the next begins".to_owned(),
                        g if g < 0 => format!("Each note runs {} ticks into the next", -g),
                        g => format!("{g} ticks of air before the next"),
                    };
                    ui.label(egui::RichText::new(said).color(theme::text_dim()));
                }
                false => percent(ui, "Length", &mut l.scale, 0.1..=2.0),
            }
        }
        Shape::Velocity(v) => {
            midi(ui, "First note", &mut v.from, 1..=127);
            midi(ui, "Last note", &mut v.to, 1..=127);
            let r = ui.add(egui::Slider::new(&mut v.curve, -1.0..=1.0).text("Bend"));
            crate::a11y::slider(&r, "Bend", v.curve as f64);
            percent(ui, "Amount", &mut v.mix, 0.0..=1.0);
            midi(ui, "Then add", &mut v.add, -64..=64);
            curve(ui, *v);
        }
        Shape::Strum(by) => {
            ticks(ui, "Between notes", by, -(PPQN / 4)..=PPQN / 4);
            let said = match *by {
                0 => "Struck together",
                b if b < 0 => "From the top note down",
                _ => "From the bottom note up",
            };
            ui.label(egui::RichText::new(said).color(theme::text_dim()));
        }
        Shape::Arpeggio(a) => {
            rate(ui, "Rate", &mut a.rate);
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("roll-shape-order")
                    .selected_text(a.order.name())
                    .width(110.0)
                    .show_ui(ui, |ui| {
                        for o in Order::ALL {
                            ui.selectable_value(&mut a.order, o, o.name());
                        }
                    });
                ui.label("Order");
            });
            let r = ui.add(egui::Slider::new(&mut a.octaves, 1..=4).text("Octaves"));
            crate::a11y::slider(&r, "Octaves", a.octaves as f64);
            percent(ui, "Note length", &mut a.gate, 0.1..=1.5);
            if a.order == Order::Random
                && ui
                    .button("Roll again")
                    .on_hover_text("Another order")
                    .clicked()
            {
                a.seed = a.seed.wrapping_add(1);
            }
        }
        Shape::Slides(s) => {
            ui.horizontal(|ui| {
                ui.radio_value(&mut s.way, Way::Into, "Into the next")
                    .on_hover_text("Each note ends by sliding to where the next one is");
                ui.radio_value(&mut s.way, Way::From, "From the one before")
                    .on_hover_text("Each note is struck where the one before it was, and slides home");
            });
            rate(ui, "Time", &mut s.time);
            ui.checkbox(&mut s.smooth, "Leave and arrive gently");
            ui.checkbox(&mut s.one, "Struck once, as one long note")
                .on_hover_text(
                    "The notes of a line become one note that bends to where each of them was: \
                     the slide of a synth that is not struck again",
                );
            dim(ui, "Chords slide voice by voice; a rest longer than a beat has none");
        }
        Shape::Ends(e) => {
            semitones(ui, "Come from", &mut e.scoop, -12.0..=12.0);
            ui.add_enabled_ui(e.scoop != 0.0, |ui| rate(ui, "Coming in", &mut e.rise));
            semitones(ui, "Leave to", &mut e.fall, -12.0..=12.0);
            ui.add_enabled_ui(e.fall != 0.0, |ui| rate(ui, "Going away", &mut e.drop));
            let r = ui.add(egui::Slider::new(&mut e.curve, -1.0..=1.0).text("Curve"));
            crate::a11y::slider(&r, "Curve", f64::from(e.curve));
        }
        Shape::Vibrato(v) => {
            ui.horizontal(|ui| {
                let was = v.which;
                ui.radio_value(&mut v.which, Expr::Pitch, "Of pitch");
                ui.radio_value(&mut v.which, Expr::Modulation, "Of modulation");
                ui.radio_value(&mut v.which, Expr::Pressure, "Of pressure");
                if v.which != was {
                    v.depth = match v.which {
                        Expr::Pitch => 0.3,
                        Expr::Modulation | Expr::Pressure => 0.5,
                    };
                }
            });
            match v.which {
                Expr::Pitch => semitones(ui, "Depth", &mut v.depth, 0.0..=2.0),
                Expr::Modulation | Expr::Pressure => percent(ui, "Depth", &mut v.depth, 0.0..=1.0),
            }
            rate(ui, "One wave", &mut v.rate);
            percent(ui, "Begins", &mut v.after, 0.0..=0.9);
            percent(ui, "Comes in over", &mut v.grow, 0.0..=1.0);
        }
        Shape::Groove(how) => {
            picture(ui, &how.groove);
            percent(ui, "Timing", &mut how.time, 0.0..=1.0);
            percent(ui, "Loudness", &mut how.loud, 0.0..=1.0);
        }
        Shape::Swell(s) => {
            percent(ui, "From", &mut s.from, 0.0..=1.0);
            percent(ui, "To", &mut s.to, 0.0..=1.0);
            let r = ui.add(egui::Slider::new(&mut s.curve, -1.0..=1.0).text("Curve"));
            crate::a11y::slider(&r, "Curve", f64::from(s.curve));
            ui.horizontal(|ui| {
                ui.radio_value(&mut s.each, true, "Over each note");
                ui.radio_value(&mut s.each, false, "Over all of them");
            });
        }
    }
}

/// A bar of the groove: a line at every place of its grid, and what was played there as
/// high as it was loud, beside its line by as much as it was off it. A place nothing was
/// played at is only hinted at.
fn picture(ui: &mut Ui, g: &Groove) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), egui::Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 2.0, theme::void());
    let places = usize::from(g.places.max(1));
    let wide = (rect.width() - 6.0) / places as f32;
    let beat = (PPQN / g.step.0.max(1)).max(1) as usize;
    for k in 0..places {
        let x = rect.min.x + 3.0 + (k as f32 + 0.5) * wide;
        let line = match k % beat {
            0 => theme::text_dim().gamma_multiply(0.7),
            _ => theme::text_dim().gamma_multiply(0.3),
        };
        p.vline(x, rect.y_range(), Stroke::new(1.0, line));
        let off = x + f32::from(g.late[k]) / g.step.0 as f32 * wide;
        let high = (f32::from(g.loud[k]) / 200.0).clamp(0.05, 1.0) * (rect.height() - 6.0);
        let bar = Rect::from_min_max(
            pos2(off - 2.0, rect.max.y - 3.0 - high),
            pos2(off + 2.0, rect.max.y - 3.0),
        );
        let seen = if g.heard >> k & 1 == 1 { 1.0 } else { 0.25 };
        p.rect_filled(bar, 1.0, theme::velocity().gamma_multiply(seen));
    }
}

fn dim(ui: &mut Ui, said: &str) {
    ui.label(egui::RichText::new(said).color(theme::text_dim()));
}

/// The line the velocities are drawn toward, as a small picture: what
/// "bend" means is easier seen than said.
fn curve(ui: &mut Ui, v: Velocity) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), egui::Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 2.0, theme::void());
    let steps = 32;
    let line: Vec<egui::Pos2> = (0..=steps)
        .map(|i| {
            let x = i as f32 / steps as f32;
            let bent = x.powf(4f32.powf(v.curve.clamp(-1.0, 1.0)));
            let y = (v.from + (v.to - v.from) * bent).clamp(0.0, 1.0);
            pos2(
                rect.min.x + 3.0 + x * (rect.width() - 6.0),
                rect.max.y - 3.0 - y * (rect.height() - 6.0),
            )
        })
        .collect();
    p.add(egui::Shape::line(line, Stroke::new(1.5, theme::velocity())));
}
