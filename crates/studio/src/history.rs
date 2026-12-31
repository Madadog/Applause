//! **The history of the song**: every step that can be undone and every one
//! that was, by what it did, and any of them a click away.
//!
//! The song as it is stands out; above it is how it came to be, and below it,
//! dimmer, what was undone and can be done again. A click goes there in one move,
//! and so does the next one: nothing is lost by looking, until something new is
//! done, which is what ends the steps below.
//!
//! What the steps are called is [`applause_edit::steps`]'s business.

use egui::{Align, RichText, Ui};

use applause_edit::action::Value;
use applause_edit::steps::Named;
use applause_session::Session;

use crate::intent::Intent;
use crate::theme;

const ROWS: f32 = 340.0;
const WIDTH: f32 = 300.0;

/// The window, and the names of what is in it.
#[derive(Clone, Debug, Default)]
pub struct History {
    pub open: bool,
    named: Named,
    /// Where the song was when it was last drawn, to scroll to where it is.
    seen: Option<(usize, usize)>,
}

impl History {
    pub fn show(&mut self, ui: &Ui, session: &Session) -> Vec<Intent> {
        if !self.open {
            self.seen = None;
            return Vec::new();
        }
        let mut out = Vec::new();
        let mut open = true;
        let screen = ui.ctx().content_rect();
        egui::Window::new("History")
            .open(&mut open)
            .collapsible(false)
            .resizable([false, true])
            .default_width(WIDTH)
            .default_height(ROWS)
            .pivot(egui::Align2::RIGHT_TOP)
            .default_pos(screen.right_top() + egui::vec2(-24.0, 80.0))
            .show(ui.ctx(), |ui| {
                ui.set_width(WIDTH);
                out = self.steps(ui, session);
            });
        self.open = open;
        out
    }

    fn steps(&mut self, ui: &mut Ui, session: &Session) -> Vec<Intent> {
        let mut out = Vec::new();
        let (names, now) = self.named.of(session.history(), session.identity());
        let here = (now, names.len());
        let moved = self.seen != Some(here);
        self.seen = Some(here);
        let says = match (now, names.len() - now) {
            (0, 0) => "Nothing has been done yet".to_string(),
            (back, 0) => format!("{back} to undo"),
            (back, on) => format!("{back} to undo, {on} to do again"),
        };
        ui.label(RichText::new(says).small().color(theme::text_dim()));
        let tall = ui.spacing().interact_size.y;
        let mut list = egui::ScrollArea::vertical().auto_shrink([false, false]);
        if moved {
            // The song as it is, with some of both around it.
            let row = tall + ui.spacing().item_spacing.y;
            let room = ui.available_height();
            list = list.vertical_scroll_offset((now as f32 * row - room * 0.6).max(0.0));
        }
        list.show_rows(ui, tall, names.len() + 1, |ui, rows| {
            ui.with_layout(egui::Layout::top_down_justified(Align::Min), |ui| {
                for i in rows {
                    let name = match i {
                        0 => "Where it began",
                        i => &names[i - 1],
                    };
                    let mut text = RichText::new(theme::elide(name, 44));
                    if i > now {
                        text = text.color(theme::text_dim()).italics();
                    }
                    let row = ui.add_sized(
                        [ui.available_width(), tall],
                        egui::Button::selectable(i == now, text).truncate(),
                    );
                    let row = row.on_hover_text(match i {
                        i if i < now => format!("{name}\nClick to go back to right after this"),
                        i if i > now => {
                            format!("{name}\nUndone. Click to do it again, and all before it")
                        }
                        _ => format!("{name}\nThe song as it is"),
                    });
                    if row.clicked() && i != now {
                        let back = Value::Number(now as f64 - i as f64);
                        out.push(Intent::act_with("edit.undo-steps", back));
                    }
                }
            });
        });
        out
    }
}
