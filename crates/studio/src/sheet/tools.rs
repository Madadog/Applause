//! The strip over the page: how it is laid out, what is written next, and
//! which staves there are.
//!
//! Almost every button is a verb's, so it does what the key and the menu do.
//! What is left is a choice from a list, which a verb cannot ask for.

use applause_edit::score::loudness::Level;
use applause_edit::score::{Setting, Tab, Want};
use applause_edit::neck;
use applause_model::document::Document;
use applause_model::prefs::{PrefsCommand, Staff};
use applause_model::track::{Track, TrackKind};
use applause_session::strings::tunings::TUNINGS;
use egui::{pos2, vec2, Align, Layout, Rect, Response, RichText, Sense, Ui, UiBuilder};

use super::font::Pen;
use super::State;
use crate::intent::Intent;
use crate::theme;

/// The written lengths, shortest first, as the keys 1 to 7 have them: how many
/// times a whole note is halved, the verb that chooses it, and its name.
pub const LENGTHS: [(u8, &str, &str); 7] = [
    (6, "sheet.length-64th", "64th"),
    (5, "sheet.length-32nd", "32nd"),
    (4, "sheet.length-16th", "16th"),
    (3, "sheet.length-eighth", "eighth"),
    (2, "sheet.length-quarter", "quarter"),
    (1, "sheet.length-half", "half"),
    (0, "sheet.length-whole", "whole"),
];

pub(super) fn show(
    ui: &mut Ui,
    rect: Rect,
    state: &mut State,
    doc: &Document,
    whole: bool,
    detached: bool,
    want: &[Want],
) -> Vec<Intent> {
    let mut out = Vec::new();
    ui.painter_at(rect).rect_filled(rect, 0.0, theme::row());
    let inner = rect.shrink2(vec2(6.0, 2.0));
    let mut bar = ui.new_child(
        UiBuilder::new()
            .id_salt(("sheet-tools", whole))
            .max_rect(inner)
            .layout(Layout::left_to_right(Align::Center)),
    );
    let ui = &mut bar;
    ui.set_clip_rect(rect.intersect(ui.clip_rect()));
    ui.spacing_mut().item_spacing.x = 3.0;

    let mut verb = |resp: Response, id: &str| {
        if resp.clicked() {
            out.push(Intent::act(id));
        }
    };

    if !whole {
        let roll = ui.selectable_label(false, "Roll");
        verb(
            roll.on_hover_text("Show these clips in the piano roll"),
            "view.toggle-sheet",
        );
        let _ = ui.selectable_label(true, "Sheet");
        ui.separator();
    }
    for (pages, label, tip) in [
        (false, "Line", "One long line, along the timeline"),
        (
            true,
            "Page",
            "Lines as wide as the window, one under another",
        ),
    ] {
        let on = state.pages == pages;
        let resp = ui.selectable_label(on, label).on_hover_text(tip);
        if !on {
            verb(resp, "sheet.toggle-pages");
        }
    }
    ui.separator();

    verb(
        ui.selectable_label(state.writing, "Write")
            .on_hover_text("Click the staff to write notes, or type their letters (N)"),
        "sheet.toggle-writing",
    );
    for (i, (log, id, name)) in LENGTHS.iter().enumerate() {
        let on = state.length.value.log == *log;
        let key = i + 1;
        let resp = length_button(ui, *log, on, name);
        verb(
            resp.on_hover_text(format!(
                "A {name} note ({key})\nthe selected notes are made this long"
            )),
            id,
        );
    }
    for (on, label, id, tip) in [
        (
            state.length.value.dots > 0,
            "Dot",
            "sheet.dot",
            "Half as long again (.)",
        ),
        (
            state.length.triplet,
            "3",
            "sheet.triplet",
            "Three in the time of two (Ctrl+3)",
        ),
        (
            false,
            "Tie",
            "sheet.tie",
            "Tie the selected notes to one more of this length (T)",
        ),
        (
            false,
            "Rest",
            "sheet.rest",
            "Leave a rest, or turn the selected notes into rests (0)",
        ),
    ] {
        verb(ui.selectable_label(on, label).on_hover_text(tip), id);
    }
    let mut said = None;
    ui.menu_button("Dynamics", |ui| said = dynamics(ui))
        .response
        .on_hover_text("How loud the selected notes are, hairpins, accents and slurs");
    ui.separator();

    // The choices.
    let mut chosen = Vec::new();
    ui.menu_button("Staves", |ui| {
        staves(ui, state, doc, whole, want, &mut chosen);
    })
    .response
    .on_hover_text("Clefs, tablature, and which tracks are shown");
    ui.menu_button("Reading", |ui| reading(ui, state))
        .response
        .on_hover_text("How closely the playing is written out");
    for (by, label, tip) in [
        (1.0 / 1.12, "−", "Smaller staves"),
        (1.12, "+", "Bigger staves"),
    ] {
        let resp = ui.small_button(label).on_hover_text(tip);
        crate::a11y::button(&resp, tip);
        if resp.clicked() {
            state.resize(by);
        }
    }
    ui.separator();
    ui.menu_button("Export", |ui| {
        for (label, tip, id) in [
            (
                "Score as PDF…",
                "The whole song, to print or to send",
                crate::verbs::SCORE_PDF,
            ),
            (
                "A PDF for Each Player…",
                "A file for every track shown, each with its own music only",
                crate::verbs::PARTS_PDF,
            ),
            (
                "Score as MusicXML…",
                "For a notation program",
                "project.export-musicxml",
            ),
        ] {
            let resp = ui.button(label).on_hover_text(tip);
            if resp.clicked() {
                ui.close();
            }
            verb(resp, id);
        }
        ui.separator();
        ui.label("Paper");
        super::print::papers(ui, &mut state.paper);
    })
    .response
    .on_hover_text("Print it, or take it to a notation program");
    if !whole && !detached {
        verb(
            ui.button("Pop Out")
                .on_hover_text("Move this into a window of its own"),
            "view.detach-piano",
        );
    }
    out.extend(said.map(Intent::act));
    out.extend(chosen);
    out
}

/// A note of this length, drawn.
fn length_button(ui: &mut Ui, log: u8, on: bool, name: &str) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(19.0, 22.0), Sense::click());
    crate::a11y::toggle(&resp, name, on);
    let p = ui.painter_at(rect);
    let (fill, ink) = match (on, resp.hovered()) {
        (true, _) => (theme::selected().gamma_multiply(0.35), theme::text()),
        (false, true) => (theme::row_focus(), theme::text()),
        (false, false) => (egui::Color32::TRANSPARENT, theme::text_dim()),
    };
    p.rect_filled(rect, 3.0, fill);
    let mut pen = Pen::new(p, 4.6);
    let (code, w) = match log {
        0 => ('\u{E0A2}', 1.688),
        1 => ('\u{E0A3}', 1.18),
        _ => ('\u{E0A4}', 1.18),
    };
    let w = w * pen.sp;
    let y = match log {
        0 => rect.center().y,
        _ => rect.max.y - 4.5,
    };
    let x = rect.center().x - w * 0.5 - if log > 2 { 1.5 } else { 0.0 };
    pen.sign(code, pos2(x, y), 1.0, ink);
    if log > 0 {
        let stem = x + w - 0.5;
        let tip = y - 13.5;
        pen.line(pos2(stem, y - 0.6), pos2(stem, tip), 1.0, ink);
        if let Some(flag) = log.checked_sub(3) {
            // The flags that hang from an upward stem, one code point apart
            // from the next pair.
            let code = char::from_u32(0xE240 + flag as u32 * 2).unwrap_or('\u{E240}');
            pen.sign(code, pos2(stem - 0.4, tip), 0.82, ink);
        }
    }
    drop(pen);
    resp
}

/// What is written about the selected notes: the verb of what was pressed.
fn dynamics(ui: &mut Ui) -> Option<String> {
    let mut said = None;
    let mut press = |resp: Response, id: String| {
        if resp.clicked() {
            said = Some(id);
        }
    };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for l in Level::ALL {
            let (_, a, b) = l.sign();
            let size = vec2((b - a) * 6.0 + 9.0, 26.0);
            let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
            let on = resp.hovered();
            crate::a11y::button(&resp, l.name());
            let p = ui.painter_at(rect);
            p.rect_filled(rect, 3.0, if on { theme::row_focus() } else { theme::row() });
            let mut pen = Pen::new(p, 6.0);
            let x = rect.center().x - (a + b) * 3.0;
            pen.sign(l.sign().0, pos2(x, rect.center().y + 2.5), 1.0, theme::text());
            drop(pen);
            let midi = (l.velocity() * 127.0).round();
            let resp = resp.on_hover_text(format!("The selected notes are played {}: velocity {midi}", l.name()));
            press(resp, format!("note.level-{}", l.name()));
        }
    });
    for (label, id) in [
        ("Crescendo", "note.crescendo"),
        ("Diminuendo", "note.diminuendo"),
        ("Accent", "note.accent"),
        ("Slur (Play as One Phrase)", "note.phrase"),
    ] {
        press(ui.button(label), id.into());
    }
    said
}

/// One row for each track: whether it is there, its clef and its tablature.
fn staves(
    ui: &mut Ui,
    state: &State,
    doc: &Document,
    whole: bool,
    want: &[Want],
    out: &mut Vec<Intent>,
) {
    let mut set = |track, staff| {
        out.push(Intent::Prefs(PrefsCommand::SetStaff { track, staff }));
    };
    let midi = || doc.tracks.iter().filter(|t| t.kind == TrackKind::Midi);
    for t in midi().filter(|t| whole || want.iter().any(|w| w.track == t.id)) {
        let now = state.staff(t.id);
        ui.horizontal(|ui| {
            if whole {
                let mut on = !now.hidden;
                if ui.checkbox(&mut on, &t.name).changed() {
                    set(t.id, Staff { hidden: !on, ..now });
                }
            } else {
                ui.label(&t.name);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let says = if now.tab.is_some() { "Tablature" } else { "No tablature" };
                ui.menu_button(says, |ui| {
                    if let Some(tab) = tablature(ui, t, now.tab) {
                        set(t.id, Staff { tab, ..now });
                    }
                })
                .response
                .on_hover_text("Strings and frets under the notes, for a guitar, a bass or a banjo");
                ui.menu_button(now.clef.name(), |ui| {
                    for (s, name) in Setting::ALL {
                        if ui.selectable_label(s == now.clef, name).clicked() {
                            set(t.id, Staff { clef: s, ..now });
                            ui.close();
                        }
                    }
                })
                .response
                .on_hover_text("The clef. Automatic follows how high the notes are");
            });
        });
    }
    if whole {
        ui.separator();
        ui.horizontal(|ui| {
            for (label, hidden) in [("Show All", false), ("Show None", true)] {
                if ui.button(label).clicked() {
                    for t in midi() {
                        set(t.id, Staff { hidden, ..state.staff(t.id) });
                    }
                }
            }
        });
    }
}

/// What a track's tablature is for: what it is to be from now on, if that was
/// chosen.
fn tablature(ui: &mut Ui, t: &Track, now: Option<Tab>) -> Option<Option<Tab>> {
    let mut to = None;
    if ui.selectable_label(now.is_none(), "None").clicked() {
        to = Some(None);
    }
    let own = match neck::own(t) {
        Some(_) => "As its instrument is strung",
        None => "Guitar or bass, as its notes are",
    };
    let strings = now.map(|n| n.strings().to_vec());
    if ui.selectable_label(strings.as_ref().is_some_and(|s| s.is_empty()), own).clicked() {
        to = Some(Some(Tab::default()));
    }
    ui.separator();
    let capo = now.map_or(0, |n| n.capo);
    for kind in TUNINGS.chunk_by(|a, b| a.on == b.on) {
        ui.menu_button(kind[0].on, |ui| {
            for tuning in kind {
                let on = strings.as_deref() == Some(tuning.strings);
                if ui.selectable_label(on, tuning.name).clicked() {
                    to = Some(Some(Tab::of(tuning.strings, capo)));
                    ui.close();
                }
            }
        });
    }
    // The instrument says itself where its capo is.
    if let Some(tab) = now.filter(|n| !n.strings().is_empty()) {
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("Capo");
            let mut capo = tab.capo;
            let fret = egui::DragValue::new(&mut capo).range(0..=12).speed(0.05);
            if ui.add(fret).on_hover_text("The fret the capo is on, or 0").changed() {
                to = Some(Some(Tab { capo, ..tab }));
            }
        });
    }
    to
}

fn reading(ui: &mut Ui, state: &mut State) {
    ui.label(RichText::new("The shortest note to write").color(theme::text_dim()));
    for (finest, name) in [(3, "Eighths"), (4, "Sixteenths"), (5, "Thirty-seconds")] {
        ui.radio_value(&mut state.look.finest, finest, name);
    }
    ui.separator();
    ui.checkbox(&mut state.look.swing, "Write swing straight")
        .on_hover_text("and say over the first bar that it is swung");
    ui.checkbox(&mut state.look.dynamics, "Write how loud it is")
        .on_hover_text("Levels, hairpins and accents, read from the velocities. Not for drums");
}
