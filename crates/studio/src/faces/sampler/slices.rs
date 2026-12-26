//! **One recording cut up**, and where: at its hits, evenly, or by hand. Each
//! piece is on a key of its own from the first pad up.
//!
//! A cut that is moved takes the end of the piece before it along, and one that
//! is put in or taken out moves the keys of those after it, so that the keys
//! always play the recording in order. What was done to a piece (its level, its
//! turning round) stays with the sound that was in it.

use std::sync::Arc;

use applause_session::sampler::map::{Map, Shown, Zone};
use applause_session::sampler::names::FIRST_PAD;
use applause_session::sampler::onsets::{self, Onset};
use applause_session::Recording;
use applause_session::{Audition, ParamInfo};
use egui::{pos2, vec2, Align2, CursorIcon, Rect, Sense, Stroke, Ui};

use super::{book, dial, wave, State, GAP, INNER};
use crate::clicks::Twice as _;
use crate::faces::desk::{Desk, Unit};
use crate::faces::plot;
use crate::intent::{self, Intent};
use crate::{a11y, theme};

pub const HIGH: f32 = 186.0;

/// The hits in a recording, once they have been looked for.
pub struct Hits {
    of: usize,
    all: Vec<Onset>,
}

/// The pieces of the recording that is cut up, in order.
pub fn pieces(map: &Map) -> Vec<Zone> {
    let Some(first) = map.zones.first() else {
        return Vec::new();
    };
    let one = |z: &&Zone| z.sound == first.sound && !z.on_release;
    let mut all: Vec<Zone> = map.zones.iter().filter(one).cloned().collect();
    all.sort_by_key(|z| z.start);
    all.dedup_by_key(|z| z.start);
    all
}

/// The map with its recording cut at `cuts` and nowhere else.
pub fn cut(map: &Map, frames: u64, cuts: &[u64]) -> Map {
    let old = pieces(map);
    let Some(like) = old.first() else {
        return map.clone();
    };
    let end = old.last().map_or(frames, |z| z.stops(frames));
    let first = match old.len() {
        1 => FIRST_PAD as u8,
        _ => old.iter().map(|z| z.low).min().unwrap_or(FIRST_PAD as u8),
    };
    let mut new = onsets::slices(cuts, end, first, like);
    for z in &mut new {
        // It is played as it was recorded, however far that is from a note.
        z.tune = 0.0;
        // What a piece was before is what the one it was cut from was.
        let was = old.iter().rev().find(|o| o.start <= z.start);
        if let Some(was) = was.filter(|_| old.len() > 1) {
            *z = Zone {
                gain: was.gain,
                pan: was.pan,
                tune: was.tune,
                back: was.back,
                group: was.group,
                whole: was.whole,
                follow: was.follow,
                ..z.clone()
            };
        }
    }
    let others = map.zones.iter().filter(|z| z.sound != like.sound);
    let mut out = Map {
        zones: Vec::new(),
        shown: Shown::Slices,
        ..map.clone()
    };
    for z in others.chain(&new) {
        out.add(z.clone());
    }
    // The pieces first, so that it is still known which recording is cut.
    out.zones.sort_by_key(|z| z.sound != like.sound);
    out
}

/// One of its pieces' settings across the keyboard again, from where the first
/// began to where the last ended.
pub fn whole(map: &Map, frames: u64) -> Map {
    let all = pieces(map);
    let (Some(first), Some(last)) = (all.first(), all.last()) else {
        return map.clone();
    };
    let end = match last.stops(frames) {
        end if end >= frames => 0,
        end => end,
    };
    let one = Zone {
        low: 0,
        high: 127,
        root: 60,
        follow: 100.0,
        end,
        ..first.clone()
    };
    let mut out = map.clone();
    out.zones.retain(|z| z.sound != first.sound);
    out.zones.insert(0, one);
    out.shown = Shown::Simple;
    out
}

pub fn show(desk: &mut Desk<'_, '_>, ui: &mut Ui, state: &mut State, now: Option<&[f32]>) {
    let (rect, _) = ui.allocate_exact_size(vec2(INNER, HIGH), Sense::hover());
    let map = state.book.map.clone();
    let all = pieces(&map);
    let Some(first) = all.first().cloned() else {
        super::empty(ui, rect, "Drop a loop here");
        return;
    };
    let id = desk.id_of("wave");
    // The whole of it is what is played.
    let last = all.last().map_or(0, |z| z.end);
    let shown = Zone {
        end: last,
        ..first.clone()
    };
    let picture = wave::draw(desk, ui, rect, state, &shown, id);
    let axis = picture.axis;
    let p = ui.painter_at(rect);
    for z in all.iter().filter(|_| all.len() > 1) {
        let part = Rect::from_x_y_ranges(
            axis.x(z.start as f64)..=axis.x(z.stops(axis.frames) as f64),
            rect.y_range(),
        );
        if state.picked.contains(&z.id) {
            p.rect_filled(part, 0.0, desk.accent.gamma_multiply(0.16));
        }
        if part.width() > 22.0 {
            let at = pos2(part.min.x + 4.0, rect.max.y - 4.0);
            let name = super::said(z.low);
            wave::over(&p, at, Align2::LEFT_BOTTOM, &name, theme::text_dim());
        }
    }
    let resp = &picture.resp;
    let at = resp.interact_pointer_pos().map(|p| axis.at(p.x));
    let here = at.and_then(|at| all.iter().rev().find(|z| z.start <= at));
    if let (Some(z), true) = (here, resp.is_pointer_button_down_on() && !resp.dragged()) {
        desk.out.push(Intent::Audition(Audition {
            track: desk.track,
            pitch: if all.len() > 1 { z.low } else { 60 },
            velocity: 0.8,
        }));
        state.picked = vec![z.id];
    }
    let starts: Vec<u64> = all.iter().map(|z| z.start).collect();
    if let (Some(at), true) = (at, resp.twice()) {
        let at = wave::snapped(ui, &picture, at);
        if !starts.contains(&at) {
            let mut cuts = starts.clone();
            cuts.push(at);
            book::put(desk, &cut(&map, axis.frames, &cuts));
        }
    }
    if all.len() > 1 {
        for n in 0..all.len() {
            knife(desk, ui, state, &picture, &all, n);
        }
    }
    let zones: Vec<u16> = all.iter().map(|z| z.id).collect();
    wave::heads(ui, &axis, now, |z| zones.contains(&z));
    let more = match all.len() {
        1 => ", not cut: double-click to cut it".into(),
        n => format!(", {n} pieces: double-click to cut, or on a cut to take it away"),
    };
    wave::title(ui, &picture, &more);
    plot::rim(&p, rect);
}

/// One cut: dragged along between its neighbours, and taken away by a
/// double-click.
fn knife(
    desk: &mut Desk<'_, '_>,
    ui: &Ui,
    state: &State,
    picture: &wave::Picture,
    all: &[Zone],
    n: usize,
) {
    let axis = &picture.axis;
    let rect = axis.rect;
    let z = &all[n];
    let x = axis.x(z.start as f64);
    if x < rect.min.x - 1.0 || x > rect.max.x + 1.0 {
        return;
    }
    let id = desk.id_of(("cut", n));
    let reach = Rect::from_x_y_ranges(x - 4.0..=x + 4.0, rect.y_range());
    let resp = ui.interact(reach, id, Sense::click_and_drag());
    a11y::slider(&resp, format!("Cut {}", n + 1), z.start as f64);
    let lit = resp.hovered() || resp.dragged();
    let colour = if lit { theme::text() } else { desk.accent };
    let p = ui.painter_at(rect);
    p.vline(x, rect.y_range(), Stroke::new(1.5, colour));
    let resp = resp.on_hover_cursor(CursorIcon::ResizeHorizontal);
    let map = &state.book.map;
    if resp.twice() && n > 0 {
        let mut cuts: Vec<u64> = all.iter().map(|z| z.start).collect();
        cuts.remove(n);
        intent::end_drag(ui, id);
        book::put(desk, &cut(map, axis.frames, &cuts));
        return;
    }
    let Some(to) = wave::dragged(ui, &resp, id, x) else {
        return;
    };
    let low = n.checked_sub(1).map_or(0, |b| all[b].start + 32);
    let high = z.stops(axis.frames).saturating_sub(32).max(low);
    let to = wave::snapped(ui, picture, axis.at(to)).clamp(low, high);
    let map = state.book.with(|m| {
        if let Some(z) = m.zone_mut(z.id) {
            z.start = to;
        }
        let before = n.checked_sub(1).and_then(|b| m.zone_mut(all[b].id));
        if let Some(before) = before {
            before.end = to;
        }
    });
    let said = wave::time(to, picture.info.rate);
    let beside = pos2(axis.x(to as f64) + 6.0, rect.min.y + 22.0);
    wave::over(&p, beside, Align2::LEFT_TOP, &said, theme::text());
    book::drag(desk, ui, &resp, id, &map);
}

/// Where it is cut, in a row under it.
pub fn ways(desk: &mut Desk<'_, '_>, ui: &mut Ui, state: &mut State) {
    let map = state.book.map.clone();
    let first = map.zones.first().cloned();
    let sound = first.as_ref().and_then(|z| state.recording(z.sound));
    let frames = first
        .as_ref()
        .map_or(0, |z| state.book.info(z.sound).frames);
    let all = pieces(&map);
    let from = all.first().map_or(0, |z| z.start);
    let end = all.last().map_or(frames, |z| z.stops(frames));
    desk.dim = sound.is_none();
    desk.section(ui, "Cut", |desk, ui| {
        let id = desk.id_of("hits");
        ui.vertical(|ui| {
            ui.add_space(14.0);
            let said = "Cut where something is struck";
            if desk.press(ui, id, "At its hits", said, false).clicked() {
                if let Some(cuts) = struck(state, &sound, from, state.sensitivity) {
                    book::put(desk, &cut(&map, frames, &cuts));
                }
            }
        });
        let info = ParamInfo::new(0, "how soft a hit still counts", 0.0, 1.0, 0.5);
        let id = desk.id_of("sensitivity");
        let named = ("sensitivity", Unit::Percent);
        let (resp, turned) = dial::dial(desk, ui, id, &info, named, state.sensitivity);
        if let dial::Turned::To(v) | dial::Turned::Notch(v) | dial::Turned::Set(v) = turned {
            state.sensitivity = v;
            if let Some(cuts) = struck(state, &sound, from, v) {
                dial::give(desk, ui, &resp, id, turned, &cut(&map, frames, &cuts));
            }
        }
        ui.add_space(GAP);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing = vec2(3.0, 5.0);
            let into = |n: usize| (n, format!("Cut into {n} as long as each other"));
            for row in [[4, 8, 12], [16, 32, 64]] {
                ui.horizontal(|ui| {
                    for (n, said) in row.map(into) {
                        let id = desk.id_of(("evenly", n));
                        let text = format!("{n} even");
                        let cuts = onsets::evenly(from, end, n);
                        let is = all.iter().map(|z| z.start).eq(cuts.iter().copied());
                        if desk.press(ui, id, &text, &said, is).clicked() {
                            book::put(desk, &cut(&map, frames, &cuts));
                        }
                    }
                });
            }
        });
        ui.add_space(GAP);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 5.0;
            desk.dim |= all.len() < 2;
            let id = desk.id_of("write");
            let said = "Write a clip that plays the pieces in order, at the song's tempo";
            let resp = desk.press(ui, id, "Write as a clip", said, false);
            if resp.on_hover_text(said).clicked() {
                super::act(desk, "plugin.slices-to-clip");
            }
            let id = desk.id_of("whole");
            let said = "Play it whole again, across the keyboard";
            if desk.press(ui, id, "One sound again", said, false).clicked() {
                book::put(desk, &whole(&map, frames));
            }
        });
    });
    desk.dim = false;
}

/// Where the hits are that count, from `from` on. They are looked for once.
fn struck(
    state: &mut State,
    sound: &Option<Arc<dyn Recording>>,
    from: u64,
    sensitivity: f32,
) -> Option<Vec<u64>> {
    let sound = sound.as_ref()?;
    let of = Arc::as_ptr(sound).cast::<()>() as usize;
    if state.hits.as_ref().is_none_or(|h| h.of != of) {
        let (a, b) = (sound.channel(0), sound.channel(1));
        let mixed: Vec<f32> = match sound.channels() {
            0 | 1 => a.to_vec(),
            _ => a.iter().zip(b).map(|(a, b)| 0.5 * (a + b)).collect(),
        };
        let all = onsets::onsets(&mixed, sound.rate());
        state.hits = Some(Hits { of, all });
    }
    let all = &state.hits.as_ref()?.all;
    let mut cuts = onsets::cuts(all, sensitivity);
    // What comes before the first hit belongs to it, if it is next to nothing.
    let near = (sound.rate() * 0.03) as u64;
    cuts.retain(|c| *c > from + near);
    cuts.insert(0, from);
    Some(cuts)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one() -> Map {
        let mut m = Map::default();
        m.add(Zone {
            gain: -3.0,
            ..Zone::default()
        });
        m
    }

    #[test]
    fn a_loop_is_cut_and_made_whole_again() {
        let m = one();
        let cut_up = cut(&m, 1000, &[0, 250, 600]);
        let at: Vec<_> = cut_up
            .zones
            .iter()
            .map(|z| (z.low, z.start, z.end, z.gain))
            .collect();
        assert_eq!(
            at,
            [
                (36, 0, 250, -3.0),
                (37, 250, 600, -3.0),
                (38, 600, 1000, -3.0)
            ]
        );
        let back = whole(&cut_up, 1000);
        assert_eq!(back.zones.len(), 1);
        let z = &back.zones[0];
        assert_eq!((z.low, z.high, z.root, z.start, z.end), (0, 127, 60, 0, 0));
        assert_eq!(back.shown, Shown::Simple);
    }

    #[test]
    fn what_was_done_to_a_piece_stays_with_its_sound() {
        let mut m = cut(&one(), 1000, &[0, 250, 600]);
        m.zones[1].back = true;
        // Another cut in it, and one in the last.
        let m = cut(&m, 1000, &[0, 250, 400, 600, 800]);
        let back: Vec<_> = m.zones.iter().map(|z| z.back).collect();
        assert_eq!(back, [false, true, true, false, false]);
        let ids: std::collections::HashSet<_> = m.zones.iter().map(|z| z.id).collect();
        assert_eq!(ids.len(), 5);
    }
}
