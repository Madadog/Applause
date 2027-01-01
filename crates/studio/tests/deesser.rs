//! **The de-esser on a voice**: the built-in singer says what is full of "s", and the
//! line in its window is dragged.

mod rig;

use applause_studio_shared as _;

use applause_model::clip::ClipCommand;
use applause_model::ids::{ClipId, NoteId, ProcessorId, TrackId};
use applause_model::note::NoteCommand;
use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
use applause_model::track::{TrackCommand, TrackKind};
use applause_session::effects::deesser::DeEsser as D;
use applause_studio::theme::Theme;
use applause_studio::{App, Intent};
use applause_time::MusicalTime;
use egui::{vec2, PointerButton};
use egui_kittest::kittest::Queryable;
use rig::Rig;

const TRACK: TrackId = TrackId(1);
const WORDS: [&str; 8] = ["she", "sells", "sea", "shells", "low", "and", "a", "round"];

/// A song of one singer, a word a beat.
fn singer() -> App {
    let mut app = App::new();
    let clip = ClipId(10);
    let s = &mut app.session;
    s.edit_all([
        TrackCommand::Add { id: TRACK, kind: TrackKind::Midi, name: "Singer".into() }.into(),
        PluginCommand::Insert {
            track: TRACK,
            slot: PluginSlot::Instrument,
            id: ProcessorId(5),
            plugin: PluginRef::Builtin(BuiltinId::Speech),
        }
        .into(),
        ClipCommand::AddMidi { track: TRACK, clip, start: MusicalTime::ZERO, len: MusicalTime::BEAT * 16 }.into(),
    ]);
    for (k, word) in WORDS.iter().enumerate() {
        let note = NoteId(20 + k as u64);
        s.edit(NoteCommand::Add {
            track: TRACK,
            clip,
            note,
            pitch: 57 + [0, 2, 4, 5, 7, 5, 4, 0][k],
            start: MusicalTime::from_beats(1.0 + k as f64),
            len: MusicalTime::from_beats(0.95),
            velocity: 0.8,
        });
        s.edit(NoteCommand::SetMark { track: TRACK, clip, note, mark: (*word).into() });
    }
    let doc = s.document().clone();
    s.ids().observe(&doc);
    app
}

/// The line with the de-esser or without, and what is high in it.
fn sung(with: bool) -> [Vec<f32>; 2] {
    let mut app = singer();
    let s = &mut app.session;
    if with {
        let plugin = PluginRef::Builtin(BuiltinId::DeEsser);
        s.edit(PluginCommand::Insert { track: TRACK, slot: PluginSlot::Fx(0), id: ProcessorId(6), plugin });
    }
    let (l, _) = s.bounce(MusicalTime::ZERO, MusicalTime::BEAT * 10);
    // Three differences leave what is high.
    let mut high = l.clone();
    for _ in 0..3 {
        high = high.windows(2).map(|w| (w[1] - w[0]) / 2.0).collect();
    }
    [l, high]
}

#[test]
fn what_is_sharp_in_a_sung_line_is_softer_and_the_rest_is_as_it_was() {
    let db = |x: &[f32]| 10.0 * (x.iter().map(|x| x * x).sum::<f32>() / x.len() as f32 + 1e-12).log10();
    let (was, is) = (sung(false), sung(true));
    let each = |of: usize| -> Vec<(f32, f32)> {
        was[of].chunks(480).zip(is[of].chunks(480)).map(|(a, b)| (db(a), db(b) - db(a))).collect()
    };
    let (all, high) = (each(0), each(1));
    // The hundredths of a second in which there is most that is high are the "s" and the
    // "sh" of it; those that are loudest are its vowels.
    let mean = |x: &[(f32, f32)], under: f32| {
        let top = x.iter().fold(f32::MIN, |m, x| m.max(x.0));
        let those: Vec<f32> = x.iter().filter(|x| x.0 > top - under).map(|x| x.1).collect();
        (those.iter().sum::<f32>() / those.len() as f32, those.len())
    };
    let (sharp, many) = mean(&high, 8.0);
    let (vowels, more) = mean(&all, 12.0);
    println!("[{sharp:.1} dB in {many}, {vowels:.2} dB in {more}");
    assert!((-9.0..-3.0).contains(&sharp) && many > 5, "{sharp} in {many}");
    assert!(vowels > -0.1 && more > 50, "{vowels} in {more}");
}

#[test]
fn the_line_is_dragged_and_it_is_one_thing_to_undo() {
    let mut rig = Rig::within(singer(), TRACK, BuiltinId::DeEsser, &[], Theme::Dark);
    rig.play(3.6);
    rig.picture();
    rig.h.snapshot("face-deesser-dark");

    let mut rig = Rig::within(singer(), TRACK, BuiltinId::DeEsser, &[], Theme::Dark);
    let value = |rig: &Rig| {
        let fx = &rig.h.state().session.document().track(TRACK).unwrap().fx[0];
        fx.params.iter().find(|(p, _)| *p == D::FROM).map(|(_, v)| *v as f32)
    };
    let from = rig.h.get_by_label("sharper than handle").rect().center();
    let to = from - vec2(0.0, 30.0);
    for (at, pressed) in [(from, true), (from - vec2(0.0, 12.0), true), (to, true), (to, false)] {
        rig.h.event(egui::Event::PointerMoved(at));
        rig.h.run_steps(1);
        if at == from || !pressed {
            let button = PointerButton::Primary;
            rig.h.event(egui::Event::PointerButton { pos: at, button, pressed, modifiers: Default::default() });
            rig.h.run_steps(1);
        }
    }
    let now = value(&rig).expect("it was set");
    assert!((3.0..9.0).contains(&now), "{now}");
    rig.h.state_mut().dispatch(vec![Intent::act("edit.undo")]);
    rig.h.run_steps(2);
    assert_eq!(value(&rig), None);
}
