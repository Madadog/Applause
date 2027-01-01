//! **The faces of the effects for notes.**
//!
//! Over each is a keyboard ([`keys`]): a dot over every key that is held, and
//! the keys that are played instead in the face's colour, which says what an
//! effect of this kind does better than any of its numbers. Under it is what
//! that one is about: the rhythm of an arpeggiator to draw, a button a chord,
//! the echoes one after another, the bend from how hard a key is struck to how
//! hard it is played.

mod keys;

use applause_model::plugin::ShaperId;
use applause_session::shapers::arpeggiator::{param as a, Order, STEPS};
use applause_session::shapers::each::{
    chord as c, echo as e, range as r, scale as s, velocity as v,
};
use applause_session::shapers::told;
use applause_session::tune::scale::{Notes, Say};
use egui::{pos2, vec2, Align2, CornerRadius, Rect, Sense, Stroke, Ui};

use self::keys::Look;
use super::controls::{small, NAME};
use super::desk::{Desk, Unit};
use super::grid::Grid;
use super::signal::{Heard, Live};
use super::tune::{column, fill, song_key};
use super::{plot, well, GAP};
use crate::Intent;
use crate::{a11y, intent, theme};

pub const WIDTH: f32 = 640.0;
/// The picture under the keys.
const TALL: f32 = 104.0;

type Draw = fn(&mut Desk<'_, '_>, &mut Ui, &mut Live, &mut super::State, &Heard);

pub fn show(id: ShaperId) -> Draw {
    // A face is a function and nothing else, so there is one for each.
    macro_rules! faces {
        ($($id:ident => $body:ident),*) => { match id { $(ShaperId::$id => |desk, ui, live, _, _| {
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing = vec2(GAP, GAP);
                $body(desk, ui, live);
                write_down(desk, ui);
            });
        },)* } };
    }
    faces!(Arpeggiator => arpeggiator, Chord => chord, Scale => scale, NoteEcho => echo,
        Velocity => velocity, KeyRange => range)
}

/// The way out of it: what it plays as notes on the track, to be changed by hand.
fn write_down(desk: &mut Desk<'_, '_>, ui: &mut Ui) {
    let clips = desk.doc().track(desk.track).is_some_and(|t| !t.clips.is_empty());
    let can = clips && !desk.instance.bypass;
    let says = "The notes on the track become what this and the other effects for notes make of them, and the effects are switched off. One step to undo.";
    let id = desk.id_of("write down");
    let pressed = ui.add_enabled_ui(can, |ui| {
        desk.press(ui, id, "Write Down What It Plays", says, false).on_hover_text(says)
    });
    if pressed.inner.clicked() {
        let mut sel = applause_edit::Selection::new();
        sel.select_track(desk.track);
        desk.out.push(Intent::cursor(applause_edit::action::Edit::Selection(sel)));
        desk.out.push(Intent::act("plugin.write-notes"));
    }
}

/// The last thing it said about itself.
fn now(live: &Live) -> Option<&[f32]> {
    live.told.last().filter(|r| r.len() == told::WIDTH)
}

fn hint(ui: &mut Ui, text: &str) {
    let text = egui::RichText::new(text)
        .size(NAME)
        .color(theme::text_dim());
    ui.add(egui::Label::new(text).wrap());
}

/// A dark picture to draw something in.
fn picture(ui: &mut Ui, tall: f32) -> (Rect, egui::Painter) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), tall), Sense::hover());
    let p = ui.painter_at(rect);
    plot::sink(&p, rect);
    (rect, p)
}

fn arpeggiator(desk: &mut Desk<'_, '_>, ui: &mut Ui, live: &mut Live) {
    keys::show(desk, ui, live, |_| Look::default());
    desk.pills(ui, a::ORDER, &Order::ALL.map(|o| o.1));

    let (rect, p) = picture(ui, TALL);
    let many = (desk.value(a::LENGTH) as usize).clamp(1, STEPS);
    let step = |k: usize| a::STEP + k as u32;
    let steps: Vec<i32> = (0..many).map(|k| desk.value(step(k)) as i32).collect();
    let at = now(live).map(|r| r[told::STEP]).filter(|s| *s >= 0.0);
    let grid = Grid {
        name: "The rhythm",
        steps: &steps,
        low: 0,
        high: 100,
        zero: 0,
        lines: 25,
        accent: desk.accent,
        playing: at.map(|s| s as usize),
    };
    let id = desk.id_of("rhythm");
    let (resp, new) = grid.show(ui, rect, id);
    plot::rim(&p, rect);
    let turned = |new: &[i32]| -> Vec<(u32, f32)> {
        let changed = new.iter().zip(&steps).enumerate();
        let changed = changed.filter(|(_, (new, was))| new != was);
        changed
            .map(|(k, (new, _))| (step(k), *new as f32))
            .collect()
    };
    if new.is_some() || resp.drag_stopped() {
        let sets = new.as_deref().map(turned).unwrap_or_default();
        desk.drag(ui, &resp, id, &sets);
    }
    // A click takes a step out, or puts it back.
    let pressed = ui.interact(rect, id.with("again"), Sense::click());
    if let Some(at) = pressed
        .interact_pointer_pos()
        .filter(|_| pressed.secondary_clicked())
    {
        let k = ((at.x - rect.min.x) / rect.width() * many as f32) as usize;
        let k = k.min(many - 1);
        let to = if steps[k] > 0 { 0.0 } else { 100.0 };
        desk.set(&[(step(k), to)]);
    }
    resp.on_hover_text("How loud each step is: draw. A right-click takes one out or puts it back");

    ui.horizontal_top(|ui| {
        desk.section(ui, "Steps", |desk, ui| {
            column(ui, |ui| {
                desk.choice(ui, a::RATE, "each is", 86.0);
                desk.choice(ui, a::STARTS, "starts over", 86.0);
            });
            desk.knob(ui, a::LENGTH, "how many", Unit::Plain)
                .on_hover_text(
                    "Steps before the rhythm comes round, which need not fit the keys held",
                );
            desk.knob(ui, a::SWING, "swing", Unit::Share);
            desk.knob(ui, a::GATE, "gate", Unit::Share).on_hover_text(
                "How much of a step a note lasts: over a hundred, they run into each other",
            );
        });
        desk.section(ui, "Keys", |desk, ui| {
            fill(ui);
            desk.knob(ui, a::OCTAVES, "octaves", Unit::Plain);
            column(ui, |ui| {
                ui.add_space(14.0);
                desk.switch(ui, a::HOLD, "Hold").on_hover_text(
                    "Goes on with a chord that was let go of, until there is another",
                );
            });
        });
    });
}

/// The key and the scale, and a button that has them from the song.
fn key_and_scale(desk: &mut Desk<'_, '_>, ui: &mut Ui, key: u32, scale: u32) {
    column(ui, |ui| {
        desk.choice(ui, key, "key", 62.0);
        from_the_song(desk, ui, key, scale);
    });
    column(ui, |ui| desk.choice(ui, scale, "scale", 138.0));
}

fn from_the_song(desk: &mut Desk<'_, '_>, ui: &mut Ui, key: u32, scale: u32) {
    let heard = song_key(desk);
    let dim = desk.dim;
    desk.dim |= heard.is_none();
    let id = desk.id_of("from the song");
    let resp = desk.lamp(ui, id, "From song", false);
    desk.dim = dim;
    a11y::button(&resp, "Key and scale from the song");
    if let Some((k, s)) = heard.filter(|_| resp.clicked()) {
        desk.set(&[(key, k.into()), (scale, s as f32)]);
    }
    resp.on_hover_text(match heard {
        None => "The song has no notes to tell its key from",
        Some(_) => "The key and the scale the song is in here, as its notes say",
    });
}

fn scale_look(desk: &Desk<'_, '_>, key: u32, scale: u32) -> impl Fn(u8) -> Look {
    let root = desk.value(key) as u8;
    let notes = Notes::new(root, desk.value(scale) as usize, &[Say::Scale; 12]);
    move |key| Look {
        of: notes.has(key.into()),
        root: key % 12 == root,
        shut: false,
    }
}

fn chord(desk: &mut Desk<'_, '_>, ui: &mut Ui, live: &mut Live) {
    let steps = desk.is_on(c::COUNTS);
    let look = scale_look(desk, c::KEY, c::SCALE);
    keys::show(desk, ui, live, |k| {
        if steps {
            look(k)
        } else {
            Look::default()
        }
    });

    desk.section(ui, "Chord", |desk, ui| {
        fill(ui);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            counts(desk, ui, steps);
            shapes(desk, ui, steps);
        });
    });
    ui.horizontal_top(|ui| {
        desk.section(ui, "Notes over the one played", |desk, ui| {
            for (k, id) in (c::NOTE..c::NOTE + c::NOTES).enumerate() {
                let name = ["2nd note", "3rd note", "4th note", "5th note", "6th note"][k];
                let say = |v: f32| match v as i32 {
                    0 => "none".to_string(),
                    v => format!("{v:+}"),
                };
                let (rect, _) = ui.allocate_exact_size(super::controls::KNOB, Sense::hover());
                desk.knob_saying(ui, rect, id, name, Unit::Plain, &say);
            }
            column(ui, |ui| {
                ui.add_space(14.0);
                desk.switch(ui, c::ROOT, "Played note")
                    .on_hover_text("Whether the note played is itself in the chord");
            });
        });
        desk.section(ui, "Strum", |desk, ui| {
            fill(ui);
            desk.knob(ui, c::STRUM, "over", Unit::Ms)
                .on_hover_text("How long it takes across the strings");
            column(ui, |ui| desk.choice(ui, c::WAY, "strummed", 78.0));
        });
    });
    ui.horizontal_top(|ui| {
        desk.section(ui, "In the key of", |desk, ui| {
            desk.dim = !steps;
            key_and_scale(desk, ui, c::KEY, c::SCALE);
            desk.dim = false;
        });
        desk.section(ui, "Added notes", |desk, ui| {
            fill(ui);
            desk.knob(ui, c::LEVEL, "as hard", Unit::Share)
                .on_hover_text("How hard the added notes are struck, against the one played");
        });
    });
}

/// Whether it is the same chord on every key, or the one that belongs there.
fn counts(desk: &mut Desk<'_, '_>, ui: &mut Ui, steps: bool) {
    ui.horizontal(|ui| {
        let of = |k: usize, name, on| (k, name, on);
        for (k, name, on) in [
            of(0, "The same on every key", !steps),
            of(1, "The one that belongs in the key", steps),
        ] {
            let id = desk.id_of(("counts", k));
            let resp = desk.lamp(ui, id, name, on);
            a11y::toggle(&resp, name, on);
            if resp.clicked() && !on {
                // What was so many semitones is not so many steps: a triad
                // of the other kind to begin with.
                let notes = if k == 1 {
                    c::STEPS[2].1
                } else {
                    c::SHAPES[2].1
                };
                let mut sets = vec![(c::COUNTS, k as f32)];
                sets.extend((c::NOTE..).zip(notes.iter().map(|n| *n as f32)));
                desk.set(&sets);
            }
        }
    });
}

/// A button for each of the chords that have a name.
fn shapes(desk: &mut Desk<'_, '_>, ui: &mut Ui, steps: bool) {
    let is = [0, 1, 2, 3, 4].map(|k| desk.value(c::NOTE + k) as i32);
    let all: &[(&str, [i32; 5])] = if steps { &c::STEPS } else { &c::SHAPES };
    for row in all.chunks(8) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (name, notes) in row {
                let id = desk.id_of(("chord", *name));
                let resp = desk.lamp(ui, id, name, *notes == is);
                a11y::toggle(&resp, format!("Chord: {name}"), *notes == is);
                if resp.clicked() {
                    let notes = notes.iter().map(|n| *n as f32);
                    desk.set(&(c::NOTE..).zip(notes).collect::<Vec<_>>());
                }
            }
        });
    }
}

fn scale(desk: &mut Desk<'_, '_>, ui: &mut Ui, live: &mut Live) {
    let look = scale_look(desk, s::KEY, s::SCALE);
    let (keys, resp) = keys::show(desk, ui, live, look);
    if let Some(at) = resp.interact_pointer_pos().filter(|_| resp.clicked()) {
        desk.set(&[(s::KEY, f32::from(keys.at(at) % 12))]);
    }
    resp.on_hover_text("Dots are in the scale. Click a key to make it the one the scale is on");
    ui.horizontal_top(|ui| {
        desk.section(ui, "Scale", |desk, ui| {
            key_and_scale(desk, ui, s::KEY, s::SCALE);
        });
        desk.section(ui, "Notes that are not in it", |desk, ui| {
            column(ui, |ui| desk.choice(ui, s::OTHERS, "go", 104.0));
        });
        desk.section(ui, "Move", |desk, ui| {
            fill(ui);
            desk.knob(ui, s::STEPS, "steps", Unit::Plain).on_hover_text(
                "Up or down the scale: two steps are a third, whichever is the right one",
            );
        });
    });
}

fn echo(desk: &mut Desk<'_, '_>, ui: &mut Ui, live: &mut Live) {
    keys::show(desk, ui, live, |_| Look::default());
    // The note and what comes after it: where, how high and how hard.
    let (rect, p) = picture(ui, TALL);
    let inner = rect.shrink2(vec2(14.0, 12.0));
    let times = desk.value(e::TIMES) as usize;
    let (fade, by) = (1.0 - desk.value(e::FADE) / 100.0, desk.value(e::STEP));
    let wide = inner.width() / (times + 1) as f32;
    let span = (by.abs() * times as f32).max(1.0);
    let tall = 12.0;
    for k in 0..=times {
        let hard = fade.powi(k as i32);
        let up = match by {
            0.0 => 0.5,
            _ if by > 0.0 => by * k as f32 / span,
            _ => 1.0 + by * k as f32 / span,
        };
        let y = inner.max.y - tall - up * (inner.height() - tall);
        let x = inner.min.x + k as f32 * wide;
        let note = Rect::from_min_size(pos2(x, y), vec2((wide - 4.0).clamp(4.0, 54.0), tall));
        let full = match k {
            0 => theme::text_dim(),
            _ => desk.accent,
        };
        let out = k == 0 && !desk.is_on(e::DRY);
        if out {
            let ring = Stroke::new(1.0, full);
            p.rect_stroke(note, CornerRadius::same(2), ring, egui::StrokeKind::Inside);
        } else {
            let ink = well().lerp_to_gamma(full, 0.12 + 0.88 * hard);
            p.rect_filled(note, CornerRadius::same(2), ink);
        }
    }
    plot::rim(&p, rect);
    ui.horizontal_top(|ui| {
        desk.section(ui, "Again", |desk, ui| {
            column(ui, |ui| desk.choice(ui, e::RATE, "after", 96.0));
            desk.knob(ui, e::TIMES, "times", Unit::Plain);
            desk.knob(ui, e::FADE, "fades by", Unit::Share);
            desk.knob(ui, e::STEP, "moves by", Unit::Semis)
                .on_hover_text("How far up or down each is from the one before");
        });
        desk.section(ui, "The note itself", |desk, ui| {
            fill(ui);
            column(ui, |ui| {
                ui.add_space(14.0);
                desk.switch(ui, e::DRY, "Played");
            });
        });
    });
}

fn velocity(desk: &mut Desk<'_, '_>, ui: &mut Ui, live: &mut Live) {
    keys::show(desk, ui, live, |_| Look::default());
    ui.horizontal_top(|ui| {
        let (rect, resp) = ui.allocate_exact_size(vec2(196.0, 160.0), Sense::click_and_drag());
        bend(desk, ui, live, rect, &resp);
        ui.vertical(|ui| {
            desk.section(ui, "How hard", |desk, ui| {
                fill(ui);
                desk.knob(ui, v::SOFTEST, "softest", Unit::Plain);
                desk.knob(ui, v::CURVE, "curve", Unit::Plain).on_hover_text(
                    "Up for a keyboard that has to be hit too hard, down for one that is too easy",
                );
                desk.knob(ui, v::HARDEST, "hardest", Unit::Plain);
            });
            desk.section(ui, "How evenly", |desk, ui| {
                fill(ui);
                desk.knob(ui, v::SPREAD, "uneven", Unit::Share)
                    .on_hover_text("How far from that each note may be, harder or softer");
                desk.knob(ui, v::LATE, "loose", Unit::Ms)
                    .on_hover_text("How late a note may be");
                desk.knob(ui, v::CHANCE, "chance", Unit::Share)
                    .on_hover_text(
                        "How many of the notes are played at all. The same ones every time round",
                    );
            });
        });
    });
}

/// From how hard a key is struck to how hard it is played.
fn bend(desk: &mut Desk<'_, '_>, ui: &Ui, live: &Live, rect: Rect, resp: &egui::Response) {
    let p = ui.painter_at(rect);
    plot::sink(&p, rect);
    a11y::slider(resp, "Curve", desk.value(v::CURVE).into());
    let inner = rect.shrink2(vec2(10.0, 14.0));
    let id = desk.id(v::CURVE);
    if resp.dragged() {
        let to = desk.value(v::CURVE) - resp.drag_delta().y;
        desk.drag(ui, resp, id, &[(v::CURVE, to.clamp(-100.0, 100.0))]);
    }
    if resp.drag_stopped() {
        intent::end_drag(ui, id);
    }
    let at = |x: f32, y: f32| {
        pos2(
            inner.min.x + x * inner.width(),
            inner.max.y - y * inner.height(),
        )
    };
    p.line_segment([at(0.0, 0.0), at(1.0, 1.0)], plot::rule());
    let ends = (desk.value(v::SOFTEST), desk.value(v::HARDEST));
    let curve = desk.value(v::CURVE);
    let line = |x: f32| v::shaped(x, ends.0, ends.1, curve);
    let spread = desk.value(v::SPREAD) / 200.0;
    let xs = || (0..=48).map(|k| k as f32 / 48.0);
    if spread > 0.0 {
        for x in xs() {
            let (low, high) = ((line(x) - spread).max(0.0), (line(x) + spread).min(1.0));
            let ink = Stroke::new(inner.width() / 48.0, desk.accent.gamma_multiply(0.18));
            p.line_segment([at(x, low), at(x, high)], ink);
        }
    }
    let points = xs().map(|x| at(x, line(x))).collect();
    plot::line(&p, points, Stroke::new(2.0, desk.accent));
    if let Some(r) = now(live).filter(|r| r[told::STRUCK] > 0.0) {
        p.circle_filled(at(r[told::STRUCK], r[told::MADE]), 4.0, theme::text());
    }
    let foot = rect.center_bottom() - vec2(0.0, 2.0);
    small(&p, foot, Align2::CENTER_BOTTOM, "struck", theme::text_dim());
    let top = rect.left_top() + vec2(5.0, 3.0);
    small(&p, top, Align2::LEFT_TOP, "played", theme::text_dim());
    plot::rim(&p, rect);
    resp.clone().on_hover_text("Drag up or down to bend it");
}

fn range(desk: &mut Desk<'_, '_>, ui: &mut Ui, live: &mut Live) {
    let ends = |desk: &Desk<'_, '_>| {
        let (a, b) = (desk.value(r::LOWEST) as u8, desk.value(r::HIGHEST) as u8);
        (a.min(b), a.max(b))
    };
    let (low, high) = ends(desk);
    let look = |k: u8| Look {
        shut: !(low..=high).contains(&k),
        ..Look::default()
    };
    let (keys, resp) = keys::show(desk, ui, live, look);
    // Drag along the keys that are to get through.
    let id = desk.id_of("range");
    let pressed = ui.input(|i| i.pointer.press_origin());
    if let (Some(at), Some(from)) = (resp.interact_pointer_pos(), pressed) {
        if resp.dragged() || resp.drag_stopped() {
            let (a, b) = (keys.at(from), keys.at(at));
            let sets = [
                (r::LOWEST, f32::from(a.min(b))),
                (r::HIGHEST, f32::from(a.max(b))),
            ];
            desk.drag(ui, &resp, id, &sets);
        }
    }
    if crate::clicks::Twice::twice(&resp) {
        desk.set(&[(r::LOWEST, 0.0), (r::HIGHEST, 127.0)]);
    }
    resp.on_hover_text("Drag along the keys that are to get through. Double-click for all of them");
    ui.horizontal_top(|ui| {
        desk.section(ui, "Keys", |desk, ui| {
            desk.knob(ui, r::LOWEST, "from", Unit::Key);
            desk.knob(ui, r::HIGHEST, "to", Unit::Key);
            column(ui, |ui| desk.choice(ui, r::OTHERS, "others", 112.0));
        });
        desk.section(ui, "Struck", |desk, ui| {
            desk.knob(ui, r::SOFTEST, "from", Unit::Plain);
            desk.knob(ui, r::HARDEST, "to", Unit::Plain);
        });
        desk.section(ui, "Move", |desk, ui| {
            fill(ui);
            desk.knob(ui, r::TRANSPOSE, "transpose", Unit::Semis);
        });
    });
    hint(
        ui,
        "Two tracks with the same keyboard and a range each are a split: \
         a bass under the left hand and a piano under the right.",
    );
}
