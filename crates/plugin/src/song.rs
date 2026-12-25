//! Where the song is, as a processor that asks is told it.
//!
//! What a synced delay, an arpeggiator or a step sequencer needs: not only how
//! fast the song goes but where in it the block is. The built-ins have no use
//! for it and are not asked; every hosted format has its own way of saying it,
//! and [`SongPosition`] is what each is made from.

/// Where the song is at one sample of a block.
///
/// **It is the position of the audio the processor is handed**, not of the
/// playhead: behind something with latency the two are apart by that latency,
/// and a gate that opened on the playhead's beat would open early on the
/// audio's. So just after the transport starts it can be before the beginning,
/// with a negative `sample`, as in a pre-roll.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SongPosition {
    /// The sample of the block it is true from.
    pub frame: u32,
    /// Whether the song is moving. Stopped, the rest is where it stands.
    pub playing: bool,
    pub recording: bool,
    pub sample: i64,
    /// In quarter notes, whatever the meter.
    pub beat: f64,
    /// Quarter notes a minute.
    pub tempo: f64,
    /// Beats to the bar, and which note a beat is.
    pub meter: (u16, u16),
    /// The bar it is in, counting from 0.
    pub bar: i32,
    /// Where that bar began, in quarter notes.
    pub bar_start: f64,
    /// The stretch being repeated, if looping is on.
    pub looping: Option<SongLoop>,
}

/// A loop's two ends, in samples and in quarter notes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SongLoop {
    pub start: u64,
    pub end: u64,
    pub start_beat: f64,
    pub end_beat: f64,
}

impl SongPosition {
    /// Where the song is `frames` samples after this, if nothing changes.
    pub fn after(&self, frames: u32, sample_rate: f64) -> SongPosition {
        let mut on = *self;
        on.frame += frames;
        if self.playing {
            on.sample += i64::from(frames);
            on.beat += f64::from(frames) * self.tempo / (60.0 * sample_rate);
        }
        on
    }
}
