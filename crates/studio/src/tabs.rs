//! **The tab strip** — the open projects, along the top, when there is more
//! than one.
//!
//! One project needs no strip: the title bar and the status line name it, and
//! a row saying so again would cost every session a line of timeline. The
//! second project brings it (File > New Tab, or opening a project while one is
//! being worked on), and the strip carries a "+" from then on.
//!
//! Like the app's other windows it reads a list and returns what was
//! [asked](Asked); which project is in front, and everything that happens when
//! that changes, is [`crate::app`]'s (`app/projects.rs`).

use egui::{Align2, FontId, Pos2, Rect, Sense, Stroke, Ui, Vec2};

use crate::theme;

/// Names an open project for as long as it is open. Never reused, so a tab
/// that has gone cannot be mistaken for the one that took its place.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
pub struct TabId(pub u64);

/// One open project, as the strip shows it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Tab {
    pub id: TabId,
    pub name: String,
    /// Where it is saved, for the hover text. `None` if it never was.
    pub path: Option<String>,
    pub dirty: bool,
    /// Whether it is the project in front: the one the menus, the transport
    /// and the mixer are about.
    pub front: bool,
    /// Whether it is on screen beside the one in front, in a split view.
    pub beside: bool,
}

/// What was asked for. At most one thing a frame: there is one pointer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Asked {
    Show(TabId),
    Close(TabId),
    New,
    /// Put a tab where the `usize`th one is now.
    Move(TabId, usize),
    /// Show it beside the project in front.
    Beside(TabId),
    /// Whether projects open in tabs of their own, the other way.
    InTabs,
}

/// How tall the strip is.
pub const HEIGHT: f32 = 24.0;
/// The widest and the narrowest a tab is drawn. Between the two, the tabs
/// share the width there is.
const TAB_W: std::ops::RangeInclusive<f32> = 56.0..=200.0;
/// The room a close button takes at a tab's right end.
const CLOSE_W: f32 = 20.0;
/// The room the "+" takes at the end of the strip.
const PLUS_W: f32 = 26.0;

pub fn strip(ui: &mut Ui, tabs: &[Tab]) -> Option<Asked> {
    let mut asked = None;
    let full = ui.available_width();
    let (bar, _) = ui.allocate_exact_size(Vec2::new(full, HEIGHT), Sense::hover());
    let each = ((full - PLUS_W) / tabs.len().max(1) as f32).clamp(*TAB_W.start(), *TAB_W.end());
    let rect_of = |i: usize| {
        Rect::from_min_size(
            Pos2::new(bar.left() + each * i as f32, bar.top()),
            Vec2::new(each - 2.0, HEIGHT),
        )
    };

    for (i, tab) in tabs.iter().enumerate() {
        let rect = rect_of(i);
        let id = ui.id().with(("tab", tab.id));
        // One `interact` for the click and the drag: two would each take half.
        let resp = ui.interact(rect, id, Sense::click_and_drag());
        let close_rect = Rect::from_min_max(
            Pos2::new(rect.right() - CLOSE_W, rect.top()),
            rect.right_bottom(),
        );
        let close = ui.interact(close_rect, id.with("close"), Sense::click());

        let painter = ui.painter();
        let fill = match (tab.front, resp.hovered() || close.hovered()) {
            (true, _) => theme::row_focus(),
            (false, true) => theme::row_alt(),
            (false, false) => theme::row(),
        };
        painter.rect_filled(rect, 3.0, fill);
        if tab.front {
            painter.line_segment(
                [rect.left_top(), rect.right_top()],
                Stroke::new(2.0, theme::selected()),
            );
        } else if tab.beside {
            painter.line_segment(
                [rect.left_top(), rect.right_top()],
                Stroke::new(1.0, theme::text_dim()),
            );
        }
        let ink = match tab.front {
            true => theme::text(),
            false => theme::text_dim(),
        };
        let font = FontId::proportional(12.5);
        // Elided by measuring, because the name is the project's and may be
        // any length, in any script.
        let room = rect.width() - CLOSE_W - 12.0;
        let label = match tab.dirty {
            true => format!("• {}", tab.name),
            false => tab.name.clone(),
        };
        let mut job = egui::text::LayoutJob::simple_singleline(label, font, ink);
        job.wrap = egui::text::TextWrapping::truncate_at_width(room.max(8.0));
        let galley = ui.fonts_mut(|f| f.layout_job(job));
        let at = Pos2::new(rect.left() + 8.0, rect.center().y - galley.size().y * 0.5);
        painter.galley(at, galley, ink);
        painter.text(
            close_rect.center(),
            Align2::CENTER_CENTER,
            "×",
            FontId::proportional(14.0),
            match close.hovered() {
                true => theme::text(),
                false => theme::text_dim(),
            },
        );

        let name = tab.name.clone();
        resp.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("Tab: {name}"))
        });
        close.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("Close {name}"))
        });

        if close.clicked() || resp.middle_clicked() || close.middle_clicked() {
            asked = Some(Asked::Close(tab.id));
        } else if (resp.clicked() || resp.drag_started()) && !tab.front {
            asked = Some(Asked::Show(tab.id));
        } else if resp.dragged() {
            // It changes places as it is dragged over each neighbour, so what
            // is on screen is always what letting go would leave.
            if let Some(at) = resp.interact_pointer_pos() {
                let to = ((at.x - bar.left()) / each).floor().max(0.0) as usize;
                let to = to.min(tabs.len() - 1);
                if to != i {
                    asked = Some(Asked::Move(tab.id, to));
                }
            }
        }
        resp.context_menu(|ui| {
            if !tab.front && !tab.beside && ui.button("Open in Split").clicked() {
                asked = Some(Asked::Beside(tab.id));
            }
            if ui.button("Close Tab").clicked() {
                asked = Some(Asked::Close(tab.id));
            }
            ui.separator();
            if crate::offer::tick(ui, "Open Projects in New Tabs", "audio.projects-in-tabs") {
                asked = Some(Asked::InTabs);
            }
        });
        resp.on_hover_text(tab.path.as_deref().unwrap_or("not saved yet"));
    }

    let plus = Rect::from_min_size(
        Pos2::new(rect_of(tabs.len()).left(), bar.top()),
        Vec2::new(PLUS_W, HEIGHT),
    );
    let resp = ui.interact(plus, ui.id().with("new-tab"), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(plus, 3.0, theme::row_alt());
    }
    ui.painter().text(
        plus.center(),
        Align2::CENTER_CENTER,
        "+",
        FontId::proportional(16.0),
        theme::text(),
    );
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "New Tab"));
    if resp.on_hover_text("a new, empty project").clicked() {
        asked = Some(Asked::New);
    }
    asked
}
