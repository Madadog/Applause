//! **The picture, as a test.** The whole app is driven through a real wgpu
//! render with no window, and a PNG that changes fails the run until a human
//! approves the new one.
//!
//! # Approving a change
//!
//! A failing snapshot writes `<name>.new.png` and `<name>.diff.png` next to the
//! old one. Look at the diff; if it is the change you meant, replace the `.png`
//! with the `.new.png` and commit it. `UPDATE_SNAPSHOTS=1 cargo test -p
//! applause-studio` does that for every snapshot at once.
//!
//! # Why the app and not the widgets
//!
//! Because the bugs are in the composition. A fader draws correctly on its own
//! and is still one pixel under the label; a canvas culls correctly and still
//! starts at the wrong x because the header column changed width. Snapshotting
//! [`App::frame`] catches the whole layout at once, and it is the same entry
//! point the window calls.

use applause_studio_shared as _;

use std::sync::OnceLock;

use applause_studio::fixture::Shape;
use applause_studio::inspector::value_of;
use applause_studio::{app, App};
use eframe::egui_wgpu::{
    RenderState, RendererOptions, WgpuConfiguration, WgpuSetup, WgpuSetupExisting,
};
use egui_kittest::{kittest::Queryable, Harness};

/// The window the snapshots are taken in. Fixed, because a snapshot of a
/// different size is a different picture and would fail for that reason alone.
const SIZE: (f32, f32) = (1280.0, 800.0);

/// A harness around the app over a project, with the theme installed.
fn harness(mut app: App) -> Harness<'static> {
    without_harmony(&mut app);
    let h = Harness::builder()
        .with_size(egui::vec2(SIZE.0, SIZE.1))
        .wgpu_setup(WgpuSetup::Existing(gpu().setup.clone()))
        .build_ui(move |ui| app.frame(ui));
    app::setup(&h.ctx);
    h
}

/// Leave the chords and the key out of the picture. These projects are patterns
/// rather than music, and what is heard in one says nothing about what it is a
/// picture of. `tests/harmony.rs` has the pictures with them, over a song.
fn without_harmony(app: &mut App) {
    app.settings.harmony = applause_studio::harmony::Showing {
        lane: false,
        roll: false,
    };
}

/// **One GPU device for every test in this file**, made by the first to ask
/// and never destroyed.
///
/// `Harness::builder().wgpu()` makes an instance and a device per harness, and
/// the tests run on as many threads as the machine has cores. The Vulkan
/// loader finds a device in its own lists every time wgpu names an object —
/// which a debug build does for every buffer — and nothing guards those lists
/// against another thread creating or destroying a device meanwhile. About one
/// run in fourteen ended in SIGSEGV inside `libvulkan`, in whichever test was
/// drawing at the time.
///
/// With one device there is nothing to race against. Each harness still gets
/// its own renderer and its own textures on it, so no picture can depend on
/// which other tests are running.
///
/// **Not OpenGL.** A harness asks its instance which adapters it has, and an
/// OpenGL instance answers through one context that only one thread may hold:
/// shared, it panics with `BadAccess`. Nothing is lost, because the pictures
/// are only comparable when one rasterizer drew them all, and the one
/// egui_kittest reaches for first — a software one, so that the machine's
/// graphics card is not part of the picture — is Vulkan's (Mesa's lavapipe).
fn gpu() -> &'static Gpu {
    static GPU: OnceLock<Gpu> = OnceLock::new();
    GPU.get_or_init(|| {
        // What `.wgpu()` does, kept hold of.
        let mut setup = egui_kittest::wgpu::default_wgpu_setup();
        if let WgpuSetup::CreateNew(new) = &mut setup {
            new.instance_descriptor
                .backends
                .remove(eframe::wgpu::Backends::GL);
        }
        let instance = pollster::block_on(setup.new_instance());
        let state = pollster::block_on(RenderState::create(
            &WgpuConfiguration {
                wgpu_setup: setup,
                ..Default::default()
            },
            &instance,
            None,
            RendererOptions::PREDICTABLE,
        ))
        .unwrap_or_else(|why| panic!("nothing to draw the snapshots with ({why}). {LAVAPIPE}"));
        let drawn_by = state.adapter.get_info();
        Gpu {
            software: drawn_by.device_type == eframe::wgpu::DeviceType::Cpu,
            drawn_by: format!("{} ({:?})", drawn_by.name, drawn_by.backend),
            setup: WgpuSetupExisting {
                instance,
                adapter: state.adapter,
                device: state.device,
                queue: state.queue,
            },
        }
    })
}

/// The device every harness here draws with, and what it is.
struct Gpu {
    setup: WgpuSetupExisting,
    drawn_by: String,
    /// Whether that is a software rasterizer — the kind the pictures in
    /// `tests/snapshots` were drawn by.
    software: bool,
}

/// How to get the rasterizer the pictures were made with.
const LAVAPIPE: &str = "The pictures in tests/snapshots were drawn by Mesa's software \
    rasterizer for Vulkan, lavapipe, so that no graphics card is part of them: install it \
    (Debian and Ubuntu: mesa-vulkan-drivers; Fedora: mesa-vulkan-drivers; Arch: vulkan-swrast) \
    and egui_kittest will pick it.";

/// Compare the window with its picture, as [`Harness::snapshot`] does — and
/// when they differ on a machine where a graphics card did the drawing, say
/// that first. A card's pixels are not lavapipe's (an RTX 5060 Ti gets one of
/// these pictures wrong), and "the palette changed" is a poor way to learn it.
fn snapshot<State>(h: &mut Harness<'_, State>, name: &str) {
    let Err(differs) = h.try_snapshot(name) else {
        return;
    };
    let gpu = gpu();
    if gpu.software {
        panic!("{differs}");
    }
    panic!(
        "{differs}\n\nThis machine drew it with {}, which may be the whole difference. {LAVAPIPE}",
        gpu.drawn_by
    );
}

#[test]
fn the_whole_window_over_a_demo_project() {
    let mut h = harness(App::demo(Shape::demo()));
    h.run();
    snapshot(&mut h, "studio");
}

#[test]
fn an_empty_session_is_not_an_empty_window() {
    // The first thing a new user sees: "opens to a blank grey rectangle" is a
    // regression nobody writes a test for and everybody notices.
    let mut h = harness(App::new());
    h.run();
    snapshot(&mut h, "empty");
}

#[test]
fn the_arrangement_alone_with_the_mixer_hidden() {
    let mut app = App::demo(Shape::demo());
    app.mixer = false;
    let mut h = harness(app);
    h.run();
    snapshot(&mut h, "arrangement");
}

#[test]
fn a_big_session_zoomed_out_is_still_legible() {
    // The level-of-detail paths, whose *cost* `tests/perf.rs` asserts. At this
    // zoom no clip is wide enough for a name or for its notes, and what is
    // left still has to read as an arrangement.
    let mut app = App::demo(Shape::big());
    app.mixer = false;
    app.view.px_per_beat = 5.0;
    app.view.row_h = 34.0;

    let mut h = harness(app);
    h.run();
    snapshot(&mut h, "big-session");
}

#[test]
fn a_muted_clip_and_a_soloed_track_look_different_from_the_rest() {
    // State whose entire user-visible form is a colour: a muted clip, a soloed
    // track and an armed one — plus, since the armed track is a MIDI one with
    // no keyboard attached and the transport is recording, the status line's
    // warning that the pass has nothing to record from.
    let mut app = App::demo(Shape::demo());
    app.dispatch(vec![applause_studio::Intent::act("transport.record")]);
    let tracks: Vec<_> = app.session.document().tracks.iter().map(|t| t.id).collect();
    let clip = app.session.document().tracks[0].clips[1].id;
    app.session.edit_all([
        applause_model::clip::ClipCommand::SetMuted {
            track: tracks[0],
            clip,
            muted: true,
        }
        .into(),
        applause_model::track::TrackCommand::SetSolo {
            id: tracks[1],
            solo: true,
        }
        .into(),
        applause_model::track::TrackCommand::SetArm {
            id: tracks[0],
            arm: true,
        }
        .into(),
        applause_model::track::TrackCommand::SetGain {
            id: tracks[1],
            db: -12.0,
        }
        .into(),
        applause_model::track::TrackCommand::SetPan {
            id: tracks[1],
            pan: -0.7,
        }
        .into(),
    ]);

    let mut h = harness(app);
    h.run();
    snapshot(&mut h, "states");
}

#[test]
fn the_palette_shows_what_is_available_and_greys_what_is_not() {
    // "Greyed" is a colour, which no headless test can see. The demo project
    // has no notes selected, so every `note.*` verb in this list must be dim.
    let mut app = App::demo(Shape::demo());
    app.palette.open();
    app.palette.query = "e".into();

    let mut h = harness(app);
    h.run();
    snapshot(&mut h, "palette");
}

/// Open the demo project with its first MIDI clip in the roll, selected and
/// focused — the state every roll snapshot below starts from.
fn editing_a_clip(layout: applause_studio::app::Layout) -> App {
    let mut app = App::demo(Shape::demo());
    let track = app.session.document().tracks[0].id;
    let clip = app.session.document().tracks[0].clips[0].id;
    app.driver.edit.focus =
        applause_edit::focus::Focus::Piano(applause_edit::focus::PianoTarget { track, clip });
    let mut sel = applause_edit::Selection::new();
    sel.select_clip(track, clip);
    app.driver.edit.selection = sel;
    app.layout = layout;
    app.mixer = false;
    // Roughly what `view.open-piano` would leave behind, set directly: the verb
    // needs a canvas width to fit into and there has been no frame yet. The
    // full roll has a time axis of its own; the split pane shares the
    // arrangement's.
    app.view.px_per_beat = 150.0;
    app.roll_view.px_per_beat = 150.0;
    app
}

#[test]
fn the_split_view_puts_the_roll_under_the_arrangement() {
    // The roll and the arrangement share a time axis, so bar 3 is at the same
    // x in both — two surfaces agreeing, which a unit test of either cannot
    // see.
    let mut h = harness(editing_a_clip(applause_studio::app::Layout::Split));
    h.run();
    snapshot(&mut h, "piano-split");
}

#[test]
fn two_selected_clips_are_two_rolls_in_the_split_pane() {
    // One roll per selected clip, stacked on the arrangement's time axis, each
    // with its own keyboard — and short enough to fit, without a lane.
    let mut app = editing_a_clip(applause_studio::app::Layout::Split);
    let (track, clip) = {
        let d = app.session.document();
        (d.tracks[3].id, d.tracks[3].clips[0].id)
    };
    app.driver.edit.selection.add_clip(track, clip);
    app.view.px_per_beat = 60.0;
    let mut h = harness(app);
    h.run();
    snapshot(&mut h, "piano-stacked");
}

#[test]
fn the_roll_on_its_own_has_a_keyboard_and_a_velocity_lane() {
    let mut app = editing_a_clip(applause_studio::app::Layout::Piano);
    // A selected note, so the snapshot covers the selected fill and the
    // matching stalk in the lane.
    let clip = app.session.document().tracks[0].clips[0].id;
    let notes: Vec<_> = app.session.document().tracks[0].clips[0]
        .notes
        .iter()
        .map(|n| n.id)
        .collect();
    let mut sel = app.driver.edit.selection.clone();
    sel.add_note(clip, notes[2]);
    sel.add_note(clip, notes[3]);
    app.driver.edit.selection = sel;

    let mut h = harness(app);
    h.run();
    snapshot(&mut h, "piano-full");
}

#[test]
fn what_a_note_has_drawn_on_it_shows_on_the_note() {
    // One note bent up and back down, one with a held bend, one with a swell
    // of modulation; the Bend tool in hand, so the bends show their points.
    use applause_model::note::{Expr, ExprPoint, NoteCommand};
    use applause_time::MusicalTime;
    let mut app = editing_a_clip(applause_studio::app::Layout::Piano);
    let track = app.session.document().tracks[0].id;
    let c = app.session.document().tracks[0].clips[0].clone();
    let (a, b, d) = (&c.notes[2], &c.notes[3], &c.notes[5]);
    let mut draw = |note: &applause_model::note::Note, which, points: &[(i64, f32)]| {
        // In eighths of the note.
        let point = |(at, value): &(i64, f32)| ExprPoint::new(MusicalTime(note.len.0 * at / 8), *value);
        app.session.edit(NoteCommand::SetExpression {
            track,
            clip: c.id,
            note: note.id,
            which,
            points: points.iter().map(point).collect(),
        });
    };
    draw(a, Expr::Pitch, &[(0, 0.0), (4, 2.0), (8, -1.0)]);
    draw(b, Expr::Pitch, &[(3, -5.0)]);
    draw(d, Expr::Modulation, &[(1, 0.0), (5, 1.0), (8, 0.4)]);
    let mut sel = app.driver.edit.selection.clone();
    sel.add_note(c.id, a.id);
    app.driver.edit.selection = sel;
    app.settings.roll_tools.tool = applause_studio::settings::Tool::Bend;
    let mut h = harness(app);
    h.run();
    snapshot(&mut h, "piano-note-bend");
}

#[test]
fn the_notes_of_a_phrase_are_joined_by_a_line() {
    // Eight notes, of which one ends early, so that the line goes on along its
    // row, and another has a lower one beginning with it, which is hollow.
    use applause_model::ids::{NoteId, PhraseId};
    use applause_model::note::NoteCommand;
    let mut app = editing_a_clip(applause_studio::app::Layout::Piano);
    let track = app.session.document().tracks[0].id;
    let clip = app.session.document().tracks[0].clips[0].clone();
    let (id, short, above) = (clip.id, &clip.notes[1], &clip.notes[4]);
    let len = applause_time::MusicalTime(short.len.0 / 3);
    app.session.edit(NoteCommand::Resize { track, clip: id, note: short.id, len });
    app.session.edit(NoteCommand::Add {
        track,
        clip: id,
        note: NoteId(9_000),
        pitch: above.pitch - 4,
        start: above.start,
        len: above.len,
        velocity: 0.8,
    });
    let line = clip.notes.iter().map(|n| n.id).chain([NoteId(9_000)]);
    for note in line {
        app.session.edit(NoteCommand::SetPhrase { track, clip: id, note, phrase: Some(PhraseId(1)) });
    }
    let mut h = harness(app);
    h.run();
    snapshot(&mut h, "piano-phrase");
}

#[test]
fn a_slide_being_dragged_and_a_panel_of_vibrato() {
    // Slides, smooth, made by the panel and closed; then one being drawn by
    // hand over the grid, and at last the vibrato's panel over all of it.
    use applause_studio::settings::{LineBy, Tool};
    use applause_studio::Intent;
    let mut app = editing_a_clip(applause_studio::app::Layout::Piano);
    app.settings.roll_tools.tool = Tool::Bend;
    app.settings.roll_tools.stroke = LineBy::Slide;
    app.roll_view.px_per_beat = 200.0;
    without_harmony(&mut app);
    let mut h = Harness::builder()
        .with_size(egui::vec2(SIZE.0, SIZE.1))
        .wgpu_setup(WgpuSetup::Existing(gpu().setup.clone()))
        .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
    app::setup(&h.ctx);
    h.run();
    h.state_mut().dispatch(vec![Intent::act("roll.shape-slides")]);
    h.run();
    snapshot(&mut h, "piano-slides-panel");
    h.get_by_label("Keep the reshaped notes").click();
    h.run();
    h.state_mut().dispatch(vec![Intent::act("roll.shape-vibrato")]);
    h.run();
    snapshot(&mut h, "piano-vibrato-panel");
}

#[test]
fn a_notes_bar_is_open_while_modulation_is_drawn_in_it() {
    let mut app = editing_a_clip(applause_studio::app::Layout::Piano);
    app.settings.roll_tools.tool = applause_studio::settings::Tool::Modulation;
    app.roll_view.px_per_beat = 300.0;
    let mut h = harness(app);
    h.run();
    // From the foot of the D sharp, a swell and some of the way back.
    let from = egui::pos2(664.0, 428.0);
    h.hover_at(from);
    h.step();
    h.drag_at(from);
    h.step();
    for k in 1..=30 {
        let u = k as f32 / 30.0;
        let up = (u * 2.2).sin() * 60.0 + (k % 3) as f32 - 1.0;
        h.hover_at(from + egui::vec2(130.0 * u, -up));
        h.step();
    }
    snapshot(&mut h, "piano-modulation-drawn");
}

#[test]
fn a_rubber_band_in_the_roll_is_exactly_where_the_pointer_went() {
    // Corner to corner from the press to the pointer, part-way into a row at
    // either end — not stretched to row boundaries or the grid. Only the
    // picture can say so: the notes it selects are the same either way.
    let mut app = editing_a_clip(applause_studio::app::Layout::Piano);
    app.settings.roll_tools.tool = applause_studio::settings::Tool::Cursor;
    let mut h = harness(app);
    h.run();
    let (from, to) = (egui::pos2(301.0, 203.0), egui::pos2(523.0, 329.0));
    h.hover_at(from);
    h.step();
    h.drag_at(from);
    h.step();
    h.hover_at(to);
    h.step();
    h.hover_at(to);
    h.step();
    snapshot(&mut h, "piano-band");
}

#[test]
fn notes_open_on_the_timeline_have_their_keys_tools_and_velocities() {
    // The same roll as in the pane, under the names of its clips.
    let mut app = editing_a_clip(applause_studio::app::Layout::Arrange);
    let track = app.driver.edit.focus.piano().unwrap().track;
    app.note_rows.insert(track, applause_studio::arrange::notes::Open::new(240.0));
    app.view.px_per_beat = 64.0;

    let mut h = harness(app);
    h.run();
    snapshot(&mut h, "piano-on-the-timeline");
}

#[test]
fn a_selected_clip_looks_selected() {
    // `Selection` holding an id proves nothing about whether anything on
    // screen changed.
    let mut app = App::demo(Shape::demo());
    let track = app.session.document().tracks[0].id;
    let clip = app.session.document().tracks[0].clips[1].id;
    let mut sel = applause_edit::Selection::new();
    sel.select_clip(track, clip);
    app.driver.edit.selection = sel;

    let mut h = harness(app);
    h.run();
    snapshot(&mut h, "selected-clip");
}

#[test]
fn a_track_with_its_automation_showing() {
    // Everything the lane painter can do, in one picture: a clip window
    // against uncovered lane either side, a linear ramp and a held step, the
    // breakpoints, the resting line, and a second lane with no clip at all.
    let mut app = App::demo(Shape::demo());
    app.mixer = false;
    app.view.px_per_beat = 46.0;
    let track = app.session.document().tracks[0].id;
    app.open.insert(track);
    let mut sel = applause_edit::Selection::new();
    sel.select_track(track);
    app.driver.edit.selection = sel;
    let mut h = harness(app);
    h.run();
    snapshot(&mut h, "automation");
}

#[test]
fn the_plugin_picker_over_the_slot_it_is_filling() {
    // Two things only a render can check: that the window is *over* the mixer
    // rather than clipped by it, and that the format tag, the name and the
    // vendor fit on one row at the width the window opens at.
    //
    // **Drawn beside the app rather than through it, over a catalogue this test
    // owns.** The real picker scans the disk, so its list is a fact about the
    // machine, and a golden image of one developer's plugin folders is not a
    // test.
    let mut app = App::demo(Shape::demo());
    without_harmony(&mut app);
    let track = app.session.document().tracks[1].id;
    let mut browsing =
        applause_studio::browser::Browsing::new(track, applause_model::plugin::PluginSlot::Fx(1));
    let catalogue = applause_session::Catalogue::builtins();
    let mut h = Harness::builder()
        .with_size(egui::vec2(SIZE.0, SIZE.1))
        .wgpu_setup(WgpuSetup::Existing(gpu().setup.clone()))
        .build_ui(move |ui| {
            app.frame(ui);
            // `Idle`: this picture is of a picker whose list is settled. What
            // the window looks like *while* the disk is being read is one
            // label's worth of difference and is asserted in words, not pixels
            // (see `browser::looking`'s tests).
            applause_studio::browser::show(
                ui,
                &mut browsing,
                "Bass",
                &catalogue,
                &applause_session::PluginScan::Idle,
                &mut true,
            );
        });
    app::setup(&h.ctx);
    h.run();
    snapshot(&mut h, "plugin-browser");
    // Looked for by what it is for, and the sounds there are.
    for c in "tape".chars() {
        h.input_mut().events.push(egui::Event::Text(c.to_string()));
    }
    h.run();
    snapshot(&mut h, "plugin-browser-sounds");
}

#[test]
fn the_parameter_editor_of_a_plugin_with_no_gui_of_its_own() {
    // The fallback editor: a wall of sliders. The reset tick on each bar is a
    // one-pixel line whose whole job is to be findable.
    let mut app = App::demo(Shape::demo());
    let processor = app.session.document().tracks[0].fx[0].id;
    app.editors.push(processor);
    let eq = applause_model::plugin::BuiltinId::Eq;
    app.settings.faces.show_sliders(eq, true);
    let mut h = harness(app);
    h.run();
    snapshot(&mut h, "plugin-inspector");
}

/// The demo with a SoundFont player on track 0, on a bank written into `dir`,
/// and its editor open.
fn soundfont_app(dir: &tempfile::TempDir) -> App {
    use applause_model::plugin::{PluginCommand, PluginRef, PluginSlot};
    let bank = dir.path().join("bank.sf2");
    applause_dsp::soundfont::testing::basic(&bank).unwrap();
    let mut app = App::demo(Shape::demo());
    let track = app.session.document().tracks[0].id;
    let processor = app.session.ids().processor();
    app.session.edit(PluginCommand::Insert {
        track,
        slot: PluginSlot::Instrument,
        id: processor,
        plugin: PluginRef::soundfont(&bank),
    });
    app.editors.push(processor);
    app
}

#[test]
fn the_soundfont_players_editor_in_columns() {
    // Every knob at once: three columns, each section whole under its
    // heading; dropdowns for the modes, checkboxes for the switches, the
    // preset as a button that opens the browser, and the bank's file above.
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness(soundfont_app(&dir));
    h.run();
    snapshot(&mut h, "soundfont-inspector");
}

#[test]
fn the_soundfont_players_editor_as_one_list() {
    // The `plugin_columns` setting off: the list it was before.
    let dir = tempfile::tempdir().unwrap();
    let mut app = soundfont_app(&dir);
    app.settings.plugin_columns = false;
    let mut h = harness(app);
    h.run();
    snapshot(&mut h, "soundfont-inspector-list");
}

#[test]
fn the_soundfont_preset_browser_shows_a_bank_at_a_time() {
    use egui_kittest::kittest::Queryable;
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness(soundfont_app(&dir));
    h.run();
    h.get_by_label("preset").click();
    h.run();
    snapshot(&mut h, "soundfont-preset-browser");
}

#[test]
fn a_strip_with_a_chain_in_its_processor_box() {
    // Every state a slot has, in one picture: an instrument, three inserts, a
    // bypassed one, an empty one to add to — and a strip whose track has no
    // inserts at all, which still gets the same box height so the faders line
    // up across the console.
    let mut app = App::demo(Shape::demo());
    app.view.row_h = 44.0;
    let mut h = harness(app);
    h.run();
    snapshot(&mut h, "processor-box");
}

#[test]
fn the_master_channel_with_effects_and_a_lane_on_one() {
    // Picked, with three effects in its box, one of them bypassed, and the
    // threshold of the first drawn over the song: its lane is under the last
    // track, in a row of the master's own.
    use applause_model::automation::{AutomationCommand, AutomationTarget, Scale};
    use applause_model::curve::Interp;
    use applause_model::ids::{LaneId, ProcessorId, TrackId};
    use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
    use applause_time::MusicalTime;
    let mut app = App::demo(Shape::demo());
    app.view.row_h = 44.0;
    let (track, lane) = (TrackId::MASTER, LaneId(9_001));
    let chain = [BuiltinId::Compressor, BuiltinId::Eq, BuiltinId::Limiter];
    for (n, plugin) in chain.into_iter().enumerate() {
        app.session.edit(PluginCommand::Insert {
            track,
            slot: PluginSlot::Fx(n),
            id: ProcessorId(9_000 + n as u64),
            plugin: PluginRef::Builtin(plugin),
        });
    }
    let (slot, bypass) = (PluginSlot::Fx(1), true);
    app.session.edit(PluginCommand::SetBypass {
        track,
        slot,
        bypass,
    });
    app.session.edit(AutomationCommand::AddLane {
        track,
        lane,
        target: AutomationTarget::PluginParam {
            processor: ProcessorId(9_000),
            param: 0,
        },
        default: -18.0,
        scale: Some(Scale::new(-60.0, 0.0)),
    });
    for (beat, value) in [(0, -10.0), (8, -30.0), (14, -30.0), (18, -12.0)] {
        app.session.edit(AutomationCommand::SetPoint {
            track,
            lane,
            at: MusicalTime::BEAT * beat,
            value,
            interp: Interp::Linear,
            tension: 0.0,
        });
    }
    app.open.insert(track);
    app.driver.edit.selection.select_track(track);
    let mut h = harness(app);
    h.run();
    snapshot(&mut h, "master-strip");
}

#[test]
fn a_lane_armed_to_record_says_so() {
    // Read / Touch / Latch / Write changes nothing visible about the *curve*,
    // so the chip is the only way to tell an armed lane from a safe one.
    use applause_model::automation::{AutoMode, AutomationCommand};
    let mut app = App::demo(Shape::demo());
    app.mixer = false;
    app.view.px_per_beat = 46.0;
    let track = app.session.document().tracks[0].id;
    let lanes: Vec<_> = app.session.document().tracks[0]
        .lanes
        .iter()
        .map(|l| l.id)
        .collect();
    for (lane, mode) in lanes.into_iter().zip([AutoMode::Latch, AutoMode::Write]) {
        app.session
            .edit(AutomationCommand::SetLaneMode { track, lane, mode });
    }
    app.open.insert(track);
    let mut h = harness(app);
    h.run();
    snapshot(&mut h, "automation-armed");
}

#[test]
fn a_lane_on_a_plugin_parameter_reads_in_the_plugins_own_units() {
    // The lane runs 20 Hz–20 kHz logarithmically because that is what the EQ's
    // knob does — so the header reads in hertz, the curve is drawn on the same
    // axis the slider uses, and half way up the band is a frequency somebody
    // would choose.
    use applause_model::automation::{AutomationCommand, AutomationTarget};
    use applause_model::curve::Interp;
    use applause_time::MusicalTime;

    let mut app = App::demo(Shape::demo());
    app.mixer = false;
    app.view.px_per_beat = 46.0;
    let track = app.session.document().tracks[0].id;
    let processor = app.session.document().tracks[0].fx[0].id;
    let param = app
        .session
        .params(processor)
        .iter()
        .find(|p| p.logarithmic && p.min > 0.0)
        .expect("the built-in EQ has a frequency knob")
        .clone();
    let now = value_of(&app.session.document().tracks[0].fx[0], &param);

    let lane = app.session.ids().lane();
    app.session.edit(AutomationCommand::AddLane {
        track,
        lane,
        target: AutomationTarget::PluginParam {
            processor,
            param: param.id,
        },
        default: now,
        scale: Some(param.scale()),
    });
    // A sweep across the parameter's whole span, in its own units.
    for (beat, at) in [(0, 0.0), (3, 0.5), (6, 0.95), (8, 0.1)] {
        app.session.edit(AutomationCommand::SetPoint {
            track,
            lane,
            at: MusicalTime::BEAT * (beat + 2),
            value: param.at(at) as f64,
            interp: Interp::Linear,
            tension: 0.0,
        });
    }

    app.open.insert(track);
    let mut sel = applause_edit::Selection::new();
    sel.select_track(track);
    app.driver.edit.selection = sel;
    let mut h = harness(app);
    h.run();
    snapshot(&mut h, "automation-parameter");
}

#[test]
fn an_editor_window_is_actually_on_top_of_the_app() {
    // Everything this app puts in an `egui::Window` — the parameter editor,
    // the plugin picker, the palette — is drawn in a different layer from the
    // panels, and this checks that layer reaches the screen.
    let mut app = App::demo(Shape::demo());
    let processor = app.session.document().tracks[0].fx[0].id;
    app.editors.push(processor);
    let eq = applause_model::plugin::BuiltinId::Eq;
    app.settings.faces.show_sliders(eq, true);
    let mut h = harness(app);
    h.run();
    snapshot(&mut h, "plugin-editor");
}

#[test]
fn the_audio_dialog_says_what_is_open_and_what_is_not() {
    // Deterministic *because* the dialog is sealed: a default `Settings` never
    // enumerates, so this picture is a fact about the program rather than the
    // machine running the suite.
    let mut app = App::new();
    app.perform_own("audio.settings");
    let mut h = harness(app);
    // `run_steps` and not `run`: an open audio dialog asks for a repaint every
    // frame so its live readouts advance, so `run` — which loops until the ui
    // settles — would never terminate. Four passes is plenty for a window egui
    // hides for one pass while it measures it.
    h.run_steps(4);
    snapshot(&mut h, "audio-device");
}

/// The demo with its second (audio) track comped: its first clip stashed, then
/// a second pass stashed under a third. Returns the app and the track.
fn comped() -> (App, applause_model::ids::TrackId) {
    use applause_model::clip::{AudioSource, ClipCommand};
    use applause_model::takes::TakeCommand;

    let mut app = App::demo(Shape::demo());
    app.mixer = false;
    // The demo's second track is audio. Its first clip becomes the take that
    // got stashed, and a new pass over the same bars becomes the active one.
    let track = app.session.document().tracks[1].id;
    let covered = app.session.document().tracks[1].audio_clips[0].id;
    let (start, len) = {
        let c = &app.session.document().tracks[1].audio_clips[0];
        (c.start, c.len)
    };
    let (second, third) = { (app.session.ids().clip(), app.session.ids().clip()) };
    let comp = app.session.ids().comp();
    app.session.edit_all([
        ClipCommand::AddAudio {
            track,
            clip: second,
            source: AudioSource::Take(90),
            start,
            len,
            offset_samples: 0,
        }
        .into(),
        TakeCommand::Stash {
            track,
            comp,
            stash: covered,
            active: second,
        }
        .into(),
        ClipCommand::AddAudio {
            track,
            clip: third,
            source: AudioSource::Take(91),
            start,
            len,
            offset_samples: 0,
        }
        .into(),
        TakeCommand::Stash {
            track,
            comp,
            stash: second,
            active: third,
        }
        .into(),
    ]);
    assert_eq!(
        app.session.document().track(track).unwrap().takes.len(),
        2,
        "the two earlier passes should be stashed, not on the timeline"
    );
    (app, track)
}

#[test]
fn a_comped_clip_says_how_many_takes_it_is_one_of() {
    // A stashed take is not in the track's clip list, so the badge is the only
    // visible difference between one recording and the third pass over the
    // same bars — until the takes are shown.
    let (app, _) = comped();
    let mut h = harness(app);
    h.run();
    snapshot(&mut h, "comp-takes");
}

#[test]
fn shown_takes_sit_on_rows_of_their_own() {
    // The two stashed passes, each where it sits on the timeline, dimmed
    // because neither is heard.
    let (mut app, track) = comped();
    app.takes_open.insert(track);
    let mut h = harness(app);
    h.run();
    snapshot(&mut h, "comp-take-rows");
}

#[test]
fn the_tempo_lane_reads_each_change_and_takes_a_typed_one() {
    // Each chip says what its change changes; one too close to the next to be
    // read keeps a sliver, which can still be grabbed; and the field a
    // double-click opens sits under the lane, over the canvas, and is legible
    // there.
    use applause_model::tempo::TempoCommand;
    use applause_time::MusicalTime;
    let bar = |n: i64| MusicalTime::BEAT * 4 * (n - 1);
    let mut app = App::demo(Shape::demo());
    app.mixer = false;
    app.session.edit_all([
        TempoCommand::SetSegment {
            at: bar(3),
            bpm: 90.0,
        }
        .into(),
        TempoCommand::SetTimeSignature {
            at: bar(5),
            numer: 3,
            denom: 4,
        }
        .into(),
        TempoCommand::SetSegment {
            at: bar(5) + MusicalTime(MusicalTime::BEAT.0 / 2),
            bpm: 100.0,
        }
        .into(),
    ]);
    let x = 184.0 + applause_studio::sidebar_tabs::RAIL_W + app.view.x_of(bar(7));
    let mut h = harness(app);
    h.run();

    let pos = egui::pos2(x, 61.0 + applause_studio::arrange::RULER_H + applause_studio::sections_lane::SECTIONS_H + 9.0);
    h.hover_at(pos);
    h.step();
    for _ in 0..2 {
        for pressed in [true, false] {
            h.input_mut().events.push(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
        }
    }
    h.run();
    snapshot(&mut h, "tempo-lane");
}

/// A song at 120, 60 and 180 bpm, with its recordings, a lane and the roll open
/// under them, and the timeline even in beats or in seconds.
fn uneven(seconds: bool) -> App {
    use applause_model::tempo::TempoCommand;
    let bar = |n: i64| applause_time::MusicalTime::BEAT * 4 * (n - 1);
    let mut app = editing_a_clip(applause_studio::app::Layout::Split);
    app.mixer = false;
    app.view.px_per_beat = 32.0;
    let change = |at, bpm| TempoCommand::SetSegment { at, bpm }.into();
    app.session
        .edit_all([change(bar(3), 60.0), change(bar(5), 180.0)]);
    let track = app.session.document().tracks[0].id;
    app.open.insert(track);
    app.settings.even_in_seconds = seconds;
    app
}

#[test]
fn a_timeline_even_in_beats_draws_recordings_to_fit_the_bars() {
    let mut h = harness(uneven(false));
    h.run();
    snapshot(&mut h, "timeline-beats");
}

#[test]
fn a_timeline_even_in_seconds_draws_bars_to_fit_the_recordings() {
    // The same song: bars 3 and 4 are twice as wide as the first two and those
    // after them two thirds, on the ruler and in the roll under it, and a
    // recording has one scale all the way through.
    let mut h = harness(uneven(true));
    h.run();
    snapshot(&mut h, "timeline-seconds");
}

/// The same song, going gradually from each of its tempos to the next.
fn ramped(seconds: bool) -> App {
    use applause_model::tempo::TempoCommand;
    let mut app = uneven(seconds);
    let bar = |n: i64| applause_time::MusicalTime::BEAT * 4 * (n - 1);
    let ramp = |at| TempoCommand::SetRamp { at, on: true }.into();
    app.session.edit_all([ramp(bar(1)), ramp(bar(3))]);
    app
}

#[test]
fn a_ramp_is_a_slope_on_the_tempo_lane() {
    let mut h = harness(ramped(false));
    h.run();
    snapshot(&mut h, "ramps-beats");
}

#[test]
fn a_ramp_makes_bars_narrower_and_wider_by_and_by() {
    let mut h = harness(ramped(true));
    h.run();
    snapshot(&mut h, "ramps-seconds");
}

#[test]
fn a_tracks_colour_is_on_its_header_its_clips_and_its_strip() {
    // Three coloured tracks and one left alone, so the kind's own colour is
    // in frame beside them, and the audio track's waveform is lightened from
    // its colour rather than left the default green.
    use applause_edit::actions::track::SWATCHES;
    use applause_model::track::TrackCommand;
    let swatch = |name: &str| {
        SWATCHES
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, c)| *c)
            .unwrap()
    };
    let mut app = App::demo(Shape::demo());
    let ids: Vec<_> = app.session.document().tracks.iter().map(|t| t.id).collect();
    app.session.edit_all([
        TrackCommand::SetColour {
            id: ids[0],
            colour: Some(swatch("red")),
        }
        .into(),
        TrackCommand::SetColour {
            id: ids[1],
            colour: Some(swatch("purple")),
        }
        .into(),
        TrackCommand::SetColour {
            id: ids[2],
            colour: Some(swatch("yellow")),
        }
        .into(),
    ]);
    let mut h = harness(app);
    h.run();
    snapshot(&mut h, "track-colours");
}

#[test]
fn a_strip_shows_its_input_its_sends_and_where_it_goes() {
    // Every new control off its resting state, so a regression in any of them
    // shows: a trim pushed up, polarity inverted, a pre-fader send beside the
    // fixture's post-fader one, a strip with three sends, and the monitor
    // dimmed.
    use applause_model::prefs::PrefsCommand;
    use applause_model::routing::RoutingCommand;
    use applause_model::track::TrackCommand;
    let mut app = App::demo(Shape::demo());
    let ids: Vec<_> = app.session.document().tracks.iter().map(|t| t.id).collect();
    let mut cmds: Vec<applause_model::Command> = vec![
        TrackCommand::SetShelf {
            id: ids[0],
            shelf: applause_model::track::Shelf::Low,
            db: -7.5,
        }
        .into(),
        TrackCommand::SetShelf {
            id: ids[0],
            shelf: applause_model::track::Shelf::High,
            db: 3.0,
        }
        .into(),
        TrackCommand::SetShelf {
            id: ids[1],
            shelf: applause_model::track::Shelf::High,
            db: 12.0,
        }
        .into(),
        TrackCommand::SetShelfFrequency {
            id: ids[1],
            shelf: applause_model::track::Shelf::High,
            hz: 1_200.0,
        }
        .into(),
        TrackCommand::SetWidth {
            id: ids[0],
            width: 0.3,
        }
        .into(),
        TrackCommand::SetPan {
            id: ids[1],
            pan: -0.4,
        }
        .into(),
        TrackCommand::SetWidth {
            id: ids[1],
            width: 1.8,
        }
        .into(),
        TrackCommand::SetInputTrim {
            id: ids[0],
            db: 9.0,
        }
        .into(),
        TrackCommand::SetPolarity {
            id: ids[0],
            invert: true,
        }
        .into(),
        RoutingCommand::AddSend {
            id: ids[1],
            dest: ids[2],
            level_db: -12.0,
            pre: true,
        }
        .into(),
    ];
    // Keys 4 already sends to the bus; two more make three sends on one
    // strip, which is all the rows a console this tall has room for.
    for dest in [ids[0], ids[1]] {
        cmds.push(
            RoutingCommand::AddSend {
                id: ids[3],
                dest,
                level_db: -3.0,
                pre: false,
            }
            .into(),
        );
    }
    app.session.edit_all(cmds);
    app.session.prefer(PrefsCommand::SetMonitorDim { on: true });
    let mut h = harness(app);
    h.run();
    snapshot(&mut h, "strip-controls");
}

#[test]
fn the_meters_show_the_average_the_peak_over_it_the_hold_and_a_clip() {
    // Every part of the meter off its resting state: Keys 1 a steady body with
    // a transient over it; Gtr 2 armed, metering its mono input in the arm
    // colour; Keys 4 hot, with a held line above a peak that has fallen; and
    // the master clipped, its readout red.
    use applause_session::{Level, TrackLevels};
    let mut app = App::demo(Shape::demo());
    let ids: Vec<_> = app.session.document().tracks.iter().map(|t| t.id).collect();
    let stereo = |peak: f32, rms: f32| Level {
        peak: [peak, peak * 0.8],
        rms: [rms, rms * 0.8],
        channels: 2,
    };
    let gtr = ids[1];
    app.session
        .edit(applause_model::track::TrackCommand::SetArm { id: gtr, arm: true });
    let levels = |keys4: Level| {
        vec![
            TrackLevels {
                track: ids[0],
                out: stereo(0.7, 0.12),
                input: Level::default(),
            },
            TrackLevels {
                track: gtr,
                out: Level::default(),
                input: Level {
                    peak: [0.35, 0.0],
                    rms: [0.1, 0.0],
                    channels: 1,
                },
            },
            TrackLevels {
                track: ids[2],
                out: Level::default(),
                input: Level::default(),
            },
            TrackLevels {
                track: ids[3],
                out: keys4,
                input: Level::default(),
            },
        ]
    };
    // A loud hit on Keys 4 and the master, then a second of a quieter signal:
    // the peaks fall away and the held lines stay where they were.
    app.meters
        .update(&levels(stereo(0.95, 0.5)), &[gtr], stereo(1.2, 0.6), 0.0);
    for i in 1..=10 {
        app.meters.update(
            &levels(stereo(0.5, 0.4)),
            &[gtr],
            stereo(0.6, 0.4),
            i as f64 * 0.1,
        );
    }
    app.freeze_meters = true;
    let mut h = harness(app);
    h.run();
    snapshot(&mut h, "meters");
}

#[test]
fn the_browser_with_a_plugin_being_dragged_onto_a_track() {
    // The Plugins tab, and an effect held over a track header: the row lit,
    // the name following the pointer.
    let mut app = App::demo(Shape::demo());
    app.sidebar.open = true;
    app.sidebar.tab = applause_studio::sidebar::Tab::Plugins;
    let keys = app.session.document().tracks[0].name.clone();
    let fx = app
        .session
        .catalogue()
        .matching("", Some(applause_session::PluginKind::Effect))[0]
        .name
        .clone();
    let mut h = harness(app);
    h.run();
    use egui_kittest::kittest::Queryable;
    let from = h.get_by_label(&format!("Browse {fx}")).rect().center();
    let to = h.get_by_label(&format!("Track {keys}")).rect().center();
    h.hover_at(from);
    h.step();
    h.drag_at(from);
    h.step();
    h.hover_at(to);
    h.step();
    h.step();
    snapshot(&mut h, "browser-drag");
}

#[test]
fn an_insert_being_dragged_to_another_strip() {
    // The first strip's top insert held over the second strip's chain: the
    // hole where it was, the gap opened where it will land with its name in
    // it, and the label on the pointer.
    let app = App::demo(Shape::demo());
    let (src, dest) = {
        let d = app.session.document();
        (d.tracks[0].id, d.tracks[1].id)
    };
    let mut h = harness(app);
    h.run();
    let at = |h: &Harness<'static>, t, n| {
        h.ctx
            .read_response(applause_studio::rack::slot_id(t, n))
            .unwrap()
            .rect
    };
    let from = at(&h, src, 1).center();
    // The top half of the second strip's first insert: the gap above it.
    let r = at(&h, dest, 0);
    let to = egui::pos2(r.center().x, r.min.y + 2.0);
    h.hover_at(from);
    h.step();
    h.drag_at(from);
    h.step();
    h.hover_at(to);
    h.step();
    h.step();
    snapshot(&mut h, "rack-drag");
}

#[test]
fn an_audio_strips_input_picker_open() {
    // One track on a channel of its own and the picker open on it: the ticked
    // row, the two lists, the way to the dialog. The strip's button shows the
    // choice without brackets; a track following the default would have them.
    use egui_kittest::kittest::Queryable;
    let mut app = App::demo(Shape::demo());
    let gtr = app
        .session
        .document()
        .tracks
        .iter()
        .find(|t| t.kind == applause_model::track::TrackKind::Audio)
        .map(|t| (t.id, t.name.clone()))
        .unwrap();
    app.session.set_track_input(gtr.0, Some(vec![1]));
    let mut h = harness(app);
    h.run();
    h.get_by_label(&format!("Input {}", gtr.1)).click();
    h.run();
    snapshot(&mut h, "strip-input-picker");
}

#[test]
fn the_locations_window_lists_the_loop_the_markers_and_the_scenes() {
    use applause_model::routing::RoutingCommand;
    use applause_model::transport::TransportCommand;
    use applause_time::MusicalTime;
    let mut app = App::demo(Shape::demo());
    app.mixer = false;
    app.session.edit_all([
        TransportCommand::SetLoop {
            start: MusicalTime::BEAT * 4,
            end: MusicalTime::BEAT * 12,
        }
        .into(),
        RoutingCommand::SaveScene {
            name: "Rough mix".into(),
        }
        .into(),
    ]);
    app.perform_own("view.toggle-locations");
    let mut h = harness(app);
    h.run();
    snapshot(&mut h, "locations");
}

#[test]
fn a_song_is_made_of_a_loop_in_a_grid() {
    use applause_model::transport::TransportCommand;
    use applause_time::MusicalTime;
    let mut app = App::mix();
    app.mixer = false;
    let (start, end) = (MusicalTime::ZERO, MusicalTime::BEAT * 16);
    app.session.edit_all([TransportCommand::SetLoop { start, end }.into()]);
    app.perform_own("section.make-song");
    let mut h = harness(app);
    h.run();
    snapshot(&mut h, "song-form");
}

#[test]
fn a_chord_sheet_has_the_parts_their_bars_and_their_words() {
    use applause_model::ids::MarkerId;
    use applause_model::marker::MarkerCommand;
    use applause_time::MusicalTime;
    let mut app = App::mix();
    app.mixer = false;
    let text = "Verse\nNobody told me it was late\nNobody left the light on\n\n\
                Chorus\nHome, home by the long way round";
    let words = applause_model::words::WordsCommand::Set { text: text.into() };
    let marks = [(0, "Verse"), (4, "Chorus"), (6, "End")].into_iter().enumerate();
    let marks = marks.map(|(i, (bar, name))| {
        let (id, at) = (MarkerId(900 + i as u64), MusicalTime::BEAT * (4 * bar));
        MarkerCommand::Add { id, at, name: name.into() }.into()
    });
    app.session.edit_all(marks.chain([words.into()]).collect::<Vec<_>>());
    app.perform_own("project.chord-sheet");
    let mut h = harness(app);
    // The chords are worked out beside the window.
    for _ in 0..40 {
        h.step();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    h.run();
    snapshot(&mut h, "chord-sheet");
}

#[test]
fn two_mixes_have_a_switch_on_the_master() {
    let mut app = App::demo(Shape::demo());
    app.session.edit_all([applause_model::routing::RoutingCommand::SwapMix.into()]);
    app.perform_own("view.toggle-locations");
    let mut h = harness(app);
    h.run();
    snapshot(&mut h, "two-mixes");
}

/// The mix with two bars of it rendered into the visualiser, which is the same
/// picture every time: nothing here plays.
fn visualised(scene: applause_studio::visualiser::Scene) -> App {
    use applause_model::transport::TransportCommand;
    use applause_time::MusicalTime;
    let mut app = App::mix();
    app.mixer = false;
    app.session.edit_all([TransportCommand::SetLoop {
        start: MusicalTime::BEAT * 4,
        end: MusicalTime::BEAT * 12,
    }
    .into()]);
    app.visualiser.look_at(scene);
    app.perform_own("visualiser.render");
    app
}

#[test]
fn a_mix_divided_by_who_it_is_made_of() {
    let mut h = harness(visualised(Default::default()));
    h.run();
    snapshot(&mut h, "visualiser-mix");
}

#[test]
fn what_an_eq_does_to_a_track_in_the_light_theme() {
    use applause_model::routing::Route;
    let mut app = visualised(applause_studio::visualiser::Scene::Chain(Route::Track(
        applause_model::ids::TrackId(1),
    )));
    let eq = app.session.document().tracks[0].fx[0].id;
    app.visualiser.after = Some(applause_session::Point::After(
        applause_model::ids::TrackId(1),
        eq,
    ));
    app.settings.theme = applause_studio::theme::Theme::Light;
    let mut h = harness(app);
    h.run();
    snapshot(&mut h, "visualiser-chain");
}

#[test]
fn the_roll_shades_what_is_outside_the_key() {
    use applause_model::prefs::{PrefsCommand, Scale, ScaleKind};
    let mut app = editing_a_clip(applause_studio::app::Layout::Piano);
    app.session.prefer(PrefsCommand::SetScale {
        scale: Some(Scale {
            root: 2,
            kind: ScaleKind::Minor,
        }),
    });
    let mut h = harness(app);
    h.run();
    snapshot(&mut h, "piano-scale");
}

#[test]
fn the_routing_matrix_over_the_demo_project() {
    // Every state the grid has, in one picture: two tracks routed into a bus,
    // one aux send at −6, a master column that takes outputs and no sends, the
    // diagonal, and the cells that would feed back if the bus could send to its
    // own inputs. The fixture is wired for exactly this — see `fixture::wiring`.
    let mut app = App::demo(Shape::demo());
    app.mixer = false;
    app.perform_own("view.toggle-routing");
    let mut h = harness(app);
    h.run();
    snapshot(&mut h, "routing");
}

#[test]
fn the_audio_dialog_says_where_each_track_records_from() {
    // The multitrack half of the dialog, with no device open: where a track
    // records from is part of the plan, decided before the interface is
    // plugged in.
    let mut app = App::demo(Shape::demo());
    let audio = app
        .session
        .document()
        .tracks
        .iter()
        .find(|t| t.kind == applause_model::track::TrackKind::Audio)
        .map(|t| t.id)
        .expect("the demo fixture has an audio track");
    app.session.set_track_input(audio, Some(vec![4, 5]));
    app.perform_own("audio.settings");

    let mut h = harness(app);
    h.run_steps(4);
    snapshot(&mut h, "audio-device-tracks");
}

#[test]
fn the_loop_is_a_bar_in_the_ruler_with_two_ends_to_grab() {
    // The bar along the bottom of the ruler is the thing you drag, as well as
    // the tint behind the tracks.
    let mut app = App::demo(Shape::demo());
    app.mixer = false;
    app.session
        .edit(applause_model::transport::TransportCommand::SetLoop {
            start: applause_time::MusicalTime::BEAT * 4,
            end: applause_time::MusicalTime::BEAT * 12,
        });

    let mut h = harness(app);
    h.run();
    snapshot(&mut h, "loop-region");
}

#[test]
fn the_snap_grid_is_visible_under_the_bars_and_beats() {
    // Zoomed in far enough that a 1/16 grid is drawn at full strength between
    // the beat lines.
    let mut app = App::demo(Shape::demo());
    app.mixer = false;
    app.view.px_per_beat = 160.0;
    app.driver.edit.snap.grid = applause_time::MusicalTime::note(16);

    let mut h = harness(app);
    h.run();
    snapshot(&mut h, "snap-grid");
}

#[test]
fn a_clip_scrolled_off_the_edge_keeps_its_notes_where_they_are() {
    // A clip scrolled half off screen must not squeeze its notes into the
    // sliver still visible. Scrolled into the middle of the first clip, where
    // a correct picture shows the notes continuing off the left edge at their
    // real spacing.
    let mut app = App::demo(Shape::demo());
    app.mixer = false;
    app.view.px_per_beat = 90.0;
    app.view.origin = applause_time::MusicalTime::BEAT * 2;

    let mut h = harness(app);
    h.run();
    snapshot(&mut h, "notes-scrolled");
}

#[test]
fn the_snap_grid_fades_out_as_it_gets_too_fine_to_aim_at() {
    // Zoomed to where a 1/16 grid is a few points wide, so it is drawn faded.
    let mut app = App::demo(Shape::demo());
    app.mixer = false;
    app.view.px_per_beat = 26.0;
    app.driver.edit.snap.grid = applause_time::MusicalTime::note(16);

    let mut h = harness(app);
    h.run();
    snapshot(&mut h, "snap-grid-faded");
}

#[test]
fn the_preferences_window_shows_both_stores() {
    // One window for two files, because the *difference* is the thing a user
    // needs to understand: what belongs to this machine and what travels with
    // the song. Each section says where its settings live.
    let mut app = App::demo(Shape::demo());
    app.mixer = false;
    // A file of the test's own, named the way the application names the real
    // one. Worked out from the environment, the path would put its author's
    // home directory in this picture.
    let dir = tempfile::tempdir().expect("a scratch folder");
    app.keep_settings_in(
        dir.path().join("settings.json"),
        "~/.config/applause/settings.json",
    );
    app.perform_own("audio.preferences");

    let mut h = harness(app);
    h.run_steps(4);
    snapshot(&mut h, "preferences");
}

#[test]
fn the_plugin_manager_listing_the_machine() {
    // The controls that narrow the list — search, format, kind, "show hidden"
    // — and the rows themselves, including a hidden one, drawn dimmed with its
    // button offering the way back.
    //
    // Over a catalogue this test owns, for the reason the picker's snapshot
    // gives.
    let mut app = App::demo(Shape::demo());
    app.mixer = false;
    without_harmony(&mut app);
    let mut catalogue = applause_session::Catalogue::builtins();
    let hidden =
        applause_model::plugin::PluginRef::Builtin(applause_model::plugin::BuiltinId::Compressor);
    catalogue.hide(|p| *p == hidden);

    let mut manager = applause_studio::manager::Manager::default();
    manager.open = true;
    manager.set_show_hidden(true);
    let mut h = Harness::builder()
        .with_size(egui::vec2(SIZE.0, SIZE.1))
        .wgpu_setup(WgpuSetup::Existing(gpu().setup.clone()))
        .build_ui(move |ui| {
            app.frame(ui);
            manager.show(ui, &catalogue, &applause_session::PluginScan::Idle);
        });
    app::setup(&h.ctx);
    h.run();
    snapshot(&mut h, "plugin-manager");
}

#[test]
fn an_audio_clip_wearing_its_mix() {
    // Two fades of different lengths drawn as the engine's equal-power curve
    // over the waveform, a gain slider set well off unity, and — on the clip
    // beside it — the resting state, with both handles in the corners.
    let mut app = App::demo(Shape::demo());
    app.mixer = false;
    app.view.px_per_beat = 46.0;
    app.view.row_h = 92.0;

    let track = app.session.document().tracks[1].id;
    let clips = &app.session.document().tracks[1].audio_clips;
    let (first, second) = (clips[0].id, clips[1].id);
    app.session.edit_all(vec![
        applause_model::clip::ClipCommand::SetAudioMix {
            track,
            clip: first,
            gain_db: -9.0,
            fade_in: applause_time::MusicalTime::BEAT,
            fade_out: applause_time::MusicalTime::BEAT * 2,
        }
        .into(),
        applause_model::clip::ClipCommand::SetAudioMix {
            track,
            clip: second,
            gain_db: 4.0,
            fade_in: applause_time::MusicalTime::ZERO,
            fade_out: applause_time::MusicalTime::ZERO,
        }
        .into(),
    ]);

    let mut h = harness(app);
    h.run();
    snapshot(&mut h, "clip-mix");
}

#[test]
fn the_knife_shows_where_it_would_cut() {
    // The cut line — bright over a clip it would cut, dim where it would not —
    // exists solely to be looked at.
    let mut app = App::demo(Shape::demo());
    app.mixer = false;
    app.view.px_per_beat = 46.0;
    app.view.row_h = 92.0;
    app.knife = true;

    let mut h = harness(app);
    h.run();
    // Inside the second audio clip, a beat and a half in.
    h.hover_at(egui::pos2(640.0, 220.0));
    h.step();
    snapshot(&mut h, "knife");
}

#[test]
fn a_gain_drag_says_what_it_is_setting_while_it_is_moving() {
    // The dB figure beside the slider exists *only* during a gesture, so no
    // test that asks the document what happened can see it.
    let mut app = App::demo(Shape::demo());
    app.mixer = false;
    app.view.px_per_beat = 46.0;
    app.view.row_h = 92.0;

    let mut h = harness(app);
    h.run();
    // On the first audio clip's gain slider, below the fade-handle strip.
    let (from, to) = (egui::pos2(261.0, 240.0), egui::pos2(261.0, 200.0));
    h.hover_at(from);
    h.step();
    h.drag_at(from);
    h.step();
    // Held, not dropped: the picture is of the gesture in flight. Twice,
    // because egui declares the drag started on the frame the pointer has
    // already moved, and the clip is drawn from the stored grab on the next.
    h.hover_at(to);
    h.step();
    h.hover_at(to);
    h.step();
    snapshot(&mut h, "clip-gain-drag");
}

#[test]
fn the_recent_projects_window_sorted_by_modification() {
    use applause_studio::recent::{Row, Sort};
    use applause_studio::settings::{secs, RecentProject};
    use std::time::{Duration, SystemTime};
    // Rows made here rather than read from the disk, so no path or time in
    // the picture belongs to the machine — and every time is "ago" within a
    // week, so the picture does not change with the date.
    let now = SystemTime::now();
    let ago = |mins: u64| now - Duration::from_secs(mins * 60);
    let rows: Vec<Row> = [
        (
            "Night Drive",
            "/home/you/Music/Projects",
            5,
            Some(2),
            Some(3 * 1440),
        ),
        (
            "Ballad in D",
            "/home/you/Music/Projects",
            90,
            Some(80),
            Some(4 * 1440),
        ),
        (
            "Live at the Ritz",
            "/home/you/Music/Gigs",
            1500,
            Some(600),
            Some(6 * 1440),
        ),
        ("Old Demo", "/media/usb/backup", 3000, None, Some(5 * 1440)),
    ]
    .into_iter()
    .map(|(name, folder, opened, modified, created)| Row {
        path: format!("{folder}/{name}.applause").into(),
        name: name.into(),
        folder: folder.into(),
        opened: ago(opened),
        modified: modified.map(ago),
        created: created.map(ago),
    })
    .collect();
    let list: Vec<RecentProject> = rows
        .iter()
        .map(|r| RecentProject {
            path: r.path.clone(),
            opened: secs(r.opened),
            created: r.created.map(secs),
            inputs: Default::default(),
            monitor: Default::default(),
        })
        .collect();

    let mut app = App::demo(Shape::demo());
    app.mixer = false;
    app.settings.recent_projects = list.clone();
    app.perform_own("project.recent");
    app.recent.preload(&list, rows);
    app.recent.sort_by(Sort::Modified);
    let mut h = harness(app);
    h.run_steps(4);
    snapshot(&mut h, "recent-projects");
}

/// The library in the browser, and the window on one of its loops.
fn the_library(id: &str, view: applause_studio::gallery::View) -> App {
    use applause_studio::loops::Ask;
    let mut app = App::demo(Shape::demo());
    app.mixer = false;
    app.perform_own("view.browse-loops");
    app.settings.browsers.loops.view = view;
    app.dispatch(vec![applause_studio::intent::Intent::Loop(Ask::Edit(
        id.into(),
    ))]);
    app
}

#[test]
fn the_library_in_tiles_and_a_band_arranged() {
    use applause_edit::loops::recipe::Form;
    use applause_edit::loops::{PartKind as P, Piece};
    let mut app = the_library("section/bossa", applause_studio::gallery::View::Tiles);
    let browsers = &mut app.settings.browsers.loops;
    browsers.shown = applause_studio::loops::Shown::Bands;
    let e = app.sidebar.loops.editing.as_mut().expect("it is one");
    e.recipe.form = Form::Song(vec![(P::Main, 8), (P::Fill, 1), (P::Bridge, 4)]);
    e.recipe.without = vec![Piece::Kick];
    e.recipe.knobs.all.set("density", -0.5);
    e.mix.muted = vec![applause_edit::loops::Chair::Chords];
    let mut h = harness(app);
    h.run_steps(8);
    snapshot(&mut h, "loops-tiles");
}

#[test]
fn the_library_listed_and_a_bass_line_in_the_light_theme() {
    let mut app = the_library("bass/two-beat", applause_studio::gallery::View::Rows);
    app.settings.theme = applause_studio::theme::Theme::Light;
    let browsers = &mut app.settings.browsers.loops;
    browsers.shown = applause_studio::loops::Shown::Bass;
    browsers.starred.insert("bass/walking".into());
    let e = app.sidebar.loops.editing.as_mut().expect("it is one");
    for (id, v) in [("euclid", 5.0), ("loosen", 0.6)] {
        e.recipe.knobs.all.set(id, v);
    }
    let mut h = harness(app);
    h.run_steps(8);
    snapshot(&mut h, "loops-light");
}

#[test]
fn the_whole_window_in_the_light_theme() {
    let mut app = App::demo(Shape::demo());
    app.settings.theme = applause_studio::theme::Theme::Light;
    let mut h = harness(app);
    h.run();
    snapshot(&mut h, "studio-light");
}

#[test]
fn the_whole_window_in_the_midnight_theme() {
    let mut app = App::demo(Shape::demo());
    app.settings.theme = applause_studio::theme::Theme::Midnight;
    let mut h = harness(app);
    h.run();
    snapshot(&mut h, "studio-midnight");
}

#[test]
fn the_whole_window_in_each_of_the_other_themes() {
    // One test for them all: each harness makes a GPU device.
    use applause_studio::theme::Theme;
    let mut seen = egui_kittest::SnapshotResults::new();
    for theme in Theme::ALL {
        if matches!(theme, Theme::Dark | Theme::Light | Theme::Midnight) {
            continue;
        }
        let mut app = editing_a_clip(applause_studio::app::Layout::Split);
        app.settings.theme = theme;
        let mut h = harness(app);
        h.run();
        let name = format!("studio-{}", theme.name().to_lowercase());
        seen.add(h.try_snapshot(name));
    }
}

#[test]
fn the_roll_in_the_light_theme() {
    let mut app = editing_a_clip(applause_studio::app::Layout::Piano);
    let clip = app.session.document().tracks[0].clips[0].id;
    let note = app.session.document().tracks[0].clips[0].notes[2].id;
    let mut sel = app.driver.edit.selection.clone();
    sel.add_note(clip, note);
    app.driver.edit.selection = sel;
    app.settings.theme = applause_studio::theme::Theme::Light;
    let mut h = harness(app);
    h.run();
    snapshot(&mut h, "piano-full-light");
}

#[test]
fn the_score_of_a_piece_with_a_bit_of_everything() {
    let mut app = App::recital();
    app.mixer = false;
    app.layout = applause_studio::app::Layout::Score;
    app.sheet.pages = true;
    let mut h = harness(app);
    h.run();
    snapshot(&mut h, "score");
}

/// Put words to the first track, from its first note on.
fn sing(app: &mut App, line: &str) {
    let track = &app.session.document().tracks[0];
    let mut sel = applause_edit::Selection::new();
    for c in &track.clips {
        for n in &c.notes {
            sel.add_note(c.id, n.id);
        }
    }
    let words: Vec<String> = line.split(' ').map(str::to_string).collect();
    let doc = app.session.document();
    let on = applause_edit::ops::notes::of(doc, &sel);
    let (cmds, _) = applause_edit::ops::marks::share(doc, &on, &words);
    app.session.edit_all(cmds);
}

const LINE: &str = "Dai- sy, Dai- sy, give me your an- swer, do! _ _ I'm half cra- zy, \
all for the love of you! _ mute harmonic bridge car-[K_AE1] riage";

#[test]
fn words_on_the_notes_of_the_roll() {
    let mut app = editing_a_clip(applause_studio::app::Layout::Piano);
    sing(&mut app, LINE);
    let mut h = harness(app);
    h.run();
    snapshot(&mut h, "piano-words");
}

#[test]
fn the_ways_of_playing_a_guitar_beside_its_notes() {
    use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
    let mut app = editing_a_clip(applause_studio::app::Layout::Piano);
    let track = app.session.document().tracks[0].id;
    let slot = PluginSlot::Instrument;
    app.session.edit(PluginCommand::Remove { track, slot });
    app.session.edit(PluginCommand::Insert {
        track,
        slot,
        id: applause_model::ids::ProcessorId(9_000),
        plugin: PluginRef::Builtin(BuiltinId::Strings),
    });
    sing(&mut app, "mute mute,bridge slide open harmonic");
    let clip = &app.session.document().tracks[0].clips[0];
    let mut sel = app.driver.edit.selection.clone();
    for n in &clip.notes[..2] {
        sel.add_note(clip.id, n.id);
    }
    app.driver.edit.selection = sel;
    let mut h = harness(app);
    h.run();
    h.get_by_label("Ways of playing").click();
    h.run();
    snapshot(&mut h, "piano-ways");
}

#[test]
fn words_under_the_staves_of_the_score() {
    let mut app = App::recital();
    sing(&mut app, LINE);
    app.mixer = false;
    app.layout = applause_studio::app::Layout::Score;
    app.sheet.pages = true;
    let mut h = harness(app);
    h.run();
    snapshot(&mut h, "score-words");
}

/// How loud it is, accents and slurs, over and under one staff and two.
#[test]
fn dynamics_on_the_staves_of_the_score() {
    use applause_edit::ops::{loud, notes};
    use applause_edit::score::loudness;
    let mut app = App::recital();
    app.mixer = false;
    app.layout = applause_studio::app::Layout::Score;
    app.sheet.pages = true;
    for t in [0, 2] {
        let doc = app.session.document();
        let track = &doc.tracks[t];
        let mut all: Vec<_> = (track.clips.iter())
            .flat_map(|c| c.notes.iter().map(move |n| ((c.start + n.start).0, c.id, n.id)))
            .collect();
        all.sort();
        let some = |doc: &applause_model::document::Document, from: usize, to: usize| {
            let mut sel = applause_edit::Selection::new();
            for (_, clip, note) in all.iter().take(to).skip(from) {
                sel.add_note(*clip, *note);
            }
            notes::of(doc, &sel)
        };
        let mut cmds = loud::level(&some(doc, 0, all.len()), loudness::Level::P);
        cmds.extend(loud::level(&some(doc, 12, 24), loudness::Level::F));
        app.session.edit_all(cmds);
        let doc = app.session.document();
        let mut cmds = loud::swell(&some(doc, 4, 12), true);
        cmds.extend(loud::accent(doc, &some(doc, 12, 14)));
        app.session.edit_all(cmds);
    }
    // And the piano all at one, which stands between its two staves.
    let doc = app.session.document();
    let mut sel = applause_edit::Selection::new();
    for c in &doc.tracks[1].clips {
        c.notes.iter().for_each(|n| sel.add_note(c.id, n.id));
    }
    let cmds = loud::level(&notes::of(doc, &sel), loudness::Level::Mp);
    app.session.edit_all(cmds);
    let mut h = harness(app);
    h.run();
    snapshot(&mut h, "score-dynamics");
}

/// The same with strings and frets: under words with a capo on, and for a bass.
#[test]
fn tablature_under_the_staves_of_the_score() {
    use applause_edit::score::Tab;
    use applause_model::prefs::{PrefsCommand, Staff};
    let mut app = App::recital();
    sing(&mut app, LINE);
    let tracks: Vec<_> = app.session.document().tracks.iter().map(|t| t.id).collect();
    let guitar = Tab::of(&[40, 45, 50, 55, 59, 64], 2);
    for (track, tab) in tracks.iter().step_by(2).zip([guitar, Tab::default()]) {
        let staff = Staff { tab: Some(tab), ..Staff::default() };
        app.session.prefer(PrefsCommand::SetStaff { track: *track, staff });
    }
    app.mixer = false;
    app.layout = applause_studio::app::Layout::Score;
    app.sheet.pages = true;
    let mut h = harness(app);
    h.run();
    snapshot(&mut h, "score-tab");
}

/// Two projects side by side: the demo in front on the left, and a second one
/// with its piano roll open on the right.
#[test]
fn two_projects_side_by_side() {
    let mut app = App::demo(Shape::demo());
    let first = app.front();
    let mut session = app.session.beside();
    applause_studio::fixture::populate(&mut session, Shape::demo());
    let second = app.add_tab(session);
    app.switch_to(second);
    let (track, clip) = {
        let t = &app.session.document().tracks[0];
        (t.id, t.clips[0].id)
    };
    app.driver.edit.selection.select_clip(track, clip);
    app.layout = applause_studio::app::Layout::Split;
    app.switch_to(first);
    app.open_beside(second);
    let mut h = harness(app);
    h.run();
    snapshot(&mut h, "split-projects");
}

#[test]
fn the_editor_of_an_instrument_with_more_sections_than_fit() {
    // Nineteen sections in ten columns: the buttons along the top are how the
    // ones off to the right are reached.
    let mut app = App::new();
    let machine = applause_model::plugin::BuiltinId::DrumMachine;
    app.settings.faces.show_sliders(machine, true);
    app.dispatch(vec![applause_studio::Intent::act("track.add-drums")]);
    let drums = app.session.document().tracks[0].instrument.as_ref();
    let processor = drums.unwrap().id;
    app.editors.push(processor);
    let mut h = harness(app);
    h.run();
    snapshot(&mut h, "drum-machine");
}

#[test]
fn the_browsers_as_a_list_with_one_playing_and_as_tiles() {
    use applause_session::{Phrase, PhraseNote, Preview, Sound, Stage};
    use applause_studio::settings::Folder;
    use applause_studio::sidebar::Tab;
    use applause_time::MusicalTime;
    use egui_kittest::kittest::Queryable;
    use std::time::Duration;

    let dir = tempfile::tempdir().unwrap();
    let at = |p: &str| dir.path().join(p);
    std::fs::create_dir_all(at("Samples/Kits")).unwrap();
    std::fs::create_dir_all(at("Snippets")).unwrap();
    let mut app = App::demo(Shape::demo());
    let beat = MusicalTime::BEAT;
    for (name, from, to) in [("Loop", 0, 4), ("Hit", 4, 5), ("Whole verse", 0, 16)] {
        let path = at(&format!("Samples/{name}.wav"));
        app.session.export(&path, beat * from, beat * to).unwrap();
    }
    app.session.export_midi(&at("Snippets/Keys.mid")).unwrap();
    let hit = |pitch, i: i64| PhraseNote {
        pitch,
        velocity: if i % 8 == 0 { 1.0 } else { 0.6 },
        start: beat * i / 4,
        len: beat / 8,
        channel: 0,
    };
    let hats = (0..32).step_by(2).map(|i| hit(42, i));
    let rest = [0, 6, 10, 16, 22, 26].map(|i| hit(36, i));
    let notes = hats.chain(rest).chain([4, 12, 20, 28].map(|i| hit(38, i)));
    let drums = Phrase::new(notes.collect()).to_file("Drums", 120.0);
    std::fs::write(at("Snippets/Break.mid"), drums).unwrap();
    let folders = &mut app.settings.folders;
    folders.set(Folder::Imports, Some(at("Samples")));
    folders.set(Folder::Snippets, Some(at("Snippets")));
    app.mixer = false;
    app.freeze_meters = true;
    app.sidebar.open = true;
    app.sidebar.turn_to(Tab::Samples);
    let cfg = *app.session.config();
    let (mut player, _) = app.session.open_device_by_hand(cfg);

    // One playing, two fifths of the way through, with the pointer on it.
    let sound = Sound::Audio(at("Samples/Loop.wav"));
    app.session.preview(Preview::of(sound));
    without_harmony(&mut app);
    let mut h = Harness::builder()
        .with_size(egui::vec2(SIZE.0, SIZE.1))
        .wgpu_setup(WgpuSetup::Existing(gpu().setup.clone()))
        .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
    app::setup(&h.ctx);
    let mut out = vec![0.0f32; 512];
    loop {
        player.play(&mut out, 2, cfg.sample_rate);
        let now = h.state().session.previewing().expect("playing");
        if now.stage == Stage::Playing && now.position >= 0.4 {
            break;
        }
        // Time for it to be read, and then no more than a block at a time.
        if now.stage == Stage::Loading {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    let listed = |h: &mut Harness<'static, App>, name: &str| {
        for _ in 0..2000 {
            h.step();
            if h.query_by_label(name).is_some() && !h.state().sidebar.is_busy() {
                return;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("never listed");
    };
    listed(&mut h, "Browse Loop.wav");
    let row = h.get_by_label("Browse Loop.wav").rect();
    h.hover_at(row.center());
    h.run_steps(2);
    // It is listened to now that the pointer is on it.
    listed(&mut h, "Browse Loop.wav");
    h.run_steps(2);
    snapshot(&mut h, "browser-list");

    let loop_ = applause_session::thumbs::Which::of(&at("Samples/Loop.wav"));
    h.state_mut().settings.browsers.samples.sort = applause_studio::shelves::Sort::Key;
    h.state_mut().sidebar.shelves.show_like(loop_, "Loop".into());
    h.run_steps(2);
    listed(&mut h, "Browse Hit.wav");
    h.run_steps(2);
    snapshot(&mut h, "browser-alike");
    h.state_mut().settings.browsers.samples.sort = Default::default();

    h.state_mut().session.stop_preview();
    h.state_mut().session.close_device();
    h.state_mut().sidebar.turn_to(Tab::Midi);
    h.state_mut().perform_own("view.browser-view");
    h.hover_at(egui::pos2(800.0, 600.0));
    listed(&mut h, "Browse Break.mid");
    h.run_steps(2);
    snapshot(&mut h, "browser-tiles");
}

#[test]
fn the_browser_says_what_each_sound_is_and_has_the_starred_folders_at_hand() {
    use applause_studio::gallery::View;
    use applause_studio::settings::Folder;
    use applause_studio::sidebar::Tab;
    use egui_kittest::kittest::Queryable;

    let dir = tempfile::tempdir().unwrap();
    let at = |p: &str| dir.path().join(p);
    let sounds = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let sounds = sounds.join("../audio-file/tests/sounds");
    let put = |from: &str, to: &str| {
        let to = at(to);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::copy(sounds.join(from), to).unwrap();
    };
    for (from, to) in [
        ("ms.wav", "Samples/Bell.wav"),
        ("loop.mp3", "Samples/Bongo.mp3"),
        (
            "loop.flac",
            "Samples/A very long name for so short a sound.flac",
        ),
        ("loop.ogg", "Samples/Clave.ogg"),
        ("loop.opus", "Samples/Cough.opus"),
        ("loop.m4a", "Samples/Cowbell.m4a"),
        ("alac.caf", "Samples/Door.caf"),
        ("ms.wav", "Samples/Kits/Kick.wav"),
        ("ms.wav", "Samples/Field Recordings/Rain.wav"),
    ] {
        put(from, to);
    }
    let starred = |all: &[&str]| all.iter().map(|p| at(p)).collect::<Vec<_>>();
    let few = starred(&["Samples/Kits", "Disk/Drum Breaks"]);
    let many = [
        "Samples/Kits",
        "Packs/One/Kicks",
        "Packs/Two/Kicks",
        "Packs/Tape Loops",
        "Packs/909",
        "Packs/Voices of the Old Town Choir",
        "Packs/Snares",
        "Packs/Hats",
        "Packs/Strings",
        "Disk/Drum Breaks",
    ];
    for p in many.iter().filter(|p| p.starts_with("Packs")) {
        put("ms.wav", &format!("{p}/a.wav"));
    }
    let many = starred(&many);
    let within = many[2].clone();
    type Change<'a> = &'a dyn Fn(&mut App);
    let pictures: [(&str, Option<&str>, Change<'_>); 3] = [
        ("browser-starred", Some("Browse Bongo.mp3"), &|app| {
            app.settings.browsers.starred = few.clone();
        }),
        ("browser-starred-light", None, &|app| {
            app.settings.browsers.starred = many.clone();
            app.settings.browsers.samples.dir = Some(within.clone());
            app.settings.theme = applause_studio::theme::Theme::Light;
        }),
        ("browser-starred-narrow", None, &|app| {
            app.settings.browsers.starred = many.clone();
            app.settings.browsers.samples.view = View::Tiles;
            app.settings.window.browser_width = Some(170.0);
        }),
    ];
    for (name, pointed, change) in pictures {
        let mut app = App::demo(Shape::demo());
        app.settings
            .folders
            .set(Folder::Imports, Some(at("Samples")));
        app.mixer = false;
        app.freeze_meters = true;
        app.sidebar.open = true;
        app.sidebar.turn_to(Tab::Samples);
        change(&mut app);
        without_harmony(&mut app);
        let mut h = Harness::builder()
            .with_size(egui::vec2(SIZE.0, SIZE.1))
            .wgpu_setup(WgpuSetup::Existing(gpu().setup.clone()))
            .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
        app::setup(&h.ctx);
        let mut calm = 0;
        for _ in 0..4000 {
            h.step();
            let busy = h.state().sidebar.is_busy() || h.state().sidebar.shelves.stars.is_busy();
            calm = if busy { 0 } else { calm + 1 };
            if calm > 5 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(calm > 5, "never listed");
        if let Some(label) = pointed {
            let row = h.get_by_label(label).rect();
            h.hover_at(row.center());
            h.run_steps(2);
        }
        snapshot(&mut h, name);
    }
}

#[test]
fn the_roll_with_its_notes_on_several_midi_channels() {
    let mut app = editing_a_clip(applause_studio::app::Layout::Piano);
    let track = &app.session.document().tracks[0];
    let (track, clip) = (track.id, &track.clips[0]);
    let put: Vec<_> = (clip.notes.iter().zip([0, 0, 1, 1, 9, 9, 2, 15]))
        .map(|(n, channel)| {
            applause_model::Command::from(applause_model::note::NoteCommand::SetChannel {
                track,
                clip: clip.id,
                note: n.id,
                channel,
            })
        })
        .collect();
    app.settings.roll_tools.colour = applause_studio::settings::NoteColour::Channel;
    app.dispatch(vec![applause_studio::intent::Intent::Command(put)]);
    let mut h = harness(app);
    h.run();
    h.get_by_label("MIDI channel").click();
    h.run();
    snapshot(&mut h, "piano-channels");
}

/// A channel's notes hidden, and under the rest what programs, release velocity
/// and one key's pressure look like.
#[test]
fn the_roll_with_a_channel_hidden_and_lanes_for_other_messages() {
    use applause_model::automation::{AutomationCommand, Message};
    use applause_model::curve::Interp;
    use applause_model::note::{Expr, ExprPoint, NoteCommand};
    use applause_model::Command;
    use applause_studio::piano::{lanes::Another, LaneShows};
    use applause_time::MusicalTime;
    let mut app = editing_a_clip(applause_studio::app::Layout::Piano);
    let (track, clip) = {
        let t = &app.session.document().tracks[0];
        (t.id, t.clips[0].clone())
    };
    let mut put: Vec<Command> = Vec::new();
    for (k, n) in clip.notes.iter().enumerate() {
        let note = n.id;
        let clip = clip.id;
        let channel = if k % 3 == 1 { 9 } else { 0 };
        put.push(NoteCommand::SetChannel { track, clip, note, channel }.into());
        let release = (k % 5) as f32 / 5.0;
        put.push(NoteCommand::SetRelease { track, clip, note, release }.into());
        let points = [(0.0, 0.1), (0.5, 0.9), (1.0, 0.4)];
        let points = points.map(|(u, v)| ExprPoint::new(MusicalTime((n.len.0 as f64 * u) as i64), v));
        let which = Expr::Pressure;
        put.push(NoteCommand::SetExpression { track, clip, note, which, points: points.into() }.into());
    }
    let target = Message::Program.on(Some(0));
    let lane = app.session.ids().lane();
    put.push(AutomationCommand::AddLane { track, lane, target, default: 0.0, scale: None }.into());
    for (beat, value) in [(0, 24.0), (4, 48.0), (9, 80.0)] {
        let at = clip.start + MusicalTime::BEAT * beat;
        let (interp, tension) = (Interp::Hold, 0.0);
        put.push(AutomationCommand::SetPoint { track, lane, at, value, interp, tension }.into());
    }
    app.dispatch(vec![applause_studio::intent::Intent::Command(put)]);
    app.roll_lane.shows = LaneShows::Release;
    let shows = LaneShows::Automation(target);
    app.roll_lane.more = vec![Another { h: 70.0, shows }];
    app.settings.roll_tools.tool = applause_studio::settings::Tool::Modulation;
    app.settings.roll_tools.pressure = true;
    app.rolls.entry(track).or_default().hidden = 1 << 9;
    let mut h = harness(app);
    h.run();
    snapshot(&mut h, "piano-messages");
}

#[test]
fn a_folded_group_shows_where_its_tracks_play() {
    use applause_model::prefs::PrefsCommand;
    use applause_model::routing::Route;
    let mut app = App::demo(Shape::demo());
    let bus = (app.session.document().tracks.iter())
        .find_map(|t| match t.route {
            Route::Track(to) => Some(to),
            Route::Master => None,
        })
        .unwrap();
    app.session.prefer(PrefsCommand::SetFolded { track: bus, on: true });
    let mut h = harness(app);
    h.run();
    snapshot(&mut h, "folded-group");
}
