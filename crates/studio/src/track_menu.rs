//! **A track's own menu** — what right-clicking its header or its mixer strip
//! offers: an audio track's input, its instrument and effects, its colour, whether the chords are read from
//! it, what can be done with it as drums, renaming, duplicating, moving and
//! removing it.
//!
//! Every row but Rename runs a registry verb, so it acts on the selection as
//! the menu bar's would. Right-clicking a track outside the selection selects
//! it first, so the menu always means at least the track it was opened on.

use egui::{vec2, Response, Sense, Ui};

use applause_edit::action::{Edit, Value};
use applause_edit::actions::harmony::usage_name;
use applause_edit::actions::track::SWATCHES;
use applause_edit::harmony::{TrackVerdict, Use};
use applause_edit::ops;
use applause_edit::{Focus, Selection};
use applause_model::routing::Route;
use applause_model::track::{Track, TrackKind};
use applause_model::Document;

use crate::intent::Intent;
use crate::theme;

/// What was chosen. Renaming happens in place, in a field the caller owns, so
/// it is asked for rather than done.
#[derive(Default)]
pub struct Chosen {
    pub intents: Vec<Intent>,
    pub rename: bool,
}

/// The menu, on `resp`'s right-click. `inputs` adds an audio track's Input
/// submenu — this track's alone, not the selection's: which socket a
/// microphone is in is a fact about one track. `slots` is what the rows for its
/// plugins need to know. `heard` is what the reading of the song's chords made
/// of it. `home` is the surface the track was clicked on,
/// which the keyboard goes back to.
#[allow(clippy::too_many_arguments)]
pub fn show(
    resp: &Response,
    doc: &Document,
    home: Focus,
    t: &Track,
    sel: &Selection,
    inputs: Option<crate::device::Inputs<'_>>,
    slots: crate::rack::Slots<'_>,
    heard: Option<TrackVerdict>,
) -> Chosen {
    let mut out = Chosen::default();
    resp.context_menu(|ui| {
        let run = |out: &mut Chosen, intent: Intent| {
            out.intents.extend(selecting(t, sel));
            out.intents.push(intent);
        };
        if let Some(inputs) = inputs.filter(|_| t.kind == TrackKind::Audio) {
            ui.menu_button(format!("Input {}", inputs.short(t.id)), |ui| {
                out.intents.extend(inputs.menu(ui, t.id, true));
            });
        }
        let plugins = match t.kind {
            TrackKind::Midi => "Instrument and Effects",
            _ => "Effects",
        };
        ui.menu_button(plugins, |ui| {
            out.intents.extend(slots.rows(ui, t, sel));
        });
        let others: Vec<_> = doc.tracks.iter().filter(|o| o.id != t.id && !o.reference).collect();
        if !others.is_empty() {
            let menu = ui.menu_button("Duck Under", |ui| {
                for o in others {
                    let says = match ops::duck::by_its_kick(o) {
                        true => format!("The Kick of {}", o.name),
                        false => o.name.clone(),
                    };
                    let on = ops::duck::made(t, o.id).is_some();
                    if ui.add_enabled(!on, egui::Button::new(says)).clicked() {
                        let value = Value::Text(format!("#{}", o.id.0));
                        run(&mut out, Intent::act_with("plugin.duck-under", value));
                        ui.close();
                    }
                }
            });
            menu.response.on_hover_text("Turned down each time another track sounds: a bass that makes room for the kick");
        }
        if crate::outs::any(t, &slots.marks.offers) {
            ui.menu_button("Tracks of Their Own", |ui| {
                out.intents.extend(crate::outs::rows(ui, doc, t, &slots.marks.offers));
            });
        }
        if crate::offer::row(ui, "Node Graph", "graph.track") {
            run(&mut out, Intent::act("graph.track"));
        }
        ui.separator();
        ui.menu_button("Show", |ui| {
            for (label, verb, ok) in [
                ("Its Notes, to Edit Them", "view.toggle-inline", t.kind == TrackKind::Midi),
                ("Its Automation", "view.toggle-automation", true),
                ("Its Takes", "view.toggle-takes", crate::takes::rows(t) > 0),
            ] {
                if ok && crate::offer::tick(ui, label, verb) {
                    run(&mut out, Intent::act(verb));
                }
            }
        });
        ui.menu_button("Colour", |ui| {
            for (name, c) in SWATCHES {
                ui.horizontal(|ui| {
                    let (chip, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
                    ui.painter().rect_filled(chip, 2.0, theme::rgb(*c));
                    if ui.selectable_label(t.colour == Some(*c), *name).clicked() {
                        run(
                            &mut out,
                            Intent::act_with("track.set-colour-selected", text(name)),
                        );
                        ui.close();
                    }
                });
            }
            ui.separator();
            if ui.selectable_label(t.colour.is_none(), "None").clicked() {
                run(
                    &mut out,
                    Intent::act_with("track.set-colour-selected", text("none")),
                );
                ui.close();
            }
            // The verb's own prompt, which takes any `#rrggbb`.
            if ui.button("Other…").clicked() {
                run(&mut out, Intent::act("track.set-colour-selected"));
                ui.close();
            }
            ui.separator();
            if crate::offer::tick(ui, "New Tracks Get a Random Colour", "audio.random-colours") {
                out.intents.push(Intent::act("audio.random-colours"));
            }
        });
        if t.kind == TrackKind::Midi {
            ui.menu_button("Harmony", |ui| {
                harmony(ui, t, heard, |usage| {
                    let usage = text(usage_name(usage));
                    run(&mut out, Intent::act_with("harmony.set-track-use", usage));
                });
            });
        }
        if t.kind == TrackKind::Audio && !t.reference {
            ui.menu_button("In Another Key", |ui| {
                for (usage, label) in [
                    (Use::Auto, "Goes Along if It Has a Pitch"),
                    (Use::Always, "Always Goes Along"),
                    (Use::Never, "Stays as Recorded"),
                ] {
                    if ui.selectable_label(t.harmony == usage, label).clicked() {
                        run(&mut out, Intent::act_with("harmony.set-track-use", text(usage_name(usage))));
                        ui.close();
                    }
                }
            })
            .response
            .on_hover_text("What its recordings do when the song is put in another key");
        }
        if t.kind == TrackKind::Midi && doc.tuning.is_some() {
            ui.menu_button("Tuning", |ui| {
                if let Some(Intent::Command(cmds)) = crate::piano::tunings::uses(ui, t) {
                    run(&mut out, Intent::Command(cmds));
                }
            });
        }
        if t.kind == TrackKind::Midi {
            ui.menu_button("Drums", |ui| {
                crate::kits::menu(ui, doc, t, sel, |verb| {
                    // With a roll in front the drum verbs are about its track.
                    out.intents.push(Intent::cursor(Edit::Focus(home)));
                    run(&mut out, Intent::act(verb));
                });
            });
        }
        ui.menu_button("Versions", |ui| {
            for (i, v) in t.versions.iter().enumerate() {
                if ui.selectable_label(t.version == Some(v.id), &v.name).clicked() {
                    let n = Value::Number(i as f64 + 1.0);
                    run(&mut out, Intent::act_with("version.choose", n));
                    ui.close();
                }
            }
            if !t.versions.is_empty() {
                ui.separator();
            }
            for (label, verb) in [
                ("New Empty Version", "version.new"),
                ("Duplicate Version", "version.duplicate"),
                ("Rename Version…", "version.rename"),
                ("Delete Version", "version.delete"),
            ] {
                let first = matches!(verb, "version.new" | "version.duplicate");
                if crate::offer::row_if(ui, first || !t.versions.is_empty(), label, verb, "This track has only one version") {
                    run(&mut out, Intent::act(verb));
                }
            }
        });
        if ui.button("Rename…").clicked() {
            out.intents.extend(selecting(t, sel));
            out.rename = true;
            ui.close();
        }
        for (label, verb) in [
            ("Duplicate", "track.duplicate-selected"),
            ("Move Up", "track.move-up-selected"),
            ("Move Down", "track.move-down-selected"),
        ] {
            if crate::offer::row(ui, label, verb) {
                run(&mut out, Intent::act(verb));
            }
        }
        ui.menu_button("Group", |ui| {
            let chosen = sel.tracks().contains(t.id).then(|| sel.tracks().len()).unwrap_or(1);
            let group = match chosen {
                1 => "Give This Track a Bus".into(),
                n => format!("Group {n} Tracks"),
            };
            if crate::offer::row(ui, &group, "track.group-selected") {
                run(&mut out, Intent::act("track.group-selected"));
            }
            let inside = matches!(t.route, Route::Track(_));
            let fold = "track.toggle-fold-selected";
            if crate::offer::row_if(ui, inside || doc.gathers(t.id), "Fold or Unfold", fold, "No other track plays into this one") {
                run(&mut out, Intent::act(fold));
            }
            let bus = t.kind == TrackKind::Bus && doc.gathers(t.id);
            let ungroup = "track.ungroup-selected";
            if crate::offer::row_if(ui, bus, "Ungroup", ungroup, "This is not the bus of a group") {
                run(&mut out, Intent::act(ungroup));
            }
        });
        if crate::offer::row(ui, "Save for Other Songs…", "track.save-selected") {
            run(&mut out, Intent::act("track.save-selected"));
        }
        ui.separator();
        if crate::offer::row(ui, "Remove Track", "track.remove-selected") {
            run(&mut out, Intent::act("track.remove-selected"));
        }
    });
    out
}

/// Whether the chords and the key are read from this track, and for Auto what
/// was decided and why: a choice made for somebody has to say so, or the only
/// way to find it out is to notice that the chords are wrong.
fn harmony(ui: &mut Ui, t: &Track, heard: Option<TrackVerdict>, mut run: impl FnMut(Use)) {
    let auto = match heard.filter(|_| t.harmony == Use::Auto) {
        Some(v) if v.used => format!("Auto: used, {}", v.why.text()),
        Some(v) => format!("Auto: ignored, {}", v.why.text()),
        None => "Auto".into(),
    };
    for (usage, label) in [
        (Use::Auto, auto.as_str()),
        (Use::Always, "Always Use"),
        (Use::Never, "Never Use"),
    ] {
        if ui.selectable_label(t.harmony == usage, label).clicked() {
            run(usage);
            ui.close();
        }
    }
}

fn text(s: &str) -> Value {
    Value::Text(s.into())
}

/// The selection a row acts on: the current one if it holds this track, else
/// this track alone.
fn selecting(t: &Track, sel: &Selection) -> Option<Intent> {
    if sel.tracks().contains(t.id) {
        return None;
    }
    let mut sel = sel.clone();
    sel.select_track(t.id);
    Some(Intent::cursor(Edit::Selection(sel)))
}
