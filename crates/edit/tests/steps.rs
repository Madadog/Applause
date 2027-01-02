//! **The history as a list**: what each step is called, and going about in it.

use applause_edit_shared as _;

use applause_edit::action::Value;
use applause_edit::steps::Named;
use applause_edit::Driver;
use applause_model::track::TrackCommand;
use applause_session::{Config, Session};

fn run(d: &mut Driver, s: &mut Session, id: &str, value: Option<Value>) -> Option<String> {
    let done = d.run(s, id, value).expect(id);
    assert!(done.rejected().is_empty(), "{id}: {:?}", done.rejected());
    done.status
}

fn names(named: &mut Named, s: &Session) -> (Vec<String>, usize) {
    let (names, now) = named.of(s.history(), s.identity());
    (names.to_vec(), now)
}

#[test]
fn steps_are_called_by_what_they_did_and_gone_about_in() {
    let (mut d, mut s) = (Driver::new(), Session::new(Config::default()));
    let mut named = Named::default();
    run(&mut d, &mut s, "track.add-drums", None);
    let track = s.document().tracks[0].id;
    let name = |name: &str| Some(Value::Text(name.into()));
    run(&mut d, &mut s, "track.rename-selected", name("Kit"));
    run(&mut d, &mut s, "clip.add-midi", None);
    run(&mut d, &mut s, "track.toggle-mute-selected", None);
    let want = [
        "Track added: Kit",
        "Track renamed: Kit",
        "Clip added: Kit",
        "Mute on: Kit",
    ];
    let (list, now) = names(&mut named, &s);
    // The first is the drum machine's as well, and is named for the track; by
    // the name it had then.
    assert_eq!(list[0], "Track added: Drums");
    assert_eq!(list[1..], want[1..]);
    assert_eq!(now, 4);

    // A fader that is dragged is one step all the way.
    let to = |db| TrackCommand::SetGain { id: track, db }.into();
    s.edit_all([to(-3.0)]);
    names(&mut named, &s);
    s.edit_all_continuing([to(-6.0)]);
    assert_eq!(names(&mut named, &s).0.last().unwrap(), "Fader: Kit");

    // Three back, and all of them are there still.
    let whole = s.document().clone();
    let said = run(&mut d, &mut s, "edit.undo-steps", Some(Value::Number(3.0)));
    assert_eq!(said.as_deref(), Some("Undid: 3 steps"));
    assert!(s.document().tracks[0].clips.is_empty());
    assert_eq!(names(&mut named, &s), (names(&mut named, &s).0, 2));
    assert_eq!(names(&mut named, &s).0.len(), 5);
    let said = run(&mut d, &mut s, "edit.redo", None);
    assert_eq!(said.as_deref(), Some("Did again: Clip added: Kit"));
    // Further than there is any is as far as there is.
    run(
        &mut d,
        &mut s,
        "edit.undo-steps",
        Some(Value::Number(-50.0)),
    );
    assert_eq!(*s.document(), whole);
    run(&mut d, &mut s, "edit.undo-steps", Some(Value::Number(50.0)));
    assert!(s.document().tracks.is_empty());

    // Something new, and what was undone is gone.
    run(&mut d, &mut s, "track.add-bus", None);
    assert_eq!(
        names(&mut named, &s),
        (vec!["Track added: Bus 1".into()], 1)
    );
}

/// A note written into a part is one note, however many there were.
#[test]
fn a_note_among_others_is_told_of_alone() {
    use applause_model::ids::NoteId;
    use applause_model::note::NoteCommand;
    use applause_time::MusicalTime;
    let (mut d, mut s) = (Driver::new(), Session::new(Config::default()));
    let mut named = Named::default();
    run(&mut d, &mut s, "track.add-midi", None);
    run(&mut d, &mut s, "clip.add-midi", None);
    let track = s.document().tracks[0].id;
    let clip = s.document().tracks[0].clips[0].id;
    let name = s.document().tracks[0].name.clone();
    let add = |n: u64| {
        NoteCommand::Add {
            track,
            clip,
            note: NoteId(9000 + n),
            pitch: 60,
            start: MusicalTime(960 * n as i64),
            len: MusicalTime(480),
            velocity: 0.8,
        }
        .into()
    };
    let mut last = |s: &Session| names(&mut named, s).0.last().unwrap().clone();
    s.edit_all([add(0), add(1), add(2)]);
    assert_eq!(last(&s), format!("3 notes added: {name}"));
    s.edit_all([add(3)]);
    assert_eq!(last(&s), format!("Note added: {name}"));
    let gone = NoteCommand::Remove { track, clip, note: NoteId(9001) };
    s.edit_all([gone.into()]);
    assert_eq!(last(&s), format!("Note removed: {name}"));
}
