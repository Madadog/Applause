//! **The palette and the menu bar** — the two ways to see the whole registry.
//!
//! Neither owns any logic. [`applause_edit::Palette`] already does the
//! matching, the ranking, the cursor and the two-state prompt machine, all
//! headlessly and all tested; this draws it. [`applause_edit::Registry`] is
//! already the single source of every verb; the menu bar arranges it.
//!
//! # Greying, done once
//!
//! Every row here shows whether its action is enabled and refuses the click
//! when it is not. The palette's flag comes from [`Registry::resolve`], so the
//! palette, the menus and the shortcuts cannot disagree about what is
//! available.
//!
//! # A switch says which way it is
//!
//! "Metronome" and "Show Mixer" are not things done, they are things that are
//! on or off, and a row that only says the word leaves the user to click it
//! and see. So a row for a switch has a tick beside it when it is on — in the
//! menus and in the palette alike. Which actions are switches, and which way,
//! is [`Switches`]: the action's own answer where the state is the session's
//! ([`Action::on`]), and the window's where the state is the window's.
//!
//! # A shortcut on a verb that asks for something opens the prompt
//!
//! Pressing `ctrl+t` for "Set Tempo…" cannot run it: there is no number yet.
//! It goes through [`Palette::invoke`], which puts the palette straight into
//! its prompt state with the current tempo prefilled. That is why the palette
//! is drawn even when the user never opened it.

use egui::{Align, Key, Layout, RichText, Ui};

use applause_edit::action::{Action, Ctx, Picking, Prompt, Registry, Value};
use applause_edit::palette::{Match, Mode, Step};
use applause_edit::{Keymap, Palette};
use applause_model::command::Category;

use crate::intent::Intent;
use crate::{keys, theme};

/// The palette's width in points. Wide enough for the longest action title
/// plus its shortcut, narrow enough not to cover the arrangement.
const WIDTH: f32 = 560.0;

/// The column a switch's tick is drawn in, to the left of every row's title —
/// every row's, so that titles line up whether or not they have one.
const TICK_W: f32 = 12.0;

/// Which way each switch is thrown.
///
/// An action that is a switch over the session's state says so itself
/// ([`Action::on`]). The window's own verbs cannot — "Show Mixer" is a field
/// of the app, which an action's `fn` pointer has no way to see — so the app
/// hands those in (`App::own_switches`).
#[derive(Clone, Copy, Default)]
pub struct Switches<'a> {
    pub own: &'a [(&'static str, bool)],
}

impl Switches<'_> {
    /// `Some(on)` for a switch, `None` for a verb.
    pub fn of(&self, action: &Action, ctx: &Ctx) -> Option<bool> {
        action.on.map(|on| on(ctx)).or_else(|| {
            self.own
                .iter()
                .find(|(id, _)| *id == action.id)
                .map(|(_, on)| *on)
        })
    }
}

/// A tick, drawn rather than typed: no font has to have the glyph, and it is
/// as sharp at 1.5× as at 1×.
fn tick(ui: &Ui, slot: egui::Rect, color: egui::Color32) {
    let c = slot.center();
    let r = 3.5;
    ui.painter().line(
        vec![
            egui::pos2(c.x - r, c.y),
            egui::pos2(c.x - r * 0.3, c.y + r * 0.8),
            egui::pos2(c.x + r, c.y - r * 0.8),
        ],
        egui::Stroke::new(1.5, color),
    );
}

/// What drawing the palette decided. The app applies it, because it owns the
/// palette and this only borrows it.
pub enum Outcome {
    /// Nothing happened.
    Idle,
    /// Run this, with whatever the prompt captured.
    Run(String, Option<Value>),
    /// This one wants a *path*, so it needs a browser rather than a field —
    /// see [`crate::files`]. The palette is in its prompt state and the app
    /// closes it; there is no way to un-ask a question from in here.
    Pick(&'static str, Picking),
}

/// Draw the palette as a modal window, if it is open.
///
/// Returns what to do next. The palette's *state* is advanced here — it is a
/// state machine and the keystrokes arrive here — but nothing is applied.
pub fn palette(
    ui: &mut Ui,
    palette: &mut Palette,
    registry: &Registry,
    ctx: &Ctx,
    keymap: &Keymap,
    switches: Switches,
    // What the answer that is there now would do, if that is known.
    would: Option<&str>,
) -> Outcome {
    if !palette.is_open() {
        return Outcome::Idle;
    }
    // A path is not typed here: hand it to the file browser before the window
    // exists, so no empty palette frame is drawn on the way. A shortcut and a
    // menu item both arrive here too, because `App::prompt` invokes the palette
    // for every verb that takes a value.
    if let Mode::Prompting {
        action,
        prompt: Prompt {
            picking: Some(p), ..
        },
    } = palette.mode
    {
        return Outcome::Pick(action, p);
    }
    let mut out = Outcome::Idle;
    let screen = ui.ctx().viewport_rect();

    // What is about to happen to the clips is to be seen on them.
    let clear = matches!(palette.mode, Mode::Prompting { action, .. } if action == crate::quiet::VERB);
    let top = if clear { screen.max.y - 150.0 } else { screen.min.y + 80.0 };

    let id = egui::Id::new("palette");
    let layer = egui::LayerId::new(egui::Order::Middle, id);
    let was_there = ui.ctx().memory(|m| m.areas().visible_last_frame(&layer));
    let shown = egui::Window::new("palette")
        .id(id)
        .title_bar(false)
        .resizable(false)
        // A fixed width and a free height. (`fixed_size` with a zero height
        // would collapse the window to three rows of the list.)
        .min_width(WIDTH)
        .max_width(WIDTH)
        .fixed_pos([screen.center().x - WIDTH * 0.5, top])
        .show(ui.ctx(), |ui| match palette.mode.clone() {
            Mode::Prompting { action, prompt } => {
                ui.label(RichText::new(prompt.label).color(theme::text_dim()));
                // The prefill is a *hint*, not the field's contents, so Enter
                // accepts it and typing replaces it: `Palette::accept` reads an
                // untouched field as "the default you showed me".
                let field = ui.add(
                    egui::TextEdit::singleline(&mut palette.input)
                        .desired_width(f32::INFINITY)
                        .hint_text(&prompt.initial)
                        .font(egui::TextStyle::Monospace),
                );
                field.request_focus();
                let named = match action {
                    "marker.add-at-playhead" | "marker.rename-selected" => {
                        crate::sections_lane::usual(ui)
                    }
                    _ => None,
                };
                if let Some(name) = named {
                    palette.input = name.into();
                }
                if action == crate::quiet::VERB {
                    crate::quiet::level(ui, &mut palette.input);
                }
                if let Some(would) = would {
                    ui.label(RichText::new(would).color(theme::text_dim()));
                }
                if named.is_some() || ui.input(|i| i.key_pressed(Key::Enter)) {
                    // Through `accept`, not by parsing here: the empty-means-
                    // default and number-or-text rules live there.
                    if let Some(o) = step(palette.accept(registry, ctx, keymap)) {
                        out = o;
                    }
                } else if ui.input(|i| i.key_pressed(Key::Escape)) {
                    // Back to the list with the search intact, if there was one.
                    palette.cancel();
                }
            }
            Mode::Listing | Mode::Closed => {
                let field = ui.add(
                    egui::TextEdit::singleline(&mut palette.query)
                        .desired_width(f32::INFINITY)
                        .hint_text("Type a command…")
                        .font(egui::TextStyle::Monospace),
                );
                field.request_focus();

                let (up, down, enter, esc) = ui.input(|i| {
                    (
                        i.key_pressed(Key::ArrowUp),
                        i.key_pressed(Key::ArrowDown),
                        i.key_pressed(Key::Enter),
                        i.key_pressed(Key::Escape),
                    )
                });
                if up {
                    palette.up();
                }
                if down {
                    palette.down();
                }
                if esc {
                    palette.close();
                    return;
                }

                let matches = palette.matches(registry, ctx, keymap);
                let cursor = palette.selected(&matches);
                ui.separator();
                egui::ScrollArea::vertical()
                    .max_height(360.0)
                    .show(ui, |ui| {
                        for (i, m) in matches.iter().enumerate() {
                            let action = registry.get(m.id);
                            let on = action.and_then(|a| switches.of(a, ctx));
                            let mut line = action.map_or("", |a| a.line);
                            // Of what cannot be done, the one in front says why.
                            if !m.enabled && Some(i) == cursor {
                                line = action.and_then(|a| a.refusal(ctx)).unwrap_or(line);
                            }
                            if row(ui, m, Some(i) == cursor, on, line) {
                                palette.cursor = i;
                                if let Some(o) = step(palette.invoke(registry, ctx, m.id)) {
                                    out = o;
                                }
                            }
                        }
                        if matches.is_empty() {
                            ui.label(RichText::new("no matching command").color(theme::text_dim()));
                        }
                    });

                if enter {
                    if let Some(o) = step(palette.accept(registry, ctx, keymap)) {
                        out = o;
                    }
                }
            }
        });
    // A press anywhere else is done with it, as with a menu. Not the press that
    // opened it, which can be of this same frame.
    let elsewhere = shown.is_some_and(|w| {
        ui.input(|i| {
            let at = i.pointer.interact_pos();
            i.pointer.any_pressed() && at.is_some_and(|at| !w.response.rect.contains(at))
        })
    });
    if was_there && elsewhere && matches!(out, Outcome::Idle) {
        palette.close();
    }
    out
}

/// One palette row: a tick if it is a switch that is on, the title, what it is like
/// if that is said, and its shortcut on the right. Laid out rather than painted, so
/// the row stays a real widget that AccessKit and kittest can find by name.
fn row(ui: &mut Ui, m: &Match, highlighted: bool, on: Option<bool>, line: &str) -> bool {
    let mut clicked = false;
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if let Some(chord) = m.chord {
                ui.label(
                    RichText::new(keys::label(&chord))
                        .monospace()
                        .color(theme::text_dim()),
                );
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let color = if m.enabled {
                    theme::text()
                } else {
                    theme::text_dim()
                };
                let (slot, _) = ui.allocate_exact_size(
                    egui::vec2(TICK_W, ui.spacing().interact_size.y),
                    egui::Sense::hover(),
                );
                if on == Some(true) {
                    tick(ui, slot, color);
                }
                let resp = ui
                    .selectable_label(highlighted, RichText::new(m.title).color(color))
                    .on_hover_text(m.id);
                // What the tick says, for whoever cannot see it.
                if let Some(on) = on {
                    resp.widget_info(|| {
                        egui::WidgetInfo::selected(egui::WidgetType::Button, m.enabled, on, m.title)
                    });
                }
                clicked = m.enabled && resp.clicked();
                if !line.is_empty() {
                    ui.label(RichText::new(line).small().color(theme::text_dim()));
                }
            });
        });
    });
    clicked
}

fn step(s: Step) -> Option<Outcome> {
    match s {
        Step::Run { action, value } => Some(Outcome::Run(action.to_string(), value)),
        // `Ask` left the palette in its prompt state; the next frame draws it.
        Step::Ask(_) | Step::Nothing | Step::Closed => None,
    }
}

/// The menu bar. Every entry comes from the registry, so a verb cannot be in a
/// menu and not in the palette, or bound to a key and in neither.
pub fn menu(
    ui: &mut Ui,
    registry: &Registry,
    ctx: &Ctx,
    keymap: &Keymap,
    switches: Switches,
) -> Vec<Intent> {
    let mut out = Vec::new();
    egui::MenuBar::new().ui(ui, |ui| {
        let inside = |menu: &Menu| INSIDE.iter().find(|(label, _)| *label == menu.label);
        for menu in MENUS.iter().filter(|m| inside(m).is_none()) {
            ui.menu_button(menu.label, |ui| {
                // As tall as the window allows. A popup's first frame is laid
                // out in egui's default area (400 points high) and keeps the
                // size it found there, so without this a long menu showed its
                // first nineteen rows and scrolled the rest with nothing to
                // say there was a rest.
                let screen = ui.ctx().content_rect().height();
                let room = (screen - MENU_MARGIN).max(120.0);
                ui.set_max_height(room);
                // A row is one line: the menu is as wide as its longest, and
                // "Open Project…" is not two lines because "ctrl+shift+s" is
                // long.
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                // Scrolled all the same, so a menu taller than a small window
                // keeps its last entries reachable.
                egui::ScrollArea::vertical()
                    .max_height(room)
                    .show(ui, |ui| {
                        let mut rows = |ui: &mut Ui, group: &[&Action]| {
                            for a in group {
                                if menu_row(ui, a, ctx, keymap, switches) {
                                    out.push(Intent::act(a.id));
                                    ui.close();
                                }
                            }
                        };
                        let holds = |m: &&Menu| inside(m).is_some_and(|i| i.1 == menu.label);
                        for (i, group) in menu.rows(registry.all()).iter().enumerate() {
                            if i > 0 {
                                ui.separator();
                            }
                            rows(ui, group);
                            for sub in MENUS.iter().filter(holds).filter(|_| i == 0) {
                                ui.menu_button(sub.label, |ui| {
                                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                                    for (i, group) in sub.rows(registry.all()).iter().enumerate() {
                                        if i > 0 {
                                            ui.separator();
                                        }
                                        rows(ui, group);
                                    }
                                });
                            }
                        }
                    });
            });
        }
    });
    out
}

/// One row of a menu: the tick column, the title, the shortcut. Returns
/// whether it was clicked.
fn menu_row(ui: &mut Ui, a: &Action, ctx: &Ctx, keymap: &Keymap, switches: Switches) -> bool {
    let enabled = (a.enabled)(ctx);
    let on = switches.of(a, ctx);
    let chord = keymap.chord_for_in(a.id, ctx.edit.focus).map(|c| keys::label(&c));

    // The tick's column is an empty slot, painted into afterwards: it has no
    // text, so the row is still named by its title — which is what a QA
    // script and a screen reader ask for it by.
    let slot = egui::Id::new("menu-row-tick");
    let mut button =
        egui::Button::new((egui::Atom::custom(slot, egui::vec2(TICK_W, 0.0)), a.title));
    // Only where there is one: egui names a row "title shortcut", so an empty
    // shortcut left every unbound row with a trailing space in its name and
    // nothing could find "Rename Clip…" by asking for it.
    if let Some(chord) = &chord {
        button = button.shortcut_text(chord.as_str());
    } else if !a.line.is_empty() {
        button = button.shortcut_text(RichText::new(a.line).small());
    }
    let row = ui.add_enabled_ui(enabled, |ui| button.atom_ui(ui)).inner;
    if let Some(on) = on {
        if let (true, Some(slot)) = (on, row.rect(slot)) {
            let at = egui::Rect::from_center_size(
                egui::pos2(slot.center().x, row.response.rect.center().y),
                egui::Vec2::splat(TICK_W),
            );
            let color = match enabled {
                true => ui.visuals().widgets.inactive.fg_stroke.color,
                false => ui.visuals().widgets.noninteractive.fg_stroke.color,
            };
            tick(ui, at, color);
        }
        // The same name egui gave it, now with which way it is thrown.
        let name = match &chord {
            Some(chord) => format!("{} {chord}", a.title),
            None => a.title.to_string(),
        };
        row.response.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::Button, enabled, on, &name)
        });
    }
    let why = || a.refusal(ctx).unwrap_or("Not possible here");
    match enabled {
        true => row.response.clicked(),
        false => {
            row.response.on_disabled_hover_ui(|ui| {
                ui.label(why());
            });
            false
        }
    }
}

/// One group of rows inside a menu, separated from its neighbours by a rule.
///
/// A **predicate over `(category, id)`**, not a bare category: `Category` lives
/// in the model and is deliberately coarse, and which menu a verb appears
/// under is a question about *this window*, not about the document.
#[derive(Clone, Copy)]
pub struct Group {
    /// Categories that belong here, or empty for "any".
    cats: &'static [Category],
    /// Ids that belong here, or empty for "any". One ending in `.` or `-` is a
    /// prefix (`"view.zoom-"`); any other is that exact id, so `"edit.delete"`
    /// does not also claim `edit.delete-bars`. In a group written as a list of
    /// ids, the rows are drawn in the list's order.
    ids: &'static [&'static str],
    /// Ids that belong here whatever their category — a verb the frontend
    /// registered, filed beside the model's verbs for the same thing.
    also: &'static [&'static str],
    /// Ids that never belong here, whatever else matched.
    except: &'static [&'static str],
}

/// Whether `pattern` names `id`: a prefix if it ends in `.` or `-`, otherwise
/// exactly.
fn names(pattern: &str, id: &str) -> bool {
    match pattern.ends_with(['.', '-']) {
        true => id.starts_with(pattern),
        false => id == pattern,
    }
}

impl Group {
    const fn of(cats: &'static [Category]) -> Self {
        Group {
            cats,
            ids: &[],
            also: &[],
            except: &[],
        }
    }

    const fn ids(ids: &'static [&'static str]) -> Self {
        Group {
            cats: &[],
            ids,
            also: &[],
            except: &[],
        }
    }

    /// Of these categories, and only these ids among them.
    const fn only(mut self, ids: &'static [&'static str]) -> Self {
        self.ids = ids;
        self
    }

    const fn and(mut self, also: &'static [&'static str]) -> Self {
        self.also = also;
        self
    }

    const fn but_not(mut self, except: &'static [&'static str]) -> Self {
        self.except = except;
        self
    }

    /// Whether this group claims an action.
    pub fn holds(&self, cat: Category, id: &str) -> bool {
        if self.except.iter().any(|p| names(p, id)) {
            return false;
        }
        if self.also.iter().any(|p| names(p, id)) {
            return true;
        }
        let by_cat = self.cats.is_empty() || self.cats.contains(&cat);
        let by_id = self.ids.is_empty() || self.ids.iter().any(|p| names(p, id));
        by_cat && by_id
    }

    /// Where `id` sorts among this group's rows: by the place of the pattern
    /// that named it, so a group written as a list reads in that order. Ids
    /// claimed by category alone all sort together, after the listed ones, and
    /// keep the registry's order between themselves.
    fn place(&self, id: &str) -> usize {
        self.also
            .iter()
            .chain(self.ids)
            .position(|p| names(p, id))
            .unwrap_or(usize::MAX)
    }
}

/// One dropdown.
pub struct Menu {
    pub label: &'static str,
    pub groups: &'static [Group],
}

impl Menu {
    /// This menu's rows, group by group, leaving out the groups with nothing
    /// in them.
    ///
    /// **An action belongs to the first group that claims it**, which is what
    /// lets a menu end in a catch-all ("anything else of a track's") without
    /// listing its rows twice — and what makes a row appearing twice in one
    /// menu impossible rather than merely tested for.
    pub fn rows<'a>(&self, actions: &'a [Action]) -> Vec<Vec<&'a Action>> {
        let mut taken: Vec<&str> = Vec::new();
        let mut out = Vec::new();
        for group in self.groups {
            let mut rows: Vec<&Action> = actions
                .iter()
                .filter(|a| group.holds(a.category, a.id) && !taken.contains(&a.id))
                .collect();
            // Stable, so rows the list does not order stay in the registry's.
            rows.sort_by_key(|a| group.place(a.id));
            taken.extend(rows.iter().map(|a| a.id));
            if !rows.is_empty() {
                out.push(rows);
            }
        }
        out
    }
}

/// The menus that are opened from inside another, under its first few rows,
/// rather than from the bar, which is for what every project has.
const INSIDE: &[(&str, &str)] = &[
    ("Recording", "Clip"),
    ("Pitch of a Voice", "Clip"),
    ("Volume Line", "Clip"),
    ("Timing", "Clip"),
    ("Resampling", "Settings"),
    ("Drums", "Track"),
    ("Select Notes", "Notes"),
    ("Move, Size and Divide", "Notes"),
    ("Chords", "Notes"),
    ("Grids", "Edit"),
    ("Chords of the Song", "Edit"),
    ("In the Roll", "Notes"),
    ("Reshape", "Notes"),
    ("Dynamics", "Notes"),
    ("Writing on Notes", "Notes"),
    ("Tuning", "Notes"),
    ("Lane Tool", "Automation"),
    ("Modulation", "Automation"),
    ("Words and Chords", "File"),
    ("Sections and Markers", "Transport"),
    ("Tempo", "Transport"),
    ("Group", "Track"),
    ("External Instrument", "Track"),
    ("Versions", "Track"),
    ("Reference", "Mixer"),
    ("Sends", "Mixer"),
    ("Outputs", "Mixer"),
    ("Two Mixes", "Mixer"),
];

/// The verbs that choose notes by a rule: a menu of their own inside Notes.
const NOTE_PICKS: &[&str] = &["note.select-"];

/// A note moved, sized and made louder a step at a time: what the arrow keys
/// do in the roll, listed where their keys can be read.
const NOTE_NUDGES: &[&str] = &[
    "note.nudge-",
    "note.bar-",
    "note.transpose-octave-",
    "note.step-",
    "note.lengthen",
    "note.shorten",
    "note.louder",
    "note.softer",
    "note.divide",
];

/// What is done to the chords among the selected notes: likewise.
const NOTE_CHORDS: &[&str] = &[
    "note.name-chord",
    "note.invert-up",
    "note.invert-down",
    "note.voice-",
    "note.strum",
    "note.arpeggiate",
];

/// Which tracks are selected is Edit's, with the rest of what selects.
const TRACK_PICKS: &[&str] = &["track.select-", "track.extend-"];

/// Which verbs go under which menu, in order.
///
/// A table rather than a hand-written tree: the registry decides what exists
/// and this decides only where it is filed. Every menu that has a category of
/// its own ends in a catch-all group for it, so a new action appears in the
/// menus as soon as it is registered; one with no natural home fails
/// `every_action_is_in_exactly_one_menu` until it is given one.
///
/// Filed by what a user goes looking for, not by the module a command's type
/// lives in: undo and copy belong under Edit even though the model files them
/// as `Category::Project`, importing audio is under File although it makes a
/// clip, and the knife is under Clip although it is this window's verb.
///
/// And kept short enough to read. Notes, automation and plugins were once
/// under Clip and Track, which made those fifty-nine and thirty-eight rows
/// long; `no_menu_is_too_long_to_read` holds every menu to what a
/// default-sized window shows without scrolling.
pub const MENUS: &[Menu] = &[
    Menu {
        label: "File",
        groups: &[
            Group::ids(&[
                "project.new",
                "project.new-from-template",
                "project.open",
                "project.recent",
                "project.save",
                "project.save-as",
            ]),
            Group::ids(&[
                "project.new-tab",
                "project.open-in-tab",
                "project.close-tab",
            ]),
            // What comes into the project…
            Group::ids(&["project.import-midi", "project.import-daw", "clip.import-wav"]),
            // …and where to look for it…
            Group::ids(&["view.browse-", "loops.insert"]),
            // …and what leaves it.
            Group::ids(&[
                "project.export-audio",
                "project.export-sounds",
                "project.export-midi",
                "project.export-score-pdf",
                "project.export-parts-pdf",
                "project.export-chords-pdf",
                "project.export-musicxml",
                "project.export-daw",
                "file.export-wav",
                "file.export-wav-float",
                "file.export-stems",
            ]),
            Group::ids(&["project.", "file."]).but_not(&["project.resample-", "project.chord-sheet"]),
        ],
    },
    Menu {
        label: "Edit",
        groups: &[
            // The verbs the word means (`Category::Project` in the model).
            Group::ids(&[
                "edit.undo",
                "edit.redo",
                "edit.undo-steps",
                "view.toggle-history",
            ]),
            Group::ids(&[
                "edit.cut",
                "edit.copy",
                "edit.paste",
                "edit.duplicate",
                "edit.repeat",
                "edit.delete",
            ]),
            // On a sheet, the note before and after is selected too.
            Group::ids(&["edit.select-", "sheet.previous-note", "sheet.next-note"]),
            Group::ids(TRACK_PICKS),
            // The stretch of time picked out, or the loop.
            Group::ids(&[
                "edit.repeat-time",
                "edit.insert-silence",
                "edit.delete-time",
                "edit.delete-time-here",
                "edit.clear-time",
                "edit.split-at-ends",
            ]),
            Group::ids(&["edit.insert-bars", "edit.delete-bars", "clip.paste-at-bar"]),
        ],
    },
    Menu {
        label: "Clip",
        groups: &[
            Group::ids(&["clip.add-midi"]),
            // Cutting and joining.
            Group::ids(&[
                "clip.split-at-playhead",
                "view.toggle-knife",
                "view.toggle-range",
                "clip.merge-selected",
                "clip.trim-",
            ]),
            // Moving.
            Group::ids(&["clip.move-to-playhead", "clip.nudge-", "clip.snap-to-grid"]),
            Group::ids(&["clip.repeat-to-end", "clip.vary", "clip.duplicate-linked", "clip.select-linked", "clip.unlink"]),
            Group::ids(&["clip.toggle-mute-selected", "clip.rename-selected"]),
            // Out of the library of loops, and what can be done to what came
            // from it.
            Group::ids(&["loops.", "view.edit-loop", "view.detach-loop", "loop."])
                .but_not(&["loops.hear", "loops.insert"]),
            // Whatever a clip learns to do next.
            Group::of(&[Category::Clip]).but_not(&[
                "clip.import-wav",
                "clip.paste-at-bar",
                "loop.",
                "clip.toggle-lanes-follow",
                "clip.sounds-like-this",
                "clip.to-sampler",
                "clip.chop",
                "clip.set-gain-selected",
                "clip.normalise-selected",
                "clip.even-out-selected",
                "clip.ride-levels",
                "clip.clear-levels",
                "clip.crossfade-selected",
                "clip.cut-silence-selected",
                "clip.shorten-pauses",
                "clip.remove-noise",
                "clip.melody-to-notes",
                "clip.drums-to-notes",
                "clip.take-apart",
                "clip.fade-",
                "clip.set-fade-",
                "clip.set-warp-selected",
                "clip.toggle-keep-pitch",
                "clip.set-stretch-algo-selected",
                "clip.fit-to-bars",
                "clip.match-tempo",
                "clip.match-tempo-heard",
                "clip.tempo-from-recording",
                "clip.own-speed",
                "clip.tighten-",
                "clip.line-up",
                "clip.copy-groove",
                "clip.give-groove",
                "clip.loosen",
                "clip.as-played",
                "clip.tune-voice",
                "clip.steady-voice",
                "clip.as-sung",
                "clip.toggle-reverse-selected",
                "clip.set-offset-selected",
                "clip.resample-",
            ]),
            Group::of(&[Category::Take]),
        ],
    },
    // What only a recording has: a menu of its own inside Clip.
    Menu {
        label: "Recording",
        groups: &[
            Group::ids(&[
                "clip.set-gain-selected",
                "clip.normalise-selected",
                "clip.even-out-selected",
                "clip.fade-",
                "clip.set-fade-",
                "clip.crossfade-selected",
            ]),
            Group::ids(&["clip.cut-silence-selected", "clip.shorten-pauses", "clip.remove-noise"]),
            Group::ids(&["clip.melody-to-notes", "clip.drums-to-notes", "clip.take-apart"]),
            // How long it lasts, and what that does to it.
            Group::ids(&[
                "clip.fit-to-bars",
                "clip.match-tempo",
                "clip.match-tempo-heard",
                "clip.tempo-from-recording",
                "clip.own-speed",
                "clip.set-warp-selected",
                "clip.toggle-keep-pitch",
                "clip.set-stretch-algo-selected",
            ]),
            Group::ids(&["clip.toggle-reverse-selected", "clip.set-offset-selected"]),
            Group::ids(&["clip.sounds-like-this"]),
            // How it is read when its length or pitch is not its own.
            Group::ids(&["clip.resample-"]),
        ],
    },
    // How high a voice sings.
    Menu {
        label: "Pitch of a Voice",
        groups: &[Group::ids(&["clip.tune-voice", "clip.steady-voice", "clip.as-sung"])],
    },
    // How loud it is from one moment to the next.
    Menu {
        label: "Volume Line",
        groups: &[
            Group::ids(&["clip.ride-levels", "clip.clear-levels"]),
            Group::ids(&["view.toggle-levels"]),
        ],
    },
    // When what is in a recording is heard.
    Menu {
        label: "Timing",
        groups: &[
            Group::ids(&["clip.tighten-"]),
            Group::ids(&["clip.loosen", "clip.as-played"]),
            Group::ids(&["clip.line-up"]),
            Group::ids(&["clip.copy-groove", "clip.give-groove"]),
            Group::ids(&["view.toggle-timing"]),
        ],
    },
    Menu {
        label: "Notes",
        groups: &[
            Group::of(&[Category::Note]).but_not(&[
                "drums.",
                "note.play-as-written",
                "note.level-",
                "note.crescendo",
                "note.diminuendo",
                "note.accent",
                "note.dot",
                "note.tie",
                "note.lyrics",
                "note.write",
                "note.way",
                "note.unwrite",
                "note.select-",
                "note.nudge-",
                "note.bar-",
                "note.transpose-octave-",
                "note.step-",
                "note.lengthen",
                "note.shorten",
                "note.louder",
                "note.softer",
                "note.divide",
                "note.name-chord",
                "note.invert-up",
                "note.invert-down",
                "note.voice-",
                "note.strum",
                "note.arpeggiate",
                "note.add-ratios",
                "note.tune-",
                "note.detune",
                "note.clear-detune",
            ]),
            // The key the roll shades its rows for.
            Group::ids(&["edit.set-scale"]),
        ],
    },
    // What the pointer does in the roll and how the roll is drawn: its
    // tools, its rows, what is shown behind. A menu of its own inside Notes,
    // which was at the limit of what can be read with them in it.
    Menu {
        label: "In the Roll",
        groups: &[Group::ids(&["roll."]).but_not(&["roll.shape-", "roll.snap-"])],
    },
    Menu {
        label: "Select Notes",
        groups: &[Group::ids(NOTE_PICKS)],
    },
    Menu {
        label: "Move, Size and Divide",
        groups: &[Group::ids(NOTE_NUDGES)],
    },
    // Writing them, and correcting the chords and the key the notes were heard to be in.
    Menu {
        label: "Chords of the Song",
        groups: &[Group::ids(&["harmony."])],
    },
    // The timeline's grid, the notes', and what is about both, inside Edit.
    Menu {
        label: "Grids",
        groups: &[
            Group::ids(&[
                "edit.cycle-snap",
                "edit.cycle-snap-back",
                "edit.snap-triplet",
                "edit.snap-dotted",
                "edit.toggle-snap",
                "edit.snap-follows-zoom",
                "edit.set-snap",
            ]),
            Group::ids(&[
                "edit.cycle-quantize",
                "edit.cycle-quantize-back",
                "edit.note-grid-triplet",
                "edit.note-grid-dotted",
                "edit.toggle-note-grid",
                "edit.note-grid-follows-zoom",
                "edit.set-quantize",
            ]),
            Group::ids(&["edit.link-grids", "roll.snap-to-lines"]),
        ],
    },
    Menu {
        label: "Reshape",
        groups: &[Group::ids(&["roll.shape-"])],
    },
    Menu {
        label: "Chords",
        groups: &[Group::ids(NOTE_CHORDS)],
    },
    Menu {
        label: "Writing on Notes",
        groups: &[Group::ids(&[
            "note.lyrics",
            "note.write",
            "note.way",
            "note.unwrite",
        ])],
    },
    // What the keys sound, and notes that are off them: inside Notes.
    Menu {
        label: "Tuning",
        groups: &[
            Group::ids(&["tuning.set", "tuning.set-steps", "tuning.load"]).but_not(&[
                "tuning.set-root",
                "tuning.set-reference",
                "tuning.set-track-use",
            ]),
            Group::ids(&["tuning.set-root", "tuning.set-reference", "tuning.set-track-use"]),
            Group::ids(&["tuning.save-"]),
            Group::ids(&["note.add-ratios", "note.tune-", "note.detune", "note.clear-detune"]),
        ],
    },
    // How loud, as a score writes it: inside Notes.
    Menu {
        label: "Dynamics",
        groups: &[
            Group::ids(&["note.level-"]),
            Group::ids(&["note.crescendo", "note.diminuendo", "note.accent"]),
        ],
    },
    Menu {
        label: "Sheet",
        groups: &[
            Group::ids(&["sheet.toggle-pages", "sheet.bigger", "sheet.smaller"]),
            // Writing: how long, and then which note.
            Group::ids(&["sheet.toggle-writing"]),
            Group::ids(&[
                "sheet.length-",
                "sheet.dot",
                "sheet.triplet",
                "sheet.tie",
                "sheet.rest",
            ]),
            Group::ids(&["sheet.write-"]),
            Group::ids(&["sheet.add-"]),
            // What is written already.
            Group::ids(&["note.play-as-written", "note.dot", "note.tie"]),
        ],
    },
    Menu {
        label: "Drums",
        groups: &[
            // The map.
            Group::ids(&["drums.toggle-roll", "drums.set-map", "drums.retarget"]),
            Group::ids(&[
                "drums.learn-map",
                "drums.plugin-map",
                "drums.import-map",
                "drums.export-map",
            ]),
            Group::ids(&[
                "drums.add-lane",
                "drums.rename-lane",
                "drums.hide-lane",
                "drums.remove-lane",
                "drums.lane-",
            ]),
            Group::ids(&["drums.mute-lane", "drums.solo-lane", "drums.hear-all"]),
            // One track or many.
            Group::ids(&[
                "drums.split-",
                "drums.split",
                "drums.move-lane-out",
                "drums.merge",
            ]),
            Group::ids(&[
                "drums.select-kit",
                "drums.group",
                "drums.ungroup",
                "drums.leave-kit",
            ]),
            // The hits. And whatever drums learn next.
            Group::ids(&["drums."]),
        ],
    },
    Menu {
        label: "Automation",
        groups: &[
            // Lanes: showing them, and making one.
            Group::ids(&[
                "automation.pick",
                "automation.automate-touched",
                "automation.follow-sound",
                "automation.add-lane",
                "automation.remove-lane",
            ]),
            // And what draws one for you.
            Group::ids(&["master.fade-"]),
            Group::ids(&[
                "automation.cycle-mode",
                "automation.toggle-bypass",
                "automation.clear-track",
                // Whether moving a clip moves it.
                "clip.toggle-lanes-follow",
            ]),
            // A stretch of one.
            Group::ids(&[
                "automation.select-loop",
                "automation.set-stretch-value",
                "automation.write-current",
                "automation.scale-stretch",
                "automation.fill-shape",
            ]),
            // The line out of a point.
            Group::ids(&[
                "automation.shape-",
                "automation.toggle-point-shape",
                "automation.bend-points",
                "automation.thin-points",
            ]),
            Group::of(&[Category::Automation]).but_not(&["automation.tool-", "modulation."]),
        ],
    },
    // What the pointer does on a lane: five rows that are a picture each on
    // the strip over the track headers, so they are one row here.
    Menu {
        label: "Lane Tool",
        groups: &[Group::ids(&["automation.tool-"])],
    },
    Menu {
        label: "Track",
        groups: &[
            Group::ids(&["track.add-"]).but_not(&["track.add-external"]),
            Group::ids(&[
                "track.rename-selected",
                "track.duplicate-selected",
                "track.move-up-selected",
                "track.move-down-selected",
                "track.set-colour-selected",
                "track.clear-colour-selected",
                "track.freeze-selected",
                "track.remove-selected",
            ]),
            // What a strip's buttons do. (`only`, because a send's pre/post
            // toggle is a `track.toggle-` too, and belongs with the sends.)
            Group::of(&[Category::Track]).only(&[
                "track.toggle-",
                "track.solo-exclusive-selected",
                "track.clear-all-",
            ])
            .but_not(&["track.toggle-fold-selected"]),
            // Its level, and where that goes.
            Group::ids(&[
                "track.set-gain-selected",
                "track.set-pan-selected",
                "track.set-width-selected",
                "track.set-input-trim-selected",
                "track.set-route",
            ]),
            // The sends are the mixer's.
            Group::of(&[Category::Routing]).but_not(&[
                "scene.",
                "mixer.",
                "track.send-to-new-",
                "track.set-send-level",
                "track.toggle-send-pre",
                "track.remove-send",
            ]),
            // A track *as a track*, minus the desk-wide verbs `actions/mixer.rs`
            // also files under `Category::Track`.
            Group::of(&[Category::Track]).but_not(&[
                "master.",
                "monitor.",
                "reference.",
                "outputs.",
                "scene.",
                "drums.",
                "version.",
                "track.select-",
                "track.extend-",
                // One fader over several, which is the mixer's.
                "track.assign-vca-",
                "track.clear-vca-",
                // Nor has it room for these.
                "track.set-low-shelf-",
                "track.set-high-shelf-",
                "track.group-selected",
                "track.ungroup-selected",
                "track.toggle-fold-selected",
                "track.sounds-apart",
                "track.sound-apart",
                "track.add-external",
            ]),
        ],
    },
    Menu {
        label: "Modulation",
        // What moves controls by itself.
        groups: &[Group::ids(&["view.toggle-modulation"]), Group::ids(&["modulation."])],
    },
    Menu {
        label: "Group",
        groups: &[Group::ids(&[
            "track.group-selected",
            "track.ungroup-selected",
            "track.toggle-fold-selected",
            "track.sounds-apart",
            "track.sound-apart",
        ])],
    },
    Menu {
        label: "External Instrument",
        groups: &[Group::ids(&["track.add-external", "plugin.external-port"])],
    },
    Menu {
        label: "Versions",
        groups: &[
            Group::ids(&["version.new", "version.duplicate"]),
            Group::ids(&["version.next", "version.previous", "version.choose"]),
            Group::ids(&["version."]),
        ],
    },
    Menu {
        label: "Plugins",
        // What is *on a track*. The list of what is installed is a setting.
        groups: &[Group::of(&[Category::Plugin])
            // What makes a sampler of a clip is with what else fills one.
            .and(&["view.insert-plugin", "view.insert-note-effect", "view.insert-chain", "view.keep-chain", "clip.to-sampler", "clip.chop"])
            .but_not(&["plugin.rescan", "plugin.run-all-apart", "plugin.external-port"]),
            Group::ids(&["view.close-plugin-windows"])],
    },
    Menu {
        label: "Mixer",
        groups: &[
            // The fades are written as a lane: they are under Automation.
            Group::ids(&["mixer.rough-levels", "master."]).but_not(&["master.fade-"]),
            Group::ids(&["track.assign-vca-selected", "track.clear-vca-selected"]),
            Group::ids(&["track.set-low-shelf-", "track.set-high-shelf-"]),
            Group::ids(&["monitor."]),
            // Mixer snapshots (`Category::Routing` in the model).
            Group::ids(&["scene."]).but_not(&["scene.compare", "scene.compare-"]),
            // Looking into the mix, and taking sound out of any point of it.
            // The window itself is under View.
            Group::ids(&["visualiser."]),
            // Where everything goes, and the windows taken out of this one.
            Group::ids(&[
                "view.toggle-routing",
                "view.toggle-graph",
                "graph.track",
                "view.detach-graph",
                "view.detach-mixer",
                "view.detach-visualiser",
            ]),
        ],
    },
    Menu {
        label: "Sends",
        groups: &[
            Group::ids(&["track.send-to-new-"]),
            Group::ids(&["track.set-send-level", "track.toggle-send-pre", "track.remove-send"]),
        ],
    },
    Menu {
        label: "Outputs",
        groups: &[
            Group::ids(&["outputs.add-headphones", "outputs.as-the-song", "outputs.click"]),
            Group::ids(&["outputs."]),
        ],
    },
    Menu {
        label: "Two Mixes",
        groups: &[
            Group::ids(&["scene.compare", "scene.compare-"]),
        ],
    },
    Menu {
        label: "Reference",
        groups: &[Group::ids(&["reference."])],
    },
    Menu {
        label: "Transport",
        groups: &[
            Group::ids(&[
                "transport.play-stop",
                "transport.play",
                "transport.stop",
                "transport.record",
                "transport.play-from-selection",
            ]),
            Group::ids(&[
                "transport.rewind",
                "transport.go-to-end",
                "transport.go-to-bar",
                "transport.nudge-playhead-",
            ]),
            Group::ids(&[
                "transport.toggle-loop",
                "transport.toggle-auto-loop",
                "transport.loop-selection",
                "transport.clear-loop",
            ]),
            Group::ids(&[
                "transport.toggle-metronome",
                "transport.set-count-in",
                "transport.cycle-count-in",
            ]),
            // What plays that is not the song.
            Group::ids(&[
                "view.toggle-keyboard",
                "loops.hear",
                "view.toggle-autoplay",
                "view.stop-preview",
            ]),
            Group::of(&[Category::Transport]).but_not(&[
                "looper.",
                "transport.record-",
                "transport.cycle-passes",
                "transport.quantize-recorded",
                "transport.keep-record-on",
                "transport.set-metronome-level",
            ]),
        ],
    },
    // The parts of the song and the markers they begin at: inside Transport.
    Menu {
        label: "Sections and Markers",
        groups: &[
            Group::ids(&["marker."]),
            Group::ids(&["section."]),
            Group::ids(&["view.toggle-sections"]),
        ],
    },
    // What is written down with the song: inside File.
    Menu {
        label: "Words and Chords",
        groups: &[
            Group::ids(&["view.toggle-notepad", "view.toggle-prompter", "project.chord-sheet"]),
            Group::ids(&["lyrics."]),
        ],
    },
    // How fast the song is, and whether the timeline shows it: inside
    // Transport.
    Menu {
        label: "Tempo",
        groups: &[
            Group::of(&[Category::Tempo]),
            Group::ids(&["tempo.tap"]),
            Group::ids(&["view.toggle-seconds"]),
        ],
    },
    Menu {
        label: "Looper",
        groups: &[
            Group::ids(&["view.toggle-looper", "view.detach-looper"]),
            Group::ids(&[
                "looper.press",
                "looper.launch",
                "looper.overdub",
                "looper.stop",
                "looper.mute",
                "looper.fade",
            ]),
            Group::ids(&["looper.scene", "looper.stop-all", "looper.fade-all"]),
            Group::ids(&["looper.step-", "looper.clear"]),
            Group::ids(&["looper.half-", "looper.double-", "looper.reverse"]),
            // To the timeline, and from it.
            Group::ids(&[
                "looper.put",
                "looper.put-playing",
                "looper.capture",
                "looper.send",
            ]),
            Group::ids(&["looper."]),
        ],
    },
    Menu {
        label: "View",
        groups: &[
            Group::ids(&["view.zoom-"]),
            Group::ids(&["view.taller-tracks", "view.shorter-tracks"]),
            Group::ids(&["view.toggle-follow"]),
            // What the window shows…
            Group::ids(&[
                "view.toggle-sidebar",
                "view.browser-view",
                "view.toggle-mixer",
                "view.toggle-locations",
                "view.toggle-visualiser",
            ]),
            Group::ids(&[
                "view.next-tab",
                "view.previous-tab",
                "view.split-right",
                "view.split-down",
                "view.close-split",
            ]),
            // …which rows the arrangement has…
            Group::ids(&[
                "view.toggle-automation",
                "view.toggle-takes",
                "view.toggle-tempo",
                "view.toggle-harmony",
                "view.toggle-overview",
            ]),
            // …and where the piano roll is.
            Group::ids(&[
                "view.editor-arrange",
                "view.editor-split",
                "view.toggle-split",
                "view.editor-piano",
                "view.editor-score",
                "view.toggle-sheet",
                "view.open-piano",
                "view.detach-piano",
                "view.toggle-inline",
                "view.editor-back",
            ]),
            Group::ids(&["view."]).but_not(&[
                "view.toggle-knife",
                "view.toggle-range",
                "view.toggle-timing",
                "view.toggle-levels",
                "view.toggle-keyboard",
                "view.toggle-history",
                "view.toggle-notepad",
                "view.toggle-prompter",
                "view.insert-",
                "view.keep-chain",
                "view.close-plugin-windows",
                "view.browse-",
                "view.edit-loop",
                "view.detach-loop",
                "view.toggle-autoplay",
                "view.stop-preview",
                "view.toggle-routing",
                "view.toggle-graph",
                "view.toggle-modulation",
                "view.detach-graph",
                "view.detach-mixer",
                "view.detach-visualiser",
                "view.toggle-looper",
                "view.detach-looper",
                "view.toggle-sections",
                "view.toggle-seconds",
            ]),
        ],
    },
    Menu {
        label: "Settings",
        groups: &[
            Group::ids(&[
                "audio.settings",
                "audio.preferences",
                "audio.shortcuts",
                "audio.plugins",
                "plugin.rescan",
                "plugin.run-all-apart",
            ]),
            // Getting sound in: the sockets it comes from, whether it is
            // heard on the way, and what a pass keeps of it. Here and not
            // under Transport, which is as long as a menu may be.
            Group::ids(&["audio.inputs", "audio.tuner", "audio.deal-inputs"]),
            Group::ids(&["audio.toggle-monitor", "audio.cycle-monitor"]),
            Group::ids(&[
                "transport.record-takes",
                "transport.record-layers",
                "transport.record-replace",
                "transport.cycle-passes",
                "transport.quantize-recorded",
                "transport.keep-record-on",
            ]),
            Group::ids(&["transport.set-metronome-level"]),
            Group::ids(&[
                "transport.keep-played",
                "transport.toggle-punch",
                "transport.clear-clip",
            ]),
            Group::ids(&["audio."]),
            // A controller bound to a fader: set up once, like a device.
            Group::ids(&["midi."]),
        ],
    },
    // How every recording is read that does not say so itself: the clips' own are
    // under Recording.
    Menu {
        label: "Resampling",
        groups: &[Group::ids(&["project.resample-"])],
    },
];

/// How much of the screen a dropdown leaves for the chrome above and below it.
/// The menu bar it hangs from, plus a little air at the bottom.
const MENU_MARGIN: f32 = 64.0;
