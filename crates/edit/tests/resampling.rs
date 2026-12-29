//! **Choosing how carefully recordings are read**, for the project and for the clips
//! that are selected.

use applause_edit_shared as _;

use applause_edit::{Driver, Focus, Selection};
use applause_model::clip::{AudioClip, AudioSource, Care, ClipCommand};
use applause_model::ids::{ClipId, TrackId};
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::transport::TransientCommand;
use applause_session::{Config, Session};
use applause_time::MusicalTime;

const TAPE: TrackId = TrackId(9);

fn at(beats: f64) -> MusicalTime {
    MusicalTime::from_beats(beats)
}

/// A track of two clips, 90 and 91, of one recording, and the first of them selected.
fn two_clips() -> (Session, Driver) {
    let mut s = Session::new(Config::default());
    s.adopt_take(1, vec![vec![0.1; 200_000]]);
    s.edit(TrackCommand::Add {
        id: TAPE,
        kind: TrackKind::Audio,
        name: "Tape".into(),
    });
    for (clip, start) in [(90, 0.0), (91, 4.0)] {
        s.edit(ClipCommand::AddAudio {
            track: TAPE,
            clip: ClipId(clip),
            source: AudioSource::Take(1),
            start: at(start),
            len: at(3.0),
            offset_samples: 0,
        });
    }
    let mut d = Driver::new();
    d.edit.focus = Focus::Arrange;
    select(&mut d, &[90]);
    (s, d)
}

fn select(d: &mut Driver, clips: &[u64]) {
    d.edit.selection = Selection::new();
    for clip in clips {
        d.edit.selection.add_clip(TAPE, ClipId(*clip));
    }
}

fn clips(s: &Session) -> Vec<AudioClip> {
    let tape = s.document().track(TAPE).unwrap();
    tape.audio_clips.iter().cloned().collect()
}

fn cares(s: &Session) -> Vec<Option<Care>> {
    clips(s).iter().map(|c| c.resampling).collect()
}

#[test]
fn the_projects_is_one_of_a_list_with_what_each_is_like() {
    let (mut s, mut d) = two_clips();
    d.run(&mut s, "project.resample-lo-fi", None);
    assert_eq!(s.document().resampling, Care::LoFi);
    assert_eq!(cares(&s), [None, None], "the clips go with it");
    s.undo();
    assert_eq!(s.document().resampling, Care::Best);
    for family in ["project.resample-", "clip.resample-"] {
        let those = d.registry.all().iter().filter(|a| a.id.starts_with(family));
        let lines: Vec<&str> = those.map(|a| a.line).filter(|l| !l.is_empty()).collect();
        assert_eq!(lines, Care::LISTED.map(Care::line));
    }
}

#[test]
fn the_selected_clips_can_have_another_and_go_back_to_the_projects() {
    let (mut s, mut d) = two_clips();
    let done = d.run(&mut s, "clip.resample-dull", None).unwrap();
    assert_eq!(cares(&s), [Some(Care::Dull), None]);
    // At its own speed there is nothing to be heard of it yet, and stretched it keeps
    // its pitch, for which it is not read at another speed.
    let said = done.status.expect("it says so");
    assert!(
        !said.contains("stretched") && said.contains("pitch"),
        "{said}"
    );
    // A tape is.
    d.run(&mut s, "clip.toggle-keep-pitch", None);
    let done = d.run(&mut s, "clip.resample-dull", None).unwrap();
    let said = done.status.expect("it says so");
    assert!(said.contains("stretched"), "{said}");

    select(&mut d, &[90, 91]);
    d.run(&mut s, "clip.resample-eco", None);
    assert_eq!(cares(&s), [Some(Care::Eco); 2]);
    s.undo();
    assert_eq!(cares(&s), [Some(Care::Dull), None], "one step back");
    d.run(&mut s, "clip.resample-project", None);
    assert_eq!(cares(&s), [None, None]);
}

#[test]
fn a_clips_own_goes_wherever_the_clip_goes() {
    let (mut s, mut d) = two_clips();
    d.run(&mut s, "clip.resample-vintage", None);
    s.transport(TransientCommand::Locate { at: at(1.0) });
    d.run(&mut s, "clip.split-at-playhead", None);
    assert_eq!(cares(&s), [Some(Care::Vintage), None, Some(Care::Vintage)]);

    select(&mut d, &[90]);
    d.run(&mut s, "edit.copy", None);
    s.transport(TransientCommand::Locate { at: at(20.0) });
    d.run(&mut s, "edit.paste", None);
    let all = clips(&s);
    let pasted = all.iter().find(|c| c.start >= at(20.0)).expect("a copy");
    assert_eq!(pasted.resampling, Some(Care::Vintage));
}
