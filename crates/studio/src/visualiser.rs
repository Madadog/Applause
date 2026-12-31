//! **The visualiser** — what every track adds to a mix, and what every plugin
//! does to a track, seen.
//!
//! Two questions, each with its own arrangement of the same window:
//!
//! * **Mix: what is this made of?** Pick the master or a bus, and everything
//!   that feeds it is drawn together as it arrives there — after its fader,
//!   its pan and its latency compensation, in its track's colour — with the
//!   sum over the top. Light one track to see it against the rest.
//! * **Chain: what is being done to this?** Pick a track, and its chain is laid
//!   out left to right, a card a stage with the sound there drawn small. Click
//!   a plugin and the big picture is the sound before it, the sound after it,
//!   and the difference between the two.
//!
//! Either can be looked at as a [spectrum](plot), a [waveform](waves) or a
//! [spectrogram](heat), held still, and grabbed: the last few seconds at the
//! point being looked at, or the loop rendered there, put on a track of its own
//! or written to a file.
//!
//! # Where the sound comes from
//!
//! This window asks for the points it is showing and no others
//! ([`Visualiser::listen`], [`crate::ears`]), [`trail`] keeps the last of
//! each on one time axis, so a plugin's latency is already taken out of
//! everything compared here, and [`analyst`] reads as many spectra as a frame
//! has time for. Closed, none of that is running and nothing is kept.
//!
//! [`Visualiser::render`] gets the same picture without playing: the loop, or
//! the song, rendered through the same points and averaged over its length.
//!
//! # What belongs to whom
//!
//! What is being looked at names tracks and plugins, so it is the project's
//! ([`Visualiser`]). How the person likes to look — which picture, how much
//! averaging — is the window's ([`Window`]).

pub mod analyst;
pub mod chain;
pub mod heat;
mod pictures;
pub mod plot;
pub mod trail;
pub mod waves;
mod window;

use std::collections::BTreeSet;

use applause_model::document::Document;
use applause_model::ids::TrackId;
use applause_model::routing::Route;
use applause_model::track::Colour;
use applause_session::spectrum::Stereo;
use applause_session::{Block, Point, Sampled, Session, MAX_PROBES};
use applause_time::MusicalTime;
use egui::Color32;

use self::analyst::{Analyst, Want};
use self::chain::Stage;
use self::trail::Trails;
use self::waves::{Span, Sync};
use crate::theme;

/// What is being looked at.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scene {
    /// Everything that feeds this destination.
    Mix(Route),
    /// This track's chain, or the master's.
    Chain(Route),
}

impl Default for Scene {
    fn default() -> Self {
        Scene::Mix(Route::Master)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Picture {
    #[default]
    Spectrum,
    Waves,
    Spectrogram,
}

/// How the parts of a mix are put together in a spectrum.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Style {
    /// The area under the sum, divided by who it is made of.
    #[default]
    Shares,
    /// Every one at its own level, over each other.
    Curves,
}

/// The averaging speeds, in seconds.
const SPEEDS: [(&str, f32); 3] = [("Fast", 0.06), ("Medium", 0.3), ("Slow", 1.5)];

/// The tilts, in dB an octave.
const TILTS: [(&str, f32); 3] = [("Flat", 0.0), ("3 dB", 3.0), ("4.5 dB", 4.5)];

/// How much can be grabbed, in seconds.
const GRABS: [f32; 5] = [2.0, 4.0, 8.0, 15.0, 30.0];

/// The longest stretch that is rendered for a picture.
const RENDER_SECONDS: f64 = 300.0;

/// How the window is being used: the same whichever project is in front.
#[derive(Clone, Debug)]
pub struct Window {
    pub open: bool,
    /// In a window of its own rather than over the arrangement.
    pub detached: bool,
    pub picture: Picture,
    pub style: Style,
    /// Into [`SPEEDS`].
    pub speed: usize,
    /// dB an octave.
    pub tilt: f32,
    /// Draw where the sum has peaked.
    pub peaks: bool,
    pub span: Span,
    pub sync: Sync,
    /// Waveforms one over the other rather than a lane each.
    pub overlaid: bool,
    /// How many seconds a grab takes.
    pub grab: f32,
}

impl Default for Window {
    fn default() -> Self {
        Self {
            open: false,
            detached: false,
            picture: Picture::default(),
            style: Style::default(),
            speed: 1,
            tilt: 4.5,
            peaks: true,
            span: Span::Bars(2),
            sync: Sync::Bars,
            overlaid: false,
            grab: 8.0,
        }
    }
}

/// One thing that feeds a destination.
#[derive(Clone, PartialEq, Debug)]
pub struct Part {
    pub point: Point,
    pub track: TrackId,
    pub name: String,
    pub colour: Color32,
}

/// What the window needs of the app to draw.
pub struct Live<'a> {
    pub doc: &'a Document,
    /// There is a device, or something else that plays. Without one nothing
    /// will ever come, and the window says so.
    pub sounding: bool,
}

/// A project's side of the window.
#[derive(Default)]
pub struct Visualiser {
    pub scene: Scene,
    /// The part of the mix being looked at on its own.
    pub lit: Option<Point>,
    /// The point of the chain being looked at, and what it is compared with
    /// when that is not simply the stage before it.
    pub after: Option<Point>,
    pub against: Option<Point>,
    /// The picture is held as it was.
    pub frozen: bool,
    /// The picture is of this stretch, rendered.
    pub rendered: Option<(MusicalTime, MusicalTime)>,
    pub trails: Trails,
    pub analyst: Analyst,
    heat: heat::Heat,
    /// The dB at the top of the spectrum, and since when a lower one would
    /// have done.
    top: Option<f32>,
    low_since: Option<u64>,
    /// How many dB either way the difference is drawn over.
    reach: f32,
    /// Something is being listened to.
    listening: bool,
    /// What is on screen, as of the last [`listen`](Self::listen) or render.
    shown: Vec<Point>,
    /// Those of them there was no room to hear.
    deaf: Vec<Point>,
    /// There is sound here that the picture does not show yet.
    behind: bool,
    /// The mix goes through effects on the master channel, as of the last
    /// [`settle`](Self::settle).
    through: bool,
    /// Sound taken at a point, waiting to be given a name or a track.
    pub held: Option<(Point, Sampled)>,
}

/// A colour for a track that has none of its own: told apart from its
/// neighbours, and as quiet as the theme.
pub fn tint(index: usize) -> Color32 {
    /// Ordered so that each is far from the few before it.
    const HUES: [(u8, u8, u8); 12] = [
        (0x6f, 0x9d, 0xd0),
        (0xd0, 0xa0, 0x50),
        (0x5f, 0xb3, 0xa1),
        (0xd0, 0x7f, 0x95),
        (0x9f, 0xb0, 0x5c),
        (0xa4, 0x8c, 0xd6),
        (0xd9, 0x8a, 0x66),
        (0x62, 0xb4, 0xdc),
        (0xb8, 0x77, 0xb5),
        (0x78, 0xb4, 0x72),
        (0xb5, 0x9a, 0x7c),
        (0x8d, 0x9a, 0xae),
    ];
    let (r, g, b) = HUES[index % HUES.len()];
    let c = Color32::from_rgb(r, g, b);
    let deeper = !theme::current().is_dark();
    let c = if deeper {
        c.lerp_to_gamma(Color32::BLACK, 0.22)
    } else {
        c
    };
    // Round again, a shade off.
    match index / HUES.len() % 3 {
        0 => c,
        1 => c.lerp_to_gamma(theme::text(), 0.3),
        _ => c.lerp_to_gamma(theme::void(), 0.35),
    }
}

pub fn colour_of(doc: &Document, track: TrackId) -> Color32 {
    if track == TrackId::MASTER {
        return theme::lane_curve();
    }
    let at = doc.tracks.iter().position(|t| t.id == track).unwrap_or(0);
    let own: Option<Colour> = doc.tracks.get(at).and_then(|t| t.colour);
    own.map_or_else(|| tint(at), theme::rgb)
}

/// The tracks that feed `to`: by their output and, where they have one, by a
/// send.
pub fn feeds(doc: &Document, to: Route) -> impl Iterator<Item = (TrackId, Point)> + '_ {
    doc.tracks.iter().flat_map(move |t| {
        let route = (t.route == to).then_some((t.id, Point::Output(t.id)));
        let send = t
            .sends
            .iter()
            .filter(move |s| to == Route::Track(s.dest))
            .map(|s| {
                let point = Point::Send {
                    from: t.id,
                    to: s.dest,
                };
                (t.id, point)
            });
        route.into_iter().chain(send)
    })
}

/// Everything that feeds `to`, with the name and the colour it is drawn in.
pub fn parts(doc: &Document, to: Route) -> Vec<Part> {
    feeds(doc, to)
        .map(|(track, point)| {
            let name = doc.track(track).map_or("?", |t| t.name.as_str());
            let sent = matches!(point, Point::Send { .. });
            Part {
                point,
                track,
                name: if sent {
                    format!("{name} (send)")
                } else {
                    name.into()
                },
                colour: colour_of(doc, track),
            }
        })
        .collect()
}

/// The sum of everything that feeds the master channel, before its effects if
/// it has any: what the tracks add up to, and not what is then made of it.
fn whole(through: bool) -> Point {
    match through {
        true => Point::Arriving(TrackId::MASTER),
        false => Point::Master,
    }
}

fn name_of(doc: &Document, r: Route) -> String {
    match r {
        Route::Master => "Master".into(),
        Route::Track(t) => doc.track(t).map_or("?".into(), |t| t.name.clone()),
    }
}

impl Visualiser {
    // --- what is being looked at --------------------------------------------

    /// The sum of everything that feeds `to`.
    fn sum_of(&self, to: Route) -> Point {
        match to {
            Route::Master => whole(self.through),
            Route::Track(t) => Point::Arriving(t),
        }
    }

    /// Look at something else.
    pub fn look_at(&mut self, scene: Scene) {
        if self.scene != scene {
            self.scene = scene;
            (self.lit, self.after, self.against) = (None, None, None);
            // What is in both pictures goes on being heard, so nothing is
            // dropped that could still be sampled.
            self.live_again();
        }
    }

    /// Back to what is playing, from a held or a rendered picture.
    pub fn live_again(&mut self) {
        self.frozen = false;
        // What was rendered was never heard, and is not part of the last few
        // seconds.
        if self.rendered.take().is_some() {
            self.trails = Trails::default();
        }
        self.analyst.clear();
        self.heat.clear();
    }

    /// Put right whatever named a track or a plugin that has gone.
    pub fn settle(&mut self, doc: &Document) {
        self.through = !doc.master.strip.fx.is_empty();
        let gone = |r: Route| matches!(r, Route::Track(t) if doc.track(t).is_none());
        match self.scene {
            Scene::Mix(r) if gone(r) => self.look_at(Scene::default()),
            Scene::Chain(r) if gone(r) => self.look_at(Scene::default()),
            _ => {}
        }
        match self.scene {
            Scene::Mix(to) => {
                if self
                    .lit
                    .is_some_and(|p| feeds(doc, to).all(|(_, q)| q != p))
                {
                    self.lit = None;
                }
            }
            Scene::Chain(of) => {
                let stages = chain::stages(doc, of);
                let there = |p: Point| stages.iter().any(|s| s.point == p);
                self.against = self.against.filter(|p| there(*p));
                self.after = self
                    .after
                    .filter(|p| there(*p))
                    .or_else(|| chain::first_look(&stages));
            }
        }
    }

    /// The points on screen, the ones that matter most first. All that is
    /// listened to for this window, or as many as there is room for.
    pub fn points(&self, doc: &Document) -> Vec<Point> {
        let mut out: Vec<Point> = match self.scene {
            Scene::Mix(to) => [Some(self.sum_of(to)), self.lit]
                .into_iter()
                .flatten()
                .chain(feeds(doc, to).map(|(_, p)| p))
                .collect(),
            Scene::Chain(of) => {
                let stages = chain::stages(doc, of);
                [self.after, self.before(&stages)]
                    .into_iter()
                    .flatten()
                    .chain(stages.iter().map(|s| s.point))
                    .collect()
            }
        };
        let mut seen = BTreeSet::new();
        out.retain(|p| seen.insert(*p));
        out
    }

    /// The point everything that takes one takes: the lit track or the whole
    /// mix, or the stage being looked at.
    pub fn point(&self) -> Option<Point> {
        match self.scene {
            Scene::Mix(to) => Some(self.lit.unwrap_or(self.sum_of(to))),
            Scene::Chain(_) => self.after,
        }
    }

    /// What the stage being looked at is compared with.
    fn before(&self, stages: &[Stage]) -> Option<Point> {
        let after = self.after?;
        self.against
            .filter(|p| *p != after)
            .or_else(|| chain::before(stages, after))
    }

    /// What a point is called, for a track made from it.
    pub fn name_for(&self, doc: &Document, p: Point) -> String {
        let track = |t: TrackId| name_of(doc, Route::Track(t));
        match p {
            Point::Master | Point::Arriving(TrackId::MASTER) => "Master sum".into(),
            Point::MasterOut => "Master".into(),
            Point::Arriving(t) => format!("Into {}", track(t)),
            Point::Input(t) => format!("{} input", track(t)),
            Point::Output(t) => track(t),
            Point::Send { from, to } => format!("{} to {}", track(from), track(to)),
            Point::After(t, id) => {
                let plugin = doc.processor(id).map_or("?".into(), crate::rack::name);
                format!("{} after {plugin}", track(t))
            }
            Point::Part(t, split, part) => {
                let part = doc.processor(split).and_then(|p| crate::faces::split::part_name(p, part));
                format!("{} {}", track(t), part.unwrap_or("part of the sound").to_lowercase())
            }
        }
    }

    // --- listening ----------------------------------------------------------

    /// What to listen to this frame, for [`crate::ears`]: what is on screen,
    /// and nothing while the picture is still. Once a frame while the window is
    /// open, before [`take`](Self::take) and [`tick`](Self::tick).
    pub fn listen(&mut self, session: &Session) -> &[Point] {
        self.settle(session.document());
        self.shown = self.points(session.document());
        if self.still() {
            return &[];
        }
        self.listening = true;
        self.trails
            .keep(&self.shown, self.point(), session.config().sample_rate);
        &self.shown
    }

    /// Take a block, which may have other people's points in it. Not into a
    /// picture that is being held.
    pub fn take(&mut self, block: &Block<'_>) {
        if self.listening && !self.still() {
            self.trails.take(block);
        }
    }

    /// Which of the points on screen there was no room to hear.
    pub fn unheard(&mut self, deaf: impl Fn(Point) -> bool) {
        if !self.still() {
            self.deaf.clear();
            self.deaf.extend(self.shown.iter().filter(|p| deaf(**p)));
        }
    }

    /// Whether `p` is on screen and not being listened to, which is not the
    /// same as silent.
    pub fn deaf(&self, p: Point) -> bool {
        self.deaf.contains(&p)
    }

    /// Read what there is time to of what was heard. Once a frame while the
    /// window is open.
    pub fn tick(&mut self, win: &Window) {
        let points = std::mem::take(&mut self.shown);
        let want = Want {
            spectra: win.picture == Picture::Spectrum,
            tau: SPEEDS[win.speed.min(SPEEDS.len() - 1)].1,
        };
        let must = match self.scene {
            Scene::Mix(_) => 1 + usize::from(self.lit.is_some()),
            Scene::Chain(_) => 2,
        };
        // A render has been read already, all of it. A held picture is read
        // again only for what it was not read for before.
        let read = self.rendered.is_some() || self.analyst.look(&self.trails, &points, must, want);
        let drawn = match self.point() {
            Some(p) if win.picture == Picture::Spectrogram => {
                self.heat.follow(&mut self.analyst, &self.trails, p)
            }
            _ => true,
        };
        self.behind = !(read && drawn);
        self.shown = points;
    }

    /// The window is closed, or another project is in front: let go of what
    /// was heard. What was being looked at is kept.
    pub fn rest(&mut self) {
        if std::mem::take(&mut self.listening) {
            self.trails = Trails::default();
            self.deaf.clear();
            self.live_again();
        }
    }

    /// Whether another frame would look different.
    pub fn moving(&self) -> bool {
        self.behind || (!self.still() && self.trails.moving())
    }

    /// Whether the picture is held, or of a render, and not of what is playing.
    pub fn still(&self) -> bool {
        self.frozen || self.rendered.is_some()
    }

    /// Render the loop, or the whole song without one, and show that: every
    /// point exactly, averaged over all of it. Says what it did.
    pub fn render(&mut self, session: &mut Session) -> Result<String, String> {
        self.settle(session.document());
        let (from, until, what) = stretch(session);
        let rate = session.config().sample_rate;
        let seconds = renderable(session, from, until, what)?;
        let points = self.points(session.document());
        self.live_again();
        self.trails = Trails::default();
        self.trails.keep(&points, self.point(), rate);
        // As many windows as tell the average apart from any other: spread
        // over the stretch, overlapping by half when it is short.
        let hop = ((seconds * f64::from(rate) / 200.0) as u64).max(4096);
        let mut next = hop;
        let mut levels = vec![(Stereo::default(), 0.0f64, 0.0f64); points.len()];
        let (trails, analyst) = (&mut self.trails, &mut self.analyst);
        session.render_heard(&points, from, until, |block| {
            trails.take(&block);
            let mut k = 0;
            block.each(|s| {
                let here = Stereo::of(s.l, s.r);
                let n = s.l.len() as f64;
                let (level, power, correlation) = &mut levels[k];
                level.peak = level.peak.max(here.peak);
                *power += f64::from(here.power) * n;
                *correlation += f64::from(here.correlation * here.power) * n;
                k += 1;
            });
            if block.clock + block.frames as u64 >= next {
                next += hop;
                analyst.average(trails, &points);
            }
        });
        let frames = (seconds * f64::from(rate)).max(1.0);
        for (p, (level, power, correlation)) in points.iter().zip(levels) {
            let correlation = match power > 0.0 {
                true => (correlation / power) as f32,
                false => 0.0,
            };
            let power = (power / frames) as f32;
            analyst.set_level(
                *p,
                Stereo {
                    power,
                    correlation,
                    ..level
                },
            );
        }
        self.rendered = Some((from, until));
        self.listening = true;
        self.deaf = points.get(MAX_PROBES..).unwrap_or_default().to_vec();
        Ok(format!("The picture is of {what}, rendered"))
    }

    /// The last `seconds` at the point being looked at.
    pub fn grab(&self, seconds: f32) -> Option<(Point, Sampled)> {
        let p = self.point()?;
        Some((p, self.trails.grab(p, seconds)?))
    }
}

/// What there is to render: the loop if one is set, and the whole song if not.
pub fn stretch(session: &Session) -> (MusicalTime, MusicalTime, &'static str) {
    match session.document().loop_region {
        Some((from, until)) if until > from => (from, until, "the loop"),
        _ => (MusicalTime::ZERO, session.end(), "the song"),
    }
}

/// How many seconds there are from `from` until `until`, or why that is not to
/// be rendered.
pub fn renderable(
    session: &Session,
    from: MusicalTime,
    until: MusicalTime,
    what: &str,
) -> Result<f64, String> {
    let rate = session.config().sample_rate;
    let tempo = &session.document().tempo;
    let at = |t| tempo.ticks_to_samples(t, rate as u32) as f64 / f64::from(rate);
    let seconds = at(until) - at(from);
    if seconds <= 0.0 {
        return Err("there is nothing in the song yet".into());
    }
    if seconds > RENDER_SECONDS {
        let minutes = seconds / 60.0;
        return Err(format!(
            "{what} is {minutes:.0} minutes long; set a shorter loop"
        ));
    }
    Ok(seconds)
}
