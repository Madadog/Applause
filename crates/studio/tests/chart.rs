//! **The chord sheet**: its window, and its pages.

use applause_studio_shared as _;

mod song;

use applause_model::ids::MarkerId;
use applause_model::marker::MarkerCommand;
use applause_studio::chart;
use applause_studio::pdf::Paper;
use egui_kittest::kittest::Queryable;
use song::*;

fn pages(pdf: &[u8]) -> usize {
    let text = String::from_utf8_lossy(pdf);
    text.matches("/Type /Page").count() - text.matches("/Type /Pages").count()
}

#[test]
fn a_long_song_goes_on_over_the_page_and_every_part_is_on_one() {
    let mut s = Song::new();
    let heard = applause_edit::harmony::of(s.doc());
    let short = chart::of(s.doc(), &heard, &Default::default());
    assert_eq!(short.parts.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Verse", "Chorus"]);
    assert_eq!(pages(&chart::pdf(&short, "Short", Paper::A4)), 1);
    let mut long = short.clone();
    long.parts = short.parts.iter().cycle().take(30).cloned().collect();
    assert_eq!(pages(&chart::pdf(&long, "Long", Paper::A4)), 3);
    // One with more words than a page has lines is broken between them.
    long.parts.truncate(1);
    long.parts[0].words = vec!["On and on it goes".into(); 120];
    assert!(pages(&chart::pdf(&long, "Words", Paper::Letter)) >= 3);
    let (id, at) = (MarkerId(900), beats(4.0));
    s.h.state_mut().session.edit_all([MarkerCommand::Add { id, at, name: "Lift".into() }.into()]);
    assert_eq!(chart::of(s.doc(), &heard, &Default::default()).parts.len(), 3);
}

#[test]
fn it_is_copied_as_text_with_the_words_of_the_notepad() {
    let mut s = Song::new();
    let text = "Verse\nOver the hill\n\nbar 3\nAnd away".to_string();
    s.h.state_mut().session.edit_all([applause_model::words::WordsCommand::Set { text }.into()]);
    s.h.state_mut().perform_own("project.chord-sheet");
    s.h.run_steps(4);
    s.h.get_by_label("Page 1 of the chord sheet");
    s.h.get_by_label("Copy as Text").click();
    s.h.run_steps(1);
    let out = &s.h.output().platform_output.commands;
    let copied = out.iter().find_map(|c| match c {
        egui::OutputCommand::CopyText(t) => Some(t.clone()),
        _ => None,
    });
    let copied = copied.expect("it is on the clipboard");
    assert!(copied.contains("[Verse]\n|") && copied.contains("|\nOver the hill\n"), "{copied}");
    assert!(copied.contains("[Chorus]\n|") && copied.contains("And away"), "{copied}");
}
