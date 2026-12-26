//! **A recording, drawn**, with what is marked in it: where it begins and ends,
//! its loop, how much of that is mixed, and where the notes that are sounding
//! are.
//!
//! The loudest and the quietest of every 256 samples are worked out once for
//! each recording, here on the window's own thread; closer than that the
//! samples themselves are read.

use std::collections::HashMap;
use std::sync::{Arc, Weak};

use applause_session::sampler::map::{Info, Looped, Zone};
use applause_session::Recording;
use egui::epaint::Mesh;
use egui::{
    pos2, vec2, Align2, Color32, CursorIcon, FontId, Id, Pos2, Rect, Response, Sense, Stroke, Ui,
};

use super::{book, State};
use crate::clicks::Twice as _;
use crate::faces::controls::{small, wheel, NAME};
use crate::faces::desk::Desk;
use crate::faces::plot;
use crate::{a11y, intent, theme};

const EVERY: usize = 256;

/// The lowest and the highest of each stretch of a recording.
struct Peaks {
    of: Weak<dyn Recording>,
    each: Vec<[f32; 2]>,
    /// What to draw it larger by, so that a soft one is still a shape.
    up: f32,
}

fn extremes(r: &dyn Recording, from: usize, to: usize) -> [f32; 2] {
    let mut out = [0.0f32; 2];
    for c in 0..r.channels().min(2) {
        let x = r.channel(c);
        for &x in &x[from.min(x.len())..to.min(x.len())] {
            out = [out[0].min(x), out[1].max(x)];
        }
    }
    out
}

impl Peaks {
    fn new(r: &Arc<dyn Recording>) -> Self {
        let blocks = r.frames().div_ceil(EVERY);
        let each: Vec<[f32; 2]> = (0..blocks)
            .map(|n| extremes(&**r, n * EVERY, (n + 1) * EVERY))
            .collect();
        let top = each.iter().fold(0.0f32, |m, [a, b]| m.max(-a).max(*b));
        Self {
            of: Arc::downgrade(r),
            each,
            up: (0.95 / top.max(1e-3)).min(4.0),
        }
    }

    /// The same between any two places.
    fn between(&self, r: &dyn Recording, from: usize, to: usize) -> [f32; 2] {
        if to - from < 2 * EVERY {
            return extremes(r, from, to);
        }
        let blocks = &self.each[(from / EVERY).min(self.each.len())..];
        let near = blocks.iter().take((to - from).div_ceil(EVERY));
        near.fold([0.0; 2], |m, x| [m[0].min(x[0]), m[1].max(x[1])])
    }
}

/// Those of every recording that has been looked at and is still there.
#[derive(Default)]
pub struct Seen(HashMap<usize, Peaks>);

impl Seen {
    fn of(&mut self, r: &Arc<dyn Recording>) -> &Peaks {
        self.0.retain(|_, p| p.of.strong_count() > 0);
        let key = Arc::as_ptr(r).cast::<()>() as usize;
        self.0.entry(key).or_insert_with(|| Peaks::new(r))
    }
}

/// How much of the recording is on screen, as shares of it, and which one that
/// was.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct View {
    of: u16,
    from: f64,
    /// Nought is all of it.
    long: f64,
}

/// Places across a picture, in the zone's own samples.
#[derive(Clone, Copy)]
pub struct Axis {
    pub rect: Rect,
    from: f64,
    long: f64,
    pub frames: u64,
}

impl Axis {
    pub fn x(&self, at: f64) -> f32 {
        self.rect.min.x + ((at - self.from) / self.long) as f32 * self.rect.width()
    }

    pub fn at(&self, x: f32) -> u64 {
        let part = f64::from((x - self.rect.min.x) / self.rect.width().max(1.0));
        let at = self.from + part * self.long;
        at.round().clamp(0.0, self.frames as f64) as u64
    }

    /// How many samples there are to a point.
    fn each(&self) -> f64 {
        self.long / f64::from(self.rect.width().max(1.0))
    }

    fn sees(&self, x: f32) -> bool {
        x >= self.rect.min.x - 1.0 && x <= self.rect.max.x + 1.0
    }

    /// The part of the picture between two places.
    fn part(&self, from: u64, to: u64) -> Rect {
        let x = |at: u64| self.x(at as f64).clamp(self.rect.min.x, self.rect.max.x);
        Rect::from_x_y_ranges(x(from)..=x(to), self.rect.y_range())
    }
}

/// The nearest place to `at` where the sound crosses nothing on its way up, if
/// there is one close by.
fn crossing(r: &dyn Recording, at: u64, within: u64) -> u64 {
    let x = |n: u64| {
        let of = |c: usize| r.channel(c).get(n as usize).copied().unwrap_or(0.0);
        (0..r.channels().min(2)).map(of).sum::<f32>()
    };
    let crosses = |n: u64| n > 0 && x(n - 1) <= 0.0 && x(n) > 0.0;
    let near = (0..=within).flat_map(|d| [at.checked_sub(d), at.checked_add(d)]);
    near.flatten().find(|n| crosses(*n)).unwrap_or(at)
}

/// What is drawn: the recording a zone plays, and how it is called.
pub struct Picture {
    pub axis: Axis,
    pub info: Info,
    pub sound: Option<Arc<dyn Recording>>,
    /// All of it but the marks: to be clicked and dragged.
    pub resp: Response,
}

/// Draw the recording of `zone`. The wheel comes closer and goes back, and a
/// drag along it moves what is seen.
pub fn draw(
    desk: &Desk<'_, '_>,
    ui: &Ui,
    rect: Rect,
    state: &mut State,
    zone: &Zone,
    id: Id,
) -> Picture {
    let resp = ui.interact(rect, id, Sense::click_and_drag());
    a11y::button(&resp, "The recording");
    let info = state.book.info(zone.sound);
    let sound = state.recording(zone.sound);
    let frames = info.frames.max(1);
    if state.view.of != zone.sound || state.view.long == 0.0 {
        state.view = View {
            of: zone.sound,
            from: 0.0,
            long: 1.0,
        };
    }
    look(ui, rect, &resp, &mut state.view, frames);
    let axis = Axis {
        rect,
        from: state.view.from * frames as f64,
        long: state.view.long * frames as f64,
        frames,
    };
    let p = ui.painter_at(rect);
    plot::sink(&p, rect);
    let long = zone.stops(frames);
    p.rect_filled(axis.part(zone.start, long), 0.0, theme::row_alt());
    if let Some((from, to)) = zone.round(frames) {
        let part = axis.part(from, to);
        p.rect_filled(part, 0.0, desk.accent.gamma_multiply(0.13));
    }
    let middle = rect.center().y;
    p.hline(rect.x_range(), middle, plot::rule());
    if let Some(sound) = &sound {
        shape(ui, &axis, state.seen.of(sound), &**sound, zone, desk.accent);
    } else {
        let gone = "This recording was not found. Its zone stays as it is, and says nothing";
        small(
            &p,
            rect.center(),
            Align2::CENTER_CENTER,
            gone,
            theme::text(),
        );
    }
    Picture {
        axis,
        info,
        sound,
        resp,
    }
}

/// The wheel and the hand on the picture itself.
fn look(ui: &Ui, rect: Rect, resp: &Response, view: &mut View, frames: u64) {
    /// The fewest samples across the whole of it.
    const FEWEST: f64 = 64.0;
    if resp.contains_pointer() {
        let (notches, along) = wheel(ui);
        if notches != 0.0 && along {
            view.from -= f64::from(notches) * 0.1 * view.long;
        } else if notches != 0.0 {
            let at = ui.input(|i| i.pointer.hover_pos()).unwrap_or(rect.center());
            let part = f64::from((at.x - rect.min.x) / rect.width().max(1.0));
            let closer = f64::from(-0.35 * notches).exp2();
            let long = (view.long * closer).clamp((FEWEST / frames as f64).min(1.0), 1.0);
            view.from += part * (view.long - long);
            view.long = long;
        }
    }
    if resp.dragged() && view.long < 1.0 {
        view.from -= f64::from(resp.drag_delta().x / rect.width().max(1.0)) * view.long;
    }
    view.from = view.from.clamp(0.0, 1.0 - view.long);
}

/// The waveform: a bar to a point, or a line through the samples from close by.
fn shape(ui: &Ui, axis: &Axis, peaks: &Peaks, r: &dyn Recording, zone: &Zone, colour: Color32) {
    let p = ui.painter_at(axis.rect);
    let rect = axis.rect;
    // The places are the zone's own count, which a file that has been changed
    // since may not share.
    let scale = r.frames() as f64 / axis.frames as f64;
    let half = 0.5 * rect.height() - 4.0;
    let middle = rect.center().y;
    let y = |v: f32| middle - (v * peaks.up).clamp(-1.0, 1.0) * half;
    let played = |at: u64| at >= zone.start && at < zone.stops(axis.frames);
    let faint = theme::text_dim().gamma_multiply(0.5);
    let ink = |at: u64| if played(at) { colour } else { faint };
    let each = axis.each() * scale;
    if each < 0.5 {
        let from = (axis.from * scale) as usize;
        let to = ((axis.from + axis.long) * scale).ceil() as usize + 1;
        for c in 0..r.channels().min(2) {
            let x = r.channel(c);
            let line: Vec<Pos2> = (from..to.min(x.len()))
                .map(|n| pos2(axis.x(n as f64 / scale), y(x[n])))
                .collect();
            let tint = colour.gamma_multiply([1.0, 0.6][c]);
            plot::fine_line(&p, line, Stroke::new(1.5, tint));
        }
        return;
    }
    let mut bars = Mesh::default();
    let wide = 1.0;
    let count = (rect.width() / wide) as usize;
    for n in 0..count {
        let x = rect.min.x + n as f32 * wide;
        let place = axis.from + n as f64 * axis.each();
        let from = (place * scale) as usize;
        let to = (((place + axis.each()) * scale) as usize).max(from + 1);
        if from >= r.frames() {
            break;
        }
        let [low, high] = peaks.between(r, from, to);
        let (top, bottom) = (y(high).min(middle - 0.5), y(low).max(middle + 0.5));
        let bar = Rect::from_min_max(pos2(x, top), pos2(x + wide, bottom));
        bars.add_colored_rect(bar, ink(place as u64));
    }
    p.add(bars);
}

/// Where the notes of the zones `which` are, over the picture.
pub fn heads(ui: &Ui, axis: &Axis, now: Option<&[f32]>, which: impl Fn(u16) -> bool) {
    let Some(row) = now else { return };
    let p = ui.painter_at(axis.rect);
    for head in super::heads(row) {
        if !which(head.zone) {
            continue;
        }
        let x = axis.x(f64::from(head.at) * axis.frames as f64);
        let bright = 0.35 + 0.65 * head.loud.clamp(0.0, 1.0).sqrt();
        let line = Stroke::new(1.5, theme::text().gamma_multiply(bright));
        p.vline(x, axis.rect.y_range(), line);
    }
}

/// What is written over it: its name, and what it is.
pub fn title(ui: &Ui, picture: &Picture, more: &str) {
    let Info { name, rate, frames } = &picture.info;
    let rect = picture.axis.rect;
    let p = ui.painter_at(rect);
    let seconds = *frames as f64 / f64::from((*rate).max(1));
    let sides = picture.sound.as_ref().map_or("", |s| match s.channels() {
        1 => ", mono",
        _ => ", stereo",
    });
    let khz = f64::from(*rate) / 1000.0;
    let what = format!("{seconds:.2} s, {khz} kHz{sides}{more}");
    let quiet = theme::text_dim();
    let corner = rect.min + vec2(6.0, 4.0);
    over(&p, corner, Align2::LEFT_TOP, name, theme::text());
    let corner = pos2(rect.max.x - 6.0, rect.min.y + 4.0);
    over(&p, corner, Align2::RIGHT_TOP, &what, quiet);
}

/// Small text on a waveform, on a ground of its own so that it can be read.
pub fn over(p: &egui::Painter, at: Pos2, align: Align2, text: &str, colour: Color32) {
    let galley = p.layout_no_wrap(text.to_owned(), FontId::proportional(NAME), colour);
    let rect = align.anchor_size(at, galley.size());
    let ground = crate::faces::well().gamma_multiply(0.8);
    p.rect_filled(rect.expand2(vec2(3.0, 1.0)), 2.0, ground);
    p.galley(rect.min, galley, colour);
}

/// A mark that can be dragged along.
struct Mark {
    name: &'static str,
    /// A letter or two on its flag.
    flag: &'static str,
    at: u64,
    /// In the upper half of the picture or the lower, so that two at one place
    /// can both be taken hold of.
    upper: bool,
    set: fn(&mut Zone, u64, u64),
}

/// The marks of the zone that is shown, to be dragged: they go to where the
/// sound crosses nothing, or with Shift anywhere.
pub fn marks(desk: &mut Desk<'_, '_>, ui: &Ui, state: &State, picture: &Picture, zone: &Zone) {
    let frames = picture.axis.frames;
    let stops = zone.stops(frames);
    let mut all = vec![
        Mark {
            name: "Start of the sample",
            flag: "S",
            at: zone.start,
            upper: true,
            set: |z, to, frames| z.start = to.min(z.stops(frames).saturating_sub(16)),
        },
        Mark {
            name: "End of the sample",
            flag: "E",
            at: stops,
            upper: true,
            set: |z, to, frames| {
                let to = to.max(z.start + 16);
                z.end = if to >= frames { 0 } else { to };
            },
        },
    ];
    if let Some((from, to)) = zone.round(frames) {
        all.push(Mark {
            name: "Start of the loop",
            flag: "[",
            at: from,
            upper: false,
            set: |z, to, frames| {
                let end = z.round(frames).map_or(frames, |r| r.1);
                z.loop_start = to.min(end.saturating_sub(16));
            },
        });
        all.push(Mark {
            name: "End of the loop",
            flag: "]",
            at: to,
            upper: false,
            set: |z, to, frames| {
                let to = to.max(z.loop_start + 16);
                z.loop_end = if to >= z.stops(frames) { 0 } else { to };
            },
        });
    }
    for mark in all {
        one(desk, ui, state, picture, zone, &mark);
    }
    // After the end of the loop, whose line it stands on while there is none.
    if let Some((_, to)) = zone.round(frames).filter(|_| zone.looped != Looped::Both) {
        fade(desk, ui, state, picture, zone, to);
    }
}

fn one(
    desk: &mut Desk<'_, '_>,
    ui: &Ui,
    state: &State,
    picture: &Picture,
    zone: &Zone,
    mark: &Mark,
) {
    let axis = &picture.axis;
    let rect = axis.rect;
    let x = axis.x(mark.at as f64);
    let id = desk.id_of(("mark", zone.id, mark.name));
    let held = ui.data(|d| d.get_temp::<f32>(id.with("off"))).is_some();
    if !axis.sees(x) && !held {
        return;
    }
    let x = x.clamp(rect.min.x, rect.max.x - 1.0);
    let (from, to) = match mark.upper {
        true => (rect.min.y, rect.center().y),
        false => (rect.center().y, rect.max.y),
    };
    // A flag stands inside what it bounds.
    let first = matches!(mark.flag, "S" | "[");
    let side = if first { 1.0 } else { -1.0 };
    let tip = match mark.upper {
        true => rect.min.y + 18.0,
        false => rect.max.y - 14.0,
    };
    let flag = Rect::from_two_pos(pos2(x, tip), pos2(x + side * 13.0, tip + 14.0 * up(mark)));
    let reach = Rect::from_x_y_ranges(x - 5.0..=x + 5.0, from..=to).union(flag);
    let resp = ui.interact(reach, id, Sense::click_and_drag());
    a11y::slider(&resp, mark.name, mark.at as f64);
    let lit = resp.hovered() || resp.dragged();
    let colour = match lit {
        true => theme::text(),
        false => desk.accent,
    };
    let p = ui.painter_at(rect);
    p.vline(
        x,
        rect.y_range(),
        Stroke::new(1.0, colour.gamma_multiply(0.45)),
    );
    p.vline(x, from..=to, Stroke::new(1.5, colour));
    p.rect_filled(flag, 2.0, colour);
    let ink = crate::faces::ink(colour);
    small(&p, flag.center(), Align2::CENTER_CENTER, mark.flag, ink);
    let resp = resp.on_hover_cursor(CursorIcon::ResizeHorizontal);
    if resp.twice() {
        let map = state.book.with(|m| {
            let rest = if first { 0 } else { u64::MAX };
            if let Some(z) = m.zone_mut(zone.id) {
                (mark.set)(z, rest, axis.frames);
            }
        });
        book::put(desk, &map);
        intent::end_drag(ui, id);
        return;
    }
    let Some(to) = dragged(ui, &resp, id, x) else {
        return;
    };
    let to = snapped(ui, picture, axis.at(to));
    let map = state.book.with(|m| {
        if let Some(z) = m.zone_mut(zone.id) {
            (mark.set)(z, to, axis.frames);
            z.cross = z.cross.min(z.most_cross(axis.frames));
        }
    });
    let at = axis.x(to as f64);
    let said = time(to, picture.info.rate);
    let beside = pos2(at + side * 16.0, flag.center().y);
    let align = match first {
        true => Align2::LEFT_CENTER,
        false => Align2::RIGHT_CENTER,
    };
    over(&p, beside, align, &said, theme::text());
    book::drag(desk, ui, &resp, id, &map);
}

fn up(mark: &Mark) -> f32 {
    if mark.upper {
        1.0
    } else {
        -1.0
    }
}

/// A place as it is said.
pub fn time(at: u64, rate: u32) -> String {
    format!("{:.3} s", at as f64 / f64::from(rate.max(1)))
}

/// Where something that is dragged along is, having been taken hold of a little
/// beside where it was.
pub fn dragged(ui: &Ui, resp: &Response, id: Id, x: f32) -> Option<f32> {
    let off = id.with("off");
    if resp.drag_started() {
        let at = ui.input(|i| i.pointer.press_origin()).map_or(x, |p| p.x);
        ui.data_mut(|d| d.insert_temp(off, at - x));
    }
    if resp.drag_stopped() {
        ui.data_mut(|d| d.remove_temp::<f32>(off));
        intent::end_drag(ui, id);
    }
    let at = resp.interact_pointer_pos().filter(|_| resp.dragged())?;
    Some(at.x - ui.data(|d| d.get_temp(off)).unwrap_or(0.0))
}

/// `at`, or a place near it that does not click, unless Shift is down.
pub fn snapped(ui: &Ui, picture: &Picture, at: u64) -> u64 {
    let Some(sound) = &picture.sound else {
        return at;
    };
    let same = sound.frames() as u64 == picture.info.frames;
    if !same || at == 0 || at >= picture.info.frames || ui.input(|i| i.modifiers.shift) {
        return at;
    }
    let within = (picture.axis.each() * 6.0).clamp(0.0, 1024.0) as u64;
    crossing(&**sound, at, within)
}

/// How much of the loop's end is mixed with what comes before its beginning: a
/// slope up to the end of the loop, dragged by its foot.
fn fade(desk: &mut Desk<'_, '_>, ui: &Ui, state: &State, picture: &Picture, zone: &Zone, end: u64) {
    let axis = &picture.axis;
    let rect = axis.rect;
    let most = zone.most_cross(axis.frames);
    let cross = zone.cross.min(most);
    let foot = pos2(axis.x((end - cross) as f64), rect.max.y - 7.0);
    let top = pos2(axis.x(end as f64), rect.center().y + 4.0);
    let p = ui.painter_at(rect);
    let line = Stroke::new(1.5, desk.accent);
    p.line_segment([foot, top], line);
    if !axis.sees(foot.x) {
        return;
    }
    let id = desk.id_of(("mark", zone.id, "cross"));
    let (resp, to) = desk.handle(ui, &p, "Crossfade of the loop", foot, id);
    let Some(to) = to else { return };
    let at = axis.at(to.x.min(top.x));
    let map = state.book.with(|m| {
        if let Some(z) = m.zone_mut(zone.id) {
            z.cross = end.saturating_sub(at).min(most);
        }
    });
    let ms = 1000.0 * (end.saturating_sub(at)).min(most) as f64;
    let said = format!("{:.1} ms", ms / f64::from(picture.info.rate.max(1)));
    let beside = foot - vec2(12.0, 3.0);
    over(&p, beside, Align2::RIGHT_CENTER, &said, theme::text());
    book::drag(desk, ui, &resp, id, &map);
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_session::sampler::levels::Owned;

    fn recording(x: Vec<f32>) -> Arc<dyn Recording> {
        Arc::new(Owned {
            channels: vec![x],
            rate: 48_000.0,
        })
    }

    #[test]
    fn every_stretch_of_a_picture_has_the_loudest_that_is_in_it() {
        let mut x = vec![0.0; 10_000];
        x[7_001] = 0.7;
        x[3_000] = -0.4;
        let r = recording(x);
        let peaks = Peaks::new(&r);
        assert_eq!(peaks.between(&*r, 0, 10_000), [-0.4, 0.7]);
        assert_eq!(peaks.between(&*r, 7_001, 7_002), [0.0, 0.7]);
        assert_eq!(peaks.between(&*r, 7_002, 7_300), [0.0, 0.0]);
        assert_eq!(peaks.between(&*r, 2_900, 3_900), [-0.4, 0.0]);
    }

    #[test]
    fn a_place_goes_to_the_nearest_crossing_on_the_way_up() {
        let turn = |n: usize| (std::f32::consts::TAU * n as f32 / 100.0 + 0.01).sin();
        let r = recording((0..1000).map(turn).collect());
        assert_eq!(crossing(&*r, 420, 60), 400);
        assert_eq!(crossing(&*r, 470, 60), 500);
        // None is near enough.
        assert_eq!(crossing(&*r, 450, 20), 450);
        assert_eq!(crossing(&*r, 999, 5), 1000.min(999));
    }
}
