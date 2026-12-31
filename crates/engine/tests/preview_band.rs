//! Several patterns previewed together, and revised while they play.

use std::sync::{Arc, Mutex};

use applause_engine::preview::*;
use applause_engine::*;
use applause_plugin::NoteExpr;
use applause_rt::alloc::{count_allocs, CountingAllocator};

#[global_allocator]
static ALLOC: CountingAllocator = CountingAllocator::system();

/// What an instrument was told: when, which pitch, and whether it began.
type Log = Arc<Mutex<Vec<(u32, u8, bool)>>>;

/// Writes down what it is told, and sounds while a key is down.
struct Keys {
    log: Option<Log>,
    down: i32,
    at: u32,
}

fn keys(log: &Log) -> PreviewVoice {
    let log = Some(Arc::clone(log));
    let (down, at) = (0, 0);
    PreviewVoice::Own(Box::new(Keys { log, down, at }))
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
        for ev in notes {
            assert!(ev.frame() >= last, "events in order: {notes:?}");
            last = ev.frame();
            let (pitch, on) = match ev {
                NoteEvent::On { pitch, .. } => (*pitch, true),
                NoteEvent::Off { pitch, .. } => (*pitch, false),
                _ => continue,
            };
            self.down += if on { 1 } else { -1 };
            if let Some(log) = &self.log {
                log.lock().unwrap().push((self.at + last, pitch, on));
            }
        }
        self.at += l.len() as u32;
        let s = if self.down > 0 { 0.25 } else { 0.0 };
        l.fill(s);
        r.fill(s);
    }
}

/// Writes down where in the song it is told it is.
struct Traveller(Arc<Mutex<Vec<SongPosition>>>);

impl Plugin for Traveller {
    fn kind(&self) -> PluginKind {
        PluginKind::Instrument
    }
    fn name(&self) -> &str {
        "traveller"
    }
    fn prepare(&mut self, _sr: f32, _b: usize) {}
    fn set_song(&mut self, song: &[SongPosition]) {
        self.0.lock().unwrap().extend(song);
    }
    fn process(&mut self, _l: &mut [f32], _r: &mut [f32], _notes: &[NoteEvent]) {}
}

/// Writes down everything it is told and when, on the sample.
struct Scribe(Arc<Mutex<Vec<(u32, NoteEvent)>>>, u32);

impl Plugin for Scribe {
    fn kind(&self) -> PluginKind {
        PluginKind::Instrument
    }
    fn name(&self) -> &str {
        "scribe"
    }
    fn prepare(&mut self, _sr: f32, _b: usize) {}
    fn process(&mut self, l: &mut [f32], _r: &mut [f32], notes: &[NoteEvent]) {
        let at = |ev: &NoteEvent| (self.1 + ev.frame(), ev.on_frame(0));
        self.0.lock().unwrap().extend(notes.iter().map(at));
        self.1 += l.len() as u32;
    }
}

/// Notes of `(pitch, from, to)`, in units of which there are a hundred a beat
/// and four lines a beat.
fn pattern(notes: &[(u8, f64, f64)], len: f64) -> PreviewPattern {
    let events = notes.iter().flat_map(|&(pitch, from, to)| {
        let (frame, velocity) = (0, 0.8);
        let on = NoteEvent::On {
            frame,
            pitch,
            velocity,
            channel: 0,
        };
        [(from, on), (to, NoteEvent::Off { frame, pitch, channel: 0 })]
    });
    PreviewPattern::new(events.collect(), len, true).with_step(25.0)
}

fn part(log: &Log, pattern: PreviewPattern) -> PreviewPart {
    PreviewPart {
        pattern,
        voice: keys(log),
        sides: (1.0, 1.0),
    }
}

/// Every beat a thousand samples; with a timeline, it is come in on at `line`.
fn clock(line: Option<f64>) -> PreviewClock {
    PreviewClock {
        per_unit: 10.0,
        grid: line.map(|line| PreviewGrid {
            step: 100.0,
            at: (0..64).map(|b| b * 1000).collect(),
            origin: 0.0,
            line,
        }),
    }
}

struct Rig {
    engine: Engine,
    preview: PreviewHandle,
    _handle: EngineHandle,
    _worker: DisposalWorker,
}

fn rig() -> Rig {
    let (engine, mut handle, _worker) = Engine::new(Config::default());
    let preview = handle.take_preview().unwrap();
    Rig {
        engine,
        preview,
        _handle: handle,
        _worker,
    }
}

impl Rig {
    fn band(&mut self, parts: Vec<PreviewPart>, clock: PreviewClock) {
        let body = PreviewBody::Band { parts, clock };
        self.preview.play(PreviewCell::new(1, body));
    }

    fn run(&mut self, frames: usize) -> Vec<f32> {
        let (mut l, mut r) = (vec![0.0; frames], vec![0.0; frames]);
        for (l, r) in l.chunks_mut(250).zip(r.chunks_mut(250)) {
            self.engine.render(l, r);
        }
        l
    }
}

fn said(log: &Log) -> Vec<(u32, u8, bool)> {
    std::mem::take(&mut log.lock().unwrap())
}

/// An instrument that moves with the bars does so in a preview, and the bars
/// are counted on when the pattern goes round.
#[test]
fn an_instrument_is_told_where_in_the_song_it_is() {
    let told = Arc::new(Mutex::new(Vec::new()));
    let mut rig = rig();
    let part = PreviewPart {
        pattern: pattern(&[(60, 0.0, 50.0)], 800.0),
        voice: PreviewVoice::Own(Box::new(Traveller(Arc::clone(&told)))),
        sides: (1.0, 1.0),
    };
    let body = PreviewBody::Band {
        parts: vec![part],
        clock: clock(None),
    };
    let cell = PreviewCell::new(1, body).counting(100.0, (3, 4));
    rig.preview.play(cell);
    rig.run(9000);
    let told = told.lock().unwrap();
    let at = |frames: usize| told[frames / 250];
    assert_eq!((at(0).beat, at(0).bar, at(0).meter), (0.0, 0, (3, 4)));
    assert_eq!((at(4500).beat, at(4500).bar), (4.5, 1));
    assert_eq!(at(4500).bar_start, 3.0);
    let bpm = f64::from(Config::default().sample_rate) * 60.0 / 1000.0;
    assert!((at(4500).tempo - bpm).abs() < 1e-6, "{}", at(4500).tempo);
    assert!((at(8500).beat - 8.5).abs() < 1e-6, "{}", at(8500).beat);
}

#[test]
fn three_parts_play_together_each_through_its_own() {
    let logs = [Log::default(), Log::default(), Log::default()];
    let mut rig = rig();
    let parts = logs.iter().zip([36, 40, 60]);
    let parts = parts.map(|(log, p)| part(log, pattern(&[(p, 100.0, 150.0)], 400.0)));
    rig.band(parts.collect(), clock(None));
    let out = rig.run(1250);
    for (log, p) in logs.iter().zip([36, 40, 60]) {
        assert_eq!(said(log), [(1000, p, true)], "on the same sample");
    }
    assert_eq!(out[1100], 0.75, "and they are added up");
}

/// A wheel comes before the note and its own modulation after it, and both are
/// found again when the pattern goes round and when one takes over in the middle.
#[test]
fn a_wheel_and_a_notes_own_modulation_are_played_and_picked_up() {
    let told = Arc::new(Mutex::new(Vec::new()));
    let cc = |value| NoteEvent::Cc {
        frame: 0,
        controller: 1,
        value,
        channel: applause_plugin::EVERY_CHANNEL,
    };
    let bent = |value| NoteEvent::Expression {
        frame: 0,
        pitch: 60,
        which: NoteExpr::Modulation,
        value,
    };
    let on = NoteEvent::On {
        frame: 0,
        pitch: 60,
        velocity: 0.8,
        channel: 0,
    };
    let off = NoteEvent::Off {
        frame: 0,
        pitch: 60,
        channel: 0,
    };
    let events = vec![
        (0.0, bent(0.1)),
        (0.0, on),
        (100.0, bent(0.6)),
        (200.0, cc(90)),
        (300.0, off),
    ];
    let whole = || PreviewPattern::new(events.clone(), 410.0, true).with_step(25.0);
    let play = |pattern| {
        let mut rig = rig();
        let part = PreviewPart {
            pattern,
            voice: PreviewVoice::Own(Box::new(Scribe(Arc::clone(&told), 0))),
            sides: (1.0, 1.0),
        };
        rig.band(vec![part], clock(None));
        rig
    };
    let said = || std::mem::take(&mut *told.lock().unwrap());
    play(whole()).run(4200);
    let round = [
        (0, cc(0)),
        (0, on),
        (0, bent(0.1)),
        (1000, bent(0.6)),
        (2000, cc(90)),
        (3000, off),
        (4100, cc(0)),
        (4100, on),
        (4100, bent(0.1)),
    ];
    assert_eq!(said(), round);

    let mut rig = play(pattern(&[], 400.0));
    rig.run(2100);
    rig.preview.revise(1, vec![whole()]);
    rig.run(400);
    assert_eq!(said(), [(2250, cc(90)), (2250, on), (2250, bent(0.6))]);
}

#[test]
fn a_part_is_as_loud_as_it_was_asked_to_be() {
    let log = Log::default();
    let mut rig = rig();
    let mut quiet = part(&log, pattern(&[(60, 0.0, 300.0)], 400.0));
    quiet.sides = (0.5, 0.5);
    rig.band(vec![quiet], clock(None));
    assert_eq!(rig.run(500)[400], 0.125);
}

#[test]
fn a_revision_takes_over_on_the_next_line_and_what_goes_on_is_not_struck_again() {
    let log = Log::default();
    let mut rig = rig();
    // Two long notes; one of them is another note after the knob is turned.
    let was = pattern(&[(60, 0.0, 400.0), (64, 0.0, 400.0)], 400.0);
    rig.band(vec![part(&log, was)], clock(None));
    rig.run(1100);
    assert_eq!(said(&log), [(0, 60, true), (0, 64, true)]);
    let now = pattern(&[(60, 0.0, 200.0), (65, 0.0, 400.0)], 400.0);
    rig.preview.revise(1, vec![now]);
    rig.run(1150);
    // 110 units in, the next line is at 125. The new 60 is shorter, and is
    // ended where the new one ends.
    assert_eq!(
        said(&log),
        [(1250, 64, false), (1250, 65, true), (2000, 60, false)]
    );
    rig.run(1750);
    assert_eq!(said(&log), [(3999, 65, false)], "at the end of the pattern");
}

#[test]
fn turning_a_knob_quickly_is_one_change_a_line_and_the_last_one_wins() {
    let log = Log::default();
    let mut rig = rig();
    rig.band(
        vec![part(&log, pattern(&[(60, 0.0, 400.0)], 400.0))],
        clock(None),
    );
    rig.run(500);
    said(&log);
    // Sixty a second, for a fifth of a second.
    for i in 0..10 {
        let p = pattern(&[(70 + i, 0.0, 400.0)], 400.0);
        rig.preview.revise(1, vec![p]);
        rig.run(20);
    }
    rig.run(300);
    let said = said(&log);
    assert!(said.len() <= 4, "not a pile-up: {said:?}");
    assert_eq!(said.last(), Some(&(750, 79, true)), "{said:?}");
    let down: i32 = said.iter().map(|e| if e.2 { 1 } else { -1 }).sum();
    assert_eq!(down, 0, "one ended for each begun: {said:?}");
}

#[test]
fn a_revision_before_the_first_sound_is_simply_what_is_played() {
    let log = Log::default();
    let mut rig = rig();
    rig.band(
        vec![part(&log, pattern(&[(60, 0.0, 50.0)], 400.0))],
        clock(None),
    );
    rig.preview
        .revise(1, vec![pattern(&[(62, 0.0, 50.0)], 400.0)]);
    rig.run(250);
    assert_eq!(said(&log), [(0, 62, true)]);
}

#[test]
fn a_part_can_be_silenced_and_brought_back_in_the_middle_of_a_note() {
    let log = Log::default();
    let mut rig = rig();
    let full = || pattern(&[(60, 0.0, 400.0)], 400.0);
    rig.band(vec![part(&log, full())], clock(None));
    rig.run(250);
    rig.preview.revise(1, vec![pattern(&[], 400.0)]);
    rig.run(500);
    assert_eq!(said(&log), [(0, 60, true), (250, 60, false)]);
    rig.preview.revise(1, vec![full()]);
    rig.run(500);
    assert_eq!(said(&log), [(750, 60, true)], "where it would have been");
}

#[test]
fn a_part_written_along_the_song_comes_in_where_it_is_told_and_follows_a_locate() {
    let log = Log::default();
    let mut rig = rig();
    rig.engine.set_playing(true);
    // A note to each of sixteen beats, and one held across the line.
    let mut notes: Vec<(u8, f64, f64)> = (0..16)
        .map(|b| (40 + b as u8, b as f64 * 100.0, b as f64 * 100.0 + 50.0))
        .collect();
    notes.push((90, 150.0, 450.0));
    rig.band(
        vec![part(&log, pattern(&notes, 1600.0))],
        clock(Some(200.0)),
    );
    rig.run(1750);
    assert_eq!(rig.preview.reading().state, PreviewState::Waiting);
    rig.run(750);
    // (The instrument has counted from when it was first asked for anything.)
    assert_eq!(said(&log), [(0, 90, true), (0, 42, true)]);
    assert!((rig.preview.reading().position - 250.0 / 1600.0).abs() < 1e-4);
    // Somewhere else in the song it is that part of the pattern.
    rig.engine.seek(10_000);
    rig.run(250);
    let now = said(&log);
    assert!(
        now.contains(&(500, 90, false)) && now.contains(&(500, 50, true)),
        "{now:?}"
    );
}

#[test]
fn at_rest_it_goes_round_its_stretch_and_joins_the_song_when_that_starts() {
    let log = Log::default();
    let mut rig = rig();
    let notes: Vec<(u8, f64, f64)> = (0..16)
        .map(|b| (40 + b as u8, b as f64 * 100.0, b as f64 * 100.0 + 50.0))
        .collect();
    let p = pattern(&notes, 1600.0).resting(800.0, 1000.0);
    rig.band(vec![part(&log, p)], clock(Some(0.0)));
    rig.run(4000);
    let ons = |log: &Log| -> Vec<u8> {
        let all = said(log).into_iter().filter(|e| e.2);
        all.map(|e| e.1).collect()
    };
    assert_eq!(ons(&log), [48, 49, 48, 49]);
    assert!((0.5..0.63).contains(&rig.preview.reading().position));
    rig.engine.seek(12_000);
    rig.engine.set_playing(true);
    rig.run(2000);
    assert_eq!(ons(&log), [52, 53], "what the song has there");
}

#[test]
fn a_revision_may_be_another_length() {
    let log = Log::default();
    let mut rig = rig();
    rig.band(
        vec![part(&log, pattern(&[(60, 0.0, 50.0)], 100.0))],
        clock(None),
    );
    rig.run(2500);
    said(&log);
    // Three times round, it becomes a pattern twice as long: 25 units after
    // the line at 250 is 275 of 200, or 75.
    let long = pattern(&[(61, 75.0, 80.0), (62, 175.0, 180.0)], 200.0);
    rig.preview.revise(1, vec![long]);
    rig.run(2000);
    let ons: Vec<_> = said(&log).into_iter().filter(|e| e.2).collect();
    assert_eq!(ons, [(2750, 61, true), (3750, 62, true)]);
}

#[test]
fn revising_allocates_nothing_on_the_audio_thread() {
    let log = Log::default();
    let mut rig = rig();
    let notes: Vec<(u8, f64, f64)> = (0..40).map(|p| (p + 30, 0.0, 390.0)).collect();
    let quiet = || {
        PreviewVoice::Own(Box::new(Keys {
            log: None,
            down: 0,
            at: 0,
        }) as Box<dyn Plugin>)
    };
    let parts = (0..3).map(|_| PreviewPart {
        pattern: pattern(&notes, 400.0),
        voice: quiet(),
        sides: (1.0, 1.0),
    });
    rig.band(parts.collect(), clock(None));
    rig.run(500);
    for i in 0..20 {
        let other: Vec<_> = notes.iter().map(|n| (n.0 + i % 3, n.1, n.2)).collect();
        let patterns = (0..3).map(|_| pattern(&other, 400.0)).collect();
        rig.preview.revise(1, patterns);
        let (mut l, mut r) = ([0.0f32; 250], [0.0f32; 250]);
        let (_, report) = count_allocs(|| rig.engine.render(&mut l, &mut r));
        assert_eq!(report.count, 0, "{report}");
    }
    drop(log);
}

#[test]
fn a_revision_with_the_wrong_number_of_parts_changes_nothing() {
    let log = Log::default();
    let mut rig = rig();
    rig.band(
        vec![part(&log, pattern(&[(60, 0.0, 400.0)], 400.0))],
        clock(None),
    );
    rig.run(250);
    rig.preview.revise(1, vec![]);
    rig.run(500);
    assert_eq!(said(&log), [(0, 60, true)]);
}
