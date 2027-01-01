//! **The sampler's window, with a hand on the mouse**: files let go over it,
//! marks and zones and cuts dragged, and all of it undone.

use applause_studio_shared as _;

use std::f64::consts::TAU;
use std::path::{Path, PathBuf};

use applause_model::ids::ProcessorId;
use applause_model::plugin::{BuiltinId, PluginCommand, PluginInstance, PluginRef, PluginSlot};
use applause_session::sampler::board::board;
use applause_session::sampler::filter;
use applause_session::sampler::map::{Looped, Map, Shown};
use applause_session::sampler::matrix::{Dest, Source};
use applause_session::sampler::params::{param as p, spec, Kind, Spec, NOTE, SPECS};
use applause_session::samples::Place;
use applause_studio::faces::sampler::Page;
use applause_studio::sidebar::{Dragged, FileKind};
use applause_studio::{app, App, Intent};
use egui::{vec2, PointerButton, Pos2};
use egui_kittest::{kittest::Queryable, Harness};

const ID: ProcessorId = ProcessorId(900);

/// A 32-bit WAV of `x`.
fn wav(path: &Path, x: &[f32]) {
    let data: Vec<u8> = x.iter().flat_map(|x| x.to_le_bytes()).collect();
    let mut out = b"RIFF".to_vec();
    out.extend((36 + data.len() as u32).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend([3u16, 1].iter().flat_map(|x| x.to_le_bytes()));
    out.extend([48_000u32, 192_000].iter().flat_map(|x| x.to_le_bytes()));
    out.extend([4u16, 32].iter().flat_map(|x| x.to_le_bytes()));
    out.extend(b"data");
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(data);
    std::fs::write(path, out).unwrap();
}

fn tone(hz: f64, n: usize) -> Vec<f32> {
    let at = |i: usize| (0.5 * (TAU * hz * i as f64 / 48_000.0).sin()) as f32;
    (0..n).map(at).collect()
}

/// A second of eight hits, a loud and a soft one in turn.
fn beat() -> Vec<f32> {
    let mut seed = 1u32;
    (0..48_000)
        .map(|i| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = seed as f32 / u32::MAX as f32 * 2.0 - 1.0;
            let (hit, since) = (i / 6_000, i % 6_000);
            let loud = if hit % 2 == 0 { 0.8 } else { 0.4 };
            noise * loud * (-(since as f32) / 700.0).exp()
        })
        .collect()
}

struct Files(tempfile::TempDir);

impl Files {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }

    fn put(&self, name: &str, x: &[f32]) -> PathBuf {
        let path = self.0.path().join(name);
        wav(&path, x);
        path
    }
}

fn window(files: &[PathBuf], place: Place) -> Harness<'static, App> {
    let mut app = App::new();
    app.dispatch(vec![Intent::act("track.add-midi")]);
    let track = app.session.document().tracks[0].id;
    app.session.edit(PluginCommand::Insert {
        track,
        slot: PluginSlot::Instrument,
        id: ID,
        plugin: PluginRef::Builtin(BuiltinId::Sampler),
    });
    if !files.is_empty() {
        app.session.sample(track, files, place).unwrap();
    }
    app.editors.push(ID);
    let mut h = Harness::builder()
        .with_size(vec2(1000.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
    app::setup(&h.ctx);
    h.run_steps(4);
    h
}

fn instance(h: &Harness<'static, App>) -> PluginInstance {
    let tracks = &h.state().session.document().tracks;
    tracks[0].instrument.clone().unwrap()
}

fn map(h: &Harness<'static, App>) -> Map {
    let state = instance(h).state;
    state
        .as_deref()
        .and_then(Map::from_bytes)
        .unwrap_or_default()
}

fn undo(h: &mut Harness<'static, App>) {
    h.state_mut().dispatch(vec![Intent::act("edit.undo")]);
    h.run_steps(3);
}

fn button(h: &mut Harness<'static, App>, at: Pos2, pressed: bool) {
    h.event(egui::Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    });
    h.run_steps(2);
}

fn stroke(h: &mut Harness<'static, App>, from: Pos2, through: &[Pos2]) {
    h.event(egui::Event::PointerMoved(from));
    h.run_steps(1);
    button(h, from, true);
    for &at in through {
        h.event(egui::Event::PointerMoved(at));
        h.run_steps(2);
    }
    button(h, *through.last().unwrap_or(&from), false);
}

fn click(h: &mut Harness<'static, App>, name: &str) {
    let at = h.get_by_label(name).rect().center();
    stroke(h, at, &[]);
    h.run_steps(2);
}

fn let_go_outside(h: &mut Harness<'static, App>, at: Pos2, files: &[PathBuf]) {
    h.event(egui::Event::PointerMoved(at));
    h.run_steps(2);
    let file = |path: &PathBuf| egui::DroppedFile {
        path: Some(path.clone()),
        ..Default::default()
    };
    h.input_mut().dropped_files = files.iter().map(file).collect();
    h.run_steps(3);
}

#[test]
fn a_new_one_is_one_sample_and_a_file_let_go_on_it_is_that() {
    let files = Files::new();
    let first = files.put("Bell_A4.wav", &tone(440.0, 24_000));
    let mut h = window(&[], Place::Anew);
    // One that is built in, by its button.
    click(&mut h, "Play Glass");
    let sound = instance(&h)
        .params
        .iter()
        .find(|x| x.0 == p::SOUND)
        .map(|x| x.1);
    assert_eq!(sound, Some(1.0));
    undo(&mut h);
    let middle = h.get_by_label("Play Glass").rect().center();
    let before = instance(&h);
    let_go_outside(&mut h, middle, &[first.clone()]);
    let m = map(&h);
    assert_eq!(m.shown, Shown::Simple);
    assert_eq!((m.zones.len(), m.zones[0].root), (1, 69));
    assert_eq!(instance(&h).sounds.len(), 1);
    h.get_by_label("Start of the sample");
    undo(&mut h);
    assert_eq!(instance(&h), before);
}

#[test]
fn a_file_from_the_sidebar_goes_to_the_window_and_not_to_the_track_under_it() {
    let files = Files::new();
    let first = files.put("one.wav", &tone(330.0, 9_600));
    let second = files.put("two.wav", &tone(220.0, 9_600));
    let mut h = window(&[first], Place::Anew);
    let at = h.get_by_label("The recording").rect().center();
    let clips = |h: &Harness<'static, App>| {
        let tracks = &h.state().session.document().tracks;
        (
            tracks.len(),
            tracks.iter().map(|t| t.audio_clips.len()).sum::<usize>(),
        )
    };
    let before = clips(&h);
    h.event(egui::Event::PointerMoved(at));
    button(&mut h, at, true);
    let payload = Dragged::File {
        path: second,
        kind: FileKind::Audio,
    };
    egui::DragAndDrop::set_payload(&h.ctx, payload);
    h.event(egui::Event::PointerMoved(at + vec2(4.0, 0.0)));
    h.run_steps(3);
    button(&mut h, at, false);
    h.run_steps(3);
    let m = map(&h);
    assert_eq!(m.sounds.len(), 1);
    assert_eq!(m.sounds[0].name, "two");
    assert_eq!(clips(&h), before, "and nowhere else");
}

#[test]
fn marks_are_dragged_and_each_drag_is_one_thing_to_undo() {
    let files = Files::new();
    let file = files.put("tone c4.wav", &tone(261.63, 48_000));
    let mut h = window(&[file], Place::Anew);
    let wave = h.get_by_label("The recording").rect();
    let before = map(&h);
    let from = h.get_by_label("Start of the sample").rect().center();
    let by = vec2(0.25 * wave.width(), 0.0);
    stroke(&mut h, from, &[from + by * 0.5, from + by]);
    let start = map(&h).zones[0].start as f64;
    assert!((start / 48_000.0 - 0.25).abs() < 0.01, "{start}");
    // Where the tone goes up through nothing.
    let turn = start * 261.63 / 48_000.0;
    assert!((turn - turn.round()).abs() < 0.02, "{turn}");
    undo(&mut h);
    assert_eq!(map(&h), before);

    // A loop, and its crossfade by the foot of its slope.
    let list = h.get_by_label("how it goes round").rect().center();
    stroke(&mut h, list, &[]);
    h.run_steps(2);
    click(&mut h, "Forward");
    assert_eq!(map(&h).zones[0].looped, Looped::Forward);
    let from = h.get_by_label("Start of the loop").rect().center();
    stroke(&mut h, from, &[from + by * 0.5, from + by]);
    let begins = map(&h).zones[0].loop_start;
    assert!((begins as f64 / 48_000.0 - 0.25).abs() < 0.01, "{begins}");
    let foot = h.get_by_label("Crossfade of the loop").rect().center();
    stroke(&mut h, foot, &[foot - by * 0.2, foot - by * 0.4]);
    let cross = map(&h).zones[0].cross;
    assert!((cross as f64 / 48_000.0 - 0.1).abs() < 0.01, "{cross}");
    undo(&mut h);
    assert_eq!(map(&h).zones[0].cross, 0);
}

#[test]
fn it_is_looked_at_another_way_and_back_and_nothing_is_lost() {
    let files = Files::new();
    let file = files.put("tone c4.wav", &tone(261.63, 48_000));
    let mut h = window(&[file], Place::Anew);
    let before = map(&h);
    for name in ["Zones view", "Pads view", "Slices view", "Simple view"] {
        click(&mut h, name);
        let m = map(&h);
        assert_eq!(m.zones, before.zones, "{name}");
        assert_eq!(m.sounds, before.sounds, "{name}");
    }
    assert_eq!(map(&h), before);
}

#[test]
fn zones_are_picked_moved_and_taken_away() {
    let files = Files::new();
    let all = ["harp c2", "harp c3", "harp c4"]
        .map(|n| files.put(&format!("{n}.wav"), &tone(130.0, 9_600)));
    let mut h = window(&all, Place::Anew);
    assert_eq!(map(&h).shown, Shown::Zones);
    h.state_mut().faces.state(ID).sampler.page = Page::Zone;
    h.run_steps(2);
    let field = h.get_by_label("The zones").rect();
    let key = |k: f32| field.min.x + (k + 0.5) / 128.0 * field.width();
    let at = |k: f32| Pos2::new(key(k), field.center().y);
    let before = map(&h);
    let middle = before.zones[1].clone();
    // Its upper edge, five keys up.
    let edge = Pos2::new(
        key(middle.high.into()) + 0.5 * field.width() / 128.0 - 1.0,
        field.center().y,
    );
    let five = vec2(5.0 / 128.0 * field.width(), 0.0);
    stroke(&mut h, edge, &[edge + five * 0.5, edge + five]);
    assert_eq!(map(&h).zones[1].high, middle.high + 5);
    // A click picks one, and its knobs are there to be read.
    stroke(&mut h, at(48.0), &[]);
    assert_eq!(h.state_mut().faces.state(ID).sampler.picked, [middle.id]);
    // All of them, and where they lie over each other they are blended.
    h.state_mut().faces.state(ID).sampler.picked = before.zones.iter().map(|z| z.id).collect();
    h.run_steps(2);
    click(
        &mut h,
        "Crossfade the picked zones where they lie over each other",
    );
    let m = map(&h);
    assert_eq!((m.zones[1].fade[1], m.zones[2].fade[0]), (5, 5));
    // And away with one: its recording goes with it.
    h.state_mut().faces.state(ID).sampler.picked = vec![middle.id];
    h.run_steps(2);
    click(&mut h, "Delete the picked zones");
    assert_eq!((map(&h).zones.len(), map(&h).sounds.len()), (2, 2));
    assert_eq!(instance(&h).sounds.len(), 2);
    undo(&mut h);
    undo(&mut h);
    undo(&mut h);
    assert_eq!(map(&h), before);
}

#[test]
fn a_loop_is_cut_at_its_hits_by_hand_and_written_down() {
    let files = Files::new();
    let file = files.put("beat.wav", &beat());
    let mut h = window(&[file], Place::Anew);
    let whole = map(&h);
    click(&mut h, "Slices view");
    click(&mut h, "Cut where something is struck");
    let m = map(&h);
    assert_eq!(m.zones.len(), 8, "eight hits");
    for (n, z) in m.zones.iter().enumerate() {
        assert_eq!(z.low, 36 + n as u8);
        assert!(
            (z.start as i64 - 6_000 * n as i64).abs() < 200,
            "{n}: {}",
            z.start
        );
    }
    // One is moved, and what is before it ends there.
    let cut = h.get_by_label("Cut 3").rect().center();
    stroke(&mut h, cut, &[cut + vec2(10.0, 0.0), cut + vec2(20.0, 0.0)]);
    let moved = map(&h);
    assert!(moved.zones[2].start > m.zones[2].start + 500);
    assert_eq!(moved.zones[1].end, moved.zones[2].start);
    undo(&mut h);
    assert_eq!(map(&h), m);
    // A clip that plays them in order.
    let clips = h.state().session.document().tracks[0].clips.len();
    click(
        &mut h,
        "Write a clip that plays the pieces in order, at the song's tempo",
    );
    let doc = h.state().session.document();
    assert_eq!(doc.tracks[0].clips.len(), clips + 1);
    let notes: Vec<u8> = doc.tracks[0].clips[clips]
        .notes
        .iter()
        .map(|n| n.pitch)
        .collect();
    assert_eq!(notes, (36..44).collect::<Vec<u8>>());
    // And one sound again.
    click(&mut h, "Play it whole again, across the keyboard");
    let back = map(&h);
    assert_eq!(back.zones.len(), 1);
    assert_eq!((back.zones[0].start, back.zones[0].end), (0, 0));
    assert_eq!(back.shown, whole.shown);
}

#[test]
fn a_preset_leaves_the_recordings_alone_and_one_that_is_gone_is_named() {
    let files = Files::new();
    let all = ["harp c2", "harp c4"].map(|n| files.put(&format!("{n}.wav"), &tone(130.0, 9_600)));
    let mut h = window(&all, Place::Anew);
    let before = instance(&h);
    click(&mut h, "Next sound");
    let after = instance(&h);
    assert_eq!(
        (&after.state, &after.sounds),
        (&before.state, &before.sounds)
    );
    assert_ne!(after.params, before.params);
    assert!(h.query_by_label_contains("Not found").is_none());

    // The project saved when one of them had gone, and opened.
    std::fs::remove_file(files.0.path().join("harp c4.wav")).unwrap();
    let project = files.0.path().join("song.applause");
    let work = files.0.path().join("work");
    h.state_mut().session.save(&project).unwrap();
    h.state_mut().session.open(&project, &work).unwrap();
    h.run_steps(4);
    h.get_by_label_contains("Not found: harp c4");
}

fn turn(h: &mut Harness<'static, App>, param: u32, value: f32) {
    let track = h.state().session.document().tracks[0].id;
    h.state_mut().session.edit(PluginCommand::SetParam {
        track,
        slot: PluginSlot::Instrument,
        param,
        value: value.into(),
    });
    h.run_steps(2);
}

fn at(h: &Harness<'static, App>, id: u32) -> f32 {
    let all = instance(h).params;
    let set = all.iter().find(|x| x.0 == id).map(|x| x.1 as f32);
    set.unwrap_or(spec(id).unwrap().rest)
}

/// What slot `n` has in it, and how far that goes: the first has the wheel in it
/// from the start.
fn wire(h: &Harness<'static, App>, n: u32) -> (usize, usize, f32) {
    let b = board();
    let to = b.dest_at(at(h, b.dest(n)));
    let by = b.dests[to].reach(at(h, b.amount(n)));
    (b.source_at(at(h, b.source(n))), to, by)
}

#[test]
fn a_chip_or_a_tab_dropped_on_a_knob_moves_it() {
    let files = Files::new();
    let file = files.put("tone c4.wav", &tone(261.63, 48_000));
    let mut h = window(&[file], Place::Anew);
    turn(&mut h, p::FILTER, 2.0);
    let before = instance(&h);
    let b = board();
    let (from, to, _) = wire(&h, 0);
    assert_eq!((from, to), (Source::Wheel as usize, Dest::Vibrato as usize));
    for (n, chip, knob, from, to) in [
        (1, "LFO 1", "cutoff", Source::Lfo1, Dest::Cutoff),
        (
            2,
            "Velocity moves",
            "start later",
            Source::Velocity,
            Dest::Start,
        ),
    ] {
        let [a, z] = [chip, knob].map(|name| h.get_by_label(name).rect().center());
        stroke(&mut h, a, &[a + (z - a) * 0.5, z]);
        let (is, at, by) = wire(&h, n);
        assert_eq!((is, at), (from as usize, to as usize), "{chip}");
        assert!((by - b.dests[at].usual).abs() < 1e-3, "{chip}: {by}");
    }
    undo(&mut h);
    undo(&mut h);
    assert_eq!(instance(&h), before);
}

/// A filter that is off has no knobs, but its picture is there to be dropped on,
/// and it is in the list.
#[test]
fn what_is_connected_to_the_filter_turns_it_on() {
    let files = Files::new();
    let file = files.put("tone c4.wav", &tone(261.63, 48_000));
    let mut h = window(&[file], Place::Anew);
    let before = instance(&h);
    let there = |h: &Harness<'static, App>, from: Source, to: Dest| {
        let (is, at_, by) = wire(h, 1);
        assert_eq!((is, at_), (from as usize, to as usize));
        assert!((by - board().dests[at_].usual).abs() < 1e-3, "{by}");
        assert_eq!(at(h, p::FILTER), filter::Kind::Low24 as u8 as f32);
    };
    let [a, z] = ["The sound moves", "The filter"].map(|n| h.get_by_label(n).rect().center());
    stroke(&mut h, a, &[a + (z - a) * 0.5, z]);
    there(&h, Source::Sound, Dest::Cutoff);
    h.get_by_label("cutoff");
    undo(&mut h);
    assert_eq!(instance(&h), before, "one thing to undo");
    click(&mut h, "The filter moves");
    click(&mut h, "Resonance");
    there(&h, Source::Filtered, Dest::Resonance);
    undo(&mut h);
    assert_eq!(instance(&h), before);
    // One that is on stays what it is.
    turn(&mut h, p::FILTER, filter::Kind::Band as u8 as f32);
    let [a, z] = ["LFO 1", "cutoff"].map(|n| h.get_by_label(n).rect().center());
    stroke(&mut h, a, &[a + (z - a) * 0.5, z]);
    assert_eq!(wire(&h, 1).0, Source::Lfo1 as usize);
    assert_eq!(at(&h, p::FILTER), filter::Kind::Band as u8 as f32);
}

/// The LFO's list has its own rate, the song's lengths and the note in it, and
/// beside it is what goes with the one that is picked.
#[test]
fn an_lfo_in_tune_with_the_note_is_set_by_how_many_times_it_goes() {
    let files = Files::new();
    let file = files.put("tone c4.wav", &tone(261.63, 48_000));
    let mut h = window(&[file], Place::Anew);
    click(&mut h, "LFO 1");
    let name = |what: u32| spec(p::lfo(0, what)).unwrap().name;
    let has = |h: &Harness<'static, App>| {
        [p::LFO_TIME, p::LFO_RATE, p::LFO_RATIO].map(|k| h.query_by_label(name(k)).is_some())
    };
    assert_eq!(has(&h), [true, true, false]);
    turn(&mut h, p::lfo(0, p::LFO_TIME), 5.0);
    assert_eq!(has(&h), [true, false, false]);
    let before = instance(&h);
    click(&mut h, name(p::LFO_TIME));
    click(&mut h, "Note");
    assert_eq!(at(&h, p::lfo(0, p::LFO_TIME)), NOTE as f32);
    assert_eq!(has(&h), [true, false, true]);
    undo(&mut h);
    assert_eq!(instance(&h), before);
}

/// What does nothing as things are is not there, so they are set so that it
/// does.
#[test]
fn every_knob_can_be_got_at() {
    let files = Files::new();
    let file = files.put("tone c4.wav", &tone(261.63, 48_000));
    let mut h = window(&[file], Place::Anew);
    let mut left: Vec<&Spec> = SPECS
        .iter()
        // The slots are the tags at the bottom, and what is built in is
        // played by its button while there is nothing else.
        .filter(|s| s.section != "Matrix" && s.id != p::SOUND)
        .collect();
    let look = |h: &Harness<'static, App>, left: &mut Vec<&Spec>| {
        left.retain(|s| {
            let first = match s.kind {
                Kind::Pick(names) => format!("{}: {}", s.name, names[0]),
                _ => s.name.to_string(),
            };
            let there = |name: &str| h.query_all_by_label(name).next().is_some();
            !(there(s.name) || there(&first))
        });
    };
    look(&h, &mut left);
    turn(&mut h, p::FILTER, 2.0);
    look(&h, &mut left);
    turn(&mut h, p::LENGTH, 2.0);
    look(&h, &mut left);
    for tab in ["Envelope 2", "LFO 1", "LFO 2"] {
        click(&mut h, tab);
        look(&h, &mut left);
    }
    for (n, tab) in ["LFO 1", "LFO 2"].into_iter().enumerate() {
        click(&mut h, tab);
        turn(&mut h, p::lfo(n, p::LFO_TIME), NOTE as f32);
        look(&h, &mut left);
    }
    let left: Vec<&str> = left.iter().map(|s| s.name).collect();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn what_the_picked_zones_have_is_turned_by_its_number() {
    let files = Files::new();
    let all = ["harp c2", "harp c3"].map(|n| files.put(&format!("{n}.wav"), &tone(130.0, 9_600)));
    let mut h = window(&all, Place::Anew);
    h.state_mut().faces.state(ID).sampler.page = Page::Zone;
    h.run_steps(2);
    assert!(h.query_by_label("root key").is_none(), "none is picked");
    let before = map(&h);
    h.state_mut().faces.state(ID).sampler.picked = before.zones.iter().map(|z| z.id).collect();
    h.run_steps(2);
    let root = h.get_by_label("root key").rect().center();
    stroke(
        &mut h,
        root,
        &[root - vec2(0.0, 8.0), root - vec2(0.0, 16.0)],
    );
    let after = map(&h);
    let by = |n: usize| i32::from(after.zones[n].root) - i32::from(before.zones[n].root);
    assert!(by(0) > 0, "{}", by(0));
    assert_eq!(by(0), by(1), "both of them as far");
    undo(&mut h);
    assert_eq!(map(&h), before);
    // A group has a filter of its own once it is asked for one.
    click(&mut h, "Group page");
    assert!(h.query_by_label("cutoff of the group").is_none());
    click(&mut h, "This group gets loud and dies its own way");
    h.get_by_label("attack of the group");
    assert!(map(&h).group(before.zones[0].group).shape.is_some());
}

/// Have a loop go with the song, and the tempo it was recorded at is heard; the next time
/// it is as it was set.
#[test]
fn a_loop_goes_with_the_song_at_the_tempo_that_is_heard_in_it() {
    let files = Files::new();
    // Sixteenths, 5000 samples apart, each fourth the loudest: 144 beats a minute.
    let hits = beat();
    let hit = |k: usize| {
        let loud = [1.0, 0.25, 0.5, 0.25][k % 4];
        hits[..5_000].iter().map(move |x| x * loud)
    };
    let x: Vec<f32> = (0..8).flat_map(hit).collect();
    let file = files.put("loop.wav", &x.repeat(8));
    let mut h = window(&[file], Place::Anew);
    assert!(h.query_all_by_label("recorded at").next().is_none());
    click(&mut h, "length: In time with the song");
    assert_eq!(at(&h, p::LENGTH), 2.0);
    let heard = at(&h, p::RECORDED);
    assert!((heard - 144.0).abs() < 0.5, "{heard}");
    undo(&mut h);
    assert_eq!((at(&h, p::LENGTH), at(&h, p::RECORDED)), (0.0, 120.0));

    turn(&mut h, p::RECORDED, 100.0);
    click(&mut h, "length: In time with the song");
    assert_eq!((at(&h, p::LENGTH), at(&h, p::RECORDED)), (2.0, 100.0));
    click(&mut h, "Have the tempo it was recorded at heard");
    assert!((at(&h, p::RECORDED) - 144.0).abs() < 0.5);
}

/// What has no beat goes with the song all the same, and it is said that none was heard.
#[test]
fn what_has_no_beat_is_left_to_be_set_by_hand() {
    let files = Files::new();
    let file = files.put("tone c4.wav", &tone(261.63, 48_000));
    let mut h = window(&[file], Place::Anew);
    click(&mut h, "length: In time with the song");
    assert_eq!((at(&h, p::LENGTH), at(&h, p::RECORDED)), (2.0, 120.0));
}
