//! **Where a note is, in any tuning, and notes at exact ratios.**
//!
//! A note is on a key and may be off it by some cents, and a key sounds what the
//! song's tuning says. Held to ratios ([`Hold::Ratio`]), what is written or moved
//! goes by what it *sounds*: to the ratio nearest to the pointer, counted from the
//! lowest note that sounds there ([`tuned::lowest`]), which is outlined while the
//! ratios to go to are drawn beside the pointer.

use egui::{pos2, Align2, FontId, Pos2, Rect, Stroke, Ui};

use applause_edit::ops::notes::Group;
use applause_edit::ops::tonal::Hold;
use applause_edit::ops::tuned::{self, cents_said, hz_of, name_of, Exact};
use applause_model::ids::NoteId;
use applause_model::note::{Note, MOST_TUNE};
use applause_model::tuning::{self, place, Tuning};
use applause_session::{AuditionOwn, AuditionTunes};
use applause_time::MusicalTime;

use super::{At, Grab, Part, Placing, Roll};
use crate::intent::Intent;
use crate::pitch;
use crate::theme;

/// A key, and what a note on it is off it, in cents.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Put {
    pub key: u8,
    pub tune: f32,
}

impl From<u8> for Put {
    fn from(key: u8) -> Self {
        Self { key, tune: 0.0 }
    }
}

impl From<&Note> for Put {
    fn from(n: &Note) -> Self {
        Self {
            key: n.pitch,
            tune: n.expression.tune,
        }
    }
}

impl From<tuning::Spot> for Put {
    fn from(s: tuning::Spot) -> Self {
        Self {
            key: s.key,
            tune: s.cents,
        }
    }
}

impl Put {
    /// How many rows it is above its key's own.
    pub fn off(self) -> f32 {
        match self.tune == 0.0 {
            true => 0.0,
            false => pitch::off_row(self.key, self.sounds()),
        }
    }

    /// What it sounds, in the roll that is being drawn.
    pub fn sounds(self) -> f32 {
        pitch::sounds(self.key) + self.tune / 100.0
    }

    /// The rows it is on, the lower first: one, unless it is between two.
    pub fn rows(self) -> [u8; 2] {
        if self.tune == 0.0 {
            return [self.key; 2];
        }
        let off = self.off();
        let to = |by: f32| (f32::from(self.key) + by).clamp(0.0, f32::from(pitch::HIGHEST)) as u8;
        [to(off.floor()), to(off.ceil())]
    }

    /// What it is called: its key, and the cents it is off that.
    pub fn name(self) -> String {
        let key = pitch::name(self.key);
        match self.tune.round() {
            0.0 => key,
            by if by < 0.0 => format!("{key} −{}", -by),
            by => format!("{key} +{by}"),
        }
    }
}

/// Where a hand points up and down: at a key, and between two at what would be
/// between what those sound.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub(super) struct Aim {
    pub key: u8,
    pub sounds: f32,
}

/// How far a move takes the notes: along, and up by keys; or, to a ratio, by
/// exactly so many semitones of what they sound.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub(super) struct Going {
    pub dt: MusicalTime,
    pub dp: i32,
    pub by: Option<f64>,
}

/// A note others are at ratios to: where it is in the song, and what it sounds.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Lowest {
    at: MusicalTime,
    len: MusicalTime,
    put: Put,
    sounds: f64,
}

/// A note is moved to another ratio only once the hand has gone this far, in
/// points, so that one moved along stays where it is.
const LEAVES: f32 = 3.0;

/// The ratios drawn beside the pointer: how long a line is, and how near two of
/// their names may be.
const LINE: f32 = 26.0;
const APART: f32 = 9.5;

impl Going {
    pub fn is_nowhere(&self) -> bool {
        self.dt.0 == 0 && self.dp == 0 && self.by.is_none_or(|by| by == 0.0)
    }
}

impl At {
    pub(super) fn aim(&self) -> Aim {
        Aim {
            key: self.pitch,
            sounds: self.sounds,
        }
    }
}

impl<'a> Roll<'a> {
    /// What the keys of this roll's track sound, if they are not the ordinary
    /// ones.
    pub(super) fn tuning(&self) -> Option<&'a Tuning> {
        self.doc.tuning_of(self.target.track)
    }

    /// Whether the keys are twelve to the octave, or whatever they begin again
    /// at: what chords and keys are known for.
    pub(super) fn is_twelve(&self) -> bool {
        self.tuning().is_none_or(Tuning::is_twelve)
    }

    pub(super) fn by_ratio(&self) -> bool {
        self.hold() == Hold::Ratio
    }

    fn limit(&self) -> u32 {
        u32::from(self.tools.limit)
    }

    /// What a note at song time `at` is at a ratio to, not one of `but`: the
    /// lowest note of this roll that sounds there, or the last that did.
    pub(super) fn measured_from(&self, at: MusicalTime, but: &[NoteId]) -> Option<Lowest> {
        let t = self.doc.track(self.target.track)?;
        let open = t.clips.iter().filter(|c| c.id == self.target.clip || self.open.contains(&c.id));
        let c = open.filter(|c| c.start <= at && at < c.start + c.len).next_back()?;
        let notes = c.notes.iter().filter(|n| n.start < c.len);
        let (n, sounds) = tuned::lowest(notes, self.tuning(), at - c.start, but)?;
        Some(Lowest {
            at: c.start + n.start,
            len: n.len,
            put: n.into(),
            sounds,
        })
    }

    /// The ratio a hand at `aim` at song time `at` means.
    fn meant(&self, at: MusicalTime, aim: Aim, but: &[NoteId]) -> Option<(Lowest, Exact)> {
        let from = self.measured_from(at, but)?;
        Some((from, tuned::nearest(from.sounds, f64::from(aim.sounds), self.limit())?))
    }

    /// What a press at `aim` writes at song time `at`: the note, held to what
    /// notes are held to; or the chord on it, with chords on. Nothing on a key
    /// that is mapped to nothing.
    pub(super) fn written(&self, at: MusicalTime, aim: Aim) -> Vec<Put> {
        let (ground, tuning) = (self.ground(), self.tuning());
        let (stamp, chords) = (self.tools.stamp, self.tools.chords && !self.on_drums());
        if !self.by_ratio() && self.is_twelve() {
            if tuning::sounds(tuning, aim.key).is_none() {
                return Vec::new();
            }
            let root = ground.held(at, self.hold(), aim.key, -1);
            let all = match chords {
                true => stamp.pitches(root, ground.key(at)),
                false => vec![root],
            };
            return all.into_iter().map(Put::from).collect();
        }
        // By what it sounds. The chords are known on twelve keys, so a chord is
        // that of the nearest of those, and its notes as far from its root.
        let meant = self.by_ratio().then(|| self.meant(at, aim, &[])).flatten();
        let root = meant.map(|(_, exact)| exact.pitch).or_else(|| tuning::sounds(tuning, aim.key));
        let Some(root) = root else {
            return Vec::new();
        };
        let first = match meant {
            Some(_) => tuned::spot(tuning, root, None, &[]).map(Put::from),
            None => Some(Put::from(aim.key)),
        };
        if !chords {
            return Vec::from_iter(first);
        }
        let near = root.round().clamp(0.0, 127.0) as u8;
        let notes = stamp.pitches(near, ground.key(at)).into_iter().filter_map(|p| {
            let up = f64::from(p) - f64::from(near);
            match self.by_ratio() {
                _ if up == 0.0 => first,
                true => {
                    let exact = tuned::nearest(root, root + up, self.limit())?;
                    tuned::spot(tuning, exact.pitch, None, &[]).map(Put::from)
                }
                // On the key nearest to it, as the rest of the song is.
                false => place(tuning, root + up, &[], 100.0).map(|s| Put::from(s.key)),
            }
        });
        notes.collect()
    }

    /// How many semitones the selected notes go for the one that sounds `own` to
    /// be at the ratio nearest to where a hand that took it at `taken` has it.
    pub(super) fn to_ratio(
        &self,
        (own, taken): (Put, f32),
        at: &At,
        song: MusicalTime,
    ) -> Option<f64> {
        let h = self.state.pitch.key_h;
        let rows = pitch::off_row(0, at.sounds) - pitch::off_row(0, taken);
        if rows.abs() * h < LEAVES {
            return Some(0.0);
        }
        let own = tuning::sounds(self.tuning(), own.key)? + f64::from(own.tune) / 100.0;
        let aim = Aim {
            key: at.pitch,
            sounds: own as f32 + at.sounds - taken,
        };
        let (_, exact) = self.meant(song, aim, &self.moving())?;
        Some(exact.pitch - own)
    }

    /// The selected notes of this roll, which are not what those in hand are
    /// measured from.
    fn moving(&self) -> Vec<NoteId> {
        let clips = self.open.iter().chain([&self.target.clip]);
        let held = clips.filter_map(|c| self.sel.notes(*c));
        held.flat_map(|s| s.iter()).collect()
    }

    /// `n` where it sounds `by` semitones from what it does.
    pub(super) fn shifted(&self, n: &Note, by: f64, taken: &[u8]) -> Put {
        let own = (by == 0.0).then_some(n.pitch);
        let pitch = tuning::pitch(self.tuning(), n).map(|p| p + by);
        let spot = pitch.and_then(|p| tuned::spot(self.tuning(), p, own, taken));
        spot.map_or_else(|| n.into(), Put::from)
    }

    /// The groups with each note on the key it goes to, and as far off that as
    /// it is to be, for a move by `by` semitones and `dt`.
    pub(super) fn exactly(&self, mut groups: Vec<Group>, by: f64, dt: MusicalTime) -> Vec<Group> {
        let moving = self.moving();
        for g in &mut groups {
            let clip = self.doc.track(g.track).and_then(|t| t.clips.iter().find(|c| c.id == g.clip));
            let there = clip.map_or(&[][..], |c| &c.notes);
            for i in 0..g.notes.len() {
                let n = g.notes[i].clone();
                let over = |n: &Note| (n.start + dt, n.start + n.len + dt);
                let mut taken = tuned::taken(there.iter(), over(&n), n.expression.channel, &moving);
                let placed = g.notes[..i].iter();
                taken.extend(tuned::taken(placed, (n.start, n.start + n.len), n.expression.channel, &[]));
                let put = self.shifted(&n, by, &taken);
                g.notes[i].pitch = put.key;
                g.notes[i].expression.tune = put.tune.clamp(-MOST_TUNE, MOST_TUNE);
            }
        }
        groups
    }

    /// Where a note that sounds `pitch` is drawn.
    pub(super) fn sounding_rect(&self, canvas: Rect, at: MusicalTime, len: MusicalTime, pitch: f32) -> Rect {
        let r = self.note_rect(canvas, at, len, 60);
        let y = self.state.pitch.y_sounding(pitch, canvas.height()) - self.state.pitch.key_h * 0.5;
        r.translate(egui::vec2(0.0, canvas.min.y + y - r.min.y))
    }

    /// Whether any of a note is on one of the rows in view.
    pub(super) fn in_view(rows: &std::ops::RangeInclusive<u8>, n: &Note) -> bool {
        match n.expression.tune == 0.0 {
            true => rows.contains(&n.pitch),
            false => Put::from(n).rows().iter().any(|r| rows.contains(r)),
        }
    }

    /// Whether a note is at a height of the canvas, which is on the row of `key`.
    pub(super) fn is_at(&self, n: &Note, key: u8, y: f32, h: f32) -> bool {
        match n.expression.tune == 0.0 {
            true => n.pitch == key,
            false => {
                let key_h = self.state.pitch.key_h;
                let top = self.state.pitch.y_of(n.pitch, h) - Put::from(n).off() * key_h;
                (top..top + key_h).contains(&y)
            }
        }
    }

    /// What notes that are heard are off their keys, if any is, for the frame's
    /// declaration of them.
    pub(super) fn off_keys(all: &[Put]) -> Option<Intent> {
        let tunes = all.iter().map(|p| (p.key, p.tune / 100.0));
        all.iter().any(|p| p.tune != 0.0).then(|| {
            Intent::AuditionOwn(AuditionOwn {
                tunes: AuditionTunes::new(tunes),
                ..AuditionOwn::default()
            })
        })
    }

    /// The ratios there are to go to from song time `at`, with the one a hand at
    /// `p` means picked out, and the note they are counted from.
    pub(super) fn paint_ratios(
        &self,
        ui: &Ui,
        canvas: Rect,
        (at, aim, p): (MusicalTime, Aim, Pos2),
        but: &[NoteId],
    ) {
        let Some((from, meant)) = self.meant(at, aim, but) else {
            return;
        };
        let painter = ui.painter_at(canvas);
        let h = canvas.height();
        let ink = theme::selected();
        let of = self.note_rect(canvas, from.at, from.len, from.put);
        painter.rect_stroke(of, 1.0, Stroke::new(1.5, ink), egui::StrokeKind::Outside);

        let y_of = |e: &Exact| canvas.min.y + self.state.pitch.y_sounding(e.pitch as f32, h);
        let x = (canvas.min.x + self.view.x_of(at)).max(canvas.min.x + LINE + 30.0);
        let (low, high) = (self.state.pitch.sounding_at(h, h), self.state.pitch.sounding_at(0.0, h));
        let all = tuned::between(from.sounds, (f64::from(low), f64::from(high)), self.limit());
        // The names of those that matter most first: the one that is meant, and
        // then by how simple they are.
        let mut named: Vec<&Exact> = all.iter().collect();
        named.sort_by_key(|e| (e.ratio != meant.ratio, e.ratio.n.max(e.ratio.d)));
        let mut said: Vec<f32> = Vec::new();
        for e in named {
            let (y, here) = (y_of(e), e.ratio == meant.ratio);
            let line = match here {
                true => Stroke::new(1.5, ink),
                false => Stroke::new(1.0, theme::text_dim().gamma_multiply(0.7)),
            };
            let free = said.iter().all(|s| (s - y).abs() >= APART);
            let wide = if free { LINE } else { LINE * 0.4 };
            painter.line_segment([pos2(x - wide, y), pos2(x, y)], line);
            if !free {
                continue;
            }
            said.push(y);
            let ink = if here { ink } else { theme::text_dim() };
            let g = painter.layout_no_wrap(ratio_said(e), FontId::proportional(9.5), ink);
            let r = Align2::RIGHT_CENTER.anchor_size(pos2(x - LINE - 3.0, y), g.size());
            painter.rect_filled(r.expand2(egui::vec2(2.0, -1.0)), 2.0, theme::void().gamma_multiply(0.75));
            painter.galley(r.min, g, ink);
        }
        let put = tuned::spot(self.tuning(), meant.pitch, None, &[]).map(Put::from);
        let said = format!(
            "{} from {}   {:.1} cents   {}",
            ratio_said(&meant),
            from.put.name(),
            meant.ratio.cents(),
            put.map(Put::name).unwrap_or_default(),
        );
        crate::auto::readout_at(ui, canvas, p, &said);
    }

    /// That for a gesture that is under way.
    pub(super) fn show_ratios(
        &self,
        ui: &Ui,
        canvas: Rect,
        grab: Grab,
        at: At,
        parts: &[Part],
        p: Pos2,
    ) {
        if !self.by_ratio() {
            return;
        }
        let (from, aim, but) = match grab {
            Grab::Draw { from, aim, .. } => (from, aim, Vec::new()),
            Grab::Place { len, lo, hi, .. } => (self.placed(at.raw, len, lo, hi).0, at.aim(), Vec::new()),
            Grab::Repeat { .. } => (self.snap.floor(at.raw), at.aim(), Vec::new()),
            Grab::Move {
                start,
                own: Some(own),
                ..
            } => match self.place(grab, at, false, parts) {
                Some(Placing::Move { to, .. }) if to.by.is_some() => {
                    let sounds = own.sounds() + to.by.unwrap_or(0.0) as f32;
                    let aim = Aim { key: own.key, sounds };
                    (start + to.dt, aim, self.moving())
                }
                _ => return,
            },
            _ => return,
        };
        self.paint_ratios(ui, canvas, (from, aim, p), &but);
    }

    /// What a note sounds, where its key does not say it all: how far off that it
    /// is, its frequency, and what it is from the lowest note of its chord.
    pub(super) fn describe_pitch(&self, part: &Part, n: &Note) -> Option<String> {
        let tuning = self.tuning();
        let near = |m: &&Note| m.start < n.start + n.len && m.start + m.len > n.start;
        let off = || part.notes.iter().filter(near).any(|m| m.expression.tune != 0.0);
        if tuning.is_none() && !self.by_ratio() && !off() {
            return None;
        }
        let Some(pitch) = tuning::pitch(tuning, n) else {
            return Some("Silent: nothing is mapped to this key".into());
        };
        let mut said = format!("{:.2} Hz", hz_of(pitch));
        if n.expression.tune != 0.0 {
            said = format!("{:+.1} cents off its key   {said}", n.expression.tune);
        }
        if let Some(cents) = tuned::from_lowest(part.notes.iter(), tuning, n) {
            said += &match name_of(cents) {
                Some(r) => format!("   {}/{} from the lowest note", r.n, r.d),
                None => format!("   {} from the lowest note", cents_said(cents)),
            };
        }
        Some(said)
    }
}

fn ratio_said(e: &Exact) -> String {
    format!("{}/{}", e.ratio.n, e.ratio.d)
}
