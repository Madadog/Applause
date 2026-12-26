//! **The face of the glitch effect.**
//!
//! At the top is what it did: the last bars cut into slices, each in the colour
//! of what was done to it ([`picture`]). Under that is the chopping itself, a
//! line from a bar to a 128th to drag along. Then what is to be done, by lot
//! ([`chance`]) or drawn a step at a time ([`steps`]); and at the bottom what
//! moves what ([`leads`]).
//!
//! One box of controls is about whatever was picked last, a treatment or
//! something that moves others, so that a window for all of it fits a screen.

mod chance;
mod leads;
mod picture;
mod steps;

use applause_session::effects::glitch::moves::{Dest, Source};
use applause_session::effects::glitch::params::{param as p, CHOPS};
use applause_session::effects::glitch::treat::Kind;
use applause_session::effects::glitch::{chop_name, told};
use egui::{pos2, vec2, Align, Align2, FontId, Layout, Rect, RichText, Sense, Stroke, Ui};

use self::leads::Leads;
use super::controls::{small, NAME};
use super::desk::{Desk, Unit};
use super::plot;
use super::signal::{Heard, Live};
use super::{Head, GAP};
use crate::clicks::Twice as _;
use crate::{a11y, intent, theme};

pub const WIDTH: f32 = 876.0;
/// The chopping, the steps or the weights, and what the lane takes of those.
const CHOP: f32 = 34.0;
const DRAWN: f32 = 126.0;
const LANE: f32 = 40.0;

/// What it has of its own in the row over the picture.
pub const HEAD: Option<Head> = Some(head);

/// What the one box of controls is about.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pick {
    Kind(Kind),
    Source(Source),
}

pub struct State {
    pub picked: Pick,
    /// What the steps are drawn with.
    pub brush: Kind,
    /// The slot whose tag the pointer is on.
    lit: Option<u32>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            picked: Pick::Kind(Kind::Repeat),
            brush: Kind::Repeat,
            lit: None,
        }
    }
}

fn head(desk: &mut Desk<'_, '_>, ui: &mut Ui, _: &mut super::State) {
    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.add_space(2.0);
        let dim = |text: &str| RichText::new(text).size(NAME).color(theme::text_dim());
        ui.label(dim("What is done is"));
        desk.pills(ui, p::MODE, &["left to chance", "drawn"]);
    });
}

pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    live: &mut Live,
    state: &mut super::State,
    _heard: &Heard,
) {
    let state = &mut state.glitch;
    ui.spacing_mut().item_spacing.y = 0.0;
    if let Some(kind) = picture::show(desk, ui, live) {
        state.picked = Pick::Kind(kind);
    }
    let now = live.told.last().filter(|r| r.len() == told::WIDTH);
    let leads = Leads::read(desk, now, state.lit);
    ui.add_space(GAP);
    chopping(desk, ui, now, &leads);
    ui.add_space(GAP);

    let drawn = desk.is_on(p::MODE);
    let (mut rect, _) = room(ui, DRAWN);
    if drawn {
        let left = Rect::from_min_size(rect.min, vec2(70.0, rect.height()));
        steps::lengths(desk, ui, left);
        rect.min.x += 78.0;
    }
    if state.picked == Pick::Source(Source::Lane) || leads.used(Source::Lane) {
        let lane = Rect::from_min_max(pos2(rect.min.x, rect.max.y - LANE), rect.max);
        steps::lane(desk, ui, lane, now);
        rect.max.y = lane.min.y - 4.0;
    }
    match drawn {
        true => steps::show(desk, ui, rect, now, &mut state.picked, &mut state.brush),
        false => chance::show(desk, ui, rect, &mut state.picked, &leads),
    }
    ui.add_space(GAP);

    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        cutting(desk, ui, &leads);
        sound(desk, ui, &leads);
    });
    ui.add_space(GAP);
    ui.horizontal_top(|ui| {
        // Twelve knobs and a choice, which only just go in.
        ui.spacing_mut().item_spacing.x = GAP - 2.0;
        about(desk, ui, state.picked, &leads);
        lots(desk, ui, drawn, &leads);
        edges(desk, ui, &leads);
    });
    ui.add_space(GAP);
    let (rect, _) = room(ui, leads::HEIGHT);
    state.lit = leads::strip(desk, ui, rect, &mut state.picked, &leads);
}

fn room(ui: &mut Ui, tall: f32) -> (Rect, egui::Response) {
    ui.allocate_exact_size(vec2(ui.available_width(), tall), Sense::hover())
}

/// The line from a bar to a 128th, which is the one thing most often turned;
/// and what a performance turns besides.
fn chopping(desk: &mut Desk<'_, '_>, ui: &mut Ui, now: Option<&[f32]>, leads: &Leads) {
    let (whole, _) = room(ui, CHOP);
    let mut line = whole;
    line.max.x -= 160.0;
    ribbon(desk, ui, line, now, leads);
    let beside = Rect::from_min_max(pos2(line.max.x + GAP, whole.min.y + 7.0), whole.max);
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(beside));
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let keep = "Go round in this slice for as long as it is on";
        desk.switch(ui, p::HOLD, "Hold").on_hover_text(keep);
        let turned = "Every slice backwards, whatever else is done to it";
        desk.switch(ui, p::REVERSE_ALL, "Reverse all")
            .on_hover_text(turned);
    });
}

fn ribbon(desk: &mut Desk<'_, '_>, ui: &Ui, rect: Rect, now: Option<&[f32]>, leads: &Leads) {
    let id = desk.id(p::CHOP);
    let resp = ui.interact(rect, id, Sense::click_and_drag());
    let info = desk.info(p::CHOP);
    let feel = desk.value(p::FEEL) as usize;
    let mut value = desk.value(p::CHOP);
    a11y::slider(&resp, &info.name, value.into());
    let inner = rect.shrink2(vec2(26.0, 0.0));
    let x = |v: f32| inner.min.x + inner.width() * v / CHOPS;
    // All the feels together have three lengths to a step, and else there is
    // one; between them it is the nearest.
    let each = if feel == 3 { 3.0 } else { 1.0 };
    if resp.twice() {
        desk.reset(ui, p::CHOP);
    } else if let Some(at) = resp
        .interact_pointer_pos()
        .filter(|_| resp.dragged() || resp.clicked())
    {
        let to = ((at.x - inner.min.x) / inner.width() * CHOPS).clamp(0.0, CHOPS);
        value = (to * each).round() / each;
        match resp.clicked() {
            true => desk.set(&[(p::CHOP, value)]),
            false => desk.drag(ui, &resp, id, &[(p::CHOP, value)]),
        }
    }
    if resp.drag_stopped() {
        intent::end_drag(ui, id);
    }
    if resp.hovered() {
        let (notches, _) = super::controls::wheel(ui);
        if notches != 0.0 {
            value = (value + notches / each).clamp(0.0, CHOPS);
            desk.nudge(ui, id, &[(p::CHOP, value)]);
        }
    }
    desk.menu(&resp, p::CHOP, Unit::Plain);

    let q = ui.painter_at(rect);
    plot::sink(&q, rect);
    let y = rect.min.y + 11.0;
    let rule = Stroke::new(1.0, theme::grid_bar());
    q.line_segment([pos2(x(0.0), y), pos2(x(CHOPS), y)], rule);
    for k in 0..=(CHOPS * each) as usize {
        let v = k as f32 / each;
        let named = k % each as usize == 0;
        let tall = if named { 4.0 } else { 2.0 };
        q.vline(x(v), y - tall..=y + tall, rule);
        if named || (v - value).abs() < 0.01 {
            let on = (v - value).abs() < 0.5 / each;
            let ink = if on { theme::text() } else { theme::text_dim() };
            let at = pos2(x(v), rect.max.y - 2.0);
            small(&q, at, Align2::CENTER_BOTTOM, &chop_name(v, feel), ink);
        }
    }
    let shut = |v: f32| x(v.clamp(0.0, CHOPS));
    for (k, l) in leads.on(Dest::Chop).enumerate() {
        let near = if l.from.both_ways() {
            value - l.by
        } else {
            value
        };
        let (a, b) = (shut(near), shut(value + l.by));
        let y = rect.min.y + 3.0 + 2.5 * k as f32;
        let line = Stroke::new(1.8, leads::colour(l.from));
        q.line_segment([pos2(a, y), pos2(b, y)], line);
    }
    let lit = resp.hovered() || resp.dragged();
    let fill = match lit {
        true => desk.accent,
        false => super::well().lerp_to_gamma(desk.accent, 0.5),
    };
    let ring = Stroke::new(1.5, if lit { theme::text() } else { desk.accent });
    q.circle(pos2(shut(value), y), 6.0, fill, ring);
    // Where everything together has it, if that is somewhere else.
    if let Some(r) = now.filter(|r| (r[told::CHOP] - value).abs() > 0.05) {
        q.circle_filled(pos2(shut(r[told::CHOP]), y), 2.5, theme::text());
    }
    plot::rim(&q, rect);
    leads::catch(desk, ui, &resp, None, Dest::Chop, leads);
    let mut text = String::from("How long a slice is: drag along, from a bar to a 128th");
    if desk.is_on(p::MODE) {
        text += ".\nA step that is longer is cut into slices of this";
    }
    resp.on_hover_text(text);
}

/// Two choices, one over the other.
fn pair(desk: &mut Desk<'_, '_>, ui: &mut Ui, width: f32, both: [(u32, &str, bool); 2]) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 3.0;
        for (param, name, dim) in both {
            desk.dim = dim;
            desk.choice(ui, param, name, width);
        }
        desk.dim = false;
    });
}

/// Where the slices are.
fn cutting(desk: &mut Desk<'_, '_>, ui: &mut Ui, leads: &Leads) {
    let (begins, alone) = (desk.value(p::BEGINS), desk.is_on(p::CLOCK));
    desk.section(ui, "Slices", |desk, ui| {
        let feel = (p::FEEL, "feel", false);
        pair(
            desk,
            ui,
            78.0,
            [feel, (p::ALIGN, "starts over every", false)],
        );
        desk.knob(ui, p::SWING, "swing", Unit::Percent);
        let of = (p::SWING_OF, "swing of", desk.value(p::SWING) == 0.0);
        pair(desk, ui, 74.0, [of, (p::BEGINS, "begins on", false)]);
        desk.dim = begins < 0.5;
        desk.knob(ui, p::HIT, "a hit is over", Unit::Span);
        desk.dim = false;
        leads::knob(
            desk,
            ui,
            p::START,
            "start",
            Unit::Percent,
            Dest::Start,
            leads,
        )
        .on_hover_text("How far into the slice the sound is taken from");
        ui.vertical(|ui| {
            desk.choice(ui, p::CLOCK, "keeps time with", 78.0);
        });
        desk.dim = !alone;
        desk.knob(ui, p::TEMPO, "tempo", Unit::Plain);
        desk.dim = false;
    });
}

/// What every slice goes through, and how all of it comes out.
fn sound(desk: &mut Desk<'_, '_>, ui: &mut Ui, leads: &Leads) {
    desk.section(ui, "Every slice", |desk, ui| {
        leads::knob(desk, ui, p::PITCH, "pitch", Unit::Tune, Dest::Pitch, leads);
        leads::knob(desk, ui, p::TONE, "tone", Unit::Percent, Dest::Tone, leads)
            .on_hover_text("Darker to the left, thinner to the right");
        leads::knob(desk, ui, p::PAN, "pan", Unit::Percent, Dest::Pan, leads);
    });
    desk.section(ui, "Output", |desk, ui| {
        ui.set_min_width(ui.available_width());
        leads::knob(desk, ui, p::MIX, "mix", Unit::Percent, Dest::Mix, leads);
        desk.knob(ui, p::OUTPUT, "output", Unit::Db);
    });
}

/// How chance falls.
fn lots(desk: &mut Desk<'_, '_>, ui: &mut Ui, drawn: bool, leads: &Leads) {
    desk.section(ui, "Chance", |desk, ui| {
        match drawn {
            true => desk
                .knob(ui, p::KEPT, "steps kept", Unit::Percent)
                .on_hover_text("How many of the steps are done, and the rest let by"),
            false => leads::knob(
                desk,
                ui,
                p::AMOUNT,
                "amount",
                Unit::Percent,
                Dest::Amount,
                leads,
            )
            .on_hover_text("How much of whatever it is"),
        };
        desk.knob(ui, p::VARY, "vary", Unit::Percent)
            .on_hover_text("How far from that amount each slice may be");
        desk.knob(ui, p::SEED, "seed", Unit::Plain)
            .on_hover_text("The same seed falls the same way every time");
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            desk.choice(ui, p::AGAIN, "comes round", 58.0);
            let id = desk.id_of("another");
            let resp = desk.lamp(ui, id, "Another", false);
            a11y::button(&resp, "Another seed");
            if resp.clicked() {
                let next = (desk.value(p::SEED) * 7.0 + 131.0) % 1000.0;
                desk.set(&[(p::SEED, next.round())]);
            }
            resp.on_hover_text("Throw again");
        });
    });
}

/// How a slice begins and ends.
fn edges(desk: &mut Desk<'_, '_>, ui: &mut Ui, leads: &Leads) {
    desk.section(ui, "How a slice begins and ends", |desk, ui| {
        ui.set_min_width(ui.available_width());
        desk.knob(ui, p::SMOOTH, "smooth", Unit::Ms)
            .on_hover_text("How long one slice takes to give way to the next: none, and it clicks");
        desk.knob(ui, p::FADE_IN, "fade in", Unit::Percent);
        desk.knob(ui, p::FADE_OUT, "fade out", Unit::Percent);
        desk.dim = desk.value(p::FADE_IN) + desk.value(p::FADE_OUT) == 0.0;
        desk.knob(ui, p::CURVE, "curve", Unit::Percent);
        desk.dim = false;
        leads::knob(
            desk,
            ui,
            p::LENGTH,
            "length",
            Unit::Percent,
            Dest::Length,
            leads,
        )
        .on_hover_text("How much of each slice is heard before it is silent");
    });
}

/// The controls of whatever was picked last.
fn about(desk: &mut Desk<'_, '_>, ui: &mut Ui, picked: Pick, leads: &Leads) {
    const WIDE: f32 = 244.0;
    let title = match picked {
        Pick::Kind(kind) => kind.name(),
        Pick::Source(Source::Lfo) => "LFO",
        Pick::Source(Source::Lane) => "The lane",
        Pick::Source(Source::Follower) => "The follower",
        Pick::Source(_) => "Chance",
    };
    desk.section(ui, title, |desk, ui| {
        let from = ui.cursor().min.x;
        match picked {
            Pick::Kind(kind) => treatment(desk, ui, kind, leads),
            Pick::Source(source) => mover(desk, ui, source),
        }
        let left = WIDE - (ui.cursor().min.x - from);
        if left > 60.0 {
            let text = match picked {
                Pick::Kind(Kind::Nothing) => "Let by as it is.".into(),
                Pick::Kind(kind) => format!("Its amount is {}.", kind.amount()),
                Pick::Source(Source::Lane) => "Drawn above, and in time with the song.".into(),
                Pick::Source(Source::Chance) => {
                    "Somewhere else for every slice, by the same seed.".into()
                }
                Pick::Source(_) => String::new(),
            };
            words(ui, left, &text);
        }
        let short = from + WIDE - ui.min_rect().max.x;
        if short > 0.0 {
            ui.add_space(short - ui.spacing().item_spacing.x);
        }
    });
}

/// A few words beside the knobs.
fn words(ui: &mut Ui, wide: f32, text: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(wide - 8.0, 66.0), Sense::hover());
    let q = ui.painter();
    let font = FontId::proportional(NAME + 0.5);
    let galley = q.layout(text.into(), font, theme::text_dim(), rect.width() - 6.0);
    q.galley(rect.min + vec2(6.0, 4.0), galley, theme::text_dim());
}

fn treatment(desk: &mut Desk<'_, '_>, ui: &mut Ui, kind: Kind, leads: &Leads) {
    match kind {
        Kind::Repeat => {
            leads::knob(
                desk,
                ui,
                p::REPEATS,
                "at most",
                Unit::Plain,
                Dest::Repeats,
                leads,
            );
            desk.knob(ui, p::PACE, "pace", Unit::Percent)
                .on_hover_text("Each shorter than the one before, or longer");
            desk.knob(ui, p::REPEAT_PITCH, "pitch each", Unit::Tune);
            desk.knob(ui, p::REPEAT_FADE, "fade each", Unit::Span);
        }
        Kind::TapeStop | Kind::TapeStart => {
            desk.knob(ui, p::TAPE_CURVE, "curve", Unit::Percent);
        }
        Kind::SpinBack => {
            desk.knob(ui, p::SPIN, "speed", Unit::Times);
            desk.knob(ui, p::TAPE_CURVE, "curve", Unit::Percent);
        }
        Kind::Pitch => {
            desk.knob(ui, p::INTERVAL, "range", Unit::Tune);
            desk.choice(ui, p::INTERVALS, "lands on", 96.0);
        }
        Kind::Shuffle => {
            desk.knob(ui, p::REACH, "slices back", Unit::Plain);
        }
        Kind::Gate => {
            desk.knob(ui, p::GATES, "at most", Unit::Plain);
            desk.knob(ui, p::DUTY, "open", Unit::Percent);
        }
        Kind::Crush => {
            desk.knob(ui, p::BITS, "bits", Unit::Plain);
            desk.knob(ui, p::RATE, "sample rate", Unit::Hz);
        }
        Kind::Filter => {
            desk.choice(ui, p::FILTER, "filter", 66.0);
            leads::knob(
                desk,
                ui,
                p::FILTER_FREQ,
                "open at",
                Unit::Hz,
                Dest::Filter,
                leads,
            );
            desk.knob(ui, p::SWEEP, "sweep", Unit::Octaves);
            desk.knob(ui, p::RESONANCE, "resonance", Unit::Percent);
        }
        Kind::Comb => {
            desk.knob(ui, p::COMB_TIME, "time", Unit::Ms);
            desk.knob(ui, p::COMB_FEEDBACK, "feedback", Unit::Percent);
        }
        Kind::Pan => {
            desk.knob(ui, p::PAN_WIDTH, "how far", Unit::Percent);
        }
        Kind::Nothing | Kind::Reverse | Kind::HalfSpeed | Kind::DoubleSpeed | Kind::Silence => {}
    }
}

fn mover(desk: &mut Desk<'_, '_>, ui: &mut Ui, source: Source) {
    match source {
        Source::Lfo => {
            desk.choice(ui, p::LFO_SHAPE, "shape", 84.0);
            ui.vertical(|ui| {
                ui.add_space(14.0);
                desk.switch(ui, p::LFO_SYNC, "Sync")
                    .on_hover_text("Keep time with the song");
            });
            match desk.is_on(p::LFO_SYNC) {
                true => desk.choice(ui, p::LFO_ROUND, "once round in", 78.0),
                false => {
                    desk.knob(ui, p::LFO_RATE, "rate", Unit::Hz);
                }
            }
        }
        Source::Lane => {
            desk.knob(ui, p::LANE_STEPS, "steps", Unit::Plain);
            desk.choice(ui, p::LANE_STEP, "each", 62.0);
            desk.knob(ui, p::LANE_GLIDE, "glide", Unit::Percent);
        }
        Source::Follower => {
            desk.choice(ui, p::FOLLOWS, "follows", 66.0);
            desk.knob(ui, p::FULL, "full at", Unit::Span);
            desk.knob(ui, p::RISE, "rise", Unit::Ms);
            desk.knob(ui, p::FALL, "fall", Unit::Ms);
        }
        Source::Off | Source::Chance => {}
    }
}
