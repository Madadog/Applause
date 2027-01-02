//! **The sidebar's browsers, by mouse and keyboard** — what is listed, what is
//! heard and when it stops, and that a click, a drag and a double-click are
//! still three different things.
//!
//! The device is one driven by hand, so what was asked to be heard is heard
//! here, sample by sample.

use applause_studio_shared as _;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use applause_session::{Player, Sound, Stage, Start};
use applause_studio::fixture::Shape;
use applause_studio::gallery::View;
use applause_studio::settings::Folder;
use applause_studio::sidebar::{Dragged, FileKind, Onto, Tab};
use applause_studio::App;
use egui::{pos2, Key, Modifiers, Pos2};
use egui_kittest::{kittest::Queryable, Harness};

struct Rig {
    h: Harness<'static, App>,
    player: Player,
    dir: tempfile::TempDir,
}

fn wav(path: &Path, seconds: f32) {
    let n = (seconds * 48_000.0) as usize;
    wav_of(path, (0..n).map(|i| (i as f32 * 0.05).sin() * 0.5));
}

fn wav_of(path: &Path, sound: impl Iterator<Item = f32>) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let data: Vec<u8> = sound.flat_map(|x| ((x * 32_000.0) as i16).to_le_bytes()).collect();
    let word = |n: usize| (n as u32).to_le_bytes();
    let mut b = b"RIFF".to_vec();
    b.extend(word(36 + data.len()));
    b.extend(b"WAVEfmt ");
    b.extend(word(16));
    b.extend([1, 0, 1, 0]); // PCM, mono
    b.extend(word(48_000));
    b.extend(word(96_000));
    b.extend([2, 0, 16, 0]);
    b.extend(b"data");
    b.extend(word(data.len()));
    b.extend(data);
    std::fs::write(path, b).unwrap();
}

impl Rig {
    /// The demo project, the browser open at `tab`, and a folder of each kind.
    fn new(tab: Tab) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let at = |p: &str| dir.path().join(p);
        wav(&at("samples/Alpha.wav"), 2.0);
        wav(&at("samples/Beta.wav"), 0.5);
        wav(&at("samples/Kits/Gamma.wav"), 1.0);
        std::fs::create_dir_all(at("midi")).unwrap();
        std::fs::create_dir_all(at("projects")).unwrap();
        let mut app = App::demo(Shape::demo());
        app.session.export_midi(&at("midi/Riff.mid")).unwrap();
        for (which, name) in [
            (Folder::Imports, "samples"),
            (Folder::Snippets, "midi"),
            (Folder::Projects, "projects"),
        ] {
            app.settings.folders.set(which, Some(at(name)));
        }
        let cfg = *app.session.config();
        let (player, _) = app.session.open_device_by_hand(cfg);
        let mut h = Harness::builder()
            .with_size(egui::vec2(1280.0, 800.0))
            .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
        h.state_mut().sidebar.open = true;
        h.state_mut().sidebar.turn_to(tab);
        let mut rig = Rig { h, player, dir };
        rig.until("listed", |r| !r.h.state().sidebar.shelves.is_busy());
        rig.h.run_steps(2);
        rig
    }

    fn at(&self, p: &str) -> PathBuf {
        self.dir.path().join(p)
    }

    /// Frames, and the device, until something is so.
    fn until(&mut self, what: &str, is: impl Fn(&mut Rig) -> bool) {
        let give_up = Instant::now() + Duration::from_secs(20);
        while Instant::now() < give_up {
            self.h.step();
            if is(self) {
                return;
            }
            self.hear(4);
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("never {what}: {:?}", self.now());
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

    fn now(&self) -> Option<(Sound, Stage)> {
        let p = self.h.state().session.previewing()?;
        Some((p.sound, p.stage))
    }

    /// What is being heard, or on its way to being.
    fn playing(&self) -> Option<PathBuf> {
        match self.now()? {
            (_, Stage::Failed(_)) => None,
            (Sound::Audio(p) | Sound::Midi(p) | Sound::Project(p) | Sound::Instrument(p), _) => {
                Some(p)
            }
            (Sound::Phrase(_) | Sound::Band(_), _) => None,
        }
    }

    fn row(&self, name: &str) -> Pos2 {
        let label = format!("Browse {name}");
        let row = self.h.get_by_label(&label);
        row.rect().center()
    }

    fn click(&mut self, at: Pos2) {
        self.h.hover_at(at);
        self.h.step();
        self.h.drag_at(at);
        self.h.step();
        self.h.drop_at(at);
        self.h.step();
        // Past the time that would make the next one a double-click.
        self.h.run_steps(3);
    }

    fn key(&mut self, key: Key) {
        self.h.key_press(key);
        self.h.step();
    }
}

#[test]
fn each_tab_lists_its_own_kind_and_a_folder_is_gone_into() {
    let mut r = Rig::new(Tab::Samples);
    assert!(r.h.query_by_label("Browse Alpha.wav").is_some());
    assert!(r.h.query_by_label("Browse Riff.mid").is_none());
    assert!(r.h.query_by_label("Browse Gamma.wav").is_none());
    let kits = r.h.get_by_label("Kits/").rect().center();
    r.click(kits);
    r.until("inside", |r| {
        r.h.query_by_label("Browse Gamma.wav").is_some()
    });
    let place = r.h.state().settings.browsers.samples.clone();
    assert_eq!(place.dir, Some(r.at("samples/Kits")), "and remembered");

    r.h.get_by_label("Browse MIDI").click();
    r.until("the snippets", |r| {
        r.h.query_by_label("Browse Riff.mid").is_some()
    });
    assert!(r.h.query_by_label("Browse Gamma.wav").is_none());
}

#[test]
fn a_search_looks_below_the_folder_and_the_order_can_be_chosen() {
    let mut r = Rig::new(Tab::Samples);
    assert_eq!(
        r.h.state().sidebar.shelves.shown(),
        ["Kits", "Alpha", "Beta"]
    );
    r.h.state_mut().sidebar.search = "gam".into();
    r.until("found", |r| {
        r.h.state().sidebar.shelves.shown() == ["Gamma"]
    });
    r.h.state_mut().sidebar.search = String::new();
    r.h.state_mut().settings.browsers.samples.sort = applause_studio::shelves::Sort::Length;
    r.until("by length", |r| {
        r.h.state().sidebar.shelves.shown() == ["Kits", "Beta", "Alpha"]
    });
}

#[test]
fn a_click_plays_it_outside_the_song_and_another_stops_it() {
    let mut r = Rig::new(Tab::Samples);
    let before = r.h.state().session.document().clone();
    let at = r.row("Alpha.wav");
    r.click(at);
    assert_eq!(r.playing(), Some(r.at("samples/Alpha.wav")));
    r.until("heard", |r| r.hear(8) > 0.1);
    r.click(at);
    r.hear(16);
    assert_eq!(r.playing(), None);
    assert_eq!(r.hear(8), 0.0);

    // Another instead of the first.
    r.click(at);
    let beta = r.row("Beta.wav");
    r.click(beta);
    assert_eq!(r.playing(), Some(r.at("samples/Beta.wav")));
    // And it ends by itself.
    r.until("over", |r| r.playing().is_none());
    assert_eq!(r.h.state().session.document(), &before);
    assert!(!r.h.state().session.transient().playing);
}

#[test]
fn escape_stops_it_and_so_does_closing_the_sidebar() {
    let mut r = Rig::new(Tab::Samples);
    let at = r.row("Alpha.wav");
    r.click(at);
    assert!(r.playing().is_some());
    r.key(Key::Escape);
    r.hear(16);
    assert_eq!(r.playing(), None);

    r.click(at);
    assert!(r.playing().is_some());
    r.h.key_press_modifiers(Modifiers::COMMAND, Key::B);
    r.h.step();
    r.hear(16);
    assert!(!r.h.state().sidebar.open);
    assert_eq!(r.playing(), None);
}

#[test]
fn autoplay_is_off_until_it_is_on_and_then_resting_plays_and_leaving_stops() {
    let mut r = Rig::new(Tab::Samples);
    let (alpha, beta) = (r.row("Alpha.wav"), r.row("Beta.wav"));
    r.h.hover_at(alpha);
    r.h.run_steps(4);
    assert_eq!(r.playing(), None, "off");

    r.h.state_mut().perform_own("view.toggle-autoplay");
    r.h.run_steps(3);
    assert_eq!(r.playing(), Some(r.at("samples/Alpha.wav")));
    r.h.hover_at(beta);
    r.h.run_steps(4);
    assert_eq!(r.playing(), Some(r.at("samples/Beta.wav")));
    let away = pos2(800.0, 400.0);
    r.h.hover_at(away);
    r.h.run_steps(2);
    r.hear(16);
    assert_eq!(r.playing(), None);

    // Clicked while it plays because the pointer is there, it is meant, and
    // goes on after the pointer has left.
    r.h.hover_at(alpha);
    r.h.run_steps(4);
    r.click(alpha);
    r.h.hover_at(away);
    r.h.run_steps(3);
    assert_eq!(r.playing(), Some(r.at("samples/Alpha.wav")));
}

#[test]
fn a_double_click_uses_it_and_leaves_nothing_playing() {
    let mut r = Rig::new(Tab::Samples);
    let doc = r.h.state().session.document().clone();
    let audio = doc
        .tracks
        .iter()
        .find(|t| t.kind == applause_model::track::TrackKind::Audio)
        .unwrap()
        .clone();
    r.h.state_mut().driver.edit.selection.select_track(audio.id);
    let at = r.row("Beta.wav");
    r.h.hover_at(at);
    r.h.step();
    for pressed in [true, false, true, false] {
        r.h.input_mut().events.push(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    r.h.step();
    r.h.run_steps(2);
    let now = r.h.state().session.document().track(audio.id).unwrap();
    assert_eq!(
        now.audio_clips.len(),
        audio.audio_clips.len() + 1,
        "{}",
        r.h.state().status
    );
    r.hear(16);
    assert_eq!(r.playing(), None);

    // Another is not put over it, but on a track of its own.
    let tracks = r.h.state().session.document().tracks.len();
    let what = Dragged::File {
        path: r.at("Beta.wav"),
        kind: FileKind::Audio,
    };
    let put = applause_studio::intent::Intent::Drop { what, onto: Onto::Selected };
    r.h.state_mut().dispatch(vec![put]);
    r.h.run_steps(2);
    let doc = r.h.state().session.document();
    assert_eq!(doc.tracks.len(), tracks + 1);
    assert_eq!(doc.track(audio.id).unwrap().audio_clips.len(), audio.audio_clips.len() + 1);
}

#[test]
fn the_arrows_move_through_the_list_and_enter_uses_and_space_is_the_songs() {
    let mut r = Rig::new(Tab::Samples);
    let at = r.row("Alpha.wav");
    r.click(at);
    r.click(at);
    let playhead = r.h.state().session.transient().playhead;
    r.key(Key::ArrowDown);
    r.h.step();
    r.h.key_press_modifiers(Modifiers::SHIFT, Key::Enter);
    r.h.run_steps(2);
    assert_eq!(r.playing(), Some(r.at("samples/Beta.wav")));
    r.key(Key::Space);
    assert!(
        r.h.state().session.transient().playing,
        "still the transport"
    );
    r.key(Key::Space);
    assert_eq!(r.h.state().session.transient().playhead, playhead);

    // With autoplay, moving is enough.
    r.h.state_mut().settings.browsers.autoplay = true;
    r.h.hover_at(pos2(800.0, 400.0));
    r.h.step();
    r.key(Key::ArrowUp);
    r.h.step();
    assert_eq!(r.playing(), Some(r.at("samples/Alpha.wav")));
    r.key(Key::Escape);

    let tracks = r.h.state().session.document().tracks.len();
    r.h.state_mut().driver.edit.selection = applause_edit::Selection::new();
    r.key(Key::Enter);
    r.h.run_steps(2);
    assert_eq!(r.h.state().session.document().tracks.len(), tracks + 1);

    // A click in the arrangement takes the keys back to it.
    r.click(pos2(900.0, 500.0));
    let on = r.h.state().sidebar.shelves.gallery.at;
    r.key(Key::ArrowUp);
    r.h.step();
    assert_eq!(r.h.state().sidebar.shelves.gallery.at, on);
}

#[test]
fn the_button_goes_from_a_list_to_tiles_and_they_do_the_same_things() {
    let mut r = Rig::new(Tab::Samples);
    r.h.get_by_label("List").click();
    r.h.run_steps(2);
    assert_eq!(r.h.state().settings.browsers.samples.view, View::Tiles);
    assert_eq!(
        r.h.state().settings.browsers.midi.view,
        View::Rows,
        "its own"
    );
    let a = r.h.get_by_label("Browse Alpha.wav").rect();
    let b = r.h.get_by_label("Browse Beta.wav").rect();
    assert!(a.height() > 40.0 && (a.center().y == b.center().y || b.center().y > a.max.y));
    r.click(a.center());
    assert_eq!(r.playing(), Some(r.at("samples/Alpha.wav")));
    // Still draggable: onto the audio track.
    let doc = r.h.state().session.document().clone();
    let audio = doc
        .tracks
        .iter()
        .find(|t| t.kind == applause_model::track::TrackKind::Audio)
        .unwrap();
    let header = r.h.get_by_label(&format!("Track {}", audio.name)).rect();
    let to = pos2(header.max.x + 300.0, header.center().y);
    r.h.hover_at(b.center());
    r.h.step();
    r.h.drag_at(b.center());
    r.h.step();
    r.h.hover_at(to);
    r.h.step();
    r.h.drop_at(to);
    r.h.run_steps(2);
    let now = r.h.state().session.document().track(audio.id).unwrap();
    assert_eq!(now.audio_clips.len(), audio.audio_clips.len() + 1);
}

#[test]
fn a_snippet_is_saved_to_its_folder_listed_and_heard_in_time_with_the_song() {
    let mut r = Rig::new(Tab::Midi);
    let doc = r.h.state().session.document().clone();
    let track = doc.tracks.iter().find(|t| !t.clips.is_empty()).unwrap();
    let clip = track.clips[0].id;
    let app = r.h.state_mut();
    app.driver.edit.selection.select_clip(track.id, clip);
    app.dispatch(vec![applause_studio::Intent::act("clip.save-snippet")]);
    r.h.run_steps(2);
    let files = r.h.state().files.as_ref().expect("a file browser");
    assert_eq!(files.dir(), r.at("midi"));
    r.h.get_by_label("Save").click();
    r.until("listed", |r| r.h.state().sidebar.shelves.shown().len() == 2);

    let preview =
        r.h.state()
            .settings
            .browsers
            .preview(Sound::Midi(r.at("midi/Riff.mid")), None, None);
    assert!(preview.looped && preview.start == Start::Bar);
    let at = r.row("Riff.mid");
    r.click(at);
    r.until("heard", |r| r.hear(8) > 0.001);
}

#[test]
fn a_project_is_heard_by_the_audio_it_was_saved_with_and_not_if_it_has_none() {
    let mut r = Rig::new(Tab::Projects);
    let path = r.at("projects/Deep/Song.applause");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    {
        let mut other = App::demo(Shape::demo());
        other.session.save(&r.at("projects/Mute.applause")).unwrap();
        other.session.set_song_previews(true);
        other.session.save(&path).unwrap();
        assert!(other.session.finish_song_preview());
    }
    r.h.state_mut().sidebar.refresh();
    r.until("listed, from a folder further down", |r| {
        r.h.state().sidebar.shelves.shown().len() == 2
    });
    // The pictures say which can be heard.
    r.h.run_steps(2);
    std::thread::sleep(Duration::from_millis(200));
    r.h.run_steps(2);
    let mute = r.row("Mute.applause");
    r.click(mute);
    assert_eq!(r.playing(), None);
    let song = r.row("Song.applause");
    r.click(song);
    assert_eq!(r.playing(), Some(path));
    r.until("heard", |r| r.hear(8) > 0.01);
}

#[test]
fn with_no_device_it_says_so_rather_than_waiting_for_one() {
    let mut r = Rig::new(Tab::Samples);
    r.h.state_mut().session.close_device();
    let at = r.row("Alpha.wav");
    r.click(at);
    assert_eq!(r.playing(), None);
    assert!(r.h.state().status.contains("no audio device"));
}

#[test]
fn nothing_is_looked_for_until_a_browser_is_opened_and_then_it_settles() {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.frame(ui), App::demo(Shape::demo()));
    h.run();
    assert!(h.state().sidebar.shelves.shown().is_empty());
    assert!(!h.state().sidebar.shelves.is_busy());
}

#[test]
fn what_the_browsers_remember_is_written_down_once_the_mouse_is_up() {
    let mut r = Rig::new(Tab::Samples);
    let file = r.at("settings.json");
    r.h.state_mut().keep_settings_in(file.clone(), "settings");
    // It is a new file, which says that the browser was shut.
    r.h.state_mut().perform_own("view.browse-samples");
    r.h.state_mut().settings.folders.imports = Some(r.at("samples"));
    r.until("listed", |r| {
        r.h.query_by_label("Browse Alpha.wav").is_some()
    });
    r.h.get_by_label("Star this folder").click();
    r.h.run_steps(2);
    let (kept, why) = applause_studio::settings::Settings::load(&file);
    assert!(why.is_none());
    assert_eq!(kept.browsers.starred, [r.at("samples")]);
}

#[test]
fn projects_carry_audio_unless_this_machine_or_the_project_says_not() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("settings.json");
    let mut app = App::demo(Shape::demo());
    assert!(!app.session.saves_song_preview(), "a test is not a machine");
    app.keep_settings_in(file.clone(), "settings");
    assert!(app.session.saves_song_preview(), "on out of the box");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
    h.state_mut().perform_own("audio.preferences");
    h.run();
    h.get_by_label("Save a few seconds of audio with each project")
        .click();
    h.run();
    assert!(!h.state().session.saves_song_preview());
    let (kept, _) = applause_studio::settings::Settings::load(&file);
    assert!(!kept.song_previews);

    // And the other way about, for this project alone.
    let on = applause_model::prefs::PrefsCommand::SetAudioPreview { on: Some(true) };
    h.state_mut()
        .dispatch(vec![applause_studio::Intent::Prefs(on)]);
    h.run();
    assert!(h.state().session.saves_song_preview());
}

/// The middle of whatever is called this.
fn called(r: &Rig, label: &str) -> Pos2 {
    r.h.get_by_label(label).rect().center()
}

#[test]
fn a_kind_of_file_is_a_word_to_search_for() {
    let mut r = Rig::new(Tab::Samples);
    let sounds = Path::new(env!("CARGO_MANIFEST_DIR")).join("../audio-file/tests/sounds");
    std::fs::copy(sounds.join("loop.mp3"), r.at("samples/Kits/Rim.mp3")).unwrap();
    std::fs::copy(sounds.join("loop.flac"), r.at("samples/Clap.flac")).unwrap();
    r.h.state_mut().sidebar.refresh();
    for (search, finds) in [
        ("mp3", vec!["Rim"]),
        (".flac", vec!["Clap"]),
        ("wav a", vec!["Alpha", "Beta", "Gamma"]),
        ("flac kits", vec![]),
    ] {
        r.h.state_mut().sidebar.search = search.into();
        r.until(search, |r| {
            let shelves = &r.h.state().sidebar.shelves;
            !shelves.is_busy() && shelves.shown() == finds
        });
    }
}

#[test]
fn a_folder_is_starred_on_its_row_and_is_then_one_click_away() {
    let mut r = Rig::new(Tab::Samples);
    let kits = r.at("samples/Kits");
    let row = r.h.get_by_label("Kits/").rect();
    r.click(pos2(row.right() - 8.0, row.center().y));
    assert_eq!(r.h.state().settings.browsers.starred, [kits.clone()]);
    let shown = r.h.state().settings.browsers.samples.dir.clone();
    assert_eq!(shown, None, "the star was clicked, and not the folder");

    // To it, and back.
    r.click(called(&r, "Starred folder Kits"));
    r.until("inside", |r| {
        r.h.query_by_label("Browse Gamma.wav").is_some()
    });
    r.click(called(&r, "Starred folder Kits"));
    r.until("back", |r| r.h.query_by_label("Browse Alpha.wav").is_some());

    // On every tab that has a use for it.
    r.h.state_mut().sidebar.turn_to(Tab::Midi);
    r.until("nothing for this one", |r| {
        r.h.query_by_label("Starred folder Kits").is_none()
    });
    r.h.state_mut().sidebar.turn_to(Tab::Files);
    r.h.run_steps(3);
    r.click(called(&r, "Starred folder Kits"));
    assert_eq!(r.h.state().sidebar.dir, Some(kits));

    // The star beside its name takes it away.
    r.click(called(&r, "Star this folder"));
    assert!(r.h.state().settings.browsers.starred.is_empty());
    assert!(r.h.query_by_label("Starred folder Kits").is_none());
}

#[test]
fn a_starred_folder_that_is_gone_says_so_and_keeps_its_star_until_it_is_back() {
    let mut r = Rig::new(Tab::Samples);
    let (kits, drawer) = (r.at("samples/Kits"), r.at("in a drawer"));
    r.h.state_mut().settings.browsers.starred = vec![kits.clone()];
    std::fs::rename(&kits, &drawer).unwrap();
    use applause_session::stars::Found;
    let is = |r: &Rig, dir: &Path| r.h.state().sidebar.shelves.stars.of(dir);
    r.until("missed", |r| is(r, &kits) == Found::Gone);
    r.click(called(&r, "Starred folder Kits"));
    r.until("looked for", |r| !r.h.state().sidebar.shelves.is_busy());
    assert!(r
        .h
        .query_by_label("this folder is not there now: its disk may not be plugged in")
        .is_some());
    assert_eq!(r.h.state().settings.browsers.starred, [kits.clone()]);

    std::fs::rename(&drawer, &kits).unwrap();
    r.until("noticed", |r| is(r, &kits) != Found::Gone);
}

#[test]
fn many_starred_folders_take_three_lines_and_the_rest_are_a_click_away() {
    let mut r = Rig::new(Tab::Samples);
    let dirs: Vec<PathBuf> = (0..24)
        .map(|i| r.at(&format!("more/{i}/Folder {i}")))
        .collect();
    for d in &dirs {
        wav(&d.join("a.wav"), 0.1);
    }
    r.h.state_mut().settings.browsers.starred = dirs.clone();
    r.h.run_steps(3);
    let shown = |r: &Rig| {
        let is = |i: &usize| {
            r.h.query_by_label(&format!("Starred folder Folder {i}"))
                .is_some()
        };
        (0..24).filter(is).collect::<Vec<_>>()
    };
    let height = |r: &Rig| {
        let search = called(r, "Star this folder").y;
        search - r.h.get_by_label("Starred folder Folder 0").rect().top()
    };
    let few = shown(&r);
    assert!((4..20).contains(&few.len()), "{few:?}");
    assert!(height(&r) < 80.0, "{}", height(&r));
    r.click(called(&r, "All the starred folders"));
    assert_eq!(shown(&r).len(), 24);
    r.click(called(&r, "Starred folder Folder 23"));
    r.click(called(&r, "All the starred folders"));
    // The one that is open is not put away with the rest.
    let few = shown(&r);
    assert!(few.contains(&23) && few.len() < 20, "{few:?}");
}

#[test]
fn sounds_can_be_in_order_of_tempo_of_key_and_of_how_like_one_they_are() {
    use applause_model::prefs::{PrefsCommand, Scale, ScaleKind};
    use applause_studio::shelves::Sort;
    use std::f32::consts::TAU;

    let mut r = Rig::new(Tab::Samples);
    let folder = r.at("samples");
    let write = |name: &str, seconds: f32, sound: &dyn Fn(f32, f32) -> f32| {
        let (mut seed, rate) = (1u32, 48_000.0);
        let mut noise = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / 8_388_608.0 - 1.0
        };
        let x = (0..(seconds * rate) as usize).map(|i| sound(i as f32 / rate, noise()));
        wav_of(&folder.join(name), x);
    };
    let kick = |low: f32| move |t: f32, _: f32| (TAU * (low * t - 3.0 * (-t * 40.0).exp())).sin() * (-t * 12.0).exp();
    let hat = |fast: f32| move |t: f32, n: f32| n * (-t * fast).exp() * 0.5;
    let tone = |hz: f32| move |t: f32, _: f32| (TAU * hz * t).sin() * 0.4;
    std::fs::remove_dir_all(r.at("samples")).unwrap();
    write("Boom.wav", 0.4, &kick(50.0));
    write("Deep/Thud.wav", 0.5, &kick(56.0));
    write("Tick.wav", 0.1, &hat(60.0));
    write("Deep/Tsss.wav", 0.12, &hat(45.0));
    write("Keys Em 120bpm.wav", 2.0, &tone(164.81));
    write("Bass F#m 90bpm.wav", 60.0 / 90.0 * 4.0, &tone(92.5));
    write("Lead Ebm 140bpm.wav", 60.0 / 140.0 * 8.0, &tone(311.1));
    r.h.state_mut().sidebar.refresh();
    r.until("listed again", |r| r.h.state().sidebar.shelves.shown().len() == 6);

    r.h.state_mut().settings.browsers.samples.sort = Sort::Tempo;
    r.until("heard", |r| !r.h.state().sidebar.shelves.is_busy());
    r.h.run_steps(3);
    let shown = |r: &Rig| r.h.state().sidebar.shelves.shown();
    let loops = ["Bass F#m 90bpm", "Keys Em 120bpm", "Lead Ebm 140bpm"];
    assert_eq!(shown(&r)[1..4], loops, "{:?}", shown(&r));

    // E minor is the song's, F# minor is two notes from it, and E flat minor five.
    r.h.state_mut().settings.browsers.samples.sort = Sort::Key;
    let scale = Some(Scale { root: 7, kind: ScaleKind::Major });
    r.h.state_mut().dispatch(vec![applause_studio::Intent::Prefs(PrefsCommand::SetScale { scale })]);
    r.h.run_steps(3);
    let keyed: Vec<String> = shown(&r).into_iter().filter(|n| n.contains("bpm")).collect();
    assert_eq!(keyed, [loops[1], loops[0], loops[2]]);

    // More like a kick: itself, the other kick though that is further down, then the rest.
    let at = r.row("Boom.wav");
    r.h.hover_at(at);
    r.h.step();
    for pressed in [true, false] {
        r.h.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        r.h.step();
    }
    r.h.run_steps(3);
    // What to do with it is there as well.
    for verb in ["Put on a New Track", "Play It from a Sampler", "Cut into Pads at Its Hits"] {
        r.h.get_by_label(verb);
    }
    r.h.get_by_label("More Like This").click();
    r.until("alike", |r| shown(r).len() == 7 && !r.h.state().sidebar.shelves.is_busy());
    r.h.run_steps(3);
    assert_eq!(shown(&r)[..2], ["Boom", "Thud"], "{:?}", shown(&r));
    r.h.get_by_label("Like Boom  ×").click();
    r.until("as it was", |r| shown(r).len() == 6);

    // Played, and used, it goes to the song's key: from E flat minor to E minor.
    r.h.run_steps(3);
    let at = r.row("Lead Ebm 140bpm.wav");
    r.click(at);
    r.until("playing", |r| matches!(r.now(), Some((_, Stage::Playing))));
    assert_eq!(r.h.state().session.previewing().unwrap().was.unwrap().moved, 1);
    r.h.state_mut().settings.browsers.fit_key = false;
    r.click(at);
    r.click(at);
    r.until("playing", |r| matches!(r.now(), Some((_, Stage::Playing))));
    assert_eq!(r.h.state().session.previewing().unwrap().was.unwrap().moved, 0);
}

#[test]
fn sounds_are_tried_in_a_clips_place_and_are_one_undo() {
    use applause_model::clip::AudioSource;
    let mut r = Rig::new(Tab::Samples);
    let track = r.h.state().session.document().tracks[1].id;
    let clip = |r: &Rig| r.h.state().session.document().track(track).unwrap().audio_clips[0].clone();
    let file = |r: &Rig| match clip(r).source {
        AudioSource::File(path) => path.file_name().unwrap().to_string_lossy().into_owned(),
        AudioSource::Take(_) => String::new(),
    };
    let (was, id) = (clip(&r), clip(&r).id);
    let steps = |r: &Rig| r.h.state().session.history().depth().0;
    r.h.state_mut().settings.browsers.samples.deep = Some(true);
    r.until("all listed", |r| r.h.state().sidebar.shelves.shown().len() == 3);
    r.h.run_steps(3);
    r.h.get_by_label("Replace the selected one").click();
    r.h.run_steps(2);
    assert!(r.h.state().settings.browsers.in_place);

    // With no clip selected it is only heard.
    r.h.state_mut().driver.edit.selection = applause_edit::Selection::new();
    let alpha = r.row("Alpha.wav");
    r.click(alpha);
    assert_eq!(r.playing(), Some(r.at("samples/Alpha.wav")));
    assert_eq!(clip(&r), was);
    r.click(alpha);

    // In the song while that plays, and not beside it.
    r.h.state_mut().driver.edit.selection.select_clip(track, id);
    r.h.state_mut().dispatch(vec![applause_studio::Intent::act("transport.play")]);
    let before = steps(&r);
    r.click(alpha);
    assert_eq!((file(&r).as_str(), r.playing()), ("Alpha.wav", None));
    r.key(Key::ArrowDown);
    r.h.run_steps(2);
    assert_eq!(file(&r), "Beta.wav");
    r.key(Key::ArrowDown);
    r.h.run_steps(2);
    assert_eq!(file(&r), "Gamma.wav");
    assert_eq!(steps(&r), before + 1);
    // Pointing at one changes nothing, with Autoplay on as well.
    r.h.state_mut().settings.browsers.autoplay = true;
    r.h.hover_at(alpha);
    r.until("heard", |r| r.playing().is_some());
    assert_eq!(file(&r), "Gamma.wav");
    r.h.state_mut().dispatch(vec![applause_studio::Intent::act("edit.undo")]);
    r.h.run_steps(2);
    assert_eq!(clip(&r), was);
    assert_eq!(steps(&r), before);

    // From the clip itself: the browser opens at what sounds like it.
    r.h.hover_at(pos2(900.0, 500.0));
    r.click(alpha);
    r.h.state_mut().sidebar.open = false;
    r.h.state_mut().settings.browsers.in_place = false;
    r.h.state_mut().dispatch(vec![applause_studio::Intent::act("clip.sounds-like-this")]);
    r.until("alike", |r| r.h.state().sidebar.shelves.shown().len() == 3 && !r.h.state().sidebar.shelves.is_busy());
    r.h.run_steps(3);
    assert!(r.h.state().settings.browsers.in_place);
    assert_eq!(r.h.state().sidebar.shelves.shown()[0], "Alpha");
    r.h.get_by_label("Like Alpha.wav  ×");
}

#[test]
fn sounds_are_tried_on_a_samplers_pad() {
    use applause_session::samples::Place;
    use applause_session::Session;
    let mut r = Rig::new(Tab::Samples);
    let track = r.h.state().session.document().tracks[0].id;
    let paths = [r.at("samples/Alpha.wav"), r.at("samples/Beta.wav")];
    r.h.state_mut().session.sample(track, &paths, Place::Keys(36)).unwrap();
    let sampler = r.h.state().session.document().tracks[0].instrument.as_ref().unwrap().id;
    r.h.state_mut().driver.edit.selection.select_track(track);
    r.h.state_mut().settings.browsers.samples.deep = Some(true);
    r.h.state_mut().settings.browsers.in_place = true;
    r.until("all listed", |r| r.h.state().sidebar.shelves.shown().len() == 3);
    r.h.run_steps(3);
    let names = |r: &Rig| {
        let patch = r.h.state().session.sampler_patch(track).unwrap();
        [0u16, 1].map(|n| {
            let map = applause_dsp::sampler::map::Map::from_bytes(patch.state.as_deref().unwrap()).unwrap();
            let on = map.zones.iter().find(|z| z.low == 36 + n as u8).unwrap();
            assert_eq!((on.high, on.root), (on.low, on.low));
            Session::file_of_zone(&patch, &[on.id]).unwrap().file_stem().unwrap().to_string_lossy().into_owned()
        })
    };
    assert_eq!(names(&r), ["Alpha", "Beta"]);
    // None picked: nothing is done, and it says what to do.
    let gamma = r.row("Gamma.wav");
    r.click(gamma);
    assert_eq!(names(&r), ["Alpha", "Beta"]);
    assert!(r.h.state().status.contains("pick a pad"), "{}", r.h.state().status);
    // The second is picked, and gets it; what it had is let go of.
    let map = applause_dsp::sampler::map::Map::from_bytes(
        r.h.state().session.sampler_patch(track).unwrap().state.as_deref().unwrap(),
    );
    let second = map.unwrap().zones.iter().find(|z| z.low == 37).unwrap().id;
    r.h.state_mut().faces.pick_in(sampler, vec![second]);
    let steps = r.h.state().session.history().depth().0;
    // It is being heard: the first click only stops it.
    r.click(gamma);
    r.click(gamma);
    assert_eq!(names(&r), ["Alpha", "Gamma"]);
    assert_eq!(r.h.state().session.sampler_patch(track).unwrap().sounds.len(), 2);
    r.key(Key::ArrowUp);
    r.key(Key::ArrowUp);
    r.h.run_steps(2);
    assert_eq!(names(&r), ["Alpha", "Alpha"]);
    assert_eq!(r.h.state().session.history().depth().0, steps + 1);
    r.h.state_mut().dispatch(vec![applause_studio::Intent::act("edit.undo")]);
    assert_eq!(names(&r), ["Alpha", "Beta"]);
    r.h.state_mut().dispatch(vec![applause_studio::Intent::act("clip.sounds-like-this")]);
    r.until("alike", |r| !r.h.state().sidebar.shelves.is_busy());
    r.h.run_steps(3);
    r.h.get_by_label("Like Beta.wav  ×");
}
