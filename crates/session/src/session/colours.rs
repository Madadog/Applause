//! **A colour for every new track**, picked at random, so that a song of
//! twenty tracks is not one block of blue.
//!
//! Here and not in the actions that add tracks, because there are a dozen of
//! those — a menu row, a file dropped on nothing, a MIDI file, a loop — and
//! every one of them ends in [`Session::edit_all`]. The colour is put into the
//! same step, so undo takes both and redo brings the same colour back.
//!
//! A track that arrives whole (`TrackCommand::Insert`: a duplicate, a paste)
//! is left as it is: a copy looks like what it was copied from.

use std::collections::HashMap;
use std::hash::{BuildHasher, RandomState};
use std::sync::atomic::{AtomicU64, Ordering};

use applause_model::document::{Command, Document};
use applause_model::ids::TrackId;
use applause_model::track::{Colour, TrackCommand};

use super::Session;

/// What new tracks are coloured with.
#[derive(Default)]
pub(super) struct Colours {
    /// What is chosen from. Nothing in it: new tracks get no colour.
    from: &'static [Colour],
    /// Where the choosing has got to, once it has begun.
    state: Option<u64>,
    /// How many were asked for one at a time.
    asked: usize,
}

/// Where the next session's choosing begins. Nought, and every session begins
/// alike, which is what a test wants: only a program's `main` changes it.
static CHANCE: AtomicU64 = AtomicU64::new(0);

/// Choose otherwise each time the program is run. Part of
/// [`Session::adopt_machine`].
pub(super) fn leave_to_chance() {
    let now = std::time::SystemTime::now();
    CHANCE.store(RandomState::new().hash_one(now) | 1, Ordering::Relaxed);
}

fn beginning() -> u64 {
    match CHANCE.load(Ordering::Relaxed) {
        0 => 0,
        // An even step, so it stays odd and never comes to nought.
        _ => CHANCE.fetch_add(0x5851_f42d_4c95_7f2e, Ordering::Relaxed),
    }
}

impl Colours {
    /// Splitmix64: good enough to choose from eleven.
    fn random(&mut self) -> u64 {
        let state = self.state.get_or_insert_with(beginning);
        *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = *state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// `cmds`, with a colour after each new track that is not given one.
    fn dress(&mut self, doc: &Document, cmds: Vec<Command>) -> Vec<Command> {
        let adds = |c: &Command| match c {
            Command::Track(TrackCommand::Add { id, .. }) => Some(*id),
            _ => None,
        };
        if self.from.is_empty() || !cmds.iter().any(|c| adds(c).is_some()) {
            return cmds;
        }
        let given: Vec<TrackId> = (cmds.iter())
            .filter_map(|c| match c {
                Command::Track(TrackCommand::SetColour { id, .. }) => Some(*id),
                _ => None,
            })
            .collect();
        let mut worn: HashMap<Colour, usize> = HashMap::new();
        for c in doc.tracks.iter().filter_map(|t| t.colour) {
            *worn.entry(c).or_default() += 1;
        }
        let mut above = doc.tracks.last().and_then(|t| t.colour);
        let mut out = Vec::with_capacity(cmds.len() + 1);
        for cmd in cmds {
            let new = adds(&cmd).filter(|id| doc.track(*id).is_none() && !given.contains(id));
            out.push(cmd);
            let Some(id) = new else { continue };
            let colour = self.pick(&worn, above);
            *worn.entry(colour).or_default() += 1;
            above = Some(colour);
            let colour = Some(colour);
            out.push(TrackCommand::SetColour { id, colour }.into());
        }
        out
    }

    /// One of those the song has fewest of, so that none comes twice before
    /// all have been, and not the one right above if it can be helped.
    fn pick(&mut self, worn: &HashMap<Colour, usize>, above: Option<Colour>) -> Colour {
        let count = |c: &Colour| worn.get(c).copied().unwrap_or(0);
        let fewest = self.from.iter().map(count).min().unwrap_or(0);
        let mut left: Vec<Colour> = self
            .from
            .iter()
            .copied()
            .filter(|c| count(c) == fewest)
            .collect();
        if left.len() > 1 {
            left.retain(|c| Some(*c) != above);
        }
        left[(self.random() % left.len() as u64) as usize]
    }
}

impl Session {
    /// One of them, for a new track that is put in whole. `None` where new tracks get none.
    pub fn new_track_colour(&mut self) -> Option<Colour> {
        // What comes next is another one: as if each colour were worn until all have been.
        (!self.colours.from.is_empty()).then(|| {
            let from = self.colours.from;
            let at = (self.colours.asked + self.history.document().tracks.len()) % from.len();
            self.colours.asked += 1;
            from[at]
        })
    }

    /// Give each new track one of these colours, at random; none with an empty
    /// list. A machine's preference, so off until a frontend says otherwise.
    pub fn set_new_track_colours(&mut self, from: &'static [Colour]) {
        self.colours.from = from;
    }

    pub(super) fn coloured(&mut self, cmds: impl IntoIterator<Item = Command>) -> Vec<Command> {
        let cmds = cmds.into_iter().collect();
        self.colours.dress(self.history.document(), cmds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_model::track::TrackKind;

    const FROM: &[Colour] = &[Colour(1, 0, 0), Colour(2, 0, 0), Colour(3, 0, 0)];

    fn add(n: u64) -> Command {
        TrackCommand::Add {
            id: TrackId(n),
            kind: TrackKind::Midi,
            name: "t".into(),
        }
        .into()
    }

    fn worn(cmds: &[Command]) -> Vec<Colour> {
        (cmds.iter())
            .filter_map(|c| match c {
                Command::Track(TrackCommand::SetColour { colour, .. }) => *colour,
                _ => None,
            })
            .collect()
    }

    #[test]
    fn every_colour_comes_once_before_any_comes_twice_and_never_twice_running() {
        for seed in 0..50 {
            let mut c = Colours {
                from: FROM,
                state: Some(seed),
                asked: 0,
            };
            let got = worn(&c.dress(&Document::default(), (1..=9).map(add).collect()));
            assert_eq!(got.len(), 9);
            for three in got.chunks(3) {
                assert!(FROM.iter().all(|c| three.contains(c)), "{got:?}");
            }
            assert!(got.windows(2).all(|w| w[0] != w[1]), "{got:?}");
        }
    }

    #[test]
    fn another_seed_chooses_otherwise() {
        let first = |seed| {
            let mut c = Colours {
                from: FROM,
                state: Some(seed),
                asked: 0,
            };
            worn(&c.dress(&Document::default(), vec![add(1)]))[0]
        };
        assert_eq!(first(7), first(7));
        assert!((0..20).any(|s| first(s) != first(7)));
    }

    #[test]
    fn one_that_is_given_a_colour_or_there_already_is_let_be() {
        let mut c = Colours {
            from: FROM,
            state: Some(1),
            asked: 0,
        };
        let own = Some(Colour(9, 9, 9));
        let id = TrackId(1);
        let cmds = vec![add(1), TrackCommand::SetColour { id, colour: own }.into()];
        assert_eq!(c.dress(&Document::default(), cmds.clone()), cmds);

        let mut doc = Document::default();
        doc.apply(add(1));
        assert_eq!(c.dress(&doc, vec![add(1)]), [add(1)], "it will be refused");

        c.from = &[];
        assert_eq!(c.dress(&Document::default(), vec![add(1)]), [add(1)]);
    }
}
