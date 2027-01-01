//! **Track headers with a meter, a gain and a pan on them**
//! ([`applause_studio::header`]): the controls through the real app, and the
//! headers at each height in pictures.

use applause_studio_shared as _;

use applause_model::ids::TrackId;
use applause_model::track::{TrackCommand, TrackKind};
use applause_session::{Level, TrackLevels};
use applause_studio::fixture::Shape;
use applause_studio::header::{NARROW, WIDE};
use applause_studio::theme::Theme;
use applause_studio::{App, Intent};
use egui::{pos2, vec2, Modifiers, Pos2, Rect};
use egui_kittest::{kittest::Queryable, Harness};

fn app(row_h: f32) -> Harness<'static, App> {
    let mut app = App::demo(Shape::demo());
    app.view.row_h = row_h;
    let mut h = Harness::builder()
        .with_size(vec2(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
    h.run();
    h
}

fn track(h: &Harness<'static, App>, n: usize) -> applause_model::track::Track {
    h.state().session.document().tracks[n].clone()
}

fn rect(h: &Harness<'static, App>, label: &str) -> Rect {
    h.get_by_label(label).rect()
}

fn press(h: &mut Harness<'static, App>, at: Pos2) {
    h.hover_at(at);
    h.step();
    h.drag_at(at);
    h.step();
}

fn drag(h: &mut Harness<'static, App>, from: Pos2, via: &[Pos2]) {
    press(h, from);
    for &at in via {
        h.hover_at(at);
        h.step();
    }
    h.drop_at(*via.last().unwrap());
    h.step();
}

fn double_click(h: &mut Harness<'static, App>, pos: Pos2) {
    h.hover_at(pos);
    h.step();
    for pressed in [true, false, true, false] {
        h.input_mut().events.push(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    h.run();
}

#[test]
fn a_gain_dragged_on_a_header_is_one_undo_entry_and_the_mixers_fader_agrees() {
    // On a track with no automation: the first one's fader has a lane, and
    // moves its ride instead (`a_fader_whose_lane_has_it…` in interaction.rs).
    let mut h = app(100.0);
    let name = track(&h, 1).name;
    let bar = rect(&h, &format!("Gain {name}"));
    let y = bar.center().y;
    let x = |part: f32| pos2(bar.min.x + part * bar.width(), y);
    drag(&mut h, x(0.8), &[x(0.6), x(0.4), x(0.3)]);
    let db = track(&h, 1).gain_db;
    let same = applause_studio::mixer::travel_to_db(0.3);
    assert!((db - same).abs() < 0.2, "{db} is not the mixer's {same}");
    h.get_by_label(&format!("Fader {name}"));
    h.state_mut().dispatch(vec![Intent::act("edit.undo")]);
    h.run();
    assert_eq!(track(&h, 1).gain_db, 0.0, "one undo for the whole drag");
}

#[test]
fn with_shift_a_fader_moves_a_tenth_as_far_and_stays_when_shift_goes() {
    let mut h = app(100.0);
    let name = track(&h, 1).name;
    let bar = rect(&h, &format!("Gain {name}"));
    let y = bar.center().y;
    let from = pos2(bar.min.x + 50.0, y);
    let travel = |db: f32| applause_studio::mixer::db_to_travel(db) * bar.width();
    h.input_mut().modifiers = Modifiers::SHIFT;
    press(&mut h, from);
    for k in 1..=4 {
        h.hover_at(from + vec2(k as f32 * 10.0, 0.0));
        h.step();
    }
    let fine = travel(track(&h, 1).gain_db);
    assert!((fine - 54.0).abs() < 1.5, "forty points moved it to {fine}");
    // Shift up: from where it is, not a jump to the pointer.
    h.input_mut().modifiers = Modifiers::NONE;
    h.hover_at(from + vec2(50.0, 0.0));
    h.step();
    let after = travel(track(&h, 1).gain_db);
    assert!((after - fine - 10.0).abs() < 1.5, "{fine} to {after}");
    h.drop_at(from + vec2(50.0, 0.0));
    h.run();
}

#[test]
fn a_pan_drags_and_a_double_click_puts_it_back() {
    let mut h = app(100.0);
    let name = track(&h, 1).name;
    let bar = rect(&h, &format!("Track pan {name}"));
    drag(&mut h, bar.center(), &[bar.left_center() + vec2(4.0, 0.0)]);
    assert!(track(&h, 1).pan < -0.9, "{}", track(&h, 1).pan);
    h.run();
    double_click(&mut h, bar.center());
    assert_eq!(track(&h, 1).pan, 0.0);
}

#[test]
fn a_pan_dragged_with_ctrl_is_the_width_and_the_mixer_has_a_bar_for_it() {
    let mut h = app(100.0);
    let name = track(&h, 1).name;
    let bar = rect(&h, &format!("Track pan {name}"));
    // Half way out from the middle is as it came; at the end it is twice that.
    h.input_mut().modifiers = Modifiers::COMMAND;
    drag(&mut h, bar.center() + vec2(4.0, 0.0), &[bar.right_center() - vec2(1.0, 0.0)]);
    let t = track(&h, 1);
    assert!(t.width > 1.8 && t.pan == 0.0, "{} {}", t.width, t.pan);
    h.input_mut().modifiers = Modifiers::NONE;
    h.run();

    h.state_mut().mixer = true;
    h.run();
    let bar = rect(&h, &format!("Width {name}"));
    double_click(&mut h, bar.center());
    assert_eq!(track(&h, 1).width, 1.0);
    // Taken hold of anywhere it moves by as far as the pointer does, and does
    // not go to it. The left half is wider to the left.
    h.run();
    let (right, left) = (bar.right_center() - vec2(4.0, 0.0), bar.left_center() + vec2(4.0, 0.0));
    let quarter = vec2(bar.width() * 0.125, 0.0);
    drag(&mut h, right, &[right - quarter]);
    let t = track(&h, 1);
    assert!((t.width - 0.5).abs() < 0.06 && t.pan == 0.0, "{} {}", t.width, t.pan);
    h.run();
    drag(&mut h, left, &[left - quarter]);
    assert!((track(&h, 1).width - 1.0).abs() < 0.06, "{}", track(&h, 1).width);
    // Past either end it is at the end: through the middle is still mono.
    h.run();
    drag(&mut h, right, &[bar.center(), left, left - vec2(200.0, 0.0)]);
    assert_eq!(track(&h, 1).width, 0.0);
    h.run();
    drag(&mut h, right, &[right + vec2(300.0, 0.0)]);
    assert_eq!(track(&h, 1).width, 2.0);
}

#[test]
fn a_shelfs_gain_and_frequency_drag_each_on_its_own_and_stop_at_their_ends() {
    let mut h = app(100.0);
    h.state_mut().mixer = true;
    h.run();
    for (called, name) in [("Low shelf", track(&h, 1).name), ("High shelf", "Master".into())] {
        let read = |h: &Harness<'static, App>| {
            let doc = h.state().session.document();
            match name.as_str() {
                "Master" => {
                    (doc.master.strip.shelves.high_db, doc.master.strip.shelves.high_hz)
                }
                _ => (doc.tracks[1].shelves.low_db, doc.tracks[1].shelves.low_hz),
            }
        };
        let rest = read(&h);
        let ends = match called {
            "Low shelf" => (20.0, 2_000.0),
            _ => (500.0, 20_000.0),
        };
        let from = rect(&h, &format!("{called} {name}")).center();
        // Up, and a little to the side, as a hand goes.
        drag(&mut h, from, &[from + vec2(1.0, -8.0)]);
        let (db, hz) = read(&h);
        assert!((5.0..11.0).contains(&db) && hz == rest.1, "{called}: {db} at {hz}");
        h.run();
        drag(&mut h, from, &[from + vec2(-7.0, 0.0)]);
        assert!(read(&h).1 < rest.1 * 0.7 && read(&h).0 == db, "{called}: {:?}", read(&h));
        h.run();
        let from = rect(&h, &format!("{called} {name}")).center();
        drag(&mut h, from, &[from + vec2(400.0, 300.0)]);
        assert_eq!(read(&h), (-12.0, ends.1), "{called}");
        h.run();
        let from = rect(&h, &format!("{called} {name}")).center();
        drag(&mut h, from, &[from - vec2(400.0, 300.0)]);
        assert_eq!(read(&h), (12.0, ends.0), "{called}");
        h.run();
        let at = rect(&h, &format!("{called} {name}")).center();
        double_click(&mut h, at);
        assert_eq!(read(&h), rest, "{called}");
        h.run();
    }
}

#[test]
fn a_right_click_on_the_gain_offers_what_the_mixers_does() {
    let mut h = app(100.0);
    let name = track(&h, 1).name;
    let id = track(&h, 1).id;
    h.state_mut()
        .session
        .edit(TrackCommand::SetGain { id, db: -9.0 });
    h.run();
    h.get_by_label(&format!("Gain {name}")).click_secondary();
    h.run();
    h.get_by_label("Learn MIDI CC");
    h.get_by_label("Reset to 0 dB").click();
    h.run();
    assert_eq!(track(&h, 1).gain_db, 0.0);
}

fn loud(h: &mut Harness<'static, App>, at: f32) {
    let app = h.state_mut();
    let level = Level {
        peak: [at, at * 0.7],
        rms: [at * 0.4, at * 0.3],
        channels: 2,
    };
    let tracks = &app.session.document().tracks;
    let levels: Vec<_> = tracks
        .iter()
        .map(|t| TrackLevels {
            track: t.id,
            out: level,
            input: Level::default(),
        })
        .collect();
    app.meters.update(&levels, &[], level, 0.0);
    app.freeze_meters = true;
}

#[test]
fn a_click_on_a_headers_meter_resets_it_and_ctrl_click_every_one() {
    let mut h = app(100.0);
    loud(&mut h, 1.2);
    h.run();
    let clipped = |h: &Harness<'static, App>, n: usize| {
        let id = h.state().session.document().tracks[n].id;
        h.state().meters.get(id).unwrap().clipped()
    };
    let name = track(&h, 0).name;
    h.get_by_label(&format!("Level {name}")).click();
    h.run();
    assert!(!clipped(&h, 0) && clipped(&h, 1));
    h.input_mut().modifiers = Modifiers::COMMAND;
    h.get_by_label(&format!("Level {name}")).click();
    h.run();
    assert!(!clipped(&h, 1));
}

#[test]
fn the_levels_are_read_only_while_one_is_on_screen() {
    let mut h = app(52.0);
    let app = h.state_mut();
    app.mixer = false;
    app.meters = Default::default();
    let cfg = *app.session.config();
    let (mut player, _) = app.session.open_device_by_hand(cfg);
    let mut run = |h: &mut Harness<'static, App>| {
        for _ in 0..4 {
            player.play(&mut [0.0f32; 1600], 2, 48_000.0);
            h.step();
        }
        let id: TrackId = h.state().session.document().tracks[0].id;
        h.state().meters.get(id).is_some()
    };
    assert!(
        !run(&mut h),
        "a short row has no meter, and nothing reads one"
    );
    h.state_mut()
        .dispatch(vec![Intent::act("view.taller-tracks")]);
    assert!(run(&mut h));
}

#[test]
fn the_edge_opens_the_column_and_the_canvas_and_the_split_roll_move_with_it() {
    let mut h = app(64.0);
    let clip = track(&h, 0).clips[0].id;
    let id = track(&h, 0).id;
    let name = track(&h, 0).name;
    assert!(h.query_by_label(&format!("Gain {name}")).is_none());
    let canvas = h.state().canvas_width();
    let edge = rect(&h, "Header width").center();
    double_click(&mut h, edge);
    assert_eq!(h.state().settings.header_width, WIDE);
    assert_eq!(h.state().canvas_width(), canvas - (WIDE - NARROW));
    h.get_by_label(&format!("Gain {name}"));

    // A roll under the arrangement starts where the arrangement does.
    let app = h.state_mut();
    app.driver.edit.selection.select_clip(id, clip);
    app.dispatch(vec![Intent::act("view.editor-split")]);
    h.run();
    let edge = rect(&h, "Header width").center();
    drag(
        &mut h,
        edge,
        &[edge - vec2(30.0, 0.0), edge - vec2(60.0, 0.0)],
    );
    h.run();
    let w = h.state().settings.header_width;
    assert!((w - (WIDE - 60.0)).abs() < 2.0, "{w}");

    let edge = rect(&h, "Header width").center();
    h.run();
    double_click(&mut h, edge);
    assert_eq!(
        h.state().settings.header_width,
        WIDE,
        "too narrow for a column"
    );
    let edge = rect(&h, "Header width").center();
    h.run();
    double_click(&mut h, edge);
    assert_eq!(h.state().settings.header_width, NARROW);
}

#[test]
fn a_control_scrolled_out_of_the_column_cannot_be_pressed_above_it() {
    let mut h = app(100.0);
    let name = track(&h, 0).name;
    let before = rect(&h, &format!("Gain {name}"));
    h.state_mut().mixer = true;
    h.state_mut().view.row_h = 220.0;
    // The first row is nearly gone: its gain is above the column's top, where
    // the ruler is.
    h.state_mut().view.scroll_y = 190.0;
    h.run();
    let top = rect(&h, "Header width").min.y;
    let at = pos2(before.center().x, top - 12.0);
    drag(&mut h, at, &[at - vec2(40.0, 0.0)]);
    assert_eq!(track(&h, 0).gain_db, 0.0);
}

/// One picture of the headers at three heights and a wide one, in each theme.
#[test]
fn the_headers_at_three_heights_and_a_wide_one() {
    // One test for them all, because each makes a GPU device (see
    // `tests/snapshot.rs`).
    let mut seen = egui_kittest::SnapshotResults::new();
    for (name, row_h, width, theme) in [
        ("small", 64.0, NARROW, Theme::Dark),
        ("medium", 76.0, NARROW, Theme::Dark),
        ("tall", 124.0, NARROW, Theme::Dark),
        ("wide", 64.0, WIDE, Theme::Dark),
        ("tall-light", 100.0, NARROW, Theme::Light),
        ("tall-midnight", 100.0, NARROW, Theme::Midnight),
    ] {
        let mut app = App::demo(Shape::demo());
        app.mixer = false;
        app.view.row_h = row_h;
        app.settings.header_width = width;
        app.settings.theme = theme;
        app.settings.harmony.lane = false;
        let ids: Vec<_> = app.session.document().tracks.iter().map(|t| t.id).collect();
        // One of everything: a long name, no instrument, a fader and a pan off
        // their rest, a mute.
        let bare = app.session.ids().track();
        app.session.edit_all(vec![
            TrackCommand::Rename {
                id: ids[0],
                name: "A name too long for the header it is on".into(),
            }
            .into(),
            TrackCommand::Add {
                id: bare,
                kind: TrackKind::Midi,
                name: "Bare".into(),
            }
            .into(),
            TrackCommand::SetMute {
                id: ids[1],
                mute: true,
            }
            .into(),
            TrackCommand::SetGain {
                id: ids[1],
                db: -14.5,
            }
            .into(),
            TrackCommand::SetPan {
                id: ids[2],
                pan: 0.45,
            }
            .into(),
            TrackCommand::SetGain {
                id: ids[2],
                db: -120.0,
            }
            .into(),
            TrackCommand::SetPan {
                id: ids[3],
                pan: -1.0,
            }
            .into(),
            TrackCommand::SetWidth {
                id: ids[2],
                width: 0.4,
            }
            .into(),
            TrackCommand::SetGain {
                id: ids[3],
                db: 6.0,
            }
            .into(),
        ]);
        let mut h = Harness::builder()
            .with_size(vec2(660.0, 560.0))
            .wgpu()
            .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
        applause_studio::app::setup(&h.ctx);
        loud(&mut h, 0.9);
        h.run();
        h.snapshot(format!("headers-{name}"));
        seen.extend(h.take_snapshot_results());
    }
}
