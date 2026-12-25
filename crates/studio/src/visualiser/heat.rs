//! **The spectrogram**: the spectrum of one point as it goes by, newest at the
//! right.
//!
//! One texture, written a column at a time round and round, and drawn as the
//! two halves either side of where the writing has got to — so a frame uploads
//! a column or two and draws two rectangles, however much is on screen.

use applause_session::spectrum::db;
use applause_session::Point;
use egui::{pos2, vec2, Color32, ColorImage, Rect, TextureHandle, TextureOptions, Ui};

use super::analyst::{Analyst, COLUMNS};
use super::plot::Axes;
use super::trail::Trails;
use crate::theme;

/// Columns of time.
const WIDE: usize = 512;

/// Samples from one column to the next: some 12 seconds across the picture.
const HOP: u64 = 1 << 10;

/// No more columns than this in a frame. Pointed at somewhere new, the past it
/// has there is caught up on over a second or two instead of in one long stall.
const AT_ONCE: usize = 8;

/// The range of levels drawn, in dB.
const LOW: f32 = -84.0;
const HIGH: f32 = -12.0;

#[derive(Default)]
pub struct Heat {
    of: Option<Point>,
    /// When the last column written was, in time kept.
    at: u64,
    /// Columns written, ever.
    written: usize,
    /// Levels not yet in the texture, oldest first: where, and a column of
    /// them, each from nothing to full.
    waiting: Vec<(usize, Vec<u8>)>,
    /// Everything on screen, by column of the texture, for a new texture and
    /// for reading a level back.
    kept: Vec<Vec<u8>>,
    texture: Option<(TextureHandle, theme::Theme)>,
}

impl Heat {
    pub fn clear(&mut self) {
        *self = Self {
            texture: self.texture.take(),
            ..Self::default()
        };
    }

    /// Read what there is at `p` that is not in the picture yet. Returns
    /// whether that is all of it.
    pub fn follow(&mut self, analyst: &mut Analyst, trails: &Trails, p: Point) -> bool {
        if self.of != Some(p) {
            self.clear();
            self.of = Some(p);
            self.kept = vec![Vec::new(); WIDE];
        }
        let now = trails.now(&[p]);
        let oldest = trails.get(p).map_or(now, |t| t.oldest());
        self.at = self
            .at
            .min(now)
            .max(oldest)
            .max(now.saturating_sub(HOP * WIDE as u64));
        for _ in 0..AT_ONCE {
            if self.at + HOP > now {
                return true;
            }
            self.at += HOP;
            let column: Vec<u8> = analyst
                .instant(trails, p, self.at)
                .iter()
                .enumerate()
                .map(|(c, x)| {
                    // Music falls away with pitch, and a picture of it that is
                    // black in the top half says nothing.
                    let lean = 4.5 * (c as f32 / COLUMNS as f32 - 0.5) * 10.0;
                    ((db(*x) + lean - LOW) / (HIGH - LOW) * 255.0).clamp(0.0, 255.0) as u8
                })
                .collect();
            if column.len() != COLUMNS {
                return true;
            }
            let at = self.written % WIDE;
            self.kept[at].clone_from(&column);
            self.waiting.push((at, column));
            self.written += 1;
        }
        self.at + HOP > now
    }

    /// Put what is waiting into the texture.
    fn upload(&mut self, ui: &Ui) {
        let shades = shades();
        let stale = self
            .texture
            .as_ref()
            .is_none_or(|(_, theme)| *theme != theme::current());
        if stale || self.written == 0 {
            let mut image = ColorImage::filled([WIDE, COLUMNS], shades[0]);
            for (x, column) in self.kept.iter().enumerate() {
                for (c, v) in column.iter().enumerate() {
                    image.pixels[(COLUMNS - 1 - c) * WIDE + x] = shades[*v as usize];
                }
            }
            let ctx = ui.ctx();
            let texture = ctx.load_texture("visualiser-heat", image, TextureOptions::LINEAR);
            self.texture = Some((texture, theme::current()));
            self.waiting.clear();
            return;
        }
        let Some((texture, _)) = &mut self.texture else {
            return;
        };
        for (x, column) in self.waiting.drain(..) {
            let pixels = column.iter().rev().map(|v| shades[*v as usize]).collect();
            let image = ColorImage::new([1, COLUMNS], pixels);
            texture.set_partial([x, 0], image, TextureOptions::LINEAR);
        }
    }

    /// Draw it, and say what is under the pointer.
    pub fn paint(
        &mut self,
        ui: &Ui,
        rect: Rect,
        analyst: &Analyst,
        resp: &egui::Response,
    ) -> Option<String> {
        self.upload(ui);
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, shades()[0]);
        let (texture, _) = self.texture.as_ref()?;
        let head = self.written % WIDE;
        // Oldest first: from the writing place to the end, then from the start.
        let px = rect.width() / WIDE as f32;
        let mut x = rect.min.x;
        for (from, to) in [(head, WIDE), (0, head)] {
            let n = to - from;
            if n == 0 {
                continue;
            }
            let part = Rect::from_min_size(pos2(x, rect.min.y), vec2(n as f32 * px, rect.height()));
            let u = |k: usize| k as f32 / WIDE as f32;
            let uv = Rect::from_min_max(pos2(u(from), 0.0), pos2(u(to), 1.0));
            p.image(texture.id(), part, uv, Color32::WHITE);
            x = part.max.x;
        }
        let axes = Axes {
            rect,
            scale: analyst.scale(),
            top: 0.0,
            range: 84.0,
            tilt: 0.0,
        };
        axes.paint_pitch_names(&p);

        let at = resp.hover_pos()?;
        super::pictures::crosshair(&p, rect, at);
        let c = axes.row(at.y);
        let k = (((at.x - rect.min.x) / px) as usize).min(WIDE - 1);
        let back = (WIDE - 1 - k) as f32 * HOP as f32 / analyst.rate();
        let column = &self.kept.get((head + k) % WIDE)?;
        let lean = 4.5 * (c as f32 / COLUMNS as f32 - 0.5) * 10.0;
        let mut said = super::pictures::pitch(axes.scale.hz(c as f32));
        if let Some(v) = column.get(c).filter(|v| **v > 0) {
            let db = f32::from(*v) / 255.0 * (HIGH - LOW) + LOW - lean;
            said += &format!("   {db:.0} dB");
        }
        said += &format!("   {back:.1} s ago");
        Some(said)
    }
}

/// The colours from nothing to full, in the theme in force: from the
/// background, through the theme's own blue, to its text.
fn shades() -> [Color32; 256] {
    let (low, mid, high) = (theme::row(), theme::lane_curve(), theme::text());
    let warm = theme::selected();
    let mut out = [low; 256];
    for (k, c) in out.iter_mut().enumerate() {
        let t = k as f32 / 255.0;
        *c = match t {
            t if t < 0.55 => low.lerp_to_gamma(mid, t / 0.55),
            t if t < 0.85 => mid.lerp_to_gamma(warm, (t - 0.55) / 0.3),
            t => warm.lerp_to_gamma(high, (t - 0.85) / 0.15),
        };
    }
    out
}
