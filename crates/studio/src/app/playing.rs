//! **The computer's keyboard as a piano**: played, where
//! [step entry](super::step) writes.
//!
//! The letters are laid out as they are there. What they play goes the way a
//! keyboard's notes go that is plugged in: to the armed tracks or the selected
//! one, through its effects for notes, and into a take while one is recorded.
//! The window that says which key is which is also how it is known to be on:
//! closing it gives the letters back to the shortcuts.
//!
//! # Nothing is left sounding
//!
//! A note ends when its key is up. It ends as well when the keyboard goes to
//! something else, a name being typed or another window, since the key coming
//! up is then nobody's to see.

use applause_model::track::TrackKind;
use applause_session::{RawMidi, Session};
use egui::{pos2, vec2, Align2, Color32, FontId, Key, Rect, RichText, Sense, Stroke, StrokeKind, Ui};

use super::step::PIANO;
use super::App;
use crate::pitch::is_black;
use crate::theme;

/// How much softer or louder at a time.
const LOUDER: i16 = 16;

/// A white key of the window's.
const WHITE: egui::Vec2 = vec2(36.0, 104.0);
const BLACK: egui::Vec2 = vec2(24.0, 62.0);

/// What holds a note down.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum By {
    Key(Key),
    Mouse,
}

#[derive(Clone, Debug)]
pub struct Playing {
    pub on: bool,
    /// Which octave the A key's C is in: 4 is middle C.
    pub octave: i8,
    /// How hard every key is struck, 1 to 127.
    pub velocity: u8,
    sounding: Vec<(By, u8)>,
}

impl Default for Playing {
    fn default() -> Self {
        Self {
            on: false,
            octave: 4,
            velocity: 100,
            sounding: Vec::new(),
        }
    }
}

fn message(on: bool, pitch: u8, velocity: u8) -> RawMidi {
    RawMidi {
        frame: 0,
        data: [if on { 0x90 } else { 0x80 }, pitch, velocity],
        len: 3,
    }
}

impl Playing {
    /// The pitches that are down.
    pub fn down(&self) -> Vec<u8> {
        self.sounding.iter().map(|(_, pitch)| *pitch).collect()
    }

    fn pitch(&self, semis: u8) -> Option<u8> {
        let pitch = (i32::from(self.octave) + 1) * 12 + i32::from(semis);
        u8::try_from(pitch).ok().filter(|p| *p < 128)
    }

    fn strike(&mut self, session: &mut Session, by: By, semis: u8) {
        let Some(pitch) = self.pitch(semis) else {
            return;
        };
        self.end(session, |b| b == by);
        // Two hands on one key are one note.
        if !self.down().contains(&pitch) {
            session.play_midi(message(true, pitch, self.velocity));
        }
        self.sounding.push((by, pitch));
    }

    /// Let go of what `which` holds.
    fn end(&mut self, session: &mut Session, which: impl Fn(By) -> bool) {
        let (over, still): (Vec<_>, Vec<_>) = self.sounding.iter().partition(|(by, _)| which(*by));
        self.sounding = still;
        for (_, pitch) in over {
            if !self.down().contains(&pitch) {
                session.play_midi(message(false, pitch, 0));
            }
        }
    }

    pub fn let_go(&mut self, session: &mut Session) {
        self.end(session, |_| true);
    }

    fn shift(&mut self, by: i8) {
        // The octaves with a C in them that is a note, and room above it.
        self.octave = (self.octave + by).clamp(-1, 8);
    }

    fn harder(&mut self, by: i16) {
        // From the top down, so that the way back passes the same ones.
        let steps = (127 - i16::from(self.velocity)).div_euclid(LOUDER);
        let steps = (steps - by.signum()).clamp(0, 126 / LOUDER);
        self.velocity = (127 - steps * LOUDER) as u8;
    }
}

impl App {
    /// This frame's keys, if the letters are a piano and `free` to be one: what
    /// is a key of it is taken, and what is not is left to the shortcuts.
    pub(super) fn play_keys(&mut self, ctx: &egui::Context, free: bool) {
        let playing = &mut self.playing;
        if !playing.on || !free || !ctx.input(|i| i.focused) {
            playing.let_go(&mut self.session);
            return;
        }
        let ours = |k: &Key| {
            matches!(k, Key::Z | Key::X | Key::C | Key::V) || PIANO.iter().any(|(p, _)| p == k)
        };
        let mut pressed = Vec::new();
        ctx.input_mut(|i| {
            i.events.retain(|e| match e {
                egui::Event::Key {
                    key,
                    pressed: true,
                    repeat,
                    modifiers,
                    ..
                } if ours(key) && modifiers.is_none() => {
                    if !repeat {
                        pressed.push(*key);
                    }
                    false
                }
                _ => true,
            });
        });
        // What came up before what went down: a key struck twice in a frame is
        // struck twice.
        playing.end(&mut self.session, |by| match by {
            By::Key(k) => ctx.input(|i| !i.keys_down.contains(&k)),
            By::Mouse => false,
        });
        for key in pressed {
            match key {
                Key::Z => playing.shift(-1),
                Key::X => playing.shift(1),
                Key::C => playing.harder(-1),
                Key::V => playing.harder(1),
                _ => {
                    let semis = PIANO.iter().find(|(k, _)| *k == key).map(|(_, s)| *s);
                    playing.strike(&mut self.session, By::Key(key), semis.unwrap_or(0));
                    // Down and up within one frame: let go of in the next.
                    ctx.request_repaint();
                }
            }
        }
    }

    /// The window the letters are a piano in.
    pub(super) fn keyboard_window(&mut self, ui: &Ui) {
        if !self.playing.on {
            return;
        }
        let plays = self.keyboard_plays();
        let mut open = true;
        let screen = ui.ctx().content_rect();
        egui::Window::new("Computer Keyboard")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .pivot(Align2::CENTER_BOTTOM)
            // Over the foot of the arrangement, where the fewest tracks are.
            .default_pos(screen.center_bottom() - vec2(0.0, 48.0))
            .show(ui.ctx(), |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                self.piano_of_letters(ui);
                ui.horizontal(|ui| {
                    let playing = &mut self.playing;
                    let c = format!("A is C{}", playing.octave);
                    stepper(ui, ["Z", "X"], &c, "octave", |by| playing.shift(by as i8));
                    ui.separator();
                    let loud = format!("Velocity {}", playing.velocity);
                    stepper(ui, ["C", "V"], &loud, "velocity", |by| playing.harder(by));
                    ui.separator();
                    match &plays {
                        Ok(name) => ui.label(RichText::new(theme::elide(name, 22)).strong())
                            .on_hover_text("What the keys play: the armed MIDI tracks, or the selected one"),
                        Err(why) => ui.label(RichText::new(*why).color(theme::text_dim())),
                    };
                });
            });
        self.playing.on = open;
        if !open {
            self.playing.let_go(&mut self.session);
            self.status = "The letters are shortcuts again".into();
        }
    }

    /// The tracks that hear the keys, by name; or why there are none.
    fn keyboard_plays(&self) -> Result<String, &'static str> {
        let doc = self.session.document();
        let midi = || doc.tracks.iter().filter(|t| t.kind == TrackKind::Midi);
        let armed: Vec<_> = midi().filter(|t| t.arm).collect();
        match &armed[..] {
            [_, _, ..] => Ok(format!("{} armed tracks", armed.len())),
            _ => (self.session.midi_plays())
                .and_then(|id| midi().find(|t| t.id == id))
                .map(|t| t.name.clone())
                .ok_or("Select a MIDI track to play it"),
        }
    }

    fn piano_of_letters(&mut self, ui: &mut Ui) {
        let whites = PIANO.iter().filter(|(_, s)| !is_black(*s)).count();
        let size = vec2(WHITE.x * whites as f32, WHITE.y);
        let (rect, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
        let place = |semis: u8| {
            let before = PIANO.iter().filter(|(_, s)| *s < semis && !is_black(*s)).count();
            let x = rect.min.x + before as f32 * WHITE.x;
            match is_black(semis) {
                true => Rect::from_min_size(pos2(x - BLACK.x / 2.0, rect.min.y), BLACK),
                false => Rect::from_min_size(pos2(x, rect.min.y), WHITE),
            }
        };
        let (whites, blacks): (Vec<_>, Vec<_>) = PIANO.iter().partition(|(_, s)| !is_black(*s));

        // The mouse slides from key to key, as over any keyboard here.
        let at = (resp.is_pointer_button_down_on())
            .then(|| ui.input(|i| i.pointer.interact_pos()))
            .flatten();
        let under = at.and_then(|at| {
            let mut keys = blacks.iter().chain(&whites);
            keys.find(|(_, s)| place(*s).contains(at)).map(|(_, s)| *s)
        });
        let held = self.playing.sounding.iter().find(|(by, _)| *by == By::Mouse).map(|(_, p)| *p);
        match under.and_then(|s| self.playing.pitch(s).map(|p| (s, p))) {
            Some((semis, pitch)) if held != Some(pitch) => {
                self.playing.strike(&mut self.session, By::Mouse, semis);
            }
            None if held.is_some() => self.playing.end(&mut self.session, |by| by == By::Mouse),
            _ => {}
        }

        let down = self.playing.down();
        let p = ui.painter_at(rect.expand(1.0));
        for (key, semis) in whites.iter().chain(&blacks) {
            let key_rect = place(*semis);
            let pitch = self.playing.pitch(*semis);
            let lit = pitch.is_some_and(|pitch| down.contains(&pitch));
            let black = is_black(*semis);
            let rest = if black { theme::key_black() } else { theme::key_white() };
            let fill = match (lit, pitch) {
                (true, _) => theme::loop_bar(),
                (_, None) => rest.lerp_to_gamma(theme::void(), 0.6),
                _ => rest,
            };
            p.rect(key_rect, 3.0, fill, Stroke::new(1.0, theme::void()), StrokeKind::Inside);
            let ink = match black && !lit {
                true => Color32::from_white_alpha(230),
                false => Color32::from_black_alpha(220),
            };
            let letter = if *key == Key::Semicolon { ";" } else { key.name() };
            let foot = key_rect.center_bottom();
            let up = if black { 14.0 } else { 26.0 };
            let font = FontId::proportional(15.0);
            p.text(foot - vec2(0.0, up), Align2::CENTER_CENTER, letter, font, ink);
            // Where one is: the Cs are called by their names.
            if let (0, Some(pitch)) = (*semis % 12, pitch) {
                let name = format!("C{}", i32::from(pitch) / 12 - 1);
                let ink = ink.gamma_multiply(0.65);
                p.text(foot - vec2(0.0, 9.0), Align2::CENTER_CENTER, name, FontId::proportional(10.0), ink);
            }
        }
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Other, true, "Piano of letters"));
    }

    /// The tempo tapped: one more tap, now.
    pub(super) fn tap_tempo(&mut self) -> bool {
        use applause_edit::actions::tempo::segment;
        use applause_time::MusicalTime;
        let transient = self.session.transient();
        if transient.recording && transient.playing {
            self.status = "The tempo can be tapped once the take is over".into();
            return true;
        }
        let playhead = transient.playhead;
        let Some(bpm) = self.taps.tap(self.clock) else {
            self.status = "Tap again, in time with the music".into();
            return true;
        };
        let (change, _) = segment(&self.session.document().tempo, playhead);
        let at = MusicalTime::from_beats(change.start_beat);
        let set = vec![applause_model::tempo::TempoCommand::SetSegment { at, bpm }.into()];
        // One step of the history, however many taps it took.
        let same = self.taps.left == Some(self.session.history().revision());
        self.dispatch(vec![match same {
            true => crate::Intent::Amend(set),
            false => crate::Intent::Command(set),
        }]);
        self.taps.left = Some(self.session.history().revision());
        self.status = format!("{bpm} bpm, from {} taps", self.taps.count());
        true
    }
}

/// Two small buttons, each called by the key that does the same, with what they
/// change between them.
fn stepper(ui: &mut Ui, keys: [&str; 2], says: &str, what: &str, mut by: impl FnMut(i16)) {
    let less = ui.small_button(format!("− {}", keys[0]));
    if less.on_hover_text(format!("Lower {what}  ({})", keys[0])).clicked() {
        by(-1);
    }
    ui.label(says);
    let more = ui.small_button(format!("+ {}", keys[1]));
    if more.on_hover_text(format!("Higher {what}  ({})", keys[1])).clicked() {
        by(1);
    }
}
