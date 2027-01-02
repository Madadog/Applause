//! **The generic parameter editor** — a slider per knob, in a floating window.
//!
//! What a plugin without a GUI gets, and the fallback for one whose GUI will
//! not load: a plugin that refuses to open its own window is still a working
//! processor, and an ugly list of sliders beats an unreachable one.
//!
//! # Where the parameters come from
//!
//! `Session::params`, which the session read from the plugin when it was
//! built. Not from the plugin itself: by the time this window exists it
//! belongs to the engine, and asking it anything from here would race the
//! audio callback.
//!
//! The *values* come from the **document**: `PluginInstance::params` is what
//! the user set, what a project saves, and what an undo restores. A parameter
//! the user has never touched has no entry there, and the slider shows what
//! the plugin reported at instantiation.
//!
//! A knob drag follows the fader's rule ([`crate::intent::drag`]): one undo
//! entry per sweep, with every intermediate value reaching the engine.
//!
//! # Layout
//!
//! With the `plugin_columns` setting (on by default) the rows are packed into
//! side-by-side columns of at most [`MAX_ROWS`], keeping a plugin's sections
//! whole where they fit, and the window shows up to [`MAX_COLUMNS`] of them
//! before it scrolls sideways — see [`columns`]. Past that a button per section
//! scrolls to it. Off, one long list.
//!
//! A parameter whose values have names is a dropdown; one named exactly
//! Off/On is a checkbox; one with groups (a SoundFont's banks) or too many
//! names for a dropdown opens a browser window instead — see [`browser`].

use egui::{pos2, vec2, Align2, FontId, Rect, Sense, Stroke, Ui};

use applause_edit::ops::lanes::on as lane_for;
use applause_model::automation::{AutomationCommand, AutomationTarget};
use applause_model::document::Document;
use applause_model::ids::{IdAlloc, ProcessorId, TrackId};
use applause_model::plugin::{PluginCommand, PluginInstance, PluginRef, PluginSlot};
use applause_session::ParamInfo;

use crate::clavier::Place;
use crate::clicks::Twice as _;
use crate::faces::desk::Unit;
use crate::intent::{self, Intent};
use crate::theme;

/// A parameter row's height, and how much of it the name gets.
const ROW_H: f32 = 18.0;
const NAME_W: f32 = 104.0;
const READOUT_W: f32 = 62.0;
/// What the buttons above the parameters take where one of them is for outputs.
const ROW_W: f32 = 440.0;

/// The column layout: a column's width, the gap between columns, how many
/// rows one may hold, and how many are shown before the window scrolls.
const COL_W: f32 = 260.0;
const COL_GAP: f32 = 14.0;
pub const MAX_ROWS: usize = 22;
pub const MAX_COLUMNS: usize = 4;

/// More names than this and a choice is browsed rather than dropped down.
const BROWSE_AT: usize = 24;

/// One parameter row's widget id. Absolute, like [`crate::rack::slot_id`]:
/// `(processor, param)` already names it uniquely, so a test can find it.
pub fn param_id(processor: ProcessorId, param: u32) -> egui::Id {
    egui::Id::new(("param", processor.get(), param))
}

/// Whether a button went down on this layer just now, whatever it was on.
fn pressed_on(ctx: &egui::Context, layer: egui::LayerId) -> bool {
    let at = ctx.input(|i| i.pointer.any_pressed().then(|| i.pointer.interact_pos()).flatten());
    at.is_some_and(|at| ctx.layer_id_at(at) == Some(layer))
}

/// Where a processor is in the document. A window holds a [`ProcessorId`]
/// because that survives a reorder, and every *command* needs the slot it
/// currently occupies.
pub fn site(doc: &Document, processor: ProcessorId) -> Option<(TrackId, PluginSlot)> {
    for t in doc.strips() {
        if t.instrument.as_ref().is_some_and(|i| i.id == processor) {
            return Some((t.id, PluginSlot::Instrument));
        }
        if let Some(n) = t.fx.iter().position(|f| f.id == processor) {
            return Some((t.id, PluginSlot::Fx(n)));
        }
    }
    None
}

/// One open editor.
pub struct Inspector<'a> {
    pub doc: &'a Document,
    pub processor: ProcessorId,
    /// What the plugin says its knobs are.
    pub params: &'a [ParamInfo],
    /// What is wrong with it, if anything is.
    pub marks: &'a crate::apart::Marks,
    /// Why its own editor was not opened instead of this.
    pub refused: Option<&'a str>,
    /// How far from the left the timeline begins.
    pub left: f32,
    /// For minting a lane id when a parameter is automated.
    pub ids: &'a mut IdAlloc,
    /// Lay the parameters out in columns (the `plugin_columns` setting).
    pub columns: bool,
    /// Where the transport is: a parameter whose lane has it shows what the
    /// lane reads there, since that is what is heard.
    pub now: applause_time::MusicalTime,
    /// What the window is listening to. Both sides of the processor are asked
    /// for already; a picture that wants more says so here, every frame, as
    /// [`Ear::Face`](crate::ears::Ear::Face).
    pub ears: &'a mut crate::ears::Ears,
    /// What is above the parameters, which is the same whatever they are.
    pub trim: crate::plate::Trim<'a>,
    /// What a built-in's own face is drawn with — see [`crate::faces`].
    pub given: crate::faces::Given<'a>,
}

/// What the window decided this frame.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Edited {
    pub intents: Vec<Intent>,
    /// Whether the window should go. The app owns the list of open editors.
    pub close: bool,
    /// Whether the window was pressed, anywhere on it.
    pub pressed: bool,
}

impl<'a> Inspector<'a> {
    pub fn show(mut self, ui: &mut Ui) -> Edited {
        let mut out = Edited::default();
        // A processor that has gone — removed, or its track deleted — takes its
        // window with it.
        let Some((track, slot)) = site(self.doc, self.processor) else {
            out.close = true;
            return out;
        };
        let Some(instance) = self.instance(track, slot) else {
            out.close = true;
            return out;
        };

        let mut open = true;
        let title = crate::rack::name(instance);
        let width = self.width();
        let mut window = egui::Window::new(&title);
        if let Some(w) = width {
            // Sized to its columns every frame — so the setting, or another
            // bank's parameter count, reshapes it — rather than egui's
            // default 340×420, which a fixed window would otherwise keep.
            window = window.auto_sized().min_width(w).max_width(w);
        }
        let shown = window
            // Keyed by the processor, not the title: two instances of the same
            // plugin are two windows.
            .id(egui::Id::new(("inspector", self.processor.get())))
            .open(&mut open)
            .collapsible(true)
            // In columns the window is as big as the columns it shows.
            .resizable(!self.columns)
            .default_width(NAME_W + READOUT_W + 160.0)
            // Beside the browser and the track headers where there is room, below the
            // menu bar, and stepped by the processor id so several editors do not
            // stack exactly.
            .default_pos(
                ui.ctx().viewport_rect().min
                    + egui::vec2(self.left + 24.0, 64.0)
                    + egui::Vec2::splat((self.processor.get() % 8) as f32 * 22.0),
            )
            .show(ui.ctx(), |ui| {
                let name = self.doc.track(track).map_or("", |t| t.name.as_str());
                let place = format!("{name} · {slot}");
                let row = ui.scope(|ui| {
                    crate::plate::title(ui, self.trim.gauges, self.processor, &place);
                });
                let row = row.response.interact(egui::Sense::click());
                crate::a11y::button(&row, "About this window");
                row.on_hover_text("Right-click: what such a window shows").context_menu(|ui| {
                    for (label, verb) in [
                        ("Parameters in Columns", "audio.knobs-in-columns"),
                        ("A Keyboard Under Each Instrument", "audio.keys-in-windows"),
                        ("A Strip Over Each Plugin's Own Window", "audio.strips-over-windows"),
                    ] {
                        if crate::offer::tick(ui, label, verb) {
                            out.intents.push(Intent::act(verb));
                        }
                    }
                });
                ui.horizontal(|ui| {
                    out.intents
                        .extend(crate::plate::bypass(ui, track, slot, instance));
                    out.intents.extend(crate::faces::presets::button(
                        ui,
                        self.trim.presets,
                        track,
                        slot,
                        instance,
                    ));
                    if instance.plugin.oversamples() {
                        out.intents
                            .extend(crate::plate::oversampling(ui, track, slot, instance));
                    }
                    if instance.plugin.hears_another() || instance.sidechain.is_some() {
                        out.intents
                            .extend(self.sidechain(ui, track, slot, instance));
                    }
                    let plays = self.doc.track(track).filter(|_| slot == PluginSlot::Instrument);
                    if let Some(t) = plays.filter(|t| crate::outs::any(t, &self.marks.offers)) {
                        out.intents.extend(crate::outs::button(ui, self.doc, t, &self.marks.offers));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .button("remove")
                            .on_hover_text("Take this plugin off the chain")
                            .clicked()
                        {
                            out.intents
                                .push(Intent::Command(vec![
                                    PluginCommand::Remove { track, slot }.into()
                                ]));
                            out.close = true;
                        }
                    });
                });

                if let PluginRef::SoundFont { path } = &instance.plugin {
                    out.intents.extend(soundfont_file(ui, track, path));
                }

                let site = (track, slot, instance);
                if !crate::apart::notice(ui, self.marks, self.refused, site, &mut out.intents) {
                    return;
                }
                if self.params.is_empty() {
                    ui.label(
                        egui::RichText::new("this plugin reports no parameters")
                            .color(theme::text_dim()),
                    );
                    self.keyboard(ui, track, &mut out);
                    return;
                }

                ui.separator();
                out.intents.extend(self.body(ui, track, slot, instance));
                self.keyboard(ui, track, &mut out);
            });
        out.close |= !open;
        out.pressed = shown.is_some_and(|w| pressed_on(ui.ctx(), w.response.layer_id));
        out
    }

    /// The last row: what an instrument is being played, and a way to play it.
    fn keyboard(&mut self, ui: &mut Ui, track: TrackId, out: &mut Edited) {
        if let Some(boards) = &mut self.trim.boards {
            let kit = self.trim.kit.as_deref();
            out.intents
                .extend(boards.show(ui, Place::Window, self.processor, track, kit));
        }
    }

    /// How wide what is in the window wants to be, or `None` to leave it to
    /// the window. Worked out before the window, which has to be told: a
    /// window sized from its contents would be sized from a scroll area, which
    /// is as narrow as it is allowed to be.
    fn width(&self) -> Option<f32> {
        let plugin = self.doc.processor(self.processor).map(|p| &p.plugin);
        plugin
            .and_then(|p| crate::faces::width(p, self.given.remembered))
            .or_else(|| {
                // One with a knob or none is still as wide as the row over them.
                let tracks = &self.doc.tracks;
                let its = |t: &&applause_model::Track| t.instrument.as_ref().is_some_and(|i| i.id == self.processor);
                let outputs = tracks.iter().find(its).is_some_and(|t| crate::outs::any(t, &self.marks.offers));
                let least = if outputs { ROW_W } else { 0.0 };
                self.columns.then(|| width_of(&columns(self.params)).max(least))
            })
    }

    /// What is in the window, under its title row: the processor's face, if it
    /// has one, or the parameters.
    fn body(
        &mut self,
        ui: &mut Ui,
        track: TrackId,
        slot: PluginSlot,
        instance: &PluginInstance,
    ) -> Vec<Intent> {
        let mut out = Vec::new();
        if crate::faces::show(self, ui, track, slot, instance, &mut out) {
            return out;
        }
        let cols = self.columns.then(|| columns(self.params));
        // Lifted out of `self` so the loop can borrow it mutably: a row
        // that mints a lane id needs `&mut self.ids`.
        let params = self.params;
        if let Some(cols) = &cols {
            let mut area = egui::ScrollArea::both()
                .id_salt("columns")
                .max_width(width_of(cols))
                .max_height(560.0);
            if cols.len() > MAX_COLUMNS {
                if let Some(col) = section_buttons(ui, cols) {
                    area = area.horizontal_scroll_offset(col as f32 * (COL_W + COL_GAP));
                }
            }
            area.show(ui, |ui| {
                let spacing = ui.spacing().item_spacing;
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = COL_GAP;
                    for col in cols {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing = spacing;
                            ui.set_width(COL_W);
                            for item in col {
                                match item {
                                    Item::Heading(text) => heading(ui, text),
                                    Item::Param(info) => {
                                        out.extend(self.param(ui, track, slot, instance, info))
                                    }
                                }
                            }
                        });
                    }
                });
            });
        } else {
            egui::ScrollArea::vertical()
                .max_height(420.0)
                .show(ui, |ui| {
                    let mut section = None;
                    for info in params {
                        if info.section.is_some() && info.section != section {
                            section = info.section.clone();
                            heading(ui, section.as_deref().unwrap_or_default());
                        }
                        out.extend(self.param(ui, track, slot, instance, info));
                    }
                });
        }
        out
    }

    /// Right-click a parameter's control: put it back, type a number, give it
    /// an automation lane or take it away, or bind a MIDI controller to it.
    /// Called every frame, because it also draws the field a number is typed
    /// in.
    ///
    /// **This window is the only place that can create a plugin-parameter
    /// lane**, because that needs the parameter's range and this is the only
    /// surface holding a [`ParamInfo`]. (`automation.add-lane` cannot name a
    /// plugin parameter.)
    pub(crate) fn automation_menu(
        &mut self,
        resp: &egui::Response,
        track: TrackId,
        slot: PluginSlot,
        info: &ParamInfo,
        value: f64,
        unit: Unit,
    ) -> Vec<Intent> {
        let mut out = Vec::new();
        let set = |v: f32| {
            Intent::Command(vec![PluginCommand::SetParam {
                track,
                slot,
                param: info.id,
                value: v.into(),
            }
            .into()])
        };
        if let Some(v) = typing(resp, self.processor, info, unit) {
            out.push(set(v));
        }
        let target = AutomationTarget::PluginParam {
            processor: self.processor,
            param: info.id,
        };
        let existing = lane_for(self.doc, track, target);
        let bound = self
            .doc
            .cc_bindings
            .iter()
            .find(|b| b.track == track && b.target == target)
            .map(|b| b.cc);
        resp.context_menu(|ui| {
            let rest = format!("Reset to {}", unit.say(info, info.default));
            let moved = (value - f64::from(info.default)).abs() > 1e-6;
            if ui.add_enabled(moved, egui::Button::new(rest)).clicked() {
                out.push(set(info.default));
                ui.close();
            }
            if info.choices.is_empty() && ui.button("Type a Value…").clicked() {
                let text = unit.say(info, value as f32);
                let typed = Typed(self.processor, info.id, text, false);
                ui.data_mut(|d| d.insert_temp(typing_id(), Some(typed)));
                ui.close();
            }
            ui.separator();
            match existing {
                Some(lane) => {
                    if ui.button("Show Automation").clicked() {
                        out.push(Intent::Automate(track, target));
                        ui.close();
                    }
                    if ui.button("Remove Automation").clicked() {
                        out.push(Intent::Command(vec![AutomationCommand::RemoveLane {
                            track,
                            lane,
                        }
                        .into()]));
                        ui.close();
                    }
                }
                None => {
                    // The lane takes the plugin's own range (so it still
                    // draws right when the plugin is missing) and is empty:
                    // adding it does not change the sound.
                    if ui.button("Automate").clicked() {
                        out.push(Intent::Automate(track, target));
                        ui.close();
                    }
                }
            }
            out.extend(crate::modulation::menu(ui, self.doc, track, target));
            if ui.button("Follow a Sound…").clicked() {
                out.push(Intent::Follow(track, target));
                ui.close();
            }
            ui.separator();
            // A binding needs the parameter's range too, so the arm carries
            // it (see `applause_edit::learn::Arm`); a neutral 0..1 would drive
            // a 20 Hz–20 kHz cutoff across the bottom thousandth of its sweep.
            if ui.button("Learn MIDI CC").clicked() {
                out.push(Intent::Learn(Some(applause_edit::learn::Arm {
                    track,
                    target,
                    min: info.min.into(),
                    max: info.max.into(),
                })));
                ui.close();
            }
            if let Some(cc) = bound {
                if ui.button(format!("Forget CC {cc}")).clicked() {
                    out.push(Intent::Command(vec![
                        applause_model::learn::LearnCommand::ClearCcBinding { cc }.into(),
                    ]));
                    ui.close();
                }
            }
        });
        out
    }

    /// Borrowed from the *document*, not from `self`, so a row may take `&mut
    /// self` while holding one.
    fn instance(&self, track: TrackId, slot: PluginSlot) -> Option<&'a PluginInstance> {
        let t = self.doc.track(track)?;
        match slot {
            PluginSlot::Instrument => t.instrument.as_ref(),
            PluginSlot::Fx(i) => t.fx.get(i),
        }
    }

    /// The side-chain picker, which also shows which track a plugin is keyed
    /// from. The built-in compressor and gate take a side-chain, and a CLAP
    /// plugin gets it on aux input port 1.
    ///
    /// The list is every track but this one — the model's own rule, since a
    /// slot detecting its own track is a feedback path that `Document::apply`
    /// rejects.
    fn sidechain(
        &self,
        ui: &mut Ui,
        track: TrackId,
        slot: PluginSlot,
        instance: &PluginInstance,
    ) -> Vec<Intent> {
        let mut out = Vec::new();
        let named = |id: Option<TrackId>| match id.and_then(|id| self.doc.track(id)) {
            Some(t) => t.name.clone(),
            None => "none".to_string(),
        };
        egui::ComboBox::from_id_salt(("sidechain", self.processor.get()))
            .selected_text(
                egui::RichText::new(format!("side-chain: {}", named(instance.sidechain))).small(),
            )
            .width(124.0)
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(instance.sidechain.is_none(), "none")
                    .clicked()
                {
                    out.push(Intent::Command(vec![PluginCommand::ClearSidechain {
                        track,
                        slot,
                    }
                    .into()]));
                    ui.close();
                }
                for t in self.doc.tracks.iter().filter(|t| t.id != track) {
                    let on = instance.sidechain == Some(t.id);
                    if ui.selectable_label(on, &t.name).clicked() {
                        out.push(Intent::Command(vec![PluginCommand::SetSidechain {
                            track,
                            slot,
                            source: t.id,
                        }
                        .into()]));
                        ui.close();
                    }
                }
            })
            .response
            .on_hover_text("The track this plugin listens to instead of its own: a kick, to have a bass make room for it");
        out
    }

    /// One parameter: its name, a bar, and the number.
    fn param(
        &mut self,
        ui: &mut Ui,
        track: TrackId,
        slot: PluginSlot,
        instance: &PluginInstance,
        info: &ParamInfo,
    ) -> Vec<Intent> {
        let mut out = Vec::new();
        if !info.choices.is_empty() {
            let (value, _) = reads(self.doc, track, instance, info, self.now);
            return self.choice(ui, track, slot, instance, info, value);
        }
        let size = vec2(ui.available_width().max(NAME_W + READOUT_W + 40.0), ROW_H);
        let id = param_id(self.processor, info.id);
        // Scrolled out of sight, a row is its height and nothing else: a
        // synthesizer can have thousands. Except the one in hand, which goes on
        // being dragged wherever it has got to.
        let here = Rect::from_min_size(ui.cursor().min, size);
        if !ui.is_rect_visible(here) && !ui.ctx().is_being_dragged(id) {
            ui.allocate_space(size);
            return out;
        }
        let (value, driven) = reads(self.doc, track, instance, info, self.now);
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let p = ui.painter_at(rect);

        p.text(
            rect.left_center() + vec2(2.0, 0.0),
            Align2::LEFT_CENTER,
            theme::elide(short_name(info), 18),
            FontId::proportional(10.0),
            theme::text(),
        );
        p.text(
            rect.right_center() + vec2(-2.0, 0.0),
            Align2::RIGHT_CENTER,
            readout(info, value),
            FontId::monospace(10.0),
            theme::text_dim(),
        );

        let bar = Rect::from_min_max(
            pos2(rect.min.x + NAME_W, rect.min.y + 4.0),
            pos2(rect.max.x - READOUT_W, rect.max.y - 4.0),
        );
        if bar.width() < 8.0 {
            return out;
        }
        let resp = ui.interact(bar, id, Sense::click_and_drag());
        crate::a11y::slider(&resp, &info.name, value);
        let resp = match driven {
            true => resp.on_hover_text(
                "Automated: this shows the lane where the transport is.\nDrag to move the whole ride — or the stretch picked out on its lane",
            ),
            false => resp,
        };
        out.extend(self.automation_menu(&resp, track, slot, info, value, Unit::Plain));

        p.rect_filled(bar, 2.0, theme::void());
        let travel = travel(info, value);
        p.rect_filled(
            Rect::from_min_max(bar.min, pos2(bar.min.x + travel * bar.width(), bar.max.y)),
            2.0,
            match driven {
                true => theme::lane_curve().gamma_multiply(0.8),
                false => theme::clip_midi(),
            },
        );
        // The plugin's reset value, always drawn: "what was this before I
        // touched it" answered without a menu.
        let home = bar.min.x + info.travel(info.default) * bar.width();
        p.line_segment(
            [pos2(home, bar.min.y), pos2(home, bar.max.y)],
            Stroke::new(1.0, theme::grid_bar()),
        );

        // Double-click resets, checked before the drag arms so the reset is not
        // overwritten by this frame's pointer position.
        if resp.twice() {
            out.push(Intent::Command(vec![PluginCommand::SetParam {
                track,
                slot,
                param: info.id,
                value: info.default as f64,
            }
            .into()]));
            intent::end_drag(ui, id);
            return out;
        }
        out.extend(intent::drag(ui, &resp, id, |pos| {
            let at = ((pos.x - bar.min.x) / bar.width()).clamp(0.0, 1.0);
            PluginCommand::SetParam {
                track,
                slot,
                param: info.id,
                value: quantise(info, at) as f64,
            }
            .into()
        }));
        out
    }
}

impl Inspector<'_> {
    /// A parameter whose values have names — a mode switch, a SoundFont's
    /// presets: its name and a dropdown of the names. A list long enough to
    /// browse gets a step either way beside it, because trying the next preset
    /// is most of what a preset list is for.
    fn choice(
        &mut self,
        ui: &mut Ui,
        track: TrackId,
        slot: PluginSlot,
        instance: &PluginInstance,
        info: &ParamInfo,
        value: f64,
    ) -> Vec<Intent> {
        let mut out = Vec::new();
        let set = |v: f32| -> Intent {
            Intent::Command(vec![PluginCommand::SetParam {
                track,
                slot,
                param: info.id,
                value: v as f64,
            }
            .into()])
        };
        let current = info
            .choices
            .iter()
            .rposition(|(v, _)| (*v as f64) <= value + 1e-3)
            .unwrap_or(0);
        let width = ui.available_width().max(NAME_W + READOUT_W + 40.0);
        let switch = matches!(&info.choices[..], [(a, off), (b, on)]
            if *a == 0.0 && *b == 1.0 && off == "Off" && on == "On");
        let browse = !info.groups.is_empty() || info.choices.len() > BROWSE_AT;
        let browser_id = egui::Id::new(("browse", self.processor.get(), info.id));
        let mut anchor = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            // The automation menu lives on the name rather than on the
            // dropdown: in egui a context menu on a widget closes that
            // widget's own popup on a left click (they share its popup id), so
            // a dropdown that also had one could never be opened.
            let (name, name_resp) = ui.allocate_exact_size(vec2(NAME_W, ROW_H), Sense::click());
            out.extend(self.automation_menu(&name_resp, track, slot, info, value, Unit::Plain));
            ui.painter().text(
                name.left_center() + vec2(2.0, 0.0),
                Align2::LEFT_CENTER,
                theme::elide(short_name(info), 18),
                FontId::proportional(10.0),
                theme::text(),
            );
            let n = info.choices.len();
            let label = &info.choices[current].1;
            if switch {
                let mut on = current == 1;
                let tick = ui.add(egui::Checkbox::without_text(&mut on));
                tick.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::WidgetType::Checkbox,
                        true,
                        on,
                        info.name.clone(),
                    )
                });
                if tick.changed() {
                    out.push(set(on as u8 as f32));
                }
                return;
            }
            if browse {
                let mut state = Browse::get(ui.ctx(), browser_id);
                let w = (width - NAME_W - 2.0 * 22.0 - 12.0).max(60.0);
                let button = ui
                    .add_sized(
                        [w, ROW_H],
                        egui::Button::new(
                            egui::RichText::new(theme::elide(label, (w / 6.0) as usize)).size(10.0),
                        )
                        .selected(state.open),
                    )
                    .on_hover_text(format!("{label} — click to browse all {n}"));
                button.widget_info(|| {
                    let mut w = egui::WidgetInfo::labeled(
                        egui::WidgetType::Button,
                        true,
                        info.name.clone(),
                    );
                    w.current_text_value = Some(label.clone());
                    w
                });
                if button.clicked() {
                    state.open = !state.open;
                    // Opened on the group that is playing, not the one last
                    // looked at.
                    state.group = info.group_of(value as f32);
                    state.search.clear();
                    state.put(ui.ctx(), browser_id);
                }
                anchor = Some(button.rect);
                if ui.small_button("<").on_hover_text("Previous").clicked() {
                    out.push(set(info.choices[(current + n - 1) % n].0));
                }
                if ui.small_button(">").on_hover_text("Next").clicked() {
                    out.push(set(info.choices[(current + 1) % n].0));
                }
                return;
            }
            let steps_shown = n > 8;
            let steps = if steps_shown { 2.0 * 22.0 } else { 0.0 };
            let combo = egui::ComboBox::from_id_salt(("choice", self.processor.get(), info.id))
                .selected_text(egui::RichText::new(&info.choices[current].1).size(10.0))
                .width((width - NAME_W - steps - 12.0).max(60.0))
                .height(320.0)
                .show_ui(ui, |ui| {
                    for (v, label, line) in info.listed() {
                        let on = v == info.choices[current].0;
                        if crate::choices::row(ui, on, label, line) {
                            out.push(set(v));
                        }
                    }
                })
                .response;
            // Named for the parameter, so a screen reader says "voices, Poly"
            // rather than an unattributed "Poly" — the visible name is painted
            // beside it, which is nothing to an accessibility tree.
            let shown = info.choices[current].1.clone();
            combo.widget_info(|| {
                let mut w =
                    egui::WidgetInfo::labeled(egui::WidgetType::ComboBox, true, info.name.clone());
                w.current_text_value = Some(shown.clone());
                w
            });
            if steps_shown {
                if ui.small_button("<").on_hover_text("Previous").clicked() {
                    out.push(set(info.choices[(current + n - 1) % n].0));
                }
                if ui.small_button(">").on_hover_text("Next").clicked() {
                    out.push(set(info.choices[(current + 1) % n].0));
                }
            }
        });
        if browse {
            let title = format!("{} — {}", crate::rack::name(instance), info.name);
            if let Some(v) = browser(ui.ctx(), browser_id, &title, info, current, anchor) {
                out.push(set(v));
            }
        }
        out
    }
}

/// A number being typed for a parameter, and whether its field has had the
/// keyboard yet. One at a time, whichever window it is in.
#[derive(Clone, Debug)]
struct Typed(ProcessorId, u32, String, bool);

fn typing_id() -> egui::Id {
    egui::Id::new("typing a parameter")
}

/// The field a value is typed in, over the control it is for, while there is
/// one. Enter gives the value; Escape, or clicking elsewhere, forgets it.
fn typing(
    resp: &egui::Response,
    processor: ProcessorId,
    info: &ParamInfo,
    unit: Unit,
) -> Option<f32> {
    let ctx = &resp.ctx;
    let held: Option<Typed> = ctx.data(|d| d.get_temp(typing_id())).flatten();
    let Typed(_, _, mut text, shown) = held.filter(|t| (t.0, t.1) == (processor, info.id))?;
    let field = egui::Area::new(typing_id().with("field"))
        .order(egui::Order::Foreground)
        .fixed_pos(resp.rect.center())
        .pivot(egui::Align2::CENTER_CENTER)
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                let edit = egui::TextEdit::singleline(&mut text).desired_width(72.0);
                let out = edit.show(ui);
                if !shown {
                    out.response.request_focus();
                    // All of it picked out, so typing replaces it.
                    let end = egui::text::CCursor::new(text.chars().count());
                    let all = egui::text::CCursorRange::two(egui::text::CCursor::new(0), end);
                    let mut state = out.state;
                    state.cursor.set_char_range(Some(all));
                    state.store(ui.ctx(), out.response.id);
                }
                out.response
            })
        })
        .inner
        .inner;
    let done = shown && !field.has_focus();
    let typed = (!done).then_some(Typed(processor, info.id, text.clone(), true));
    ctx.data_mut(|d| d.insert_temp(typing_id(), typed));
    let enter = done && ctx.input(|i| i.key_pressed(egui::Key::Enter));
    enter.then(|| unit.read(info, &text)).flatten()
}

/// A choice browser's state, kept in egui's memory under its id: the
/// inspector is rebuilt every frame and the app need not know it exists.
#[derive(Clone, Debug, Default)]
struct Browse {
    open: bool,
    /// The group on the left that is showing.
    group: Option<usize>,
    search: String,
}

impl Browse {
    fn get(ctx: &egui::Context, id: egui::Id) -> Self {
        ctx.data_mut(|d| d.get_temp::<Browse>(id))
            .unwrap_or_default()
    }
    fn put(self, ctx: &egui::Context, id: egui::Id) {
        ctx.data_mut(|d| d.insert_temp(id, self));
    }
}

/// **The choice browser** — a window for a choice too long for a dropdown:
/// its groups down the left (a SoundFont's banks, with how many each holds),
/// the selected group's names flowing across the right, and a search over
/// all of them. Choosing one keeps the window open, because trying presets
/// one after another is what it is for. Returns the value chosen this frame.
fn browser(
    ctx: &egui::Context,
    id: egui::Id,
    title: &str,
    info: &ParamInfo,
    current: usize,
    anchor: Option<Rect>,
) -> Option<f32> {
    let mut state = Browse::get(ctx, id);
    if !state.open {
        return None;
    }
    let mut chosen = None;
    let mut open = true;
    let mut window = egui::Window::new(title)
        .id(id.with("window"))
        .open(&mut open)
        .collapsible(false)
        .resizable(true)
        .default_size([560.0, 380.0]);
    if let Some(at) = anchor {
        window = window.default_pos(at.right_top() + vec2(8.0, 0.0));
    }
    window.show(ctx, |ui| {
        let needle = state.search.to_lowercase();
        let hit = |label: &str| needle.is_empty() || label.to_lowercase().contains(&needle);
        let hits = info.choices.iter().filter(|(_, l)| hit(l)).count();
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut state.search)
                    .hint_text(if info.groups.is_empty() {
                        "search"
                    } else {
                        "search all of them"
                    })
                    .desired_width(220.0),
            );
            if !state.search.is_empty() && ui.small_button("×").clicked() {
                state.search.clear();
            }
            ui.label(
                egui::RichText::new(format!("{hits} of {}", info.choices.len()))
                    .small()
                    .color(theme::text_dim()),
            );
        });
        ui.separator();
        let group = state.group.or(info.group_of(info.choices[current].0));
        // A choice and where it is in the list, for "is this the one playing".
        let in_group = |g: usize| {
            info.choices
                .iter()
                .enumerate()
                .filter(move |(_, (v, _))| info.group_of(*v) == Some(g))
        };
        ui.horizontal_top(|ui| {
            if !info.groups.is_empty() {
                egui::ScrollArea::vertical()
                    .id_salt("groups")
                    .max_height(320.0)
                    .show(ui, |ui| {
                        ui.vertical(|ui| {
                            ui.set_width(170.0);
                            for (g, (_, name)) in info.groups.iter().enumerate() {
                                let n = in_group(g).filter(|(_, (_, l))| hit(l)).count();
                                ui.horizontal(|ui| {
                                    let picked = needle.is_empty() && group == Some(g);
                                    let row = left_aligned(ui, 136.0, |ui| {
                                        ui.add_enabled(
                                            n > 0,
                                            egui::Button::selectable(picked, name.as_str()),
                                        )
                                    });
                                    ui.label(
                                        egui::RichText::new(n.to_string())
                                            .small()
                                            .color(theme::text_dim()),
                                    );
                                    if row.clicked() {
                                        state.group = Some(g);
                                        state.search.clear();
                                    }
                                });
                            }
                        });
                    });
                ui.separator();
            }
            egui::ScrollArea::vertical()
                .id_salt("names")
                .max_height(320.0)
                .show(ui, |ui| {
                    ui.vertical(|ui| {
                        ui.set_min_width(360.0);
                        let mut flow = |ui: &mut Ui,
                                        items: &mut dyn Iterator<
                            Item = (usize, &(f32, String)),
                        >| {
                            ui.horizontal_wrapped(|ui| {
                                for (i, (v, label)) in items {
                                    let cell = left_aligned(ui, 176.0, |ui| {
                                        ui.add(egui::Button::selectable(
                                            i == current,
                                            egui::RichText::new(theme::elide(label, 30)).size(10.5),
                                        ))
                                    });
                                    if cell.on_hover_text(label.as_str()).clicked() {
                                        chosen = Some(*v);
                                    }
                                }
                            });
                        };
                        if info.groups.is_empty() {
                            flow(
                                ui,
                                &mut info.choices.iter().enumerate().filter(|(_, (_, l))| hit(l)),
                            );
                        } else if needle.is_empty() {
                            flow(ui, &mut in_group(group.unwrap_or(0)));
                        } else {
                            // Searching: every group's matches, under its name.
                            for (g, (_, name)) in info.groups.iter().enumerate() {
                                let mut found = in_group(g).filter(|(_, (_, l))| hit(l)).peekable();
                                if found.peek().is_some() {
                                    heading(ui, name);
                                    flow(ui, &mut found);
                                }
                            }
                        }
                    })
                });
        });
    });
    if let Some(v) = chosen {
        state.group = info.group_of(v);
    }
    state.open &= open;
    state.put(ctx, id);
    chosen
}

/// A `width`-wide cell whose widget fills it with its text on the left, the
/// way a menu row is: `add_sized` would centre it.
fn left_aligned(
    ui: &mut Ui,
    width: f32,
    add: impl FnOnce(&mut Ui) -> egui::Response,
) -> egui::Response {
    ui.allocate_ui_with_layout(
        vec2(width, ROW_H),
        egui::Layout::top_down_justified(egui::Align::Min),
        add,
    )
    .inner
}

/// One entry in a column: a section's heading, or a parameter's row.
#[derive(Clone, Copy, Debug)]
pub enum Item<'p> {
    Heading(&'p str),
    Param(&'p ParamInfo),
}

/// How wide the columns shown at once are, with the scroll area's own vertical
/// bar, which would otherwise come out of the last of them.
fn width_of(cols: &[Vec<Item<'_>>]) -> f32 {
    let shown = cols.len().min(MAX_COLUMNS);
    shown as f32 * COL_W + shown.saturating_sub(1) as f32 * COL_GAP + 16.0
}

/// **The column layout.** Each section (a heading and its parameters) is a
/// block; blocks go into columns in order, a block that would overflow its
/// column starting the next one, and a block taller than a column breaking
/// across columns with its heading repeated at the top of each.
///
/// As few columns as [`MAX_ROWS`] allows, and then as short as can still be
/// packed into that many — so fifty knobs make three even columns, not two
/// full ones and a stub. A plugin with no sections is one block, cut into
/// columns of `MAX_ROWS`.
pub fn columns(params: &[ParamInfo]) -> Vec<Vec<Item<'_>>> {
    let mut blocks: Vec<Vec<Item>> = Vec::new();
    let mut section: Option<&str> = None;
    for info in params {
        let here = info.section.as_deref();
        if blocks.is_empty() || here != section {
            section = here;
            blocks.push(here.map(Item::Heading).into_iter().collect());
        }
        blocks.last_mut().unwrap().push(Item::Param(info));
    }
    let total: usize = blocks.iter().map(Vec::len).sum();
    let want = total.div_ceil(MAX_ROWS).max(1);
    (total.div_ceil(want).max(1)..=MAX_ROWS)
        .map(|rows| pack(&blocks, rows))
        .find(|cols| cols.len() <= want)
        .unwrap_or_else(|| pack(&blocks, MAX_ROWS))
}

/// [`columns`] at a given height.
fn pack<'p>(blocks: &[Vec<Item<'p>>], rows: usize) -> Vec<Vec<Item<'p>>> {
    let mut cols: Vec<Vec<Item>> = vec![Vec::new()];
    for block in blocks {
        let col = cols.last().unwrap();
        if !col.is_empty() && col.len() + block.len() > rows {
            cols.push(Vec::new());
        }
        let heading = match block.first() {
            Some(Item::Heading(h)) => Some(*h),
            _ => None,
        };
        for item in block {
            if cols.last().unwrap().len() >= rows {
                cols.push(heading.map(Item::Heading).into_iter().collect());
            }
            cols.last_mut().unwrap().push(*item);
        }
    }
    cols.retain(|c| !c.is_empty());
    cols
}

/// What a row calls its parameter: its name, less the heading it is already
/// under. "Kick decay" is a name an automation lane can show on its own; below
/// "Kick" the first word is said already; and so it is in "Operator 1: Level".
fn short_name(info: &ParamInfo) -> &str {
    let section = info.section.as_deref().unwrap_or_default();
    let rest = info.name.strip_prefix(section);
    match rest.and_then(|r| r.strip_prefix(": ").or(r.strip_prefix(' '))) {
        Some(short) if !section.is_empty() && !short.is_empty() => short,
        _ => &info.name,
    }
}

/// A button per section, for an editor with more columns than it shows at
/// once: pressing one brings its column to the left edge. Returns the column.
fn section_buttons(ui: &mut Ui, cols: &[Vec<Item>]) -> Option<usize> {
    let mut to = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(3.0, 3.0);
        let mut last = None;
        for (n, col) in cols.iter().enumerate() {
            for item in col {
                // A section cut in two repeats its heading; one button will do.
                let Item::Heading(name) = item else { continue };
                if last == Some(*name) {
                    continue;
                }
                last = Some(*name);
                let button = ui.small_button(*name);
                if button.on_hover_text("Scroll to these").clicked() {
                    to = Some(n);
                }
            }
        }
    });
    to
}

/// A heading over a group of parameters.
fn heading(ui: &mut Ui, text: &str) {
    ui.add_space(4.0);
    ui.label(
        egui::RichText::new(text)
            .size(10.0)
            .strong()
            .color(theme::text_dim()),
    );
}

/// The bank a SoundFont player is playing, and the way to another one: the
/// load action, whose prompt is a file browser, aimed at this track.
fn soundfont_file(ui: &mut Ui, track: TrackId, path: &std::path::Path) -> Vec<Intent> {
    let mut out = Vec::new();
    ui.horizontal(|ui| {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        ui.label(egui::RichText::new("file").small().color(theme::text_dim()));
        ui.label(egui::RichText::new(theme::elide(&name, 40)).small())
            .on_hover_text(path.display().to_string());
        if ui
            .small_button("Change…")
            .on_hover_text("Play another SoundFont here, keeping these settings")
            .clicked()
        {
            let mut sel = applause_edit::Selection::new();
            sel.select_track(track);
            out.push(Intent::cursor(applause_edit::action::Edit::Selection(sel)));
            out.push(Intent::act("plugin.load-soundfont"));
        }
    });
    out
}

/// What a parameter reads: the document's override, or what the plugin
/// reported when it was built.
/// What a parameter reads at `now`, and whether a lane is what says so: the
/// lane's curve there if one drives it, else [`value_of`]. What a slider or a
/// knob shows, as a fader shows its lane.
pub fn reads(
    doc: &Document,
    track: TrackId,
    instance: &PluginInstance,
    info: &ParamInfo,
    now: applause_time::MusicalTime,
) -> (f64, bool) {
    let target = applause_model::automation::AutomationTarget::PluginParam {
        processor: instance.id,
        param: info.id,
    };
    let lane = doc.track(track).and_then(|t| {
        // Almost every track: no lanes, and nothing to look through.
        t.lanes.iter().find(|l| l.target == target && l.drives())
    });
    match lane.and_then(|l| l.value_at(now)) {
        Some(v) => (v, true),
        None => (value_of(instance, info), false),
    }
}

pub fn value_of(instance: &PluginInstance, info: &ParamInfo) -> f64 {
    instance
        .params
        .iter()
        .find(|(id, _)| *id == info.id)
        .map_or(info.value as f64, |(_, v)| *v)
}

/// Where a value sits along its slider, 0 to 1. Both directions belong to
/// [`ParamInfo`]: whether a control is linear or logarithmic is a fact about
/// the *parameter*, and every surface drawing it has to agree.
fn travel(info: &ParamInfo, value: f64) -> f32 {
    info.travel(value as f32)
}

/// The value at a fraction of the slider.
pub fn quantise(info: &ParamInfo, at: f32) -> f32 {
    info.at(at)
}

/// The number beside the bar: [`sig3`], except for a stepped parameter, where
/// the whole number *is* the value.
pub fn readout(info: &ParamInfo, value: f64) -> String {
    if let Some((_, name)) = info.choice_at(value as f32) {
        return name.clone();
    }
    if info.stepped {
        return format!("{}", value.round() as i64);
    }
    sig3(value)
}

/// About three significant figures: whole numbers from 100 up, more decimals
/// below. Shared with an automation lane's readout, so the two agree.
pub fn sig3(value: f64) -> String {
    let a = value.abs();
    match a {
        _ if a >= 100.0 => format!("{value:.0}"),
        _ if a >= 10.0 => format!("{value:.1}"),
        _ if a >= 1.0 => format!("{value:.2}"),
        _ => format!("{value:.3}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_model::plugin::{BuiltinId, PluginRef};
    use applause_model::track::{Track, TrackKind};

    /// `(section, how many)` → that many parameters under that heading.
    fn sections(spec: &[(Option<&str>, usize)]) -> Vec<ParamInfo> {
        let mut out = Vec::new();
        for (s, n) in spec {
            for _ in 0..*n {
                let mut p = ParamInfo::new(out.len() as u32, "p", 0.0, 1.0, 0.0);
                p.section = s.map(str::to_string);
                out.push(p);
            }
        }
        out
    }

    /// Each column as its headings, and how many rows it has.
    fn shape(cols: &[Vec<Item>]) -> Vec<(Vec<String>, usize)> {
        cols.iter()
            .map(|c| {
                let heads = c
                    .iter()
                    .filter_map(|i| match i {
                        Item::Heading(h) => Some(h.to_string()),
                        Item::Param(_) => None,
                    })
                    .collect();
                (heads, c.len())
            })
            .collect()
    }

    #[test]
    fn a_soundfont_players_sections_make_three_even_columns_kept_whole() {
        // The SoundFont player's shape: 50 knobs under 8 headings.
        let params = sections(&[
            (Some("Source"), 7),
            (Some("Voice"), 4),
            (Some("Amp Envelope"), 5),
            (Some("Filter"), 10),
            (Some("Mod Envelope"), 4),
            (Some("LFO 1"), 4),
            (Some("LFO 2"), 4),
            (Some("Modulation"), 12),
        ]);
        let cols = columns(&params);
        let shape = shape(&cols);
        assert_eq!(cols.len(), 3, "{shape:?}");
        assert!(cols.iter().all(|c| c.len() <= MAX_ROWS), "{shape:?}");
        // No section broken: each heading appears exactly once.
        let heads: Vec<String> = shape.iter().flat_map(|(h, _)| h.clone()).collect();
        assert_eq!(heads.len(), 8, "{shape:?}");
        // And nothing lost or doubled.
        let rows: usize = cols
            .iter()
            .flatten()
            .filter(|i| matches!(i, Item::Param(_)))
            .count();
        assert_eq!(rows, 50);
    }

    #[test]
    fn a_monolith_with_no_sections_is_cut_into_full_columns() {
        let params = sections(&[(None, 230)]);
        let cols = columns(&params);
        assert_eq!(cols.len(), 230usize.div_ceil(MAX_ROWS));
        assert!(cols.iter().all(|c| c.len() <= MAX_ROWS));
        assert!(cols.len() > MAX_COLUMNS, "which is what the scroll is for");
    }

    #[test]
    fn a_small_plugin_is_one_column_and_a_long_section_carries_its_heading_over() {
        assert_eq!(columns(&sections(&[(None, 6)])).len(), 1);
        let big = sections(&[(Some("Big"), 30)]);
        let cols = columns(&big);
        let shape = shape(&cols);
        assert_eq!(shape.len(), 2, "{shape:?}");
        assert_eq!(shape[0].0, ["Big"]);
        assert_eq!(shape[1].0, ["Big"], "the heading repeats where it breaks");
    }

    fn doc() -> Document {
        let mut midi = Track::new(TrackId(1), TrackKind::Midi, "Keys".into());
        midi.instrument = Some(PluginInstance::new(
            ProcessorId(10),
            PluginRef::Builtin(BuiltinId::PolySynth),
        ));
        midi.fx.push(PluginInstance::new(
            ProcessorId(11),
            PluginRef::Builtin(BuiltinId::Delay),
        ));
        let mut audio = Track::new(TrackId(2), TrackKind::Audio, "Gtr".into());
        audio.fx.push(PluginInstance::new(
            ProcessorId(20),
            PluginRef::Builtin(BuiltinId::Reverb),
        ));
        audio.fx.push(PluginInstance::new(
            ProcessorId(21),
            PluginRef::Builtin(BuiltinId::Gain),
        ));
        Document {
            tracks: vec![midi, audio].into(),
            ..Document::default()
        }
    }

    #[test]
    fn a_window_finds_its_processor_wherever_the_chain_has_moved_it() {
        // Reordering the chain under an open editor must retarget it, not
        // leave it writing to whatever is now in its old slot.
        let mut d = doc();
        assert_eq!(
            site(&d, ProcessorId(21)),
            Some((TrackId(2), PluginSlot::Fx(1)))
        );
        d.tracks[1].fx.swap(0, 1);
        assert_eq!(
            site(&d, ProcessorId(21)),
            Some((TrackId(2), PluginSlot::Fx(0)))
        );
        assert_eq!(
            site(&d, ProcessorId(10)),
            Some((TrackId(1), PluginSlot::Instrument))
        );
        assert_eq!(
            site(&d, ProcessorId(999)),
            None,
            "a removed plugin closes its window"
        );
    }

    #[test]
    fn a_parameter_its_lane_has_reads_the_lane_where_the_transport_is() {
        use applause_model::automation::{AutomationCommand, AutomationTarget, Scale};
        use applause_model::curve::Interp;
        use applause_model::ids::LaneId;
        use applause_model::plugin::{PluginCommand, PluginSlot};
        use applause_model::track::TrackCommand;
        use applause_time::MusicalTime;
        let mut d = Document::default();
        let t = TrackId(1);
        d.apply(TrackCommand::Add { id: t, kind: TrackKind::Audio, name: "gtr".into() });
        d.apply(PluginCommand::Insert {
            track: t,
            slot: PluginSlot::Fx(0),
            id: ProcessorId(5),
            plugin: PluginRef::Builtin(BuiltinId::Filter),
        });
        let info = ParamInfo::new(3, "cutoff", 20.0, 20_000.0, 440.0);
        let now = MusicalTime::BEAT * 2;
        let inst = |d: &Document| d.track(t).unwrap().fx[0].clone();
        assert_eq!(reads(&d, t, &inst(&d), &info, now), (440.0, false));
        // An empty lane leaves the knob the hand's.
        d.apply(AutomationCommand::AddLane {
            track: t,
            lane: LaneId(9),
            target: AutomationTarget::PluginParam { processor: ProcessorId(5), param: 3 },
            default: 440.0,
            scale: Some(Scale::new(20.0, 20_000.0)),
        });
        assert_eq!(reads(&d, t, &inst(&d), &info, now), (440.0, false));
        for (beat, value) in [(0, 1_000.0), (4, 3_000.0)] {
            d.apply(AutomationCommand::SetPoint {
                track: t,
                lane: LaneId(9),
                at: MusicalTime::BEAT * beat,
                value,
                interp: Interp::Linear,
                tension: 0.0,
            });
        }
        assert_eq!(reads(&d, t, &inst(&d), &info, now), (2_000.0, true));
        // Switched off, the lane hands it back.
        d.apply(AutomationCommand::SetLaneBypass { track: t, lane: LaneId(9), bypass: true });
        assert_eq!(reads(&d, t, &inst(&d), &info, now), (440.0, false));
    }

    #[test]
    fn a_parameter_reads_the_document_first_and_the_plugin_second() {
        // `ParamInfo::value` is only the answer for a knob nobody has touched.
        let mut instance = PluginInstance::new(ProcessorId(1), PluginRef::Builtin(BuiltinId::Gain));
        let info = ParamInfo::new(3, "Cutoff", 20.0, 20_000.0, 440.0);
        assert_eq!(
            value_of(&instance, &info),
            440.0,
            "untouched, so the plugin's own value"
        );
        instance.params.push((3, 1200.0));
        assert_eq!(value_of(&instance, &info), 1200.0);
    }

    #[test]
    fn a_stepped_parameter_only_lands_on_whole_numbers() {
        let steps = ParamInfo::stepped(1, "Mode", 0.0, 3.0, 0.0);
        for at in [0.0, 0.2, 0.4, 0.51, 0.9, 1.0] {
            let v = quantise(&steps, at);
            assert_eq!(v, v.round(), "{at} gave {v}");
            assert!((steps.min..=steps.max).contains(&v));
        }
        let smooth = ParamInfo::new(1, "Mix", 0.0, 1.0, 0.5);
        assert!((quantise(&smooth, 0.37) - 0.37).abs() < 1e-6);
    }

    #[test]
    fn the_slider_and_the_number_agree_at_both_ends() {
        let info = ParamInfo::new(1, "Cutoff", 20.0, 20_000.0, 440.0);
        assert_eq!(travel(&info, 20.0), 0.0);
        assert_eq!(travel(&info, 20_000.0), 1.0);
        assert_eq!(quantise(&info, 0.0), 20.0);
        assert_eq!(quantise(&info, 1.0), 20_000.0);
        // A degenerate range, which a plugin may report, must not divide by
        // zero.
        let flat = ParamInfo::new(2, "Fixed", 1.0, 1.0, 1.0);
        assert_eq!(travel(&flat, 1.0), 0.0);
    }

    #[test]
    fn the_readout_keeps_three_figures_wherever_the_point_is() {
        let smooth = ParamInfo::new(1, "x", 0.0, 20_000.0, 0.0);
        assert_eq!(readout(&smooth, 12_345.0), "12345");
        assert_eq!(readout(&smooth, 44.19), "44.2");
        assert_eq!(readout(&smooth, 1.234), "1.23");
        assert_eq!(readout(&smooth, 0.0629), "0.063");
        let steps = ParamInfo::stepped(1, "Mode", 0.0, 3.0, 0.0);
        assert_eq!(readout(&steps, 2.0), "2", "a mode is not 2.00");
    }
}
