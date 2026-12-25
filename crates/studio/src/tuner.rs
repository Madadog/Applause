//! **A tuner**, on any input of the device.
//!
//! It listens to the socket and not to a track: nothing has to be armed, and
//! nothing is heard, so a guitar can be tuned between takes with the monitors
//! up. It reads the last fraction of a second of the input from the session's
//! memory of what came in ([`Session::latest_input`]) and says what note that
//! is and how far out.
//!
//! [`Session::latest_input`]: applause_session::Session::latest_input
//!
//! # How the pitch is found
//!
//! By the period, not by the loudest partial: a low E string's fundamental is
//! often its quietest part. The signal is compared with itself moved along
//! (the difference function of YIN, de Cheveigné and Kawahara 2002) at a
//! quarter of the rate, which is plenty for which period it is; then the
//! period is found again to a fraction of a sample at the full rate, which is
//! what a cent is measured in.

use egui::{pos2, vec2, Align2, FontId, Rect, RichText, Sense, Stroke, Ui};

use crate::theme;

/// The lowest note listened for: the B below a five-string bass's low B.
const LOWEST_HZ: f32 = 26.0;
/// The highest: past the top of a piccolo.
const HIGHEST_HZ: f32 = 4_200.0;
/// How unlike itself, moved along a period, a signal may be and still have a
/// pitch.
const CLEAR: f32 = 0.15;
/// Quieter than this there is nothing to tune.
const QUIET: f32 = 0.002;
/// How much of the input is looked at, in seconds: three periods of the
/// lowest note.
pub const LISTEN_SECS: f32 = 0.16;

/// What the tuner heard.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reading {
    pub hz: f32,
    /// The nearest note, as a MIDI key.
    pub key: i32,
    /// How far from it: negative is flat.
    pub cents: f32,
}

impl Reading {
    pub fn of(hz: f32, a4: f32) -> Self {
        let exact = 69.0 + 12.0 * (hz / a4).log2();
        let key = exact.round();
        Self {
            hz,
            key: key as i32,
            cents: (exact - key) * 100.0,
        }
    }

    /// `E2`, `F♯4`.
    pub fn name(&self) -> String {
        const NAMES: [&str; 12] = [
            "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
        ];
        let octave = self.key.div_euclid(12) - 1;
        format!("{}{octave}", NAMES[self.key.rem_euclid(12) as usize])
    }

    /// Whether it is as near as a string is ever tuned.
    pub fn in_tune(&self) -> bool {
        self.cents.abs() < 3.0
    }

    pub fn words(&self) -> String {
        match self.cents {
            c if c.abs() < 3.0 => "in tune".into(),
            c if c < 0.0 => format!("{:.0} cents flat: tighten", -c),
            c => format!("{c:.0} cents sharp: slacken"),
        }
    }
}

/// The pitch of `samples` at `rate`, if it has one.
pub fn detect(samples: &[f32], rate: f32) -> Option<f32> {
    if !(rate.is_finite() && rate >= 4_000.0) || samples.len() < 64 {
        return None;
    }
    let mean = samples.iter().sum::<f32>() / samples.len() as f32;
    let power = samples.iter().map(|x| (x - mean) * (x - mean)).sum::<f32>() / samples.len() as f32;
    if !(power.is_finite() && power.sqrt() >= QUIET) {
        return None;
    }
    // High notes first, at the full rate and over a short stretch: their
    // periods are a few samples long, and looked for coarsely the first one
    // found would be two or three of them.
    let short = &samples[samples.len() - samples.len().min((rate * 0.045) as usize)..];
    if let Some(period) = period(short, rate / HIGHEST_HZ, rate / SPLIT_HZ) {
        // A period of a dozen samples is known to a tenth of one, which is
        // cents; several of them end to end are known as well, and the
        // error is shared among them.
        let several = (160.0 / period).floor().max(1.0);
        let fine = nearest(short, period * several, (period / 3.0).min(3.0))
            .map_or(period, |many| many / several);
        return Some(rate / fine);
    }
    // Low ones at about 12 kHz, which is plenty for which period it is…
    let step = ((rate / 12_000.0).round() as usize).max(1);
    let small: Vec<f32> = samples
        .chunks_exact(step)
        .map(|c| c.iter().sum::<f32>() / step as f32)
        .collect();
    let small_rate = rate / step as f32;
    let coarse = period(&small, small_rate / (SPLIT_HZ * 1.2), small_rate / LOWEST_HZ)?;
    // …and then finely, at the full rate, about where that was.
    let about = coarse * step as f32;
    let reach = step as f32 + 1.0;
    let fine = nearest(samples, about, reach).unwrap_or(about);
    Some(rate / fine)
}

/// Above this the period is looked for at the full rate.
const SPLIT_HZ: f32 = 350.0;

/// How unlike itself `signal` is, moved along by `lag`.
fn unlike(signal: &[f32], window: usize, lag: usize) -> f32 {
    (0..window)
        .map(|j| {
            let d = signal[j] - signal[j + lag];
            d * d
        })
        .sum()
}

/// The bottom of the curve through three points a lag apart, as a part of a
/// lag from the middle one.
fn bottom(before: f32, here: f32, after: f32) -> f32 {
    let bend = before - 2.0 * here + after;
    match bend > 0.0 {
        true => (0.5 * (before - after) / bend).clamp(-1.0, 1.0),
        false => 0.0,
    }
}

/// The shortest lag between `shortest` and `longest` samples at which
/// `signal` is like itself, to a fraction of a sample: the difference
/// function of YIN, each lag over the mean of those up to it, so that no lag
/// at all is not the best lag.
fn period(signal: &[f32], shortest: f32, longest: f32) -> Option<f32> {
    let longest = (longest.ceil() as usize + 1).min(signal.len() / 2);
    let shortest = (shortest.floor() as usize).max(2);
    if longest <= shortest + 1 {
        return None;
    }
    let window = signal.len() - longest - 1;
    let mut running = 0.0;
    let mut scaled = vec![1.0f32; longest + 2];
    for lag in 1..=longest + 1 {
        let d = unlike(signal, window, lag);
        running += d;
        scaled[lag] = if running > 0.0 { d * lag as f32 / running } else { 1.0 };
    }
    // The first dip that is clear, followed down to its bottom; a later one
    // that is as deep is the same note an octave or two below.
    // A period of a few samples has its bottom between two of them, so it is
    // the bottom of the curve through the dip that has to be clear, not the
    // sample nearest it.
    let dip = |l: usize| {
        let (before, here, after) = (scaled[l - 1], scaled[l], scaled[l + 1]);
        let nudge = bottom(before, here, after);
        (nudge, here - 0.25 * (before - after) * nudge)
    };
    let lag = (shortest..longest).find(|&l| {
        scaled[l] <= scaled[l - 1] && scaled[l] <= scaled[l + 1] && dip(l).1 < CLEAR
    })?;
    Some(lag as f32 + dip(lag).0)
}

/// The lag within `reach` of `about` at which `signal` is most like itself.
fn nearest(signal: &[f32], about: f32, reach: f32) -> Option<f32> {
    let from = ((about - reach).floor() as usize).max(2);
    let to = (about + reach).ceil() as usize;
    if to + 2 >= signal.len() / 2 || to <= from {
        return None;
    }
    let window = signal.len() - to - 2;
    let ds: Vec<f32> = (from - 1..=to + 1).map(|lag| unlike(signal, window, lag)).collect();
    let best = (1..ds.len() - 1).min_by(|a, b| ds[*a].total_cmp(&ds[*b]))?;
    Some((from - 1 + best) as f32 + bottom(ds[best - 1], ds[best], ds[best + 1]))
}

/// A tuner that does not flicker: what it last heard stays for a moment after
/// the string has died, and a reading settles rather than jumping about.
#[derive(Default)]
pub struct Tuner {
    shown: Option<(Reading, f64)>,
    scratch: Vec<f32>,
}

impl Tuner {
    /// Look at the last of `channel`, at time `now`.
    pub fn listen(
        &mut self,
        session: &applause_session::Session,
        channel: u32,
        now: f64,
    ) -> Option<Reading> {
        let rate = session.device().map_or(0.0, |d| d.sample_rate as f32);
        self.scratch.clear();
        let n = (rate * LISTEN_SECS) as usize;
        session.latest_input(channel as usize, n, &mut self.scratch);
        let a4 = 440.0;
        match detect(&self.scratch, rate) {
            Some(hz) => {
                let hz = match self.shown {
                    // The same note still: most of the way to the new figure.
                    Some((was, _)) if (hz / was.hz).log2().abs() < 1.0 / 24.0 => {
                        was.hz + (hz - was.hz) * 0.35
                    }
                    _ => hz,
                };
                self.shown = Some((Reading::of(hz, a4), now));
            }
            None => {
                if self.shown.is_some_and(|(_, at)| now - at > 1.5) {
                    self.shown = None;
                }
            }
        }
        self.shown.map(|(r, _)| r)
    }

    pub fn forget(&mut self) {
        self.shown = None;
    }
}

/// The tuner's face: the note, a needle fifty cents either way, and what to
/// do about it.
pub fn show(ui: &mut Ui, channel: u32, names: &[String], reading: Option<&Reading>) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(format!("Tuner · input {}", crate::inputs::label(names, &[channel])))
                .color(theme::text_dim()),
        );
    });
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width().min(420.0), 54.0), Sense::hover());
    crate::a11y::text(
        &resp,
        "Tuner".into(),
        &reading.map_or("no note".into(), |r| format!("{} {}", r.name(), r.words())),
    );
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 3.0, theme::void());
    let name = Rect::from_min_size(rect.min, vec2(74.0, rect.height()));
    let dial = Rect::from_min_max(pos2(name.max.x + 6.0, rect.min.y + 6.0), rect.max - vec2(8.0, 22.0));
    // The scale: a tick every ten cents, the middle one taller.
    for k in -5..=5 {
        let x = dial.center().x + k as f32 / 5.0 * dial.width() / 2.0;
        let tall = if k == 0 { dial.height() } else { dial.height() * 0.45 };
        p.line_segment(
            [pos2(x, dial.max.y - tall), pos2(x, dial.max.y)],
            Stroke::new(1.0, theme::text_dim()),
        );
    }
    let Some(r) = reading else {
        p.text(
            name.center(),
            Align2::CENTER_CENTER,
            "—",
            FontId::proportional(26.0),
            theme::text_dim(),
        );
        p.text(
            pos2(dial.center().x, rect.max.y - 10.0),
            Align2::CENTER_CENTER,
            "Play one string",
            FontId::proportional(11.0),
            theme::text_dim(),
        );
        return;
    };
    let colour = match r.cents.abs() {
        c if c < 3.0 => theme::meter(),
        c if c < 15.0 => theme::meter_hot(),
        _ => theme::meter_clip(),
    };
    p.text(
        name.center(),
        Align2::CENTER_CENTER,
        r.name(),
        FontId::proportional(26.0),
        colour,
    );
    let x = dial.center().x + (r.cents / 50.0).clamp(-1.0, 1.0) * dial.width() / 2.0;
    p.rect_filled(
        Rect::from_min_max(pos2(x - 2.0, dial.min.y), pos2(x + 2.0, dial.max.y)),
        1.0,
        colour,
    );
    p.text(
        pos2(dial.center().x, rect.max.y - 10.0),
        Align2::CENTER_CENTER,
        format!("{} · {:.1} Hz", r.words(), r.hz),
        FontId::proportional(11.0),
        theme::text(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A string: a fundamental quieter than its second and third partials.
    fn string(hz: f32, rate: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| {
                let t = i as f32 / rate * std::f32::consts::TAU * hz;
                0.1 * t.sin() + 0.25 * (2.0 * t).sin() + 0.15 * (3.0 * t + 0.4).sin()
            })
            .collect()
    }

    fn cents(a: f32, b: f32) -> f32 {
        1200.0 * (a / b).log2()
    }

    #[test]
    fn a_string_is_heard_to_within_a_cent_or_two() {
        for rate in [44_100.0, 48_000.0, 96_000.0, 22_050.0] {
            for hz in [30.87, 41.2, 82.41, 110.0, 146.83, 196.0, 329.63, 440.0, 1_318.5, 2_637.0] {
                let n = (rate * LISTEN_SECS) as usize;
                let got = detect(&string(hz, rate, n), rate)
                    .unwrap_or_else(|| panic!("{hz} Hz at {rate} had no pitch"));
                let out = cents(got, hz);
                assert!(out.abs() < 2.0, "{hz} Hz at {rate}: {got} Hz, {out} cents");
            }
        }
    }

    #[test]
    fn six_cents_flat_is_said_to_be() {
        let rate = 48_000.0;
        let hz = 110.0 * 2f32.powf(-6.0 / 1200.0);
        let got = detect(&string(hz, rate, 7_680), rate).unwrap();
        let r = Reading::of(got, 440.0);
        assert_eq!(r.name(), "A2");
        assert!((r.cents + 6.0).abs() < 1.5, "{}", r.cents);
        assert!(r.words().contains("flat"));
        assert!(!r.in_tune());
        assert!(Reading::of(440.0, 440.0).in_tune());
        assert_eq!(Reading::of(277.18, 440.0).name(), "C#4");
        assert_eq!(Reading::of(16.35, 440.0).name(), "C0");
    }

    #[test]
    fn what_has_no_pitch_has_none() {
        let rate = 48_000.0;
        assert_eq!(detect(&[], rate), None);
        assert_eq!(detect(&vec![0.0; 8_192], rate), None, "silence");
        assert_eq!(detect(&vec![0.7; 8_192], rate), None, "a standing voltage");
        // Hiss: the same every time, and no period in it.
        let mut seed = 12_345u32;
        let hiss: Vec<f32> = (0..8_192)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5
            })
            .collect();
        assert_eq!(detect(&hiss, rate), None, "hiss");
        assert_eq!(detect(&string(110.0, rate, 8_192), f32::NAN), None);
        assert_eq!(detect(&string(110.0, rate, 8_192), 0.0), None);
        assert_eq!(detect(&vec![f32::NAN; 8_192], rate), None);
        // Too little of it to say.
        assert_eq!(detect(&string(30.0, rate, 100), rate), None);
    }
}
