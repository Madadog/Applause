//! **Files let go over a plugin's window**, from the sidebar or from outside.
//!
//! A drag from the sidebar belongs to the window it began in: that one hears
//! where the pointer is and that it was let go, whichever window it is over by
//! then. So a target in another window works out where the pointer is on the
//! screen, and says every frame where it is itself ([`target`]), for what lies
//! under it to leave alone ([`covered`]). Where a compositor does not say where
//! windows are, a drag reaches only the window it began in.
//!
//! Files from outside are brought in the same way ([`crate::arrivals`]). Where the system
//! will not say where the pointer is, they are whoever's asks first.

use std::path::PathBuf;

use egui::{Context, Id, Pos2, Rect, Ui, ViewportId};

use crate::sidebar::{self, Dragged};

/// Files over a target, or let go on it.
pub struct Over {
    pub paths: Vec<PathBuf>,
    /// Where, as the target's own window counts.
    pub at: Pos2,
    /// They have been let go, and are the target's now.
    pub dropped: bool,
}

fn key() -> Id {
    Id::new("where files can be dropped in plugins' windows")
}

/// Where a window is on the screen, or nowhere.
fn corner(ctx: &Context, of: ViewportId) -> Option<egui::Vec2> {
    let rect = ctx.input_for(of, |i| i.viewport().inner_rect);
    rect.map(|r| r.min.to_vec2())
}

/// Where the pointer that is dragging something is, as the window `ui` is in
/// counts.
fn pointer(ui: &Ui) -> Option<Pos2> {
    let here = ui.ctx().viewport_id();
    let own = ui.input(|i| i.pointer.latest_pos());
    if here == ViewportId::ROOT {
        return own;
    }
    let at = ui
        .ctx()
        .input_for(ViewportId::ROOT, |i| i.pointer.latest_pos());
    let (from, to) = (corner(ui.ctx(), ViewportId::ROOT), corner(ui.ctx(), here));
    match (at, from, to) {
        (Some(at), Some(from), Some(to)) => Some(at + from - to),
        _ => own,
    }
}

/// Take what is over `rect` or let go on it, if `wants` it. To be asked every
/// frame the target is there.
pub fn target(ui: &Ui, rect: Rect, wants: &dyn Fn(&std::path::Path) -> bool) -> Option<Over> {
    let ctx = ui.ctx();
    let now = ctx.cumulative_pass_nr();
    let here = ctx.viewport_id();
    ctx.data_mut(|d| {
        let all: &mut Vec<(ViewportId, Rect, u64)> = d.get_temp_mut_or_default(key());
        all.retain(|(v, r, n)| n + 2 > now && (*v, *r) != (here, rect));
        all.push((here, rect, now));
    });
    if let Some(over) = outside(ui, rect, wants) {
        return Some(over);
    }
    let dragged = sidebar::dragging(ctx)?;
    let all = match &*dragged {
        Dragged::File { path, .. } => std::slice::from_ref(path),
        Dragged::Files(all) => &all[..],
        _ => return None,
    };
    let at = pointer(ui).filter(|p| rect.contains(*p))?;
    let paths: Vec<PathBuf> = all.iter().filter(|p| wants(p)).cloned().collect();
    if paths.is_empty() {
        return None;
    }
    let let_go = |v| ctx.input_for(v, |i| i.pointer.any_released());
    let dropped = let_go(ViewportId::ROOT) || let_go(here);
    if dropped {
        egui::DragAndDrop::clear_payload(ctx);
        crate::arrivals::taken(ctx);
    } else {
        ctx.set_cursor_icon(egui::CursorIcon::Copy);
    }
    Some(Over {
        paths,
        at,
        dropped,
    })
}

/// The same for files from another program.
fn outside(ui: &Ui, rect: Rect, wants: &dyn Fn(&std::path::Path) -> bool) -> Option<Over> {
    let at = ui.input(|i| i.pointer.latest_pos());
    if at.is_some_and(|p| !rect.contains(p)) {
        return None;
    }
    let at = at.unwrap_or(rect.center());
    let (hovered, dropped) = ui.input(|i| {
        let some = |p: &Option<PathBuf>| p.clone().filter(|p| wants(p));
        let hovered: Vec<PathBuf> = i
            .raw
            .hovered_files
            .iter()
            .filter_map(|f| some(&f.path))
            .collect();
        let dropped: Vec<PathBuf> = i
            .raw
            .dropped_files
            .iter()
            .filter_map(|f| some(&f.path))
            .collect();
        (hovered, dropped)
    });
    if !dropped.is_empty() {
        // Nobody else's now.
        ui.input_mut(|i| i.raw.dropped_files.clear());
        return Some(Over {
            paths: dropped,
            at,
            dropped: true,
        });
    }
    (!hovered.is_empty()).then_some(Over {
        paths: hovered,
        at,
        dropped: false,
    })
}

/// Whether a plugin's window that takes files is over `at` in this one.
pub fn covered(ui: &Ui, at: Pos2) -> bool {
    let ctx = ui.ctx();
    let now = ctx.cumulative_pass_nr();
    let here = ctx.viewport_id();
    let all: Vec<(ViewportId, Rect, u64)> = ctx.data(|d| d.get_temp(key())).unwrap_or_default();
    all.iter().filter(|a| a.2 + 3 > now).any(|(v, rect, _)| {
        if *v == here {
            return rect.contains(at);
        }
        match (corner(ctx, here), corner(ctx, *v)) {
            (Some(from), Some(to)) => rect.contains(at + from - to),
            _ => false,
        }
    })
}
