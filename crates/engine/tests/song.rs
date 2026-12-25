//! **What a processor is told of where the song is.**
//!
//! The claim worth testing is that it is true of the audio: a processor behind
//! others with latency is handed what was played a moment ago, and has to be
//! told so. So the song here is silence with a click at each of a list of
//! places, and the processor under test checks that every click it hears is
//! where it was told the song is.

use std::sync::{Arc, Mutex};

use applause_engine::*;
use applause_rt::alloc::{count_allocs, CountingAllocator};

#[global_allocator]
static ALLOC: CountingAllocator = CountingAllocator::system();

const BLOCK: usize = 128;
const CLICKS: [usize; 9] = [0, 700, 1_911, 2_300, 4_000, 4_001, 5_555, 7_177, 9_000];

/// What an [`Ear`] noticed, a block at a time: the positions it was told, and
/// how far into the block each click came.
#[derive(Default)]
struct Heard {
    told: Vec<Vec<SongPosition>>,
    clicks: Vec<(usize, u32)>,
}

impl Heard {
    /// The song's sample at each click heard.
    fn click_positions(&self) -> Vec<i64> {
        let at = |&(block, frame): &(usize, u32)| {
            let told = &self.told[block];
            let from = told.iter().rfind(|p| p.frame <= frame).unwrap();
            from.after(frame - from.frame, 48_000.0).sample
        };
        self.clicks.iter().map(at).collect()
    }
}

struct Ear(Arc<Mutex<Heard>>);

impl Plugin for Ear {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }
    fn name(&self) -> &str {
        "ear"
    }
    fn prepare(&mut self, _sr: f32, _b: usize) {}
    fn follows_song(&self) -> bool {
        true
    }
    fn set_song(&mut self, song: &[SongPosition]) {
        assert_eq!(song[0].frame, 0, "a block starts with a position");
        assert!(song.windows(2).all(|w| w[0].frame < w[1].frame));
        self.0.lock().unwrap().told.push(song.to_vec());
    }
    fn process(&mut self, l: &mut [f32], _r: &mut [f32], _n: &[NoteEvent]) {
        let mut h = self.0.lock().unwrap();
        let block = h.told.len() - 1;
        for (f, _) in l.iter().enumerate().filter(|(_, x)| x.abs() > 1e-9) {
            h.clicks.push((block, f as u32));
        }
    }
}

/// Late by `0.len()` samples, and says so.
struct Late(std::collections::VecDeque<(f32, f32)>);

impl Late {
    fn by(n: usize) -> Self {
        Self(std::iter::repeat_n((0.0, 0.0), n).collect())
    }
}

impl Plugin for Late {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }
    fn name(&self) -> &str {
        "late"
    }
    fn prepare(&mut self, _sr: f32, _b: usize) {}
    fn set_song(&mut self, _: &[SongPosition]) {
        panic!("it never asked");
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _n: &[NoteEvent]) {
        for (l, r) in l.iter_mut().zip(r) {
            self.0.push_back((*l, *r));
            (*l, *r) = self.0.pop_front().unwrap();
        }
    }
}

fn clicks() -> Arc<Source> {
    let mut x = vec![0.0; 10_000];
    for at in CLICKS {
        x[at] = 1.0;
    }
    Source::stereo(x.clone(), x)
}

/// 120 in four, then from sample 5,000 a tempo of 90 and from 6,000 in 6/8.
fn map() -> SongMap {
    let s = |start, beat, tempo, meter, bar, bar_start| SongStretch {
        start,
        beat,
        tempo,
        meter,
        bar,
        bar_start,
    };
    let second = 5_000.0 / 24_000.0;
    let third = second + 1_000.0 / 32_000.0;
    SongMap::new(
        48_000,
        1920,
        vec![
            s(0, 0.0, 120.0, (4, 4), 0, 0.0),
            s(5_000, second, 90.0, (4, 4), 0, 0.0),
            s(6_000, third, 90.0, (6, 8), 1, third),
        ],
    )
}

/// A track with the clicks on it, through `inserts` of these latencies and an
/// ear, and what the ear heard. With `bus`, the ear is on a bus the track runs
/// into beside another that is `bus` samples late.
fn listen(
    inserts: &[u32],
    bus: Option<u32>,
    looping: Option<(u64, u64)>,
) -> (Engine, EngineHandle, Arc<Mutex<Heard>>) {
    let cfg = Config {
        sample_rate: 48_000.0,
        max_block: BLOCK,
        ..Config::default()
    };
    let (engine, mut handle, _worker) = Engine::new(cfg);
    let ear = ProcId(100);
    let mut late: Vec<(ProcId, u32)> = Vec::new();
    for (i, &n) in inserts.iter().enumerate() {
        late.push((ProcId(i as u64), n));
    }
    let mut track = NodeSpec::new(NodeId(1)).clips(vec![ClipSpec::new(clicks(), 0, 10_000)]);
    let mut chain: Vec<ProcId> = late.iter().map(|p| p.0).collect();
    let mut b = ProgramBuilder::new(1);
    b.song(map()).looping(looping);
    match bus {
        None => chain.push(ear),
        Some(n) => {
            late.push((ProcId(50), n));
            track = track.into_node(NodeId(3));
            b.node(
                NodeSpec::new(NodeId(2))
                    .chain([ProcId(50)])
                    .into_node(NodeId(3)),
            );
            b.node(NodeSpec::new(NodeId(3)).chain([ear]));
        }
    }
    b.node(track.chain(chain));
    for &(id, n) in &late {
        b.proc(ProcSpec::new(id).latency(n));
    }
    b.proc(ProcSpec::new(ear));
    let program = b.build().unwrap();

    let heard = Arc::new(Mutex::new(Heard::default()));
    let cells = Cells::for_program(
        &program,
        &cfg,
        |_| false,
        |id| match late.iter().find(|p| p.0 == id) {
            Some(&(_, n)) => Some(Box::new(Late::by(n as usize))),
            None => Some(Box::new(Ear(Arc::clone(&heard)))),
        },
    );
    assert!(handle.publish(ProgramUpdate { program, cells }).is_ok());
    (engine, handle, heard)
}

fn run(engine: &mut Engine, blocks: usize) {
    let (mut l, mut r) = ([0.0; BLOCK], [0.0; BLOCK]);
    for _ in 0..blocks {
        engine.render(&mut l, &mut r);
    }
}

fn places() -> Vec<i64> {
    CLICKS.iter().map(|&c| c as i64).collect()
}

#[test]
fn a_processor_is_told_where_the_audio_it_hears_is_in_the_song() {
    // Alone; behind latency of its own chain, more and less than a block and
    // not a whole number of them; and on a bus that waits for a slower branch.
    for (inserts, bus) in [
        (&[][..], None),
        (&[37], None),
        (&[200, 301], None),
        (&[], Some(450)),
        (&[100], Some(450)),
        (&[450], Some(100)),
    ] {
        let (mut engine, _handle, heard) = listen(inserts, bus, None);
        engine.set_playing(true);
        run(&mut engine, 90);
        let heard = heard.lock().unwrap();
        assert_eq!(heard.click_positions(), places(), "{inserts:?} {bus:?}");
    }
}

#[test]
fn round_a_loop_the_end_of_the_last_pass_is_still_the_end_of_it() {
    let (from, to) = (1_900, 4_010);
    for late in [0, 37, 200, 600] {
        let (mut engine, _handle, heard) = listen(&[late], None, Some((from, to)));
        engine.set_playing(true);
        run(&mut engine, 80);
        let heard = heard.lock().unwrap();
        let mut want = vec![0, 700];
        while want.len() < heard.clicks.len() {
            want.extend([1_911, 2_300, 4_000, 4_001]);
        }
        want.truncate(heard.clicks.len());
        assert!(want.len() > 10, "it went round a few times");
        assert_eq!(heard.click_positions(), want, "{late} samples late");
        assert!(heard.told.iter().flatten().all(|p| {
            let l = p.looping.expect("looping is on");
            (l.start, l.end) == (from, to) && l.start_beat < l.end_beat
        }));
    }
}

#[test]
fn a_locate_is_told_when_the_audio_gets_there() {
    let (mut engine, _handle, heard) = listen(&[300], None, None);
    engine.set_playing(true);
    run(&mut engine, 8); // up to 1,024, so the click at 700 is out of it at 1,000
    engine.seek(5_500);
    run(&mut engine, 20);
    let heard = heard.lock().unwrap();
    assert_eq!(heard.click_positions(), [0, 700, 5_555, 7_177]);
    // The jump itself is inside a block.
    let jump = heard.told.iter().find(|b| b.len() == 2).expect("a jump");
    assert_eq!((jump[1].frame, jump[1].sample), (300 - 256, 5_500));
}

#[test]
fn tempo_and_meter_change_on_their_own_sample() {
    let (mut engine, _handle, heard) = listen(&[], None, None);
    engine.set_playing(true);
    run(&mut engine, 60);
    let heard = heard.lock().unwrap();
    let changes: Vec<_> = heard
        .told
        .iter()
        .flatten()
        .filter(|p| p.frame > 0)
        .collect();
    let [tempo, meter] = changes[..] else {
        panic!("two changes: {changes:?}");
    };
    assert_eq!((tempo.sample, tempo.tempo), (5_000, 90.0));
    assert_eq!((tempo.meter, tempo.bar), ((4, 4), 0), "only the tempo");
    assert_eq!((meter.sample, meter.meter, meter.bar), (6_000, (6, 8), 1));
    assert!((meter.beat - meter.bar_start).abs() < 1e-3);
    // And each block carries on from the one before, beat for beat.
    for w in heard.told.windows(2) {
        let last = w[0].last().unwrap();
        let on = last.after(BLOCK as u32 - last.frame, 48_000.0);
        assert_eq!(on.sample, w[1][0].sample);
        // Less than two samples out: the first of a stretch, and every tick, is
        // put on the sample it is played on.
        assert!((on.beat - w[1][0].beat).abs() < 2.0 * 120.0 / (60.0 * 48_000.0));
    }
}

#[test]
fn a_bar_line_between_two_samples_is_on_the_one_it_is_played_on() {
    // 121 a minute: the second bar is at sample 95,206.6, which plays on 95,207.
    let map = SongMap::new(
        48_000,
        1920,
        vec![SongStretch {
            start: 0,
            beat: 0.0,
            tempo: 121.0,
            meter: (4, 4),
            bar: 0,
            bar_start: 0.0,
        }],
    );
    for bar in 1..200 {
        let exact = f64::from(bar) * 4.0 * 60.0 * 48_000.0 / 121.0;
        let at = map.at(exact.round() as i64);
        assert_eq!((at.beat, at.bar), (f64::from(bar) * 4.0, bar));
        assert_eq!(at.bar_start, at.beat);
        let before = map.at(exact.round() as i64 - 1);
        assert_eq!(before.bar, bar - 1);
        assert!(before.beat < at.beat);
    }
}

#[test]
fn before_the_beginning_the_bars_count_down() {
    let at = map().at(-24_000);
    assert_eq!((at.sample, at.beat, at.bar), (-24_000, -1.0, -1));
    assert_eq!(at.bar_start, -4.0);
}

#[test]
fn stopped_is_stopped_where_the_playhead_is() {
    // Whatever the latency: nothing is on its way.
    let (mut engine, _handle, heard) = listen(&[300], None, Some((0, 4_000)));
    engine.seek(2_000);
    run(&mut engine, 3);
    engine.set_playing(true);
    run(&mut engine, 2);
    engine.set_playing(false);
    run(&mut engine, 2);
    let heard = heard.lock().unwrap();
    let told: Vec<_> = heard
        .told
        .iter()
        .map(|b| (b[0].playing, b[0].sample))
        .collect();
    assert_eq!(
        told,
        [
            (false, 2_000),
            (false, 2_000),
            (false, 2_000),
            (true, 1_700), // the pre-roll
            (true, 1_828),
            (false, 2_256),
            (false, 2_256),
        ]
    );
}

#[test]
fn recording_is_said_inside_the_punch_and_never_of_a_bounce() {
    let cfg = Config {
        max_block: BLOCK,
        ..Config::default()
    };
    let (mut engine, mut handle, _worker) = Engine::new(cfg);
    let heard = Arc::new(Mutex::new(Heard::default()));
    let mut b = ProgramBuilder::new(1);
    let take = CaptureSpec::recording([0], vec![TakeId(1)]).punch(256, 512);
    b.node(NodeSpec::new(NodeId(1)).capture(take));
    // A track armed only to be heard is not recording.
    b.node(NodeSpec::new(NodeId(2)).capture(CaptureSpec::armed([0])));
    b.proc(ProcSpec::new(ProcId(1)));
    b.node(NodeSpec::new(NodeId(3)).chain([ProcId(1)]));
    let program = b.build().unwrap();
    let cells = Cells::for_program(
        &program,
        &cfg,
        |_| false,
        |_| Some(Box::new(Ear(Arc::clone(&heard)))),
    );
    assert!(handle.publish(ProgramUpdate { program, cells }).is_ok());
    engine.set_playing(true);
    run(&mut engine, 6);
    let recording = |h: &Heard| h.told.iter().map(|b| b[0].recording).collect::<Vec<_>>();
    assert_eq!(
        recording(&heard.lock().unwrap()),
        [false, false, true, true, false, false]
    );
    heard.lock().unwrap().told.clear();
    let (mut l, mut r) = (Vec::new(), Vec::new());
    engine.render_offline(0, 6 * BLOCK as u64, &mut l, &mut r);
    assert_eq!(recording(&heard.lock().unwrap()), [false; 6]);
}

#[test]
fn a_bounce_is_told_what_playing_it_was_told() {
    let (mut live, _handle, played) = listen(&[200], None, None);
    live.set_playing(true);
    run(&mut live, 70);
    let (mut engine, _handle, bounced) = listen(&[200], None, None);
    let (mut l, mut r) = (Vec::new(), Vec::new());
    engine.render_offline(0, 70 * BLOCK as u64, &mut l, &mut r);
    assert_eq!(played.lock().unwrap().told, bounced.lock().unwrap().told);
}

/// Told everything and keeps none of it.
struct Follower(f64);

impl Plugin for Follower {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }
    fn name(&self) -> &str {
        "follower"
    }
    fn prepare(&mut self, _sr: f32, _b: usize) {}
    fn follows_song(&self) -> bool {
        true
    }
    fn set_song(&mut self, song: &[SongPosition]) {
        self.0 += song.iter().map(|p| p.beat).sum::<f64>();
    }
    fn process(&mut self, l: &mut [f32], _r: &mut [f32], _n: &[NoteEvent]) {
        l[0] += self.0 as f32 * 1e-9;
    }
}

#[test]
fn telling_them_allocates_nothing() {
    // Tempo changes closer together than a block has room for, a loop wrapping
    // in the middle of them, and everybody late by a different amount.
    let cfg = Config {
        max_block: BLOCK,
        ..Config::default()
    };
    let (mut engine, mut handle, _worker) = Engine::new(cfg);
    let stretch = |i: u64| SongStretch {
        start: i * 5,
        beat: i as f64 * 0.01,
        tempo: 100.0 + i as f64,
        meter: (4, 4),
        bar: 0,
        bar_start: 0.0,
    };
    let mut b = ProgramBuilder::new(1);
    b.song(SongMap::new(48_000, 1920, (0..400).map(stretch).collect()));
    b.looping(Some((300, 1_111)));
    for i in 0..24 {
        b.proc(ProcSpec::new(ProcId(i)).latency(i as u32 * 7));
    }
    b.node(NodeSpec::new(NodeId(1)).chain((0..24).map(ProcId)));
    let program = b.build().unwrap();
    let cells = Cells::for_program(&program, &cfg, |_| false, |_| Some(Box::new(Follower(0.0))));
    assert!(handle.publish(ProgramUpdate { program, cells }).is_ok());
    engine.set_playing(true);
    run(&mut engine, 1);
    let (mut l, mut r) = ([0.0; BLOCK], [0.0; BLOCK]);
    let ((), report) = count_allocs(|| {
        for _ in 0..200 {
            engine.render(&mut l, &mut r);
        }
    });
    assert_eq!(report.count, 0, "{report}");
}
