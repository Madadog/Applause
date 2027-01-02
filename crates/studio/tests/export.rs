//! **The Export window** ([`applause_studio::export`]): what is chosen in it is
//! what the file is, and while one is made nothing else is.

use applause_studio_shared as _;

use applause_model::marker::MarkerCommand;
use applause_studio::fixture::Shape;
use applause_studio::{App, Intent};
use applause_time::MusicalTime;
use egui::vec2;
use egui_kittest::{kittest::Queryable, Harness};

fn app(mut app: App) -> Harness<'static, App> {
    app.mixer = false;
    let mut h = Harness::builder()
        .with_size(vec2(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
    h.run();
    h.state_mut()
        .dispatch(vec![Intent::act("project.export-audio")]);
    h.run();
    h
}

fn press(h: &mut Harness<'static, App>, label: &str) {
    h.get_by_label(label).click();
    h.run();
}

#[test]
fn a_file_is_what_was_chosen_and_the_window_says_what_came_of_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = app(App::demo(Shape::demo()));
    for label in ["FLAC", "16 bits", "The whole song"] {
        press(&mut h, label);
    }
    h.state_mut().settings.export.loud = applause_studio::export::Loud::Streaming;
    h.state_mut().settings.folders.exports = Some(dir.path().to_path_buf());
    press(&mut h, "Export…");
    // Both windows have one name, and are two: egui writes a complaint over what it takes for one.
    let complaint = |s: &egui::epaint::ClippedShape| match &s.shape {
        egui::Shape::Text(t) => t.galley.text().contains("use of widget"),
        _ => false,
    };
    assert!(!h.output().shapes.iter().any(complaint));
    h.get_by_label("Export").click();
    h.step();
    h.step();
    assert!(h.state().session.exporting().is_some());
    // Nothing else is done meanwhile.
    let was = h.state().session.document().clone();
    h.state_mut().dispatch(vec![
        Intent::act("track.add-midi"),
        Intent::act("transport.play"),
    ]);
    h.step();
    assert_eq!(*h.state().session.document(), was);
    let from = std::time::Instant::now();
    while h.state().session.exporting().is_some() {
        assert!(from.elapsed().as_secs() < 120);
        std::thread::sleep(std::time::Duration::from_millis(20));
        h.step();
    }
    h.run();
    let made = h.state().export.came.clone().unwrap().unwrap();
    assert_eq!(made.paths[0].extension().unwrap(), "flac");
    assert!(std::fs::read(&made.paths[0]).unwrap().starts_with(b"fLaC"));
    h.get_by_label_contains("LUFS, highest peak");
    // Where that was is another folder each time.
    h.state_mut().status.clear();
    h.run();
    h.snapshot("export-done");
}

#[test]
fn the_sections_of_the_song_are_a_file_each() {
    let dir = tempfile::tempdir().unwrap();
    let mut demo = App::demo(Shape::demo());
    // The demo's second section begins after the last of its clips.
    let (id, at) = (demo.session.document().markers[1].id, MusicalTime::BEAT * 12);
    demo.session.edit(MarkerCommand::Move { id, at });
    let mut h = app(demo);
    for label in ["The whole song", "A file from each section", "MP3"] {
        press(&mut h, label);
    }
    h.get_by_label_contains("2 files, about");
    h.state_mut().status.clear();
    h.run();
    h.snapshot("export-sections");
    h.state_mut().settings.folders.exports = Some(dir.path().to_path_buf());
    press(&mut h, "Export…");
    h.get_by_label("Export Here").click();
    h.step();
    h.step();
    let from = std::time::Instant::now();
    while h.state().session.exporting().is_some() {
        assert!(from.elapsed().as_secs() < 120);
        std::thread::sleep(std::time::Duration::from_millis(20));
        h.step();
    }
    h.run();
    let made = h.state().export.came.clone().unwrap().unwrap();
    assert_eq!(made.paths.len(), 2);
    assert_eq!(made.paths[0], dir.path().join("01-Section A.mp3"));
    // How loud each is, and which of them it is.
    assert_eq!(made.each.len(), 2);
    assert_eq!(made.each[0].name, "Section A");
    let whole: f64 = made.each.iter().map(|m| m.seconds).sum();
    assert!((whole - made.seconds).abs() < 0.001);
    h.get_by_label("1  Section A");
    let bytes = std::fs::read(&made.paths[1]).unwrap();
    let number: Vec<u8> = "2/2".encode_utf16().flat_map(u16::to_le_bytes).collect();
    assert!(bytes[..400].windows(6).any(|w| w == number));
}

#[test]
fn opus_is_not_for_a_file_from_each_track() {
    let mut h = app(App::demo(Shape::demo()));
    press(&mut h, "Opus");
    h.get_by_label("160 kbit/s");
    press(&mut h, "A file from each track");
    assert_eq!(h.state().settings.export.format().ending(), "flac");
    h.snapshot("export-tracks");
    // And it is one again for the mix.
    press(&mut h, "The mix");
    assert_eq!(h.state().settings.export.format().ending(), "opus");
}

/// An MP3 has sizes of its own, and the title, the artist and the album go into the file.
/// Who it is by is there again for the next song, and the title is not.
#[test]
fn an_mp3_says_what_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = app(App::demo(Shape::demo()));
    press(&mut h, "Opus");
    press(&mut h, "96 kbit/s");
    press(&mut h, "MP3");
    press(&mut h, "192 kbit/s");
    for (field, what) in [("Title", "Blue Hour"), ("Artist", "The Applause"), ("Album", "First")] {
        h.get_by_label(field).click();
        h.run();
        h.get_by_label(field).type_text(what);
        h.run();
    }
    h.snapshot("export-mp3");
    // A picture that is none is said before anything is asked.
    let cover = dir.path().join("front.jpg");
    std::fs::write(&cover, b"no picture").unwrap();
    h.state_mut().settings.export.cover = Some(cover.clone());
    press(&mut h, "Export…");
    h.get_by_label("a cover has to be a JPEG or a PNG");
    std::fs::write(&cover, b"\xff\xd8\xff and so on").unwrap();
    assert_eq!(h.state().export.title.as_deref(), Some("Blue Hour"));
    h.state_mut().settings.folders.exports = Some(dir.path().to_path_buf());
    press(&mut h, "Export…");
    h.get_by_label("Export").click();
    h.step();
    h.step();
    let made = h.state_mut().session.finish_export().unwrap().unwrap();
    assert_eq!(made.paths[0].extension().unwrap(), "mp3");
    let bytes = std::fs::read(&made.paths[0]).unwrap();
    let has = |s: &str| {
        let s: Vec<u8> = s.encode_utf16().flat_map(u16::to_le_bytes).collect();
        bytes.windows(s.len()).any(|w| w == s)
    };
    assert!(bytes[..600].windows(13).any(|w| w == b"\xff\xd8\xff and so on"));
    assert!(has("Blue Hour") && has("The Applause") && has("First"));
}

/// Clips that overlap are one file, those of one name are told apart, and one is asked for by
/// selecting its clip.
#[test]
fn each_sound_is_a_file() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = app(App::demo(Shape::demo()));
    press(&mut h, "The whole song");
    press(&mut h, "A file from each sound");
    press(&mut h, "Mono");
    h.state_mut().status.clear();
    h.run();
    h.snapshot("export-sounds");
    press(&mut h, "Close");
    h.state_mut().dispatch(vec![Intent::act("edit.select-none"), Intent::act("project.export-sounds")]);
    h.run();
    assert!(h.state().export.part == applause_studio::export::Part::Song);
    h.state_mut().settings.folders.exports = Some(dir.path().to_path_buf());
    press(&mut h, "Export…");
    h.get_by_label("Export Here").click();
    h.step();
    h.step();
    let made = h.state_mut().session.finish_export().unwrap().unwrap();
    let doc = h.state().session.document().clone();
    let all = applause_edit::ops::apart::sounds(&doc, (MusicalTime::ZERO, MusicalTime::BEAT * 1000), None);
    assert_eq!(made.paths.len(), all.len());
    assert_eq!(made.paths[0].parent().unwrap(), dir.path());
    // One channel, which a WAV says there.
    let bytes = std::fs::read(&made.paths[0]).unwrap();
    let fmt = bytes.windows(4).position(|w| w == b"fmt ").unwrap();
    assert_eq!(bytes[fmt + 10], 1);
}
