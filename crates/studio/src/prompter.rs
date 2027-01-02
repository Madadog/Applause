//! **The words in large letters, as they are sung**: what somebody at a microphone
//! reads, in place of the notepad's page.
//!
//! The line that is on is lit and stays a third of the way down while the others go
//! by. When each comes is worked out in [`applause_edit::prompt`]; while the song
//! plays, a key says of one line after another that it begins now.

use std::sync::Arc;

use applause_edit::prompt::{self, Line};
use applause_model::transport::TransientCommand;
use applause_time::{MusicalTime, TempoMap};
use egui::{pos2, vec2, Align2, Color32, FontId, Galley, Rect, RichText, Sense, Ui};

use crate::intent::Intent;
use crate::notepad::{spoken, Live};
use crate::theme;

const SIZE: f32 = 26.0;
const SIZES: (f32, f32) = (14.0, 72.0);
/// How long it takes from one line to the next, in seconds.
const ROLL: f64 = 0.35;
/// How far down the line stands that is on.
const STANDS: f32 = 0.33;

#[derive(Clone, Debug, Default)]
pub struct Prompter {
    pub on: bool,
    /// How high the letters are, once somebody has said.
    pub size: Option<f32>,
    /// How far it was scrolled by hand from where the song is, while that stands still.
    leant: f32,
}

/// A line as it is drawn: where its top is, and under it the name of its part and the
/// words.
struct Drawn {
    top: f32,
    high: f32,
    part: Option<Arc<Galley>>,
    words: Arc<Galley>,
}

impl Prompter {
    /// The two buttons that make it larger and smaller, from the right.
    pub fn sizes(&mut self, ui: &mut Ui) {
        for (name, by, says) in [("A+", 1.15, "Larger letters"), ("A−", 1.0 / 1.15, "Smaller letters")] {
            if ui.small_button(name).on_hover_text(says).clicked() {
                let size = self.size.unwrap_or(SIZE) * by;
                self.size = Some(size.clamp(SIZES.0, SIZES.1).round());
            }
        }
    }

    pub fn show(&mut self, ui: &mut Ui, live: &Live<'_>) -> Vec<Intent> {
        let mut out = Vec::new();
        let tempo = &live.doc.tempo;
        let lines = prompt::of(live.doc, &spoken(&live.doc.words, tempo));
        let sung = lines.iter().any(|l| !l.text.is_empty());
        if !sung {
            ui.add_space(12.0);
            let named = live.doc.markers.iter().find(|m| !m.name.is_empty());
            ui.label(match (live.doc.words.trim().is_empty(), named) {
                // Some are there, and nothing says where in the song they are sung.
                (false, Some(m)) => format!(
                    "Nothing in the Notepad says where in the song it is sung. Above the words of each \
                     section, write its name on a line of its own: {}.",
                    m.name
                ),
                _ => "There are no words yet. Write them in the Notepad: under the name of each section \
                      of the song on a line of its own, such as Verse 1, or just one line after another."
                    .to_string(),
            });
            return out;
        }
        let now = live.playhead;
        let next = prompt::next(&lines, now);
        ui.horizontal(|ui| {
            let can = live.playing && next.is_some();
            let button = ui.add_enabled(can, egui::Button::new("This Line Now"));
            let says = "While the song plays, press it as each line begins: the one with the arrow is \
                        put there, and the arrow goes on to the next. Shift+Enter does the same.";
            if button.on_hover_text(says).on_disabled_hover_text(says).clicked() {
                out.push(Intent::act("lyrics.line-now"));
            }
            let set = lines.iter().filter(|l| l.set).count();
            let of = lines.iter().filter(|l| !l.text.is_empty()).count();
            let text = match set {
                0 => "lines share the time evenly".to_string(),
                n if n == of => "every line has its time".to_string(),
                n => format!("{n} of {of} lines have a time"),
            };
            ui.label(RichText::new(text).small().color(theme::text_dim()));
        });

        let (rect, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click());
        let size = self.size.unwrap_or(SIZE);
        let drawn = laid(ui, &lines, size, rect.width(), (now, tempo));
        let on = prompt::on(&lines, now);
        if live.playing {
            self.leant = 0.0;
        } else if resp.hovered() {
            self.leant -= ui.input(|i| i.smooth_scroll_delta().y);
        }
        let stand = |i: usize| drawn[i].top + drawn[i].words.size().y * 0.5;
        // It is there as the line begins, and rolls up to it a little before.
        let at = match on {
            Some(i) => {
                let left = tempo.seconds_at(lines[i].end) - tempo.seconds_at(now);
                let far = match i + 1 < lines.len() {
                    true => ((ROLL - left) / ROLL).clamp(0.0, 1.0) as f32,
                    false => 0.0,
                };
                let far = far * far * (3.0 - 2.0 * far);
                stand(i) + far * (stand((i + 1).min(lines.len() - 1)) - stand(i))
            }
            None => stand(0),
        };
        let last = drawn.last().map_or(0.0, |d| d.top + d.high);
        self.leant = self.leant.clamp(-at, (last - at).max(0.0));
        let above = rect.min.y + rect.height() * STANDS - at - self.leant;

        let pointer = resp.hover_pos();
        let p = ui.painter().with_clip_rect(rect);
        for (i, (line, d)) in lines.iter().zip(&drawn).enumerate() {
            let top = above + d.top;
            if top > rect.max.y || top + d.high < rect.min.y {
                continue;
            }
            let whole = Rect::from_min_size(pos2(rect.min.x, top), vec2(rect.width(), d.high));
            let over = pointer.is_some_and(|p| whole.contains(p));
            let ink = match on {
                Some(k) if k == i => theme::text(),
                Some(k) if k > i => theme::text_dim().gamma_multiply(0.55),
                _ => theme::text_dim(),
            };
            let ink = if over && on != Some(i) { theme::text() } else { ink };
            let mut y = top;
            if let Some(part) = &d.part {
                p.galley(pos2(rect.min.x + MARGIN, y), part.clone(), Color32::WHITE);
                y += part.size().y;
            }
            p.galley_with_override_text_color(pos2(rect.min.x + MARGIN, y), d.words.clone(), ink);
            if on == Some(i) && !line.text.is_empty() {
                let bar = Rect::from_min_size(pos2(rect.min.x, y), vec2(3.0, d.words.size().y));
                p.rect_filled(bar, 1.0, theme::playhead());
            }
            if live.playing && next == Some(i) && !line.set {
                let y = y + size * 0.6;
                p.text(pos2(rect.min.x + 5.0, y), Align2::LEFT_CENTER, "▸", FontId::proportional(13.0), ui.visuals().hyperlink_color);
            }
            if over && resp.clicked() {
                out.push(Intent::Live(TransientCommand::Locate { at: line.at }));
            }
        }
        let says: Vec<String> = on.map(|i| lines[i].text.clone()).into_iter().collect();
        crate::a11y::text(&resp, "The line that is sung".into(), &says.concat());
        resp.context_menu(|ui| {
            for (name, verb) in [
                ("Forget When the Lines Begin", "lyrics.clear-times"),
                ("Write in the Notepad", "view.toggle-prompter"),
            ] {
                if ui.button(name).clicked() {
                    match verb {
                        "view.toggle-prompter" => self.on = false,
                        _ => out.push(Intent::act(verb)),
                    }
                    ui.close();
                }
            }
        });
        out
    }
}

/// Left of the words: the arrow.
const MARGIN: f32 = 18.0;

fn laid(ui: &Ui, lines: &[Line], size: f32, wide: f32, (now, tempo): (MusicalTime, &TempoMap)) -> Vec<Drawn> {
    let wrap = (wide - MARGIN - 4.0).max(40.0);
    let mut top = 0.0;
    let small = (size * 0.5).clamp(11.0, 22.0);
    let lay = |text: String, size: f32, ink| ui.painter().layout(text, FontId::proportional(size), ink, wrap);
    lines
        .iter()
        .map(|l| {
            if l.part.is_some() && top > 0.0 {
                top += size * 0.5;
            }
            let part = l.part.as_ref().map(|name| {
                // Where nobody sings, how long until somebody does.
                let text = match l.text.is_empty() {
                    true => format!("{name}  ·  {}", bars(tempo, l.at.max(now.min(l.end)), l.end)),
                    false => name.clone(),
                };
                lay(text, small, ui.visuals().hyperlink_color)
            });
            let words = lay(l.text.clone(), size, Color32::PLACEHOLDER);
            let words_high = if l.text.is_empty() { 0.0 } else { words.size().y };
            let high = part.as_ref().map_or(0.0, |p| p.size().y) + words_high + size * 0.25;
            let drawn = Drawn { top, high, part, words };
            top += high;
            drawn
        })
        .collect()
}

/// How many bars there are from one to the other, the one that is on with them.
fn bars(tempo: &TempoMap, from: MusicalTime, to: MusicalTime) -> String {
    let bar = |at: MusicalTime| tempo.bar_beat_at(at).bar;
    match (to > from).then(|| bar(to - MusicalTime(1)) + 1 - bar(from)) {
        Some(1) => "1 bar".into(),
        Some(n) => format!("{n} bars"),
        None => String::new(),
    }
}
