//! **A recording with its cycles marked**: what every voice made of recordings
//! is played from, whether a person was recorded or a neural network.
//!
//! A mark sits on each beat of the vocal folds, always at the same place in the
//! wave, and every few milliseconds where there is no voice. Given those, the
//! pitch and the length can be changed and the throat left as it was: see
//! [`crate::grains`].
//!
//! # Finding the pitch
//!
//! After D. Talkin, "A robust algorithm for pitch tracking (RAPT)" (1995): the
//! normalised cross-correlation of the recording with itself, at a low rate
//! because only the first few harmonics matter, gives each frame some likely
//! periods; the path through them that costs least is the pitch. The marks are
//! then laid from the middle of each voiced stretch outwards, each where the
//! wave is most like it was at the last, as P. Boersma's Praat does it.

/// Samples at 16 bits: a bank is hundreds of megabytes at 32.
#[derive(Clone, Debug, Default)]
pub(crate) struct Sound {
    pub rate: f32,
    pub samples: Vec<i16>,
    pub marks: Vec<Mark>,
    /// What to multiply by to bring its vowels to the same loudness as
    /// everybody else's.
    pub gain: f32,
}

/// One cycle's place in samples, and whether the voice was sounding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Mark(u32);

impl Mark {
    pub fn new(at: usize, voiced: bool) -> Self {
        Self((at as u32) << 1 | u32::from(voiced))
    }

    #[inline]
    pub fn at(self) -> usize {
        (self.0 >> 1) as usize
    }

    #[inline]
    pub fn voiced(self) -> bool {
        self.0 & 1 == 1
    }
}

/// How loud the vowels of a voice are brought to: as loud as the voices that the
/// instrument makes itself. Peaks in speech are up to five times as high, and the
/// instrument softens the few that go over the top.
pub(crate) const LEVEL: f32 = 0.28;

/// The pitches looked for.
const LOWEST: f32 = 55.0;
const HIGHEST: f32 = 1100.0;
/// Seconds from one look at the pitch to the next.
pub(crate) const HOP: f32 = 0.005;
/// How far apart the marks are where there is no voice.
const QUIET_STEP: f32 = 0.004;

impl Sound {
    /// From samples: the pitch is looked for, the marks laid and the loudness
    /// measured. `known` is the pitch every [`HOP`], 0 where there is none, for
    /// whoever has it already.
    pub fn new(samples: &[f32], rate: f32, known: Option<Vec<f32>>) -> Self {
        // A damaged network can answer with anything at all.
        let sane = |s: &f32| s.abs() <= 16.0;
        let top = samples
            .iter()
            .filter(|s| sane(s))
            .fold(0.0f32, |t, s| t.max(s.abs()));
        let cleaned: Vec<f32>;
        let samples = match samples.iter().all(sane) && top <= 1.0 {
            true => samples,
            false => {
                // Softer, rather than with its tops cut off: it is brought back
                // to the same level as everything else in the end.
                let by = 1.0 / top.max(1.0);
                let clean = |s: &f32| if sane(s) { *s * by } else { 0.0 };
                cleaned = samples.iter().map(clean).collect();
                &cleaned
            }
        };
        let mut pitch = known.unwrap_or_else(|| pitch(samples, rate));
        for hz in pitch.iter_mut() {
            *hz = match *hz > 0.0 {
                true => hz.clamp(LOWEST * 0.5, HIGHEST * 2.0),
                false => 0.0,
            };
        }
        let marks = marks(samples, rate, &pitch);
        // One sharp peak does not make it quiet, but many times as loud as there
        // is room for is too much.
        let room = samples.iter().fold(0.1f32, |t, s| t.max(s.abs()));
        let gain = leveller(samples, &marks).min(1.6 / room);
        Self {
            rate,
            samples: to_16_bits(samples),
            marks,
            gain,
        }
    }

    pub fn bytes(&self) -> usize {
        self.samples.len() * 2 + self.marks.len() * 4
    }

    /// The pitch at a place, if there is a voice there.
    pub fn pitch_at(&self, at: f32) -> Option<f32> {
        let m = self.nearest(at);
        let voiced = |m: usize| {
            self.marks
                .get(m)
                .filter(|m| m.voiced())
                .map(|m| m.at() as f32)
        };
        // Over two cycles each way: one alone shakes.
        let from = (m.saturating_sub(2)..=m).find_map(|i| Some((i, voiced(i)?)));
        let to = (m..=m + 2).rev().find_map(|i| Some((i, voiced(i)?)));
        let ((i, from), (j, to)) = (from?, to?);
        (j > i).then(|| self.rate * (j - i) as f32 / (to - from))
    }

    /// The pitch in the middle of all there are, or 0.
    pub fn usual_pitch(&self) -> f32 {
        let both = self
            .marks
            .windows(2)
            .filter(|w| w[0].voiced() && w[1].voiced());
        let mut gaps: Vec<usize> = both.map(|w| w[1].at() - w[0].at()).collect();
        gaps.sort_unstable();
        gaps.get(gaps.len() / 2)
            .map_or(0.0, |&g| self.rate / g.max(1) as f32)
    }

    /// Which mark is nearest to a place.
    pub fn nearest(&self, at: f32) -> usize {
        let i = self.marks.partition_point(|m| (m.at() as f32) < at);
        if i == 0 {
            return 0;
        }
        if i == self.marks.len() {
            return i - 1;
        }
        let (before, after) = (self.marks[i - 1].at() as f32, self.marks[i].at() as f32);
        i - usize::from(at - before < after - at)
    }
}

pub(crate) fn to_16_bits(samples: &[f32]) -> Vec<i16> {
    samples.iter().map(|s| (s * 32767.0) as i16).collect()
}

/// What brings the voiced part of it to [`LEVEL`]. The louder half of it is
/// what counts: the rest is the consonants and the dying away.
pub(crate) fn leveller(samples: &[f32], marks: &[Mark]) -> f32 {
    let mut powers: Vec<f32> = Vec::with_capacity(marks.len());
    for w in marks.windows(2).filter(|w| w[0].voiced() && w[1].voiced()) {
        let cycle = &samples[w[0].at()..w[1].at()];
        if !cycle.is_empty() {
            powers.push(cycle.iter().map(|s| s * s).sum::<f32>() / cycle.len() as f32);
        }
    }
    if powers.is_empty() {
        return 1.0;
    }
    powers.sort_unstable_by(f32::total_cmp);
    let loud = &powers[powers.len() / 2..];
    let rms = (loud.iter().sum::<f32>() / loud.len() as f32).sqrt();
    (LEVEL / rms.max(1e-4)).min(30.0)
}

/// Fewer samples a second, for looking at the pitch: an average over each
/// `by`, twice, which is filter enough for what is asked of it.
fn thinner(samples: &[f32], by: usize) -> Vec<f32> {
    if by <= 1 {
        return samples.to_vec();
    }
    let sums: Vec<f32> = samples
        .chunks(by)
        .map(|c| c.iter().sum::<f32>() / by as f32)
        .collect();
    (0..sums.len())
        .map(|i| 0.5 * (sums[i] + sums[i.saturating_sub(1)]))
        .collect()
}

/// The most periods that are thought about in one frame.
const LIKELY: usize = 6;

#[derive(Clone, Copy, Default)]
struct Guess {
    /// Hertz; 0 for no voice.
    hz: f32,
    cost: f32,
    from: u8,
}

/// The pitch in hertz every [`HOP`], 0 where there is no voice.
///
/// Looked for twice, as D. Hirst does: once anywhere, and then only round about
/// where most of it was found. A voice that creaks for a moment is not an octave
/// lower.
pub(crate) fn pitch(samples: &[f32], rate: f32) -> Vec<f32> {
    let first = pitch_between(samples, rate, [LOWEST, HIGHEST]);
    let mut found: Vec<f32> = first.iter().copied().filter(|&hz| hz > 0.0).collect();
    if found.len() < 8 {
        return first;
    }
    found.sort_unstable_by(f32::total_cmp);
    let [low, high] = [found.len() / 4, found.len() * 3 / 4].map(|i| found[i]);
    let range = [(low * 0.6).max(LOWEST), (high * 1.9).min(HIGHEST)];
    match first
        .iter()
        .any(|&hz| hz > 0.0 && !(range[0]..range[1]).contains(&hz))
    {
        true => pitch_between(samples, rate, range),
        false => first,
    }
}

fn pitch_between(samples: &[f32], rate: f32, range: [f32; 2]) -> Vec<f32> {
    let frames = (samples.len() as f32 / (rate * HOP)) as usize + 1;
    // About seven thousand a second: enough to tell one period from another and
    // few enough to be quick.
    let by = ((rate / 7000.0).round() as usize).max(1);
    let low = thinner(samples, by);
    let low_rate = rate / by as f32;
    let shortest = ((low_rate / range[1]) as usize).max(2);
    let longest = ((low_rate / range[0]) as usize).max(shortest + 1);
    let window = (low_rate * 0.010) as usize;
    let loudest = low.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    if loudest < 1e-4 || low.len() < longest * 3 + window {
        return vec![0.0; frames];
    }
    let floor = (loudest * 0.01).powi(2) * window as f32;

    let mut table: Vec<[Guess; LIKELY + 1]> = Vec::with_capacity(frames);
    let mut like = vec![0.0f32; longest + 2];
    for f in 0..frames {
        // The window and its copy `lag` later sit on either side of the frame.
        let centre = (f as f32 * HOP * low_rate) as usize;
        let mut here = [Guess::default(); LIKELY + 1];
        let mut n = 1;
        let mut best = 0.0f32;
        for (lag, like) in like.iter_mut().enumerate().skip(shortest - 1) {
            *like = 0.0;
            let Some(from) = centre.checked_sub((lag + window) / 2) else {
                continue;
            };
            let (Some(a), Some(b)) = (
                low.get(from..from + window),
                low.get(from + lag..from + lag + window),
            ) else {
                continue;
            };
            let (ab, aa, bb) = products(a, b);
            *like = ab / (aa * bb + floor * floor).sqrt().max(1e-9);
            best = best.max(*like);
        }
        // A voice is at least so regular; costs after RAPT: likeness lost, and
        // a little against long periods, which are always as alike as short.
        for lag in shortest..=longest {
            let (b, v, a) = (like[lag - 1], like[lag], like[lag + 1]);
            if v < 0.35 || v < best * 0.6 || v < b || v <= a {
                continue;
            }
            let bend = (b - 2.0 * v + a).min(-1e-6);
            let off = 0.5 * (b - a) / bend;
            let fine = lag as f32 + off;
            // The top of the curve, not of the samples of it: a short period
            // falls between two of those, and twice as long a one does not.
            let top = (v - 0.25 * (b - a) * off).min(1.0);
            let cost = 1.0 - top * (1.0 - 0.3 * lag as f32 / longest as f32);
            let guess = Guess {
                hz: low_rate / fine,
                cost,
                from: 0,
            };
            if n <= LIKELY {
                here[n] = guess;
                n += 1;
            } else if let Some(worst) =
                (1..n).max_by(|&i, &j| here[i].cost.total_cmp(&here[j].cost))
            {
                if here[worst].cost > cost {
                    here[worst] = guess;
                }
            }
        }
        for g in &mut here[n..] {
            g.cost = f32::INFINITY;
        }
        here[0].cost = 0.15 + best * 0.6;
        if let Some(last) = table.last() {
            for g in here.iter_mut().filter(|g| g.cost.is_finite()) {
                let (from, way) = last
                    .iter()
                    .enumerate()
                    .map(|(i, l)| {
                        let change = match (l.hz > 0.0, g.hz > 0.0) {
                            (true, true) => {
                                let octaves = (g.hz / l.hz).log2().abs();
                                (octaves * 3.0).min(0.6 + octaves * 0.2)
                            }
                            (false, false) => 0.0,
                            _ => 0.2,
                        };
                        (i, l.cost + change)
                    })
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .expect("there is always the guess of no voice");
                g.cost += way;
                g.from = from as u8;
            }
        }
        table.push(here);
    }
    let mut out = vec![0.0; frames];
    let mut at = match table.last() {
        Some(last) => (0..=LIKELY)
            .min_by(|&i, &j| last[i].cost.total_cmp(&last[j].cost))
            .unwrap_or(0),
        None => return out,
    };
    for (f, row) in table.iter().enumerate().rev() {
        out[f] = row[at].hz;
        at = usize::from(row[at].from);
    }
    out
}

/// Give a voice to every part of `pitch` in `places` (in seconds), where there
/// has to be one and none was found: that of whatever is nearest.
pub(crate) fn fill(pitch: &mut [f32], places: impl Iterator<Item = [f32; 2]>) {
    let known: Vec<usize> = (0..pitch.len()).filter(|&f| pitch[f] > 0.0).collect();
    if known.is_empty() {
        return;
    }
    let was = pitch.to_vec();
    for [from, to] in places {
        let frames = (from / HOP).ceil() as usize..((to / HOP) as usize).min(pitch.len());
        for f in frames {
            if was[f] > 0.0 {
                continue;
            }
            let i = known.partition_point(|&k| k < f);
            let near = [i.checked_sub(1).map(|i| known[i]), known.get(i).copied()];
            let near = near.into_iter().flatten().min_by_key(|k| k.abs_diff(f));
            pitch[f] = near.map_or(0.0, |k| was[k]);
        }
    }
}

/// `a·b`, `a·a` and `b·b`, eight at a time so that it is done as vectors.
#[inline]
fn products(a: &[f32], b: &[f32]) -> (f32, f32, f32) {
    let mut sums = [[0.0f32; 8]; 3];
    let ((left, la), (right, lb)) = (a.as_chunks::<8>(), b.as_chunks::<8>());
    for (a, b) in left.iter().zip(right) {
        for i in 0..8 {
            sums[0][i] += a[i] * b[i];
            sums[1][i] += a[i] * a[i];
            sums[2][i] += b[i] * b[i];
        }
    }
    let mut out = sums.map(|s| s.iter().sum::<f32>());
    for (a, b) in la.iter().zip(lb) {
        out[0] += a * b;
        out[1] += a * a;
        out[2] += b * b;
    }
    (out[0], out[1], out[2])
}

/// Where the cycles are, given the pitch every [`HOP`].
pub(crate) fn marks(samples: &[f32], rate: f32, pitch: &[f32]) -> Vec<Mark> {
    let hop = rate * HOP;
    let step = ((rate * QUIET_STEP) as usize).max(1);
    let end = samples.len();
    let mut out: Vec<Mark> = Vec::with_capacity(end / step + 8);
    let quiet = |from: usize, to: usize, out: &mut Vec<Mark>| {
        // Evenly, and leaving room for the first beat of the voice.
        let n = (to.saturating_sub(from)) / step;
        out.extend((0..n).map(|i| Mark::new(from + (to - from) * i / n, false)));
    };
    let mut done = 0;
    let mut f = 0;
    while f < pitch.len() {
        if pitch[f] <= 0.0 {
            f += 1;
            continue;
        }
        let first = f;
        while f < pitch.len() && pitch[f] > 0.0 {
            f += 1;
        }
        let from = ((first as f32 - 0.5).max(0.0) * hop) as usize;
        let to = (((f as f32 - 0.5) * hop) as usize).min(end);
        let period = |at: usize| {
            let i = ((at as f32 / hop + 0.5) as usize).clamp(first, f - 1);
            rate / pitch[i]
        };
        let beats = beats(samples, from.max(done), to, &period);
        if beats.len() < 3 {
            continue;
        }
        quiet(done, beats[0], &mut out);
        done = beats[beats.len() - 1] + period(beats[beats.len() - 1]) as usize;
        out.extend(beats.into_iter().map(|at| Mark::new(at, true)));
    }
    quiet(done.min(end), end, &mut out);
    if out.is_empty() && end > 0 {
        out.push(Mark::new(0, false));
    }
    out
}

/// The beats of one voiced stretch, in order.
fn beats(samples: &[f32], from: usize, to: usize, period: &impl Fn(usize) -> f32) -> Vec<usize> {
    if to <= from + 8 {
        return Vec::new();
    }
    let middle = (from + to) / 2;
    let t = period(middle) as usize;
    let near = middle.saturating_sub(t / 2).max(from)..(middle + t / 2 + 1).min(to);
    // Which way up the recording is: its beats are the sharper side.
    let stretch = &samples[from..to];
    let skew: f64 = stretch.iter().map(|&s| f64::from(s).powi(3)).sum();
    let sign = if skew < 0.0 { -1.0f32 } else { 1.0 };
    let Some(start) = near.max_by(|&a, &b| (samples[a] * sign).total_cmp(&(samples[b] * sign)))
    else {
        return Vec::new();
    };
    let mut out = vec![start];
    for forward in [false, true] {
        let mut at = start;
        loop {
            let t = period(at);
            let (lo, hi) = match forward {
                true => (at as f32 + 0.82 * t, at as f32 + 1.2 * t),
                false => (at as f32 - 1.2 * t, at as f32 - 0.82 * t),
            };
            if lo < from as f32 || hi >= to as f32 {
                break;
            }
            let expected = if forward {
                at as f32 + t
            } else {
                at as f32 - t
            };
            at = likest(samples, at, lo as usize..hi as usize + 1, expected, t, sign);
            out.push(at);
        }
        if !forward {
            out.reverse();
        }
    }
    out.dedup();
    out
}

/// Where in `places` the wave is most like it is at `at`, leaning towards where
/// it was expected and towards a peak.
fn likest(
    samples: &[f32],
    at: usize,
    places: std::ops::Range<usize>,
    expected: f32,
    t: f32,
    sign: f32,
) -> usize {
    let half = (t * 0.5) as usize;
    let here = |c: usize| samples.get(c.checked_sub(half)?..c + half);
    let Some(now) = here(at) else {
        return expected as usize;
    };
    let top = samples[places.start..places.end.min(samples.len())]
        .iter()
        .fold(1e-6f32, |m, s| m.max(s * sign));
    let score = |c: usize| {
        let Some(then) = here(c) else {
            return f32::MIN;
        };
        let (ab, aa, bb) = products(now, then);
        let off = (c as f32 - expected) / t;
        ab / (aa * bb).sqrt().max(1e-9) + 0.15 * samples[c] * sign / top - off * off
    };
    // Every third, and then the ones beside the best.
    let mut best = (f32::MIN, expected as usize);
    for c in places.clone().step_by(3) {
        let s = score(c);
        if s > best.0 {
            best = (s, c);
        }
    }
    for c in [
        best.1.saturating_sub(2),
        best.1.saturating_sub(1),
        best.1 + 1,
        best.1 + 2,
    ] {
        if places.contains(&c) && c < samples.len() {
            let s = score(c);
            if s > best.0 {
                best = (s, c);
            }
        }
    }
    best.1
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Something like a throat: a pulse a cycle through two resonances.
    pub fn voice(rate: f32, seconds: f32, hz: impl Fn(f32) -> f32) -> (Vec<f32>, Vec<usize>) {
        let n = (rate * seconds) as usize;
        let mut phase = 0.0f32;
        let mut beats = Vec::new();
        let mut states = [[0.0f32; 2]; 2];
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            phase += hz(i as f32 / rate) / rate;
            let mut x = 0.0;
            if phase >= 1.0 {
                phase -= 1.0;
                x = 1.0;
                beats.push(i);
            }
            let mut y = 0.0;
            for (s, (f, b)) in states.iter_mut().zip([(700.0, 90.0), (1200.0, 110.0)]) {
                let r = (-std::f32::consts::PI * b / rate).exp();
                let c = 2.0 * r * (std::f32::consts::TAU * f / rate).cos();
                let v = x + c * s[0] - r * r * s[1];
                *s = [v, s[0]];
                y += v * 0.1;
            }
            out.push(y);
        }
        (out, beats)
    }

    #[test]
    fn the_pitch_of_a_voice_is_found_wherever_it_goes() {
        for rate in [16_000.0, 22_050.0, 44_100.0, 48_000.0] {
            for base in [80.0, 130.0, 220.0, 440.0, 800.0] {
                let hz = |t: f32| base * 2f32.powf(0.15 * (t * 12.0).sin());
                let (sound, _) = voice(rate, 0.6, hz);
                let found = pitch(&sound, rate);
                let middle = &found[15..found.len() - 15];
                for (i, f) in middle.iter().enumerate() {
                    let wanted = hz((i + 15) as f32 * HOP);
                    assert!(
                        (f / wanted).log2().abs() < 0.04,
                        "{base} at {rate}: {f} for {wanted}"
                    );
                }
            }
        }
    }

    #[test]
    fn marks_fall_once_a_cycle_and_always_at_the_same_place_in_it() {
        let (sound, beats) = voice(44_100.0, 0.8, |t| 150.0 + 100.0 * t);
        let found = Sound::new(&sound, 44_100.0, None);
        let voiced: Vec<usize> = found
            .marks
            .iter()
            .filter(|m| m.voiced())
            .map(|m| m.at())
            .collect();
        assert!(
            voiced.len() + 12 > beats.len(),
            "{} of {}",
            voiced.len(),
            beats.len()
        );
        let off: Vec<i64> = voiced
            .iter()
            .map(|&m| {
                let near = beats.iter().min_by_key(|&&b| b.abs_diff(m)).unwrap();
                m as i64 - *near as i64
            })
            .collect();
        let (lo, hi) = (off.iter().min().unwrap(), off.iter().max().unwrap());
        assert!(hi - lo <= 8, "{lo}..{hi}");
        assert!(found.marks.windows(2).all(|w| w[0].at() < w[1].at()));
    }

    #[test]
    fn noise_and_silence_have_no_pitch_but_are_marked_all_the_same() {
        let mut seed = 7u32;
        let noise: Vec<f32> = (0..22_050)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 16) as f32 / 65_536.0 - 0.5
            })
            .collect();
        let found = pitch(&noise, 22_050.0);
        let voiced = found.iter().filter(|&&f| f > 0.0).count();
        assert!(voiced < found.len() / 10, "{voiced} of {}", found.len());
        let still = Sound::new(&vec![0.0; 22_050], 22_050.0, None);
        assert_eq!(still.marks.len(), 250);
        for n in [0, 1, 5, 100] {
            Sound::new(&vec![0.1; n], 22_050.0, None);
        }
        for bad in [f32::NAN, f32::INFINITY, 1e30, -1e30] {
            let noise: Vec<f32> = noise.iter().map(|s| s * bad).collect();
            for hz in [None, Some(vec![bad; 200]), Some(vec![-bad; 200])] {
                Sound::new(&noise, 22_050.0, hz);
            }
        }
    }
}
