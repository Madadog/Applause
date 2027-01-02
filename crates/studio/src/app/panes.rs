//! **Two projects at once** — a split view, side by side or one above the
//! other.
//!
//! Each pane is a whole timeline: the project's own ruler, headers, zoom and
//! scroll, and its own piano roll under the arrangement or instead of it, as
//! that project's layout says. A slim bar over each says which project it is.
//! Everything *around* the panes — the menus, the transport, the mixer, the
//! status line, the keyboard, the sound — is about one project, the one in
//! front, whose bar is lit.
//!
//! A press in the other pane puts that project in front, and is still the
//! press: the clip under it is selected by the same click, which is why widget
//! ids go by project (see [`crate::pane`]). It is a change of tab like any
//! other, so what was playing stops.
//!
//! # Drawing a project that is not in front
//!
//! [`App::timeline`] draws the project in the app's fields, so the other pane
//! is drawn by putting its project there for the length of the draw
//! ([`App::with_project`]). What a surface says from in there is done in there
//! if it is an edit; anything more — a file dropped on it, a verb from a menu —
//! waits for the end of the frame and puts that project in front first, as a
//! press would have.

use egui::{Align2, CursorIcon, FontId, Rect, Sense, Stroke, Ui, UiBuilder, Vec2};

use applause_edit::GridOf;
use applause_model::ids::{IdAlloc, TrackId};

use super::{App, Layout, ROLL_H, ROLL_MIN_H};
use crate::arrange::Arrange;
use crate::grids::Shown;
use crate::intent::Intent;
use crate::tabs::TabId;
use crate::theme;

/// Which way two panes lie.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Along {
    /// Side by side.
    Across,
    /// One above the other.
    Down,
}

/// Two projects on screen.
#[derive(Clone, Debug)]
pub struct Split {
    pub along: Along,
    /// Left to right or top to bottom. One of them is in front.
    pub panes: [TabId; 2],
    /// How much of the room the first has.
    share: f32,
    /// Where each was drawn last, and the button that takes it away.
    rects: [(Rect, Rect); 2],
}

impl Split {
    pub fn has(&self, id: TabId) -> bool {
        self.panes.contains(&id)
    }

    /// Put `id` on screen, in `from`'s pane unless it has one.
    pub(super) fn show(&mut self, id: TabId, from: TabId) {
        if self.has(id) {
            return;
        }
        for pane in &mut self.panes {
            if *pane == from {
                *pane = id;
            }
        }
    }
}

/// How tall the bar over a pane is.
const BAR_H: f32 = 20.0;
/// What can be taken hold of between the two.
const GAP: f32 = 6.0;
/// The least of either pane that a drag leaves: a track's header and some of
/// its timeline, or a ruler and a row.
const MIN_W: f32 = 320.0;
const MIN_H: f32 = 120.0;

impl App {
    // -- splitting ---------------------------------------------------------

    /// Show two projects, lying `along`. The second is the next tab, or a new
    /// project if there is only one. A view already split is turned.
    pub fn split(&mut self, along: Along) {
        if let Some(split) = &mut self.tabs.split {
            split.along = along;
            return;
        }
        let others = self.tabs();
        let at = others.iter().position(|t| t.front).unwrap_or(0);
        let next = others[at + 1..].iter().chain(&others[..at]).next();
        let other = match next {
            Some(tab) => tab.id,
            None => self.add_tab(self.session.beside()),
        };
        self.split_with(other, along);
    }

    /// Show project `id` beside the one in front, in place of any that was.
    pub fn open_beside(&mut self, id: TabId) {
        if id == self.front() || self.session_of(id).is_none() {
            return;
        }
        let front = self.front();
        match &mut self.tabs.split {
            Some(split) => {
                for pane in &mut split.panes {
                    if *pane != front {
                        *pane = id;
                    }
                }
            }
            None => self.split_with(id, Along::Across),
        }
    }

    fn split_with(&mut self, other: TabId, along: Along) {
        self.tabs.split = Some(Split {
            along,
            panes: [self.front(), other],
            share: 0.5,
            rects: [(Rect::NOTHING, Rect::NOTHING); 2],
        });
    }

    /// Which two projects are on screen and how they lie, if two are.
    pub fn split_view(&self) -> Option<(Along, [TabId; 2])> {
        self.tabs.split.as_ref().map(|s| (s.along, s.panes))
    }

    /// Put the project whose pane was just pressed in front. At the start of a
    /// frame, so that everything the press does is done to that project.
    ///
    /// Not a press on something lying over the pane, and not while a question
    /// about the project in front is waiting for its answer.
    pub(super) fn focus_the_pressed_pane(&mut self, ctx: &egui::Context) {
        let Some(split) = &self.tabs.split else {
            return;
        };
        if self.asking() {
            return;
        }
        let pressed = ctx.input(|i| {
            let at = i.pointer.interact_pos();
            i.pointer.any_pressed().then_some(at).flatten()
        });
        let Some(at) = pressed else {
            return;
        };
        let over = ctx.layer_id_at(at);
        if over.is_some_and(|l| l.order != egui::Order::Background) {
            return;
        }
        let hit = split
            .panes
            .iter()
            .zip(split.rects)
            .find(|(_, (pane, close))| pane.contains(at) && !close.contains(at));
        if let Some((&id, _)) = hit {
            self.switch_to(id);
        }
    }

    /// Whether a question about the project in front is on screen — where to
    /// save it, whether to lose it. Going to the other pane would answer it
    /// with "never mind".
    fn asking(&self) -> bool {
        self.guard.is_some() || self.held.is_some() || self.files.is_some()
    }

    // -- drawing -----------------------------------------------------------

    /// The middle of the window: one timeline, or two.
    pub(super) fn workspace(&mut self, ui: &mut Ui, ids: &mut IdAlloc) -> Vec<Intent> {
        let Some(split) = self.tabs.split.clone() else {
            return self.timeline(ui, ids);
        };
        let all = ui.available_rect_before_wrap();
        // Under the bars and the gap, which no panel paints.
        ui.painter().rect_filled(all, 0.0, ui.visuals().panel_fill);
        let rects = self.divide(ui, all, &split);
        let mut out = Vec::new();
        let mut drawn = [(Rect::NOTHING, Rect::NOTHING); 2];
        for (i, (id, rect)) in split.panes.into_iter().zip(rects).enumerate() {
            let mut pane = ui.new_child(UiBuilder::new().id_salt(("project", id)).max_rect(rect));
            pane.set_clip_rect(rect.intersect(ui.clip_rect()));
            let close = self.bar(&mut pane, id);
            drawn[i] = (rect, close);
            crate::pane::draw_as(Some(id), || {
                if id == self.front() {
                    out.extend(self.timeline(&mut pane, ids));
                } else {
                    self.draw_beside(&mut pane, id);
                }
            });
        }
        if let Some(split) = &mut self.tabs.split {
            split.rects = drawn;
        }
        out
    }

    /// Where the two panes go, after the bar between them has been dragged.
    fn divide(&mut self, ui: &mut Ui, all: Rect, split: &Split) -> [Rect; 2] {
        let across = split.along == Along::Across;
        let (room, least) = match across {
            true => (all.width() - GAP, MIN_W),
            false => (all.height() - GAP, MIN_H),
        };
        // A window too small for two of the least is shared evenly.
        let least = least.min(room * 0.5);
        // On a whole point: a pane starting on half of one loses the edge of
        // whatever is drawn at its left, the playhead at bar 1 among it.
        let mut first = (room * split.share).clamp(least, room - least).round();
        let cut = |first: f32| match across {
            true => {
                let (a, rest) = all.split_left_right_at_x(all.left() + first);
                let (gap, b) = rest.split_left_right_at_x(rest.left() + GAP);
                (a, gap, b)
            }
            false => {
                let (a, rest) = all.split_top_bottom_at_y(all.top() + first);
                let (gap, b) = rest.split_top_bottom_at_y(rest.top() + GAP);
                (a, gap, b)
            }
        };
        let (_, gap, _) = cut(first);
        let grip = ui.interact(gap, ui.id().with("split-divider"), Sense::drag());
        let grip = grip.on_hover_and_drag_cursor(match across {
            true => CursorIcon::ResizeHorizontal,
            false => CursorIcon::ResizeVertical,
        });
        if grip.dragged() {
            let by = grip.drag_delta();
            first += if across { by.x } else { by.y };
            first = first.clamp(least, room - least).round();
            if let Some(split) = &mut self.tabs.split {
                split.share = first / room.max(1.0);
            }
        }
        let (a, gap, b) = cut(first);
        let line = match grip.hovered() || grip.dragged() {
            true => Stroke::new(2.0, theme::selected()),
            false => Stroke::new(1.0, theme::grid_bar()),
        };
        let ends = match across {
            true => [gap.center_top(), gap.center_bottom()],
            false => [gap.left_center(), gap.right_center()],
        };
        ui.painter().line_segment(ends, line);
        [a, b]
    }

    /// The slim bar saying whose pane this is. Returns where its close button
    /// is, which must not count as a press on the pane.
    fn bar(&mut self, ui: &mut Ui, id: TabId) -> Rect {
        let Some(tab) = self.tabs().into_iter().find(|t| t.id == id) else {
            return Rect::NOTHING;
        };
        ui.spacing_mut().item_spacing.y = 0.0;
        let size = Vec2::new(ui.available_width(), BAR_H);
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let (fill, ink) = match tab.front {
            true => (theme::row_focus(), theme::text()),
            false => (theme::row(), theme::text_dim()),
        };
        ui.painter().rect_filled(rect, 0.0, fill);
        if tab.front {
            ui.painter().line_segment(
                [
                    rect.left_top() + Vec2::new(0.0, 1.0),
                    rect.right_top() + Vec2::new(0.0, 1.0),
                ],
                Stroke::new(2.0, theme::selected()),
            );
        }
        let name = match tab.dirty {
            true => format!("• {}", tab.name),
            false => tab.name.clone(),
        };
        let font = FontId::proportional(12.0);
        let mut job = egui::text::LayoutJob::simple_singleline(name, font, ink);
        job.wrap = egui::text::TextWrapping::truncate_at_width((rect.width() - 40.0).max(8.0));
        let galley = ui.fonts_mut(|f| f.layout_job(job));
        let at = rect.left_center() + Vec2::new(8.0, -galley.size().y * 0.5);
        ui.painter().galley(at, galley, ink);

        let close = Rect::from_min_size(
            rect.right_top() - Vec2::new(BAR_H + 4.0, 0.0),
            Vec2::splat(BAR_H),
        );
        let resp = ui.interact(close, ui.id().with("close-pane"), Sense::click());
        ui.painter().text(
            close.center(),
            Align2::CENTER_CENTER,
            "×",
            FontId::proportional(14.0),
            match resp.hovered() {
                true => theme::text(),
                false => theme::text_dim(),
            },
        );
        let label = format!("Hide {}", tab.name);
        resp.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label.clone())
        });
        if resp
            .on_hover_text("show only the other project; this one stays open")
            .clicked()
        {
            self.tabs.hide = Some(id);
        }
        close
    }

    /// Draw a project that is not in front, and do what its surfaces said —
    /// see the module docs for which of it now and which of it later.
    fn draw_beside(&mut self, ui: &mut Ui, id: TabId) {
        // Which keys are down is known of the project in front, and an instrument
        // of this one may have the number of one of that.
        let keys = (std::mem::take(&mut self.boards), std::mem::take(&mut self.roll_keys));
        let said = self.with_project(id, |app| {
            app.harmony.look(&app.session, ui.ctx());
            let mut ids = app.session.ids().clone();
            let said = app.timeline(ui, &mut ids);
            *app.session.ids() = ids;
            let (edits, rest): (Vec<Intent>, Vec<Intent>) = said.into_iter().partition(|i| {
                matches!(
                    i,
                    Intent::Command(_)
                        | Intent::Amend(_)
                        | Intent::Cursor(_)
                        | Intent::Input { .. }
                        | Intent::Monitor { .. }
                )
            });
            app.dispatch(edits);
            rest
        });
        (self.boards, self.roll_keys) = keys;
        // A note held down in a roll that is not in front sounds nothing: the
        // sound is the other project's.
        let rest = said.into_iter().flatten();
        let rest = rest.filter(|i| !matches!(i, Intent::Audition(_)));
        self.tabs.later.extend(rest.map(|i| (id, i)));
    }

    /// The last of the frame's split-view business: what was said in the other
    /// pane that puts its project in front, and a pane that was closed.
    pub(super) fn finish_split(&mut self) {
        let later = std::mem::take(&mut self.tabs.later);
        for (id, intent) in later {
            if self.asking() {
                break;
            }
            self.switch_to(id);
            self.dispatch(vec![intent]);
        }
        if let Some(hidden) = self.tabs.hide.take() {
            let panes = self.tabs.split.take().map(|s| s.panes);
            let stays = panes.into_iter().flatten().find(|p| *p != hidden);
            if let Some(stays) = stays {
                self.switch_to(stays);
            }
        }
    }

    /// The arrangement of the project in the app's fields, with its piano roll
    /// under it or instead of it.
    fn timeline(&mut self, ui: &mut Ui, ids: &mut IdAlloc) -> Vec<Intent> {
        let mut out = Vec::new();
        // Where this pane's transport is, for the controls that show their
        // lanes (two panes are two songs).
        crate::auto::set_now(ui.ctx(), self.session.transient().playhead);
        // Copied out: the passes are the driver's, which the panes below
        // also need whole. A ride is a few thousand numbers.
        let takes: Vec<(
            applause_model::ids::LaneId,
            Vec<(applause_time::MusicalTime, f64)>,
        )> = (self.driver.pass.takes().into_iter())
            .map(|(lane, take)| (lane, take.to_vec()))
            .collect();
        let recording: Vec<_> = takes
            .iter()
            .map(|(lane, take)| (*lane, take.as_slice()))
            .collect();
        let param_names = self.param_names();
        let heard = self.harmony.heard();

        // The roll's clips, resolved once: the split pane, the panel and the
        // inline placement must all be looking at the same ones.
        let showing = matches!(self.layout, Layout::Split | Layout::Piano) && !self.roll_detached;
        let targets = match showing {
            true => self.shown_targets(),
            false => self.piano_targets(),
        };
        if showing {
            self.shown_last.clone_from(&targets);
        }
        let groups = self.roll_groups(&targets);

        // The split pane stays open with nothing to show — it is toggled, not
        // summoned by a clip — and follows the selection while it is open.
        if self.layout == Layout::Split && !self.roll_detached {
            let id = crate::pane::id("roll");
            let panel = egui::Panel::bottom(id)
                .resizable(true)
                .default_size(self.settings.window.roll_height.unwrap_or(ROLL_H))
                // A floor, so a frame squeezed small (a window resized, the
                // mixer docked tall) cannot leave a remembered sliver.
                .min_size(ROLL_MIN_H)
                .show(ui, |ui| {
                    out.extend(self.rolls(ui, &groups, false, false, ids));
                });
            let size = panel.response.rect.height();
            self.note_size(ui.ctx(), id, size, |w| &mut w.roll_height);
        }

        egui::CentralPanel::default().show(ui, |ui| {
            let room = ui.available_width();
            let header_w = crate::header::width(self.settings.header_width, room);
            self.canvas_w = (room - header_w).max(1.0);
            let t = self.session.transient();
            let on = self.follow && t.playing;
            self.following.step(&mut self.view, t.playhead, self.canvas_w, on);
            // Sent somewhere by a key or a button, it is shown there. Not by a
            // hand on the ruler, which is where it is looking.
            let t = self.session.transient();
            let (at, rolling) = (t.playhead, t.playing);
            let moved = std::mem::replace(&mut self.seen_playhead, at) != at;
            if moved && !rolling && !ui.input(|i| i.pointer.any_down() || i.pointer.any_released()) {
                self.view.reveal(at, self.canvas_w);
            }

            if self.layout == Layout::Score {
                out.extend(self.score(ui, ids));
                return;
            }
            if self.layout == Layout::Piano && !self.roll_detached {
                out.extend(self.rolls(ui, &groups, true, false, ids));
                return;
            }

            let written = self.written();
            let kits = self.kits.signs(&self.session);
            let marks = crate::apart::Marks::of(&self.session);
            let showing = self.showing_editors();
            let saved_tracks = self.kept_in("track.add-saved");
            let was_w = self.settings.header_width;
            let tall = |rows: &crate::arrange::notes::Rows| -> Vec<(TrackId, f32)> {
                rows.iter().map(|(t, n)| (*t, n.h)).collect()
            };
            let were = tall(&self.note_rows);
            let folded = &self.session.prefs().folded;
            let shown = applause_edit::ops::groups::Shown::of(self.session.document(), folded);
            out.extend(
                Arrange {
                    saved_tracks: saved_tracks.as_deref(),
                    recent: &self.settings.recent_projects,
                    doc: self.session.document(),
                    sel: &self.driver.edit.selection,
                    transient: self.session.transient(),
                    going: self.session.going(),
                    silenced: self.session.document().silenced_by_solo(),
                    snap: self.driver.edit.snap,
                    notes: self.driver.edit.notes,
                    tools: &mut self.settings.roll_tools,
                    renaming: &mut self.renaming,
                    view: &mut self.view,
                    ids,
                    note_rows: &mut self.note_rows,
                    written,
                    kits: &kits,
                    fit: self.settings.roll_fit,
                    focus: self.driver.edit.focus,
                    knife: self.knife,
                    range: self.range,
                    keep_pitch: self.driver.edit.keep_pitch,
                    open: &self.open,
                    shown: &shown,
                    lanes: &mut self.lanes,
                    takes_open: &self.takes_open,
                    tempo_lane: self.tempo_lane,
                    sections_lane: self.sections_lane,
                    heard: &heard,
                    chord_lane: self.settings.harmony.lane,
                    recording: &recording,
                    growing: self.session.growing(),
                    waves: self.session.waveforms(),
                    rate: self.session.config().sample_rate as u32,
                    param_names: &param_names,
                    inputs: Some(crate::device::Inputs::of(
                        &self.session,
                        &self.settings.input_names,
                        &self.sockets,
                    )),
                    slots: crate::rack::Slots {
                        marks: &marks,
                        open: &showing,
                        presets: self.presets.as_ref(),
                    },
                    headers: crate::header::Headers {
                        meters: &mut self.meters,
                        width: &mut self.settings.header_width,
                    },
                    can_paste: matches!(
                        self.driver.edit.clipboard,
                        applause_edit::Clipboard::Clips(_)
                    ),
                    links: Default::default(),
                    moments: crate::arrange::moments::Moments::shown(self.timing),
                    levels: crate::arrange::levels::Lines::shown(self.volume_lines),
                    overview: (self.settings.overview)
                        .then(|| (self.session.identity(), self.session.revision())),
                }
                .show(ui),
            );
            // Written down when the edge is let go.
            self.browsers_changed |= self.settings.header_width != was_w;
            // The next track's notes open as tall as the last were made.
            let now = tall(&self.note_rows);
            if let Some((_, h)) = now.iter().find(|n| !were.contains(n)) {
                self.settings.notes_height = Some(*h);
                self.browsers_changed = true;
            }
        });
        out
    }

    /// What there is to know of each track whose notes are open on the timeline.
    fn written(&mut self) -> Vec<crate::arrange::notes::Written> {
        let tracks: Vec<TrackId> = self.note_rows.keys().copied().collect();
        if tracks.is_empty() {
            return Vec::new();
        }
        let behind = self.behind.notes(&self.session);
        let asked = self.driver.edit.focus.piano().filter(|t| self.in_row(*t)).map(|t| t.track);
        let mut out = Vec::new();
        for track in tracks {
            let kit = self.kits.shown(&self.session, track).map(|k| k.only(track));
            let doc = self.session.document();
            let harmony = match kit {
                Some(_) => None,
                None => self.harmony.in_roll(doc, track, self.settings.harmony),
            };
            let sung = match self.settings.roll_tools.sounds {
                true => self.sung.of(&self.session, track),
                false => None,
            };
            let edit = &self.driver.edit;
            let lines = self.settings.roll_tools.snap_to == crate::settings::SnapTo::Lines;
            let more = crate::piano::More {
                heard: Some(edit.heard.clone()),
                revision: self.session.revision(),
                grid: Some(Shown::of(edit, self.session.prefs(), GridOf::Notes, lines)),
                groove: edit.groove,
                typing: self.step.on,
                lit: self.roll_keys.lit(doc, &self.boards, track, kit.as_ref()),
                named: self.roll_keys.named(doc, track),
                sung,
                behind: behind.iter().filter(|b| b.track != track).cloned().collect(),
                // Where no pane has it, a panel asked for opens here.
                ask: (asked == Some(track)).then(|| self.shape_ask.take()).flatten(),
                ..Default::default()
            };
            let scale = self.session.prefs().scale;
            out.push(crate::arrange::notes::Written { track, kit, scale, harmony, more });
        }
        out
    }
}
