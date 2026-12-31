//! **The ways a recording is resampled, wherever one is chosen**: in the
//! Preferences, on a clip, in the sampler's and the SoundFont player's windows and in
//! the menus. It is one list, and each row says in a few words what it is like.

use applause_studio_shared as _;

use applause_model::clip::Care;
use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
use applause_studio::fixture::Shape;
use applause_studio::theme::Theme;
use applause_studio::{app, App};
use applause_time::MusicalTime;
use egui::accesskit::Role;
use egui::{pos2, Modifiers, PointerButton, Pos2};
use egui_kittest::{kittest::Queryable, Harness};

type H = Harness<'static, App>;

/// The demo's audio track, with a recording on it.
const AUDIO: usize = 1;

/// Frames in which a menu has opened or closed: they fade.
const SETTLED: usize = 12;

fn window(mut a: App, theme: Theme) -> H {
    a.settings.theme = theme;
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .wgpu()
        .build_ui_state(|ui, app: &mut App| app.frame(ui), a);
    app::setup(&h.ctx);
    h.run_steps(SETTLED);
    h
}

fn demo() -> App {
    let mut a = App::demo(Shape::demo());
    a.mixer = false;
    a.view.row_h = 64.0;
    a.view.px_per_beat = 60.0;
    a
}

/// One picture is kept, and the rest are looked at when they are asked for.
fn look(h: &mut H, name: &str) {
    if std::env::var_os("LOOK").is_some() {
        h.try_snapshot(format!("look-choices-{name}")).ok();
    }
}

/// Where the clip's body is, a beat after its start: the window's rows begin 61 points
/// down and to the right of the sidebar's tabs and of the track's header.
fn on_the_clip(h: &H) -> Pos2 {
    let state = h.state();
    let clip = &state.session.document().tracks[AUDIO].audio_clips[0];
    let left = 184.0 + applause_studio::sidebar_tabs::RAIL_W;
    let top = 61.0 + applause_studio::arrange::top_h(true, true, true);
    let x = left + state.view.x_of(clip.start + MusicalTime::BEAT);
    pos2(x, top + state.view.row_h * 1.5)
}

fn right_click(h: &mut H, pos: Pos2) {
    h.hover_at(pos);
    h.run_steps(SETTLED);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button: PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    h.run_steps(SETTLED);
}

fn project(h: &H) -> Care {
    h.state().session.document().resampling
}

fn own(h: &H) -> Option<Care> {
    h.state().session.document().tracks[AUDIO].audio_clips[0].resampling
}

fn click(h: &mut H, at: Pos2) {
    h.hover_at(at);
    h.step();
    h.drag_at(at);
    h.step();
    h.drop_at(at);
    h.run_steps(SETTLED);
}

/// The clip's menu, open at the list.
fn clip_menu(h: &mut H) {
    let at = on_the_clip(h);
    right_click(h, at);
    h.get_by_label("Resampling ⏵").click();
    h.run_steps(SETTLED);
}

/// The rows that are drawn of the list, from the top down.
fn listed(h: &H) -> Vec<&'static str> {
    let place = |care: Care| {
        let row = h.query_by_role_and_label(Role::Button, care.name())?;
        Some((row.rect().top(), care.name()))
    };
    let mut rows: Vec<_> = Care::ALL.into_iter().filter_map(place).collect();
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    rows.into_iter().map(|(_, name)| name).collect()
}

const LIST: [&str; 6] = ["Vintage", "Lo-fi", "Dull", "Eco", "Good", "Best"];

#[test]
fn a_clip_is_given_a_way_of_its_own_from_its_menu() {
    let mut h = window(demo(), Theme::Dark);
    assert_eq!(own(&h), None);
    clip_menu(&mut h);
    assert_eq!(listed(&h), LIST);
    look(&mut h, "clip");
    h.get_by_role_and_label(Role::Button, "Dull").click();
    h.run_steps(SETTLED);
    assert_eq!((own(&h), project(&h)), (Some(Care::Dull), Care::Best));
    assert_eq!(listed(&h), [""; 0], "the menu is still open");

    clip_menu(&mut h);
    look(&mut h, "clip-of-its-own");
    h.get_by_label("As the project").click();
    h.run_steps(SETTLED);
    assert_eq!(own(&h), None);
}

#[test]
fn the_projects_is_chosen_in_the_preferences_and_can_be_undone() {
    for theme in [Theme::Dark, Theme::Light] {
        let mut h = window(demo(), theme);
        h.state_mut().prefs_ui.open = true;
        h.run_steps(SETTLED);
        // Below the themes, which a window this low has no room for as well.
        h.get_by_label("Resampling").scroll_to_me();
        h.run_steps(SETTLED);
        let row = h.get_by_label("Resampling").rect();
        let at = pos2(row.right() + 30.0, row.center().y);
        click(&mut h, at);
        assert_eq!(listed(&h), LIST);
        look(&mut h, &format!("preferences-{theme:?}"));
        h.get_by_role_and_label(Role::Button, "Vintage").click();
        h.run_steps(SETTLED);
        assert_eq!(project(&h), Care::Vintage);
        look(&mut h, &format!("preferences-chosen-{theme:?}"));
        h.state_mut()
            .dispatch(vec![applause_studio::Intent::act("edit.undo")]);
        h.run_steps(SETTLED);
        assert_eq!(project(&h), Care::Best);
    }
}

#[test]
fn the_menus_have_both_lists_with_the_same_words() {
    let mut h = window(demo(), Theme::Dark);
    let at = on_the_clip(&h);
    click(&mut h, at);
    for (menu, sub, row) in [
        ("Settings", "Resampling ⏵", "Project Resampling: Eco"),
        ("Clip", "Recording ⏵", "Clip Resampling: Good"),
    ] {
        h.get_by_role_and_label(Role::Button, menu).click();
        h.run_steps(SETTLED);
        h.get_by_label(sub).click();
        h.run_steps(SETTLED);
        look(&mut h, &format!("menu-{menu}"));
        h.get_by_label(row).click();
        h.run_steps(SETTLED);
    }
    assert_eq!((project(&h), own(&h)), (Care::Eco, Some(Care::Good)));
}

/// The player with a bank of its own, and its window open.
fn soundfont(dir: &std::path::Path) -> App {
    let bank = dir.join("bank.sf2");
    applause_dsp::soundfont::testing::basic(&bank).unwrap();
    let mut a = demo();
    let track = a.session.document().tracks[0].id;
    let id = a.session.ids().processor();
    a.session.edit(PluginCommand::Insert {
        track,
        slot: PluginSlot::Instrument,
        id,
        plugin: PluginRef::soundfont(&bank),
    });
    a.editors.push(id);
    a
}

#[test]
fn a_soundfonts_is_in_its_window_with_the_same_words() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = window(soundfont(dir.path()), Theme::Dark);
    let at = h.get_by_label("quality").rect().center();
    click(&mut h, at);
    assert_eq!(listed(&h), LIST);
    look(&mut h, "soundfont");
    h.get_by_role_and_label(Role::Button, "Lo-fi").click();
    h.run_steps(SETTLED);
    let doc = h.state().session.document();
    let player = doc.tracks[0].instrument.as_ref().unwrap();
    let quality = applause_dsp::soundfont::param::QUALITY;
    let set = player.params.iter().find(|(id, _)| *id == quality);
    assert_eq!(set.map(|s| s.1), Some(f64::from(Care::LoFi as u8)));
}

#[test]
fn the_samplers_is_in_its_window_with_the_same_words() {
    use applause_session::sampler::params::param as p;
    let mut a = demo();
    let track = a.session.document().tracks[0].id;
    let id = a.session.ids().processor();
    a.session.edit(PluginCommand::Insert {
        track,
        slot: PluginSlot::Instrument,
        id,
        plugin: PluginRef::Builtin(BuiltinId::Sampler),
    });
    a.editors.push(id);
    let mut h = window(a, Theme::Dark);
    let at = h
        .get_by_role_and_label(Role::Button, "quality")
        .rect()
        .center();
    click(&mut h, at);
    // That window says everything in small letters.
    let names = LIST.map(str::to_lowercase);
    let top = |name: &String| h.get_by_role_and_label(Role::Button, name).rect().top();
    let tops = names.each_ref().map(top);
    assert!(tops.is_sorted(), "{tops:?}");
    look(&mut h, "sampler");
    h.get_by_role_and_label(Role::Button, "dull").click();
    h.run_steps(SETTLED);
    let doc = h.state().session.document();
    let sampler = doc.tracks[0].instrument.as_ref().unwrap();
    let set = sampler.params.iter().find(|(id, _)| *id == p::QUALITY);
    assert_eq!(set.map(|s| s.1), Some(f64::from(Care::Dull as u8)));
}

/// One picture is kept: a clip's list, with one of its own chosen.
#[test]
fn the_list_as_it_looks() {
    let mut h = window(demo(), Theme::Dark);
    let own = applause_model::clip::ClipCommand::SetAudioResampling {
        track: h.state().session.document().tracks[AUDIO].id,
        clip: h.state().session.document().tracks[AUDIO].audio_clips[0].id,
        care: Some(Care::Dull),
    };
    h.state_mut().session.edit(own);
    clip_menu(&mut h);
    h.set_size(egui::vec2(820.0, 640.0));
    h.run_steps(SETTLED);
    h.snapshot("choices-of-a-clip");
}
