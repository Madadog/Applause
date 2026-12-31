//! **A split on a track, heard**: that what is on a part works on that part, that
//! it is in time, and that it is saved, undone, frozen and listened to like
//! anything else.

use applause_session_shared as _;

use applause_engine::Config;
use applause_model::automation::{AutomationCommand, AutomationTarget};
use applause_model::clip::{AudioSource, ClipCommand};
use applause_model::ids::{ClipId, LaneId, ProcessorId, TrackId};
use applause_model::plugin::{PluginCommand, PluginRef, PluginSlot};
use applause_model::split::Within;
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::Command;
use applause_plugin::{BuiltinId, Scale};
use applause_session::effects::split::{param, Field, Split, Way};
use applause_session::{Point, Session};
use applause_time::MusicalTime;

const T: TrackId = TrackId(1);
const END: MusicalTime = MusicalTime(MusicalTime::BEAT.0 * 2);
const SPLIT: ProcessorId = ProcessorId(10);

fn insert(track: TrackId, at: usize, id: u64, plugin: BuiltinId) -> Command {
    PluginCommand::Insert {
        track,
        slot: PluginSlot::Fx(at),
        id: ProcessorId(id),
        plugin: PluginRef::Builtin(plugin),
    }
    .into()
}

fn set(track: TrackId, at: usize, param: u32, value: f64) -> Command {
    PluginCommand::SetParam { track, slot: PluginSlot::Fx(at), param, value }.into()
}

fn place(track: TrackId, from: usize, part: u8) -> Command {
    let within = Some(Within { split: SPLIT, part });
    PluginCommand::PlaceFx { track, from, within, to: usize::MAX }.into()
}

/// A track with something of every frequency, not the same left and right.
fn track(s: &mut Session, id: u64) {
    let mut x = 7u32;
    let mut noise = || {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (x >> 8) as f32 / (1 << 23) as f32 * 0.2 - 0.2
    };
    let l: Vec<f32> = (0..48_000).map(|_| noise()).collect();
    let r = l.iter().map(|l| 0.6 * l + 0.4 * noise()).collect();
    s.adopt_take(id, vec![l, r]);
    let (track, source) = (TrackId(id), AudioSource::Take(id));
    s.edit_all([
        Command::from(TrackCommand::Add { id: track, kind: TrackKind::Audio, name: "a".into() }),
        ClipCommand::AddAudio {
            track,
            clip: ClipId(100 + id),
            source,
            start: MusicalTime::ZERO,
            len: END,
            offset_samples: 0,
        }
        .into(),
    ]);
}

fn song(way: Way, more: impl IntoIterator<Item = Command>) -> Session {
    let mut s = Session::new(Config::default());
    track(&mut s, 1);
    s.edit_all([insert(T, 0, 10, BuiltinId::Split), set(T, 0, Split::WAY, f64::from(way as u8))]);
    s.edit_all(more);
    s
}

fn bounce(s: &mut Session) -> [Vec<f32>; 2] {
    let (l, r) = s.bounce(MusicalTime::ZERO, END);
    assert!(l.iter().any(|x| x.abs() > 0.05));
    [l, r]
}

/// The furthest apart they are at any sample.
fn off(a: &[Vec<f32>; 2], b: &[Vec<f32>; 2]) -> f32 {
    assert_eq!(a[0].len(), b[0].len());
    let both = a.iter().flatten().zip(b.iter().flatten());
    both.map(|(a, b)| (a - b).abs()).fold(0.0, f32::max)
}

fn plain() -> [Vec<f32>; 2] {
    let mut s = Session::new(Config::default());
    track(&mut s, 1);
    bounce(&mut s)
}

#[test]
fn what_is_on_the_sides_leaves_the_middle_alone() {
    let was = plain();
    // Nothing on it, and then something that does nothing, which is another way
    // through the engine.
    assert!(off(&bounce(&mut song(Way::MidSide, [])), &was) < 1e-6);
    let on = || [insert(T, 1, 11, BuiltinId::Gain), place(T, 1, 1)];
    assert!(off(&bounce(&mut song(Way::MidSide, on())), &was) < 1e-6);
    // Six decibels off the sides.
    let quieter = on().into_iter().chain([set(T, 1, 0, -6.0206)]);
    let is = bounce(&mut song(Way::MidSide, quieter));
    let mid = |x: &[Vec<f32>; 2], k: usize| x[0][k] + x[1][k];
    let side = |x: &[Vec<f32>; 2], k: usize| x[0][k] - x[1][k];
    for k in (2_000..40_000).step_by(37) {
        assert!((mid(&is, k) - mid(&was, k)).abs() < 1e-5);
        assert!((side(&is, k) - side(&was, k) * 0.5).abs() < 1e-5);
    }
}

/// One that is late on one band: the other waits for it, and so does the track
/// beside.
#[test]
fn a_late_effect_on_one_band_leaves_the_bands_and_the_song_in_time() {
    let song = |limited: bool| {
        let mut s = song(Way::Three, []);
        track(&mut s, 2);
        if limited {
            s.edit_all([insert(T, 1, 11, BuiltinId::Limiter), place(T, 1, 2)]);
        }
        s
    };
    let (mut one, mut two) = (song(false), song(true));
    let apart = off(&bounce(&mut one), &bounce(&mut two));
    // The limiter is let be under its ceiling, and these are.
    assert!(apart < 1e-5, "{apart}");
}

#[test]
fn a_split_in_a_split_and_on_the_master() {
    let mut s = Session::new(Config::default());
    track(&mut s, 1);
    let m = TrackId::MASTER;
    s.edit_all([
        insert(m, 0, 10, BuiltinId::Split),
        set(m, 0, Split::WAY, f64::from(Way::MidSide as u8)),
        insert(m, 1, 20, BuiltinId::Split),
        place(m, 1, 0),
        insert(m, 2, 21, BuiltinId::Gain),
        PluginCommand::PlaceFx {
            track: m,
            from: 2,
            within: Some(Within { split: ProcessorId(20), part: 1 }),
            to: 0,
        }
        .into(),
        set(m, 2, 0, -60.0),
    ]);
    let fx = &s.document().master.strip.fx;
    assert_eq!(fx.iter().map(|p| p.id.0).collect::<Vec<_>>(), [10, 20, 21]);
    let (was, is) = (plain(), bounce(&mut s));
    // The top of the middle is gone: how much two samples beside one another
    // differ says how much top there is.
    let rough = |x: &[Vec<f32>; 2], sign: f32| -> f32 {
        let one: Vec<f32> = x[0].iter().zip(&x[1]).map(|(l, r)| l + sign * r).collect();
        one.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum::<f32>()
    };
    assert!(rough(&is, 1.0) < 0.01 * rough(&was, 1.0));
    assert!((rough(&is, -1.0) / rough(&was, -1.0) - 1.0).abs() < 1e-3);
}

#[test]
fn it_is_saved_undone_and_automated() {
    let level = param(1, Field::Level);
    let mut s = song(Way::Two, [insert(T, 1, 11, BuiltinId::Saturator)]);
    let before = bounce(&mut s);
    s.edit_all([place(T, 1, 0)]);
    let inside = bounce(&mut s);
    assert!(off(&before, &inside) > 0.01, "only the low band is driven now");
    s.undo();
    assert_eq!(s.document().track(T).unwrap().fx[1].within, None);
    assert_eq!(off(&bounce(&mut s), &before), 0.0);
    s.redo();
    s.edit_all([Command::from(AutomationCommand::AddLane {
        track: T,
        lane: LaneId(5),
        target: AutomationTarget::PluginParam { processor: SPLIT, param: level },
        default: -24.0,
        scale: Some(Scale::new(-24.0, 24.0)),
    })]);
    let there = s.document().clone();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.applause");
    let sound = bounce(&mut s);
    s.save(&path).unwrap();
    let mut again = Session::new(Config::default());
    again.open(&path, &dir.path().join("work")).unwrap();
    assert_eq!(again.document().track(T).unwrap().fx, there.track(T).unwrap().fx);
    assert!(off(&bounce(&mut again), &sound) < 1e-6);
    // Away with the split, and what was in it, and the lane.
    s.edit(PluginCommand::Remove { track: T, slot: PluginSlot::Fx(0) });
    let t = s.document().track(T).unwrap();
    assert!(t.fx.is_empty() && t.lanes.is_empty());
    s.undo();
    let (t, was) = (s.document().track(T).unwrap(), there.track(T).unwrap());
    assert_eq!((&t.fx, &t.lanes), (&was.fx, &was.lanes));
}

#[test]
fn a_frozen_track_sounds_the_same() {
    let on = [insert(T, 1, 11, BuiltinId::Limiter), place(T, 1, 1), insert(T, 2, 12, BuiltinId::Eq)];
    let mut s = song(Way::Four, on);
    let was = bounce(&mut s);
    s.freeze(T).unwrap();
    assert!(s.document().track(T).unwrap().fx.iter().all(|p| p.bypass));
    let is = bounce(&mut s);
    assert!(off(&was, &is) < 1e-4, "{}", off(&was, &is));
}

#[test]
fn a_part_can_be_listened_to() {
    let mut s = song(Way::MidSide, [insert(T, 1, 11, BuiltinId::Gain), place(T, 1, 1)]);
    let points = [Point::Input(T), Point::Part(T, SPLIT, 1), Point::Part(T, SPLIT, 0)];
    let heard = s.render_points(&points, MusicalTime::ZERO, END);
    let [whole, sides, middle] = &heard[..] else { panic!() };
    for k in (0..40_000).step_by(101) {
        let want = (whole.l[k] - whole.r[k]) * 0.5;
        assert!((sides.l[k] - want).abs() < 1e-6 && sides.l[k] == sides.r[k]);
    }
    assert!(middle.l.iter().all(|x| *x == 0.0), "nothing is on it, so nobody took it in hand");
}

#[test]
fn an_oversampled_effect_on_a_part_keeps_the_parts_together() {
    let on = [insert(T, 1, 11, BuiltinId::Gain), place(T, 1, 1)];
    let over = |s: &mut Session, only_exporting| {
        let (track, slot) = (T, PluginSlot::Fx(1));
        s.edit(PluginCommand::SetOversampling { track, slot, times: 4, only_exporting })
    };
    // Exact but for the filters of the oversampling, which roll off at the top.
    let was = bounce(&mut song(Way::Two, on.clone()));
    for only_exporting in [false, true] {
        let mut s = song(Way::Two, on.clone());
        over(&mut s, only_exporting);
        let is = bounce(&mut s);
        assert!(is != was, "it is oversampled");
        // Smoothed over a few samples, so that the very top does not count.
        let smooth = |x: &[Vec<f32>; 2]| {
            let over = |x: &Vec<f32>| x.windows(8).map(|w| w.iter().sum::<f32>() / 8.0).collect();
            [over(&x[0]), over(&x[1])]
        };
        let off = off(&smooth(&is), &smooth(&was));
        assert!(off < 0.01, "{off}");
        // The sound of it is the same frozen, and in time.
        s.freeze(T).unwrap();
        let frozen = bounce(&mut s);
        let from = 200;
        let end = |x: &[Vec<f32>; 2]| x.each_ref().map(|x| x[from..40_000].to_vec());
        let off = self::off(&end(&frozen), &end(&is));
        assert!(off < 1e-3, "frozen: {off}");
    }
    // The split itself is not.
    let mut s = song(Way::Two, on);
    let (track, slot, times) = (T, PluginSlot::Fx(0), 4);
    let said = s.edit(PluginCommand::SetOversampling { track, slot, times, only_exporting: false });
    assert!(said.iter().any(applause_model::Event::is_rejection));
}
