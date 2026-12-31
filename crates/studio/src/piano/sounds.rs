//! **The sounds of a sung note, in a strip under it**: consonants and vowels,
//! each where the voice has it and as wide as it lasts.
//!
//! Drag the edge of one and it is longer or shorter; press one for the others
//! it could be. The vowel that is held takes whatever is left of the note, so
//! its own edges are its neighbours'. What comes of either is written on the
//! note, in brackets after its syllable (`sing[S=200 IH1 NG]`), where it can be
//! read and typed as well.
//!
//! Where each sound is comes from the instrument itself, which was told of the
//! song and says how it will sing it ([`Desk::laid`]). So a consonant that has
//! no room to be as long as it was told is drawn as short as it will be.
//!
//! [`Desk::laid`]: applause_session::speech::Desk::laid

use std::collections::BTreeMap;
use std::sync::Arc;

use applause_edit::ops::marks;
use applause_model::document::Command;
use applause_model::note::MARK_MAX;
use applause_model::plugin::{BuiltinId, PluginRef};
use applause_session::speech::plan::{Cell, Laid};
use applause_session::speech::sounds::{self, Spelled};
use applause_session::speech::{Desk, Phoneme};
use applause_session::{singing, Session};

use super::*;
use crate::intent;

/// How tall a strip is, and the space between it and its note.
const H: f32 = 13.0;
const GAP: f32 = 1.0;
/// A note narrower than this is drawn without.
const LEAST_W: f32 = 24.0;
/// How near an edge takes hold of it, outside a sound and inside.
const GRIP: f32 = 3.0;
/// What a length is rounded to, in milliseconds.
const STEP: f32 = 5.0;
/// How long the second of two vowels is that were one.
const HALF: u16 = 120;
/// How many sounds go in a row of the menu.
const ROW: usize = 8;

/// What a track sings.
#[derive(Debug)]
pub struct Sung {
    /// In order of time.
    notes: Vec<Laid>,
    rate: u32,
}

/// The same for every track that was asked about, until the song is another.
#[derive(Default)]
pub(crate) struct Kept(BTreeMap<TrackId, (u64, u32, Option<Arc<Sung>>)>);

impl Kept {
    /// `None` for a track that does not sing.
    pub fn of(&mut self, session: &Session, track: TrackId) -> Option<Arc<Sung>> {
        let (now, rate) = (session.revision(), session.sample_rate() as u32);
        if let Some((at, r, sung)) = self.0.get(&track) {
            if (*at, *r) == (now, rate) {
                return sung.clone();
            }
        }
        let read = || {
            let doc = session.document();
            let i = doc.track(track)?.instrument.as_ref()?;
            if i.plugin != PluginRef::Builtin(BuiltinId::Speech) {
                return None;
            }
            let desk = session.desk(i.id)?.any()?.downcast_ref::<Desk>()?;
            let notes = desk.laid(&i.params, doc.tempo.bpm_at(0.0));
            (!notes.is_empty()).then(|| Arc::new(Sung { notes, rate }))
        };
        let sung = read();
        self.0.insert(track, (now, rate, sung.clone()));
        sung
    }
}

/// What was asked of a sound in its menu.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Do {
    Swap(Phoneme),
    Before(Phoneme),
    After(Phoneme),
    /// It is the one that is held.
    Hold,
    /// A vowel that moves is two that do not.
    Split,
    /// As long as it usually is.
    Usual,
    Remove,
    /// Whatever the letters say.
    Read,
}

fn sound(what: Phoneme) -> Spelled {
    Spelled {
        what,
        ..Spelled::NONE
    }
}

/// The sounds of a note after that, if it can still be sung.
fn done(was: &[Spelled], at: usize, what: Do) -> Option<Vec<Spelled>> {
    let mut all = was.to_vec();
    let here = *all.get(at)?;
    match what {
        Do::Swap(to) => {
            all[at].what = to;
            if to.is_vowel() != here.what.is_vowel() {
                all[at].stress = Default::default();
            }
        }
        Do::Before(new) => all.insert(at, sound(new)),
        Do::After(new) => all.insert(at + 1, sound(new)),
        Do::Hold => {
            sounds::lean(&mut all, at);
            all[at].told = None;
        }
        Do::Split => {
            let [a, b] = here.what.halves()?;
            all[at].what = a;
            all.insert(at + 1, sound(b));
            all[at + 1].told = Some(HALF);
            // The first is held if the two of them were.
            if sounds::held(was) == Some(at) {
                sounds::lean(&mut all, at);
            }
        }
        Do::Usual => all[at].told = None,
        Do::Remove => drop(all.remove(at)),
        Do::Read => return None,
    }
    // A syllable begins where the first of them now is.
    let begins = was[0].begins;
    all.iter_mut().for_each(|s| s.begins &= !begins);
    all.first_mut()?.begins |= begins;
    (all.len() <= sounds::MOST && sounds::held(&all).is_some()).then_some(all)
}

/// `mark` with these for its sounds. The word gives way to them where there is
/// not room for both, and `None` is for no room at all.
fn written(mark: &str, all: &[Spelled]) -> Option<String> {
    let whole = sounds::respell(mark, all);
    if whole.len() <= MARK_MAX {
        return Some(whole);
    }
    let bare = sounds::respell(singing::split(mark).1, all);
    (bare.len() <= MARK_MAX).then_some(bare)
}

/// What is written on a note as it is sung: with one of the instrument's words,
/// if it has none of its own.
fn mark_of(n: &Note, l: &Laid) -> String {
    let (text, how) = singing::split(&n.expression.mark);
    if !text.trim().is_empty() || l.word.is_empty() {
        return n.expression.mark.clone();
    }
    match how {
        "" => l.word.clone(),
        how => format!("{} {how}", singing::split(&l.word).0.trim()),
    }
}

/// A strip as it is on the screen.
struct Shown<'s> {
    laid: &'s Laid,
    clip: ClipId,
    note: &'s Note,
    /// Each sound and where it is.
    cells: Vec<(&'s Cell, Rect)>,
}

impl<'a> Roll<'a> {
    /// The switch beside the keyboard, for an instrument that sings.
    pub(super) fn sounds_switch(&mut self, ui: &mut Ui) {
        // Switched off, nobody has looked whether there are any.
        let sings = self.more.sung.is_some() || !self.tools.sounds;
        ui.add_space(6.0);
        ui.add_enabled_ui(sings, |ui| {
            ui.checkbox(&mut self.tools.sounds, "Sounds")
                .on_hover_text(
                    "The consonants and vowels of each note, in a strip under it: drag an edge \
                     for a longer or shorter one, and click one to change it",
                )
                .on_disabled_hover_text(
                    "The consonants and vowels of each note, once the instrument is set to sing \
                     and there are notes",
                );
        });
    }

    fn at_sample(&self, sample: i64, sung: &Sung) -> MusicalTime {
        let at = sample.max(0) as u64;
        self.doc.tempo.samples_to_ticks(at, sung.rate)
    }

    /// The strips that can be seen, each under its note, or over it if there is
    /// another in the way.
    fn strips<'s>(&self, canvas: Rect, parts: &'s [Part<'a>], sung: &'s Sung) -> Vec<Shown<'s>> {
        let vis = self.view.visible(canvas.width());
        let near = |n: &&(&Part, &Note)| self.view.spans(&vis, n.0.start + n.1.start, n.1.len);
        let mut notes: Vec<(&'s Part<'a>, &'s Note)> = each(parts).collect();
        notes.retain(|n| near(&n));
        let place = |part: &Part, n: &Note| {
            let at = part.start + n.start;
            (self.doc.tempo.ticks_to_samples(at, sung.rate), n.pitch)
        };
        let rects: Vec<Rect> = (notes.iter())
            .map(|(p, n)| self.note_rect(canvas, p.start + n.start, n.len, n.pitch))
            .collect();
        let by: std::collections::HashMap<(u64, u8), usize> = (notes.iter().enumerate())
            .map(|(k, (p, n))| (place(p, n), k))
            .collect();
        let x = |at: i64| canvas.min.x + self.view.x_of(self.at_sample(at, sung));
        let mut out: Vec<Shown> = Vec::new();
        // The lowest first of those that begin together.
        let mut keys: Vec<(u64, u8)> = by.keys().copied().collect();
        keys.sort_unstable();
        for key in keys {
            let k = by[&key];
            let from = sung.notes.partition_point(|l| l.at < key.0);
            let mut here = sung.notes[from..].iter().take_while(|l| l.at == key.0);
            let Some(laid) = here.find(|l| l.pitch == key.1) else {
                continue;
            };
            let r = rects[k];
            if x(laid.at as i64 + 1).max(r.min.x) > canvas.max.x || r.width() < LEAST_W {
                continue;
            }
            // A chord sings one syllable: it is under the lowest of them.
            let same = |s: &Shown| s.laid.at == laid.at && s.laid.sounds == laid.sounds;
            if out.iter().rev().take(16).any(same) {
                continue;
            }
            let last = by.get(&laid.last).map(|k| rects[*k]);
            let held = laid.cells.iter().position(|c| c.which == Some(laid.hold));
            let mut cells: Vec<(&Cell, Rect)> = Vec::new();
            for (c, after) in laid
                .cells
                .iter()
                .enumerate()
                .map(|(i, c)| (c, Some(i) > held))
            {
                // What ends the syllable is under the note that ends it.
                let Some(under) = (if after { last } else { Some(r) }) else {
                    break;
                };
                let (from, mut to) = (x(c.from), x(c.to));
                if c.which == Some(laid.hold) && laid.last != key {
                    to = to.min(r.max.x);
                }
                let row = |under: Rect, from: f32, to: f32| {
                    let y = under.max.y + GAP;
                    Rect::from_min_max(pos2(from, y), pos2(to.max(from), y + H))
                };
                cells.push((c, row(under, from, to)));
                // A vowel that is carried on is there again under the last note.
                if let Some(last) = last.filter(|_| c.which == Some(laid.hold) && laid.last != key)
                {
                    cells.push((c, row(last, last.min.x, x(c.to))));
                }
            }
            let covered = |cells: &[(&Cell, Rect)]| {
                rects
                    .iter()
                    .any(|n| cells.iter().any(|c| c.1.shrink(1.0).intersects(*n)))
            };
            if covered(&cells) {
                let up =
                    |r: &Rect, row: Rect| r.translate(vec2(0.0, -(row.height() + H + 2.0 * GAP)));
                let over: Vec<_> = cells.iter().map(|(c, at)| (*c, up(at, r))).collect();
                if !covered(&over) {
                    cells = over;
                }
            }
            let (part, note) = notes[k];
            out.push(Shown {
                laid,
                clip: part.clip,
                note,
                cells,
            });
        }
        out
    }

    /// Draw them, and do what is done to them.
    pub(super) fn sounds_under(
        &mut self,
        ui: &mut Ui,
        canvas: Rect,
        parts: &[Part<'a>],
    ) -> Vec<Intent> {
        let Some(sung) = self.more.sung.clone().filter(|_| self.tools.sounds) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        // The tools that draw, cut and paint do so through them.
        let hands = matches!(self.tools.tool, Tool::Cursor | Tool::Pencil) && self.gutter > 0.0;
        let strips = self.strips(canvas, parts, &sung);
        let p = ui.painter_at(canvas);
        for s in &strips {
            self.paint_strip(&p, s);
        }
        if !hands {
            return out;
        }
        for s in &strips {
            let base = ui.id().with(("roll-sound", s.clip, s.note.id));
            for (k, (c, r)) in s.cells.iter().enumerate() {
                let Some(which) = c.which else { continue };
                let r = r.intersect(canvas);
                if !r.is_positive() {
                    continue;
                }
                let resp = ui.interact(r, base.with(k), Sense::click());
                let name = pitch_of(s, c.what);
                crate::a11y::button(&resp, &name);
                if resp.hovered() {
                    p.rect_stroke(
                        r,
                        1.0,
                        Stroke::new(1.0, theme::text()),
                        egui::StrokeKind::Inside,
                    );
                }
                let resp = resp.on_hover_text(told_of(s.laid, c, which, sung.rate));
                let mut chosen = None;
                egui::Popup::menu(&resp)
                    .show(|ui| chosen = menu(ui, s.laid, which, &s.note.expression.mark));
                if let Some(what) = chosen {
                    out.extend(self.change(ui, s, which, what, &sung));
                }
            }
            // The edges are over the sounds on both sides of them.
            for (c, r) in &s.cells {
                let Some(which) = c.which.filter(|w| *w != s.laid.hold) else {
                    continue;
                };
                let left = s.laid.before || which > s.laid.hold;
                out.extend(self.edge(ui, canvas, s, (c, *r, which, left), &sung));
            }
        }
        out
    }

    fn paint_strip(&self, p: &egui::Painter, s: &Shown) {
        for (c, r) in &s.cells {
            if !p.clip_rect().intersects(*r) {
                continue;
            }
            let base = theme::clip_midi();
            let (fill, ink) = match c.which {
                Some(w) if w == s.laid.hold => (base, on(base)),
                Some(_) if c.what.is_vowel() => (base.gamma_multiply(0.7), on(base)),
                Some(_) => (theme::row_focus(), theme::text()),
                None => (theme::row(), theme::text_dim()),
            };
            p.rect_filled(*r, 1.0, theme::void());
            p.rect_filled(*r, 1.0, fill);
            let edge = Stroke::new(1.0, theme::void());
            p.rect_stroke(*r, 1.0, edge, egui::StrokeKind::Inside);
            let sound = c.which.and_then(|w| s.laid.sounds.get(w));
            // One that somebody has set the length of.
            if c.which != Some(s.laid.hold) && sound.is_some_and(|s| s.told.is_some()) {
                let foot = Rect::from_min_max(
                    pos2(r.min.x + 1.0, r.max.y - 2.5),
                    pos2(r.max.x - 1.0, r.max.y - 1.0),
                );
                p.rect_filled(foot, 0.0, theme::selected());
            }
            let name = if c.which.is_none() {
                "breath"
            } else {
                c.what.name()
            };
            let words = p.layout_no_wrap(name.into(), FontId::proportional(9.0), ink);
            if words.size().x + 1.0 <= r.width() {
                // Of a long vowel the name is where it begins.
                let x = (r.center().x - words.size().x * 0.5)
                    .min(r.min.x + 12.0)
                    .max(r.min.x + 0.5);
                p.galley(pos2(x, r.center().y - words.size().y * 0.5), words, ink);
            }
        }
    }

    /// The edge of a sound that is dragged for its length: the one that is
    /// further from the vowel that is held, for those on this side of the beat.
    fn edge(
        &mut self,
        ui: &Ui,
        canvas: Rect,
        s: &Shown,
        (c, r, which, left): (&Cell, Rect, usize, bool),
        sung: &Sung,
    ) -> Option<Intent> {
        let inside = GRIP.min(r.width() * 0.3);
        let x = if left {
            r.min.x..=r.min.x + inside
        } else {
            r.max.x - inside..=r.max.x
        };
        let mut at = Rect::from_x_y_ranges(x, r.y_range());
        match left {
            true => at.min.x -= GRIP,
            false => at.max.x += GRIP,
        }
        let at = at.intersect(canvas);
        if !at.is_positive() {
            return None;
        }
        let id = ui.id().with(("roll-sound-edge", s.clip, s.note.id, which));
        let resp = ui.interact(at, id, Sense::click_and_drag());
        let ms = |samples: i64| samples as f32 * 1000.0 / sung.rate as f32;
        crate::a11y::slider(
            &resp,
            format!("Length of {}", pitch_of(s, c.what)),
            f64::from(ms(c.to - c.from)),
        );
        if resp.hovered() || resp.dragged() {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
        // The end that stays where it is.
        let stays = id.with("stays");
        if resp.drag_started() {
            ui.data_mut(|d| d.insert_temp(stays, if left { c.to } else { c.from }));
        }
        let fixed: i64 = ui.data(|d| d.get_temp(stays)).unwrap_or_default();
        let resp = resp
            .on_hover_text("Drag to make it longer or shorter; double-click for its usual length");
        if resp.double_clicked() {
            return self.change(ui, s, which, Do::Usual, sung);
        }
        let mut wanted = 0;
        let done = intent::gesture(ui, &resp, id, |pos| {
            let tick = self.view.tick_at(pos.x - canvas.min.x);
            let here = self.doc.tempo.ticks_to_samples(tick, sung.rate) as i64;
            let long = if left { fixed - here } else { here - fixed };
            let told = (ms(long) / s.laid.scale.max(0.01) / STEP).round() * STEP;
            wanted = (told as i32).clamp(sounds::LEAST.into(), sounds::LONGEST.into()) as u16;
            let mut all = s.laid.sounds.clone();
            all[which].told = Some(wanted);
            self.write_sounds(s, &all, sung).unwrap_or_default()
        });
        if resp.dragged() {
            let pos = resp.interact_pointer_pos().unwrap_or(at.center());
            crate::auto::readout_at(ui, canvas, pos, &format!("{} {wanted} ms", c.what.name()));
        }
        done.filter(|i| !matches!(i, Intent::Command(c) | Intent::Amend(c) if c.is_empty()))
    }

    fn change(&self, ui: &Ui, s: &Shown, which: usize, what: Do, sung: &Sung) -> Option<Intent> {
        let cmds = match what {
            Do::Read => {
                let mark = &s.note.expression.mark;
                let read = sounds::as_read(mark)?;
                Some(self.write_all(s, &read))
            }
            what => self.write_sounds(s, &done(&s.laid.sounds, which, what)?, sung),
        };
        ui.ctx().request_repaint();
        cmds.filter(|c| !c.is_empty()).map(Intent::Command)
    }

    /// Write `all` on the note, and on those of its chord that sing the same.
    /// `None` if there is no room for it.
    fn write_sounds(&self, s: &Shown, all: &[Spelled], sung: &Sung) -> Option<Vec<Command>> {
        let mark = written(&mark_of(s.note, s.laid), all)?;
        let mut out = self.write_all(s, &mark);
        // One of the instrument's words that is written on its note is no longer
        // taken from them, and the notes after it would each sing the one
        // before. So they keep theirs.
        let own = !singing::split(&s.note.expression.mark).0.trim().is_empty();
        let word = |l: &&Laid| !l.word.is_empty();
        let mut words = sung.notes.iter().filter(word).map(|l| &l.word);
        let first = words.next();
        if own || s.laid.word.is_empty() || words.all(|w| Some(w) == first) {
            return Some(out);
        }
        let track = self.doc.track(self.target.track)?;
        for l in sung.notes.iter().filter(word).filter(|l| l.at >= s.laid.at) {
            for c in &track.clips {
                let at = |n: &&Note| {
                    let at = self
                        .doc
                        .tempo
                        .ticks_to_samples(c.start + n.start, sung.rate);
                    (at, n.pitch) == (l.at, l.pitch)
                };
                let mine = |n: &&Note| c.id == s.clip && n.start == s.note.start;
                let more = c.notes.iter().filter(|n| at(n) && !mine(n));
                out.extend(more.map(|n| set(track.id, c.id, n.id, mark_of(n, l))));
            }
        }
        Some(out)
    }

    fn write_all(&self, s: &Shown, mark: &str) -> Vec<Command> {
        let track = self.track_of(s.clip);
        let clip = self
            .doc
            .track(track)
            .and_then(|t| t.clips.iter().find(|c| c.id == s.clip));
        let same =
            |n: &&Note| n.start == s.note.start && n.expression.mark == s.note.expression.mark;
        let notes = clip.into_iter().flat_map(|c| &c.notes).filter(same);
        notes
            .map(|n| set(track, s.clip, n.id, mark.to_string()))
            .collect()
    }
}

/// What can be read on `fill`: the ink of the notes or that of the text,
/// whichever is less like it, in any theme.
fn on(fill: Color32) -> Color32 {
    let light =
        |c: Color32| 0.3 * f32::from(c.r()) + 0.59 * f32::from(c.g()) + 0.11 * f32::from(c.b());
    let far = |c: Color32| (light(c) - light(fill)).abs();
    let (a, b) = (theme::note_ink(), theme::text());
    if far(a) > far(b) {
        a
    } else {
        b
    }
}

fn set(track: TrackId, clip: ClipId, note: NoteId, mark: String) -> Command {
    NoteCommand::SetMark {
        track,
        clip,
        note,
        mark,
    }
    .into()
}

/// What a sound of a note is called, for whoever cannot see it.
fn pitch_of(s: &Shown, what: Phoneme) -> String {
    let word = marks::glance(&s.note.expression.mark);
    let on = ops::notes::pitch_name(s.note.pitch);
    match word.is_empty() || word.contains('[') {
        true => format!("{} on {on}", what.name()),
        false => format!("{} of {word} on {on}", what.name()),
    }
}

/// `AH as in cup`.
fn as_in(what: Phoneme) -> String {
    format!("{} as in {}", what.name(), what.like())
}

fn told_of(l: &Laid, c: &Cell, which: usize, rate: u32) -> String {
    let ms = (c.to - c.from) * 1000 / i64::from(rate.max(1));
    let held = match which == l.hold {
        true => ", held for as long as the note leaves it",
        false => "",
    };
    format!("{}: {ms} ms{held}. Click to change it", as_in(c.what))
}

/// The sounds to choose from, by kind, those of English first.
fn choose(ui: &mut Ui, now: Option<Phoneme>, fits: &dyn Fn(Phoneme) -> bool) -> Option<Phoneme> {
    use applause_session::speech::Kind;
    let mut chosen = None;
    let english = |p: &Phoneme| !p.sound().arpa.is_empty();
    let kinds: [(&str, fn(Kind) -> bool); 3] = [
        ("Vowels", |k| k == Kind::Vowel),
        ("Vowels that move", |k| k == Kind::Diphthong),
        ("Consonants", |k| {
            !matches!(k, Kind::Vowel | Kind::Diphthong | Kind::Pause)
        }),
    ];
    let mut group = |ui: &mut Ui, name: &str, all: Vec<Phoneme>| {
        ui.label(egui::RichText::new(name).small().color(theme::text_dim()));
        egui::Grid::new(name)
            .spacing(vec2(2.0, 2.0))
            .show(ui, |ui| {
                for row in all.chunks(ROW) {
                    for p in row {
                        let button = egui::Button::new(p.name())
                            .selected(now == Some(*p))
                            .min_size(vec2(34.0, 18.0));
                        let resp = ui.add_enabled(fits(*p), button);
                        if resp.on_hover_text(format!("As in {}", p.like())).clicked() {
                            chosen = Some(*p);
                        }
                    }
                    ui.end_row();
                }
            });
    };
    for (name, of) in kinds {
        let all = Phoneme::all().filter(|p| of(p.kind()) && english(p));
        group(ui, name, all.collect());
    }
    ui.menu_button("Other languages", |ui| {
        for (name, of) in kinds {
            let all: Vec<_> = Phoneme::all()
                .filter(|p| of(p.kind()) && !english(p))
                .collect();
            if !all.is_empty() {
                group(ui, name, all);
            }
        }
    });
    chosen
}

/// What can be done to one of them.
fn menu(ui: &mut Ui, l: &Laid, which: usize, mark: &str) -> Option<Do> {
    let all = &l.sounds;
    let here = all.get(which)?;
    let can = |what: Do| done(all, which, what).is_some();
    let mut chosen = None;
    ui.label(as_in(here.what));
    chosen = chosen.or(choose(ui, Some(here.what), &|p| can(Do::Swap(p))).map(Do::Swap));
    ui.separator();
    for (name, of) in [
        ("Add one before it", Do::Before as fn(_) -> _),
        ("Add one after it", Do::After),
    ] {
        ui.menu_button(name, |ui| {
            chosen = chosen.or(choose(ui, None, &|p| can(of(p))).map(of));
        });
    }
    let mut row = |ui: &mut Ui, on: bool, name: &str, tip: &str, what: Do| {
        let resp = ui
            .add_enabled(on, egui::Button::new(name))
            .on_hover_text(tip);
        if resp.clicked() {
            chosen = Some(what);
        }
    };
    if here.what.is_vowel() && which != l.hold {
        row(
            ui,
            true,
            "Hold this one",
            "This vowel lasts as long as the note does, and the others are short",
            Do::Hold,
        );
    }
    if here.what.halves().is_some() {
        let tip = "The two vowels it moves between, each to be set by itself";
        row(ui, true, "Split into two vowels", tip, Do::Split);
    }
    if which != l.hold {
        let tip = "As long as it is when nobody says";
        row(ui, here.told.is_some(), "Its usual length", tip, Do::Usual);
    }
    row(
        ui,
        can(Do::Remove),
        "Take it out",
        "The note is sung without it",
        Do::Remove,
    );
    if sounds::as_read(mark).is_some() {
        let tip = "Forget what was changed, and read the note's letters again";
        row(ui, true, "As the word is read", tip, Do::Read);
    }
    chosen
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(typed: &str) -> Vec<Spelled> {
        let mut out = vec![Spelled::NONE; sounds::MOST];
        let n = sounds::spell(typed, &mut out);
        out.truncate(n);
        out
    }

    fn after(typed: &str, at: usize, what: Do) -> Option<String> {
        done(&read(typed), at, what).map(|s| sounds::spelled_out(&s))
    }

    #[test]
    fn a_sound_is_changed_and_the_rest_stay() {
        let of = |typed, at, what| after(typed, at, what).unwrap();
        assert_eq!(of("S=200 AH1 N", 0, Do::Swap(Phoneme::SH)), "SH=200 AH1 N");
        assert_eq!(of("S AH1 N", 1, Do::Swap(Phoneme::IY)), "S IY1 N");
        assert_eq!(of("S AH1", 1, Do::After(Phoneme::T)), "S AH1 T");
        assert_eq!(of("AH1", 0, Do::Before(Phoneme::T)), "T AH1");
        assert_eq!(of("HH AY1", 1, Do::Split), "HH AA1 IH0=120");
        assert_eq!(of("HH AA1 IH0=120", 2, Do::Hold), "HH AA0 IH1");
        assert_eq!(of("S=200 AH1", 0, Do::Usual), "S AH1");
        assert_eq!(of("S AH1 N", 0, Do::Remove), "AH1 N");
    }

    #[test]
    fn a_note_is_never_left_with_nothing_to_hold() {
        assert_eq!(after("T AH1", 1, Do::Remove), None);
        assert_eq!(after("AH1", 0, Do::Remove), None);
        assert_eq!(after("T AH1", 1, Do::Swap(Phoneme::K)), None);
        // A hum can be held.
        assert!(after("M AH1", 1, Do::Remove).is_some());
    }

    #[test]
    fn the_word_gives_way_where_there_is_not_room_for_both() {
        let all = read("S=200 T=100 R=100 EH1 NG=100 K=100 TH=100 S=100");
        let mark = "strengths and strengths and strength /soft";
        let short = written(mark, &all).unwrap();
        assert!(
            short.starts_with('[') && short.ends_with("/soft"),
            "{short}"
        );
        assert_eq!(written("a", &read("AH1")).unwrap(), "a[AH1]");
        assert_eq!(written("", &vec![sound(Phoneme::S); 48]), None);
    }
}
