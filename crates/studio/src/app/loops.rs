//! **The library of loops, and the song**: what the app does with what
//! [`crate::loops`] asks of it.
//!
//! Three things need the song, and so are here rather than there:
//!
//! - the [`Ground`] a loop is written over, kept up with the song's chords,
//!   tempo and meters while anything is looking at it;
//! - hearing one, which is a [`Band`](applause_session::Band) given to the
//!   session, and given again whenever a knob or the song has changed;
//! - putting one in, and writing it again where it is.

use std::sync::Arc;

use applause_edit::action::Edit;
use applause_edit::harmony::Analysis;
use applause_edit::loops::hear::{band, Mix};
use applause_edit::loops::recipe::total;
use applause_edit::loops::{place, Chair, Ground, Recipe};
use applause_edit::ops::drums::{split, Split};
use applause_edit::{Outcome, Selection};
use applause_model::ids::{ClipId, TrackId};
use applause_model::tempo::TempoCommand;
use applause_session::{Phrase, PhraseNote, Preview, Sound, Stage, Start};
use applause_time::{MusicalTime, TempoMap};
use egui::Ui;

use super::{App, APP_ID};
use crate::intent::Intent;
use crate::loops::editor::{self, Editing, Link};
use crate::loops::{fitted, Ask, MINE};
use crate::settings::Folder;
use crate::sidebar::{Onto, Tab};

/// The window the loop editor pops out into.
pub const LOOP_VIEWPORT: &str = "applause-loop";

/// The song, as something is written over it, and what that was made from.
pub struct Seen {
    /// Which project, and which document in it.
    of: (u64, u64),
    heard: Arc<Analysis>,
    tempo: TempoMap,
    /// Told apart from every other.
    pub version: u64,
    pub ground: Ground,
}

impl App {
    /// Whether anything wants to know what chords the song has, for a loop.
    pub(super) fn loops_wanted(&self) -> bool {
        let l = &self.sidebar.loops;
        (self.sidebar.open && self.sidebar.tab == Tab::Loops)
            || l.editing.is_some()
            || l.hearing.is_some()
    }

    pub(super) fn this_document(&self) -> (u64, u64) {
        (self.front().0, self.session.documents())
    }

    /// Keep up with the song, once a frame: what the loops are written over,
    /// the one that is being heard, and the clips that are being edited.
    /// Nothing at all while nothing wants it.
    pub(super) fn tend_loops(&mut self, ui: &Ui, heard: &Arc<Analysis>) {
        if !self.loops_wanted() {
            return;
        }
        let dir = self.settings.folders.get(Folder::SoundFonts);
        self.sidebar.loops.look_for_fonts(dir);
        let was = self.sidebar.loops.ground.as_ref().map(|g| g.version);
        self.see(heard.clone());
        let now = self.sidebar.loops.ground.as_ref().map(|g| g.version);

        // Whatever is being heard follows the song, for as long as it is.
        let playing = self.session.previewing();
        let l = &mut self.sidebar.loops;
        if let Some((id, _)) = &l.hearing {
            let still =
                playing.is_some_and(|p| matches!(&p.sound, Sound::Band(b) if *b.name == **id));
            if !still {
                l.hearing = None;
            } else if was != now {
                self.hear_again();
            }
        }
        if !ui.input(|i| i.pointer.any_down()) {
            self.tend_link();
        }
        // The song plays those itself.
        let linked = (self.sidebar.loops.editing.as_ref()).is_some_and(Editing::is_linked);
        let is_it = |h: &(String, MusicalTime)| h.0 == editor::CLIP;
        let heard = self.sidebar.loops.hearing.as_ref().is_some_and(is_it);
        if linked && heard && self.session.transient().playing {
            self.session.stop_preview();
        }
    }

    /// Make a ground of `heard`, unless it is the one there is.
    fn see(&mut self, heard: Arc<Analysis>) {
        let of = self.this_document();
        let tempo = &self.session.document().tempo;
        let l = &mut self.sidebar.loops;
        let same = |s: &Seen| s.of == of && Arc::ptr_eq(&s.heard, &heard) && s.tempo == *tempo;
        if l.ground.as_ref().is_some_and(same) {
            return;
        }
        l.grounds += 1;
        l.ground = Some(Seen {
            of,
            ground: Ground::new(tempo, heard.clone()),
            heard,
            tempo: tempo.clone(),
            version: l.grounds,
        });
    }

    /// The song's chords as they are now, waited for if need be: for something
    /// about to be written over them.
    fn settled(&mut self) -> Ground {
        let heard = self.harmony.settle(&self.session);
        self.see(heard);
        let seen = self.sidebar.loops.ground.as_ref();
        seen.expect("just made").ground.clone()
    }

    /// Clips that are being edited may have been undone, moved or deleted, or
    /// the song around them changed.
    fn tend_link(&mut self) {
        let of = self.this_document();
        let (doc, revision) = (self.session.document(), self.session.revision());
        let l = &mut self.sidebar.loops;
        let Some(e) = &mut l.editing else { return };
        let Some(link) = &mut e.link else { return };
        if link.of == of && link.seen == revision {
            return;
        }
        let made = |&(t, c): &_| place::find(doc, t, c)?.made.clone();
        link.clips.retain(|c| made(c).is_some());
        let first = link.clips.first().and_then(made);
        let Some(first) = first.filter(|_| link.of == of) else {
            l.editing = None;
            return;
        };
        link.seen = revision;
        link.by_hand = by_hand(doc, &link.clips);
        link.around = None;
        let mut recipe = first.recipe;
        if link.clips.len() > 1 {
            recipe.chair = None;
        }
        if recipe != e.recipe {
            e.take(recipe);
        }
    }

    /// The song without the clips that are being edited, which is what they
    /// are written over.
    fn around(&mut self) -> Option<(u64, Ground)> {
        let l = &mut self.sidebar.loops;
        let link = l.editing.as_mut()?.link.as_mut()?;
        if link.around.is_none() {
            l.grounds += 1;
            let ground = Ground::around(self.session.document(), &link.clips);
            link.around = Some((l.grounds, ground));
        }
        link.around.clone()
    }

    /// The next bar line there is to come in on, or the one the playhead is
    /// after if the song is not playing.
    fn next_bar(&self, ground: &Ground) -> MusicalTime {
        let t = self.session.transient();
        let bar = ground.bar_line(t.playhead);
        match t.playing && bar < t.playhead {
            true => bar + ground.bars(bar, 1),
            false => bar,
        }
    }

    /// What to ask the session for, to hear `id` with its first bar at `at`.
    fn wanted(&mut self, id: &str, at: MusicalTime) -> Option<Preview> {
        let l = &self.sidebar.loops;
        let m = &self.settings.browsers.loops;
        let nobody = Mix::default();
        let (recipe, mix) = match l.editing.as_ref().filter(|e| e.id == id) {
            Some(e) => (e.recipe.clone(), &e.mix),
            None => (l.recipe(id)?, &nobody),
        };
        let seen = l.ground.as_ref()?;
        let own = (l.editing.as_ref())
            .filter(|e| e.id == id)
            .and_then(|e| e.link.as_ref())
            .and_then(|k| k.around.as_ref());
        let ground = own.map_or(&seen.ground, |(_, g)| g).clone();
        let over = match own {
            Some(_) => &None,
            None => &m.over,
        };
        let recipe = fitted(&recipe, over, &ground, at);
        let doc = self.session.document();
        // "On the selected track" is whoever of them that track can be.
        let mut mix = mix.clone();
        let selected = self.driver.edit.selection.track();
        let selected = selected.filter(|_| self.settings.browsers.on_track);
        for &chair in recipe.players() {
            let can = |t: &TrackId| doc.track(*t).is_some_and(|t| place::takes(t, chair));
            if mix.track(chair).is_none() {
                mix.through.extend(selected.filter(can).map(|t| (chair, t)));
            }
        }
        let band = band(id, &recipe, doc, ground, at, &m.sounds, &mix);
        Some(Preview {
            start: Start::Bar,
            looped: true,
            gain_db: self.settings.browsers.volume_db,
            ..Preview::of(Sound::Band(Arc::new(band)))
        })
    }

    /// The one being heard, as it is now: the same band, with other notes.
    fn hear_again(&mut self) {
        let Some((id, at)) = self.sidebar.loops.hearing.clone() else {
            return;
        };
        if let Some(p) = self.wanted(&id, at) {
            self.session.revise_preview(p);
        }
    }

    fn hear_loop(&mut self, id: String) {
        if self.session.device().is_none() {
            self.hear(Some(Preview::of(Sound::Band(Arc::new(
                applause_session::Band::named(&id),
            )))));
            return;
        }
        let ground = self.settled();
        let at = match &self.sidebar.loops.editing {
            // One that is in the song is heard over the chords it is over.
            Some(e) if e.id == id && e.is_linked() => {
                self.around();
                self.linked_at().unwrap_or_default()
            }
            _ => self.next_bar(&ground),
        };
        if let Some(p) = self.wanted(&id, at) {
            self.session.preview(p);
            self.sidebar.loops.hearing = Some((id, at));
        }
    }

    /// Where the first bar of what is being edited in the song is.
    fn linked_at(&self) -> Option<MusicalTime> {
        let link = self.sidebar.loops.editing.as_ref()?.link.as_ref()?;
        let &(t, c) = link.clips.first()?;
        let clip = place::find(self.session.document(), t, c)?;
        let from = clip.made.as_ref()?.from;
        Some((clip.start - from).max(MusicalTime::ZERO))
    }

    /// Do what the library, or the window on one of them, asks.
    pub(super) fn perform_loop(&mut self, ask: Ask) {
        match ask {
            Ask::Hear(id) => self.hear_loop(id),
            Ask::HearEdited(false) => self.session.stop_preview(),
            Ask::HearEdited(true) => {
                let Some(e) = &self.sidebar.loops.editing else {
                    return;
                };
                if e.is_linked() && self.session.transient().playing {
                    self.status = "The song is playing it already".into();
                    return;
                }
                let id = e.id.clone();
                self.hear_loop(id);
            }
            Ask::Edit(id) => {
                let l = &mut self.sidebar.loops;
                if let Some(recipe) = l.recipe(&id) {
                    let title = crate::loops::called(&id);
                    l.editing = Some(Editing::new(&id, &title, recipe));
                }
            }
            Ask::Turned(more) => match self.editing_link() {
                true => self.write_again(more),
                false => self.hear_again(),
            },
            Ask::Mixed => self.hear_again(),
            Ask::Put {
                recipe,
                onto,
                apart,
            } => self.put_loop(&recipe, onto, apart),
            Ask::Tempo(bpm) => self
                .dispatch(vec![Intent::Command(
                    vec![TempoCommand::Set { bpm }.into()],
                )]),
            Ask::Meter(numer, denom) => {
                // From here on: what is before it stays as it is.
                let ground = self.settled();
                let t = self.session.transient().playhead;
                let at = ground.bar_line(t);
                self.dispatch(vec![Intent::Command(vec![
                    TempoCommand::SetTimeSignature { at, numer, denom }.into(),
                ])]);
            }
            Ask::Follow => {
                let doc = self.session.document();
                if let Some(e) = &mut self.sidebar.loops.editing {
                    let clips = e.link.as_ref().map_or(&[][..], |l| &l.clips);
                    if !Ground::without(doc, clips).has_chords() {
                        self.status = "There are no chords here for it to follow".into();
                        return;
                    }
                    e.recipe.changes = None;
                    if let Some(link) = &mut e.link {
                        link.around = None;
                    }
                    self.write_again(false);
                    self.status = "It follows the song's chords".into();
                }
            }
            Ask::Keep(name) => self.keep_loop(&name),
            Ask::Discard(name) => {
                self.status = match self.sidebar.loops.mine.delete(&name) {
                    Ok(()) => format!("Deleted {name}"),
                    Err(why) => format!("Not deleted: {why}"),
                };
            }
        }
    }

    /// Keep what is in the editor as one of the user's own.
    fn keep_loop(&mut self, name: &str) {
        let l = &mut self.sidebar.loops;
        let Some(e) = &l.editing else { return };
        let name = match l.mine.save(name, &e.recipe) {
            Ok(name) => name,
            Err(why) => {
                self.status = format!("Not kept: {why}");
                return;
            }
        };
        // It is that one from here on, and not a changed something else.
        if !e.is_linked() {
            let mut on = Editing::new(&format!("{MINE}{name}"), &name, e.recipe.clone());
            on.mix = e.mix.clone();
            let (id, heard) = (on.id.clone(), l.hearing.is_some());
            l.editing = Some(on);
            if heard {
                self.hear_loop(id);
            }
        }
        self.sidebar.loops.forget(&name);
        self.status = format!("Kept as {name}: it is under Mine");
    }

    fn editing_link(&self) -> bool {
        let e = self.sidebar.loops.editing.as_ref();
        e.is_some_and(Editing::is_linked)
    }

    /// Write the clips being edited again. `more` of the gesture that has
    /// already changed them once is the same step of the history.
    fn write_again(&mut self, more: bool) {
        let Some((_, ground)) = self.around() else {
            return;
        };
        let Some(e) = &self.sidebar.loops.editing else {
            return;
        };
        let Some(link) = &e.link else { return };
        let (clips, recipe) = (link.clips.clone(), e.recipe.clone());
        let mut ids = self.session.ids().clone();
        let cmds = place::rewrite(self.session.document(), &ground, &clips, &recipe, &mut ids);
        *self.session.ids() = ids;
        self.dispatch(vec![match more {
            true => Intent::Amend(cmds),
            false => Intent::Command(cmds),
        }]);
        let (doc, revision) = (self.session.document(), self.session.revision());
        let by_hand = by_hand(doc, &clips);
        let link = self
            .sidebar
            .loops
            .editing
            .as_mut()
            .and_then(|e| e.link.as_mut());
        if let Some(link) = link {
            (link.seen, link.by_hand) = (revision, by_hand);
        }
        self.hear_again();
    }

    /// Put `recipe` in the song.
    fn put_loop(&mut self, recipe: &Recipe, onto: Onto, apart: bool) {
        let ground = self.settled();
        let mut ids = self.session.ids().clone();
        let doc = self.session.document();
        let selected = self.driver.edit.selection.track();
        let transient = self.session.transient();
        let mut region = None;
        let (at, onto) = match onto {
            Onto::Track { track, at } => {
                let at = at.unwrap_or(transient.playhead);
                (at, place::Onto::Track(track))
            }
            Onto::NewTrack { at } => {
                region = doc.loop_region.filter(|_| at.is_none());
                (at.unwrap_or(transient.playhead), place::Onto::New)
            }
            // Not the song's: `App::drop_in_slot`.
            Onto::Slot { .. } => return,
            Onto::Selected => {
                region = doc.loop_region;
                (transient.playhead, place::Onto::Best(selected))
            }
        };
        let (at, len) = match region {
            Some((a, b)) => (a, b - a),
            None => {
                let at = ground.bar_line(at.max(MusicalTime::ZERO));
                (at, ground.bars(at, total(&ground.lap(recipe, at)).max(1)))
            }
        };
        let m = &self.settings.browsers.loops;
        let recipe = fitted(recipe, &m.over, &ground, at);
        let placed = place::place(doc, &ground, &recipe, (at, len), onto, &m.sounds, &mut ids);
        let placed = match placed {
            Ok(p) => p,
            Err(why) => {
                self.status = format!("{} was not put there: {why}", place::title(&recipe));
                return;
            }
        };
        let mut selection = Selection::new();
        for (track, clip) in &placed.clips {
            selection.add_clip(*track, *clip);
        }
        let bar = doc.tempo.bar_beat_at(at).bar;
        let said = format!("{} is in the song, from bar {bar}", place::title(&recipe));
        let drums = (recipe.chairs().iter().position(|c| *c == Chair::Drums))
            .and_then(|i| placed.clips.get(i))
            .map(|c| c.0);
        *self.session.ids() = ids;
        let done = self.driver.apply(
            &mut self.session,
            Outcome {
                edits: vec![Edit::Selection(selection)],
                ..Outcome::commands(placed.commands)
            }
            .saying(said),
        );
        self.absorb(done);
        if let Some(track) = drums.filter(|_| apart) {
            let mut ids = self.session.ids().clone();
            let cut = split(self.session.document(), &mut ids, track, &Split::Each);
            match cut {
                Ok((cmds, made)) => {
                    *self.session.ids() = ids;
                    let n = made.len();
                    let said = format!("{}, its drums on {n} tracks", place::title(&recipe));
                    let out = Outcome::commands(cmds).saying(said);
                    let done = self.driver.amend(&mut self.session, out);
                    self.absorb(done);
                }
                Err(why) => self.status = why,
            }
        }
        // The song has it now.
        if self.sidebar.loops.hearing.is_some() {
            self.session.stop_preview();
        }
    }

    /// `recipe` as `track` would play it from `at`, as a phrase: what a slot of
    /// the looper takes. Nothing is put in the song.
    pub(super) fn recipe_as_phrase(
        &mut self,
        recipe: &Recipe,
        track: TrackId,
        at: MusicalTime,
    ) -> Result<(Phrase, String), String> {
        let ground = self.settled();
        let m = &self.settings.browsers.loops;
        let recipe = fitted(recipe, &m.over, &ground, at);
        let at = ground.bar_line(at);
        let len = ground.bars(at, total(&ground.lap(&recipe, at)).max(1));
        let mut ids = self.session.ids().clone();
        let mut doc = self.session.document().clone();
        let onto = place::Onto::Track(track);
        let placed = place::place(&doc, &ground, &recipe, (at, len), onto, &m.sounds, &mut ids)?;
        for cmd in placed.commands {
            doc.apply(cmd);
        }
        let clip = (placed.clips.iter()).find(|c| c.0 == track);
        let notes = clip
            .and_then(|(t, c)| doc.track(*t)?.clips.iter().find(|x| x.id == *c))
            .map(|c| {
                c.notes
                    .iter()
                    .map(|n| PhraseNote {
                        pitch: n.pitch,
                        velocity: n.velocity,
                        start: n.start,
                        len: n.len,
                        channel: 0,
                    })
                    .collect()
            })
            .unwrap_or_default();
        let drums = recipe.chairs().first() == Some(&Chair::Drums);
        Ok((Phrase { notes, len, drums }, place::title(&recipe)))
    }

    /// Open the window on the selected clip, if that came from the library.
    fn edit_selected_loop(&mut self) {
        let doc = self.session.document();
        let selected = self.driver.edit.selection.clips();
        let one = (doc.tracks.iter())
            .flat_map(|t| t.clips.iter().map(move |c| (t.id, c)))
            .find(|(_, c)| selected.contains(c.id) && c.made.is_some());
        let Some((track, clip)) = one else {
            // Nothing in the song to edit: what is marked in the list, then.
            let marked = self.sidebar.loops.marked();
            match marked.filter(|_| self.sidebar.open && self.sidebar.tab == Tab::Loops) {
                Some(id) => self.perform_loop(Ask::Edit(id)),
                None => {
                    self.status = "Select a clip that was made from a loop, \
                                   or a loop in the browser"
                        .into();
                }
            }
            return;
        };
        let clips = place::made_with(doc, track, clip.id);
        let made = clip.made.as_ref().expect("found by it");
        let mut recipe = made.recipe.clone();
        let mut title = place::title(&recipe);
        if clips.len() > 1 {
            recipe.chair = None;
            title = recipe.name().to_string();
        }
        let link = Link {
            of: self.this_document(),
            by_hand: by_hand(doc, &clips),
            clips,
            seen: self.session.revision(),
            around: None,
        };
        self.session.stop_preview();
        self.sidebar.loops.editing = Some(Editing::on(&title, recipe, link));
    }

    /// Perform one of the library's verbs. Returns whether it was one.
    pub(super) fn perform_loops(&mut self, id: &str) -> bool {
        match id {
            "view.browse-loops" => {
                self.sidebar.open = true;
                self.sidebar.turn_to(Tab::Loops);
                self.session.stop_preview();
            }
            "view.edit-loop" => self.edit_selected_loop(),
            "view.detach-loop" => {
                let l = &mut self.sidebar.loops;
                l.detached = !l.detached;
                if l.editing.is_none() {
                    self.edit_selected_loop();
                }
            }
            "loops.hear" => {
                let l = &self.sidebar.loops;
                if l.hearing.is_some() {
                    self.session.stop_preview();
                } else if l.editing.is_some() {
                    self.perform_loop(Ask::HearEdited(true));
                } else if let Some(id) = l.marked() {
                    self.perform_loop(Ask::Hear(id));
                } else {
                    self.status = "No loop is chosen in the browser".into();
                }
            }
            "loops.insert" | "loops.insert-apart" => {
                let l = &self.sidebar.loops;
                let edited = l.editing.as_ref().filter(|e| !e.is_linked());
                let recipe = match edited {
                    Some(e) => Some(e.recipe.clone()),
                    None => l.marked().and_then(|id| l.recipe(&id)),
                };
                let apart = id == "loops.insert-apart";
                let onto = match apart {
                    true => Onto::NewTrack { at: None },
                    false => Onto::Selected,
                };
                match recipe {
                    Some(r) => self.put_loop(&r, onto, apart),
                    None => self.status = "No loop is chosen in the browser".into(),
                }
            }
            "loops.randomise" => {
                let dice = self.session.revision() as u32 ^ self.sidebar.loops.grounds as u32;
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.subsec_millis());
                match &mut self.sidebar.loops.editing {
                    Some(e) => {
                        e.recipe.randomise(dice.wrapping_add(now));
                        self.perform_loop(Ask::Turned(false));
                    }
                    None => self.status = "Open a loop first: Edit Loop…".into(),
                }
            }
            _ => return false,
        }
        true
    }

    /// The window on one loop, over the arrangement or on its own.
    pub(super) fn loop_window(&mut self, ui: &mut Ui) -> Vec<Intent> {
        if self.sidebar.loops.editing.is_none() {
            return Vec::new();
        }
        let ctx = ui.ctx().clone();
        let heading = self
            .sidebar
            .loops
            .editing
            .as_ref()
            .expect("is open")
            .heading();
        if self.sidebar.loops.detached {
            let builder = egui::ViewportBuilder::default()
                .with_app_id(APP_ID)
                .with_title(heading)
                .with_inner_size([760.0, 640.0])
                .with_window_level(self.window_level());
            return ctx.show_viewport_immediate(
                egui::ViewportId::from_hash_of(LOOP_VIEWPORT),
                builder,
                |ui, class| {
                    let close = ui.input(|i| i.viewport().close_requested());
                    let mut out = self.own_keyboard(ui, class);
                    let drawn = egui::CentralPanel::default().show(ui, |ui| {
                        let scroll = egui::ScrollArea::vertical().auto_shrink(false);
                        scroll.show(ui, |ui| self.edit_loop(ui)).inner
                    });
                    out.extend(drawn.inner);
                    if close {
                        self.sidebar.loops.editing = None;
                    }
                    out
                },
            );
        }
        let screen = ctx.viewport_rect();
        let left = match self.sidebar.open {
            true => self.sidebar.width,
            false => crate::sidebar_tabs::RAIL_W,
        };
        let wide = (screen.width() - left - 40.0).clamp(380.0, 660.0);
        let tall = (screen.height() - 130.0).max(200.0);
        let mut open = true;
        let shown = egui::Window::new(heading)
            .id(egui::Id::new("loop editor"))
            .open(&mut open)
            .collapsible(false)
            .resizable([true, false])
            .default_size([wide, tall])
            .min_width(380.0)
            .default_pos(egui::pos2(left + 16.0, screen.top() + 74.0))
            .show(&ctx, |ui| {
                egui::ScrollArea::vertical()
                    .max_height(tall)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        // Clear of the scroll bar, if there has to be one.
                        ui.set_max_width(ui.available_width() - 8.0);
                        self.edit_loop(ui)
                    })
                    .inner
            });
        if !open {
            self.sidebar.loops.editing = None;
            self.session.stop_preview();
        }
        shown.and_then(|s| s.inner).unwrap_or_default()
    }

    fn edit_loop(&mut self, ui: &mut Ui) -> Vec<Intent> {
        let mut out = Vec::new();
        let own = self.around();
        let Some(seen) = &self.sidebar.loops.ground else {
            return out;
        };
        let (version, ground) = own.unwrap_or_else(|| (seen.version, seen.ground.clone()));
        let anchor = self.sidebar.loops.hearing.as_ref().map(|h| h.1);
        let at = match self.linked_at() {
            Some(at) => at,
            None => anchor.unwrap_or_else(|| ground.bar_line(self.session.transient().playhead)),
        };
        // Taken out for the call, because it draws from the rest of it.
        let Some(mut e) = self.sidebar.loops.editing.take() else {
            return out;
        };
        let now = self.session.previewing();
        let over = self.settings.browsers.loops.over.clone();
        let t = self.session.transient();
        let in_song = t.playing && e.is_linked();
        let live = editor::Live {
            ground: &ground,
            version,
            at,
            now: now.as_ref(),
            playhead: in_song.then_some(t.playhead - at),
            doc: self.session.document(),
            memory: &mut self.settings.browsers.loops,
        };
        e.show(ui, live, &mut out);
        self.sidebar.loops.editing = Some(e);
        self.browsers_changed |= self.settings.browsers.loops.over != over;
        // The line over the picture follows what is heard, whether or not the
        // browser is open to ask for it.
        if now.is_some_and(|n| !matches!(n.stage, Stage::Failed(_))) {
            crate::pace::next(ui.ctx(), 0.0);
        }
        out
    }
}

fn by_hand(doc: &applause_model::document::Document, clips: &[(TrackId, ClipId)]) -> bool {
    clips.iter().any(|(t, c)| {
        let clip = place::find(doc, *t, *c);
        clip.is_some_and(|c| c.made.as_ref().is_some_and(|m| !m.is_as_written(c)))
    })
}
