//! **An instrument's window and the keyboard**: a press on the window selects
//! its track and gives that track what is played, whatever is armed, until
//! something else says otherwise.

use applause_studio_shared as _;

use applause_model::ids::{ProcessorId, TrackId};
use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::transport::TransientCommand;
use applause_studio::fixture::Shape;
use applause_studio::{App, Intent};
use egui::{pos2, vec2, Pos2, Rect};
use egui_kittest::Harness;

/// Two MIDI tracks, each with an instrument whose window is open and out of the
/// other's way.
struct Studio {
    h: Harness<'static, App>,
    tracks: [TrackId; 2],
    instruments: [ProcessorId; 2],
}

fn studio() -> Studio {
    let mut a = App::demo(Shape::demo());
    a.dispatch(vec![Intent::act("track.add-midi"), Intent::act("track.add-midi")]);
    let made: Vec<TrackId> = (a.session.document().tracks.iter().rev())
        .filter(|t| t.kind == TrackKind::Midi)
        .take(2)
        .map(|t| t.id)
        .collect();
    let mut instruments = Vec::new();
    for (track, plugin) in made.iter().zip([BuiltinId::PolySynth, BuiltinId::Fm]) {
        let id = a.session.ids().processor();
        a.session.edit_all([PluginCommand::Insert {
            track: *track,
            slot: PluginSlot::Instrument,
            id,
            plugin: PluginRef::Builtin(plugin),
        }
        .into()]);
        instruments.push(id);
    }
    a.editors.extend(&instruments);
    let mut h = Harness::builder()
        .with_size(vec2(2400.0, 1400.0))
        .build_ui_state(|ui, app: &mut App| app.frame(ui), a);
    h.run_steps(3);
    let mut s = Studio {
        h,
        tracks: [made[0], made[1]],
        instruments: [instruments[0], instruments[1]],
    };
    // The second is dragged away from over the first, by its title.
    let from = s.title(1);
    s.drag(from, from + vec2(1100.0, 500.0));
    s
}

impl Studio {
    fn window(&self, i: usize) -> Rect {
        let id = egui::Id::new(("inspector", self.instruments[i].get()));
        self.h.ctx.memory(|m| m.area_rect(id)).expect("it is open")
    }

    fn title(&self, i: usize) -> Pos2 {
        self.window(i).left_top() + vec2(60.0, 12.0)
    }

    fn drag(&mut self, from: Pos2, to: Pos2) {
        self.h.event(egui::Event::PointerMoved(from));
        self.h.step();
        self.button(from, true);
        self.h.event(egui::Event::PointerMoved(to));
        self.h.step();
        self.button(to, false);
        self.h.run_steps(2);
    }

    fn button(&mut self, pos: Pos2, pressed: bool) {
        self.h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        self.h.step();
    }

    fn click(&mut self, pos: Pos2) {
        self.drag(pos, pos);
    }

    fn arm(&mut self, i: usize, arm: bool) {
        let id = self.tracks[i];
        self.h.state_mut().session.edit_all([TrackCommand::SetArm { id, arm }.into()]);
        self.h.run_steps(2);
    }

    fn selected(&self) -> Option<TrackId> {
        self.h.state().driver.edit.selection.tracks().lead()
    }

    fn plays(&self) -> Option<TrackId> {
        self.h.state().session.midi_plays()
    }
}

#[test]
fn a_press_on_an_instruments_window_selects_its_track_and_the_keyboard_plays_it() {
    let mut s = studio();
    for i in [0, 1, 0] {
        let title = s.title(i);
        s.click(title);
        assert_eq!(s.selected(), Some(s.tracks[i]));
        assert_eq!(s.plays(), Some(s.tracks[i]));
    }
    // On a knob or on bare ground is as good as on the title.
    let inside = s.window(1).center();
    s.click(inside);
    assert_eq!(s.plays(), Some(s.tracks[1]));
}

#[test]
fn it_is_played_although_another_track_is_armed() {
    let mut s = studio();
    let title = s.title(0);
    s.click(title);
    s.arm(1, true);
    assert_eq!(s.plays(), Some(s.tracks[1]), "arming a track asks for the keyboard");
    s.click(title);
    assert_eq!(s.plays(), Some(s.tracks[0]));
    // What is recorded is what is armed.
    let record = |s: &mut Studio, recording| {
        s.h.state_mut().session.transport(TransientCommand::SetRecording { recording });
        s.h.run_steps(2);
    };
    record(&mut s, true);
    assert_eq!(s.plays(), Some(s.tracks[1]));
    record(&mut s, false);
    assert_eq!(s.plays(), Some(s.tracks[0]));
    // And once the window is shut there is nothing in hand.
    s.h.state_mut().editors.retain(|p| *p != s.instruments[0]);
    s.h.run_steps(2);
    assert_eq!(s.plays(), Some(s.tracks[1]));
}

#[test]
fn another_track_selected_takes_the_keyboard_back() {
    let mut s = studio();
    s.arm(1, true);
    let title = s.title(0);
    s.click(title);
    let other = s.h.state().session.document().tracks[0].id;
    s.h.state_mut().driver.edit.selection.select_track(other);
    s.h.run_steps(2);
    assert_eq!(s.plays(), Some(s.tracks[1]), "the armed one's again");
}

#[test]
fn what_is_selected_on_the_track_stays_selected() {
    let mut s = studio();
    let (track, clip, instrument) = {
        let t = &s.h.state().session.document().tracks[0];
        (t.id, t.clips[0].id, t.instrument.as_ref().expect("it has one").id)
    };
    s.h.state_mut().driver.edit.selection.select_clip(track, clip);
    s.h.state_mut().editors = vec![instrument];
    s.h.run_steps(3);
    s.instruments[0] = instrument;
    let title = s.title(0);
    s.click(title);
    assert!(s.h.state().driver.edit.selection.clips().contains(clip));
}
