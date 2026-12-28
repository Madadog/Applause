//! **The library of loops, by mouse**: found, heard with the song, changed
//! while it plays, put in the song and changed there.
//!
//! The device is one driven by hand, so what is said to be heard is.

use applause_studio_shared as _;

use std::time::{Duration, Instant};

use applause_edit::loops::cast::{preset, rows};
use applause_edit::loops::{Chair, Kind};
use applause_model::ids::{ClipId, ProcessorId, TrackId};
use applause_model::plugin::{PluginInstance, PluginRef};
use applause_model::track::{TrackCommand, TrackKind};
use applause_session::{Player, Sound, Stage};
use applause_studio::faces::presets::current;
use applause_studio::gallery::View;
use applause_studio::intent::Intent;
use applause_studio::loops::{Ask, Shown};
use applause_studio::sidebar::{Onto, Tab};
use applause_studio::App;
use applause_time::MusicalTime;
use egui::accesskit::Role;
use egui::{pos2, vec2, Pos2};
use egui_kittest::{kittest::Queryable, Harness};

struct Rig {
    h: Harness<'static, App>,
    player: Player,
}

impl Rig {
    /// An empty song, and the library open beside it.
    fn new() -> Self {
        Self::with(App::new())
    }

    fn with(mut app: App) -> Self {
        let cfg = *app.session.config();
        let (player, _) = app.session.open_device_by_hand(cfg);
        let mut h = Harness::builder()
            .with_size(vec2(1440.0, 900.0))
            .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
        h.state_mut().sidebar.open = true;
        h.state_mut().sidebar.turn_to(Tab::Loops);
        h.run_steps(3);
        Rig { h, player }
    }

    fn act(&mut self, id: &'static str) {
        self.h.state_mut().dispatch(vec![Intent::act(id)]);
        self.h.run_steps(2);
    }

    fn ask(&mut self, ask: Ask) {
        self.h.state_mut().dispatch(vec![Intent::Loop(ask)]);
        self.h.run_steps(2);
    }

    /// `blocks` of the device's output, and the loudest of it.
    fn hear(&mut self, blocks: usize) -> f32 {
        let mut out = vec![0.0f32; 512];
        let mut peak = 0.0f32;
        for _ in 0..blocks {
            self.player.play(&mut out, 2, 48_000.0);
            peak = out.iter().fold(peak, |m, s| m.max(s.abs()));
        }
        peak
    }

    /// What is being heard of the library, once it has begun.
    fn playing(&mut self) -> Option<String> {
        let give_up = Instant::now() + Duration::from_secs(20);
        while Instant::now() < give_up {
            self.h.step();
            self.hear(4);
            let now = self.h.state().session.previewing()?;
            match (now.stage, now.sound) {
                (Stage::Playing, Sound::Band(b)) => return Some(b.name.to_string()),
                (Stage::Failed(why), _) => panic!("{why}"),
                _ => std::thread::sleep(Duration::from_millis(1)),
            }
        }
        panic!("it never began");
    }

    fn row(&self, name: &str) -> Pos2 {
        let label = format!("Browse {name}");
        let row = self.h.get_by_label(&label);
        row.rect().center()
    }

    /// Part of the way along a knob.
    fn knob(&self, name: &str, along: f32) -> Pos2 {
        let knob = self.h.get_by_role_and_label(Role::Slider, name).rect();
        pos2(knob.left() + knob.width() * along, knob.center().y)
    }

    fn at(&self, label: &str) -> Pos2 {
        self.h.get_by_label(label).rect().center()
    }

    fn click(&mut self, at: Pos2) {
        self.h.hover_at(at);
        self.h.step();
        self.h.drag_at(at);
        self.h.step();
        self.h.drop_at(at);
        self.h.step();
        self.h.run_steps(3);
    }

    fn press(&mut self, label: &str) {
        self.click(self.at(label));
    }

    fn double_click(&mut self, at: Pos2) {
        self.h.hover_at(at);
        self.h.step();
        for pressed in [true, false, true, false] {
            let button = egui::PointerButton::Primary;
            self.h.input_mut().events.push(egui::Event::PointerButton {
                pos: at,
                button,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
        }
        self.h.run_steps(3);
    }

    fn drag(&mut self, from: Pos2, to: Pos2) {
        self.h.hover_at(from);
        self.h.step();
        self.h.drag_at(from);
        self.h.step();
        for i in 1..=4 {
            self.h.hover_at(from + (to - from) * (i as f32 / 4.0));
            self.h.step();
        }
        self.h.drop_at(to);
        self.h.run_steps(3);
    }

    fn search(&mut self, text: &str) {
        self.h.state_mut().sidebar.search = text.into();
        self.h.run_steps(2);
    }

    fn shown(&self) -> Vec<String> {
        self.h.state().sidebar.loops.shown()
    }

    /// The clips in the song that came from the library: whose, where and how
    /// many notes.
    fn made(&self) -> Vec<(TrackId, ClipId, String, usize)> {
        let doc = self.h.state().session.document();
        (doc.tracks.iter())
            .flat_map(|t| t.clips.iter().map(move |c| (t, c)))
            .filter(|(_, c)| c.made.is_some())
            .map(|(t, c)| (t.id, c.id, t.name.clone(), c.notes.len()))
            .collect()
    }

    fn status(&self) -> &str {
        &self.h.state().status
    }
}

#[test]
fn everything_is_listed_and_a_kind_a_genre_a_word_and_a_star_narrow_it() {
    let mut r = Rig::new();
    // Two that make something, and the library.
    assert_eq!(r.shown().len(), 545);
    r.press("Bass");
    assert_eq!(r.shown().len(), 147);
    r.search("walk");
    let walks = r.shown();
    assert!(walks.len() > 3 && walks.len() < 40, "{walks:?}");
    r.search("");
    r.h.state_mut().settings.browsers.loops.family = Some("Country".into());
    r.h.run_steps(2);
    let country = r.shown();
    assert!(country.contains(&"Root-fifth Two-beat".to_string()));
    assert!(country.len() < 30, "{country:?}");
    // A genre that the next kind has none of is not looked for there.
    r.h.state_mut().settings.browsers.loops.shown = Shown::All;
    r.h.state_mut().settings.browsers.loops.family = None;
    r.h.run_steps(2);
    let at = r.h.get_by_label("Browse Punk");
    let star = pos2(at.rect().right() - 9.0, at.rect().center().y);
    r.click(star);
    assert_eq!(r.h.state().settings.browsers.loops.starred.len(), 1);
    r.press("Only the starred");
    assert_eq!(r.shown(), ["Punk"]);
}

#[test]
fn a_click_plays_it_and_another_stops_it_and_nothing_is_in_the_song() {
    let mut r = Rig::new();
    r.click(r.row("Straight Eighths"));
    assert_eq!(r.playing().as_deref(), Some("rock/eighths"));
    assert!(r.hear(200) > 0.05);
    r.h.step();
    r.click(r.row("Punk"));
    assert_eq!(r.playing().as_deref(), Some("rock/punk"));
    r.click(r.row("Punk"));
    assert!(r.h.state().session.previewing().is_none());
    assert!(r.made().is_empty() && r.h.state().session.document().tracks.is_empty());
}

#[test]
fn a_knob_turned_while_it_plays_is_heard_without_starting_again() {
    let mut r = Rig::new();
    r.ask(Ask::Edit("bass/walking".into()));
    r.press("Play");
    let id = r.playing().unwrap();
    assert_eq!(id, "bass/walking");
    let was = r.h.state().session.previewing().unwrap().position;
    r.drag(r.knob("Swing", 0.9), r.knob("Swing", 0.1));
    let e = r.h.state().sidebar.loops.editing.as_ref().unwrap();
    assert!(e.is_changed(), "{:?}", e.recipe.knobs);
    assert_eq!(r.playing().as_deref(), Some("bass/walking"));
    let now = r.h.state().session.previewing().unwrap().position;
    assert!(now >= was, "it went on from where it was: {was} to {now}");
    // As it comes, again.
    r.press("Back to Preset");
    let e = r.h.state().sidebar.loops.editing.as_ref().unwrap();
    assert!(!e.recipe.is_changed());
}

#[test]
fn a_double_click_puts_it_at_the_playhead_in_one_step_and_stops_hearing_it() {
    let mut r = Rig::new();
    r.h.state_mut().settings.browsers.loops.shown = Shown::Bands;
    r.h.run_steps(2);
    r.double_click(r.row("Straight Rock"));
    let made = r.made();
    assert_eq!(made.len(), 3, "{made:?}, {}", r.status());
    assert!(made.iter().all(|m| m.3 > 8), "{made:?}");
    let doc = r.h.state().session.document();
    assert!(doc.tracks.iter().all(|t| t.instrument.is_some()));
    assert!(r.h.state().session.previewing().is_none());
    r.act("edit.undo");
    assert!(r.h.state().session.document().tracks.is_empty());
    assert!(
        r.h.state_mut().session.undo().is_empty(),
        "that was all of it"
    );
}

/// What a loop is played on is a preset like any other, by its name on the
/// instrument, and what the player does with the wheel is a lane to look at and
/// to draw on. All of it is taken back with the loop.
#[test]
fn an_organ_arrives_with_its_preset_and_with_its_wheel_in_a_lane() {
    let mut r = Rig::new();
    r.h.state_mut().settings.browsers.loops.shown = Shown::Chords;
    r.search("Held Organ");
    r.double_click(r.row("Held Organ"));
    let doc = r.h.state().session.document();
    let t = &doc.tracks[0];
    assert_eq!(current(t.instrument.as_ref().unwrap()), Some("Ballad"));
    let up = t.lanes[0].curve.points().iter().filter(|p| p.value > 100.0);
    assert!(up.count() > 0);
    // Open under the clip already, so that this closes it.
    r.act("view.toggle-automation");
    assert_eq!(r.status(), "Automation lanes hidden");
    r.act("edit.undo");
    assert!(r.h.state().session.document().tracks.is_empty());
}

/// None is altered, so there is not one that the instrument has no name for.
#[test]
fn everything_a_loop_is_played_on_is_named_by_its_instrument() {
    for (id, on, name, _) in rows() {
        let sets = preset(*on, name).unwrap().0;
        let params = sets.iter().map(|&(p, v)| (p, f64::from(v)));
        let mut played = PluginInstance::new(ProcessorId(1), PluginRef::Builtin(*on));
        played.params = params.collect();
        assert_eq!(current(&played), Some(*name), "{id}");
    }
}

#[test]
fn it_fills_the_loop_region_if_there_is_one() {
    let mut r = Rig::new();
    let bar = 7680i64;
    let set = applause_model::transport::TransportCommand::SetLoop {
        start: MusicalTime(bar),
        end: MusicalTime(bar * 4),
    };
    r.h.state_mut().session.edit(set);
    r.click(r.row("Punk"));
    r.act("loops.insert");
    let (t, c, ..) = r.made()[0];
    let doc = r.h.state().session.document();
    let clip = applause_edit::loops::place::find(doc, t, c).unwrap();
    assert_eq!((clip.start.0, clip.len.0), (bar, bar * 3));
}

#[test]
fn it_is_dragged_to_a_track_that_can_play_it_or_to_the_space_under_them() {
    let mut r = Rig::new();
    let (keys, audio) = {
        let s = &mut r.h.state_mut().session;
        let (keys, audio) = (s.ids().track(), s.ids().track());
        for (id, kind, name) in [
            (keys, TrackKind::Midi, "Synth"),
            (audio, TrackKind::Audio, "Voice"),
        ] {
            let name = name.into();
            s.edit(TrackCommand::Add { id, kind, name });
        }
        (keys, audio)
    };
    r.h.state_mut().settings.browsers.loops.shown = Shown::Bass;
    r.h.run_steps(2);
    let (synth, voice) = (pos2(760.0, 150.0), pos2(760.0, 215.0));
    r.drag(r.row("Root-fifth Two-beat"), voice);
    assert!(r.made().is_empty(), "{audio:?} has no notes");
    r.drag(r.row("Root-fifth Two-beat"), synth);
    let made = r.made();
    assert_eq!(made.len(), 1, "{}", r.status());
    assert_eq!(made[0].0, keys);
    // Wherever in a bar it was let go, it begins on the bar.
    let doc = r.h.state().session.document();
    let clip = &doc.track(keys).unwrap().clips[0];
    assert_eq!(clip.start.0 % 7680, 0);

    r.drag(r.row("Straight Fours"), pos2(760.0, voice.y + 160.0));
    let tracks = &r.h.state().session.document().tracks;
    assert_eq!(tracks.len(), 3, "{}", r.status());
    assert!(tracks[2].instrument.is_some());

    // Drums do not go on a bass.
    r.h.state_mut().settings.browsers.loops.shown = Shown::Drums;
    r.h.run_steps(2);
    r.drag(r.row("Straight Eighths"), synth);
    assert_eq!(r.made().len(), 2);
    assert!(r.status().contains("not a drum track"), "{}", r.status());
}

#[test]
fn the_drums_are_ticked_and_dragged_out_one_at_a_time() {
    let mut r = Rig::new();
    r.ask(Ask::Edit("rock/eighths".into()));
    r.press("Play Closed Hat");
    let without = |r: &Rig| {
        let e = r.h.state().sidebar.loops.editing.as_ref().unwrap();
        e.recipe.without.len()
    };
    assert_eq!(without(&r), 1);
    r.press("Play Closed Hat");
    assert_eq!(without(&r), 0);
    r.drag(r.at("Play Kick"), pos2(1300.0, 420.0));
    let made = r.made();
    assert_eq!(made.len(), 1, "{}", r.status());
    let doc = r.h.state().session.document();
    let notes = &doc.tracks[0].clips[0].notes;
    let kick = notes[0].pitch;
    assert!(!notes.is_empty() && notes.iter().all(|n| n.pitch == kick));
}

#[test]
fn a_track_for_each_drum_is_still_one_step() {
    let mut r = Rig::new();
    r.click(r.row("Straight Eighths"));
    r.act("loops.insert-apart");
    let n = r.h.state().session.document().tracks.len();
    assert!(n > 4, "{n}: {}", r.status());
    r.act("edit.undo");
    assert!(r.h.state().session.document().tracks.is_empty());
}

#[test]
fn a_part_of_the_song_form_is_chosen_heard_and_arranged() {
    let mut r = Rig::new();
    r.ask(Ask::Edit("rock/eighths".into()));
    r.press("Bridge 1");
    r.act("loops.insert");
    let len = |r: &Rig, i: usize| {
        let (t, c, ..) = r.made()[i];
        let doc = r.h.state().session.document();
        applause_edit::loops::place::find(doc, t, c).unwrap().len.0 / 7680
    };
    let bridge = len(&r, 0);
    r.press("Arrange the loop");
    // "Main 8, Fill 1, Bridge 4, Main 8", and an intro and an outro if it has.
    r.act("loops.insert");
    assert!(len(&r, 0) > bridge && len(&r, 0) >= 21);
}

#[test]
fn a_clip_knows_its_loop_and_the_window_writes_it_again_one_step_to_a_drag() {
    let mut r = Rig::new();
    let found = applause_edit::loops::catalogue::search(Some(Kind::Bass), "root-fifth");
    r.ask(Ask::Edit(found[0].id.into()));
    r.act("loops.insert");
    r.h.state_mut().sidebar.loops.editing = None;
    r.h.run_steps(2);
    r.act("view.edit-loop");
    let notes = |r: &Rig| {
        let doc = r.h.state().session.document();
        doc.tracks[0].clips[0].notes.clone()
    };
    let was = notes(&r);
    let before = r.h.state().session.document().clone();
    r.drag(r.knob("Loosen", 0.1), r.knob("Loosen", 0.95));
    assert_ne!(notes(&r), was, "the fourths are loosened where they are");
    // The whole drag is one step, and the window goes back with the song.
    r.act("edit.undo");
    assert_eq!(r.h.state().session.document(), &before);
    let e = r.h.state().sidebar.loops.editing.as_ref().unwrap();
    assert!(!e.is_changed() && e.is_linked());
    // Gone with the clip.
    r.act("edit.undo");
    assert!(r.h.state().sidebar.loops.editing.is_none());
}

#[test]
fn a_whole_band_is_edited_together_and_one_of_them_by_name() {
    let mut r = Rig::new();
    r.h.state_mut().settings.browsers.loops.shown = Shown::Bands;
    r.h.run_steps(2);
    r.double_click(r.row("Straight Rock"));
    r.act("view.edit-loop");
    let before: Vec<usize> = r.made().iter().map(|m| m.3).collect();
    // Only the bass's knobs, and only the bass is written again.
    r.press("Bass's knobs");
    r.click(r.knob("Density", 0.05));
    let after: Vec<usize> = r.made().iter().map(|m| m.3).collect();
    assert_eq!((before[0], before[2]), (after[0], after[2]));
    assert_ne!(before[1], after[1]);
    let e = r.h.state().sidebar.loops.editing.as_ref().unwrap();
    assert!(e.recipe.params(Some(Chair::Bass)).get("density").is_some());
}

#[test]
fn a_version_of_ones_own_is_kept_listed_played_and_thrown_away() {
    let dir = tempfile::tempdir().unwrap();
    let mut r = Rig::new();
    let mine = &mut r.h.state_mut().sidebar.loops.mine;
    mine.keep_in(dir.path().join("loops"));
    r.ask(Ask::Edit("rock/punk".into()));
    r.press("Play Crash");
    r.ask(Ask::Keep("Faster".into()));
    r.press("Mine");
    assert_eq!(r.shown(), ["Faster"]);
    r.click(r.row("Faster"));
    assert_eq!(r.playing().as_deref(), Some("mine/Faster"));
    r.double_click(r.row("Faster"));
    let (t, c, ..) = r.made()[0];
    let doc = r.h.state().session.document();
    let clip = applause_edit::loops::place::find(doc, t, c).unwrap();
    // The clip has the recipe, and not a name this machine knows it by.
    let made = clip.made.as_ref().unwrap();
    assert_eq!(made.recipe.id, "rock/punk");
    assert_eq!(made.recipe.without.len(), 1);
    r.ask(Ask::Discard("Faster".into()));
    assert!(r.shown().is_empty());
}

#[test]
fn six_tabs_are_one_line_at_any_width_and_each_can_be_clicked() {
    for width in [160.0, 200.0, 240.0, 320.0] {
        let chosen = std::rc::Rc::new(std::cell::Cell::new(Tab::Loops));
        let tab = chosen.clone();
        let mut h = Harness::builder()
            .with_size(vec2(width, 60.0))
            .build_ui(move |ui| {
                let tabs = applause_studio::sidebar::Tab::ALL;
                if let Some(t) = applause_studio::sidebar_tabs::strip(ui, &tabs, tab.get()) {
                    tab.set(t);
                }
            });
        h.run_steps(2);
        for (_, name) in Tab::ALL {
            let mut right = 0.0f32;
            let mut tops = vec![];
            for (_, n) in Tab::ALL {
                let r = h.get_by_label(n).rect();
                assert!(
                    r.left() >= right - 0.5,
                    "{n} at {width} is on top of another"
                );
                assert!(r.width() >= 12.0, "{n} at {width}");
                right = r.right();
                tops.push(r.top());
            }
            assert!(right <= width + 0.5, "{right} of {width}");
            assert!(tops.iter().all(|t| *t == tops[0]));
            h.get_by_label(name).click();
            h.run_steps(2);
            let on = chosen.get();
            assert!(Tab::ALL.contains(&(on, name)), "{name} at {width}: {on:?}");
        }
    }
}

#[test]
fn another_project_in_front_closes_the_window_on_this_ones_clip() {
    let mut r = Rig::new();
    r.double_click(r.row("Punk"));
    r.act("view.edit-loop");
    assert!(r
        .h
        .state()
        .sidebar
        .loops
        .editing
        .as_ref()
        .unwrap()
        .is_linked());
    r.act("project.new-tab");
    assert!(r.h.state().sidebar.loops.editing.is_none());
    assert!(r.made().is_empty());
}

#[test]
fn what_is_chosen_over_is_what_is_heard_and_what_is_put_in() {
    let mut r = Rig::new();
    let key = applause_edit::loops::HOME;
    let blues = applause_edit::loops::PROGRESSIONS
        .iter()
        .find(|p| p.name.to_lowercase().contains("blues"))
        .unwrap();
    let over = applause_edit::loops::Changes::new(blues.id, key);
    r.h.state_mut().settings.browsers.loops.over = Some(over.clone());
    r.ask(Ask::Put {
        recipe: Box::new(applause_edit::loops::Recipe::new("bass/walking")),
        onto: Onto::Selected,
        apart: false,
    });
    let doc = r.h.state().session.document();
    let made = doc.tracks[0].clips[0].made.as_ref().unwrap();
    assert_eq!(made.recipe.changes.as_ref(), Some(&over));
}

#[test]
fn the_list_is_the_same_in_tiles() {
    let mut r = Rig::new();
    r.act("view.browser-view");
    assert_ne!(r.h.state().settings.browsers.loops.view, View::Rows);
    r.click(r.row("Straight Eighths"));
    assert_eq!(r.playing().as_deref(), Some("rock/eighths"));
}

#[test]
fn a_bass_goes_over_the_chords_there_are_and_again_once_they_have_changed() {
    let mut r = Rig::new();
    let put = |id: &str, onto: Onto| Ask::Put {
        recipe: Box::new(applause_edit::loops::Recipe::new(id)),
        onto,
        apart: false,
    };
    r.ask(put("comp/piano-quarters", Onto::Selected));
    r.ask(put("bass/two-beat", Onto::NewTrack { at: None }));
    let made = r.made();
    assert_eq!(made.len(), 2, "{}", r.status());
    let (bass, clip) = (made[1].0, made[1].1);
    let pitches = |r: &Rig| -> Vec<u8> {
        let doc = r.h.state().session.document();
        let c = applause_edit::loops::place::find(doc, bass, clip).unwrap();
        assert_eq!(c.made.as_ref().unwrap().recipe.changes, None);
        c.notes.iter().map(|n| n.pitch % 12).collect()
    };
    let was = pitches(&r);
    // The chords go up a tone.
    let (track, chords) = (made[0].0, made[0].1);
    let app = r.h.state_mut();
    let doc = app.session.document();
    let notes: Vec<_> = applause_edit::loops::place::find(doc, track, chords)
        .unwrap()
        .notes
        .iter()
        .map(|n| applause_model::note::NoteCommand::Move {
            track,
            clip: chords,
            note: n.id,
            pitch: n.pitch + 2,
            start: n.start,
        })
        .map(applause_model::Command::from)
        .collect();
    app.dispatch(vec![Intent::Command(notes)]);
    app.driver.edit.selection = applause_edit::Selection::new();
    app.driver.edit.selection.select_clip(bass, clip);
    r.h.run_steps(3);
    assert_eq!(pitches(&r), was, "it waits to be told");
    r.h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::L);
    r.h.run_steps(3);
    r.press("Follow the Chords Again");
    let now = pitches(&r);
    assert_eq!(now[0], (was[0] + 2) % 12, "{was:?} {now:?}");
}

#[test]
fn closing_the_browser_leaves_what_the_window_is_playing() {
    let mut r = Rig::new();
    r.ask(Ask::Edit("rock/eighths".into()));
    r.press("Play");
    assert!(r.playing().is_some());
    r.act("view.toggle-sidebar");
    assert!(r.playing().is_some());
    r.h.state_mut().sidebar.loops.editing = None;
    r.act("view.stop-preview");
    assert!(r.h.state().session.previewing().is_none());
}

#[test]
fn it_is_as_loud_as_the_browsers_volume_and_stays_so_when_a_knob_is_turned() {
    let mut r = Rig::new();
    r.ask(Ask::Edit("rock/eighths".into()));
    let loud = |r: &mut Rig, db: f32| {
        r.h.state_mut().settings.browsers.volume_db = db;
        r.ask(Ask::HearEdited(true));
        r.playing();
        r.hear(400)
    };
    let full = loud(&mut r, 0.0);
    let quiet = loud(&mut r, -20.0);
    assert!(quiet < full * 0.2, "{quiet} against {full}");
    let e = r.h.state_mut().sidebar.loops.editing.as_mut().unwrap();
    e.recipe.knobs.all.set("swing", 60.0);
    r.ask(Ask::Turned(false));
    r.playing();
    let turned = r.hear(400);
    assert!(turned < full * 0.2 && turned > 0.0, "{turned}");
}

#[test]
fn it_is_heard_through_the_selected_track_if_that_is_asked_for() {
    let mut r = Rig::new();
    r.ask(Ask::Put {
        recipe: Box::new(applause_edit::loops::Recipe::new("bass/walking")),
        onto: Onto::Selected,
        apart: false,
    });
    let track = r.made()[0].0;
    r.h.state_mut().settings.browsers.on_track = true;
    r.ask(Ask::Edit("section/rock".into()));
    r.ask(Ask::HearEdited(true));
    r.playing();
    let now = r.h.state().session.previewing().unwrap();
    let Sound::Band(band) = now.sound else {
        panic!("it is a band")
    };
    let on: Vec<bool> = (band.players.iter())
        .map(|p| {
            matches!(p.through, applause_session::Through::Track { track: t, .. } if t == track)
        })
        .collect();
    // Not the drums; and the chords could go there as well as the bass.
    assert_eq!(on, [false, true, true]);
}

/// The picture a row brings up lands on the window, which has a better one.
#[test]
fn pointing_at_the_loop_in_the_window_does_not_cover_the_window() {
    let mut r = Rig::new();
    let facts = |r: &Rig| {
        let shapes = &r.h.output().shapes;
        shapes.iter().any(|s| match &s.shape {
            egui::Shape::Text(t) => t.galley.text().contains(" hits, "),
            _ => false,
        })
    };
    let this = r.row("Straight Eighths");
    // The row under it.
    let other = this + vec2(0.0, 19.0);
    r.click(this);
    r.h.hover_at(this);
    r.h.run_steps(3);
    assert!(facts(&r), "a row that is pointed at is pictured");
    r.act("view.edit-loop");
    r.h.hover_at(this);
    r.h.run_steps(3);
    assert!(!facts(&r), "but not over its own window");
    r.h.hover_at(other);
    r.h.run_steps(3);
    assert!(facts(&r), "another one still is");
}
