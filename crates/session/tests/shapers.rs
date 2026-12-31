//! **Effects for notes in a song**: they come before the instrument wherever they
//! are put, what is played is what is bounced, and taking one away in the
//! middle of a note leaves nothing sounding.

use applause_session_shared as _;

use applause_engine::Config;
use applause_model::clip::ClipCommand;
use applause_model::ids::{ClipId, NoteId, ProcessorId, TrackId};
use applause_model::note::NoteCommand;
use applause_model::plugin::{PluginCommand, PluginRef, PluginSlot, ShaperId};
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::tempo::TempoCommand;
use applause_model::{Command, TransientCommand};
use applause_plugin::BuiltinId;
use applause_session::{Player, Session};
use applause_time::MusicalTime;

const TRACK: TrackId = TrackId(1);
const SYNTH: ProcessorId = ProcessorId(1);

fn insert(slot: PluginSlot, id: u64, plugin: BuiltinId) -> Command {
    PluginCommand::Insert {
        track: TRACK,
        slot,
        id: ProcessorId(id),
        plugin: PluginRef::Builtin(plugin),
    }
    .into()
}

/// A synth holding a chord for two bars.
fn song() -> Session {
    let mut s = Session::new(Config::default());
    let (start, len) = (MusicalTime::ZERO, MusicalTime::BEAT * 8);
    let clip = ClipId(1);
    let mut all = vec![
        TrackCommand::Add {
            id: TRACK,
            kind: TrackKind::Midi,
            name: "synth".into(),
        }
        .into(),
        ClipCommand::AddMidi {
            track: TRACK,
            clip,
            start,
            len,
        }
        .into(),
        insert(PluginSlot::Instrument, SYNTH.0, BuiltinId::PolySynth),
    ];
    all.extend([60, 64, 67].map(|pitch| {
        NoteCommand::Add {
            track: TRACK,
            clip,
            note: NoteId(pitch.into()),
            pitch,
            start,
            len,
            velocity: 0.7,
        }
        .into()
    }));
    s.edit_all(all);
    s
}

/// The song played on a device for so many blocks, both sides after one
/// another.
fn play(player: &mut Player, blocks: usize) -> Vec<f32> {
    let mut all = Vec::new();
    let mut out = vec![0.0f32; 512];
    for _ in 0..blocks {
        player.play(&mut out, 2, 48_000.0);
        all.extend_from_slice(&out);
    }
    all
}

fn loud(x: &[f32]) -> f32 {
    x.iter().fold(0.0, |m, x| m.max(x.abs()))
}

fn bounced(s: &mut Session) -> Vec<f32> {
    s.bounce(MusicalTime::ZERO, MusicalTime::BEAT * 4).0
}

#[test]
fn wherever_it_is_among_the_effects_it_comes_before_the_instrument() {
    let arp = BuiltinId::Shaper(ShaperId::Arpeggiator);
    let mut held = song();
    let held = bounced(&mut held);
    let mut first = song();
    first.edit_all([
        insert(PluginSlot::Fx(0), 2, arp),
        insert(PluginSlot::Fx(1), 3, BuiltinId::Gain),
    ]);
    let mut last = song();
    last.edit_all([
        insert(PluginSlot::Fx(0), 3, BuiltinId::Gain),
        insert(PluginSlot::Fx(1), 2, arp),
    ]);
    let first = bounced(&mut first);
    assert!(first == bounced(&mut last), "its place among them matters");
    assert!(first != held, "it does nothing");
}

/// How far what is played is from what is bounced, at most, with these.
fn apart(shapers: &[ShaperId]) -> f32 {
    let mut s = song();
    let effects = shapers.iter().enumerate();
    s.edit_all(effects.map(|(k, id)| {
        let id = BuiltinId::Shaper(*id);
        insert(PluginSlot::Fx(k), 2 + k as u64, id)
    }));
    // A tempo at which no step is on a sample.
    s.edit_all([TempoCommand::Set { bpm: 117.3 }.into()]);
    let cfg = *s.config();
    let bounce = bounced(&mut s);
    let (mut player, _) = s.open_device_by_hand(cfg);
    s.transport(TransientCommand::Play);
    let live = play(&mut player, 200);
    let left: Vec<f32> = live.chunks_exact(2).map(|f| f[0]).collect();
    // The track fades in where a device has only just begun, and a bounce has
    // been there all along; from then on they are the same.
    let same = |by: usize| {
        let both = left[by..].iter().zip(&bounce).skip(12_000).take(28_000);
        both.fold(0.0f32, |m, (a, b)| m.max((a - b).abs()))
    };
    (0..2048).step_by(16).map(same).fold(f32::MAX, f32::min)
}

#[test]
fn what_is_played_is_what_is_bounced() {
    use ShaperId::*;
    let off = apart(&[Arpeggiator, NoteEcho, Velocity]);
    assert!(off < 1e-3, "{off} apart");
}

#[test]
fn taken_away_or_switched_out_in_the_middle_it_leaves_nothing_sounding() {
    for remove in [true, false] {
        let mut s = song();
        s.edit_all([insert(
            PluginSlot::Fx(0),
            2,
            BuiltinId::Shaper(ShaperId::Chord),
        )]);
        let cfg = *s.config();
        let (mut player, _) = s.open_device_by_hand(cfg);
        s.transport(TransientCommand::Play);
        assert!(loud(&play(&mut player, 100)) > 0.01);
        let slot = PluginSlot::Fx(0);
        let command = match remove {
            true => PluginCommand::Remove { track: TRACK, slot },
            false => PluginCommand::SetBypass {
                track: TRACK,
                slot,
                bypass: true,
            },
        };
        s.edit_all([command.into()]);
        play(&mut player, 200);
        // On past the end of the notes, with the song still going.
        play(&mut player, 1000);
        let end = play(&mut player, 100);
        assert!(loud(&end) < 1e-4, "removed: {remove}, still {}", loud(&end));
    }
}
