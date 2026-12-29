//! **Drawing a small picture of a file** — or of a loop that is not one.
//!
//! What to draw is an [`applause_session::thumbs::Picture`], which is plain
//! numbers; this is the one place that turns one into colours. It fills
//! whatever rectangle it is given, so the same call draws a thumbnail in a
//! tile, the larger one that pops up beside a row, and anything else that
//! wants to show what a thing sounds like.
//!
//! Everything in a picture is one mesh, however many notes or columns it has:
//! a screenful of tiles is thousands of little rectangles, and egui would
//! otherwise round and feather every one.

use applause_model::track::TrackKind;
use applause_session::thumbs::{Keys, Picture, Roll, Song, Wave};
use egui::{pos2, Color32, Mesh, Painter, Rect, Shape, Stroke};

use crate::theme;

/// Draw `picture` in `rect`. `at` is how far through it something has played,
/// from 0 to 1, when it is being heard.
pub fn paint(p: &Painter, rect: Rect, picture: &Picture, at: Option<f32>) {
    p.rect_filled(rect, 3.0, theme::void());
    let inner = rect.shrink2(egui::vec2(2.0, 3.0));
    if inner.width() < 2.0 || inner.height() < 2.0 {
        return;
    }
    match picture {
        Picture::Wave(w) => wave(p, inner, w, at),
        Picture::Roll(r) => roll(p, inner, r, at),
        Picture::Song(s) => song(p, inner, s),
        Picture::Keys(k) => keys(p, inner, k),
        Picture::Broken(_) => {
            let dim = Stroke::new(1.0, theme::text_dim().gamma_multiply(0.5));
            p.line_segment([inner.left_bottom(), inner.right_top()], dim);
        }
    }
    let Some(at) = at else { return };
    let x = inner.left() + inner.width() * at.clamp(0.0, 1.0);
    let line = Stroke::new(1.5, theme::playhead());
    // A project's preview is a few seconds from somewhere in it, so a line
    // across the arrangement would point at the wrong bar. It gets a bar of
    // its own along the bottom, as do notes across a picture of all the keys.
    match picture {
        Picture::Song(_) | Picture::Keys(_) | Picture::Broken(_) => {
            let y = rect.bottom() - 1.0;
            p.line_segment([pos2(inner.left(), y), pos2(x, y)], line);
        }
        _ => {
            p.line_segment([pos2(x, rect.top()), pos2(x, rect.bottom())], line);
        }
    }
}

/// What has been heard is drawn in full, and what is to come a little back —
/// or everything in full when nothing is playing.
fn shade(colour: Color32, x: f32, at: Option<f32>) -> Color32 {
    match at {
        Some(at) if x > at => colour.gamma_multiply(0.55),
        _ => colour,
    }
}

fn wave(p: &Painter, r: Rect, w: &Wave, at: Option<f32>) {
    let mut mesh = Mesh::default();
    let n = w.columns.len().max(1);
    // No finer than the screen: a narrow tile folds columns together.
    let shown = n.min((r.width().ceil() as usize).max(1));
    let step = r.width() / shown as f32;
    for i in 0..shown {
        let from = i * n / shown;
        let to = ((i + 1) * n / shown).max(from + 1).min(n);
        let (lo, hi) = w.columns[from..to]
            .iter()
            .fold((0.0f32, 0.0f32), |(l, h), c| (l.min(c.0), h.max(c.1)));
        let y = |v: f32| r.center().y - v.clamp(-1.0, 1.0) * r.height() * 0.5;
        let x = r.left() + i as f32 * step;
        // Silence is a line, not a gap.
        let half = 0.5;
        mesh.add_colored_rect(
            Rect::from_min_max(
                pos2(x, y(hi) - half),
                pos2(x + (step * 0.8).max(1.0), y(lo) + half),
            ),
            shade(theme::wave(), i as f32 / shown as f32, at),
        );
    }
    p.add(Shape::mesh(mesh));
}

fn roll(p: &Painter, r: Rect, roll: &Roll, at: Option<f32>) {
    // Bar lines behind, while there are few enough to mean anything.
    let bars = roll.beats / 4.0;
    if (1.0..=16.0).contains(&bars) {
        for bar in 1..bars.ceil() as usize {
            let x = r.left() + r.width() * (bar as f64 / bars) as f32;
            p.line_segment(
                [pos2(x, r.top()), pos2(x, r.bottom())],
                Stroke::new(1.0, theme::grid()),
            );
        }
    }
    let mut mesh = Mesh::default();
    let row = r.height() / roll.rows.max(1) as f32;
    // A row of a big roll is thinner than a point, and a note has to be seen.
    let thick = (row * 0.85).clamp(1.5, 8.0);
    for m in &roll.marks {
        let y = r.bottom() - (m.row as f32 + 0.5) * row;
        let x = r.left() + r.width() * m.at;
        // A hit is as long as a hit is drawn; how long the key was down says
        // nothing about a drum.
        let w = match roll.drums {
            true => (r.width() / (roll.beats as f32 * 4.0).max(1.0) * 0.7).clamp(1.5, thick),
            false => (r.width() * m.len - 0.5).max(1.5),
        };
        let x2 = (x + w).min(r.right());
        let loud = 0.45 + 0.55 * m.velocity.clamp(0.0, 1.0);
        let colour = theme::note().gamma_multiply(loud);
        mesh.add_colored_rect(
            Rect::from_min_max(pos2(x, y - thick * 0.5), pos2(x2, y + thick * 0.5)),
            shade(colour, m.at, at),
        );
    }
    p.add(Shape::mesh(mesh));
}

/// The keys along the bottom, and over them which are played by the same
/// recording: a block each, as high as how hard they are played.
fn keys(p: &Painter, r: Rect, keys: &Keys) {
    let mut mesh = Mesh::default();
    let board = (r.height() * 0.2).clamp(3.0, 14.0);
    let (above, below) = r.split_top_bottom_at_y(r.bottom() - board);
    let wide = r.width() / 128.0;
    let x = |key: u8| r.left() + f32::from(key) * wide;
    for key in 0..128u8 {
        let is_black = matches!(key % 12, 1 | 3 | 6 | 8 | 10);
        let colour = match is_black {
            true => theme::void(),
            false => theme::text_dim().gamma_multiply(0.6),
        };
        let one = Rect::from_x_y_ranges(x(key)..=x(key) + wide, below.y_range());
        mesh.add_colored_rect(one, colour);
    }
    let y = |velocity: u8| above.bottom() - above.height() * f32::from(velocity) / 128.0;
    for (n, (on, how_hard)) in keys.zones.iter().enumerate() {
        let across = x(on[0])..=x(on[1]) + wide;
        let up = y(how_hard[1].saturating_add(1))..=y(how_hard[0]);
        let one = Rect::from_x_y_ranges(across, up);
        // Apart where there is room for it, and told apart where there is not.
        let gap = (one.size().min_elem() * 0.25).min(0.5);
        let colour = theme::clip_midi().gamma_multiply(if n % 2 == 0 { 0.95 } else { 0.65 });
        mesh.add_colored_rect(one.shrink(gap), colour);
    }
    p.add(Shape::mesh(mesh));
}

fn song(p: &Painter, r: Rect, song: &Song) {
    let mut mesh = Mesh::default();
    let h = r.height() / song.rows.len().max(1) as f32;
    let gap = if h > 4.0 { 1.0 } else { 0.0 };
    for (i, row) in song.rows.iter().enumerate() {
        let top = r.top() + i as f32 * h;
        let colour = theme::clip_body(row.colour, row.kind == TrackKind::Audio, false);
        for &(at, len) in &row.blocks {
            let x = r.left() + r.width() * at;
            let x2 = (x + (r.width() * len - gap).max(1.0)).min(r.right());
            mesh.add_colored_rect(
                Rect::from_min_max(pos2(x, top), pos2(x2, top + (h - gap).max(1.0))),
                colour,
            );
        }
    }
    p.add(Shape::mesh(mesh));
}
