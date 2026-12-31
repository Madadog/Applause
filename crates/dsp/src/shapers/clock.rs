//! Where a block is in the song, a piece at a time.
//!
//! While the song stands still there is a time of its own that goes on, at the
//! song's tempo, so that an arpeggiator can be played before anything is
//! recorded.

use applause_plugin::SongPosition;

/// Pieces of a block kept: the tempo changes in one, and a jump.
const MOST: usize = 16;

/// A stretch of a block in which nothing about the song changes.
#[derive(Clone, Copy, Debug)]
pub struct Piece {
    pub from: u32,
    pub to: u32,
    /// In quarter notes, at `from`.
    pub beat: f64,
    /// Quarter notes in a sample.
    pub pace: f64,
    pub playing: bool,
    /// Where a bar begins, and how long one is, in quarter notes.
    pub bar: (f64, f64),
}

impl Piece {
    pub fn beat_at(&self, frame: u32) -> f64 {
        self.beat + f64::from(frame.saturating_sub(self.from)) * self.pace
    }

    /// How many samples `beats` are. Half a sample goes down: the tempo may
    /// be off in its last digit from one block to the next, and that is where
    /// it would be heard.
    pub fn samples_of(&self, beats: f64) -> i64 {
        (beats / self.pace + 0.499).floor() as i64
    }

    /// The sample nearest to `beat`, which is where the song's own notes are.
    pub fn frame_of(&self, beat: f64) -> f64 {
        // A millionth of a sample is the sums, and not the music.
        let after = ((beat - self.beat) / self.pace + 0.5 + 1e-6).floor();
        f64::from(self.from) + after.max(0.0)
    }
}

pub struct Clock {
    rate: f64,
    pieces: [Piece; MOST],
    many: usize,
    /// The time that goes on while the song does not.
    own: f64,
}

impl Clock {
    pub fn new(rate: f32) -> Self {
        let rate = f64::from(rate.max(1.0));
        let piece = Piece {
            from: 0,
            to: 0,
            beat: 0.0,
            pace: 2.0 / rate,
            playing: false,
            bar: (0.0, 4.0),
        };
        Self {
            rate,
            pieces: [piece; MOST],
            many: 1,
            own: 0.0,
        }
    }

    /// How many samples `seconds` are.
    pub fn samples(&self, seconds: f64) -> i64 {
        (seconds * self.rate).round() as i64
    }

    pub fn told(&mut self, song: &[SongPosition]) {
        self.many = song.len().clamp(1, MOST);
        for (piece, at) in self.pieces.iter_mut().zip(song) {
            let (many, each) = at.meter;
            let long = 4.0 * f64::from(many.max(1)) / f64::from(each.max(1));
            *piece = Piece {
                from: at.frame,
                to: at.frame,
                beat: at.beat,
                pace: at.tempo.clamp(1.0, 2000.0) / (60.0 * self.rate),
                playing: at.playing,
                bar: (at.bar_start, long),
            };
        }
    }

    pub fn begin(&mut self, frames: u32) {
        for k in 0..self.many {
            self.pieces[k].to = match k + 1 < self.many {
                true => self.pieces[k + 1].from.min(frames),
                false => frames,
            };
            let piece = &mut self.pieces[k];
            if !piece.playing {
                piece.beat = self.own;
                self.own += f64::from(piece.to - piece.from.min(piece.to)) * piece.pace;
            }
        }
    }

    /// The block is over, and the next goes on from it unless it is told
    /// otherwise.
    pub fn end(&mut self) {
        let last = self.pieces[self.many - 1];
        self.pieces[0] = Piece {
            from: 0,
            beat: last.beat_at(last.to),
            ..last
        };
        self.many = 1;
    }

    /// Everything has stopped: a time of its own begins again.
    pub fn still(&mut self) {
        self.own = 0.0;
    }

    pub fn pieces(&self) -> &[Piece] {
        &self.pieces[..self.many]
    }

    /// The piece `frame` is in.
    pub fn at(&self, frame: u32) -> &Piece {
        let pieces = self.pieces();
        let k = pieces.iter().rposition(|p| p.from <= frame).unwrap_or(0);
        &pieces[k]
    }
}
