//! **Files let go over the window by another program**: where they land, one and several.

use applause_studio_shared as _;

use std::path::{Path, PathBuf};

use applause_model::track::TrackKind;
use applause_studio::App;
use applause_time::PPQN;
use egui::{pos2, vec2, Event, Pos2};
use egui_kittest::{kittest::Queryable, Harness};

/// A recording of so many beats at 120, without a beat to be heard in it.
fn wav(dir: &Path, name: &str, beats: usize) -> PathBuf {
    wav_of(dir, name, (0..beats * 24_000).map(|i| ((i as f32 * 0.05).sin() * 9_000.0) as i16))
}

fn wav_of(dir: &Path, name: &str, sound: impl Iterator<Item = i16>) -> PathBuf {
    let path = dir.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let data: Vec<u8> = sound.flat_map(i16::to_le_bytes).collect();
    let word = |n: usize| (n as u32).to_le_bytes();
    let mut b = [&b"RIFF"[..], &word(36 + data.len()), b"WAVEfmt ", &word(16)].concat();
    b.extend([1, 0, 1, 0]); // PCM, mono
    b.extend([word(48_000), word(96_000)].concat());
    b.extend([2, 0, 16, 0]);
    b.extend([&b"data"[..], &word(data.len()), &data].concat());
    std::fs::write(&path, b).unwrap();
    path
}

fn empty() -> Harness<'static, App> {
    let app = App::new();
    let mut h = Harness::builder()
        .with_size(vec2(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
    h.run_steps(3);
    h
}

/// Let go of files, as the window is told of it.
fn let_go(h: &mut Harness<'static, App>, files: &[PathBuf]) {
    let file = |path: &PathBuf| egui::DroppedFile { path: Some(path.clone()), ..Default::default() };
    h.input_mut().dropped_files = files.iter().map(file).collect();
    h.step();
}

fn over(h: &mut Harness<'static, App>, at: Pos2, files: &[PathBuf]) {
    h.event(Event::PointerMoved(at));
    h.run_steps(2);
    let_go(h, files);
    h.run_steps(3);
}

/// What is on each track: its kind, and where each of its recordings begins, in beats.
fn tracks(h: &Harness<'static, App>) -> Vec<(TrackKind, Vec<f64>)> {
    let starts = |t: &applause_model::track::Track| {
        t.audio_clips.iter().map(|c| c.start.0 as f64 / PPQN as f64).collect()
    };
    let all = h.state().session.document().tracks.iter();
    all.filter(|t| t.id != applause_model::ids::TrackId::MASTER).map(|t| (t.kind, starts(t))).collect()
}

/// The free space under the tracks, and the first track is above it at 180.
const BELOW: Pos2 = pos2(700.0, 300.0);

#[test]
fn a_folder_of_stems_is_a_track_each_and_one_step_to_undo() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["song/Bass.wav", "song/drums.wav", "song/Voice.wav"] {
        wav(dir.path(), name, 2);
    }
    std::fs::write(dir.path().join("song/read me.txt"), "hello").unwrap();
    let mut h = empty();
    let before = tracks(&h).len();
    over(&mut h, BELOW, &[dir.path().join("song")]);
    let now = tracks(&h);
    assert_eq!(now.len(), before + 3, "{}", h.state().status);
    let first = now[before].1[0];
    assert!(now[before..].iter().all(|t| *t == (TrackKind::Audio, vec![first])), "{now:?}");
    let names = h.state().session.document().tracks.iter().map(|t| t.name.clone());
    let names: Vec<String> = names.skip(before).filter(|n| n != "Master").collect();
    assert_eq!(names, ["Bass", "drums", "Voice"]);
    h.state_mut().session.undo();
    assert_eq!(tracks(&h).len(), before);
}

#[test]
fn several_on_an_audio_track_go_one_after_another_from_where_they_were_let_go() {
    let dir = tempfile::tempdir().unwrap();
    let [a, b] = [wav(dir.path(), "a.wav", 2), wav(dir.path(), "b.wav", 4)];
    let mut h = empty();
    over(&mut h, BELOW, &[a.clone()]);
    let count = tracks(&h).len();
    over(&mut h, pos2(BELOW.x, 180.0), &[a, b]);
    let now = tracks(&h);
    assert_eq!(now.len(), count, "{}", h.state().status);
    let on = &now[count - 1].1;
    assert_eq!(on.len(), 3, "{on:?}");
    let mut of_these = on[on.len() - 2..].to_vec();
    of_these.sort_by(f64::total_cmp);
    assert!((of_these[1] - of_these[0] - 2.0).abs() < 1e-3, "{on:?}");
}

#[test]
fn they_wait_to_be_told_where_the_pointer_is_but_not_for_long() {
    let dir = tempfile::tempdir().unwrap();
    let a = wav(dir.path(), "a.wav", 2);
    let mut h = empty();
    let before = tracks(&h).len();
    h.event(Event::PointerMoved(BELOW));
    h.event(Event::PointerGone);
    h.step();
    let_go(&mut h, &[a.clone()]);
    h.run_steps(2);
    assert_eq!(tracks(&h).len(), before, "nobody has said where");
    h.event(Event::PointerMoved(BELOW));
    h.run_steps(3);
    let now = tracks(&h);
    assert_eq!(now.len(), before + 1);
    assert!(now[before].1[0] > 0.0, "where the pointer is: {now:?}");

    // And if nobody ever says, at the playhead on a track of its own.
    h.event(Event::PointerGone);
    h.step();
    let_go(&mut h, &[a]);
    h.run_steps(60);
    let now = tracks(&h);
    assert_eq!((now.len(), &now[before + 1].1), (before + 2, &vec![0.0]));
    h.run_steps(60);
    assert_eq!(tracks(&h).len(), before + 2, "once");
}

#[test]
fn what_lands_where_nothing_takes_it_is_for_the_song_and_what_is_no_use_is_said() {
    let dir = tempfile::tempdir().unwrap();
    let a = wav(dir.path(), "a.wav", 2);
    let text = dir.path().join("words.txt");
    std::fs::write(&text, "la").unwrap();
    let mut h = empty();
    let before = tracks(&h).len();
    // The bar along the top.
    over(&mut h, pos2(640.0, 4.0), &[a]);
    assert_eq!(tracks(&h).len(), before + 1);
    over(&mut h, BELOW, &[text]);
    assert_eq!(tracks(&h).len(), before + 1);
    assert_eq!(h.state().status, "words.txt cannot be opened here");
    // One that cannot be read does not keep the others out.
    let torn = dir.path().join("torn.wav");
    std::fs::write(&torn, "RIFF").unwrap();
    let b = wav(dir.path(), "b.wav", 2);
    over(&mut h, BELOW, &[torn, b]);
    assert_eq!(tracks(&h).len(), before + 2);
    let said = &h.state().status;
    assert!(said.starts_with("Imported 1 of 2 files. torn.wav: "), "{said}");
    // While they are over the window it says what will become of them.
    let file = egui::HoveredFile { path: Some("x.wav".into()), ..Default::default() };
    h.state_mut().status.clear();
    h.input_mut().hovered_files = vec![file];
    h.step();
    h.snapshot("files-over");
}

/// On Wayland the desktop says where they are all the time.
#[test]
fn files_that_are_followed_over_the_window_are_let_go_where_they_are() {
    let dir = tempfile::tempdir().unwrap();
    let a = wav(dir.path(), "a.wav", 2);
    let told = std::rc::Rc::new(std::cell::OnceCell::new());
    let tell = std::rc::Rc::clone(&told);
    let mut h = Harness::builder().with_size(vec2(1280.0, 800.0)).build_ui_state(
        move |ui, app: &mut App| {
            tell.get_or_init(|| applause_studio::arrivals::heard(ui.ctx()));
            app.frame(ui);
        },
        App::new(),
    );
    h.run_steps(3);
    let heard = told.get().unwrap().clone();
    let what = |h: &Harness<'static, App>| applause_studio::sidebar::dragging(&h.ctx).is_some();
    let at = |p: Pos2| (f64::from(p.x), f64::from(p.y));
    let before = tracks(&h).len();

    // Brought in, and taken away again before anybody said what they were.
    let first = heard.begin(at(BELOW));
    h.run_steps(2);
    assert!(!what(&h));
    heard.gone();
    heard.read(first, vec![a.clone()]);
    h.run_steps(2);
    assert!(!what(&h));

    // Let go of before that is known, they wait for it. What is late from the first is not
    // taken for it.
    let drag = heard.begin(at(pos2(300.0, 300.0)));
    heard.moved(at(BELOW));
    heard.let_go();
    heard.read(first, vec![]);
    h.run_steps(3);
    assert_eq!(tracks(&h).len(), before);
    heard.read(drag, vec![a.clone()]);
    h.run_steps(3);
    let now = tracks(&h);
    assert_eq!(now.len(), before + 1, "{}", h.state().status);
    let first_at = now[before].1[0];
    assert!(first_at > 0.0, "{now:?}");

    // And as it mostly goes: known while they are over, and shown.
    let drag = heard.begin(at(BELOW));
    heard.read(drag, vec![a]);
    h.run_steps(2);
    assert!(what(&h));
    heard.moved(at(pos2(BELOW.x + 200.0, 180.0)));
    h.run_steps(2);
    heard.let_go();
    h.run_steps(3);
    assert!(!what(&h));
    let now = tracks(&h);
    assert_eq!(now.len(), before + 1, "{now:?}");
    assert!(now[before].1.len() == 2 && now[before].1[1] > first_at, "{now:?}");
}

/// A folder is given when the program is started as well, and a strip picked in the mixer is
/// a track to look at in the arrangement.
#[test]
fn many_stems_are_found_again_from_the_mixer() {
    let dir = tempfile::tempdir().unwrap();
    for n in 10..30 {
        wav(dir.path(), &format!("{n} Snare.wav"), 2);
    }
    let mut h = empty();
    let before = tracks(&h).len();
    h.state_mut().open_files(vec![dir.path().to_path_buf()]);
    h.run_steps(5);
    assert_eq!(tracks(&h).len(), before + 20);
    h.state_mut().mixer = true;
    h.run_steps(5);
    let y = h.state().view.scroll_y;
    h.get_by_label("Strip 12 Snare").click();
    h.run_steps(5);
    let near = h.state().view.scroll_y;
    h.get_by_label("Strip 17 Snare").click();
    h.run_steps(5);
    let far = h.state().view.scroll_y;
    assert!(near <= far && y < far, "{y} {near} {far}");
    // And the other way round: its strip is brought to where it can be seen.
    assert!(h.query_by_label("Strip 29 Snare").is_none());
    let last = h.state().session.document().tracks.iter().last().unwrap().id;
    let mut sel = applause_edit::Selection::new();
    sel.select_track(last);
    h.state_mut().driver.edit.selection = sel;
    h.run_steps(20);
    h.get_by_label("Strip 29 Snare");
}

/// What would be cut out of a clip is seen before it is, and follows the level.
#[test]
fn silence_is_shown_before_it_is_cut() {
    let dir = tempfile::tempdir().unwrap();
    let on = |i: usize| if i / 48_000 % 2 == 0 { 15_000.0 } else { 150.0 };
    let sound = (0..48_000 * 6).map(|i| (on(i) * (i as f32 * 0.05).sin()) as i16);
    let path = wav_of(dir.path(), "Voice.wav", sound);
    let mut h = empty();
    h.state_mut().open_files(vec![path]);
    h.run_steps(5);
    let (track, clip) = {
        let t = h.state().session.document().tracks.iter().last().unwrap();
        (t.id, t.audio_clips.iter().next().unwrap().id)
    };
    let mut sel = applause_edit::Selection::new();
    sel.select_clip(track, clip);
    h.state_mut().driver.edit.selection = sel;
    let act = applause_studio::intent::Intent::act("clip.cut-silence-selected");
    h.state_mut().dispatch(vec![act]);
    h.run_steps(3);
    assert!(h.query_by_label_contains("3 clips are left").is_some());
    assert_eq!(h.state().lanes.quiet.len(), 3);
    // A level under the noise finds none.
    h.event(Event::Text("-60".into()));
    h.run_steps(3);
    assert!(h.query_by_label_contains("never under that").is_some());
    assert!(h.state().lanes.quiet.is_empty());
    for _ in 0..16 {
        h.key_press(egui::Key::ArrowUp);
        h.run_steps(1);
    }
    h.run_steps(2);
    assert_eq!(h.state().lanes.quiet.len(), 3);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    assert!(h.state().lanes.quiet.is_empty());
    assert_eq!(h.state().session.document().track(track).unwrap().audio_clips.len(), 3);
    assert_eq!(h.state().driver.edit.selection.clips().len(), 3);
}

/// An empty song lists the last ones, and a press opens one.
#[test]
fn an_empty_song_offers_to_go_on_with_the_last() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Harbour.applause");
    let mut made = applause_session::Session::new(Default::default());
    made.edit(applause_model::track::TrackCommand::Add {
        id: applause_model::ids::TrackId(7),
        kind: TrackKind::Audio,
        name: "Oboe".into(),
    });
    made.save(&path).unwrap();
    let mut h = empty();
    assert!(h.query_by_label_contains("Go on with").is_none());
    h.state_mut().settings.remember_project(&path, std::time::SystemTime::now());
    h.run_steps(2);
    h.get_by_label("Go on with Harbour").click();
    h.run_steps(5);
    assert_eq!(h.state().session.document().tracks.iter().next().unwrap().name, "Oboe");
    assert!(h.query_by_label_contains("Go on with").is_none());
}
