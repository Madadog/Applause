//! **The face of the vocoder**: the bands, side by side as an ear has them, with
//! the voice in grey and what it lets through of the synth in colour.
//!
//! How loud each band may be is drawn over them with the mouse: press and it
//! goes there, drag and every band passed over follows, with Shift in a straight
//! line, and a double click puts one back. To the right is how loud the two of
//! them come in, which is where to look when nothing comes out.

use applause_model::track::TrackCommand;
use applause_session::tune::vocoder::params::{param as p, points_of, COUNTS, OFF};
use applause_session::tune::vocoder::{self, hz, place};
use egui::epaint::Mesh;
use egui::{pos2, vec2, Align2, CursorIcon, FontId, Rect, Sense, Shape, Stroke, Ui};

use super::controls::small;
use super::desk::{Desk, Unit};
use super::signal::{Heard, Live};
use super::tune::{column, fill, source};
use super::{plot, well, Head, GAP};
use crate::clicks::Twice as _;
use crate::intent::Intent;
use crate::{a11y, theme};

pub const WIDTH: f32 = 700.0;
const WIDE: f32 = WIDTH - 16.0;
const TALL: f32 = 196.0;
/// What the two meters and the hiss have to the right of the bands.
const METERS: f32 = 92.0;
/// The quietest that is drawn of a band, in dB.
const LEAST: f32 = -66.0;
/// The most a band is turned up by, and what is as good as nothing.
const MOST: f32 = 12.0;
const NEAR: f32 = 1.0;

/// What it has of its own in the row over the picture.
pub const HEAD: Option<Head> = None;

#[derive(Default)]
pub struct State {}

pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    live: &mut Live,
    _: &mut super::State,
    _: &Heard,
) {
    live.settles = 20;
    let layout = desk.value(p::LAYOUT) as u32;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = vec2(GAP, GAP);
        ui.set_width(WIDE);
        bands(desk, ui, live, layout);
        ui.horizontal_top(|ui| {
            desk.section(ui, "Who speaks", |desk, ui| speaks(desk, ui, layout));
            desk.section(ui, "Built-in synth", |desk, ui| {
                fill(ui);
                desk.dim = layout != 2;
                synth(desk, ui);
                desk.dim = false;
            });
        });
        ui.horizontal_top(|ui| {
            desk.section(ui, "Bands", |desk, ui| {
                column(ui, |ui| {
                    desk.choice(ui, p::BANDS, "bands", 84.0);
                    desk.choice(ui, p::KIND, "kind", 84.0);
                });
                desk.knob(ui, p::LOW, "lowest", Unit::Hz);
                desk.knob(ui, p::HIGH, "highest", Unit::Hz);
                desk.knob(ui, p::WIDE, "width", Unit::Share)
                    .on_hover_text("How far each band reaches into the next");
            });
            desk.section(ui, "Voice", voice);
        });
        ui.horizontal_top(|ui| {
            desk.section(ui, "Tone", |desk, ui| {
                desk.knob(ui, p::FORMANT, "formant", Unit::Tune)
                    .on_hover_text("A bigger or a smaller mouth, in semitones");
                desk.knob(ui, p::TILT, "tilt", Unit::Db);
                desk.knob(ui, p::WHITE, "even synth", Unit::Share)
                    .on_hover_text(
                        "Brings up what the synth has little of, so that every vowel is heard",
                    );
                desk.knob(ui, p::SPREAD, "spread", Unit::Share)
                    .on_hover_text("Every other band to the left, and the rest to the right");
            });
            desk.section(ui, "Consonants", |desk, ui| {
                desk.knob(ui, p::HISS, "hiss", Unit::Share)
                    .on_hover_text("Noise for the synth to say an S with");
                desk.knob(ui, p::OWN, "voice's own", Unit::Share)
                    .on_hover_text("The top of the voice itself, while it hisses");
                desk.knob(ui, p::SPLIT, "from", Unit::Hz);
            });
            desk.section(ui, "Output", |desk, ui| {
                fill(ui);
                desk.knob(ui, p::MIX, "mix", Unit::Percent);
                let (rect, _) = ui.allocate_exact_size(super::controls::KNOB, Sense::hover());
                let say = |v: f32| match v <= -60.0 {
                    true => "none".into(),
                    false => format!("{v:+.1} dB"),
                };
                desk.knob_saying(ui, rect, p::VOICE, "voice", Unit::Db, &say)
                    .on_hover_text("The voice as it is, besides");
                desk.knob(ui, p::OUTPUT, "output", Unit::Db);
            });
        });
    });
}

fn speaks(desk: &mut Desk<'_, '_>, ui: &mut Ui, layout: u32) {
    column(ui, |ui| {
        desk.choice(ui, p::LAYOUT, "layout", 134.0);
        let name = match layout {
            0 => "the voice is on",
            1 => "the synth is on",
            _ => "notes from",
        };
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            source(desk, ui, name, 88.0);
            ui.vertical(|ui| {
                ui.add_space(15.0);
                quieten(desk, ui);
            });
        });
    });
    desk.knob(ui, p::WAIT, "wait", Unit::Ms).on_hover_text(
        "Keeps this track back, and the rest of the song with it. What plugins on the \
         side-chain keep back is waited for already",
    );
}

/// Mute the track that is listened to, which speaks here all the same.
fn quieten(desk: &mut Desk<'_, '_>, ui: &mut Ui) {
    let source = desk.instance.sidechain;
    let track = source.and_then(|id| desk.doc().track(id));
    let muted = track.is_some_and(|t| t.mute);
    desk.dim = track.is_none();
    let resp = desk.lamp(ui, desk.id_of("mute"), "Mute", muted);
    desk.dim = false;
    a11y::toggle(&resp, "Mute the side-chain's track", muted);
    if let Some(track) = track.filter(|_| resp.clicked()) {
        let (id, mute) = (track.id, !muted);
        let command = TrackCommand::SetMute { id, mute }.into();
        desk.out.push(Intent::Command(vec![command]));
    }
    resp.on_hover_text("Its own track is not heard any more, and it speaks here all the same");
}

fn synth(desk: &mut Desk<'_, '_>, ui: &mut Ui) {
    column(ui, |ui| {
        desk.choice(ui, p::WAVE, "wave", 112.0);
        desk.choice(ui, p::CHORD, "chord", 112.0);
    });
    column(ui, |ui| {
        desk.choice(ui, p::UNPLAYED, "with none played", 112.0);
    });
    desk.knob(ui, p::NOTE, "note", Unit::Key);
    desk.knob(ui, p::UNISON, "unison", Unit::Plain);
    let (rect, _) = ui.allocate_exact_size(super::controls::KNOB, Sense::hover());
    let say = |v: f32| format!("{v:.0} ct");
    desk.knob_saying(ui, rect, p::DETUNE, "detune", Unit::Plain, &say);
}

fn voice(desk: &mut Desk<'_, '_>, ui: &mut Ui) {
    fill(ui);
    desk.knob(ui, p::ATTACK, "attack", Unit::Ms);
    desk.knob(ui, p::RELEASE, "release", Unit::Ms);
    desk.knob(ui, p::EVEN, "even out", Unit::Share)
        .on_hover_text("Brings up what is spoken quietly");
    let (rect, _) = ui.allocate_exact_size(super::controls::KNOB, Sense::hover());
    let say = |v: f32| match v <= -80.0 {
        true => "off".into(),
        false => format!("{v:.0} dB"),
    };
    desk.knob_saying(ui, rect, p::GATE, "gate", Unit::Db, &say);
    column(ui, |ui| {
        ui.add_space(18.0);
        desk.switch(ui, p::FREEZE, "Freeze")
            .on_hover_text("Holds the mouth as it is now");
    });
}

/// The bands as they are drawn: where, how many, and how each is set.
struct Bands {
    field: Rect,
    gains: Vec<f32>,
}

impl Bands {
    fn read(desk: &Desk<'_, '_>, field: Rect) -> Self {
        let many = COUNTS[(desk.value(p::BANDS) as usize).min(COUNTS.len() - 1)].1;
        let gains = (0..many).map(|band| {
            let of = points_of(band, many).map(|k| desk.value(p::GAIN + k as u32));
            let (sum, n) = of.fold((0.0, 0.0), |(sum, n), v| (sum + v, n + 1.0));
            sum / n
        });
        let gains = gains.collect();
        Self { field, gains }
    }

    fn many(&self) -> usize {
        self.gains.len()
    }

    /// From where to where one is.
    fn x(&self, band: f32) -> f32 {
        self.field.min.x + band / self.many() as f32 * self.field.width()
    }

    fn at(&self, x: f32) -> usize {
        let along = (x - self.field.min.x) / self.field.width().max(1.0);
        ((along * self.many() as f32).max(0.0) as usize).min(self.many() - 1)
    }

    /// How high a gain is, and the gain of a height.
    fn y(&self, db: f32) -> f32 {
        self.field.max.y - (db - OFF) / (MOST - OFF) * (self.field.height() - 8.0) - 2.0
    }

    fn db(&self, y: f32) -> f32 {
        let up = (self.field.max.y - 2.0 - y) / (self.field.height() - 8.0).max(1.0);
        let db = (OFF + up * (MOST - OFF)).clamp(OFF, MOST);
        // Nothing done to it is easy to find again.
        match db {
            db if db.abs() < NEAR => 0.0,
            db if db < OFF + NEAR => OFF,
            db => db,
        }
    }

    /// Every point of `band` at `db`.
    fn sets(&self, band: usize, db: f32) -> impl Iterator<Item = (u32, f32)> {
        points_of(band, self.many()).map(move |k| (p::GAIN + k as u32, db))
    }
}

fn bands(desk: &mut Desk<'_, '_>, ui: &mut Ui, live: &Live, layout: u32) {
    let size = vec2(WIDE, TALL + plot::GUTTER.y);
    let (whole, _) = ui.allocate_exact_size(size, Sense::hover());
    let field = Rect::from_min_size(whole.min, vec2(WIDE - METERS - plot::GUTTER.x, TALL));
    let mut all = Bands::read(desk, field);
    let id = desk.id_of("curve");
    let resp = ui.interact(field, id, Sense::click_and_drag());
    a11y::button(&resp, "How loud each band may be");
    draw_on(desk, ui, &resp, id, &mut all);
    menu(desk, &resp, &all);

    let now = live.told.last().filter(|r| r.len() == vocoder::WIDTH);
    let p = ui.painter_at(whole);
    plot::sink(&p, field);
    let inside = p.with_clip_rect(field);
    for db in [-24.0, -12.0, 0.0] {
        inside.hline(field.x_range(), all.y(db), plot::rule());
        let at = pos2(field.max.x + plot::GUTTER.x - 6.0, all.y(db));
        small(
            &p,
            at,
            Align2::RIGHT_CENTER,
            &format!("{db:.0}"),
            theme::text_dim(),
        );
    }
    names(desk, &p, &all);
    if let Some(now) = now {
        bars(desk, &inside, &all, now);
    }
    curve(desk, &inside, &all, resp.hover_pos().map(|at| all.at(at.x)));
    let hint = match (layout, desk.instance.sidechain) {
        (0, None) => Some("Choose the track with the voice on it, below"),
        (1, None) => Some("Choose the track with the synth on it, below"),
        _ => None,
    };
    if let Some(hint) = hint {
        let font = FontId::proportional(12.0);
        let galley = p.layout_no_wrap(hint.into(), font, theme::text());
        let at = Align2::CENTER_CENTER.anchor_size(field.center(), galley.size());
        p.rect_filled(at.expand2(vec2(8.0, 5.0)), 4.0, well());
        p.galley(at.min, galley, theme::text());
    }
    if let Some(at) = resp.hover_pos() {
        corner(desk, &p, &all, all.at(at.x));
    }
    plot::rim(&p, field);
    let side = Rect::from_min_max(pos2(whole.max.x - METERS + 6.0, whole.min.y), whole.max);
    meters(desk, &p, side, now);
    resp.on_hover_cursor(CursorIcon::Crosshair);
}

/// What the mouse makes of the curve.
fn draw_on(desk: &mut Desk<'_, '_>, ui: &Ui, resp: &egui::Response, id: egui::Id, all: &mut Bands) {
    let Some(at) = resp.interact_pointer_pos() else {
        if resp.drag_stopped() {
            crate::intent::end_drag(ui, id);
        }
        return;
    };
    if resp.twice() {
        let band = all.at(at.x);
        all.gains[band] = 0.0;
        let sets: Vec<_> = all.sets(band, 0.0).collect();
        desk.set(&sets);
        return;
    }
    if resp.clicked() {
        let (band, db) = (all.at(at.x), all.db(at.y));
        all.gains[band] = db;
        let sets: Vec<_> = all.sets(band, db).collect();
        desk.set(&sets);
        return;
    }
    if !resp.dragged() {
        if resp.drag_stopped() {
            crate::intent::end_drag(ui, id);
        }
        return;
    }
    let (straight, pressed) = ui.input(|i| (i.modifiers.shift, i.pointer.press_origin()));
    let last = id.with("last");
    let was = match (straight, resp.drag_started()) {
        (true, _) | (_, true) => pressed.unwrap_or(at),
        _ => ui.data(|d| d.get_temp(last)).unwrap_or(at),
    };
    ui.data_mut(|d| d.insert_temp(last, at));
    // Every band on the way, each at the height the line has in its middle.
    let (from, to) = (all.at(was.x), all.at(at.x));
    let mut sets = Vec::new();
    for band in from.min(to)..=from.max(to) {
        let along = match band {
            b if b == to => 1.0,
            b => (b as f32 - from as f32) / (to as f32 - from as f32),
        };
        let db = all.db(was.y + (at.y - was.y) * along);
        if (all.gains[band] - db).abs() > 1e-3 {
            all.gains[band] = db;
            sets.extend(all.sets(band, db));
        }
    }
    desk.drag(ui, resp, id, &sets);
}

fn menu(desk: &mut Desk<'_, '_>, resp: &egui::Response, all: &Bands) {
    resp.context_menu(|ui| {
        let ways: [(&str, &dyn Fn(usize) -> f32); 4] = [
            ("All of them the same", &|_| 0.0),
            ("Every other one off", &|k| {
                if k % 2 == 0 {
                    0.0
                } else {
                    OFF
                }
            }),
            ("The other way up", &|k| (-all.gains[k]).clamp(OFF, MOST)),
            ("The other way round", &|k| all.gains[all.many() - 1 - k]),
        ];
        for (name, way) in ways {
            if ui.button(name).clicked() {
                let sets: Vec<_> = (0..all.many()).flat_map(|k| all.sets(k, way(k))).collect();
                desk.set(&sets);
                ui.close();
            }
        }
    });
}

fn names(desk: &Desk<'_, '_>, p: &egui::Painter, all: &Bands) {
    let (low, high) = (place(desk.value(p::LOW)), place(desk.value(p::HIGH)));
    let field = all.field;
    let mut last = f32::MIN;
    for (hz, name) in [
        (100.0, "100"),
        (200.0, "200"),
        (500.0, "500"),
        (1_000.0, "1k"),
        (2_000.0, "2k"),
        (3_000.0, "3k"),
        (5_000.0, "5k"),
        (8_000.0, "8k"),
        (12_000.0, "12k"),
    ] {
        let x = field.min.x + (place(hz) - low) / (high - low).max(0.01) * field.width();
        if x < field.min.x + 8.0 || x > field.max.x - 6.0 || x - last < 24.0 {
            continue;
        }
        last = x;
        p.vline(x, field.y_range(), plot::rule());
        let at = pos2(x, field.max.y + 1.0);
        small(p, at, Align2::CENTER_TOP, name, theme::text_dim());
    }
}

/// The voice in each band, and what it lets through.
fn bars(desk: &Desk<'_, '_>, p: &egui::Painter, all: &Bands, now: &[f32]) {
    let field = all.field;
    let half = (now.len() - 4) / 2;
    let up = |db: f32| {
        let up = ((db - LEAST) / -LEAST).clamp(0.0, 1.0);
        field.max.y - up * field.height()
    };
    let mut mesh = Mesh::default();
    let many = all.many().min(now[0] as usize);
    for band in 0..many {
        let (a, b) = (all.x(band as f32), all.x(band as f32 + 1.0));
        let bar = |inset: f32, db: f32| {
            Rect::from_min_max(pos2(a + inset, up(db)), pos2(b - inset, field.max.y))
        };
        let wide = b - a;
        let voice = theme::text_dim().gamma_multiply(0.3);
        mesh.add_colored_rect(bar(0.5, now[4 + band]), voice);
        let out = desk.accent.gamma_multiply(0.75);
        mesh.add_colored_rect(bar(wide * 0.22, now[4 + half + band]), out);
    }
    p.add(Shape::mesh(mesh));
}

/// The line that is drawn: a step for each band.
fn curve(desk: &Desk<'_, '_>, p: &egui::Painter, all: &Bands, over: Option<usize>) {
    let mut line = Vec::with_capacity(2 * all.many());
    for (band, db) in all.gains.iter().enumerate() {
        let y = all.y(*db);
        line.push(pos2(all.x(band as f32), y));
        line.push(pos2(all.x(band as f32 + 1.0), y));
    }
    p.add(Shape::line(line, Stroke::new(1.5, theme::text())));
    if let Some(band) = over {
        let y = all.y(all.gains[band]);
        let ends = [
            pos2(all.x(band as f32), y),
            pos2(all.x(band as f32 + 1.0), y),
        ];
        p.line_segment(ends, Stroke::new(3.0, desk.accent));
    }
}

/// Which band the pointer is on, and how it is set.
fn corner(desk: &Desk<'_, '_>, p: &egui::Painter, all: &Bands, band: usize) {
    let (low, high) = (place(desk.value(p::LOW)), place(desk.value(p::HIGH)));
    let middle = hz(low + (high - low) * (band as f32 + 0.5) / all.many() as f32);
    let db = all.gains[band];
    let level = match db <= OFF + 0.5 {
        true => "off".into(),
        false => format!("{db:+.1} dB"),
    };
    let text = format!("{}: {}, {level}", band + 1, super::desk::hz(middle));
    let font = FontId::monospace(10.0);
    let galley = p.layout_no_wrap(text, font, theme::text());
    let at = Rect::from_min_size(all.field.min + vec2(6.0, 5.0), galley.size());
    p.rect_filled(at.expand(2.0), 2.0, well().gamma_multiply(0.85));
    p.galley(at.min, galley, theme::text());
}

/// How loud each of the two comes in, and how much of a hiss there is.
fn meters(desk: &Desk<'_, '_>, p: &egui::Painter, rect: Rect, now: Option<&[f32]>) {
    let field = Rect::from_min_max(rect.min, pos2(rect.max.x, rect.min.y + TALL));
    let each = field.width() / 3.0;
    let loud = |db: f32| ((db + 60.0) / 60.0).clamp(0.0, 1.0);
    let read = now.map_or([0.0; 3], |r| [loud(r[2]), loud(r[3]), r[1]]);
    let grey = theme::text_dim().gamma_multiply(0.7);
    for (k, (name, colour)) in [("voice", grey), ("synth", desk.accent), ("hiss", grey)]
        .into_iter()
        .enumerate()
    {
        let left = field.min.x + k as f32 * each;
        let well = Rect::from_min_size(pos2(left + 4.0, field.min.y), vec2(each - 8.0, TALL));
        plot::sink(p, well);
        let inner = well.shrink(2.0);
        let top = inner.max.y - read[k].clamp(0.0, 1.0) * inner.height();
        let lit = Rect::from_min_max(pos2(inner.min.x, top), inner.max);
        p.rect_filled(lit, 2.0, colour);
        plot::rim(p, well);
        let at = pos2(well.center().x, field.max.y + 1.0);
        small(p, at, Align2::CENTER_TOP, name, theme::text_dim());
    }
}
