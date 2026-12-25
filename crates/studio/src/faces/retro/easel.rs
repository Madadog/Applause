//! **The easel**: the waves, the LFOs and the sequences, each of them a
//! [`Grid`] that is drawn on with the mouse, with what can be done to the whole
//! of it in one go underneath.

use applause_session::retro::draw::{self, Drawing, Lane, Sequence, Tool, Wave};
use egui::{pos2, vec2, Align2, Color32, FontId, Rect, Response, Sense, Stroke, Ui};

use super::super::desk::Desk;
use super::super::grid::Grid;
use super::super::{ink, well};
use super::State;
use super::{accent, named, picture};
use crate::{a11y, theme};

/// A small picture of a wave, to pick it by.
fn thumb(b: &Desk<'_, '_>, ui: &mut Ui, w: &Wave, n: usize, on: bool) -> Response {
    let (rect, _) = ui.allocate_exact_size(vec2(44.0, 26.0), Sense::hover());
    let resp = ui.interact(rect, b.id_of(("wave", n)), Sense::click());
    a11y::toggle(&resp, format!("Wave {}", n + 1), on);
    let rim = match on || resp.hovered() {
        true => Stroke::new(1.5, accent()),
        false => Stroke::new(1.0, theme::grid_bar()),
    };
    let p = ui.painter();
    p.rect(rect, 3.0, well(), rim, egui::StrokeKind::Inside);
    let inner = rect.shrink(4.0);
    let points = trace(inner, w.steps.len(), |k| w.level(k));
    p.add(egui::Shape::line(points, Stroke::new(1.0, accent())));
    let number = FontId::proportional(8.0);
    let at = rect.left_top() + vec2(3.0, 1.0);
    p.text(at, Align2::LEFT_TOP, n + 1, number, theme::text_dim());
    resp
}

/// The outline of so many steps from -1 to 1, as a line.
pub fn trace(rect: Rect, n: usize, y: impl Fn(usize) -> f32) -> Vec<egui::Pos2> {
    let wide = rect.width() / n.max(1) as f32;
    (0..n)
        .flat_map(|k| {
            let y = rect.center().y - y(k) * rect.height() * 0.5;
            let x = rect.min.x + k as f32 * wide;
            [pos2(x, y), pos2(x + wide, y)]
        })
        .collect()
}

/// A number that is dragged or typed, with its name beside it.
fn number(ui: &mut Ui, name: &str, v: usize, range: std::ops::RangeInclusive<usize>) -> usize {
    let mut v = v;
    ui.label(
        egui::RichText::new(name)
            .size(10.0)
            .color(theme::text_dim()),
    );
    let drag = egui::DragValue::new(&mut v).range(range).speed(0.2);
    let resp = ui.add(drag);
    resp.widget_info(|| {
        let mut w = egui::WidgetInfo::drag_value(true, v as f64);
        w.label = Some(name.into());
        w
    });
    v
}

/// The row of things that can be done to a wave or a shape in one go.
fn tools(b: &Desk<'_, '_>, ui: &mut Ui, what: &str) -> Option<Tool> {
    let mut picked = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(3.0, 3.0);
        for tool in Tool::ALL {
            let name = tool.name();
            let id = b.id_of((what, name));
            let resp = b.press(ui, id, name, &format!("{name} {what}"), false);
            if resp.clicked() {
                picked = Some(tool);
            }
        }
    });
    picked
}

/// The waves: which, how big, and drawn how.
pub fn waves(b: &mut Desk<'_, '_>, ui: &mut Ui, drawing: &Drawing, state: &mut State) {
    let n = state.wave.min(drawing.waves.len() - 1);
    state.wave = n;
    let wave = &drawing.waves[n];
    let mut new: Option<Drawing> = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(3.0, 3.0);
        for (k, w) in drawing.waves.iter().enumerate() {
            if thumb(b, ui, w, k, k == n).clicked() {
                state.wave = k;
            }
        }
        let plus = b.press(ui, b.id_of("add wave"), "+", "Add a wave", false);
        let plus = plus.on_hover_text("Another wave after this one, the same to begin with");
        if plus.clicked() && drawing.waves.len() < draw::WAVES {
            let mut d = drawing.clone();
            d.waves.insert(n + 1, wave.clone());
            state.wave = n + 1;
            new = Some(d);
        }
        let minus = b.press(ui, b.id_of("drop wave"), "-", "Take this wave away", false);
        if minus.clicked() && drawing.waves.len() > 1 {
            let mut d = drawing.clone();
            d.waves.remove(n);
            state.wave = n.min(d.waves.len() - 1);
            new = Some(d);
        }
    });

    let rect = picture(ui, vec2(ui.available_width(), 148.0));
    let steps: Vec<i32> = wave.steps.iter().map(|s| i32::from(*s)).collect();
    let top = i32::from(wave.top());
    let grid = Grid {
        name: "Draw the wave",
        steps: &steps,
        low: 0,
        high: top,
        zero: (top + 1) / 2,
        lines: if top > 15 { (top + 1) / 8 } else { 1 },
        accent: accent(),
        playing: None,
    };
    let id = b.id_of("wave");
    let (resp, drawn) = grid.show(ui, rect, id);
    if let Some(steps) = drawn {
        let mut d = drawing.clone();
        d.waves[n].steps = steps.iter().map(|s| *s as u8).collect();
        b.stroke(ui, &resp, id, &d);
    } else if resp.drag_stopped() {
        crate::intent::end_drag(ui, id);
    }

    ui.horizontal(|ui| {
        let (steps, bits) = (wave.steps.len(), usize::from(wave.bits));
        let to = number(ui, "Steps", steps, draw::SIZES.0..=draw::SIZES.1);
        let deep = number(ui, "Bits", bits, 1..=8);
        let mut size = (to, deep as u8);
        let formats = applause_session::retro::chips::FORMATS;
        let now = formats
            .iter()
            .find(|f| (f.1, usize::from(f.2)) == (to, deep));
        let now = now.map_or("a size of its own", |f| f.0);
        let list = egui::ComboBox::from_id_salt(b.id_of("format"))
            .selected_text(egui::RichText::new(now).size(10.5))
            .width(170.0)
            .show_ui(ui, |ui| {
                for (name, steps, bits) in formats {
                    if ui.selectable_label(*name == now, *name).clicked() {
                        size = (*steps, *bits);
                    }
                }
            });
        named(&list.response, "Wave size", now);
        let every = b.press(
            ui,
            b.id_of("every wave"),
            "all of them",
            "Size every wave",
            false,
        );
        let every = every
            .on_hover_text("Put every wave on a grid of this size")
            .clicked();
        if every || size != (steps, bits as u8) {
            let mut d = drawing.clone();
            let regrid = |w: &mut Wave| *w = w.regrid(size.0, size.1);
            match every {
                true => d.waves.iter_mut().for_each(regrid),
                false => regrid(&mut d.waves[n]),
            }
            new = Some(d);
        }
    });
    if let Some(tool) = tools(b, ui, "wave") {
        let mut d = drawing.clone();
        state.seed = state.seed.wrapping_add(1);
        tool.on_wave(&mut d.waves[n], state.seed);
        new = Some(d);
    }
    if let Some(d) = new {
        b.redraw(&d);
    }
}

/// The shape of one LFO.
pub fn shape(b: &mut Desk<'_, '_>, ui: &mut Ui, drawing: &Drawing, n: usize, seed: &mut u32) {
    let points = &drawing.shapes[n];
    let rect = picture(ui, vec2(ui.available_width(), 74.0));
    let steps: Vec<i32> = points.iter().map(|p| i32::from(*p)).collect();
    let reach = i32::from(draw::REACH);
    let name = format!("Draw LFO {}", n + 1);
    let grid = Grid {
        name: &name,
        steps: &steps,
        low: -reach,
        high: reach,
        zero: 0,
        lines: 32,
        accent: accent(),
        playing: None,
    };
    let id = b.id_of(("shape", n));
    let (resp, drawn) = grid.show(ui, rect, id);
    if let Some(steps) = drawn {
        let mut d = drawing.clone();
        d.shapes[n] = steps.iter().map(|s| *s as i8).collect();
        b.stroke(ui, &resp, id, &d);
    } else if resp.drag_stopped() {
        crate::intent::end_drag(ui, id);
    }
    let mut new = points.clone();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        let long = number(ui, "Points", points.len(), 2..=draw::POINTS);
        if long != points.len() {
            let old = points.len();
            // A file may hold a drawing with no points at all.
            new = match old {
                0 => vec![0; long],
                _ => (0..long).map(|k| points[k * old / long]).collect(),
            };
        }
        for (tool, text) in [
            (Tool::Sine, "Sine"),
            (Tool::Triangle, "Triangle"),
            (Tool::Saw, "Saw"),
            (Tool::Square, "Square"),
            (Tool::Random, "Random"),
            (Tool::Smooth, "Smooth"),
            (Tool::Invert, "Flip"),
        ] {
            let name = format!("{} LFO {}", tool.name(), n + 1);
            let resp = b.press(ui, b.id_of((n, text)), text, &name, false);
            if resp.clicked() {
                *seed = seed.wrapping_add(1);
                tool.on_shape(&mut new, *seed);
            }
        }
    });
    if new != *points {
        let mut d = drawing.clone();
        d.shapes[n] = new;
        b.redraw(&d);
    }
}

/// Presets for a sequence, for whoever does not know where to begin.
fn starts(lane: Lane) -> &'static [(&'static str, &'static [i8], bool)] {
    match lane {
        Lane::Volume => &[
            (
                "Pluck",
                &[64, 52, 42, 34, 27, 21, 16, 12, 9, 6, 4, 2, 0],
                false,
            ),
            ("Swell", &[8, 16, 24, 32, 40, 48, 56, 64], false),
            ("Tremble", &[64, 64, 40, 40], true),
        ],
        Lane::Arpeggio => &[
            ("Major", &[0, 4, 7], true),
            ("Minor", &[0, 3, 7], true),
            ("Octave", &[0, 12], true),
            ("Seventh", &[0, 4, 7, 10], true),
            ("Drop", &[12, 5, 0, -5, -10, -14, -17, -19], false),
        ],
        Lane::Pitch => &[
            ("Scoop", &[-32, -20, -10, -4, 0], false),
            ("Waver", &[0, 3, 5, 3, 0, -3, -5, -3], true),
        ],
        Lane::Wave => &[
            ("Thin to wide", &[0, 1, 3, 7], false),
            ("Wide to thin", &[7, 3, 1, 0], false),
            ("Round", &[0, 1, 2, 3, 4, 5, 6, 7], true),
        ],
        Lane::Noise => &[
            ("Down", &[8, 4, 0, -4, -8, -12], false),
            ("Shake", &[0, 5, -3, 2], true),
        ],
        Lane::Mix => &[
            ("Noise, then A", &[4, 1], false),
            ("All, then A", &[7, 1], false),
        ],
        Lane::Filter => &[
            ("Close", &[32, 24, 16, 8, 0, -8, -16], false),
            ("Wah", &[-16, 0, 16, 0], true),
        ],
    }
}

/// One of the sequences.
///
/// `told` is where the newest note is in each of them, if it is in one.
pub fn sequence(
    b: &mut Desk<'_, '_>,
    ui: &mut Ui,
    drawing: &Drawing,
    state: &mut State,
    told: Option<&[f32]>,
) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        for lane in Lane::ALL {
            let s = drawing.lane(lane);
            // A sequence with something in it says how much.
            let text = match s.steps.len() {
                0 => lane.name().to_string(),
                n => format!("{} ({n})", lane.name()),
            };
            let name = format!("{} sequence", lane.name());
            let on = lane == state.lane;
            if b.press(ui, b.id_of(("lane", lane as u8)), &text, &name, on)
                .clicked()
            {
                state.lane = lane;
            }
        }
    });
    let lane = state.lane;
    let s = drawing.lane(lane);
    let (low, high, rest) = lane.span();
    let mut new: Option<Sequence> = None;

    let rect = picture(ui, vec2(ui.available_width(), 150.0));
    let id = b.id_of(("sequence", lane as u8));
    if s.steps.is_empty() {
        let resp = ui.interact(rect, id, Sense::click());
        let name = format!("Begin the {} sequence", lane.name());
        a11y::button(&resp, name);
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            format!(
                "No {} sequence. Click to begin one, or pick one below.",
                lane.name().to_lowercase()
            ),
            FontId::proportional(11.0),
            theme::text_dim(),
        );
        if resp.clicked() {
            new = Some(Sequence::of(&[rest; 8]));
        }
    } else {
        // What has not been drawn higher than this needs no more room.
        let most = s
            .steps
            .iter()
            .map(|v| i32::from(*v).abs())
            .max()
            .unwrap_or(0);
        let (low, high) = match lane {
            Lane::Arpeggio | Lane::Noise if most <= 12 => (-12, 12),
            Lane::Arpeggio | Lane::Noise if most <= 24 => (-24, 24),
            Lane::Wave if most < 8 => (0, 7),
            Lane::Wave if most < 16 => (0, 15),
            _ => (i32::from(low), i32::from(high)),
        };
        let marks = Rect::from_min_size(rect.min, vec2(rect.width(), 15.0));
        let area = Rect::from_min_max(pos2(rect.min.x, marks.max.y), rect.max);
        let steps: Vec<i32> = s.steps.iter().map(|v| i32::from(*v)).collect();
        let name = format!("Draw the {} sequence", lane.name());
        let at = told.and_then(|t| t.get(lane as usize));
        let playing = at.filter(|at| **at >= 0.0).map(|at| *at as usize);
        let grid = Grid {
            name: &name,
            steps: &steps,
            low,
            high,
            zero: if lane == Lane::Volume {
                0
            } else {
                i32::from(rest).min(high)
            },
            lines: match lane {
                Lane::Arpeggio | Lane::Noise => 12,
                Lane::Wave | Lane::Mix => 1,
                _ => 16,
            },
            accent: accent(),
            playing,
        };
        let (resp, drawn) = grid.show(ui, area, id);
        if let Some(steps) = drawn {
            let mut d = drawing.clone();
            d.lane_mut(lane).steps = steps.iter().map(|v| *v as i8).collect();
            b.stroke(ui, &resp, id, &d);
        } else if resp.drag_stopped() {
            crate::intent::end_drag(ui, id);
        }
        points(b, ui, marks, rect, s, &mut new);
    }

    ui.horizontal(|ui| {
        if !s.steps.is_empty() {
            let long = number(ui, "Steps", s.steps.len(), 1..=draw::STEPS);
            let slow = number(ui, "Ticks a step", s.speed.into(), 1..=64);
            if long != s.steps.len() || slow != usize::from(s.speed) {
                let mut c = s.clone();
                let last = c.steps.last().copied().unwrap_or(rest);
                c.steps.resize(long, last);
                c.speed = slow as u8;
                let inside = |p: Option<u8>| p.filter(|p| usize::from(*p) < long);
                (c.repeat, c.release) = (inside(c.repeat), inside(c.release));
                new = Some(c);
            }
            if let Some(mode) = lane.other_mode() {
                let id = b.id_of(("mode", lane as u8));
                if b.press(ui, id, mode, mode, s.other).clicked() {
                    let mut c = s.clone();
                    c.other = !c.other;
                    new = Some(c);
                }
            }
            let clear = b.press(ui, b.id_of("clear"), "Clear", "Clear the sequence", false);
            if clear.clicked() {
                new = Some(Sequence::default());
            }
            ui.add_space(8.0);
        }
        for (name, steps, round) in starts(lane) {
            let id = b.id_of(("start", lane as u8, name));
            if b.press(ui, id, name, &format!("{name} sequence"), false)
                .clicked()
            {
                let c = Sequence::of(steps);
                new = Some(if *round { c.repeat(0) } else { c });
            }
        }
    });
    if let Some(c) = new {
        let mut d = drawing.clone();
        *d.lane_mut(lane) = c;
        b.redraw(&d);
    }
}

/// The strip over a sequence, where it loops from and where it waits for the
/// key to come up: a click puts the loop there, a click with the right button
/// the release, and the same again takes it away.
fn points(
    b: &Desk<'_, '_>,
    ui: &Ui,
    strip: Rect,
    whole: Rect,
    s: &Sequence,
    new: &mut Option<Sequence>,
) {
    let resp = ui.interact(strip, b.id_of("points"), Sense::click());
    a11y::button(&resp, "Loop and release points");
    let wide = (strip.width() - 4.0) / s.steps.len() as f32;
    let x_of = |k: u8| strip.min.x + 2.0 + f32::from(k) * wide;
    let p = ui.painter_at(whole);
    p.rect_filled(strip.shrink(1.0), 2.0, theme::slot());
    for (at, text, colour) in [
        (s.repeat, "loop", accent()),
        (s.release, "release", theme::meter_hot()),
    ] {
        let Some(k) = at else { continue };
        let x = x_of(k);
        p.line_segment(
            [pos2(x, strip.min.y), pos2(x, whole.max.y)],
            Stroke::new(1.5, colour),
        );
        let font = FontId::proportional(9.0);
        let galley = p.layout_no_wrap(text.into(), font, ink(colour));
        // On the other side of its line where it would run out of the picture.
        let left = x + galley.size().x + 8.0 > whole.max.x;
        let tag = vec2(galley.size().x + 6.0, strip.height() - 3.0);
        let min = pos2(if left { x - tag.x } else { x }, strip.min.y + 1.5);
        let flag = Rect::from_min_size(min, tag);
        p.rect_filled(flag, 2.0, colour);
        p.galley(flag.min + vec2(3.0, 1.0), galley, Color32::PLACEHOLDER);
    }
    if s.repeat.is_none() && s.release.is_none() {
        p.text(
            strip.left_center() + vec2(6.0, 0.0),
            Align2::LEFT_CENTER,
            "click here to loop from a step, right-click to wait for the key to come up",
            FontId::proportional(9.0),
            theme::text_dim(),
        );
    }
    let Some(at) = resp.interact_pointer_pos() else {
        return;
    };
    let k = (((at.x - strip.min.x - 2.0) / wide) as usize).min(s.steps.len() - 1) as u8;
    let put = |was: Option<u8>| if was == Some(k) { None } else { Some(k) };
    let mut c = s.clone();
    if resp.clicked() {
        c.repeat = put(s.repeat);
        *new = Some(c);
    } else if resp.secondary_clicked() {
        c.release = put(s.release);
        *new = Some(c);
    }
}
