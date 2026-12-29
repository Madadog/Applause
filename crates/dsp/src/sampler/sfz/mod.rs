//! **SFZ**, the instrument as a text file: read, as far as this sampler can
//! play what it says, and told what it could not.
//!
//! A region is a zone, and says what the group, the master and the global above
//! it say, unless it says otherwise. What this understands is in [`Region`];
//! what it does not is counted and said ([`Sfz::ignored`]), since an instrument
//! that sounds a little wrong should be able to say why.
//!
//! Nothing here opens a file. Whoever does ([`text::Fetch`], and the list of
//! [`Sfz::files`]) decides which may be.

pub mod text;

use std::collections::BTreeMap;

use text::{Fetch, Said};

use super::filter::Kind as FilterKind;
use super::map::{Group, Looped, Map, Shape, Shown, Sieve, Zone, MOST_SOUNDS, MOST_ZONES};
use super::names::{note, About};
use super::params::{param as p, spec, NO_TIME};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Loop {
    None,
    OneShot,
    Forward,
    Held,
}

/// What a region says, after everything over it has.
#[derive(Clone, Debug, PartialEq)]
struct Region {
    sample: String,
    low: i32,
    high: i32,
    root: Option<i32>,
    soft: i32,
    hard: i32,
    /// Where it has come in, over where it begins to, and going out the same:
    /// for keys and for velocities.
    in_key: [Option<i32>; 2],
    out_key: [Option<i32>; 2],
    in_vel: [Option<i32>; 2],
    out_vel: [Option<i32>; 2],
    transpose: i32,
    tune: f32,
    follow: f32,
    volume: f32,
    pan: f32,
    offset: u64,
    end: Option<i64>,
    looped: Option<Loop>,
    there_and_back: bool,
    loop_start: Option<u64>,
    loop_end: Option<u64>,
    cross: f32,
    back: bool,
    shape: Shape,
    turns: u32,
    turn: u32,
    chance: [f32; 2],
    choke: i64,
    choked_by: i64,
    gently: bool,
    on_release: bool,
    never: bool,
    sieve: Option<FilterKind>,
    cutoff: Option<f32>,
    resonance: f32,
    touch: f32,
    switch: Option<i32>,
    /// Which controllers have to be where.
    wants: Vec<(u32, [f32; 2])>,
}

impl Default for Region {
    fn default() -> Self {
        Self {
            sample: String::new(),
            low: 0,
            high: 127,
            root: None,
            soft: 0,
            hard: 127,
            in_key: [None; 2],
            out_key: [None; 2],
            in_vel: [None; 2],
            out_vel: [None; 2],
            transpose: 0,
            tune: 0.0,
            follow: 100.0,
            volume: 0.0,
            pan: 0.0,
            offset: 0,
            end: None,
            looped: None,
            there_and_back: false,
            loop_start: None,
            loop_end: None,
            cross: 0.0,
            back: false,
            shape: Shape {
                decay: 0.0,
                release: 0.005,
                ..Shape::default()
            },
            turns: 1,
            turn: 1,
            chance: [0.0, 1.0],
            choke: 0,
            choked_by: 0,
            gently: false,
            on_release: false,
            never: false,
            sieve: None,
            cutoff: None,
            resonance: 0.0,
            touch: 100.0,
            switch: None,
            wants: Vec::new(),
        }
    }
}

/// An SFZ file, read.
#[derive(Clone, Debug, Default)]
pub struct Sfz {
    regions: Vec<Region>,
    /// What it asks for that is not done, and how often.
    pub ignored: BTreeMap<String, usize>,
    /// What else there is to be said.
    pub notes: Vec<String>,
}

/// What comes of one: a map of [`Sfz::files`], where the knobs should be, and
/// what was left out.
#[derive(Clone, Debug, Default)]
pub struct Import {
    pub map: Map,
    pub sets: Vec<(u32, f32)>,
}

fn number(value: &str) -> Option<f32> {
    // Some write a unit after it.
    let value = value.trim();
    let end = value
        .find(|c: char| !(c.is_ascii_digit() || "+-.eE".contains(c)))
        .unwrap_or(value.len());
    value[..end].parse::<f32>().ok().filter(|x| x.is_finite())
}

fn whole(value: &str) -> Option<i64> {
    number(value).map(|x| x as i64)
}

fn count(value: &str) -> Option<u64> {
    let value = value.trim();
    let digits = value
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(value.len());
    value[..digits].parse().ok()
}

/// What the reader keeps besides the regions.
#[derive(Default)]
struct Control {
    folder: String,
    note_offset: i32,
    octave_offset: i32,
    switch: Option<i32>,
    controllers: BTreeMap<u32, f32>,
}

/// Which header what is said is under.
#[derive(Clone, Copy, PartialEq)]
enum Under {
    Nothing,
    Control,
    Global,
    Master,
    Group,
    Region,
}

impl Sfz {
    /// Read `text`, with `fetch` to read what it includes.
    pub fn read<'a>(text: &str, fetch: &'a mut Fetch<'a>) -> Self {
        let (said, notes) = text::read(text, fetch);
        let mut sfz = Self {
            notes,
            ..Self::default()
        };
        let mut control = Control::default();
        let (mut global, mut master, mut group) =
            (Region::default(), Region::default(), Region::default());
        let mut region = Region::default();
        let mut under = Under::Nothing;
        for said in said {
            match said {
                Said::Header(name) => {
                    if under == Under::Region {
                        sfz.keep(&region);
                    }
                    under = match name.as_str() {
                        "control" => Under::Control,
                        "global" => {
                            global = Region::default();
                            master = global.clone();
                            group = global.clone();
                            Under::Global
                        }
                        "master" => {
                            master = global.clone();
                            group = global.clone();
                            Under::Master
                        }
                        "group" => {
                            group = master.clone();
                            Under::Group
                        }
                        "region" => {
                            region = group.clone();
                            Under::Region
                        }
                        other => {
                            // Drawn curves, effects, MIDI things.
                            *sfz.ignored.entry(format!("<{other}>")).or_default() += 1;
                            Under::Nothing
                        }
                    };
                }
                Said::Opcode(name, value) => {
                    let known = match under {
                        Under::Nothing => true,
                        Under::Control => control.take(&name, &value),
                        Under::Global => {
                            let known = global.take(&name, &value, &mut control);
                            master = global.clone();
                            group = global.clone();
                            known
                        }
                        Under::Master => {
                            let known = master.take(&name, &value, &mut control);
                            group = master.clone();
                            known
                        }
                        Under::Group => group.take(&name, &value, &mut control),
                        Under::Region => region.take(&name, &value, &mut control),
                    };
                    if !known && sfz.ignored.len() < 1_000 {
                        *sfz.ignored.entry(plain(&name)).or_default() += 1;
                    }
                }
            }
        }
        if under == Under::Region {
            sfz.keep(&region);
        }
        sfz.settle(&control);
        sfz
    }

    fn keep(&mut self, region: &Region) {
        // One over the most, so that it can be said that there were more.
        if self.regions.len() <= MOST_ZONES {
            self.regions.push(region.clone());
        }
    }

    /// Leave out what cannot be played, and say so.
    fn settle(&mut self, control: &Control) {
        if self.regions.len() > MOST_ZONES {
            self.regions.truncate(MOST_ZONES);
            self.notes
                .push(format!("Only the first {MOST_ZONES} regions were taken."));
        }
        let mut left = BTreeMap::<&str, usize>::new();
        let mut out = |why| *left.entry(why).or_default() += 1;
        self.regions.retain(|r| {
            let there = |cc: &u32| match control.controllers.get(cc) {
                Some(value) => *value,
                None => match cc {
                    7 => 100.0,
                    10 => 64.0,
                    11 => 127.0,
                    _ => 0.0,
                },
            };
            let wanted = r
                .wants
                .iter()
                .all(|(cc, [low, high])| (*low..=*high).contains(&there(cc)));
            if r.sample.is_empty() || r.end.is_some_and(|e| e < 0) {
                return false;
            }
            if r.sample.starts_with('*') {
                if r.sample != "*silence" {
                    out("play a wave of the player's own, not a recording");
                }
                return false;
            }
            if r.never || r.high < 0 || r.low > 127 {
                out("are set off by a controller or by playing legato");
                return false;
            }
            if r.switch.is_some() && r.switch != control.switch {
                out("are for another key switch than the one it starts with");
                return false;
            }
            if !wanted {
                out("are for a controller standing somewhere else");
                return false;
            }
            true
        });
        for (why, n) in left {
            let regions = if n == 1 { "region" } else { "regions" };
            self.notes
                .push(format!("{n} {regions} left out that {why}."));
        }
        for r in &mut self.regions {
            r.sample = format!("{}{}", control.folder, r.sample).replace('\\', "/");
            let by = control.note_offset + 12 * control.octave_offset;
            r.low += by;
            r.high += by;
            r.root = r.root.map(|k| k + by);
        }
    }

    pub fn regions(&self) -> usize {
        self.regions.len()
    }

    /// The recordings it plays, each once, as it names them.
    pub fn files(&self) -> Vec<String> {
        let mut seen = std::collections::HashSet::new();
        let names = self.regions.iter().map(|r| r.sample.clone());
        names
            .filter(|s| seen.insert(s.clone()))
            .take(MOST_SOUNDS)
            .collect()
    }

    /// The map it is, now that its recordings are known: `about` is what there
    /// is to say of each of [`files`](Self::files), `None` for one that could
    /// not be read.
    pub fn build(&self, about: &[Option<About>]) -> Import {
        let files = self.files();
        let at: BTreeMap<&str, usize> = files
            .iter()
            .enumerate()
            .map(|(n, f)| (f.as_str(), n))
            .collect();
        let mut map = Map {
            shown: Shown::Zones,
            ..Map::default()
        };
        // Those that could not be read keep their places, and their names.
        map.sounds = files
            .iter()
            .enumerate()
            .map(|(n, file)| match about.get(n).and_then(Option::as_ref) {
                Some(about) => about.info(),
                None => super::map::Info {
                    name: file.rsplit('/').next().unwrap_or(file).into(),
                    ..Default::default()
                },
            })
            .collect();
        let mut chokes = Chokes::default();
        let mut groups: Vec<Group> = Vec::new();
        for r in &self.regions {
            let Some(&sound) = at.get(r.sample.as_str()) else {
                continue;
            };
            let nothing = About::default();
            let about = about
                .get(sound)
                .and_then(Option::as_ref)
                .unwrap_or(&nothing);
            let group = r.group(&mut chokes);
            let n = match groups.iter().position(|g| *g == group) {
                Some(n) => n,
                None if groups.len() < 255 => {
                    groups.push(group);
                    groups.len() - 1
                }
                None => 254,
            };
            let mut zone = r.zone(about);
            zone.sound = sound as u16;
            zone.group = n as u8;
            // Counting up, no number comes twice.
            zone.id = map.zones.len() as u16;
            map.zones.push(zone);
        }
        let sets = shared(&mut groups);
        map.groups = groups;
        map.mend();
        Import { map, sets }
    }
}

/// An opcode without the numbers of the controllers in it: `cutoff_cc74` is one
/// thing that is not done, whichever controller it is.
fn plain(name: &str) -> String {
    let mut out = name
        .trim_end_matches(|c: char| c.is_ascii_digit())
        .to_string();
    if out.len() < name.len() {
        out.push('N');
    }
    out
}

/// The numbers of groups that stop each other, few enough to be kept in a byte.
#[derive(Default)]
pub(super) struct Chokes(Vec<i64>);

impl Chokes {
    pub(super) fn number(&mut self, n: i64) -> u8 {
        if n == 0 {
            return 0;
        }
        let at = self.0.iter().position(|x| *x == n).unwrap_or_else(|| {
            self.0.push(n);
            self.0.len() - 1
        });
        (at + 1).min(255) as u8
    }
}

/// What every group says alike is said once, by the knobs.
pub(super) fn shared(groups: &mut [Group]) -> Vec<(u32, f32)> {
    let mut sets = Vec::new();
    let mut put = |id: u32, value: f32| {
        if let Some(s) = spec(id) {
            sets.push((id, s.fit(value)));
        }
    };
    let Some(first) = groups.first().cloned() else {
        return sets;
    };
    if groups.iter().all(|g| g.shape == first.shape) {
        let shape = first.shape.unwrap_or_default();
        // The knobs have no delay, and their shortest time is none.
        if shape.delay == 0.0 && shape.attack <= 10.0 && shape.hold <= 10.0 {
            put(p::ATTACK, shape.attack.max(NO_TIME));
            put(p::HOLD, shape.hold.max(NO_TIME));
            put(p::DECAY, shape.decay);
            put(p::SUSTAIN, shape.sustain);
            put(p::RELEASE, shape.release);
            groups.iter_mut().for_each(|g| g.shape = None);
        }
    }
    if groups.iter().all(|g| g.touch == first.touch) {
        put(p::TOUCH, first.touch.unwrap_or(1.0));
        groups.iter_mut().for_each(|g| g.touch = None);
    }
    if groups.iter().all(|g| g.sieve == first.sieve) {
        put(p::FILTER, first.sieve.map_or(0.0, |s| s.kind.into()));
        if let Some(s) = first.sieve {
            put(p::CUTOFF, s.cutoff);
            put(p::RESONANCE, s.resonance);
        }
        groups.iter_mut().for_each(|g| g.sieve = None);
    }
    sets
}

impl Control {
    fn take(&mut self, name: &str, value: &str) -> bool {
        match name {
            "default_path" => self.folder = value.into(),
            "note_offset" => self.note_offset = whole(value).unwrap_or(0).clamp(-127, 127) as i32,
            "octave_offset" => self.octave_offset = whole(value).unwrap_or(0).clamp(-10, 10) as i32,
            _ => {
                let Some(cc) = name.strip_prefix("set_cc").and_then(|n| n.parse().ok()) else {
                    // Names for controllers and keys are nothing to be missed.
                    return name.starts_with("label_") || name.starts_with("hint_");
                };
                self.controllers.insert(cc, number(value).unwrap_or(0.0));
            }
        }
        true
    }
}

impl Region {
    /// Take one opcode. Whether it is one that is known.
    fn take(&mut self, name: &str, value: &str, control: &mut Control) -> bool {
        let key = || note(value).map(|k| k.clamp(-1, 128));
        let vel = || whole(value).map(|v| v.clamp(0, 127) as i32);
        let f = |to: &mut f32| {
            if let Some(x) = number(value) {
                *to = x;
            }
        };
        match name {
            "sample" => self.sample = value.into(),
            "default_path" => control.folder = value.into(),
            "key" => {
                if let Some(k) = key() {
                    (self.low, self.high, self.root) = (k, k, Some(k));
                }
            }
            "lokey" => self.low = key().unwrap_or(self.low),
            "hikey" => self.high = key().unwrap_or(self.high),
            "pitch_keycenter" => self.root = key(),
            "lovel" => self.soft = vel().unwrap_or(self.soft),
            "hivel" => self.hard = vel().unwrap_or(self.hard),
            "xfin_lokey" => self.in_key[0] = key(),
            "xfin_hikey" => self.in_key[1] = key(),
            "xfout_lokey" => self.out_key[0] = key(),
            "xfout_hikey" => self.out_key[1] = key(),
            "xfin_lovel" => self.in_vel[0] = vel(),
            "xfin_hivel" => self.in_vel[1] = vel(),
            "xfout_lovel" => self.out_vel[0] = vel(),
            "xfout_hivel" => self.out_vel[1] = vel(),
            "transpose" => {
                self.transpose = whole(value).unwrap_or(0).clamp(-127, 127) as i32;
            }
            "tune" | "pitch" => f(&mut self.tune),
            "pitch_keytrack" => f(&mut self.follow),
            "volume" | "gain" => f(&mut self.volume),
            "amplitude" => {
                if let Some(x) = number(value) {
                    self.volume = 20.0 * (x / 100.0).max(1e-5).log10();
                }
            }
            "pan" => f(&mut self.pan),
            "offset" => self.offset = count(value).unwrap_or(0),
            "end" => self.end = whole(value).filter(|e| *e != 0),
            "loop_mode" | "loopmode" => {
                self.looped = match value {
                    "no_loop" => Some(Loop::None),
                    "one_shot" => Some(Loop::OneShot),
                    "loop_continuous" => Some(Loop::Forward),
                    "loop_sustain" => Some(Loop::Held),
                    _ => None,
                }
            }
            "loop_type" => self.there_and_back = value == "alternate",
            "loop_start" | "loopstart" => self.loop_start = count(value),
            "loop_end" | "loopend" => self.loop_end = count(value),
            "loop_crossfade" => f(&mut self.cross),
            "direction" => self.back = value == "reverse",
            "ampeg_delay" => f(&mut self.shape.delay),
            "ampeg_attack" => f(&mut self.shape.attack),
            "ampeg_hold" => f(&mut self.shape.hold),
            "ampeg_decay" => f(&mut self.shape.decay),
            "ampeg_sustain" => {
                if let Some(x) = number(value) {
                    self.shape.sustain = x / 100.0;
                }
            }
            "ampeg_release" => f(&mut self.shape.release),
            "seq_length" => self.turns = count(value).unwrap_or(1).clamp(1, 255) as u32,
            "seq_position" => self.turn = count(value).unwrap_or(1).clamp(1, 255) as u32,
            "lorand" => f(&mut self.chance[0]),
            "hirand" => f(&mut self.chance[1]),
            "group" | "polyphony_group" => self.choke = whole(value).unwrap_or(0),
            "off_by" | "offby" => self.choked_by = whole(value).unwrap_or(0),
            "off_mode" => self.gently = value == "normal",
            "trigger" => {
                self.on_release = value == "release" || value == "release_key";
                self.never = value == "legato";
            }
            "fil_type" | "filtype" => {
                self.sieve = match value {
                    "lpf_1p" => Some(FilterKind::Low6),
                    "lpf_2p" | "lpf_2p_sv" => Some(FilterKind::Low12),
                    "lpf_4p" | "lpf_6p" => Some(FilterKind::Low24),
                    "hpf_1p" => Some(FilterKind::High6),
                    "hpf_2p" | "hpf_2p_sv" => Some(FilterKind::High12),
                    "hpf_4p" | "hpf_6p" => Some(FilterKind::High24),
                    "bpf_1p" | "bpf_2p" | "bpf_2p_sv" => Some(FilterKind::Band),
                    "brf_1p" | "brf_2p" | "brf_2p_sv" => Some(FilterKind::Notch),
                    _ => return false,
                }
            }
            "cutoff" => self.cutoff = number(value),
            "resonance" => f(&mut self.resonance),
            "amp_veltrack" => f(&mut self.touch),
            "sw_last" => self.switch = key(),
            "sw_default" => control.switch = key(),
            // Where the switches are, and what they are called.
            "sw_lokey" | "sw_hikey" | "sw_label" => {}
            _ => return self.controller(name, value),
        }
        true
    }

    /// Those with a controller's number in them.
    fn controller(&mut self, name: &str, value: &str) -> bool {
        let of = |head: &str| name.strip_prefix(head).and_then(|n| n.parse::<u32>().ok());
        let at = number(value).unwrap_or(0.0);
        if of("on_locc").or(of("on_hicc")).is_some() {
            self.never = true;
            return true;
        }
        let (cc, side) = match (of("locc"), of("hicc")) {
            (Some(cc), _) => (cc, 0),
            (_, Some(cc)) => (cc, 1),
            _ => return false,
        };
        if self.wants.len() < 64 {
            let k = self
                .wants
                .iter()
                .position(|w| w.0 == cc)
                .unwrap_or_else(|| {
                    self.wants.push((cc, [0.0, 127.0]));
                    self.wants.len() - 1
                });
            self.wants[k].1[side] = at;
        }
        true
    }

    fn group(&self, chokes: &mut Chokes) -> Group {
        let kind = self.sieve.unwrap_or(FilterKind::Low12);
        Group {
            name: String::new(),
            gain: 0.0,
            choke: chokes.number(self.choke),
            choked_by: chokes.number(self.choked_by),
            gently: self.gently,
            shape: Some(Shape {
                release: self.shape.release.max(0.005),
                decay: self.shape.decay.max(0.005),
                ..self.shape
            }),
            // Without a cutoff there is no filter, whatever it is.
            sieve: self.cutoff.map(|cutoff| Sieve {
                kind: kind as u8,
                cutoff,
                resonance: self.resonance,
            }),
            touch: Some((self.touch / 100.0).clamp(0.0, 1.0)),
        }
    }

    fn zone(&self, about: &About) -> Zone {
        let within = |k: i32| k.clamp(0, 127) as u8;
        let root = self
            .root
            .or(about.root.map(|r| i32::from(r.0)))
            .unwrap_or(60);
        // How far a fade reaches in from the edge the zone has.
        let over = |edge: i32, inner: Option<i32>| match inner {
            Some(inner) => edge.abs_diff(inner).min(127) as u8,
            None => 0,
        };
        let (mut low, mut high) = (self.low, self.high);
        low = self.in_key[0].map_or(low, |k| low.max(k));
        high = self.out_key[1].map_or(high, |k| high.min(k));
        let (mut soft, mut hard) = (self.soft, self.hard);
        soft = self.in_vel[0].map_or(soft, |v| soft.max(v));
        hard = self.out_vel[1].map_or(hard, |v| hard.min(v));
        let mut zone = Zone {
            root: within(root),
            // A root off the keyboard is made up for in the tune.
            tune: self.tune
                + 100.0 * self.transpose as f32
                + (within(root) as f32 - root as f32) * self.follow,
            follow: self.follow,
            low: within(low),
            high: within(high),
            fade: [over(low, self.in_key[1]), over(high, self.out_key[0])],
            soft: within(soft),
            hard: within(hard),
            vel_fade: [over(soft, self.in_vel[1]), over(hard, self.out_vel[0])],
            gain: self.volume,
            pan: self.pan / 100.0,
            start: self.offset,
            // Its end is the last sample, and ours is the one after.
            end: self.end.map_or(0, |e| e as u64 + 1),
            back: self.back,
            turn: match self.turns > 1 {
                true => [self.turn as u8, self.turns as u8],
                false => [0; 2],
            },
            chance: self.chance,
            on_release: self.on_release,
            ..Zone::default()
        };
        let own = about.looped;
        let looped = self.looped.unwrap_or(match own {
            Some(_) => Loop::Forward,
            None => Loop::None,
        });
        zone.whole = looped == Loop::OneShot;
        zone.looped = match looped {
            Loop::None | Loop::OneShot => Looped::Off,
            Loop::Forward if self.there_and_back || own.is_some_and(|o| o.2) => Looped::Both,
            Loop::Forward => Looped::Forward,
            Loop::Held => Looped::Held,
        };
        if zone.looped != Looped::Off {
            zone.loop_start = self.loop_start.or(own.map(|o| o.0)).unwrap_or(0);
            zone.loop_end = self
                .loop_end
                .map(|e| e + 1)
                .or(own.map(|o| o.1))
                .unwrap_or(0);
            zone.cross = (self.cross.clamp(0.0, 60.0) * about.rate as f32) as u64;
        }
        zone
    }
}

#[cfg(test)]
mod tests;
