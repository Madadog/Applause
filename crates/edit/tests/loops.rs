//! **The library in a song**: parts put on tracks, taken apart, followed and
//! written again, all through the driver as a frontend would.

use applause_edit_shared as _;

use applause_edit::action::{Edit, Outcome};
use applause_edit::loops::cast::preset;
use applause_edit::loops::catalogue::entries;
use applause_edit::loops::place::{made_with, place, rewrite, Onto, Placed};
use applause_edit::loops::sound::Sounds;
use applause_edit::loops::{Chair, Changes, Form, Ground, Kind, PartKind, Piece, Recipe};
use applause_edit::{Driver, Focus, Selection};
use applause_model::automation::AutomationCommand;
use applause_model::clip::{Clip, ClipCommand};
use applause_model::curve::Interp;
use applause_model::document::Document;
use applause_model::drums::MapRef;
use applause_model::ids::{ClipId, TrackId};
use applause_model::note::{Note, NoteCommand};
use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
use applause_model::track::{Track, TrackCommand, TrackKind};
use applause_model::Command;
use applause_session::{Config, Session};
use applause_time::MusicalTime;

const BAR: MusicalTime = MusicalTime(7680);

struct Desk {
    driver: Driver,
    s: Session,
}

impl Desk {
    fn new() -> Self {
        Desk {
            driver: Driver::new(),
            s: Session::new(Config::default()),
        }
    }

    fn doc(&self) -> &Document {
        self.s.document()
    }

    fn put(&mut self, recipe: &Recipe, bar: i64, onto: Onto) -> Result<Placed, String> {
        let ground = Ground::without(self.doc(), &[]);
        let at = BAR * bar;
        let bars = ground.lap(recipe, at).iter().map(|p| p.1).sum();
        let len = ground.bars(at, bars);
        let doc = self.s.document().clone();
        let span = (at, len);
        let placed = place(
            &doc,
            &ground,
            recipe,
            span,
            onto,
            &Sounds::Builtin,
            self.s.ids(),
        )?;
        let out = Outcome::commands(placed.commands.clone());
        let done = self.driver.apply(&mut self.s, out);
        assert!(done.rejected().is_empty(), "{:?}", done.rejected());
        self.s.undo();
        assert_eq!(*self.doc(), doc, "one undo step");
        self.s.redo();
        Ok(placed)
    }

    fn clip(&self, at: (TrackId, ClipId)) -> &Clip {
        let t = self.doc().track(at.0).unwrap();
        t.clips.iter().find(|c| c.id == at.1).unwrap()
    }

    fn act(&mut self, id: &str, clips: &[(TrackId, ClipId)]) -> String {
        let mut sel = Selection::new();
        for (t, c) in clips {
            sel.add_clip(*t, *c);
        }
        let out = Outcome {
            edits: vec![Edit::Selection(sel), Edit::Focus(Focus::Arrange)],
            ..Outcome::nothing()
        };
        self.driver.apply(&mut self.s, out);
        let done = self.driver.run(&mut self.s, id, None).expect(id);
        assert!(done.rejected().is_empty(), "{id}: {:?}", done.rejected());
        done.status.unwrap_or_default()
    }
}

fn pitches(c: &Clip) -> Vec<u8> {
    let mut notes: Vec<_> = c.notes.iter().map(|n| (n.start, n.pitch)).collect();
    notes.sort_unstable();
    notes.into_iter().map(|n| n.1).collect()
}

fn as_written(c: &Clip) -> bool {
    c.made.as_ref().unwrap().is_as_written(c)
}

fn pop(key: &str) -> Option<Changes> {
    Some(Changes::new(
        "pop",
        applause_model::harmony::Key::parse(key).unwrap(),
    ))
}

#[test]
fn a_section_into_empty_space_makes_three_tracks_that_can_play_it() {
    let mut d = Desk::new();
    let mut r = Recipe::new("section/rock");
    r.changes = pop("G");
    let placed = d.put(&r, 2, Onto::Best(None)).unwrap();
    assert_eq!(placed.clips.len(), 3);
    assert_eq!(d.doc().tracks.len(), 3);
    for (i, &at) in placed.clips.iter().enumerate() {
        let c = d.clip(at);
        assert_eq!(c.start, BAR * 2);
        assert!(c.notes.len() > 8 && as_written(c), "{i}");
        assert!(c.notes.iter().all(|n| n.start + n.len <= c.len));
        let t = d.doc().track(at.0).unwrap();
        let want = match i {
            0 => BuiltinId::DrumMachine,
            _ => BuiltinId::Strings,
        };
        let own = t.instrument.as_ref().unwrap();
        assert_eq!(own.plugin, PluginRef::Builtin(want), "{}", t.name);
    }
    let faders = d.doc().tracks.iter().map(|t| t.gain_db);
    assert!(
        faders.skip(1).all(|db| db != 0.0),
        "each as loud as it is meant to be"
    );
    // Another at the same place takes the place of the first, on its tracks.
    r.reseed(7);
    let again = d.put(&r, 2, Onto::Best(None)).unwrap();
    assert_eq!(d.doc().tracks.len(), 3);
    assert!(d.doc().tracks.iter().all(|t| t.clips.len() == 1));
    // One that has been worked on does not.
    let (track, clip) = again.clips[1];
    let note = d.clip((track, clip)).notes[0].id;
    d.s.edit(NoteCommand::Remove { track, clip, note });
    d.put(&r, 2, Onto::Best(None)).unwrap();
    assert_eq!(d.doc().tracks.len(), 4, "a new bass track beside it");
}

fn any(f: impl Fn(&Recipe) -> bool) -> Recipe {
    applause_edit::loops::catalogue::entries()
        .iter()
        .map(|e| Recipe::new(e.id))
        .find(f)
        .unwrap()
}

#[test]
fn drums_go_through_the_map_of_the_track_they_land_on() {
    let mut d = Desk::new();
    d.driver.run(&mut d.s, "track.add-drums", None).unwrap();
    let t = d.doc().tracks[0].id;
    let kick = Recipe {
        without: Piece::ALL
            .iter()
            .copied()
            .filter(|p| *p != Piece::Kick)
            .collect(),
        ..any(|r| r.genre() == "House/Classic")
    };
    let plain = d.put(&kick, 0, Onto::Track(t)).unwrap();
    assert!(pitches(d.clip(plain.clips[0])).iter().all(|p| *p == 36));
    // A kit that keeps its kick somewhere else.
    let map = applause_model::drums::map::builtins()
        .iter()
        .find(|m| m.map.note_for(Piece::Kick).is_some_and(|n| n != 36))
        .unwrap();
    let value = Some(applause_edit::Value::Text(map.id.into()));
    d.act("edit.select-none", &[]);
    let mut sel = Selection::new();
    sel.select_track(t);
    let out = Outcome {
        edits: vec![Edit::Selection(sel)],
        ..Outcome::nothing()
    };
    d.driver.apply(&mut d.s, out);
    d.driver.run(&mut d.s, "drums.set-map", value).unwrap();
    let is = d.doc().track(t).unwrap().drums.as_ref().unwrap();
    assert_eq!(is.map, MapRef::builtin(map.id));
    let there = d.put(&kick, 20, Onto::Track(t)).unwrap();
    let want = map.map.note_for(Piece::Kick).unwrap();
    let c = d.clip(there.clips[0]);
    assert!(pitches(c).iter().all(|p| *p == want));
    assert!(as_written(c));
    // And a bass line has no business there.
    let bass = Recipe::new("bass/walking");
    let said = d.put(&bass, 40, Onto::Track(t)).unwrap_err();
    assert!(said.contains("is a drum track"), "{said}");
}

#[test]
fn a_bass_line_follows_the_chords_and_follows_them_again() {
    let mut d = Desk::new();
    let mut chords = any(|r| r.players() == [Chair::Chords] && r.genre() == "Pop/Piano");
    chords.changes = pop("C");
    let c = d.put(&chords, 0, Onto::New).unwrap().clips[0];
    let b = d
        .put(&Recipe::new("bass/walking"), 0, Onto::New)
        .unwrap()
        .clips[0];
    let first = pitches(d.clip(b));
    assert_eq!(d.act("loop.follow-chords", &[b]), "It comes out the same");
    // The chords up a tone: the bass stays where it was until it is asked.
    let up: Vec<Command> = (d.clip(c).notes.iter())
        .map(|n| {
            NoteCommand::Move {
                track: c.0,
                clip: c.1,
                note: n.id,
                pitch: n.pitch + 2,
                start: n.start,
            }
            .into()
        })
        .collect();
    d.s.edit_all(up);
    assert_eq!(pitches(d.clip(b)), first);
    assert_eq!(d.act("loop.follow-chords", &[b]), "Wrote the clip again");
    let second = pitches(d.clip(b));
    assert_ne!(second, first);
    assert_eq!(second[0] % 12, (first[0] + 2) % 12, "D where C was");
    assert!(as_written(d.clip(b)));
    d.s.undo();
    assert_eq!(pitches(d.clip(b)), first);
    // With nothing else in the song there is nothing to follow.
    d.s.edit(TrackCommand::Remove { id: c.0 });
    assert!(d.act("loop.follow-chords", &[b]).contains("no chords"));
}

#[test]
fn turning_a_knob_writes_the_whole_section_again_and_the_clips_stay_what_they_are() {
    let mut d = Desk::new();
    let mut r = any(|r| r.players().len() == 3 && r.genre() == "Blues/Shuffle");
    r.changes = pop("A");
    let placed = d.put(&r, 0, Onto::New).unwrap();
    let (track, clip) = placed.clips[1];
    let all = made_with(d.doc(), track, clip);
    assert_eq!(all.len(), 3);
    let mut next = d.clip((track, clip)).made.as_ref().unwrap().recipe.clone();
    next.knobs.all.set("fill_every", 1.0);
    let ground = Ground::around(d.doc(), &all);
    let doc = d.doc().clone();
    let cmds = rewrite(&doc, &ground, &all, &next, d.s.ids());
    d.s.edit_all(cmds);
    for at in &all {
        let c = d.clip(*at);
        assert!(as_written(c));
        assert!(c.made.as_ref().unwrap().recipe.chair.is_some());
    }
    let drums = placed.clips[0];
    assert_ne!(pitches(d.clip(drums)), {
        let c = doc
            .track(drums.0)
            .unwrap()
            .clips
            .iter()
            .find(|c| c.id == drums.1);
        pitches(c.unwrap())
    });
    assert_eq!(made_with(d.doc(), track, clip).len(), 3);
    // Written again with nothing changed, nothing is.
    let doc = d.doc().clone();
    assert!(rewrite(&doc, &ground, &all, &next, d.s.ids()).is_empty());
    // A plan that is longer makes longer clips of those that were once round.
    next.form = Form::Song(vec![
        (PartKind::Main, 8),
        (PartKind::Fill, 1),
        (PartKind::Main, 8),
    ]);
    let cmds = rewrite(&doc, &ground, &all, &next, d.s.ids());
    d.s.edit_all(cmds);
    assert!(all.iter().all(|at| d.clip(*at).len == BAR * 17));
}

#[test]
fn the_halves_of_a_split_clip_are_each_their_own_bars_of_it() {
    let mut d = Desk::new();
    let mut r = Recipe::new("bass/walking");
    r.changes = pop("C");
    let (track, clip) = d.put(&r, 0, Onto::New).unwrap().clips[0];
    let whole = pitches(d.clip((track, clip)));
    let len = d.clip((track, clip)).len;
    d.s.transport(applause_model::TransientCommand::Locate { at: BAR * 3 });
    d.act("clip.split-at-playhead", &[(track, clip)]);
    let t = d.doc().track(track).unwrap();
    assert_eq!(t.clips.len(), 2);
    let ids: Vec<ClipId> = t.clips.iter().map(|c| c.id).collect();
    let both: Vec<_> = ids.iter().map(|c| (track, *c)).collect();
    assert!(both.iter().all(|at| as_written(d.clip(*at))));
    d.act("loop.another-take", &both);
    let halves = |d: &Desk| -> Vec<u8> {
        let mut clips: Vec<&Clip> = both.iter().map(|at| d.clip(*at)).collect();
        clips.sort_by_key(|c| c.start);
        clips.iter().flat_map(|c| pitches(c)).collect()
    };
    let lens: i64 = both.iter().map(|at| d.clip(*at).len.0).sum();
    assert_eq!(lens, len.0, "neither half has grown");
    let mut seeded = r.clone();
    let half = d.clip(both[0]).made.as_ref().unwrap();
    seeded.reseed(half.recipe.seed());
    let mut other = Desk::new();
    let at = other.put(&seeded, 0, Onto::New).unwrap().clips[0];
    // Takes differ from each other, so ask for the same one.
    let g = Ground::around(d.doc(), &both);
    let doc = d.doc().clone();
    let cmds = rewrite(&doc, &g, &both, &seeded, d.s.ids());
    d.s.edit_all(cmds);
    assert_eq!(halves(&d), pitches(other.clip(at)));
    assert!(!whole.is_empty());
}

#[test]
fn copies_remember_and_a_clip_can_be_made_to_forget() {
    let mut d = Desk::new();
    let mut r = Recipe::new("bass/walking");
    r.changes = pop("C");
    let at = d.put(&r, 0, Onto::New).unwrap().clips[0];
    d.act("edit.duplicate", &[at]);
    let t = d.doc().track(at.0).unwrap();
    assert_eq!(t.clips.len(), 2);
    assert!(t.clips.iter().all(as_written));
    d.s.edit(ClipCommand::SetMuted {
        track: at.0,
        clip: at.1,
        muted: true,
    });
    assert!(as_written(d.clip(at)));
    d.act("loop.forget", &[at]);
    assert!(d.clip(at).made.is_none());
    d.s.undo();
    assert!(d.clip(at).made.is_some());
}

#[test]
fn onto_a_blank_track_it_brings_an_instrument_and_onto_one_with_its_own_it_does_not() {
    let mut d = Desk::new();
    let blank = TrackId(500);
    d.s.edit(TrackCommand::Add {
        id: blank,
        kind: TrackKind::Midi,
        name: "Track".into(),
    });
    let mut r = Recipe::new("bass/walking");
    r.changes = pop("C");
    d.put(&r, 0, Onto::Best(Some(blank))).unwrap();
    let t = d.doc().track(blank).unwrap();
    let own = t.instrument.clone().unwrap();
    assert_eq!(own.plugin, PluginRef::Builtin(BuiltinId::Strings));
    let upright = preset(BuiltinId::Strings, "Upright Bass").unwrap().0;
    let upright: Vec<(u32, f64)> = upright.iter().map(|&(p, v)| (p, f64::from(v))).collect();
    assert_eq!(own.params, upright, "a preset and nothing else");
    d.put(&r, 30, Onto::Best(Some(blank))).unwrap();
    let t = d.doc().track(blank).unwrap();
    assert_eq!(t.instrument, Some(own));
    assert_eq!((t.clips.len(), d.doc().tracks.len()), (2, 1));
}

/// A chord part stands a little to one side and is as loud as it is meant to
/// be, unless the track has been mixed already.
#[test]
fn a_new_part_is_mixed_and_a_fader_that_was_moved_is_left() {
    let mut d = Desk::new();
    let mut r = Recipe::new("section/motown");
    r.changes = pop("C");
    let placed = d.put(&r, 0, Onto::New).unwrap();
    let mix: Vec<f32> = d.doc().tracks.iter().map(|t| t.pan).collect();
    assert_eq!(mix[..2], [0.0, 0.0], "drums and bass in the middle");
    assert!(mix[2] != 0.0 && mix[2].abs() < 0.3, "{mix:?}");

    // Moved by hand, it stays there when another part takes its place.
    let (track, _) = placed.clips[2];
    d.s.edit(TrackCommand::SetGain {
        id: track,
        db: -9.0,
    });
    d.s.edit(TrackCommand::SetPan {
        id: track,
        pan: 0.6,
    });
    let mut other = Recipe::new("comp/strings");
    other.changes = pop("C");
    let put = d.put(&other, 0, Onto::Best(Some(track))).unwrap();
    assert_eq!(put.clips[0].0, track);
    let t = d.doc().track(track).unwrap();
    assert_eq!((t.gain_db, t.pan), (-9.0, 0.6));
}

/// The curve of the wheel's lane on the first track, as bars and how far up.
fn wheel(d: &Desk) -> Vec<(i64, f64)> {
    let lanes = &d.doc().tracks[0].lanes;
    let points = lanes.iter().flat_map(|l| l.curve.points());
    points.map(|p| (p.at.0 / BAR.0, p.value)).collect()
}

/// An organ's loudspeaker is in a lane of its track, which comes and goes with
/// the part, and is let be once somebody has drawn on it.
#[test]
fn an_organ_turns_its_loudspeaker_up_in_a_lane_that_goes_with_the_part() {
    let mut d = Desk::new();
    let mut organ = Recipe::new("comp/organ");
    organ.changes = pop("C");
    let (track, clip) = d.put(&organ, 0, Onto::New).unwrap().clips[0];
    let laps = d.clip((track, clip)).len.0 / BAR.0 / 4;
    let fast: Vec<i64> = (0..laps).map(|i| i * 4 + 3).collect();
    let up = |d: &Desk| -> Vec<i64> {
        let up = wheel(d).into_iter().filter(|p| p.1 == 127.0);
        up.map(|p| p.0).collect()
    };
    assert_eq!(up(&d), fast);
    assert_eq!(
        wheel(&d).last().unwrap(),
        &(laps * 4, 0.0),
        "and is left at rest"
    );

    // The next one beside it is on the same lane.
    d.put(&organ, laps * 4, Onto::Best(Some(track))).unwrap();
    assert_eq!(d.doc().tracks[0].lanes.len(), 1);
    assert_eq!(up(&d).len(), 2 * fast.len());
    d.s.undo();
    assert_eq!(up(&d), fast);

    // Another part in its place takes the turns with it.
    let mut other = Recipe::new("comp/piano-pop");
    other.changes = pop("C");
    let put = d.put(&other, 0, Onto::Best(Some(track))).unwrap();
    assert_eq!(put.clips[0].0, track);
    assert_eq!(wheel(&d), []);
    d.s.undo();
    assert_eq!(up(&d), fast);

    // But not what somebody has drawn.
    let lane = d.doc().tracks[0].lanes[0].id;
    let at = BAR * 2;
    d.s.edit(AutomationCommand::SetPoint {
        track,
        lane,
        at,
        value: 64.0,
        interp: Interp::Hold,
        tension: 0.0,
    });
    let drawn = wheel(&d);
    d.put(&other, 0, Onto::Best(Some(track))).unwrap();
    assert_eq!(wheel(&d), drawn);
}

/// What a player does to the notes is on the notes, is there again when they
/// are written again, and is not put on notes that go to another instrument.
#[test]
fn a_hand_on_the_notes_comes_with_them_and_only_where_it_means_something() {
    let mut d = Desk::new();
    let mut acid = Recipe::new("bass/acid");
    acid.changes = pop("Am");
    let at = d.put(&acid, 0, Onto::New).unwrap().clips[0];
    let bent = |c: &Clip| {
        let of = |n: &Note| n.expression.modulation.iter().map(|p| p.value).sum::<f32>();
        c.notes.iter().map(of).sum::<f32>()
    };
    let was = bent(d.clip(at));
    assert!(was > 1.0 && as_written(d.clip(at)));

    // Written again over the same changes, it comes out the same.
    let clips = [at];
    let ground = Ground::without(d.doc(), &clips);
    let again = rewrite(&d.doc().clone(), &ground, &clips, &acid, d.s.ids());
    assert_eq!(again, []);
    let mut lower = acid.clone();
    lower.changes = pop("Dm");
    let again = rewrite(&d.doc().clone(), &ground, &clips, &lower, d.s.ids());
    assert!(!again.is_empty());
    d.s.edit_all(again);
    assert!(as_written(d.clip(at)));
    assert!((bent(d.clip(at)) / was - 1.0).abs() < 0.5, "it opens still");

    // On an instrument of the user's own the notes are only notes.
    let mut other = Desk::new();
    let id = other.s.ids().track();
    let (kind, name) = (TrackKind::Midi, "Mine".to_string());
    other.s.edit(TrackCommand::Add { id, kind, name });
    let pid = other.s.ids().processor();
    other.s.edit(PluginCommand::Insert {
        track: id,
        slot: PluginSlot::Instrument,
        id: pid,
        plugin: PluginRef::Builtin(BuiltinId::PolySynth),
    });
    let at = other.put(&acid, 0, Onto::Track(id)).unwrap().clips[0];
    assert_eq!(bent(other.clip(at)), 0.0);
}

/// Somebody trying one bass line after another at the same place hears each on
/// its own instrument, until they have made one of them theirs.
#[test]
fn one_that_takes_the_place_of_another_brings_its_own_instrument() {
    let mut d = Desk::new();
    let try_out = |d: &mut Desk, id: &str| {
        let mut r = Recipe::new(id);
        r.changes = pop("A");
        d.put(&r, 0, Onto::Best(None)).unwrap().clips[0].0
    };
    let on = |d: &Desk, id: TrackId| d.doc().track(id).unwrap().instrument.clone().unwrap();
    let track = try_out(&mut d, "bass/walking");
    let upright = d.doc().track(track).unwrap().clone();
    assert_eq!(try_out(&mut d, "bass/drill"), track);
    let sub = d.doc().track(track).unwrap().clone();
    let plugin = |t: &Track| t.instrument.as_ref().unwrap().plugin.clone();
    assert_eq!(plugin(&sub), PluginRef::Builtin(BuiltinId::Fm));
    assert_ne!(sub.gain_db, upright.gain_db);
    assert_eq!((sub.clips.len(), d.doc().tracks.len()), (1, 1));

    // A knob of it turned, and it stays whatever is tried next.
    let slot = PluginSlot::Instrument;
    let (param, value) = (sub.instrument.unwrap().params[0].0, 0.1);
    d.s.edit(PluginCommand::SetParam {
        track,
        slot,
        param,
        value,
    });
    let theirs = on(&d, track);
    assert_eq!(try_out(&mut d, "bass/walking"), track);
    assert_eq!(on(&d, track), theirs);
}

#[test]
fn a_bass_line_says_which_chords_it_was_made_over() {
    let (mut right, mut all, mut wrong) = (0, 0, Vec::new());
    for p in entries().iter().filter(|e| e.kind == Kind::Bass).map(|e| e.id) {
        let mut recipe = Recipe::new(p);
        let key = applause_edit::loops::HOME;
        recipe.changes = Some(Changes::new(recipe.suits(false), key));
        let changes = recipe.changes.clone().unwrap();
        let mut d = Desk::new();
        if recipe.meter().is_some_and(|m| m != (4, 4)) {
            continue;
        }
        d.put(&recipe, 0, Onto::New).unwrap();
        let heard = applause_edit::harmony::of(d.doc());
        for span in changes.over((4, 4), 0, 4).iter().filter(|s| s.at.0 < BAR.0 * 4) {
            let got = heard.chord_at(span.at + span.len / 2).map(|s| s.chord);
            all += 1;
            match got.is_some_and(|c| c.root == span.chord.root && c.tones().any(|t| (t.0 + 12 - c.root.0) % 12 == 3) == span.chord.tones().any(|t| (t.0 + 12 - span.chord.root.0) % 12 == 3)) {
                true => right += 1,
                false => wrong.push(format!("{p}: {} for {}", got.map_or("none".into(), |c| c.name(None)), span.chord.name(None))),
            }
        }
    }
    println!("{right} of {all} {:#?}", &wrong[..wrong.len().min(60)]);
    assert!(right * 20 >= all * 19);
}
