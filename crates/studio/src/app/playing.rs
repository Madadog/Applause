//! **The computer's keyboard as a piano**: played, where
//! [step entry](super::step) writes.
//!
//! The letters are laid out as they are there. What they play goes the way a
//! keyboard's notes go that is plugged in: to the armed tracks or the selected
//! one, through its effects for notes, and into a take while one is recorded.
//! The toolbar's ⌨ Keys switch says that it is on, and gives the letters back to
//! the shortcuts.
//!
//! # Nothing is left sounding
//!
//! A note ends when its key is up. It ends as well when the keyboard goes to
//! something else, a name being typed or another window, since the key coming
//! up is then nobody's to see.

use applause_model::track::TrackKind;
use applause_session::{RawMidi, Session};
use egui::Key;

use super::step::PIANO;
use super::App;

/// How much softer or louder at a time.
const LOUDER: i16 = 16;

#[derive(Clone, Debug)]
pub struct Playing {
    pub on: bool,
    /// Which octave the Z key's C is in: 4 is middle C.
    pub octave: i8,
    /// How hard every key is struck, 1 to 127.
    pub velocity: u8,
    sounding: Vec<(Key, u8)>,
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

    fn strike(&mut self, session: &mut Session, by: Key, semis: u8) {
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
    fn end(&mut self, session: &mut Session, which: impl Fn(Key) -> bool) {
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

    /// Move the octave, and say where it is now.
    pub fn shift(&mut self, by: i8) -> String {
        // The octaves with a C in them that is a note, and room above it.
        self.octave = (self.octave + by).clamp(-1, 8);
        format!("The Z key is C{}", self.octave)
    }

    /// Play louder or softer, and say how loud that is.
    pub fn harder(&mut self, by: i16) -> String {
        // From the top down, so that the way back passes the same ones.
        let steps = (127 - i16::from(self.velocity)).div_euclid(LOUDER);
        let steps = (steps - by.signum()).clamp(0, 126 / LOUDER);
        self.velocity = (127 - steps * LOUDER) as u8;
        format!("The keys play at velocity {}", self.velocity)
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
            matches!(k, Key::OpenBracket | Key::CloseBracket | Key::Minus | Key::Equals) || PIANO.iter().any(|(p, _)| p == k)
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
        playing.end(&mut self.session, |k| ctx.input(|i| !i.keys_down.contains(&k)));
        for key in pressed {
            match key {
                Key::OpenBracket => self.status = playing.shift(-1),
                Key::CloseBracket => self.status = playing.shift(1),
                Key::Minus => self.status = playing.harder(-1),
                Key::Equals => self.status = playing.harder(1),
                _ => {
                    let semis = PIANO.iter().find(|(k, _)| *k == key).map(|(_, s)| *s);
                    playing.strike(&mut self.session, key, semis.unwrap_or(0));
                    // Down and up within one frame: let go of in the next.
                    ctx.request_repaint();
                }
            }
        }
    }

    /// The tracks that hear the keys, by name; or why there are none.
    pub(super) fn keyboard_plays(&self) -> Result<String, &'static str> {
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
