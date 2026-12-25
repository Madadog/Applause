//! **The gain and the stereo tool**: how loud, how wide, and which way round.
//!
//! Everything the stereo tool does to the two sides but one thing is a table
//! of four numbers, how much of each goes to each, so it is one table that
//! glides however many knobs are turned. The one thing is the bottom, which is
//! brought to the middle by cutting it out of the difference between the sides.

use applause_plugin::{NoteEvent, ParamInfo, Plugin, PluginKind};

use super::common::*;

/// How much of each side goes to each: left to left, right to left, left to
/// right, right to right.
type Table = [f32; 4];

/// First `a`, then `b`.
fn then(a: Table, b: Table) -> Table {
    [
        b[0] * a[0] + b[1] * a[2],
        b[0] * a[1] + b[1] * a[3],
        b[2] * a[0] + b[3] * a[2],
        b[2] * a[1] + b[3] * a[3],
    ]
}

pub struct Gain {
    db: f32,
    flip: bool,
    lin: Glide,
    pace: Pace,
}

impl Gain {
    pub const DB: u32 = 0;
    pub const FLIP: u32 = 1;

    pub fn new() -> Self {
        Self {
            db: 0.0,
            flip: false,
            lin: Glide::at(1.0),
            pace: Pace::default(),
        }
    }
}

impl Default for Gain {
    fn default() -> Self {
        Self::new()
    }
}

impl Plugin for Gain {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }
    fn name(&self) -> &str {
        "Gain"
    }
    fn prepare(&mut self, sr: f32, _block: usize) {
        self.pace.prepare(sr.max(1.0));
        self.lin.arrive();
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _notes: &[NoteEvent]) {
        if self.lin.still() {
            let lin = self.lin.now();
            for s in l.iter_mut().chain(r.iter_mut()) {
                *s *= lin;
            }
        } else {
            for (l, r) in l.iter_mut().zip(r.iter_mut()) {
                let lin = self.lin.next();
                *l *= lin;
                *r *= lin;
            }
        }
        self.pace.begun();
    }
    fn params(&self) -> Vec<ParamInfo> {
        vec![
            ParamInfo::new(Self::DB, "gain dB", -60.0, 24.0, self.db),
            ParamInfo::choice(
                Self::FLIP,
                "polarity",
                &["As it is", "Flipped"],
                self.flip as u8 as f32,
            ),
        ]
    }
    fn set_param(&mut self, id: u32, value: f32) {
        self.pace.at_once = id == Self::DB && !self.flip;
        self.turn(id, value);
        self.pace.at_once = false;
    }
    fn turn(&mut self, id: u32, value: f32) {
        match id {
            Self::DB => self.db = value.clamp(-60.0, 24.0),
            Self::FLIP => self.flip = value >= 0.5,
            _ => return,
        }
        let lin = db2lin(self.db);
        let lin = if self.flip { -lin } else { lin };
        self.lin.go(lin, self.pace.over());
    }
}

pub struct StereoUtil {
    width: f32,
    balance: f32,
    mono: u32,
    mid_db: f32,
    side_db: f32,
    bass: f32,
    swap: bool,
    flip: [bool; 2],
    listen: u32,
    out_db: f32,
    /// The sides as they come in, put right; and then everything else.
    first: [Glide; 4],
    second: [Glide; 4],
    cut: Cut,
    pace: Pace,
}

impl StereoUtil {
    pub const WIDTH: u32 = 0;
    pub const BALANCE: u32 = 1;
    pub const MONO: u32 = 2;
    pub const MID: u32 = 3;
    pub const SIDE: u32 = 4;
    pub const BASS: u32 = 5;
    pub const SWAP: u32 = 6;
    pub const FLIP_L: u32 = 7;
    pub const FLIP_R: u32 = 8;
    pub const LISTEN: u32 = 9;
    pub const OUTPUT: u32 = 10;

    /// What can be listened to alone.
    pub const ALONE: [&'static str; 3] = ["Both", "Middle", "Sides"];

    pub fn new() -> Self {
        Self {
            width: 1.0,
            balance: 0.0,
            mono: 0,
            mid_db: 0.0,
            side_db: 0.0,
            bass: 20.0,
            swap: false,
            flip: [false; 2],
            listen: 0,
            out_db: 0.0,
            first: [1.0, 0.0, 0.0, 1.0].map(Glide::at),
            second: [1.0, 0.0, 0.0, 1.0].map(Glide::at),
            cut: Cut::new(true, 20.0),
            pace: Pace::default(),
        }
    }

    /// How much of each side the balance leaves.
    fn balanced(&self) -> [f32; 2] {
        [1.0 - self.balance.max(0.0), 1.0 + self.balance.min(0.0)]
    }

    fn aim(&mut self) {
        let over = self.pace.over();
        let sign = self.flip.map(|f| if f { -1.0 } else { 1.0 });
        let first = match self.swap {
            true => [0.0, sign[1], sign[0], 0.0],
            false => [sign[0], 0.0, 0.0, sign[1]],
        };
        let level = |db: f32| if db <= -60.0 { 0.0 } else { db2lin(db) };
        let mut mid = level(self.mid_db);
        let mut side = level(self.side_db) * if self.mono != 0 { 0.0 } else { self.width };
        match self.listen {
            1 => side = 0.0,
            2 => mid = 0.0,
            _ => {}
        }
        let image = [mid + side, mid - side, mid - side, mid + side].map(|x| x * 0.5);
        let out = db2lin(self.out_db);
        let [l, r] = self.balanced().map(|x| x * out);
        let second = then(image, [l, 0.0, 0.0, r]);
        for (at, to) in self.first.iter_mut().zip(first) {
            at.go(to, over);
        }
        for (at, to) in self.second.iter_mut().zip(second) {
            at.go(to, over);
        }
    }

    fn is_plain(&self) -> bool {
        self.mid_db == 0.0
            && self.side_db == 0.0
            && self.cut.is_open()
            && !self.swap
            && self.flip == [false; 2]
            && self.listen == 0
            && self.out_db == 0.0
            && self.first.iter().chain(&self.second).all(Glide::still)
    }

    fn run_plain(&self, l: &mut [f32], r: &mut [f32]) {
        let mono = self.mono != 0;
        let [lg, rg] = self.balanced();
        for (l, r) in l.iter_mut().zip(r.iter_mut()) {
            let (lv, rv) = (*l, *r);
            let mid = (lv + rv) * 0.5;
            let side = (lv - rv) * 0.5 * self.width;
            let (nl, nr) = if mono {
                (mid, mid)
            } else {
                (mid + side, mid - side)
            };
            *l = nl * lg;
            *r = nr * rg;
        }
    }

    fn run_full(&mut self, l: &mut [f32], r: &mut [f32]) {
        let whole = self.cut.is_open();
        let turning = !self.first.iter().chain(&self.second).all(Glide::still);
        let (mut a, mut b) = (self.first.map(|g| g.now()), self.second.map(|g| g.now()));
        for (l, r) in l.iter_mut().zip(r.iter_mut()) {
            if turning {
                a = self.first.each_mut().map(Glide::next);
                b = self.second.each_mut().map(Glide::next);
            }
            let mut x = [a[0] * *l + a[1] * *r, a[2] * *l + a[3] * *r];
            if !whole {
                let (mid, side) = ((x[0] + x[1]) * 0.5, (x[0] - x[1]) * 0.5);
                let [side, _] = self.cut.step([side, 0.0]);
                x = [mid + side, mid - side];
            }
            *l = b[0] * x[0] + b[1] * x[1];
            *r = b[2] * x[0] + b[3] * x[1];
        }
    }
}

impl Default for StereoUtil {
    fn default() -> Self {
        Self::new()
    }
}

impl Plugin for StereoUtil {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }
    fn name(&self) -> &str {
        "Stereo Util"
    }
    fn prepare(&mut self, sr: f32, _block: usize) {
        self.pace.prepare(sr.max(1.0));
        self.cut.prepare(sr.max(1.0));
        self.aim();
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _notes: &[NoteEvent]) {
        match self.is_plain() {
            true => self.run_plain(l, r),
            false => self.run_full(l, r),
        }
        self.pace.begun();
    }
    fn params(&self) -> Vec<ParamInfo> {
        let on = |v: bool| v as u8 as f32;
        let switch =
            |id: u32, name: &str, v: bool| ParamInfo::choice(id, name, &["Off", "On"], on(v));
        vec![
            ParamInfo::new(Self::WIDTH, "width", 0.0, 2.0, self.width).with_default(1.0),
            ParamInfo::new(Self::BALANCE, "balance", -1.0, 1.0, self.balance),
            switch(Self::MONO, "mono", self.mono != 0),
            ParamInfo::new(Self::MID, "middle dB", -60.0, 12.0, self.mid_db),
            ParamInfo::new(Self::SIDE, "sides dB", -60.0, 12.0, self.side_db),
            ParamInfo::new(Self::BASS, "bass mono under", 20.0, 500.0, self.bass).log(),
            switch(Self::SWAP, "swap sides", self.swap),
            switch(Self::FLIP_L, "flip left", self.flip[0]),
            switch(Self::FLIP_R, "flip right", self.flip[1]),
            ParamInfo::choice(Self::LISTEN, "listen", &Self::ALONE, self.listen as f32),
            ParamInfo::new(Self::OUTPUT, "output dB", -24.0, 24.0, self.out_db),
        ]
    }
    lands_as_it_did!(Self::MONO);
    fn turn(&mut self, id: u32, value: f32) {
        match id {
            Self::WIDTH => self.width = value.clamp(0.0, 2.0),
            Self::BALANCE => self.balance = value.clamp(-1.0, 1.0),
            Self::MONO => self.mono = (value.round() as u32).min(1),
            Self::MID => self.mid_db = value.clamp(-60.0, 12.0),
            Self::SIDE => self.side_db = value.clamp(-60.0, 12.0),
            Self::BASS => {
                self.bass = value.clamp(20.0, 500.0);
                self.cut.go(self.bass, self.pace.over());
            }
            Self::SWAP => self.swap = value >= 0.5,
            Self::FLIP_L => self.flip[0] = value >= 0.5,
            Self::FLIP_R => self.flip[1] = value >= 0.5,
            Self::LISTEN => self.listen = (value.max(0.0) as u32).min(2),
            Self::OUTPUT => self.out_db = value.clamp(-24.0, 24.0),
            _ => return,
        }
        self.aim();
    }
}
