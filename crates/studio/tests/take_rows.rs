//! **The best of several takes**, by a drag along the rows they are on.

use applause_studio_shared as _;

mod song;

use applause_model::clip::{AudioSource, ClipCommand};
use applause_model::ids::{ClipId, CompId};
use applause_model::takes::TakeCommand;
use applause_studio::intent::Intent;
use egui::{Modifiers, Pos2};
use song::*;

/// Three passes of the voice over beats 8 to 12, the last of them heard, and
/// their rows open.
fn passes() -> Song {
    let mut s = Song::new();
    let mut cmds: Vec<applause_model::document::Command> = Vec::new();
    let comp = CompId(900);
    let mut heard = SUNG;
    for n in [501, 502] {
        let (start, len) = (beats(8.0), beats(4.0));
        let (clip, source) = (ClipId(n), AudioSource::Take(n));
        cmds.push(ClipCommand::AddAudio { track: VOICE, clip, source, start, len, offset_samples: 0 }.into());
        cmds.push(TakeCommand::Stash { track: VOICE, comp, stash: heard, active: clip }.into());
        heard = clip;
    }
    s.h.state_mut().dispatch(vec![Intent::Command(cmds)]);
    s.h.state_mut().takes_open.insert(VOICE);
    s.h.run_steps(3);
    s
}

/// On row `k` of the takes, at a beat.
fn on(s: &Song, k: usize, beat: f64) -> Pos2 {
    let (row, _) = applause_studio::takes::in_row(s.doc().track(VOICE).unwrap(), k)[0];
    let r = s.h.ctx.read_response(applause_studio::arrange::take_id(VOICE, row.id())).unwrap().rect;
    egui::pos2(s.x(beat), r.center().y)
}

/// What is heard of the voice: where, how long, and which pass.
fn heard(s: &Song) -> Vec<(f64, f64, u64)> {
    let clips = s.doc().track(VOICE).unwrap().audio_clips.iter();
    let of = |c: &applause_model::clip::AudioClip| match c.source {
        AudioSource::Take(n) => n,
        _ => 0,
    };
    let mut v: Vec<_> = clips.map(|c| (c.start.beats(), c.len.beats(), of(c))).collect();
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    v
}

#[test]
fn a_drag_along_a_take_has_that_part_of_it_heard() {
    let mut s = passes();
    let before = heard(&s);
    assert_eq!(before, [(8.0, 4.0, 502)]);
    let depth = s.depth();
    let (from, to) = (on(&s, 0, 9.0), on(&s, 0, 11.0));
    s.drag(from, to, Modifiers::NONE);
    let now = heard(&s);
    assert_eq!(now.iter().map(|h| (h.0, h.1)).collect::<Vec<_>>(), [(8.0, 1.0), (9.0, 2.0), (11.0, 1.0)]);
    assert_ne!(now[1].2, 502);
    assert_eq!((now[0].2, now[2].2), (502, 502));
    assert_eq!(s.depth(), depth + 1);
    // The rows are still a take each: every piece on the row it was on.
    for k in 0..3 {
        let row = applause_studio::takes::in_row(s.doc().track(VOICE).unwrap(), k);
        assert_eq!(row.len(), 3, "row {k}");
    }
    // Another over that and what is beside it.
    let (from, to) = (on(&s, 1, 10.0), on(&s, 1, 11.9));
    s.drag(from, to, Modifiers::NONE);
    let now = heard(&s);
    let over: Vec<_> = now.iter().filter(|h| h.0 >= 10.0).map(|h| h.2).collect();
    assert!(over.iter().all(|n| *n == over[0]) && over[0] != now[1].2, "{now:?}");
    s.undo();
    s.undo();
    assert_eq!(heard(&s), before);
}

#[test]
fn along_the_one_that_is_heard_already_nothing_changes() {
    let mut s = passes();
    let depth = s.depth();
    let row = (0..3).find(|k| applause_studio::takes::in_row(s.doc().track(VOICE).unwrap(), *k)[0].1);
    let row = row.expect("one of them is heard");
    let (from, to) = (on(&s, row, 9.0), on(&s, row, 11.0));
    s.drag(from, to, Modifiers::NONE);
    assert_eq!((heard(&s), s.depth()), (vec![(8.0, 4.0, 502)], depth));
}

#[test]
fn a_press_on_a_takes_name_has_all_of_it_heard() {
    let mut s = passes();
    let (from, to) = (on(&s, 0, 9.0), on(&s, 0, 11.0));
    s.drag(from, to, Modifiers::NONE);
    assert_eq!(heard(&s).len(), 3);
    let depth = s.depth();
    // Of the best of two, one is heard from end to end again.
    for (k, source) in [(1, 501), (2, 502)] {
        let y = on(&s, k, 9.0).y;
        s.click(egui::pos2(60.0, y), egui::PointerButton::Primary, 1, Modifiers::NONE);
        s.h.run_steps(30);
        assert!(heard(&s).iter().all(|c| c.2 == source), "{:?}", heard(&s));
        assert_eq!(heard(&s).iter().map(|c| c.1).sum::<f64>(), 4.0);
    }
    assert_eq!(s.depth(), depth + 2);
}
