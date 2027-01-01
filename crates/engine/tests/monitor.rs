//! **What the operator hears** — the metronome, the count-in, and the monitor
//! section.
//!
//! All three are live only. A bounce renders the mix, not what the person at
//! the desk happens to be listening through, so each is also asserted absent
//! from an offline render.
//!
//! The rig renders in blocks of 700 samples, which divides none of the periods
//! used here: a click or a count-in that only worked on a block boundary would
//! fail.

use applause_engine_shared as _;

use std::sync::Arc;

use applause_engine::*;

/// The rig's block size — deliberately awkward.
const BLOCK: usize = 700;

/// A constant on each side, so a monitor stage can be read off any sample.
struct Dc {
    l: f32,
    r: f32,
}

impl Plugin for Dc {
    fn kind(&self) -> PluginKind {
        PluginKind::Instrument
    }
    fn name(&self) -> &str {
        "dc"
    }
    fn prepare(&mut self, _sr: f32, _block: usize) {}
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _notes: &[NoteEvent]) {
        l.fill(self.l);
        r.fill(self.r);
    }
}

struct Rig {
    cfg: Config,
    engine: Engine,
    handle: EngineHandle,
    _worker: DisposalWorker,
    started: bool,
}

impl Rig {
    fn new() -> Self {
        let cfg = Config::default();
        let (engine, handle, worker) = Engine::new(cfg);
        Self {
            cfg,
            engine,
            handle,
            _worker: worker,
            started: false,
        }
    }

    /// Publish a program. `source` puts a [`Dc`] on node 1 the first time; a
    /// later load carries it.
    fn load(&mut self, program: Arc<Program>, source: Option<(f32, f32)>) {
        let carry = self.started;
        let cells = Cells::for_program(
            &program,
            &self.cfg,
            |_| carry,
            |_| {
                let (l, r) = source?;
                (!carry).then(|| Box::new(Dc { l, r }) as Box<dyn Plugin>)
            },
        );
        self.started = true;
        self.handle
            .publish(ProgramUpdate { program, cells })
            .ok()
            .expect("ring has room");
    }

    /// Render `frames` samples in [`BLOCK`]s and hand them back.
    fn render(&mut self, frames: usize) -> (Vec<f32>, Vec<f32>) {
        let (mut l, mut r) = (vec![0.0; frames], vec![0.0; frames]);
        let mut at = 0;
        while at < frames {
            let n = BLOCK.min(frames - at);
            self.engine.render(&mut l[at..at + n], &mut r[at..at + n]);
            at += n;
        }
        (l, r)
    }
}

fn span(start: u64, period: f64, accent_every: u32) -> ClickSpan {
    ClickSpan::new(start, period, accent_every)
}

/// No nodes at all: whatever comes out is the click.
fn click_program(generation: u64, spans: Vec<ClickSpan>) -> Arc<Program> {
    let mut b = ProgramBuilder::new(generation);
    b.click(spans);
    b.build().unwrap()
}

/// One node playing a [`Dc`], through a unity master, into `monitor`.
fn source_program(generation: u64, monitor: Monitor) -> Arc<Program> {
    let mut b = ProgramBuilder::new(generation);
    b.master(MasterPlan {
        pan_law: PanLaw::ZeroDb,
        ..MasterPlan::default()
    })
    .monitor(monitor)
    .proc(ProcSpec::new(ProcId(1)))
    .node(NodeSpec::new(NodeId(1)).chain([ProcId(1)]));
    b.build().unwrap()
}

/// Where each click starts. A click opens on `sin(0)`, so its first sample is
/// silent and the sound begins one sample later; between clicks the output is
/// exactly zero, which is what makes the edges readable.
fn clicks(x: &[f32]) -> Vec<usize> {
    (1..x.len())
        .filter(|&i| x[i] != 0.0 && x[i - 1] == 0.0)
        .map(|i| i - 1)
        .collect()
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0, |a, &s| a.max(s.abs()))
}

// ---------------------------------------------------------------------------
// The metronome
// ---------------------------------------------------------------------------

#[test]
fn the_click_lands_on_every_beat_and_accents_the_bar() {
    let mut rig = Rig::new();
    rig.load(click_program(1, vec![span(0, 6000.0, 4)]), None);
    rig.handle.control(Control::Play(true));
    let (l, r) = rig.render(30_000);

    assert_eq!(l, r, "a click is the same on both sides");
    let at = clicks(&l);
    assert_eq!(at, [0, 6000, 12_000, 18_000, 24_000]);

    let peaks: Vec<f32> = at.iter().map(|&t| peak(&l[t..t + 2400])).collect();
    assert!(peaks[0] > peaks[1] * 1.3, "the bar is accented: {peaks:?}");
    assert!(peaks[4] > peaks[3] * 1.3, "and the next bar: {peaks:?}");
    assert_eq!(peaks[1], peaks[2], "every other beat sounds alike");
}

/// The count-in's clicks too, which there are whether the metronome is on or
/// not.
#[test]
fn a_click_is_as_loud_as_it_is_set() {
    let loudest = |db: f32, count: bool| {
        let mut rig = Rig::new();
        let mut b = ProgramBuilder::new(1);
        b.click(if count { Vec::new() } else { vec![span(0, 6000.0, 4)] }).click_level(db);
        rig.load(b.build().unwrap(), None);
        rig.handle.control(match count {
            true => Control::CountIn(bar_of_four()),
            false => Control::Play(true),
        });
        peak(&rig.render(2_000).0)
    };
    for count in [false, true] {
        let (full, half) = (loudest(0.0, count), loudest(-6.0206, count));
        assert!(full > 0.3 && (half / full - 0.5).abs() < 0.001, "{full} and {half}");
    }
}

#[test]
fn after_a_locate_the_click_waits_for_the_next_beat() {
    let mut rig = Rig::new();
    rig.load(click_program(1, vec![span(0, 6000.0, 4)]), None);
    // Halfway through beat 2: nothing until beat 3, at 12 000.
    rig.handle.control(Control::Locate(9000));
    rig.handle.control(Control::Play(true));
    let (l, _) = rig.render(6000);
    assert_eq!(clicks(&l), [3000]);
}

#[test]
fn the_click_follows_a_change_of_tempo_and_meter() {
    // A bar of 4 at 6000, then 3/4 at 4000 from 24 000 — which re-bars, so
    // 24 000 is a downbeat and so is the beat three later.
    let mut rig = Rig::new();
    rig.load(
        click_program(1, vec![span(0, 6000.0, 4), span(24_000, 4000.0, 3)]),
        None,
    );
    rig.handle.control(Control::Play(true));
    let (l, _) = rig.render(40_000);

    let at = clicks(&l);
    assert_eq!(
        at,
        [0, 6000, 12_000, 18_000, 24_000, 28_000, 32_000, 36_000]
    );
    let peaks: Vec<f32> = at.iter().map(|&t| peak(&l[t..t + 2000])).collect();
    assert!(
        peaks[4] > peaks[5] * 1.3,
        "the new bar is accented: {peaks:?}"
    );
    assert!(peaks[7] > peaks[6] * 1.3, "and so is the next: {peaks:?}");
}

#[test]
fn a_stretch_that_starts_mid_bar_clicks_on_from_its_place_in_it() {
    // A tempo change half a beat into beat 2 of a bar of 4: the old grid
    // stops there, the new one's first click is on beat 3 — 2000 samples on at
    // the new tempo — and the bar is still accented where it falls.
    let mut rig = Rig::new();
    let late = ClickSpan {
        phase: 2000.0,
        beat: 2,
        ..span(9000, 4000.0, 4)
    };
    rig.load(click_program(1, vec![span(0, 6000.0, 4), late]), None);
    rig.handle.control(Control::Play(true));
    let (l, _) = rig.render(24_000);

    let at = clicks(&l);
    assert_eq!(at, [0, 6000, 11_000, 15_000, 19_000, 23_000]);
    let peaks: Vec<f32> = at.iter().map(|&t| peak(&l[t..t + 1000])).collect();
    assert!(
        peaks[4] > peaks[3] * 1.3,
        "beat 1 of the next bar is the accent: {peaks:?}"
    );
    assert_eq!(peaks[2], peaks[3], "beats 3 and 4 are not: {peaks:?}");
}

#[test]
fn there_is_no_click_while_stopped_or_in_a_bounce() {
    let mut rig = Rig::new();
    rig.load(click_program(1, vec![span(0, 6000.0, 4)]), None);

    let (l, _) = rig.render(12_000);
    assert!(l.iter().all(|&s| s == 0.0), "the transport is stopped");

    let (mut bl, mut br) = (Vec::new(), Vec::new());
    rig.engine.render_offline(0, 30_000, &mut bl, &mut br);
    assert!(
        bl.iter().chain(&br).all(|&s| s == 0.0),
        "a bounce renders the mix, and the click is not in it"
    );
}

#[test]
fn a_program_without_a_grid_does_not_click() {
    let mut rig = Rig::new();
    rig.load(click_program(1, Vec::new()), None);
    rig.handle.control(Control::Play(true));
    let (l, _) = rig.render(30_000);
    assert!(l.iter().all(|&s| s == 0.0));
}

// ---------------------------------------------------------------------------
// The count-in
// ---------------------------------------------------------------------------

fn bar_of_four() -> CountIn {
    CountIn {
        beats: 4,
        period: 6000.0,
        accent_every: 4,
    }
}

#[test]
fn a_count_in_holds_the_transport_for_its_clicks_then_rolls() {
    let mut rig = Rig::new();
    // The metronome is off: a count-in clicks regardless.
    rig.load(click_program(1, Vec::new()), None);
    rig.handle.control(Control::CountIn(bar_of_four()));

    let (first, _) = rig.render(10_100);
    assert!(rig.engine.counting_in());
    assert!(!rig.engine.playing(), "held while counting");
    assert_eq!(rig.engine.playhead(), 0);

    // On to 25 000. The count ends at 24 000, which no block boundary lands
    // on from here: the transport has to start on exactly that sample, from
    // where it was, or the playhead is off by part of a block.
    let (rest, _) = rig.render(14_900);
    let heard: Vec<f32> = first.into_iter().chain(rest).collect();
    let at = clicks(&heard);
    assert_eq!(at, [0, 6000, 12_000, 18_000], "one bar of clicks");
    let peaks: Vec<f32> = at.iter().map(|&t| peak(&heard[t..t + 2400])).collect();
    assert!(peaks[0] > peaks[1] * 1.3, "counting from the downbeat");

    assert!(!rig.engine.counting_in());
    assert!(rig.engine.playing(), "the count is over");
    assert_eq!(
        rig.engine.playhead(),
        1000,
        "rolling from the sample the count ended"
    );
}

#[test]
fn a_stop_cancels_a_count_in() {
    let mut rig = Rig::new();
    rig.load(click_program(1, Vec::new()), None);
    rig.handle.control(Control::CountIn(bar_of_four()));
    let (before, _) = rig.render(10_000);
    rig.handle.control(Control::Play(false));
    let (after, _) = rig.render(30_000);

    assert!(!rig.engine.playing(), "the count never handed over");
    assert_eq!(rig.engine.playhead(), 0);
    assert_eq!(clicks(&before), [0, 6000]);
    assert!(
        clicks(&after).is_empty(),
        "and no click after the stop: {:?}",
        clicks(&after)
    );
}

#[test]
fn a_count_in_while_rolling_changes_nothing() {
    let mut rig = Rig::new();
    rig.load(click_program(1, Vec::new()), None);
    rig.handle.control(Control::Play(true));
    rig.render(1000);
    rig.handle.control(Control::CountIn(bar_of_four()));
    let (l, _) = rig.render(1000);
    assert!(!rig.engine.counting_in());
    assert_eq!(
        rig.engine.playhead(),
        2000,
        "the transport did not stop to count"
    );
    assert!(l.iter().all(|&s| s == 0.0), "and nothing clicked");
}

#[test]
fn a_count_in_and_the_metronome_meet_without_a_gap_or_a_double() {
    // With the metronome on, the count's four clicks are followed by the
    // grid's own — the first of them on the sample the transport starts.
    let mut rig = Rig::new();
    rig.load(click_program(1, vec![span(0, 6000.0, 4)]), None);
    rig.handle.control(Control::CountIn(bar_of_four()));
    let (l, _) = rig.render(36_000);
    assert_eq!(
        clicks(&l),
        [0, 6000, 12_000, 18_000, 24_000, 30_000],
        "one steady pulse across the hand-over"
    );
}

// ---------------------------------------------------------------------------
// The monitor section
// ---------------------------------------------------------------------------

/// Long enough for every fader and the monitor ramp to settle.
const SETTLE: usize = 10_000;

#[test]
fn mono_folds_both_sides_into_the_middle() {
    let mut rig = Rig::new();
    let mono = Monitor {
        mono: true,
        ..Monitor::default()
    };
    rig.load(source_program(1, mono), Some((1.0, 0.0)));
    rig.handle.control(Control::Play(true));
    rig.render(SETTLE);
    let (l, r) = rig.render(1000);
    for (a, b) in l.iter().zip(&r) {
        assert_eq!(a, b, "both sides carry the same signal");
        assert!((a - 0.5).abs() < 1e-3, "the average of 1 and 0: {a}");
    }
}

#[test]
fn dim_drops_the_output_twenty_decibels_and_cut_silences_it() {
    let mut rig = Rig::new();
    rig.load(source_program(1, Monitor::default()), Some((0.5, 0.5)));
    rig.handle.control(Control::Play(true));
    rig.render(SETTLE);
    let (open, _) = rig.render(100);
    assert!((open[99] - 0.5).abs() < 1e-3, "unity: {}", open[99]);

    let dim = Monitor {
        dim: true,
        ..Monitor::default()
    };
    rig.load(source_program(2, dim), None);
    rig.render(SETTLE);
    let (dimmed, _) = rig.render(100);
    assert!((dimmed[99] - 0.05).abs() < 1e-3, "−20 dB: {}", dimmed[99]);

    let cut = Monitor {
        cut: true,
        ..Monitor::default()
    };
    rig.load(source_program(3, cut), None);
    let (ramp, _) = rig.render(SETTLE);
    assert!(
        ramp[0] > 0.0,
        "cut glides rather than clicking: {}",
        ramp[0]
    );
    let (silent, _) = rig.render(100);
    assert!(silent.iter().all(|&s| s == 0.0), "and lands on silence");
}

#[test]
fn the_monitor_section_reaches_the_click_too() {
    // Cut is the operator's "speakers off": the click goes with everything else.
    let mut rig = Rig::new();
    let mut b = ProgramBuilder::new(1);
    b.click(vec![span(0, 6000.0, 4)]).monitor(Monitor {
        cut: true,
        ..Monitor::default()
    });
    rig.load(b.build().unwrap(), None);
    rig.render(SETTLE);
    rig.handle.control(Control::Play(true));
    let (l, _) = rig.render(30_000);
    assert!(l.iter().all(|&s| s == 0.0));
}

#[test]
fn a_bounce_ignores_the_monitor_section() {
    let mut rig = Rig::new();
    let everything = Monitor {
        mono: true,
        dim: true,
        reference: false,
        cut: true,
        click_in_phones: true,
    };
    rig.load(source_program(1, everything), Some((1.0, 0.0)));
    rig.render(SETTLE);

    let (mut l, mut r) = (Vec::new(), Vec::new());
    rig.engine.render_offline(0, SETTLE as u64, &mut l, &mut r);
    let (tail_l, tail_r) = (l[SETTLE - 1], r[SETTLE - 1]);
    assert!((tail_l - 1.0).abs() < 1e-3, "left as mixed: {tail_l}");
    assert!(tail_r.abs() < 1e-6, "right as mixed: {tail_r}");
}
