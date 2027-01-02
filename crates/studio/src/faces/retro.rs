//! **The chip synth's window**: pick a chip, pick a sound, turn four knobs.
//! Everything else is a page further on.
//!
//! | page | |
//! |---|---|
//! | Sound | what one note looks like, the four knobs most worth turning, and the oscillators, noise, envelope and filter |
//! | Waves | the waves and the LFOs, drawn with the mouse ([`easel`]) |
//! | Sequences | what a note does tick by tick, drawn too, and the tracker's other tricks |
//! | Chip | the numbers the chip was: its clock and registers, its volume, its noise, its way out |
//!
//! What is drawn is the synth's state in the document, so a stroke is an edit
//! like any other: one thing to undo, heard while it is being made.
//!
//! What stands over the pages, the two lists and the pages' names, is in the row
//! every face has at its top ([`head`]).

pub mod easel;

use applause_model::document::Command;
use applause_model::plugin::{BuiltinId, Patch, PluginCommand};
use applause_session::retro::chips::{self, Chip, CHIPS, HARDWARE, NOISES};
use applause_session::retro::draw::{Drawing, Lane};
use applause_session::retro::glimpse::{glimpse, Glimpse, HELD, SECONDS};
use applause_session::retro::params::{param as p, wave as w, Settings, Values};
use applause_session::retro::presets::{Sound, SOUNDS};
use egui::{
    pos2, vec2, Align2, Color32, FontId, Rect, Response, RichText, Sense, Stroke, Ui, Vec2,
};

use super::desk::{Desk, Unit};
use super::plot;
use super::signal::{Heard, Live};
use crate::intent::{self, Intent};
use crate::{a11y, theme, upright};

/// How wide it all is.
pub const WIDTH: f32 = 836.0;
const GAP: f32 = 6.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Page {
    #[default]
    Sound,
    Waves,
    Sequences,
    Chip,
}

const PAGES: [(Page, &str); 4] = [
    (Page::Sound, "Sound"),
    (Page::Waves, "Waves"),
    (Page::Sequences, "Sequences"),
    (Page::Chip, "Chip"),
];

/// What the window remembers while the project is open.
pub struct State {
    pub page: Page,
    /// Which wave and which sequence are on the easel.
    wave: usize,
    lane: Lane,
    /// What the next random wave is drawn from.
    seed: u32,
    /// The sound it was last set to, changed or not.
    sound: Option<&'static str>,
    /// Whether it has been worked out which that is, for a project that came
    /// with one on.
    looked: bool,
    /// The picture of the note, and what it is a picture of.
    seen: Option<Seen>,
}

struct Seen {
    params: Vec<(u32, f32)>,
    drawing: Drawing,
    note: Glimpse,
}

impl Default for State {
    fn default() -> Self {
        Self {
            page: Page::Sound,
            wave: 0,
            lane: Lane::Volume,
            seed: 1,
            sound: None,
            looked: false,
            seen: None,
        }
    }
}

/// What is drawn on the synth, or what one has before anything is.
fn drawing_of(b: &Desk<'_, '_>) -> Drawing {
    let drawn = b.instance.state.as_deref().and_then(Drawing::from_bytes);
    drawn.unwrap_or_default()
}

/// The row over the pages: from the right, the pages, and from the left which
/// chip it is and which sound.
pub fn head(b: &mut Desk<'_, '_>, ui: &mut Ui, state: &mut super::State) {
    let state = &mut state.retro;
    ui.spacing_mut().item_spacing.x = 4.0;
    ui.add_space(6.0);
    for (page, name) in PAGES.iter().rev() {
        let on = state.page == *page;
        let id = b.id_of(("page", name));
        if b.press(ui, id, name, &format!("{name} page"), on).clicked() {
            state.page = *page;
        }
    }
    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
        pick(b, ui, &drawing_of(b), state);
    });
}

/// The page that is turned to.
pub fn show(
    b: &mut Desk<'_, '_>,
    ui: &mut Ui,
    live: &mut Live,
    state: &mut super::State,
    _: &Heard,
) {
    let state = &mut state.retro;
    let drawing = drawing_of(b);
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = vec2(GAP, GAP);
        ui.set_width(WIDTH - 16.0);
        match state.page {
            Page::Sound => sound(b, ui, &drawing, state),
            Page::Waves => waves(b, ui, &drawing, state),
            Page::Sequences => {
                // Long enough for the slowest step there is to be waited for.
                live.settles = 400;
                sequences(b, ui, &drawing, state, live.told.last());
            }
            Page::Chip => chip(b, ui),
        }
    });
}

fn accent() -> Color32 {
    super::accent(BuiltinId::Retro)
}

/// Where something is drawn: the rectangle, sunk, with a line round it.
fn picture(ui: &mut Ui, size: Vec2) -> Rect {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    plot::sink(ui.painter(), rect);
    plot::rim(ui.painter(), rect);
    rect
}

/// Tell whoever cannot see it what a list is of, and what is picked in it.
pub(super) fn named(resp: &Response, name: &str, picked: &str) {
    resp.widget_info(|| {
        let mut w = egui::WidgetInfo::labeled(egui::WidgetType::ComboBox, true, name);
        w.current_text_value = Some(picked.into());
        w
    });
}

/// What this face needs of the desk that the others do not: the synth has a
/// drawing as well as its parameters, and the two are put on it together.
impl Desk<'_, '_> {
    /// Every parameter as it stands.
    fn values(&self) -> Vec<(u32, f32)> {
        let infos = self.ins.params.iter();
        infos.map(|i| (i.id, self.value(i.id))).collect()
    }

    /// The whole of it: these parameters and this drawing.
    fn patch(&self, params: Vec<(u32, f64)>, drawing: &Drawing) -> Command {
        PluginCommand::SetPatch {
            track: self.track,
            slot: self.slot,
            patch: Patch {
                params,
                state: Some(drawing.to_bytes().into()),
                ..Patch::default()
            },
        }
        .into()
    }

    /// Put another drawing on it, as one thing to undo.
    fn redraw(&mut self, drawing: &Drawing) {
        let patch = self.patch(self.instance.params.clone(), drawing);
        self.out.push(Intent::Command(vec![patch]));
    }

    /// One frame of drawing with the mouse: the whole stroke is one thing to
    /// undo.
    fn stroke(&mut self, ui: &Ui, resp: &Response, id: egui::Id, drawing: &Drawing) {
        let patch = self.patch(self.instance.params.clone(), drawing);
        self.out.extend(intent::drag(ui, resp, id, |_| patch));
    }

    /// A button that stays lit while `on`, with more to say for itself than
    /// there is room for on it.
    pub(super) fn press(
        &self,
        ui: &mut Ui,
        id: egui::Id,
        text: &str,
        name: &str,
        on: bool,
    ) -> Response {
        let resp = self.lamp(ui, id, text, on);
        a11y::toggle(&resp, name, on);
        resp
    }
}

/// The chip these are nearest to, and how many of its numbers are others.
fn nearest(values: &[(u32, f32)]) -> (&'static Chip, usize) {
    let at = |id: u32| values.iter().find(|(i, _)| *i == id).map_or(0.0, |v| v.1);
    let off = |c: &Chip| {
        let other = |id: &&u32| (at(**id) - c.at(**id)).abs() > c.at(**id).abs() * 1e-5;
        HARDWARE.iter().filter(other).count()
    };
    CHIPS
        .iter()
        .map(|c| (c, off(c)))
        .min_by_key(|(_, n)| *n)
        .expect("there are chips")
}

/// The commands that put another chip under a sound: its numbers, and its
/// waves on the new one's grid if it had one.
fn wear(b: &mut Desk<'_, '_>, drawing: &Drawing, chip: &Chip) {
    let mut params = b.instance.params.clone();
    for &id in HARDWARE {
        let value = f64::from(chip.at(id));
        match params.iter_mut().find(|(i, _)| *i == id) {
            Some(had) => had.1 = value,
            None => params.push((id, value)),
        }
    }
    let mut d = drawing.clone();
    for w in &mut d.waves {
        *w = chips::fitted(chip, w);
    }
    let patch = b.patch(params, &d);
    b.out.push(Intent::Command(vec![patch]));
}

/// The two lists at the top, and a step either way through the second.
fn pick(b: &mut Desk<'_, '_>, ui: &mut Ui, drawing: &Drawing, state: &mut State) {
    let values = b.values();
    if !std::mem::replace(&mut state.looked, true) {
        let same = |s: &&Sound| is_set_to(s, &values, drawing);
        state.sound = SOUNDS.iter().find(same).map(|s| s.name);
    }
    let (chip, off) = nearest(&values);
    // A sound that comes with it may be one a chip could only just make, with
    // some of its numbers elsewhere. It is still that chip's.
    let whole = |c: &Chip| format!("{} · {}", c.name, c.of);
    let sound = state.sound.and_then(Sound::named);
    let sound = sound.filter(|s| is_set_to(s, &values, drawing));
    let chosen = match (off, sound.and_then(|s| Chip::named(s.chip))) {
        (_, Some(of)) => whole(of),
        (0, _) => whole(chip),
        (1..=6, _) => format!("{}, changed", chip.name),
        _ => "Your own".to_string(),
    };
    let dim = |text: &str| RichText::new(text).size(10.0).color(theme::text_dim());
    ui.label(dim("Chip"));
    let list = egui::ComboBox::from_id_salt(b.id_of("chip"))
        .selected_text(RichText::new(&chosen).size(10.5))
        .width(168.0)
        .height(400.0)
        .show_ui(ui, |ui| {
            let mut picked = None;
            for c in CHIPS {
                let on = off == 0 && c.name == chip.name;
                let mut row = ui.selectable_label(on, whole(c));
                if let Some(doubt) = c.doubt() {
                    row = row.on_hover_text(doubt);
                }
                if row.clicked() {
                    picked = Some(c);
                }
            }
            picked
        });
    named(&list.response, "Which chip", &chosen);
    list.response
        .on_hover_text("Another chip under the same sound: its tuning, volume, duties and noise");
    if let Some(c) = list.inner.flatten() {
        wear(b, drawing, c);
    }

    ui.add_space(6.0);
    ui.label(dim("Sound"));
    let at = SOUNDS.iter().position(|s| Some(s.name) == state.sound);
    let mut to = None;
    let step = |by: usize| at.map_or(0, |at| (at + by) % SOUNDS.len());
    if b.press(ui, b.id_of("last"), "<", "Last sound", false)
        .clicked()
    {
        to = Some(step(SOUNDS.len() - 1));
    }
    let own = super::presets::saved(b.ins.trim.presets, b.instance);
    let text = match at {
        Some(at) if sound.is_some() => SOUNDS[at].name.to_string(),
        _ if own.is_some() => own.unwrap_or_default(),
        Some(at) => format!("{}, changed", SOUNDS[at].name),
        None => "pick one".to_string(),
    };
    let list = egui::ComboBox::from_id_salt(b.id_of("sound"))
        .selected_text(RichText::new(&text).size(10.5))
        .width(176.0)
        .height(460.0)
        .show_ui(ui, |ui| {
            super::chooser::yours(b, ui);
            let mut above = "";
            for (k, s) in SOUNDS.iter().enumerate() {
                if s.chip != above {
                    above = s.chip;
                    let of = Chip::named(above).map_or("", |c| c.of);
                    ui.label(dim(&format!("{above} · {of}")));
                }
                let row = ui.selectable_label(at == Some(k), s.name);
                if row.clicked() {
                    to = Some(k);
                }
            }
        });
    named(&list.response, "Which sound", &text);
    if b.press(ui, b.id_of("next"), ">", "Next sound", false)
        .clicked()
    {
        to = Some(step(1));
    }
    if let Some(s) = to.map(|k| &SOUNDS[k]) {
        state.sound = Some(s.name);
        let params = s.params().into_iter();
        let params = params.map(|(i, v)| (i, f64::from(v))).collect();
        let patch = b.patch(params, &s.drawing());
        b.out.push(Intent::Command(vec![patch]));
    }
}

/// Whether nothing has been touched since `sound` was put on.
fn is_set_to(sound: &Sound, values: &[(u32, f32)], drawing: &Drawing) -> bool {
    let sets = sound.params();
    let same = values.iter().all(|&(id, v)| {
        let set = sets.iter().find(|(i, _)| *i == id);
        let at = set.map_or_else(|| applause_session::retro::params::rest(id), |s| s.1);
        (at - v).abs() <= at.abs() * 1e-5
    });
    same && *drawing == sound.drawing()
}

/// One note of it: a few cycles close to, and the whole from one end to the
/// other.
fn note(b: &Desk<'_, '_>, ui: &mut Ui, drawing: &Drawing, state: &mut State) {
    let params = b.values();
    let fits = |s: &Seen| s.params == params && s.drawing == *drawing;
    if !state.seen.as_ref().is_some_and(fits) {
        state.seen = Some(Seen {
            note: glimpse(&params, drawing, 60),
            params,
            drawing: drawing.clone(),
        });
    }
    let Some(seen) = &state.seen else { return };
    let note = &seen.note;
    let size = vec2(258.0, 94.0);
    let dim = |ui: &Ui, rect: Rect, text: &str| {
        let font = FontId::proportional(9.0);
        let at = rect.left_top() + vec2(5.0, 3.0);
        ui.painter()
            .text(at, Align2::LEFT_TOP, text, font, theme::text_dim());
    };

    let rect = picture(ui, size);
    let inner = Rect::from_min_max(rect.min + vec2(6.0, 18.0), rect.max - vec2(6.0, 6.0));
    let p = ui.painter_at(rect);
    let middle = Stroke::new(1.0, theme::grid());
    p.line_segment([inner.left_center(), inner.right_center()], middle);
    let most = note.cycles.iter().fold(1e-4f32, |m, y| m.max(y.abs()));
    let line = (note.cycles.iter().enumerate()).map(|(k, y)| {
        let x = k as f32 / note.cycles.len() as f32 * inner.width();
        pos2(
            inner.min.x + x,
            inner.center().y - y / most * inner.height() * 0.5,
        )
    });
    let pen = Stroke::new(1.3, accent());
    p.add(egui::Shape::line(line.collect(), pen));
    dim(ui, rect, "three cycles of middle C");

    let rect = picture(ui, size);
    let inner = Rect::from_min_max(rect.min + vec2(6.0, 18.0), rect.max - vec2(6.0, 6.0));
    let p = ui.painter_at(rect);
    let up = inner.min.x + inner.width() * HELD / SECONDS;
    let edge = Stroke::new(1.0, theme::grid_bar());
    p.line_segment([pos2(up, rect.min.y), pos2(up, rect.max.y)], edge);
    // More of them than there are points across, so each is a point wide.
    let wide = inner.width() / note.outline.len().max(1) as f32;
    let most = note.peak.max(1e-4);
    let y = |v: f32| inner.center().y - v / most * inner.height() * 0.5;
    let pieces = note.outline.iter().enumerate().map(|(k, (low, high))| {
        let x = inner.min.x + (k as f32 + 0.5) * wide;
        (x, y(*high) - 0.5, y(*low) + 0.5)
    });
    upright::lines(&p, pieces, accent().gamma_multiply(0.8));
    dim(ui, rect, "the whole note: a second, and let go");
}

fn sound(b: &mut Desk<'_, '_>, ui: &mut Ui, drawing: &Drawing, state: &mut State) {
    let is = |b: &Desk<'_, '_>, id: u32, waves: &[u8]| waves.contains(&(b.value(id) as u8));
    const PULSES: &[u8] = &[w::PULSE, w::ADDED, w::PULSE_TRI, w::PULSE_SAW, w::ALL_THREE];
    ui.horizontal_top(|ui| {
        note(b, ui, drawing, state);
        b.section(ui, "To begin with", |b, ui| {
            b.twice = true;
            match is(b, p::OSC_A + p::WAVE, &[w::DRAWN]) {
                true => b.knob(ui, p::OSC_A + p::DRAWN, "Wave", Unit::Plain),
                false => b.knob(ui, p::OSC_A + p::DUTY, "Pulse width", Unit::Share),
            };
            b.knob(ui, p::DECAY, "Fade", Unit::Length);
            b.knob(ui, p::LFO_1 + p::DEPTH, "Vibrato", Unit::Share);
            b.twice = false;
            b.knob(ui, p::VOLUME, "Volume", Unit::Db);
        });
    });
    ui.horizontal_top(|ui| {
        for (osc, title) in [(p::OSC_A, "Oscillator A"), (p::OSC_B, "Oscillator B")] {
            b.section(ui, title, |b, ui| {
                ui.vertical(|ui| {
                    b.choice(ui, osc + p::WAVE, "Wave", 132.0);
                    if osc == p::OSC_B {
                        b.dim = is(b, osc + p::WAVE, &[w::OFF]);
                        b.choice(ui, p::LINK, "With A", 132.0);
                        b.dim = false;
                    }
                });
                b.dim = is(b, osc + p::WAVE, &[w::OFF]);
                b.knob(ui, osc + p::LEVEL, "Level", Unit::Share);
                b.knob(ui, osc + p::COARSE, "Semitones", Unit::Semis);
                b.knob(ui, osc + p::FINE, "Fine", Unit::Cents);
                if is(b, osc + p::WAVE, &[w::DRAWN]) {
                    b.knob(ui, osc + p::DRAWN, "Which", Unit::Plain);
                } else {
                    b.dim = !is(b, osc + p::WAVE, PULSES);
                    b.knob(ui, osc + p::DUTY, "Width", Unit::Share);
                }
                b.dim = false;
            });
        }
    });
    ui.horizontal_top(|ui| {
        b.section(ui, "Noise", |b, ui| {
            ui.vertical(|ui| {
                b.choice(ui, p::NOISE, "Noise", 112.0);
                b.dim = !b.is_on(p::NOISE);
                b.choice(ui, p::NOISE_FOLLOW, "Clocked by", 112.0);
            });
            b.knob(ui, p::NOISE_LEVEL, "Level", Unit::Share);
            match b.is_on(p::NOISE_FOLLOW) {
                false => b.knob(ui, p::NOISE_RATE, "Rate", Unit::Hz),
                true => b.knob(ui, p::NOISE_TUNE, "Semitones", Unit::Semis),
            };
            b.dim = false;
        });
        b.section(ui, "Envelope", |b, ui| {
            b.knob(ui, p::ATTACK, "Attack", Unit::Length);
            b.knob(ui, p::DECAY, "Decay", Unit::Length);
            b.knob(ui, p::SUSTAIN, "Sustain", Unit::Share);
            b.knob(ui, p::RELEASE, "Release", Unit::Length);
        });
        b.section(ui, "Keys", |b, ui| {
            ui.vertical(|ui| {
                b.pills(ui, p::PLAY, &["Chords", "One", "Arpeggio"]);
                ui.horizontal(|ui| {
                    b.dim = b.value(p::PLAY) != 1.0;
                    b.switch(ui, p::LEGATO, "Legato");
                    b.dim = false;
                    b.switch(ui, p::SYNC, "B restarts A");
                });
            });
            b.knob(ui, p::GLIDE, "Glide", Unit::Length);
        });
    });
    ui.horizontal_top(|ui| {
        b.section(ui, "Filter", |b, ui| {
            b.choice(ui, p::FILTER, "Filter", 84.0);
            b.dim = !b.is_on(p::FILTER);
            b.knob(ui, p::CUTOFF, "Cutoff", Unit::Hz);
            b.knob(ui, p::RESONANCE, "Resonance", Unit::Share);
            b.knob(ui, p::FILTER_ENV, "Envelope", Unit::Share);
            b.dim = false;
        });
        for (lfo, title) in [(p::LFO_1, "LFO 1"), (p::LFO_2, "LFO 2")] {
            b.section(ui, title, |b, ui| {
                b.choice(ui, lfo + p::MOVES, "Moves", 84.0);
                b.knob(ui, lfo + p::RATE, "Rate", Unit::Hz);
                b.knob(ui, lfo + p::DEPTH, "Depth", Unit::Share);
                if lfo == p::LFO_1 {
                    b.knob(ui, lfo + p::WAIT, "Delay", Unit::Length);
                }
            });
        }
    });
}

fn waves(b: &mut Desk<'_, '_>, ui: &mut Ui, drawing: &Drawing, state: &mut State) {
    easel::waves(b, ui, drawing, state);
    let osc = [(p::OSC_A, "A"), (p::OSC_B, "B")];
    ui.horizontal(|ui| {
        for (osc, name) in osc {
            let plays = b.value(osc + p::WAVE) == f32::from(w::DRAWN)
                && b.value(osc + p::DRAWN) as usize == state.wave + 1;
            let text = format!("{name} plays this wave");
            if b.press(ui, b.id_of(("plays", osc)), &text, &text, plays)
                .clicked()
            {
                b.set(&[
                    (osc + p::WAVE, f32::from(w::DRAWN)),
                    (osc + p::DRAWN, state.wave as f32 + 1.0),
                ]);
            }
            b.switch(ui, osc + p::SMOOTH, "in straight lines");
            ui.add_space(8.0);
        }
    });
    ui.columns(2, |columns| {
        let lfos = [p::LFO_1, p::LFO_2];
        for (n, (ui, lfo)) in columns.iter_mut().zip(lfos).enumerate() {
            let title = RichText::new(format!("LFO {}", n + 1)).size(10.0).strong();
            ui.label(title.color(theme::text()));
            easel::shape(b, ui, drawing, n, &mut state.seed);
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    b.choice(ui, lfo + p::MOVES, "Moves", 90.0);
                    b.choice(ui, lfo + p::IN_TIME, "In time", 90.0);
                });
                b.dim = b.is_on(lfo + p::IN_TIME);
                b.knob(ui, lfo + p::RATE, "Rate", Unit::Hz);
                b.dim = false;
                b.knob(ui, lfo + p::DEPTH, "Depth", Unit::Share);
                b.knob(ui, lfo + p::WAIT, "Delay", Unit::Length);
                b.knob(ui, lfo + p::FADE, "Fade in", Unit::Length);
                ui.vertical(|ui| {
                    b.switch(ui, lfo + p::ONCE, "Once");
                    b.switch(ui, lfo + p::ROUNDED, "Smooth");
                });
            });
        }
    });
}

fn sequences(
    b: &mut Desk<'_, '_>,
    ui: &mut Ui,
    drawing: &Drawing,
    state: &mut State,
    told: Option<&[f32]>,
) {
    easel::sequence(b, ui, drawing, state, told);
    ui.horizontal_top(|ui| {
        b.section(ui, "The tick", |b, ui| {
            ui.vertical(|ui| {
                b.choice(ui, p::TICK, "So often", 104.0);
                b.choice(ui, p::MOTION, "LFOs and glides move", 104.0);
            });
            b.dim = b.value(p::TICK) != 2.0;
            b.knob(ui, p::TICK_RATE, "By hand", Unit::Hz);
            b.dim = false;
        });
        b.section(ui, "Held keys in turn", |b, ui| {
            b.dim = b.value(p::PLAY) != 2.0;
            b.choice(ui, p::ARP_ORDER, "Order", 96.0);
            b.knob(ui, p::ARP_TICKS, "Ticks", Unit::Plain);
            b.knob(ui, p::ARP_OCTAVES, "Octaves", Unit::Plain);
            b.dim = false;
        });
        b.section(ui, "Each note", |b, ui| {
            b.knob(ui, p::LATE, "Late by", Unit::Plain);
            b.knob(ui, p::CUT, "Cut after", Unit::Plain);
            b.knob(ui, p::RETRIGGER, "Again every", Unit::Plain);
            b.knob(ui, p::RETRIGGER_FADE, "Quieter by", Unit::Share);
        });
    });
    ui.horizontal_top(|ui| {
        b.section(ui, "Echo on the same channel", |b, ui| {
            b.knob(ui, p::ECHO, "After ticks", Unit::Plain);
            b.dim = !b.is_on(p::ECHO);
            b.knob(ui, p::ECHO_LEVEL, "Level", Unit::Share);
            b.knob(ui, p::ECHOES, "Times", Unit::Plain);
            b.dim = false;
        });
        b.section(ui, "The chip's sweep", |b, ui| {
            b.knob(ui, p::SWEEP, "Shift", Unit::Semis);
            b.dim = b.value(p::SWEEP) == 0.0;
            b.knob(ui, p::SWEEP_RATE, "Rate", Unit::Hz);
            b.dim = false;
        });
        b.section(ui, "A slide into the note", |b, ui| {
            b.knob(ui, p::DROP, "From", Unit::Semis);
            b.knob(ui, p::DROP_TIME, "In", Unit::Length);
        });
        b.section(ui, "One at a time", |b, ui| {
            b.choice(ui, p::PRIORITY, "Which key", 84.0);
            b.choice(ui, p::GLIDE_ALWAYS, "Glide when", 84.0);
        });
    });
}

/// How far each key is out of tune, as the register has it.
fn tuning(b: &Desk<'_, '_>, ui: &mut Ui) {
    const KEYS: std::ops::RangeInclusive<u8> = 24..=108;
    let rect = picture(ui, vec2(ui.available_width(), 92.0));
    let mut values = Values::default();
    for (id, v) in b.values() {
        values.set(id, v);
    }
    let s = Settings::read(&values, 120.0, None);
    let resp = ui.interact(rect, b.id_of("tuning"), Sense::hover());
    // The sentence has a strip to itself at the top.
    let inner = Rect::from_min_max(rect.min + vec2(6.0, 19.0), rect.max - vec2(6.0, 5.0));
    let p = ui.painter_at(rect);
    let middle = inner.center().y;
    let pen = Stroke::new(1.0, theme::grid());
    p.line_segment([inner.left_center(), inner.right_center()], pen);
    let n = KEYS.count() as f32;
    let wide = inner.width() / n;
    let name = |key: u8| {
        const NAMES: [&str; 12] = [
            "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
        ];
        format!(
            "{}{}",
            NAMES[usize::from(key % 12)],
            i32::from(key / 12) - 1
        )
    };
    let mut said = "How far every key is out of tune, C1 to C8, a quarter-tone either way".into();
    for key in KEYS {
        let hz = 440.0 * 2f64.powf((f64::from(key) - 69.0) / 12.0);
        let got = s.chip.pitch(hz, s.osc[0].clocks);
        let cents = (1200.0 * (got / hz).log2()) as f32;
        let x = inner.min.x + f32::from(key - KEYS.start()) * wide;
        let y = (cents / 50.0).clamp(-1.0, 1.0) * inner.height() * 0.5;
        let column = Rect::from_min_size(pos2(x, rect.min.y), vec2(wide, rect.height()));
        if key % 12 == 0 {
            let x = column.center().x;
            p.line_segment([pos2(x, rect.min.y), pos2(x, rect.max.y)], pen);
        }
        let colour = match cents.abs() > 50.0 {
            true => theme::meter_clip(),
            false => accent(),
        };
        let bar = Rect::from_x_y_ranges(
            x + 1.0..=x + wide - 1.0,
            (middle - y).min(middle) - 0.5..=(middle - y).max(middle) + 0.5,
        );
        p.rect_filled(bar, 0.0, colour);
        if resp.hover_pos().is_some_and(|at| column.contains(at)) {
            said = format!("{}: {got:.2} Hz, {cents:+.1} cents", name(key));
        }
    }
    let font = FontId::proportional(9.0);
    let at = rect.left_top() + vec2(5.0, 3.0);
    p.text(at, Align2::LEFT_TOP, said, font, theme::text_dim());
}

/// The noise's register as a row of boxes: a lit one is fed back.
fn register(b: &mut Desk<'_, '_>, ui: &mut Ui) {
    let bits = b.value(p::NOISE_BITS) as u32;
    let taps = b.value(p::NOISE_TAPS) as u32;
    ui.vertical(|ui| {
        let now = NOISES.iter().find(|n| {
            (n.1, n.2, n.3, n.4)
                == (
                    bits,
                    taps,
                    b.value(p::NOISE).max(1.0) as u32,
                    b.value(p::NOISE_GATE) as u32,
                )
        });
        let now = now.map_or("wired by hand", |n| n.0);
        let mut to = None;
        let list = egui::ComboBox::from_id_salt(b.id_of("noises"))
            .selected_text(RichText::new(now).size(10.5))
            .width(190.0)
            .height(400.0)
            .show_ui(ui, |ui| {
                for n in NOISES {
                    if ui.selectable_label(n.0 == now, n.0).clicked() {
                        to = Some(n);
                    }
                }
            });
        named(&list.response, "Noise wiring", now);
        if let Some(&(_, bits, taps, heard, gate)) = to {
            b.set(&[
                (p::NOISE, heard as f32),
                (p::NOISE_BITS, bits as f32),
                (p::NOISE_TAPS, taps as f32),
                (p::NOISE_GATE, gate as f32),
            ]);
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 1.0;
            for bit in (0..bits).rev() {
                let on = taps >> bit & 1 == 1;
                let (rect, _) = ui.allocate_exact_size(vec2(14.0, 18.0), Sense::hover());
                let resp = ui.interact(rect, b.id_of(("tap", bit)), Sense::click());
                a11y::toggle(&resp, format!("Tap {bit}"), on);
                let fill = match on {
                    true => accent(),
                    false if resp.hovered() => theme::row_focus(),
                    false => theme::slot(),
                };
                let rim = Stroke::new(1.0, theme::grid_bar());
                let p = ui.painter();
                p.rect(rect, 2.0, fill, rim, egui::StrokeKind::Inside);
                let ink = match on {
                    true => super::ink(accent()),
                    false => theme::text_dim(),
                };
                let font = FontId::proportional(8.0);
                p.text(rect.center(), Align2::CENTER_CENTER, bit, font, ink);
                let mask = (taps ^ (1 << bit)) & ((1 << bits) - 1);
                if resp.clicked() && mask != 0 {
                    b.set(&[(p::NOISE_TAPS, mask as f32)]);
                }
            }
        });
    });
}

fn chip(b: &mut Desk<'_, '_>, ui: &mut Ui) {
    tuning(b, ui);
    ui.horizontal_top(|ui| {
        b.section(ui, "Pitch", |b, ui| {
            b.choice(ui, p::COUNTER, "Register", 112.0);
            b.dim = !b.is_on(p::COUNTER);
            b.knob(ui, p::CLOCK, "Clock", Unit::Hz);
            b.knob(ui, p::REGISTER, "Its bits", Unit::Plain);
            b.knob(ui, p::OSC_A + p::CLOCKS, "A cycle: A", Unit::Plain);
            b.knob(ui, p::OSC_B + p::CLOCKS, "A cycle: B", Unit::Plain);
            b.dim = b.value(p::COUNTER) != 2.0;
            b.knob(ui, p::COUNTER_SIZE, "Counter", Unit::Plain);
            b.dim = !b.is_on(p::COUNTER);
            b.knob(ui, p::STRICT, "Chip tuning", Unit::Share);
            b.dim = false;
        });
        b.section(ui, "Volume", |b, ui| {
            b.knob(ui, p::LEVELS, "Levels", Unit::Plain);
            b.knob(ui, p::LEVEL_STEP, "Apart", Unit::Db);
            b.knob(ui, p::ENV_RATE, "Steps at", Unit::Hz);
            b.choice(ui, p::CURVE, "Curve", 66.0);
        });
    });
    ui.horizontal_top(|ui| {
        b.section(ui, "Noise register", |b, ui| {
            register(b, ui);
            b.knob(ui, p::NOISE_BITS, "Bits", Unit::Plain);
            b.choice(ui, p::NOISE_GATE, "Let through by", 88.0);
            ui.vertical(|ui| {
                b.choice(ui, p::NOISE_TABLE, "Clocks it can have", 112.0);
                b.switch(ui, p::NOISE_FREE, "Runs free");
            });
        });
        b.section(ui, "Grid", |b, ui| {
            b.knob(ui, p::OSC_A + p::DUTY_STEPS, "A widths", Unit::Plain);
            b.knob(ui, p::OSC_A + p::HEIGHT, "A levels", Unit::Plain);
        });
    });
    ui.horizontal_top(|ui| {
        b.section(ui, "Way out", |b, ui| {
            b.knob(ui, p::LOW_CUT, "Low cut", Unit::Hz);
            b.knob(ui, p::HIGH_CUT, "High cut", Unit::Hz);
            ui.vertical(|ui| {
                b.switch(ui, p::HARD_PAN, "Hard panning");
                b.switch(ui, p::ONE_SIDED, "From nothing up");
            });
        });
        b.section(ui, "Channels", |b, ui| {
            b.choice(ui, p::STEREO, "They sit", 112.0);
            b.knob(ui, p::CHANNELS, "How many", Unit::Plain);
            b.knob(ui, p::WIDTH, "Width", Unit::Share);
            b.knob(ui, p::UNISON, "Unison", Unit::Plain);
            b.knob(ui, p::DETUNE, "Detune", Unit::Cents);
        });
        b.section(ui, "Tune", |b, ui| {
            b.knob(ui, p::TRANSPOSE, "Semitones", Unit::Semis);
            b.knob(ui, p::TUNE, "Cents", Unit::Cents);
        });
    });
}
