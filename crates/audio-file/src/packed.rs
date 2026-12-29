//! **Reading what has to be unpacked**: samples that can only be had some
//! hundreds at a time, and in order.
//!
//! What unpacks them is one kind of thing for every format ([`Unpack`]). What
//! is here makes of it what the rest of the crate wants: any stretch, without
//! what the encoder put before the sound and after it, and without unpacking
//! what is not asked for where that can be helped.

use std::io;

/// Something that gives the samples of a file in order.
///
/// Frames are counted from the first one that comes out of it, which for some
/// formats is before the sound begins: see [`Packed::new`].
pub(crate) trait Unpack: Send {
    /// Put the next samples there are in `out`, the channels of a frame beside
    /// one another, and say which frame the first of them is. `None` is the end.
    ///
    /// What is damaged is silence, for as long as it would have been.
    fn more(&mut self, out: &mut Vec<f32>) -> io::Result<Option<u64>>;

    /// Go on from `frame`, or from as little before it as can be done.
    fn go(&mut self, frame: u64) -> io::Result<()>;
}

/// How far ahead is worth a jump, in frames. What is nearer is unpacked and
/// dropped, which is what it takes to get going again anyway.
const JUMP: u64 = 8_192;

pub(crate) struct Packed<'a> {
    from: Box<dyn Unpack + 'a>,
    channels: usize,
    /// How many frames come out before the sound begins.
    before: u64,
    /// And how many there are after that.
    pub frames: u64,
    /// What came out last, and which frame that begins with.
    have: Vec<f32>,
    at: u64,
}

impl<'a> Packed<'a> {
    /// `frames` of what comes `from` there, leaving out the first `before`.
    pub fn new(from: Box<dyn Unpack + 'a>, channels: u16, before: u64, frames: u64) -> Self {
        Self {
            from,
            channels: usize::from(channels.max(1)),
            before,
            frames,
            have: Vec::new(),
            at: 0,
        }
    }

    /// Unpack all of it to see how much there is, for a file that does not say.
    pub fn count(&mut self) -> io::Result<()> {
        let mut end = 0;
        self.have.clear();
        while let Some(at) = self.from.more(&mut self.have)? {
            end = at + self.held();
            self.have.clear();
        }
        self.frames = end.saturating_sub(self.before);
        self.at = 0;
        self.from.go(0)
    }

    fn held(&self) -> u64 {
        (self.have.len() / self.channels) as u64
    }

    /// Give `f` the frames asked for that there are, some at a time.
    pub fn each(&mut self, from: u64, frames: u64, f: &mut dyn FnMut(&[f32])) -> io::Result<()> {
        let end = self.before + self.frames.min(from.saturating_add(frames));
        let mut from = self.before.saturating_add(from);
        if from >= end {
            return Ok(());
        }
        if from < self.at || from > self.at + self.held() + JUMP {
            self.have.clear();
            self.at = from;
            self.from.go(from)?;
        }
        while from < end {
            let past = self.at + self.held();
            if self.at <= from && from < past {
                let to = end.min(past);
                let place = |frame: u64| (frame - self.at) as usize * self.channels;
                f(&self.have[place(from)..place(to)]);
                from = to;
                continue;
            }
            self.have.clear();
            let Some(at) = self.from.more(&mut self.have)? else {
                break;
            };
            self.at = at;
            // Some of the file is missing here, and what follows keeps its time.
            while from < end.min(at) {
                let n = (end.min(at) - from).min(4_096);
                f(&vec![0.0; n as usize * self.channels]);
                from += n;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two channels of numbers, ten frames at a time, of which some are lost.
    struct Numbers {
        next: u64,
        jumps: usize,
        lost: std::ops::Range<u64>,
    }

    impl Unpack for Numbers {
        fn more(&mut self, out: &mut Vec<f32>) -> io::Result<Option<u64>> {
            while self.lost.contains(&self.next) {
                self.next += 10;
            }
            let at = self.next;
            if at >= 100_000 {
                return Ok(None);
            }
            out.extend((at..at + 10).flat_map(|n| [n as f32, -(n as f32)]));
            self.next += 10;
            Ok(Some(at))
        }

        fn go(&mut self, frame: u64) -> io::Result<()> {
            self.jumps += 1;
            self.next = frame / 10 * 10;
            Ok(())
        }
    }

    fn read(p: &mut Packed, from: u64, frames: u64) -> Vec<f32> {
        let mut all = Vec::new();
        p.each(from, frames, &mut |s| all.extend(s)).unwrap();
        all.iter().step_by(2).copied().collect()
    }

    fn numbers(lost: std::ops::Range<u64>) -> Packed<'static> {
        let from = Numbers {
            next: 0,
            jumps: 0,
            lost,
        };
        Packed::new(Box::new(from), 2, 7, 99_000)
    }

    #[test]
    fn any_stretch_is_the_one_asked_for_forth_and_back() {
        let mut p = numbers(0..0);
        for (from, n) in [(0, 25), (25, 3), (28, 40), (90_000, 9), (5, 1), (5, 30)] {
            let want: Vec<f32> = (from + 7..from + 7 + n).map(|n| n as f32).collect();
            assert_eq!(read(&mut p, from, n), want, "{from}");
        }
        assert_eq!(
            read(&mut p, 98_990, 1_000).len(),
            10,
            "and stops at the end"
        );
        assert!(read(&mut p, 99_000, 10).is_empty());
        assert!(read(&mut p, u64::MAX, u64::MAX).is_empty());
    }

    #[test]
    fn what_is_lost_is_silence_of_the_same_length() {
        let mut p = numbers(50..80);
        let all = read(&mut p, 0, 100);
        assert_eq!(all.len(), 100);
        assert_eq!((all[42], all[43], all[72], all[73]), (49.0, 0.0, 0.0, 80.0));
    }
}
