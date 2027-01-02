//! **Step entry**: notes typed into the roll from the computer's keyboard,
//! for a part written without a keyboard to play.
//!
//! With it on (N in the roll), the letters are a piano of two octaves and more:
//! Z X C V B N M are the white notes from C with the black ones on the row
//! over them, and Q W E R T Y U the octave above with its own on the figures.
//! A key writes its note at the playhead, as long as the grid's
//! step, and moves the playhead on by it; a key pressed while another is
//! still down goes into the same step, which is how a chord is typed. [ and
//! ] move the octave, the right arrow leaves a rest and the left one goes
//! back over a step, Backspace takes the last step back, and Escape leaves.
//!
//! What is typed goes through what the pencil goes through: the note is held
//! to the key if notes are, and is a chord if chords are on, so one finger
//! types the chords of a key.

use applause_edit::focus::PianoTarget;
use applause_edit::ops;
use applause_edit::ops::tonal::Ground;
use applause_model::document::Command;
use applause_model::note::{Expression, NoteCommand};
use applause_model::transport::TransientCommand;
use applause_time::MusicalTime;
use egui::Key;

use super::App;
use crate::intent::Intent;

/// What step entry remembers between keys.
#[derive(Clone, Debug, Default)]
pub struct Step {
    pub on: bool,
    /// Which octave the Z key's C is in: 4 is middle C.
    pub octave: i8,
    /// Where the step being typed began, while a key of it is still down: a
    /// second key joins it there.
    chord: Option<MusicalTime>,
    /// The last note typed, sounded while its key is down, and the rest of
    /// the chord it was the root of, if the roll writes chords.
    sounding: Option<(Key, u8)>,
    sounding_with: Vec<u8>,
    /// The keys of the MIDI keyboard that wrote the step being played: one
    /// of them still down, and the next key joins it.
    played: Vec<u8>,
    /// Every note written so far: what Backspace may take back.
    pub(super) typed: std::collections::HashSet<applause_model::ids::NoteId>,
}

impl Step {
    pub fn new() -> Self {
        Self {
            octave: 4,
            ..Self::default()
        }
    }
}

/// The piano the letters are, as semitones above the octave's C: the lower two
/// rows and, an octave higher, the upper two. The lower ones go on past their
/// octave, so the ends of the two overlap.
pub(super) const PIANO: [(Key, u8); 34] = [
    (Key::Z, 0),
    (Key::S, 1),
    (Key::X, 2),
    (Key::D, 3),
    (Key::C, 4),
    (Key::V, 5),
    (Key::G, 6),
    (Key::B, 7),
    (Key::H, 8),
    (Key::N, 9),
    (Key::J, 10),
    (Key::M, 11),
    (Key::Comma, 12),
    (Key::L, 13),
    (Key::Period, 14),
    (Key::Semicolon, 15),
    (Key::Slash, 16),
    (Key::Q, 12),
    (Key::Num2, 13),
    (Key::W, 14),
    (Key::Num3, 15),
    (Key::E, 16),
    (Key::R, 17),
    (Key::Num5, 18),
    (Key::T, 19),
    (Key::Num6, 20),
    (Key::Y, 21),
    (Key::Num7, 22),
    (Key::U, 23),
    (Key::I, 24),
    (Key::Num9, 25),
    (Key::O, 26),
    (Key::Num0, 27),
    (Key::P, 28),
];

/// As loud as the pencil writes.
const VELOCITY: f32 = crate::piano::DEFAULT_VELOCITY;

impl App {
    /// The keys step entry takes this frame, as what they do. `None` when it
    /// took none, and the keymap has them all.
    pub(super) fn step_keys(&mut self, ctx: &egui::Context) -> Option<Vec<Intent>> {
        if !self.step.on {
            self.session.keys_unwatched();
            return None;
        }
        let Some(target) = self.driver.edit.focus.piano() else {
            // The roll lost the keyboard: the letters are shortcuts again.
            self.step.sounding = None;
            self.session.keys_unwatched();
            return None;
        };
        let plain = |m: egui::Modifiers| !(m.ctrl || m.alt || m.command || m.shift);
        let pressed: Vec<Key> = ctx.input(|i| {
            (i.events.iter())
                .filter_map(|e| match e {
                    egui::Event::Key {
                        key,
                        pressed: true,
                        repeat: false,
                        modifiers,
                        ..
                    } if plain(*modifiers) => Some(*key),
                    _ => None,
                })
                .collect()
        });
        let down = |k: Key| ctx.input(|i| i.keys_down.contains(&k));
        let mut out = Vec::new();
        let mut took = false;
        for key in pressed {
            if let Some((_, semis)) = PIANO.iter().find(|(k, _)| *k == key) {
                // Another of the piano's keys still down: the same step.
                let joining = PIANO.iter().any(|(k, _)| *k != key && down(*k));
                let pitch = (self.step.octave as i32 + 1) * 12 + *semis as i32;
                let pitch = pitch.clamp(0, 127) as u8;
                out.extend(self.type_note(target, Some(key), (pitch, VELOCITY), joining));
                took = true;
                continue;
            }
            took = true;
            match key {
                Key::OpenBracket => self.shift_octave(-1),
                Key::CloseBracket => self.shift_octave(1),
                Key::ArrowRight => {
                    self.step.chord = None;
                    let at = self.session.transient().playhead + self.driver.edit.notes.step();
                    out.push(Intent::Live(TransientCommand::Locate { at }));
                    self.status = "Step entry: a rest".into();
                }
                Key::ArrowLeft => {
                    self.step.chord = None;
                    let back = self.session.transient().playhead - self.driver.edit.notes.step();
                    let at = MusicalTime(back.0.max(0));
                    out.push(Intent::Live(TransientCommand::Locate { at }));
                    self.status = "Step entry: back a step".into();
                }
                Key::Backspace => out.extend(self.untype(target)),
                Key::Escape => {
                    self.step.on = false;
                    self.status = "Step entry off".into();
                }
                _ => took = false,
            }
        }
        // A MIDI keyboard writes them too: the key is the pitch, how hard it
        // was struck is how hard the note is, the grid is how long, and a key
        // pressed while another is still down joins its step. Played as it
        // is: the keyboard is already what the hand meant, so it is neither
        // held to the key nor made a chord of.
        let struck = self.session.keys_struck();
        self.step.played.retain(|p| self.session.key_is_held(*p));
        for (pitch, velocity) in struck {
            let joining = !self.step.played.is_empty();
            out.extend(self.type_note(target, None, (pitch, velocity), joining));
            self.step.played.push(pitch);
        }
        // The last note typed sounds for as long as its key is held: all of
        // it, if it was a chord.
        match self.step.sounding {
            Some((key, pitch)) if down(key) && self.step.on => {
                if !self.step.sounding_with.is_empty() {
                    out.push(Intent::AuditionWith(self.step.sounding_with.clone()));
                }
                out.push(Intent::Audition(applause_session::Audition {
                    track: target.track,
                    pitch,
                    velocity: VELOCITY,
                    channel: self.settings.roll_tools.channel,
                }));
            }
            _ => self.step.sounding = None,
        }
        // Keys it does not use are still the roll's: space plays, Ctrl+Z
        // undoes, up and down move what was just typed.
        (took || !out.is_empty()).then_some(out)
    }

    fn clip_start(&self, target: PianoTarget) -> Option<MusicalTime> {
        let track = self.session.document().track(target.track)?;
        track.clips.iter().find(|c| c.id == target.clip).map(|c| c.start)
    }

    fn shift_octave(&mut self, by: i8) {
        self.step.octave = (self.step.octave + by).clamp(-1, 8);
        self.status = format!("Step entry: the Z key is C{}", self.step.octave);
    }

    /// Write `pitch` at the playhead, or with `joining` into the step just
    /// written, and move on.
    ///
    /// From the computer's keyboard (`key`) it is what the pencil would
    /// write there: held to the key, a chord if the roll writes chords. From
    /// a MIDI keyboard it is the key that was pressed, as hard as it was.
    ///
    /// A note of that pitch beginning there already is that note, picked out
    /// and not written again on top of itself; one begun earlier and still
    /// sounding stops where the new one starts.
    fn type_note(
        &mut self,
        target: PianoTarget,
        key: Option<Key>,
        (pitch, velocity): (u8, f32),
        joining: bool,
    ) -> Vec<Intent> {
        let Some(start) = self.clip_start(target) else {
            return Vec::new();
        };
        let len = MusicalTime(self.driver.edit.notes.step().0.max(1));
        // On the grid, wherever between two lines the song was stopped.
        let playhead = self.driver.edit.notes.floor(self.session.transient().playhead);
        // Before the clip there is nowhere to write: begin where it does.
        let fresh = MusicalTime(playhead.0.max(start.0));
        let at = match (joining, self.step.chord) {
            (true, Some(at)) => at,
            _ => fresh,
        };
        let tools = self.settings.roll_tools;
        let ground = Ground {
            scale: self.session.prefs().scale,
            heard: Some(&self.driver.edit.heard),
        };
        // What the pencil does on a track of drums: one of them, in no key.
        let track = self.session.document().track(target.track);
        let drums = track.is_some_and(|t| applause_edit::drums::known_map(t).is_some());
        let held = key.filter(|_| !drums);
        let root = match held {
            Some(_) => ground.held(at, tools.hold, pitch, -1),
            None => pitch,
        };
        let mut pitches = match (tools.chords, held) {
            (true, Some(_)) => tools.stamp.pitches(root, ground.key(at)),
            _ => vec![root],
        };
        pitches.dedup();
        let local = at - start;
        let mut cmds: Vec<Command> = Vec::new();
        let mut selection = self.driver.edit.selection.clone();
        if !(joining && self.step.chord.is_some()) {
            selection.clear_notes();
        }
        let there: Vec<(u8, applause_model::ids::NoteId, MusicalTime)> = (self.session.document())
            .track(target.track)
            .and_then(|t| t.clips.iter().find(|c| c.id == target.clip))
            .map(|c| {
                (c.notes.iter())
                    .filter(|n| n.start <= local && local < n.start + n.len)
                    .filter(|n| n.expression.channel == tools.channel)
                    .map(|n| (n.pitch, n.id, n.start))
                    .collect()
            })
            .unwrap_or_default();
        for pitch in &pitches {
            if let Some((_, id, _)) = there.iter().find(|(p, _, from)| p == pitch && *from == local) {
                selection.add_note(target.clip, *id);
                continue;
            }
            for (_, id, from) in there.iter().filter(|(p, _, _)| p == pitch) {
                cmds.push(
                    NoteCommand::Resize {
                        track: target.track,
                        clip: target.clip,
                        note: *id,
                        len: local - *from,
                    }
                    .into(),
                );
            }
            let note = self.session.ids().note();
            self.step.typed.insert(note);
            selection.add_note(target.clip, note);
            cmds.push(
                NoteCommand::Add {
                    track: target.track,
                    clip: target.clip,
                    note,
                    pitch: *pitch,
                    start: local,
                    len,
                    velocity: velocity.clamp(0.0, 1.0),
                }
                .into(),
            );
            let own = Expression {
                channel: tools.channel,
                ..Default::default()
            };
            cmds.extend(own.commands(target.track, target.clip, note));
        }
        // The clip grows to hold what is typed past its end.
        cmds.extend(ops::notes::grow(self.session.document(), target.track, target.clip, local + len));
        self.step.chord = Some(at);
        // A typed note is heard through its key; a played one is heard
        // through the keyboard that played it.
        if let Some(key) = key {
            self.step.sounding = Some((key, pitches[0]));
            self.step.sounding_with = pitches[1..].to_vec();
        }
        self.status = format!(
            "Step entry: {}",
            pitches.iter().map(|p| ops::notes::pitch_name(*p)).collect::<Vec<_>>().join(" ")
        );
        vec![
            Intent::Command(cmds),
            Intent::cursor(applause_edit::action::Edit::Selection(selection)),
            Intent::Live(TransientCommand::Locate { at: at + len }),
        ]
    }

    /// Take the last step back: the playhead goes back a step, and the notes
    /// that were typed there go. What was there before is not a step to take
    /// back.
    fn untype(&mut self, target: PianoTarget) -> Vec<Intent> {
        self.step.chord = None;
        let Some(start) = self.clip_start(target) else {
            return Vec::new();
        };
        let step = self.driver.edit.notes.step();
        let playhead = self.session.transient().playhead;
        let at = MusicalTime((playhead - step).0.max(start.0));
        let local = at - start;
        let track = self.session.document().track(target.track);
        let clip = track.and_then(|t| t.clips.iter().find(|c| c.id == target.clip));
        let gone: Vec<Command> = clip
            .map(|c| {
                let there = (c.notes.iter())
                    .filter(|n| n.start == local && self.step.typed.contains(&n.id));
                there
                    .map(|n| {
                        NoteCommand::Remove {
                            track: target.track,
                            clip: target.clip,
                            note: n.id,
                        }
                        .into()
                    })
                    .collect()
            })
            .unwrap_or_default();
        let mut out = vec![Intent::Live(TransientCommand::Locate { at })];
        if !gone.is_empty() {
            out.insert(0, Intent::Command(gone));
        }
        out
    }
}
