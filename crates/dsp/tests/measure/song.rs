//! A song to play an effect through: tempos, a loop, and blocks of any size,
//! told to it as the engine tells it.

#![allow(dead_code)]

use applause_plugin::{Plugin, SongLoop, SongPosition};

/// Steps to a quarter note a song's positions are stated in.
const GRID: f64 = 960.0;

#[derive(Clone)]
pub struct Song {
    pub rate: f64,
    /// The beat each tempo begins on, and the tempo. The first is at nought.
    pub tempos: Vec<(f64, f64)>,
    pub meter: (u16, u16),
    /// The beats between which it goes round.
    pub loops: Option<(f64, f64)>,
    /// Whether the host says that it will.
    pub tells: bool,
}

impl Song {
    pub fn at(rate: f64, tempo: f64) -> Self {
        Song {
            rate,
            tempos: vec![(0.0, tempo)],
            meter: (4, 4),
            loops: None,
            tells: true,
        }
    }

    /// The sample each tempo begins on, its beat there and the tempo.
    fn stretches(&self) -> Vec<(i64, f64, f64)> {
        let mut out: Vec<(i64, f64, f64)> = Vec::new();
        for &(beat, tempo) in &self.tempos {
            let start = match out.last() {
                None => 0,
                Some(&(at, b, t)) => at + ((beat - b) * 60.0 * self.rate / t).round() as i64,
            };
            out.push((start, beat, tempo));
        }
        out
    }

    pub fn sample_of(&self, beat: f64) -> i64 {
        let s = self.stretches();
        let &(at, b, t) = s.iter().rev().find(|s| s.1 <= beat + 1e-9).unwrap_or(&s[0]);
        (at as f64 + (beat - b) * 60.0 * self.rate / t).round() as i64
    }

    fn position(&self, sample: i64) -> SongPosition {
        let s = self.stretches();
        let &(at, b, tempo) = s.iter().rev().find(|s| s.0 <= sample).unwrap_or(&s[0]);
        let per = tempo / (60.0 * self.rate);
        let exact = b + (sample - at) as f64 * per;
        let near = (exact * GRID).round() / GRID;
        let beat = match (exact - near).abs() <= 0.500_001 * per {
            true => near,
            false => exact,
        };
        let long = 4.0 * f64::from(self.meter.0) / f64::from(self.meter.1);
        let bar = (beat / long + 1e-9).floor();
        let looping = self.loops.filter(|_| self.tells).map(|(a, b)| SongLoop {
            start: self.sample_of(a) as u64,
            end: self.sample_of(b) as u64,
            start_beat: a,
            end_beat: b,
        });
        SongPosition {
            frame: 0,
            playing: true,
            recording: false,
            sample,
            beat,
            tempo,
            meter: self.meter,
            bar: bar as i32,
            bar_start: bar * long,
            looping,
        }
    }

    /// The song's sample at each of `n` from sample `from`: with a loop it goes
    /// round.
    pub fn samples(&self, from: i64, n: usize) -> Vec<i64> {
        let round = self
            .loops
            .map(|(a, b)| (self.sample_of(a), self.sample_of(b)));
        let mut at = from;
        (0..n)
            .map(|_| {
                let here = at;
                at += 1;
                if let Some((start, _)) = round.filter(|r| r.1 == at) {
                    at = start;
                }
                here
            })
            .collect()
    }

    /// Play `l` and `r` through `p` from the song's sample `from`, in blocks of
    /// what `sizes` says in turn.
    pub fn play(
        &self,
        p: &mut dyn Plugin,
        from: i64,
        l: &mut [f32],
        r: &mut [f32],
        sizes: &[usize],
    ) {
        self.play_with(p, from, l, r, sizes, &mut |_, _| {});
    }

    /// The same, with `before` each block given how many samples there have
    /// been.
    pub fn play_with(
        &self,
        p: &mut dyn Plugin,
        from: i64,
        l: &mut [f32],
        r: &mut [f32],
        sizes: &[usize],
        before: &mut dyn FnMut(&mut dyn Plugin, usize),
    ) {
        let at = self.samples(from, l.len());
        let starts: Vec<i64> = self.stretches().iter().map(|s| s.0).collect();
        let mut done = 0;
        let mut sizes = sizes.iter().cycle();
        while done < l.len() {
            let n = (*sizes.next().unwrap()).min(l.len() - done);
            let marks: Vec<SongPosition> = (0..n)
                .filter(|k| {
                    let here = at[done + k];
                    *k == 0 || here != at[done + k - 1] + 1 || starts.contains(&here)
                })
                .map(|k| SongPosition {
                    frame: k as u32,
                    ..self.position(at[done + k])
                })
                .collect();
            before(p, done);
            p.set_song(&marks);
            p.process(&mut l[done..done + n], &mut r[done..done + n], &[]);
            done += n;
        }
    }
}

/// Something like a mix, in time with a song at `tempo` from its beginning: a
/// kick on every beat, a snare on every other, hats, a bass, and a chord that
/// changes every bar. It peaks at about −3 dB.
pub fn music(n: usize, rate: f32, tempo: f64) -> (Vec<f32>, Vec<f32>) {
    let beat = 60.0 / tempo * f64::from(rate);
    let mut seed = 5u32;
    let mut hiss = move || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as f32 / (1 << 23) as f32 - 1.0
    };
    // Every sound counts its own time from where it began, so that no phase
    // runs on for longer than it can be told exactly.
    let ring = |hz: f32, t: f32| (std::f32::consts::TAU * hz * t).sin();
    let saw = |hz: f32, t: f32| {
        (1..7)
            .map(|k| ring(hz * k as f32, t) / k as f32)
            .sum::<f32>()
    };
    let chords = [[57, 60, 64], [53, 57, 60], [48, 52, 55], [55, 59, 62]];
    let hz = |key: i32| 440.0 * ((key - 69) as f32 / 12.0).exp2();
    let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
    for k in 0..n {
        let since = |every: f64, after: f64| {
            let at = (k as f64 / beat - after).rem_euclid(every);
            (at * beat) as f32 / rate
        };
        let (kick, snare, hat, bar) = (
            since(1.0, 0.0),
            since(2.0, 1.0),
            since(0.5, 0.25),
            since(4.0, 0.0),
        );
        let chord = chords[(k as f64 / beat / 4.0) as usize % 4];
        let low = 0.45 * ring(48.0 + 90.0 * (-kick * 40.0).exp(), kick) * (-kick * 9.0).exp();
        let snare = 0.25 * hiss() * (-snare * 18.0).exp();
        let hat = 0.12 * hiss() * (-hat * 60.0).exp();
        let bass = 0.12 * saw(hz(chord[0] - 24), bar);
        let [a, b, c] = chord.map(|key| 0.07 * saw(hz(key), bar) * (-bar * 0.8).exp());
        l[k] = low + snare + hat * 0.6 + bass + a + b * 0.7 + c * 0.3;
        r[k] = low + snare + hat + bass + a + b * 0.3 + c * 0.7;
    }
    (l, r)
}
