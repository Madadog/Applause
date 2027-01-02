//! **Making a song of a loop by hand**: the window, its squares, and what comes
//! of them.

use applause_studio_shared as _;

mod song;

use applause_edit::ops::sections;
use applause_model::transport::TransportCommand;
use egui_kittest::kittest::Queryable;
use song::*;

/// The song with its first two bars looped, where bass and keys play, and the
/// window open on them.
fn open() -> Song {
    let mut s = Song::new();
    let (start, end) = (beats(0.0), beats(8.0));
    s.h.state_mut().session.edit_all([TransportCommand::SetLoop { start, end }.into()]);
    s.h.state_mut().perform_own("section.make-song");
    s.h.run_steps(4);
    s
}

#[test]
fn the_song_takes_the_place_of_the_loop_and_undoes_in_one() {
    let mut s = open();
    let (depth, was) = (s.depth(), s.doc().clone());
    s.h.get_by_label("Make the Song").click();
    s.h.run_steps(3);
    let parts: Vec<_> = (sections::sections(s.doc()).into_iter())
        .map(|p| (p.name.clone(), p.len().beats() / 4.0))
        .collect();
    let said = |n: &str, bars| (n.to_string(), bars);
    assert_eq!(parts[..3], [said("Intro", 4.0), said("Verse 1", 8.0), said("Chorus 1", 8.0)]);
    // What came after the loop is after the song.
    assert_eq!(parts[8], said("Chorus", 2.0));
    assert_eq!(s.app().status, "Made a song of 64 bars, 2:08");
    assert!(!s.app().form.open);
    assert_eq!(s.depth(), depth + 1);
    s.undo();
    assert_eq!(s.doc().tracks, was.tracks);
    assert_eq!(s.doc().markers, was.markers);
}

#[test]
fn a_press_on_a_square_goes_round_what_the_track_does_there() {
    let mut s = open();
    for (now, next) in [("plays", "comes in half way"), ("comes in half way", "silent"), ("silent", "plays")] {
        s.h.get_by_label(&format!("Keys in Chorus 1: {now}")).click();
        s.h.run_steps(3);
        s.h.get_by_label(&format!("Keys in Chorus 1: {next}"));
    }
}

#[test]
fn a_press_drawn_along_gives_the_rest_the_same() {
    let mut s = open();
    let at = |s: &Song, label: &str| s.h.get_by_label(label).rect().center();
    let from = at(&s, "Keys in Chorus 1: plays");
    let to = at(&s, "Keys in Chorus 2: plays");
    // Once round, to half way, over the two and the verse between them.
    s.drag(from, to, egui::Modifiers::NONE);
    for part in ["Chorus 1", "Verse 2", "Chorus 2"] {
        s.h.get_by_label(&format!("Keys in {part}: comes in half way"));
    }
    s.h.get_by_label("Keys in Chorus 3: plays");
    // And it is as it was left when it is made again.
    s.h.get_by_label("Make the Song").click();
    s.h.run_steps(3);
    s.undo();
    s.h.state_mut().perform_own("section.make-song");
    s.h.run_steps(3);
    s.h.get_by_label("Keys in Verse 2: comes in half way");
}
