//! Where sheet music is shown, whose keys it takes, and its own verbs.
//!
//! The surface is [`crate::sheet`]. A sheet is in one of two places: in the
//! piano roll's, whichever that is, when `sheet.on` says so, with the roll's
//! clips and the roll's time axis; or alone, as the [`Layout::Score`] of the
//! whole song. The focus stays the piano roll's in both, so every verb that
//! works on notes does.

use std::path::Path;

use applause_edit::action::Edit;
use applause_edit::keymap::Where;
use applause_edit::score::Want;
use applause_edit::{Focus, PianoTarget, Scope, Value};
use applause_model::ids::{ClipId, IdAlloc, TrackId};
use egui::{Rect, Ui};

use super::{App, Layout};
use crate::intent::Intent;
use crate::sheet::write::{Caret, Writer};
use crate::sheet::{print, Sheet};

/// How long a note typed by its letter sounds, in seconds.
const ONE_SHOT: f64 = 0.35;

impl App {
    /// Whether any sheet music is on screen, which needs the song's chords and
    /// key to be read.
    pub(super) fn sheet_showing(&self) -> bool {
        self.layout == Layout::Score || self.sheet_in_roll()
    }

    fn sheet_in_roll(&self) -> bool {
        let roll = matches!(self.layout, Layout::Split | Layout::Piano) || self.roll_detached;
        self.sheet.on && roll
    }

    /// The keys a sheet has over the roll's, while it has the keyboard.
    pub(super) fn sheet_keys(&self) -> &'static [Where] {
        let ours = match self.driver.edit.focus.scope() {
            Scope::Piano => self.sheet_showing(),
            Scope::Arrange | Scope::Panel(super::EMPTY_ROLL) => self.layout == Layout::Score,
            _ => false,
        };
        match (ours, self.sheet.writing) {
            (false, _) => &[],
            (true, false) => &[Where::Sheet],
            (true, true) => &[Where::Writing, Where::Sheet],
        }
    }

    pub(super) fn sheet_switch(&self, id: &str) -> Option<bool> {
        let length = self.sheet.length;
        Some(match id {
            "view.editor-score" => self.layout == Layout::Score,
            "view.toggle-sheet" => self.sheet.on,
            "sheet.toggle-pages" => self.sheet.pages,
            "sheet.toggle-writing" => self.sheet.writing,
            "sheet.dot" => length.value.dots > 0,
            "sheet.triplet" => length.triplet,
            _ => {
                let (log, ..) = (crate::sheet::LENGTHS.iter()).find(|(_, verb, _)| *verb == id)?;
                length.value.log == *log
            }
        })
    }

    /// The roll's clips as a sheet, in the roll's place.
    pub(super) fn sheet_of(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        groups: &[(PianoTarget, Vec<ClipId>)],
        own_time: bool,
        detached: bool,
        ids: &mut IdAlloc,
    ) -> Vec<Intent> {
        let heard = self.harmony.heard();
        self.sheet.paper = self.paper();
        self.sheet.staves.clone_from(&self.session.prefs().staves);
        let view = match own_time {
            true => &mut self.roll_view,
            false => &mut self.view,
        };
        let said = Sheet {
            doc: self.session.document(),
            version: (self.session.documents(), self.session.revision()),
            heard: &heard,
            sel: &self.driver.edit.selection,
            focus: self.driver.edit.focus,
            transient: self.session.transient(),
            ids,
            state: &mut self.sheet,
            view: Some(view),
            groups,
            follow: self.follow,
            detached,
        }
        .show_in(ui, rect);
        self.keep_paper();
        said
    }

    /// The whole song as a score, in what is left of `ui`.
    pub(super) fn score(&mut self, ui: &mut Ui, ids: &mut IdAlloc) -> Vec<Intent> {
        let rect = ui.available_rect_before_wrap();
        ui.allocate_rect(rect, egui::Sense::hover());
        let heard = self.harmony.heard();
        self.sheet.paper = self.paper();
        self.sheet.staves.clone_from(&self.session.prefs().staves);
        let said = Sheet {
            doc: self.session.document(),
            version: (self.session.documents(), self.session.revision()),
            heard: &heard,
            sel: &self.driver.edit.selection,
            focus: self.driver.edit.focus,
            transient: self.session.transient(),
            ids,
            state: &mut self.sheet,
            view: None,
            groups: &[],
            follow: self.follow,
            detached: false,
        }
        .show_in(ui, rect);
        self.keep_paper();
        said
    }

    fn paper(&self) -> crate::pdf::Paper {
        self.settings.paper.unwrap_or(self.paper_here)
    }

    /// The paper chosen over the sheet is every project's.
    fn keep_paper(&mut self) {
        if self.paper() != self.sheet.paper {
            self.settings.paper = Some(self.sheet.paper);
            self.save_settings();
        }
    }

    /// The song's chords and keys, worked out now if nobody has yet.
    fn harmony_now(&self) -> std::sync::Arc<applause_edit::harmony::Analysis> {
        let heard = self.harmony.heard();
        match heard.keys.is_empty() && heard.chords.is_empty() {
            true => std::sync::Arc::new(applause_edit::harmony::of(self.session.document())),
            false => heard,
        }
    }

    /// The chord sheet, if it is open.
    pub(super) fn chart_window(&mut self, ui: &mut egui::Ui) {
        use crate::chart::Asked;
        let (title, paper) = (self.project_name(), self.paper());
        let heard = self.harmony.heard();
        let asked = self.chart.show(ui, self.session.document(), &heard, &title, paper);
        match asked {
            Asked::Nothing => {}
            Asked::Pdf => self.dispatch(vec![Intent::act(crate::verbs::CHORDS_PDF)]),
            Asked::Copy => {
                let chart = crate::chart::of(self.session.document(), &heard, &self.chart.how);
                ui.ctx().copy_text(chart.text(&title));
                self.status = "The chord sheet is on the clipboard as text".into();
            }
        }
    }

    /// Write the chord sheet to a PDF, with the capo and the rest as in its window.
    pub(super) fn print_chords(&mut self, to: &Path) {
        let heard = self.harmony_now();
        let chart = crate::chart::of(self.session.document(), &heard, &self.chart.how);
        let file = crate::chart::pdf(&chart, &self.project_name(), self.paper());
        self.status = match std::fs::write(to, file) {
            Ok(()) => format!("Exported {}", to.display()),
            Err(e) => format!("Could not write {}: {e}", to.display()),
        };
    }

    /// Write the song's sheet music to a PDF, or one for each of its tracks
    /// into a folder, with the clefs and the tracks chosen on the sheet.
    pub(super) fn print_score(&mut self, to: &Path, each: bool) {
        self.sheet.paper = self.paper();
        self.sheet.staves.clone_from(&self.session.prefs().staves);
        let doc = self.session.document();
        let heard = self.harmony_now();
        let want = print::players(doc, self.sheet.everyone(doc));
        if want.is_empty() {
            self.status = "There are no notes on the tracks the sheet shows".into();
            return;
        }
        let title = self.project_name();
        let name = |w: &Want| doc.track(w.track).map_or(String::new(), |t| t.name.to_string());
        let write = |to: &Path, want: &[Want], part: Option<&str>| {
            let file = print::pdf(doc, &heard, &self.sheet, want, &title, part);
            std::fs::write(to, file).map_err(|e| format!("Could not write {}: {e}", to.display()))
        };
        let done = if each {
            let mut taken = Vec::new();
            let all = want.iter().try_for_each(|w| {
                let part = name(w);
                let plain = crate::presets::clean(&format!("{title} - {part}"));
                // Two tracks can have one name, and each is a player.
                let mut file = plain.clone();
                let mut n = 2;
                while taken.contains(&file.to_lowercase()) {
                    file = format!("{plain} {n}");
                    n += 1;
                }
                taken.push(file.to_lowercase());
                write(&to.join(format!("{file}.pdf")), &[*w], Some(&part))
            });
            all.map(|()| format!("Wrote {} part(s) into {}", want.len(), to.display()))
        } else {
            let part = (want.len() == 1).then(|| name(&want[0]));
            write(to, &want, part.as_deref()).map(|()| format!("Wrote the score to {}", to.display()))
        };
        self.status = done.unwrap_or_else(|why| why);
    }

    /// Put the pen down, if it is in hand: the first thing Escape does.
    pub(super) fn stop_writing(&mut self) -> bool {
        let was = self.sheet.writing && self.sheet_showing();
        if was {
            self.sheet.writing = false;
            self.status = "Writing notes off".into();
        }
        was
    }

    /// Do one of the sheet's own verbs.
    pub(super) fn perform_sheet(&mut self, id: &str) -> bool {
        match id {
            "view.editor-score" => self.layout = Layout::Score,
            "view.toggle-sheet" => {
                self.sheet.on = !self.sheet.on;
                // With no roll open there is nothing to turn into a sheet.
                if self.sheet.on && !self.sheet_in_roll() {
                    self.layout = Layout::Split;
                }
            }
            "sheet.toggle-pages" => self.sheet.pages = !self.sheet.pages,
            "sheet.bigger" => self.sheet.resize(1.12),
            "sheet.smaller" => self.sheet.resize(1.0 / 1.12),
            "sheet.toggle-writing" => {
                self.sheet.writing = !self.sheet.writing;
                if self.sheet.writing {
                    self.sheet.caret = self.caret_from_here();
                    self.focus_sheet();
                }
                self.status = match self.sheet.writing {
                    true => "Writing notes: click the staff, or type A to G".into(),
                    false => "Writing notes off".into(),
                };
            }
            "sheet.dot" => {
                let dots = &mut self.sheet.length.value.dots;
                *dots = 1 - (*dots).min(1);
                if self.notes_to_change() {
                    self.dispatch(vec![Intent::act("note.dot")]);
                }
            }
            "sheet.triplet" => {
                self.sheet.length.triplet = !self.sheet.length.triplet;
                self.write_selected_as();
            }
            "sheet.tie" => {
                let by = self.length_value();
                self.dispatch(vec![Intent::act_with("note.tie", by)]);
                if self.sheet.writing {
                    self.move_caret(self.sheet.length.ticks());
                }
            }
            "sheet.rest" => match self.sheet.writing {
                true => self.move_caret(self.sheet.length.ticks()),
                false if self.driver.edit.selection.note_count() > 0 => {
                    self.dispatch(vec![Intent::act("edit.delete")]);
                }
                false => self.status = "Select the notes to turn into rests".into(),
            },
            "sheet.next-note" => self.step_notes(true),
            "sheet.previous-note" => self.step_notes(false),
            _ => {
                let length = (crate::sheet::LENGTHS.iter()).find(|(_, verb, _)| *verb == id);
                if let Some((log, ..)) = length {
                    self.sheet.length.value = applause_edit::score::Value::plain(*log);
                    self.write_selected_as();
                    return true;
                }
                let letter = |verb: &str| {
                    let name = id.strip_prefix(verb)?;
                    "cdefgab".find(name).map(|i| i as i16)
                };
                match (letter("sheet.write-"), letter("sheet.add-")) {
                    (Some(n), _) => self.write_letter(n, false),
                    (_, Some(n)) => self.write_letter(n, true),
                    _ => return false,
                }
            }
        }
        true
    }

    /// Give the sheet the keyboard, so that the letters are notes.
    fn focus_sheet(&mut self) {
        let here = self.driver.edit.focus;
        let targets = self.shown_targets();
        let on = matches!(here, Focus::Piano(t) if targets.contains(&t));
        if let Some(t) = targets.first().filter(|_| !on) {
            self.dispatch(vec![Intent::cursor(Edit::Focus(Focus::Piano(*t)))]);
        }
    }

    fn length_value(&self) -> Value {
        Value::Text(self.sheet.length.name())
    }

    /// Whether a length chosen now is for the notes that are selected, rather
    /// than only for the next ones written.
    fn notes_to_change(&self) -> bool {
        !self.sheet.writing && self.driver.edit.selection.note_count() > 0
    }

    fn write_selected_as(&mut self) {
        if self.notes_to_change() {
            let len = self.length_value();
            self.dispatch(vec![Intent::act_with("note.write-as", len)]);
        }
    }

    // -- the caret ---------------------------------------------------------

    /// The tracks on the sheet that has the keyboard.
    fn sheet_tracks(&self) -> Vec<TrackId> {
        if self.layout == Layout::Score {
            let all = self.sheet.everyone(self.session.document());
            return all.iter().map(|w| w.track).collect();
        }
        let groups = self.roll_groups(&self.shown_targets());
        groups.iter().map(|(t, _)| t.track).collect()
    }

    /// Every note on the sheet, in the order they are read.
    fn sheet_notes(&self) -> Vec<(i64, i64, TrackId, ClipId, applause_model::note::Note)> {
        let tracks = self.sheet_tracks();
        let open: Option<Vec<ClipId>> = (self.layout != Layout::Score).then(|| {
            let groups = self.roll_groups(&self.shown_targets());
            groups.into_iter().flat_map(|(_, c)| c).collect()
        });
        let mut out = Vec::new();
        for t in &self.session.document().tracks {
            if !tracks.contains(&t.id) {
                continue;
            }
            for c in &t.clips {
                let shown = open.as_ref().map_or(!c.muted, |o| o.contains(&c.id));
                if shown {
                    for n in c.notes.iter().filter(|n| n.start < c.len) {
                        let at = (c.start + n.start).0;
                        out.push((at, at + n.len.0, t.id, c.id, n.clone()));
                    }
                }
            }
        }
        out.sort_by_key(|(at, _, t, _, n)| (*at, *t, n.pitch));
        out
    }

    /// Where writing starts: at the last note selected, so that it can be
    /// carried on from, or at the playhead.
    fn caret_from_here(&mut self) -> Option<Caret> {
        let sel = &self.driver.edit.selection;
        let chosen = |c: ClipId, n| sel.notes(c).is_some_and(|s| s.contains(n));
        let last = (self.sheet_notes().into_iter())
            .filter(|(_, _, _, c, n)| chosen(*c, n.id))
            .max_by_key(|(at, ..)| *at);
        if let Some((at, _, track, clip, n)) = last {
            let name = applause_edit::score::name_of(clip, n.id);
            let spot = self.sheet_spot();
            let (at, len) =
                (spot.score.written(track, name)).map_or((at, n.len.0), |(a, l)| (a.0, l.0));
            return Some(Caret {
                track,
                at: at + len,
                last: Some((at, n.pitch)),
            });
        }
        let track = match self.driver.edit.focus {
            Focus::Piano(t) if self.sheet_tracks().contains(&t.track) => Some(t.track),
            _ => self.sheet_tracks().first().copied(),
        };
        let grid = self.sheet.length.grid();
        let at = self.session.transient().playhead.0;
        Some(Caret {
            track: track?,
            at: at / grid * grid,
            last: None,
        })
    }

    fn sheet_spot(&mut self) -> &mut crate::sheet::Spot {
        match self.layout == Layout::Score {
            true => &mut self.sheet.score,
            false => &mut self.sheet.roll,
        }
    }

    fn move_caret(&mut self, by: i64) {
        if let Some(c) = &mut self.sheet.caret {
            c.at = (c.at + by).max(0);
            c.last = c.last.map(|(_, pitch)| (c.at, pitch));
            let at = c.at;
            self.show_on_sheet(at);
        }
    }

    /// Bring a time into view, if it is not.
    fn show_on_sheet(&mut self, at: i64) {
        if self.layout == Layout::Score {
            let sheet = &mut self.sheet;
            sheet.score.reveal(at, sheet.pages, &mut sheet.view);
            return;
        }
        let view = match self.layout == Layout::Piano || self.roll_detached {
            true => &mut self.roll_view,
            false => &mut self.view,
        };
        self.sheet.roll.reveal(at, self.sheet.pages, view);
    }

    fn write_letter(&mut self, letter: i16, with: bool) {
        if !self.sheet.writing {
            // From the palette or a menu, with nothing in hand yet.
            self.perform_sheet("sheet.toggle-writing");
        }
        let heard = self.harmony.heard();
        let groups = self.roll_groups(&self.shown_targets());
        let open: Vec<ClipId> = groups.into_iter().flat_map(|(_, c)| c).collect();
        let swing = self.sheet_spot().score.swing();
        let mut ids = self.session.ids().clone();
        let said = Writer {
            doc: self.session.document(),
            heard: &heard,
            sel: &self.driver.edit.selection,
            ids: &mut ids,
            state: &mut self.sheet,
            open: &open,
            swing,
            until: self.clock + ONE_SHOT,
        }
        .letter(letter, with);
        *self.session.ids() = ids;
        self.dispatch(said);
        if let Some(c) = self.sheet.caret {
            self.show_on_sheet(c.at);
        }
    }

    /// Every note of the whole score, where that is what has the keyboard. Otherwise
    /// nothing is done here.
    pub(super) fn select_the_score(&mut self) -> bool {
        let here = self.layout == Layout::Score && matches!(self.driver.edit.focus, Focus::Piano(_));
        if here {
            let mut sel = self.driver.edit.selection.clone();
            sel.clear_notes();
            for (_, _, _, clip, n) in self.sheet_notes() {
                sel.add_note(clip, n.id);
            }
            self.dispatch(vec![Intent::cursor(Edit::Selection(sel))]);
        }
        here
    }

    /// Select the note after the selected ones, or before them. While writing,
    /// move the caret.
    fn step_notes(&mut self, on: bool) {
        if self.sheet.writing {
            let by = self.sheet.length.ticks();
            return self.move_caret(if on { by } else { -by });
        }
        let notes = self.sheet_notes();
        let sel = &self.driver.edit.selection;
        let chosen = |c: ClipId, n| sel.notes(c).is_some_and(|s| s.contains(n));
        let mut held = (notes.iter().enumerate()).filter(|(_, (_, _, _, c, n))| chosen(*c, n.id));
        let held = if on { held.next_back() } else { held.next() };
        let next = match held {
            Some((i, (_, _, track, ..))) => {
                // Along the same part, rather than down to the next one.
                let mine = |(_, n): &(usize, &(i64, i64, TrackId, _, _))| n.2 == *track;
                match on {
                    true => notes.iter().enumerate().skip(i + 1).find(mine),
                    false => notes.iter().enumerate().take(i).rev().find(mine),
                }
            }
            None => {
                let from = self.session.transient().playhead.0;
                let i = notes.partition_point(|(at, ..)| *at < from);
                match on {
                    true => notes.iter().enumerate().nth(i),
                    false => notes.iter().enumerate().take(i).next_back(),
                }
            }
        };
        let Some((_, (at, _, track, clip, n))) = next else {
            return;
        };
        let mut sel = sel.clone();
        sel.clear_notes();
        sel.select_note(*clip, n.id);
        let focus = Focus::Piano(PianoTarget {
            track: *track,
            clip: *clip,
        });
        let (at, sound) = (
            *at,
            applause_session::Audition {
                track: *track,
                pitch: n.pitch,
                velocity: n.velocity,
                channel: 0,
            },
        );
        self.sheet.strike(sound, self.clock + ONE_SHOT);
        self.dispatch(vec![Intent::Cursor(vec![
            Edit::Selection(sel),
            Edit::Focus(focus),
        ])]);
        self.show_on_sheet(at);
    }
}
