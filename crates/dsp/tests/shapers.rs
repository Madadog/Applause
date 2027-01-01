//! **Effects for notes**, one by one: what comes out of each for what goes in,
//! whatever the blocks are, and that nothing is ever left sounding.

use applause_dsp_shared as _;

use applause_dsp::make;
use applause_dsp::shapers::arpeggiator::param as a;
use applause_dsp::shapers::each::{chord, echo, range, scale, velocity};
use applause_dsp::shapers::presets;
use applause_plugin::{BuiltinId, NoteEvent, Plugin, ShaperId, SongPosition};

const RATE: f64 = 48_000.0;
/// Samples in a quarter note at 120.
const BEAT: u64 = 24_000;

struct Rig {
    plugin: Box<dyn Plugin>,
    at: u64,
    playing: bool,
    /// What came out: when, and what.
    out: Vec<(u64, NoteEvent)>,
}

fn on(pitch: u8) -> NoteEvent {
    struck(pitch, 0.8)
}

fn struck(pitch: u8, velocity: f32) -> NoteEvent {
    NoteEvent::On {
        frame: 0,
        pitch,
        velocity,
        channel: 0,
    }
}

fn off(pitch: u8) -> NoteEvent {
    NoteEvent::Off {
        frame: 0,
        pitch,
        channel: 0,
    }
}

impl Rig {
    fn new(id: ShaperId, sets: &[(u32, f32)]) -> Self {
        let mut plugin = make(BuiltinId::Shaper(id));
        plugin.prepare(RATE as f32, 512);
        sets.iter().for_each(|&(id, v)| plugin.set_param(id, v));
        Self {
            plugin,
            at: 0,
            playing: true,
            out: Vec::new(),
        }
    }

    fn block(&mut self, notes: &[(u64, NoteEvent)], frames: usize, bypassed: bool) {
        let beat = self.at as f64 / BEAT as f64;
        self.plugin.set_song(&[SongPosition {
            frame: 0,
            playing: self.playing,
            recording: false,
            sample: self.at as i64,
            beat,
            tempo: 120.0,
            meter: (4, 4),
            bar: (beat / 4.0) as i32,
            bar_start: (beat / 4.0).floor() * 4.0,
            looping: None,
        }]);
        let end = self.at + frames as u64;
        let due = notes.iter().filter(|(at, _)| (self.at..end).contains(at));
        let due: Vec<_> = due
            .map(|(at, ev)| ev.on_frame((at - self.at) as u32))
            .collect();
        let mut out = Vec::with_capacity(512);
        self.plugin.shape(&due, &mut out, frames as u32, bypassed);
        assert!(out.windows(2).all(|w| w[0].frame() <= w[1].frame()));
        assert!(out.iter().all(|e| (e.frame() as usize) < frames));
        self.out
            .extend(out.iter().map(|e| (self.at + e.frame() as u64, e.on_frame(0))));
        self.at = end;
    }

    /// Play `notes` until `until`, in blocks of these lengths in turn.
    fn play(&mut self, notes: &[(u64, NoteEvent)], until: u64, blocks: &[usize]) {
        for n in blocks.iter().cycle() {
            if self.at >= until {
                return;
            }
            self.block(notes, *n, false);
        }
    }

    /// The notes that began: when, which and how hard, out of 127.
    fn begun(&self) -> Vec<(u64, u8, u8)> {
        let on = |(at, ev): &(u64, NoteEvent)| match *ev {
            NoteEvent::On {
                pitch, velocity, ..
            } => Some((*at, pitch, (velocity * 127.0).round() as u8)),
            _ => None,
        };
        self.out.iter().filter_map(on).collect()
    }

    fn pitches(&self) -> Vec<u8> {
        self.begun().iter().map(|n| n.1).collect()
    }

    /// The keys that are down when everything has been heard, as an instrument
    /// has it: one end is the end of a key.
    fn left(&self) -> Vec<u8> {
        let mut down = [false; 128];
        for (_, ev) in &self.out {
            match *ev {
                NoteEvent::On { pitch, .. } => {
                    assert!(!down[pitch as usize], "{pitch} is struck while it is down");
                    down[pitch as usize] = true;
                }
                NoteEvent::Off { pitch, .. } => down[pitch as usize] = false,
                _ => {}
            }
        }
        (0..128).filter(|k| down[*k as usize]).collect()
    }
}

/// Keys pressed at `from` and let go of at `to`.
fn held(keys: &[u8], from: u64, to: u64) -> Vec<(u64, NoteEvent)> {
    let on = keys.iter().map(|k| (from, on(*k)));
    on.chain(keys.iter().map(|k| (to, off(*k)))).collect()
}

/// `id` with `sets`, over `notes`.
fn made(id: ShaperId, sets: &[(u32, f32)], notes: &[(u64, NoteEvent)], until: u64) -> Rig {
    let mut rig = Rig::new(id, sets);
    rig.play(notes, until, &[256]);
    rig
}

#[test]
fn a_chord_held_is_played_a_note_at_a_time_on_the_grid() {
    let notes = held(&[60, 64, 67], 0, 2 * BEAT);
    let rig = made(ShaperId::Arpeggiator, &[], &notes, 3 * BEAT);
    let sixteenth = BEAT / 4;
    let want: Vec<_> = [60, 64, 67, 60, 64, 67, 60, 64]
        .into_iter()
        .zip(0..)
        .collect();
    let got: Vec<_> = rig.begun().iter().map(|n| (n.1, n.0 / sixteenth)).collect();
    assert_eq!(got, want);
    assert!(rig.begun().iter().all(|n| n.0 % sixteenth == 0));
    // For as long as the gate says: six tenths of a sixteenth.
    let ends = rig
        .out
        .iter()
        .find(|(_, e)| matches!(e, NoteEvent::Off { .. }));
    assert_eq!(ends.unwrap().0, sixteenth * 6 / 10);
    assert!(rig.left().is_empty());
}

#[test]
fn a_chord_that_is_only_just_late_begins_at_once_and_goes_on_in_time() {
    let late = 1000;
    let notes = held(&[60], BEAT + late, 2 * BEAT);
    let rig = made(ShaperId::Arpeggiator, &[], &notes, 2 * BEAT);
    let at: Vec<_> = rig.begun().iter().map(|n| n.0).collect();
    assert_eq!(at, [BEAT + late, BEAT * 5 / 4, BEAT * 6 / 4, BEAT * 7 / 4]);
    // One that is early waits for its step.
    let rig = made(
        ShaperId::Arpeggiator,
        &[],
        &held(&[60], BEAT - late, BEAT * 5 / 4),
        2 * BEAT,
    );
    assert_eq!(rig.begun().iter().map(|n| n.0).collect::<Vec<_>>(), [BEAT]);
}

#[test]
fn the_song_standing_still_the_first_key_begins_the_time() {
    let mut rig = Rig::new(ShaperId::Arpeggiator, &[(a::RATE, 6.0)]);
    rig.playing = false;
    rig.play(&held(&[60, 72], 1234, 1234 + 2 * BEAT), 4 * BEAT, &[256]);
    let at: Vec<_> = rig
        .begun()
        .iter()
        .map(|n| (n.0 as i64 - 1234, n.1))
        .collect();
    let half = BEAT as i64 / 2;
    assert_eq!(at, [(0, 60), (half, 72), (2 * half, 60), (3 * half, 72)]);
    assert!(rig.left().is_empty());
}

#[test]
fn a_rhythm_leaves_steps_out_and_swing_makes_every_other_one_late() {
    let sets = [
        (a::LENGTH, 4.0),
        (a::STEP + 1, 0.0),
        (a::STEP + 2, 50.0),
        (a::SWING, 100.0),
    ];
    let rig = made(ShaperId::Arpeggiator, &sets, &held(&[60], 0, BEAT), BEAT);
    let s = BEAT / 4;
    assert_eq!(
        rig.begun(),
        [(0, 60, 102), (2 * s, 60, 51), (3 * s + s / 2, 60, 102)]
    );
}

/// The rate turned while a chord is held: it goes on in the new time at once,
/// whichever way it was turned and however long the song has been going.
#[test]
fn another_rate_goes_on_from_where_it_is() {
    use applause_dsp::shapers::{arpeggiator::param::RATE as SPEED, SIXTEENTH};
    const QUARTER: f32 = 3.0;
    let notes = held(&[60], 0, 32 * BEAT);
    let turned = |before: f32, after: f32| {
        let mut rig = Rig::new(ShaperId::Arpeggiator, &[(SPEED, before)]);
        rig.play(&notes, 16 * BEAT, &[250]);
        rig.out.clear();
        rig.plugin.set_param(SPEED, after);
        rig.play(&notes, 20 * BEAT, &[250]);
        rig.begun().iter().map(|n| n.0 as f64 / BEAT as f64).collect::<Vec<_>>()
    };
    let fine = SIXTEENTH as f32;
    assert_eq!(turned(fine, QUARTER), [16.0, 17.0, 18.0, 19.0]);
    let quick: Vec<f64> = (64..80).map(|k| f64::from(k) / 4.0).collect();
    assert_eq!(turned(QUARTER, fine), quick);
}

#[test]
fn hold_goes_on_with_what_was_let_go_of_until_there_is_a_new_chord() {
    let mut notes = held(&[60, 64], 0, BEAT / 4);
    notes.extend(held(&[50], BEAT, BEAT + 100));
    let mut rig = Rig::new(ShaperId::Arpeggiator, &[(a::HOLD, 1.0)]);
    rig.play(&notes, BEAT * 3 / 2, &[250]);
    assert_eq!(rig.pitches(), [60, 64, 60, 64, 50, 50]);
    rig.plugin.set_param(a::HOLD, 0.0);
    rig.play(&notes, BEAT * 3, &[250]);
    assert_eq!(rig.pitches().len(), 6);
    assert!(rig.left().is_empty());
}

#[test]
fn one_key_is_a_chord() {
    let rig = made(ShaperId::Chord, &[], &held(&[60], 100, BEAT), 2 * BEAT);
    assert_eq!(
        rig.begun(),
        [(100, 60, 102), (100, 64, 102), (100, 67, 102)]
    );
    assert!(rig.left().is_empty());
}

#[test]
fn in_a_key_the_chord_is_the_one_that_belongs_there() {
    let sets = [
        (chord::COUNTS, 1.0),
        (chord::NOTE, 2.0),
        (chord::NOTE + 1, 4.0),
    ];
    let mut notes = held(&[60], 0, 100);
    notes.extend(held(&[62], 1000, 1100));
    notes.extend(held(&[71], 2000, 2100));
    let rig = made(ShaperId::Chord, &sets, &notes, 3000);
    // C major, D minor, B diminished.
    assert_eq!(rig.pitches(), [60, 64, 67, 62, 65, 69, 71, 74, 77]);
}

#[test]
fn a_strum_is_spread_over_the_strings_and_ends_as_it_began() {
    let sets = [(chord::STRUM, 100.0), (chord::WAY, 1.0)];
    let rig = made(ShaperId::Chord, &sets, &held(&[60], 0, 1000), BEAT);
    let half = 2400;
    assert_eq!(
        rig.begun(),
        [(0, 67, 102), (half, 64, 102), (2 * half, 60, 102)]
    );
    let ends = rig
        .out
        .iter()
        .filter(|(_, e)| matches!(e, NoteEvent::Off { .. }));
    let ends: Vec<_> = ends.map(|e| e.0).collect();
    assert_eq!(ends, [1000, 1000 + half, 1000 + 2 * half]);
}

#[test]
fn two_chords_with_a_note_in_common_end_when_both_have() {
    // C and G: the first has a G in it.
    let mut notes = held(&[60], 0, 5000);
    notes.extend(held(&[67], 1000, 9000));
    notes.sort_by_key(|n| n.0);
    let rig = made(ShaperId::Chord, &[], &notes, BEAT);
    assert!(rig.left().is_empty());
    let last = rig
        .out
        .iter()
        .rev()
        .find(|(_, e)| matches!(e, NoteEvent::Off { pitch: 67, .. }));
    assert_eq!(last.unwrap().0, 9000);
}

#[test]
fn a_note_that_is_not_in_the_scale_goes_to_one_that_is() {
    let run = |others: f32, steps: f32| {
        let sets = [(scale::OTHERS, others), (scale::STEPS, steps)];
        let mut notes = held(&[60], 0, 100);
        notes.extend(held(&[61], 1000, 1100));
        made(ShaperId::Scale, &sets, &notes, 2000).pitches()
    };
    assert_eq!(run(1.0, 0.0), [60, 62]);
    assert_eq!(run(2.0, 0.0), [60, 60]);
    assert_eq!(run(3.0, 0.0), [60]);
    assert_eq!(run(1.0, 2.0), [64, 65]);
}

#[test]
fn an_echo_comes_again_fainter_and_higher() {
    let sets = [
        (echo::RATE, 3.0),
        (echo::TIMES, 2.0),
        (echo::FADE, 50.0),
        (echo::STEP, 12.0),
    ];
    let rig = made(ShaperId::NoteEcho, &sets, &held(&[60], 0, 30_000), 5 * BEAT);
    assert_eq!(
        rig.begun(),
        [(0, 60, 102), (BEAT, 72, 51), (2 * BEAT, 84, 25)]
    );
    assert!(rig.left().is_empty());
}

#[test]
fn a_velocity_is_bent_and_fixed_and_a_chance_is_the_same_every_time() {
    let fixed = [(velocity::SOFTEST, 90.0), (velocity::HARDEST, 90.0)];
    let rig = made(
        ShaperId::Velocity,
        &fixed,
        &[(0, struck(60, 0.1)), (9, struck(61, 1.0))],
        512,
    );
    assert_eq!(rig.begun(), [(0, 60, 90), (9, 61, 90)]);

    let half = [
        (velocity::CHANCE, 50.0),
        (velocity::SPREAD, 40.0),
        (velocity::LATE, 30.0),
    ];
    let notes: Vec<_> = (0..64)
        .flat_map(|k| held(&[60], k * 6000, k * 6000 + 3000))
        .collect();
    let once = made(ShaperId::Velocity, &half, &notes, 64 * 6000 + 9000);
    let again = made(ShaperId::Velocity, &half, &notes, 64 * 6000 + 9000);
    assert_eq!(once.begun(), again.begun());
    assert!(
        (20..45).contains(&once.begun().len()),
        "{}",
        once.begun().len()
    );
    assert!(once.left().is_empty());
}

#[test]
fn a_range_lets_by_what_is_in_it() {
    let run = |sets: &[(u32, f32)]| {
        let notes = [
            (0, struck(40, 0.9)),
            (1, struck(62, 0.9)),
            (2, struck(62, 0.2)),
        ];
        made(ShaperId::KeyRange, sets, &notes, 512).pitches()
    };
    assert_eq!(run(&[(range::LOWEST, 60.0)]), [62, 62]);
    assert_eq!(
        run(&[(range::SOFTEST, 64.0), (range::TRANSPOSE, -12.0)]),
        [28, 50]
    );
    let folded = [
        (range::LOWEST, 60.0),
        (range::HIGHEST, 71.0),
        (range::OTHERS, 1.0),
    ];
    assert_eq!(run(&folded), [64, 62, 62]);
}

/// A part with everything in it: chords, notes one on another, and some that
/// are begun again while they are down.
fn part() -> Vec<(u64, NoteEvent)> {
    let mut notes = Vec::new();
    let mut seed = 7u64;
    let mut any = |n: u64| {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) % n
    };
    for _ in 0..160 {
        let (from, long) = (any(8 * BEAT), 50 + any(BEAT));
        let pitch = 36 + any(48) as u8;
        notes.push((from, struck(pitch, 0.1 + any(90) as f32 / 100.0)));
        notes.push((from + long, off(pitch)));
    }
    notes.push((
        3000,
        NoteEvent::Cc {
            frame: 0,
            controller: 1,
            value: 9,
            channel: 0,
        },
    ));
    notes.sort_by_key(|n| n.0);
    notes
}

#[test]
fn with_every_preset_it_is_the_same_in_any_blocks_and_everything_ends() {
    let part = part();
    for id in ShaperId::ALL {
        for preset in presets(id) {
            let run = |blocks: &[usize]| {
                let mut rig = Rig::new(id, &preset.sets);
                rig.play(&part, 34 * BEAT, blocks);
                rig
            };
            let (even, odd) = (run(&[512]), run(&[64, 1, 333, 480, 17]));
            let name = format!("{}, {}", id.name(), preset.name);
            assert!(!even.out.is_empty(), "{name} plays nothing");
            assert_eq!(even.out, odd.out, "{name} goes by the blocks");
            assert!(even.left().is_empty(), "{name} leaves {:?}", even.left());
            assert!(odd.left().is_empty(), "{name} leaves {:?}", odd.left());
            let through = |e: &&(u64, NoteEvent)| matches!(e.1, NoteEvent::Cc { .. });
            assert_eq!(even.out.iter().filter(through).count(), 1, "{name}");
        }
    }
}

#[test]
fn switched_out_it_lets_go_of_what_it_made_and_lets_the_rest_by() {
    for id in ShaperId::ALL {
        let mut rig = Rig::new(id, &[]);
        rig.block(&[(0, on(60)), (1, on(64))], 256, false);
        rig.block(&[(300, on(67))], 256, true);
        assert_eq!(rig.left(), [67], "{}", id.name());
        rig.block(&[(600, off(60)), (601, off(64)), (602, off(67))], 256, true);
        assert!(rig.left().is_empty(), "{}", id.name());
        // Back in with a key down, which it lets go of like any other.
        rig.block(&[(800, on(50))], 256, true);
        rig.block(&[(1100, off(50))], 256, false);
        rig.play(&[], BEAT, &[256]);
        assert!(rig.left().is_empty(), "{}", id.name());
    }
}

#[test]
fn what_is_drawn_on_a_note_goes_to_all_that_is_made_of_it() {
    use applause_plugin::NoteExpr;
    let bend = NoteEvent::Expression {
        frame: 0,
        pitch: 60,
        which: NoteExpr::Tuning,
        value: 0.5,
    };
    let rig = made(ShaperId::Chord, &[], &[(0, on(60)), (50, bend)], 512);
    let bent = rig.out.iter().filter_map(|(_, e)| match e {
        NoteEvent::Expression { pitch, .. } => Some(*pitch),
        _ => None,
    });
    assert_eq!(bent.collect::<Vec<_>>(), [60, 64, 67]);
}

#[test]
fn one_after_another_they_are_the_same_in_any_blocks_too() {
    let run = |blocks: &[usize]| {
        let mut first = Rig::new(ShaperId::Arpeggiator, &[]);
        first.play(&held(&[60, 64, 67], 0, 7 * BEAT), 8 * BEAT, blocks);
        let mut second = Rig::new(ShaperId::NoteEcho, &[]);
        second.play(&first.out, 12 * BEAT, blocks);
        second.out
    };
    assert_eq!(run(&[256]), run(&[1024]));
    assert_eq!(run(&[256]), run(&[333, 1, 64]));
}

/// A chord in just intonation stays in it, however it is broken up.
#[test]
fn an_arpeggio_keeps_what_its_keys_are_off() {
    use applause_plugin::NoteExpr;
    let third = NoteEvent::Expression {
        frame: 0,
        pitch: 64,
        which: NoteExpr::Tuning,
        value: -0.14,
    };
    let notes = [(0, on(60)), (0, on(64)), (0, third), (2 * BEAT, off(60)), (2 * BEAT, off(64))];
    let rig = made(ShaperId::Arpeggiator, &[], &notes, 3 * BEAT);
    let struck = rig.pitches().iter().filter(|p| **p == 64).count();
    let told: Vec<_> = (rig.out.iter())
        .filter_map(|(_, e)| match e {
            NoteEvent::Expression { pitch, value, .. } => Some((*pitch, *value)),
            _ => None,
        })
        .collect();
    assert!(struck > 1);
    assert_eq!(told, vec![(64, -0.14); struck]);
}
