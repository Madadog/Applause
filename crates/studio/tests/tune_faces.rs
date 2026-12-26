//! **The windows of the pitch corrector and the vocoder**, by hand and as
//! pictures: a track sings, the keys are pressed and the bands are drawn on.

mod rig;

use applause_studio_shared as _;

use applause_model::ids::TrackId;
use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
use applause_session::tune::params::param as t;
use applause_session::tune::vocoder::params::param as v;
use applause_studio::theme::Theme;
use applause_studio::Intent;
use egui::{vec2, Event, PointerButton, Pos2};
use egui_kittest::kittest::Queryable;

use rig::{Rig, CHORDS, TUNE};

/// Give a track a singer for an instrument, with nothing between it and the
/// last of the track's effects.
fn sings(rig: &mut Rig, track: TrackId) {
    let session = &mut rig.h.state_mut().session;
    let id = session.ids().processor();
    let slot = PluginSlot::Instrument;
    let effects = session.document().track(track).unwrap().fx.len();
    let own = applause_studio::inspector::site(session.document(), rig.processor);
    let last = usize::from(own.is_some_and(|(t, _)| t == track));
    let mut all = vec![PluginCommand::Insert {
        track,
        slot,
        id,
        plugin: PluginRef::Builtin(BuiltinId::Speech),
    }
    .into()];
    // Sings, one note at a time, a little sharp and not steady.
    use applause_session::speech::params::param as s;
    for (param, value) in [
        (s::MODE, 1.0),
        (s::VOICES, 1.0),
        (s::TUNE, 30.0),
        (s::DRIFT, 90.0),
        (s::VIBRATO, 60.0),
        (s::VIBRATO_WAIT, 0.0),
    ] {
        let set = PluginCommand::SetParam {
            track,
            slot,
            param,
            value,
        };
        all.push(set.into());
    }
    let slot = PluginSlot::Fx(0);
    all.extend((last..effects).map(|_| PluginCommand::Remove { track, slot }.into()));
    session.edit_all(all);
}

fn at(rig: &Rig, name: &str) -> Pos2 {
    rig.h.get_by_label(name).rect().center()
}

fn press(rig: &mut Rig, pos: Pos2, pressed: bool) {
    rig.h.event(Event::PointerMoved(pos));
    rig.h.step();
    rig.h.event(Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    });
    rig.h.step();
}

fn click(rig: &mut Rig, name: &str) {
    let pos = at(rig, name);
    press(rig, pos, true);
    press(rig, pos, false);
    rig.h.run_steps(2);
}

fn set(rig: &Rig, param: u32) -> Option<f64> {
    let doc = rig.h.state().session.document();
    let params = &doc.processor(rig.processor).unwrap().params;
    params.iter().find(|p| p.0 == param).map(|p| p.1)
}

fn undo(rig: &mut Rig) {
    rig.h.state_mut().dispatch(vec![Intent::act("edit.undo")]);
    rig.h.run_steps(2);
}

#[test]
fn the_two_of_them_with_somebody_singing() {
    let mut seen = egui_kittest::SnapshotResults::new();
    for theme in [Theme::Dark, Theme::Light] {
        let named = |what: &str| format!("face-{what}-{}", theme.name().to_lowercase());
        let sets = [
            (t::SPEED, 60.0),
            (t::SCALE, 11.0),
            (t::KEY, 9.0),
            (t::NOTE + 11, 1.0),
            (t::HARMONY, 7.0),
        ];
        let mut rig = Rig::new(TUNE, BuiltinId::VocalTune, &sets, theme);
        sings(&mut rig, TUNE);
        rig.play(5.0);
        rig.picture();
        seen.add(rig.h.try_snapshot(named("vocal-tune")));

        let mut sets = vec![(v::BANDS, 5.0), (v::FORMANT, 3.0)];
        sets.extend((0..12).map(|k| (v::GAIN + k, -18.0 + 1.5 * k as f32)));
        sets.extend((30..34).map(|k| (v::GAIN + k, 6.0)));
        let mut rig = Rig::new(CHORDS, BuiltinId::Vocoder, &sets, theme);
        sings(&mut rig, TUNE);
        rig.key(TUNE);
        rig.play(2.6);
        rig.picture();
        seen.add(rig.h.try_snapshot(named("vocoder")));
    }
}

#[test]
fn a_key_is_pressed_out_of_the_scale_and_in_again() {
    let sets = [(t::SCALE, 1.0)];
    let mut rig = Rig::new(TUNE, BuiltinId::VocalTune, &sets, Theme::Dark);
    click(&mut rig, "E");
    assert_eq!(set(&rig, t::NOTE + 4), Some(2.0), "it was in C major");
    click(&mut rig, "E");
    assert_eq!(set(&rig, t::NOTE + 4), Some(0.0), "and is again");
    click(&mut rig, "F#");
    assert_eq!(set(&rig, t::NOTE + 6), Some(1.0), "it was not");
    undo(&mut rig);
    assert!(matches!(set(&rig, t::NOTE + 6), None | Some(0.0)));

    // What was pressed goes when the song's own key comes.
    click(&mut rig, "Key and scale from the song");
    assert_eq!(set(&rig, t::NOTE + 4), Some(0.0));
    let song = applause_edit::harmony::of(rig.h.state().session.document());
    let key = song
        .at(applause_time::MusicalTime::ZERO)
        .key
        .expect("it has one");
    assert_eq!(set(&rig, t::KEY), Some(f64::from(key.tonic.0)));
    let scale = set(&rig, t::SCALE).unwrap() as usize;
    let (_, steps) = applause_session::tune::scale::SCALES[scale];
    assert_eq!(steps, key.mode.steps(), "{key:?}");
}

#[test]
fn a_harmony_is_put_where_it_is_dragged_and_the_last_row_turns_over() {
    let sets = [(t::HARMONY, 7.0)];
    let mut rig = Rig::new(TUNE, BuiltinId::VocalTune, &sets, Theme::Dark);
    let from = at(&rig, "Harmony voice 1");
    press(&mut rig, from, true);
    for k in 1..=8 {
        let to = from + vec2(8.0, -1.5) * k as f32;
        rig.h.event(Event::PointerMoved(to));
        rig.h.step();
    }
    press(&mut rig, from + vec2(64.0, -12.0), false);
    let (pan, level) = (
        set(&rig, t::HARMONY + t::PAN),
        set(&rig, t::HARMONY + t::LEVEL),
    );
    assert!(
        pan.unwrap() > 0.2 && level.unwrap() > 0.0,
        "{pan:?} {level:?}"
    );
    undo(&mut rig);
    assert_eq!(
        set(&rig, t::HARMONY + t::PAN),
        None,
        "one drag is one step back"
    );

    assert!(rig.h.query_by_label("carrier").is_none());
    click(&mut rig, "character: Robot");
    assert_eq!(set(&rig, t::CHARACTER), Some(2.0));
    assert!(
        rig.h.query_by_label("carrier").is_some(),
        "its page comes with it"
    );
    click(&mut rig, "Harmony page");
    assert!(rig.h.query_by_label("carrier").is_none());
}

#[test]
fn the_bands_are_drawn_on_in_one_stroke() {
    let sets = [(v::BANDS, 3.0)];
    let mut rig = Rig::new(CHORDS, BuiltinId::Vocoder, &sets, Theme::Dark);
    let rect = rig.h.get_by_label("How loud each band may be").rect();
    let from = rect.min + vec2(rect.width() * 0.02, rect.height() * 0.5);
    press(&mut rig, from, true);
    // In two great leaps: what is passed over is drawn too.
    for along in [0.5, 0.98] {
        let to = rect.min + vec2(rect.width() * along, rect.height() * 0.5);
        rig.h.event(Event::PointerMoved(to));
        rig.h.step();
    }
    press(
        &mut rig,
        rect.min + vec2(rect.width() * 0.98, rect.height() * 0.5),
        false,
    );
    let all: Vec<f64> = (0..40).filter_map(|k| set(&rig, v::GAIN + k)).collect();
    assert_eq!(all.len(), 40);
    assert!(all.iter().all(|db| (-14.0..-10.0).contains(db)), "{all:?}");
    undo(&mut rig);
    assert!((0..40).all(|k| set(&rig, v::GAIN + k).is_none()));
}

#[test]
fn the_track_a_vocoder_listens_to_is_muted_from_there() {
    let mut rig = Rig::new(CHORDS, BuiltinId::Vocoder, &[], Theme::Dark);
    let muted = |rig: &Rig| {
        let doc = rig.h.state().session.document();
        doc.track(TUNE).unwrap().mute
    };
    click(&mut rig, "Mute the side-chain's track");
    assert!(!muted(&rig), "there is none yet");
    rig.key(TUNE);
    rig.h.run_steps(2);
    click(&mut rig, "Mute the side-chain's track");
    assert!(muted(&rig));
    undo(&mut rig);
    assert!(!muted(&rig));
}
