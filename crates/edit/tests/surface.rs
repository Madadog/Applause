//! **A mixer with motor faders, end to end**: what is done on one that is made up here, what
//! comes of it in the document, and what the box is told in return.

use applause_edit_shared as _;

use std::cell::RefCell;
use std::rc::Rc;

use applause_edit::surface::Dials;
use applause_edit::Driver;
use applause_model::automation::{AutoMode, AutomationCommand, AutomationTarget};
use applause_model::curve::Interp;
use applause_model::ids::TrackId;
use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
use applause_model::track::{TrackCommand, TrackKind};
use applause_session::surfaces::desk::button;
use applause_session::surfaces::{Cable, Cables, Inbox};
use applause_session::{Config, Session};
use applause_time::MusicalTime;

type Said = Rc<RefCell<Vec<Vec<u8>>>>;

/// Boxes that are made up: what they were told, and where what is done on them goes.
#[derive(Clone, Default)]
struct Shelf {
    there: Rc<RefCell<Vec<String>>>,
    said: Said,
    inbox: Rc<RefCell<Option<Inbox>>>,
}

struct Line(Said);

impl Cable for Line {
    fn send(&mut self, message: &[u8]) {
        self.0.borrow_mut().push(message.to_vec());
    }
}

impl Cables for Shelf {
    fn list(&self) -> Vec<String> {
        self.there.borrow().clone()
    }

    fn plug(&self, _: &str, inbox: Inbox) -> Option<Box<dyn Cable>> {
        *self.inbox.borrow_mut() = Some(inbox);
        Some(Box::new(Line(Rc::clone(&self.said))))
    }
}

struct Studio {
    session: Session,
    driver: Driver,
    shelf: Shelf,
    tracks: Vec<TrackId>,
}

impl Studio {
    fn of(tracks: usize) -> Self {
        let mut session = Session::new(Config::default());
        let ids: Vec<TrackId> = (0..tracks).map(|_| session.ids().track()).collect();
        for (k, id) in ids.iter().enumerate() {
            session.edit(TrackCommand::Add { id: *id, kind: TrackKind::Audio, name: format!("Track {}", k + 1) });
        }
        let mut driver = Driver::new();
        let shelf = Shelf::default();
        shelf.there.borrow_mut().push("X-Touch MIDI 1 24:0".into());
        driver.surface.boxes.pretend(Box::new(shelf.clone()));
        driver.surface.boxes.set(&["X-Touch MIDI 1 20:0".into()]);
        let mut studio = Self { session, driver, shelf, tracks: ids };
        studio.tick();
        studio
    }

    fn tick(&mut self) -> Vec<Vec<u8>> {
        self.shelf.said.borrow_mut().clear();
        self.driver.surface_tick(&mut self.session, |_| -90.0);
        self.driver.pass_tick(&mut self.session);
        self.shelf.said.borrow().clone()
    }

    /// Do these, and say what the box was told of them.
    fn does(&mut self, messages: &[[u8; 3]]) -> Vec<Vec<u8>> {
        let inbox = self.shelf.inbox.borrow().clone().expect("plugged in");
        inbox.lock().unwrap().extend(messages);
        self.tick()
    }

    fn press(&mut self, which: u8) -> Vec<Vec<u8>> {
        self.does(&[[0x90, which, 127], [0x90, which, 0]])
    }

    fn gain(&self, k: usize) -> f32 {
        self.session.document().track(self.tracks[k]).unwrap().gain_db
    }

    fn undos(&self) -> usize {
        self.session.history().states().1
    }
}

fn finger(strip: u8, on: bool) -> [u8; 3] {
    [0x90, 104 + strip, if on { 127 } else { 0 }]
}

fn fader(strip: u8, at: f32) -> [u8; 3] {
    let at = (at * 16383.0) as u16;
    [0xE0 | strip, (at & 127) as u8, (at >> 7) as u8]
}

fn text(said: &[Vec<u8>], at: u8) -> Option<String> {
    let of = said.iter().find(|m| m.starts_with(&[0xF0, 0, 0, 0x66, 0x14, 0x12, at]))?;
    Some(String::from_utf8_lossy(&of[7..of.len() - 1]).trim().into())
}

#[test]
fn a_fader_that_is_pushed_is_one_step_and_says_where_it_is() {
    let mut s = Studio::of(3);
    let before = s.undos();
    s.does(&[finger(1, true), fader(1, 0.5)]);
    let said = s.does(&[fader(1, 0.3), fader(1, 0.2)]);
    let want = AutomationTarget::TrackGain.value(0.2) as f32;
    assert!((s.gain(1) - want).abs() < 0.1, "{} and not {want}", s.gain(1));
    assert_eq!(text(&said, 56 + 7), Some(format!("{want:+.1}")), "under it");
    assert!(!said.iter().any(|m| m[0] == 0xE1), "nobody pushes back");
    assert_eq!(s.undos(), before + 1);
    // Let go of, it is sent where it is, and the next push is a step of its own.
    assert!(s.does(&[finger(1, false)]).iter().any(|m| m[0] == 0xE1));
    s.does(&[finger(1, true), fader(1, 0.9)]);
    assert_eq!(s.undos(), before + 2);
}

#[test]
fn a_motor_is_not_a_hand() {
    let mut s = Studio::of(2);
    s.does(&[finger(0, true), finger(0, false)]);
    s.does(&[fader(1, 0.1)]);
    assert_eq!(s.gain(1), 0.0);
    // What is done on the screen moves the fader, and the lamp.
    let id = s.tracks[1];
    s.session.edit(TrackCommand::SetGain { id, db: -60.0 });
    s.session.edit(TrackCommand::SetMute { id, mute: true });
    let said = s.tick();
    assert!(said.iter().any(|m| m[0] == 0xE1), "{said:?}");
    assert!(said.contains(&vec![0x90, button::MUTE + 1, 127]));
}

#[test]
fn a_box_that_cannot_feel_fingers_is_heard_too() {
    let mut s = Studio::of(1);
    let said = s.does(&[fader(0, 0.0)]);
    assert_eq!(s.gain(0), -100.0);
    assert!(!said.iter().any(|m| m[0] == 0xE0), "not while it is moved");
    let mut after = Vec::new();
    for _ in 0..40 {
        after.extend(s.tick());
    }
    assert_eq!(after.iter().filter(|m| m[0] == 0xE0).count(), 1, "and once after");
}

#[test]
fn eight_strips_go_along_the_tracks() {
    let mut s = Studio::of(11);
    let said = s.press(button::BANK_RIGHT);
    assert_eq!(text(&said, 0), Some("Track4".into()), "no further than there are tracks");
    s.press(button::SOLO + 7);
    assert!(s.session.document().track(s.tracks[10]).unwrap().solo);
    s.press(button::BANK_LEFT);
    s.press(button::STRIP_RIGHT);
    s.press(button::ARM);
    assert!(s.session.document().track(s.tracks[1]).unwrap().arm);
    // A track that is gone to from here is brought into sight.
    s.press(button::SELECT);
    for _ in 0..9 {
        s.press(button::DOWN);
    }
    assert_eq!(s.driver.edit.selection.track(), Some(s.tracks[10]));
    assert!(s.does(&[]).is_empty(), "nothing is said that is there already");
    s.press(button::MUTE + 7);
    assert!(s.session.document().track(s.tracks[10]).unwrap().mute);
}

#[test]
fn the_dials_are_for_what_was_asked_for() {
    let mut s = Studio::of(2);
    let pan = |s: &Studio| s.session.document().track(s.tracks[0]).unwrap().pan;
    let said = s.does(&[[0xB0, 16, 0x45]]);
    assert!((pan(&s) + 0.1).abs() < 1e-6, "{}", pan(&s));
    assert_eq!(text(&said, 56), Some("L10".into()));
    s.press(button::DIAL);
    assert_eq!(pan(&s), 0.0);

    // A plugin, found by way of the track it is on.
    let (id, processor) = (s.tracks[0], s.session.ids().processor());
    s.session.edit(PluginCommand::Insert {
        track: id,
        slot: PluginSlot::Fx(0),
        id: processor,
        plugin: PluginRef::Builtin(BuiltinId::Gain),
    });
    s.press(button::SELECT);
    let said = s.press(button::PLUGIN);
    assert_eq!(text(&said, 56), Some("Gain".into()), "{said:?}");
    s.press(button::DIAL);
    assert_eq!(s.driver.surface.dials, Dials::Plugin(processor, 0));
    let read = |s: &Studio| {
        let p = s.session.document().track(id).unwrap().fx[0].clone();
        p.params.first().map(|(_, v)| *v)
    };
    let was = read(&s);
    s.does(&[[0xB0, 16, 0x4A]]);
    assert_ne!(read(&s), was);
    // Turned over, the fader has it.
    s.press(button::FLIP);
    s.does(&[finger(0, true), fader(0, 1.0), finger(0, false)]);
    let most = f64::from(s.session.params(processor)[0].max);
    assert_eq!(read(&s), Some(most));
    assert_eq!(s.gain(0), 0.0);
}

#[test]
fn a_ride_moves_the_fader_and_a_hand_moves_the_ride() {
    let mut s = Studio::of(1);
    let (track, lane) = (s.tracks[0], s.session.ids().lane());
    let target = AutomationTarget::TrackGain;
    s.session.edit(AutomationCommand::AddLane { track, lane, target, default: 0.0, scale: None });
    for (at, value) in [(0, -20.0), (8, -20.0)] {
        let at = MusicalTime::from_beats(f64::from(at));
        s.session.edit(AutomationCommand::SetPoint { track, lane, at, value, interp: Interp::Linear, tension: 0.0 });
    }
    assert!(s.tick().iter().any(|m| m[0] == 0xE0), "it goes where the lane is");
    s.does(&[finger(0, true), fader(0, target.travel(-10.0) as f32), finger(0, false)]);
    let t = s.session.document().track(track).unwrap();
    let reads = t.reads(target, MusicalTime::ZERO).unwrap().0;
    assert!((reads + 10.0).abs() < 0.1, "{reads}");
    s.press(button::SELECT);
    let said = s.press(button::TOUCH);
    assert_eq!(s.session.document().track(track).unwrap().lanes.iter().next().unwrap().mode, AutoMode::Touch);
    assert!(said.contains(&vec![0x90, button::TOUCH, 127]));
}

#[test]
fn the_keys_of_the_transport_and_the_clock() {
    let mut s = Studio::of(1);
    let said = s.press(button::FORWARD);
    assert_eq!(s.session.transient().playhead, MusicalTime::from_beats(4.0));
    // Bar 2, from the right of the three digits.
    assert!(said.contains(&vec![0xB0, 71, b'2' | 0x40]), "{said:?}");
    s.press(button::REWIND);
    assert_eq!(s.session.transient().playhead, MusicalTime::ZERO);
    assert!(s.press(button::PLAY).contains(&vec![0x90, button::PLAY, 127]));
    assert!(s.session.transient().playing);
    s.press(button::STOP);
    assert!(!s.session.transient().playing);
    s.press(button::CYCLE);
    s.press(button::CLICK);
    assert!(s.session.prefs().metronome);
    // Undo with Shift is Redo.
    s.press(button::SOLO);
    s.press(button::UNDO);
    let solo = |s: &Studio| s.session.document().track(s.tracks[0]).unwrap().solo;
    assert!(!solo(&s));
    s.does(&[[0x90, button::SHIFT, 127], [0x90, button::UNDO, 127], [0x90, button::SHIFT, 0]]);
    assert!(solo(&s));
}

#[test]
fn a_box_that_is_taken_away_goes_dark() {
    let mut s = Studio::of(1);
    s.shelf.said.borrow_mut().clear();
    s.driver.surface.boxes.set(&[]);
    let said = s.shelf.said.borrow().clone();
    assert!(said.contains(&vec![0xE0, 0, 0]) && said.contains(&vec![0x90, button::STOP, 0]), "{said:?}");
    assert!(!s.driver.surface.boxes.any());
}
