//! **The looper**, driven by hand: where every sample lands.
//!
//! The probe is an impulse, or a ramp whose value is its position, so that
//! "which sample of the loop was that?" can be read straight off the output.
//! Every fader is at rest and the pan law is flat, so what is recorded is what
//! comes back.

use applause_engine_shared as _;

use std::sync::{Arc, Mutex};

use applause_engine::looper::*;
use applause_engine::*;

const NODE: NodeId = NodeId(1);
const NODE_2: NodeId = NodeId(902);
const SYNTH: ProcId = ProcId(9);
const SYNTH_2: ProcId = ProcId(903);

/// An instrument that writes down what it is told, and when.
struct Scribe {
    at: u64,
    heard: Arc<Mutex<Vec<(u64, u8, bool)>>>,
}

impl Plugin for Scribe {
    fn kind(&self) -> PluginKind {
        PluginKind::Instrument
    }
    fn name(&self) -> &str {
        "scribe"
    }
    fn prepare(&mut self, _sr: f32, _b: usize) {}
    fn process(&mut self, l: &mut [f32], _r: &mut [f32], notes: &[NoteEvent]) {
        let mut last = 0;
        for ev in notes {
            assert!(ev.frame() >= last, "out of order: {notes:?}");
            last = ev.frame();
            let mut heard = self.heard.lock().unwrap();
            match *ev {
                NoteEvent::On { frame, pitch, .. } => {
                    heard.push((self.at + u64::from(frame), pitch, true))
                }
                NoteEvent::Off { frame, pitch, .. } => {
                    heard.push((self.at + u64::from(frame), pitch, false))
                }
                _ => {}
            }
        }
        self.at += l.len() as u64;
    }
}

struct Rig {
    cfg: Config,
    engine: Engine,
    handle: EngineHandle,
    loops: LoopHandle,
    _worker: DisposalWorker,
    midi: rtrb::Producer<applause_midi::RawMidi>,
    heard: Arc<Mutex<Vec<(u64, u8, bool)>>>,
    /// What the track beside it heard.
    beside: Arc<Mutex<Vec<(u64, u8, bool)>>>,
    bpm: f64,
    plans: Vec<Arc<LoopPlan>>,
    clips: Vec<ClipSpec>,
    events: Vec<Event>,
    region: Option<(u64, u64)>,
    fresh: bool,
    generation: u64,
    block: usize,
    /// Samples rendered since the rig was settled.
    at: usize,
    said: Vec<LoopEvent>,
}

impl Rig {
    fn new(bpm: f64, block: usize) -> Self {
        let cfg = Config {
            max_block: block.max(512),
            ..Config::default()
        };
        let (mut engine, mut handle, worker) = Engine::new(cfg);
        let loops = handle.take_looper().expect("there is one");
        let (midi, rx) = rtrb::RingBuffer::new(64);
        engine.set_midi_input(Some(rx));
        let mut rig = Self {
            cfg,
            engine,
            handle,
            loops,
            _worker: worker,
            midi,
            heard: Arc::default(),
            beside: Arc::default(),
            bpm,
            plans: Vec::new(),
            clips: Vec::new(),
            events: Vec::new(),
            region: None,
            fresh: true,
            generation: 0,
            block,
            at: 0,
            said: Vec::new(),
        };
        rig.publish();
        // Every fader to rest.
        let (mut l, mut r) = (vec![0.0; 64], vec![0.0; 64]);
        for _ in 0..40 {
            rig.engine.render(&mut l, &mut r);
        }
        rig
    }

    /// Compile what the rig says the song is, as the session would.
    fn publish(&mut self) {
        self.generation += 1;
        let mut b = ProgramBuilder::new(self.generation);
        b.master(MasterPlan {
            pan_law: PanLaw::ZeroDb,
            ..MasterPlan::default()
        });
        b.song(SongMap::new(
            48_000,
            1920,
            vec![SongStretch {
                start: 0,
                beat: 0.0,
                tempo: self.bpm,
                meter: (4, 4),
                bar: 0,
                bar_start: 0.0,
            }],
        ));
        b.looping(self.region);
        b.proc(ProcSpec::new(SYNTH));
        b.proc(ProcSpec::new(SYNTH_2));
        b.node(
            NodeSpec::new(NODE)
                .chain([SYNTH])
                .loops(self.plans.clone())
                .clips(self.clips.clone())
                .events(self.events.clone()),
        );
        b.node(NodeSpec::new(NODE_2).chain([SYNTH_2]));
        let program = b.build().unwrap();
        let fresh = std::mem::take(&mut self.fresh);
        let heard = [Arc::clone(&self.heard), Arc::clone(&self.beside)];
        let cells = Cells::for_program(
            &program,
            &self.cfg,
            |_| !fresh,
            |id| {
                fresh.then(|| {
                    Box::new(Scribe {
                        at: 0,
                        heard: Arc::clone(&heard[usize::from(id == SYNTH_2)]),
                    }) as Box<dyn Plugin>
                })
            },
        );
        self.handle
            .publish(ProgramUpdate { program, cells })
            .ok()
            .expect("room");
    }

    /// Render `frames`, each fed `input(sample)`, and return the left side.
    fn run(&mut self, frames: usize, input: impl Fn(usize) -> f32) -> Vec<f32> {
        let mut out = Vec::with_capacity(frames);
        let mut done = 0;
        while done < frames {
            let n = self.block.min(frames - done);
            let heard: Vec<f32> = (0..n)
                .flat_map(|j| {
                    let s = input(self.at + j);
                    [s, s]
                })
                .collect();
            self.engine.write_input(&heard, 2);
            let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
            self.engine.render(&mut l, &mut r);
            out.extend_from_slice(&l);
            done += n;
            self.at += n;
            self.said.extend(self.loops.events());
        }
        out
    }

    fn quiet(&mut self, frames: usize) -> Vec<f32> {
        self.run(frames, |_| 0.0)
    }

    fn key(&mut self, pitch: u8, down: bool) {
        let data = [0x90, pitch, if down { 100 } else { 0 }];
        let msg = applause_midi::RawMidi {
            frame: 0,
            data,
            len: 3,
        };
        self.midi.push(msg).expect("room");
    }

    fn pedal(&mut self, down: bool) {
        let data = [0xB0, 64, if down { 127 } else { 0 }];
        let msg = applause_midi::RawMidi {
            frame: 0,
            data,
            len: 3,
        };
        self.midi.push(msg).expect("room");
    }

    /// Notes as the instrument heard them, from the sample the rig was at 0.
    fn notes(&self) -> Vec<(i64, u8, bool)> {
        Self::told(&self.heard)
    }

    fn told(heard: &Mutex<Vec<(u64, u8, bool)>>) -> Vec<(i64, u8, bool)> {
        let zero = 40 * 64;
        let heard = heard.lock().unwrap();
        heard
            .iter()
            .map(|&(at, p, on)| (at as i64 - zero, p, on))
            .collect()
    }

    fn ons(&self) -> Vec<(i64, u8)> {
        let notes = self.notes();
        notes
            .iter()
            .filter(|n| n.2)
            .map(|&(at, p, _)| (at, p))
            .collect()
    }

    fn recorded(&self) -> Vec<Recorded> {
        self.said
            .iter()
            .filter_map(|e| match e.what {
                What::Recorded(r) => Some(r),
                _ => None,
            })
            .collect()
    }

    /// Start recording a loop on the next bar, or at once if nothing is going.
    fn record(&mut self, take: u64, reel: Reel) -> RecordLoop {
        RecordLoop::new(NODE, 5, Take { take, reel })
    }

    /// What the session does when a recording is whole: the document has it.
    fn file(&mut self, tape: &Tape, rec: Recorded, gain: f32) -> LoopLayer {
        let audio = tape.read(rec.offset as usize, rec.frames as usize);
        LoopLayer {
            take: rec.take,
            len: rec.len,
            gain,
            body: LoopBody::Audio {
                made: Box::new([LoopAudio::whole(Source::new(audio))]),
                reversed: false,
            },
        }
    }
}

fn tape() -> Arc<Tape> {
    Tape::new(1, 48_000 * 4)
}

fn source_loop(id: u64, beats: f64, samples: Vec<f32>) -> Arc<LoopPlan> {
    LoopPlan::new(
        id,
        beats,
        1.0,
        vec![LoopLayer {
            take: 0,
            len: beats,
            gain: 1.0,
            body: LoopBody::Audio {
                made: Box::new([LoopAudio::whole(Source::mono(samples))]),
                reversed: false,
            },
        }],
    )
}

/// Every sample that is not silence.
fn hits(out: &[f32]) -> Vec<usize> {
    (0..out.len()).filter(|&i| out[i].abs() > 0.1).collect()
}

/// Samples to a beat.
fn beat(bpm: f64) -> f64 {
    48_000.0 * 60.0 / bpm
}

#[test]
fn an_impulse_lands_on_its_sample_every_time_for_a_thousand_laps() {
    // A quarter of a beat at 187 bpm is 3850.27 samples, so added up in whole
    // ones it would be 267 samples out by the end.
    let bpm = 187.0;
    let lap = beat(bpm) / 4.0;
    for rolling in [false, true] {
        let mut rig = Rig::new(bpm, 480);
        let mut samples = vec![0.0; lap.round() as usize];
        samples[1000] = 0.5;
        rig.plans = vec![source_loop(5, 0.25, samples)];
        rig.publish();
        if rolling {
            rig.engine.set_playing(true);
        }
        assert!(rig.loops.launch(NODE, 5, When::Bar));
        let out = rig.quiet((lap * 1000.0) as usize + 10);
        let want: Vec<usize> = (0..1000)
            .map(|k| (f64::from(k) * lap).round() as usize + 1000)
            .collect();
        assert_eq!(hits(&out), want, "rolling: {rolling}");
        assert!(want.iter().all(|&i| (out[i] - 0.5).abs() < 1e-4));
    }
}

/// Two bars are recorded and one more played over them, at any size of block,
/// to the same samples.
#[test]
fn a_loop_is_the_same_whatever_the_size_of_the_block() {
    let mut first: Option<Vec<f32>> = None;
    for block in [64, 100, 256, 441, 1024] {
        let mut rig = Rig::new(120.0, block);
        let tune = |i: usize| ((i as f32) * 0.031).sin() * 0.5;
        let (a, b) = (tape(), tape());
        let mut rec = rig.record(1, Reel::Audio(Arc::clone(&a)));
        rec.bars = Some(1.0);
        assert!(rig.loops.record(rec));
        // A multiple of every block, near enough to a lap and a half.
        let mut out = rig.run(96_000, tune);
        // The commands land on the top of a block, so all of them are given
        // where every size has one.
        let common = |from: usize, rig: &mut Rig| {
            let step = 64 * 25 * 441;
            rig.run(from.next_multiple_of(step) - from, |_| 0.0)
        };
        out.extend(common(96_000, &mut rig));
        let dub = rig.record(2, Reel::Audio(Arc::clone(&b)));
        assert!(rig.loops.dub(dub));
        out.extend(rig.run(150_000, |i| if i % 7001 == 0 { 0.25 } else { 0.0 }));
        match &first {
            None => first = Some(out),
            Some(first) => {
                let off = (0..out.len()).find(|&i| (out[i] - first[i]).abs() > 1e-6);
                assert_eq!(off, None, "with blocks of {block}");
            }
        }
    }
}

#[test]
fn what_is_played_to_the_beat_is_put_on_the_beat() {
    // The round trip is 777 samples, so what is played on sample 5000 of the
    // loop arrives 777 after that.
    let mut rig = Rig::new(120.0, 256);
    rig.loops.setup(Setup {
        audio_late: 777,
        ..Setup::default()
    });
    let tape = tape();
    let mut rec = rig.record(1, Reel::Audio(Arc::clone(&tape)));
    rec.bars = Some(1.0);
    assert!(rig.loops.record(rec));
    // One near the top, and one so near the end that it has not arrived when
    // the loop closes.
    let out = rig.run(96_000 * 4, |i| {
        f32::from(u8::from(i == 5000 + 777 || i == 95_800 + 777)) * 0.5
    });
    assert_eq!(
        hits(&out),
        [
            96_000 + 5000,
            96_000 + 95_800,
            192_000 + 5000,
            192_000 + 95_800,
            288_000 + 5000,
            288_000 + 95_800
        ]
    );
    let got = rig.recorded();
    assert_eq!(got.len(), 1);
    assert_eq!((got[0].frames, got[0].len), (96_000, 4.0));
    assert_eq!(tape.frame(got[0].offset as usize + 5000), (0.5, 0.5));
}

#[test]
fn a_note_still_ringing_when_the_loop_closes_is_under_its_beginning() {
    let mut rig = Rig::new(120.0, 128);
    let tape = tape();
    let mut rec = rig.record(1, Reel::Audio(tape));
    rec.bars = Some(1.0);
    assert!(rig.loops.record(rec));
    // A sine that goes on past the end of the bar, and is on no whole number of
    // periods there.
    let ring = |i: usize| match i {
        40_000..130_000 => {
            let in_ = ((i - 40_000) as f32 / 4000.0).min(1.0);
            ((i as f32) * 0.0213).sin() * 0.5 * in_
        }
        _ => 0.0,
    };
    let out = rig.run(96_000 * 3, ring);
    // Round the second seam the wave is the one that was played...
    for i in 0..1500 {
        let (got, played) = (out[192_000 + i], ring(96_000 + i));
        assert!((got - played).abs() < 0.01, "{i}: {got} {played}");
    }
    // ...and nothing anywhere steps further than the wave does.
    let most = out[97_000..out.len()]
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0, f32::max);
    assert!(most < 0.0213 * 0.5 * 1.1, "a step of {most}");
}

#[test]
fn recording_on_top_adds_up_round_the_seam_and_in_every_lap() {
    let mut rig = Rig::new(120.0, 200);
    rig.plans = vec![source_loop(5, 4.0, {
        let mut s = vec![0.0; 96_000];
        s[10_000] = 0.25;
        s
    })];
    rig.publish();
    assert!(rig.loops.launch(NODE, 5, When::Bar));
    rig.quiet(90_000);
    let dub = rig.record(2, Reel::Audio(tape()));
    assert!(rig.loops.dub(dub));
    // From 90,000 for a lap and a half: over the seam, and over itself.
    let hit = |i: usize| f32::from(u8::from(i == 95_000 || i == 97_000 || i == 193_000)) * 0.5;
    rig.run(144_000, hit);
    assert!(rig.loops.end_dub(NODE));
    let out = rig.run(96_000 * 2, |_| 0.0);
    let from = 234_000;
    let at = |i: usize| out[i - from];
    // 97,000 and 193,000 are both 1,000 into the lap, so there are two there.
    assert!((at(288_000 + 1000) - 1.0).abs() < 1e-3);
    assert!((at(288_000 + 95_000) - 0.5).abs() < 1e-3);
    assert!((at(288_000 + 10_000) - 0.25).abs() < 1e-3);
    let rec = rig.recorded()[0];
    assert!(rec.dub && rec.frames == 96_000 && rec.left == 1.0);
}

#[test]
fn what_is_under_a_recording_fades_by_the_lap_if_it_is_to() {
    let mut rig = Rig::new(120.0, 256);
    rig.loops.setup(Setup {
        feedback: 0.5,
        ..Setup::default()
    });
    let mut s = vec![0.0; 96_000];
    s[10_000] = 0.5;
    rig.plans = vec![source_loop(5, 4.0, s)];
    rig.publish();
    assert!(rig.loops.launch(NODE, 5, When::Bar));
    let top = rig.quiet(96_000);
    let dub = rig.record(2, Reel::Audio(tape()));
    assert!(rig.loops.dub(dub));
    let two = rig.run(192_000, |i| if i == 96_000 + 20_000 { 0.5 } else { 0.0 });
    assert!(rig.loops.end_dub(NODE));
    let end = rig.quiet(96_000);
    assert!((top[10_000] - 0.5).abs() < 1e-3);
    assert!(
        (two[10_000] - 0.5).abs() < 1e-3,
        "not until it has been round"
    );
    assert!((two[96_000 + 10_000] - 0.25).abs() < 1e-3);
    assert!((end[10_000] - 0.125).abs() < 2e-3, "{}", end[10_000]);
    // The recording is under itself too.
    assert!((end[20_000] - 0.25).abs() < 2e-3, "{}", end[20_000]);
    assert_eq!(rig.recorded()[0].left, 0.25);
}

/// A loop is played off its tape until the document has it, and off the
/// document's copy from then on, and nothing is heard of the change.
#[test]
fn the_document_takes_over_without_a_sound() {
    let tune = |i: usize| ((i as f32) * 0.0171).sin() * 0.4 + ((i as f32) * 0.21).sin() * 0.1;
    let play = |adopts: bool| {
        let mut rig = Rig::new(117.0, 256);
        let reel = tape();
        let mut rec = rig.record(1, Reel::Audio(Arc::clone(&reel)));
        rec.bars = Some(1.0);
        assert!(rig.loops.record(rec));
        let mut out = rig.run(130_000, tune);
        if adopts {
            let whole = rig.recorded()[0];
            let layer = rig.file(&reel, whole, 1.0);
            rig.plans = vec![LoopPlan::new(5, whole.len, 1.0, vec![layer])];
            rig.publish();
        }
        out.extend(rig.quiet(300_000));
        out
    };
    let (a, b) = (play(false), play(true));
    let off = (0..a.len())
        .map(|i| (a[i] - b[i]).abs())
        .fold(0.0, f32::max);
    assert!(off < 1e-5, "out by {off}");
}

#[test]
fn pressing_a_little_late_closes_the_loop_where_it_was_meant() {
    for (press, bars) in [
        (96_000 + 2000, 1.0),
        (96_000 + 40_000, 2.0),
        (96_000 - 2000, 1.0),
        (20_000, 1.0),
    ] {
        let mut rig = Rig::new(120.0, 128);
        let rec = rig.record(1, Reel::Audio(tape()));
        assert!(rig.loops.record(rec));
        let hit = |i: usize| f32::from(u8::from(i == 30_000)) * 0.5;
        rig.run(press, hit);
        assert!(rig.loops.close(NODE, When::Bar, After::Play, None));
        rig.run(500_000 - press, hit);
        let lap = (96_000.0 * bars) as usize;
        let got = rig.recorded()[0];
        assert_eq!((got.frames as usize, got.len), (lap, 4.0 * bars), "{press}");
    }
}

#[test]
fn a_loop_closed_late_is_already_under_way() {
    let mut rig = Rig::new(120.0, 128);
    let rec = rig.record(1, Reel::Audio(tape()));
    assert!(rig.loops.record(rec));
    let hit = |i: usize| f32::from(u8::from(i == 30_000)) * 0.5;
    rig.run(96_000 + 2048, hit);
    assert!(rig.loops.close(NODE, When::Bar, After::Play, None));
    let out = rig.run(96_000 * 2, hit);
    assert_eq!(hits(&out), [30_000 - 2048, 126_000 - 2048]);
}

#[test]
fn the_first_loop_sets_the_tempo_when_there_is_none() {
    let mut rig = Rig::new(120.0, 100);
    let mut rec = rig.record(1, Reel::Audio(Tape::new(1, 480_000)));
    (rec.free, rec.when) = (true, When::Now);
    assert!(rig.loops.record(rec));
    // Two bars at 100 bpm: 230,400 samples.
    let hit = |i: usize| f32::from(u8::from(i == 30_000)) * 0.5;
    rig.run(230_400, hit);
    assert!(rig.loops.close(NODE, When::Bar, After::Play, None));
    let out = rig.run(500_000, hit);
    assert_eq!(hits(&out), [30_000, 260_400, 490_800]);
    let tempo = rig.said.iter().find_map(|e| match e.what {
        What::Closed { tempo, len, .. } => Some((tempo, len)),
        _ => None,
    });
    assert_eq!(tempo, Some((Some(100.0), 8.0)));
    // The document hears of it, and the next loop starts on its bars.
    rig.bpm = 100.0;
    rig.publish();
    let next = rig.quiet(100);
    assert!(hits(&next).is_empty());
    let clock = rig.loops.board().clock();
    assert!(clock.alone && (clock.bpm - 100.0).abs() < 1e-9);
    let at = (rig.at - 230_400) as f64 / 28_800.0;
    assert!((clock.beat - 8.0 - at).abs() < 1e-6, "{} {at}", clock.beat);
}

#[test]
fn a_loop_keeps_its_place_round_the_songs_own() {
    // Two bars of loop over one bar of song.
    let mut rig = Rig::new(120.0, 300);
    let mut samples = vec![0.0; 192_000];
    (samples[1000], samples[97_000]) = (0.5, 0.25);
    rig.plans = vec![source_loop(5, 8.0, samples)];
    rig.region = Some((0, 96_000));
    rig.publish();
    rig.engine.set_playing(true);
    assert!(rig.loops.launch(NODE, 5, When::Bar));
    let out = rig.quiet(96_000 * 4);
    assert_eq!(hits(&out), [1000, 97_000, 193_000, 289_000]);
    assert!((out[97_000] - 0.25).abs() < 1e-3 && (out[193_000] - 0.5).abs() < 1e-3);
}

#[test]
fn the_song_comes_in_with_the_loops() {
    let mut rig = Rig::new(120.0, 256);
    let mut samples = vec![0.0; 96_000];
    samples[1000] = 0.5;
    rig.plans = vec![source_loop(5, 4.0, samples)];
    rig.publish();
    assert!(rig.loops.launch(NODE, 5, When::Bar));
    rig.quiet(30_000);
    // Asked for part-way through a bar, with the playhead on a bar line.
    rig.handle.control(Control::Play(true));
    let out = rig.quiet(66_100);
    assert!(rig.engine.playing());
    assert_eq!(rig.engine.playhead(), 100, "from the bar, to the sample");
    assert!(hits(&out).is_empty());
    let out = rig.quiet(2000);
    assert_eq!(hits(&out), [900], "and the loop has not noticed");
}

#[test]
fn stopping_the_song_stops_the_loops_unless_they_are_to_run_on() {
    for run_on in [false, true] {
        let mut rig = Rig::new(120.0, 256);
        rig.loops.setup(Setup {
            run_on,
            ..Setup::default()
        });
        let mut samples = vec![0.0; 24_000];
        samples[1000] = 0.5;
        rig.plans = vec![source_loop(5, 1.0, samples)];
        rig.publish();
        rig.engine.set_playing(true);
        assert!(rig.loops.launch(NODE, 5, When::Bar));
        rig.quiet(20_000);
        rig.handle.control(Control::Play(false));
        let out = rig.quiet(50_000);
        let want = match run_on {
            true => vec![5000, 29_000],
            false => vec![],
        };
        assert_eq!(hits(&out), want, "run on: {run_on}");
        if !run_on {
            assert!(!rig.loops.board().clock().running);
        }
    }
}

#[test]
fn a_change_of_tempo_takes_the_loop_with_it() {
    let mut rig = Rig::new(120.0, 256);
    let mut samples = vec![0.0; 96_000];
    samples[48_000] = 0.5;
    samples[48_001] = 0.5;
    rig.plans = vec![source_loop(5, 4.0, samples)];
    rig.publish();
    rig.engine.set_playing(true);
    assert!(rig.loops.launch(NODE, 5, When::Bar));
    rig.quiet(256 * 10);
    rig.bpm = 96.0;
    rig.publish();
    let out = rig.quiet(500_000);
    // Beat 2 of each bar, wherever the song now has it. It has gone on from the
    // beat it was at, which is another sample.
    let here = 2560 * 120 / 96;
    let found = hits(&out);
    let laps: Vec<_> = found.iter().map(|i| i + here).collect();
    for k in 0..4 {
        let want = ((f64::from(k) * 4.0 + 2.0) * beat(96.0)).round() as i64;
        let near = laps.iter().any(|&i| (i as i64 - want).abs() <= 2);
        assert!(near, "lap {k} at {want}: {laps:?}");
    }
}

#[test]
fn a_loop_is_heard_instead_of_the_tracks_own_clips() {
    let mut rig = Rig::new(120.0, 256);
    rig.plans = vec![source_loop(5, 4.0, vec![0.25; 96_000])];
    rig.clips = vec![ClipSpec::new(Source::mono(vec![0.5; 400_000]), 0, 400_000)];
    let on = NoteEvent::On {
        frame: 0,
        pitch: 60,
        velocity: 1.0,
        channel: 0,
    };
    let off = NoteEvent::Off {
        frame: 0,
        pitch: 60,
        channel: 0,
    };
    rig.events = vec![
        Event { at: 1000, ev: on },
        Event {
            at: 150_000,
            ev: off,
        },
        Event {
            at: 200_000,
            ev: on,
        },
        Event {
            at: 210_000,
            ev: off,
        },
        Event {
            at: 300_000,
            ev: on,
        },
    ];
    rig.publish();
    rig.engine.set_playing(true);
    rig.quiet(50_000);
    assert!(rig.loops.launch(NODE, 5, When::Bar));
    let out = rig.quiet(100_000);
    assert!((out[45_000] - 0.5).abs() < 1e-3, "not before it starts");
    assert!((out[46_000 + 1000] - 0.25).abs() < 1e-3, "{}", out[47_000]);
    assert!(rig.loops.stop(Some(NODE), When::Bar, 0.0));
    let out = rig.quiet(160_000);
    assert!((out[42_500] - 0.5).abs() < 1e-3, "and back after it");
    assert_eq!(
        rig.notes(),
        [
            (1000, 60, true),
            // Ended where the loop begins, not left to ring.
            (96_000, 60, false),
            (200_000, 60, true),
            (210_000, 60, false),
            (300_000, 60, true),
        ]
    );
}

// --- notes -----------------------------------------------------------------

#[test]
fn a_played_loop_comes_round_and_is_not_heard_twice_the_first_time() {
    let mut rig = Rig::new(120.0, 100);
    let mut rec = rig.record(1, Reel::Notes(NoteTape::new()));
    rec.bars = Some(1.0);
    rec.grid = 0.25;
    assert!(rig.loops.record(rec));
    // A little late for beat 1 and a little early for beat 3, held.
    rig.quiet(25_000);
    rig.key(60, true);
    rig.quiet(6000);
    rig.key(60, false);
    rig.quiet(40_000);
    rig.key(64, true);
    rig.quiet(1000);
    rig.key(64, false);
    rig.quiet(300_000 - 72_000);
    assert_eq!(
        rig.ons(),
        [
            (25_000, 60),
            (71_000, 64),
            (96_000 + 24_000, 60),
            (96_000 + 72_000, 64),
            (192_000 + 24_000, 60),
            (192_000 + 72_000, 64),
        ]
    );
    // As long as it was played.
    let off = rig.notes()[5..].iter().find(|n| n.1 == 60 && !n.2).copied();
    assert_eq!(off, Some((96_000 + 30_000, 60, false)));
}

/// Somebody who closes the loop and plays on over it has not asked for the
/// first beat of the next bar on top of the first beat of this one.
#[test]
fn playing_on_after_the_end_does_not_go_into_the_loop() {
    let mut rig = Rig::new(120.0, 256);
    // A stroke on each beat, dying away over it.
    let stroke = |i: usize| {
        let t = (i % 24_000) as f32 / 24_000.0;
        (t * 60.0 * std::f32::consts::TAU).sin() * 0.5 * (1.0 - t).powi(3)
    };
    let tape = Tape::new(2, 200_000);
    let mut rec = rig.record(1, Reel::Audio(tape));
    (rec.bars, rec.count_in) = (Some(1.0), 1);
    assert!(rig.loops.record(rec));
    rig.run(96_000 * 3, stroke);
    let out = rig.run(96_000, |_| 0.0);
    let off = (0..96_000).find(|&i| (out[i] - stroke(i)).abs() > 0.02);
    assert_eq!(off, None);
}

#[test]
fn a_chord_held_over_the_seam_goes_on_sounding() {
    let mut rig = Rig::new(120.0, 128);
    let mut rec = rig.record(1, Reel::Notes(NoteTape::new()));
    rec.bars = Some(1.0);
    assert!(rig.loops.record(rec));
    rig.quiet(128 * 600);
    rig.key(60, true);
    rig.quiet(128 * 250);
    rig.key(60, false); // 108,800: 12,800 into the next lap.
    rig.quiet(400_000 - 108_800);
    let (on, off) = (76_800, 12_800);
    assert_eq!(
        rig.notes(),
        [
            (on, 60, true),
            (96_000 + off, 60, false),
            (96_000 + on, 60, true),
            (192_000 + off, 60, false),
            (192_000 + on, 60, true),
            (288_000 + off, 60, false),
            (288_000 + on, 60, true),
            (384_000 + off, 60, false),
        ]
    );
}

#[test]
fn the_pedal_holds_what_it_held() {
    let mut rig = Rig::new(120.0, 100);
    let mut rec = rig.record(1, Reel::Notes(NoteTape::new()));
    rec.bars = Some(1.0);
    assert!(rig.loops.record(rec));
    rig.quiet(10_000);
    rig.pedal(true);
    rig.key(60, true);
    rig.quiet(1000);
    rig.key(60, false);
    rig.quiet(39_000);
    rig.pedal(false);
    rig.quiet(150_000);
    let notes = rig.notes();
    let lap: Vec<_> = notes.iter().filter(|n| n.0 >= 96_000).collect();
    assert_eq!(lap, [&(106_000, 60, true), &(146_000, 60, false)]);
}

#[test]
fn a_note_a_hair_before_the_line_is_for_the_line() {
    let mut rig = Rig::new(120.0, 100);
    rig.engine.set_playing(true);
    rig.quiet(50_000);
    let mut rec = rig.record(1, Reel::Notes(NoteTape::new()));
    rec.bars = Some(1.0);
    assert!(rig.loops.record(rec));
    rig.quiet(44_500);
    rig.key(60, true); // 94,500, for 96,000.
    rig.quiet(3000);
    rig.key(60, false);
    rig.quiet(300_000);
    assert_eq!(
        rig.ons(),
        [(94_500, 60), (192_000, 60), (288_000, 60), (384_000, 60)]
    );
}

#[test]
fn a_note_in_the_block_of_the_line_and_before_it_is_for_the_line() {
    // Blocks that do not end on a line: 95,744 to 96,256 has it in the middle.
    let mut rig = Rig::new(120.0, 512);
    rig.engine.set_playing(true);
    rig.quiet(512 * 100);
    let mut rec = rig.record(1, Reel::Notes(NoteTape::new()));
    rec.bars = Some(1.0);
    assert!(rig.loops.record(rec));
    rig.quiet(512 * 87);
    rig.key(60, true);
    rig.quiet(512 * 5);
    rig.key(60, false);
    rig.quiet(512 * 600);
    assert_eq!(
        rig.ons(),
        [(95_744, 60), (192_000, 60), (288_000, 60), (384_000, 60)]
    );
}

#[test]
fn the_keys_go_from_one_track_to_the_next_on_the_line() {
    let mut rig = Rig::new(120.0, 100);
    rig.engine.set_playing(true);
    let mut rec = rig.record(1, Reel::Notes(NoteTape::new()));
    rec.bars = Some(1.0);
    assert!(rig.loops.record(rec));
    rig.quiet(40_000);
    // The next track is asked for while the first is being played.
    let take = Take {
        take: 2,
        reel: Reel::Notes(NoteTape::new()),
    };
    let mut rec = RecordLoop::new(NODE_2, 6, take);
    rec.bars = Some(1.0);
    assert!(rig.loops.record(rec));
    for (until, pitch) in [(60_000, 40), (95_000, 60), (150_000, 62)] {
        rig.quiet(until - rig.at);
        rig.key(pitch, true);
        rig.quiet(2000);
        rig.key(pitch, false);
    }
    rig.quiet(384_000 - rig.at);
    let first: Vec<_> = rig.ons();
    assert_eq!(
        first,
        [(60_000, 40), (156_000, 40), (252_000, 40), (348_000, 40)]
    );
    let second = [(95_000, 60), (150_000, 62), (192_000, 60), (246_000, 62)];
    let beside = Rig::told(&rig.beside);
    let ons: Vec<_> = beside.iter().filter(|n| n.2).map(|n| (n.0, n.1)).collect();
    assert_eq!(ons[..4], second);
}

#[test]
fn stopping_lets_go_of_every_note() {
    let mut rig = Rig::new(120.0, 100);
    let note = |at, pitch| LoopNote {
        at,
        len: 4.0,
        pitch,
        velocity: 0.8,
        curve: Vec::new(),
        mark: String::new(),
        phrase: None,
        channel: 0,
    };
    rig.plans = vec![LoopPlan::new(
        5,
        4.0,
        1.0,
        vec![LoopLayer {
            take: 0,
            len: 4.0,
            gain: 1.0,
            body: LoopBody::notes(4.0, 4.0, &[note(0.0, 60), note(1.0, 64)]),
        }],
    )];
    rig.publish();
    assert!(rig.loops.launch(NODE, 5, When::Bar));
    rig.quiet(60_000);
    // Muted, and then gone from the document altogether.
    assert!(rig.loops.mute(NODE, true));
    rig.quiet(100);
    assert_eq!(rig.notes()[2..], [(60_000, 60, false), (60_000, 64, false)]);
    assert!(rig.loops.mute(NODE, false));
    rig.quiet(60_000);
    rig.plans.clear();
    rig.publish();
    rig.quiet(1000);
    let left = rig
        .notes()
        .iter()
        .fold(0i32, |n, e| n + if e.2 { 1 } else { -1 });
    assert_eq!(left, 0, "{:?}", rig.notes());
    assert_eq!(rig.loops.board().decks().count(), 0);
}

/// Halting keeps what there is up to the last whole beat, with a key still down
/// ended there.
#[test]
fn halting_keeps_what_there_is() {
    let mut rig = Rig::new(120.0, 100);
    let reel = NoteTape::new();
    let rec = rig.record(1, Reel::Notes(Arc::clone(&reel)));
    assert!(rig.loops.record(rec));
    rig.quiet(30_000);
    rig.key(60, true);
    rig.quiet(100_000);
    assert!(rig.loops.halt());
    rig.quiet(24_000);
    let got = rig.recorded();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].len, 5.0, "130,000 samples are 5.4 beats");
    let events: Vec<(f64, bool)> = reel
        .events()
        .map(|(at, ev)| (at, matches!(ev, NoteEvent::On { .. })))
        .collect();
    assert_eq!(events, [(1.25, true), (5.0, false)]);
    // It is there for as long as the instrument has to be told of the key.
    rig.key(60, false);
    rig.quiet(200);
    assert_eq!(rig.notes().last().map(|n| n.2), Some(false));
    assert_eq!(rig.loops.board().decks().count(), 0);
}

/// Filed and taken back between two blocks: the audio thread is told of it, as
/// it would otherwise wait for a document that never comes.
#[test]
fn a_recording_taken_back_before_it_was_heard_of_goes() {
    let mut rig = Rig::new(120.0, 256);
    let mut rec = rig.record(7, Reel::Audio(tape()));
    rec.bars = Some(1.0);
    assert!(rig.loops.record(rec));
    rig.run(150_000, |_| 0.25);
    assert!(rig.loops.forget(7));
    let out = rig.quiet(50_000);
    assert!(hits(&out[1000..]).is_empty());
    assert_eq!(rig.loops.board().decks().count(), 0);
}

// --- being awkward ---------------------------------------------------------

#[test]
fn a_finger_that_slipped_is_not_a_loop() {
    let mut rig = Rig::new(120.0, 512);
    let mut rec = rig.record(1, Reel::Audio(tape()));
    (rec.free, rec.when) = (true, When::Now);
    assert!(rig.loops.record(rec));
    assert!(rig.loops.close(NODE, When::Now, After::Play, None));
    let out = rig.run(10_000, |_| 0.5);
    assert!(hits(&out).is_empty());
    assert!(rig.said.iter().any(|e| e.what == What::Lost { take: 1 }));
    assert_eq!(rig.loops.board().decks().count(), 0);
}

#[test]
fn a_recording_taken_back_leaves_what_was_under_it() {
    let mut rig = Rig::new(120.0, 256);
    rig.loops.setup(Setup {
        feedback: 0.5,
        ..Setup::default()
    });
    let mut s = vec![0.0; 96_000];
    s[10_000] = 0.5;
    rig.plans = vec![source_loop(5, 4.0, s)];
    rig.publish();
    assert!(rig.loops.launch(NODE, 5, When::Bar));
    let dub = rig.record(2, Reel::Audio(tape()));
    assert!(rig.loops.dub(dub));
    rig.run(150_000, |i| if i == 50_000 { 0.5 } else { 0.0 });
    assert!(rig.loops.discard(NODE));
    let out = rig.quiet(96_000);
    assert_eq!(hits(&out), [106_000 + 96_000 - 150_000]);
    assert!((out[52_000] - 0.5).abs() < 1e-3, "{}", out[52_000]);
    assert!(rig.recorded().is_empty());
}

#[test]
fn a_tape_that_runs_out_closes_the_loop_where_it_can() {
    let mut rig = Rig::new(120.0, 256);
    // Room for 32,768 samples: one beat and a third.
    let rec = rig.record(1, Reel::Audio(Tape::new(1, 100)));
    assert!(rig.loops.record(rec));
    let out = rig.run(96_000, |i| if i == 5000 { 0.5 } else { 0.0 });
    let got = rig.recorded()[0];
    assert_eq!((got.frames, got.len), (24_000, 1.0));
    assert_eq!(hits(&out), [53_000, 77_000]);
}

#[test]
fn a_bounce_is_the_timeline_and_the_loops_carry_on_after_it() {
    let mut rig = Rig::new(120.0, 256);
    rig.plans = vec![source_loop(5, 4.0, vec![0.25; 96_000])];
    rig.publish();
    assert!(rig.loops.launch(NODE, 5, When::Bar));
    rig.quiet(10_000);
    let (mut l, mut r) = (Vec::new(), Vec::new());
    rig.engine.render_offline(0, 48_000, &mut l, &mut r);
    assert!(l.iter().all(|s| *s == 0.0));
    let out = rig.quiet(1000);
    assert!((out[500] - 0.25).abs() < 1e-3);
}

/// A note of no length, which is what a quick key recorded into a clip
/// becomes, ends where it begins every lap, as it does on the timeline; and
/// the bends of one note on one sample are heard in the order they come.
#[test]
fn a_note_of_no_length_ends_where_it_begins_every_lap() {
    let mut rig = Rig::new(120.0, 100);
    let note = |at, len, pitch| LoopNote {
        at,
        len,
        pitch,
        velocity: 0.8,
        curve: Vec::new(),
        mark: String::new(),
        phrase: None,
        channel: 0,
    };
    let notes = [note(1.0, 0.0, 60), note(2.0, 1e-9, 62), note(3.0, 0.5, 64)];
    rig.plans = vec![LoopPlan::new(
        5,
        4.0,
        1.0,
        vec![LoopLayer {
            take: 0,
            len: 4.0,
            gain: 1.0,
            body: LoopBody::notes(4.0, 4.0, &notes),
        }],
    )];
    rig.publish();
    assert!(rig.loops.launch(NODE, 5, When::Bar));
    rig.quiet(250_000);
    let heard = rig.notes();
    assert_eq!(heard.iter().filter(|n| n.2).count(), 8, "{heard:?}");
    for pitch in [60, 62, 64] {
        let mine: Vec<_> = heard.iter().filter(|n| n.1 == pitch).collect();
        for pair in mine.chunks(2) {
            let [(on, _, true), (off, _, false)] = pair else {
                panic!("{pitch}: {mine:?}");
            };
            let long = if pitch == 64 { 12_000 } else { 0 };
            assert!((off - on - long).abs() < 100, "{pitch}: {mine:?}");
        }
    }
}
