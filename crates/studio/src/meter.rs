//! **A level meter that tells you two things at once**: how loud a signal is,
//! and how loud its loudest moments are.
//!
//! The engine measures, per channel, the peak since the last read and a 300 ms
//! RMS (see `applause_engine::level`). This module adds what a reader of a
//! meter needs on top, which is time — and time is the frontend's, so it lives
//! here rather than on the audio thread.
//!
//! # What one column shows
//!
//! - **The body: RMS.** Slow, steady, the level a mix is balanced by. It is
//!   the solid bar.
//! - **Over it: the peak.** Rises the instant a sample does and falls at
//!   [`PEAK_FALL`] dB a second, drawn in the same colours at half strength
//!   from the top of the body up. A snare or a pluck shows as a flick above a
//!   body that barely moves — which a meter drawing only the RMS hides, and a
//!   meter drawing only the peak makes impossible to read.
//! - **A held line: the recent maximum.** Sits at the highest peak for
//!   [`HOLD_SECS`], then falls at [`HOLD_FALL`] dB a second, so the eye has
//!   time to catch a peak the bar has already left.
//! - **A latch at the top: it clipped.** Lit by any peak at or over 0 dBFS
//!   and kept until reset, because a clip lasts one sample and the person
//!   mixing was looking somewhere else.
//!
//! Under the meter, the **maximum peak** since the last reset, in dBFS. Click
//! it to reset that strip; Ctrl+click resets every strip.
//!
//! # Columns are channels
//!
//! A track's output is stereo and gets two columns; an armed track meters its
//! **input** instead, which is one column for a mono microphone and two for a
//! pair — drawn in its own blue, so it cannot be mistaken for playback. (Not
//! the arm colour, which is red, and red on a meter means it clipped.) A
//! meter never invents a stereo image that was not measured.

use std::collections::BTreeMap;

use egui::{pos2, Color32, Painter, Rect};

use applause_model::ids::TrackId;
use applause_session::{Level, TrackLevels};

use crate::strip::Along;
use crate::theme;

/// How long the held line stays at a peak before it starts to fall.
pub const HOLD_SECS: f64 = 1.5;
/// How fast the peak overlay falls, in dB a second — the IEC "fast" meter's
/// return, quick enough that the next transient shows as a new flick.
pub const PEAK_FALL: f32 = 26.0;
/// How fast the held line falls once its hold is over.
pub const HOLD_FALL: f32 = 20.0;
/// Below this a meter is empty, and a column that has fallen here is at rest.
pub const FLOOR_DB: f32 = -70.0;
/// The levels the meter marks across its face, in dBFS.
pub const TICKS: [f32; 5] = [0.0, -6.0, -12.0, -24.0, -48.0];

/// Decibels from a linear amplitude, floored.
pub fn db(amplitude: f32) -> f32 {
    if amplitude <= 0.0 {
        return FLOOR_DB;
    }
    (20.0 * amplitude.log10()).max(FLOOR_DB)
}

/// One column's moving parts, in dBFS.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Column {
    /// The peak overlay: instant attack, [`PEAK_FALL`] release.
    pub peak: f32,
    /// The RMS body, as the engine measured it.
    pub rms: f32,
    /// The held line, and when it was last raised.
    pub hold: f32,
    held_at: f64,
}

impl Default for Column {
    fn default() -> Self {
        Self {
            peak: FLOOR_DB,
            rms: FLOOR_DB,
            hold: FLOOR_DB,
            held_at: f64::NEG_INFINITY,
        }
    }
}

impl Column {
    fn take(&mut self, peak: f32, rms: f32, now: f64, dt: f32) {
        let peak = db(peak);
        self.peak = peak.max(self.peak - PEAK_FALL * dt).max(FLOOR_DB);
        // An average is never over the peak. When the device goes, the last one
        // it left would stand there for good; this way it falls with the peak.
        self.rms = db(rms).min(self.peak);
        if peak >= self.hold {
            self.hold = peak;
            self.held_at = now;
        } else if now - self.held_at > HOLD_SECS {
            self.hold = (self.hold - HOLD_FALL * dt).max(peak).max(FLOOR_DB);
        }
    }

    fn at_rest(&self) -> bool {
        self.peak <= FLOOR_DB && self.rms <= FLOOR_DB && self.hold <= FLOOR_DB
    }
}

/// One meter: its columns, and the maximum peak since it was last reset.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ballistics {
    pub columns: [Column; 2],
    /// How many columns to draw — the channels the signal has, and at least
    /// one, so an input with nothing captured is an empty column rather than
    /// no meter.
    pub channels: u8,
    /// The largest peak since the last reset, linear. `>= 1.0` is a clip.
    pub max: f32,
    /// Whether this is an armed track's input rather than its playback.
    pub input: bool,
}

impl Ballistics {
    /// Fold one reading in. `dt` is the time since the last one, in seconds.
    pub fn take(&mut self, level: &Level, input: bool, now: f64, dt: f32) {
        // A strip that starts or stops metering its input is a different
        // signal: what the playback peaked at says nothing about the
        // microphone.
        if input != self.input {
            *self = Ballistics {
                input,
                ..Ballistics::default()
            };
        }
        self.channels = level.channels.clamp(1, 2);
        for ch in 0..2 {
            let (peak, rms) = match ch < level.channels as usize {
                true => (level.peak[ch], level.rms[ch]),
                false => (0.0, 0.0),
            };
            self.columns[ch].take(peak, rms, now, dt);
        }
        self.max = self.max.max(level.max_peak());
    }

    /// Whether anything is still moving — a frame is wanted until it is not.
    pub fn moving(&self) -> bool {
        !self.columns.iter().all(Column::at_rest)
    }

    pub fn clipped(&self) -> bool {
        self.max >= 1.0
    }

    pub fn reset(&mut self) {
        self.max = 0.0;
        for c in &mut self.columns {
            c.hold = c.peak;
        }
    }

    /// The maximum peak as the readout prints it: dBFS to a tenth, or a dash
    /// before anything has sounded.
    pub fn max_label(&self) -> String {
        match db(self.max) {
            d if d <= FLOOR_DB => "—".into(),
            d if d > 0.0 => format!("+{d:.1}"),
            d => format!("{d:.1}"),
        }
    }
}

/// Every strip's meter, and the master's. View state: it lives in the app,
/// is updated once a frame from the session's readings, and is drawn by the
/// mixer.
#[derive(Clone, Debug, Default)]
pub struct Meters {
    tracks: BTreeMap<TrackId, Ballistics>,
    pub master: Ballistics,
    last: Option<f64>,
}

impl Meters {
    /// Fold in one frame's readings. `inputs` are the tracks metering their
    /// input (armed audio tracks); every other track meters its output.
    pub fn update(&mut self, levels: &[TrackLevels], inputs: &[TrackId], master: Level, now: f64) {
        // Clamped: the first frame, and a frame after the window was hidden,
        // would otherwise drop every peak to the floor at once.
        let dt = self
            .last
            .map_or(0.0, |last| (now - last).clamp(0.0, 0.25) as f32);
        self.last = Some(now);
        self.tracks
            .retain(|id, _| levels.iter().any(|l| l.track == *id));
        for l in levels {
            let input = inputs.contains(&l.track);
            let level = match input {
                true => l.input,
                false => l.out,
            };
            self.tracks
                .entry(l.track)
                .or_default()
                .take(&level, input, now, dt);
        }
        self.master.take(&master, false, now, dt);
    }

    pub fn get(&self, track: TrackId) -> Option<&Ballistics> {
        self.tracks.get(&track)
    }

    /// Whether any meter is still moving.
    pub fn moving(&self) -> bool {
        self.master.moving() || self.tracks.values().any(Ballistics::moving)
    }

    /// Reset one strip's maximum and clip latch — `None` is the master.
    pub fn reset(&mut self, track: Option<TrackId>) {
        match track {
            Some(t) => {
                if let Some(b) = self.tracks.get_mut(&t) {
                    b.reset();
                }
            }
            None => self.master.reset(),
        }
    }

    /// Reset every strip and the master.
    pub fn reset_all(&mut self) {
        self.master.reset();
        self.tracks.values_mut().for_each(Ballistics::reset);
    }
}

/// Draw a meter into `rect`. `travel` maps dBFS to 0..1 up the meter — the
/// fader's own curve, so a meter's 0 dB sits level with its fader's.
pub fn draw(p: &Painter, rect: Rect, b: &Ballistics, travel: impl Fn(f32) -> f32) {
    bars(p, rect, b, Along::Up, &travel);
    // The scale, as notches cut across the bars, so it reads over a full meter
    // as well as an empty one.
    for tick in TICKS {
        let at = rect.max.y - travel(tick).clamp(0.0, 1.0) * rect.height();
        p.line_segment(
            [pos2(rect.min.x, at), pos2(rect.max.x, at)],
            egui::Stroke::new(1.0, Color32::from_black_alpha(110)),
        );
    }
    if b.clipped() {
        clip_light(p, rect, Along::Up);
    }
}

/// The light at the loud end that stays on once a signal has clipped.
fn clip_light(p: &Painter, rect: Rect, along: Along) {
    let light = match along {
        Along::Up => Rect::from_min_max(rect.min, pos2(rect.max.x, rect.min.y + 3.0)),
        Along::Right => Rect::from_min_max(pos2(rect.max.x - 3.0, rect.min.y), rect.max),
    };
    p.rect_filled(light, 1.0, theme::meter_clip());
}

/// The same without its scale, for one too small to read off: a track's
/// header, a plugin's window.
pub fn draw_slim(
    p: &Painter,
    rect: Rect,
    b: &Ballistics,
    along: Along,
    travel: impl Fn(f32) -> f32,
) {
    bars(p, rect, b, along, travel);
    if b.clipped() {
        clip_light(p, rect, along);
    }
}

fn bars(p: &Painter, rect: Rect, b: &Ballistics, along: Along, travel: impl Fn(f32) -> f32) {
    p.rect_filled(rect, 1.0, theme::void());
    let n = b.channels.clamp(1, 2) as usize;
    let gap = if n > 1 { 1.0 } else { 0.0 };
    let across = match along {
        Along::Up => rect.width(),
        Along::Right => rect.height(),
    };
    let w = (across - gap * (n as f32 - 1.0)) / n as f32;
    let up = |db: f32| travel(db).clamp(0.0, 1.0);
    // A piece of column `i`, between two places along it in points from its
    // quiet end.
    let piece = |i: usize, from: f32, to: f32| {
        let at = i as f32 * (w + gap);
        match along {
            Along::Up => Rect::from_min_max(
                pos2(rect.min.x + at, rect.max.y - to),
                pos2(rect.min.x + at + w, rect.max.y - from),
            ),
            Along::Right => Rect::from_min_max(
                pos2(rect.min.x + from, rect.min.y + at),
                pos2(rect.min.x + to, rect.min.y + at + w),
            ),
        }
    };
    let long = match along {
        Along::Up => rect.height(),
        Along::Right => rect.width(),
    };
    let (cool, hot, clip) = match b.input {
        true => (
            theme::meter_input(),
            theme::meter_hot(),
            theme::meter_clip(),
        ),
        false => (theme::meter(), theme::meter_hot(), theme::meter_clip()),
    };
    // A span of a column, coloured by the zones it crosses: cool below −6 dB,
    // hot to 0, clip above.
    let span = |i: usize, from: f32, to: f32, strength: f32| {
        for (lo, hi, colour) in [
            (FLOOR_DB, -6.0, cool),
            (-6.0, 0.0, hot),
            (0.0, f32::INFINITY, clip),
        ] {
            let (a, z) = (from.max(lo), to.min(hi));
            if z > a {
                p.rect_filled(
                    piece(i, up(a) * long, up(z) * long),
                    0.0,
                    colour.gamma_multiply(strength),
                );
            }
        }
    };
    for (i, c) in b.columns.iter().take(n).enumerate() {
        span(i, FLOOR_DB, c.rms, 1.0);
        if c.peak > c.rms {
            span(i, c.rms, c.peak, 0.45);
        }
        if c.hold > FLOOR_DB {
            let colour = match c.hold {
                h if h >= 0.0 => clip,
                h if h > -6.0 => hot,
                _ => theme::text(),
            };
            let at = up(c.hold) * long;
            p.rect_filled(piece(i, at - 0.5, at + 1.0), 0.0, colour);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stereo(peak: f32, rms: f32) -> Level {
        Level {
            peak: [peak, peak],
            rms: [rms, rms],
            channels: 2,
        }
    }

    #[test]
    fn a_transient_shows_over_a_body_that_barely_moved() {
        let mut b = Ballistics::default();
        b.take(&stereo(0.9, 0.05), false, 0.0, 0.0);
        let c = b.columns[0];
        assert!(c.peak > -1.0, "the peak is there at once: {}", c.peak);
        assert!(c.rms < -25.0, "the body is the average: {}", c.rms);
    }

    #[test]
    fn the_peak_falls_and_the_held_line_waits_before_it_does() {
        let mut b = Ballistics::default();
        b.take(&stereo(1.0, 0.1), false, 0.0, 0.0);
        // Half a second of silence: the overlay has fallen 13 dB, the line has
        // not moved.
        let mut t = 0.0;
        for _ in 0..30 {
            t += 1.0 / 60.0;
            b.take(&stereo(0.0, 0.0), false, t, 1.0 / 60.0);
        }
        let c = b.columns[0];
        assert!((c.peak - -PEAK_FALL * 0.5).abs() < 0.5, "{}", c.peak);
        assert_eq!(c.hold, 0.0, "held");
        // Past the hold it falls too, and the meter comes to rest.
        for _ in 0..600 {
            t += 1.0 / 60.0;
            b.take(&stereo(0.0, 0.0), false, t, 1.0 / 60.0);
        }
        assert!(b.columns[0].hold < 0.0);
        assert!(!b.moving(), "at rest");
        // The maximum does not fall: it waits for a reset.
        assert!(b.clipped());
        assert_eq!(b.max_label(), "0.0");
        b.take(&stereo(1.2, 0.1), false, t, 0.0);
        assert_eq!(b.max_label(), "+1.6", "over full scale says so");
        b.reset();
        assert!(!b.clipped());
        assert_eq!(b.max_label(), "—");
    }

    #[test]
    fn a_mono_input_is_one_column_and_arming_starts_afresh() {
        let mut b = Ballistics::default();
        b.take(&stereo(0.5, 0.2), false, 0.0, 0.0);
        let mono = Level {
            peak: [0.25, 0.0],
            rms: [0.1, 0.0],
            channels: 1,
        };
        b.take(&mono, true, 0.1, 0.1);
        assert_eq!(b.channels, 1);
        assert!(b.input);
        assert!(
            (b.max - 0.25).abs() < 1e-6,
            "the playback's peak was dropped"
        );
        // Nothing captured is still one (empty) column.
        b.take(&Level::default(), true, 0.2, 0.1);
        assert_eq!(b.channels, 1);
    }

    #[test]
    fn meters_follow_the_tracks_there_are() {
        let mut m = Meters::default();
        let t = |id| TrackLevels {
            track: TrackId(id),
            out: stereo(0.5, 0.2),
            input: Level::default(),
        };
        m.update(&[t(1), t(2)], &[], Level::default(), 0.0);
        assert!(m.get(TrackId(2)).is_some());
        m.update(&[t(1)], &[], Level::default(), 0.1);
        assert!(m.get(TrackId(2)).is_none(), "a removed track's meter went");
        assert!(m.moving());
        m.reset_all();
        assert_eq!(m.get(TrackId(1)).unwrap().max, 0.0);
    }
}
