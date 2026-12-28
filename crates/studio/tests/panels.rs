//! **Everything beside what it is for**: the panels' buttons on the edge each
//! opens from, and on a track's header what plays it.

use egui::{pos2, vec2, Rect};
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;

use applause_model::ids::TrackId;
use applause_model::plugin::PluginSlot;
use applause_model::track::TrackKind;
use applause_studio::app::Layout;
use applause_studio::fixture::Shape;
use applause_studio::settings::Settings;
use applause_studio::sidebar::Tab;
use applause_studio::{sidebar_tabs, App, Intent};
use applause_studio_shared as _;

/// What a test's window has around everything.
const MARGIN: f32 = 8.0;

fn sized(app: App, w: f32, h: f32) -> Harness<'static, App> {
    let mut h = Harness::builder()
        .with_size(vec2(w, h))
        .build_ui_state(|ui, app: &mut App| app.frame(ui), app);
    h.run();
    h
}

fn demo() -> Harness<'static, App> {
    let mut app = App::demo(Shape::demo());
    app.mixer = false;
    sized(app, 1280.0, 800.0)
}

fn rect(h: &Harness<'static, App>, id: egui::Id) -> Rect {
    h.ctx
        .read_response(id)
        .unwrap_or_else(|| panic!("{id:?} is not drawn"))
        .rect
}

fn click(h: &mut Harness<'static, App>, label: &str) {
    h.get_by_label(label).click();
    h.run();
}

fn first(h: &Harness<'static, App>, kind: TrackKind) -> (TrackId, String) {
    let tracks = &h.state().session.document().tracks;
    let t = tracks
        .iter()
        .find(|t| t.kind == kind)
        .expect("there is one");
    (t.id, t.name.clone())
}

#[test]
fn the_browsers_tabs_are_on_the_edge_it_opens_from_open_or_not() {
    let mut h = demo();
    let places =
        |h: &Harness<'static, App>| Tab::ALL.map(|(t, _)| rect(h, sidebar_tabs::tab_id(t)));
    let shut = places(&h);
    assert!(
        shut.iter()
            .all(|r| r.max.x <= MARGIN + sidebar_tabs::RAIL_W),
        "{shut:?}"
    );
    for ((tab, name), _) in Tab::ALL.iter().zip(shut) {
        click(&mut h, &format!("Browse {name}"));
        assert!(h.state().sidebar.open, "{name}");
        assert_eq!(h.state().sidebar.tab, *tab);
        assert_eq!(places(&h), shut, "they stay under the hand");
    }
    let (last, name) = Tab::ALL[5];
    click(&mut h, &format!("Browse {name}"));
    assert!(!h.state().sidebar.open, "the open one puts it away");
    assert_eq!(h.state().sidebar.tab, last);
}

#[test]
fn every_tab_is_there_and_apart_from_the_others_in_a_window_of_any_height() {
    for height in [1000.0, 700.0, 500.0, 420.0, 320.0] {
        let mut app = App::demo(Shape::demo());
        app.mixer = false;
        let h = sized(app, 900.0, height);
        let at = Tab::ALL.map(|(t, _)| rect(&h, sidebar_tabs::tab_id(t)));
        for pair in at.windows(2) {
            assert!(pair[0].max.y < pair[1].min.y, "{height}: {at:?}");
        }
        assert!(at[5].max.y < height - 20.0, "{height}: {at:?}");
    }
}

#[test]
fn a_tracks_header_opens_its_instrument_and_offers_one_where_there_is_none() {
    let mut h = demo();
    let (keys, name) = first(&h, TrackKind::Midi);
    let has = |h: &Harness<'static, App>| {
        let track = h.state().session.document().track(keys).unwrap();
        track.instrument.as_ref().map(|i| i.id)
    };
    let synth = has(&h).expect("it plays something");
    let button = format!("Instrument of {name}");
    click(&mut h, &button);
    assert_eq!(h.state().editors, [synth]);
    assert_eq!(h.state().driver.edit.selection.track(), Some(keys));
    h.state_mut().editors.clear();
    h.run();

    // Its menu is the mixer's for the same slot.
    h.get_by_label(&button).click_secondary();
    h.run();
    click(&mut h, "Remove");
    assert_eq!(has(&h), None);
    assert!(h.state().browsing.is_none());
    click(&mut h, &button);
    let asked = h
        .state()
        .browsing
        .as_ref()
        .expect("the list of instruments");
    assert_eq!((asked.track, asked.slot), (keys, PluginSlot::Instrument));
}

#[test]
fn a_tracks_menu_has_its_plugins_and_somewhere_to_add_another() {
    let mut h = demo();
    let (vox, name) = first(&h, TrackKind::Audio);
    let n = h.state().session.document().track(vox).unwrap().fx.len();
    h.get_by_label(&format!("Track {name}")).click_secondary();
    h.run();
    h.get_by_label("Effects ⏵").click();
    h.run();
    click(&mut h, "Add an Effect…");
    let asked = h.state().browsing.as_ref().expect("the list of effects");
    assert_eq!((asked.track, asked.slot), (vox, PluginSlot::Fx(n)));
}

#[test]
fn a_header_half_out_of_the_column_is_neither_drawn_nor_pressed_outside_it() {
    let mut h = demo();
    // The first row half under the ruler, with its switches still showing.
    h.state_mut().view.scroll_y = 40.0;
    h.run();
    let (_, name) = first(&h, TrackKind::Midi);
    let top = rect(&h, applause_studio::pane::id("header-edge")).min.y;
    let button = h.get_by_label(&format!("Instrument of {name}")).rect();
    assert!(button.min.y < top, "it is half out: {button} over {top}");
    let above = pos2(button.center().x, top - 3.0);
    h.hover_at(above);
    h.run();
    for pressed in [true, false] {
        h.input_mut().events.push(egui::Event::PointerButton {
            pos: above,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        });
        h.run();
    }
    assert!(
        h.state().editors.is_empty(),
        "pressed where it is not drawn"
    );
}

#[test]
fn the_buttons_beside_the_songs_strip_zoom() {
    let mut h = demo();
    let wide = |h: &Harness<'static, App>| h.state().view.px_per_beat;
    let was = wide(&h);
    click(&mut h, "Zoom in");
    assert!(wide(&h) > was);
    click(&mut h, "Zoom out");
    click(&mut h, "Zoom out");
    assert!(wide(&h) < was);
    h.state_mut().view.px_per_beat = 200.0;
    h.run();
    click(&mut h, "Zoom to the whole song");
    assert!(wide(&h) < 100.0);
}

#[test]
fn the_master_strip_is_in_sight_however_many_tracks_there_are() {
    for width in [700.0, 1000.0, 1600.0] {
        let mut app = App::demo(Shape {
            tracks: 40,
            ..Shape::demo()
        });
        app.mixer = true;
        let h = sized(app, width, 800.0);
        let master = h.get_by_label("Strip Master").rect();
        assert!(master.max.x <= width, "{width}: {master}");
        let strips = h.query_all_by_label_contains("Strip ");
        let shown = strips.map(|n| n.rect()).filter(|r| r.min.x < master.min.x);
        assert!(shown.count() >= 4, "{width}: and they are still beside it");
    }
}

#[test]
fn a_roll_with_nothing_selected_shows_the_last_notes_or_the_nearest() {
    let mut h = demo();
    h.state_mut().driver.edit.selection = Default::default();
    h.state_mut()
        .dispatch(vec![Intent::act("view.editor-split")]);
    h.run();
    let first = h.state().shown_targets();
    assert_eq!(first.len(), 1, "there are notes to show");
    assert!(
        h.state().piano_targets().is_empty(),
        "and none of them is chosen"
    );
    assert!(h.state().roll_height() > 0.0, "it is drawn");

    // Another clip, and then nothing: it goes on showing that one.
    let doc = h.state().session.document();
    let mut tracks = doc.tracks.iter();
    let t = tracks.rfind(|t| t.kind == TrackKind::Midi).unwrap();
    let (track, clip) = (t.id, t.clips.last().unwrap().id);
    h.state_mut().driver.edit.selection.select_clip(track, clip);
    h.run();
    h.state_mut().driver.edit.selection = Default::default();
    h.run();
    let shown = h.state().shown_targets();
    assert_eq!((shown[0].track, shown[0].clip), (track, clip));

    // A track picked is what it is about.
    h.state_mut()
        .driver
        .edit
        .selection
        .select_track(first[0].track);
    h.run();
    assert_eq!(h.state().shown_targets()[0].track, first[0].track);
}

#[test]
fn the_panels_are_as_they_were_left() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("settings.json");
    let start = || {
        let mut app = App::demo(Shape::demo());
        assert_eq!(app.keep_settings_in(file.clone(), "settings"), None);
        sized(app, 1280.0, 800.0)
    };
    let mut h = start();
    assert!(
        !h.state().mixer && !h.state().sidebar.open,
        "a first run has the arrangement"
    );
    click(&mut h, "Browse Plugins");
    h.state_mut()
        .dispatch(vec![Intent::act("view.toggle-mixer")]);
    h.run();
    // Wider by its edge.
    let edge = pos2(h.state().sidebar.width, 300.0);
    h.drag_at(edge);
    h.run();
    h.hover_at(edge + vec2(60.0, 0.0));
    h.run();
    h.drop_at(edge + vec2(60.0, 0.0));
    h.run();
    let width = h.state().sidebar.width;
    assert!(width > edge.x + 50.0, "the edge was taken hold of: {width}");

    let kept = Settings::load(&file).0.window;
    assert!(
        kept.browser && kept.mixer && kept.tab == Tab::Plugins,
        "{kept:?}"
    );
    assert!(
        (kept.browser_width.unwrap() - 300.0).abs() < 3.0,
        "{kept:?}"
    );

    let mut h = start();
    assert!(h.state().mixer && h.state().sidebar.open);
    assert_eq!(h.state().sidebar.tab, Tab::Plugins);
    assert!((h.state().sidebar.width - width).abs() < 2.0);
    assert_eq!(h.state().layout, Layout::Arrange);
    click(&mut h, "Browse Plugins");
    assert!(!Settings::load(&file).0.window.browser);
}
