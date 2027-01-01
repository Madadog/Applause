//! **An instrument outside the computer**: its window, and the clock in the device
//! dialog.

use applause_studio_shared as _;

use std::sync::{Arc, Mutex};

use applause_edit::ops::external::port;
use applause_session::outside::{Out, Ports};
use applause_session::surfaces::{Cable, Cables, Inbox};
use applause_studio::theme::Theme;
use applause_studio::{App, Intent};
use egui::vec2;
use egui_kittest::{kittest::Queryable, Harness};

/// Two things on cables.
struct Rack(Arc<Mutex<usize>>);

struct Deaf;

impl Out for Deaf {
    fn send(&mut self, _: &[u8]) {}
}

impl Ports for Rack {
    fn list(&self) -> Vec<String> {
        vec!["Minilogue XD 28:0".into(), "TR-8S 30:0".into()]
    }

    fn open(&self, _: &str) -> Option<Box<dyn Out>> {
        *self.0.lock().unwrap() += 1;
        Some(Box::new(Deaf))
    }
}

fn studio(theme: Theme) -> (Harness<'static, App>, Arc<Mutex<usize>>) {
    let opened = Arc::new(Mutex::new(0));
    let mut app = App::new();
    app.settings.theme = theme;
    app.session.pretend_midi_outs(Box::new(Rack(opened.clone())));
    app.dispatch(vec![Intent::act("track.add-external")]);
    let id = app.session.document().tracks[0].instrument.as_ref().expect("it has one").id;
    app.editors.push(id);
    let mut h = Harness::builder()
        .with_size(vec2(1100.0, 640.0))
        .wgpu()
        .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
    h.run_steps(5);
    (h, opened)
}

fn press(h: &mut Harness<'static, App>, name: &str) {
    h.get_by_label(name).click();
    h.run_steps(4);
}

#[test]
fn it_is_plugged_into_a_port_from_its_window() {
    let (mut h, opened) = studio(Theme::Dark);
    h.get_by_label("Nothing is sent yet");
    press(&mut h, "MIDI port");
    h.snapshot("external-ports");
    press(&mut h, "Minilogue XD 28:0");
    let doc = h.state().session.document();
    let instrument = doc.tracks[0].instrument.as_ref().unwrap();
    assert_eq!(port(instrument), Some("Minilogue XD 28:0"));
    assert_eq!(*opened.lock().unwrap(), 1);
    h.get_by_label("Plugged in");
    assert!(h.state().session.midi_out_is_open("Minilogue XD 28:0"));
    h.snapshot("external-instrument");
    // And out of it again.
    press(&mut h, "MIDI port");
    press(&mut h, "None");
    let doc = h.state().session.document();
    assert_eq!(port(doc.tracks[0].instrument.as_ref().unwrap()), None);
}

#[test]
fn all_of_it_is_on_the_window_in_the_light_too() {
    let (h, _) = studio(Theme::Light);
    for name in ["Channel", "Program", "Bank", "Bank, fine"] {
        h.get_by_label(name);
    }
    for name in ["Offset", "Bend Range"] {
        assert!(h.query_all_by_label_contains(name).next().is_some(), "{name}");
    }
}

#[test]
fn a_drum_machine_is_sent_the_clock_from_the_device_dialog() {
    let (mut h, _) = studio(Theme::Dark);
    h.state_mut().device.open = true;
    h.run_steps(4);
    press(&mut h, "TR-8S 30:0");
    assert_eq!(h.state().session.midi_clocks(), ["TR-8S 30:0"]);
    assert_eq!(h.state().settings.midi_clocks, ["TR-8S 30:0"]);
    press(&mut h, "TR-8S 30:0");
    assert!(h.state().session.midi_clocks().is_empty());
}

/// A mixer that is in no cable, and what it was told.
struct Desk(Arc<Mutex<Vec<Vec<u8>>>>);

struct Cord(Arc<Mutex<Vec<Vec<u8>>>>);

impl Cable for Cord {
    fn send(&mut self, message: &[u8]) {
        self.0.lock().unwrap().push(message.to_vec());
    }
}

impl Cables for Desk {
    fn list(&self) -> Vec<String> {
        vec!["X-Touch 32:0".into()]
    }
    fn plug(&self, _: &str, inbox: Inbox) -> Option<Box<dyn Cable>> {
        // One push, as soon as it is plugged in.
        inbox.lock().unwrap().extend([[0x90, 104, 127], [0xE0, 0, 0]]);
        Some(Box::new(Cord(self.0.clone())))
    }
}

#[test]
fn a_mixer_is_ticked_in_the_device_dialog_and_goes_with_the_song() {
    let (mut h, _) = studio(Theme::Dark);
    let told = Arc::default();
    h.state_mut().driver.surface.boxes.pretend(Box::new(Desk(Arc::clone(&told))));
    h.state_mut().device.open = true;
    h.state_mut().device.midi = vec!["X-Touch 32:0".into()];
    h.run_steps(4);
    // The one under "Mixer on", and not the one that is a keyboard.
    let boxes: Vec<_> = h.query_all_by_label("X-Touch 32:0").collect();
    assert_eq!(boxes.len(), 2);
    boxes[1].click();
    h.run_steps(4);
    assert_eq!(h.state().settings.mixers, ["X-Touch 32:0"]);
    assert_eq!(h.query_all_by_label("X-Touch 32:0").count(), 1, "no keyboard any more");
    h.snapshot("mixer-in-the-device-dialog");
    assert_eq!(h.state().session.document().tracks[0].gain_db, -100.0, "and it is heard");
    assert!(told.lock().unwrap().iter().any(|m| m[0] == 0xF0), "and told");
}
