//! **How far it is turned down**, from how far it has to be.
//!
//! What has to be is known for every sample a little before the sample is
//! heard. The most of that over the look-ahead and the hold is followed: at once
//! up, slowly back down. That goes through three running means whose windows
//! come to the look-ahead together, which draws every step out into a smooth
//! curve that arrives exactly when the peak does.
//!
//! **Why nothing gets past.** Every number the means take in when a peak is
//! heard was worked out while that peak was in the window, so each of them is at
//! least what the peak needs, and so is any mean of them. Two of these faded one
//! into the other have the same property, which is how the look-ahead and the
//! character are changed while it plays ([`Holds`]).
//!
//! The means are sums that are added to and taken from for as long as the
//! processor runs, and would drift; so what goes into them is rounded to whole
//! millionths of an octave first, which a double adds up without ever rounding.
//! That is also why it comes back to *exactly* nothing.

/// Both sides.
type Two<T> = [T; 2];

/// What it goes by. Everything in samples but the shares.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Way {
    /// How long before a peak it begins.
    pub ahead: usize,
    /// How long after one it stays down.
    pub hold: usize,
    /// What is left of it a sample later, once it lets go.
    pub back: f64,
    /// The slow part: what it is moved towards how far down it is each sample,
    /// up and down, and how much of it counts.
    pub slow: Two<f64>,
    pub leans: f64,
}

/// Over this many octaves (96 dB) it is not turned down further.
const MOST: f64 = 16.0;
/// Under this much it is not turned down at all: a ten-thousandth of a decibel.
const LEAST: f64 = 2e-5;
/// Added and taken away again, it leaves a double rounded to 2⁻²⁰.
const ROUND: f64 = 1.5 * (1u64 << 32) as f64;

/// A sum over the last so many of what it is given.
struct Mean {
    ring: Vec<Two<f64>>,
    long: usize,
    at: usize,
    sum: Two<f64>,
}

impl Mean {
    #[inline(always)]
    fn step(&mut self, x: Two<f64>) -> Two<f64> {
        let old = std::mem::replace(&mut self.ring[self.at], x);
        self.at += 1;
        if self.at == self.long {
            self.at = 0;
        }
        for s in 0..2 {
            self.sum[s] += x[s] - old[s];
        }
        self.sum
    }
}

/// The most of the last so many: van Herk's way, which is three comparisons a
/// sample however many they are.
struct Most {
    /// Of the stretch before this one, the most from each place to its end.
    tail: Vec<Two<f32>>,
    now: Vec<Two<f32>>,
    long: usize,
    at: usize,
    so_far: Two<f32>,
}

fn more(a: Two<f32>, b: Two<f32>) -> Two<f32> {
    [0, 1].map(|s| if a[s] > b[s] { a[s] } else { b[s] })
}

impl Most {
    #[inline(always)]
    fn step(&mut self, x: Two<f32>) -> Two<f32> {
        self.now[self.at] = x;
        self.so_far = more(self.so_far, x);
        self.at += 1;
        // `tail` has one more than there are, which is always nothing.
        let most = more(self.so_far, self.tail[self.at]);
        if self.at == self.long {
            let mut m = [0.0; 2];
            for k in (0..self.long).rev() {
                m = more(m, self.now[k]);
                self.tail[k] = m;
            }
            (self.at, self.so_far) = (0, [0.0; 2]);
        }
        most
    }
}

/// One way of doing it.
struct Hold {
    way: Way,
    /// What goes in is this many samples older than it could be, for a
    /// look-ahead shorter than the longest.
    late: usize,
    most: Most,
    quick: Two<f64>,
    slow: Two<f64>,
    means: [Mean; 3],
    scale: f64,
    /// Samples since it was given anything but nothing.
    idle: usize,
}

impl Hold {
    fn new(ahead: usize, hold: usize) -> Self {
        let mean = || Mean {
            ring: vec![[0.0; 2]; ahead],
            long: 1,
            at: 0,
            sum: [0.0; 2],
        };
        Self {
            way: Way {
                ahead: 1,
                hold: 0,
                back: 0.0,
                slow: [0.0; 2],
                leans: 0.0,
            },
            late: 0,
            most: Most {
                tail: vec![[0.0; 2]; ahead + hold + 2],
                now: vec![[0.0; 2]; ahead + hold + 1],
                long: 1,
                at: 0,
                so_far: [0.0; 2],
            },
            quick: [0.0; 2],
            slow: [0.0; 2],
            means: [mean(), mean(), mean()],
            scale: 1.0,
            idle: usize::MAX / 2,
        }
    }

    /// Start again as `way` says, as far down as it has been.
    fn begin(&mut self, way: Way, longest: usize, quick: Two<f64>, slow: Two<f64>) {
        (self.quick, self.slow) = (quick, slow);
        self.most.tail.fill([0.0; 2]);
        // One more, for the line between two samples belongs to both.
        self.most.long = way.ahead + way.hold + 1;
        (self.most.at, self.most.so_far) = (0, [0.0; 2]);
        // Three windows that come to `ahead`, about as long as one another.
        let all = way.ahead + 2;
        let long = [all / 3, (all + 1) / 3, all.div_ceil(3)];
        for (mean, long) in self.means.iter_mut().zip(long) {
            mean.ring[..long].fill([0.0; 2]);
            (mean.long, mean.at, mean.sum) = (long, 0, [0.0; 2]);
        }
        self.scale = 1.0 / long.iter().map(|n| *n as f64).product::<f64>();
        self.late = longest - way.ahead;
        self.way = way;
        self.idle = usize::MAX / 2;
    }

    /// Only what does not change how it remembers.
    fn adjust(&mut self, way: Way) {
        (self.way.back, self.way.slow, self.way.leans) = (way.back, way.slow, way.leans);
    }

    /// How long until everything in it is from after it began.
    fn settles(&self) -> usize {
        self.most.long + self.way.ahead
    }

    /// Whether there is nothing left in it.
    fn rests(&self) -> bool {
        self.idle > self.settles() && self.quick == [0.0; 2] && self.slow == [0.0; 2]
    }

    #[inline(always)]
    fn step(&mut self, need: Two<f32>) -> Two<f64> {
        let most = self.most.step(need);
        let way = self.way;
        let mut e = [0.0f64; 2];
        for s in 0..2 {
            let m = f64::from(most[s]);
            let m = if m < MOST { m } else { MOST };
            let left = m + (self.quick[s] - m) * way.back;
            let quick = if m > left { m } else { left };
            let quick = if quick < LEAST { 0.0 } else { quick };
            let by = quick - self.slow[s];
            let slow = self.slow[s] + by * if by > 0.0 { way.slow[0] } else { way.slow[1] };
            let slow = if slow < LEAST { 0.0 } else { slow };
            (self.quick[s], self.slow[s]) = (quick, slow);
            let leans = slow * way.leans;
            let down = if quick > leans { quick } else { leans };
            e[s] = (down + ROUND) - ROUND;
        }
        self.idle = match most == [0.0; 2] && e == [0.0; 2] {
            true => self.idle.saturating_add(1),
            false => 0,
        };
        for mean in &mut self.means {
            e = mean.step(e);
        }
        e.map(|e| e * self.scale)
    }
}

/// The two of them: the one that is heard, and the one that is on its way.
pub struct Holds {
    longest: usize,
    /// What has been needed lately, the newest last.
    needs: Vec<Two<f32>>,
    at: usize,
    now: Hold,
    next: Hold,
    /// What it is to be, once the last change is done.
    want: Way,
    /// Samples until the next is heard, and after that until only it is.
    wait: usize,
    fade: usize,
    over: usize,
    /// Samples since anything was needed.
    quiet: usize,
}

impl Holds {
    /// For a look-ahead of up to `longest` samples, a hold of up to `hold`, and
    /// `over` samples to go from one way to another.
    pub fn new(longest: usize, hold: usize, over: usize, way: Way) -> Self {
        let mut out = Self {
            longest,
            needs: vec![[0.0; 2]; longest + 1],
            at: 0,
            now: Hold::new(longest, hold),
            next: Hold::new(longest, hold),
            want: way,
            wait: 0,
            fade: 0,
            over: over.max(1),
            quiet: usize::MAX / 2,
        };
        out.now.begin(way, longest, [0.0; 2], [0.0; 2]);
        out
    }

    /// Go by `way`, at once or as soon as can be without being heard.
    pub fn go(&mut self, way: Way, at_once: bool) {
        self.want = way;
        if at_once {
            self.now.begin(way, self.longest, [0.0; 2], [0.0; 2]);
            (self.wait, self.fade) = (0, 0);
        } else {
            self.attend();
        }
    }

    fn same(a: Way, b: Way) -> bool {
        (a.ahead, a.hold) == (b.ahead, b.hold)
    }

    /// Whether it lets everything by, and will for as long as nothing is needed:
    /// it need not be asked until something is.
    pub fn rests(&self) -> bool {
        self.fade == 0 && self.quiet > self.longest && self.now.rests()
    }

    /// Take up what has been asked for, or as much of it as can be now.
    fn attend(&mut self) {
        if self.fade > 0 {
            let to = self.want;
            if Self::same(to, self.next.way) {
                self.next.adjust(to);
            }
        } else if Self::same(self.want, self.now.way) {
            self.now.adjust(self.want);
        } else {
            let (quick, slow) = (self.now.quick, self.now.slow);
            self.next.begin(self.want, self.longest, quick, slow);
            self.wait = self.next.settles();
            self.fade = self.over;
        }
    }

    /// One sample on: how far down each side is to be, in octaves, for the
    /// sample `longest` before the one `need` is about.
    #[inline(always)]
    pub fn step(&mut self, need: Two<f32>) -> Two<f32> {
        self.needs[self.at] = need;
        self.quiet = match need == [0.0; 2] {
            true => self.quiet.saturating_add(1),
            false => 0,
        };
        let back = |late: usize| match self.at >= late {
            true => self.at - late,
            false => self.at + self.needs.len() - late,
        };
        let mut down = self.now.step(self.needs[back(self.now.late)]);
        if self.fade > 0 {
            let next = self.next.step(self.needs[back(self.next.late)]);
            if self.wait > 0 {
                self.wait -= 1;
            } else {
                let there = 1.0 - self.fade as f64 / self.over as f64;
                let there = there * there * (3.0 - 2.0 * there);
                for s in 0..2 {
                    down[s] += (next[s] - down[s]) * there;
                }
                self.fade -= 1;
                if self.fade == 0 {
                    std::mem::swap(&mut self.now, &mut self.next);
                    self.attend();
                }
            }
        }
        self.at += 1;
        if self.at == self.needs.len() {
            self.at = 0;
        }
        down.map(|d| d as f32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn way(ahead: usize, hold: usize) -> Way {
        Way {
            ahead,
            hold,
            back: 0.999,
            slow: [1e-4, 1e-5],
            leans: 0.8,
        }
    }

    fn needs(n: usize) -> Vec<Two<f32>> {
        let mut seed = 77u32;
        let mut next = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            seed >> 16
        };
        (0..n)
            .map(|k| match (next() % 97 == 0, k % 5_000 < 3_000) {
                (true, true) => [
                    (next() % 1000) as f32 * 0.003,
                    (next() % 1000) as f32 * 1e-3,
                ],
                _ => [0.0; 2],
            })
            .collect()
    }

    #[test]
    fn nothing_that_is_needed_is_missed_by_any_way_or_between_two() {
        let longest = 240;
        let mut holds = Holds::new(longest, 480, 960, way(240, 100));
        let needs = needs(60_000);
        let ways = [
            way(20, 0),
            way(240, 480),
            way(3, 7),
            way(100, 50),
            way(1, 0),
        ];
        for (k, need) in needs.iter().enumerate() {
            if k % 4_321 == 4_000 {
                holds.go(ways[k / 4_321 % 5], false);
            }
            let down = holds.step(*need);
            if k >= longest {
                // That of the sample itself and of the line up to it.
                let at = k + 1 - longest;
                for s in 0..2 {
                    let must = needs[at][s].max(needs[at - 1][s]);
                    assert!(down[s] >= must - 2e-6, "{k}: {} < {must}", down[s]);
                }
            }
        }
    }

    #[test]
    fn it_comes_back_to_exactly_nothing_and_says_so() {
        let mut holds = Holds::new(240, 480, 960, way(240, 100));
        assert!(holds.rests());
        for need in needs(20_000) {
            holds.step(need);
        }
        assert!(!holds.rests());
        let mut took = 0;
        while !holds.rests() {
            holds.step([0.0; 2]);
            took += 1;
            assert!(took < 3_000_000);
        }
        assert_eq!(holds.step([0.0; 2]), [0.0; 2]);
    }
}
