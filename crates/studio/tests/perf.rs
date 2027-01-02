//! **Frame-cost tests** for every canvas, run against the big fixture. A test
//! rather than a benchmark, so it keeps being true.
//!
//! # What is actually measured
//!
//! A real [`egui::Context`], driven frame by frame: layout, hit testing, shape
//! building **and tessellation**. No window and no GPU — the GPU is not the
//! risk. A few thousand rectangles is nothing to upload; the risk is a painter
//! that walks the document every frame, which is CPU work that grows with the
//! project.
//!
//! # Two kinds of assertion, and the first is the real one
//!
//! * **Scale-independence.** The same visible window, over documents that
//!   differ 10× in clip count or in track count, must emit the same shapes and
//!   cost about the same. This is a statement about the *algorithm*, so it
//!   holds in a debug build on a busy machine. It is what fails the day
//!   somebody writes `for track in &doc.tracks` without a cull.
//! * **A frame budget.** A wall clock on whatever machine ran it, so it is
//!   asserted loosely and *printed* precisely:
//!   `cargo test -p applause-studio --release -- --nocapture`.

use applause_studio_shared as _;

use std::collections::BTreeSet;
use std::time::Duration;

/// The time this thread was given, which a busy machine does not stretch.
#[path = "../../dsp/tests/measure/clock.rs"]
mod clock;

use egui::{pos2, vec2, Rect};

use applause_edit::focus::Focus;
use applause_edit::{Selection, Snap};
use applause_model::document::Document;
use applause_model::ids::{IdAlloc, TrackId};
use applause_model::transport::Transient;
use applause_session::Waveforms;
use applause_studio::fixture::{self, Shape};
use applause_studio::inspector::Inspector;
use applause_studio::pitch::Pitch;
use applause_studio::{theme, Arrange, View};

/// A 1600×900 window, which is a plausible laptop and gives the canvas about
/// 1430 points of timeline after the header column.
const SCREEN: (f32, f32) = (1600.0, 900.0);

/// Frames per timed measurement: enough that the first-frame font-atlas build
/// and galley-cache misses are a small share, few enough to stay quick.
const FRAMES: usize = 120;

/// One frame's input: a window of `size`, and nothing else.
fn input(size: (f32, f32)) -> egui::RawInput {
    egui::RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(size.0, size.1))),
        ..Default::default()
    }
}

/// A fresh context with the app's theme.
fn context() -> egui::Context {
    let ctx = egui::Context::default();
    theme::install(&ctx);
    ctx
}

/// One frame of the arrangement over `doc`, with the `open` tracks showing
/// their lanes and `waves` the audio the session holds.
fn arrange(
    ctx: &egui::Context,
    doc: &Document,
    view: &mut View,
    open: &BTreeSet<TrackId>,
    waves: Waveforms<'_>,
) -> egui::FullOutput {
    arrange_over(ctx, doc, view, open, waves, Some((0, 0)))
}

/// The same, with the strip of the whole song drawn for this version of it,
/// or left out.
fn arrange_over(
    ctx: &egui::Context,
    doc: &Document,
    view: &mut View,
    open: &BTreeSet<TrackId>,
    waves: Waveforms<'_>,
    overview: Option<(u64, u64)>,
) -> egui::FullOutput {
    let (sel, transient) = (Selection::new(), Transient::default());
    let mut ids = IdAlloc::new();
    ctx.run_ui(input(SCREEN), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            Arrange {
                saved_tracks: None,
                recent: &[],
                doc,
                sel: &sel,
                transient: &transient,
                going: None,
                silenced: Vec::new(),
                snap: Snap::default(),
                notes: Snap::default(),
                tools: &mut Default::default(),
                view: &mut *view,
                ids: &mut ids,
                note_rows: &mut Default::default(),
                written: Vec::new(),
                kits: &Default::default(),
                fit: Default::default(),
                focus: Focus::Arrange,
                knife: false,
                range: false,
                keep_pitch: true,
                open,
                lanes: &mut Default::default(),
                takes_open: &BTreeSet::new(),
                shown: &applause_edit::ops::groups::Shown::of(&doc, &BTreeSet::new()),
                tempo_lane: true,
                sections_lane: true,
                heard: &Default::default(),
                chord_lane: true,
                recording: &[],
                growing: &[],
                waves,
                rate: 48_000,
                renaming: &mut Default::default(),
                param_names: &Default::default(),
                inputs: None,
                slots: applause_studio::rack::Slots {
                    marks: &Default::default(),
                    open: &[],
                    presets: None,
                },
                can_paste: false,
                overview,
                links: Default::default(),
                moments: Default::default(),
                levels: Default::default(),
                headers: applause_studio::header::Headers {
                    meters: &mut Default::default(),
                    width: &mut 168.0,
                },
            }
            .show(ui);
        });
    })
}

/// One timed run: `FRAMES` frames of the arrangement over `doc` — panning and
/// zooming throughout if `motion` — returning the median frame cost.
///
/// The median rather than the mean, so one hitch while the font atlas is built
/// does not dominate.
fn frames(doc: &Document, motion: bool) -> Duration {
    frames_with(doc, motion, Waveforms::default())
}

/// Two documents drawn turn and turn about, a frame of the one and then a
/// frame of the other, and the least frame of each: whatever else the machine
/// is doing it is doing to both, and the least is the one it disturbed least.
/// For saying that one costs no more than the other.
fn beside(a: &Document, b: &Document) -> (Duration, Duration) {
    let open = BTreeSet::new();
    let mut each = [a, b].map(|doc| (doc, context(), View::default(), Duration::MAX));
    for _ in 0..FRAMES {
        for (doc, ctx, view, least) in &mut each {
            let start = clock::now();
            let out = arrange(ctx, doc, view, &open, Waveforms::default());
            let prims = ctx.tessellate(out.shapes, out.pixels_per_point);
            *least = (*least).min(start.elapsed());
            assert!(!prims.is_empty(), "the canvas drew nothing at all");
        }
    }
    (each[0].3, each[1].3)
}

/// The same run, over a document whose audio the session holds — the
/// expensive case, since a waveform is a line per pixel column.
fn frames_with(doc: &Document, motion: bool, waves: Waveforms<'_>) -> Duration {
    let ctx = context();
    let open = BTreeSet::new();
    let mut view = View::default();
    let mut costs = Vec::with_capacity(FRAMES);

    for i in 0..FRAMES {
        if motion {
            // Pan a little every frame and sweep the zoom over the whole usable
            // range, so the number covers the zoomed-out case where every clip
            // in the project is on screen at once.
            view.pan(37.0);
            let t = (i as f32 / FRAMES as f32) * std::f32::consts::TAU;
            view.px_per_beat = 4.0 + (1.0 + t.sin()) * 30.0;
        }

        let start = clock::now();
        let out = arrange(&ctx, doc, &mut view, &open, waves);
        // Tessellation is part of a frame's cost and is where a shape count
        // shows up, so it is inside the timer.
        let prims = ctx.tessellate(out.shapes, out.pixels_per_point);
        costs.push(start.elapsed());
        // Used past the timer, so the optimiser cannot drop it.
        assert!(!prims.is_empty(), "the canvas drew nothing at all");
    }

    costs.sort();
    costs[costs.len() / 2]
}

/// The shapes one steady-state frame emits at `view`, and how many of them are
/// text.
///
/// The counterweight to every timing: a painter that draws *nothing* is very
/// fast. Text is counted separately because laying out a galley is the most
/// expensive thing the canvas does per clip.
fn counts(doc: &Document, view: &View) -> (usize, usize) {
    counts_with(doc, view, &BTreeSet::new())
}

/// The same, with some tracks showing their automation lanes.
fn counts_with(doc: &Document, view: &View, open: &BTreeSet<TrackId>) -> (usize, usize) {
    let mut view = view.clone();
    let ctx = context();
    // Twice: the first pass of a fresh context has no layout memory yet.
    let mut n = (0, 0);
    for _ in 0..2 {
        let out = arrange(&ctx, doc, &mut view, open, Waveforms::default());
        let text = out.shapes.iter().map(|s| text_in(&s.shape)).sum();
        n = (out.shapes.len(), text);
    }
    n
}

/// Text shapes in a shape, counting into nested `Shape::Vec`s.
fn text_in(shape: &egui::Shape) -> usize {
    match shape {
        egui::Shape::Text(_) => 1,
        egui::Shape::Vec(v) => v.iter().map(text_in).sum(),
        _ => 0,
    }
}

/// Just the shape count, for the tests that only care about the total.
fn shapes(doc: &Document, view: &View) -> usize {
    counts(doc, view).0
}

/// How many **vertices** one steady-state frame tessellates to.
///
/// The only number that can see a cull *inside* a single shape: an automation
/// lane draws its whole curve as one `Shape::line`, so a painter that fed it
/// every breakpoint instead of the ones on screen would emit as many *shapes*
/// and many times the geometry.
fn vertices(doc: &Document, view: &View, open: &BTreeSet<TrackId>, waves: Waveforms<'_>) -> usize {
    let mut view = view.clone();
    let ctx = context();
    let mut n = 0;
    for _ in 0..2 {
        let out = arrange(&ctx, doc, &mut view, open, waves);
        n = ctx
            .tessellate(out.shapes, out.pixels_per_point)
            .iter()
            .map(|p| match &p.primitive {
                egui::epaint::Primitive::Mesh(m) => m.vertices.len(),
                egui::epaint::Primitive::Callback(_) => 0,
            })
            .sum();
    }
    n
}

#[test]
fn a_cull_that_draws_nothing_is_not_a_cull() {
    // Every timing in this file would improve if `View::spans` started
    // returning `false`, so the timings alone cannot tell a fast painter from
    // a broken one. This can: the same 50 tracks, with and without their
    // clips, and the difference has to be roughly one shape per visible clip.
    let (with, _) = fixture::build(Shape::big());
    let (without, _) = fixture::build(Shape {
        tracks: 50,
        clips_per_track: 0,
        notes_per_clip: 0,
    });

    let full = shapes(&with, &View::default());
    let bare = shapes(&without, &View::default());
    println!("shapes: {full} with clips, {bare} without");
    assert!(
        full > bare + 20,
        "{full} shapes with clips against {bare} without — nothing was drawn"
    );

    // And zooming out to the whole song draws more of them, which is the
    // other half: the cull must let content *in* as well as keep it out.
    let mut wide = View::default();
    wide.fit(applause_time::MusicalTime(1920 * 4 * 30), 1432.0);
    let all = shapes(&with, &wide);
    println!("shapes: {full} at the default zoom, {all} fitted to the song");
    assert!(
        all > full,
        "fitting the song showed {all} shapes, fewer than the {full} at 32 px/beat"
    );
}

#[test]
fn note_bodies_stop_being_drawn_once_they_stop_being_visible() {
    // The other budget in `arrange`, and the one with the biggest multiplier:
    // 510 clips × 24 notes is twelve thousand rectangles, and zoomed out every
    // one of them is a fraction of a point wide. Down to there they are drawn,
    // since they are how a clip is known. Both directions are asserted,
    // because "never draw notes" would also pass the first half.
    let with = Shape {
        tracks: 12,
        clips_per_track: 6,
        notes_per_clip: 24,
    };
    let without = Shape {
        notes_per_clip: 0,
        ..with
    };
    let (a, _) = fixture::build(with);
    let (b, _) = fixture::build(without);

    // One point to the beat puts a bar-long clip at 4 points wide — narrower
    // than `MIN_NOTES_W`, which is the threshold being asserted about, so the
    // number is chosen against the constant rather than by eye.
    let wide = View {
        px_per_beat: 1.0,
        ..View::default()
    };
    assert_eq!(
        shapes(&a, &wide),
        shapes(&b, &wide),
        "zoomed out, a clip's notes are sub-pixel and must not be drawn at all"
    );

    // Notes that fall on one pixel of a key are drawn once: four times the notes
    // in clips as small as these are not four times the shapes.
    let small = View {
        px_per_beat: 3.0,
        ..View::default()
    };
    let [some, many] = [240, 960].map(|n| fixture::build(Shape { notes_per_clip: n, ..with }).0);
    let (few, all) = (shapes(&some, &small) - shapes(&b, &small), shapes(&many, &small) - shapes(&b, &small));
    println!("shapes of notes in small clips: {few} of 240 each, {all} of 960 each");
    assert!(all < few * 3, "{few} shapes of 240 notes a clip and {all} of 960");

    let close = View {
        px_per_beat: 200.0,
        ..View::default()
    };
    assert!(
        shapes(&a, &close) > shapes(&b, &close),
        "zoomed in, they are the content of the clip and must be"
    );
}

#[test]
fn a_clip_too_narrow_to_read_is_not_given_a_name_to_lay_out() {
    // Laying out a galley and then clipping it away is the most expensive
    // thing this canvas could do per clip, and zoomed out it is *every* clip.
    // So: the same 240 clips, seen from far away and from close up. Far away
    // shows nearly all of them and near shows a handful, and if labels were
    // drawn regardless the far view would carry many times the text.
    let shape = Shape {
        tracks: 12,
        clips_per_track: 30,
        notes_per_clip: 0,
    };
    let (mut doc, _) = fixture::build(shape);
    for track in doc.tracks.iter_mut() {
        for clip in track.clips.iter_mut() {
            clip.name = Some("Verse".into());
        }
    }
    let (bare, _) = fixture::build(Shape {
        clips_per_track: 0,
        ..shape
    });

    // The exact form: at a zoom where no clip is wide enough to label, the
    // project's text is the chrome's text and nothing else. Same tracks and
    // same ruler in both, so the two counts have to agree to the shape.
    let wide = View {
        px_per_beat: 6.0,
        ..View::default()
    };
    let (_, far) = counts(&doc, &wide);
    let (_, chrome) = counts(&bare, &wide);
    println!("labels: {far} text shapes over 240 clips, {chrome} over none");
    assert_eq!(
        far, chrome,
        "zoomed out, 240 clip labels were laid out at a size nobody can read"
    );

    // And the other direction, so "never label anything" does not pass.
    let close = View {
        px_per_beat: 40.0,
        ..View::default()
    };
    let (near, chrome) = (counts(&doc, &close).1, counts(&bare, &close).1);
    assert!(
        near > chrome,
        "zoomed in, a clip wide enough to read must carry its name"
    );
}

#[test]
fn the_painter_draws_what_is_on_screen_and_not_what_is_in_the_project() {
    // Same 50 tracks and the same visible window in both; the second has ten
    // times the clips, all of them off to the right. A painter that culls
    // emits *the same shapes*. One that does not emits three thousand more.
    //
    // Asserted on the shape count rather than on a stopwatch: an off-screen
    // clip clamps to a one-point sliver whose label is skipped, so a missing
    // cull costs almost nothing per clip and barely shows in the timing.
    let (small, _) = fixture::build(Shape {
        tracks: 50,
        clips_per_track: 10,
        notes_per_clip: 24,
    });
    let (long, _) = fixture::build(Shape {
        tracks: 50,
        clips_per_track: 100,
        notes_per_clip: 24,
    });

    let a = shapes(&small, &View::default());
    let b = shapes(&long, &View::default());
    println!("horizontal cull: 340 clips -> {a} shapes, 3400 clips -> {b} shapes");
    assert_eq!(
        b, a,
        "the same screenful of a longer project drew a different number of shapes"
    );

    let (ta, tb) = beside(&small, &long);
    println!("horizontal cull: {ta:?} vs {tb:?}");
    // (They are the same to a hundredth, drawn turn and turn about.)
    assert!(
        tb < ta * 3 / 2,
        "and it must not cost more either: {tb:?} against {ta:?}"
    );
}

#[test]
fn a_project_with_ten_times_the_tracks_draws_the_same_screenful() {
    // The vertical cull, on its own: same clips per track, ten times the rows,
    // and only about a dozen rows fit on screen either way.
    let (few, _) = fixture::build(Shape {
        tracks: 50,
        clips_per_track: 4,
        notes_per_clip: 24,
    });
    let (many, _) = fixture::build(Shape {
        tracks: 500,
        clips_per_track: 4,
        notes_per_clip: 24,
    });

    let a = shapes(&few, &View::default());
    let b = shapes(&many, &View::default());
    println!("vertical cull: 50 tracks -> {a} shapes, 500 tracks -> {b} shapes");
    assert_eq!(
        b, a,
        "ten times the tracks drew a different number of shapes"
    );

    let (ta, tb) = beside(&few, &many);
    println!("vertical cull: {ta:?} vs {tb:?}");
    // (They are the same to a hundredth, drawn turn and turn about.)
    assert!(
        tb < ta * 3 / 2,
        "and it must not cost more either: {tb:?} against {ta:?}"
    );
}

#[test]
fn the_big_fixture_pans_and_zooms_inside_a_frame() {
    // 50 tracks and 510 clips must pan and zoom at 60 fps. `motion` sweeps the
    // zoom across its whole range, so the median covers the zoomed-all-the-way
    // out frame too. Through a *session*, so the waveforms are drawn: the
    // budget covers what the app actually paints.
    let app = applause_studio::App::demo(Shape::big());
    let doc = app.session.document();
    let median = frames_with(doc, true, app.session.waveforms());

    let clips: usize = doc
        .tracks
        .iter()
        .map(|t| t.clips.len() + t.audio_clips.len())
        .sum();
    println!(
        "big fixture: {} tracks / {clips} clips, median frame {:.2} ms ({} build)",
        doc.tracks.len(),
        median.as_secs_f64() * 1000.0,
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        },
    );

    // A debug build tessellates roughly an order of magnitude slower than a
    // release one, and the release number is the one the claim is about. The
    // debug ceiling only catches a catastrophe when run the ordinary way.
    let budget = if cfg!(debug_assertions) {
        Duration::from_millis(100)
    } else {
        Duration::from_micros(16_666)
    };
    assert!(
        median < budget,
        "median frame {median:?} exceeds the {budget:?} budget"
    );
}

#[test]
fn the_whole_song_in_a_strip_is_drawn_once_and_not_once_a_frame() {
    // Two hundred tracks and four thousand clips, of which the strip draws
    // every one. Three windows turn and turn about: without the strip, with
    // it, and with a song that is edited every frame.
    let (doc, _) = fixture::build(Shape {
        tracks: 200,
        clips_per_track: 30,
        notes_per_clip: 2,
    });
    let open = BTreeSet::new();
    let mut each = [0, 1, 2].map(|_| (context(), View::default(), Duration::MAX));
    for i in 0..FRAMES as u64 {
        for (which, (ctx, view, least)) in each.iter_mut().enumerate() {
            let overview = [None, Some((0, 0)), Some((i, 0))][which];
            let start = clock::now();
            let waves = Waveforms::default();
            let out = arrange_over(ctx, &doc, view, &open, waves, overview);
            let prims = ctx.tessellate(out.shapes, out.pixels_per_point);
            *least = (*least).min(start.elapsed());
            assert!(!prims.is_empty(), "the canvas drew nothing at all");
        }
    }
    let [without, kept, edited] = each.map(|(_, _, least)| least);
    println!("song overview: {without:?} without, {kept:?} kept, {edited:?} edited every frame");
    let allowed = if cfg!(debug_assertions) { 20 } else { 2 };
    assert!(
        kept < without + Duration::from_millis(allowed),
        "the strip takes {kept:?} against {without:?} without it"
    );
    assert!(
        edited < without + Duration::from_millis(allowed * 5),
        "a strip drawn again takes {edited:?} against {without:?} without it"
    );
}

// -- the piano roll --------------------------------------------------------

/// A one-track project whose single clip holds `notes`, laid out by a caller.
///
/// Built by hand rather than through `fixture`, because these tests need to say
/// exactly which notes exist and where.
fn one_clip(notes: &[(u8, i64)]) -> (Document, applause_edit::focus::PianoTarget) {
    use applause_model::clip::ClipCommand;
    use applause_model::note::NoteCommand;
    use applause_model::track::{TrackCommand, TrackKind};
    use applause_time::MusicalTime;

    let mut doc = Document::default();
    let mut ids = IdAlloc::new();
    let (track, clip) = (ids.track(), ids.clip());
    doc.apply(TrackCommand::Add {
        id: track,
        kind: TrackKind::Midi,
        name: "K".into(),
    });
    doc.apply(ClipCommand::AddMidi {
        track,
        clip,
        start: MusicalTime::ZERO,
        len: MusicalTime(1920 * 4 * 200),
    });
    for (pitch, start) in notes {
        doc.apply(NoteCommand::Add {
            track,
            clip,
            note: ids.note(),
            pitch: *pitch,
            start: MusicalTime(*start),
            len: MusicalTime(480),
            velocity: 0.8,
        });
    }
    (doc, applause_edit::focus::PianoTarget { track, clip })
}

/// The shapes one roll frame emits.
fn roll_shapes(
    doc: &Document,
    target: applause_edit::focus::PianoTarget,
    view: &View,
    pitch: Pitch,
    velocity: bool,
) -> usize {
    let ctx = context();
    let sel = Selection::new();
    let transient = Transient::default();
    // Framed already, so the roll draws the pitch window it is given.
    let mut view = view.clone();
    let mut state = applause_studio::piano::RollState {
        pitch,
        h: 0.0,
        fitted: true,
        rows: 128,
        home: None,
        drums: Default::default(),
        picked: Default::default(),
        hidden: 0,
    };
    let mut ids = IdAlloc::new();

    let mut n = 0;
    for _ in 0..2 {
        let out = ctx.run_ui(input(SCREEN), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                applause_studio::Roll {
                    doc,
                    sel: &sel,
                    transient: &transient,
                    snap: Snap::default(),
                    tools: &mut Default::default(),
                    target,
                    open: &[],
                    view: &mut view,
                    state: &mut state,
                    own_time: false,
                    ids: &mut ids,
                    focus: Focus::Arrange,
                    gutter: applause_studio::arrange::HEADER_W,
                    velocity,
                    lane: &mut Default::default(),
                    lanes: &mut Default::default(),
                    param_names: None,
                    detached: false,
                    scale: None,
                    harmony: None,
                    fit: Default::default(),
                    growing: &[],
                    kit: None,
                    more: Default::default(),
                }
                .show(ui);
            });
        });
        n = out.shapes.len();
    }
    n
}

#[test]
fn the_roll_draws_the_keys_on_screen_and_not_the_keyboard() {
    // The roll's own cull, which the arrangement's tests say nothing about: a
    // clip's notes are unbounded in *pitch* as well as in time, and a painter
    // that loops the clip pays for every note in it at every zoom.
    //
    // Two projects with identical notes in the visible band. The second also
    // has two thousand notes above and below it, and must emit the same shapes.
    let band: Vec<(u8, i64)> = (0..12).map(|i| (60 + i as u8, i as i64 * 480)).collect();
    let mut wide = band.clone();
    for i in 0..1000 {
        wide.push((i as u8 % 48, (i as i64 % 16) * 480));
        wide.push((100 + (i as u8 % 27), (i as i64 % 16) * 480));
    }

    let (a, ta) = one_clip(&band);
    let (b, tb) = one_clip(&wide);
    // Twelve semitones from pitch 60 up, in a 900-point canvas: nothing outside
    // 60..=71 has a row on screen.
    let pitch = Pitch {
        lo: 60.0,
        key_h: 62.0,
    };
    let view = View {
        px_per_beat: 64.0,
        ..View::default()
    };

    // The velocity lane is off for this one: it shows every note's velocity
    // *whatever its pitch*, so its cost is not a function of the pitch window.
    // Its own cull is horizontal, and the test below covers it.
    assert_eq!(
        roll_shapes(&a, ta, &view, pitch, false),
        roll_shapes(&b, tb, &view, pitch, false),
        "notes off the top and bottom of the keyboard are still being drawn"
    );
}

#[test]
fn the_roll_draws_the_bars_on_screen_and_not_the_song() {
    // The horizontal half. A two-hundred-bar clip, with the window on bar 1.
    let near: Vec<(u8, i64)> = (0..12).map(|i| (60 + i as u8, i as i64 * 480)).collect();
    let mut far = near.clone();
    for i in 0..2000 {
        far.push((60 + (i as u8 % 12), 1920 * 40 + i as i64 * 480));
    }

    let (a, ta) = one_clip(&near);
    let (b, tb) = one_clip(&far);
    let pitch = Pitch {
        lo: 58.0,
        key_h: 40.0,
    };
    let view = View {
        px_per_beat: 64.0,
        ..View::default()
    };

    // Lane included: a stalk is two more shapes per note, so if the lane
    // stopped culling this is where it shows.
    assert_eq!(
        roll_shapes(&a, ta, &view, pitch, true),
        roll_shapes(&b, tb, &view, pitch, true),
        "notes past the right-hand edge are still being drawn"
    );
}

#[test]
fn a_roll_cull_that_draws_nothing_is_not_a_cull() {
    // The counterweight, as in the arrangement: both tests above pass if the
    // roll draws no notes ever.
    let notes: Vec<(u8, i64)> = (0..12).map(|i| (60 + i as u8, i as i64 * 480)).collect();
    let (with, t) = one_clip(&notes);
    let (without, t2) = one_clip(&[]);
    let pitch = Pitch {
        lo: 58.0,
        key_h: 40.0,
    };
    let view = View {
        px_per_beat: 64.0,
        ..View::default()
    };

    let full = roll_shapes(&with, t, &view, pitch, true);
    let bare = roll_shapes(&without, t2, &view, pitch, true);
    println!("roll shapes: {full} with notes, {bare} without");
    assert!(
        full >= bare + 12,
        "{full} shapes with 12 notes against {bare} without"
    );
}

/// What a steady frame of the roll costs with these notes, this selection
/// and these tools: the median time to lay it out and tessellate it, and the
/// shapes and vertices it came to.
fn roll_frame(
    doc: &Document,
    target: applause_edit::focus::PianoTarget,
    view: &View,
    pitch: Pitch,
    sel: &Selection,
    tools: applause_studio::settings::Tools,
) -> (Duration, usize, usize) {
    let ctx = context();
    let transient = Transient::default();
    let mut view = view.clone();
    let mut tools = tools;
    let mut state = applause_studio::piano::RollState {
        pitch,
        h: 0.0,
        fitted: true,
        rows: 128,
        home: None,
        drums: Default::default(),
        picked: Default::default(),
        hidden: 0,
    };
    let mut ids = IdAlloc::new();
    let mut times = Vec::new();
    let (mut shapes, mut vertices) = (0, 0);
    for _ in 0..40 {
        let start = clock::now();
        let out = ctx.run_ui(input(SCREEN), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                applause_studio::Roll {
                    doc,
                    sel,
                    transient: &transient,
                    snap: Snap::default(),
                    tools: &mut tools,
                    target,
                    open: &[],
                    view: &mut view,
                    state: &mut state,
                    own_time: false,
                    ids: &mut ids,
                    focus: Focus::Arrange,
                    gutter: applause_studio::arrange::HEADER_W,
                    velocity: true,
                    lane: &mut Default::default(),
                    lanes: &mut Default::default(),
                    param_names: None,
                    detached: false,
                    scale: None,
                    harmony: None,
                    fit: Default::default(),
                    growing: &[],
                    kit: None,
                    more: {
                        let mut more = applause_studio::piano::More::default();
                        more.strip = true;
                        more
                    },
                }
                .show(ui);
            });
        });
        shapes = out.shapes.len();
        let prims = ctx.tessellate(out.shapes, out.pixels_per_point);
        times.push(start.elapsed());
        vertices = prims
            .iter()
            .map(|p| match &p.primitive {
                egui::epaint::Primitive::Mesh(m) => m.vertices.len(),
                _ => 0,
            })
            .sum();
    }
    times.sort();
    (times[times.len() / 2], shapes, vertices)
}

/// A long, busy part: `n` notes, four to the beat, wandering over three
/// octaves. Sixteen bars of it are a screenful at the zoom the tests use.
fn busy_part(n: usize) -> Vec<(u8, i64)> {
    (0..n)
        .map(|i| (48 + ((i * 7 + i / 5) % 36) as u8, i as i64 * 480))
        .collect()
}

#[test]
fn a_long_part_costs_the_screenful_of_it_and_not_the_ten_thousand_notes() {
    // The roll's note loop must ask whether a note is on screen before its
    // per-note work (is it selected, where would a drag put it), or a frame
    // costs every note of the clip. Two clips with the
    // same notes on screen; one has ten thousand more further along.
    let pitch = Pitch {
        lo: 40.0,
        key_h: 14.0,
    };
    let view = View {
        px_per_beat: 64.0,
        ..View::default()
    };
    let tools = applause_studio::settings::Tools::default();
    let none = Selection::new();
    let (small, ts) = one_clip(&busy_part(90));
    let (big, tb) = one_clip(&busy_part(10_090));

    let (t_small, shapes_small, verts_small) = roll_frame(&small, ts, &view, pitch, &none, tools);
    let (t_big, shapes_big, verts_big) = roll_frame(&big, tb, &view, pitch, &none, tools);
    println!(
        "roll frame: {t_small:?} with 90 notes ({shapes_small} shapes, {verts_small} vertices), \
         {t_big:?} with 10,090 of which 90 on screen ({shapes_big} shapes, {verts_big} vertices)"
    );
    assert_eq!(shapes_small, shapes_big, "notes off screen are being drawn");
    // The picture of the whole part under the notes has them all, in as many
    // cells as it has room for: one mesh, however many there are.
    assert!(
        verts_big < verts_small + 3_000,
        "{verts_small} vertices became {verts_big}"
    );
    // Relative to the same frame without them, measured here. Walking past
    // ten thousand notes is not free, but it is not the frame either.
    assert!(
        t_big < t_small * 2 + Duration::from_micros(500),
        "ten thousand notes off screen took the frame from {t_small:?} to {t_big:?}"
    );

    // Every one of them selected, which is what Select All does before a
    // quantize: the selection is asked about only for what is drawn.
    let mut all = Selection::new();
    for n in &big.tracks[0].clips[0].notes {
        all.add_note(tb.clip, n.id);
    }
    let (t_all, _, _) = roll_frame(&big, tb, &view, pitch, &all, tools);
    println!("roll frame: {t_all:?} with all 10,090 selected");
    assert!(
        t_all < t_small * 3 + Duration::from_millis(1),
        "ten thousand selected notes took the frame from {t_small:?} to {t_all:?}"
    );
}

#[test]
fn colouring_notes_costs_no_more_than_drawing_them() {
    // By voice is the one that has to *work something out*: which line of
    // its chord each note is. That is done when the notes change, not when
    // they are drawn.
    use applause_studio::settings::{NoteColour, Tools};
    let pitch = Pitch {
        lo: 40.0,
        key_h: 14.0,
    };
    // Zoomed out, so the screen holds a few thousand notes.
    let view = View {
        px_per_beat: 4.0,
        ..View::default()
    };
    let (doc, t) = one_clip(&busy_part(10_000));
    let none = Selection::new();
    let plain = roll_frame(&doc, t, &view, pitch, &none, Tools::default());
    for colour in [NoteColour::Velocity, NoteColour::Note, NoteColour::Voice] {
        let tools = Tools {
            colour,
            ..Tools::default()
        };
        let (time, shapes, _) = roll_frame(&doc, t, &view, pitch, &none, tools);
        println!(
            "roll frame, 10,000 notes zoomed out: {:?} plain ({} shapes), {time:?} {}",
            plain.0,
            plain.1,
            colour.name()
        );
        assert_eq!(shapes, plain.1, "a colour is not a shape");
        assert!(
            time < plain.0 * 2 + Duration::from_millis(1),
            "{} took the frame from {:?} to {time:?}",
            colour.name(),
            plain.0
        );
    }
}

#[test]
fn reshaping_ten_thousand_notes_is_a_frame_or_two_and_a_small_change_is_small() {
    // What the reshaping panel does each time a slider moves: shape the
    // notes again from the beginning, and send the document the difference.
    use applause_edit::ops::notes;
    use applause_edit::ops::phrase::{self, Humanize, Quantize, Shape as Reshape, Velocity};
    use applause_time::MusicalTime;
    let (doc, t) = one_clip(&busy_part(10_000));
    let base = vec![notes::all_in(&doc, t.track, t.clip).unwrap()];
    let min = MusicalTime(240);
    let mut ids = IdAlloc::new();

    let start = clock::now();
    let copied = base.clone();
    let copy = start.elapsed();
    assert_eq!(copied.len(), 1);

    let mut worst = Duration::ZERO;
    for shape in [
        Reshape::Quantize(Quantize {
            strength: 0.5,
            swing: 0.2,
            ..Quantize::to(MusicalTime(960))
        }),
        Reshape::Humanize(Humanize::default()),
        Reshape::Lengths(Default::default()),
        Reshape::Velocity(Velocity::default()),
        Reshape::Strum(60),
        Reshape::Arpeggio(Default::default()),
    ] {
        let start = clock::now();
        let next = phrase::shaped(&base, shape, min, &Default::default(), None, &mut ids);
        let cmds = phrase::diff(&base, &next);
        let took = start.elapsed();
        println!(
            "{}: 10,000 notes reshaped and diffed in {took:?}, {} commands",
            shape.name(),
            cmds.len()
        );
        worst = worst.max(took);
    }
    // Against copying the same notes once, measured here: reshaping is a
    // few passes over them, not something that grows faster than they do.
    assert!(
        worst < copy * 40 + Duration::from_millis(5),
        "the slowest reshape took {worst:?}, and a plain copy of the notes {copy:?}"
    );

    // A slider nudged: only the notes it changed are sent.
    let a = phrase::shaped(&base, Reshape::Velocity(Velocity::default()), min, &Default::default(), None, &mut ids);
    let b = phrase::shaped(
        &base,
        Reshape::Velocity(Velocity {
            add: 0.01,
            ..Velocity::default()
        }),
        min,
        &Default::default(),
        None,
        &mut ids,
    );
    assert!(phrase::diff(&a, &a).is_empty());
    let moved = phrase::diff(&a, &b).len();
    assert!(
        moved > 0 && moved <= 10_000,
        "{moved} commands for one velocity each"
    );
}

// -- automation lanes ------------------------------------------------------

/// The demo project with one lane carrying `points` breakpoints across four
/// bars, and that track opened.
///
/// A recorded pass is the realistic source of a lane like this: four minutes of
/// a moving fader thins to thousands of breakpoints, not ten.
fn dense_lane(points: usize) -> (Document, BTreeSet<TrackId>) {
    use applause_model::automation::{AutomationCommand, AutomationTarget};
    use applause_model::curve::Interp;
    use applause_time::{MusicalTime, PPQN};

    let (mut doc, mut ids) = fixture::build(Shape::demo());
    let track = doc.tracks[0].id;
    let lane = ids.lane();
    let len = MusicalTime(16 * PPQN);
    doc.apply(AutomationCommand::AddLane {
        track,
        lane,
        target: AutomationTarget::TrackPan,
        default: 0.0,
        scale: None,
    });
    for i in 0..points {
        doc.apply(AutomationCommand::SetPoint {
            track,
            lane,
            at: MusicalTime(len.0 * i as i64 / points as i64),
            // A wobble rather than a ramp, so no two adjacent points share a y
            // and a painter cannot accidentally look culled.
            value: ((i % 7) as f64 - 3.0) / 3.0,
            interp: Interp::Linear,
            tension: 0.0,
        });
    }
    (doc, [track].into_iter().collect())
}

#[test]
fn a_lane_draws_the_points_on_screen_and_not_the_whole_pass() {
    // A lane holding a recorded pass is the one place in this crate where the
    // per-item count can run to five figures.
    let (few, open) = dense_lane(40);
    let (many, _) = dense_lane(5_000);

    // Zoomed in far enough that only a fraction of the four bars is on screen,
    // and scrolled into the middle of it — so the cull has to bracket the
    // visible points at *both* ends rather than only stopping early.
    let close = View {
        px_per_beat: 400.0,
        origin: applause_time::MusicalTime(8 * applause_time::PPQN),
        ..View::default()
    };
    let a = counts_with(&few, &close, &open).0;
    let b = counts_with(&many, &close, &open).0;
    println!("lane cull: 40 points -> {a} shapes, 5000 points -> {b} shapes");
    assert!(
        b < a + 400,
        "a screenful of a 5000-point lane drew {b} shapes against {a} for a 40-point one"
    );

    // And the other half, so "draw nothing" does not pass: opening the track
    // has to cost something.
    let shut = counts_with(&many, &close, &BTreeSet::new()).0;
    assert!(
        b > shut,
        "opening a lane drew nothing at all: {b} against {shut} closed"
    );

    // The curve is **one** shape however many breakpoints it has, so the count
    // above cannot see whether the painter fed it a screenful or the whole
    // take. The geometry can: the same view over a lane that *has* only the
    // stretch on screen, the rest of the pass taken out of it.
    let mut only = many.clone();
    let (track, lane) = (only.tracks[0].id, only.tracks[0].lanes.last().unwrap().id);
    use applause_model::automation::AutomationCommand;
    use applause_time::{MusicalTime, PPQN};
    for (from, to) in [(0, 8 * PPQN - PPQN / 4), (12 * PPQN, 16 * PPQN)] {
        only.apply(AutomationCommand::Replace {
            track,
            lane,
            from: MusicalTime(from),
            to: MusicalTime(to),
            points: Vec::new(),
        });
    }
    let near = vertices(&many, &close, &open, Waveforms::default());
    let alone = vertices(&only, &close, &open, Waveforms::default());
    println!(
        "lane cull: {near} vertices over part of the pass, {alone} when that part is all there is"
    );
    assert!(
        near.abs_diff(alone) < 64,
        "a fifth of the pass tessellated to {near} vertices, and to {alone} when it is all the \
         lane holds — the curve is being built from every breakpoint whatever is on screen"
    );
}

/// The median cost of a frame of the arrangement over `doc` at `view`, with
/// `open` showing their lanes: laid out and tessellated.
fn lane_frames(doc: &Document, view: &View, open: &BTreeSet<TrackId>) -> Duration {
    let ctx = context();
    let mut view = view.clone();
    let mut costs = Vec::with_capacity(24);
    for _ in 0..24 {
        let start = clock::now();
        let out = arrange(&ctx, doc, &mut view, open, Waveforms::default());
        let prims = ctx.tessellate(out.shapes, out.pixels_per_point);
        costs.push(start.elapsed());
        assert!(!prims.is_empty());
    }
    costs.sort();
    costs[costs.len() / 2]
}

#[test]
fn a_long_recorded_ride_seen_whole_costs_a_screenful_of_line() {
    // Twenty minutes of a fader ridden by hand is tens of thousands of
    // points, and zoomed out to see the song they are all on screen: many to
    // a pixel. What is drawn is the line a pixel can show — where it goes in
    // and out of each column and how high and low it gets there — so the
    // cost is the width of the lane and not the length of the take.
    let wide = View {
        px_per_beat: 70.0,
        ..View::default()
    };
    let mut seen = Vec::new();
    for points in [500, 5_000, 50_000] {
        let (doc, open) = dense_lane(points);
        let v = vertices(&doc, &wide, &open, Waveforms::default());
        let ms = lane_frames(&doc, &wide, &open).as_secs_f64() * 1e3;
        println!("a ride of {points} points seen whole: {v} vertices, {ms:.2} ms a frame");
        seen.push((v, ms));
    }
    let ((few, quick), (some, _), (many, slow)) = (seen[0], seen[1], seen[2]);
    // Four points to a column at most, however many fall in it.
    assert!(
        many < some * 2,
        "ten times the points drew {many} vertices against {some}"
    );
    assert!(
        some > few / 2,
        "and a dense ride is still drawn: {some} against {few}"
    );
    // Against the short ride measured a moment before, so a busy machine
    // slows both: it was seventeen times as slow before the points were
    // thinned to the columns, and is three times now.
    assert!(
        slow < quick * 6.0 + 4.0,
        "a 50 000-point lane takes {slow:.1} ms a frame, and one of 500 takes {quick:.1}"
    );
}

#[test]
fn opening_every_lane_in_a_big_session_still_draws_one_screenful() {
    // The vertical half: `Rows` is O(tracks) per frame and the bands it keeps
    // are the ones on screen. Fifty tracks with their lanes open is five
    // hundred rows of which a dozen are visible, and the frame has to cost what
    // is visible.
    let (mut doc, mut ids) = fixture::build(Shape::big());
    use applause_model::automation::{AutomationCommand, AutomationTarget};
    let mut open = BTreeSet::new();
    for i in 0..doc.tracks.len() {
        let track = doc.tracks[i].id;
        open.insert(track);
        for target in [AutomationTarget::TrackGain, AutomationTarget::TrackPan] {
            doc.apply(AutomationCommand::AddLane {
                track,
                lane: ids.lane(),
                target,
                default: 0.0,
                scale: None,
            });
        }
    }

    let shut = counts(&doc, &View::default()).0;
    let all = counts_with(&doc, &View::default(), &open).0;
    // Only the tracks a window could show, with theirs open: what is below
    // the window must cost nothing, so this draws exactly as much.
    let near: BTreeSet<TrackId> = doc.tracks.iter().take(12).map(|t| t.id).collect();
    let some = counts_with(&doc, &View::default(), &near).0;
    println!("rows: {shut} shapes closed, {all} with every lane open, {some} with the first twelve tracks'");
    assert_eq!(
        all, some,
        "a hundred open lanes drew {all} shapes and the screenful of them {some} — the row cull is gone"
    );
    // And a screenful of lanes is about what a screenful of tracks is: a lane
    // band has a header, a scale and a line, where a track row has clips.
    assert!(
        all < shut + shut / 2,
        "a screenful of lanes drew {all} shapes against {shut} for a screenful of tracks"
    );
    assert!(all > 50, "and it drew nothing at all");
}

/// The shapes one frame of the **mixer** emits, and how long it takes.
///
/// A separate harness from the arrangement's because the mixer has no view
/// transform: what bounds it is the window's width and the horizontal scroll.
fn mixer_frame(doc: &Document) -> (usize, Duration) {
    let ctx = context();
    let sel = Selection::new();
    let rows = applause_studio::rack::rows_for(doc);
    let scroll = std::collections::BTreeMap::new();

    let mut shapes = 0;
    let mut cost = Duration::ZERO;
    // Twice: the first frame builds the font atlas and every galley.
    for _ in 0..2 {
        let start = clock::now();
        let out = ctx.run_ui(input(SCREEN), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                applause_studio::mixer::Mixer::new(
                    doc,
                    &sel,
                    rows,
                    &scroll,
                    &Default::default(),
                    &[],
                    &mut Default::default(),
                    f32::NEG_INFINITY,
                    &mut 1.0,
                    &mut Default::default(),
                )
                .show(ui);
            });
        });
        shapes = out.shapes.len();
        let prims = ctx.tessellate(out.shapes, out.pixels_per_point);
        cost = start.elapsed();
        assert!(!prims.is_empty());
    }
    (shapes, cost)
}

#[test]
fn a_processor_box_costs_what_is_on_screen_and_not_what_the_project_holds() {
    // The mixer's version of the arrangement's cull: a strip is up to eight
    // interactive rows, so fifty strips is four hundred hit tests and galleys
    // per frame, most of them for strips scrolled off the side.
    //
    // Both fixtures overflow the window, which is what makes this a statement
    // about the algorithm: a console four times as long must not cost four
    // times as much, because the same twenty strips are on screen either way.
    // (A comparison against the *small* fixture would prove nothing — four
    // tracks is fewer than fit, so it is legitimately cheaper.)
    let (many, _) = fixture::build(Shape {
        tracks: 50,
        clips_per_track: 0,
        notes_per_clip: 0,
    });
    let (lots, _) = fixture::build(Shape {
        tracks: 200,
        clips_per_track: 0,
        notes_per_clip: 0,
    });

    let (a, ta) = mixer_frame(&many);
    let (b, tb) = mixer_frame(&lots);
    println!("mixer: {a} shapes / {ta:?} over 50 tracks, {b} shapes / {tb:?} over 200");
    assert!(
        b < a + 40,
        "50 tracks drew {a} shapes and 200 drew {b} — the mixer is drawing strips \
         nobody can see"
    );
    assert!(a > 100, "and it drew nothing at all");
}

// ---------------------------------------------------------------------------
// The routing matrix
// ---------------------------------------------------------------------------

/// One frame of the matrix over `doc`, in a window of `size`, returning the
/// shape count and the frame cost.
fn matrix_frame(doc: &Document, size: (f32, f32)) -> (usize, Duration) {
    let ctx = context();
    let sel = Selection::new();
    let mut out = (0, Duration::ZERO);

    // Three passes: a fresh context has no scroll-area memory, and the
    // steady-state frame is the one being measured.
    for _ in 0..3 {
        let start = clock::now();
        let run = ctx.run_ui(input(size), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                applause_studio::matrix::Matrix { doc, sel: &sel }.show(ui);
            });
        });
        let prims = ctx.tessellate(run.shapes.clone(), run.pixels_per_point);
        out = (run.shapes.len(), start.elapsed());
        assert!(!prims.is_empty(), "the matrix drew nothing at all");
    }
    out
}

#[test]
fn the_matrix_costs_a_windowful_and_not_a_project() {
    // Fifty tracks is fifty-one columns by fifty rows: 2550 cells, every one
    // an interactive widget if nobody culls. The window shows about a tenth of
    // them, so the frame must cost about a tenth. Both projects **overflow**
    // this window (20 tracks is already 21 columns and 20 rows against the ~10
    // and ~11 on screen), so the comparison is about culling.
    let (small, _) = fixture::build(Shape {
        tracks: 20,
        clips_per_track: 0,
        notes_per_clip: 0,
    });
    let (big, _) = fixture::build(Shape {
        tracks: 50,
        clips_per_track: 0,
        notes_per_clip: 0,
    });
    let window = (700.0, 300.0);

    let (few, small_cost) = matrix_frame(&small, window);
    let (many, big_cost) = matrix_frame(&big, window);
    println!("matrix: {few} shapes / {small_cost:?} for 20 tracks, {many} / {big_cost:?} for 50");

    // The same windowful of cells either way.
    assert!(
        many < few * 3 / 2,
        "50 tracks drew {many} shapes against {few} for 20 — the grid is not culled"
    );
    // Time grows a little even so: greying a cell asks `Document::reaches`,
    // which walks the routing graph, so a *visible* cell costs O(tracks). That
    // is a deliberate trade against caching a reachability matrix.
    assert!(
        big_cost < small_cost * 4 + Duration::from_millis(2),
        "50 tracks cost {big_cost:?} against {small_cost:?} for 20"
    );
}

#[test]
fn a_matrix_cull_that_draws_nothing_is_not_a_cull() {
    // Every number above would improve if the grid drew no cells at all, so
    // the same window over a *taller* window has to draw more of them.
    let (doc, _) = fixture::build(Shape {
        tracks: 50,
        clips_per_track: 0,
        notes_per_clip: 0,
    });
    let (short, _) = matrix_frame(&doc, (700.0, 200.0));
    let (tall, _) = matrix_frame(&doc, (700.0, 700.0));
    println!("matrix: {short} shapes in a short window, {tall} in a tall one");
    assert!(
        tall > short + 20,
        "{tall} against {short} — the rows are not being drawn"
    );
}

#[test]
fn the_graph_of_a_big_project_fits_in_a_frame() {
    // Its boxes and wires are worked out again every frame, from all of the
    // project, so it is that which has to stay cheap.
    let (doc, _) = fixture::build(Shape { tracks: 200, clips_per_track: 0, notes_per_clip: 0 });
    let ctx = context();
    let (sel, marks) = (Selection::new(), Default::default());
    let mut graph = applause_studio::graph::Graph::default();
    let mut best = Duration::MAX;
    for _ in 0..8 {
        let start = clock::now();
        let run = ctx.run_ui(input((1000.0, 600.0)), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let live = applause_studio::graph::Live {
                    doc: &doc,
                    sel: &sel,
                    marks: &marks,
                    open: &[],
                    presets: None,
                    playhead: Default::default(),
                };
                graph.show(ui, &live);
            });
        });
        ctx.tessellate(run.shapes, run.pixels_per_point);
        best = best.min(start.elapsed());
    }
    println!("graph: {best:?} for 200 tracks");
    assert!(best < Duration::from_millis(if cfg!(debug_assertions) { 80 } else { 8 }), "{best:?}");
}

#[test]
fn waveforms_cost_a_screenful_and_not_a_project() {
    // A waveform is the most expensive thing on this canvas — a line segment
    // per pixel column — but the columns are the ones on screen, so ten times
    // the clips over the same window is the same number of columns.
    let small = applause_studio::App::demo(Shape {
        tracks: 5,
        ..Shape::big()
    });
    let big = applause_studio::App::demo(Shape::big());
    let view = View::default();

    let none = BTreeSet::new();
    let with_small = vertices(
        small.session.document(),
        &view,
        &none,
        small.session.waveforms(),
    );
    let with_big = vertices(
        big.session.document(),
        &view,
        &none,
        big.session.waveforms(),
    );
    println!("waveform vertices: {with_small} (5 tracks) vs {with_big} (50)");
    assert!(with_small > 0, "the fixture drew no waveform at all");
    assert!(
        with_big < with_small * 3,
        "ten times the project drew {with_big} vertices against {with_small}"
    );

    // The same screenful without the audio is cheaper, which checks that the
    // numbers above are measuring waveforms at all.
    let without = vertices(big.session.document(), &view, &none, Waveforms::default());
    println!("waveform vertices: {with_big} with audio vs {without} without");
    assert!(
        with_big > without,
        "drawing the audio cost nothing, so nothing was drawn"
    );
}

/// One frame of the box of sliders over a plugin with `n` parameters, one in
/// four of them moved: its cost and its shapes.
fn sliders(n: u32, columns: bool) -> (Duration, usize) {
    use applause_model::ids::ProcessorId;
    use applause_model::plugin::{PluginCommand, PluginRef, PluginSlot};
    use applause_model::track::{TrackCommand, TrackKind};

    let (track, processor, slot) = (TrackId(1), ProcessorId(7), PluginSlot::Fx(0));
    let mut doc = Document::default();
    doc.apply(TrackCommand::Add {
        id: track,
        kind: TrackKind::Audio,
        name: "t".into(),
    });
    doc.apply(PluginCommand::Insert {
        track,
        slot,
        id: processor,
        plugin: PluginRef::Clap {
            bundle: "big.clap".into(),
            id: "big".into(),
        },
    });
    for param in (0..n).step_by(4) {
        doc.apply(PluginCommand::SetParam {
            track,
            slot,
            param,
            value: 0.75,
        });
    }
    let params: Vec<_> = (0..n)
        .map(|i| applause_session::ParamInfo::new(i, format!("Parameter {i}"), 0.0, 1.0, 0.5))
        .collect();

    let ctx = context();
    let mut ids = IdAlloc::new();
    let mut ears = applause_studio::ears::Ears::default();
    let (mut faces, mut remembered) = Default::default();
    let (mut costs, mut shapes, mut drawn) = (Vec::new(), 0, 0);
    for _ in 0..FRAMES / 4 {
        let start = clock::now();
        let out = ctx.run_ui(input(SCREEN), |ui| {
            Inspector {
                doc: &doc,
                processor,
                params: &params,
                marks: &Default::default(),
                refused: None,
                left: 0.0,
                ids: &mut ids,
                columns,
                now: applause_time::MusicalTime::ZERO,
                ears: &mut ears,
                trim: applause_studio::plate::Trim {
                    gauges: &mut Default::default(),
                    presets: None,
                    boards: None,
                    kit: None,
                },
                given: applause_studio::faces::Given {
                    faces: &mut faces,
                    remembered: &mut remembered,
                },
            }
            .show(ui);
        });
        shapes = out.shapes.len();
        let prims = ctx.tessellate(out.shapes, out.pixels_per_point);
        costs.push(start.elapsed());
        drawn = prims.len();
    }
    assert!(drawn > 0, "the window drew nothing at all");
    costs.sort();
    (costs[costs.len() / 2], shapes)
}

#[test]
fn a_plugin_with_thousands_of_parameters_costs_no_more_to_look_at() {
    for columns in [true, false] {
        let (few, few_shapes) = sliders(200, columns);
        let (many, many_shapes) = sliders(5000, columns);
        println!(
            "sliders, columns {columns}: 200 in {few:?} and {few_shapes} shapes, \
             5000 in {many:?} and {many_shapes}"
        );
        assert!(
            many_shapes < few_shapes * 5 / 4,
            "{few_shapes} shapes became {many_shapes}: rows out of sight are drawn"
        );
        // Not nothing: each still has to be stepped over.
        assert!(many < few * 12, "{few:?} became {many:?}");
    }
}
