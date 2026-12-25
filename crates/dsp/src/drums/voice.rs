//! **One hit, sounding.** A voice holds one of every part from
//! [`super::parts`]; a model switches on the ones it wants and sets them up.
//! After them comes the same short chain for every drum: drive, a lower sample
//! rate, two filters, and the way out (level, pan, and a fade for when
//! something chokes it).

use super::parts::*;

/// Pitch glide, level and pan are worked out this often, counted from the
/// voice's *own* first sample — so a hit sounds the same however the host
/// happens to cut up its blocks. The sound itself is made a whole tick ahead
/// and handed out as it is asked for, for the same reason.
pub const TICK: usize = 16;

/// What the rest of the machine does to a voice while it sounds.
#[derive(Clone, Copy)]
pub struct Live {
    /// The slot's level knob, as a gain.
    pub gain: f32,
    /// Its pan knob, `-1..=1`, added to where the kit has the drum.
    pub pan: f32,
    /// Pitch bend, as a ratio.
    pub bend: f32,
}

#[derive(Clone, Copy)]
pub struct Voice {
    pub active: bool,
    /// Which slot it belongs to, and which note played it.
    pub slot: u8,
    pub note: u8,
    /// Counts hits, so the oldest can be found.
    pub born: u32,
    /// This note's own tuning (a per-note bend), as a ratio.
    pub tuning: f32,
    pub sr: f32,
    age: usize,

    // --- the parts ---
    pub osc: [Osc; 3],
    oscs: usize,
    pub modes: Modes,
    pub metal: Metal,
    pub hiss: Hiss,
    pub band: [Band; 4],
    bands: usize,
    /// The bands' filters, gathered from them when the voice starts.
    rows: [Filters; 2],
    /// At a high sample rate, what keeps the bands to what can be heard.
    pub air: Option<Svf>,
    pub rng: Rng,

    // --- the chain ---
    drive: f32,
    makeup: f32,
    last: f32,
    crush_rate: f32,
    crush_steps: f32,
    crush_at: f32,
    crush_held: f32,
    /// The tick being handed out.
    ready: Tick,
    filters: [Option<Svf>; 2],
    front: f32,
    front_k: f32,
    /// Which parts are still worth running, settled once a tick.
    osc_on: [bool; 3],
    band_on: [bool; 4],
    /// Peak level at full velocity, then velocity, then the kit's level.
    pub level: f32,
    /// Where the kit has it, `-1..=1`.
    pub pan: f32,
    /// How much of it the room hears.
    pub room: f32,
    heard: [f32; 2],
    out: [f32; 2],
    to: [f32; 2],
    fade: f32,
    fade_step: f32,
}

impl Voice {
    pub const OFF: Voice = Voice {
        active: false,
        slot: 0,
        note: 0,
        born: 0,
        tuning: 1.0,
        sr: 48_000.0,
        age: 0,
        osc: [Osc::OFF; 3],
        oscs: 0,
        modes: Modes::OFF,
        metal: Metal::OFF,
        hiss: Hiss::OFF,
        band: [Band::OFF; 4],
        bands: 0,
        rows: [Filters::OFF; 2],
        air: None,
        rng: Rng::ZERO,
        drive: 0.0,
        makeup: 1.0,
        last: 0.0,
        crush_rate: 0.0,
        crush_steps: 0.0,
        crush_at: 1.0,
        crush_held: 0.0,
        ready: [0.0; TICK],
        filters: [None; 2],
        front: 0.0,
        front_k: 0.0,
        osc_on: [false; 3],
        band_on: [false; 4],
        level: 1.0,
        pan: 0.0,
        room: 1.0,
        heard: [0.0; 2],
        out: [0.0; 2],
        to: [0.0; 2],
        fade: 1.0,
        fade_step: 0.0,
    };

    /// One more oscillator (there is room for three).
    pub fn add_osc(&mut self, osc: Osc) -> &mut Osc {
        let i = self.oscs.min(self.osc.len() - 1);
        self.oscs = i + 1;
        self.osc[i] = osc;
        &mut self.osc[i]
    }
    /// One more band of noise (there is room for four).
    pub fn add_band(&mut self, band: Band) -> &mut Band {
        let i = self.bands.min(self.band.len() - 1);
        self.bands = i + 1;
        self.band[i] = band;
        self.band[i].rng = Rng::new(self.rng.draw());
        &mut self.band[i]
    }
    /// Distort: 0 is clean, 1 is a wall. Takes the parts at `into` times
    /// their level, which should bring their peak to about 1; the peak then
    /// stays where it was, so what grows is the body behind it.
    pub fn distort(&mut self, amount: f32, into: f32) {
        self.makeup = into;
        if amount > 0.01 {
            let drive = 10f32.powf(amount * 1.9) - 0.4;
            self.drive = drive * into;
            self.makeup = 1.0 / soft(drive, drive);
        }
    }
    /// Hold the sound at `hz` samples a second, in `bits` bits.
    pub fn crush(&mut self, hz: f32, bits: f32) {
        self.crush_rate = (hz / self.sr).min(1.0);
        self.crush_steps = 2f32.powf(bits - 1.0);
    }
    /// The same, for a whole kit: a model that is already crushed stays as it
    /// was made.
    pub fn crush_if_clean(&mut self, hz: f32, bits: f32) {
        if self.crush_rate == 0.0 {
            self.crush(hz, bits);
        }
    }
    /// Start `more` louder than it goes on, for about `secs`.
    pub fn punch(&mut self, more: f32, secs: f32) {
        self.front = more;
        self.front_k = relax(secs, self.sr);
    }
    /// One more filter at the end of the chain (there is room for two).
    pub fn through(&mut self, f: Svf) {
        let n = self.filters[0].is_some() as usize;
        self.filters[n] = Some(f);
    }

    /// Stop within `secs`, without a click.
    pub fn choke(&mut self, secs: f32) {
        let step = 1.0 / (secs * self.sr).max(1.0);
        self.fade_step = self.fade_step.max(step);
    }
    pub fn fading(&self) -> bool {
        self.fade_step > 0.0
    }
    /// Roughly how loud it still is, for choosing which voice to give up.
    pub fn loudness(&self) -> f32 {
        self.left() * self.level * self.fade
    }

    /// What it last added to the two sides.
    pub fn last_out(&self) -> [f32; 2] {
        self.heard
    }

    /// How loud the parts can still be, before the chain.
    fn left(&self) -> f32 {
        let osc = self.osc[..self.oscs].iter().map(Osc::left);
        let band = self.band[..self.bands].iter().map(Band::left);
        osc.chain(band).fold(self.modes.left(), f32::max)
    }

    /// The level a part stops being worth running at. Drive lifts a tail that
    /// is nearly over, so it has to be let run until it really is.
    fn floor(&self) -> f32 {
        SILENCE / (self.drive * self.makeup).max(self.makeup).max(1.0)
    }

    fn tick(&mut self, live: Live) {
        let rate = live.bend * self.tuning;
        self.modes.tick(rate);
        self.osc[..self.oscs].iter_mut().for_each(Osc::tick);
        self.band[..self.bands]
            .iter_mut()
            .for_each(|b| b.env.tick());
        self.rows.iter_mut().for_each(Filters::tick);
        if self.age == 0 {
            let row = |n: usize| Filters::new(std::array::from_fn(|i| self.band[i].f[n]));
            self.rows = [row(0), row(1)];
        }
        if self.front.abs() < 1e-6 {
            self.front = 0.0;
        }
        let place = super::place(self.pan + live.pan);
        for side in 0..2 {
            let to = self.level * place[side] * live.gain;
            // Where the last tick was on its way to, this one starts.
            self.out[side] = if self.age == 0 { to } else { self.to[side] };
            self.to[side] = to;
        }
        let floor = self.floor();
        self.osc_on = std::array::from_fn(|i| i < self.oscs && self.osc[i].left() > floor);
        self.band_on = std::array::from_fn(|i| i < self.bands && self.band[i].left() > floor);
        if self.left() <= floor {
            // Whatever the filters still hold goes in two milliseconds.
            self.choke(0.002);
        }
    }

    /// Add this hit to `out`, and what the room hears of it to `room`.
    pub fn add(&mut self, out: [&mut [f32]; 2], room: &mut [f32], live: Live) {
        let [l, r] = out;
        let mut done = 0;
        while done < l.len() && self.active {
            let from = self.age % TICK;
            if from == 0 {
                self.tick(live);
                self.ready = self.sound(live.bend * self.tuning);
            }
            let n = (TICK - from).min(l.len() - done);
            let buf = &mut self.ready[from..from + n];
            if self.fade_step > 0.0 {
                for x in buf.iter_mut() {
                    *x *= self.fade;
                    self.fade = (self.fade - self.fade_step).max(0.0);
                }
            }
            let step = std::array::from_fn(|i| (self.to[i] - self.out[i]) / TICK as f32);
            let [a, b]: [f32; 2] = self.out;
            let [da, db]: [f32; 2] = step;
            let sides = l[done..done + n].iter_mut().zip(&mut r[done..done + n]);
            for (i, ((l, r), room)) in sides.zip(&mut room[done..done + n]).enumerate() {
                let at = (from + i) as f32;
                let (a, b) = (buf[i] * (a + da * at), buf[i] * (b + db * at));
                *l += a;
                *r += b;
                *room += (a + b) * self.room;
                self.heard = [a, b];
            }
            self.age += n;
            done += n;
            self.active = self.fade > 0.0;
        }
    }

    /// The next tick, before level, pan and fade.
    fn sound(&mut self, rate: f32) -> Tick {
        let mut out = [0.0; TICK];
        let mut hit = [0.0; TICK];
        if self.band_on != [false; 4] {
            let (mut hiss, mut metal) = ([0.0; TICK], [0.0; TICK]);
            self.hiss.fill(&mut hiss, &mut self.rng);
            if self.metal.on() {
                self.metal.fill(&mut metal, rate);
            }
            let mut raw = [[0.0; TICK]; 4];
            for i in 0..self.bands {
                if self.band_on[i] {
                    raw[i] = self.band[i].raw(&hiss, &metal);
                }
            }
            band_sum(&mut hit, &raw, &mut self.rows);
            if let Some(air) = &mut self.air {
                hit.iter_mut().for_each(|x| *x = air.step(*x));
            }
            out = hit;
        }
        self.modes.add(&mut out, &hit);
        for (o, on) in self.osc.iter_mut().zip(self.osc_on) {
            if on {
                o.add(&mut out, rate);
            }
        }
        let buf = &mut out;
        if self.drive == 0.0 {
            buf.iter_mut().for_each(|x| *x *= self.makeup);
        } else {
            // [`soft`], with each root taken once instead of twice.
            let (mut now, mut root) = ([0.0f32; TICK + 1], [0.0f32; TICK + 1]);
            now[0] = self.last;
            for (now, x) in now[1..].iter_mut().zip(buf.iter()) {
                *now = x * self.drive;
            }
            for i in 0..=TICK {
                root[i] = (1.0 + now[i] * now[i]).sqrt();
            }
            for i in 0..TICK {
                buf[i] = (now[i] + now[i + 1]) / (root[i] + root[i + 1]) * self.makeup;
            }
            self.last = now[TICK];
        }
        if self.crush_rate > 0.0 {
            self.crushed(buf);
        }
        if self.front != 0.0 {
            for x in buf.iter_mut() {
                *x *= 1.0 + self.front;
                self.front *= self.front_k;
            }
        }
        filter(&mut self.filters, buf);
        out
    }

    fn crushed(&mut self, buf: &mut [f32]) {
        for x in buf {
            self.crush_at += self.crush_rate;
            if self.crush_at >= 1.0 {
                self.crush_at -= 1.0;
                // Rounded, by being made too big to have a fraction.
                let next = (*x * self.crush_steps + BIG - BIG) / self.crush_steps;
                // The step lands somewhere between two samples; share it out.
                let late = (self.crush_at / self.crush_rate).min(1.0);
                *x = self.crush_held * (1.0 - late) + next * late;
                self.crush_held = next;
            } else {
                *x = self.crush_held;
            }
        }
    }
}

/// **Soft clipping that does not alias**: `x / √(1 + x²)`, averaged over the
/// line between the last sample and this one instead of taken at a point.
///
/// That average is the difference of the curve's integral `√(1 + x²)` over the
/// step — normally a division that falls apart when the two samples are close.
/// For this curve the difference cancels into the form below, which is exact
/// everywhere; that is why this curve and not a `tanh`.
#[inline]
pub fn soft(last: f32, now: f32) -> f32 {
    (last + now) / ((1.0 + last * last).sqrt() + (1.0 + now * now).sqrt())
}
