//! A small song under a hand: what the tests of the timeline and of the piano
//! roll drive the whole app with.

#![allow(dead_code)]

use applause_edit::action::Edit;
use applause_edit::Selection;
use applause_model::clip::{AudioSource, Clip, ClipCommand};
use applause_model::document::Document;
use applause_model::ids::{ClipId, MarkerId, TrackId};
use applause_model::marker::MarkerCommand;
use applause_model::note::NoteCommand;
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::Command;
use applause_studio::{app, App, Intent};
use applause_time::MusicalTime;
use egui::{pos2, Event, Key, Modifiers, PointerButton, Pos2, Vec2};
use egui_kittest::Harness;

/// Where the arrangement's canvas begins in the window. See `ARR_X0` in
/// `tests/interaction.rs`.
pub const X0: f32 = 184.0 + applause_studio::sidebar_tabs::RAIL_W;

pub const BASS: TrackId = TrackId(1);
pub const KEYS: TrackId = TrackId(2);
pub const VOICE: TrackId = TrackId(3);

/// A bar of bass in bar 1, four bars of chords from bar 1, a bar of singing in
/// bar 3.
pub const RIFF: ClipId = ClipId(11);
pub const PAD: ClipId = ClipId(12);
pub const SUNG: ClipId = ClipId(13);

pub fn beats(n: f64) -> MusicalTime {
    MusicalTime::from_beats(n)
}

pub struct Song {
    pub h: Harness<'static, App>,
}

impl Song {
    /// With markers at bars 1, 3 and 5: Verse, Chorus, End.
    pub fn new() -> Self {
        let mut a = App::new();
        a.mixer = false;
        a.freeze_meters = true;
        let sound = |i: usize| ((i as f32) * 0.05).sin() * 0.5;
        a.session.adopt_take(1, vec![(0..96_000).map(sound).collect()]);
        let mut cmds: Vec<Command> = vec![
            TrackCommand::Add { id: BASS, kind: TrackKind::Midi, name: "Bass".into() }.into(),
            TrackCommand::Add { id: KEYS, kind: TrackKind::Midi, name: "Keys".into() }.into(),
            TrackCommand::Add { id: VOICE, kind: TrackKind::Audio, name: "Voice".into() }.into(),
            ClipCommand::AddMidi { track: BASS, clip: RIFF, start: beats(0.0), len: beats(4.0) }.into(),
            ClipCommand::AddMidi { track: KEYS, clip: PAD, start: beats(0.0), len: beats(16.0) }.into(),
            ClipCommand::AddAudio {
                track: VOICE,
                clip: SUNG,
                source: AudioSource::Take(1),
                start: beats(8.0),
                len: beats(4.0),
                offset_samples: 0,
            }
            .into(),
        ];
        let mut note = |track, clip, id: u64, pitch, at: f64, len: f64| {
            let note = applause_model::ids::NoteId(id);
            let (start, len) = (beats(at), beats(len));
            cmds.push(NoteCommand::Add { track, clip, note, pitch, start, len, velocity: 0.7 }.into());
        };
        for (i, pitch) in [36, 36, 43, 41].into_iter().enumerate() {
            note(BASS, RIFF, 100 + i as u64, pitch, i as f64, 0.5);
        }
        for bar in 0..4u64 {
            for (i, pitch) in [60, 64, 67].into_iter().enumerate() {
                note(KEYS, PAD, 200 + bar * 10 + i as u64, pitch + bar as u8, bar as f64 * 4.0, 3.0);
            }
        }
        for (i, (bar, name)) in [(0.0, "Verse"), (2.0, "Chorus"), (4.0, "End")].into_iter().enumerate() {
            let id = MarkerId(300 + i as u64);
            cmds.push(MarkerCommand::Add { id, at: beats(bar * 4.0), name: name.into() }.into());
        }
        a.session.edit_all(cmds);
        let doc = a.session.document().clone();
        a.session.ids().observe(&doc);
        a.view.row_h = 64.0;
        a.view.px_per_beat = 30.0;
        let h = Harness::builder()
            .with_size(egui::vec2(1280.0, 800.0))
            .build_ui_state(|ui, app: &mut App| app.frame(ui), a);
        app::setup(&h.ctx);
        let mut song = Self { h };
        song.h.run_steps(3);
        song
    }

    pub fn app(&self) -> &App {
        self.h.state()
    }

    pub fn doc(&self) -> &Document {
        self.h.state().session.document()
    }

    pub fn clip(&self, id: ClipId) -> Clip {
        self.midi(id).expect("the clip")
    }

    pub fn midi(&self, id: ClipId) -> Option<Clip> {
        self.doc().tracks.iter().flat_map(|t| t.clips.iter()).find(|c| c.id == id).cloned()
    }

    /// Where the clips of a track are, in beats: start and length.
    pub fn spans(&self, track: TrackId) -> Vec<(f64, f64)> {
        let t = self.doc().track(track).expect("the track");
        let midi = t.clips.iter().map(|c| (c.start, c.len));
        let audio = t.audio_clips.iter().map(|c| (c.start, c.len));
        let mut all: Vec<_> = midi.chain(audio).map(|(a, b)| (a.beats(), b.beats())).collect();
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        all
    }

    pub fn x(&self, beat: f64) -> f32 {
        X0 + self.app().view.x_of(beats(beat))
    }

    /// Where the tracks begin.
    pub fn top(&self) -> f32 {
        61.0 + applause_studio::arrange::top_h(true, true, true)
    }

    /// The middle of a track's row, at a beat.
    pub fn at(&self, track: TrackId, beat: f64) -> Pos2 {
        let row = self.doc().tracks.iter().position(|t| t.id == track).expect("the track");
        pos2(self.x(beat), self.top() + self.app().view.row_h * (row as f32 + 0.5))
    }

    pub fn mods(&mut self, mods: Modifiers) {
        self.h.input_mut().modifiers = mods;
        self.h.step();
    }

    pub fn press(&mut self, at: Pos2) {
        self.h.hover_at(at);
        self.h.step();
        self.h.drag_at(at);
        self.h.step();
    }

    /// Take hold of something and go somewhere with it, and stay there.
    pub fn hold(&mut self, from: Pos2, to: Pos2) {
        self.press(from);
        for part in [0.3, 0.7, 1.0] {
            self.h.hover_at(from + (to - from) * part);
            self.h.step();
        }
    }

    pub fn let_go(&mut self, at: Pos2) {
        self.h.drop_at(at);
        self.h.run_steps(2);
    }

    pub fn drag(&mut self, from: Pos2, to: Pos2, mods: Modifiers) {
        self.mods(mods);
        self.hold(from, to);
        self.let_go(to);
        self.mods(Modifiers::NONE);
    }

    pub fn click(&mut self, at: Pos2, button: PointerButton, times: usize, modifiers: Modifiers) {
        self.mods(modifiers);
        self.h.hover_at(at);
        self.h.step();
        for pressed in [true, false].repeat(times) {
            self.h.input_mut().events.push(Event::PointerButton { pos: at, button, pressed, modifiers });
        }
        self.h.run_steps(3);
        self.mods(Modifiers::NONE);
    }

    pub fn wheel(&mut self, at: Pos2, by: Vec2, modifiers: Modifiers) {
        self.h.hover_at(at);
        self.h.step();
        self.h.input_mut().events.push(Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: by,
            phase: egui::TouchPhase::Move,
            modifiers,
        });
        self.h.run_steps(2);
    }

    pub fn select(&mut self, clips: &[ClipId]) {
        let mut sel = Selection::new();
        for id in clips {
            let has = |t: &&applause_model::track::Track| {
                t.clips.iter().any(|c| c.id == *id) || t.audio_clips.iter().any(|c| c.id == *id)
            };
            let track = self.doc().tracks.iter().find(has).expect("the clip's track").id;
            sel.add_clip(track, *id);
        }
        self.h.state_mut().dispatch(vec![Intent::cursor(Edit::Selection(sel))]);
        self.h.run_steps(2);
    }

    /// Hold every note of a clip.
    pub fn select_notes(&mut self, clip: ClipId) {
        let mut sel = self.app().driver.edit.selection.clone();
        for n in &self.clip(clip).notes {
            sel.add_note(clip, n.id);
        }
        self.h.state_mut().dispatch(vec![Intent::cursor(Edit::Selection(sel))]);
        self.h.run_steps(2);
    }

    pub fn act(&mut self, verb: &'static str) {
        self.h.state_mut().dispatch(vec![Intent::act(verb)]);
        self.h.run_steps(3);
    }

    pub fn undo(&mut self) {
        self.h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
        self.h.run_steps(2);
    }

    pub fn depth(&self) -> usize {
        self.app().session.history().depth().0
    }
}
