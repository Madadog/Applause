//! **The noise remover's face**: what goes in and what comes out of it by frequency, and
//! the noise it has learned.
//!
//! What is learned is listened to in the recordings of the track ("Learn the Noise"), not
//! in what goes through while the song plays, so it is the same each time and is one step
//! of undo.

use applause_edit::action::Value;
use applause_session::effects::denoise::{middle, Noise, NoiseRemover as N, COLUMNS, FLOOR};
use egui::{pos2, vec2, Align2, Pos2, Rect, Sense, Stroke, Ui};

use super::controls::small;
use super::desk::{Desk, Unit};
use super::plot::{self, Levels, Pitches};
use super::signal::{Heard, Live};
use super::{Head, GAP};
use crate::intent::Intent;
use crate::theme;

pub const WIDTH: f32 = 600.0;
const HEIGHT: f32 = 200.0;
/// How loud the picture goes, in dB of what is in an octave or so, which has what is heard
/// as even lie flat.
const TOP: f32 = 0.0;
const BOTTOM: f32 = -108.0;
/// How many of the last readings are drawn as one: about a seventh of a second.
const STILL: usize = 7;

/// What it has of its own in the row over the picture.
pub const HEAD: Option<Head> = None;

pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    live: &mut Live,
    _: &mut super::State,
    _: &Heard,
) {
    let noise = desk.instance.state.as_ref().and_then(|s| Noise::from_bytes(s));
    let (whole, _) = ui.allocate_exact_size(vec2(ui.available_width(), HEIGHT), Sense::hover());
    let p = ui.painter_at(whole);
    plot::sink(&p, whole);
    picture(desk, &p, live, noise.as_ref(), whole);
    plot::rim(&p, whole);
    ui.add_space(GAP);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        desk.section(ui, "The noise", |desk, ui| {
            ui.vertical(|ui| {
                ui.add_space(10.0);
                let learn = ui.button("Learn the Noise").on_hover_text(
                    "Listen to the recordings on this track for the moments in which there is \
                     nothing but noise. It needs a second or two of them",
                );
                if learn.clicked() {
                    let track = Value::Number(desk.track.get() as f64);
                    desk.out.push(Intent::act_with("clip.remove-noise", track));
                }
                let said = match &noise {
                    Some(noise) => format!("It is at {:.0} dB", noise.loud()),
                    None => "None is learned yet".into(),
                };
                ui.label(egui::RichText::new(said).size(10.5).color(theme::text_dim()));
            });
            desk.knob(ui, N::OVER, "is up to", Unit::Db)
                .on_hover_text("How far over what was learned still counts as noise");
        });
        desk.section(ui, "Turned down", |desk, ui| {
            desk.knob(ui, N::AMOUNT, "by", Unit::Span);
            desk.knob(ui, N::SMOOTH, "smooth", Unit::Share).on_hover_text(
                "Up: what is left of the noise is even. Down: what is struck or plucked \
                 begins as sharply as it did, and the noise may chirp",
            );
        });
        desk.section(ui, "Hear", |desk, ui| {
            ui.set_min_width(ui.available_width());
            ui.vertical(|ui| {
                ui.add_space(14.0);
                desk.switch(ui, N::LISTEN, "What is taken")
                    .on_hover_text("There should be only noise in it");
            });
        });
    });
}

fn picture(desk: &Desk<'_, '_>, p: &egui::Painter, live: &mut Live, noise: Option<&Noise>, whole: Rect) {
    let rect = Rect::from_min_max(whole.min, whole.max - plot::GUTTER);
    let up = Levels { rect, top: TOP, bottom: BOTTOM };
    let across = Pitches { rect };
    across.grid(p);
    across.names(p);
    up.grid(p, 24.0);
    up.names(p, 24.0, false);
    live.settles = STILL;
    let lie = |hz: f32, db: f32| pos2(across.x(hz), up.y((db + 10.0 * hz.log10()).clamp(BOTTOM, TOP)));
    let mut sums = [[0.0f32; COLUMNS]; 2];
    let mut many = 0;
    for row in live.told.back(STILL).filter(|row| row.len() == 2 * COLUMNS) {
        many += 1;
        for (sum, x) in sums.as_flattened_mut().iter_mut().zip(row) {
            *sum += x;
        }
    }
    let line = |side: usize| -> Vec<Pos2> {
        let each = sums[side].iter().enumerate();
        each.map(|(c, sum)| lie(middle(c), if many > 0 { sum / many as f32 } else { FLOOR })).collect()
    };
    let (into, out) = (line(0), line(1));
    let grey = theme::text_dim();
    plot::area(p, &into, rect.max.y, grey.gamma_multiply(0.22));
    plot::line(p, into, Stroke::new(1.0, grey.gamma_multiply(0.8)));
    plot::area(p, &out, rect.max.y, desk.accent.gamma_multiply(0.22));
    plot::line(p, out, Stroke::new(1.8, desk.accent));
    match noise {
        Some(noise) => {
            let over = desk.value(N::OVER);
            let each = (0..COLUMNS).map(middle).map(|hz| {
                // As much of it as a piece of the picture is wide.
                let near = [0.93, 0.965, 1.0, 1.035, 1.07].map(|by| noise.at(hz * by));
                lie(hz, 10.0 * (near.iter().sum::<f32>() / 5.0 + 1e-20).log10() + over)
            });
            plot::line(p, each.collect(), Stroke::new(1.4, theme::text()));
        }
        None => {
            let says = "Press Learn the Noise: until then it does nothing";
            small(p, rect.center(), Align2::CENTER_CENTER, says, theme::text());
        }
    }
    let mut at = rect.right_top() + vec2(-6.0, 4.0);
    for (name, colour) in [("noise", theme::text()), ("after", desk.accent), ("before", grey)] {
        at.x = small(p, at, Align2::RIGHT_TOP, name, colour).min.x - 8.0;
    }
}
