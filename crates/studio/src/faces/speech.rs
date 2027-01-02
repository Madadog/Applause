//! **The speech synth's window**: pick a machine, pick a voice, type what it is
//! to say.
//!
//! | page | |
//! |---|---|
//! | Words | the phrases and the keys that say them, or the words to be sung, and how they are said |
//! | Voice | the machine's own settings, the throat, how many sing together, the way out |
//!
//! Over both is the sound as it goes by: the three resonances of the mouth and
//! what hisses, which is what a spectrogram of speech comes to, and a head seen
//! from the side with the mouth it takes ([`head`]). A phrase is drawn the moment
//! it is typed, and a line goes through it while it is said; a song is drawn as
//! it is sung.
//!
//! The text is the synth's state in the document, so typing is an edit like any
//! other: what is typed into one field without leaving it is one thing to undo.

mod mouth;
mod picture;

use std::sync::Arc;

use applause_model::document::Command;
use applause_model::plugin::{BuiltinId, Patch, PluginCommand};
use applause_session::speech::bands::{voder, VODER};
use applause_session::speech::bank;
use applause_session::speech::hand::FINGERS;
use applause_session::speech::params::{own, param as p, Dial, Knob};
use applause_session::speech::people::way::{self, many};
use applause_session::speech::presets::{is_picked, Sound, SOUNDS, VOCALISES};
use applause_session::speech::script::{Phrase, Script};
use applause_session::speech::throat::{self, Generator, FILE, FROM_FILE, GENERATORS};
use applause_session::speech::{spread, told, Desk as Works};
use applause_session::{Audition, TakesState};
use egui::{vec2, Color32, RichText, TextEdit, Ui};

use super::desk::{Desk, Unit};
use super::retro::named;
use super::signal::{Heard, Live};
use crate::clicks::Twice as _;
use crate::intent::Intent;
use crate::{a11y, theme};

/// How wide it all is.
pub const WIDTH: f32 = 836.0;
const GAP: f32 = 6.0;
/// How tall the head and the sound are.
const TALL: f32 = 148.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Page {
    #[default]
    Words,
    Voice,
}

const PAGES: [(Page, &str); 2] = [(Page::Words, "Words"), (Page::Voice, "Voice")];

/// What the window remembers while the project is open.
#[derive(Default)]
pub struct State {
    pub page: Page,
    /// The phrase that is drawn: the last that was typed in or said.
    pub shown: usize,
    /// The voice it was last set to, changed or not, and whether it has been
    /// worked out which that is.
    sound: Option<&'static str>,
    looked: bool,
    /// The phrase that was just added, to be typed in.
    new: Option<usize>,
    /// The field that is being typed in, once it has made an edit.
    typing: Option<egui::Id>,
    /// What is typed to find somebody in a file with many.
    search: String,
    drawn: picture::Drawn,
    /// The synth's own desk, which knows what has become of a file.
    pub(super) works: Option<Arc<dyn TakesState>>,
}

/// What is written in it.
fn script_of(b: &Desk<'_, '_>) -> Script {
    let kept = b.instance.state.as_deref().and_then(Script::from_bytes);
    kept.unwrap_or_default()
}

/// What its file is, if it has one.
fn file_of(state: &State) -> Option<bank::Told> {
    let works = state.works.as_ref()?;
    works.any()?.downcast_ref::<Works>()?.file()
}

fn accent() -> Color32 {
    super::accent(BuiltinId::Speech)
}

fn dim(text: &str) -> RichText {
    RichText::new(text).size(10.0).color(theme::text_dim())
}

impl Desk<'_, '_> {
    fn says(&self, script: &Script, params: Vec<(u32, f64)>) -> Command {
        PluginCommand::SetPatch {
            track: self.track,
            slot: self.slot,
            patch: Patch {
                params,
                state: Some(script.to_bytes().into()),
                ..Patch::default()
            },
        }
        .into()
    }

    /// Other words, as one thing to undo.
    fn write(&mut self, script: &Script) {
        let patch = self.says(script, self.instance.params.clone());
        self.out.push(Intent::Command(vec![patch]));
    }

    /// The same from a field that is being typed in.
    fn type_in(&mut self, typing: &mut Option<egui::Id>, field: egui::Id, script: &Script) {
        let patch = vec![self.says(script, self.instance.params.clone())];
        self.out.push(match *typing == Some(field) {
            true => Intent::Amend(patch),
            false => Intent::Command(patch),
        });
        *typing = Some(field);
    }
}

/// The row over the pages: from the right the pages, and whether it speaks or
/// sings; from the left which machine it is and which voice.
pub fn head(b: &mut Desk<'_, '_>, ui: &mut Ui, state: &mut super::State) {
    let state = &mut state.speech;
    ui.spacing_mut().item_spacing.x = 4.0;
    ui.add_space(6.0);
    for (page, name) in PAGES.iter().rev() {
        let on = state.page == *page;
        let id = b.id_of(("page", name));
        if b.press(ui, id, name, &format!("{name} page"), on).clicked() {
            state.page = *page;
        }
    }
    ui.add_space(6.0);
    b.pills(ui, p::MODE, &["Speaks", "Sings"]);
    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
        machine(b, ui, state);
        ui.add_space(6.0);
        voice(b, ui, state);
    });
}

/// Which machine: all there are by their years, and a file.
fn machine(b: &mut Desk<'_, '_>, ui: &mut Ui, state: &State) {
    let now = throat::generator(b.value(p::GENERATOR) as usize);
    let file = file_of(state);
    let chosen = match &file {
        Some(f) if now.number == FROM_FILE => f.name.clone(),
        _ => now.name.to_string(),
    };
    ui.label(dim("Machine"));
    let mut to = None;
    let mut ask = false;
    let list = egui::ComboBox::from_id_salt(b.id_of("machine"))
        .selected_text(RichText::new(&chosen).size(10.5))
        .width(146.0)
        .height(460.0)
        .show_ui(ui, |ui| {
            // People first, who are of no year, and then the machines by theirs.
            for (kind, people) in [("People", true), ("Machines", false)] {
                ui.label(dim(kind));
                for g in GENERATORS.iter().filter(|g| (g.year == 0) == people) {
                    let name = match g.year {
                        0 => g.name.to_string(),
                        year => format!("{year} · {}", g.name),
                    };
                    let row = ui.selectable_label(g.number == now.number, name);
                    if row.on_hover_text(g.about).clicked() {
                        to = Some(g.number);
                    }
                }
            }
            ui.separator();
            if let Some(f) = &file {
                let row = ui.selectable_label(now.number == FROM_FILE, &f.name);
                if row.clicked() {
                    to = Some(FROM_FILE);
                }
            }
            let row = ui.selectable_label(false, "Voice from a file…");
            ask = row.on_hover_text(FILE.about).clicked();
        });
    named(&list.response, "Which machine", &chosen);
    list.response
        .on_hover_text("What makes the sound: the same words by another machine");
    if let Some(number) = to {
        b.set(&[(p::GENERATOR, number as f32)]);
    }
    if ask {
        ask_for_file(b);
    }
}

/// The action resolves against the selected track, so that is selected first,
/// and its prompt is the file browser.
fn ask_for_file(b: &mut Desk<'_, '_>) {
    let mut sel = applause_edit::Selection::new();
    sel.select_track(b.track);
    let sel = applause_edit::action::Edit::Selection(sel);
    b.out.push(Intent::cursor(sel));
    b.out.push(Intent::act("plugin.load-voice"));
}

/// Which voice, and a step either way.
fn voice(b: &mut Desk<'_, '_>, ui: &mut Ui, state: &mut State) {
    let params = b.ins.params;
    let values: Vec<(u32, f32)> = params.iter().map(|i| (i.id, b.value(i.id))).collect();
    let is = |s: &Sound| {
        let sets = s.params();
        let at = |id: u32| values.iter().find(|(i, _)| *i == id).map_or(0.0, |v| v.1);
        sets.iter()
            .all(|&(id, v)| (at(id) - v).abs() <= v.abs() * 1e-5)
    };
    if !std::mem::replace(&mut state.looked, true) {
        state.sound = SOUNDS.iter().find(|s| is(s)).map(|s| s.name);
    }
    let at = SOUNDS.iter().position(|s| Some(s.name) == state.sound);
    let own = super::presets::saved(b.ins.trim.presets, b.instance);
    let text = match at {
        Some(at) if is(&SOUNDS[at]) => SOUNDS[at].name.to_string(),
        _ if own.is_some() => own.unwrap_or_default(),
        Some(at) => format!("{}, changed", SOUNDS[at].name),
        None => "your own".to_string(),
    };
    let mut to = None;
    let step = |by: usize| at.map_or(0, |at| (at + by) % SOUNDS.len());
    ui.label(dim("Voice"));
    let id = b.id_of("last");
    if b.press(ui, id, "<", "Last voice", false).clicked() {
        to = Some(step(SOUNDS.len() - 1));
    }
    let list = egui::ComboBox::from_id_salt(b.id_of("voice"))
        .selected_text(RichText::new(&text).size(10.5))
        .width(138.0)
        .height(520.0)
        .show_ui(ui, |ui| {
            super::chooser::yours(b, ui);
            let all: Vec<_> = SOUNDS.iter().map(|s| (s.kind, s.name)).collect();
            let mut kinds: Vec<_> = all.iter().map(|s| s.0).collect();
            kinds.dedup();
            to = super::families::pick(ui, 17, &kinds, &all, at).or(to);
        });
    named(&list.response, "Which voice", &text);
    let id = b.id_of("next");
    if b.press(ui, id, ">", "Next voice", false).clicked() {
        to = Some(step(1));
    }
    if let Some(s) = to.map(|k| &SOUNDS[k]) {
        state.sound = Some(s.name);
        take(b, s);
    }
}

/// Another voice. The words stay, and how they are played; but one that is there
/// to sing does so at once, and what it would, as long as nobody has written
/// anything.
fn take(b: &mut Desk<'_, '_>, s: &Sound) {
    let mut script = script_of(b);
    let untouched = script.phrases == Script::default().phrases && is_picked(&script.words);
    if s.words.is_empty() || !untouched || by_hand(b) {
        b.set(&s.params());
        return;
    }
    script.words = s.words.into();
    let mut params = b.instance.params.clone();
    for (id, v) in s.params().into_iter().chain([(p::MODE, 1.0)]) {
        match params.iter_mut().find(|(i, _)| *i == id) {
            Some(had) => had.1 = f64::from(v),
            None => params.push((id, f64::from(v))),
        }
    }
    let patch = b.says(&script, params);
    b.out.push(Intent::Command(vec![patch]));
}

/// What stands over both pages, and the page that is turned to.
pub fn show(
    b: &mut Desk<'_, '_>,
    ui: &mut Ui,
    live: &mut Live,
    state: &mut super::State,
    _: &Heard,
) {
    let state = &mut state.speech;
    let script = script_of(b);
    let sings = b.is_on(p::MODE) || by_hand(b);
    // A song goes by until there is nothing left of it in the picture.
    live.settles = if sings { picture::ACROSS } else { 24 };
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = vec2(GAP, GAP);
        ui.set_width(WIDTH - 16.0);
        ui.horizontal_top(|ui| {
            let (head, rest) = (vec2(150.0, TALL), vec2(ui.available_width() - 156.0, TALL));
            let at = ui.allocate_exact_size(head, egui::Sense::hover()).0;
            let now = picture::show(b, ui, rest, &script, live, state, sings);
            mouth::show(ui, at, &now);
        });
        match state.page {
            Page::Words if by_hand(b) => fingers(ui, live),
            Page::Words => words(b, ui, &script, state),
            Page::Voice => inside(b, ui, state),
        }
    });
}

// --- by hand -------------------------------------------------------------------

/// Whether the Voder has its own keys and not the words.
fn by_hand(b: &Desk<'_, '_>) -> bool {
    b.value(p::GENERATOR) == 1.0 && b.is_on(own(1, voder::HAND))
}

/// The ten keys, what each lets through, and what the others are for.
fn fingers(ui: &mut Ui, live: &Live) {
    let told = live.told.last();
    sheet(ui, |ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 8.0);
        ui.horizontal(|ui| {
            for (k, key) in FINGERS.iter().enumerate() {
                let (rect, _) = ui.allocate_exact_size(vec2(74.0, 84.0), egui::Sense::hover());
                let p = ui.painter();
                super::plot::sink(p, rect);
                let level = told.and_then(|t| t.get(told::BANDS + k)).copied();
                let level = (level.unwrap_or(0.0) / 1.8).clamp(0.0, 1.0).sqrt();
                let mut lit = rect.shrink(1.0);
                lit.min.y = lit.max.y - level * lit.height();
                p.rect_filled(lit, 2.0, accent().gamma_multiply(0.4));
                super::plot::rim(p, rect);
                let name = applause_edit::ops::notes::pitch_name(*key);
                let font = |size: f32| egui::FontId::proportional(size);
                let middle = egui::Align2::CENTER_CENTER;
                let at = rect.center();
                p.text(at - vec2(0.0, 8.0), middle, name, font(13.0), theme::text());
                let band = format!("{:.0} to {:.0}", VODER[k], VODER[k + 1]);
                p.text(
                    at + vec2(0.0, 10.0),
                    middle,
                    band,
                    font(9.0),
                    theme::text_dim(),
                );
            }
        });
        ui.label(dim(
            "The white keys from C4 to E5 are the ten fingers, low sounds to high; the harder, the \
             louder. A vowel is two or three of them.",
        ));
        ui.label(dim(
            "G#4 held makes the buzz a hiss. C#4 is p and b, D#4 is t and d, F#4 is k and g. A key \
             under C4 is the pitch; so is the wheel.",
        ));
    });
}

// --- words -------------------------------------------------------------------

fn words(b: &mut Desk<'_, '_>, ui: &mut Ui, script: &Script, state: &mut State) {
    match b.is_on(p::MODE) {
        false => phrases(b, ui, script, state),
        true => lyrics(b, ui, script, state),
    }
    ui.horizontal_top(|ui| match b.is_on(p::MODE) {
        false => speaking(b, ui),
        true => singing(b, ui),
    });
    if b.is_on(p::MODE) {
        ui.horizontal_top(|ui| sung_how(b, ui));
    }
}

/// A picture's background, with something to type in on it.
fn sheet(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .fill(theme::row_alt())
        .stroke(egui::Stroke::new(1.0, theme::grid()))
        .corner_radius(5)
        .inner_margin(egui::Margin::symmetric(8, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
}

const ROWS: usize = 5;
const ROW: f32 = 22.0;

/// The phrases: a key, what it says, and a button that presses it.
fn phrases(b: &mut Desk<'_, '_>, ui: &mut Ui, script: &Script, state: &mut State) {
    let mut to = script.clone();
    let mut gone = None;
    let mut new = false;
    sheet(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 3.0;
        let tall = ROWS as f32 * (ROW + 3.0);
        egui::ScrollArea::vertical()
            .id_salt(b.id_of("phrases"))
            .max_height(tall)
            .min_scrolled_height(tall)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for (k, phrase) in to.phrases.iter_mut().enumerate() {
                    row(b, ui, script, state, k, phrase, &mut gone);
                }
                ui.horizontal(|ui| {
                    let id = b.id_of("add");
                    new = b.press(ui, id, "+ phrase", "Add a phrase", false).clicked();
                    if script.phrases.len() < 2 {
                        ui.add_space(6.0);
                        ui.label(dim(
                            "A key says the phrase at or under it.  [HH AH0 L OW1] says sounds, \
                             *this* is stressed.",
                        ));
                    }
                });
            });
    });
    if let Some(k) = gone {
        to.phrases.remove(k);
    }
    if new {
        let key = to.phrases.iter().map(|p| p.key).max();
        to.phrases.push(Phrase {
            key: key.map_or(60, |k| (k + 1).min(127)),
            text: String::new(),
        });
        state.shown = to.phrases.len() - 1;
        state.new = Some(state.shown);
    }
    if gone.is_some() || new {
        b.write(&to);
        return;
    }
    let Some(k) = (0..to.phrases.len()).find(|k| to.phrases[*k] != script.phrases[*k]) else {
        return;
    };
    let field = b.id_of(("says", k));
    let key = b.id_of(("key", k));
    let which = match to.phrases[k].key == script.phrases[k].key {
        true => field,
        false => key,
    };
    b.type_in(&mut state.typing, which, &to);
}

fn row(
    b: &mut Desk<'_, '_>,
    ui: &mut Ui,
    script: &Script,
    state: &mut State,
    k: usize,
    phrase: &mut Phrase,
    gone: &mut Option<usize>,
) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        let id = b.id_of(("say", k));
        let say = b.press(ui, id, "▶", &format!("Say phrase {}", k + 1), false);
        let mut pressed = say.is_pointer_button_down_on();

        let name = |key: f64| applause_edit::ops::notes::pitch_name(key as u8);
        let drag = egui::DragValue::new(&mut phrase.key)
            .range(0..=127)
            .speed(0.1)
            .custom_formatter(move |v, _| name(v))
            .custom_parser(read_key);
        let key = ui.add_sized([44.0, ROW], drag);
        a11y::slider(&key, format!("Key of phrase {}", k + 1), phrase.key.into());
        let key = key.on_hover_text("The key that says it: drag, or type a name or a number");
        if key.drag_stopped() || key.lost_focus() {
            state.typing = None;
        }

        let field = b.id_of(("says", k));
        let says = TextEdit::singleline(&mut phrase.text)
            .id(field)
            .hint_text("Type what it says")
            .desired_width(ui.available_width() - 30.0)
            .show(ui)
            .response;
        a11y::text(&says, format!("Phrase {}", k + 1), &phrase.text);
        if state.new == Some(k) {
            state.new = None;
            says.request_focus();
            says.scroll_to_me(None);
        }
        if says.gained_focus() || says.changed() {
            state.shown = k;
        }
        if says.lost_focus() {
            state.typing = None;
            pressed |= ui.input(|i| i.key_pressed(egui::Key::Enter));
        }
        let id = b.id_of(("gone", k));
        let name = format!("Take phrase {} away", k + 1);
        if b.press(ui, id, "×", &name, false).clicked() {
            *gone = Some(k);
        }
        if pressed {
            state.shown = k;
            b.out.push(Intent::Audition(Audition {
                track: b.track,
                pitch: script.phrases[k].key,
                velocity: 0.8,
                channel: 0,
            }));
        }
    });
}

/// A key as it is typed: "c4", "f#3", "60".
fn read_key(text: &str) -> Option<f64> {
    let text = text.trim().to_lowercase();
    if let Ok(n) = text.parse::<f64>() {
        return Some(n);
    }
    (0..128u8)
        .find(|k| applause_edit::ops::notes::pitch_name(*k).to_lowercase() == text)
        .map(f64::from)
}

/// The words for notes that have none of their own, and how they are shared out.
fn lyrics(b: &mut Desk<'_, '_>, ui: &mut Ui, script: &Script, state: &mut State) {
    let mut to = script.clone();
    let mut picked = None;
    sheet(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.label(dim(
            "What is written on a note is what it sings; these are for notes with nothing on them. \
             On a note, - holds the one before it, and la /soft sings la softly.",
        ));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            for (name, words) in VOCALISES {
                let on = to.words.trim() == words;
                let id = b.id_of(("vocalise", name));
                let said = format!("Sing {name}");
                if b.press(ui, id, name, &said, on).clicked() {
                    picked = Some(words);
                }
            }
        });
        let field = b.id_of("words");
        egui::ScrollArea::vertical()
            .id_salt(b.id_of("sung"))
            .max_height(58.0)
            .show(ui, |ui| {
                let words = TextEdit::multiline(&mut to.words)
                    .id(field)
                    .hint_text("La la la")
                    .desired_rows(3)
                    .desired_width(ui.available_width() - 8.0)
                    .show(ui)
                    .response;
                a11y::text(&words, "Words to sing".into(), &to.words);
                if words.lost_focus() {
                    state.typing = None;
                }
            });
        let all = spread(&to.words).join("  ");
        let line = RichText::new(all).size(10.5).color(theme::text_dim());
        ui.add(egui::Label::new(line).truncate());
    });
    if let Some(words) = picked {
        state.typing = None;
        to.words = words.into();
        if to.words != script.words {
            b.write(&to);
        }
    } else if to.words != script.words {
        b.type_in(&mut state.typing, b.id_of("words"), &to);
    }
}

fn speaking(b: &mut Desk<'_, '_>, ui: &mut Ui) {
    b.section(ui, "How it is said", |b, ui| {
        b.knob(ui, p::SPEED, "Speed", Unit::Share);
        b.knob(ui, p::EXPRESSION, "Expression", Unit::Share);
        ui.vertical(|ui| {
            b.choice(ui, p::PITCH_FROM, "Pitch from", 92.0);
            b.choice(ui, p::KEY_UP, "When the key is up", 92.0);
        });
        b.dim = b.is_on(p::PITCH_FROM);
        b.knob(ui, p::PITCH, "Pitch", Unit::Hz);
        b.dim = false;
        ui.vertical(|ui| b.choice(ui, p::FIT, "It lasts", 150.0));
        b.dim = b.value(p::FIT) != 2.0;
        b.knob(ui, p::BEATS, "Beats", Unit::Plain);
        b.dim = false;
    });
    b.section(ui, "Voice", |b, ui| {
        b.knob(ui, p::SIZE, "Size", Unit::Share);
        b.knob(ui, p::BREATH, "Breath", Unit::Share);
        b.knob(ui, p::VOLUME, "Volume", Unit::Db);
        b.knob(ui, p::VELOCITY, "Velocity", Unit::Share);
    });
}

fn singing(b: &mut Desk<'_, '_>, ui: &mut Ui) {
    b.section(ui, "From note to note", |b, ui| {
        ui.vertical(|ui| {
            b.choice(ui, p::LEGATO, "Legato", 112.0);
            b.choice(ui, p::EARLY, "Consonants", 112.0);
        });
        ui.vertical(|ui| {
            b.choice(ui, p::GLIDE_BY, "A glide takes", 116.0);
            b.choice(ui, p::GLIDE_AT, "A held vowel moves", 116.0);
        });
        b.knob(ui, p::GLIDE, "Glide", Unit::Length);
        b.knob(ui, p::CONSONANTS, "Consonants", Unit::Share);
        b.knob(ui, p::SCOOP, "Scoop", Unit::Tune);
        b.knob(ui, p::FALL, "Fall", Unit::Tune);
    });
    b.section(ui, "Vibrato", |b, ui| {
        b.knob(ui, p::VIBRATO, "Vibrato", Unit::Share);
        b.knob(ui, p::VIBRATO_RATE, "Rate", Unit::Hz);
        b.knob(ui, p::VIBRATO_WAIT, "After", Unit::Length);
        b.knob(ui, p::VIBRATO_FADE, "Grows", Unit::Seconds);
    });
}

fn sung_how(b: &mut Desk<'_, '_>, ui: &mut Ui) {
    b.section(ui, "Loudness", |b, ui| {
        b.knob(ui, p::VOLUME, "Volume", Unit::Db);
        b.knob(ui, p::VELOCITY, "Velocity", Unit::Share);
        b.knob(ui, p::EFFORT, "Effort", Unit::Share);
        b.knob(ui, p::ATTACK, "Attack", Unit::Seconds);
        b.knob(ui, p::SWELL, "Swell", Unit::Share);
        b.knob(ui, p::RELEASE, "Release", Unit::Seconds);
    });
    b.section(ui, "Wheel and modulation", |b, ui| {
        ui.vertical(|ui| b.choice(ui, p::MOD_TO, "Modulation is", 112.0));
    });
}

// --- the voice ----------------------------------------------------------------

fn inside(b: &mut Desk<'_, '_>, ui: &mut Ui, state: &mut State) {
    let g = throat::generator(b.value(p::GENERATOR) as usize);
    let title = match g.number {
        _ if g.year == 0 => g.name.to_string(),
        _ => format!("{}, {}", g.name, g.year),
    };
    b.section(ui, &title, |b, ui| {
        ui.vertical(|ui| {
            ui.set_width(ui.available_width());
            match g.number {
                FROM_FILE => from_file(b, ui, state),
                _ => {
                    ui.label(dim(g.about));
                    settings(b, ui, g);
                }
            }
        });
    });
    ui.horizontal_top(|ui| {
        b.section(ui, "Throat", |b, ui| {
            b.knob(ui, p::SIZE, "Size", Unit::Share);
            b.knob(ui, p::PITCH, "Pitch", Unit::Hz);
            b.knob(ui, p::BREATH, "Breath", Unit::Share);
            b.knob(ui, p::WHISPER, "Whisper", Unit::Share);
            b.knob(ui, p::ROUGH, "Roughness", Unit::Share);
            b.knob(ui, p::PRESS, "Pressed", Unit::Share);
            b.knob(ui, p::OPEN, "Mouth open", Unit::Semis);
            b.knob(ui, p::DRIFT, "Unsteady", Unit::Share);
        });
        b.section(ui, "Together", |b, ui| {
            // Of people, how many there are is their own to say.
            let people = way::is_people(g.number);
            let its: Vec<f32> = (0..g.knobs.len())
                .map(|k| b.value(own(g.number, k)))
                .collect();
            b.dim = people;
            b.knob(ui, p::SINGERS, "Singers", Unit::Plain);
            b.dim = match people {
                true => many(g.number, &its) < 2,
                false => b.value(p::SINGERS) < 2.0,
            };
            b.knob(ui, p::SCATTER, "Unlike", Unit::Share);
            b.knob(ui, p::WIDTH, "Width", Unit::Share);
            b.dim = false;
        });
    });
    ui.horizontal_top(|ui| {
        b.section(ui, "Way out", |b, ui| {
            ui.vertical(|ui| b.choice(ui, p::STEPS, "Converter", 84.0));
            b.knob(ui, p::LOW_CUT, "Low cut", Unit::Hz);
            b.knob(ui, p::HIGH_CUT, "High cut", Unit::Hz);
            b.knob(ui, p::VOLUME, "Volume", Unit::Db);
        });
        b.section(ui, "Keys", |b, ui| {
            b.knob(ui, p::TRANSPOSE, "Semitones", Unit::Semis);
            b.knob(ui, p::TUNE, "Cents", Unit::Cents);
            b.knob(ui, p::VOICES, "At once", Unit::Plain);
        });
    });
}

/// How one of a machine's own numbers is written.
fn unit(k: &Knob) -> Unit {
    let seconds = ["Fingers", "Follow", "Foot", "Tongue", "Retune"].contains(&k.name);
    let hertz = ["Samples a second", "Its tone", "Brush"].contains(&k.name);
    match k.dial {
        _ if hertz => Unit::Hz,
        _ if seconds => Unit::Seconds,
        Dial::Line if (k.min, k.max) == (0.0, 1.0) => Unit::Percent,
        Dial::Line if k.min < 0.0 => Unit::Tune,
        _ => Unit::Plain,
    }
}

fn settings(b: &mut Desk<'_, '_>, ui: &mut Ui, g: &Generator) {
    /// How wide a list is.
    const LIST: f32 = 112.0;
    let gap = ui.spacing().item_spacing.x;
    let wide = |k: &Knob| match k.dial {
        Dial::Pick(_) => LIST + gap,
        _ => super::controls::KNOB.x + gap,
    };
    // As many to a row as there is room for, and about as many in each.
    let all: f32 = g.knobs.iter().map(wide).sum();
    let rows = (all / ui.available_width()).ceil().max(1.0);
    let most = match rows > 1.0 {
        true => (all / rows + 0.5 * LIST).min(ui.available_width()),
        false => f32::INFINITY,
    };
    let mut k = 0;
    while k < g.knobs.len() {
        let mut room = most;
        let from = k;
        while k < g.knobs.len() && (k == from || wide(&g.knobs[k]) <= room) {
            room -= wide(&g.knobs[k]);
            k += 1;
        }
        ui.horizontal_top(|ui| {
            for (k, knob) in g.knobs.iter().enumerate().take(k).skip(from) {
                let id = own(g.number, k);
                match knob.dial {
                    Dial::Pick(_) => {
                        ui.vertical(|ui| b.choice(ui, id, knob.name, LIST));
                    }
                    _ => {
                        b.knob(ui, id, short(knob.name), unit(knob));
                    }
                }
            }
        });
    }
}

/// What there is room for over a knob.
fn short(name: &'static str) -> &'static str {
    match name {
        "Samples a second" => "Samples",
        "Frames a second" => "Frames",
        "Times each is used" => "Repeats",
        "Depths of a key" => "Key depths",
        "Lost in the folds" => "Folds",
        "Length of a step" => "Step",
        "Cut up by the voice" => "Chopped",
        "Singer's ring" => "Ring",
        "Creak at the ends" => "Creak",
        "Soft consonants" => "Softened",
        "Opens for high notes" => "Opens",
        "Throat goes along" => "Goes along",
        "Harmony's level" => "Its level",
        "Singers a note" => "Singers",
        "Times each is sung" => "Doubles",
        "Octave under" => "Under",
        "Man to woman" => "Folds",
        name => name,
    }
}

/// A voice from a file: what it is, who is in it, and its own settings.
fn from_file(b: &mut Desk<'_, '_>, ui: &mut Ui, state: &mut State) {
    let file = file_of(state);
    ui.horizontal(|ui| {
        let id = b.id_of("another");
        if b.press(ui, id, "Choose a file…", "Choose a voice file", false)
            .clicked()
        {
            ask_for_file(b);
        }
        ui.add_space(6.0);
        match &file {
            None => ui.label(dim("No file yet: the formant voice stands in for it.")),
            Some(f) => match &f.wrong {
                Some(why) => {
                    let why = RichText::new(why).size(10.5).color(theme::meter_clip());
                    ui.label(why)
                }
                None if f.waiting > 0 => {
                    crate::pace::next(ui.ctx(), 0.0);
                    ui.label(dim(&format!("{}: working out {} more", f.name, f.waiting)))
                }
                None => ui.label(dim(&f.name)),
            },
        }
    });
    let Some(file) = file else { return };
    ui.horizontal_top(|ui| {
        let people = file.speakers.len() > 1;
        if people {
            who(b, ui, state, &file);
        }
        for (k, s) in file.settings.iter().enumerate().skip(usize::from(people)) {
            its(b, ui, k, s);
        }
    });
}

/// One setting a file has of its own, on a parameter that goes from 0 to 1, or
/// under that for as it usually is.
fn its(b: &mut Desk<'_, '_>, ui: &mut Ui, k: usize, s: &applause_session::speech::Setting) {
    let id = own(FROM_FILE, k);
    let now = bank::turned(s, b.value(id));
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        ui.label(dim(s.name));
        if !s.names.is_empty() {
            let at = (now - s.least).round().max(0.0) as usize;
            let chosen = s.names.get(at).copied().unwrap_or("");
            let list = egui::ComboBox::from_id_salt(b.id_of(("its", k)))
                .selected_text(RichText::new(chosen).size(10.5))
                .width(112.0)
                .show_ui(ui, |ui| {
                    let mut to = None;
                    for (n, name) in s.names.iter().enumerate() {
                        if ui.selectable_label(n == at, *name).clicked() {
                            to = Some(s.least + n as f32);
                        }
                    }
                    to
                });
            named(&list.response, s.name, chosen);
            if let Some(v) = list.inner.flatten() {
                b.set(&[(id, bank::turn_to(s, v))]);
            }
            return;
        }
        // As the slider rounds it anyway: that is nobody turning it.
        let now = (now * 100.0).round() / 100.0;
        let mut v = now;
        let slider = egui::Slider::new(&mut v, s.least..=s.most).max_decimals(2);
        let resp = ui.add(slider);
        b.drag(ui, &resp, b.id(id), &[(id, bank::turn_to(s, v))]);
        if (v - now).abs() > 1e-4 && !resp.dragged() {
            b.nudge(ui, b.id(id), &[(id, bank::turn_to(s, v))]);
        }
        if resp.twice() {
            b.reset(ui, id);
        }
    });
}

/// Who speaks, out of a file with as many as nine hundred in it.
fn who(b: &mut Desk<'_, '_>, ui: &mut Ui, state: &mut State, file: &bank::Told) {
    let id = own(FROM_FILE, 0);
    let many = file.speakers.len();
    let last = (many - 1) as f32;
    let now = match file.settings.first() {
        Some(s) => bank::turned(s, b.value(id)),
        None => b.value(id).max(0.0) * last,
    };
    let at = (now.round().max(0.0) as usize).min(many - 1);
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        ui.label(dim(&format!("One of {many}")));
        let list = egui::ComboBox::from_id_salt(b.id_of("who"))
            .selected_text(RichText::new(&file.speakers[at]).size(10.5))
            .width(150.0)
            .height(320.0)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show_ui(ui, |ui| {
                ui.add(
                    TextEdit::singleline(&mut state.search)
                        .hint_text("Find")
                        .desired_width(150.0),
                );
                let find = state.search.trim().to_lowercase();
                let found: Vec<usize> = (0..many)
                    .filter(|k| file.speakers[*k].to_lowercase().contains(&find))
                    .collect();
                let mut to = None;
                // Only the rows that can be seen.
                egui::ScrollArea::vertical().max_height(280.0).show_rows(
                    ui,
                    18.0,
                    found.len(),
                    |ui, rows| {
                        for &k in &found[rows] {
                            if ui.selectable_label(k == at, &file.speakers[k]).clicked() {
                                to = Some(k);
                                ui.close();
                            }
                        }
                    },
                );
                to
            });
        named(&list.response, "Who speaks", &file.speakers[at]);
        if let Some(k) = list.inner.flatten() {
            let v = match file.settings.first() {
                Some(s) => bank::turn_to(s, k as f32),
                None => k as f32 / last.max(1.0),
            };
            b.set(&[(id, v)]);
        }
    });
}

/// Where the voice is, out of what the synth last said: which phrase, and how
/// far through which sound of it.
fn saying(told: &[f32], script: &Script) -> Option<(usize, f32)> {
    if told.first().is_none_or(|n| *n < 1.0) || told[told::SOUND] < 0.0 {
        return None;
    }
    let key = told[told::KEY] as u8;
    let mut keys: Vec<(u8, usize)> = (script.phrases.iter().enumerate())
        .filter(|(_, p)| !p.text.trim().is_empty())
        .map(|(k, p)| (p.key, k))
        .collect();
    keys.sort_by_key(|k| k.0);
    let at = keys.partition_point(|k| k.0 <= key);
    let (_, k) = keys.get(at.saturating_sub(1))?;
    Some((*k, told[told::PLACE]))
}
