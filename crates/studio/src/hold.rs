//! **What can be held while something is dragged**, said while it is.
//!
//! Three keys do the same wherever a thing is dragged: Alt lets go of the grid,
//! Shift leaves the thing where it is and drags a copy, and Ctrl is what else
//! that thing can do. The hand is busy when that is wanted, so it is said along
//! the foot of the window for as long as the button is down, with the key that
//! is held lit. A window of its own has no foot, and says it in the corner of
//! what is being edited.

use egui::{pos2, vec2, Context, FontId, Id, Rect, Ui};

use crate::theme;

/// A key that changes what a drag does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    Alt,
    Shift,
    Ctrl,
}

impl Key {
    /// What it is called, as the menus call it.
    fn name(self) -> &'static str {
        match self {
            Key::Alt => "Alt",
            Key::Shift => "Shift",
            Key::Ctrl => "Ctrl",
        }
    }

    fn is_down(self, ctx: &Context) -> bool {
        let mods = ctx.input(|i| i.modifiers);
        match self {
            Key::Alt => mods.alt,
            Key::Shift => mods.shift,
            Key::Ctrl => mods.command,
        }
    }
}

/// A key, and what it does to the drag it is said about.
pub type Held = (Key, &'static str);

/// Alt, which means this everywhere.
pub const FREE: Held = (Key::Alt, "off the grid");
/// Shift, on what can be copied.
pub const COPY: Held = (Key::Shift, "copy");

/// One of them as it is written, and whether the key is down.
#[derive(Clone, PartialEq, Debug)]
pub struct Said {
    pub words: String,
    pub on: bool,
}

#[derive(Clone, Default)]
struct Line {
    pass: u64,
    said: Vec<Said>,
}

fn line_id() -> Id {
    Id::new("held-while-dragging")
}

/// Say what can be held, this frame, about a drag in `canvas`.
pub fn say(ui: &Ui, canvas: Rect, keys: &[Held]) {
    let ctx = ui.ctx();
    let said: Vec<Said> = (keys.iter())
        .map(|(key, does)| Said {
            words: format!("{}: {does}", key.name()),
            on: key.is_down(ctx),
        })
        .collect();
    if ctx.viewport_id() != egui::ViewportId::ROOT {
        return plate(ui, canvas, &said);
    }
    let pass = ctx.cumulative_pass_nr();
    let line = Line { pass, said };
    let was = ctx.data_mut(|d| {
        std::mem::replace(d.get_temp_mut_or_default::<Line>(line_id()), line.clone())
    });
    // The foot is drawn before what is dragged, so it says this a frame later.
    if was.said != line.said || was.pass + 1 < pass {
        ctx.request_repaint();
    }
}

/// What was said in the frame before this one: what the foot of the window
/// writes. Nothing, once whatever was dragged has been let go of.
pub fn said(ctx: &Context) -> Vec<Said> {
    let line: Line = ctx.data(|d| d.get_temp(line_id())).unwrap_or_default();
    match line.pass + 1 >= ctx.cumulative_pass_nr() {
        true => line.said,
        false => Vec::new(),
    }
}

/// Ask for one more frame if the foot has written something that has not been
/// said again since, so that it does not stay there.
pub fn settle(ctx: &Context) {
    let line: Line = ctx.data(|d| d.get_temp(line_id())).unwrap_or_default();
    if !line.said.is_empty() && line.pass + 1 == ctx.cumulative_pass_nr() {
        ctx.request_repaint();
    }
}

/// The ink of one of them.
pub fn ink(said: &Said) -> egui::Color32 {
    match said.on {
        true => theme::selected(),
        false => theme::text_dim(),
    }
}

/// All of them on a plate in the lower left corner of `canvas`.
fn plate(ui: &Ui, canvas: Rect, said: &[Said]) {
    let p = ui.painter_at(canvas);
    let mut job = egui::text::LayoutJob::default();
    for s in said {
        let gap = if job.is_empty() { 0.0 } else { 12.0 };
        let format = egui::TextFormat::simple(FontId::proportional(11.0), ink(s));
        job.append(&s.words, gap, format);
    }
    let g = p.layout_job(job);
    let at = pos2(canvas.min.x + 8.0, canvas.max.y - g.size().y - 7.0);
    p.rect_filled(
        Rect::from_min_size(at, g.size()).expand2(vec2(5.0, 3.0)),
        3.0,
        theme::void(),
    );
    p.galley(at, g, theme::text());
}
