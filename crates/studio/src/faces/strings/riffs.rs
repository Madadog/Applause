//! **The page for riffs and leads**: what the hands of somebody with an
//! amplifier turned up do by themselves, and how far each of it goes.

use applause_session::strings::params::{param as p, Hands, Values};
use egui::Ui;

use crate::faces::desk::{Desk, Unit};

pub fn show(desk: &mut Desk<'_, '_>, ui: &mut Ui, v: &Values) {
    desk.many = true;
    // All of it is done on a neck, and some of it to a pickup.
    let neck = v.hands() == Hands::Neck;
    let electric = neck && v.get(p::PICKUP) > 0.5;
    ui.horizontal_top(|ui| {
        desk.dim = !neck;
        desk.section(ui, "Palm mutes", |desk, ui| {
            ui.vertical(|ui| {
                desk.choice(ui, p::CHUG, "by themselves", 138.0);
                desk.choice(ui, p::STROKE, "strokes", 138.0);
            });
            desk.knobs(
                ui,
                &[
                    (p::CHUG_SHORT, "short under", Unit::Ms),
                    (p::PALM, "palm", Unit::Share),
                    (p::PALM_TOUCH, "harder opens", Unit::Share),
                    (p::THUMP, "thump", Unit::Share),
                ],
            );
            desk.dim = !electric;
            desk.knobs(ui, &[(p::OTHERS, "other strings", Unit::Share)]);
        });
    });
    ui.horizontal_top(|ui| {
        desk.dim = !neck;
        desk.section(ui, "One key plays", |desk, ui| {
            ui.vertical(|ui| {
                desk.choice(ui, p::ONE_KEY, "one key plays", 138.0);
                desk.dim |= v.get(p::ONE_KEY) < 4.5;
                desk.choice(ui, p::IN_KEY, "in the key of", 138.0);
                desk.dim = !neck;
            });
            desk.knobs(ui, &[(p::STRUM, "strum", Unit::Ms)]);
        });
        desk.section(ui, "Strings", |desk, ui| {
            super::tuning(desk, ui, v);
            desk.choice(ui, p::GAUGE, "gauge", 118.0);
        });
    });
    ui.horizontal_top(|ui| {
        desk.section(ui, "Bends and the bar", |desk, ui| {
            desk.knobs(
                ui,
                &[
                    (p::BEND_BY, "bends by", Unit::Semis),
                    (p::BEND_TIME, "bends in", Unit::Seconds),
                    (p::BAR, "bar", Unit::Semis),
                    (p::SWEEP, "sweep", Unit::Ms),
                    (p::SQUEAL, "squeals at", Unit::Plain),
                ],
            );
        });
        desk.dim = !electric;
        desk.section(ui, "Feedback", |desk, ui| {
            desk.choice(ui, p::FEEDBACK_AT, "at", 138.0);
            desk.knobs(
                ui,
                &[
                    (p::FEEDBACK, "feedback", Unit::Share),
                    (p::FEEDBACK_AFTER, "after", Unit::Seconds),
                ],
            );
        });
        desk.dim = false;
    });
}
