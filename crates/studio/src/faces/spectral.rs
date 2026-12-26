//! **The spectral synth's window**: the partials themselves, as bars that can
//! be drawn on; the morph between the layers, as a pad; and what comes out,
//! with both filters' curves over it.
//!
//! | page | |
//! |---|---|
//! | Sound | the bars ([`bars`]) and the pad ([`pad`]), what comes out ([`heard`]), and the knobs most worth turning |
//! | Partials | everything that is done to each partial, and both filters in full |
//! | Noise | the breath, the air and the chiff |
//! | Moves | the envelopes, the LFOs, the vibrato and the matrix |
//! | Play | voices, glide, the bend, the tuning and the quality |
//!
//! The bars show one layer: what its formula, table, drawing or sound is
//! before anything is done to it, and, lit over it while a note sounds, what
//! the newest note's partials are after everything. Drawing on a layer that
//! is not drawn makes it so, starting from what it was, and a whole stroke is
//! one thing to undo.
//!
//! What is drawn is the synth's state in the document, as for the chip synth
//! ([`super::retro`]).

use applause_model::document::Command;
use applause_model::plugin::{Patch, PluginCommand};
use applause_session::spectral::draw::{Drawing, FLOOR_DB};
use applause_session::spectral::filters::{self, Filter, Ready, Type, DRAWN_DB, POINTS};
use applause_session::spectral::params::{param as p, Values};
use applause_session::spectral::presets::{FAMILIES, PRESETS};
use applause_session::spectral::quality::{Quality, Setup};
use applause_session::spectral::sources::{self, Kind, SHAPES};
use applause_session::spectral::synth::watch as told;
use applause_session::spectral::voice::SHOWN;
use egui::{pos2, vec2, Align, Align2, FontId, Layout, Mesh, Rect, RichText, Sense, Stroke, Ui};

use super::controls::NAME;
use super::desk::{Desk, Unit};
use super::plot::{self, Levels, Pitches};
use super::signal::{Heard, Live};
use super::spectra;
use crate::intent::{self, Intent, Preset};
use crate::theme;

/// How wide it all is.
pub const WIDTH: f32 = 836.0;
const GAP: f32 = 6.0;
const INNER: f32 = WIDTH - 16.0;
/// The bars' picture, and the pad beside it.
const BARS: f32 = 190.0;
const PAD: f32 = 150.0;
/// What comes out.
const HEARD: f32 = 118.0;
/// How far down the bars go, in dB.
const DEEP: f32 = -60.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Page {
    #[default]
    Sound,
    Partials,
    Noise,
    Moves,
    Play,
}

const PAGES: [(Page, &str); 5] = [
    (Page::Sound, "Sound"),
    (Page::Partials, "Partials"),
    (Page::Noise, "Noise"),
    (Page::Moves, "Moves"),
    (Page::Play, "Play"),
];

const LAYER_NAMES: [&str; 4] = ["A", "B", "C", "D"];

/// What the window remembers while the project is open.
#[derive(Default)]
pub struct State {
    pub page: Page,
    /// The layer the bars show.
    pub layer: usize,
    top: spectra::Top,
    /// Where the last frame of a stroke was: a bar and a level.
    last: Option<(usize, f32)>,
}

/// All of it as it stands.
fn values(desk: &Desk<'_, '_>) -> Values {
    let mut v = Values::default();
    for info in desk.ins.params {
        v.set(info.id, desk.value(info.id));
    }
    v
}

fn drawing_of(desk: &Desk<'_, '_>) -> Drawing {
    let kept = desk.instance.state.as_deref().and_then(Drawing::from_bytes);
    kept.unwrap_or_default()
}

/// The preset it is, if it is one.
fn preset_of(v: &Values) -> Option<usize> {
    PRESETS
        .iter()
        .position(|preset| Values::of(&preset.sets) == *v)
}

/// The row over the pages: from the right, the pages, and from the left which
/// sound it is, the one before and the one after.
pub fn head(desk: &mut Desk<'_, '_>, ui: &mut Ui, state: &mut super::State) {
    let state = &mut state.spectral;
    ui.spacing_mut().item_spacing.x = 4.0;
    ui.add_space(6.0);
    for (page, name) in PAGES.iter().rev() {
        let on = state.page == *page;
        let id = desk.id_of(("page", name));
        if desk
            .press(ui, id, name, &format!("{name} page"), on)
            .clicked()
        {
            state.page = *page;
        }
    }
    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
        let now = preset_of(&values(desk));
        let count = PRESETS.len();
        let mut to = None;
        let last = desk.id_of("last");
        if desk.press(ui, last, "<", "Last sound", false).clicked() {
            to = Some(now.map_or(count - 1, |n| (n + count - 1) % count));
        }
        let said = now.map_or("Its own", |n| PRESETS[n].name);
        let list = egui::ComboBox::from_id_salt(desk.id_of("sound"))
            .selected_text(RichText::new(said).size(NAME + 0.5))
            .width(190.0)
            .height(520.0)
            .show_ui(ui, |ui| {
                let all: Vec<_> = PRESETS.iter().map(|p| (p.family, p.name)).collect();
                to = super::families::pick(ui, 25, &FAMILIES, &all, now).or(to);
            });
        super::retro::named(&list.response, "Which sound", said);
        let next = desk.id_of("next");
        if desk.press(ui, next, ">", "Next sound", false).clicked() {
            to = Some(now.map_or(0, |n| (n + 1) % count));
        }
        if let Some(n) = to {
            let name = PRESETS[n].name.into();
            desk.out
                .push(Intent::Preset(Preset::Load(desk.instance.id, name)));
        }
    });
}

/// The page that is turned to.
pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    live: &mut Live,
    state: &mut super::State,
    heard: &Heard,
) {
    let state = &mut state.spectral;
    let v = values(desk);
    desk.many = true;
    spectra::listen(live, heard, 0.12);
    live.settles = 8;
    state.top.follow(live);
    let width = told::LEVELS + SHOWN;
    let now: Option<Vec<f32>> = live
        .told
        .last()
        .filter(|r| r.len() == width && r[told::SOUNDING] > 0.0)
        .map(<[f32]>::to_vec);
    let now = now.as_deref();
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = vec2(GAP, GAP);
        ui.set_width(INNER);
        match state.page {
            Page::Sound => {
                ui.horizontal_top(|ui| {
                    bars(desk, ui, &v, state, now);
                    pad(desk, ui, &v, now);
                });
                self::heard(desk, ui, &v, state, live, now);
                sound(desk, ui, &v, state);
            }
            Page::Partials => partials(desk, ui),
            Page::Noise => {
                self::heard(desk, ui, &v, state, live, now);
                noise(desk, ui);
            }
            Page::Moves => moves(desk, ui),
            Page::Play => play(desk, ui),
        }
    });
}

/// A layer's first `n` partials as they are made, before anything is done to
/// them, in dB.
fn layer_levels(v: &Values, drawing: &Drawing, layer: usize, n: usize) -> Vec<f32> {
    let kind = Kind::at(v.pick(p::layer(layer, p::KIND)));
    let mut amp = vec![0.0f32; n];
    let mut ratio: Vec<f32> = (1..=n).map(|k| k as f32).collect();
    match kind {
        Kind::Formula => {
            let which = v.pick(p::layer(layer, p::FORMULA));
            sources::formula(
                which,
                v.get(p::layer(layer, p::SHAPE)),
                &mut amp,
                &mut ratio,
            );
        }
        Kind::Table => {
            let which = v.pick(p::layer(layer, p::TABLE));
            sources::table(which, v.get(p::layer(layer, p::POSITION)), &mut amp);
        }
        Kind::Drawn => {
            let drawn = &drawing.spectra[layer];
            return (0..n)
                .map(|k| drawn.get(k).copied().unwrap_or(FLOOR_DB - 1.0))
                .collect();
        }
        Kind::Sound => {
            if let Some(s) = &drawing.sound {
                let moments = s.moments().max(1);
                let at = (v.get(p::layer(layer, p::POSITION)) * (moments - 1) as f32) as usize;
                return (0..n)
                    .map(|k| match k < s.partials {
                        true => s.levels[at * s.partials + k],
                        false => FLOOR_DB - 1.0,
                    })
                    .collect();
            }
        }
    }
    amp.iter().map(|a| 20.0 * a.max(1e-6).log10()).collect()
}

/// The partials of one layer, as bars to draw on, and the newest note's lit
/// over them.
fn bars(desk: &mut Desk<'_, '_>, ui: &mut Ui, v: &Values, state: &mut State, now: Option<&[f32]>) {
    let wide = INNER - PAD - 2.0 * GAP - 8.0;
    let (whole, resp) = ui.allocate_exact_size(vec2(wide, BARS), Sense::click_and_drag());
    crate::a11y::button(&resp, "The partials");
    let well = ui.painter_at(whole);
    plot::sink(&well, whole);
    let rect = Rect::from_min_max(whole.min + vec2(4.0, 16.0), whole.max - vec2(4.0, 14.0));
    let up = Levels {
        rect,
        top: 0.0,
        bottom: DEEP,
    };
    let p = ui.painter_at(whole);
    up.grid(&p, 12.0);
    let drawing = drawing_of(desk);
    let layer = state.layer;
    let set = layer_levels(v, &drawing, layer, SHOWN);
    let each = rect.width() / SHOWN as f32;
    let mut mesh = Mesh::default();
    let floor = rect.max.y;
    let colour = theme::text_dim().gamma_multiply(0.55);
    for (k, &db) in set.iter().enumerate() {
        if db <= DEEP {
            continue;
        }
        let x = rect.min.x + k as f32 * each;
        let bar = Rect::from_min_max(pos2(x + 1.0, up.y(db)), pos2(x + each - 1.0, floor));
        mesh.add_colored_rect(bar, colour);
    }
    if let Some(r) = now {
        let lit = desk.accent.gamma_multiply(0.85);
        for k in 0..SHOWN {
            let a = r[told::LEVELS + k];
            let db = 20.0 * a.max(1e-6).log10();
            if db <= DEEP {
                continue;
            }
            let x = rect.min.x + k as f32 * each + 0.3 * each;
            let bar = Rect::from_min_max(pos2(x, up.y(db)), pos2(x + 0.4 * each, floor));
            mesh.add_colored_rect(bar, lit);
        }
    }
    p.add(mesh);
    let kind = Kind::at(v.pick(p::layer(layer, p::KIND)));
    let what = match kind {
        Kind::Formula => sources::FORMULAS[v.pick(p::layer(layer, p::FORMULA))].to_string(),
        Kind::Table => format!(
            "{} table",
            sources::TABLES[v.pick(p::layer(layer, p::TABLE))]
        ),
        Kind::Drawn => "drawn".into(),
        Kind::Sound => match &drawing.sound {
            Some(_) => "a sound taken apart".into(),
            None => "a sound: none yet".into(),
        },
    };
    let font = FontId::proportional(NAME);
    let said = format!(
        "layer {}: {what}. Draw on it with the mouse",
        LAYER_NAMES[layer]
    );
    p.text(
        whole.min + vec2(6.0, 3.0),
        Align2::LEFT_TOP,
        said,
        font.clone(),
        theme::text_dim(),
    );
    p.text(
        pos2(whole.max.x - 6.0, whole.min.y + 3.0),
        Align2::RIGHT_TOP,
        format!("partials 1 to {SHOWN}"),
        font,
        theme::text_dim(),
    );
    plot::rim(&well, whole);
    // A stroke: every bar it went over, at the height it went over it.
    if resp.dragged() {
        if let Some(at) = resp.interact_pointer_pos() {
            let level = |y: f32| match up.db(y) {
                db if db <= DEEP + 1.0 => FLOOR_DB - 1.0,
                db => db.min(0.0),
            };
            let db = level(at.y);
            let bar_of =
                |x: f32| (((x - rect.min.x) / each) as isize).clamp(0, SHOWN as isize - 1) as usize;
            let k = bar_of(at.x);
            // The first frame of a stroke goes back to where it was pressed.
            let pressed = ui.input(|i| i.pointer.press_origin());
            let from = pressed.map(|o| (bar_of(o.x), level(o.y)));
            let (k0, db0) = state.last.or(from).unwrap_or((k, db));
            let mut drawing = drawing;
            let spectrum = &mut drawing.spectra[layer];
            if kind != Kind::Drawn {
                let most = (v.get(p::PARTIALS) as usize).clamp(SHOWN, 512);
                *spectrum = layer_levels(v, &drawing_of(desk), layer, most);
            }
            if spectrum.len() <= k.max(k0) {
                spectrum.resize(k.max(k0) + 1, FLOOR_DB - 1.0);
            }
            let (from, to) = (k0.min(k), k0.max(k));
            for (j, bar) in spectrum.iter_mut().enumerate().take(to + 1).skip(from) {
                let t = match k == k0 {
                    true => 1.0,
                    false => (j as f32 - k0 as f32) / (k as f32 - k0 as f32),
                };
                *bar = db0 + (db - db0) * t;
            }
            state.last = Some((k, db));
            let mut params = desk.instance.params.clone();
            let kind_id = p::layer(layer, p::KIND);
            params.retain(|(id, _)| *id != kind_id);
            params.push((kind_id, 2.0));
            let patch = patch(desk, params, &drawing);
            desk.out
                .extend(intent::drag(ui, &resp, desk.id_of("stroke"), |_| patch));
        }
    } else {
        if resp.drag_stopped() {
            intent::end_drag(ui, desk.id_of("stroke"));
        }
        state.last = None;
    }
}

/// These parameters and this drawing, as one command.
fn patch(desk: &Desk<'_, '_>, params: Vec<(u32, f64)>, drawing: &Drawing) -> Command {
    PluginCommand::SetPatch {
        track: desk.track,
        slot: desk.slot,
        patch: Patch {
            params,
            state: Some(drawing.to_bytes().into()),
            ..Patch::default()
        },
    }
    .into()
}

/// The morph: where it is set, and where the newest note has it now.
fn pad(desk: &mut Desk<'_, '_>, ui: &mut Ui, v: &Values, now: Option<&[f32]>) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        let layers = [1, 2, 4][v.pick(p::LAYERS).min(2)];
        let (rect, resp) = ui.allocate_exact_size(vec2(PAD, PAD), Sense::click_and_drag());
        crate::a11y::button(&resp, "The morph");
        let p = ui.painter_at(rect);
        plot::sink(&p, rect);
        let inner = rect.shrink(10.0);
        let at = |x: f32, y: f32| {
            pos2(
                inner.lerp_inside(vec2(x, 1.0 - y)).x,
                inner.lerp_inside(vec2(x, 1.0 - y)).y,
            )
        };
        let rule = Stroke::new(1.0, theme::grid());
        p.line_segment([at(0.5, 0.0), at(0.5, 1.0)], rule);
        p.line_segment([at(0.0, 0.5), at(1.0, 0.5)], rule);
        let font = FontId::proportional(NAME);
        let corners = [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)];
        for (k, (x, y)) in corners.iter().enumerate() {
            let used = k < layers;
            let colour = match used {
                true => theme::text(),
                false => theme::text_dim().gamma_multiply(0.4),
            };
            let align = match (x > &0.5, y > &0.5) {
                (false, false) => Align2::LEFT_BOTTOM,
                (true, false) => Align2::RIGHT_BOTTOM,
                (false, true) => Align2::LEFT_TOP,
                (true, true) => Align2::RIGHT_TOP,
            };
            let corner = pos2(
                rect.min.x + 3.0 + x * (rect.width() - 6.0),
                rect.max.y - 2.0 - y * (rect.height() - 4.0),
            );
            p.text(corner, align, LAYER_NAMES[k], font.clone(), colour);
        }
        let (x, y) = (v.get(p::MORPH_X), v.get(p::MORPH_Y));
        let y_used = layers == 4;
        let shown_y = if y_used { y } else { 0.5 };
        let dim = layers == 1;
        let accent = match dim {
            true => desk.accent.gamma_multiply(0.35),
            false => desk.accent,
        };
        p.circle_filled(at(x, shown_y), 5.0, accent);
        if let Some(r) = now.filter(|_| !dim) {
            let ny = if y_used { r[told::MORPH_Y] } else { 0.5 };
            p.circle_stroke(at(r[told::MORPH_X], ny), 7.0, Stroke::new(1.5, accent));
        }
        plot::rim(&p, rect);
        if !dim && (resp.dragged() || resp.drag_stopped()) {
            let pos = resp.interact_pointer_pos().unwrap_or(at(x, shown_y));
            let nx = ((pos.x - inner.min.x) / inner.width()).clamp(0.0, 1.0);
            let ny = (1.0 - (pos.y - inner.min.y) / inner.height()).clamp(0.0, 1.0);
            let id = desk.id_of("morph");
            match y_used {
                true => desk.drag(ui, &resp, id, &[(p::MORPH_X, nx), (p::MORPH_Y, ny)]),
                false => desk.drag(ui, &resp, id, &[(p::MORPH_X, nx)]),
            }
        }
        let said = match layers {
            1 => "one layer: nothing to morph",
            2 => "morph from A to B",
            _ => "morph between four",
        };
        ui.label(RichText::new(said).size(NAME).color(theme::text_dim()));
    });
}

/// What comes out, with both filters' curve over it, at the newest note's
/// pitch, or middle C. A drawn filter is drawn here.
fn heard(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    v: &Values,
    state: &mut State,
    live: &Live,
    now: Option<&[f32]>,
) {
    let (whole, resp) = ui.allocate_exact_size(vec2(INNER, HEARD), Sense::click_and_drag());
    crate::a11y::button(&resp, "What comes out");
    let well = ui.painter_at(whole);
    plot::sink(&well, whole);
    let rect = Rect::from_min_max(whole.min, whole.max - plot::GUTTER);
    let p = ui.painter_at(rect);
    let across = Pitches { rect };
    across.grid(&p);
    across.names(&well);
    spectra::draw(&p, live, &across, &state.top.levels(&across));
    let up = Levels {
        rect,
        top: DRAWN_DB.1,
        bottom: DRAWN_DB.0,
    };
    let drawing = drawing_of(desk);
    let pitch = now.map_or(261.63, |r| {
        440.0 * (2f32).powf((r[told::PITCH] - 69.0) / 12.0)
    });
    let ready: Vec<Ready> = (0..2)
        .filter_map(|n| {
            let id = |what| p::filter(n, what);
            let kind = Type::at(v.pick(id(p::TYPE)));
            let follow = v.get(id(p::TRACK));
            let set = v.get(id(p::CUTOFF)) * (pitch / 261.63).powf(follow);
            let cutoff = now.map_or(set, |r| r[[told::CUTOFF_1, told::CUTOFF_2][n]]);
            let vowel = now.map_or(v.get(p::VOWEL), |r| r[told::VOWEL]);
            let ready = Ready::new(Filter {
                kind,
                cutoff: cutoff.max(10.0),
                resonance: v.get(id(p::RESONANCE)),
                order: [1, 2, 4][v.pick(id(p::SLOPE)).min(2)],
                depth: v.get(id(p::DEPTH)),
                vowel,
                formant: 2f32.powf(v.get(p::FORMANT) / 12.0),
            });
            (!ready.is_off()).then_some(ready)
        })
        .collect();
    if !ready.is_empty() {
        let xs = (0..=(rect.width() / 2.0) as usize).map(|k| rect.min.x + k as f32 * 2.0);
        let line: Vec<_> = xs
            .map(|x| {
                let hz = across.hz(x);
                let g: f32 = ready.iter().map(|r| r.gain(hz, &drawing.curve)).product();
                pos2(x, up.y(20.0 * g.max(1e-6).log10()))
            })
            .collect();
        plot::area(&p, &line, up.y(0.0), desk.accent.gamma_multiply(0.07));
        plot::line(&p, line, Stroke::new(2.0, desk.accent));
    }
    let drawn = (0..2).any(|n| Type::at(v.pick(p::filter(n, p::TYPE))) == Type::Drawn);
    let font = FontId::proportional(NAME);
    let said = match drawn {
        true => "out, and the filters. Draw the drawn one with the mouse",
        false => "out, and the filters",
    };
    p.text(
        rect.min + vec2(6.0, 3.0),
        Align2::LEFT_TOP,
        said,
        font,
        theme::text_dim(),
    );
    plot::rim(&well, whole);
    if drawn && resp.dragged() {
        if let Some(at) = resp.interact_pointer_pos() {
            let mut drawing = drawing;
            let hz = across.hz(at.x);
            let k = (0..POINTS)
                .min_by(|&a, &b| {
                    let off = |k| (filters::drawn_hz(k) / hz).ln().abs();
                    off(a).total_cmp(&off(b))
                })
                .unwrap_or(0);
            let db = up.db(at.y).clamp(DRAWN_DB.0, DRAWN_DB.1);
            drawing.curve[k] = db;
            // Its neighbours a little, so that a stroke is a curve.
            for (j, share) in [(k.wrapping_sub(1), 0.5), (k + 1, 0.5)] {
                if let Some(c) = drawing.curve.get_mut(j) {
                    *c += (db - *c) * share;
                }
            }
            let patch = patch(desk, desk.instance.params.clone(), &drawing);
            desk.out
                .extend(intent::drag(ui, &resp, desk.id_of("curve"), |_| patch));
        }
    } else if resp.drag_stopped() {
        intent::end_drag(ui, desk.id_of("curve"));
    }
}

/// One knob: which, what is written on it, and what it is a number of.
type Knob = (u32, &'static str, Unit);

impl Desk<'_, '_> {
    fn dials(&mut self, ui: &mut Ui, knobs: &[Knob]) {
        for (id, name, unit) in knobs {
            self.knob(ui, *id, name, *unit);
        }
    }
}

/// What matters most, under the pictures.
fn sound(desk: &mut Desk<'_, '_>, ui: &mut Ui, v: &Values, state: &mut State) {
    let layers = [1, 2, 4][v.pick(p::LAYERS).min(2)];
    state.layer = state.layer.min(layers - 1);
    let layer = state.layer;
    ui.horizontal_top(|ui| {
        desk.section(ui, "Layer", |desk, ui| {
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    for (k, name) in LAYER_NAMES.iter().enumerate().take(layers) {
                        let id = desk.id_of(("layer", k));
                        let said = format!("Layer {name}");
                        if desk.press(ui, id, name, &said, k == layer).clicked() {
                            state.layer = k;
                        }
                    }
                });
                desk.choice(ui, p::layer(layer, p::KIND), "is", 104.0);
            });
            let kind = Kind::at(v.pick(p::layer(layer, p::KIND)));
            match kind {
                Kind::Formula => {
                    desk.choice(ui, p::layer(layer, p::FORMULA), "formula", 96.0);
                    let which = v.pick(p::layer(layer, p::FORMULA));
                    if SHAPES[which] != "-" {
                        desk.dials(
                            ui,
                            &[(p::layer(layer, p::SHAPE), SHAPES[which], Unit::Percent)],
                        );
                    }
                }
                Kind::Table => {
                    desk.choice(ui, p::layer(layer, p::TABLE), "table", 96.0);
                    desk.dials(
                        ui,
                        &[(p::layer(layer, p::POSITION), "position", Unit::Percent)],
                    );
                }
                Kind::Drawn => {}
                Kind::Sound => {
                    ui.vertical(|ui| {
                        ui.add_space(12.0);
                        let id = desk.id_of("take apart");
                        let said = "Take a short sound with a pitch apart, for this layer to play";
                        if desk.press(ui, id, "Take apart…", said, false).clicked() {
                            // The action, whose prompt is a file browser, aimed
                            // at this track.
                            let mut sel = applause_edit::Selection::new();
                            sel.select_track(desk.track);
                            let select = applause_edit::action::Edit::Selection(sel);
                            desk.out.push(Intent::cursor(select));
                            desk.out.push(Intent::act("plugin.take-apart-sound"));
                        }
                    });
                    desk.dials(
                        ui,
                        &[
                            (p::layer(layer, p::POSITION), "from", Unit::Percent),
                            (p::layer(layer, p::SHAPE), "speed", Unit::Percent),
                        ],
                    )
                }
            }
            desk.dials(ui, &[(p::layer(layer, p::LEVEL), "level", Unit::Db)]);
        });
        desk.section(ui, "Partials", |desk, ui| {
            desk.choice(ui, p::LAYERS, "layers", 96.0);
            desk.dials(
                ui,
                &[
                    (p::PARTIALS, "how many", Unit::Plain),
                    (p::TILT, "tilt", Unit::Db),
                    (p::ODD_EVEN, "odd, even", Unit::Plain),
                ],
            );
        });
    });
    ui.horizontal_top(|ui| {
        desk.section(ui, "Filter", |desk, ui| {
            desk.choice(ui, p::filter(0, p::TYPE), "filter 1", 86.0);
            desk.dials(
                ui,
                &[
                    (p::filter(0, p::CUTOFF), "cutoff", Unit::Hz),
                    (p::filter(0, p::RESONANCE), "resonance", Unit::Percent),
                ],
            );
            desk.choice(ui, p::filter(1, p::TYPE), "filter 2", 86.0);
            desk.dials(ui, &[(p::VOWEL, "vowel", Unit::Plain)]);
        });
        desk.section(ui, "Amp", |desk, ui| {
            desk.dials(
                ui,
                &[
                    (p::ATTACK, "attack", Unit::Seconds),
                    (p::RELEASE, "release", Unit::Seconds),
                    (p::VOLUME, "volume", Unit::Db),
                ],
            );
        });
    });
}

fn partials(desk: &mut Desk<'_, '_>, ui: &mut Ui) {
    ui.horizontal_top(|ui| {
        desk.section(ui, "Each partial", |desk, ui| {
            desk.dials(
                ui,
                &[
                    (p::STRETCH, "stretch", Unit::Plain),
                    (p::SHIFT, "shift", Unit::Plain),
                    (p::ODD_EVEN, "odd, even", Unit::Plain),
                    (p::TILT, "tilt", Unit::Db),
                    (p::FORMANT, "formant", Unit::Semis),
                ],
            );
        });
        desk.section(ui, "Dying away", |desk, ui| {
            desk.dials(
                ui,
                &[
                    (p::DECAY, "in", Unit::Seconds),
                    (p::DAMP, "highs sooner", Unit::Plain),
                ],
            );
        });
        desk.section(ui, "In time", |desk, ui| {
            desk.dials(ui, &[(p::BLUR, "blur", Unit::Percent)]);
            ui.vertical(|ui| {
                desk.switch(ui, p::FREEZE, "freeze");
                desk.choice(ui, p::PHASES, "phases", 86.0);
            });
        });
    });
    ui.horizontal_top(|ui| {
        desk.section(ui, "Unison", |desk, ui| {
            desk.dials(
                ui,
                &[
                    (p::UNISON, "copies", Unit::Plain),
                    (p::DETUNE, "detune", Unit::Cents),
                    (p::UNISON_WIDTH, "width", Unit::Percent),
                ],
            );
        });
        desk.section(ui, "Stereo", |desk, ui| {
            desk.dials(
                ui,
                &[
                    (p::ODD_PAN, "odd, even apart", Unit::Plain),
                    (p::SPREAD, "spread", Unit::Percent),
                    (p::WIDTH, "width", Unit::Percent),
                    (p::PAN, "pan", Unit::Plain),
                ],
            );
        });
    });
    for n in 0..2 {
        let id = |what| p::filter(n, what);
        ui.horizontal_top(|ui| {
            desk.section(ui, ["Filter 1", "Filter 2"][n], |desk, ui| {
                desk.choice(ui, id(p::TYPE), "is", 86.0);
                desk.choice(ui, id(p::SLOPE), "slope", 64.0);
                desk.dials(
                    ui,
                    &[
                        (id(p::CUTOFF), "cutoff", Unit::Hz),
                        (id(p::RESONANCE), "resonance", Unit::Percent),
                        (id(p::TRACK), "follows key", Unit::Percent),
                        (id(p::DEPTH), "depth", Unit::Percent),
                    ],
                );
                if n == 1 {
                    desk.dials(ui, &[(p::VOWEL, "vowel", Unit::Plain)]);
                }
            });
        });
    }
}

fn noise(desk: &mut Desk<'_, '_>, ui: &mut Ui) {
    ui.horizontal_top(|ui| {
        desk.section(ui, "Breath", |desk, ui| {
            desk.dials(
                ui,
                &[
                    (p::BREATH, "breath", Unit::Percent),
                    (p::BREATH_WIDTH, "width", Unit::Percent),
                ],
            );
        });
        desk.section(ui, "Air", |desk, ui| {
            desk.dials(
                ui,
                &[
                    (p::AIR, "level", Unit::Db),
                    (p::AIR_FREQ, "at", Unit::Hz),
                    (p::AIR_WIDTH, "octaves", Unit::Octaves),
                    (p::AIR_FOLLOW, "follows key", Unit::Percent),
                    (p::AIR_ATTACK, "attack", Unit::Seconds),
                    (p::AIR_RELEASE, "release", Unit::Seconds),
                ],
            );
        });
    });
    ui.horizontal_top(|ui| {
        desk.section(ui, "Chiff", |desk, ui| {
            desk.dials(
                ui,
                &[
                    (p::CHIFF, "level", Unit::Db),
                    (p::CHIFF_FREQ, "at", Unit::Hz),
                    (p::CHIFF_WIDTH, "octaves", Unit::Octaves),
                    (p::CHIFF_DECAY, "dies in", Unit::Seconds),
                ],
            );
        });
        desk.section(ui, "Stereo", |desk, ui| {
            desk.dials(ui, &[(p::NOISE_WIDTH, "apart", Unit::Percent)]);
        });
    });
}

fn moves(desk: &mut Desk<'_, '_>, ui: &mut Ui) {
    let adsr = |at: u32| -> [Knob; 4] {
        [
            (at, "attack", Unit::Seconds),
            (at + 1, "decay", Unit::Seconds),
            (at + 2, "sustain", Unit::Percent),
            (at + 3, "release", Unit::Seconds),
        ]
    };
    ui.horizontal_top(|ui| {
        desk.section(ui, "Amp", |desk, ui| {
            desk.dials(ui, &adsr(p::ATTACK));
            desk.dials(ui, &[(p::VELOCITY, "velocity", Unit::Percent)]);
        });
        desk.section(ui, "Envelope 2", |desk, ui| desk.dials(ui, &adsr(p::ENV)));
    });
    ui.horizontal_top(|ui| {
        desk.section(ui, "Envelope 3", |desk, ui| {
            desk.dials(ui, &adsr(p::ENV + 4))
        });
        desk.section(ui, "Vibrato", |desk, ui| {
            desk.dials(
                ui,
                &[
                    (p::VIB_DEPTH, "depth", Unit::Cents),
                    (p::VIB_RATE, "rate", Unit::Hz),
                    (p::VIB_DELAY, "delay", Unit::Seconds),
                ],
            );
        });
    });
    ui.horizontal_top(|ui| {
        for n in 0..2u32 {
            let at = p::LFO + 4 * n;
            desk.section(ui, ["LFO 1", "LFO 2"][n as usize], |desk, ui| {
                desk.choice(ui, at + p::LFO_SHAPE, "shape", 72.0);
                desk.dials(
                    ui,
                    &[
                        (at + p::LFO_RATE, "rate", Unit::Hz),
                        (at + p::LFO_DELAY, "fades in", Unit::Seconds),
                    ],
                );
            });
        }
    });
    desk.section(ui, "What moves what", |desk, ui| {
        ui.vertical(|ui| {
            for row in 0..2 {
                ui.horizontal_top(|ui| {
                    for col in 0..4 {
                        let slot = row * 4 + col;
                        let at = p::MATRIX + 3 * slot as u32;
                        ui.vertical(|ui| {
                            desk.choice(ui, at, "from", 92.0);
                            desk.choice(ui, at + 1, "to", 92.0);
                        });
                        desk.dials(ui, &[(at + 2, "by", Unit::Plain)]);
                    }
                });
            }
        });
    });
}

fn play(desk: &mut Desk<'_, '_>, ui: &mut Ui) {
    ui.horizontal_top(|ui| {
        desk.section(ui, "Voices", |desk, ui| {
            desk.choice(ui, p::PLAY, "played", 80.0);
            desk.dials(
                ui,
                &[
                    (p::VOICES, "voices", Unit::Plain),
                    (p::GLIDE, "glide", Unit::Seconds),
                ],
            );
        });
        desk.section(ui, "Pitch", |desk, ui| {
            desk.dials(
                ui,
                &[
                    (p::BEND, "bend", Unit::Semis),
                    (p::OCTAVE, "octave", Unit::Plain),
                    (p::TUNE, "tune", Unit::Cents),
                ],
            );
        });
        desk.section(ui, "Quality", |desk, ui| {
            desk.choice(ui, p::QUALITY, "quality", 72.0);
        });
    });
    // What each quality is, at the rate it plays at.
    let font = |t: String| RichText::new(t).size(NAME + 0.5).color(theme::text_dim());
    for q in Quality::ALL {
        let s = Setup::of(q, 48_000.0);
        let ms = s.hop as f32 / 48.0;
        ui.label(font(format!(
            "{}: a new spectrum every {ms:.1} ms, up to {} partials ({} with unison); \
             the higher, the more each note costs",
            q.name(),
            s.partials,
            s.components
        )));
    }
}
