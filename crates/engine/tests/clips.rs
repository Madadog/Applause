//! **Audio clips** — the sampled half of the arrangement.
//!
//! Two things are being tested at once, and they are worth separating.
//!
//! The **playback semantics**: clips stack with the topmost winning, fades are
//! equal-power and anchored to the clip, a reversed clip reads its region
//! backwards, varispeed reads between the frames. All but the last match 1.0's,
//! which is what lets the render corpus compare against its bounces.
//!
//! The **flattening**: "which clip is on top at this sample?" is a question
//! about the arrangement, so the compiler answers it once and leaves behind a
//! sorted list of non-overlapping [`Span`]s. Those tests are about the
//! compiler, and several of them assert on the spans directly.

use applause_engine_shared as _;

use std::sync::Arc;

use applause_engine::*;

/// Builds a source whose sample *value* is its index, so where a read landed is
/// readable straight off the output. A clip playing frames 100..110 of this
/// source produces 100.0, 101.0, …
fn ramp(frames: usize) -> Arc<Source> {
    Source::mono((0..frames).map(|i| i as f32).collect())
}

struct Rig {
    cfg: Config,
    engine: Engine,
    handle: EngineHandle,
    _worker: DisposalWorker,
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
        }
    }

    fn load(&mut self, program: Arc<Program>) {
        let cells = Cells::for_program(&program, &self.cfg, |_| false, |_| None);
        self.handle
            .publish(ProgramUpdate { program, cells })
            .ok()
            .expect("ring has room");
    }

    /// Play `frames` from timeline position `from`.
    ///
    /// Runs the transport stopped first so every fader ramp reaches its target:
    /// a fresh node starts silent and fades in (deliberately — see
    /// `NodeCell::new`), and that fade would otherwise be indistinguishable
    /// from the clip's own envelope. The smoother advances toward its target
    /// whether or not there is signal, so idling is enough.
    fn play(&mut self, from: u64, frames: usize) -> (Vec<f32>, Vec<f32>) {
        self.engine.set_playing(false);
        let (mut wl, mut wr) = (vec![0.0; 64], vec![0.0; 64]);
        for _ in 0..40 {
            self.engine.render(&mut wl, &mut wr);
        }
        self.engine.set_playing(true);
        self.engine.seek(from);
        let (mut l, mut r) = (vec![0.0; frames], vec![0.0; frames]);
        self.engine.render(&mut l, &mut r);
        (l, r)
    }
}

/// Master at unity with no centre dip, so a level is what reached it.
fn flat_master() -> MasterPlan {
    MasterPlan {
        pan_law: PanLaw::ZeroDb,
        ..MasterPlan::default()
    }
}

/// Compare a level read through a fader.
///
/// Not `assert_eq!`, because a one-pole ramp in `f32` converges to *within an
/// ULP* of its target and then stops: once `cur` is 3e-6 short of 1.0, the step
/// `(1 - cur) * 0.01` is smaller than half an ULP at that magnitude and adding
/// it changes nothing. So a signal passed through a settled unity fader comes
/// out at 0.999997, not 1.0 — for as long as you care to run it. That is what
/// a smoothed gain *is*.
///
/// Silence is still compared exactly, since zero times anything is zero.
#[track_caller]
fn near(got: f32, want: f32) {
    let tol = 1e-4 * want.abs().max(1.0);
    assert!((got - want).abs() <= tol, "expected {want}, got {got}");
}

/// One node, one set of clips, straight to master.
fn one_track(clips: Vec<ClipSpec>) -> Arc<Program> {
    ProgramBuilder::new(1)
        .node(NodeSpec::new(NodeId(1)).clips(clips))
        .master(flat_master())
        .build()
        .unwrap()
}

fn spans_of(p: &Program) -> Vec<Span> {
    p.nodes()[0].spans.to_vec()
}

// ---------------------------------------------------------------------------
// Playback
// ---------------------------------------------------------------------------

#[test]
fn a_clip_plays_its_source_where_it_was_placed_and_nowhere_else() {
    let mut rig = Rig::new();
    rig.load(one_track(vec![ClipSpec::new(ramp(100), 50, 20)]));

    let (l, _) = rig.play(0, 100);
    assert!(l[..50].iter().all(|&s| s == 0.0), "silence before the clip");
    near(l[50], 0.0); // the ramp's first sample IS zero — read it as position
    near(l[51], 1.0);
    near(l[69], 19.0); // the clip's last frame
    assert!(l[70..].iter().all(|&s| s == 0.0), "silence after the clip");
}

#[test]
fn a_clip_that_begins_before_its_recording_is_silent_until_it_does() {
    // As it is, at half the speed, and backwards, where the silence is last.
    for (rate, back) in [(1.0, false), (0.5, false), (1.0, true)] {
        let mut rig = Rig::new();
        let spec = |offset: i64, start, len| {
            let mut c = ClipSpec::new(ramp(100), start, len).offset(offset).reversed(back);
            c.rate = rate;
            c
        };
        // The same sound: 20 frames of it, with silence taken in before.
        let hidden = (20.0 / rate) as u64;
        let (early, late) = match back {
            false => (spec(-20, 0, hidden + 20), spec(0, hidden, 20)),
            true => (spec(-20, 0, 40), spec(0, 0, 20)),
        };
        rig.load(one_track(vec![early]));
        let with = rig.play(0, 64);
        let mut rig = Rig::new();
        rig.load(one_track(vec![late]));
        assert_eq!(with, rig.play(0, 64), "rate {rate}, backwards {back}");
        assert!(with.0.iter().any(|x| *x != 0.0));
    }
}

#[test]
fn a_clip_reads_its_source_from_the_offset_it_was_given() {
    let mut rig = Rig::new();
    rig.load(one_track(vec![ClipSpec::new(ramp(100), 0, 10).offset(40)]));

    let (l, _) = rig.play(0, 16);
    near(l[0], 40.0); // offset is where reading starts, not where playback does
    near(l[9], 49.0);
    assert_eq!(l[10], 0.0);
}

#[test]
fn clip_gain_scales_what_is_heard() {
    let mut rig = Rig::new();
    let src = Source::mono(vec![1.0; 32]);
    rig.load(one_track(vec![ClipSpec::new(src, 0, 16).gain_db(-6.0206)]));

    let (l, _) = rig.play(0, 16);
    assert!(
        (l[0] - 0.5).abs() < 1e-3,
        "-6 dB is half the amplitude, got {}",
        l[0]
    );
}

#[test]
fn a_reversed_clip_reads_its_region_backwards() {
    let mut rig = Rig::new();
    rig.load(one_track(vec![
        ClipSpec::new(ramp(100), 0, 10).reversed(true)
    ]));

    let (l, _) = rig.play(0, 12);
    near(l[0], 9.0); // playback starts at the far end of the region
    near(l[9], 0.0); // and finishes at its start
}

#[test]
fn varispeed_reads_the_source_faster_and_what_is_between_its_frames() {
    // From the middle of a ramp, whose value at any place is that place.
    let play = |rate: f64, reversed: bool, sizes: &[usize]| {
        let clip = ClipSpec::new(ramp(1_000), 0, 200).offset(400);
        let mut rig = Rig::new();
        rig.load(one_track(vec![clip.rate(rate).reversed(reversed)]));
        let (mut all, mut sizes) = (Vec::new(), sizes.iter().cycle());
        while all.len() < 200 {
            let n = (200 - all.len()).min(*sizes.next().unwrap());
            all.extend(rig.play(all.len() as u64, n).0);
        }
        all
    };
    // Two source frames per output frame is an octave up, half as long; and at
    // 1.5 every other output frame falls between two of the source's.
    for rate in [2.0, 1.5, 0.3] {
        for reversed in [false, true] {
            let l = play(rate, reversed, &[200]);
            for (k, l) in l.iter().enumerate() {
                let k = if reversed { 199 - k } else { k };
                let place = 400.0 + k as f32 * rate as f32;
                assert!((l - place).abs() < 0.01, "{rate}: {l} at {place}");
            }
            assert_eq!(l, play(rate, reversed, &[7, 64, 1, 33]), "{rate}");
        }
    }
}

#[test]
fn a_warp_and_an_explicit_rate_describe_the_same_varispeed() {
    // Tape: +12 semitones and a 2x stretch cancel, because both are one rate.
    let up = ClipSpec::new(ramp(10), 0, 10).varispeed(Warp {
        stretch: 1.0,
        pitch_semitones: 12.0,
    });
    assert!((up.rate - 2.0).abs() < 1e-9);
    let cancelled = ClipSpec::new(ramp(10), 0, 10).varispeed(Warp {
        stretch: 2.0,
        pitch_semitones: 12.0,
    });
    assert!((cancelled.rate - 1.0).abs() < 1e-9);
}

#[test]
fn clips_are_silent_while_the_transport_is_stopped() {
    let mut rig = Rig::new();
    rig.load(one_track(vec![ClipSpec::new(
        Source::mono(vec![1.0; 64]),
        0,
        64,
    )]));

    let (mut l, mut r) = (vec![0.0; 64], vec![0.0; 64]);
    for _ in 0..10 {
        rig.engine.render(&mut l, &mut r);
    }
    assert!(
        l.iter().all(|&s| s == 0.0),
        "a stopped transport plays nothing"
    );
}

#[test]
fn locating_into_the_middle_of_a_clip_needs_no_cursor_to_be_re_seeked() {
    let mut rig = Rig::new();
    rig.load(one_track(vec![ClipSpec::new(ramp(1000), 0, 1000)]));

    // Jump straight in at 500 and again at 100, out of order. A span is
    // *sampled*, not consumed, so a binary search answers both from nothing —
    // unlike the event cursor, which reconcile has to re-derive.
    let (l, _) = rig.play(500, 4);
    near(l[0], 500.0);
    let (l, _) = rig.play(100, 4);
    near(l[0], 100.0); // locating backwards is the same operation
}

// ---------------------------------------------------------------------------
// Stacking
// ---------------------------------------------------------------------------

#[test]
fn the_topmost_clip_wins_where_two_overlap() {
    let mut rig = Rig::new();
    let under = Source::mono(vec![1.0; 100]);
    let over = Source::mono(vec![2.0; 100]);
    rig.load(one_track(vec![
        ClipSpec::new(under, 0, 20),
        ClipSpec::new(over, 10, 20), // sits on top of the second half
    ]));

    let (l, _) = rig.play(0, 40);
    near(l[5], 1.0); // only the lower clip covers here
    near(l[15], 2.0); // the upper clip wins where they overlap
    near(l[25], 2.0); // and continues past the lower one
    assert_eq!(l[30], 0.0);
}

#[test]
fn a_muted_clip_lets_the_one_beneath_it_show_through() {
    let mut rig = Rig::new();
    let under = Source::mono(vec![1.0; 100]);
    let over = Source::mono(vec![2.0; 100]);
    rig.load(one_track(vec![
        ClipSpec::new(under, 0, 20),
        ClipSpec::new(over, 10, 20).muted(true),
    ]));

    let (l, _) = rig.play(0, 40);
    near(l[15], 1.0); // mute means "as though it were not there", not "silence here"
    assert_eq!(l[25], 0.0, "and the muted clip covers nothing of its own");
}

#[test]
fn a_stack_flattens_to_sorted_non_overlapping_spans() {
    let under = Source::mono(vec![1.0; 100]);
    let over = Source::mono(vec![2.0; 100]);
    let p = one_track(vec![
        ClipSpec::new(under, 0, 20),
        ClipSpec::new(over, 10, 20),
    ]);

    let spans = spans_of(&p);
    assert_eq!(
        spans,
        vec![
            Span {
                at: 0,
                len: 10,
                clip: 0,
                rel: 0
            },
            Span {
                at: 10,
                len: 20,
                clip: 1,
                rel: 0
            },
        ],
        "the lower clip is trimmed to what is actually heard of it"
    );
    assert!(
        spans.windows(2).all(|w| w[0].end() <= w[1].at),
        "sorted and disjoint"
    );
}

#[test]
fn a_clip_covered_in_its_middle_leaves_a_span_either_side_that_keeps_its_position() {
    let under = Source::mono(vec![1.0; 100]);
    let over = Source::mono(vec![2.0; 100]);
    let p = one_track(vec![
        ClipSpec::new(under, 0, 30),
        ClipSpec::new(over, 10, 10),
    ]);

    assert_eq!(
        spans_of(&p),
        vec![
            Span {
                at: 0,
                len: 10,
                clip: 0,
                rel: 0
            },
            Span {
                at: 10,
                len: 10,
                clip: 1,
                rel: 0
            },
            // `rel: 20` is the whole point: the tail of the lower clip resumes
            // 20 samples into itself, so its fade-out still lands where the
            // user put it.
            Span {
                at: 20,
                len: 10,
                clip: 0,
                rel: 20
            },
        ]
    );
}

#[test]
fn spans_of_one_clip_that_meet_flush_are_merged_into_one() {
    // The muted clip's edges introduce boundaries at 10 and 20 that no longer
    // change the winner. Leaving them would triple the list the per-block
    // binary search runs over, for no difference in sound.
    let under = Source::mono(vec![1.0; 100]);
    let ghost = Source::mono(vec![2.0; 100]);
    let p = one_track(vec![
        ClipSpec::new(under, 0, 30),
        ClipSpec::new(ghost, 10, 10).muted(true),
    ]);
    assert_eq!(
        spans_of(&p),
        vec![Span {
            at: 0,
            len: 30,
            clip: 0,
            rel: 0
        }]
    );
}

#[test]
fn a_gap_between_clips_produces_no_span_at_all() {
    let a = Source::mono(vec![1.0; 100]);
    let b = Source::mono(vec![1.0; 100]);
    let p = one_track(vec![ClipSpec::new(a, 0, 10), ClipSpec::new(b, 50, 10)]);
    assert_eq!(
        spans_of(&p),
        vec![
            Span {
                at: 0,
                len: 10,
                clip: 0,
                rel: 0
            },
            Span {
                at: 50,
                len: 10,
                clip: 1,
                rel: 0
            },
        ],
        "a gap is the absence of a span, not a span of silence"
    );
}

#[test]
fn an_empty_clip_is_dropped_rather_than_flattened() {
    let p = one_track(vec![ClipSpec::new(Source::mono(vec![1.0; 10]), 0, 0)]);
    assert!(spans_of(&p).is_empty());
    assert!(p.nodes()[0].clips.is_empty());
}

// ---------------------------------------------------------------------------
// Fades
// ---------------------------------------------------------------------------

#[test]
fn fades_are_equal_power_so_a_crossfade_holds_its_level() {
    let mut rig = Rig::new();
    let src = Source::mono(vec![1.0; 200]);
    // 100-sample fade in and out on a 200-sample clip.
    rig.load(one_track(vec![ClipSpec::new(src, 0, 200).fades(100, 100)]));

    let (l, _) = rig.play(0, 200);
    assert!(l[0] < 0.02, "starts near silence, got {}", l[0]);
    // Equal power: the halfway point of a sin fade is sin(pi/4) ≈ 0.707, which
    // is what makes two of them sum to unity power across a crossfade.
    assert!(
        (l[50] - 0.707).abs() < 0.02,
        "halfway up should be ~0.707, got {}",
        l[50]
    );
    assert!(l[99] > 0.99, "and reaches unity");
    assert!(
        (l[150] - 0.707).abs() < 0.02,
        "halfway down, got {}",
        l[150]
    );
    assert!(l[199] < 0.02, "ending near silence, got {}", l[199]);
}

#[test]
fn a_fade_stays_anchored_to_the_clip_even_where_another_clip_covers_it() {
    let mut rig = Rig::new();
    let under = Source::mono(vec![1.0; 200]);
    let over = Source::mono(vec![0.0; 200]); // silent, so only the fade is audible
    rig.load(one_track(vec![
        ClipSpec::new(under, 0, 200).fades(100, 0),
        // Covers the first half of the fade-in.
        ClipSpec::new(over, 0, 50),
    ]));

    let (l, _) = rig.play(0, 120);
    assert_eq!(l[25], 0.0, "the covering clip is what is heard there");
    // At 60 the lower clip is 60 samples into a 100-sample fade — not 10 into
    // it. A fade tied to the visible stretch would read ~0.16 here.
    let want = ((60.5 / 100.0) * std::f32::consts::FRAC_PI_2).sin();
    assert!(
        (l[60] - want).abs() < 0.01,
        "expected {want}, got {}",
        l[60]
    );
}

#[test]
fn overlapping_fades_are_capped_so_they_cannot_notch_the_gain() {
    let mut rig = Rig::new();
    let src = Source::mono(vec![1.0; 100]);
    // Both fades longer than the clip: without the cap the two sines would
    // multiply and the middle would sit ~6 dB down.
    rig.load(one_track(vec![ClipSpec::new(src, 0, 20).fades(100, 100)]));

    let (l, _) = rig.play(0, 20);
    assert!(
        l.iter().all(|&s| s <= 1.0),
        "gain never exceeds the clip's own"
    );
    assert!(l[19] > 0.0, "and the clip is not silenced outright");
}

// ---------------------------------------------------------------------------
// Channels
// ---------------------------------------------------------------------------

#[test]
fn a_stereo_source_keeps_its_sides_all_the_way_to_the_master() {
    let mut rig = Rig::new();
    let src = Source::stereo(vec![1.0; 64], vec![-1.0; 64]);
    rig.load(one_track(vec![ClipSpec::new(src, 0, 64)]));

    let (l, r) = rig.play(0, 64);
    near(l[10], 1.0);
    near(r[10], -1.0); // 1.0 would have played the left channel to both sides
}

#[test]
fn a_mono_source_is_centred() {
    let mut rig = Rig::new();
    rig.load(one_track(vec![ClipSpec::new(
        Source::mono(vec![0.5; 64]),
        0,
        64,
    )]));

    let (l, r) = rig.play(0, 64);
    near(l[10], 0.5);
    near(r[10], 0.5);
}

#[test]
fn a_stereo_clip_pans_as_one_signal_rather_than_two() {
    let mut rig = Rig::new();
    let src = Source::stereo(vec![1.0; 64], vec![1.0; 64]);
    let p = ProgramBuilder::new(1)
        .node(
            NodeSpec::new(NodeId(1))
                .clips(vec![ClipSpec::new(src, 0, 64)])
                .pan(-1.0),
        )
        .master(flat_master())
        .build()
        .unwrap();
    rig.load(p);

    let (l, r) = rig.play(0, 64);
    assert!(l[10] > 0.99, "hard left keeps the left side");
    assert!(r[10].abs() < 1e-6, "and silences the right, got {}", r[10]);
}

// ---------------------------------------------------------------------------
// The WSOLA handoff
// ---------------------------------------------------------------------------

/// A pitch-preserving warp is *rendered*, not played live. The engine's part is
/// simply to play the rendered buffer at unity: the render lands by being in
/// the next program, so nothing installs it on the audio thread.
#[test]
fn a_rendered_warp_is_just_another_source_played_at_unity() {
    let src = Source::mono((0..2000).map(|i| (i as f32 * 0.01).sin()).collect());
    let warp = Warp {
        stretch: 2.0,
        pitch_semitones: 0.0,
    };

    // While the render is in flight the clip plays the live varispeed fallback.
    let pending = ClipSpec::new(Arc::clone(&src), 0, 4000).varispeed(warp);
    assert!(
        (pending.rate - 0.5).abs() < 1e-9,
        "half speed reads the source at 0.5x"
    );

    // When it lands, the clip's source *is* the rendered buffer, at unity.
    let rendered = src.warped(warp, (StretchAlgo::Wsola, Care::Best), 48_000.0);
    let landed = ClipSpec::new(Arc::clone(&rendered), 0, 4000);
    assert!(landed.rate == 1.0);
    assert!(rendered.frames() > src.frames(), "a 2x stretch is longer");

    // And both are ordinary programs — the swap is the delivery mechanism.
    let mut rig = Rig::new();
    rig.load(one_track(vec![pending]));
    let (before, _) = rig.play(0, 64);
    rig.load(one_track(vec![landed]));
    let (after, _) = rig.play(0, 64);
    assert!(before.iter().any(|&s| s != 0.0));
    assert!(after.iter().any(|&s| s != 0.0));
}

// ---------------------------------------------------------------------------
// How carefully a recording is read
// ---------------------------------------------------------------------------

fn noise(n: usize) -> Arc<Source> {
    let mut seed = 0x9e37_79b9u32;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as f32 / u32::MAX as f32 - 0.5
    };
    let side = |_| (0..n).map(|_| next()).collect::<Vec<f32>>();
    Source::new([0, 1].map(side).to_vec())
}

#[test]
fn at_its_own_speed_a_clip_is_the_same_bits_however_it_is_to_be_read() {
    let src = noise(3_000);
    let as_it_is = {
        let mut rig = Rig::new();
        rig.load(one_track(vec![ClipSpec::whole(Arc::clone(&src), 0)]));
        rig.play(0, 2_048)
    };
    for care in Care::ALL {
        let mut rig = Rig::new();
        let clip = ClipSpec::whole(Arc::clone(&src), 0).care(care);
        rig.load(one_track(vec![clip]));
        assert_eq!(rig.play(0, 2_048), as_it_is, "{care:?}");
    }
}

#[test]
fn at_another_speed_every_way_of_reading_is_another_sound_and_the_best_is_the_usual() {
    let src = noise(9_000);
    for rate in [0.7, 1.3, 2.6] {
        let play = |care: Option<Care>| {
            let clip = ClipSpec::new(Arc::clone(&src), 0, 2_048).rate(rate);
            let clip = match care {
                Some(care) => clip.care(care),
                None => clip,
            };
            let mut rig = Rig::new();
            rig.load(one_track(vec![clip]));
            rig.play(0, 2_048)
        };
        let usual = play(None);
        let all = Care::ALL.map(|care| play(Some(care)));
        assert_eq!(all[Care::Best as usize], usual);
        for (i, a) in all.iter().enumerate() {
            for b in &all[..i] {
                assert_ne!(a, b, "{rate}");
            }
        }
    }
}

/// A clip of a sine whose way of being read is changed while it plays, at `rate`.
/// The most that one sample is from the one before it.
fn steepest(hz: f64, rate: f64, ways: &[Care]) -> f32 {
    let turn = std::f64::consts::TAU * hz / 48_000.0;
    let sine = (0..60_000).map(|i| (f64::from(i) * turn).sin() as f32);
    let src = Source::mono(sine.collect());
    let song = |care: Care| {
        let clip = ClipSpec::new(Arc::clone(&src), 0, 20_000).rate(rate).care(care);
        one_track(vec![clip])
    };
    let mut rig = Rig::new();
    rig.load(song(ways[0]));
    let mut all = rig.play(0, 1_000).0;
    for care in &ways[1..] {
        rig.load(song(*care));
        let (mut l, mut r) = (vec![0.0; 1_003], vec![0.0; 1_003]);
        rig.engine.render(&mut l, &mut r);
        all.extend(l);
    }
    all.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
}

#[test]
fn a_change_of_how_it_is_read_is_heard_at_once_and_does_not_click() {
    use Care::*;
    let ways = [Best, Dull, Vintage, Best, LoFi, Vintage, Eco, Dull, Good];
    for (hz, rate) in [(300.0, 1.09), (9_000.0, 0.92), (6_000.0, 1.5)] {
        // As steep as any of them is by itself, and no steeper where one goes over
        // into another.
        let alone = ways.map(|care| steepest(hz, rate, &[care; 9]));
        let most = alone.into_iter().fold(0.0, f32::max);
        let changing = steepest(hz, rate, &ways);
        assert!(changing <= most * 1.01, "{hz} Hz: {changing}, and {most} alone");
    }
    // Between the clean ones there is next to nothing.
    let quiet = steepest(300.0, 1.09, &[Best, Dull, Eco, Good, Best]);
    let alone = steepest(300.0, 1.09, &[Best; 5]);
    assert!(quiet <= alone * 1.001, "{quiet}, and {alone} alone");
}

#[test]
fn a_clip_fades_into_the_next_where_both_fade_over_what_they_share() {
    let level = |v: f32| Source::mono(vec![v; 4000]);
    let pair = |fades: (u64, u64), swapped: bool| {
        let mut stack = vec![
            ClipSpec::new(level(1.0), 0, 2000).fades(0, fades.0),
            ClipSpec::new(level(10.0), 1000, 2000).fades(fades.1, 0),
        ];
        if swapped {
            stack.reverse();
        }
        let mut rig = Rig::new();
        rig.load(one_track(stack));
        rig.play(0, 3000).0
    };
    // Whichever of them is on top.
    for swapped in [false, true] {
        let out = pair((1000, 1000), swapped);
        near(out[500], 1.0);
        let half = std::f32::consts::FRAC_1_SQRT_2;
        assert!((out[1500] - 11.0 * half).abs() < 0.02, "{}", out[1500]);
        assert!((out[1010] - 1.0).abs() < 0.3 && (out[1990] - 10.0).abs() < 0.3);
        near(out[2500], 10.0);
    }
    // A fade over something else is not one: the one on top is what is heard.
    let out = pair((1000, 300), false);
    near(out[1500], 10.0);
    let out = pair((0, 1000), false);
    assert!(out[1005] < 0.3);
}
