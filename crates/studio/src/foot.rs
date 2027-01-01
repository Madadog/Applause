//! **The bar along the foot of the window**: what the window shows, what was
//! just done, and what the project is called.
//!
//! The roll, the mixer and the looper all come up from the bottom, so the
//! buttons for them are at the bottom, under them, and stay where they are
//! whatever is open: the same place opens one and puts it away. The browser is
//! on the left and has its buttons there ([`crate::sidebar_tabs`]).
//!
//! Every button is a View menu verb as well. They are for seeing at a glance
//! what is open, and for not having to know the menu. In a window too narrow
//! for all of them the ones that are only opened now and then are behind
//! **More**, and none is ever missing.

use egui::{Align, Layout, RichText, Ui};

use crate::app::Layout as Editor;
use crate::intent::Intent;
use crate::theme;

/// What the window is showing: which editor, and which of the panels and
/// windows that open over it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Panels {
    pub layout: Editor,
    /// The roll is in a window of its own, so the main window is the
    /// arrangement whatever `layout` says.
    pub roll_detached: bool,
    pub mixer: bool,
    pub mixer_detached: bool,
    pub looper: bool,
    pub looper_detached: bool,
    pub modulation: bool,
    pub routing: bool,
    pub graph: bool,
    pub graph_detached: bool,
    pub locations: bool,
    pub visualiser: bool,
    pub visualiser_detached: bool,
}

/// The bar, and everything it reads.
pub struct Foot<'a> {
    pub panels: Panels,
    /// What the last action said.
    pub text: &'a str,
    /// A live condition rather than a message: something is armed that cannot
    /// record, say. It is said before the last action's text and in the colour
    /// of a warning, because "nothing will be captured" outranks "moved 3
    /// notes".
    pub warning: Option<&'a str>,
    pub project: &'a str,
    pub dirty: bool,
}

/// One button: whether it is lit, what it says, what it does, what it is, and
/// the verb that puts it in a window of its own.
struct Button {
    lit: bool,
    label: &'static str,
    verb: &'static str,
    tip: &'static str,
    apart: Option<(&'static str, bool)>,
}

/// The least and the most room kept for what was just done.
const SAID: (f32, f32) = (60.0, 320.0);

impl Foot<'_> {
    pub fn show(self, ui: &mut Ui) -> Vec<Intent> {
        let mut out = Vec::new();
        ui.horizontal(|ui| {
            let whole = ui.available_width();
            // As wide with the dot as without, so that the first change of a
            // song moves nothing.
            let name =
                text_w(ui, &format!("{} •", self.project)) + 2.0 * ui.spacing().item_spacing.x;
            let said = (whole * 0.22).clamp(SAID.0, SAID.1);
            let spacing = ui.spacing().clone();
            crate::transport::tighten(ui);
            out = self.buttons(ui, whole - name - said);
            *ui.spacing_mut() = spacing;
            ui.separator();
            // One widget to the rest of the bar, however many things are said.
            ui.scope(|ui| self.said(ui, name));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let name = match self.dirty {
                    true => format!("{} •", self.project),
                    false => self.project.to_string(),
                };
                ui.label(RichText::new(name).color(theme::text_dim()));
            });
        });
        out
    }

    /// The editors, then the panels, in `room` points.
    fn buttons(&self, ui: &mut Ui, room: f32) -> Vec<Intent> {
        let mut out = Vec::new();
        let p = self.panels;
        // A popped-out roll leaves the arrangement in the main window.
        let shown = match p.roll_detached {
            true => Editor::Arrange,
            false => p.layout,
        };
        let roll = Some(("view.detach-piano", p.roll_detached));
        let editor = |of: Editor, label, verb, tip, apart| Button {
            lit: shown == of,
            label,
            verb,
            tip,
            apart,
        };
        let editors = [
            editor(
                Editor::Arrange,
                "Arrange",
                "view.editor-arrange",
                "The arrangement alone",
                None,
            ),
            editor(
                Editor::Split,
                "Split",
                "view.editor-split",
                "The arrangement, with the piano roll under it",
                roll,
            ),
            editor(
                Editor::Piano,
                "Roll",
                "view.editor-piano",
                "The piano roll alone",
                roll,
            ),
            editor(
                Editor::Score,
                "Score",
                "view.editor-score",
                "The whole song as sheet music",
                None,
            ),
        ];
        let panel = |lit, label, verb, tip, apart| Button {
            lit,
            label,
            verb,
            tip,
            apart,
        };
        let mut panels = vec![
            panel(
                p.mixer,
                "Mixer",
                "view.toggle-mixer",
                "Show or hide the mixer",
                Some(("view.detach-mixer", p.mixer_detached)),
            ),
            panel(
                p.looper,
                "Looper",
                "view.toggle-looper",
                "Play loops, record on top of them, and put them on the timeline",
                Some(("view.detach-looper", p.looper_detached)),
            ),
            panel(
                p.modulation,
                "Modulation",
                "view.toggle-modulation",
                "LFOs and macro knobs, and what each of them moves",
                None,
            ),
            panel(
                p.visualiser,
                "Visualiser",
                "view.toggle-visualiser",
                "What each track adds to the mix and each plugin does to a track, seen",
                Some(("view.detach-visualiser", p.visualiser_detached)),
            ),
            panel(
                p.routing,
                "Routing",
                "view.toggle-routing",
                "The routing matrix: every output and send",
                None,
            ),
            panel(
                p.graph,
                "Graph",
                "view.toggle-graph",
                "The routing, or one channel's chain, as boxes and wires",
                Some(("view.detach-graph", p.graph_detached)),
            ),
            panel(
                p.locations,
                "Locations",
                "view.toggle-locations",
                "The loop, the markers and the mixer scenes, listed",
                None,
            ),
        ];

        let w = |ui: &Ui, b: &Button| crate::transport::button_w(ui, b.label);
        let line = 6.0 + 2.0 * ui.spacing().item_spacing.x;
        let more = crate::transport::button_w(ui, "More");
        let all: f32 = editors.iter().chain(&panels).map(|b| w(ui, b)).sum::<f32>() + line;
        // The panels go behind More one after another, the last first, and
        // where that is not enough the editors are a menu of themselves.
        let mut hidden = Vec::new();
        let mut spare = room - all;
        while spare < 0.0 && !panels.is_empty() {
            let gone = panels.pop().expect("there is one");
            spare += w(ui, &gone);
            if hidden.is_empty() {
                spare -= more;
            }
            hidden.insert(0, gone);
        }
        let pressed = match spare < 0.0 {
            false => (editors.iter()).fold(None, |was, b| match b.show(ui, &mut out) {
                true => Some(b.verb),
                false => was,
            }),
            true => {
                let now = (editors.iter().find(|b| b.lit)).map_or("View", |b| b.label);
                let menu = ui.menu_button(now, |ui| {
                    let row = |ui: &mut Ui, b: &Button| {
                        ui.selectable_label(b.lit, b.label)
                            .on_hover_text(b.tip)
                            .clicked()
                    };
                    (editors.iter()).fold(None, |was, b| match row(ui, b) {
                        true => Some(b.verb),
                        false => was,
                    })
                });
                menu.inner.flatten()
            }
        };
        if let Some(verb) = pressed {
            // Choosing where the roll goes brings a popped-out one back.
            if p.roll_detached {
                out.push(Intent::act("view.detach-piano"));
            }
            out.push(Intent::act(verb));
        }
        ui.separator();
        for b in &panels {
            if b.show(ui, &mut out) {
                out.push(Intent::act(b.verb));
            }
        }
        if !hidden.is_empty() {
            // Lit where one of what is in it is open.
            let lit = hidden.iter().any(|b| b.lit);
            let button = egui::Button::selectable(lit, "More");
            egui::containers::menu::MenuButton::from_button(button).ui(ui, |ui| {
                for b in &hidden {
                    if ui
                        .selectable_label(b.lit, b.label)
                        .on_hover_text(b.tip)
                        .clicked()
                    {
                        out.push(Intent::act(b.verb));
                        ui.close();
                    }
                }
            });
        }
        out
    }

    /// What is wrong, and what was just done, in what is left before the
    /// project's name, which keeps its place: cut short where there is no room.
    fn said(&self, ui: &mut Ui, name: f32) {
        let room = ui.available_width() - name;
        let from = ui.cursor().min.x;
        // While something is dragged, what can be held is what there is to say.
        let holds = crate::hold::said(ui.ctx());
        let line = |ui: &mut Ui, text: &str, ink| {
            let left = (room - (ui.cursor().min.x - from)).max(0.0);
            let label = egui::Label::new(RichText::new(text).color(ink));
            match text_w(ui, text) <= left {
                true => ui.add(label),
                false => {
                    let size = egui::vec2(left, ui.available_height());
                    let cut = |ui: &mut Ui| ui.add(label.truncate());
                    ui.allocate_ui(size, cut).inner.on_hover_text(text)
                }
            };
        };
        for held in &holds {
            line(ui, &held.words, crate::hold::ink(held));
        }
        if !holds.is_empty() {
            return;
        }
        // What was just done is said beside a warning, which can stand for as
        // long as a track is armed.
        if let Some(w) = self.warning {
            line(ui, w, theme::arm_on());
        }
        if self.warning.is_none() || !self.text.is_empty() {
            line(ui, self.text, theme::text_dim());
        }
    }
}

impl Button {
    /// Draw it, and say whether it was clicked. Its menu says where it opens.
    fn show(&self, ui: &mut Ui, out: &mut Vec<Intent>) -> bool {
        let tip = match self.apart {
            Some(_) => format!("{}\nRight-click: in a window of its own", self.tip),
            None => self.tip.to_string(),
        };
        let resp = ui.selectable_label(self.lit, self.label).on_hover_text(tip);
        if let Some((verb, on)) = self.apart {
            resp.context_menu(|ui| {
                if ui.selectable_label(on, "In Its Own Window").clicked() {
                    out.push(Intent::act(verb));
                    ui.close();
                }
            });
        }
        resp.clicked()
    }
}

/// How wide a line of ordinary text is.
fn text_w(ui: &Ui, text: &str) -> f32 {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let laid = ui
        .painter()
        .layout_no_wrap(text.into(), font, theme::text());
    laid.size().x
}
