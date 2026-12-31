//! **Which pane is being drawn**, for the widgets that name themselves.
//!
//! Most of a timeline's widgets have *absolute* ids — `(track, index)` names a
//! strip's chip wherever it is drawn, and a test can ask for it without
//! knowing the layout. With two projects side by side that stops being a name:
//! both have a track 1, egui sees one widget in two places, and a press on one
//! presses the other. So an absolute id inside a pane is made by [`id`], which
//! adds the project to it.
//!
//! Only while the view is split. With one project on screen the ids are what
//! they always were, whichever tab it is.
//!
//! The project is in the id rather than the pane's side, and rather than
//! whether it has the focus: a press on the other pane puts that project in
//! front *during* the press, and the click has to land on the widget the press
//! began on.
//!
//! Set for the length of a draw by [`draw_as`], on this thread, because every
//! function that makes an id would otherwise take the pane as an argument and
//! hand it to every function it calls.

use std::cell::Cell;
use std::fmt::Debug;
use std::hash::Hash;

use crate::tabs::TabId;

thread_local! {
    static PANE: Cell<Option<TabId>> = const { Cell::new(None) };
}

/// An absolute widget id, as the pane being drawn names it.
pub fn id(name: impl Hash + Debug) -> egui::Id {
    let id = egui::Id::new(name);
    match PANE.get() {
        None => id,
        Some(project) => id.with(("pane", project)),
    }
}

/// Run `f` with [`id`] naming things for `project`'s pane — or, with `None`,
/// for a window that is not split.
pub fn draw_as<R>(project: Option<TabId>, f: impl FnOnce() -> R) -> R {
    // Put back on the way out of a panic too, so that one test failing inside
    // a draw does not change the ids the next one on its thread sees.
    struct Back(Option<TabId>);
    impl Drop for Back {
        fn drop(&mut self) {
            PANE.set(self.0);
        }
    }
    let _back = Back(PANE.replace(project));
    f()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_panes_name_the_same_thing_apart_and_one_window_names_it_plainly() {
        let name = ("strip-chip", 1);
        assert_eq!(id(name), egui::Id::new(name));
        let a = draw_as(Some(TabId(0)), || id(name));
        let b = draw_as(Some(TabId(1)), || id(name));
        assert_ne!(a, b);
        assert_ne!(a, id(name), "nor is either the mixer's");
        assert_eq!(id(name), egui::Id::new(name), "and it is put back");
    }

    /// Whatever is drawn in a pane must name itself through [`id`]. The files
    /// that are, read for an absolute id made any other way.
    #[test]
    fn nothing_drawn_in_a_pane_makes_an_absolute_id_of_its_own() {
        let drawn = [
            ("arrange.rs", include_str!("arrange.rs")),
            ("auto.rs", include_str!("auto.rs")),
            ("piano.rs", include_str!("piano.rs")),
            ("rename.rs", include_str!("rename.rs")),
            ("rows.rs", include_str!("rows.rs")),
            ("sections_lane.rs", include_str!("sections_lane.rs")),
            ("sheet/hand.rs", include_str!("sheet/hand.rs")),
            ("sheet/mod.rs", include_str!("sheet/mod.rs")),
            ("sheet/paint.rs", include_str!("sheet/paint.rs")),
            ("sheet/tools.rs", include_str!("sheet/tools.rs")),
            ("takes.rs", include_str!("takes.rs")),
            ("tempo_lane.rs", include_str!("tempo_lane.rs")),
        ];
        // One of each in the program, whatever is on screen.
        let shared = ["roll-last-length", "lane-readout"];
        for (file, source) in drawn {
            for (n, line) in source.lines().enumerate() {
                // Not `LayerId::new(`, which only says what to draw over.
                let makes = line.match_indices("Id::new(").any(|(at, _)| {
                    !line[..at].ends_with(|c: char| c.is_alphanumeric())
                        && !line.trim_start().starts_with("//")
                });
                assert!(
                    !makes || shared.iter().any(|s| line.contains(s)),
                    "{file}:{}: {} — use `pane::id`",
                    n + 1,
                    line.trim()
                );
            }
        }
    }
}
