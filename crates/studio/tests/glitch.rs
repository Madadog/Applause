//! **The glitch effect's face**: what is drawn on it changes the sound, is one
//! thing to undo, and can be seen.

mod rig;

use applause_studio_shared as _;

use applause_model::plugin::BuiltinId;
use applause_session::effects::glitch::moves::{Dest, Source};
use applause_session::effects::glitch::params::param as p;
use applause_session::effects::glitch::pattern::Pattern;
use applause_session::effects::glitch::treat::Kind;
use applause_studio::faces::glitch::Pick;
use applause_studio::theme::Theme;
use egui::{Pos2, Rect};
use egui_kittest::kittest::Queryable;

use rig::{Rig, BASS, CHORDS, DRUMS, TUNE};

fn moves(n: u32, from: Source, to: Dest, by: f32) -> [(u32, f32); 3] {
    [
        (p::source(n), f32::from(from as u8)),
        (p::dest(n), f32::from(to as u8)),
        (p::amount(n), by),
    ]
}

#[test]
fn the_slices_as_they_are_cut() {
    let mut seen = egui_kittest::SnapshotResults::new();
    let mut shoot = |name: &str, rig: &mut Rig| {
        rig.picture();
        seen.add(rig.h.try_snapshot(name));
    };
    let mut sets = vec![
        (p::DENSITY, 0.7),
        (p::weight(Kind::Gate), 0.4),
        (p::weight(Kind::Crush), 0.6),
        (p::weight(Kind::TapeStop), 0.3),
        (p::weight(Kind::Pitch), 0.5),
        (p::weight(Kind::Filter), 0.5),
        (p::PITCH, -5.0),
    ];
    sets.extend(moves(0, Source::Lfo, Dest::Chop, 0.15));
    sets.extend(moves(1, Source::Follower, Dest::Pitch, 0.2));
    sets.extend(moves(2, Source::Chance, Dest::Density, 0.2));
    let mut rig = Rig::new(DRUMS, BuiltinId::Glitch, &sets, Theme::Dark);
    rig.play(3.4);
    shoot("glitch-chance-dark", &mut rig);

    let sets = [(p::MODE, 1.0), (p::STEPS, 16.0), (p::REPEAT_PITCH, 2.0)];
    let mut sets = sets.to_vec();
    sets.extend(moves(0, Source::Lane, Dest::Tone, 0.4));
    let mut rig = Rig::new(CHORDS, BuiltinId::Glitch, &sets, Theme::Light);
    let id = rig.processor;
    rig.h.state_mut().faces.state(id).glitch.picked = Pick::Source(Source::Lane);
    rig.play(3.4);
    shoot("glitch-drawn-light", &mut rig);
}

fn state_of(rig: &Rig) -> Pattern {
    let session = &rig.h.state().session;
    let kept = session
        .document()
        .processor(rig.processor)
        .unwrap()
        .state
        .clone();
    kept.map_or_else(Pattern::default, |b| Pattern::from_bytes(&b).unwrap())
}

fn value(rig: &Rig, id: u32) -> f32 {
    let session = &rig.h.state().session;
    let plugin = session.document().processor(rig.processor).unwrap();
    let set = plugin.params.iter().find(|(p, _)| *p == id);
    let rest = || {
        let infos = applause_session::effects::glitch::params::infos();
        infos.iter().find(|i| i.id == id).unwrap().default
    };
    set.map_or_else(rest, |(_, v)| *v as f32)
}

/// Press at the first, go through the rest, and let go at the last.
fn stroke(rig: &mut Rig, through: &[Pos2]) {
    let button = |rig: &mut Rig, pos: Pos2, pressed: bool| {
        rig.h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        });
        rig.run(0.05);
    };
    rig.h.event(egui::Event::PointerMoved(through[0]));
    rig.run(0.05);
    button(rig, through[0], true);
    for at in through {
        rig.h.event(egui::Event::PointerMoved(*at));
        rig.run(0.05);
    }
    button(rig, through[through.len() - 1], false);
}

fn within(rect: Rect, x: f32, y: f32) -> Pos2 {
    rect.min + egui::vec2(rect.width() * x, rect.height() * y)
}

fn undo(rig: &mut Rig) {
    let undo = vec![applause_studio::Intent::act("edit.undo")];
    rig.h.state_mut().dispatch(undo);
    rig.run(0.05);
}

#[test]
fn a_stroke_over_the_steps_draws_them_and_is_one_thing_to_undo() {
    let mut rig = Rig::new(DRUMS, BuiltinId::Glitch, &[(p::MODE, 1.0)], Theme::Dark);
    let before = state_of(&rig);
    rig.h.get_by_label("Draw gate").click();
    rig.run(0.05);
    let steps = rig.h.get_by_label("The steps").rect();
    let at = |n: f32, y: f32| within(steps, (n + 0.5) / 16.0, y);
    stroke(&mut rig, &[at(4.0, 0.1), at(5.0, 0.1), at(7.0, 0.1)]);
    let drawn = state_of(&rig);
    for n in 4..8 {
        assert_eq!(drawn.steps[n].kind, Kind::Gate, "step {n}");
        assert!(drawn.steps[n].amount > 0.8);
    }
    assert_eq!(drawn.steps[3], before.steps[3]);
    assert_eq!(drawn.steps[8], before.steps[8]);
    undo(&mut rig);
    assert_eq!(state_of(&rig), before, "one stroke, one undo");

    // A tie, which is a click and one thing as well.
    let ties = rig.h.get_by_label("The ties").rect();
    stroke(&mut rig, &[within(ties, 7.5 / 16.0, 0.5)]);
    assert!(state_of(&rig).steps[7].tied);
    undo(&mut rig);
    assert_eq!(state_of(&rig), before);
    assert_eq!(
        value(&rig, p::MODE),
        1.0,
        "what is drawn leaves the rest alone"
    );
}

#[test]
fn the_chopping_and_the_weights_go_where_they_are_dragged() {
    let mut rig = Rig::new(DRUMS, BuiltinId::Glitch, &[], Theme::Dark);
    let line = rig.h.get_by_label("chop").rect();
    stroke(&mut rig, &[within(line, 0.5, 0.4), within(line, 0.9, 0.4)]);
    assert!(value(&rig, p::CHOP) >= 6.0, "{}", value(&rig, p::CHOP));
    undo(&mut rig);
    assert_eq!(value(&rig, p::CHOP), 3.0);

    let bar = rig.h.get_by_label("crush").rect();
    stroke(&mut rig, &[within(bar, 0.5, 0.9), within(bar, 0.5, 0.3)]);
    let weight = value(&rig, p::weight(Kind::Crush));
    assert!((weight - 0.7).abs() < 0.05, "{weight}");
    // And what was taken hold of is what the box of controls is about.
    let id = rig.processor;
    let picked = rig.h.state_mut().faces.state(id).glitch.picked;
    assert_eq!(picked, Pick::Kind(Kind::Crush));
    rig.h.get_by_label("sample rate Hz");
}

#[test]
fn a_chip_dragged_to_a_knob_moves_it() {
    let mut rig = Rig::new(DRUMS, BuiltinId::Glitch, &[], Theme::Dark);
    let chip = rig.h.get_by_label("LFO controls").rect().center();
    let knob = rig.h.get_by_label("pitch").rect().center();
    stroke(
        &mut rig,
        &[chip, chip + egui::vec2(20.0, -20.0), knob, knob],
    );
    assert_eq!(value(&rig, p::source(0)), f32::from(Source::Lfo as u8));
    assert_eq!(value(&rig, p::dest(0)), f32::from(Dest::Pitch as u8));
    assert!(value(&rig, p::amount(0)) > 0.0);
    rig.h.get_by_label("Disconnect LFO from Pitch").click();
    rig.run(0.05);
    assert_eq!(value(&rig, p::source(0)), 0.0);
    // The same from the list, for whoever does not drag.
    rig.h.get_by_label("Follower moves").click();
    rig.run(0.1);
    rig.h.get_by_label("Tone").click();
    rig.run(0.1);
    assert_eq!(value(&rig, p::dest(0)), f32::from(Dest::Tone as u8));
}

/// Both effects over the mix, some of what is on their shelves one after
/// another, four bars each and the mix as it is first. A cloud is not heard
/// under drums, so those are of the chords and the tune by themselves:
/// `TOUR=out.wav cargo test -p applause-studio --test glitch -- --ignored`
#[test]
#[ignore = "writes a WAV to listen to"]
fn a_tour_of_the_shelf() {
    use applause_model::plugin::{Patch, PluginCommand, PluginRef, PluginSlot};
    use applause_time::MusicalTime;
    let path = std::env::var("TOUR").expect("where to put it");
    let (glitch, granular) = (BuiltinId::Glitch, BuiltinId::Granular);
    let stops: &[(BuiltinId, &str, &[_])] = &[
        (glitch, "", &[]),
        (glitch, "Backwards glances", &[CHORDS, DRUMS]),
        (glitch, "Four to the floor", &[DRUMS]),
        (glitch, "Breathing chop", &[DRUMS, CHORDS]),
        (glitch, "Rewind", &[DRUMS, BASS, CHORDS, TUNE]),
        (glitch, "Falling downstairs", &[DRUMS, TUNE]),
        (glitch, "Nothing left standing", &[DRUMS, CHORDS]),
        (granular, "", &[CHORDS, TUNE]),
        (granular, "Haze", &[CHORDS, TUNE]),
        (granular, "Glass octave", &[CHORDS, TUNE]),
        (granular, "Pecking", &[CHORDS, TUNE]),
        (granular, "Halo", &[CHORDS, TUNE]),
        (granular, "Broken glass", &[CHORDS, TUNE]),
        (granular, "Only dust", &[CHORDS, TUNE]),
    ];
    let (mut l, mut r) = (Vec::new(), Vec::new());
    for (id, name, tracks) in stops {
        let mut app = applause_studio::App::mix();
        for track in *tracks {
            if *id == granular {
                let solo = applause_model::track::TrackCommand::SetSolo {
                    id: *track,
                    solo: true,
                };
                app.session.edit_all([solo.into()]);
            }
            if name.is_empty() {
                continue;
            }
            let processor = app.session.ids().processor();
            let doc = app.session.document();
            let slot = PluginSlot::Fx(doc.track(*track).unwrap().fx.len());
            let insert = PluginCommand::Insert {
                track: *track,
                slot,
                id: processor,
                plugin: PluginRef::Builtin(*id),
            };
            let shelf = applause_session::shelf::presets(*id);
            let preset = shelf.iter().find(|p| p.name == *name).expect(name);
            let patch = Patch {
                params: preset.sets.iter().map(|&(p, v)| (p, v.into())).collect(),
                state: preset.state.clone().map(Into::into),
                ..Patch::default()
            };
            let set = PluginCommand::SetPatch {
                track: *track,
                slot,
                patch,
            };
            app.session.edit_all([insert.into(), set.into()]);
        }
        let (mut a, mut b) = (app.session).bounce(MusicalTime::ZERO, MusicalTime::BEAT * 16);
        if *id == granular {
            // Those two are quiet by themselves.
            a.iter_mut().chain(&mut b).for_each(|x| *x *= 4.0);
        }
        let peak = a.iter().chain(&b).fold(0.0f32, |m, x| m.max(x.abs()));
        let sum: f32 = a.iter().chain(&b).map(|x| x * x).sum();
        let loud = 10.0 * (sum / (2 * a.len()) as f32).log10();
        let at = l.len() / 48_000;
        println!("{at:3} s  {id:?} {name}: {loud:.1} dB, peak {peak:.2}");
        l.extend(a);
        r.extend(b);
    }
    let mut out = Vec::new();
    let bytes = 4 * l.len() as u32;
    out.extend(b"RIFF");
    out.extend((36 + bytes).to_le_bytes());
    out.extend(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
    out.extend(48_000u32.to_le_bytes());
    out.extend(192_000u32.to_le_bytes());
    out.extend(b"\x04\0\x10\0data");
    out.extend(bytes.to_le_bytes());
    for x in l.iter().zip(&r).flat_map(|(l, r)| [l, r]) {
        out.extend(((x.clamp(-1.0, 1.0) * 32_767.0) as i16).to_le_bytes());
    }
    std::fs::write(path, out).unwrap();
}
