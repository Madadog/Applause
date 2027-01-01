//! The preview player: what it plays, when, through what, and what it must
//! never touch.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use applause_engine::preview::*;
use applause_engine::*;
use applause_rt::alloc::{count_allocs, CountingAllocator};

#[global_allocator]
static ALLOC: CountingAllocator = CountingAllocator::system();

type Log = Arc<Mutex<Vec<NoteEvent>>>;

/// An instrument that writes down what it is told and sounds a constant while
/// a key is down.
struct Keys {
    log: Option<Log>,
    down: i32,
    dropped: Option<Arc<AtomicUsize>>,
    /// Samples seen, so the log can be in time from the start of the test.
    at: u32,
}

impl Keys {
    fn logging(log: &Log) -> Box<dyn Plugin> {
        Box::new(Keys {
            log: Some(Arc::clone(log)),
            down: 0,
            dropped: None,
            at: 0,
        })
    }
    fn quiet() -> Box<dyn Plugin> {
        Box::new(Keys {
            log: None,
            down: 0,
            dropped: None,
            at: 0,
        })
    }
}

impl Drop for Keys {
    fn drop(&mut self) {
        if let Some(d) = &self.dropped {
            d.fetch_add(1, Ordering::SeqCst);
        }
    }
}

impl Plugin for Keys {
    fn kind(&self) -> PluginKind {
        PluginKind::Instrument
    }
    fn name(&self) -> &str {
        "keys"
    }
    fn prepare(&mut self, _sr: f32, _b: usize) {}
    fn process(&mut self, l: &mut [f32], r: &mut [f32], notes: &[NoteEvent]) {
        let mut last = 0;
        for &ev in notes {
            assert!(ev.frame() >= last, "events in order: {notes:?}");
            last = ev.frame();
            match ev {
                NoteEvent::On { .. } => self.down += 1,
                NoteEvent::Off { .. } => self.down -= 1,
                _ => {}
            }
            if let Some(log) = &self.log {
                let at = self.at + ev.frame();
                log.lock().unwrap().push(match ev {
                    NoteEvent::On {
                        pitch, velocity, ..
                    } => NoteEvent::On {
                        frame: at,
                        pitch,
                        velocity,
                        channel: 0,
                    },
                    NoteEvent::Off { pitch, .. } => NoteEvent::Off { frame: at, pitch, channel: 0 },
                    other => other,
                });
            }
        }
        self.at += l.len() as u32;
        let s = if self.down > 0 { 0.25 } else { 0.0 };
        l.fill(s);
        r.fill(s);
    }
}

fn on(pitch: u8) -> NoteEvent {
    NoteEvent::On {
        frame: 0,
        pitch,
        velocity: 1.0,
        channel: 0,
    }
}
fn off(pitch: u8) -> NoteEvent {
    NoteEvent::Off { frame: 0, pitch, channel: 0 }
}

/// Pitches started, with when.
fn ons(log: &Log) -> Vec<(u32, u8)> {
    log.lock()
        .unwrap()
        .iter()
        .filter_map(|e| match e {
            NoteEvent::On { frame, pitch, .. } => Some((*frame, *pitch)),
            _ => None,
        })
        .collect()
}
fn offs(log: &Log) -> Vec<(u32, u8)> {
    log.lock()
        .unwrap()
        .iter()
        .filter_map(|e| match e {
            NoteEvent::Off { frame, pitch, .. } => Some((*frame, *pitch)),
            _ => None,
        })
        .collect()
}

/// A four-beat pattern of one note a beat, a hundred units to the beat.
fn four(looped: bool) -> PreviewPattern {
    let events = (0..4u8)
        .flat_map(|b| {
            let at = f64::from(b) * 100.0;
            [(at, on(60 + b)), (at + 50.0, off(60 + b))]
        })
        .collect();
    PreviewPattern::new(events, 400.0, looped)
}

/// Every beat a thousand samples.
fn clock(grid: Option<PreviewGrid>) -> PreviewClock {
    PreviewClock {
        per_unit: 10.0,
        grid,
    }
}
fn grid(origin: f64) -> PreviewGrid {
    PreviewGrid {
        step: 100.0,
        at: (0..64).map(|b| b * 1000).collect(),
        origin,
        line: 0.0,
    }
}

fn own(log: &Log, pattern: PreviewPattern, clock: PreviewClock) -> PreviewBody {
    PreviewBody::Notes {
        pattern,
        voice: PreviewVoice::Own(Keys::logging(log)),
        clock,
    }
}

struct Rig {
    engine: Engine,
    handle: EngineHandle,
    preview: PreviewHandle,
    _worker: DisposalWorker,
}

/// A track with an instrument (node 1, processor 1), playing `events` of its
/// own.
fn rig(log: &Log, events: Vec<Event>) -> Rig {
    let cfg = Config::default();
    let (engine, mut handle, _worker) = Engine::new(cfg);
    let preview = handle.take_preview().unwrap();
    let node = NodeSpec::new(NodeId(1)).chain([ProcId(1)]).events(events);
    let program = ProgramBuilder::new(1)
        .node(node)
        .proc(ProcSpec::new(ProcId(1)))
        .build()
        .unwrap();
    let cells = Cells::for_program(&program, &cfg, |_| false, |_| Some(Keys::logging(log)));
    handle
        .publish(ProgramUpdate { program, cells })
        .ok()
        .unwrap();
    Rig {
        engine,
        handle,
        preview,
        _worker,
    }
}

impl Rig {
    fn run(&mut self, frames: usize) -> Vec<f32> {
        let (mut l, mut r) = (vec![0.0; frames], vec![0.0; frames]);
        for (l, r) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
            self.engine.render(l, r);
        }
        l
    }
}

fn ramp(n: usize) -> Arc<Source> {
    Source::mono((0..n).map(|i| (i + 1) as f32 / n as f32).collect())
}
fn audio(source: &Arc<Source>, start: Option<u64>) -> PreviewBody {
    PreviewBody::Audio {
        looped: false,
        source: Arc::clone(source),
        start,
    }
}

#[test]
fn a_sample_plays_once_with_the_transport_stopped_and_then_reports_idle() {
    let log = Log::default();
    let mut rig = rig(&log, vec![]);
    let src = ramp(1000);
    rig.preview.play(PreviewCell::new(7, audio(&src, None)));
    let out = rig.run(512);
    assert_eq!(
        out[0],
        1.0 / 1000.0,
        "from its first sample, on the next block"
    );
    assert_eq!(out[511], 0.512);
    let now = rig.preview.reading();
    assert_eq!((now.id, now.state), (7, PreviewState::Playing));
    assert_eq!(now.position, 512.0);

    let rest = rig.run(1024);
    assert_eq!(rest[487], 1.0);
    assert!(rest[488..].iter().all(|s| *s == 0.0));
    assert_eq!(rig.preview.reading().state, PreviewState::Idle);
    assert!(!rig.engine.playing() && rig.engine.playhead() == 0);
}

#[test]
fn more_of_a_file_can_arrive_while_its_start_is_playing() {
    let log = Log::default();
    let mut rig = rig(&log, vec![]);
    let whole: Vec<f32> = (0..4000).map(|i| i as f32).collect();
    let start = Source::mono(whole[..600].to_vec());
    rig.preview.play(PreviewCell::new(3, audio(&start, None)));
    let mut out = rig.run(512);
    assert!(rig.preview.extend(2, Source::mono(vec![9.0; 9])), "not it");
    assert!(rig.preview.extend(3, Source::mono(whole.clone())));
    out.extend(rig.run(1024));
    assert_eq!(out, whole[..1536]);
    drop(start);
    rig.preview.tidy();
}

#[test]
fn the_last_word_gets_through_to_an_engine_that_was_not_listening() {
    let log = Log::default();
    let mut rig = rig(&log, vec![]);
    let long = Source::mono(vec![1.0; 48_000]);
    for i in 1..=60 {
        rig.preview.set_gain(i as f32 * 0.01);
        rig.preview
            .play(PreviewCell::new(i, audio(&ramp(10), None)));
        rig.preview.extend(i, Arc::clone(&long));
    }
    for _ in 0..12 {
        rig.run(256);
        rig.preview.tidy();
    }
    assert_eq!(rig.preview.reading().id, 60);
    assert!((rig.run(256)[0] - 0.6).abs() < 1e-6);
    for _ in 0..40 {
        rig.preview.set_gain(0.1);
        rig.preview.set_gain(0.9);
    }
    rig.preview.stop();
    for _ in 0..12 {
        rig.run(256);
        rig.preview.tidy();
    }
    assert_eq!(rig.preview.reading().state, PreviewState::Idle);
    assert_eq!(rig.run(256)[0], 0.0);
}

#[test]
fn replacing_one_fades_it_out_under_the_next() {
    let log = Log::default();
    let mut rig = rig(&log, vec![]);
    let flat = |v: f32| Source::mono(vec![v; 48_000]);
    rig.preview
        .play(PreviewCell::new(1, audio(&flat(0.5), None)));
    rig.run(512);
    rig.preview
        .play(PreviewCell::new(2, audio(&flat(0.25), None)));
    let out = rig.run(1024);
    assert!((out[0] - 0.75).abs() < 0.01, "both, at the join");
    let step = out
        .windows(2)
        .map(|w| (w[0] - w[1]).abs())
        .fold(0.0, f32::max);
    assert!(step < 0.01, "and no jump in it: {step}");
    assert!((out[1000] - 0.25).abs() < 1e-6);

    rig.preview.stop();
    let out = rig.run(1024);
    assert!(out[0] > 0.2 && out[600..].iter().all(|s| *s == 0.0));
}

#[test]
fn a_volume_change_is_ramped_and_applies_to_the_preview_alone() {
    let log = Log::default();
    let mut rig = rig(&log, vec![]);
    rig.preview.set_gain(0.5);
    let src = Source::mono(vec![1.0; 48_000]);
    rig.preview.play(PreviewCell::new(1, audio(&src, None)));
    assert_eq!(rig.run(256)[0], 0.5);
    rig.preview.set_gain(1.0);
    let out = rig.run(512);
    assert!(out[0] < 0.51 && out[255] > 0.99 && out[300] == 1.0);
}

#[test]
fn a_sample_waits_for_the_bar_it_was_told_to_start_on() {
    let log = Log::default();
    let mut rig = rig(&log, vec![]);
    rig.engine.set_playing(true);
    rig.run(512);
    let src = Source::mono(vec![0.5; 10_000]);
    rig.preview
        .play(PreviewCell::new(1, audio(&src, Some(1000))));
    rig.run(256);
    assert_eq!(rig.preview.reading().state, PreviewState::Waiting);
    let out = rig.run(512); // from 768
    assert!(out[..232].iter().all(|s| *s == 0.0));
    assert_eq!(out[232], 0.5, "on sample 1000 exactly");

    rig.engine.set_playing(false);
    rig.run(512);
    assert_eq!(rig.run(256)[0], 0.0, "it was following, so it stops too");
}

#[test]
fn a_pattern_plays_its_notes_through_an_instrument_of_its_own() {
    let (track, mine) = (Log::default(), Log::default());
    let mut rig = rig(&track, vec![]);
    rig.preview
        .play(PreviewCell::new(1, own(&mine, four(false), clock(None))));
    let out = rig.run(6000);
    assert_eq!(ons(&mine), [(0, 60), (1000, 61), (2000, 62), (3000, 63)]);
    assert_eq!(offs(&mine), [(500, 60), (1500, 61), (2500, 62), (3500, 63)]);
    assert!(ons(&track).is_empty(), "the track is none the wiser");
    assert!(out[100] == 0.25 && out[5900] == 0.0);
}

#[test]
fn a_loop_goes_round_and_ends_what_is_sounding_at_its_end() {
    let (track, mine) = (Log::default(), Log::default());
    let mut rig = rig(&track, vec![]);
    let long = PreviewPattern::new(vec![(0.0, on(60)), (500.0, off(60))], 100.0, true);
    rig.preview
        .play(PreviewCell::new(1, own(&mine, long, clock(None))));
    rig.run(3500);
    let starts: Vec<u32> = ons(&mine).iter().map(|e| e.0).collect();
    assert_eq!(starts.len(), 4);
    for (i, at) in starts.iter().enumerate() {
        assert!(at.abs_diff(i as u32 * 1000) <= 1, "{starts:?}");
    }
    assert_eq!(offs(&mine).len(), 3);
}

#[test]
fn a_loop_started_while_rolling_waits_for_its_line_and_then_keeps_to_the_grid() {
    let (track, mine) = (Log::default(), Log::default());
    let mut rig = rig(&track, vec![]);
    rig.engine.set_playing(true);
    rig.run(512);
    // Told to begin on beat 2, sample 2000. Its own log starts there too.
    rig.preview.play(PreviewCell::new(
        1,
        own(&mine, four(true), clock(Some(grid(200.0)))),
    ));
    rig.run(1280); // to 1792
    assert!(ons(&mine).is_empty());
    assert_eq!(rig.preview.reading().state, PreviewState::Waiting);
    rig.run(5000);
    // The instrument first ran in the block from 1792.
    let at: Vec<(u32, u8)> = ons(&mine).iter().map(|(f, p)| (f + 1792, *p)).collect();
    assert_eq!(
        at,
        [(2000, 60), (3000, 61), (4000, 62), (5000, 63), (6000, 60)]
    );
}

#[test]
fn a_locate_moves_the_loop_with_the_song_and_hangs_nothing() {
    let (track, mine) = (Log::default(), Log::default());
    let mut rig = rig(&track, vec![]);
    rig.engine.set_playing(true);
    rig.preview.play(PreviewCell::new(
        1,
        own(&mine, four(true), clock(Some(grid(0.0)))),
    ));
    rig.run(256); // 60 is down
    mine.lock().unwrap().clear();
    rig.engine.seek(6900);
    rig.run(256); // 6900..7156
    assert_eq!(offs(&mine).first(), Some(&(256, 60)), "let go at the jump");
    assert_eq!(ons(&mine), [(356, 63)], "beat 7 is the pattern's fourth");
}

#[test]
fn played_once_means_once_whatever_the_transport_does() {
    let (track, mine) = (Log::default(), Log::default());
    let mut rig = rig(&track, vec![]);
    rig.engine.set_playing(true);
    rig.preview.play(PreviewCell::new(
        1,
        own(&mine, four(false), clock(Some(grid(0.0)))),
    ));
    rig.run(1536);
    rig.engine.seek(0); // a loop came round
    rig.run(1536);
    rig.engine.seek(0);
    rig.run(2048);
    assert_eq!(ons(&mine), [(0, 60), (1000, 61), (2000, 62), (3000, 63)]);
    assert_eq!(offs(&mine), [(500, 60), (1500, 61), (2500, 62), (3500, 63)]);
}

#[test]
fn a_line_that_never_comes_is_not_waited_for() {
    for looped in [true, false] {
        let (track, mine) = (Log::default(), Log::default());
        let mut rig = rig(&track, vec![]);
        rig.engine.set_playing(true);
        rig.run(1024);
        rig.preview.play(PreviewCell::new(
            1,
            own(&mine, four(looped), clock(Some(grid(400.0)))),
        ));
        rig.run(512);
        assert!(ons(&mine).is_empty());
        rig.engine.seek(0); // the loop ended on the very line it waited for
        rig.run(256);
        assert_eq!(ons(&mine), [(0, 60)], "looped: {looped}");
    }
}

#[test]
fn a_tempo_edit_moves_the_clock_under_a_loop_that_is_playing() {
    let (track, mine) = (Log::default(), Log::default());
    let mut rig = rig(&track, vec![]);
    rig.engine.set_playing(true);
    rig.preview.play(PreviewCell::new(
        5,
        own(&mine, four(true), clock(Some(grid(0.0)))),
    ));
    rig.run(1024);
    let slow = PreviewGrid {
        step: 100.0,
        at: (0..64).map(|b| b * 2000).collect(),
        origin: 0.0,
        line: 0.0,
    };
    assert!(rig.preview.retime(5, clock(Some(slow))));
    mine.lock().unwrap().clear();
    rig.run(3200);
    let at: Vec<u8> = ons(&mine).iter().map(|e| e.1).collect();
    assert_eq!(at, [61, 62], "beats at 2000 and 4000 now");
}

#[test]
fn in_context_the_notes_go_to_the_tracks_own_instrument_and_stop_cleanly() {
    let track = Log::default();
    let mut rig = rig(&track, vec![]);
    rig.preview.play(PreviewCell::new(
        1,
        PreviewBody::Notes {
            pattern: four(true),
            voice: PreviewVoice::Node(NodeId(1), Alone::Yes),
            clock: clock(None),
        },
    ));
    rig.run(1256); // 61 is down
    assert_eq!(ons(&track), [(0, 60), (1000, 61)]);
    rig.preview.stop();
    rig.run(256);
    assert_eq!(offs(&track).last().unwrap().1, 61, "nothing left hanging");
    rig.run(2000);
    assert_eq!(ons(&track).len(), 2);
}

#[test]
fn in_context_the_tracks_own_notes_are_held_back_or_not_as_asked() {
    let ev = |at: u64, ev| Event { at, ev };
    let mine = vec![
        ev(100, on(40)),
        ev(700, off(40)),
        ev(1100, on(41)),
        ev(1200, off(41)),
        ev(5000, on(42)),
    ];
    for (alone, want) in [
        (Alone::Yes, vec![40, 60, 61, 42]),
        (Alone::No, vec![40, 60, 41, 61, 42]),
    ] {
        let track = Log::default();
        let mut rig = rig(&track, mine.clone());
        rig.engine.set_playing(true);
        rig.run(512);
        rig.preview.play(PreviewCell::new(
            1,
            PreviewBody::Notes {
                pattern: four(true),
                voice: PreviewVoice::Node(NodeId(1), alone),
                clock: clock(None),
            },
        ));
        rig.run(1536);
        rig.preview.stop();
        rig.run(4096);
        let heard: Vec<u8> = ons(&track).iter().map(|e| e.1).collect();
        assert_eq!(heard, want, "{alone:?}");
        assert!(
            offs(&track).iter().any(|e| e.1 == 40),
            "a note already sounding still ends"
        );
    }
}

#[test]
fn a_bounce_does_not_hear_it_and_the_meters_do_not_see_it() {
    let log = Log::default();
    let mut rig = rig(&log, vec![]);
    let src = Source::mono(vec![0.9; 48_000]);
    rig.preview.play(PreviewCell::new(1, audio(&src, None)));
    assert!(rig.run(512)[300] > 0.8);
    let master = rig.handle.shared().take_master();
    assert_eq!(master.max_peak(), 0.0, "the programme's meter is silent");
    let (mut l, mut r) = (Vec::new(), Vec::new());
    rig.engine.render_offline(0, 4096, &mut l, &mut r);
    assert!(l.iter().chain(&r).all(|s| *s == 0.0));
    assert!(rig.run(256)[0] > 0.8, "and it carries on afterwards");
}

#[test]
fn nothing_about_it_allocates_on_the_audio_thread_and_it_comes_back_to_be_dropped() {
    let cfg = Config::default();
    let (mut engine, mut handle, _worker) = Engine::new(cfg);
    let mut preview = handle.take_preview().unwrap();
    let dropped = Arc::new(AtomicUsize::new(0));
    let program = ProgramBuilder::new(1)
        .node(NodeSpec::new(NodeId(1)).chain([ProcId(1)]))
        .proc(ProcSpec::new(ProcId(1)))
        .build()
        .unwrap();
    let cells = Cells::for_program(&program, &cfg, |_| false, |_| Some(Keys::quiet()));
    handle
        .publish(ProgramUpdate { program, cells })
        .ok()
        .unwrap();
    let mut out = vec![0.0f32; 512];
    engine.render_interleaved(&mut out, 2);

    let voices = [true, false, true, false];
    for (i, own) in voices.iter().enumerate() {
        let voice = match own {
            true => PreviewVoice::Own(Box::new(Keys {
                log: None,
                down: 0,
                dropped: Some(Arc::clone(&dropped)),
                at: 0,
            })),
            false => PreviewVoice::Node(NodeId(1), Alone::Yes),
        };
        let cell = PreviewCell::new(
            i as u64,
            PreviewBody::Notes {
                pattern: four(true),
                voice,
                clock: clock(Some(grid(0.0))),
            },
        );
        preview.play(cell);
        preview.retime(i as u64, clock(None));
        let (_, report) = count_allocs(|| {
            for _ in 0..20 {
                engine.render_interleaved(&mut out, 2);
            }
        });
        assert_eq!(report.count, 0, "playing, replacing: {report}");
        assert_eq!(report.bytes, 0);
    }
    assert_eq!(
        dropped.load(Ordering::SeqCst),
        1,
        "the first came back and went when the second message was sent; the \
         other is waiting in the ring"
    );
    preview.stop();
    let (_, report) = count_allocs(|| {
        for _ in 0..20 {
            engine.render_interleaved(&mut out, 2);
        }
    });
    assert_eq!(report.count, 0, "stopping: {report}");
    preview.tidy();
    assert_eq!(dropped.load(Ordering::SeqCst), 2);
}

#[test]
fn an_idle_player_renders_the_same_samples_as_one_never_asked() {
    // Bit for bit: what a mix sounds like does not depend on a browser having
    // been open.
    let render = |touch: bool| {
        let log = Log::default();
        let ev = |at: u64, ev| Event { at, ev };
        let mut rig = rig(&log, vec![ev(700, on(40)), ev(3000, off(40))]);
        if touch {
            let src = ramp(100);
            rig.preview.play(PreviewCell::new(1, audio(&src, None)));
        }
        rig.run(512);
        rig.engine.seek(0);
        rig.engine.set_playing(true);
        rig.run(4096)
    };
    assert_eq!(render(false), render(true));
}
