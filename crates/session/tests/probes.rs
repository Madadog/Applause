//! **Listening in on a project**, by the names a surface uses: live, rendered,
//! across a device change and a hand-over, and kept as a clip.

use applause_session_shared as _;

use applause_engine::Config;
use applause_model::clip::ClipCommand;
use applause_model::ids::{ClipId, NoteId, ProcessorId, TrackId};
use applause_model::note::NoteCommand;
use applause_model::plugin::{PluginCommand, PluginRef, PluginSlot};
use applause_model::routing::{Route, RoutingCommand};
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::{Command, TransientCommand};
use applause_plugin::BuiltinId;
use applause_session::{Player, Point, Session};
use applause_time::MusicalTime;

const SYNTH: TrackId = TrackId(1);
const BUS: TrackId = TrackId(2);
const SOURCE: ProcessorId = ProcessorId(1);
const GAIN: ProcessorId = ProcessorId(2);

/// A synth through 6 dB of cut into a bus 20 dB down, holding one note.
fn project() -> Session {
    let mut s = Session::new(Config::default());
    let insert = |slot, id, plugin| -> Command {
        PluginCommand::Insert {
            track: SYNTH,
            slot,
            id,
            plugin: PluginRef::Builtin(plugin),
        }
        .into()
    };
    let add = |id, kind, name: &str| -> Command {
        TrackCommand::Add {
            id,
            kind,
            name: name.into(),
        }
        .into()
    };
    s.edit_all([
        add(SYNTH, TrackKind::Midi, "synth"),
        add(BUS, TrackKind::Bus, "bus"),
        insert(PluginSlot::Instrument, SOURCE, BuiltinId::PolySynth),
        insert(PluginSlot::Fx(0), GAIN, BuiltinId::Gain),
        PluginCommand::SetParam {
            track: SYNTH,
            slot: PluginSlot::Fx(0),
            param: 0,
            value: -6.02,
        }
        .into(),
        TrackCommand::SetGain { id: BUS, db: -20.0 }.into(),
        RoutingCommand::SetRoute {
            id: SYNTH,
            route: Route::Track(BUS),
        }
        .into(),
        ClipCommand::AddMidi {
            track: SYNTH,
            clip: ClipId(1),
            start: MusicalTime::ZERO,
            len: MusicalTime::BEAT * 16,
        }
        .into(),
        NoteCommand::Add {
            track: SYNTH,
            clip: ClipId(1),
            note: NoteId(1),
            pitch: 57,
            start: MusicalTime::ZERO,
            len: MusicalTime::BEAT * 16,
            velocity: 0.9,
        }
        .into(),
    ]);
    s
}

const CHAIN: [Point; 5] = [
    Point::After(SYNTH, SOURCE),
    Point::After(SYNTH, GAIN),
    Point::Arriving(BUS),
    Point::Output(BUS),
    Point::Master,
];

fn play(player: &mut Player, blocks: usize) {
    let mut out = [0.0f32; 512];
    for _ in 0..blocks {
        player.play(&mut out, 2, 48_000.0);
    }
}

/// The peak of each point since the last time, and how many frames that was.
fn peaks(s: &mut Session) -> (Vec<(Point, f32)>, usize) {
    let (mut out, mut frames) = (Vec::<(Point, f32)>::new(), 0);
    s.heard(|block| {
        frames += block.frames;
        block.each(|h| {
            let peak = h.l.iter().fold(0.0f32, |m, x| m.max(x.abs()));
            match out.iter_mut().find(|(p, _)| *p == h.point) {
                Some((_, m)) => *m = m.max(peak),
                None => out.push((h.point, peak)),
            }
        });
    });
    (out, frames)
}

#[test]
fn a_surface_hears_the_chain_by_name_and_nothing_after_it_stops_asking() {
    let mut s = project();
    let (mut player, _) = s.open_device_by_hand(Config::default());
    s.transport(TransientCommand::Play);
    s.probe(&CHAIN);
    play(&mut player, 40);
    let (heard, frames) = peaks(&mut s);
    assert_eq!(frames, 40 * 256);
    let at = |p: Point| heard.iter().find(|(q, _)| *q == p).unwrap().1;
    let source = at(CHAIN[0]);
    assert!(source > 0.01, "the note plays");
    assert!(
        (at(CHAIN[1]) / source - 0.5).abs() < 0.02,
        "the gain halves"
    );
    assert!(
        at(CHAIN[3]) < at(CHAIN[2]) * 0.2,
        "and the bus turns it down"
    );

    // Said again every frame, it is not a new set of points.
    s.probe(&CHAIN);
    play(&mut player, 2);
    s.probe(&CHAIN);
    assert_eq!(peaks(&mut s).1, 512);

    s.probe(&[]);
    play(&mut player, 10);
    assert_eq!(peaks(&mut s).1, 0);
}

#[test]
fn changing_the_point_mid_play_drops_nothing() {
    let mut s = project();
    let (mut player, _) = s.open_device_by_hand(Config::default());
    s.transport(TransientCommand::Play);
    let mut clocks = Vec::new();
    for k in 0..6 {
        s.probe(&CHAIN[k % 5..k % 5 + 1]);
        play(&mut player, 3);
        // Read late every other time, so two readers are waiting.
        if k % 2 == 1 {
            s.heard(|b| clocks.push(b.clock));
        }
    }
    let want: Vec<u64> = (0..18).map(|k| k * 256).collect();
    assert_eq!(clocks, want);
}

#[test]
fn the_probes_come_back_after_a_device_change_and_go_with_the_sound() {
    let mut a = project();
    let (mut player, _) = a.open_device_by_hand(Config::default());
    a.probe(&[Point::Master]);
    play(&mut player, 1);
    assert_eq!(peaks(&mut a).1, 256);

    // A new engine, which nobody has told anything but the session.
    let (mut player, _) = a.open_device_by_hand(Config {
        sample_rate: 44_100.0,
        ..Config::default()
    });
    a.probe(&[Point::Master]);
    play(&mut player, 1);
    assert_eq!(peaks(&mut a).1, 256);

    let mut b = a.beside();
    b.probe(&[Point::Master]);
    a.hand_over(&mut b);
    assert!(a.probing().is_empty(), "the one that lost the sound stops");
    play(&mut player, 1);
    assert_eq!(peaks(&mut b).1, 256);
}

#[test]
fn rendered_points_add_up_to_the_bounce() {
    let mut s = project();
    let (from, until) = (MusicalTime::BEAT, MusicalTime::BEAT * 3);
    let (l, _) = s.bounce(from, until);
    let points = s.render_points(&[Point::MasterOut, Point::Output(BUS)], from, until);
    assert_eq!(points[0].l.len(), l.len());
    assert!(points[0].l == l, "the master is the bounce, to the bit");
    assert!(points[1].l == l, "and here the bus is all of it");
    assert_eq!(points[0].at, 24_000);
}

#[test]
fn a_sample_lands_muted_beside_its_track_and_one_undo_takes_it_away() {
    let mut s = project();
    let (from, until) = (MusicalTime::BEAT, MusicalTime::BEAT * 3);
    let before = s.document().clone();
    let (mix, _) = s.bounce(from, until);
    let mut audio = s.render_points(&[Point::After(SYNTH, GAIN)], from, until);
    let mut audio = audio.remove(0);
    // Somewhere no tick is: the clip has to start on the next one and drop
    // what came before it, or the audio would be early.
    audio.at += 1;
    let want = audio.clone();
    let (track, _) = s
        .place_sample(audio, "synth after gain", Some(SYNTH))
        .unwrap();

    let doc = s.document();
    let order: Vec<&str> = doc.tracks.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(order, ["synth", "synth after gain", "bus"]);
    let clip = &doc.track(track).unwrap().audio_clips[0];
    let start = doc.tempo.ticks_to_samples(clip.start, 48_000);
    assert!((1..14).contains(&(start - 24_000)), "{start}");
    let (again, _) = s.bounce(from, until);
    assert!(again == mix, "the mix is as it was");

    // Heard on its own it is what was sampled, where it was sampled.
    let alone = s.render_points(&[Point::Arriving(track)], from, until);
    let lead = (start - 24_001) as usize;
    let got = &alone[0].l[(start - 24_000) as usize..][..4_000];
    assert!(got == &want.l[lead..][..4_000]);

    s.undo();
    assert_eq!(*s.document(), before);
}
