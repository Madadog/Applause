//! Where the song is, in each format's words.
//!
//! [`SongPosition`] is what the engine says; a plugin expects one of:
//!
//! - **CLAP**: a `clap_event_transport` for the start of the block, and another
//!   in the event queue at each sample where something changes.
//! - **VST3**: one `ProcessContext` a block and no way to say more, so a tempo
//!   change or a jump inside a block is heard at the next. `process` could be
//!   called twice, and no host does that for a tempo change: plugins take the
//!   block size for a steady thing.
//! - **LV2**: a `time:Position` in the event input, for a plugin that says it
//!   takes them, and only **when something is not as the last one implies**.
//!   From one that says the speed and the place, the plugin counts for itself.
//!
//! Stopped, each is told where the song stands and that it does not move. What a
//! plugin needs to go on by itself, a count of samples that never stops, CLAP
//! and VST3 have beside the song's (`steady_time`, `continousTimeSamples`), and
//! it goes on.

use applause_plugin::SongPosition;

/// What the engine said about the next block, until the plugin is run.
///
/// Fixed in size, for the audio thread. The engine sends no more than fit.
pub(crate) struct Told(Vec<SongPosition>);

impl Told {
    const MOST: usize = 16;

    pub(crate) fn new() -> Self {
        Self(Vec::with_capacity(Self::MOST))
    }

    pub(crate) fn set(&mut self, song: &[SongPosition]) {
        self.0.clear();
        self.0.extend(song.iter().take(Self::MOST));
    }

    /// Every change, in order, the first at frame 0. Empty if nobody said.
    pub(crate) fn all(&self) -> &[SongPosition] {
        &self.0
    }

    /// For one block only.
    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }
}

/// A position as a CLAP event, at its own frame.
#[cfg(feature = "clap")]
pub(crate) fn clap_transport(
    at: &SongPosition,
    sample_rate: f64,
) -> clack_host::events::event_types::TransportEvent {
    use clack_host::events::event_types::{TransportEvent, TransportFlags};
    use clack_host::events::{EventFlags, EventHeader};
    use clack_host::utils::{BeatTime, SecondsTime};

    let mut flags = TransportFlags::HAS_TEMPO
        | TransportFlags::HAS_BEATS_TIMELINE
        | TransportFlags::HAS_SECONDS_TIMELINE
        | TransportFlags::HAS_TIME_SIGNATURE;
    flags.set(TransportFlags::IS_PLAYING, at.playing);
    flags.set(TransportFlags::IS_RECORDING, at.recording);
    flags.set(TransportFlags::IS_LOOP_ACTIVE, at.looping.is_some());
    let seconds = |sample: f64| SecondsTime::from_float(sample / sample_rate);
    let ends = at
        .looping
        .map_or((0.0, 0.0), |l| (l.start_beat, l.end_beat));
    let samples = at.looping.map_or((0, 0), |l| (l.start, l.end));
    TransportEvent {
        header: EventHeader::new_core(at.frame, EventFlags::empty()),
        flags,
        song_pos_beats: BeatTime::from_float(at.beat),
        song_pos_seconds: seconds(at.sample as f64),
        tempo: at.tempo,
        tempo_inc: 0.0,
        loop_start_beats: BeatTime::from_float(ends.0),
        loop_end_beats: BeatTime::from_float(ends.1),
        loop_start_seconds: seconds(samples.0 as f64),
        loop_end_seconds: seconds(samples.1 as f64),
        bar_start: BeatTime::from_float(at.bar_start),
        bar_number: at.bar,
        time_signature_numerator: at.meter.0,
        time_signature_denominator: at.meter.1,
    }
}

/// A position as a VST3 block's context. `run` is how many samples the plugin
/// has been given since it was made, song or no song.
#[cfg(feature = "vst3")]
pub(crate) fn vst3_context(
    at: &SongPosition,
    sample_rate: f64,
    run: u64,
) -> vst3::Steinberg::Vst::ProcessContext {
    use vst3::Steinberg::Vst::ProcessContext_::StatesAndFlags_ as is;

    // SAFETY: plain numbers, for which zero is a value, and the fields left at
    // it are ones `state` does not claim.
    let mut out: vst3::Steinberg::Vst::ProcessContext = unsafe { std::mem::zeroed() };
    let mut state = is::kProjectTimeMusicValid
        | is::kBarPositionValid
        | is::kTempoValid
        | is::kTimeSigValid
        | is::kContTimeValid;
    if at.playing {
        state |= is::kPlaying;
    }
    if at.recording {
        state |= is::kRecording;
    }
    if let Some(l) = at.looping {
        state |= is::kCycleActive | is::kCycleValid;
        out.cycleStartMusic = l.start_beat;
        out.cycleEndMusic = l.end_beat;
    }
    out.state = state;
    out.sampleRate = sample_rate;
    out.projectTimeSamples = at.sample;
    out.continousTimeSamples = run as i64;
    out.projectTimeMusic = at.beat;
    out.barPositionMusic = at.bar_start;
    out.tempo = at.tempo;
    out.timeSigNumerator = i32::from(at.meter.0);
    out.timeSigDenominator = i32::from(at.meter.1);
    out
}

#[cfg(feature = "lv2")]
pub(crate) use lv2::{Clock, TimeUrids, POSITION};

#[cfg(feature = "lv2")]
mod lv2 {
    use super::SongPosition;

    /// Bytes of a `time:Position` object's body: its own header, and eight
    /// properties of a 16-byte header and a value padded to eight.
    pub(crate) const POSITION: usize = 8 + 8 * 24;

    /// The numbers the plugin knows the words by.
    pub(crate) struct TimeUrids {
        pub(crate) object: u32,
        position: u32,
        long: u32,
        int: u32,
        float: u32,
        double: u32,
        frame: u32,
        speed: u32,
        bar: u32,
        bar_beat: u32,
        beat: u32,
        beat_unit: u32,
        beats_per_bar: u32,
        beats_per_minute: u32,
    }

    impl TimeUrids {
        pub(crate) fn new(urid: impl Fn(&std::ffi::CStr) -> u32) -> Self {
            Self {
                object: urid(c"http://lv2plug.in/ns/ext/atom#Object"),
                position: urid(c"http://lv2plug.in/ns/ext/time#Position"),
                long: urid(c"http://lv2plug.in/ns/ext/atom#Long"),
                int: urid(c"http://lv2plug.in/ns/ext/atom#Int"),
                float: urid(c"http://lv2plug.in/ns/ext/atom#Float"),
                double: urid(c"http://lv2plug.in/ns/ext/atom#Double"),
                frame: urid(c"http://lv2plug.in/ns/ext/time#frame"),
                speed: urid(c"http://lv2plug.in/ns/ext/time#speed"),
                bar: urid(c"http://lv2plug.in/ns/ext/time#bar"),
                bar_beat: urid(c"http://lv2plug.in/ns/ext/time#barBeat"),
                beat: urid(c"http://lv2plug.in/ns/ext/time#beat"),
                beat_unit: urid(c"http://lv2plug.in/ns/ext/time#beatUnit"),
                beats_per_bar: urid(c"http://lv2plug.in/ns/ext/time#beatsPerBar"),
                beats_per_minute: urid(c"http://lv2plug.in/ns/ext/time#beatsPerMinute"),
            }
        }

        /// The object's body.
        ///
        /// LV2's beat is the meter's, not a quarter note: `beatsPerMinute`
        /// counts whatever `beatUnit` is, so that a plugin counting on from
        /// `barBeat` by it stays right in 6/8.
        pub(crate) fn position(&self, at: &SongPosition) -> [u8; POSITION] {
            let beats = f64::from(at.meter.1.max(1)) / 4.0;
            let mut out = Object {
                bytes: [0; POSITION],
                len: 0,
            };
            out.word(0); // no id
            out.word(self.position);
            let speed = f32::from(u8::from(at.playing));
            let bar_beat = ((at.beat - at.bar_start) * beats) as f32;
            let unit = i32::from(at.meter.1);
            let tempo = (at.tempo * beats) as f32;
            out.property(self.frame, self.long, at.sample.to_ne_bytes());
            out.property(self.speed, self.float, speed.to_ne_bytes());
            out.property(self.bar, self.long, i64::from(at.bar).to_ne_bytes());
            out.property(self.bar_beat, self.float, bar_beat.to_ne_bytes());
            out.property(self.beat, self.double, (at.beat * beats).to_ne_bytes());
            out.property(self.beat_unit, self.int, unit.to_ne_bytes());
            let per_bar = f32::from(at.meter.0);
            out.property(self.beats_per_bar, self.float, per_bar.to_ne_bytes());
            out.property(self.beats_per_minute, self.float, tempo.to_ne_bytes());
            debug_assert_eq!(out.len, POSITION);
            out.bytes
        }
    }

    /// An atom object's body, being written.
    struct Object {
        bytes: [u8; POSITION],
        len: usize,
    }

    impl Object {
        fn word(&mut self, w: u32) {
            self.bytes[self.len..self.len + 4].copy_from_slice(&w.to_ne_bytes());
            self.len += 4;
        }

        /// A key and its value, padded out to eight bytes.
        fn property<const N: usize>(&mut self, key: u32, of: u32, value: [u8; N]) {
            self.word(key);
            self.word(0); // no context
            self.word(N as u32);
            self.word(of);
            self.bytes[self.len..self.len + N].copy_from_slice(&value);
            self.len += 8;
        }
    }

    /// What the plugin has worked out from what it was last told.
    #[derive(Default)]
    pub(crate) struct Clock(Option<SongPosition>);

    impl Clock {
        /// Whether `at` is news, and from now on it is what the plugin goes by.
        pub(crate) fn news(&mut self, at: &SongPosition, sample_rate: f64) -> bool {
            let news = !self.0.is_some_and(|last| {
                let last = last.after(at.frame.saturating_sub(last.frame), sample_rate);
                // A position is put on the sample it is played on, so two in a
                // row can be a sample or so apart.
                let sample = at.tempo / (60.0 * sample_rate);
                last.playing == at.playing
                    && last.sample == at.sample
                    && last.tempo == at.tempo
                    && last.meter == at.meter
                    && (last.bar_start + bars_between(&last, at) - at.bar_start).abs() < 1e-6
                    && (last.beat - at.beat).abs() < 2.5 * sample
            });
            self.0 = Some(*at);
            news
        }

        /// A block went by, and what the plugin has counted to since.
        pub(crate) fn run(&mut self, frames: u32, sample_rate: f64) {
            if let Some(at) = &mut self.0 {
                *at = at.after(frames.saturating_sub(at.frame), sample_rate);
                at.frame = 0;
            }
        }
    }

    /// How far the whole bars between two positions move the start of the bar.
    /// The plugin counts bars too.
    fn bars_between(last: &SongPosition, at: &SongPosition) -> f64 {
        let bar = f64::from(at.meter.0) * 4.0 / f64::from(at.meter.1.max(1));
        f64::from(at.bar - last.bar) * bar
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_plugin::SongLoop;

    fn position() -> SongPosition {
        SongPosition {
            frame: 0,
            playing: true,
            recording: false,
            sample: 96_000,
            beat: 4.5,
            tempo: 120.0,
            meter: (6, 8),
            bar: 1,
            bar_start: 3.0,
            looping: Some(SongLoop {
                start: 48_000,
                end: 144_000,
                start_beat: 3.0,
                end_beat: 9.0,
            }),
        }
    }

    #[cfg(feature = "clap")]
    #[test]
    fn clap_is_told_the_place_and_the_loop_in_beats_and_seconds() {
        let at = SongPosition {
            frame: 17,
            ..position()
        };
        let event = clap_transport(&at, 48_000.0);
        let raw = event.as_raw();
        assert_eq!(raw.header.time, 17);
        // In fixed point, 31 bits after the point.
        let one = 1i64 << 31;
        assert_eq!(raw.song_pos_beats, 4 * one + one / 2);
        assert_eq!(raw.song_pos_seconds, 2 * one);
        assert_eq!(
            (raw.loop_start_beats, raw.loop_end_beats),
            (3 * one, 9 * one)
        );
        assert_eq!(
            (raw.loop_start_seconds, raw.loop_end_seconds),
            (one, 3 * one)
        );
        assert_eq!((raw.bar_start, raw.bar_number), (3 * one, 1));
        assert_eq!((raw.tsig_num, raw.tsig_denom, raw.tempo), (6, 8, 120.0));
        assert_eq!(raw.flags & 0b1111, 0b1111, "everything is there");
        assert_eq!(raw.flags >> 4, 0b101, "playing, not recording, looping");
        let stopped = SongPosition {
            playing: false,
            looping: None,
            ..at
        };
        assert_eq!(clap_transport(&stopped, 48_000.0).as_raw().flags >> 4, 0);
    }

    #[cfg(feature = "vst3")]
    #[test]
    fn vst3_is_told_the_place_and_goes_on_counting_when_stopped() {
        use vst3::Steinberg::Vst::ProcessContext_::StatesAndFlags_ as is;
        let on = vst3_context(&position(), 48_000.0, 1_000);
        assert_eq!((on.projectTimeSamples, on.projectTimeMusic), (96_000, 4.5));
        assert_eq!((on.cycleStartMusic, on.cycleEndMusic), (3.0, 9.0));
        assert_eq!((on.barPositionMusic, on.tempo), (3.0, 120.0));
        assert_eq!((on.timeSigNumerator, on.timeSigDenominator), (6, 8));
        let playing = is::kPlaying | is::kCycleActive;
        let all = playing | is::kRecording;
        assert_eq!(on.state & all, playing);
        let stopped = SongPosition {
            playing: false,
            looping: None,
            ..position()
        };
        let off = vst3_context(&stopped, 48_000.0, 1_256);
        assert_eq!(off.state & all, 0);
        assert_eq!(off.continousTimeSamples, 1_256);
        assert_eq!(off.projectTimeSamples, 96_000);
    }

    #[cfg(feature = "lv2")]
    #[test]
    fn an_lv2_position_reads_back_property_by_property() {
        let seen = std::cell::RefCell::new(Vec::new());
        let urids = TimeUrids::new(|uri| {
            let name = uri.to_str().unwrap().rsplit('#').next().unwrap();
            let mut seen = seen.borrow_mut();
            seen.push(name.to_string());
            seen.len() as u32
        });
        let name = |w: u32| seen.borrow()[w as usize - 1].clone();
        let body = urids.position(&position());
        let word = |i: usize| u32::from_ne_bytes(body[i * 4..i * 4 + 4].try_into().unwrap());
        assert_eq!((word(0), name(word(1)).as_str()), (0, "Position"));
        let mut read = Vec::new();
        for p in 0..8 {
            let at = 2 + p * 6;
            let (key, size, of) = (name(word(at)), word(at + 2), name(word(at + 3)));
            let value = &body[(at + 4) * 4..][..size as usize];
            let value = match of.as_str() {
                "Long" => i64::from_ne_bytes(value.try_into().unwrap()) as f64,
                "Double" => f64::from_ne_bytes(value.try_into().unwrap()),
                "Int" => f64::from(i32::from_ne_bytes(value.try_into().unwrap())),
                "Float" => f64::from(f32::from_ne_bytes(value.try_into().unwrap())),
                _ => panic!("{of}"),
            };
            read.push((key, value));
        }
        // In eighths, because the meter is.
        let want = [
            ("frame", 96_000.0),
            ("speed", 1.0),
            ("bar", 1.0),
            ("barBeat", 3.0),
            ("beat", 9.0),
            ("beatUnit", 8.0),
            ("beatsPerBar", 6.0),
            ("beatsPerMinute", 240.0),
        ];
        assert_eq!(read, want.map(|(k, v)| (k.to_string(), v)));
    }

    #[cfg(feature = "lv2")]
    #[test]
    fn an_lv2_plugin_is_told_only_what_it_could_not_have_worked_out() {
        let rate = 48_000.0;
        let mut clock = Clock::default();
        let mut at = SongPosition {
            looping: None,
            ..position()
        };
        assert!(clock.news(&at, rate), "the first is always news");
        // Four bars of it, over bar lines.
        for block in 0..1_500 {
            clock.run(256, rate);
            at = at.after(256, rate);
            at.frame = 0;
            at.bar = (at.beat / 3.0).floor() as i32;
            at.bar_start = f64::from(at.bar) * 3.0;
            assert!(!clock.news(&at, rate), "block {block}");
        }
        for change in [
            SongPosition { tempo: 121.0, ..at },
            SongPosition {
                playing: false,
                ..at
            },
            SongPosition {
                sample: at.sample + 1,
                ..at
            },
            SongPosition {
                meter: (3, 4),
                ..at
            },
            // The map was edited behind it: the same sample is another beat.
            SongPosition {
                beat: at.beat + 0.5,
                ..at
            },
        ] {
            assert!(clock.news(&change, rate), "{change:?}");
            assert!(clock.news(&at, rate), "and back");
        }
        // Stopped it stays told, however long it is.
        let stopped = SongPosition {
            playing: false,
            ..at
        };
        clock.news(&stopped, rate);
        for _ in 0..50 {
            clock.run(256, rate);
            assert!(!clock.news(&stopped, rate));
        }
    }

    /// Unoptimised, and the worst case: news in every block, in all formats.
    #[cfg(all(feature = "clap", feature = "vst3", feature = "lv2"))]
    #[test]
    fn saying_where_the_song_is_costs_next_to_nothing() {
        let urids = TimeUrids::new(|uri| uri.to_bytes().len() as u32);
        let mut clock = Clock::default();
        let mut told = Told::new();
        let mut at = position();
        let start = std::time::Instant::now();
        let (_, report) = applause_rt::alloc::count_allocs(|| {
            for i in 0..1_000 {
                at.tempo = 100.0 + f64::from(i % 7);
                told.set(&[at; 16]);
                std::hint::black_box(clap_transport(&told.all()[0], 48_000.0));
                std::hint::black_box(vst3_context(&told.all()[0], 48_000.0, 0));
                assert!(clock.news(&told.all()[0], 48_000.0));
                std::hint::black_box(urids.position(&told.all()[0]));
                clock.run(64, 48_000.0);
                told.clear();
            }
        });
        let each = start.elapsed() / 1_000;
        println!("{each:?} a block");
        assert_eq!(report.count, 0, "{report}");
        assert!(each < std::time::Duration::from_micros(100), "{each:?}");
    }
}
