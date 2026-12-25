//! **The page for the hand that strums**: what the right hand does with a
//! chord that is held, which pattern, how the left hand fingers the chord,
//! and the keys that are strokes.

use applause_session::strings::params::{param as p, Hands, Values};
use applause_session::strings::strum::{voice, KEYS, PATTERNS};
use applause_session::strings::ways::Tool;
use egui::{vec2, Align2, CornerRadius, FontId, RichText, Sense, Stroke, StrokeKind, Ui};

use super::{accent, WIDTH};
use crate::faces::controls::{small, NAME};
use crate::faces::desk::{Desk, Unit};
use crate::faces::ink;
use crate::{a11y, theme};

/// Whether there can be such a hand on this instrument: a neck, plucked.
pub fn can(v: &Values) -> bool {
    let plucked = !matches!(
        v.tool(),
        Tool::Bow | Tool::Magnet | Tool::Hammer | Tool::Tangent
    );
    v.hands() == Hands::Neck && plucked
}

pub fn show(desk: &mut Desk<'_, '_>, ui: &mut Ui, v: &Values) {
    desk.many = true;
    let can = can(v);
    let mode = v.get(p::HAND) as usize;
    desk.dim = !can;
    ui.horizontal_top(|ui| {
        desk.section(ui, "The right hand", |desk, ui| {
            ui.vertical(|ui| {
                desk.pills(ui, p::HAND, &["notes", "strum", "pattern", "own keys"]);
                let says = match (can, mode) {
                    (false, _) => "Only for a neck whose strings are plucked",
                    (_, 0) => "Every key is a note",
                    (_, 1) => "Hold a chord: it is strummed as it is struck",
                    (_, 2) => "Hold a chord: the pattern plays it in the song's time",
                    _ => "Hold a chord, and play the strokes on the keys above",
                };
                ui.label(RichText::new(says).size(NAME).color(theme::text_dim()));
                ui.label(
                    RichText::new("The pedal keeps the chord while the hands move")
                        .size(NAME)
                        .color(theme::text_dim()),
                );
            });
            desk.dim = !can || mode == 0;
            desk.knobs(
                ui,
                &[
                    (p::STRUM, "strum", Unit::Ms),
                    (p::HAND_QUICK, "harder quicker", Unit::Share),
                    (p::HAND_ACCENT, "accents", Unit::Share),
                    (p::HAND_UP, "up reaches", Unit::Share),
                    (p::HUMAN, "uneven", Unit::Share),
                ],
            );
            desk.choice(ui, p::STROKE, "a struck chord goes", 110.0);
        });
    });
    ui.horizontal_top(|ui| {
        desk.dim = !can || mode != 2;
        desk.section(ui, "Pattern", |desk, ui| {
            ui.vertical(|ui| {
                patterns(desk, ui, v);
                ui.add_space(2.0);
                steps(ui, v);
            });
            ui.vertical(|ui| {
                desk.choice(ui, p::HAND_SPEED, "goes", 96.0);
            });
            desk.knobs(ui, &[(p::HAND_SWING, "swing", Unit::Share)]);
        });
    });
    ui.horizontal_top(|ui| {
        desk.dim = !can || mode == 0;
        desk.section(ui, "The left hand", |desk, ui| {
            ui.vertical(|ui| {
                desk.choice(ui, p::HAND_VOICE, "holds", 150.0);
                fingerings(ui, v);
            });
            desk.knobs(
                ui,
                &[
                    (p::HAND_FRET, "at fret", Unit::Plain),
                    (p::CAPO, "capo", Unit::Plain),
                ],
            );
        });
        desk.dim = !can || mode != 3;
        desk.section(ui, "Keys of its own", |desk, ui| {
            desk.knobs(ui, &[(p::HAND_KEYS, "from key", Unit::Plain)]);
            ui.vertical(|ui| {
                let from = v.get(p::HAND_KEYS) as u8;
                let name = applause_edit::ops::notes::pitch_name(from);
                let dim = |t: String| RichText::new(t).size(NAME).color(theme::text_dim());
                ui.label(dim(format!("Chords under {name}; from {name} up:")));
                for row in KEYS.chunks(5) {
                    let words: Vec<String> = row
                        .iter()
                        .map(|k| {
                            let key = applause_edit::ops::notes::pitch_name(from.saturating_add(k.0).min(127));
                            format!("{key} {}", k.2)
                        })
                        .collect();
                    ui.label(dim(words.join("   ")));
                }
            });
        });
        desk.dim = false;
    });
}

/// Every pattern there is, by what it is played on: the one that is lit is
/// the one a held chord is played in.
fn patterns(desk: &mut Desk<'_, '_>, ui: &mut Ui, v: &Values) {
    let now = v.get(p::HAND_PATTERN) as usize;
    let font = FontId::proportional(10.5);
    let colour = accent();
    let dim = desk.dim;
    let mut to = None;
    let mut above = "";
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(3.0, 3.0);
        ui.set_max_width(WIDTH - 230.0);
        for (n, pattern) in PATTERNS.iter().enumerate() {
            if above != pattern.on {
                if !above.is_empty() {
                    ui.end_row();
                }
                above = pattern.on;
                ui.label(RichText::new(above).size(NAME).color(theme::text_dim()));
            }
            let galley =
                (ui.painter()).layout_no_wrap(pattern.name.into(), font.clone(), theme::text());
            let size = vec2(galley.size().x + 10.0, 16.0);
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            let resp = ui.interact(rect, desk.id_of(("pattern", n)), Sense::click());
            let on = n == now;
            a11y::toggle(&resp, format!("Pattern: {}", pattern.name), on);
            let fill = match (on, resp.hovered()) {
                (true, _) => colour,
                (_, true) => theme::row_focus(),
                _ => theme::slot(),
            };
            let fade = if dim { 0.45 } else { 1.0 };
            let p = ui.painter();
            p.rect(
                rect,
                CornerRadius::same(3),
                fill.gamma_multiply(fade),
                Stroke::new(1.0, theme::grid_bar().gamma_multiply(0.6)),
                StrokeKind::Inside,
            );
            let text = if on { ink(colour) } else { theme::text() };
            p.galley_with_override_text_color(
                rect.center() - galley.size() * 0.5,
                galley,
                text.gamma_multiply(fade),
            );
            if resp.clicked() {
                to = Some(n);
            }
            resp.on_hover_text(format!("{}: {}", pattern.name, pattern.steps));
        }
    });
    if let Some(n) = to {
        desk.set(&[(p::HAND_PATTERN, n as f32)]);
    }
}

/// The steps of the pattern that is chosen, a box each, a beat's worth closer
/// together.
fn steps(ui: &mut Ui, v: &Values) {
    let pattern = &PATTERNS[(v.get(p::HAND_PATTERN) as usize).min(PATTERNS.len() - 1)];
    let words: Vec<&str> = pattern.steps.split_whitespace().collect();
    let grid = usize::from(pattern.grid.max(1));
    let (cell, gap) = (24.0, 6.0);
    let beats = words.len().div_ceil(grid);
    let wide = words.len() as f32 * cell + beats as f32 * gap;
    let (rect, resp) = ui.allocate_exact_size(vec2(wide, 20.0), Sense::hover());
    let painter = ui.painter_at(rect);
    for (n, word) in words.iter().enumerate() {
        let x = rect.min.x + n as f32 * cell + (n / grid) as f32 * gap;
        let r = egui::Rect::from_min_size(egui::pos2(x, rect.min.y), vec2(cell - 2.0, 20.0));
        let strong = word.chars().any(|c| "DUSPGB".contains(c));
        let fill = match (*word == "-", strong) {
            (true, _) => theme::slot(),
            (_, true) => accent().gamma_multiply(0.55),
            _ => accent().gamma_multiply(0.25),
        };
        painter.rect_filled(r, 3.0, fill);
        let said = match *word {
            "-" => "",
            w => w,
        };
        small(&painter, r.center(), Align2::CENTER_CENTER, said, theme::text());
    }
    resp.on_hover_text(
        "D d: down, hard and plain. U u: up. x v: down and up with the hand on the strings. \
         s: short. p: under the palm. B b: the bass string and the other bass. t: the thumb's \
         string. 1 to 6: a string by itself, from the top. R r: slowly over all of them. \
         T: tremolo. G: the backs of the nails. z: the hand stops them.",
    );
}

/// How a few chords everybody knows lie under the left hand as it is set.
fn fingerings(ui: &mut Ui, v: &Values) {
    let open = v.strings();
    let chords: [(&str, [f32; 3]); 6] = [
        ("C", [48.0, 52.0, 55.0]),
        ("G", [43.0, 47.0, 50.0]),
        ("D", [50.0, 54.0, 57.0]),
        ("Am", [45.0, 48.0, 52.0]),
        ("Em", [40.0, 43.0, 47.0]),
        ("F", [41.0, 45.0, 48.0]),
    ];
    let dim = |t: String| RichText::new(t).size(NAME).color(theme::text_dim());
    if v.get(p::HAND_VOICE) < 0.5 {
        ui.label(dim("Each key on a string of its own".into()));
        return;
    }
    for row in chords.chunks(3) {
        let said: Vec<String> = row
            .iter()
            .map(|(name, keys)| {
                let voiced = voice(keys, &open, v.get(p::FRETS), v.get(p::HAND_FRET));
                let frets: Vec<String> = (0..open.n)
                    .map(|i| match voiced.sounds[i] {
                        Some(s) => format!("{}", (s - open.open[i]).round() as i32),
                        None => "x".into(),
                    })
                    .collect();
                let wide = frets.iter().any(|f| f.len() > 1);
                format!("{name} {}", frets.join(if wide { " " } else { "" }))
            })
            .collect();
        ui.label(dim(said.join("    ")));
    }
}
