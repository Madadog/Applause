//! **Stretching a recording by hand**: the two grips at the foot of an audio clip, the
//! words by the pointer while one is dragged, and the badge that a stretched clip wears,
//! with the menu it opens.
//!
//! What a stretch does to the clips is [`applause_edit::ops::stretch`]'s. Here is where
//! the hand takes hold, and what the eye is told.
//!
//! # Where the grips are
//!
//! An audio clip has something in each of its corners: a fade in the upper two, a grip in
//! the lower two. **The ends themselves trim, over their whole height**, so a grip is
//! beside the end and not on it, and nobody who means to trim takes hold of one. A clip
//! that has no room for all of that has no grips ([`has_grips`]).
//!
//! They are drawn on the clip under the pointer. **Several clips that are selected are
//! one thing to stretch**, and have a grip where the first begins and where the last
//! ends, however narrow those two are: a loop that has been cut up is made of narrow
//! ones.

use applause_edit::action::Value;
use applause_edit::ops::clips::Ref;
use applause_edit::ops::stretch::{
    bars_near, keeps_pitch, name_of, percent, said_tempo, End, Limit, Placed, Pull, Together,
};
use egui::{Popup, SetOpenCommand};

use super::*;

/// How big a grip is, and how far it is off the foot of the clip.
const GRIP: egui::Vec2 = vec2(17.0, 13.0);
const FOOT: f32 = 3.0;
/// The least an audio clip is to be for its ends, its fades, its gain and two grips all
/// to be taken hold of without looking twice.
const MIN_GRIPS_W: f32 = 72.0;
const MIN_GRIPS_H: f32 = 44.0;
/// How near the end that is dragged has to be to where the recording is at its own speed,
/// in points, to go there.
const CATCH: f32 = 5.0;

/// How high a badge is, and the clip that has one at least.
const BADGE_H: f32 = 13.0;
const MIN_BADGE_H: f32 = 20.0;
/// The room between a badge and either end of its clip.
const BESIDE: f32 = 27.0;

/// What a grip says for itself.
const TIP_KEPT: &str = "Stretch: drag to make the sound longer or shorter, at the same pitch. \
                        Double-click for its own speed";
const TIP_TAPE: &str = "Stretch: drag to make the sound longer and lower, or shorter and higher. \
                        Double-click for its own speed";

/// Whether an audio clip `w` × `h` points big has grips.
pub(super) fn has_grips(w: f32, h: f32) -> bool {
    w >= MIN_GRIPS_W && h >= MIN_GRIPS_H
}

/// Where the grip at `end` of a clip is, which reaches from `left` to `right` and down to
/// `foot`.
fn grip(end: End, left: f32, right: f32, foot: f32) -> Rect {
    let x = match end {
        End::Left => left + SIDE_W + GAIN_W + 2.0,
        End::Right => right - EDGE_W - 1.0 - GRIP.x,
    };
    Rect::from_min_size(pos2(x, foot - FOOT - GRIP.y), GRIP)
}

/// Which grip of a clip is at `x`, `dy` under its top. The clip is `h` high and reaches
/// from `left` to `right`.
pub(super) fn grip_at(x: f32, dy: f32, left: f32, right: f32, h: f32) -> Option<End> {
    if !has_grips(right - left, h) {
        return None;
    }
    let under = |end: &End| {
        let r = grip(*end, left, right, h);
        r.with_max_y(h).contains(pos2(x, dy))
    };
    [End::Left, End::Right].into_iter().find(under)
}

/// A stretch under way.
pub(super) struct Going {
    all: Together,
    pull: Pull,
    /// The clips as they are to be.
    now: Vec<Placed>,
    /// The clip by whose end they are held.
    held: ClipId,
    /// Where that end is when the recording plays at its own speed, if there is one speed
    /// for all of them.
    own: Option<MusicalTime>,
    /// What keeps the end from following the hand.
    limit: Option<Limit>,
}

impl Going {
    /// The clip `id` as it is to be, if it is one of those stretched.
    pub(super) fn of(&self, id: ClipId) -> Option<&AudioClip> {
        self.now.iter().map(|(_, c)| c).find(|c| c.id == id)
    }

    /// Whether the recordings are to be at their own speed.
    fn at_own_speed(&self) -> bool {
        self.of(self.held).is_some_and(at_own_speed)
    }

    /// What it has come to, in words: how long they are, and what that does to them.
    fn in_words(&self, tempo: &applause_time::TempoMap) -> String {
        let (from, to) = self.all.span();
        let from = match self.pull.end {
            End::Left => to - self.pull.len,
            End::Right => from,
        };
        let long = length(tempo, from, self.pull.len);
        let Some(held) = self.of(self.held) else {
            return long;
        };
        let how = match self.at_own_speed() {
            true => "its own speed".into(),
            false => way(held),
        };
        let all = format!("{long}, {} as long, {how}", per_cent(held));
        match self.limit {
            Some(limit) => format!("{all}: {}", limit.in_words()),
            None => all,
        }
    }
}

/// How long a clip is of what it was recorded as. A hundred only if it is as long.
fn per_cent(c: &AudioClip) -> String {
    let p = percent(c);
    let places = match (p - 100.0).abs() {
        d if d < 1e-6 => 0,
        d if d < 0.05 => 2,
        d if d < 0.5 => 1,
        _ if p < 9.95 => 1,
        _ => 0,
    };
    format!("{p:.places$} %")
}

/// What a clip's pitch does when it is stretched.
fn way(c: &AudioClip) -> String {
    let up = (c.pitch_semitones * 100.0).round() / 100.0;
    let steps = |n: f64| match n == 1.0 {
        true => "1 semitone".to_string(),
        false => format!("{n} semitones"),
    };
    match c.algo {
        StretchAlgo::Resample => "like tape".into(),
        StretchAlgo::Voice if up > 0.0 => format!("{} up, voice kept", steps(up)),
        StretchAlgo::Voice if up < 0.0 => format!("{} down, voice kept", steps(-up)),
        _ if up > 0.0 => format!("{} up", steps(up)),
        _ if up < 0.0 => format!("{} down", steps(-up)),
        _ => "pitch kept".into(),
    }
}

/// Whether a clip is at another speed or another pitch than it was recorded. For a tape
/// the one is the other.
fn is_changed(c: &AudioClip) -> bool {
    let moved = c.algo != StretchAlgo::Resample && c.pitch_semitones != 0.0;
    moved || !at_own_speed(c)
}

/// Whether a clip lasts as long as what it plays of its recording.
fn at_own_speed(c: &AudioClip) -> bool {
    (c.read_rate() - 1.0).abs() < 1e-9
}

/// The badge of a clip, for a test and a script: a clip's own is there as long as it is
/// stretched.
pub fn badge_id(track: TrackId, clip: ClipId) -> egui::Id {
    crate::pane::id(("stretch-badge", track.get(), clip.get()))
}

impl Arrange<'_> {
    /// What is stretched when `clip` is: every selected audio clip if it is one of them.
    fn stretched_with(&self, clip: ClipId) -> Vec<Ref> {
        match self.sel.clips().contains(clip) {
            true => ops::clips::of(self.doc, self.sel),
            false => ops::clips::find(self.doc, clip).into_iter().collect(),
        }
    }

    /// The stretch under way, from where the pointer is this frame.
    ///
    /// **They are stretched as one**, by the end that is held, whichever of them it is
    /// of. That end goes onto the grid, or where the recording is at its own speed if
    /// that is nearer to the hand and hardly off it; with Alt it goes where the hand does.
    pub(super) fn stretching(&self, ui: &Ui, resp: &Response, canvas: Rect) -> Option<Going> {
        let grab: Grab = ui.data(|d| d.get_temp(grab_key(ui)))?;
        let Grab::Stretch { clip, end, off } = grab else {
            return None;
        };
        let x = resp.interact_pointer_pos()?.x - canvas.min.x + off;
        let tempo = &self.doc.tempo;
        let all = Together::of(&self.stretched_with(clip))?;
        let held = all.clips().iter().map(|(_, c)| c).find(|c| c.id == clip)?;
        let (from, to) = all.span();
        let (still, was) = match end {
            End::Left => (to, held.start),
            End::Right => (from, held.start + held.len),
        };
        // How long they are all together, if the end that is held is at `at`.
        let len = |at: MusicalTime| {
            let by = (at - still).0 as f64 / (was - still).0 as f64;
            MusicalTime((all.len().0 as f64 * by).round() as i64)
        };

        let own = all.own_len(tempo, end);
        let own = own.map(|len| (len, all.place(&Pull::new(end, len, true), was)));
        let mut snap = self.snap;
        snap.suspended |= free(ui);
        let raw = self.view.tick_at(x);
        let line = snap.nearest(raw);
        let far = |at: MusicalTime| (self.view.x_of(at) - x).abs();
        let caught = own.filter(|(_, at)| {
            let near = !snap.active() || far(*at) <= far(line);
            !free(ui) && near && far(*at) <= CATCH
        });
        let wanted = caught.map_or_else(|| len(line), |(len, _)| len);
        let (len, limit) = all.within(tempo, end, wanted);
        let pull = Pull::new(end, len, self.keep_pitch);
        Some(Going {
            now: all.stretched(tempo, self.counted(), &pull),
            held: clip,
            own: own.map(|(_, at)| at),
            all,
            pull,
            limit,
        })
    }

    /// One frame of a stretch under way: the words by the pointer, the lanes that go
    /// along, and when it is let go, the edit.
    pub(super) fn stretch_on(
        &mut self,
        ui: &Ui,
        resp: &Response,
        canvas: Rect,
        going: &Going,
    ) -> Vec<Intent> {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeColumn);
        hold::say(ui, canvas, &[hold::FREE]);
        let cmds = going.all.commands(self.doc, &going.pull, &going.now);
        if !resp.drag_stopped() {
            if let Some(p) = resp.interact_pointer_pos() {
                crate::beside::show(ui, canvas, p, &going.in_words(&self.doc.tempo));
            }
            if self.lanes.follow {
                let along = ops::lanes::along(self.doc, &cmds);
                self.lanes.carried = ops::lanes::carry(self.doc, &along);
            }
            return Vec::new();
        }
        self.done_stretching(&going.all, &going.pull, cmds)
    }

    /// The edit that stretches `all` by `pull`. The stretch of time they were picked out
    /// with goes along.
    fn done_stretching(&self, all: &Together, pull: &Pull, cmds: Vec<Command>) -> Vec<Intent> {
        if cmds.is_empty() {
            return Vec::new();
        }
        let mut out = vec![Intent::Command(cmds)];
        let of_these = self.sel.clips().contains(all.clips()[0].1.id);
        if let Some((from, to)) = self.sel.span().filter(|_| of_these) {
            let mut held = self.sel.clone();
            held.set_span(Some((all.place(pull, from), all.place(pull, to))));
            out.push(Intent::cursor(Edit::Selection(held)));
        }
        out
    }

    /// A double-click on a grip: the recording at its own speed, with the other end where
    /// it is. Where the song begins too late for that, it is the beginning that stays.
    pub(super) fn own_speed(&self, clip: ClipId, end: End) -> Vec<Intent> {
        let tempo = &self.doc.tempo;
        let mut cmds = Vec::new();
        let all = Together::alike(&self.stretched_with(clip), self.keep_pitch);
        let pull = |all: &Together, end| {
            let len = all.own_len(tempo, end)?;
            let fits = all.within(tempo, end, len).1.is_none();
            fits.then(|| Pull::new(end, len, self.keep_pitch))
        };
        let mut pulls = Vec::new();
        for one in &all {
            let Some(pull) = pull(one, end).or_else(|| pull(one, End::Right)) else {
                continue;
            };
            let now = one.stretched(tempo, self.counted(), &pull);
            cmds.extend(one.commands(self.doc, &pull, &now));
            pulls.push(pull);
        }
        match (&all[..], &pulls[..]) {
            ([one], [pull]) => self.done_stretching(one, pull, cmds),
            _ if cmds.is_empty() => Vec::new(),
            _ => vec![Intent::Command(cmds)],
        }
    }

    /// What the pointer says over the grip at an end of `clip`.
    pub(super) fn over_a_grip(&self, ui: &Ui, resp: &Response, track: TrackId, clip: ClipId) {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeColumn);
        let kept = self
            .audio(track, clip)
            .is_some_and(|c| keeps_pitch(c, self.keep_pitch));
        let tip = if kept { TIP_KEPT } else { TIP_TAPE };
        resp.clone().on_hover_text_at_pointer(tip);
    }

    /// The grips, and the badges of the clips that are stretched. `over` is what the
    /// pointer is on, if it could take hold of something there; `placing` and `going` are
    /// the gestures under way that put clips elsewhere.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn stretch_marks(
        &self,
        ui: &Ui,
        canvas: Rect,
        rows: &Rows,
        vis: &Ticks,
        over: Option<Hit>,
        placing: Option<Placing>,
        going: Option<&Going>,
    ) -> Vec<Intent> {
        let mut out = Vec::new();
        let p = ui.painter_at(canvas);
        let busy = going.is_some() || placing.is_some();
        // The knife cuts wherever it is, and nothing can be taken hold of.
        let outer = self
            .outer_ends()
            .filter(|_| !self.knife && placing.is_none());
        for band in rows.bands().iter().filter(|b| b.row.is_track()) {
            let t = self.strip(band.row);
            if self.inline.is_some_and(|roll| roll.track == t.id) {
                continue;
            }
            for c in &t.audio_clips {
                let now = going.and_then(|g| g.of(c.id)).unwrap_or(c);
                let (start, len, shift) = self.placed(placing, now);
                if !self.view.spans(vis, start, len) {
                    continue;
                }
                let band = match usize::try_from(band.row.track() as isize + shift) {
                    Ok(_) if shift == 0 => Some(*band),
                    to => to.ok().and_then(|to| rows.find(Row::Track(to))),
                };
                let Some(band) = band else { continue };
                let x = |at| canvas.min.x + self.view.x_of(at);
                let body = body_rect(canvas, band);
                let face = Rect::from_x_y_ranges(x(start)..=x(start + len), body.y_range());
                if let Some(g) = going.filter(|g| g.held == c.id) {
                    if let Some(own) = g.own {
                        paint_own(&p, x(own).round(), face, g.at_own_speed());
                    }
                }
                if is_changed(now) {
                    out.extend(self.badge(ui, canvas, face, t, now, busy));
                }
                if face.height() < MIN_GRIPS_H {
                    continue;
                }
                let wide = has_grips(face.width(), face.height());
                for end in [End::Left, End::Right] {
                    let held = going.is_some_and(|g| g.held == c.id && g.pull.end == end);
                    let on = over.filter(|h| h.clip == c.id && going.is_none());
                    let hot = held || on.is_some_and(|h| h.part == Part::Stretch(end));
                    let outer = outer.is_some_and(|ends| self.is_outer(c, end, ends));
                    if hot || on.is_some() && wide || outer {
                        paint_grip(&p, grip(end, face.min.x, face.max.x, face.max.y), hot);
                    }
                }
            }
        }
        out
    }

    /// Where a clip is drawn while clips are moved or trimmed, and how many tracks further
    /// down.
    fn placed(&self, placing: Option<Placing>, c: &AudioClip) -> (MusicalTime, MusicalTime, isize) {
        let selected = || self.sel.clips().contains(c.id);
        match placing {
            Some(Placing::Move {
                delta,
                shift,
                copy: false,
                ..
            }) if selected() => ((c.start + delta).at_least_zero(), c.len, shift),
            Some(Placing::Resize {
                clip,
                left,
                delta,
                all,
                least,
            }) if clip == c.id || all && selected() => {
                let (tempo, rate) = (&self.doc.tempo, self.counted());
                let to = ops::clips::audio_side(c, left, delta, least, tempo, rate);
                (to.start, to.len, 0)
            }
            _ => (c.start, c.len, 0),
        }
    }

    /// Where the first of the selected audio clips begins and the last ends, if there is
    /// room for two grips between: the ends that all of them are stretched by.
    fn outer_ends(&self) -> Option<(MusicalTime, MusicalTime)> {
        if self.sel.clips().is_empty() {
            return None;
        }
        let all = self.doc.tracks.iter().flat_map(|t| &t.audio_clips);
        let ends = |c: &AudioClip| (c.start, c.start + c.len);
        all.filter(|c| self.sel.clips().contains(c.id))
            .map(ends)
            .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
            .filter(|(from, to)| self.view.width(*from, *to) >= MIN_GRIPS_W)
    }

    /// Whether `end` of `c` is one of those.
    fn is_outer(&self, c: &AudioClip, end: End, (from, to): (MusicalTime, MusicalTime)) -> bool {
        let there = match end {
            End::Left => c.start == from,
            End::Right => c.start + c.len == to,
        };
        there && self.sel.clips().contains(c.id)
    }

    /// The grip of all that is selected that is at a place on the canvas. It may be over
    /// another clip than the one it is of, where they are narrow.
    pub(super) fn outer_grip(&self, t: &Track, band: Band, x: f32, y: f32) -> Option<Hit> {
        let (top, foot) = body_span(band.top, band.h);
        if y < foot - FOOT - GRIP.y || foot - top < MIN_GRIPS_H {
            return None;
        }
        let ends = self.outer_ends()?;
        [End::Left, End::Right].into_iter().find_map(|end| {
            let c = t.audio_clips.iter().rfind(|c| {
                let (left, right) = (self.view.x_of(c.start), self.view.x_of(c.start + c.len));
                self.is_outer(c, end, ends) && grip(end, left, right, foot).x_range().contains(x)
            })?;
            Some(Hit {
                track: t.id,
                clip: c.id,
                start: c.start,
                len: c.len,
                part: Part::Stretch(end),
            })
        })
    }

    /// What a stretched clip wears: how long it is of what it was, and what became of its
    /// pitch. It is a button, and opens [what can be done](Self::stretch_rows) about it.
    fn badge(
        &self,
        ui: &Ui,
        canvas: Rect,
        face: Rect,
        t: &Track,
        c: &AudioClip,
        busy: bool,
    ) -> Vec<Intent> {
        let mut out = Vec::new();
        let p = ui.painter_at(canvas);
        // What was changed a moment ago is not to be heard yet: see `on_its_way`.
        let waits = !busy && self.waves.on_its_way(c.id);
        let words = match waits {
            true => format!("{}, stretching…", per_cent(c)),
            false => format!("{}, {}", per_cent(c), way(c)),
        };
        let set = |s: &str| p.layout_no_wrap(s.into(), FontId::proportional(9.5), theme::text());
        let on_screen = face.intersect(canvas.expand(1.0));
        let Some((g, r)) = [words.clone(), per_cent(c)].iter().find_map(|s| {
            let g = set(s);
            let r = badge_rect(on_screen, g.size().x)?;
            Some((g, r))
        }) else {
            return out;
        };
        let id = badge_id(t.id, c.id);
        // While something is dragged it is only to be read.
        let sense = if busy { Sense::hover() } else { Sense::click() };
        let resp = ui.interact(r.intersect(canvas), id, sense);
        let name = c.name.as_deref().unwrap_or(&t.name);
        crate::a11y::button(&resp, format!("Stretch of {name}: {words}"));
        let menu = id.with("menu");
        let open = Popup::is_id_open(ui.ctx(), menu);
        let (plate, ink) = plate(open || resp.hovered() && !busy);
        p.rect_filled(r, 3.0, plate);
        p.galley_with_override_text_color(r.center() - g.size() * 0.5, g, ink);
        if busy {
            return out;
        }

        let pressed = resp.clicked() || resp.secondary_clicked();
        if pressed && !self.sel.clips().contains(c.id) {
            let mut sel = self.sel.clone();
            sel.select_clip(t.id, c.id);
            out.push(Intent::cursor(Edit::Selection(sel)));
        }
        Popup::menu(&resp)
            .id(menu)
            .open_memory(pressed.then_some(SetOpenCommand::Toggle))
            .show(|ui| self.stretch_rows(ui, t.id, c.id, &mut out));
        let more = match waits {
            true => "It is heard as it was until that is done",
            false => "Click for more",
        };
        resp.on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(format!("{}. {more}", in_full(c)));
        out
    }

    /// **What can be done about how long a recording lasts**, for the badge's menu and the
    /// right-click menu's.
    pub(super) fn stretch_rows(
        &self,
        ui: &mut Ui,
        track: TrackId,
        clip: ClipId,
        out: &mut Vec<Intent>,
    ) {
        let (Some(c), Some(all)) = (
            self.audio(track, clip),
            Together::of(&self.stretched_with(clip)),
        ) else {
            return;
        };
        ui.weak(in_full(c));
        ui.separator();
        self.ways(ui, c, out);
        ui.separator();
        self.fits(ui, &all, out);
        ui.separator();
        self.tempo_rows(ui, &all, out);
        for (label, verb) in [
            ("Back to Its Own Speed", "clip.own-speed"),
            ("Set Length and Pitch…", "clip.set-warp-selected"),
        ] {
            if offer::row_on(ui, label, verb) {
                out.push(Intent::act(verb));
            }
        }
    }

    /// The ways to stretch, the clip's own marked. The one that is chosen is that of
    /// the next clip as well.
    fn ways(&self, ui: &mut Ui, c: &AudioClip, out: &mut Vec<Intent>) {
        let kept = keeps_pitch(c, self.keep_pitch);
        let voice = c.algo == StretchAlgo::Voice;
        for (algo, on, name, does) in [
            (
                "spectral",
                kept && !voice,
                "Keep the Pitch",
                "longer or shorter, the same notes",
            ),
            (
                "voice",
                voice,
                "Keep the Pitch and the Voice",
                "sung higher or lower, the same singer",
            ),
            (
                "resample",
                !kept,
                "Like Tape",
                "slower is lower, faster is higher",
            ),
        ] {
            let row = ui.add(egui::Button::selectable(on, name).shortcut_text(does));
            crate::a11y::toggle(&row, name, on);
            if row.clicked() {
                out.push(match on {
                    true => Intent::cursor(Edit::KeepPitch(kept)),
                    false => {
                        Intent::act_with("clip.set-stretch-algo-selected", Value::Text(algo.into()))
                    }
                });
                ui.close();
            }
        }
    }

    /// The whole numbers of bars that are near.
    fn fits(&self, ui: &mut Ui, all: &Together, out: &mut Vec<Intent>) {
        const VERB: &str = "clip.fit-to-bars";
        let tempo = &self.doc.tempo;
        let (from, _) = all.span();
        for bars in bars_near(tempo, from, all.len()) {
            let len = MusicalTime(tempo.ticks_per_bar(from).0 * i64::from(bars));
            let label = match bars {
                1 => "Fit to 1 Bar".to_string(),
                n => format!("Fit to {n} Bars"),
            };
            if self.row_to(ui, all, len, &label, VERB) {
                out.push(Intent::act_with(VERB, Value::Number(f64::from(bars))));
            }
        }
        if offer::row_on(ui, "Fit to Bars…", VERB) {
            out.push(Intent::act(VERB));
        }
    }

    /// To the song's tempo: at once if the recording's name says what its own is, and
    /// always by typing it.
    fn tempo_rows(&self, ui: &mut Ui, all: &Together, out: &mut Vec<Intent>) {
        const VERB: &str = "clip.match-tempo";
        let tempo = &self.doc.tempo;
        let said = said_tempo(&name_of(&all.clips()[0].1));
        let said = said.and_then(|own| Some((own, all.len_at_tempo(tempo, own)?)));
        if let Some((own, len)) = said {
            let song = (tempo.bpm_at_tick(all.span().0) * 10.0).round() / 10.0;
            let label = format!("Match the Song's Tempo: {own} to {song} BPM");
            if self.row_to(ui, all, len, &label, VERB) {
                out.push(Intent::act_with(VERB, Value::Number(own)));
            }
        }
        if offer::row_on(ui, "Match the Song's Tempo…", VERB) {
            out.push(Intent::act(VERB));
        }
        for (label, verb) in [
            ("Match the Song's Tempo by Ear", "clip.match-tempo-heard"),
            ("Set the Song's Tempo from It", "clip.tempo-from-recording"),
        ] {
            if offer::row_on(ui, label, verb) {
                out.push(Intent::act(verb));
            }
        }
    }

    /// A row that has `all` last `len`, greyed with the reason on it if they cannot or do
    /// already. Whether it was pressed.
    fn row_to(
        &self,
        ui: &mut Ui,
        all: &Together,
        len: MusicalTime,
        label: &str,
        verb: &str,
    ) -> bool {
        let not = match all.within(&self.doc.tempo, End::Right, len) {
            (_, Some(limit)) => Some(limit.in_words()),
            _ if len == all.len() => Some("It lasts that long already"),
            _ => None,
        };
        offer::row_if(ui, not.is_none(), label, verb, not.unwrap_or_default())
    }
}

/// What a clip has become, in a sentence.
fn in_full(c: &AudioClip) -> String {
    let own = at_own_speed(c);
    let long = match own {
        true => "As long as it was recorded".to_string(),
        false => format!("{} as long as it was recorded", per_cent(c)),
    };
    match c.algo {
        StretchAlgo::Resample if own => long,
        StretchAlgo::Resample => format!(
            "{long}, {}",
            match c.read_rate() < 1.0 {
                true => "and lower, like tape",
                false => "and higher, like tape",
            }
        ),
        _ if c.pitch_semitones != 0.0 => format!("{long}, {}", way(c)),
        _ if own => long,
        _ => format!("{long}, at the same pitch"),
    }
}

/// Where a badge `w` points wide goes on a clip whose visible part is `face`: at its foot,
/// between the grips; in a row that has no room for it under the clip's name, at the right.
/// `None` where it would hide what the clip is.
fn badge_rect(face: Rect, w: f32) -> Option<Rect> {
    let size = vec2(w + 8.0, BADGE_H);
    if face.height() < MIN_BADGE_H {
        return None;
    }
    let low = face.height() < LABEL_H + BADGE_H + 4.0;
    let from = match face.height() >= MIN_GRIPS_H {
        true => SIDE_W + GAIN_W + GRIP.x + 6.0,
        false => SIDE_W + GAIN_W + 3.0,
    };
    let (room, at) = match low {
        // The name is before it, and how many takes there are at the very end.
        true => (
            3.0 * size.x,
            pos2(
                face.max.x - BESIDE - size.x,
                face.center().y - BADGE_H * 0.5,
            ),
        ),
        false => (
            size.x + 2.0 * BESIDE + 10.0,
            pos2(face.min.x + from, face.max.y - FOOT - BADGE_H),
        ),
    };
    (face.width() >= room).then(|| Rect::from_min_size(at, size))
}

/// The colours of a grip and of a badge, and what is written on it: `hot` under the
/// pointer and in the hand.
fn plate(hot: bool) -> (Color32, Color32) {
    let (void, text) = (theme::void(), theme::text());
    let light = |c: Color32| u32::from(c.r()) + u32::from(c.g()) + u32::from(c.b());
    match hot {
        // The colour of what is selected is a light one in either theme.
        true => (
            theme::selected(),
            if light(void) < light(text) {
                void
            } else {
                text
            },
        ),
        false => (void.gamma_multiply(0.85), text),
    }
}

/// A grip: a plate with an arrow to either side.
fn paint_grip(p: &egui::Painter, r: Rect, hot: bool) {
    let (plate, ink) = plate(hot);
    p.rect_filled(r, 3.0, plate);
    let ink = Stroke::new(1.5, ink);
    let (c, reach, head) = (r.center(), r.width() * 0.5 - 3.0, 2.5);
    p.line_segment([c - vec2(reach, 0.0), c + vec2(reach, 0.0)], ink);
    for side in [-1.0, 1.0] {
        let tip = c + vec2(side * reach, 0.0);
        for up in [-head, head] {
            p.line_segment([tip, tip + vec2(-side * head, up)], ink);
        }
    }
}

/// Where the end that is dragged is when the recording plays at its own speed: a dashed
/// line, whole when it is there.
fn paint_own(p: &egui::Painter, x: f32, face: Rect, there: bool) {
    if !p.clip_rect().x_range().contains(x) {
        return;
    }
    let ends = [pos2(x, face.min.y), pos2(x, face.max.y)];
    match there {
        true => {
            p.line_segment(ends, Stroke::new(2.0, theme::selected()));
        }
        false => {
            // On a line of the ground's colour, to be seen over a waveform.
            p.line_segment(ends, Stroke::new(3.0, theme::void().gamma_multiply(0.6)));
            let ink = Stroke::new(1.0, theme::text());
            p.extend(egui::Shape::dashed_line(&ends, ink, 4.0, 3.0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is at `x`, `dy` in a clip from 100 to 300, `h` high.
    fn at(x: f32, dy: f32, h: f32) -> Part {
        super::super::part_at(x, dy, 100.0, 300.0, 100.0, 300.0, 200.0, h)
    }

    #[test]
    fn the_ends_trim_from_top_to_foot_and_the_grips_are_beside_them() {
        for h in [44.0, 62.0, 200.0] {
            let foot = h - FOOT - GRIP.y * 0.5;
            assert_eq!(at(299.0, foot, h), Part::Edge(false));
            assert_eq!(at(101.0, foot, h), Part::Edge(true));
            assert_eq!(at(285.0, foot, h), Part::Stretch(End::Right));
            assert_eq!(at(124.0, foot, h), Part::Stretch(End::Left));
            // Over a grip is the clip, to be moved by.
            assert_eq!(at(285.0, h * 0.4, h), Part::Body);
            assert_eq!(at(200.0, foot, h), Part::Body);
        }
    }

    #[test]
    fn the_fades_and_the_gain_are_where_they_were() {
        let h = 62.0;
        assert_eq!(at(295.0, 3.0, h), Part::Fade(Side::Out));
        assert_eq!(at(103.0, 3.0, h), Part::Fade(Side::In));
        for dy in [20.0, 40.0, 58.0] {
            assert_eq!(at(109.0, dy, h), Part::Gain, "at {dy}");
        }
    }

    #[test]
    fn a_clip_too_narrow_or_too_low_for_grips_has_none() {
        assert_eq!(at(285.0, 36.0, 40.0), Part::Body);
        let narrow = |x| super::super::part_at(x, 50.0, 0.0, 60.0, 0.0, 60.0, 60.0, 62.0);
        let any = (0..60).any(|x| matches!(narrow(x as f32), Part::Stretch(_)));
        assert!(!any);
    }

    #[test]
    fn the_two_grips_of_the_narrowest_clip_that_has_them_are_apart() {
        let left = grip(End::Left, 0.0, MIN_GRIPS_W, 62.0);
        let right = grip(End::Right, 0.0, MIN_GRIPS_W, 62.0);
        assert!(right.min.x - left.max.x >= 8.0, "{left:?} {right:?}");
    }

    #[test]
    fn a_hundred_per_cent_is_said_of_nothing_else() {
        let said = |stretch: f64| {
            let of = applause_model::clip::AudioSource::Take(1);
            let len = MusicalTime::BEAT;
            let mut c = AudioClip::new(ClipId(1), of, MusicalTime::ZERO, len, 0);
            c.stretch = stretch;
            per_cent(&c)
        };
        assert_eq!(said(1.0), "100 %");
        assert_eq!(said(1.333), "133 %");
        assert_eq!(said(0.996), "99.6 %");
        assert_eq!(said(1.0002), "100.02 %");
        assert_eq!(said(10.0), "1000 %");
    }
}
