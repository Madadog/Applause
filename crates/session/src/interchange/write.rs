//! **The song as a `project.xml`.**
//!
//! What another program can play goes out to be changed there: notes, plain pieces of
//! recordings, the mixer and its automation, and plugins that are not this program's own.
//! What only this one can play goes out as the sound of it. A track with such an instrument
//! or effect is a recording of what it plays, and beside it, muted, what it plays it from;
//! a clip that is stretched, turned round or has a line drawn on it is a recording of what
//! is heard of it.

use std::collections::BTreeMap;

use applause_model::automation::{AutomationLane, AutomationTarget, Message};
use applause_model::clip::{AudioClip, AudioSource, Clip};
use applause_model::curve::{shape, Breakpoint, Interp};
use applause_model::ids::{ClipId, ProcessorId, TrackId};
use applause_model::note::{ExprPoint, Note};
use applause_model::plugin::PluginInstance;
use applause_model::routing::Route;
use applause_model::track::{Track, TrackKind};
use applause_model::Document;
use applause_plugin::PluginRef;
use applause_time::MusicalTime;

use super::xml::Writer;

/// A recording in the archive.
#[derive(Clone, Debug, PartialEq)]
pub struct Media {
    pub path: String,
    pub channels: usize,
    pub rate: u32,
    pub seconds: f64,
}

/// What the song needs besides what its document says.
#[derive(Default)]
pub struct Plan {
    /// The rate the document counts places in recordings at.
    pub rate: u32,
    /// What each track of [`to_print`] plays, from the beginning of the song.
    pub printed: BTreeMap<TrackId, Media>,
    /// The recordings that are there as they are.
    pub files: Vec<(AudioSource, Media)>,
    /// What is heard of each clip that is not [plain](is_plain).
    pub heard: BTreeMap<ClipId, Media>,
    /// Where the state of each plugin is, and what it is called.
    pub plugins: BTreeMap<ProcessorId, (Option<String>, String)>,
}

/// Whether another program could have this plugin.
pub fn goes_along(plugin: &PluginRef) -> bool {
    matches!(plugin, PluginRef::Clap { .. } | PluginRef::Vst3 { .. })
}

/// The tracks that go.
pub fn rows(doc: &Document) -> impl Iterator<Item = &Track> {
    doc.tracks.iter().filter(|t| t.in_song())
}

/// Whether other tracks come together in this one.
fn is_fed(doc: &Document, t: &Track) -> bool {
    rows(doc).any(|o| o.route == Route::Track(t.id) || o.sends.iter().any(|s| s.dest == t.id))
}

/// Whether this track has to be played to somebody who has another program, and can be:
/// what others are mixed into goes on being mixed there, without the effects that stay here.
pub fn to_print(doc: &Document, t: &Track) -> bool {
    let chain = || t.instrument.iter().chain(&t.fx).filter(|p| !p.bypass);
    let stays = chain().any(|p| !goes_along(&p.plugin));
    let split_up = t.hears.is_some() || rows(doc).any(|o| o.hears.is_some_and(|h| h.track == t.id));
    let trimmed = t.input_trim_db != 0.0 || t.polarity;
    (stays || split_up || trimmed) && !is_fed(doc, t)
}

/// Whether a clip is a piece of its recording as it is.
pub fn is_plain(c: &AudioClip) -> bool {
    !c.reversed
        && (c.read_rate() - 1.0).abs() < 1e-9
        && c.pitch_semitones == 0.0
        && c.timing.is_plain()
        && c.levels.is_empty()
        && c.gain_db == 0.0
        && c.offset_samples >= 0
}

/// What of the song does not go along, in words.
pub fn stays_here(doc: &Document) -> Vec<String> {
    let listed = |which: &dyn Fn(&Track) -> bool| -> Vec<&str> {
        let all = rows(doc).chain([&doc.master.strip]);
        all.filter(|t| which(t)).map(|t| t.name.as_str()).collect()
    };
    let ours = |t: &Track| {
        let printed = !t.id.is_master() && to_print(doc, t);
        !printed && t.fx.iter().any(|p| !p.bypass && !goes_along(&p.plugin))
    };
    let shaped = |t: &Track| !t.shelves.is_flat() || t.width != 1.0;
    let keyed = |t: &Track| {
        !to_print(doc, t) && t.fx.iter().any(|p| !p.bypass && p.sidechain.is_some())
    };
    let mut out = Vec::new();
    for (what, which) in [
        ("the effects on", listed(&ours)),
        ("the shelves and the width of", listed(&shaped)),
        ("the side-chains on", listed(&keyed)),
    ] {
        match &which[..] {
            [] => {}
            [one] => out.push(format!("{what} {one}")),
            [one, other] => out.push(format!("{what} {one} and {other}")),
            [one, rest @ ..] => out.push(format!("{what} {one} and {} more", rest.len())),
        }
    }
    out
}

type With = Vec<(&'static str, String)>;

/// A number, as short as it can be said.
fn said(x: f64) -> String {
    format!("{}", (x * 1e9).round() / 1e9)
}

fn beats(t: MusicalTime) -> String {
    said(t.beats())
}

/// A level in decibels as the factor a fader there has it. Nothing at the bottom.
fn factor(db: f64) -> f64 {
    match db <= applause_model::automation::GAIN_OFF {
        true => 0.0,
        false => 10f64.powf(db / 20.0),
    }
}

/// One line of a track: itself, or what it is played from, which is there to be used and is
/// muted.
#[derive(Clone, Copy, PartialEq)]
enum Row {
    Itself,
    From,
}

impl Row {
    fn id(self, what: &str, t: TrackId) -> String {
        let t = if t.is_master() { "master".to_string() } else { t.get().to_string() };
        format!("{what}-{t}{}", if self == Row::From { "-from" } else { "" })
    }
}

struct Song<'a> {
    doc: &'a Document,
    plan: &'a Plan,
    w: Writer,
}

/// The whole of it.
pub fn project(doc: &Document, plan: &Plan) -> String {
    let mut song = Song { doc, plan, w: Writer::new() };
    song.all();
    song.w.done()
}

/// What goes beside it: what the song is called.
pub fn metadata(title: &str, words: &str) -> String {
    let mut w = Writer::new();
    w.open("MetaData", &[]);
    w.words("Title", title);
    if !words.trim().is_empty() {
        w.words("Comment", words);
    }
    w.shut();
    w.done()
}

impl Song<'_> {
    fn all(&mut self) {
        let doc = self.doc;
        let version = env!("CARGO_PKG_VERSION").to_string();
        self.w.open("Project", &[("version", "1.0".into())]);
        self.w.leaf("Application", &[("name", "Applause".into()), ("version", version)]);
        let first = &doc.tempo.segments()[0];
        self.w.open("Transport", &[]);
        self.real("Tempo", "tempo", "bpm", (20.0, 999.0), first.bpm);
        let meter = [
            ("denominator", first.denom.to_string()),
            ("numerator", first.numer.to_string()),
            ("id", "meter".into()),
        ];
        self.w.leaf("TimeSignature", &meter);
        self.w.shut();
        self.w.open("Structure", &[]);
        for t in rows(doc) {
            for row in self.lines_of(t) {
                self.track(t, row);
            }
        }
        self.track(&doc.master.strip, Row::Itself);
        self.w.shut();
        self.w.open("Arrangement", &[("id", "arrangement".into())]);
        self.w.open("Lanes", &[("timeUnit", "beats".into()), ("id", "lanes".into())]);
        for t in rows(doc) {
            for row in self.lines_of(t) {
                self.content(t, row);
            }
        }
        self.content(&doc.master.strip, Row::Itself);
        self.w.shut();
        self.markers();
        self.tempo();
        self.w.shut();
        self.w.shut();
    }

    /// The lines a track has there. One that plays both notes and recordings has both, and
    /// one that is played to them has what it is played from.
    fn lines_of(&self, t: &Track) -> Vec<Row> {
        let has = !t.clips.is_empty() || !t.audio_clips.is_empty();
        let both = !t.clips.is_empty() && !t.audio_clips.is_empty();
        match self.plan.printed.contains_key(&t.id) {
            true if has => vec![Row::Itself, Row::From],
            false if both => vec![Row::Itself, Row::From],
            _ => vec![Row::Itself],
        }
    }

    /// Whether this line has the track's notes; then whether it has its recordings.
    fn has(&self, t: &Track, row: Row) -> (bool, bool) {
        let printed = self.plan.printed.contains_key(&t.id);
        match (printed, row) {
            (true, Row::Itself) => (false, false),
            (true, Row::From) => (!t.clips.is_empty(), t.clips.is_empty()),
            // Notes and recordings on one track, and the recordings on a line of their own.
            (false, Row::Itself) => {
                let notes = t.kind == TrackKind::Midi || !t.clips.is_empty();
                (notes, t.clips.is_empty())
            }
            (false, Row::From) => (false, true),
        }
    }

    /// Whether this line is muted whatever the track is, being there beside the sound of it.
    fn is_beside(&self, t: &Track, row: Row) -> bool {
        row == Row::From && self.plan.printed.contains_key(&t.id)
    }

    fn real(&mut self, what: &str, id: &str, unit: &str, (min, max): (f64, f64), value: f64) {
        let name = match what {
            "Volume" | "Pan" | "Tempo" => what,
            _ => "Value",
        };
        self.w.leaf(
            what,
            &[
                ("max", said(max)),
                ("min", said(min)),
                ("unit", unit.into()),
                ("value", said(value)),
                ("id", id.into()),
                ("name", name.into()),
            ],
        );
    }

    fn switch(&mut self, what: &str, id: &str, name: &str, on: bool) {
        let with = [("value", on.to_string()), ("id", id.into()), ("name", name.into())];
        self.w.leaf(what, &with);
    }

    fn track(&mut self, t: &Track, row: Row) {
        let (notes, sound) = self.has(t, row);
        let master = t.id.is_master();
        let beside = self.is_beside(t, row);
        let holds = match (notes, master) {
            (true, _) => "notes",
            (_, true) => "audio notes",
            _ => "audio",
        };
        let name = match (row, beside, sound) {
            (Row::Itself, ..) => t.name.clone(),
            (_, true, false) => format!("{} (notes)", t.name),
            (_, true, true) => format!("{} (without effects)", t.name),
            _ => format!("{} (audio)", t.name),
        };
        let mut with: With = vec![
            ("contentType", holds.into()),
            ("loaded", "true".into()),
            ("id", row.id("track", t.id)),
            ("name", name),
        ];
        with.extend(t.colour.map(|c| ("color", c.hex())));
        self.w.open("Track", &with);

        let returns = rows(self.doc).any(|o| o.sends.iter().any(|s| s.dest == t.id));
        let role = match (master, t.kind, returns) {
            (true, ..) => "master",
            (_, TrackKind::Bus, true) => "effect",
            (_, TrackKind::Bus, false) if is_fed(self.doc, t) => "submix",
            _ => "regular",
        };
        let mut with: With = vec![("audioChannels", "2".into())];
        if !master {
            let to = match t.route {
                Route::Track(to) if self.goes(to) => to,
                _ => TrackId::MASTER,
            };
            with.push(("destination", Row::Itself.id("channel", to)));
        }
        with.push(("role", role.into()));
        with.push(("solo", (t.solo && !beside).to_string()));
        with.push(("id", row.id("channel", t.id)));
        self.w.open("Channel", &with);
        self.devices(t, row);
        self.switch("Mute", &row.id("mute", t.id), "Mute", t.mute || beside);
        let pan = (f64::from(t.pan) + 1.0) / 2.0;
        self.real("Pan", &row.id("pan", t.id), "normalized", (0.0, 1.0), pan);
        let sends: Vec<_> = t.sends.iter().filter(|s| self.goes(s.dest) && !beside).collect();
        if !sends.is_empty() {
            self.w.open("Sends", &[]);
            for s in sends {
                let id = format!("{}-to-{}", row.id("send", t.id), s.dest.get());
                let kind = if s.pre { "pre" } else { "post" };
                let to = Row::Itself.id("channel", s.dest);
                let with = [("destination", to), ("type", kind.into()), ("id", id.clone())];
                self.w.open("Send", &with);
                let level = factor(s.level_db.into());
                self.real("Volume", &format!("{id}-level"), "linear", (0.0, 2.0), level);
                self.w.shut();
            }
            self.w.shut();
        }
        // A fader that moves others is not known there: what it does is in theirs.
        let vca = t.vca.and_then(|v| self.doc.track(v)).map_or(0.0, |v| v.gain_db);
        let level = factor(f64::from(t.gain_db)) * factor(f64::from(vca));
        self.real("Volume", &row.id("volume", t.id), "linear", (0.0, 2.0), level);
        self.w.shut();
        self.w.shut();
    }

    fn goes(&self, t: TrackId) -> bool {
        self.doc.track(t).is_some_and(|t| t.in_song() && !t.id.is_master())
    }

    /// The plugins this line has. Recordings that are beside the notes of a track go past
    /// its instrument and through its effects, as they do here.
    fn chain<'t>(&self, t: &'t Track, row: Row) -> Vec<(&'t PluginInstance, bool)> {
        if row == Row::Itself && self.plan.printed.contains_key(&t.id) {
            return Vec::new();
        }
        let notes = self.has(t, row).0;
        let instrument = t.instrument.iter().filter(|_| notes).map(|p| (p, true));
        let all = instrument.chain(t.fx.iter().map(|p| (p, false)));
        all.filter(|(p, _)| goes_along(&p.plugin)).collect()
    }

    fn devices(&mut self, t: &Track, row: Row) {
        let chain = self.chain(t, row);
        if chain.is_empty() {
            return;
        }
        self.w.open("Devices", &[]);
        for (p, plays) in chain {
            let (kind, id) = match &p.plugin {
                PluginRef::Clap { id, .. } => ("ClapPlugin", id.clone()),
                PluginRef::Vst3 { uid, .. } => ("Vst3Plugin", uid.to_uppercase()),
                _ => continue,
            };
            let (state, name) = self.plan.plugins.get(&p.id).cloned().unwrap_or_default();
            let name = if name.is_empty() { id.clone() } else { name };
            let role = if plays { "instrument" } else { "audioFX" };
            self.w.open(
                kind,
                &[
                    ("deviceID", id),
                    ("deviceName", name.clone()),
                    ("deviceRole", role.into()),
                    ("loaded", "true".into()),
                    ("id", device(p.id, row)),
                    ("name", name),
                ],
            );
            // Those that are automated: the others are in its state.
            self.w.open("Parameters", &[]);
            for l in t.lanes.iter().filter(|l| l.drives()) {
                let AutomationTarget::PluginParam { processor, param } = l.target else {
                    continue;
                };
                if processor == p.id {
                    let (min, max) = l.range();
                    self.w.leaf(
                        "RealParameter",
                        &[
                            ("max", said(max)),
                            ("min", said(min)),
                            ("unit", "linear".into()),
                            ("value", said(l.value_at(MusicalTime::ZERO).unwrap_or(l.default))),
                            // The number is unsigned here and signed in the file.
                            ("parameterID", (param as i32).to_string()),
                            ("id", format!("{}-{param}", device(p.id, row))),
                        ],
                    );
                }
            }
            self.w.shut();
            let on = format!("{}-on", device(p.id, row));
            self.switch("Enabled", &on, "On/Off", !p.bypass);
            if let Some(path) = state {
                self.w.leaf("State", &[("path", path)]);
            }
            self.w.shut();
        }
        self.w.shut();
    }

    /// What is on the timeline of one line.
    fn content(&mut self, t: &Track, row: Row) {
        let with = [("track", row.id("track", t.id)), ("id", row.id("timeline", t.id))];
        self.w.open("Lanes", &with);
        let (notes, sound) = self.has(t, row);
        let printed = self.plan.printed.get(&t.id).filter(|_| row == Row::Itself);
        self.w.open("Clips", &[("id", row.id("clips", t.id))]);
        if let Some(media) = printed {
            let end = MusicalTime::from_beats(self.doc.tempo.beat_at_seconds(media.seconds));
            self.piece(&t.name, (MusicalTime::ZERO, end), (0.0, [MusicalTime::ZERO; 2]), true, media);
        }
        if notes {
            self.midi(t);
        }
        if sound {
            self.audio(t);
        }
        self.w.shut();
        for lane in t.lanes.iter().filter(|l| l.drives()) {
            self.lane(t, row, lane);
        }
        self.w.shut();
    }

    fn midi(&mut self, t: &Track) {
        let clips: Vec<&Clip> = t.clips.iter().filter(|c| c.len > MusicalTime::ZERO).collect();
        for (i, c) in clips.iter().enumerate() {
            let end = c.start + c.len;
            let above = clips[i + 1..].iter().filter(|o| !o.muted && !c.muted);
            let above = above.map(|o| (o.start, o.start + o.len));
            let hushed = &t.hushed;
            for (from, to) in crate::compile::uncovered((c.start, end), above) {
                let mut with: With = vec![
                    ("time", beats(from)),
                    ("duration", beats(to - from)),
                    ("playStart", "0".into()),
                ];
                with.extend(c.name.clone().map(|n| ("name", n)));
                with.extend(c.muted.then(|| ("enable", "false".into())));
                self.w.open("Clip", &with);
                self.w.open("Notes", &[]);
                let whole = (from, to) == (c.start, end);
                for n in c.notes.iter().filter(|n| !n.expression.muted && !hushed.contains(&n.pitch)) {
                    let (start, stop) = (c.start + n.start, c.start + n.start + n.len);
                    // What a whole clip has past its end is still to be had there.
                    let cut = match whole {
                        true => (start.max(from), stop),
                        false => (start.max(from), stop.min(to)),
                    };
                    if cut.0 < cut.1 {
                        self.note(n, cut.0 - from, cut.1 - cut.0, cut.0 - start);
                    }
                }
                self.w.shut();
                self.w.shut();
            }
        }
    }

    /// A note at `at` of its clip, `skipped` of its beginning being cut off.
    fn note(&mut self, n: &Note, at: MusicalTime, len: MusicalTime, skipped: MusicalTime) {
        let e = &n.expression;
        let with = [
            ("time", beats(at)),
            ("duration", beats(len)),
            ("channel", e.channel.to_string()),
            ("key", n.pitch.to_string()),
            ("vel", said(n.velocity.into())),
            ("rel", said(e.release.into())),
        ];
        let curves = [
            (&e.pitch, "transpose", "semitones"),
            (&e.modulation, "timbre", "normalized"),
            (&e.pressure, "pressure", "normalized"),
        ];
        let curves: Vec<_> = curves.into_iter().filter(|c| !c.0.is_empty()).collect();
        if curves.is_empty() {
            return self.w.leaf("Note", &with);
        }
        self.w.open("Note", &with);
        self.w.open("Lanes", &[]);
        for (points, what, unit) in curves {
            let point = |p: &ExprPoint| {
                let bent = Breakpoint::new(p.at - skipped, p.value.into(), p.join.interp);
                bent.bent(p.join.tension.into())
            };
            let points: Vec<_> = points.iter().map(point).collect();
            self.points(&[("expression", what.into())], unit, &points, |x| x);
        }
        self.w.shut();
        self.w.shut();
    }

    fn audio(&mut self, t: &Track) {
        let clips: Vec<&AudioClip> =
            t.audio_clips.iter().filter(|c| c.len > MusicalTime::ZERO).collect();
        for (i, c) in clips.iter().enumerate() {
            let heard = self.plan.heard.get(&c.id);
            let file = || self.plan.files.iter().find(|f| f.0 == c.source).map(|f| &f.1);
            let Some(media) = heard.or_else(file).cloned() else {
                continue;
            };
            let end = c.start + c.len;
            let skip = match heard {
                Some(_) => 0.0,
                None => c.offset_samples as f64 / f64::from(self.plan.rate.max(1)),
            };
            let above = clips[i + 1..].iter().filter(|o| !o.muted && !c.muted);
            let above = above.filter(|o| !crossfaded(c, o)).map(|o| (o.start, o.start + o.len));
            for (from, to) in crate::compile::uncovered((c.start, end), above) {
                let seconds = |t| self.doc.tempo.seconds_at(t);
                let fades = [
                    if from == c.start { c.fade_in } else { MusicalTime::ZERO },
                    if to == end { c.fade_out } else { MusicalTime::ZERO },
                ];
                let read = skip + seconds(from) - seconds(c.start);
                let name = c.name.clone().unwrap_or_else(|| match &c.source {
                    AudioSource::File(path) => {
                        path.file_stem().map_or_else(String::new, |s| s.to_string_lossy().into())
                    }
                    AudioSource::Take(_) => t.name.clone(),
                });
                self.piece(&name, (from, to), (read, fades), !c.muted, &media);
            }
        }
    }

    /// A piece of a recording from `from` to `to` of the song, which begins `read` seconds
    /// into it.
    fn piece(
        &mut self,
        name: &str,
        (from, to): (MusicalTime, MusicalTime),
        (read, fades): (f64, [MusicalTime; 2]),
        on: bool,
        media: &Media,
    ) {
        let mut with: With = vec![
            ("time", beats(from)),
            ("duration", beats(to - from)),
            ("contentTimeUnit", "seconds".into()),
            ("playStart", said(read)),
            ("fadeTimeUnit", "beats".into()),
            ("fadeInTime", beats(fades[0])),
            ("fadeOutTime", beats(fades[1])),
            ("name", name.into()),
        ];
        with.extend((!on).then(|| ("enable", "false".into())));
        self.w.open("Clip", &with);
        self.w.open(
            "Audio",
            &[
                ("algorithm", "raw".into()),
                ("channels", media.channels.to_string()),
                ("sampleRate", media.rate.to_string()),
                ("duration", said(media.seconds)),
            ],
        );
        self.w.leaf("File", &[("path", media.path.clone())]);
        self.w.shut();
        self.w.shut();
    }

    fn lane(&mut self, t: &Track, row: Row, lane: &AutomationLane) {
        let (notes, _) = self.has(t, row);
        let to = |id: String| [("parameter", id)];
        let points = lane.curve.points();
        let beside = self.is_beside(t, row);
        let vca = t.vca.and_then(|v| self.doc.track(v)).map_or(0.0, |v| v.gain_db);
        match lane.target {
            AutomationTarget::TrackGain if !beside => {
                let id = to(row.id("volume", t.id));
                self.points(&id, "linear", points, |db| factor(db) * factor(vca.into()));
            }
            AutomationTarget::TrackPan if !beside => {
                self.points(&to(row.id("pan", t.id)), "normalized", points, |x| (x + 1.0) / 2.0);
            }
            AutomationTarget::TrackMute if !beside => {
                self.switches(&to(row.id("mute", t.id)), points, |x| x >= 0.5);
            }
            AutomationTarget::SendLevel { dest } if !beside && self.goes(dest) => {
                if t.sends.iter().any(|s| s.dest == dest) {
                    let id = format!("{}-to-{}-level", row.id("send", t.id), dest.get());
                    self.points(&to(id), "linear", points, |db| match db {
                        db if db <= applause_model::automation::GAIN_MIN => 0.0,
                        db => factor(db),
                    });
                }
            }
            AutomationTarget::PluginParam { processor, param } => {
                if self.chain(t, row).iter().any(|(p, _)| p.id == processor) {
                    let id = format!("{}-{param}", device(processor, row));
                    self.points(&to(id), "linear", points, |x| x);
                }
            }
            AutomationTarget::PluginBypass { processor } => {
                if self.chain(t, row).iter().any(|(p, _)| p.id == processor) {
                    self.switches(&to(format!("{}-on", device(processor, row))), points, |x| x < 0.5);
                }
            }
            target => {
                if let Some((message, channel)) = target.midi().filter(|_| notes) {
                    let on = ("channel", channel.unwrap_or(0).to_string());
                    let what = |x: &str| ("expression", x.to_string());
                    let (to, whole): (With, f64) = match message {
                        Message::Cc { controller } => {
                            let number = ("controller", controller.to_string());
                            (vec![what("channelController"), on, number], 127.0)
                        }
                        Message::Aftertouch => (vec![what("channelPressure"), on], 127.0),
                        Message::PitchBend => (vec![what("pitchBend"), on], 16_383.0),
                        Message::Program => (vec![what("programChange"), on], 127.0),
                    };
                    let least = message.range().0;
                    self.points(&to, "normalized", points, |x| (x - least) / whole);
                }
            }
        }
    }

    /// A line of values. `say` turns a value into what it is there; where that, or the way
    /// from one point to the next, is not straight, there are points between.
    fn points(
        &mut self,
        target: &[(&'static str, String)],
        unit: &str,
        points: &[Breakpoint],
        say: impl Fn(f64) -> f64,
    ) {
        self.w.open("Points", &[("unit", unit.into())]);
        self.w.leaf("Target", target);
        let mut one = |at: f64, value: f64, interp: Interp| {
            let how = if interp == Interp::Hold { "hold" } else { "linear" };
            let with = [("time", said(at)), ("value", said(value)), ("interpolation", how.into())];
            self.w.leaf("RealPoint", &with);
        };
        for (i, p) in points.iter().enumerate() {
            one(p.at.beats(), say(p.value), p.interp);
            let Some(next) = points.get(i + 1).filter(|_| p.interp != Interp::Hold) else {
                continue;
            };
            let on = |u: f64| say(p.value + (next.value - p.value) * shape(p.interp, p.tension, u));
            let (a, b) = (on(0.0), on(1.0));
            let off = |u: f64| (on(u) - (a + (b - a) * u)).abs() > 0.002 * (b - a).abs().max(0.05);
            if [0.25, 0.5, 0.75].into_iter().any(off) {
                let (from, long) = (p.at.beats(), next.at.beats() - p.at.beats());
                (1..16).map(|k| f64::from(k) / 16.0).for_each(|u| {
                    one(from + long * u, on(u), Interp::Linear);
                });
            }
        }
        self.w.shut();
    }

    fn switches(
        &mut self,
        target: &[(&'static str, String)],
        points: &[Breakpoint],
        on: impl Fn(f64) -> bool,
    ) {
        self.w.open("Points", &[]);
        self.w.leaf("Target", target);
        for p in points {
            let with = [("time", said(p.at.beats())), ("value", on(p.value).to_string())];
            self.w.leaf("BoolPoint", &with);
        }
        self.w.shut();
    }

    fn markers(&mut self) {
        if self.doc.markers.is_empty() {
            return;
        }
        self.w.open("Markers", &[("timeUnit", "beats".into()), ("id", "markers".into())]);
        for m in &self.doc.markers {
            self.w.leaf("Marker", &[("time", beats(m.at)), ("name", m.name.clone())]);
        }
        self.w.shut();
    }

    /// The changes of tempo and of meter, if there are any.
    fn tempo(&mut self) {
        let all = self.doc.tempo.segments();
        if all.iter().any(|s| s.bpm != all[0].bpm) {
            let with = [("unit", "bpm".into()), ("timeUnit", "beats".into())];
            self.w.open("TempoAutomation", &with);
            self.w.leaf("Target", &[("parameter", "tempo".into())]);
            for s in all {
                let how = if s.ramp { "linear" } else { "hold" };
                let with = [
                    ("time", said(s.start_beat)),
                    ("value", said(s.bpm)),
                    ("interpolation", how.into()),
                ];
                self.w.leaf("RealPoint", &with);
            }
            self.w.shut();
        }
        let meter = |s: &applause_time::TempoSegment| (s.numer, s.denom);
        if all.iter().any(|s| meter(s) != meter(&all[0])) {
            self.w.open("TimeSignatureAutomation", &[("timeUnit", "beats".into())]);
            self.w.leaf("Target", &[("parameter", "meter".into())]);
            let mut last = None;
            for s in all {
                if last.replace(meter(s)) != Some(meter(s)) {
                    let with = [
                        ("time", said(s.start_beat)),
                        ("numerator", s.numer.to_string()),
                        ("denominator", s.denom.to_string()),
                    ];
                    self.w.leaf("TimeSignaturePoint", &with);
                }
            }
            self.w.shut();
        }
    }
}

fn device(p: ProcessorId, row: Row) -> String {
    format!("device-{}{}", p.get(), if row == Row::From { "-from" } else { "" })
}

/// Whether two clips go over from the one into the other, which lies over it: as the engine
/// has it, where the fade out of the one and the fade in of the other are what they share.
fn crossfaded(under: &AudioClip, over: &AudioClip) -> bool {
    let end = under.start + under.len;
    let shared = end - over.start;
    over.start > under.start
        && shared > MusicalTime::ZERO
        && over.start + over.len > end
        && (under.fade_out, over.fade_in) == (shared, shared)
}
