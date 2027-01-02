//! **The Preferences window** — both settings stores, side by side, labelled
//! as such.
//!
//! One window for two files, because the *difference* is what a user needs to
//! understand: each section says where its settings live, this machine or this
//! project. See [`crate::settings`] for the rule that decides which is which.
//!
//! Like `device::Settings`, it is held on the app, taken out with `mem::take`
//! for the call, and returns an [`Asked`] the app applies.

use egui::{RichText, Ui};

use applause_edit::keymap::{Binding, KeyChord, Named};
use applause_edit::{Keymap, Registry};
use applause_model::clip::Care;
use applause_model::plugin::{BuiltinId, PluginRef};
use applause_model::prefs::{OnStop, Passes, PrefsCommand, SessionPrefs};

use crate::looper::Does;
use crate::settings::{Folder, Settings, SCALE_RANGE};
use crate::theme::{self, Theme};

/// The window's own state: whether it is open, and what it is in the middle of.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Prefs {
    pub open: bool,
    /// It was opened for the shortcuts, which are at its end otherwise.
    pub only_shortcuts: bool,
    /// It was opened just now, so that what is typed is looked for.
    pub fresh: bool,
    /// Filter for the shortcut list.
    filter: String,
    /// The action whose next keystroke will become its binding. A mode rather
    /// than a text field, because a chord is *pressed*, not spelled.
    capturing: Option<String>,
    /// Which verb the last chord bound was taken from, in words.
    took: Option<String>,
    /// The UI scale under a slider that is still held. Not applied until it is
    /// let go: rescaling the window moves the slider out from under the
    /// pointer, and the drag then chases its own handle.
    scale_held: Option<f32>,
}

/// What the window decided.
#[derive(Clone, Debug, Default)]
pub struct Asked {
    /// The machine-local settings, if any of them changed. Written to disk by
    /// the app, which is the only thing here allowed to touch a file.
    pub settings: Option<Settings>,
    /// Changes to *this project's* preferences.
    pub prefs: Vec<PrefsCommand>,
    /// How its audio clips are to be read. Its document's and not a preference: it
    /// can be undone.
    pub resampling: Option<Care>,
    /// A default folder to choose with the file browser, which the app owns.
    pub choose_folder: Option<Folder>,
    /// Which plugins run in processes of their own. Kept by the session, in a
    /// file beside the settings.
    pub apart: Option<crate::apart::Choice>,
    /// What the next thing pressed on a controller is to do, or that none is
    /// waited for.
    pub teach: Option<Option<Does>>,
}

/// Everything the window reads.
pub struct Live<'a> {
    pub settings: &'a Settings,
    /// The file this machine's settings are kept in, as it should be named —
    /// or `None` in an app that was given none and so keeps them for this run
    /// only. Told, not worked out here: where a file lives is a fact about the
    /// machine, and this window is drawn in tests.
    pub kept_in: Option<&'a str>,
    /// The project's own preferences, to draw the second half against.
    pub project: &'a SessionPrefs,
    /// How its audio clips are read.
    pub resampling: Care,
    /// Every action, so the shortcut list is the whole vocabulary.
    pub registry: &'a Registry,
    /// Which plugins run in processes of their own.
    pub apart: &'a applause_session::apart::Apart,
    /// The map actually in force — defaults plus the user's rows.
    pub keymap: &'a Keymap,
    /// What is waiting for something to be pressed.
    pub teaching: Option<&'a Does>,
}

/// What is chosen under the name of resampling.
const RESAMPLING: &str = "How an audio clip is read when it plays at another speed or \
    pitch than it was recorded at. At its own it is copied as it is. A clip can have \
    another of its own: right-click it";

impl Prefs {
    /// Whether a row is waiting for its next chord. While it is, that chord is
    /// the binding and nothing else: the app's keymap stands down
    /// (`App::keys_held`), or binding Delete would also delete the selection.
    pub fn is_capturing(&self) -> bool {
        self.capturing.is_some()
    }

    /// Arm `action` to take the next chord pressed, as clicking its row does.
    pub fn capture(&mut self, action: &str) {
        self.capturing = Some(action.to_string());
    }

    pub fn show(&mut self, ui: &Ui, live: Live<'_>) -> Asked {
        let mut asked = Asked::default();
        if !self.open {
            return asked;
        }
        let mut open = self.open;
        // An Escape that disarms a row is not also the one that closes the
        // window, so what the key means is decided before the row sees it.
        let was_capturing = self.is_capturing();
        let screen = ui.ctx().content_rect();
        let title = match self.only_shortcuts {
            true => "Shortcuts, Pads and Foot Switches",
            false => "Preferences",
        };
        egui::Window::new(title)
            .open(&mut open)
            .resizable(true)
            .default_width(460.0)
            .default_height(screen.height() * 0.9 - 60.0)
            // In the middle, like the other windows. Left to itself it opened
            // in the top-left corner, over the menu bar and the transport.
            .pivot(egui::Align2::CENTER_TOP)
            .default_pos(screen.center() - egui::vec2(0.0, screen.height() * 0.4))
            .show(ui.ctx(), |ui| {
                // All of it can be got at, in a window too short for it.
                let room = (screen.height() * 0.9 - 60.0).max(120.0);
                egui::ScrollArea::vertical().max_height(room).show(ui, |ui| {
                let mut settings = live.settings.clone();
                let before = settings.clone();

                if !self.only_shortcuts {
                    section(
                        ui,
                        "This machine",
                        live.kept_in.unwrap_or("for this run only"),
                    );
                    self.scale(ui, &mut settings);
                    theme_picker(ui, &mut settings);
                    instrument(ui, &mut settings);
                    ui.checkbox(
                        &mut settings.colour_new_tracks,
                        "New tracks get a random colour",
                    )
                    .on_hover_text(
                        "One the song has fewest of. A copy of a track keeps the \
                         colour of the one it was copied from, either way",
                    );
                    ui.checkbox(
                        &mut settings.plugin_columns,
                        "Plugin editors show their parameters in columns",
                    )
                    .on_hover_text(
                        "Side by side, scrolling sideways past four columns; \
                         off, one long list",
                    );
                    ui.checkbox(
                        &mut settings.keep_windows_above,
                        "Keep plugin and popped-out windows above the main window",
                    )
                    .on_hover_text(
                        "While Applause is the app you are using. Switching to another \
                         app lets them go behind it as usual. Popped-out windows can only \
                         be kept above on X11 (APPLAUSE_FORCE_X11=1); plugin windows can \
                         be kept above on Wayland too",
                    );
                    ui.checkbox(
                        &mut settings.window_keys,
                        "A keyboard under each instrument",
                    )
                    .on_hover_text(
                        "It lights with what the instrument is played, and plays it \
                         when pressed: harder nearer the front of a key. A track of \
                         drums has pads",
                    );
                    ui.checkbox(
                        &mut settings.plugin_strip,
                        "A strip over each plugin's own window",
                    )
                    .on_hover_text(
                        "Its level, bypass and presets, and the keyboard of an \
                         instrument. Not on a plugin that opens a window of its own",
                    );
                    ui.checkbox(&mut settings.open_in_tabs, "Open projects in a new tab")
                        .on_hover_text(
                            "New, Open and Open Recent keep the project you are working on, \
                         in a tab beside the new one. Off, they replace it, asking first \
                         if it has unsaved changes. An empty project you have not touched \
                         is replaced either way",
                        );
                    ui.checkbox(
                        &mut settings.song_previews,
                        "Save a few seconds of audio with each project",
                    )
                    .on_hover_text(
                        "What the sidebar plays when you click a project: five seconds from \
                         where it first makes a sound, made in the background after a save. \
                         It adds about a megabyte to the file",
                    );
                    roll_fit(ui, &mut settings.roll_fit);

                    ui.add_space(8.0);
                    section(ui, "Plugins", "this machine");
                    asked.apart = crate::apart::preference(ui, live.apart);

                    ui.add_space(8.0);
                    section(ui, "Folders", "where a file browser starts");
                    folders(ui, &mut settings, &mut asked);

                    ui.add_space(8.0);
                    section(ui, "This project", "saved into the .applause package");
                    self.project(ui, &live, &mut asked);
                    ui.add_space(8.0);
                }
                section(
                    ui,
                    "Shortcuts, pads and foot switches",
                    "click a row, then press the key or the pad you want",
                );
                asked.teach = self.shortcuts(ui, &live, &mut settings);

                if settings != before {
                    asked.settings = Some(settings);
                }
                });
            });
        // Esc closes it, like the device dialog and the plugin manager —
        // unless this Esc was the one that let go of a shortcut being bound.
        if !was_capturing && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            open = false;
        }
        self.open = open;
        if !self.open {
            self.capturing = None;
            self.scale_held = None;
        }
        asked
    }

    /// The UI scale: a slider whose value is applied when it is let go, not
    /// while it is dragged. A click, an arrow key or a typed value (applied on
    /// Enter) has no drag to wait for, and applies at once.
    fn scale(&mut self, ui: &mut Ui, settings: &mut Settings) {
        ui.horizontal(|ui| {
            ui.label("UI scale");
            let mut scale = self.scale_held.unwrap_or(settings.scale);
            let slider = ui.add(
                egui::Slider::new(&mut scale, SCALE_RANGE)
                    .fixed_decimals(2)
                    .suffix("×")
                    .update_while_editing(false),
            );
            if slider.dragged() || slider.is_pointer_button_down_on() {
                self.scale_held = Some(scale);
            } else if slider.changed() || self.scale_held.is_some() {
                settings.scale = scale;
                self.scale_held = None;
            }
            if ui.small_button("reset").clicked() {
                settings.scale = 1.0;
                self.scale_held = None;
            }
        });
    }

    /// The per-project half. Small: most project preferences also have a home
    /// on the transport bar.
    fn project(&mut self, ui: &mut Ui, live: &Live<'_>, asked: &mut Asked) {
        ui.horizontal(|ui| {
            ui.label("Resampling");
            let now = live.resampling;
            egui::ComboBox::from_id_salt("resampling")
                .selected_text(now.name())
                .show_ui(ui, |ui| {
                    asked.resampling = crate::choices::cares(ui, Some(now));
                })
                .response
                .on_hover_text(RESAMPLING);
            ui.label(RichText::new(now.line()).small().color(theme::text_dim()));
        });
        ui.horizontal(|ui| {
            ui.label("On stop, the playhead");
            let current = live.project.on_stop;
            let name = |m: OnStop| match m {
                OnStop::KeepGoing => "stays put",
                OnStop::ReturnToPlayStart => "returns to where play began",
                OnStop::ReturnToStart => "returns to the start",
            };
            egui::ComboBox::from_id_salt("on-stop")
                .selected_text(name(current))
                .show_ui(ui, |ui| {
                    for m in [
                        OnStop::KeepGoing,
                        OnStop::ReturnToPlayStart,
                        OnStop::ReturnToStart,
                    ] {
                        if ui.selectable_label(current == m, name(m)).clicked() {
                            asked.prefs.push(PrefsCommand::SetOnStop { mode: m });
                            ui.close();
                        }
                    }
                });
        });
        ui.horizontal(|ui| {
            let mut on = live.project.metronome;
            if ui.checkbox(&mut on, "Metronome").changed() {
                asked.prefs.push(PrefsCommand::SetMetronome { on });
            }
            let mut bars = live.project.count_in_bars;
            ui.label("Count-in");
            if ui
                .add(egui::DragValue::new(&mut bars).range(0..=8).suffix(" bars"))
                .changed()
            {
                asked.prefs.push(PrefsCommand::SetCountIn { bars });
            }
            asked.prefs.extend(crate::transport::metronome_level(ui, live.project.metronome_db));
        });
        let mut on = live.project.quantize_recorded;
        let grid = applause_edit::snap::label(live.project.quantize);
        let words = format!("Quantize notes as they are recorded, to the note grid ({grid})");
        if ui.checkbox(&mut on, words).changed() {
            asked.prefs.push(PrefsCommand::SetQuantizeRecorded { on });
        }
        let mut on = live.project.record_stays;
        if ui.checkbox(&mut on, "Keep record on after a take, so that every Play records").changed() {
            asked.prefs.push(PrefsCommand::SetRecordStays { on });
        }
        ui.horizontal(|ui| {
            ui.label("Recording over something makes");
            let current = live.project.passes;
            egui::ComboBox::from_id_salt("passes")
                .selected_text(current.name())
                .show_ui(ui, |ui| {
                    for passes in Passes::ALL {
                        if ui.selectable_label(current == passes, passes.name()).clicked() {
                            asked.prefs.push(PrefsCommand::SetPasses { passes });
                            ui.close();
                        }
                    }
                });
        });
        ui.horizontal(|ui| {
            ui.label("A few seconds of its audio are saved with it");
            let name = |on: Option<bool>| match on {
                None => "as set above",
                Some(true) => "always",
                Some(false) => "never",
            };
            let current = live.project.audio_preview;
            egui::ComboBox::from_id_salt("audio-preview")
                .selected_text(name(current))
                .show_ui(ui, |ui| {
                    for on in [None, Some(true), Some(false)] {
                        if ui.selectable_label(current == on, name(on)).clicked() {
                            asked.prefs.push(PrefsCommand::SetAudioPreview { on });
                            ui.close();
                        }
                    }
                });
        });
    }

    /// Every action, its chord, and a way to change it.
    ///
    /// Rebinding **appends** a row rather than editing one, because that is how
    /// `Keymap` resolves: among equals the last row wins, so the user's file
    /// overrides the defaults without having to restate or delete them, and a
    /// row naming a verb this build does not have survives the round trip.
    ///
    /// Beside its key is the pad or foot switch each has been taught to.
    fn shortcuts(&mut self, ui: &mut Ui, live: &Live<'_>, settings: &mut Settings) -> Option<Option<Does>> {
        let mut teach = None;
        let mut forget = None;
        ui.horizontal(|ui| {
            ui.label("filter");
            let field = ui.add(
                egui::TextEdit::singleline(&mut self.filter)
                    .hint_text("name or id")
                    .desired_width(200.0),
            );
            if std::mem::take(&mut self.fresh) {
                field.request_focus();
            }
            if !self.filter.is_empty() && ui.small_button("×").clicked() {
                self.filter.clear();
            }
        });

        // A pressed chord goes to whichever row is armed, and Escape disarms
        // it. Read before the list is drawn so the row shows its new binding in
        // the same frame.
        if let Some(id) = self.capturing.clone() {
            match pressed(ui) {
                Some(chord) if chord == KeyChord::named(Named::Escape) => self.capturing = None,
                Some(chord) => {
                    // Whoever had it goes without, and is named.
                    let had = live.keymap.resolve(chord, Default::default(), false);
                    let had = had.filter(|had| *had != id).and_then(|had| live.registry.get(had));
                    self.took = had.map(|a| {
                        format!("{} was the key for {}, which it no longer is", crate::keys::label(&chord), a.title)
                    });
                    settings.bindings.bind(Binding::new(chord, &id));
                    self.capturing = None;
                }
                None => {}
            }
        }

        if let Some(took) = &self.took {
            ui.label(egui::RichText::new(took).color(crate::theme::arm_on()));
        }
        // A key means the last thing it was given to.
        let mine = |k: &Keymap, id: &str| {
            let b = k.bindings.iter().rfind(|b| b.action == id)?;
            let last = k.bindings.iter().rfind(|o| o.chord == b.chord && o.scope == b.scope)?;
            (last.action == id).then_some(b.chord)
        };
        let taken = |c: &KeyChord, id: &str| {
            (settings.bindings.bindings.iter())
                .rfind(|b| b.chord == *c && b.scope.is_none())
                .is_some_and(|b| b.action != id)
        };

        let needle = self.filter.to_lowercase();
        egui::ScrollArea::vertical()
            .max_height(if self.only_shortcuts { 420.0 } else { 260.0 })
            .show(ui, |ui| {
                egui::Grid::new("shortcuts")
                    .num_columns(3)
                    .striped(true)
                    .show(ui, |ui| {
                        for title in ["", "Key", "Pad or foot switch"] {
                            ui.label(egui::RichText::new(title).color(crate::theme::text_dim()));
                        }
                        ui.end_row();
                        for a in live.registry.all() {
                            if !needle.is_empty()
                                && !a.title.to_lowercase().contains(&needle)
                                && !a.id.contains(&needle)
                            {
                                continue;
                            }
                            ui.label(a.title).on_hover_text(a.id);

                            let arming = self.capturing.as_deref() == Some(a.id);
                            let chord = mine(&settings.bindings, a.id)
                                .or_else(|| {
                                    let chord = mine(live.keymap, a.id).or_else(|| live.keymap.chord_for(a.id));
                                    chord.filter(|c| !taken(c, a.id))
                                })
                                .map(|c| crate::keys::label(&c))
                                .unwrap_or_else(|| "—".into());
                            let label = if arming {
                                "press a chord…".to_string()
                            } else {
                                chord
                            };
                            if ui.selectable_label(arming, label).clicked() {
                                self.capturing = match arming {
                                    true => None,
                                    false => Some(a.id.to_string()),
                                };
                            }
                            pad(ui, a.id, live, settings, &mut teach, &mut forget);
                            ui.end_row();
                        }
                    });
            });

        if let Some(does) = forget {
            settings.loop_pads.retain(|p| p.does != does);
        }
        if !settings.bindings.bindings.is_empty() && ui.button("Reset all shortcuts").clicked() {
            settings.bindings = Keymap::default();
            self.capturing = None;
            self.took = None;
        }
        teach
    }
}

/// What has been taught to do an action, to press for another.
fn pad(ui: &mut Ui, id: &str, live: &Live<'_>, settings: &Settings, teach: &mut Option<Option<Does>>, forget: &mut Option<Does>) {
    let is = |d: &Does| matches!(d, Does::Action(of) if of == id);
    let waits = live.teaching.is_some_and(is);
    let has = settings.loop_pads.iter().find(|p| is(&p.does)).map(|p| p.press.to_string());
    let label = match (waits, &has) {
        (true, _) => "press it…".to_string(),
        (_, Some(press)) => press.clone(),
        _ => "—".into(),
    };
    ui.horizontal(|ui| {
        if ui.selectable_label(waits, label).on_hover_text(crate::looper::TEACH).clicked() {
            *teach = Some((!waits).then(|| Does::Action(id.to_string())));
        }
        if has.is_some() && ui.small_button("×").on_hover_text("Have it do nothing").clicked() {
            *forget = Some(Does::Action(id.to_string()));
        }
    });
}

/// The chord pressed this frame, through the app's one translation from egui
/// events to chords ([`crate::keys::pressed`]).
fn pressed(ui: &Ui) -> Option<KeyChord> {
    crate::keys::pressed(ui.ctx()).into_iter().next()
}

/// Which palette the app is drawn in. Applied as soon as it is chosen: there
/// is no drag to wait for, and seeing it is how it is chosen. Each name has a
/// little of its theme over it, a clip of each kind on a row, since a name says
/// little about colours.
fn theme_picker(ui: &mut Ui, settings: &mut Settings) {
    ui.label("Theme");
    egui::Grid::new("themes")
        .spacing(egui::vec2(8.0, 6.0))
        .show(ui, |ui| {
            for (i, t) in Theme::ALL.into_iter().enumerate() {
                if theme_tile(ui, t, settings.theme == t).clicked() {
                    settings.theme = t;
                }
                if (i + 1) % THEMES_IN_A_ROW == 0 {
                    ui.end_row();
                }
            }
        });
}

const THEMES_IN_A_ROW: usize = 6;

fn theme_tile(ui: &mut Ui, t: Theme, on: bool) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(66.0, 42.0), egui::Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::RadioButton, true, on, t.name())
    });
    let (name, t) = (t.name(), t.palette());
    let p = ui.painter();
    p.rect_filled(r, 4.0, t.row);
    let within = |x: f32, y: f32, w: f32, h: f32| {
        egui::Rect::from_min_size(r.min + egui::vec2(x, y), egui::vec2(w, h))
    };
    let top = egui::CornerRadius {
        nw: 4,
        ne: 4,
        ..Default::default()
    };
    p.rect_filled(within(0.0, 0.0, r.width(), 22.0), top, t.void);
    p.rect_filled(within(6.0, 4.0, 30.0, 6.0), 1.5, t.clip_midi);
    p.rect_filled(within(18.0, 12.0, 28.0, 6.0), 1.5, t.clip_audio);
    p.rect_filled(within(50.0, 4.0, 10.0, 6.0), 1.5, t.selected);
    p.rect_filled(within(47.0, 0.0, 1.0, 22.0), 0.0, t.playhead);
    p.text(
        within(0.0, 22.0, r.width(), 20.0).center(),
        egui::Align2::CENTER_CENTER,
        name,
        egui::FontId::proportional(12.0),
        t.text,
    );
    let edge = match (on, resp.hovered() || resp.has_focus()) {
        (true, _) => egui::Stroke::new(2.0, theme::selected()),
        (false, true) => egui::Stroke::new(1.0, theme::text()),
        (false, false) => egui::Stroke::new(1.0, theme::grid_bar()),
    };
    p.rect_stroke(r, 4.0, edge, egui::StrokeKind::Outside);
    resp
}

/// A row per default folder: where it is, a button to choose it and one to
/// clear it.
fn folders(ui: &mut Ui, settings: &mut Settings, asked: &mut Asked) {
    egui::Grid::new("default-folders")
        .num_columns(3)
        .show(ui, |ui| {
            for f in Folder::ALL {
                ui.label(f.name());
                let set = settings.folders.get(f).map(|p| p.display().to_string());
                match &set {
                    Some(path) => ui
                        .label(RichText::new(theme::elide(path, 38)).monospace().small())
                        .on_hover_text(path),
                    None => ui.label(RichText::new(f.unset()).small().color(theme::text_dim())),
                };
                ui.horizontal(|ui| {
                    if ui.small_button("Choose…").clicked() {
                        asked.choose_folder = Some(f);
                    }
                    if set.is_some() && ui.small_button("Clear").clicked() {
                        settings.folders.set(f, None);
                    }
                });
                ui.end_row();
            }
        });
}

/// What the piano roll's Fit — and opening a clip — frames.
pub(crate) fn roll_fit(ui: &mut Ui, fit: &mut crate::settings::RollFit) {
    ui.horizontal(|ui| {
        ui.label("Piano roll Fit shows at least");
        ui.add(
            egui::DragValue::new(&mut fit.min_bars)
                .range(1..=64)
                .suffix(" bars"),
        );
        ui.label("and");
        ui.add(
            egui::DragValue::new(&mut fit.min_octaves)
                .range(1..=10)
                .suffix(" octaves"),
        );
    });
    ui.horizontal(|ui| {
        ui.label("with");
        ui.add(
            egui::DragValue::new(&mut fit.margin)
                .range(0..=24)
                .suffix(" semitones"),
        );
        ui.label("above the highest note and below the lowest");
    });
}

fn instrument(ui: &mut Ui, settings: &mut Settings) {
    ui.horizontal(|ui| {
        ui.label("New MIDI tracks get");
        let name = match &settings.default_instrument {
            None => "an empty slot".to_string(),
            Some(PluginRef::Builtin(b)) => b.display_name().to_string(),
            Some(_) => "a plugin".to_string(),
        };
        egui::ComboBox::from_id_salt("default-instrument")
            .selected_text(name)
            .width(160.0)
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(settings.default_instrument.is_none(), "an empty slot")
                    .clicked()
                {
                    settings.default_instrument = None;
                    ui.close();
                }
                // Built-ins only: a default naming a third-party plugin this
                // machine no longer has would make every new track a failure.
                for b in BuiltinId::ALL.iter().copied().filter(is_instrument) {
                    let on = settings.default_instrument == Some(PluginRef::Builtin(b));
                    if ui.selectable_label(on, b.display_name()).clicked() {
                        settings.default_instrument = Some(PluginRef::Builtin(b));
                        ui.close();
                    }
                }
            });
    });
}

fn is_instrument(b: &BuiltinId) -> bool {
    b.kind() == applause_session::PluginKind::Instrument
}

fn section(ui: &mut Ui, title: &str, where_it_lives: &str) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(title).strong());
        ui.label(
            egui::RichText::new(where_it_lives)
                .small()
                .color(theme::text_dim()),
        );
    });
    ui.separator();
}
