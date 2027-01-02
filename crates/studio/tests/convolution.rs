//! **The convolution reverb's window**: with a hand on the mouse, with a file
//! dropped on it, and what it looks like with sound in it.

mod rig;

use applause_studio_shared as _;

use std::path::Path;

use applause_model::ids::{ProcessorId, TrackId};
use applause_model::plugin::{BuiltinId, PluginCommand, PluginInstance, PluginRef, PluginSlot};
use applause_session::effects::convolution::params::{param as p, Values};
use applause_session::effects::convolution::spaces;
use applause_session::Player;
use applause_studio::sidebar::{Dragged, FileKind};
use applause_studio::theme::Theme;
use applause_studio::{app, App, Intent};
use egui::{vec2, PointerButton, Pos2, Vec2};
use egui_kittest::{kittest::Queryable, Harness};

use rig::{Rig, CHORDS, DRUMS};

const ID: ProcessorId = ProcessorId(900);

/// The mix, stopped, with the reverb's window open and a device to play to: the
/// response is worked out for one.
struct Window {
    h: Harness<'static, App>,
    player: Player,
}

fn number(name: &str) -> f32 {
    spaces::called(name).unwrap().number as f32
}

impl Window {
    fn new(sets: &[(u32, f32)]) -> Self {
        let mut a = App::mix();
        a.mixer = false;
        let track = TrackId(1);
        let slot = PluginSlot::Fx(a.session.document().track(track).unwrap().fx.len());
        a.session.edit(PluginCommand::Insert {
            track,
            slot,
            id: ID,
            plugin: PluginRef::Builtin(BuiltinId::Convolution),
        });
        for &(param, value) in sets {
            a.session.edit(PluginCommand::SetParam {
                track,
                slot,
                param,
                value: value.into(),
            });
        }
        a.editors.push(ID);
        let cfg = *a.session.config();
        let (player, _) = a.session.open_device_by_hand(cfg);
        let h = Harness::builder()
            .with_size(vec2(1100.0, 760.0))
            .build_ui_state(|ui, app: &mut App| app.frame(ui), a);
        app::setup(&h.ctx);
        let mut window = Self { h, player };
        window.settle();
        window
    }

    fn run(&mut self, frames: usize) {
        let mut out = [0.0f32; 1600];
        for _ in 0..frames {
            self.player.play(&mut out, 2, 48_000.0);
            self.h.step();
        }
    }

    /// Until what was asked for is there, and drawn.
    fn settle(&mut self) {
        self.run(4);
        for _ in 0..400 {
            let session = &self.h.state().session;
            if session.desk(ID).is_some_and(|d| d.waiting() == 0) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
            self.run(1);
        }
        self.run(8);
    }

    fn instance(&self) -> PluginInstance {
        let doc = self.h.state().session.document();
        doc.processor(ID).unwrap().clone()
    }

    fn value(&self, id: u32) -> f32 {
        let i = self.instance();
        let set = i.params.iter().find(|(p, _)| *p == id);
        set.map_or_else(|| Values::default().get(id), |(_, v)| *v as f32)
    }

    fn undo(&mut self) {
        self.h.state_mut().dispatch(vec![Intent::act("edit.undo")]);
        self.settle();
    }

    fn button(&mut self, at: Pos2, pressed: bool) {
        self.h.event(egui::Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        });
        self.run(2);
    }

    /// Take hold of what is called `name` and carry it so far.
    fn drag(&mut self, name: &str, by: Vec2) {
        let from = self.h.get_by_label(name).rect().center();
        self.h.event(egui::Event::PointerMoved(from));
        self.run(1);
        self.button(from, true);
        for part in [0.3, 0.7, 1.0] {
            self.h.event(egui::Event::PointerMoved(from + by * part));
            self.run(2);
        }
        self.button(from + by, false);
        self.settle();
    }

    fn click(&mut self, name: &str) {
        self.h.get_by_label(name).click();
        self.settle();
    }
}

#[test]
fn what_is_dragged_in_the_pictures_turns_the_knobs_and_is_one_thing_to_undo() {
    let mut w = Window::new(&[(p::SPACE, number("Medium Hall")), (p::PRE_DELAY, 40.0)]);
    let rest = Values::default();
    let before = |id: u32| match id {
        p::PRE_DELAY => 40.0,
        _ => rest.get(id),
    };
    for (name, by, moved) in [
        ("decay handle", vec2(-40.0, 0.0), &[(p::DECAY, -1.0)][..]),
        ("decay handle", vec2(40.0, 0.0), &[(p::DECAY, 1.0)]),
        ("pre-delay handle", vec2(20.0, 0.0), &[(p::PRE_DELAY, 1.0)]),
        ("start handle", vec2(30.0, 0.0), &[(p::START, 1.0)]),
        ("length handle", vec2(-80.0, 0.0), &[(p::LENGTH, -1.0)]),
        (
            "low handle",
            vec2(15.0, -15.0),
            &[(p::LOW, 1.0), (p::LOW_AT, 1.0)],
        ),
        (
            "high handle",
            vec2(-15.0, 15.0),
            &[(p::HIGH, -1.0), (p::HIGH_AT, -1.0)],
        ),
        ("low cut handle", vec2(40.0, 0.0), &[(p::LOW_CUT, 1.0)]),
        ("high cut handle", vec2(-40.0, 0.0), &[(p::HIGH_CUT, -1.0)]),
    ] {
        w.drag(name, by);
        for &(id, way) in moved {
            let (was, is) = (before(id), w.value(id));
            assert!((is - was) * way > 1e-3, "{name}: {id} from {was} to {is}");
        }
        w.undo();
        for &(id, _) in moved {
            assert_eq!(w.value(id), before(id), "{name}, undone");
        }
    }
}

#[test]
fn the_decay_goes_where_it_is_dragged() {
    let mut w = Window::new(&[(p::SPACE, number("Large Hall")), (p::LOW, 1.6)]);
    let at = |w: &Window| w.h.get_by_label("decay handle").rect().center();
    let from = at(&w);
    w.drag("decay handle", vec2(-30.0, 0.0));
    let off = at(&w) - from - vec2(-30.0, 0.0);
    // The picture may have become narrower meanwhile: then it is further on.
    assert!(off.x > -2.0 && off.y.abs() < 1.0, "{off:?} off");
}

#[test]
fn places_are_gone_through_one_by_one() {
    let mut w = Window::new(&[(p::SPACE, number("Small Hall"))]);
    w.click("Next place");
    assert_eq!(w.value(p::SPACE), number("Medium Hall"));
    w.click("Last place");
    w.click("Last place");
    assert_eq!(w.value(p::SPACE), number("Vocal Booth"));
}

/// A click and two echoes, in whole numbers of 16 bits.
fn echoes(path: &Path) {
    let mut x = vec![0i16; 24_000];
    (x[0], x[6_000], x[12_000]) = (26_000, 16_000, 10_000);
    let size = 2 * x.len() as u32;
    let mut out = b"RIFF".to_vec();
    out.extend((36 + size).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend([1u16, 1].iter().flat_map(|v| v.to_le_bytes()));
    out.extend([48_000u32, 96_000].iter().flat_map(|v| v.to_le_bytes()));
    out.extend([2u16, 16].iter().flat_map(|v| v.to_le_bytes()));
    out.extend(b"data");
    out.extend(size.to_le_bytes());
    out.extend(x.iter().flat_map(|v| v.to_le_bytes()));
    std::fs::write(path, out).unwrap();
}

#[test]
fn a_file_let_go_of_over_it_is_played_and_one_that_is_gone_is_missed() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("yard.wav");
    echoes(&path);
    let mut w = Window::new(&[]);
    let at = w.h.get_by_label("The response").rect().center();
    let what = Dragged::File {
        path: path.clone(),
        kind: FileKind::Audio,
    };
    w.h.event(egui::Event::PointerMoved(at));
    w.button(at, true);
    egui::DragAndDrop::set_payload(&w.h.ctx, what);
    w.run(2);
    assert!(w.instance().sounds.is_empty(), "it is only over it");
    w.button(at, false);
    w.settle();
    assert_eq!(w.instance().sounds.len(), 1);
    assert_eq!(w.value(p::SPACE), spaces::OWN as f32);
    let named = w.h.get_by_label("Which place").value();
    assert_eq!(named.as_deref(), Some("yard.wav"));
    w.undo();
    assert!(w.instance().sounds.is_empty());
    assert_eq!(w.value(p::SPACE), Values::default().get(p::SPACE));

    // One from another program is the same.
    let file = egui::DroppedFile {
        path: Some(path),
        ..Default::default()
    };
    w.h.input_mut().dropped_files.push(file);
    w.settle();
    assert_eq!(w.instance().sounds.len(), 1);

    // And its own button asks for one.
    w.click("Load an impulse response");
    assert!(w
        .h
        .state()
        .files
        .as_ref()
        .is_some_and(|f| f.sound == Some(ID)));
}

#[test]
fn the_window_with_sound_in_it() {
    let mut seen = egui_kittest::SnapshotResults::new();
    let hall = [
        (p::SPACE, number("Large Hall")),
        (p::PRE_DELAY, 60.0),
        (p::DECAY, 0.8),
        (p::LOW, 1.5),
        (p::HIGH, 0.5),
        (p::LOW_CUT, 90.0),
        (p::HIGH_CUT, 9_000.0),
        (p::MIX, 0.4),
    ];
    let spring = [(p::SPACE, number("Spring Tank")), (p::MIX, 0.5)];
    let missing = [(p::SPACE, spaces::OWN as f32), (p::MIX, 0.5)];
    for (name, theme, track, sets) in [
        ("face-convolution-dark", Theme::Dark, CHORDS, &hall[..]),
        ("face-convolution-light", Theme::Light, CHORDS, &hall[..]),
        (
            "face-convolution-spring-dark",
            Theme::Dark,
            DRUMS,
            &spring[..],
        ),
        (
            "face-convolution-no-file-dark",
            Theme::Dark,
            DRUMS,
            &missing[..],
        ),
    ] {
        let mut rig = Rig::new(track, BuiltinId::Convolution, sets, theme);
        // The response is worked out on a thread of its own: not heard until it is
        // there, which on a busy machine is some way into the song.
        // So many frames whenever it comes, as the picture is of one moment.
        for _ in 0..60 {
            rig.run(1.0 / 60.0);
            let session = &rig.h.state().session;
            if session.desk(rig.processor).is_none_or(|d| d.waiting() > 0) {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        }
        rig.play(2.6);
        rig.picture();
        // The mark of what is heard now can be a reading further on or back, by when
        // that thread looked in: no more than its own size may differ.
        let but_the_mark = egui_kittest::SnapshotOptions::new().failed_pixel_count_threshold(420);
        seen.add(rig.h.try_snapshot_options(name, &but_the_mark));
    }
}
