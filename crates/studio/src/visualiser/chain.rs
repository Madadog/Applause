//! **One track's chain, left to right** — a card for every point of it, with
//! the sound there drawn small: which plugin does what, at a glance.

use applause_model::document::Document;
use applause_model::ids::TrackId;
use applause_model::routing::Route;
use applause_model::split::Within;
use applause_model::track::Track;
use applause_session::spectrum::db;
use applause_session::Point;
use egui::{pos2, vec2, Align2, FontId, Rect, Sense, Stroke, StrokeKind, Ui};

use super::analyst::Analyst;
use super::plot::Axes;
use crate::theme;

/// What a stage of the chain is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// What the track starts from: its instrument, its clips, or what is
    /// routed into it.
    Source,
    /// What a split takes out of the sound, before the effects on it.
    Part,
    Insert,
    Fader,
    Send,
}

/// One point along a chain.
#[derive(Clone, PartialEq, Debug)]
pub struct Stage {
    pub point: Point,
    pub name: String,
    pub kind: Kind,
    pub bypassed: bool,
    /// Where it takes its sound from.
    pub from: Option<Point>,
}

/// Every point of `of`'s chain, in the order the sound goes through them. A
/// split comes after its parts and what is on them, because that is where they
/// are together again.
pub fn stages(doc: &Document, of: Route) -> Vec<Stage> {
    let stage = |point, name: String, kind, from| Stage {
        point,
        name,
        kind,
        bypassed: false,
        from,
    };
    let Route::Track(id) = of else {
        let strip = &doc.master.strip;
        let sum = super::whole(!strip.fx.is_empty());
        let mut out = vec![stage(sum, "Sum".into(), Kind::Source, None)];
        let last = inserts(strip, TrackId::MASTER, None, Some(sum), &mut out);
        out.push(stage(Point::MasterOut, "Master fader".into(), Kind::Fader, last));
        return out;
    };
    let Some(t) = doc.track(id) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut last = None;
    // What goes into an instrument is nothing, unless something is routed
    // there for it to be added to.
    let fed = super::feeds(doc, of).next().is_some();
    match &t.instrument {
        Some(_) if !fed && t.audio_clips.is_empty() => {}
        _ => {
            last = Some(Point::Input(id));
            out.push(stage(Point::Input(id), "Input".into(), Kind::Source, None));
        }
    }
    if let Some(p) = &t.instrument {
        let point = Point::After(id, p.id);
        let bypassed = p.bypass;
        out.push(Stage { bypassed, ..stage(point, crate::rack::name(p), Kind::Source, last) });
        last = Some(point);
    }
    let last = inserts(t, id, None, last, &mut out);
    let fader = Point::Output(id);
    out.push(stage(fader, "Fader".into(), Kind::Fader, last));
    for s in &t.sends {
        let to = doc.track(s.dest).map_or("?", |d| d.name.as_str());
        let point = Point::Send {
            from: id,
            to: s.dest,
        };
        let pre = if s.pre { " (pre)" } else { "" };
        out.push(stage(point, format!("Send {to}{pre}"), Kind::Send, Some(fader)));
    }
    out
}

/// The effects right in `within`, where the sound comes from `from`, with those
/// in a split before it; and where the sound is then.
fn inserts(
    t: &Track,
    id: TrackId,
    within: Option<Within>,
    mut from: Option<Point>,
    out: &mut Vec<Stage>,
) -> Option<Point> {
    for p in t.row_of(within).map(|i| &t.fx[i]) {
        // The effects for notes have no sound to look at.
        if p.plugin.shapes_notes() {
            continue;
        }
        for part in 0..p.plugin.parts() as u8 {
            let w = Some(Within { split: p.id, part });
            // Nobody takes out what nothing works on.
            if p.bypass || t.row_of(w).next().is_none() {
                continue;
            }
            let point = Point::Part(id, p.id, part);
            let name = crate::faces::split::part_name(p, part).unwrap_or("Unused part");
            let (name, kind) = (name.to_string(), Kind::Part);
            out.push(Stage { point, name, kind, bypassed: false, from });
            inserts(t, id, w, Some(point), out);
        }
        let point = Point::After(id, p.id);
        let (name, kind, bypassed) = (crate::rack::name(p), Kind::Insert, p.bypass);
        out.push(Stage { point, name, kind, bypassed, from });
        from = Some(point);
    }
    from
}

/// The stage a stage takes its sound from. For a send that is where it is
/// taken off, not the send before it, and for a split where it was whole.
pub fn before(stages: &[Stage], point: Point) -> Option<Point> {
    stages.iter().find(|s| s.point == point)?.from
}

/// The stage to look at first: the last plugin, or whatever the track starts
/// from.
pub fn first_look(stages: &[Stage]) -> Option<Point> {
    let insert = stages.iter().rev().find(|s| s.kind == Kind::Insert);
    insert.or(stages.first()).map(|s| s.point)
}

pub const CARD_W: f32 = 104.0;
pub const CARD_H: f32 = 66.0;
const GAP: f32 = 14.0;

/// What was done to a card.
pub enum Did {
    /// Look at this one, against the one before it.
    Look(Point),
    /// Keep looking at the same one, against this.
    Against(Point),
}

/// The cards. `after` and `before` are the two being compared.
pub fn cards(
    ui: &mut Ui,
    stages: &[Stage],
    analyst: &Analyst,
    colour: egui::Color32,
    (after, before): (Option<Point>, Option<Point>),
    with_spectra: bool,
) -> Option<Did> {
    let mut did = None;
    egui::ScrollArea::horizontal()
        .id_salt("visualiser-chain")
        .max_height(CARD_H + 12.0)
        .show(ui, |ui| {
            let w = stages.len() as f32 * (CARD_W + GAP) - GAP;
            let (all, _) = ui.allocate_exact_size(vec2(w.max(1.0), CARD_H), Sense::hover());
            let level_at = |p: Point| analyst.get(p).map(|r| db(r.level.power));
            for (k, s) in stages.iter().enumerate() {
                let x = all.min.x + k as f32 * (CARD_W + GAP);
                let rect = Rect::from_min_size(pos2(x, all.min.y), vec2(CARD_W, CARD_H));
                let level = level_at(s.point);
                let last = s.from.and_then(level_at);
                if ui.is_rect_visible(rect) {
                    // The wire from the card before.
                    if k > 0 {
                        let y = rect.center().y;
                        let wire = Stroke::new(1.0, theme::grid_bar());
                        ui.painter().hline(x - GAP..=x, y, wire);
                    }
                    let resp = ui.interact(rect, ui.id().with(s.point), Sense::click());
                    crate::a11y::toggle(&resp, format!("Stage {}", s.name), after == Some(s.point));
                    let marks = Marks {
                        colour,
                        after: after == Some(s.point),
                        before: before == Some(s.point),
                        hovered: resp.hovered(),
                        with_spectra,
                        level,
                        last,
                    };
                    card(ui, rect, s, analyst, marks);
                    let shift = ui.input(|i| i.modifiers.shift);
                    if resp.secondary_clicked() || (resp.clicked() && shift) {
                        did = Some(Did::Against(s.point));
                    } else if resp.clicked() {
                        did = Some(Did::Look(s.point));
                    }
                    resp.on_hover_text(hint(s, level, last));
                }
            }
        });
    did
}

fn hint(s: &Stage, level: Option<f32>, last: Option<f32>) -> String {
    let what = match s.kind {
        Kind::Source => "What the chain starts from",
        Kind::Part => "What the split takes out of the sound, for the effects on it",
        Kind::Insert if s.bypassed => "Bypassed: what goes in comes out",
        Kind::Insert => "After this plugin",
        Kind::Fader => "After the fader and the pan, as it arrives where it is routed",
        Kind::Send => "What this send adds to its destination",
    };
    let change = match (level, last) {
        (Some(a), Some(b)) if a > -100.0 && b > -100.0 => {
            format!("\n{:+.1} dB on the one before", a - b)
        }
        _ => String::new(),
    };
    format!(
        "{}\n{what}{change}\nClick to see what it does. Shift-click or right-click another to compare from there.",
        s.name
    )
}

struct Marks {
    colour: egui::Color32,
    after: bool,
    before: bool,
    hovered: bool,
    with_spectra: bool,
    level: Option<f32>,
    last: Option<f32>,
}

fn card(ui: &Ui, rect: Rect, s: &Stage, analyst: &Analyst, m: Marks) {
    let p = ui.painter_at(rect.expand(2.0));
    let fill = match (s.kind, s.bypassed) {
        (_, true) => theme::slot_bypass(),
        (Kind::Source, _) => theme::slot_instrument(),
        (Kind::Insert, _) => theme::slot_fx(),
        _ => theme::slot(),
    };
    p.rect_filled(rect, 4.0, fill);
    let text = match s.bypassed {
        true => theme::text_dim(),
        false => theme::text(),
    };
    let small = FontId::proportional(10.0);
    p.text(
        rect.min + vec2(6.0, 4.0),
        Align2::LEFT_TOP,
        theme::elide(&s.name, if m.after || m.before { 13 } else { 16 }),
        small.clone(),
        text,
    );

    let picture = Rect::from_min_max(rect.min + vec2(5.0, 19.0), rect.max - vec2(5.0, 18.0));
    let mean = analyst.spectrum(s.point).filter(|_| m.with_spectra);
    if let Some(mean) = mean {
        let axes = Axes {
            rect: picture,
            scale: analyst.scale(),
            top: -6.0,
            range: 78.0,
            tilt: 4.5,
        };
        // A column a point is all a card has room for.
        let rough: Vec<f32> = mean
            .chunks(4)
            .flat_map(|c| [c.iter().copied().fold(0.0, f32::max); 4])
            .collect();
        axes.fill(&p, &rough, m.colour.gamma_multiply(0.75));
    }

    let y = rect.max.y - 4.0;
    let level = m.level.filter(|l| *l > -100.0);
    let said = match (m.level, level) {
        (_, Some(l)) => format!("{l:.1} dB"),
        (Some(_), None) => "silent".into(),
        (None, _) => String::new(),
    };
    p.text(
        pos2(rect.min.x + 6.0, y),
        Align2::LEFT_BOTTOM,
        said,
        FontId::proportional(9.5),
        theme::text_dim(),
    );
    if let (Some(a), Some(b)) = (level, m.last.filter(|l| *l > -100.0)) {
        if (a - b).abs() >= 0.05 {
            p.text(
                pos2(rect.max.x - 6.0, y),
                Align2::RIGHT_BOTTOM,
                format!("{:+.1}", a - b),
                FontId::proportional(9.5),
                text,
            );
        }
    }

    for (on, name) in [(m.after, "B"), (m.before, "A")] {
        if on {
            let at = Rect::from_min_size(rect.right_top() + vec2(-17.0, 3.0), vec2(14.0, 13.0));
            p.rect_filled(at, 3.0, theme::selected());
            let ink = theme::note_ink();
            p.text(at.center(), Align2::CENTER_CENTER, name, small.clone(), ink);
        }
    }
    let edge = match (m.after, m.hovered) {
        (true, _) => Stroke::new(1.5, theme::selected()),
        (_, true) => Stroke::new(1.0, theme::text_dim()),
        _ => Stroke::new(1.0, theme::grid_bar()),
    };
    p.rect_stroke(rect, 4.0, edge, StrokeKind::Inside);
}

/// The track a point's sound starts on, for its colour and its name.
pub fn track_of(of: Route) -> Option<TrackId> {
    match of {
        Route::Master => None,
        Route::Track(t) => Some(t),
    }
}
