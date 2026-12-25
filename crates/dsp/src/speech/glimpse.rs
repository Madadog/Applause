//! **A line as it will sound, to draw**: where the mouth is at each moment of
//! it, without making a sound.

use applause_speech::voice::OWN;
use applause_speech::{Body, Line, Now};

use super::mouth::{self, Frame};
use super::voice::melody;

/// One moment.
#[derive(Clone, Copy, Debug)]
pub struct Moment {
    /// Which sound of the line it is in.
    pub at: usize,
    /// Hertz: the three resonances, and how wide they are.
    pub f: [f32; 3],
    pub b: [f32; 3],
    /// How loud the voice, the breath and the hiss are, 0 to 1.
    pub voice: f32,
    pub breath: f32,
    pub hiss: f32,
    /// Where the hiss is loudest.
    pub hiss_hz: f32,
    /// How far the nose and the lips are open.
    pub nose: f32,
    pub lips: f32,
    /// Semitones of the melody.
    pub tune: f32,
}

impl Moment {
    pub fn of(at: usize, f: &Frame, tune: f32) -> Moment {
        Moment {
            at,
            f: f.f,
            b: f.b,
            voice: f.voice,
            breath: f.breath,
            hiss: f.hiss,
            hiss_hz: hiss_hz(f),
            nose: f.nose,
            lips: f.lips,
            tune,
        }
    }

    /// Nobody speaking.
    pub fn rest() -> Moment {
        Moment::of(0, &Frame::REST, 0.0)
    }
}

/// Where a frame hisses loudest.
pub(super) fn hiss_hz(f: &Frame) -> f32 {
    let loudest = f.noise.peaks.iter().max_by(|a, b| a.2.total_cmp(&b.2));
    loudest.filter(|p| p.2 > 0.0).map_or(0.0, |p| p.0)
}

/// `many` moments of `line`, evenly from one end to the other.
pub fn glimpse(line: &Line, many: usize) -> Vec<Moment> {
    let phones = &line.phones;
    let seconds = line.seconds();
    if phones.is_empty() || many == 0 || seconds <= 0.0 {
        return Vec::new();
    }
    let (mut at, mut begins) = (0, 0.0);
    let moment = |k: usize| {
        let t = (k as f32 + 0.5) / many as f32 * seconds;
        while at + 1 < phones.len() && t >= begins + phones[at].long {
            begins += phones[at].long;
            at += 1;
        }
        let into = (t - begins).min(phones[at].long);
        let now = Now {
            phones,
            melody: &line.melody,
            key: 0,
            at,
            into,
            left: phones[at].long - into,
            hz: [110.0; 2],
            loud: [1.0; 2],
            joined: false,
            free: true,
            body: Body::default(),
            own: &[0.0; OWN],
        };
        let tune = melody(phones, &line.melody, at, into);
        Moment::of(at, &mouth::frame(&now), tune)
    };
    (0..many).map(moment).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_speech::say;

    #[test]
    fn it_goes_through_the_whole_line_in_order() {
        let line = say("Say no.");
        let all = glimpse(&line, 400);
        assert_eq!(all.len(), 400);
        assert!(all.windows(2).all(|w| w[0].at <= w[1].at));
        assert_eq!(all[0].at, 0);
        assert_eq!(all[399].at, line.phones.len() - 1);
        // The hiss of the s is first, and high up.
        let hiss = all.iter().position(|m| m.hiss > 0.3).unwrap();
        let voice = all.iter().position(|m| m.voice > 0.5).unwrap();
        assert!(hiss < voice && all[hiss].hiss_hz > 4000.0);
        assert!(all.iter().any(|m| m.nose > 0.5), "the n");
        assert!(glimpse(&Line::default(), 10).is_empty());
    }
}
