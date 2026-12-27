//! **Several tubes side by side.** What a reed or a pair of lips does waits for
//! what it did a sample ago, all the way round: over the breath, the door and a
//! square root. A processor has next to nothing to do while it waits for one
//! tube, and does the same for eight of them in hardly more time. So tubes that
//! are blown in the same way are worked out together, each to the bits it would
//! have by itself.
//!
//! What each of them is and how it is blown is told in [`tube`](super).

use super::{Blown, Bore, Pipe};
use super::{AHEAD, AIR, G, GROWL, HOLDS, KEEPS, SMOOTH, STEEP, WHISPER, Z};
use crate::parts::wide::{on_path, Eight, EightWhole, Path};
use crate::winds::air::{waves, Line, Tap, Turned, Two, SOONEST, STILL};

/// How many are worked out at once.
pub const ABREAST: usize = 8;

/// A tube, and what is to be heard of it.
pub type Blows<'a> = (&'a mut Pipe, &'a mut [f32]);

/// The next of what is heard of each of `pipes`, as much of all of them, up to
/// when one is told something else. There is a first, they come before any that
/// are not there, and all are blown in the same way: see [`Pipe::way`]. None of
/// them may be there any more afterwards.
pub fn run(path: Path, pipes: &mut [Option<Blows>; ABREAST]) {
    // One or two are sooner done one after the other than with so many empty
    // places beside them.
    if pipes[2].is_none() {
        for pipe in pipes.iter_mut().filter(|p| p.is_some()) {
            let mut one = [const { None }; ABREAST];
            one[0] = pipe.take();
            blow::<f32>(&mut one);
        }
        return;
    }
    on_path!(path, blow(pipes: &mut [Option<Blows>; ABREAST]));
}

#[inline(always)]
fn blow<E: Eight>(pipes: &mut [Option<Blows>; ABREAST]) {
    let Some((first, _)) = &pipes[0] else { return };
    let vessel = first.make.bore == Bore::Vessel;
    match (first.make.blown, first.odd) {
        (Blown::Reed, true) => reeds::<E, true>(pipes),
        (Blown::Reed, false) => reeds::<E, false>(pipes),
        (Blown::Lips, true) => lips::<E, true>(pipes),
        (Blown::Lips, false) => lips::<E, false>(pipes),
        (Blown::Edge, true) => edge::<E, true>(pipes, vessel),
        (Blown::Edge, false) => edge::<E, false>(pipes, vessel),
    }
}

/// One number of each. A place with nobody in it does as the first one does.
#[inline(always)]
fn each<E: Eight>(pipes: &[Option<Blows>; ABREAST], of: impl Fn(&Pipe) -> f32) -> E {
    let first = pipes[0].as_ref().map_or(0.0, |p| of(p.0));
    let mut all = [first; ABREAST];
    for (to, p) in all.iter_mut().zip(pipes).take(E::MANY) {
        if let Some((p, _)) = p {
            *to = of(p);
        }
    }
    E::of(&all)
}

/// And back to where they are kept.
#[inline(always)]
fn put<E: Eight>(x: E, pipes: &mut [Option<Blows>; ABREAST], to: impl Fn(&mut Pipe, f32)) {
    for (p, x) in pipes.iter_mut().zip(x.each()).take(E::MANY) {
        if let Some((p, _)) = p {
            to(p, x);
        }
    }
}

/// What is as good as nothing is nothing.
#[inline(always)]
fn still<E: Eight>(x: E) -> E {
    E::all(0.0).or(x, x.abs(), E::all(STILL))
}

#[inline(always)]
fn less<E: Eight>(x: E) -> E {
    E::all(-1.0) * x
}

/// A filter of each: see [`Two::run`].
struct Twos<E> {
    b: [E; 3],
    a: [E; 2],
    z: [E; 2],
}

impl<E: Eight> Twos<E> {
    #[inline(always)]
    fn of(pipes: &[Option<Blows>; ABREAST], of: impl Fn(&Pipe) -> &Two) -> Self {
        Twos {
            b: std::array::from_fn(|k| each(pipes, |p| of(p).b[k])),
            a: std::array::from_fn(|k| each(pipes, |p| of(p).a[k])),
            z: std::array::from_fn(|k| each(pipes, |p| of(p).z[k])),
        }
    }

    #[inline(always)]
    fn put(self, pipes: &mut [Option<Blows>; ABREAST], to: impl Fn(&mut Pipe) -> &mut Two) {
        for (k, z) in self.z.into_iter().enumerate() {
            put(z, pipes, |p, x| to(p).z[k] = x);
        }
    }

    #[inline(always)]
    fn run(&mut self, x: E) -> E {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = still(self.b[1] * x - self.a[0] * y + self.z[1]);
        self.z[1] = still(self.b[2] * x - self.a[1] * y);
        y
    }
}

/// A line of each: see [`Line`].
struct Lines {
    of: [Line; ABREAST],
    /// Which of them each place reads.
    who: [usize; ABREAST],
    many: usize,
}

impl Lines {
    #[inline(always)]
    fn take(pipes: &mut [Option<Blows>; ABREAST], of: impl Fn(&mut Pipe) -> &mut Line) -> Self {
        let mut lines: [Line; ABREAST] = Default::default();
        let mut many = 0;
        for (line, p) in lines.iter_mut().zip(pipes) {
            if let Some((p, _)) = p {
                *line = std::mem::take(of(p));
                many += 1;
            }
        }
        Lines {
            of: lines,
            who: std::array::from_fn(|k| if k < many { k } else { 0 }),
            many,
        }
    }

    #[inline(always)]
    fn put(self, pipes: &mut [Option<Blows>; ABREAST], to: impl Fn(&mut Pipe) -> &mut Line) {
        for (line, p) in self.of.into_iter().zip(pipes) {
            if let Some((p, _)) = p {
                *to(p) = line;
            }
        }
    }

    /// See [`Line::ago`].
    #[inline(always)]
    fn ago<E: Eight>(&self, d: E) -> E {
        let whole = d.whole();
        let t = d - whole.real();
        let whole = whole.each();
        let [e, c, b, a] = E::fours(std::array::from_fn(|k| match k < E::MANY {
            true => self.of[self.who[k] % ABREAST].four(whole[k] as usize),
            false => &[0.0; 4],
        }));
        let one = E::all(1.0);
        let (up, down, far) = (t + one, t - one, t - E::all(2.0));
        (up * far * E::all(0.5)) * (down * b - t * c)
            + (t * down / E::all(6.0)) * (up * e - far * a)
    }

    #[inline(always)]
    fn push<E: Eight>(&mut self, x: E) {
        let x = still(x).each();
        for (k, x) in x.into_iter().enumerate().take(E::MANY) {
            if k < self.many {
                self.of[k].put(x);
            }
        }
    }
}

/// Where each of them is listened to: see [`Tap::read`].
struct Taps<E> {
    at: E,
    step: E,
    was: E,
    old: E,
    less: E,
}

impl<E: Eight> Taps<E> {
    #[inline(always)]
    fn of(pipes: &[Option<Blows>; ABREAST], of: impl Fn(&Pipe) -> &Tap) -> Self {
        Taps {
            at: each(pipes, |p| of(p).at),
            step: each(pipes, |p| of(p).step),
            was: each(pipes, |p| of(p).was),
            old: each(pipes, |p| of(p).old),
            less: each(pipes, |p| of(p).less),
        }
    }

    #[inline(always)]
    fn put(self, pipes: &mut [Option<Blows>; ABREAST], to: impl Fn(&mut Pipe) -> &mut Tap) {
        put(self.at, pipes, |p, x| to(p).at = x);
        put(self.old, pipes, |p, x| to(p).old = x);
    }

    #[inline(always)]
    fn read(&mut self, lines: &Lines) -> E {
        self.at = self.at + self.step;
        let x = lines.ago(self.at);
        let none = E::all(0.0);
        if !none.any_less(self.old) {
            return x;
        }
        let old = (self.old - self.less).most(none);
        let y = x + old * (lines.ago(self.was) - x);
        let y = y.or(x, none, self.old);
        self.old = old.or(self.old, none, self.old);
        y
    }
}

/// A wave of [`Turned`] at the place in it where each of them is.
#[inline(always)]
fn turned<E: Eight>(wave: &Turned, phase: E::Whole) -> E {
    let k = phase.down(22).each();
    let [a, b, _, _] = E::fours(std::array::from_fn(|n| match n < E::MANY {
        true => wave.four(k[n] as usize),
        false => &[0.0; 4],
    }));
    let t = phase.up(10).down(10).real() * E::all(1.0 / 4_194_304.0);
    a + t * (b - a)
}

/// What all of them do whatever blows them.
struct Common<E: Eight> {
    now: [E; SMOOTH],
    step: [E; SMOOTH],
    phase: E::Whole,
    turn: E::Whole,
    growl: E::Whole,
    growls: E::Whole,
    growling: bool,
    noise: E::Whole,
}

#[inline(always)]
fn whole<W: EightWhole>(pipes: &[Option<Blows>; ABREAST], of: impl Fn(&Pipe) -> u32) -> W {
    let mut all = [0; ABREAST];
    for (to, p) in all.iter_mut().zip(pipes).take(W::Real::MANY) {
        if let Some((p, _)) = p {
            *to = of(p);
        }
    }
    W::of(&all)
}

#[inline(always)]
fn put_whole<W: EightWhole>(
    x: W,
    pipes: &mut [Option<Blows>; ABREAST],
    to: impl Fn(&mut Pipe, u32),
) {
    for (p, x) in pipes.iter_mut().zip(x.each()).take(W::Real::MANY) {
        if let Some((p, _)) = p {
            to(p, x);
        }
    }
}

impl<E: Eight> Common<E> {
    #[inline(always)]
    fn of(pipes: &[Option<Blows>; ABREAST]) -> Self {
        let growls = |p: &Blows| p.0.now[GROWL] != 0.0 || p.0.step[GROWL] != 0.0;
        Common {
            now: std::array::from_fn(|k| each(pipes, |p| p.now[k])),
            step: std::array::from_fn(|k| each(pipes, |p| p.step[k])),
            phase: whole(pipes, |p| p.phase),
            turn: whole(pipes, |p| p.turn),
            growl: whole(pipes, |p| p.growl),
            growls: whole(pipes, |p| p.growls),
            growling: pipes.iter().flatten().any(growls),
            noise: whole(pipes, |p| p.noise.0),
        }
    }

    #[inline(always)]
    fn put(self, pipes: &mut [Option<Blows>; ABREAST]) {
        for (k, now) in self.now.into_iter().enumerate() {
            put(now, pipes, |p, x| p.now[k] = x);
        }
        put_whole(self.phase, pipes, |p, x| p.phase = x);
        put_whole(self.growl, pipes, |p, x| p.growl = x);
        put_whole(self.noise, pipes, |p, x| p.noise.0 = x);
    }

    /// A sample on: how hard they blow, and the noise there is.
    #[inline(always)]
    fn next(&mut self, growl: &Turned) -> (E, E) {
        for (now, step) in self.now.iter_mut().zip(self.step) {
            *now = *now + step;
        }
        self.phase = self.phase + self.turn;
        self.growl = self.growl + self.growls;
        let hum = match self.growling {
            true => E::all(1.0) + self.now[GROWL] * turned::<E>(growl, self.growl),
            false => E::all(1.0),
        };
        // As a [`Hiss`](crate::strings::touch::Hiss) is drawn.
        let mut x = self.noise;
        x = x.differ(x.up(13));
        x = x.differ(x.down(17));
        x = x.differ(x.up(5));
        self.noise = x;
        (self.now[G] * hum, x.real() * E::all(1.0 / 2_147_483_648.0))
    }
}

/// What gets past a door that is `open`, with `a` more on this side of it than
/// on the other, into a tube that pushes back by `z` for each of it.
#[inline(always)]
fn past<E: Eight>(open: E, a: E, z: E) -> E {
    let back = z * open;
    let all = (back * back + E::all(4.0) * a.abs()).sqrt();
    (E::all(0.5) * open * (all - back)).signed(a)
}

/// Hand out what was heard.
#[inline(always)]
fn say(pipes: &mut [Option<Blows>; ABREAST], heard: &[[f32; ABREAST]]) {
    for (k, p) in pipes.iter_mut().enumerate() {
        if let Some((_, out)) = p {
            for (out, y) in out.iter_mut().zip(heard) {
                *out = y[k];
            }
        }
    }
}

/// The most samples there are at a time.
pub const MOST: usize = 4 * crate::winds::player::TICK;

#[inline(always)]
fn many(pipes: &[Option<Blows>; ABREAST]) -> usize {
    pipes[0].as_ref().map_or(0, |p| p.1.len()).min(MOST)
}

#[inline(always)]
fn reeds<E: Eight, const ODD: bool>(pipes: &mut [Option<Blows>; ABREAST]) {
    let w = waves();
    let mut heard = [[0.0f32; ABREAST]; MOST];
    let heard = &mut heard[..many(pipes)];
    let mut c = Common::<E>::of(pipes);
    let (mut line, mut tip) = (
        Lines::take(pipes, |p| &mut p.line),
        Lines::take(pipes, |p| &mut p.tip),
    );
    let (mut far, mut near) = (
        Taps::<E>::of(pipes, |p| &p.far),
        Taps::<E>::of(pipes, |p| &p.near),
    );
    let mut wall = Twos::<E>::of(pipes, |p| &p.wall);
    let mut other = Twos::<E>::of(pipes, |p| &p.other);
    let mut reed = Twos::<E>::of(pipes, |p| &p.reed);
    let (mut p, mut u) = (each::<E>(pipes, |p| p.p), each::<E>(pipes, |p| p.u));
    let (none, one) = (E::all(0.0), E::all(1.0));
    for y in heard.iter_mut() {
        let (g, noise) = c.next(&w.sine);
        let v = &c.now;
        let raw = far.read(&line);
        let low = wall.run(raw);
        let keeps = less(v[KEEPS]);
        let long = keeps * low;
        let (z, back, short, push) = if ODD {
            let push = turned(&w.cosine, c.phase);
            (one, E::all(2.0) * long, none, push)
        } else {
            let short = keeps * other.run(near.read(&tip));
            (E::all(0.5), long + short, short, turned(&w.beat, c.phase))
        };
        let back = back + v[AIR] * noise * u;
        let door = one - reed.run(g - p) - v[HOLDS] * push;
        u = past(v[Z] * door.most(none), g - back, z) + v[WHISPER] * noise;
        p = z * u + back;
        line.push(p - long);
        if !ODD {
            tip.push(p - short);
        }
        (E::all(2.0) * (raw - low)).put(y);
    }
    say(pipes, heard);
    c.put(pipes);
    line.put(pipes, |p| &mut p.line);
    tip.put(pipes, |p| &mut p.tip);
    far.put(pipes, |p| &mut p.far);
    wall.put(pipes, |p| &mut p.wall);
    reed.put(pipes, |p| &mut p.reed);
    if !ODD {
        near.put(pipes, |p| &mut p.near);
        other.put(pipes, |p| &mut p.other);
    }
    put(p, pipes, |to, x| to.p = x);
    put(u, pipes, |to, x| to.u = x);
}

/// What comes back to lips, or to an edge.
struct Back<E> {
    line: Lines,
    far: Taps<E>,
    wall: Twos<E>,
    /// The steady part of it, and how fast that is found.
    steady: E,
    finds: E,
}

impl<E: Eight> Back<E> {
    #[inline(always)]
    fn of(pipes: &mut [Option<Blows>; ABREAST]) -> Self {
        Back {
            line: Lines::take(pipes, |p| &mut p.line),
            far: Taps::of(pipes, |p| &p.far),
            wall: Twos::of(pipes, |p| &p.wall),
            steady: each(pipes, |p| p.steady),
            finds: each(pipes, |p| p.finds),
        }
    }

    #[inline(always)]
    fn put(self, pipes: &mut [Option<Blows>; ABREAST]) {
        self.line.put(pipes, |p| &mut p.line);
        self.far.put(pipes, |p| &mut p.far);
        self.wall.put(pipes, |p| &mut p.wall);
        put(self.steady, pipes, |p, x| p.steady = x);
    }

    #[inline(always)]
    fn next<const ODD: bool>(&mut self, keeps: E) -> E {
        let low = self.wall.run(self.far.read(&self.line));
        if ODD {
            return less(keeps) * low;
        }
        self.steady = self.steady + self.finds * (low - self.steady);
        keeps * (low - self.steady)
    }
}

#[inline(always)]
fn lips<E: Eight, const ODD: bool>(pipes: &mut [Option<Blows>; ABREAST]) {
    /// How far the lips stand open when they are still, against how far
    /// they swing.
    const APART: f32 = 0.2;
    let w = waves();
    let mut heard = [[0.0f32; ABREAST]; MOST];
    let heard = &mut heard[..many(pipes)];
    let mut c = Common::<E>::of(pipes);
    let mut from = Back::<E>::of(pipes);
    let mut steep = Lines::take(pipes, |p| &mut p.steep);
    let mut bell = Twos::<E>::of(pipes, |p| &p.bell);
    let (mut u, mut dull) = (each::<E>(pipes, |p| p.u), each::<E>(pipes, |p| p.dull));
    // All of them work at the same rate.
    let rate = pipes[0].as_ref().map_or(1.0, |p| p.0.rate);
    let wait = STEEP * rate;
    let soft = E::all(1.0 - (-std::f32::consts::TAU * 9000.0 / rate).exp());
    let latest = E::all(0.95 * wait - SOONEST);
    let (none, one) = (E::all(0.0), E::all(1.0));
    let (wait, first) = (E::all(wait), E::all(-wait));
    for y in heard.iter_mut() {
        let (g, noise) = c.next(&w.sine);
        let v = &c.now;
        let long = from.next::<ODD>(v[KEEPS]);
        let swing: E = turned(&w.sine, c.phase);
        let door = (swing + E::all(APART)).most(none) * E::all(1.0 / (1.0 + APART));
        let back = E::all(2.0) * long + v[AIR] * noise * u;
        u = past(v[Z] * door, g - back, one) + v[WHISPER] * noise;
        let x = u + back - long;
        from.line.push(x);
        // The louder it is just there, the sooner it is at the bell.
        steep.push(x);
        let there = steep.ago(wait);
        let d = wait - (v[AHEAD] * there).least(latest).most(first);
        dull = dull + soft * (steep.ago(d) - dull);
        (dull - bell.run(dull)).put(y);
    }
    say(pipes, heard);
    c.put(pipes);
    from.put(pipes);
    steep.put(pipes, |p| &mut p.steep);
    bell.put(pipes, |p| &mut p.bell);
    put(u, pipes, |to, x| to.u = x);
    put(dull, pipes, |to, x| to.dull = x);
}

/// See [`bent`](crate::winds::air::bent).
#[inline(always)]
fn bent<E: Eight>(x: E) -> E {
    let x = x.within(-3.0, 3.0);
    let (all, nine) = (E::all(27.0), E::all(9.0));
    x * (all + x * x) / (all + nine * x * x)
}

#[inline(always)]
fn edge<E: Eight, const ODD: bool>(pipes: &mut [Option<Blows>; ABREAST], vessel: bool) {
    let w = waves();
    let mut heard = [[0.0f32; ABREAST]; MOST];
    let heard = &mut heard[..many(pipes)];
    let mut c = Common::<E>::of(pipes);
    let mut from = Back::<E>::of(pipes);
    let mut bell = Twos::<E>::of(pipes, |p| &p.bell);
    let aside = each::<E>(pipes, |p| p.make.edge);
    let chiff = each::<E>(pipes, |p| p.chiff);
    let chiffs = pipes.iter().flatten().any(|p| p.0.chiff != 0.0);
    let still = bent(aside);
    for y in heard.iter_mut() {
        let (g, noise) = c.next(&w.sine);
        let v = &c.now;
        let long = from.next::<ODD>(v[KEEPS]);
        let mut jet = v[Z] * turned::<E>(&w.sine, c.phase);
        if chiffs {
            let twice = c.phase + c.phase;
            let up = if ODD { twice + c.phase } else { twice };
            jet = jet + chiff * turned::<E>(&w.sine, up);
        }
        let jet = jet + aside + v[AIR] * noise;
        let x = (bent(jet) - still) * g + v[WHISPER] * noise + long;
        from.line.push(x);
        let low = bell.run(x);
        match vessel {
            true => E::all(0.25) * low,
            false => E::all(0.35) * (x - low),
        }
        .put(y);
    }
    say(pipes, heard);
    c.put(pipes);
    from.put(pipes);
    bell.put(pipes, |p| &mut p.bell);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::winds::instruments::INSTRUMENTS;
    use crate::winds::params::{Settings, Values};
    use crate::winds::tube::Blow;

    /// What each of `count` tubes of one make gives, all blown differently, as
    /// many together as `at_once`.
    fn blown(name: &str, count: usize, at_once: usize, path: Path) -> Vec<Vec<u32>> {
        let i = INSTRUMENTS.iter().find(|i| i.name == name).unwrap();
        let make = Settings::read(&Values::of(&i.params())).make;
        let mut pipes: Vec<Pipe> = (0..count)
            .map(|k| {
                let mut p = Pipe::new(96_000.0, 77 * k as u32);
                p.become_a(make);
                p
            })
            .collect();
        let mut all = vec![Vec::new(); count];
        for (n, long) in [64usize, 64, 14, 50, 64, 128, 1, 64, 64].iter().enumerate() {
            for (k, p) in pipes.iter_mut().enumerate() {
                let b = Blow {
                    hz: 150.0 * (1.0 + 0.3 * ((k + n / 3) % 5) as f32),
                    breath: 0.8,
                    hard: 0.1 + 0.1 * k as f32,
                    air: 0.1,
                    chiff: 0.1 * (k % 2) as f32,
                    growl: if k == 3 { 0.4 } else { 0.0 },
                    ..Blow::NONE
                };
                let over = (n % 3 == 0 && k % 2 == 0).then_some(90.0);
                p.aim(&b, *long as f32, over);
            }
            let mut out = vec![vec![0.0f32; *long]; count];
            let mut each = pipes.iter_mut().zip(&mut out);
            while each.len() > 0 {
                let mut some = [const { None }; ABREAST];
                for (some, (p, out)) in some.iter_mut().take(at_once).zip(&mut each) {
                    *some = Some((p, &mut out[..]));
                }
                run(path, &mut some);
            }
            for (all, out) in all.iter_mut().zip(out) {
                all.extend(out.iter().map(|y| y.to_bits()));
            }
        }
        assert!(all
            .iter()
            .flatten()
            .any(|y| f32::from_bits(*y).abs() > 0.01));
        all
    }

    #[test]
    fn a_tube_sounds_the_same_with_others_beside_it_on_every_path() {
        for name in [
            "Clarinet",
            "Oboe",
            "Trumpet",
            "Flute",
            "Ocarina",
            "Pan Pipes",
        ] {
            let alone = blown(name, 7, 1, Path::Plain);
            for path in Path::all() {
                assert_eq!(alone, blown(name, 7, 1, path), "{name} on {path:?}");
                assert_eq!(alone, blown(name, 7, 8, path), "{name} on {path:?}");
                assert_eq!(alone, blown(name, 7, 3, path), "{name} on {path:?}");
            }
        }
    }
}
