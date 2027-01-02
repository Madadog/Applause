//! **What a track's header has room for**: what plays it, a meter, a fader and
//! a pan, beside the name and the switches every header has.
//!
//! A short row is a name and four switches. At the height a session opens at
//! there is a line between them for the instrument, or for the input of an
//! audio track, and the level down the right-hand edge. Zoom the rows taller
//! for the gain and the pan over the switches. Or drag the column's edge wider, and every row that has switches
//! has all three at any height, in a column of their own. One is for looking at
//! a few tracks closely, the other for mixing from the timeline.
//!
//! Where things go is worked out by [`Plan::of`] from nothing but the header's
//! rectangle, so it can be checked at every size there is: nothing may lie over
//! anything else at any of them.
//!
//! The fader and the pan are the mixer's own ([`crate::strip`]), and so is the
//! meter ([`crate::meter`]): one reading of each track a frame, drawn in both.

use egui::{pos2, vec2, Align2, CursorIcon, FontId, Rect, Sense, Ui};

use applause_model::track::Track;

use crate::clicks::Twice as _;
use crate::intent::Intent;
use crate::meter::Meters;
use crate::mixer::db_to_travel;
use crate::strip::{pan_text, Along, Controls};
use crate::theme;

/// The narrowest the header column is, and what it is until its edge is
/// dragged.
pub const NARROW: f32 = 168.0;
/// What a double click on the edge opens it to, and the widest it goes.
pub const WIDE: f32 = 304.0;
pub const WIDEST: f32 = 420.0;

/// How much of the canvas a wide header may take from a small window.
const MOST: f32 = 0.5;

/// The header height the line for what plays the track appears at, and the
/// meter: under the height a session opens at. The gain and the pan are two
/// steps of the row zoom above it.
const SOURCE_AT: f32 = 50.0;
const METER_AT: f32 = 60.0;
const KNOBS_AT: f32 = 85.0;
/// Below this a header has no switches, and nothing of this either.
const SWITCHES_AT: f32 = 34.0;
/// How wide a header has to be for a column of its own beside the switches.
const COLUMN_AT: f32 = 272.0;

/// What the gain and the pan need under the switches.
const UNDER_H: f32 = 42.0;

/// Both channels of a meter and the gap between them.
const METER_W: f32 = 8.0;
/// The numbers after the fader and the pan.
const NUMBER_W: f32 = 33.0;
/// The switches' row, from the bottom of the header up.
const SWITCHES_H: f32 = 19.0;
/// Where the name ends, from the top of the header down.
const NAME_H: f32 = 17.0;
/// The line for what plays the track: the least it is, and the most.
const SOURCE_H: (f32, f32) = (13.0, 16.0);

/// How wide the column is in a window `room` points wide, if it is asked to be
/// `want`. Everything that lines up with the arrangement asks this.
pub fn width(want: f32, room: f32) -> f32 {
    want.min(room * MOST).clamp(NARROW, WIDEST)
}

/// Whether headers this tall and this wide have a meter on them, and so
/// whether the levels have to be read.
pub fn metered(row_h: f32, width: f32) -> bool {
    let r = Rect::from_min_size(pos2(0.0, 0.0), vec2(width, row_h)).shrink(1.0);
    Plan::of(r).meter.is_some()
}

/// What the headers need besides the document.
pub struct Headers<'a> {
    /// Mutable for one thing, as in the mixer: a click resets a meter.
    pub meters: &'a mut Meters,
    /// How wide the column has been dragged. The view's own business.
    pub width: &'a mut f32,
}

/// A bar, and where its number goes.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Knob {
    pub bar: Rect,
    pub number: Rect,
}

/// Where everything on one header goes.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Plan {
    /// What the name, the kind and the switches have: all of it, or what the
    /// rest leaves.
    pub text: Rect,
    /// What plays the track: its instrument, or its input.
    pub source: Option<Rect>,
    pub meter: Option<Rect>,
    pub gain: Option<Knob>,
    pub pan: Option<Knob>,
    /// How far down what is beside the name goes: the switches are at the foot of it.
    pub foot: f32,
}

impl Plan {
    /// Of a track whose notes are open under it, with `r` for all of that and `row_h` for
    /// the row without them. The switches stay where they were, so that the one that opened
    /// the notes is under the pointer to close them, and what there is room for now goes
    /// under them.
    pub fn open(r: Rect, row_h: f32) -> Self {
        let foot = (r.min.y + (row_h - 2.0).max(SOURCE_AT)).min(r.max.y);
        let head = Self::of(r.with_max_y(foot));
        if head.gain.is_some() || r.max.y - foot < UNDER_H {
            return head;
        }
        let mut plan = head;
        plan.text.max.x = r.max.x;
        plan.source = head.source.map(|s| s.with_max_x(r.max.x - 5.0));
        let meter = Rect::from_min_max(
            pos2(r.max.x - 4.0 - METER_W, foot + 3.0),
            pos2(r.max.x - 4.0, r.max.y - 3.0),
        );
        plan.meter = Some(meter);
        let (left, right) = (r.min.x + 7.0, meter.min.x - 5.0);
        plan.gain = Some(knob(left, right, foot + 7.0, 13.0));
        plan.pan = Some(knob(left, right, foot + 27.0, 10.0));
        plan
    }

    pub fn of(r: Rect) -> Self {
        let mut plan = Self::without_source(r);
        if r.height() >= SOURCE_AT {
            // In the middle of what is between the name and whatever is under it.
            let top = r.min.y + NAME_H;
            let stacked = plan.gain.map(|k| k.bar.min.y).filter(|_| !column(r));
            let room = stacked.unwrap_or(r.max.y - SWITCHES_H) - top;
            let h = (room - 2.0).clamp(SOURCE_H.0, SOURCE_H.1);
            let y = top + (room - h) * 0.5;
            plan.source = Some(Rect::from_min_max(
                pos2(r.min.x + 6.0, y),
                pos2(plan.text.max.x - 5.0, y + h),
            ));
        }
        plan
    }

    fn without_source(r: Rect) -> Self {
        let mut plan = Plan {
            text: r,
            source: None,
            meter: None,
            gain: None,
            pan: None,
            foot: r.max.y,
        };
        let column = column(r);
        if r.height() < METER_AT && !column {
            return plan;
        }
        // Short of the edge, which is what the column is dragged by.
        let meter = Rect::from_min_max(
            pos2(r.max.x - 4.0 - METER_W, r.min.y + 3.0),
            pos2(r.max.x - 4.0, r.max.y - 3.0),
        );
        plan.meter = Some(meter);
        plan.text.max.x = meter.min.x - 1.0;
        // Thicker as there is more room, up to what a hand wants.
        let spare = ((r.height() - KNOBS_AT) / 60.0).clamp(0.0, 1.0);
        let (gain_h, pan_h, gap) = (10.0 + 4.0 * spare, 8.0 + 3.0 * spare, 5.0 + 3.0 * spare);
        if column {
            // The pair of them in the middle of the height, beside the
            // switches.
            let left = r.min.x + NARROW - 8.0;
            plan.text.max.x = left - 6.0;
            let right = meter.min.x - 5.0;
            let top = r.center().y - (gain_h + gap + pan_h) * 0.5;
            plan.gain = Some(knob(left, right, top, gain_h));
            plan.pan = Some(knob(left, right, top + gain_h + gap, pan_h));
        } else if r.height() >= KNOBS_AT {
            // Stacked on the switches.
            let (left, right) = (r.min.x + 7.0, meter.min.x - 5.0);
            let pan_y = r.max.y - SWITCHES_H - gap - pan_h;
            plan.pan = Some(knob(left, right, pan_y, pan_h));
            plan.gain = Some(knob(left, right, pan_y - gap - gain_h, gain_h));
        }
        plan
    }
}

/// A bar from `left`, and its number up to `right`.
fn knob(left: f32, right: f32, y: f32, h: f32) -> Knob {
    let split = right - NUMBER_W;
    Knob {
        bar: Rect::from_min_max(pos2(left, y), pos2(split - 3.0, y + h)),
        number: Rect::from_min_max(pos2(split, y), pos2(right, y + h)),
    }
}

/// Whether a header is wide enough for the gain and the pan to have a column of
/// their own beside the switches.
fn column(r: Rect) -> bool {
    r.width() >= COLUMN_AT && r.height() >= SWITCHES_AT
}

/// Draw a track's meter, gain and pan where `plan` put them.
pub fn show(
    ui: &Ui,
    plan: &Plan,
    t: &Track,
    controls: Controls<'_>,
    meters: &mut Meters,
) -> Vec<Intent> {
    let mut out = Vec::new();
    if let Some(rect) = plan.meter {
        let shown = meters.get(t.id).copied().unwrap_or_default();
        crate::meter::draw_slim(ui.painter(), rect, &shown, Along::Up, db_to_travel);
        let id = crate::pane::id(("hdr-meter", t.id.get()));
        let resp = ui.interact(rect, id, Sense::click());
        crate::a11y::button(&resp, format!("Level {}", t.name));
        if resp.hovered() {
            let tip = format!(
                "Highest peak since reset: {} dBFS\nClick to reset; Ctrl+click resets every meter",
                shown.max_label()
            );
            resp.clone().on_hover_text(tip);
        }
        if resp.clicked() {
            match ui.input(|i| i.modifiers.command) {
                true => meters.reset_all(),
                false => meters.reset(Some(t.id)),
            }
        }
    }
    let number = |k: &Knob, text: String| {
        ui.painter().text(
            k.number.right_center(),
            Align2::RIGHT_CENTER,
            text,
            FontId::monospace(10.0),
            theme::text_dim(),
        );
    };
    if let Some(k) = &plan.gain {
        let id = crate::pane::id(("hdr-gain", t.id.get()));
        out.extend(controls.gain(ui, t, k.bar, id, Along::Right, "Gain", None));
        let gain = applause_model::automation::AutomationTarget::TrackGain;
        number(k, gain_text(crate::strip::reads(t, gain, controls.playhead).0));
    }
    if let Some(k) = &plan.pan {
        let id = crate::pane::id(("hdr-pan", t.id.get()));
        out.extend(controls.pan(ui, t, k.bar, id, "Track pan"));
        let pan = applause_model::automation::AutomationTarget::TrackPan;
        number(k, pan_text(crate::strip::reads(t, pan, controls.playhead).0));
    }
    out
}

/// A gain in the five characters there are: no tenths of a decibel at the end
/// of the scale where nothing is heard.
fn gain_text(db: f32) -> String {
    applause_model::automation::db_text(f64::from(db))
}

/// The column's edge: drag it, or double-click it for a width with everything
/// on it and back again. `headers` is the column, in a window `room` wide.
pub fn edge(ui: &Ui, headers: Rect, room: f32, want: &mut f32) {
    // On the headers' side of the line, because on the other is bar 1.
    let grip = Rect::from_min_max(pos2(headers.max.x - 4.0, headers.min.y), headers.max);
    let resp = ui
        .interact(
            grip,
            crate::pane::id("header-edge"),
            Sense::click_and_drag(),
        )
        .on_hover_and_drag_cursor(CursorIcon::ResizeHorizontal)
        .on_hover_text("Drag for wider headers; double-click for gain and pan on every track");
    crate::a11y::button(&resp, "Header width");
    if resp.twice() {
        *want = match headers.width() >= COLUMN_AT {
            true => NARROW,
            false => WIDE,
        };
    } else if let (true, Some(at)) = (resp.dragged(), resp.interact_pointer_pos()) {
        *want = width(at.x - headers.min.x + 2.0, room);
    }
    if resp.hovered() || resp.dragged() {
        ui.painter().vline(
            headers.max.x - 1.0,
            headers.y_range(),
            egui::Stroke::new(2.0, theme::selected()),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(w: f32, row_h: f32) -> Rect {
        Rect::from_min_size(pos2(0.0, 100.0), vec2(w, row_h)).shrink(1.0)
    }

    /// Everything a header draws, in the places the arrangement puts it: the
    /// name and the switches are its own.
    fn boxes(r: Rect) -> Vec<(&'static str, Rect)> {
        let plan = Plan::of(r);
        let text = plan.text;
        let mut out = vec![(
            "name",
            Rect::from_min_max(r.min, pos2(text.max.x, r.min.y + 16.0)),
        )];
        if let Some(source) = plan.source {
            assert!(source.width() > 80.0, "what plays it is {} wide", source.width());
            out.push(("what plays it", source));
        }
        if r.height() >= SWITCHES_AT {
            // Five of them, with the takes.
            let y = r.max.y - 18.0;
            out.push((
                "switches",
                Rect::from_min_size(pos2(r.min.x + 6.0, y), vec2(122.0, 15.0)),
            ));
        }
        out.extend(plan.meter.map(|m| ("meter", m)));
        for (what, knob) in [("gain", plan.gain), ("pan", plan.pan)] {
            let Some(k) = knob else { continue };
            assert!(k.bar.width() > 60.0, "{what} is {} wide", k.bar.width());
            out.push((what, k.bar));
            out.push(("a number", k.number));
        }
        out
    }

    #[test]
    fn nothing_on_a_header_lies_over_anything_else_at_any_size() {
        for w in (NARROW as u32..=WIDEST as u32).step_by(4) {
            for h in *crate::app::ROW_RANGE.start() as u32..=*crate::app::ROW_RANGE.end() as u32 {
                let r = header(w as f32, h as f32);
                let all = boxes(r);
                for (i, (a, one)) in all.iter().enumerate() {
                    assert!(r.contains_rect(*one), "{a} is off a {w} by {h} header");
                    for (b, two) in &all[i + 1..] {
                        let lap = one.intersect(*two);
                        let over = lap.width() > 0.0 && lap.height() > 0.0;
                        assert!(!over, "{a} and {b}, {w} by {h}: {one:?} {two:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_header_says_what_plays_it_and_how_loud_and_a_taller_one_has_the_gain_and_the_pan() {
        let at = |row_h| {
            let plan = Plan::of(header(NARROW, row_h));
            (
                plan.source.is_some(),
                plan.meter.is_some(),
                plan.gain.is_some() && plan.pan.is_some(),
            )
        };
        assert_eq!(at(40.0), (false, false, false), "a name and the switches");
        assert_eq!(at(crate::view::DEFAULT_ROW_H), (true, true, false));
        assert_eq!(at(88.0), (true, true, true), "two steps of the zoom");
        assert!(metered(64.0, NARROW) && !metered(50.0, NARROW));
    }

    #[test]
    fn opening_the_notes_leaves_the_switches_where_they_were() {
        for row_h in [24.0, 48.0, crate::view::DEFAULT_ROW_H, 90.0] {
            let whole = header(NARROW - 46.0, 132.0);
            let plan = Plan::open(whole, row_h);
            let shut = header(NARROW, row_h);
            if row_h > 50.0 {
                assert_eq!(plan.foot, shut.max.y, "{row_h}");
            }
            let (gain, pan, meter) = (plan.gain.unwrap(), plan.pan.unwrap(), plan.meter.unwrap());
            assert!(whole.contains_rect(pan.bar) && whole.contains_rect(meter));
            assert!(gain.bar.max.y < pan.bar.min.y && gain.number.max.x < meter.min.x);
            assert!(gain.bar.min.y >= plan.foot || row_h > 80.0, "{row_h}");
        }
    }

    #[test]
    fn a_wide_header_has_all_three_at_the_height_a_session_opens_at() {
        let plan = Plan::of(header(WIDE, crate::view::DEFAULT_ROW_H));
        assert!(plan.meter.is_some() && plan.gain.is_some() && plan.pan.is_some());
        // And none of it on a row too short for switches.
        assert!(Plan::of(header(WIDE, 24.0)).meter.is_none());
    }

    #[test]
    fn a_wide_header_gives_way_to_a_narrow_window() {
        assert_eq!(width(WIDE, 1200.0), WIDE);
        assert_eq!(width(WIDE, 400.0), 200.0);
        assert_eq!(width(WIDE, 100.0), NARROW);
    }
}
