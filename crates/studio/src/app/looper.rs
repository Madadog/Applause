//! **The looper's panel in this window**: where it is drawn, what it is drawn
//! from, and the keys, pads and foot switches that have been taught to work it.
//!
//! What it looks like is [`crate::looper`]; what it does is the session's.

use std::collections::BTreeMap;
use std::time::Duration;

use egui::Ui;

use applause_edit::action::{Edit, Request};
use applause_edit::focus::LOOPER;
use applause_edit::{Focus, Outcome};
use applause_model::ids::TrackId;
use applause_model::track::{Track, TrackKind};
use applause_session::{LoopAsk, LoopNow, Phrase, Trigger};

use super::{App, APP_ID};
use crate::intent::Intent;
use crate::looper::{self, Ask, Does, Live, Pad};
use crate::sidebar::{Dragged, FileKind};

/// The window the looper pops out into.
pub const LOOPER_VIEWPORT: &str = "applause-looper";

/// How often the session is looked after while something is going round where
/// nobody can see it.
const UNSEEN: Duration = Duration::from_millis(250);

impl App {
    /// `looper.*` and the two verbs about its panel.
    pub(super) fn perform_looper(&mut self, id: &str) -> bool {
        match id {
            "view.toggle-looper" => self.looper.open = !self.looper.open,
            _ => {
                self.looper.detached = !self.looper.detached;
                self.looper.open |= self.looper.detached;
            }
        }
        let focus = match self.looper.open {
            true => Focus::Panel(LOOPER),
            false if self.driver.edit.focus == Focus::Panel(LOOPER) => Focus::default(),
            false => return true,
        };
        self.dispatch(vec![Intent::cursor(Edit::Focus(focus))]);
        true
    }

    pub(super) fn ask_looper(&mut self, ask: Ask) {
        match ask {
            Ask::Do(ask) => {
                let outcome = Outcome::request(Request::Looper(ask));
                let done = self.driver.apply(&mut self.session, outcome);
                self.absorb(done);
            }
            Ask::Teach(does) => {
                if does.is_some() {
                    self.driver.learn.armed = None;
                }
                self.looper.teaching = does;
                // What was pressed before this is not what is meant.
                self.session.presses();
            }
            Ask::Unteach(does) => {
                self.settings.loop_pads.retain(|p| p.does != does);
                self.save_settings();
            }
            Ask::Delay(ask) => self.set_delay(ask),
        }
    }

    /// Whether something that is pressed means something here.
    pub(super) fn heeds_pads(&self) -> bool {
        self.session.has_midi_input()
            && (self.looper.teaching.is_some() || !self.settings.loop_pads.is_empty())
    }

    /// What has been pressed since the last frame, and what that asks for.
    pub(super) fn pressed_pads(&mut self) -> Vec<Intent> {
        let teaching = self.looper.teaching.is_some();
        if !teaching && self.settings.loop_pads.is_empty() && self.session.buttons().is_empty() {
            return Vec::new();
        }
        let pads = self.settings.loop_pads.iter();
        match teaching {
            // Whatever it is, it is not to be played as well.
            true => self
                .session
                .set_buttons(&Trigger::all().collect::<Vec<_>>()),
            false => self
                .session
                .set_buttons(&pads.map(|p| p.press.into()).collect::<Vec<_>>()),
        }
        let mut out = Vec::new();
        for trigger in self.session.presses() {
            if let Some(does) = self.looper.teaching.take() {
                let press = trigger.into();
                let says = looper::called(&does, self.session.document(), &self.driver.registry);
                self.status = format!("{press} is {says} from now on");
                let pads = &mut self.settings.loop_pads;
                pads.retain(|p| p.press != press && p.does != does);
                pads.push(Pad { press, does });
                self.save_settings();
                break;
            }
            let pads = self.settings.loop_pads.iter();
            let meant: Vec<Does> = pads
                .filter(|p| p.press == trigger.into())
                .map(|p| p.does.clone())
                .collect();
            for does in meant {
                out.extend(self.does(does));
            }
        }
        out
    }

    fn does(&mut self, does: Does) -> Vec<Intent> {
        match does {
            Does::Action(id) => vec![Intent::act(id)],
            Does::Section(i) => vec![Intent::act_with("section.go-to", applause_edit::Value::Number(i as f64 + 1.0))],
            Does::Scene(slot) => vec![
                Intent::cursor(Edit::Slot(slot)),
                LoopAsk::Scene(slot).into(),
            ],
            Does::Slot(row, slot) => {
                let all = self.session.document().tracks.iter();
                let mut rows = all.filter(|t| t.kind != TrackKind::Bus);
                let Some(track) = rows.nth(row).map(|t| t.id) else {
                    let n = row + 1;
                    self.status = format!("That pad is for track {n}, and there is none");
                    return Vec::new();
                };
                // The cursor goes with the foot, so that "take the last layer
                // back" is about what was just played.
                let mut sel = self.driver.edit.selection.clone();
                sel.select_track(track);
                let edits = vec![Edit::Selection(sel), Edit::Slot(slot)];
                vec![Intent::Cursor(edits), LoopAsk::Press { track, slot }.into()]
            }
        }
    }

    /// What was dropped on a slot is a loop there.
    pub(super) fn drop_in_slot(&mut self, what: Dragged, track: TrackId, slot: usize) {
        let at = self.session.transient().playhead;
        let phrase = |phrase, name| LoopAsk::SendPhrase {
            track,
            slot,
            phrase,
            name: Some(name),
        };
        let ask = match &what {
            Dragged::File {
                path,
                kind: FileKind::Audio,
            } => Ok(LoopAsk::SendFile {
                track,
                slot,
                path: path.clone(),
            }),
            Dragged::File {
                path,
                kind: FileKind::Midi,
            } => {
                let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned());
                let read = std::fs::read(path).map_err(|e| e.to_string());
                let read = read.and_then(|bytes| Phrase::of_file(&bytes));
                read.map(|notes| phrase(notes, stem.unwrap_or_default()))
            }
            Dragged::Loop { id, recipe, .. } => {
                let own = recipe.as_ref().map(|r| (**r).clone());
                let recipe = own.or_else(|| self.sidebar.loops.recipe(id));
                let recipe = recipe.ok_or_else(|| "that is not in the library".to_string());
                recipe
                    .and_then(|r| self.recipe_as_phrase(&r, track, at))
                    .map(|(notes, name)| phrase(notes, name))
            }
            _ => Err("a slot takes audio, MIDI and loops".into()),
        };
        match ask {
            Ok(ask) => self.ask_looper(Ask::Do(ask)),
            Err(why) => self.status = format!("{} was not looped: {why}", what.name()),
        }
    }

    /// Before anything is drawn: what the looper has to say, and what it needs.
    pub(super) fn tend_looper(&mut self, ctx: &egui::Context) {
        looper::carry::forget(ctx);
        if let Some(news) = self.session.loop_news() {
            self.status = news;
        }
        if self.looper.open {
            self.session.wake_looper();
        } else if self.session.loops_running() {
            ctx.request_repaint_after(UNSEEN);
        }
    }

    /// How fast what is on the looper's panel is moving, in pixels a second.
    pub(super) fn looper_speed(&self) -> f64 {
        let clock = self.session.loop_clock();
        match self.looper.open && clock.running {
            true => looper::speed(&self.loops_now(), clock.bpm) * f64::from(self.scale),
            false => 0.0,
        }
    }

    fn loops_now(&self) -> BTreeMap<TrackId, LoopNow> {
        let tracks = self.session.document().tracks.iter();
        let each = tracks.filter(|t| t.kind != TrackKind::Bus);
        each.map(|t| (t.id, self.session.loop_now(t.id))).collect()
    }

    fn looper_contents(&self, ui: &mut Ui) -> Vec<Intent> {
        let s = &self.session;
        let takes = |t: &Track| s.loop_take(t.id).map(|take| (t.id, take));
        let rate = s.sample_rate();
        let (project, opened) = self.this_document();
        let live = Live {
            doc: s.document(),
            registry: &self.driver.registry,
            sel: &self.driver.edit.selection,
            slot: self.driver.edit.slot,
            focused: self.driver.edit.focus == Focus::Panel(LOOPER),
            prefs: s.prefs().looper,
            clock: s.loop_clock(),
            now: self.loops_now(),
            takes: s.document().tracks.iter().filter_map(takes).collect(),
            waves: s.waveforms(),
            rate,
            played: s.performance_waiting(),
            sets_tempo: s.sets_the_tempo(),
            pads: &self.settings.loop_pads,
            teaching: self.looper.teaching.as_ref(),
            delay: self.delay(),
            detached: self.looper.detached,
            playhead: s.transient().playhead,
            song: (project, opened, s.revision()),
        };
        live.show(ui, &self.meters)
    }

    /// The panel, under the arrangement or in its window.
    pub(super) fn looper_panel(&mut self, ui: &mut Ui) -> Vec<Intent> {
        if !self.looper.open {
            return Vec::new();
        }
        if !self.looper.detached {
            let panel = egui::Panel::bottom("looper")
                .resizable(true)
                .min_size(looper::MIN_PANEL_H)
                .default_size(self.settings.window.looper_height.unwrap_or(looper::PANEL_H))
                .show(ui, |ui| self.looper_contents(ui));
            crate::calm::here(ui, panel.response.rect);
            let size = panel.response.rect.height();
            self.note_size(ui.ctx(), "looper".into(), size, |w| &mut w.looper_height);
            return panel.inner;
        }
        let ctx = ui.ctx().clone();
        let builder = egui::ViewportBuilder::default()
            .with_app_id(APP_ID)
            .with_title("Looper")
            .with_inner_size([1100.0, 620.0])
            .with_window_level(self.window_level());
        let id = egui::ViewportId::from_hash_of(LOOPER_VIEWPORT);
        ctx.show_viewport_immediate(id, builder, |ui, class| {
            if ui.input(|i| i.viewport().close_requested()) {
                self.looper.detached = false;
            }
            looper::carry::forget(ui.ctx());
            let mut out = self.own_keyboard(ui, class);
            let contents = |ui: &mut Ui| self.looper_contents(ui);
            out.extend(egui::CentralPanel::default().show(ui, contents).inner);
            out
        })
    }
}
