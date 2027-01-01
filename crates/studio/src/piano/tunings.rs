//! **The strip's Tuning menu**: what the song's keys sound, notes at ratios to
//! those selected, and how far a note is off its key.

use egui::Ui;

use applause_edit::action::Value;
use applause_edit::actions::tuning::reference_typed;
use applause_edit::ops::notes::pitch_name;
use applause_model::harmony::Use;
use applause_model::track::TrackCommand;
use applause_model::tuning::{library, Tuning};

use super::Roll;
use crate::intent::Intent;
use crate::offer;
use crate::theme;

/// Equal steps to the octave that are used for something, and what.
const EQUAL: [(u32, &str); 9] = [
    (17, "wide major thirds and sharp leading notes"),
    (19, "the nearest to twelve: purer thirds, and sharps that are not flats"),
    (22, "sevenths of the harmonic series, and two sizes of whole tone"),
    (24, "quarter tones"),
    (31, "all but exact thirds and harmonic sevenths: meantone in every key"),
    (34, "thirds and fifths both within four cents"),
    (41, "fifths all but exact, and good sevenths and elevenths"),
    (53, "fifths and thirds both all but exact"),
    (72, "twelfths of a tone: every ratio to the eleventh harmonic"),
];

/// What is added to a note by name, and what that is.
const ADDED: [(&str, &str); 14] = [
    ("2/1", "octave"),
    ("3/2", "fifth"),
    ("4/3", "fourth"),
    ("5/4", "major third"),
    ("6/5", "minor third"),
    ("5/3", "major sixth"),
    ("8/5", "minor sixth"),
    ("7/4", "harmonic seventh"),
    ("7/6", "septimal minor third"),
    ("11/8", "eleventh harmonic"),
    ("4:5:6", "major chord"),
    ("10:12:15", "minor chord"),
    ("4:5:6:7", "harmonic seventh chord"),
    ("6:7:9", "septimal minor chord"),
];

/// A name on the strip is no longer than this.
const LONG: usize = 18;

impl Roll<'_> {
    /// What the button says: what the song is tuned to, if that is not the
    /// ordinary twelve.
    pub(super) fn tuned_said(&self) -> String {
        let Some(t) = &self.doc.tuning else {
            return "Tuning".into();
        };
        let name = t.scale.name.replace(" equal steps to the octave", " equal");
        match name.chars().count() > LONG {
            true => format!("{}…", name.chars().take(LONG - 1).collect::<String>().trim_end()),
            false => name,
        }
    }

    pub(super) fn tunings(&self, ui: &mut Ui, inline: bool, out: &mut Vec<Intent>) {
        let said = self.tuned_said();
        let text = match (inline, self.doc.tuning.is_some()) {
            (true, false) => egui::RichText::new(format!("{said} ▾")),
            (true, true) => egui::RichText::new(format!("{said} ▾")).color(theme::selected()),
            (false, false) => egui::RichText::new("Tuning"),
            (false, true) => egui::RichText::new(format!("Tuning: {said}")).color(theme::selected()),
        };
        let menu = ui.menu_button(text, |ui| {
            ui.style_mut().override_text_style = None;
            self.tuning_menu(ui, out);
        });
        crate::a11y::button(&menu.response, "Tuning");
        menu.response.on_hover_text(
            "What the keys sound: twelve equal steps, another number of them, an old or a just \
             tuning, or a Scala file. And notes at exact ratios to those selected",
        );
    }

    fn tuning_menu(&self, ui: &mut Ui, out: &mut Vec<Intent>) {
        let tuning = self.doc.tuning.as_ref();
        let named = |name: &str| tuning.is_some_and(|t| t.scale.name == name);
        let choose = |id: &str| Intent::act_with("tuning.set", Value::Text(id.into()));
        if ui.selectable_label(tuning.is_none(), "12 equal steps, as usual").clicked() {
            out.push(choose("none"));
            ui.close();
        }
        ui.menu_button("Equal Steps", |ui| {
            for (n, about) in EQUAL {
                let on = named(&format!("{n} equal steps to the octave"));
                let row = ui.selectable_label(on, format!("{n} to the octave"));
                if row.on_hover_text(about).clicked() {
                    out.push(choose(&n.to_string()));
                    ui.close();
                }
            }
            ui.separator();
            if offer::row(ui, "Another Number…", "tuning.set") {
                out.push(Intent::act("tuning.set"));
            }
        });
        ui.menu_button("Just, Old and Strange", |ui| {
            for p in library() {
                let row = ui.selectable_label(named(p.name), p.name);
                if row.on_hover_text(p.about).clicked() {
                    out.push(choose(p.id));
                    ui.close();
                }
            }
        });
        for (label, verb) in [
            ("Load Scala File…", "tuning.load"),
            ("Type a Scale…", "tuning.set-steps"),
        ] {
            if offer::row(ui, label, verb) {
                out.push(Intent::act(verb));
            }
        }
        if let Some(t) = tuning {
            ui.separator();
            self.keys_menu(ui, t, out);
        }
        ui.separator();
        let held = self.sel.note_count() > 0;
        ui.add_enabled_ui(held, |ui| {
            let menu = ui.menu_button("Add Notes at a Ratio", |ui| {
                for (i, (ratio, name)) in ADDED.iter().enumerate() {
                    if i == 10 {
                        ui.separator();
                    }
                    if ui.button(format!("{ratio}   {name}")).clicked() {
                        out.push(Intent::act_with("note.add-ratios", Value::Text((*ratio).into())));
                        ui.close();
                    }
                }
                ui.separator();
                if offer::row(ui, "Another…", "note.add-ratios") {
                    out.push(Intent::act("note.add-ratios"));
                }
            });
            menu.response
                .on_hover_text("To each selected note, as long and as hard as it is")
                .on_disabled_hover_text("Select the notes to add others to");
        });
        for (label, verb) in [
            ("Make Chords Exact", "note.tune-to-ratios"),
            ("Notes off Their Keys…", "note.detune"),
            ("Notes Back on Their Keys", "note.clear-detune"),
        ] {
            if offer::row_on(ui, label, verb) {
                out.push(Intent::act(verb));
            }
        }
    }

    /// What is asked of a tuning besides its scale.
    fn keys_menu(&self, ui: &mut Ui, t: &Tuning, out: &mut Vec<Intent>) {
        let rows = [
            (format!("1/1 on {}…", pitch_name(t.keys.root)), "tuning.set-root"),
            (format!("{} Hz…", reference_typed(&t.keys)), "tuning.set-reference"),
            ("Save Scala Scale…".into(), "tuning.save-scale"),
            ("Save Keyboard Mapping…".into(), "tuning.save-keys"),
        ];
        for (label, verb) in rows {
            if offer::row(ui, &label, verb) {
                out.push(Intent::act(verb));
            }
        }
        let Some(track) = self.doc.track(self.target.track) else {
            return;
        };
        ui.menu_button("This Track", |ui| {
            out.extend(uses(ui, track));
        });
    }
}

/// Whether a track is played in the song's tuning, as rows of a menu.
pub fn uses(ui: &mut Ui, track: &applause_model::track::Track) -> Option<Intent> {
    let auto = match (track.tuned, track.is_tuned()) {
        (Use::Auto, true) => "Auto: in the song's tuning",
        (Use::Auto, false) => "Auto: as it is, being drums",
        _ => "Auto",
    };
    let mut out = None;
    for (usage, label) in [
        (Use::Auto, auto),
        (Use::Always, "Always in the Song's Tuning"),
        (Use::Never, "Never"),
    ] {
        if ui.selectable_label(track.tuned == usage, label).clicked() {
            let set = TrackCommand::SetTuned { id: track.id, usage };
            out = Some(Intent::Command(vec![set.into()]));
            ui.close();
        }
    }
    out
}
