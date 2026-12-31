//! **The instrument**: sixteen [`Voice`]s, or one that glides; the keys, the
//! wheel, the pedal and each note's own expression; the drawing it is handed
//! ([`Desk`]); and what an editor is shown ([`watch`]).

use std::sync::Arc;

use applause_plugin::{
    Inbox, NoteEvent, NoteExpr, ParamInfo, Plugin, PluginKind, Slurs, TakesState, Watch,
};

use super::draw::{Drawing, Drawn};
use super::engine::Tools;
use super::params::{self, param as p, Values};
use super::quality::{Quality, Setup};
use super::sources;
use super::voice::{Envelopes, Shared, Voice, SHOWN};

/// The most voices there are.
pub const VOICES: usize = 16;

/// How long a note takes to fade away when its voice is taken for another:
/// long enough not to click, short enough not to be heard as a note.
pub const CUT: f32 = 0.005;

/// What an editor is told, in order, then [`SHOWN`] partials' levels.
pub mod watch {
    pub const SOUNDING: usize = 0;
    pub const MORPH_X: usize = 1;
    pub const MORPH_Y: usize = 2;
    pub const VOWEL: usize = 3;
    pub const CUTOFF_1: usize = 4;
    pub const CUTOFF_2: usize = 5;
    pub const PITCH: usize = 6;
    pub const PARTIALS: usize = 7;
    /// How many of the voices are sounding.
    pub const VOICES: usize = 8;
    pub const LEVELS: usize = 9;
}

/// How often the editor is told, in samples.
const TELL_EVERY: usize = 1024;

/// Where a new drawing is left. See [`Plugin::takes_state`].
#[derive(Default)]
pub struct Desk(Inbox<Drawn>);

impl TakesState for Desk {
    fn put_state(&self, state: Option<&[u8]>) {
        // A drawing that cannot be read is the one it starts with.
        let drawing = state.and_then(Drawing::from_bytes).unwrap_or_default();
        self.0.put(Box::new(Drawn::new(&drawing)));
    }
}

pub struct SpectralSynth {
    values: Values,
    envelopes: Envelopes,
    stale: bool,
    rate: f32,
    tools: Vec<Tools>,
    voices: Vec<Voice>,
    /// Notes whose voices were taken for new ones, fading away: as many as
    /// there are voices, so that a whole chord can be taken at once.
    fading: Vec<Voice>,
    desk: Arc<Desk>,
    drawn: Box<Drawn>,
    edition: u32,
    watch: Arc<Watch>,
    reading: Vec<f32>,
    since_told: usize,
    wheel: f32,
    pressure: f32,
    bend: f32,
    pedal: bool,
    slurs: Slurs,
    /// The keys down, oldest first, for one voice playing the newest.
    keys: [u8; 16],
    down: usize,
    /// The last note begun, in semitones, for a glide to start from.
    last: Option<f32>,
    born: u64,
    seed: u32,
}

/// The first of its chances.
const SEED: u32 = 0x1234_5678;

impl Default for SpectralSynth {
    fn default() -> Self {
        Self::new()
    }
}

impl SpectralSynth {
    pub fn new() -> SpectralSynth {
        // Everything that is made once, made now, off the audio thread.
        sources::ready();
        let values = Values::default();
        params::spec(0);
        let rate = 48_000.0;
        let mut synth = SpectralSynth {
            envelopes: Envelopes::new(&values, rate),
            values,
            stale: false,
            rate,
            tools: Vec::new(),
            voices: Vec::new(),
            fading: Vec::new(),
            desk: Arc::new(Desk::default()),
            drawn: Box::default(),
            edition: 0,
            watch: Watch::new(watch::LEVELS + SHOWN),
            reading: vec![0.0; watch::LEVELS + SHOWN],
            since_told: 0,
            wheel: 0.0,
            pressure: 0.0,
            bend: 0.0,
            pedal: false,
            slurs: Slurs::default(),
            keys: [0; 16],
            down: 0,
            last: None,
            born: 0,
            seed: SEED,
        };
        synth.build(rate);
        synth
    }

    fn build(&mut self, rate: f32) {
        self.rate = rate;
        self.tools = Quality::ALL.iter().map(|&q| Tools::new(q, rate)).collect();
        self.voices = (0..VOICES).map(|_| Voice::new(rate)).collect();
        self.fading = (0..VOICES).map(|_| Voice::new(rate)).collect();
        self.envelopes = Envelopes::new(&self.values, rate);
    }

    pub fn values(&self) -> &Values {
        &self.values
    }

    /// How many voices are sounding.
    pub fn sounding(&self) -> usize {
        self.voices.iter().filter(|v| v.active).count()
    }

    fn mono(&self) -> bool {
        self.values.pick(p::PLAY) > 0
    }

    fn note_on(&mut self, note: u8, velocity: f32) {
        let mono = self.mono();
        let legato = self.values.pick(p::PLAY) == 2;
        let held = self.down > 0;
        if mono {
            self.push_key(note);
        }
        let shared = Shared {
            values: &self.values,
            drawn: &self.drawn,
            edition: self.edition,
            envelopes: &self.envelopes,
            rate: self.rate,
            wheel: self.wheel,
            pressure: self.pressure,
            bend: self.bend,
        };
        let quality = self.values.pick(p::QUALITY).min(2);
        let setup: Setup = self.tools[quality].setup;
        self.born += 1;
        self.seed = self
            .seed
            .wrapping_mul(1_664_525)
            .wrapping_add(1_013_904_223);
        let semis = f32::from(note);
        let glide = self.last.map_or(0.0, |last| last - semis);
        self.last = Some(semis);
        if mono {
            // One voice: struck again, or, legato, only moved while another
            // key is down.
            let v = &mut self.voices[0];
            match v.active {
                true => v.go_to(&shared, note, velocity, !(legato && held)),
                false => v.start(
                    &shared, setup, quality, note, velocity, self.born, self.seed, glide,
                ),
            }
            return;
        }
        let most = (self.values.get(p::VOICES) as usize).clamp(1, VOICES);
        let voices = &mut self.voices[..most];
        // The same key struck again takes its own voice; then a free one; then
        // the quietest of those let go; then the oldest.
        let pick = voices
            .iter()
            .position(|v| v.active && v.note == note)
            .or_else(|| voices.iter().position(|v| !v.active))
            .or_else(|| {
                voices
                    .iter()
                    .enumerate()
                    .filter(|(_, v)| v.is_released())
                    .min_by(|a, b| a.1.loudness().total_cmp(&b.1.loudness()))
                    .map(|(k, _)| k)
            })
            .or_else(|| (0..most).min_by_key(|&k| voices[k].born))
            .unwrap_or(0);
        if voices[pick].active {
            // What it was playing goes on in a spare voice, fading away under
            // the new note, instead of stopping dead: that would click. If
            // every spare is fading already, the one nearest its end.
            let spare = self
                .fading
                .iter()
                .position(|v| !v.active)
                .or_else(|| {
                    let left = |k: &usize| self.fading[*k].left();
                    (0..self.fading.len()).min_by(|a, b| left(a).total_cmp(&left(b)))
                })
                .unwrap_or(0);
            std::mem::swap(&mut voices[pick], &mut self.fading[spare]);
            self.fading[spare].cut(CUT, self.rate);
        }
        voices[pick].start(
            &shared, setup, quality, note, velocity, self.born, self.seed, glide,
        );
    }

    /// Go on to `note` with the voice that has `from`, as one key after another
    /// does in legato. Whether there was one.
    fn slur(&mut self, from: u8, note: u8) -> bool {
        let shared = Shared {
            values: &self.values,
            drawn: &self.drawn,
            edition: self.edition,
            envelopes: &self.envelopes,
            rate: self.rate,
            wheel: self.wheel,
            pressure: self.pressure,
            bend: self.bend,
        };
        let has = |v: &&mut Voice| v.active && v.down && v.note == from;
        let Some(v) = self.voices.iter_mut().filter(has).min_by_key(|v| v.born) else {
            return false;
        };
        self.born += 1;
        v.born = self.born;
        v.slur(&shared, note);
        self.last = Some(f32::from(note));
        if self.mono() {
            self.push_key(note);
        }
        true
    }

    fn note_off(&mut self, note: u8) {
        // Whatever it is playing now: a key let go of while it played poly
        // and struck again once it is mono must not be gone back to.
        self.pop_key(note);
        let mono = self.mono();
        // In mono, the voices a poly sound left sounding; in poly, all.
        for v in &mut self.voices[usize::from(mono)..] {
            if v.active && v.down && v.note == note {
                match self.pedal {
                    true => {
                        v.down = false;
                        v.sustained = true;
                    }
                    false => v.release(),
                }
            }
        }
        if mono {
            let shared = Shared {
                values: &self.values,
                drawn: &self.drawn,
                edition: self.edition,
                envelopes: &self.envelopes,
                rate: self.rate,
                wheel: self.wheel,
                pressure: self.pressure,
                bend: self.bend,
            };
            let v = &mut self.voices[0];
            if v.note != note || !v.down {
                return;
            }
            // Back to the key still down, if one is.
            match self.down {
                0 if self.pedal => {
                    v.down = false;
                    v.sustained = true;
                }
                0 => v.release(),
                d => {
                    let back = self.keys[d - 1];
                    let strike = self.values.pick(p::PLAY) == 1;
                    v.go_to(&shared, back, v.velocity, strike);
                    self.last = Some(f32::from(back));
                }
            }
        }
    }

    fn push_key(&mut self, note: u8) {
        self.pop_key(note);
        if self.down == self.keys.len() {
            self.keys.copy_within(1.., 0);
            self.down -= 1;
        }
        self.keys[self.down] = note;
        self.down += 1;
    }

    fn pop_key(&mut self, note: u8) {
        if let Some(k) = self.keys[..self.down].iter().position(|&n| n == note) {
            self.keys.copy_within(k + 1..self.down, k);
            self.down -= 1;
        }
    }

    fn pedal_up(&mut self) {
        self.pedal = false;
        for v in &mut self.voices {
            if v.sustained {
                v.sustained = false;
                v.release();
            }
        }
    }

    fn event(&mut self, e: &NoteEvent) {
        match *e {
            NoteEvent::On {
                pitch, velocity, ..
            } if velocity > 0.0 => {
                let from = self.slurs.arrives(pitch);
                if !from.is_some_and(|from| self.slur(from, pitch)) {
                    self.note_on(pitch, velocity.clamp(0.0, 1.0));
                }
            }
            NoteEvent::Off { pitch, .. } if self.slurs.leaves(pitch) => self.pop_key(pitch),
            NoteEvent::On { pitch, .. } | NoteEvent::Off { pitch, .. } => self.note_off(pitch),
            NoteEvent::Slur { .. } => self.slurs.hear(e),
            NoteEvent::Cc {
                controller, value, ..
            } => match controller {
                1 => self.wheel = f32::from(value) / 127.0,
                64 if value >= 64 => self.pedal = true,
                64 => self.pedal_up(),
                120 | 123 => self.all_notes_off(),
                _ => {}
            },
            NoteEvent::PitchBend { value, .. } => {
                self.bend = (f32::from(value) / 8192.0).clamp(-1.0, 1.0)
            }
            NoteEvent::ChannelPressure { value, .. } => self.pressure = f32::from(value) / 127.0,
            NoteEvent::Expression {
                pitch,
                which,
                value,
                ..
            } => {
                let v = self
                    .voices
                    .iter_mut()
                    .filter(|v| v.active && v.note == pitch)
                    .max_by_key(|v| v.born);
                if let Some(v) = v {
                    match which {
                        NoteExpr::Tuning => v.tune = value.clamp(-48.0, 48.0),
                        NoteExpr::Modulation => v.modulation = value.clamp(0.0, 1.0),
                        NoteExpr::Pressure => v.pressure = value.clamp(0.0, 1.0),
                    }
                }
            }
            _ => {}
        }
    }

    fn render(&mut self, l: &mut [f32], r: &mut [f32]) {
        let shared = Shared {
            values: &self.values,
            drawn: &self.drawn,
            edition: self.edition,
            envelopes: &self.envelopes,
            rate: self.rate,
            wheel: self.wheel,
            pressure: self.pressure,
            bend: self.bend,
        };
        let all = self.voices.iter_mut().chain(&mut self.fading);
        for v in all.filter(|v| v.active) {
            v.play(&shared, &mut self.tools[v.quality], l, r);
        }
    }

    fn tell(&mut self, n: usize) {
        self.since_told += n;
        if !self.watch.on() || self.since_told < TELL_EVERY {
            return;
        }
        self.since_told = 0;
        let sounding = self.sounding() as f32;
        let r = &mut self.reading;
        r.fill(0.0);
        let newest = self
            .voices
            .iter()
            .filter(|v| v.active)
            .max_by_key(|v| v.born);
        r[watch::VOICES] = sounding;
        if let Some(v) = newest {
            r[watch::SOUNDING] = 1.0;
            r[watch::MORPH_X] = v.morph[0];
            r[watch::MORPH_Y] = v.morph[1];
            r[watch::VOWEL] = v.vowel;
            r[watch::CUTOFF_1] = v.cutoffs[0];
            r[watch::CUTOFF_2] = v.cutoffs[1];
            r[watch::PITCH] = f32::from(v.note);
            r[watch::PARTIALS] = v.count as f32;
            r[watch::LEVELS..].copy_from_slice(&v.shown);
        }
        self.watch.tell(r);
    }
}

impl Plugin for SpectralSynth {
    fn kind(&self) -> PluginKind {
        PluginKind::Instrument
    }

    fn name(&self) -> &str {
        "Spectral Synth"
    }

    fn prepare(&mut self, sample_rate: f32, _max_block: usize) {
        let rate = sample_rate.clamp(8_000.0, 384_000.0);
        if rate != self.rate || self.voices.is_empty() {
            self.build(rate);
        }
        // As new: no note, and the first chance the first again.
        for v in self.voices.iter_mut().chain(&mut self.fading) {
            *v = Voice::new(rate);
        }
        self.all_notes_off();
        (self.wheel, self.pressure, self.bend) = (0.0, 0.0, 0.0);
        (self.born, self.seed, self.since_told) = (0, SEED, 0);
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], notes: &[NoteEvent]) {
        l.fill(0.0);
        r.fill(0.0);
        if self.desk.0.take(&mut self.drawn) {
            self.edition = self.edition.wrapping_add(1);
        }
        if self.stale {
            self.envelopes = Envelopes::new(&self.values, self.rate);
            self.stale = false;
        }
        let n = l.len().min(r.len());
        let mut at = 0;
        for e in notes {
            let f = (e.frame() as usize).min(n);
            if f > at {
                self.render(&mut l[at..f], &mut r[at..f]);
                at = f;
            }
            self.event(e);
        }
        if at < n {
            self.render(&mut l[at..n], &mut r[at..n]);
        }
        self.tell(n);
    }

    fn params(&self) -> Vec<ParamInfo> {
        self.values.infos()
    }

    fn set_param(&mut self, id: u32, value: f32) {
        if self.values.set(id, value) {
            self.stale = true;
        }
    }

    fn watch(&self) -> Option<Arc<Watch>> {
        Some(Arc::clone(&self.watch))
    }

    fn takes_state(&self) -> Option<Arc<dyn TakesState>> {
        Some(self.desk.clone())
    }

    fn all_notes_off(&mut self) {
        self.slurs.forget();
        self.pedal = false;
        self.down = 0;
        self.last = None;
        for v in &mut self.voices {
            v.sustained = false;
            v.release();
        }
    }
}
