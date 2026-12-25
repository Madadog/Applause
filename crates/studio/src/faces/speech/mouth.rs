//! **A head from the side**, with the mouth it takes: how wide the throat is
//! from the lips to the folds, worked back from the resonances
//! ([`shape`]), the lips, the nose when it is open, and the folds when they
//! sound.

use applause_session::speech::formant::shape;
use applause_session::speech::glimpse::Moment;
use egui::{pos2, vec2, Color32, Pos2, Rect, Shape, Stroke, Ui, Vec2};

use super::accent;
use crate::faces::{plot, well};
use crate::theme;

/// Places from the lips to the folds.
const N: usize = 20;

/// The roof of the mouth and the back of the throat, which stay where they are,
/// and which way is into the room in front of them. In a square, 0 to 1.
fn roof(t: f32) -> (Pos2, Vec2) {
    // Along under the palate, round the corner, and down.
    const FRONT: f32 = 0.42;
    const ROUND: f32 = 0.66;
    if t < FRONT {
        let x = t / FRONT;
        let arch = 0.055 * (std::f32::consts::PI * x).sin();
        (pos2(0.235 + 0.275 * x, 0.475 - arch), vec2(0.0, 1.0))
    } else if t < ROUND {
        let a = (t - FRONT) / (ROUND - FRONT) * std::f32::consts::FRAC_PI_2;
        let (sin, cos) = a.sin_cos();
        (pos2(0.51 + 0.17 * sin, 0.645 - 0.17 * cos), vec2(-sin, cos))
    } else {
        let y = (t - ROUND) / (1.0 - ROUND);
        (pos2(0.68, 0.645 + 0.3 * y), vec2(-1.0, 0.0))
    }
}

pub fn show(ui: &Ui, rect: Rect, now: &Moment) {
    let p = ui.painter_at(rect);
    plot::sink(&p, rect);
    let side = rect.height().min(rect.width());
    let from = rect.center() - vec2(side, side) * 0.5;
    let at = |q: Pos2| from + q.to_vec2() * side;
    let open = now.lips.clamp(0.0, 1.0);
    let jaw = 0.075 * open;

    // --- the head ---------------------------------------------------------------
    let face = [
        (0.36, 0.02),
        (0.225, 0.12),
        (0.195, 0.23),
        (0.155, 0.33),
        (0.105, 0.385),
        (0.135, 0.415),
        (0.175, 0.425),
        (0.15, 0.45),
        (0.165, 0.475),
        (0.235, 0.475),
    ];
    let chin = [
        (0.235, 0.505),
        (0.17, 0.51),
        (0.16, 0.54),
        (0.185, 0.565),
        (0.17, 0.62),
        (0.205, 0.67),
        (0.31, 0.70),
        (0.42, 0.75),
        (0.45, 0.84),
        (0.45, 1.0),
    ];
    let line = Stroke::new(1.4, theme::text_dim().gamma_multiply(0.8));
    let face: Vec<Pos2> = face.iter().map(|(x, y)| at(pos2(*x, *y))).collect();
    let chin: Vec<Pos2> = (chin.iter().enumerate())
        // The jaw turns: the front of it goes furthest.
        .map(|(k, (x, y))| at(pos2(*x, *y + jaw * (1.0 - k as f32 / 9.0))))
        .collect();
    p.add(Shape::line(bent(&face), line));
    p.add(Shape::line(bent(&chin), line));

    // --- the room in it -----------------------------------------------------------
    let wide = shape(now.f);
    let mut above = Vec::with_capacity(N + 1);
    let mut below = Vec::with_capacity(N + 1);
    for k in 0..=N {
        let t = k as f32 / N as f32;
        let mut w = 0.052 * wide[k.min(N - 1)].clamp(0.15, 2.6);
        // The lips are known for themselves.
        let lips = (1.0 - t * 6.0).max(0.0);
        w = w * (1.0 - lips) + (0.004 + 0.10 * open) * lips;
        let (q, into) = roof(t);
        above.push(at(q));
        below.push(at(q + into * w));
    }
    let (above, below) = (bent(&above), bent(&below));
    let sound = (now.voice + now.breath).clamp(0.0, 1.0).sqrt();
    let air = mix(well(), accent(), 0.16 + 0.6 * sound);
    // Not a shape that bulges outwards everywhere: a strip of small ones.
    let mut mesh = egui::epaint::Mesh::default();
    for (a, b) in above.iter().zip(&below) {
        mesh.colored_vertex(*a, air);
        mesh.colored_vertex(*b, air);
    }
    for k in 0..above.len() as u32 - 1 {
        mesh.add_triangle(2 * k, 2 * k + 1, 2 * k + 2);
        mesh.add_triangle(2 * k + 1, 2 * k + 3, 2 * k + 2);
    }
    p.add(Shape::mesh(mesh));
    let wall = Stroke::new(1.4, theme::text());
    p.add(Shape::line(above, wall));
    p.add(Shape::line(below.clone(), wall));

    // --- the nose -------------------------------------------------------------------
    let nose = [
        (0.16, 0.40),
        (0.22, 0.345),
        (0.36, 0.325),
        (0.50, 0.36),
        (0.585, 0.455),
    ];
    let nose: Vec<Pos2> = nose.iter().map(|(x, y)| at(pos2(*x, *y))).collect();
    let through = now.nose.clamp(0.0, 1.0);
    let colour = mix(theme::grid_bar(), accent(), through * sound.max(0.3));
    let pen = Stroke::new(side * (0.012 + 0.035 * through), colour);
    p.add(Shape::line(bent(&nose), pen));

    // --- the folds, and what hisses at the front -------------------------------------
    let folds = at(pos2(0.645, 0.955));
    let lit = mix(theme::text_dim(), accent(), now.voice.clamp(0.0, 1.0));
    let apart = side * 0.014 * (1.0 - now.voice.clamp(0.0, 1.0));
    for way in [-1.0, 1.0] {
        let end = folds + vec2(way * side * 0.045, side * 0.02);
        let pen = Stroke::new(2.5, lit);
        p.line_segment([folds + vec2(way * apart, -side * 0.005), end], pen);
    }
    if now.hiss > 0.02 {
        let mouth = at(pos2(0.14, 0.49 + 0.5 * jaw));
        let pen = Stroke::new(1.2, theme::text().gamma_multiply(now.hiss.min(1.0)));
        for turn in [-0.5f32, 0.0, 0.5] {
            let way = vec2(-turn.cos(), turn.sin());
            let ends = [
                mouth + way * side * 0.03,
                mouth + way * side * (0.05 + 0.05 * now.hiss.min(1.0)),
            ];
            p.line_segment(ends, pen);
        }
    }
    plot::rim(&p, rect);
}

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    a.lerp_to_gamma(b, t.clamp(0.0, 1.0))
}

/// A line through `points` without corners (Catmull and Rom's).
fn bent(points: &[Pos2]) -> Vec<Pos2> {
    const EACH: usize = 5;
    let n = points.len();
    let p = |k: isize| points[k.clamp(0, n as isize - 1) as usize].to_vec2();
    let mut out = Vec::with_capacity(EACH * n);
    for k in 0..n as isize - 1 {
        let (a, b, c, d) = (p(k - 1), p(k), p(k + 1), p(k + 2));
        for i in 0..EACH {
            let t = i as f32 / EACH as f32;
            let (t2, t3) = (t * t, t * t * t);
            let q = (b * 2.0
                + (c - a) * t
                + (a * 2.0 - b * 5.0 + c * 4.0 - d) * t2
                + (b * 3.0 - a - c * 3.0 + d) * t3)
                * 0.5;
            out.push(q.to_pos2());
        }
    }
    out.extend(points.last());
    out
}
