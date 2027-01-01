//! **Nothing on screen panics at any size.** Every window is drawn, while the
//! sound runs, at sizes from one point to far wider and taller than a screen,
//! and resized while it is open.
//!
//! A picture that has no room draws nothing, or less; it never divides by how
//! many of something fit, or clamps between ends that have crossed. A debug
//! build panics on both, and on an integer going below zero, and that is the
//! build the program is run as.
//!
//! Each sweep catches a panic and goes on, so one failing run names every
//! window and size that panics rather than the first.

use applause_studio_shared as _;

use std::panic::{catch_unwind, AssertUnwindSafe};

use applause_edit::action::Edit;
use applause_edit::loops::Kind;
use applause_edit::Selection;
use applause_model::automation::AutomationTarget;
use applause_model::clip::{AudioClip, AudioSource, Clip};
use applause_model::ids::{ProcessorId, TrackId};
use applause_model::looper::{self, Layer, Loop, Material};
use applause_model::note::Note;
use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
use applause_model::tempo::TempoCommand;
use applause_model::track::{Track, TrackCommand, TrackKind};
use applause_model::transport::TransportCommand;
use applause_model::TransientCommand;
use applause_session::{ParamInfo, Player, PluginKind};
use applause_studio::fixture::Shape;
use applause_studio::loops::Ask;
use applause_studio::settings::Folder;
use applause_studio::sidebar::Tab;
use applause_studio::{app, App, Intent};
use applause_time::MusicalTime;
use egui::{vec2, Event, Modifiers, PointerButton};
use egui_kittest::{kittest::Queryable, Harness};

/// From nothing at all to a wall of screens, and back down, so each size is
/// reached both growing and shrinking.
const SIZES: [(f32, f32); 11] = [
    (1280.0, 800.0),
    (1.0, 1.0),
    (40.0, 30.0),
    (120.0, 80.0),
    (320.0, 200.0),
    (6000.0, 300.0),
    (300.0, 4000.0),
    (6000.0, 4000.0),
    (120.0, 4000.0),
    (6000.0, 80.0),
    (1280.0, 800.0),
];

/// Run `go` and say what panicked, as `what`, if it did. The default hook has
/// already printed where.
fn survives(failed: &mut Vec<String>, what: String, go: impl FnOnce()) {
    if catch_unwind(AssertUnwindSafe(go)).is_err() {
        failed.push(what);
    }
}

fn none_failed(failed: Vec<String>) {
    assert!(failed.is_empty(), "panicked:\n  {}", failed.join("\n  "));
}

/// A built-in's window open on the mix while the song plays through it.
struct Rig {
    h: Harness<'static, App>,
    player: Player,
    track: TrackId,
    slot: PluginSlot,
    processor: ProcessorId,
}

impl Rig {
    fn new(id: BuiltinId, sliders: bool) -> Self {
        let mut a = App::mix();
        a.mixer = false;
        let track = TrackId(1);
        let processor = a.session.ids().processor();
        let slot = match id.kind() == PluginKind::Instrument {
            true => PluginSlot::Instrument,
            false => PluginSlot::Fx(a.session.document().track(track).unwrap().fx.len()),
        };
        a.session.edit_all([PluginCommand::Insert {
            track,
            slot,
            id: processor,
            plugin: PluginRef::Builtin(id),
        }
        .into()]);
        a.editors.push(processor);
        a.settings.faces.show_sliders(id, sliders);
        let cfg = *a.session.config();
        let (player, _) = a.session.open_device_by_hand(cfg);
        a.session.transport(TransientCommand::Play);
        let h = Harness::builder()
            .with_size(vec2(1280.0, 800.0))
            .with_step_dt(1.0 / 60.0)
            .build_ui_state(|ui, app: &mut App| app.frame(ui), a);
        app::setup(&h.ctx);
        let mut rig = Self {
            h,
            player,
            track,
            slot,
            processor,
        };
        rig.run(4);
        rig
    }

    /// `frames` frames with a sixtieth of a second of sound before each.
    fn run(&mut self, frames: usize) {
        let mut out = [0.0f32; 1600];
        for _ in 0..frames {
            self.player.play(&mut out, 2, 48_000.0);
            self.h.step();
        }
    }

    /// Every parameter in `params` set to what `to` makes of its range.
    fn set(&mut self, params: &[ParamInfo], to: impl Fn(&ParamInfo) -> f32) {
        let cmds = params.iter().map(|p| {
            PluginCommand::SetParam {
                track: self.track,
                slot: self.slot,
                param: p.id,
                value: to(p) as f64,
            }
            .into()
        });
        self.h
            .state_mut()
            .session
            .edit_all(cmds.collect::<Vec<_>>());
    }

    fn params(&self) -> Vec<ParamInfo> {
        self.h.state().session.params(self.processor).to_vec()
    }

    /// Where the window is.
    fn window(&self) -> egui::Rect {
        let id = egui::Id::new(("inspector", self.processor.get()));
        self.h
            .ctx
            .memory(|m| m.area_rect(id))
            .expect("the window is open")
    }

    /// A press at `from`, a drag to `to` in steps, and a let go.
    fn drag(&mut self, from: egui::Pos2, to: egui::Pos2) {
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.h.event(Event::PointerMoved(from));
        self.run(1);
        self.h.event(button(from, true));
        self.run(1);
        for k in 1..=8 {
            self.h
                .event(Event::PointerMoved(from + (to - from) * (k as f32 / 8.0)));
            self.run(1);
        }
        self.h.event(button(to, false));
        self.run(1);
    }

    fn sliders(&mut self) {
        self.h.get_by_label("Sliders").click();
        self.run(2);
    }
}

#[test]
fn every_built_in_is_drawn_at_every_size_while_it_is_heard() {
    let mut failed = Vec::new();
    for id in BuiltinId::ALL {
        for sliders in [false, true] {
            let view = if sliders { "sliders" } else { "face" };
            survives(&mut failed, format!("{id:?}, {view}"), || {
                let mut rig = Rig::new(id, sliders);
                for (w, h) in SIZES {
                    rig.h.set_size(vec2(w, h));
                    rig.run(3);
                }
            });
        }
    }
    none_failed(failed);
}

#[test]
fn every_built_in_goes_back_to_its_face_from_sliders_dragged_as_small_as_they_go() {
    let mut failed = Vec::new();
    for id in BuiltinId::ALL {
        survives(&mut failed, format!("{id:?}"), || {
            let mut rig = Rig::new(id, true);
            // In columns the window is as wide as they are; in a list it is
            // as wide as it is dragged.
            rig.h.state_mut().settings.plugin_columns = false;
            rig.run(2);
            for (corner, to) in [(1.0, 0.0), (0.0, 1.0)] {
                let w = rig.window();
                // The corner it is resized by, dragged past the other one.
                let from = w.max - vec2(3.0, 3.0);
                rig.drag(from, w.min + vec2(w.width() * to, w.height() * corner));
                rig.sliders();
                rig.run(3);
                rig.sliders();
                rig.run(2);
            }
        });
    }
    none_failed(failed);
}

#[test]
fn every_built_in_is_folded_up_and_opened_again_while_it_is_heard() {
    // Its pictures are not drawn while it is folded, and come back to
    // readings that went on without them.
    let mut failed = Vec::new();
    for id in BuiltinId::ALL {
        survives(&mut failed, format!("{id:?}"), || {
            let mut rig = Rig::new(id, false);
            let window = egui::Id::new(("inspector", rig.processor.get()));
            let fold = |rig: &mut Rig, open: bool| {
                let ctx = rig.h.ctx.clone();
                let id = window.with("collapsing");
                let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(
                    &ctx, id, true,
                );
                state.set_open(open);
                state.store(&ctx);
            };
            for frames in [0, 2] {
                fold(&mut rig, false);
                rig.run(frames);
                fold(&mut rig, true);
                rig.run(3);
            }
        });
    }
    none_failed(failed);
}

#[test]
fn every_built_in_is_drawn_with_all_its_parameters_at_either_end() {
    let mut failed = Vec::new();
    for id in BuiltinId::ALL {
        survives(&mut failed, format!("{id:?}"), || {
            let mut rig = Rig::new(id, false);
            let params = rig.params();
            for end in [|p: &ParamInfo| p.min, |p: &ParamInfo| p.max] {
                rig.set(&params, end);
                rig.run(4);
                rig.sliders();
                rig.run(2);
                rig.sliders();
            }
        });
    }
    none_failed(failed);
}

/// Each parameter of each of `which` at its least and its most, the rest
/// where they start.
fn one_at_a_time(which: impl Fn(BuiltinId) -> bool) {
    let mut failed = Vec::new();
    for id in BuiltinId::ALL.into_iter().filter(|id| which(*id)) {
        survives(&mut failed, format!("{id:?}"), || {
            let mut rig = Rig::new(id, false);
            for p in &rig.params() {
                for end in [p.min, p.max] {
                    rig.set(std::slice::from_ref(p), |_| end);
                    rig.run(1);
                }
                rig.set(std::slice::from_ref(p), |p| p.default);
            }
        });
    }
    none_failed(failed);
}

#[test]
fn every_instrument_is_drawn_with_each_parameter_at_either_end() {
    one_at_a_time(|id| id.kind() == PluginKind::Instrument);
}

#[test]
fn every_effect_is_drawn_with_each_parameter_at_either_end() {
    one_at_a_time(|id| id.kind() != PluginKind::Instrument);
}

#[test]
fn every_built_in_goes_to_its_sliders_and_back_at_every_size() {
    let mut failed = Vec::new();
    for id in BuiltinId::ALL {
        survives(&mut failed, format!("{id:?}"), || {
            let mut rig = Rig::new(id, false);
            for (w, h) in SIZES {
                rig.h.set_size(vec2(w, h));
                rig.run(2);
                // Too small a window has no switch on screen to click.
                if rig.h.query_by_label("Sliders").is_some() {
                    rig.sliders();
                    rig.sliders();
                }
            }
        });
    }
    none_failed(failed);
}

// --- every other surface ---------------------------------------------------

type H = Harness<'static, App>;

/// A project to draw, made afresh each time.
type Project = fn() -> App;

/// A way to open a surface.
type Open = fn(&mut H);

/// Every project the surfaces are drawn over: none, the demo, the mix with a
/// drum machine on its drums, the piece that is hard to write out, a big one,
/// and two that are as odd as a document may be.
const PROJECTS: [(&str, Project); 7] = [
    ("empty", App::new),
    ("demo", || App::demo(Shape::demo())),
    ("mix", drummed),
    ("recital", App::recital),
    ("big", || App::demo(Shape::big())),
    ("slowest", || odd(1.0, (1, 32))),
    ("fastest", || odd(1_000_000.0, (32, 1))),
];

/// The mix, its drums asked for as a drum roll so that one is drawn, and an
/// effect with a lane on the master so that it has a row.
fn drummed() -> App {
    let mut a = App::mix();
    let drums = a.session.document().tracks[4].id;
    let insert = |a: &mut App, track, slot, plugin| {
        let id = a.session.ids().processor();
        let plugin = PluginRef::Builtin(plugin);
        a.session.edit(PluginCommand::Insert {
            track,
            slot,
            id,
            plugin,
        });
        id
    };
    let kit = a.session.ids().kit();
    let map = applause_model::drums::MapRef::builtin("gm");
    a.session.edit(applause_model::track::TrackCommand::SetDrums {
        id: drums,
        drums: Some(Box::new(applause_model::drums::Drums::new(kit, map))),
    });
    let master = TrackId::MASTER;
    let fx = PluginSlot::Fx(0);
    let processor = insert(&mut a, master, fx, BuiltinId::Compressor);
    let threshold = AutomationTarget::PluginParam {
        processor,
        param: 0,
    };
    let lane = a.session.ids().lane();
    let doc = a.session.document();
    let added = applause_edit::ops::lanes::add(doc, master, lane, threshold, None);
    a.session.edit_all(added);
    a
}

/// The demo with a clip and a note of no length at all, a note past the end
/// of its clip, a clip ten thousand bars out, a loop of one bar, and a tempo
/// and a metre at either end of what a document may hold.
fn odd(bpm: f64, (numer, denom): (u8, u8)) -> App {
    let mut a = App::demo(Shape::demo());
    let ids = a.session.ids();
    let id = ids.track();
    let mut t = Track::new(id, TrackKind::Midi, "Odd".into());
    let mut nothing = Clip::new(ids.clip(), MusicalTime::BEAT * 2, MusicalTime::ZERO);
    nothing.notes.push(Note::plain(
        ids.note(),
        60,
        MusicalTime::ZERO,
        MusicalTime::ZERO,
        1.0,
    ));
    let mut far = Clip::new(ids.clip(), MusicalTime::BEAT * 40_000, MusicalTime::BEAT);
    far.notes.push(Note::plain(
        ids.note(),
        0,
        MusicalTime::ZERO,
        MusicalTime::ZERO,
        0.0,
    ));
    far.notes.push(Note::plain(
        ids.note(),
        127,
        MusicalTime::BEAT * 3,
        MusicalTime::BEAT * 9,
        1.0,
    ));
    t.clips = vec![nothing, far].into();
    // A take of no sound at all, a clip of none of it, and one of a take
    // that is not there.
    let mut heard = Track::new(ids.track(), TrackKind::Audio, "Odd sound".into());
    let take = |n| AudioSource::Take(n);
    heard.audio_clips = vec![
        AudioClip::new(
            ids.clip(),
            take(900),
            MusicalTime::ZERO,
            MusicalTime::BEAT,
            0,
        ),
        AudioClip::new(
            ids.clip(),
            take(900),
            MusicalTime::BEAT,
            MusicalTime::ZERO,
            0,
        ),
        AudioClip::new(
            ids.clip(),
            take(901),
            MusicalTime::BEAT * 2,
            MusicalTime::BEAT,
            1 << 40,
        ),
        AudioClip::new(
            ids.clip(),
            take(902),
            MusicalTime::BEAT * 4,
            MusicalTime::BEAT,
            0,
        ),
    ].into();
    // In the looper: the shortest loop there may be, one of no sound at all,
    // one of a note of no length, a hundred bars, and one in the last slot.
    let shortest = looper::SHORTEST;
    let notes = |len, notes: Vec<Note>| Layer::new(len, Material::Notes(notes));
    let silent = |len, take: u64| {
        let source = AudioSource::Take(take);
        let audio = Material::Audio {
            source,
            offset_samples: 0,
            bpm,
        };
        Layer::new(len, audio)
    };
    let zero = Note::plain(ids.note(), 64, MusicalTime::ZERO, MusicalTime::ZERO, 1.0);
    let loops = [
        (0, notes(shortest, vec![zero.clone()])),
        (1, silent(shortest, 900)),
        (2, silent(MusicalTime::BEAT * 400, 901)),
        (3, notes(MusicalTime::BEAT * 400, vec![zero])),
        (looper::SLOTS - 1, silent(MusicalTime::BEAT, 902)),
    ];
    heard.loops = (loops.into_iter())
        .map(|(slot, layer)| Loop::new(ids.looped(), slot, layer))
        .collect();
    a.session.adopt_take(900, vec![Vec::new()]);
    a.session.adopt_take(901, vec![vec![0.5; 4]]);
    a.session.edit_all([
        TrackCommand::Insert {
            track: Box::new(t),
            index: 0,
        }
        .into(),
        TrackCommand::Insert {
            track: Box::new(heard),
            index: 1,
        }
        .into(),
        TempoCommand::Set { bpm }.into(),
        TempoCommand::SetSegment {
            at: MusicalTime::BEAT * 8,
            bpm: 1_000_001.0 - bpm,
        }
        .into(),
        TempoCommand::SetTimeSignature {
            at: MusicalTime::ZERO,
            numer,
            denom,
        }
        .into(),
        TempoCommand::SetTimeSignature {
            at: MusicalTime::BEAT * 16,
            numer: 7,
            denom: 3,
        }
        .into(),
        TransportCommand::SetLoop {
            start: MusicalTime::ZERO,
            end: MusicalTime::BEAT * 4,
        }
        .into(),
    ]);
    a
}

/// Select the first clip of track `at` that has notes or, failing that, any
/// clip at all, as a click on it would.
fn select_clip(h: &mut H, at: usize) {
    let doc = h.state().session.document();
    let Some(t) = doc.tracks.get(at) else { return };
    let Some(c) = t.clips.first() else { return };
    let mut sel = Selection::new();
    sel.select_clip(t.id, c.id);
    if let Some(n) = c.notes.first() {
        sel.select_note(c.id, n.id);
    }
    h.state_mut()
        .dispatch(vec![Intent::cursor(Edit::Selection(sel))]);
}

fn act(h: &mut H, verbs: &[&str]) {
    let intents = verbs.iter().map(|v| Intent::act(*v)).collect();
    h.state_mut().dispatch(intents);
}

fn roll(h: &mut H, at: usize, verb: &str) {
    select_clip(h, at);
    act(h, &[verb]);
}

/// Every surface, each a way to open it from the arrangement.
const SURFACES: &[(&str, Open)] = &[
    ("arrangement", |_| {}),
    ("piano roll with chords on, coloured by voice, a crescendo being set", |h| {
        use applause_edit::ops::tonal::{Hold, Kind, Stamp, Voicing};
        roll(h, 0, "view.editor-piano");
        let tools = &mut h.state_mut().settings.roll_tools;
        tools.chords = true;
        tools.hold = Hold::Chord;
        tools.stamp = Stamp {
            kind: Kind::Key(Stamp::MOST),
            inversion: 3,
            voicing: Voicing::Bass,
        };
        tools.colour = applause_studio::settings::NoteColour::Voice;
        act(h, &["roll.shape-velocity"]);
    }),
    ("piano roll under the arrangement, its notes being arpeggiated", |h| {
        roll(h, 0, "view.toggle-split");
        act(h, &["edit.select-all", "roll.shape-arpeggio"]);
    }),
    ("piano roll being quantized with notes coloured by velocity", |h| {
        roll(h, 0, "view.editor-piano");
        h.state_mut().settings.roll_tools.colour = applause_studio::settings::NoteColour::Velocity;
        act(h, &["roll.shape-quantize"]);
    }),
    ("arrangement with every lane", |h| {
        act(
            h,
            &[
                "view.toggle-automation",
                "view.toggle-takes",
                "view.toggle-harmony",
            ],
        );
        select_clip(h, 0);
        act(h, &["view.toggle-inline"]);
    }),
    ("lanes as short and as tall as they go, a stretch picked out", |h| {
        // A lane on every track that has none, so every project has some.
        let doc = h.state().session.document().clone();
        let mut lanes = Vec::new();
        for t in doc.tracks.iter().take(12) {
            use applause_model::automation::AutomationTarget as T;
            for target in [T::TrackGain, T::TrackPan, T::TrackMute] {
                if !t.lanes.iter().any(|l| l.target == target) {
                    let lane = h.state_mut().session.ids().lane();
                    let added = applause_edit::ops::lanes::add(&doc, t.id, lane, target, None);
                    h.state_mut().dispatch(vec![Intent::Command(added)]);
                }
            }
        }
        for t in &h.state().session.document().tracks.clone() {
            h.state_mut().open.insert(t.id);
            for (i, l) in t.lanes.iter().enumerate() {
                lanes.push((l.id, if i % 2 == 0 { 1.0 } else { 10_000.0 }));
            }
        }
        h.state_mut().lanes.heights.extend(lanes);
        h.state_mut().lanes.tool = applause_studio::auto::Tool::Shape;
        act(h, &["edit.select-all", "automation.select-loop"]);
    }),
    ("piano roll over a lane", |h| {
        use applause_model::automation::AutomationTarget;
        roll(h, 0, "view.editor-piano");
        h.state_mut().roll_lane.shows =
            applause_studio::piano::LaneShows::Automation(AutomationTarget::TrackGain);
    }),
    ("piano roll over a lane as short as it goes", |h| {
        use applause_model::automation::AutomationTarget;
        roll(h, 0, "view.editor-piano");
        h.state_mut().roll_lane.shows =
            applause_studio::piano::LaneShows::Automation(AutomationTarget::TrackGain);
        h.state_mut().roll_lane.h = 1.0;
    }),
    ("piano roll over as many lanes as there can be", |h| {
        use applause_model::automation::AutomationTarget;
        use applause_studio::piano::{lanes, LaneShows};
        roll(h, 0, "view.editor-piano");
        let with = [AutomationTarget::TrackGain, AutomationTarget::TrackPan];
        let cc = (1..).map(|controller| AutomationTarget::MidiCc { controller });
        h.state_mut().roll_lane.more = (with.into_iter().chain(cc))
            .take(lanes::MOST - 1)
            .map(|t| lanes::Another { h: 60.0, shows: LaneShows::Automation(t) })
            .collect();
    }),
    ("arrangement zoomed all the way in", |h| {
        let a = h.state_mut();
        a.view.px_per_beat = applause_studio::view::MAX_PX_PER_BEAT;
        a.view.row_h = *app::ROW_RANGE.end();
    }),
    ("arrangement zoomed all the way out", |h| {
        let a = h.state_mut();
        a.view.px_per_beat = applause_studio::view::MIN_PX_PER_BEAT;
        a.view.row_h = *app::ROW_RANGE.start();
    }),
    ("mixer", |h| h.state_mut().mixer = true),
    ("mixer zoomed in", |h| {
        h.state_mut().mixer = true;
        h.state_mut().mixer_zoom = *applause_studio::mixer::ZOOM_RANGE.end();
    }),
    ("mixer zoomed out", |h| {
        h.state_mut().mixer = true;
        h.state_mut().mixer_zoom = *applause_studio::mixer::ZOOM_RANGE.start();
    }),
    ("mixer in its own window", |h| {
        act(h, &["view.detach-mixer"])
    }),
    ("piano roll folded to the notes in use, every other track behind, notes muted and framed", |h| {
        roll(h, 0, "view.open-piano");
        h.state_mut().settings.roll_tools.fold = applause_studio::settings::Fold::Used;
        act(h, &["roll.toggle-behind", "edit.select-all", "note.toggle-mute"]);
    }),
    ("piano roll folded to the key", |h| {
        roll(h, 0, "view.editor-piano");
        h.state_mut().settings.roll_tools.fold = applause_studio::settings::Fold::Key;
        act(h, &["roll.toggle-behind"]);
    }),
    ("drum roll with its strip, a crescendo being set", |h| {
        roll(h, 4, "view.editor-piano");
        act(h, &["edit.select-all", "roll.shape-velocity"]);
    }),
    ("split", |h| roll(h, 0, "view.editor-split")),
    ("piano roll", |h| roll(h, 0, "view.editor-piano")),
    ("piano roll zoomed all the way in", |h| {
        roll(h, 0, "view.editor-piano");
        // After it has opened, which frames the clip.
        h.run_steps(3);
        h.state_mut().roll_view.px_per_beat = applause_studio::view::MAX_PX_PER_BEAT;
    }),
    ("piano roll zoomed all the way out", |h| {
        roll(h, 0, "view.editor-piano");
        h.run_steps(3);
        h.state_mut().roll_view.px_per_beat = applause_studio::view::MIN_PX_PER_BEAT;
    }),
    ("piano roll in its own window", |h| {
        roll(h, 0, "view.detach-piano")
    }),
    ("every clip in the piano roll", |h| {
        act(h, &["edit.select-all", "view.editor-piano"]);
    }),
    ("drum roll", |h| roll(h, 4, "view.editor-split")),
    ("score", |h| act(h, &["view.editor-score"])),
    ("score as pages", |h| {
        act(h, &["view.editor-score", "sheet.toggle-pages"])
    }),
    ("score, smallest", |h| {
        act(h, &["view.editor-score"]);
        for _ in 0..12 {
            act(h, &["sheet.smaller"]);
        }
    }),
    ("score, biggest", |h| {
        act(h, &["view.editor-score"]);
        for _ in 0..12 {
            act(h, &["sheet.bigger"]);
        }
    }),
    ("sheet in the split", |h| {
        roll(h, 0, "view.editor-split");
        act(h, &["view.toggle-sheet", "sheet.toggle-writing"]);
    }),
    ("projects browser", |h| browse(h, Tab::Projects)),
    ("samples browser", |h| browse(h, Tab::Samples)),
    ("samples as tiles", |h| {
        browse(h, Tab::Samples);
        act(h, &["view.browser-view"]);
    }),
    ("MIDI browser", |h| browse(h, Tab::Midi)),
    ("loops browser", |h| browse(h, Tab::Loops)),
    ("loops as tiles", |h| {
        browse(h, Tab::Loops);
        act(h, &["view.browser-view"]);
    }),
    ("loop editor, drums", |h| edit_loop(h, Kind::Groove, false)),
    ("loop editor, a section", |h| {
        edit_loop(h, Kind::Section, false)
    }),
    ("loop editor, chords", |h| edit_loop(h, Kind::Comp, false)),
    ("loop editor in its own window", |h| {
        edit_loop(h, Kind::Bass, true)
    }),
    ("looper", |h| act(h, &["view.toggle-looper"])),
    ("looper in its own window", |h| {
        act(h, &["view.detach-looper"])
    }),
    ("modulation, with one LFO", |h| {
        act(h, &["modulation.add-lfo", "view.toggle-modulation"])
    }),
    ("visualiser", |h| act(h, &["view.toggle-visualiser"])),
    ("visualiser in its own window", |h| {
        act(h, &["view.detach-visualiser"])
    }),
    ("graph", |h| act(h, &["view.toggle-graph"])),
    ("graph of a channel", |h| {
        select_clip(h, 0);
        act(h, &["graph.track"]);
    }),
    ("graph in its own window", |h| act(h, &["view.detach-graph"])),
    ("routing", |h| act(h, &["view.toggle-routing"])),
    ("notepad", |h| act(h, &["view.toggle-notepad"])),
    ("locations", |h| act(h, &["view.toggle-locations"])),
    ("plugin picker", |h| {
        select_clip(h, 0);
        act(h, &["view.insert-plugin"]);
    }),
    ("plugin manager", |h| act(h, &["audio.plugins"])),
    ("audio device", |h| act(h, &["audio.settings"])),
    ("all inputs", |h| act(h, &["audio.inputs"])),
    ("tuner", |h| act(h, &["audio.tuner"])),
    ("preferences", |h| act(h, &["audio.preferences"])),
    ("recent projects", |h| act(h, &["project.recent"])),
    ("tabs", |h| {
        act(
            h,
            &["project.new-tab", "project.new-tab", "view.previous-tab"],
        )
    }),
    ("split right", |h| act(h, &["view.split-right"])),
    ("split down", |h| act(h, &["view.split-down"])),
];

/// The first loop of `kind` in the library, open in its editor.
fn edit_loop(h: &mut H, kind: Kind, detached: bool) {
    browse(h, Tab::Loops);
    let found = applause_edit::loops::catalogue::search(Some(kind), "");
    h.state_mut()
        .dispatch(vec![Intent::Loop(Ask::Edit(found[0].id.into()))]);
    if detached {
        act(h, &["view.detach-loop"]);
    }
}

fn browse(h: &mut H, tab: Tab) {
    let a = h.state_mut();
    a.sidebar.open = true;
    a.sidebar.turn_to(tab);
}

/// A folder of each kind the browsers list, with something in it.
fn folders(app: &mut App, dir: &std::path::Path) {
    let at = |p: &str| dir.join(p);
    for d in ["samples/Kits", "midi", "projects"] {
        std::fs::create_dir_all(at(d)).unwrap();
    }
    // A sound too short to have a picture, and one of nothing at all.
    let wav = |seconds: f32| {
        let n = (seconds * 48_000.0) as u32 * 2;
        let mut b = b"RIFF".to_vec();
        b.extend((36 + n).to_le_bytes());
        b.extend(b"WAVEfmt ");
        b.extend(16u32.to_le_bytes());
        b.extend([1, 0, 1, 0]);
        b.extend(48_000u32.to_le_bytes());
        b.extend(96_000u32.to_le_bytes());
        b.extend([2, 0, 16, 0]);
        b.extend(b"data");
        b.extend(n.to_le_bytes());
        b.extend(std::iter::repeat_n(0u8, n as usize));
        b
    };
    std::fs::write(at("samples/Click.wav"), wav(0.001)).unwrap();
    std::fs::write(at("samples/Kits/Nothing.wav"), wav(0.0)).unwrap();
    let demo = App::demo(Shape::demo());
    demo.session.export_midi(&at("midi/Riff.mid")).unwrap();
    for (which, name) in [
        (Folder::Imports, "samples"),
        (Folder::Snippets, "midi"),
        (Folder::Projects, "projects"),
    ] {
        app.settings.folders.set(which, Some(at(name)));
    }
}

/// Every surface over `project`, at every size, while the song plays.
fn sweep(project: Project, name: &str) {
    let dir = tempfile::tempdir().unwrap();
    let mut failed = Vec::new();
    for (surface, open) in SURFACES {
        survives(&mut failed, format!("{surface}, {name}"), || {
            let mut a = project();
            a.session
                .set_catalogue(applause_session::Catalogue::builtins_only());
            a.mixer = false;
            folders(&mut a, dir.path());
            let cfg = *a.session.config();
            let (mut player, _) = a.session.open_device_by_hand(cfg);
            let mut h = Harness::builder()
                .with_size(vec2(1280.0, 800.0))
                .with_step_dt(1.0 / 60.0)
                .build_ui_state(|ui, app: &mut App| app.frame(ui), a);
            app::setup(&h.ctx);
            h.run_steps(2);
            open(&mut h);
            h.state_mut().session.transport(TransientCommand::Play);
            let mut out = [0.0f32; 1600];
            for (w, high) in SIZES {
                h.set_size(vec2(w, high));
                // The first frame at a size lays out from the last one's,
                // which is where a picture finds it has no room.
                for _ in 0..2 {
                    player.play(&mut out, 2, 48_000.0);
                    h.step();
                }
            }
        });
    }
    none_failed(failed);
}

#[test]
fn every_surface_of_an_empty_project_is_drawn_at_every_size() {
    sweep(PROJECTS[0].1, PROJECTS[0].0);
}

#[test]
fn every_surface_of_the_demo_is_drawn_at_every_size() {
    sweep(PROJECTS[1].1, PROJECTS[1].0);
}

#[test]
fn every_surface_of_the_mix_is_drawn_at_every_size() {
    sweep(PROJECTS[2].1, PROJECTS[2].0);
}

#[test]
fn every_surface_of_the_recital_is_drawn_at_every_size() {
    sweep(PROJECTS[3].1, PROJECTS[3].0);
}

#[test]
fn every_surface_of_a_big_project_is_drawn_at_every_size() {
    sweep(PROJECTS[4].1, PROJECTS[4].0);
}

#[test]
fn every_surface_is_drawn_at_the_slowest_tempo_and_the_shortest_bar() {
    sweep(PROJECTS[5].1, PROJECTS[5].0);
}

#[test]
fn every_surface_is_drawn_at_the_fastest_tempo_and_the_longest_bar() {
    sweep(PROJECTS[6].1, PROJECTS[6].0);
}

// --- each one found, on its own --------------------------------------------

/// The mix in a window of `w` by `h`, the arrangement alone.
fn sized(w: f32, high: f32) -> H {
    let mut a = App::mix();
    a.mixer = false;
    let mut h = Harness::builder()
        .with_size(vec2(w, high))
        .with_step_dt(1.0 / 60.0)
        .build_ui_state(|ui, app: &mut App| app.frame(ui), a);
    app::setup(&h.ctx);
    h.run_steps(2);
    h
}

#[test]
fn the_routing_matrix_opens_in_a_window_too_narrow_for_its_key() {
    // It was at least 640 wide and at most four fifths of the screen, which
    // crossed on any screen narrower than 800.
    let mut h = sized(700.0, 500.0);
    act(&mut h, &["view.toggle-routing"]);
    h.run_steps(3);
    assert!(h.state().routing);
}

#[test]
#[ignore = "pictures for looking at by hand"]
fn pictures_of_every_surface() {
    let out = std::path::PathBuf::from(std::env::var("SIZES_OUT").unwrap());
    let dir = tempfile::tempdir().unwrap();
    let project = std::env::var("SIZES_PROJECT").map_or(2, |p| p.parse().unwrap());
    let only = std::env::var("SIZES_ONLY").unwrap_or_default();
    for (k, (surface, open)) in SURFACES.iter().enumerate() {
        if !surface.contains(only.as_str()) {
            continue;
        }
        let mut a = PROJECTS[project].1();
        a.mixer = false;
        folders(&mut a, dir.path());
        let mut h = Harness::builder()
            .with_size(vec2(1280.0, 800.0))
            .with_step_dt(1.0 / 60.0)
            .build_ui_state(|ui, app: &mut App| app.frame(ui), a);
        app::setup(&h.ctx);
        h.run_steps(2);
        open(&mut h);
        h.run_steps(6);
        let img = h.render().unwrap();
        img.save(out.join(format!("{k:02} {surface}.png"))).unwrap();
    }
}

// --- used by hand at every size ---------------------------------------------

/// The same numbers every run.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> f32 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }

    fn at(&mut self, w: f32, h: f32) -> egui::Pos2 {
        egui::pos2(self.next() * w, self.next() * h)
    }
}

/// The pointer over every part of the window, and pressed, dragged, wheeled
/// and right-clicked all over it.
fn storm(h: &mut H, player: &mut Player, (w, high): (f32, f32), dice: &mut Dice) {
    let mut out = [0.0f32; 1600];
    let mut frame = |h: &mut H| {
        player.play(&mut out, 2, 48_000.0);
        h.step();
    };
    let grid = (w.min(high) / 6.0).max(4.0);
    let mut y = 2.0;
    while y < high {
        let mut x = 2.0;
        while x < w {
            h.event(Event::PointerMoved(egui::pos2(x, y)));
            frame(h);
            x += grid;
        }
        y += grid;
    }
    let held = [
        Modifiers::NONE,
        Modifiers::SHIFT,
        Modifiers::CTRL,
        Modifiers::ALT,
    ];
    for k in 0..12 {
        let modifiers = held[k % held.len()];
        let from = dice.at(w, high);
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers,
        };
        h.event(Event::PointerMoved(from));
        frame(h);
        h.event(button(from, true));
        frame(h);
        let to = match k % 3 {
            0 => from + vec2(dice.next() * 30.0 - 15.0, dice.next() * 30.0 - 15.0),
            _ => dice.at(w, high),
        };
        for s in 1..=4 {
            h.event(Event::PointerMoved(from + (to - from) * (s as f32 / 4.0)));
            frame(h);
        }
        h.event(button(to, false));
        frame(h);
    }
    for k in 0..6 {
        let at = dice.at(w, high);
        h.event(Event::PointerMoved(at));
        h.event(Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(dice.next() * 400.0 - 200.0, dice.next() * 400.0 - 200.0),
            phase: egui::TouchPhase::Move,
            modifiers: held[k % held.len()],
        });
        frame(h);
        frame(h);
    }
    for _ in 0..4 {
        let at = dice.at(w, high);
        for pressed in [true, false] {
            h.event(Event::PointerButton {
                pos: at,
                button: PointerButton::Secondary,
                pressed,
                modifiers: Modifiers::NONE,
            });
            frame(h);
        }
        frame(h);
        h.key_press(egui::Key::Escape);
        frame(h);
    }
}

/// Every sixth surface from the `part`th, so that the six parts run at once.
fn storms(part: usize) {
    let dir = tempfile::tempdir().unwrap();
    let mut failed = Vec::new();
    let mut dice = Dice(7 + part as u64);
    for (surface, open) in SURFACES.iter().skip(part).step_by(6) {
        for size in [(1280.0, 800.0), (360.0, 240.0)] {
            survives(&mut failed, format!("{surface}, {size:?}"), || {
                let mut a = drummed();
                a.session
                    .set_catalogue(applause_session::Catalogue::builtins_only());
                a.mixer = false;
                folders(&mut a, dir.path());
                let cfg = *a.session.config();
                let (mut player, _) = a.session.open_device_by_hand(cfg);
                let mut h = Harness::builder()
                    .with_size(vec2(size.0, size.1))
                    .with_step_dt(1.0 / 60.0)
                    .build_ui_state(|ui, app: &mut App| app.frame(ui), a);
                app::setup(&h.ctx);
                h.run_steps(2);
                open(&mut h);
                h.state_mut().session.transport(TransientCommand::Play);
                h.run_steps(2);
                storm(&mut h, &mut player, size, &mut dice);
            });
        }
    }
    none_failed(failed);
}

#[test]
fn every_surface_is_used_by_hand_large_and_small_part_1() {
    storms(0);
}

#[test]
fn every_surface_is_used_by_hand_large_and_small_part_2() {
    storms(1);
}

#[test]
fn every_surface_is_used_by_hand_large_and_small_part_3() {
    storms(2);
}

#[test]
fn every_surface_is_used_by_hand_large_and_small_part_4() {
    storms(3);
}

#[test]
fn every_surface_is_used_by_hand_large_and_small_part_5() {
    storms(4);
}

#[test]
fn every_surface_is_used_by_hand_large_and_small_part_6() {
    storms(5);
}
