//! **A SoundFont in the browser and over a sampler**, by hand: gone into, heard,
//! dragged out a piece at a time, unpacked, and asked which of it is meant.
//! With a small bank written here.

use applause_studio_shared as _;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use applause_edit::action::Request;
use applause_model::clip::AudioSource;
use applause_model::ids::{ProcessorId, TrackId};
use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
use applause_model::track::{Track, TrackKind};
use applause_session::banks::testing::{small, Bank};
use applause_session::banks::{self, Inside};
use applause_session::sampler::map::Map;
use applause_session::samples::Place;
use applause_session::soundfont::param::PRESET;
use applause_session::{Player, Sound, Stage};
use applause_studio::fixture::Shape;
use applause_studio::gallery::View;
use applause_studio::settings::Folder;
use applause_studio::sidebar::Tab;
use applause_studio::theme::Theme;
use applause_studio::{app, faces, App, Intent};
use egui::{pos2, vec2, Key, Pos2, Vec2};
use egui_kittest::{kittest::Queryable, Harness, SnapshotResults};

const SAMPLER: ProcessorId = ProcessorId(9_000);
const KEYS: TrackId = TrackId(9_001);

struct Rig {
    h: Harness<'static, App>,
    player: Player,
    dir: tempfile::TempDir,
    bank: PathBuf,
}

/// The demo project with a sampler of its own, and the browser at `tab` in a
/// folder that has a bank and a recording in it.
fn app_at(tab: Tab, dir: &Path, bank: &Bank) -> App {
    let samples = dir.join("samples");
    std::fs::create_dir_all(&samples).unwrap();
    bank.write(&samples.join("Small.sf2")).unwrap();
    let mut app = App::demo(Shape::demo());
    app.session.set_unpacked_dir(Some(dir.join("unpacked")));
    app.session.edit_all([
        applause_model::track::TrackCommand::Add {
            id: KEYS,
            kind: TrackKind::Midi,
            name: "Sampled".into(),
        }
        .into(),
        applause_model::Command::from(PluginCommand::Insert {
            track: KEYS,
            slot: PluginSlot::Instrument,
            id: SAMPLER,
            plugin: PluginRef::Builtin(BuiltinId::Sampler),
        }),
    ]);
    let folders = &mut app.settings.folders;
    folders.set(Folder::Imports, Some(samples.clone()));
    app.mixer = false;
    app.freeze_meters = true;
    app.sidebar.open = true;
    app.sidebar.turn_to(tab);
    if tab == Tab::Files {
        app.sidebar.go(samples);
    }
    app
}

impl Rig {
    fn new(tab: Tab) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app_at(tab, dir.path(), &small());
        let cfg = *app.session.config();
        let (player, _) = app.session.open_device_by_hand(cfg);
        let h = Harness::builder()
            .with_size(vec2(1280.0, 860.0))
            .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
        app::setup(&h.ctx);
        let bank = dir.path().join("samples/Small.sf2");
        let mut rig = Rig {
            h,
            player,
            dir,
            bank,
        };
        rig.until("listed", |r| {
            r.is_there("Small/") || r.is_there("Small.sf2/")
        });
        rig
    }

    /// The same, with the bank open.
    fn inside(tab: Tab) -> Self {
        let mut r = Self::new(tab);
        let name = if tab == Tab::Files {
            "Small.sf2/"
        } else {
            "Small/"
        };
        r.click(name);
        r.until("inside", |r| r.is_there("Browse Kick.wav"));
        r
    }

    fn until(&mut self, what: &str, is: impl Fn(&mut Rig) -> bool) {
        let give_up = Instant::now() + Duration::from_secs(20);
        while Instant::now() < give_up {
            self.h.step();
            if is(self) {
                self.h.run_steps(2);
                return;
            }
            self.hear(4);
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("never {what}: {}", self.h.state().status);
    }

    fn hear(&mut self, blocks: usize) -> f32 {
        let mut out = vec![0.0f32; 512];
        let mut peak = 0.0f32;
        for _ in 0..blocks {
            self.player.play(&mut out, 2, 48_000.0);
            peak = out.iter().fold(peak, |m, s| m.max(s.abs()));
        }
        peak
    }

    fn is_there(&self, label: &str) -> bool {
        self.h.query_by_label(label).is_some()
    }

    fn at(&self, label: &str) -> Pos2 {
        self.h.get_by_label(label).rect().center()
    }

    fn click(&mut self, label: &str) {
        let at = self.at(label);
        self.press(at);
        // Past the time that would make the next one a double-click.
        self.h.run_steps(3);
    }

    fn press(&mut self, at: Pos2) {
        self.h.hover_at(at);
        self.h.step();
        self.h.drag_at(at);
        self.h.step();
        self.h.drop_at(at);
        self.h.step();
    }

    fn press_twice(&mut self, at: Pos2) {
        self.h.hover_at(at);
        self.h.step();
        for pressed in [true, false, true, false] {
            self.h.input_mut().events.push(egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
        }
        self.h.run_steps(3);
    }

    fn drag(&mut self, label: &str, to: Pos2) {
        self.pull(self.at(label), to);
    }

    fn pull(&mut self, from: Pos2, to: Pos2) {
        self.h.hover_at(from);
        self.h.step();
        self.h.drag_at(from);
        self.h.step();
        self.h.hover_at(from + vec2(20.0, 10.0));
        self.h.step();
        self.h.hover_at(to);
        self.h.run_steps(2);
        self.h.drop_at(to);
        self.h.run_steps(3);
    }

    fn key(&mut self, key: Key) {
        self.h.key_press(key);
        self.h.run_steps(2);
    }

    fn heard(&self) -> Option<Sound> {
        let now = self.h.state().session.previewing()?;
        (!matches!(now.stage, Stage::Failed(_))).then_some(now.sound)
    }

    fn within(&self, what: Inside, name: &str) -> PathBuf {
        banks::place(&self.bank, what, name)
    }

    fn track(&self, id: TrackId) -> &Track {
        self.h.state().session.document().track(id).unwrap()
    }

    /// The first track of a kind, and a place on its timeline.
    fn lane(&self, kind: TrackKind) -> (TrackId, Pos2) {
        let tracks = &self.h.state().session.document().tracks;
        let track = tracks.iter().find(|t| t.kind == kind).unwrap();
        let header = format!("Track {}", track.name);
        let header = self.h.get_by_label(&header).rect();
        (track.id, pos2(header.max.x + 300.0, header.center().y))
    }

    /// The sampler's window, open and moved off the browser, and the middle of it.
    fn sampler(&mut self) -> Pos2 {
        self.h.state_mut().editors.push(SAMPLER);
        self.h.run_steps(4);
        let face = faces::place(&self.h.ctx, SAMPLER).expect("its window");
        // Above the strip that every plugin's window has over its face.
        let title = face.center_top() - vec2(150.0, 75.0);
        self.pull(title, title + vec2(350.0, 0.0));
        let face = faces::place(&self.h.ctx, SAMPLER).expect("its window");
        face.center() + vec2(0.0, 40.0)
    }

    fn map(&self) -> Option<Map> {
        let sampler = self.track(KEYS).instrument.as_ref()?;
        Map::from_bytes(sampler.state.as_deref()?)
    }
}

#[test]
fn a_bank_is_gone_into_like_a_folder_and_left_again() {
    for tab in [Tab::Files, Tab::Samples] {
        let mut r = Rig::inside(tab);
        for name in [
            "String Ensemble",
            "Small Kit",
            "Cello C3.wav",
            "Violin A4.wav",
        ] {
            assert!(r.is_there(&format!("Browse {name}")), "{name}");
        }
        assert!(!r.is_there("Small/") && !r.is_there("Small.sf2/"));
        r.click("Instruments");
        assert!(r.is_there("Browse Solo Violin") && !r.is_there("Browse Kick.wav"));
        r.click("All");
        assert!(r.is_there("Browse Kick.wav"));
        r.click("..");
        r.until("outside", |r| {
            r.is_there("Small/") || r.is_there("Small.sf2/")
        });
        assert!(!r.is_there("Browse Kick.wav"));
    }
}

#[test]
fn the_search_finds_what_is_in_the_open_bank_by_name_and_by_key() {
    for tab in [Tab::Files, Tab::Samples] {
        let mut r = Rig::inside(tab);
        for (words, found) in [("cell", "Cello C3.wav"), ("a4", "Violin A4.wav")] {
            r.h.state_mut().sidebar.search = words.into();
            r.until("found", |r| !r.is_there("Browse Small Kit"));
            assert!(r.is_there(&format!("Browse {found}")), "{words}");
            assert!(!r.is_there("Browse Kick.wav"));
        }
    }
}

#[test]
fn a_bank_that_cannot_be_read_says_so_where_it_was_opened() {
    for tab in [Tab::Files, Tab::Samples] {
        let mut r = Rig::new(tab);
        std::fs::write(&r.bank, b"RIFF and nothing more").unwrap();
        r.click(if tab == Tab::Files {
            "Small.sf2/"
        } else {
            "Small/"
        });
        r.until("said", |r| {
            r.h.query_by_label_contains("Small.sf2: ").is_some()
        });
    }
}

#[test]
fn a_click_on_an_instrument_or_a_sample_is_heard() {
    let mut r = Rig::inside(Tab::Files);
    let cello = Sound::Audio(r.within(Inside::Sound(0), "Cello C3"));
    r.click("Browse Cello C3.wav");
    assert_eq!(r.heard(), Some(cello));
    r.until("heard", |r| r.hear(8) > 0.05);
    let violin = Sound::Instrument(r.within(Inside::Instrument(40), "Solo Violin"));
    r.click("Browse Solo Violin");
    assert_eq!(r.heard(), Some(violin));
    r.until("heard", |r| r.hear(8) > 0.05);
    r.click("Browse Solo Violin");
    r.hear(16);
    assert_eq!(r.heard(), None, "and a second one stops it");
}

#[test]
fn a_sample_is_dragged_onto_an_audio_track_and_is_a_file_of_its_own() {
    let mut r = Rig::inside(Tab::Samples);
    let (audio, at) = r.lane(TrackKind::Audio);
    let before = r.track(audio).audio_clips.len();
    r.drag("Browse Cello C3.wav", at);
    let clips = &r.track(audio).audio_clips;
    assert_eq!(clips.len(), before + 1);
    let file = r.dir.path().join("unpacked/Small/Cello C3.wav");
    let is = |c: &applause_model::clip::AudioClip| c.source == AudioSource::File(file.clone());
    assert!(clips.iter().any(is), "{clips:?}");
    assert!(file.is_file());
}

#[test]
fn an_instrument_is_dragged_onto_a_midi_track_and_a_bank_still_is() {
    let mut r = Rig::inside(Tab::Files);
    let (keys, at) = r.lane(TrackKind::Midi);
    r.drag("Browse Solo Violin", at);
    let player = r.track(keys).instrument.clone().unwrap();
    assert_eq!(player.plugin, PluginRef::soundfont(&r.bank));
    assert_eq!(player.params, [(PRESET, 40.0)]);

    r.h.state_mut().dispatch(vec![Intent::act("edit.undo")]);
    r.h.run_steps(3);
    assert_ne!(r.track(keys).instrument.clone().unwrap(), player);
    r.click("..");
    r.until("outside", |r| r.is_there("Small.sf2/"));
    r.drag("Small.sf2/", at);
    let player = r.track(keys).instrument.clone().unwrap();
    assert_eq!(player.plugin, PluginRef::soundfont(&r.bank));
    assert!(player.params.is_empty(), "at its first instrument");
}

#[test]
fn a_double_click_on_an_instrument_plays_it_on_the_selected_track() {
    let mut r = Rig::inside(Tab::Samples);
    let (keys, _) = r.lane(TrackKind::Midi);
    let selection = &mut r.h.state_mut().driver.edit.selection;
    selection.select_track(keys);
    r.press_twice(r.at("Browse Small Kit"));
    let player = r.track(keys).instrument.clone().unwrap();
    assert_eq!(player.plugin, PluginRef::soundfont(&r.bank));
    assert_eq!(player.params, [(PRESET, 16_384.0)]);
    assert_eq!(r.heard(), None);
}

#[test]
fn a_bank_can_be_starred_and_is_then_one_click_away() {
    let mut r = Rig::new(Tab::Samples);
    let bank = r.bank.clone();
    r.h.state_mut().settings.browsers.starred = vec![bank.clone()];
    r.until("looked for", |r| r.is_there("Starred folder Small.sf2"));
    r.click("Starred folder Small.sf2");
    r.until("inside", |r| r.is_there("Browse Kick.wav"));
    let place = &r.h.state().settings.browsers.samples;
    assert_eq!(place.dir, Some(bank));
}

#[test]
fn what_is_in_a_bank_is_let_go_of_over_a_sampler() {
    let mut r = Rig::inside(Tab::Samples);
    let at = r.sampler();
    r.drag("Browse String Ensemble", at);
    assert_eq!(r.map().unwrap().zones.len(), 2, "{}", r.h.state().status);
    assert!(r.h.state().picking.is_none(), "there is nothing to ask");
    r.h.state_mut().dispatch(vec![Intent::act("edit.undo")]);
    r.h.run_steps(3);
    r.drag("Browse Violin A4.wav", at);
    let map = r.map().unwrap();
    assert_eq!((map.zones.len(), map.zones[0].root), (1, 69));
}

/// The bank itself over a sampler, which asks what of it is meant.
fn asked() -> Rig {
    let mut r = Rig::new(Tab::Files);
    let at = r.sampler();
    r.drag("Small.sf2/", at);
    assert!(r.h.state().picking.is_some(), "{}", r.h.state().status);
    r
}

#[test]
fn a_bank_over_a_sampler_asks_what_of_it_and_a_search_and_enter_answer() {
    let mut r = asked();
    assert_eq!(r.map(), None, "nothing until then");
    r.h.event(egui::Event::Text("violin".into()));
    r.h.run_steps(2);
    let shown = |r: &Rig| -> Vec<String> {
        let picker = r.h.state().picking.as_ref().unwrap();
        picker.shown().into_iter().map(String::from).collect()
    };
    assert_eq!(shown(&r), ["Solo Violin", "Violin A4"]);
    r.key(Key::Enter);
    assert!(r.h.state().picking.is_none());
    let map = r.map().unwrap();
    assert_eq!((map.zones.len(), map.zones[0].root), (1, 69));
}

#[test]
fn in_that_window_a_click_is_heard_and_two_take_it() {
    let mut r = asked();
    let kit = "Browse Small Kit";
    r.click(kit);
    let sound = Sound::Instrument(r.within(Inside::Instrument(16_384), "Small Kit"));
    assert_eq!(r.heard(), Some(sound));
    r.until("heard", |r| r.hear(8) > 0.05);
    // Escape is for what is playing first, and then for the window.
    r.key(Key::Escape);
    r.hear(16);
    assert_eq!(r.heard(), None);
    assert!(r.h.state().picking.is_some());
    r.h.run_steps(30);
    let at = r.at(kit);
    r.press_twice(at);
    assert!(r.h.state().picking.is_none(), "{}", r.h.state().status);
    assert_eq!(r.map().unwrap().zones.len(), 2);
    assert_eq!(r.heard(), None);
}

#[test]
fn in_that_window_a_single_sample_can_be_taken_and_nothing_can() {
    let mut r = asked();
    r.click("Single samples");
    r.click("Browse Snare");
    r.click("Put It in the Sampler");
    assert_eq!(r.map().unwrap().zones.len(), 1);

    let before = r.track(KEYS).clone();
    let at = faces::place(&r.h.ctx, SAMPLER).unwrap().center();
    r.drag("Small.sf2/", at + Vec2::new(0.0, 40.0));
    assert!(r.h.state().picking.is_some());
    r.key(Key::Escape);
    assert!(r.h.state().picking.is_none());
    assert_eq!(*r.track(KEYS), before);
}

#[test]
fn all_the_samples_are_unpacked_into_a_folder_that_is_chosen() {
    let mut r = Rig::inside(Tab::Files);
    r.click("Unpack All Samples…");
    let files = r.h.state().files.as_ref().expect("which folder is asked");
    assert_eq!(files.dir(), r.dir.path().join("samples"));
    r.click("Unpack Here");
    r.until("unpacked", |r| {
        r.h.state().status.contains("recordings are in")
    });
    let folder = r.dir.path().join("samples/Small");
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 4);
    r.click("..");
    r.until("listed too", |r| {
        r.is_there("Small/") && r.is_there("Small.sf2/")
    });
}

/// A picture of the window with a bank open or asked about.
fn picture(
    seen: &mut SnapshotResults,
    name: &str,
    size: Vec2,
    tab: Tab,
    change: &dyn Fn(&mut App),
    then: &dyn Fn(&mut Rig),
) {
    let dir = tempfile::tempdir().unwrap();
    let mut a = app_at(tab, dir.path(), &small());
    change(&mut a);
    let cfg = *a.session.config();
    let (player, _) = a.session.open_device_by_hand(cfg);
    let h = Harness::builder()
        .with_size(size)
        .wgpu()
        .build_ui_state(|ui, app: &mut App| app.frame(ui), a);
    app::setup(&h.ctx);
    let bank = dir.path().join("samples/Small.sf2");
    let mut r = Rig {
        h,
        player,
        dir,
        bank,
    };
    r.until("listed", |r| {
        r.is_there("Small/") || r.is_there("Small.sf2/")
    });
    then(&mut r);
    settle(&mut r);
    r.h.snapshot(name);
    seen.extend(r.h.take_snapshot_results());
}

fn settle(r: &mut Rig) {
    let mut calm = 0;
    for _ in 0..4000 {
        r.h.step();
        let busy = r.h.state().sidebar.is_busy() || r.h.state().sidebar.shelves.stars.is_busy();
        calm = if busy { 0 } else { calm + 1 };
        if calm > 20 {
            return;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("never settled");
}

fn go_in(r: &mut Rig, name: &str) {
    r.click(name);
    r.until("inside", |r| r.is_there("Unpack All Samples…"));
}

#[test]
fn pictures_of_a_bank_in_the_browser() {
    let mut seen = SnapshotResults::new();
    let size = vec2(620.0, 460.0);
    picture(&mut seen, "banks-files", size, Tab::Files, &|_| {}, &|r| {
        go_in(r, "Small.sf2/");
        settle(r);
        r.h.hover_at(r.at("Browse Cello C3.wav"));
    });
    let light = |app: &mut App| {
        app.settings.theme = Theme::Light;
        app.settings.browsers.starred = vec![app
            .settings
            .folders
            .get(Folder::Imports)
            .unwrap()
            .join("Small.sf2")];
    };
    picture(
        &mut seen,
        "banks-samples-light",
        size,
        Tab::Samples,
        &light,
        &|r| {
            go_in(r, "Small/");
            settle(r);
            r.h.hover_at(r.at("Browse String Ensemble"));
        },
    );
    let narrow = |app: &mut App| {
        app.settings.window.browser_width = Some(170.0);
        app.settings.browsers.samples.view = View::Tiles;
    };
    picture(
        &mut seen,
        "banks-narrow",
        size,
        Tab::Samples,
        &narrow,
        &|r| go_in(r, "Small/"),
    );
    let starred = |app: &mut App| app.settings.browsers.starred = Vec::new();
    picture(
        &mut seen,
        "banks-outside",
        size,
        Tab::Samples,
        &starred,
        &|_| {},
    );
}

#[test]
fn pictures_of_the_window_that_asks_what_of_a_bank() {
    let mut seen = SnapshotResults::new();
    let ask = |r: &mut Rig| {
        r.sampler();
        let ask = Request::Sample {
            track: KEYS,
            paths: vec![r.bank.clone()],
            place: Place::Anew,
        };
        r.h.state_mut().dispatch(vec![Intent::Ask(ask)]);
        r.until("asked", |r| r.is_there("Put It in the Sampler"));
        let at = r.at("Browse String Ensemble");
        r.h.hover_at(at);
    };
    picture(
        &mut seen,
        "banks-picker",
        vec2(1100.0, 760.0),
        Tab::Files,
        &|_| {},
        &ask,
    );
    let light = |app: &mut App| app.settings.theme = Theme::Light;
    picture(
        &mut seen,
        "banks-picker-small",
        vec2(820.0, 520.0),
        Tab::Files,
        &light,
        &ask,
    );
}
