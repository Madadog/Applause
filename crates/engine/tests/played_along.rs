//! **What is played along with the song is recorded where it was played.**
//!
//! The player here is a wire: what comes out of the engine goes back in a while
//! later, as it does through a soundcard, a pair of headphones and somebody
//! with perfect timing. The song is a ramp whose value says where it is, so
//! every recorded sample says where it belongs.

/// The time this thread was given, which a busy machine does not stretch.
#[path = "../../dsp/tests/measure/clock.rs"]
mod clock;

use std::collections::VecDeque;
use std::time::Duration;

use applause_engine::*;
use applause_midi::RawMidi;
use applause_rt::alloc::{count_allocs, CountingAllocator};

#[global_allocator]
static ALLOC: CountingAllocator = CountingAllocator::system();

const SONG: NodeId = NodeId(1);
const PLAYER: NodeId = NodeId(2);
const KEYS: NodeId = NodeId(3);
const LATE: usize = 333;

fn ramp(at: u64) -> f32 {
    (at + 1) as f32 / 65_536.0
}

struct Rig {
    engine: Engine,
    handle: EngineHandle,
    cfg: Config,
    _worker: DisposalWorker,
    midi: rtrb::Producer<RawMidi>,
    /// What has come out and not gone in again yet.
    wire: VecDeque<f32>,
    /// Press a key on hearing this.
    cue: Option<f32>,
}

impl Rig {
    fn new(late: usize) -> Self {
        let cfg = Config::default();
        let (mut engine, mut handle, worker) = Engine::new(cfg);
        let (midi, rx) = rtrb::RingBuffer::new(64);
        engine.set_midi_input(Some(rx));
        handle.control(Control::Late {
            audio: late as u32,
            keys: late as u32,
        });
        Self {
            engine,
            handle,
            cfg,
            _worker: worker,
            midi,
            wire: VecDeque::from(vec![0.0; late]),
            cue: None,
        }
    }

    fn load(&mut self, region: Option<(u64, u64)>, punch: Option<(u64, u64)>) {
        let song = (0..60_000).map(ramp).collect();
        let takes = |from: u64| (from..from + 8).map(TakeId).collect();
        let mut audio = CaptureSpec::recording([0], takes(1)).monitoring(false);
        let mut keys = CaptureSpec::recording([], takes(101)).midi(true);
        if let Some((from, until)) = punch {
            audio = audio.punch(from, until);
            keys = keys.punch(from, until);
        }
        let program = ProgramBuilder::new(1)
            .node(NodeSpec::new(SONG).clips([ClipSpec::whole(Source::mono(song), 0)]))
            .node(NodeSpec::new(PLAYER).capture(audio))
            .node(NodeSpec::new(KEYS).capture(keys))
            .looping(region)
            .master(MasterPlan {
                pan_law: PanLaw::ZeroDb,
                ..MasterPlan::default()
            })
            .build()
            .unwrap();
        let cells = Cells::for_program(&program, &self.cfg, |_| false, |_| None);
        self.handle
            .publish(ProgramUpdate { program, cells })
            .ok()
            .expect("room");
        // Every fader to rest. Something is heard before it starts, and is not
        // part of it.
        if !self.wire.is_empty() {
            self.run(4_000, 50);
        }
    }

    fn run(&mut self, frames: usize, block: usize) {
        for _ in 0..frames.div_ceil(block) {
            let heard: Vec<f32> = self.wire.drain(..block.min(self.wire.len())).collect();
            // A wire shorter than a block cannot be made of blocks.
            assert_eq!(heard.len(), block);
            if self.cue.is_some_and(|c| heard.iter().any(|s| *s >= c)) {
                self.cue = None;
                let data = [0x90, 60, 100];
                let press = RawMidi {
                    frame: 0,
                    data,
                    len: 3,
                };
                self.midi.push(press).expect("room");
            }
            self.engine.write_input(&heard, 1);
            let (mut l, mut r) = (vec![0.0; block], vec![0.0; block]);
            self.engine.render(&mut l, &mut r);
            self.wire.extend(&l);
        }
    }

    fn takes(&mut self, n: usize) -> Vec<FinishedTake> {
        let mut out = Vec::new();
        for _ in 0..3_000 {
            out.extend(std::iter::from_fn(|| self.handle.pop_take()));
            if out.len() >= n {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(out.len(), n);
        out.sort_by_key(|t| t.id.0);
        out
    }
}

/// The engine fades in where it starts to play, so as not to click.
const FADE: usize = 512;

/// Every sample of it is where the song was when it was played.
fn check(take: &FinishedTake, start: u64, frames: u64) {
    assert_eq!((take.start, take.frames), (start, frames));
    in_place(take, start, FADE);
}

/// The samples past the first `faded` are the song's own, and those before it
/// rise up to them.
fn in_place(take: &FinishedTake, start: u64, faded: usize) {
    let got = take.source.channel(0);
    let step = ramp(1) - ramp(0);
    for (i, (s, at)) in got.iter().zip(start..).enumerate() {
        let right = match i < faded {
            true => *s > 0.0 && *s < ramp(at) + step * 0.1,
            false => (s - ramp(at)).abs() < step * 0.1,
        };
        assert!(right, "{s} at {i}, for {}", ramp(at));
    }
    let rising = got[..faded].windows(2).all(|w| w[1] > w[0]);
    assert!(rising, "no hole at the beginning");
}

#[test]
fn a_take_lines_up_with_the_song_up_to_where_it_was_stopped() {
    for (late, block) in [(LATE, 100), (LATE, 64), (64, 64), (4_800, 512)] {
        let mut rig = Rig::new(late);
        rig.load(None, None);
        rig.handle.control(Control::Play(true));
        rig.run(block * 60, block);
        rig.handle.control(Control::Play(false));
        rig.run(late + block, block);
        let end = block as u64 * 60;
        check(&rig.takes(1)[0], 0, end);
    }
}

#[test]
fn every_pass_round_a_loop_is_whole_and_in_place() {
    let mut rig = Rig::new(LATE);
    rig.load(Some((1_234, 4_321)), None);
    rig.handle.control(Control::Play(true));
    // The first from the top of the song, and two more round the loop.
    rig.run(4_321 + 2 * 3_087 + LATE + 100, 100);
    rig.handle.control(Control::Play(false));
    rig.run(1_000, 100);
    let takes = rig.takes(4);
    check(&takes[0], 0, 4_321);
    check(&takes[1], 1_234, 3_087);
    check(&takes[2], 1_234, 3_087);
}

/// The part of a block after the loop came round was recorded as silence.
#[test]
fn nothing_is_missing_where_a_loop_comes_round_without_any_delay_to_make_up_for() {
    let mut rig = Rig::new(0);
    rig.load(Some((1_234, 4_321)), None);
    rig.handle.control(Control::Play(true));
    for _ in 0..100 {
        rig.engine.write_input(&[0.5; 100], 1);
        rig.engine.render(&mut [0.0; 100], &mut [0.0; 100]);
    }
    rig.handle.control(Control::Play(false));
    rig.engine.render(&mut [0.0; 100], &mut [0.0; 100]);
    for take in rig.takes(3) {
        assert!(take.source.channel(0).iter().all(|s| *s == 0.5));
    }
}

#[test]
fn a_punch_is_exactly_as_long_as_it_was_asked_to_be() {
    for late in [LATE, 100] {
        let mut rig = Rig::new(late);
        rig.load(None, Some((1_234, 3_456)));
        rig.handle.control(Control::Play(true));
        rig.run(6_000, 100);
        check(&rig.takes(1)[0], 1_234, 2_222);
    }
}

#[test]
fn going_elsewhere_in_the_song_ends_a_take_there_and_begins_another() {
    let mut rig = Rig::new(LATE);
    rig.load(None, None);
    rig.handle.control(Control::Play(true));
    rig.run(2_000, 100);
    rig.handle.control(Control::Locate(20_000));
    rig.run(3_000, 100);
    rig.handle.control(Control::Play(false));
    rig.run(1_000, 100);
    let takes = rig.takes(2);
    check(&takes[0], 0, 2_000);
    check(&takes[1], 20_000, 3_000);
}

#[test]
fn a_take_after_a_count_in_begins_on_the_beat() {
    let mut rig = Rig::new(LATE);
    rig.load(None, None);
    rig.handle.control(Control::CountIn(CountIn {
        beats: 2,
        period: 1_111.0,
        accent_every: 4,
    }));
    rig.run(5_000, 100);
    rig.handle.control(Control::Play(false));
    rig.run(1_000, 100);
    let takes = rig.takes(1);
    let take = &takes[0];
    assert_eq!(take.start, 0);
    // The last click of the count is still dying away under the first samples.
    let got = take.source.channel(0);
    let step = ramp(1) - ramp(0);
    let song = |(s, at): (&f32, u64)| (s - ramp(at)).abs() < step * 0.1;
    assert!(got.iter().zip(0..).skip(2_000).all(song));
}

#[test]
fn a_key_pressed_on_hearing_something_is_recorded_where_that_was() {
    let mut rig = Rig::new(LATE);
    rig.load(None, None);
    rig.cue = Some(ramp(3_000));
    rig.handle.control(Control::Play(true));
    rig.run(6_000, 100);
    rig.handle.control(Control::Play(false));
    rig.run(1_000, 100);
    let take = std::iter::from_fn(|| rig.handle.pop_midi_take()).next();
    let take = take.expect("a pass of keys");
    assert_eq!((take.start, take.frames), (0, 6_000));
    let at = take.events[0].0;
    // Keys are heard once a block.
    assert!((2_900..=3_000).contains(&at), "{at}");
}

/// Two tabs: the engine is taken from the soundcard as its song is stopped, so
/// the end of the take never comes in.
#[test]
fn a_take_ends_at_once_when_nothing_more_will_be_rendered() {
    let mut rig = Rig::new(LATE);
    rig.load(None, None);
    rig.handle.control(Control::Play(true));
    rig.run(2_000, 100);
    rig.handle.control(Control::Play(false));
    rig.engine.drain_control();
    check(&rig.takes(1)[0], 0, 2_000 - LATE as u64);
}

#[test]
fn the_delay_does_not_change_under_a_take() {
    let mut rig = Rig::new(LATE);
    rig.load(None, None);
    rig.handle.control(Control::Play(true));
    rig.run(1_000, 100);
    rig.handle.control(Control::Late { audio: 0, keys: 0 });
    rig.run(1_000, 100);
    rig.handle.control(Control::Play(false));
    rig.run(1_000, 100);
    check(&rig.takes(1)[0], 0, 2_000);
    // And does after it.
    rig.handle.control(Control::Play(true));
    rig.run(1_000, 100);
    rig.handle.control(Control::Play(false));
    rig.engine.render(&mut [0.0; 100], &mut [0.0; 100]);
    assert_eq!(rig.takes(1)[0].frames, 1_000);
}

#[test]
fn record_switched_on_and_off_as_it_plays_counts_from_what_was_heard_then() {
    for late in [LATE, 100] {
        let mut rig = Rig::new(late);
        rig.load(None, None);
        rig.handle.control(Control::Record(false));
        rig.handle.control(Control::Play(true));
        rig.run(2_000, 100);
        rig.handle.control(Control::Record(true));
        rig.run(3_000, 100);
        rig.handle.control(Control::Record(false));
        rig.run(1_000, 100);
        let take = &rig.takes(1)[0];
        assert_eq!((take.start, take.frames), (2_000, 3_000));
        in_place(take, 2_000, 0);
    }
}

#[test]
fn it_is_said_that_a_take_is_open_until_the_last_of_it_is_in() {
    let mut rig = Rig::new(LATE);
    rig.load(None, None);
    let shared = std::sync::Arc::clone(rig.handle.shared());
    assert!(!shared.is_recording());
    rig.handle.control(Control::Play(true));
    rig.run(1_000, 100);
    assert!(shared.is_recording());
    rig.handle.control(Control::Play(false));
    rig.run(300, 100);
    assert!(shared.is_recording(), "33 samples are still to come");
    rig.run(100, 100);
    assert!(!shared.is_recording());
    // And then it comes, as soon as it has been written down.
    rig.takes(1);
}

#[test]
fn none_of_it_allocates() {
    let mut rig = Rig::new(LATE);
    rig.load(Some((1_000, 1_900)), Some((1_100, 1_850)));
    let heard = [0.5; 64];
    let (mut l, mut r) = ([0.0; 64], [0.0; 64]);
    let turns = [
        Control::Play(true),
        Control::Record(false),
        Control::Locate(500),
        Control::Record(true),
        Control::Play(false),
        Control::Late { audio: 90, keys: 0 },
        Control::Play(true),
    ];
    let (mut most, mut blocks) = (0, 0);
    for turn in turns {
        rig.handle.control(turn);
        for _ in 0..40 {
            let (_, allocs) = count_allocs(|| {
                rig.engine.write_input(&heard, 1);
                rig.engine.render(&mut l, &mut r);
            });
            most = most.max(allocs.count);
            blocks += 1;
        }
    }
    assert_eq!((most, blocks), (0, 280));
}

/// What remembering where the song has been costs an engine that records.
/// `cargo test --release -p applause-engine --test played_along -- --ignored --nocapture`
#[test]
#[ignore = "a measurement"]
fn what_it_costs() {
    for late in [0, 1_536] {
        let mut rig = Rig::new(late);
        rig.wire = VecDeque::new();
        rig.load(Some((1_000, 40_000)), None);
        rig.handle.control(Control::Play(true));
        let heard = [0.5; 64];
        let (mut l, mut r) = ([0.0; 64], [0.0; 64]);
        let mut best = Duration::MAX;
        for _ in 0..200 {
            let started = clock::now();
            for _ in 0..100 {
                rig.engine.write_input(&heard, 1);
                rig.engine.render(&mut l, &mut r);
            }
            best = best.min(started.elapsed() / 100);
            while rig.handle.pop_take().is_some() {}
        }
        println!("{late} late: {best:?} for 64 samples");
    }
}
