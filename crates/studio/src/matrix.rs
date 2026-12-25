//! **The routing matrix** — where every track's signal goes, in one picture.
//!
//! Every track's output and every aux send, in one grid, so the shape of the
//! mix — which tracks feed which bus — can be seen and edited at once.
//!
//! # One grid, two relations, one control each
//!
//! A track has exactly one main output and any number of sends: two relations
//! over the same pairs, and a click that sometimes meant one and sometimes the
//! other would be untrustworthy. So:
//!
//! * **The grid shows both and edits sends.** A click makes or breaks a send; a
//!   drag on one is its level. The output is drawn as a filled cell so the
//!   picture is complete, and it is not clickable there.
//! * **The output is moved from the row's own button**, which names its
//!   destination in words and lists the legal ones. One control, always in the
//!   same place, whatever the grid is scrolled to.
//!
//! # Greying is the model's answer, not a guess
//!
//! A cell that would close a feedback loop is drawn as impossible and refuses
//! the click. What counts as a loop is [`Document::reaches`] — the same test
//! the command uses, asked before the click instead of after, and held to the
//! commands' behaviour by an exhaustive test in `applause_model::routing`. So
//! the grid never offers a connection it would then refuse.
//!
//! # Culled on both axes
//!
//! Fifty tracks is fifty-one columns and fifty rows: 2550 cells, more
//! interactive widgets than a frame can afford. Every cell is a fixed size, so
//! which ones are on screen is arithmetic, via `show_viewport`.

use egui::{pos2, vec2, Align2, FontId, Rect, Sense, Stroke, Ui};

use applause_edit::Selection;
use applause_model::automation::{GAIN_MAX, GAIN_MIN};
use applause_model::document::Document;
use applause_model::ids::TrackId;
use applause_model::routing::{Route, RoutingCommand};

use crate::intent::Intent;
use crate::theme;

/// One cell's size. Wide enough for `-12.0`, tall enough to hit.
pub const CELL_W: f32 = 48.0;
pub const CELL_H: f32 = 22.0;
/// The row headers: the track's name, and the button that moves its output.
pub const HEADER_W: f32 = 190.0;
/// The column headers.
const HEADER_H: f32 = 22.0;
/// How much of a row header the output button takes, on its right.
const ROUTE_W: f32 = 76.0;
/// The level a new send is made at: unity, not silence, which would sound like
/// a bug.
const NEW_SEND_DB: f32 = 0.0;
/// dB per point of vertical drag. A cell is too short for an absolute level,
/// so a drag is relative, like a send knob.
const DB_PER_POINT: f32 = -0.35;

/// The key above the grid: how tall a line of it is.
pub const LEGEND_H: f32 = 20.0;

/// A track's output, as a cell shows it.
fn paint_output(p: &egui::Painter, inner: Rect) {
    p.rect_filled(inner, 2.0, theme::slot_fx());
    p.circle_filled(inner.center(), 3.0, theme::lane_curve());
}

/// A send at `level_db`, as a cell shows it.
fn paint_send(p: &egui::Painter, inner: Rect, level_db: f32, pre: bool) {
    p.rect_filled(inner, 2.0, theme::clip_audio().gamma_multiply(0.55));
    p.rect_stroke(
        inner,
        2.0,
        Stroke::new(1.0, theme::clip_audio()),
        egui::StrokeKind::Inside,
    );
    p.text(
        inner.center(),
        Align2::CENTER_CENTER,
        format!("{level_db:.1}"),
        FontId::proportional(9.0),
        theme::text(),
    );
    if pre {
        // Pre-fader is a different signal, not a different level, so it gets a
        // mark rather than a shade of the same one.
        p.line_segment(
            [
                inner.left_top(),
                inner.left_top() + vec2(0.0, inner.height()),
            ],
            Stroke::new(2.0, theme::mode_armed()),
        );
    }
}

/// What one cell of the grid is.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Cell {
    /// A send, at this level.
    Send { level_db: f32, pre: bool },
    /// Nothing here yet, and a click would make a send.
    Free,
    /// Nothing can go here.
    No(Why),
}

/// Why a cell refuses, so the hover text can say which.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Why {
    /// A track's own column.
    Itself,
    /// The master bus takes no sends — it is where everything ends up, and a
    /// send to it would be a second copy of the signal at a different level.
    Master,
    /// The signal already comes back from there.
    Feedback,
}

/// Whether signal may flow from `src` into `dest` at all. The same question
/// for a route and for a send — to the engine they are the same edge — so one
/// function serves the grid and the output button.
pub fn possible(doc: &Document, src: TrackId, dest: Route) -> bool {
    match dest {
        Route::Master => true,
        Route::Track(d) => d != src && !doc.reaches(d, src),
    }
}

/// What the cell at `(src, dest)` holds.
pub fn cell(doc: &Document, src: TrackId, dest: Route) -> Cell {
    let Route::Track(d) = dest else {
        return Cell::No(Why::Master);
    };
    if let Some(send) = doc
        .track(src)
        .and_then(|t| t.sends.iter().find(|s| s.dest == d))
    {
        return Cell::Send {
            level_db: send.level_db,
            pre: send.pre,
        };
    }
    match (d == src, possible(doc, src, dest)) {
        (true, _) => Cell::No(Why::Itself),
        (_, false) => Cell::No(Why::Feedback),
        _ => Cell::Free,
    }
}

/// The key to the grid, drawn with the cells' own paint so it cannot come to
/// describe a different picture.
///
/// The grid said nothing about itself: a dot, a number and a hole, and the
/// difference between "this track's output" and "a send" is the whole of what
/// it shows. Hover text explained a cell once you were on it; this says what
/// you are looking at before you are.
fn legend(ui: &mut Ui) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        ui.set_height(LEGEND_H);
        let word = |ui: &mut Ui, text: &str| {
            ui.label(
                egui::RichText::new(text)
                    .size(10.0)
                    .color(theme::text_dim()),
            );
        };
        let sample = |ui: &mut Ui| {
            let (at, _) = ui.allocate_exact_size(vec2(30.0, CELL_H - 6.0), Sense::hover());
            (ui.painter().clone(), at)
        };
        let (p, at) = sample(ui);
        paint_output(&p, at);
        word(ui, "where a track's output goes");
        ui.add_space(8.0);
        let (p, at) = sample(ui);
        paint_send(&p, at, NEW_SEND_DB, false);
        word(
            ui,
            "a send: click an empty cell to make one, drag for its level, click to remove",
        );
        ui.add_space(8.0);
        let (p, at) = sample(ui);
        p.rect_filled(at, 0.0, theme::void());
        p.rect_stroke(
            at,
            0.0,
            Stroke::new(1.0, theme::grid()),
            egui::StrokeKind::Inside,
        );
        word(ui, "cannot go there");
    });
}

/// Everything the matrix reads.
pub struct Matrix<'a> {
    pub doc: &'a Document,
    /// The selected track's row and column are lit.
    pub sel: &'a Selection,
}

/// A level drag in progress: where it has got to, and whether it has opened an
/// undo entry yet.
///
/// The running value is **kept here unclamped**, so a drag is reversible:
/// pulling a send past −60 dB and back returns it to where it started. The
/// clamp happens on the way out.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
struct Drag {
    opened: bool,
    db: f32,
}

impl Matrix<'_> {
    /// The whole grid's size, headers included. Measured from
    /// `columns`, so the space the scroll area reserves and the columns
    /// drawn cannot disagree.
    pub fn size(&self) -> egui::Vec2 {
        let cols = self.columns().len() as f32;
        vec2(
            HEADER_W + cols * CELL_W,
            HEADER_H + self.doc.tracks.len() as f32 * CELL_H,
        )
    }

    /// Every destination, in column order: the master bus, then every track.
    /// Master is a column even though nothing can *send* there, so a track
    /// routed to master has somewhere to show it.
    fn columns(&self) -> Vec<Route> {
        std::iter::once(Route::Master)
            .chain(self.doc.tracks.iter().map(|t| Route::Track(t.id)))
            .collect()
    }

    pub fn show(self, ui: &mut Ui) -> Vec<Intent> {
        let mut out = Vec::new();
        if self.doc.tracks.is_empty() {
            ui.label(egui::RichText::new("no tracks to route yet").color(theme::text_dim()));
            return out;
        }
        let columns = self.columns();
        legend(ui);
        egui::ScrollArea::both().show_viewport(ui, |ui, viewport| {
            let (rect, _) = ui.allocate_exact_size(self.size(), Sense::hover());
            let origin = rect.min;

            // Which rows and columns the window is over. Arithmetic rather than
            // a loop over the document: see the module note.
            let rows = self.doc.tracks.len();
            let first_row = ((viewport.min.y - HEADER_H) / CELL_H).floor().max(0.0) as usize;
            let last_row = (((viewport.max.y - HEADER_H) / CELL_H).ceil() as usize + 1).min(rows);
            let first_col = ((viewport.min.x - HEADER_W) / CELL_W).floor().max(0.0) as usize;
            let last_col =
                (((viewport.max.x - HEADER_W) / CELL_W).ceil() as usize + 1).min(columns.len());
            let first_row = first_row.min(rows);
            let first_col = first_col.min(columns.len());

            let lead = self.sel.tracks().lead();
            let hover = ui.ctx().pointer_latest_pos();

            let p = ui.painter_at(rect);
            p.rect_filled(rect, 0.0, theme::void());

            // The corner labels the column of output buttons under it.
            p.text(
                pos2(origin.x + HEADER_W - 6.0, origin.y + HEADER_H * 0.5),
                Align2::RIGHT_CENTER,
                "output",
                FontId::proportional(9.0),
                theme::text_dim(),
            );

            // Column headers.
            for (c, dest) in columns.iter().enumerate().take(last_col).skip(first_col) {
                let x = origin.x + HEADER_W + c as f32 * CELL_W;
                let at = Rect::from_min_size(pos2(x, origin.y), vec2(CELL_W, HEADER_H));
                let lit = matches!(dest, Route::Track(id) if Some(*id) == lead);
                if lit {
                    p.rect_filled(at, 0.0, theme::row_focus());
                }
                p.text(
                    at.center(),
                    Align2::CENTER_CENTER,
                    theme::elide(&self.name(*dest), 7),
                    FontId::proportional(9.0),
                    if lit {
                        theme::text()
                    } else {
                        theme::text_dim()
                    },
                );
            }

            for (r, track) in self
                .doc
                .tracks
                .iter()
                .enumerate()
                .take(last_row)
                .skip(first_row)
            {
                let y = origin.y + HEADER_H + r as f32 * CELL_H;
                let row = Rect::from_min_size(
                    pos2(origin.x, y),
                    vec2(HEADER_W + columns.len() as f32 * CELL_W, CELL_H),
                );
                let lit = Some(track.id) == lead;
                p.rect_filled(
                    row,
                    0.0,
                    match (lit, r % 2 == 0) {
                        (true, _) => theme::row_focus(),
                        (_, true) => theme::row(),
                        _ => theme::row_alt(),
                    },
                );

                let header = Rect::from_min_size(pos2(origin.x, y), vec2(HEADER_W, CELL_H));
                out.extend(self.row_header(ui, &p, header, track.id));

                for (c, dest) in columns.iter().enumerate().take(last_col).skip(first_col) {
                    let x = origin.x + HEADER_W + c as f32 * CELL_W;
                    let at = Rect::from_min_size(pos2(x, y), vec2(CELL_W, CELL_H));
                    let under = hover.is_some_and(|h| at.contains(h));
                    out.extend(self.cell_at(ui, &p, at, track.id, *dest, under));
                }
            }
        });
        out
    }

    /// One cell: what is there, and what the pointer did to it.
    fn cell_at(
        &self,
        ui: &Ui,
        p: &egui::Painter,
        at: Rect,
        src: TrackId,
        dest: Route,
        under: bool,
    ) -> Vec<Intent> {
        let mut out = Vec::new();
        let state = cell(self.doc, src, dest);
        let routed = self.doc.track(src).is_some_and(|t| t.route == dest);
        let inner = at.shrink(2.0);

        // The output, first and underneath: a track can route *and* send to the
        // same bus, and both facts have to survive being drawn together.
        if routed {
            paint_output(p, inner);
        }
        match state {
            Cell::Send { level_db, pre } => paint_send(p, inner, level_db, pre),
            // Opaque, not a wash over the row, so a cell that can hold nothing
            // looks like a hole rather than an empty cell.
            Cell::No(_) if !routed => {
                p.rect_filled(inner, 0.0, theme::void());
            }
            _ => {}
        }
        p.line_segment(
            [at.right_top(), at.right_bottom()],
            Stroke::new(1.0, theme::grid()),
        );

        // A cell that can hold nothing is not a widget: no hover highlight, no
        // click, no menu. Its hover text still says why.
        let id = cell_id(src, dest);
        if let Cell::No(why) = state {
            let resp = ui.interact(at, id, Sense::hover());
            resp.on_hover_text(match why {
                Why::Itself => "a track cannot send to itself",
                Why::Master => "the master bus takes no sends — everything arrives there already",
                Why::Feedback => "that would feed back: the signal already comes from there",
            });
            return out;
        }

        let resp = ui.interact(at, id, Sense::click_and_drag());
        if under && !resp.dragged() {
            p.rect_stroke(
                at,
                0.0,
                Stroke::new(1.0, theme::selected()),
                egui::StrokeKind::Inside,
            );
        }
        let Route::Track(d) = dest else { return out };

        match state {
            Cell::Free => {
                if resp.clicked() {
                    out.push(Intent::Command(vec![RoutingCommand::AddSend {
                        id: src,
                        dest: d,
                        level_db: NEW_SEND_DB,
                        pre: false,
                    }
                    .into()]));
                }
                resp.on_hover_text(format!(
                    "send {} to {}",
                    self.name(Route::Track(src)),
                    self.name(dest)
                ));
            }
            Cell::Send { level_db, pre } => {
                // Click removes, drag sets the level (`clicked` excludes
                // drags).
                if resp.clicked() {
                    out.push(Intent::Command(vec![RoutingCommand::RemoveSend {
                        id: src,
                        dest: d,
                    }
                    .into()]));
                }
                self.drag(
                    ui,
                    &resp,
                    id,
                    level_db,
                    |db| {
                        RoutingCommand::SetSendLevel {
                            id: src,
                            dest: d,
                            level_db: db,
                        }
                        .into()
                    },
                    &mut out,
                );

                let mut menu = Vec::new();
                resp.context_menu(|ui| {
                    if ui
                        .button(if pre { "Post-fader" } else { "Pre-fader" })
                        .clicked()
                    {
                        menu.push(Intent::Command(vec![RoutingCommand::SetSendPre {
                            id: src,
                            dest: d,
                            pre: !pre,
                        }
                        .into()]));
                        ui.close();
                    }
                    if ui.button("Unity").clicked() {
                        menu.push(Intent::Command(vec![RoutingCommand::SetSendLevel {
                            id: src,
                            dest: d,
                            level_db: 0.0,
                        }
                        .into()]));
                        ui.close();
                    }
                    if ui.button("Remove").clicked() {
                        menu.push(Intent::Command(vec![RoutingCommand::RemoveSend {
                            id: src,
                            dest: d,
                        }
                        .into()]));
                        ui.close();
                    }
                });
                out.extend(menu);
            }
            // Returned above.
            Cell::No(_) => {}
        }
        out
    }

    /// A row's name, and the button that moves its output. Painted, with an id
    /// this file chose ([`route_id`]), so a test can find the button.
    fn row_header(&self, ui: &mut Ui, p: &egui::Painter, at: Rect, src: TrackId) -> Vec<Intent> {
        let mut out = Vec::new();
        let Some(track) = self.doc.track(src) else {
            return out;
        };
        p.text(
            pos2(at.min.x + 8.0, at.center().y),
            Align2::LEFT_CENTER,
            theme::elide(&track.name, 14),
            FontId::proportional(11.0),
            theme::text(),
        );

        let button = Rect::from_min_max(
            pos2(at.max.x - ROUTE_W - 4.0, at.min.y + 2.0),
            at.max - vec2(4.0, 2.0),
        );
        let resp = ui.interact(button, route_id(src), Sense::click());
        p.rect_filled(
            button,
            3.0,
            if resp.hovered() {
                theme::row_focus()
            } else {
                theme::slot()
            },
        );
        p.text(
            button.center(),
            Align2::CENTER_CENTER,
            theme::elide(&self.name(track.route), 10),
            FontId::proportional(10.0),
            theme::text(),
        );
        let resp = resp.on_hover_text("where this track's output goes");

        egui::Popup::menu(&resp).show(|ui| {
            for dest in self.columns() {
                let here = track.route == dest;
                // The current one is in the list and disabled rather than
                // missing, so the entries never move.
                let label = match here {
                    true => format!("[{}]", self.name(dest)),
                    false => format!(" {} ", self.name(dest)),
                };
                if ui
                    .add_enabled(
                        !here && possible(self.doc, src, dest),
                        egui::Button::new(label),
                    )
                    .clicked()
                {
                    out.push(Intent::Command(vec![RoutingCommand::SetRoute {
                        id: src,
                        route: dest,
                    }
                    .into()]));
                    ui.close();
                }
            }
        });
        out
    }

    /// The level drag: relative, and one undo entry however many frames it
    /// takes. See [`crate::intent`] — open with `Command`, continue with
    /// `Amend`.
    fn drag(
        &self,
        ui: &Ui,
        resp: &egui::Response,
        id: egui::Id,
        from_db: f32,
        value: impl Fn(f32) -> applause_model::document::Command,
        out: &mut Vec<Intent>,
    ) {
        if resp.drag_started() {
            ui.data_mut(|d| {
                d.insert_temp(
                    id,
                    Drag {
                        opened: false,
                        db: from_db,
                    },
                )
            });
        }
        if !resp.dragged() {
            if resp.drag_stopped() {
                ui.data_mut(|d| d.remove_temp::<Drag>(id));
            }
            return;
        }
        let mut drag = ui.data(|d| d.get_temp::<Drag>(id)).unwrap_or(Drag {
            opened: false,
            db: from_db,
        });
        drag.db += resp.drag_delta().y * DB_PER_POINT;
        let cmd = value(drag.db.clamp(GAIN_MIN as f32, GAIN_MAX as f32));
        let opened = std::mem::replace(&mut drag.opened, true);
        ui.data_mut(|d| d.insert_temp(id, drag));
        out.push(match opened {
            true => Intent::Amend(vec![cmd]),
            false => Intent::Command(vec![cmd]),
        });
    }

    fn name(&self, dest: Route) -> String {
        match dest {
            Route::Master => "Master".into(),
            Route::Track(id) => self
                .doc
                .track(id)
                .map_or_else(|| format!("track {id}"), |t| t.name.clone()),
        }
    }
}

/// The grid cell for one source and destination, as a widget id. Absolute
/// rather than derived from the parent `Ui`, like [`crate::rack::slot_id`], so
/// a test can find a cell by asking egui where it was drawn.
pub fn cell_id(src: TrackId, dest: Route) -> egui::Id {
    egui::Id::new(("matrix-cell", src.get(), key(dest)))
}

/// The button that moves a track's output.
pub fn route_id(src: TrackId) -> egui::Id {
    egui::Id::new(("matrix-route", src.get()))
}

/// A stable per-column key for widget ids. The *column index* would move every
/// id when a track is added, and egui state would end up on the wrong cell.
fn key(dest: Route) -> u64 {
    match dest {
        Route::Master => 0,
        Route::Track(id) => id.get() + 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_model::track::{TrackCommand, TrackKind};

    fn doc(n: u64) -> Document {
        let mut d = Document::default();
        for i in 1..=n {
            d.apply(TrackCommand::Add {
                id: TrackId(i),
                kind: TrackKind::Audio,
                name: format!("t{i}"),
            });
        }
        d
    }

    #[test]
    fn a_cell_says_what_is_there_and_what_could_be() {
        let mut d = doc(3);
        let (a, b) = (TrackId(1), TrackId(2));
        assert_eq!(cell(&d, a, Route::Track(b)), Cell::Free);
        assert_eq!(cell(&d, a, Route::Track(a)), Cell::No(Why::Itself));
        assert_eq!(cell(&d, a, Route::Master), Cell::No(Why::Master));
        // The output button asks the same function, so it refuses the same
        // thing.
        assert!(!possible(&d, a, Route::Track(a)));

        d.apply(RoutingCommand::AddSend {
            id: a,
            dest: b,
            level_db: -6.0,
            pre: true,
        });
        assert_eq!(
            cell(&d, a, Route::Track(b)),
            Cell::Send {
                level_db: -6.0,
                pre: true
            }
        );
    }

    #[test]
    fn a_cell_that_would_feed_back_is_not_a_cell_you_can_click() {
        // `possible` is `Document::reaches`, which `applause_model::routing`
        // holds to the commands' own refusals exhaustively.
        let mut d = doc(3);
        let (a, b, c) = (TrackId(1), TrackId(2), TrackId(3));
        d.apply(RoutingCommand::SetRoute {
            id: a,
            route: Route::Track(b),
        });
        d.apply(RoutingCommand::AddSend {
            id: b,
            dest: c,
            level_db: 0.0,
            pre: false,
        });

        assert_eq!(cell(&d, c, Route::Track(a)), Cell::No(Why::Feedback));
        assert_eq!(cell(&d, c, Route::Track(b)), Cell::No(Why::Feedback));
        assert_eq!(
            cell(&d, a, Route::Track(c)),
            Cell::Free,
            "downstream is still free"
        );

        // The output button offers exactly the same set, because it is the same
        // edge: master always, and any track that does not come back.
        assert!(possible(&d, c, Route::Master));
        assert!(!possible(&d, c, Route::Track(b)));
        assert!(possible(&d, a, Route::Track(c)));
    }

    #[test]
    fn the_master_column_holds_an_output_but_never_a_send() {
        // Every track starts routed to master, and no click can do anything
        // in that column.
        let d = doc(2);
        let a = TrackId(1);
        assert_eq!(d.track(a).unwrap().route, Route::Master);
        assert_eq!(cell(&d, a, Route::Master), Cell::No(Why::Master));
        assert!(
            possible(&d, a, Route::Master),
            "…but the output may go there"
        );
    }

    #[test]
    fn the_grid_grows_by_one_column_per_track_and_one_row() {
        // The size is what the scroll area measures, so it is the whole grid
        // rather than what is drawn.
        let m = |n| {
            let d = doc(n);
            let sel = Selection::new();
            Matrix { doc: &d, sel: &sel }.size()
        };
        let (one, two) = (m(1), m(2));
        assert_eq!(two.x - one.x, CELL_W);
        assert_eq!(two.y - one.y, CELL_H);
        assert_eq!(one.x, HEADER_W + 2.0 * CELL_W, "master, plus the one track");

        // The columns and the size are the same list counted twice.
        let d = doc(4);
        let sel = Selection::new();
        let m = Matrix { doc: &d, sel: &sel };
        assert_eq!(m.size().x, HEADER_W + m.columns().len() as f32 * CELL_W);
        assert_eq!(
            m.columns().first(),
            Some(&Route::Master),
            "master is a column"
        );
    }

    #[test]
    fn a_column_keeps_its_widget_id_when_a_track_is_added_before_it() {
        // Ids by position would hand a cell the drag state of whatever used to
        // be in that column.
        assert_eq!(key(Route::Track(TrackId(7))), key(Route::Track(TrackId(7))));
        assert_ne!(key(Route::Track(TrackId(7))), key(Route::Track(TrackId(8))));
        assert_ne!(key(Route::Master), key(Route::Track(TrackId(0))));
    }
}
