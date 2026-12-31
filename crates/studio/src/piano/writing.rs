//! **Writing on a note, on the note**: a word for a voice to sing, or a way of
//! playing for a string.
//!
//! A double-click with the cursor opens a field over the note. Enter keeps what
//! is in it, and so does clicking away; Tab keeps it and goes on to the next
//! note, which is how a line of words is written without the mouse. Escape
//! leaves the note as it was.
//!
//! Beside the keyboard there is a button for the other way in: the line of words
//! for an instrument that sings, and a list of ways of playing, or singing, for
//! one that has them.
//!
//! What is being written is kept with egui's own memory rather than with the
//! roll's, under the track: it is gone when the roll is, and no project is
//! without it.

use std::collections::BTreeMap;

use applause_edit::ops::marks;
use applause_edit::Value;
use applause_model::plugin::{BuiltinId, PluginRef};
use applause_session::{singing, strings, winds};

use super::*;

/// The field, while it is open.
#[derive(Clone)]
struct Field {
    clip: ClipId,
    note: NoteId,
    text: String,
    /// It has not been drawn yet, so its text still wants selecting.
    fresh: bool,
}

/// The least room there is to write in, in points.
const FIELD_W: f32 = 84.0;
const FIELD_H: f32 = 18.0;

/// The marks to draw over the notes, once they are all there: which row, and
/// where on it.
#[derive(Default)]
pub(super) struct Marks<'a>(Vec<(u8, Rect, &'a str)>);

impl<'a> Marks<'a> {
    pub fn push(&mut self, pitch: u8, at: Rect, mark: &'a str) {
        self.0.push((pitch, at, marks::glance(mark)));
    }

    /// Each on its note if it fits, and over it if not; but none over another,
    /// so that zoomed far out some are left out and the rest can be read.
    pub fn paint(mut self, p: &egui::Painter) {
        self.0.sort_by(|a, b| a.1.min.x.total_cmp(&b.1.min.x));
        let mut taken: BTreeMap<u8, f32> = BTreeMap::new();
        for (pitch, r, text) in self.0 {
            let size = (r.height() - 3.0).clamp(9.0, 11.0);
            let font = FontId::proportional(size);
            let words = p.layout_no_wrap(text.to_string(), font, theme::note_ink());
            let free = taken.entry(pitch).or_insert(f32::MIN);
            let fits = words.size().x + 6.0 <= r.width() && r.height() >= NOTE_LABEL_H;
            if fits {
                let at = pos2(r.min.x + 3.0, r.center().y - words.size().y / 2.0);
                p.galley(at, words, theme::note_ink());
            } else if r.min.x >= *free {
                let at = pos2(r.min.x, r.min.y - words.size().y - 1.0);
                let plate = Rect::from_min_size(at, words.size()).expand2(vec2(2.0, 0.0));
                p.rect_filled(plate, 2.0, theme::void().gamma_multiply(0.75));
                *free = plate.max.x + 2.0;
                p.galley_with_override_text_color(at, words, theme::text());
            }
        }
    }
}

/// What the instrument of a track reads on its notes.
enum Reads {
    Nothing,
    /// Words, to be sung or said.
    Words,
    /// Ways of playing: the word for each, and what it means.
    Ways(Vec<(&'static str, &'static str)>),
}

/// How many ways of playing go in a column of the list.
const COLUMN: usize = 14;

impl<'a> Roll<'a> {
    fn reads(&self) -> Reads {
        let track = self.doc.track(self.target.track);
        let Some(i) = track.and_then(|t| t.instrument.as_ref()) else {
            return Reads::Nothing;
        };
        match i.plugin {
            PluginRef::Builtin(BuiltinId::Speech) => Reads::Words,
            PluginRef::Builtin(BuiltinId::Strings) => {
                let all = strings::ways_for(&i.params);
                Reads::Ways(all.map(|w| (w.word, w.says)).collect())
            }
            PluginRef::Builtin(BuiltinId::Winds) => {
                let all = winds::ways_for(&i.params);
                Reads::Ways(all.map(|w| (w.word, w.says)).collect())
            }
            _ => Reads::Nothing,
        }
    }

    /// The button in the gutter that writes on the selected notes, for an
    /// instrument that will read it.
    pub(super) fn writes(&mut self, ui: &mut Ui, width: f32) -> Vec<Intent> {
        let mut out = Vec::new();
        let reads = self.reads();
        if matches!(reads, Reads::Nothing) {
            return out;
        }
        if matches!(reads, Reads::Words) {
            self.sounds_switch(ui);
        }
        let some = self.sel.note_count() > 0;
        ui.add_space(6.0);
        ui.add_enabled_ui(some, |ui| {
            let size = vec2(width, 18.0);
            match reads {
                Reads::Nothing => {}
                Reads::Words => {
                    let button = egui::Button::new("Words…").min_size(size);
                    let resp = (ui.add(button))
                        .on_hover_text("Put a line of words to the notes, a syllable to each")
                        .on_disabled_hover_text("Select the note the words begin on");
                    if resp.clicked() {
                        out.push(Intent::act("note.lyrics"));
                    }
                    let ways: Vec<_> = singing::WAYS.iter().map(|w| (w.word, w.says)).collect();
                    out.extend(self.list(ui, size, "Ways of singing", &ways));
                }
                Reads::Ways(ways) => {
                    out.extend(self.list(ui, size, "Ways of playing", &ways));
                }
            }
        });
        out
    }

    /// The button that opens the list of ways.
    fn list(
        &self,
        ui: &mut Ui,
        size: egui::Vec2,
        name: &str,
        ways: &[(&'static str, &'static str)],
    ) -> Option<Intent> {
        let stay = egui::containers::menu::MenuConfig::default()
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        let button = egui::Button::new(name).min_size(size);
        let mut chosen = None;
        let (resp, _) = egui::containers::menu::MenuButton::from_button(button)
            .config(stay)
            .ui(ui, |ui| chosen = self.ways(ui, ways));
        resp.on_hover_text("Have the selected notes done some other way")
            .on_disabled_hover_text("Select the notes to be done some other way");
        chosen
    }

    /// The ways of playing there are, with a tick at each that all the selected
    /// notes have.
    fn ways(&self, ui: &mut Ui, ways: &[(&'static str, &'static str)]) -> Option<Intent> {
        let groups = ops::notes::of(self.doc, self.sel);
        let mut chosen = None;
        ui.horizontal_top(|ui| {
            for column in ways.chunks(COLUMN) {
                ui.vertical(|ui| {
                    for (word, says) in column {
                        let mut on = marks::all_have(&groups, word);
                        let resp = ui.checkbox(&mut on, *word);
                        if resp.on_hover_text(*says).changed() {
                            let word = Value::Text((*word).into());
                            chosen = Some(Intent::act_with("note.way", word));
                        }
                    }
                });
            }
        });
        ui.separator();
        let any = groups.iter().flat_map(|g| &g.notes);
        let written = any.into_iter().any(|n| !n.expression.mark.is_empty());
        if ui
            .add_enabled(written, egui::Button::new("Rub them all out"))
            .clicked()
        {
            chosen = Some(Intent::act("note.unwrite"));
        }
        chosen
    }

    fn field_key(&self) -> egui::Id {
        egui::Id::new(("roll-writing", self.key()))
    }

    /// Open the field on a note.
    pub(super) fn begin_writing(&self, ui: &Ui, part: &Part, n: &Note) {
        let field = Field {
            clip: part.clip,
            note: n.id,
            text: n.expression.mark.clone(),
            fresh: true,
        };
        ui.data_mut(|d| d.insert_temp(self.field_key(), field));
        ui.ctx().request_repaint();
    }

    /// The field, if it is open: draw it, and do what it decided.
    pub(super) fn writing(&mut self, ui: &mut Ui, canvas: Rect, parts: &[Part<'a>]) -> Vec<Intent> {
        let key = self.field_key();
        let Some(mut field) = ui.data(|d| d.get_temp::<Field>(key)) else {
            return Vec::new();
        };
        let close = |ui: &Ui| ui.data_mut(|d| d.remove::<Field>(key));
        let found = each(parts).find(|(p, n)| p.clip == field.clip && n.id == field.note);
        let Some((part, n)) = found else {
            close(ui);
            return Vec::new();
        };
        let at = self.note_rect(canvas, part.start + n.start, n.len, n.pitch);
        let size = vec2(at.width().clamp(FIELD_W, 200.0), FIELD_H);
        // Where it can be seen, even if the note is half off the edge.
        let x = at.min.x.min(canvas.max.x - size.x).max(canvas.min.x);
        let y = (at.center().y - size.y / 2.0)
            .min(canvas.max.y - size.y)
            .max(canvas.min.y);
        let rect = Rect::from_min_size(pos2(x, y), size);
        let was = field.text.clone();
        let edit = egui::TextEdit::singleline(&mut field.text)
            .id(key)
            .char_limit(applause_model::note::MARK_MAX)
            .margin(egui::Margin::symmetric(3, 1))
            .font(egui::TextStyle::Small)
            // Tab goes on to the next note, and not to the next widget.
            .lock_focus(true)
            .desired_width(size.x);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        let out = edit.show(&mut child);
        let resp = out.response;
        let name = format!("Written on {}", ops::notes::pitch_name(n.pitch));
        resp.widget_info(|| egui::WidgetInfo::text_edit(true, &was, &field.text, &name));
        if std::mem::take(&mut field.fresh) {
            resp.request_focus();
            let ends = [0, field.text.chars().count()].map(egui::text::CCursor::new);
            let mut state = out.state;
            let all = egui::text::CCursorRange::two(ends[0], ends[1]);
            state.cursor.set_char_range(Some(all));
            state.store(ui.ctx(), key);
            ui.data_mut(|d| d.insert_temp(key, field));
            return Vec::new();
        }

        let (enter, escape, tab, back) = ui.input(|i| {
            let tab = i.key_pressed(egui::Key::Tab);
            (
                i.key_pressed(egui::Key::Enter),
                i.key_pressed(egui::Key::Escape),
                tab && !i.modifiers.shift,
                tab && i.modifiers.shift,
            )
        });
        if escape {
            close(ui);
            return Vec::new();
        }
        if !(enter || tab || back || resp.lost_focus()) {
            ui.data_mut(|d| d.insert_temp(key, field));
            return Vec::new();
        }
        let group = ops::notes::Group {
            track: part.track,
            clip: part.clip,
            start: part.start,
            notes: vec![n.clone()],
        };
        let mut out = Vec::new();
        let cmds = marks::write(&[group], &field.text);
        if !cmds.is_empty() {
            out.push(Intent::Command(cmds));
        }
        close(ui);
        if tab || back {
            out.extend(self.write_next(ui, canvas, parts, (part, n), back));
        }
        out
    }

    /// Open the field on the note after this one, or before it, and select it.
    fn write_next(
        &mut self,
        ui: &Ui,
        canvas: Rect,
        parts: &[Part<'a>],
        (part, n): (&Part<'a>, &Note),
        back: bool,
    ) -> Option<Intent> {
        // The notes of a chord are one after another, from the top.
        let place = |p: &Part, n: &Note| (p.start + n.start, std::cmp::Reverse(n.pitch), n.id);
        let here = place(part, n);
        let all = each(parts);
        let next = match back {
            false => all
                .filter(|(p, n)| place(p, n) > here)
                .min_by_key(|(p, n)| place(p, n)),
            true => all
                .filter(|(p, n)| place(p, n) < here)
                .max_by_key(|(p, n)| place(p, n)),
        };
        let (part, n) = next?;
        self.begin_writing(ui, part, n);
        self.view.reveal(part.start + n.start, canvas.width());
        self.state.pitch.reveal(n.pitch, canvas.height());
        let mut sel = self.sel.clone();
        sel.select_note(part.clip, n.id);
        Some(Intent::cursor(Edit::Selection(sel)))
    }
}
