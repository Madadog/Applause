//! **What somebody chose, and what they did to it**: an entry of the
//! [`catalogue`](crate::catalogue), its knobs, which part of the song it is and
//! which drums are left out. Enough to play the same notes again tomorrow, over
//! other chords.
//!
//! A [`Recipe`] is what a panel edits, what a project remembers about a clip
//! that came out of the library, and what somebody's own version of a preset is
//! saved as. It is small, and it holds no notes: the same recipe over the same
//! [`Backing`] always [plays](Recipe::play) the same ones.
//!
//! # Parts of a song
//!
//! [`Form`] says which: the main beat with a fill every so often, one part on
//! its own, or a plan of bars somebody laid out. All three go round: bar 9 of
//! an eight-bar recipe is its bar 1. That is what lets one be laid along a
//! whole song, or over any number of bars of it, and stay itself.

use crate::catalogue::Kind;
use crate::drums::Piece;
use crate::grooves::arrange::fill_every;
use crate::grooves::generate::{Generator, GENERATORS};
use crate::grooves::{self, Groove, PartKind};
use crate::harmony::{progression, Backing, Progression};
use crate::param::{ParamSpec, Params};
use crate::pattern::Pattern;
use crate::player::Preset;
use crate::section::{self, Section, SectionParams};
use crate::theory::{ChordSpan, Key, Mode, PitchClass};
use crate::{bass, comp};
use applause_time::MusicalTime;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;

/// Who plays.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Chair {
    Drums,
    Bass,
    Chords,
}

impl Chair {
    pub const ALL: [Chair; 3] = [Chair::Drums, Chair::Bass, Chair::Chords];

    pub const fn name(self) -> &'static str {
        match self {
            Chair::Drums => "Drums",
            Chair::Bass => "Bass",
            Chair::Chords => "Chords",
        }
    }
}

/// Which bars of a song it is. All of them go round.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Form {
    /// The main part, with a fill as often as the knob says.
    #[default]
    Main,
    /// One part on its own, and which of them where there are several.
    Only(PartKind, u8),
    /// So many bars of each. The fill knob puts fills in the long ones only if
    /// somebody has turned it: a plan says where its fills are.
    Song(Vec<(PartKind, u32)>),
}

/// A song's chords, given by name in a key: what to play over when there are
/// none to follow, or none worth following.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Changes {
    /// A [`Progression`]'s id.
    pub id: String,
    /// What it is in. Whether that is minor is the progression's to say: see
    /// [`key`](Self::key).
    pub key: Key,
}

impl Changes {
    pub fn new(id: &str, key: Key) -> Self {
        Self { id: id.into(), key }
    }

    pub fn progression(&self) -> &'static Progression {
        progression(&self.id).unwrap_or(&crate::harmony::PROGRESSIONS[0])
    }

    /// The key they are in: minor if they are written in minor, whatever was
    /// asked for. The numerals of the one mean something else in the other.
    pub fn key(&self) -> Key {
        match (self.progression().minor, self.key.mode.is_minor()) {
            (true, false) => Key::new(self.key.tonic, Mode::Minor),
            (false, true) => Key::new(self.key.tonic, Mode::Major),
            _ => self.key,
        }
    }

    /// How many bars they are, once through.
    pub fn bars(&self, meter: (u8, u8)) -> u32 {
        self.progression().bars(self.key(), meter)
    }

    /// The chords from bar `from` of them for `bars` bars, going round.
    pub fn over(&self, meter: (u8, u8), from: i64, bars: u32) -> Vec<ChordSpan> {
        let long = self.bars(meter).max(1) as i64;
        let into = from.rem_euclid(long);
        let bar = Pattern::bar(meter).0;
        let by = into * bar;
        (self.progression())
            .over(self.key(), meter, bars + into as u32)
            .into_iter()
            .filter(|c| c.at.0 + c.len.0 > by)
            .map(|c| ChordSpan {
                at: MusicalTime((c.at.0 - by).max(0)),
                len: MusicalTime(c.len.0 - (by - c.at.0).max(0)),
                ..c
            })
            .collect()
    }
}

/// An entry of the library and what has been done to it.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Recipe {
    /// "rock/eighths", "bass/walking", "section/bossa", or a generator:
    /// "make/euclid".
    pub id: String,
    /// What somebody turned. Where there is only one player, `all` is theirs.
    #[serde(default, skip_serializing_if = "SectionParams::is_empty")]
    pub knobs: SectionParams,
    #[serde(default, skip_serializing_if = "is_main")]
    pub form: Form,
    /// The drums that are not to be heard.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub without: Vec<Piece>,
    /// What it is played over, where that is not the song.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changes: Option<Changes>,
    /// Which of a section's players this is, where it is one of them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chair: Option<Chair>,
}

fn is_main(form: &Form) -> bool {
    *form == Form::Main
}

/// The id of a generator in a recipe.
const MAKE: &str = "make/";

/// Who a recipe names.
enum Who {
    Groove(Cow<'static, Groove>),
    Player(&'static Preset),
    Section(&'static Section),
}

impl Recipe {
    /// An entry as the library has it.
    pub fn new(id: &str) -> Self {
        Self {
            id: id.into(),
            knobs: SectionParams::default(),
            form: Form::Main,
            without: vec![],
            changes: None,
            chair: None,
        }
    }

    pub fn generator(&self) -> Option<&'static Generator> {
        let id = self.id.strip_prefix(MAKE)?;
        GENERATORS.iter().find(|g| g.id == id)
    }

    /// The recipe of a generator, every knob at rest.
    pub fn of_generator(g: &Generator) -> Self {
        Self::new(&format!("{MAKE}{}", g.id))
    }

    /// Everything that has to be looked up by name. `None` for a name this
    /// library does not have, which is a project from a later one.
    fn who(&self) -> Option<Who> {
        if let Some(g) = self.generator() {
            return Some(Who::Groove(Cow::Owned(g.make(&self.knobs.all))));
        }
        match self.id.split('/').next()? {
            "bass" => bass::find(&self.id).map(Who::Player),
            "comp" => comp::find(&self.id).map(Who::Player),
            "section" => section::find(&self.id).map(Who::Section),
            _ => grooves::find(&self.id).map(|g| Who::Groove(Cow::Borrowed(g))),
        }
    }

    pub fn kind(&self) -> Option<Kind> {
        Some(match self.id.split('/').next()? {
            "bass" => bass::find(&self.id).map(|_| Kind::Bass)?,
            "comp" => comp::find(&self.id).map(|_| Kind::Comp)?,
            "section" => section::find(&self.id).map(|_| Kind::Section)?,
            _ if self.generator().is_some() => Kind::Groove,
            _ => grooves::find(&self.id).map(|_| Kind::Groove)?,
        })
    }

    /// What the library calls it, or its id where the library does not know it.
    pub fn name(&self) -> &str {
        if let Some(g) = self.generator() {
            return g.name;
        }
        match self.kind() {
            Some(Kind::Groove) => grooves::find(&self.id).map(|g| g.name.as_str()),
            Some(Kind::Bass) => bass::find(&self.id).map(|p| p.name),
            Some(Kind::Comp) => comp::find(&self.id).map(|p| p.name),
            Some(Kind::Section) => section::find(&self.id).map(|s| s.name),
            None => None,
        }
        .unwrap_or(&self.id)
    }

    /// "Rock/Punk".
    pub fn genre(&self) -> &str {
        match self.kind() {
            _ if self.generator().is_some() => "Generators",
            Some(Kind::Groove) => grooves::find(&self.id).map_or("", |g| g.genre.as_str()),
            Some(Kind::Bass) => bass::find(&self.id).map_or("", |p| p.genre),
            Some(Kind::Comp) => comp::find(&self.id).map_or("", |p| p.genre),
            Some(Kind::Section) => section::find(&self.id).map_or("", |s| s.genre),
            None => "",
        }
    }

    /// Who plays it, all of them, whichever one [`chair`](Self::chair) picks.
    pub fn players(&self) -> &'static [Chair] {
        match self.kind() {
            Some(Kind::Groove) | None => &[Chair::Drums],
            Some(Kind::Bass) => &[Chair::Bass],
            Some(Kind::Comp) => &[Chair::Chords],
            Some(Kind::Section) => &Chair::ALL,
        }
    }

    /// Who is heard.
    pub fn chairs(&self) -> Vec<Chair> {
        let all = self.players().iter().copied();
        all.filter(|c| self.chair.is_none_or(|mine| mine == *c))
            .collect()
    }

    /// The meter it is written in. Bass lines and chord parts are written to
    /// be played in any, and have none.
    pub fn meter(&self) -> Option<(u8, u8)> {
        match self.who()? {
            Who::Groove(g) => Some(g.meter),
            Who::Section(s) => Some(s.groove().meter),
            Who::Player(_) => None,
        }
    }

    /// The tempos it is for, where it has an opinion.
    pub fn tempo(&self) -> Option<(u16, u16)> {
        match self.who()? {
            _ if self.generator().is_some() => None,
            Who::Groove(g) => Some(g.tempo),
            Who::Section(s) => Some(s.groove().tempo),
            Who::Player(_) => None,
        }
    }

    /// Who plays a chair that is not the drums: the entry of the bass lines or
    /// of the chord parts, which in a section is the one it has outside its
    /// bridge.
    pub fn player(&self, chair: Chair) -> Option<&'static Preset> {
        match (self.who()?, chair) {
            (_, Chair::Drums) => None,
            (Who::Player(p), _) => Some(p),
            (Who::Section(s), Chair::Bass) => Some(s.bass()),
            (Who::Section(s), Chair::Chords) => Some(s.comp()),
            _ => None,
        }
    }

    /// The General MIDI program that suits a player, counted from 0.
    pub fn program(&self, chair: Chair) -> u8 {
        self.player(chair).map_or(0, |p| p.program)
    }

    /// The changes it is best heard over when there are none to follow.
    pub fn suits(&self, minor: bool) -> &'static str {
        match self.who() {
            Some(Who::Section(s))
                if progression(s.progression).is_some_and(|p| p.minor == minor) =>
            {
                s.progression
            }
            _ if minor => "minor-pop",
            _ => "pop",
        }
    }

    /// The kinds of part it has, in the order a song would meet them, and what
    /// each of them is called where there are several.
    pub fn parts(&self) -> Vec<(PartKind, Vec<String>)> {
        let of = |g: &Groove| {
            let names = |k: PartKind| g.parts_of(k).map(|p| p.name.clone()).collect();
            g.kinds().into_iter().map(|k| (k, names(k))).collect()
        };
        match self.who() {
            Some(Who::Groove(g)) => of(&g),
            Some(Who::Section(s)) => of(s.groove()),
            // Somebody on their own plays the main part, and knows what to do
            // when the drummer does something else.
            _ => [
                PartKind::Main,
                PartKind::Fill,
                PartKind::Break,
                PartKind::Bridge,
                PartKind::Build,
                PartKind::Outro,
            ]
            .map(|k| (k, vec![k.name().to_string()]))
            .into(),
        }
    }

    /// The knobs for everybody (`None`) or for one of them, resting where the
    /// entry has them. With one player there is only everybody.
    pub fn specs(&self, chair: Option<Chair>) -> Vec<ParamSpec> {
        let Some(who) = self.who() else {
            return vec![];
        };
        match (who, chair) {
            (Who::Groove(g), _) => {
                let own = self.generator().map_or(&[][..], |g| g.knobs);
                let rest = g.knobs();
                // Both have a seed, and it is one seed.
                let rest = rest.iter().filter(|s| own.iter().all(|o| o.id != s.id));
                // How often there is a fill is nobody's question without one.
                let fills = g.kinds().contains(&PartKind::Fill);
                let rest = rest.filter(|s| fills || s.id != "fill_every");
                own.iter().chain(rest).copied().collect()
            }
            (Who::Player(p), _) => p.knobs(),
            (Who::Section(s), None) => s.knobs(),
            (Who::Section(s), Some(Chair::Drums)) => s.groove().knobs(),
            (Who::Section(s), Some(Chair::Bass)) => s.bass().knobs(),
            (Who::Section(s), Some(Chair::Chords)) => s.comp().knobs(),
        }
    }

    /// The knobs somebody has turned, for everybody or for one of them.
    pub fn params(&self, chair: Option<Chair>) -> &Params {
        match chair.filter(|_| self.players().len() > 1) {
            None => &self.knobs.all,
            Some(Chair::Drums) => &self.knobs.drums,
            Some(Chair::Bass) => &self.knobs.bass,
            Some(Chair::Chords) => &self.knobs.comp,
        }
    }

    pub fn params_mut(&mut self, chair: Option<Chair>) -> &mut Params {
        match chair.filter(|_| self.players().len() > 1) {
            None => &mut self.knobs.all,
            Some(Chair::Drums) => &mut self.knobs.drums,
            Some(Chair::Bass) => &mut self.knobs.bass,
            Some(Chair::Chords) => &mut self.knobs.comp,
        }
    }

    /// Which drums the whole of it uses, whichever are left out: what there is
    /// to tick.
    pub fn pieces(&self) -> Vec<Piece> {
        if !self.players().contains(&Chair::Drums) {
            return vec![];
        }
        let mut all = Recipe {
            without: vec![],
            chair: Some(Chair::Drums),
            ..self.clone()
        };
        let mut found = Vec::new();
        let home = Key::new(PitchClass::of(0), Mode::Major);
        let meter = all.meter().unwrap_or((4, 4));
        let mut see = |r: &Recipe| {
            let n = total(&r.lap(None)).max(1);
            for (_, p) in r.play(&Backing::new(home, meter, n), 0) {
                found.extend(p.pieces());
            }
        };
        see(&all);
        for (kind, names) in self.parts() {
            for n in 0..names.len() {
                all.form = Form::Only(kind, n as u8);
                see(&all);
            }
        }
        found.sort_unstable();
        found.dedup();
        found
    }

    /// The knob that says how often there is a fill, as bars; 0 for never.
    fn every(&self) -> u32 {
        if matches!(self.who(), Some(Who::Groove(g)) if !g.kinds().contains(&PartKind::Fill)) {
            return 0;
        }
        let specs = self.specs(None);
        let Some(spec) = specs.iter().find(|s| s.id == "fill_every") else {
            return match self.knobs.all.get("fill_every") {
                Some(v) => fill_every(v.round() as i64),
                None => 4,
            };
        };
        let set = match &self.form {
            Form::Song(_) => self.knobs.all.get("fill_every").unwrap_or(0.0),
            _ => self.knobs.all.value(spec),
        };
        fill_every(set.round() as i64)
    }

    /// Once round: the parts and their bars, and so how long it is. `changes`
    /// is what it goes over, if that comes round by itself: the lap then holds
    /// a whole number of them.
    pub fn lap(&self, changes: Option<u32>) -> Vec<(PartKind, u32)> {
        match &self.form {
            Form::Song(plan) if total(plan) > 0 => self.filled(plan),
            Form::Only(kind, nth) => vec![(*kind, self.length_of(*kind, *nth as usize))],
            _ => {
                let every = self.every();
                let least = every.max(8);
                let bars = match changes.filter(|c| *c > 0) {
                    Some(c) => least.next_multiple_of(c),
                    None => least,
                };
                self.filled(&[(PartKind::Main, bars)])
            }
        }
    }

    /// A plan, with the fills the knob asks for put in its main stretches.
    fn filled(&self, plan: &[(PartKind, u32)]) -> Vec<(PartKind, u32)> {
        let every = self.every();
        let mut out = Vec::new();
        for (i, &(kind, bars)) in plan.iter().enumerate() {
            if bars == 0 {
                continue;
            }
            if kind != PartKind::Main {
                out.push((kind, bars));
                continue;
            }
            let mut more = grooves::arrange::plan(bars, every);
            // Not two in a row, where the plan has one of its own next.
            let next = plan[i + 1..].iter().find(|p| p.1 > 0);
            if next.is_some_and(|p| p.0 == PartKind::Fill)
                && more.last().is_some_and(|p| p.0 == PartKind::Fill)
            {
                more.pop();
                match more.last_mut() {
                    Some(last) => last.1 += 1,
                    None => more.push((PartKind::Main, 1)),
                }
            }
            out.extend(more);
        }
        out
    }

    /// How many bars one part is on its own.
    fn length_of(&self, kind: PartKind, nth: usize) -> u32 {
        let of = |g: &Groove, params: &Params| g.pattern(kind, nth, params).bars();
        match self.who() {
            Some(Who::Groove(g)) => of(&g, &self.knobs.all),
            Some(Who::Section(s)) => {
                // Long enough for the chords to go somewhere.
                let long = match kind {
                    PartKind::Main | PartKind::Variation | PartKind::Bridge => 4,
                    _ => 1,
                };
                of(s.groove(), &self.knobs.all).next_multiple_of(long)
            }
            _ => match kind {
                PartKind::Fill | PartKind::Break => 1,
                PartKind::Outro => 2,
                _ => 4,
            },
        }
        .max(1)
    }

    /// What each bar from `from` is for, `bars` of them. Bar 0 is where the
    /// recipe starts, and it goes round for ever both ways.
    pub fn plan(&self, changes: Option<u32>, from: i64, bars: u32) -> Vec<(PartKind, u32)> {
        let lap = self.lap(changes);
        let long = total(&lap).max(1) as i64;
        let mut out: Vec<(PartKind, u32)> = Vec::new();
        let mut at = from.rem_euclid(long);
        let mut left = bars;
        while left > 0 {
            let mut start = 0i64;
            for &(kind, n) in &lap {
                let end = start + n as i64;
                if at < end && left > 0 {
                    let take = ((end - at) as u32).min(left);
                    // Two stretches that meet at the end of a lap are two.
                    out.push((kind, take));
                    left -= take;
                    at = end;
                }
                start = end;
            }
            at = 0;
        }
        out
    }

    /// The notes: each player's, over these chords, starting at bar `from` of
    /// the recipe. `over.plan` is ignored: the [form](Self::form) is the plan.
    ///
    /// The chords may go on past the end of the backing, and should if they are
    /// known: the last bar of a bass line leads into whatever comes next.
    ///
    /// Empty for an entry this library does not have.
    pub fn play(&self, over: &Backing, from: i64) -> Vec<(Chair, Pattern)> {
        self.play_round(over, from, None)
    }

    /// The same, where the changes come round every so many bars, as
    /// [`lap`](Self::lap) takes them.
    pub fn play_round(
        &self,
        over: &Backing,
        from: i64,
        changes: Option<u32>,
    ) -> Vec<(Chair, Pattern)> {
        let Some(who) = self.who() else {
            return vec![];
        };
        let bars = over.bars();
        let bar = Pattern::bar(over.meter);
        let mut plan = self.plan(changes, from, bars);
        // One bar more than is wanted, to have something to lead into: but an
        // ending is an ending, and a build is measured by its length.
        let last = plan.last().map(|p| p.0);
        let ahead = over.chords.iter().any(|c| c.at + c.len > over.len)
            && !matches!(last, Some(PartKind::Outro | PartKind::Build));
        if ahead {
            match self.plan(changes, from + bars as i64, 1)[0] {
                (PartKind::Build, _) => plan.push((PartKind::Main, 1)),
                next => plan.push(next),
            }
        }
        let long = bars + ahead as u32;
        let mut backing = Backing {
            len: bar * long as i64,
            plan,
            ..over.clone()
        };
        let only = match &self.form {
            Form::Only(kind, nth) => Some((*kind, *nth as usize)),
            _ => None,
        };
        let drums = |own: &Groove, params: &Params, backing: &Backing| -> Pattern {
            let fitted = (own.meter != backing.meter)
                .then(|| own.fit(backing.meter))
                .flatten();
            let groove = fitted.as_ref().unwrap_or(own);
            match only {
                // The one that was asked for, and not whichever the dice say.
                Some((kind, nth)) => round(
                    &groove.pattern(kind, nth, params),
                    from * bar.0,
                    backing.len.0,
                ),
                None => groove.song(&backing.plan, params),
            }
        };
        let mut out = match who {
            Who::Groove(g) => vec![(Chair::Drums, drums(&g, &self.knobs.all, &backing))],
            Who::Player(p) => {
                let chair = match p.role {
                    crate::player::Role::Bass => Chair::Bass,
                    crate::player::Role::Comp => Chair::Chords,
                };
                vec![(chair, p.play(&backing, &self.knobs.all))]
            }
            Who::Section(s) => {
                // Never empty, or the section makes a plan of its own.
                if backing.plan.is_empty() {
                    backing.plan = vec![(PartKind::Main, long)];
                }
                let take = s.play(&backing, &self.knobs);
                let mut played = take.drums;
                if only.is_some_and(|o| o.1 > 0) {
                    let params = self.knobs.all.with_own(&self.knobs.drums);
                    played = drums(s.groove(), &params, &backing);
                }
                vec![
                    (Chair::Drums, played),
                    (Chair::Bass, take.bass),
                    (Chair::Chords, take.comp),
                ]
            }
        };
        out.retain(|(c, _)| self.chair.is_none_or(|mine| mine == *c));
        for (chair, p) in &mut out {
            if *chair == Chair::Drums && !self.without.is_empty() {
                *p = p.without(&self.without);
            }
            let mut notes = std::mem::take(&mut p.notes);
            // A drum so late that it is on top of the next bar's is that one.
            let late = if *chair == Chair::Drums { 30 } else { 0 };
            notes.retain(|n| n.at.0 < over.len.0 - late);
            for n in &mut notes {
                n.len = MusicalTime(n.len.0.min(over.len.0 - n.at.0).max(1));
            }
            *p = Pattern::new(self.name(), over.meter, over.len, notes);
        }
        out
    }

    /// The seed it stands at.
    pub fn seed(&self) -> u32 {
        self.knobs.all.value(&grooves::shape::SEED) as u32
    }

    /// Another answer from the same knobs: every seed moved to `seed`.
    pub fn reseed(&mut self, seed: u32) {
        let top = grooves::shape::SEED.max as u32 + 1;
        self.knobs.all.set("seed", (seed % top) as f32);
        for own in [
            &mut self.knobs.drums,
            &mut self.knobs.bass,
            &mut self.knobs.comp,
        ] {
            own.reset("seed");
        }
    }

    /// Turn the knobs that can be turned without losing what the thing is, by
    /// an amount that depends on `seed` and nothing else.
    ///
    /// Within reason: a dial moves a third of its way at most, a choice mostly
    /// stays, and what decides how the thing sits in a song (its time, its
    /// register, how often it fills) is left alone.
    pub fn randomise(&mut self, seed: u32) {
        const LEFT: &[&str] = &[
            "time",
            "register",
            "swing_unit",
            "fill_every",
            "crash",
            "seed",
            "bars",
            "genre",
            "step",
            "meter",
            "euclid",
            "euclid_steps",
            "euclid_turn",
            "anticipate",
            "syncopation",
            "pocket",
            "push",
            "octaves",
        ];
        let everybody = self.players().len() > 1;
        let whose = match everybody {
            true => vec![Some(Chair::Drums), Some(Chair::Bass), Some(Chair::Chords)],
            false => vec![None],
        };
        for chair in whose {
            for spec in self.specs(chair) {
                if LEFT.contains(&spec.id) || (everybody && spec.id == "swing") {
                    continue;
                }
                // A part sounds like itself while most of its knobs are where
                // they were.
                let what = format!("{}{:?}", spec.id, chair);
                let hit = crate::dice::roll(seed as u64, &what, 0, 0);
                let turn = crate::dice::roll(seed as u64, &what, 1, 0) * 2.0 - 1.0;
                let odds = if spec.choices.is_empty() { 0.55 } else { 0.25 };
                if hit > odds {
                    self.params_mut(chair).reset(spec.id);
                    continue;
                }
                let span = spec.max - spec.min;
                let value = match spec.choices.len() {
                    0 => spec.fit(spec.default + turn * span * 0.33),
                    // The last of the hats is no hats at all.
                    n if spec.id == "hats" => ((turn + 1.0) * 0.5 * (n - 1) as f32).floor(),
                    n => ((turn + 1.0) * 0.5 * n as f32).floor().min(n as f32 - 1.0),
                };
                match value == spec.default {
                    true => self.params_mut(chair).reset(spec.id),
                    false => self.params_mut(chair).set(spec.id, value),
                }
            }
        }
        self.reseed(seed);
    }

    /// Whether anything about it is not as the library has it.
    pub fn is_changed(&self) -> bool {
        !self.knobs.is_empty() || !self.without.is_empty()
    }

    /// Every knob and every drum back, the form and the chords left alone.
    pub fn restore(&mut self) {
        self.knobs = SectionParams::default();
        self.without.clear();
    }

    /// The same recipe as another player's: what the clips of one section have
    /// in common.
    pub fn same_take(&self, other: &Recipe) -> bool {
        let anybody = |r: &Recipe| Recipe {
            chair: None,
            ..r.clone()
        };
        anybody(self) == anybody(other)
    }
}

/// The last seed there is.
pub const TAKES: u32 = grooves::shape::SEED.max as u32;

/// How many bars a plan is.
pub fn total(plan: &[(PartKind, u32)]) -> u32 {
    plan.iter().map(|p| p.1).sum()
}

/// A pattern going round to fill `len`, begun `from` ticks into it.
fn round(p: &Pattern, from: i64, len: i64) -> Pattern {
    let long = p.len.0.max(1);
    let mut notes = Vec::new();
    let mut at = -from.rem_euclid(long);
    while at < len {
        notes.extend(p.notes.iter().map(|n| crate::PatternNote {
            at: MusicalTime(n.at.0 + at),
            ..*n
        }));
        at += long;
    }
    Pattern::new(p.name.clone(), p.meter, MusicalTime(len), notes)
}

/// The knobs of a [`Recipe`] worth showing first, by id: what changes a part
/// the most, or is what somebody opening it came for. The rest belong behind a
/// "More". What is particular to one engine is always worth showing.
pub fn comes_first(spec: &ParamSpec, kind: Kind) -> bool {
    let common: &[&str] = match kind {
        Kind::Groove => &[
            "swing", "density", "ghosts", "kick", "hats", "snare", "time",
        ],
        Kind::Bass => &["swing", "density", "octaves", "time", "length"],
        Kind::Comp => &["swing", "density", "time", "length", "octaves"],
        Kind::Section => &["swing", "density", "time"],
    };
    let shared = match kind {
        Kind::Groove => grooves::shape::SPECS,
        Kind::Bass | Kind::Comp => crate::player::COMMON,
        Kind::Section => &[],
    };
    common.contains(&spec.id) || (kind != Kind::Section && shared.iter().all(|s| s.id != spec.id))
}

/// The three knobs that make a Euclidean rhythm of a part, which belong
/// together however they are drawn: hits, steps, turn.
pub const EUCLID: [&str; 3] = ["euclid", "euclid_steps", "euclid_turn"];

/// How a Euclidean rhythm falls: for a picture of one beside its knobs.
pub fn euclid(hits: u32, steps: u32, turn: i64) -> Vec<bool> {
    grooves::generate::euclid(hits as usize, steps as usize, turn)
}
