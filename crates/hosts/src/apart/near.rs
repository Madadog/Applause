//! **The engine's half of a plugin that runs in another process.** To the engine
//! it is a [`Plugin`] like any other, and nothing in here allocates, locks or
//! waits for longer than it may.
//!
//! What the engine says between two blocks is written down and goes over with
//! the next, in the order it was said, so that the plugin hears the same calls
//! it would have heard here.
//!
//! # When the answer does not come
//!
//! The first time, it is waited for until the sound card's block is nearly due
//! ([`super::clock`]), and that is all a plugin that hangs costs the rest of the
//! project: from then on the answer is owed, and a block that finds it owed does
//! not wait at all. An effect passes its input on meanwhile and an instrument is
//! silent. What it would have been told is kept for it: every parameter, and the
//! notes, which are late but not lost, or a chord would go missing, or never
//! end.
//!
//! An answer owed for [`HUNG`] is not coming, and the process is stopped.

use std::sync::Arc;
use std::time::{Duration, Instant};

use applause_plugin::{
    NoteEvent, Out, Outs, ParamInfo, Plugin, PluginKind, SongPosition, MAX_BLOCK, OUTS,
};

use super::block::{self, how, op, Asker, Came, Move, Note, Patience, Where};
use super::clock;
use super::process::Berth;

/// How long a plugin that is being listened to may owe an answer.
pub(crate) const HUNG: Duration = Duration::from_secs(1);

/// And one that is not, in a bounce: it may be reading a library off a disk.
const HUNG_UNHEARD: Duration = Duration::from_secs(60);

pub(crate) struct NearPlugin {
    asker: Asker,
    berth: Arc<Berth>,
    kind: PluginKind,
    name: String,
    follows: bool,
    params: Vec<ParamInfo>,
    outs: Vec<Out>,
    latency: u32,
    /// What it has not been told yet.
    moves: Vec<Move>,
    /// Notes of blocks that went by while an answer was owed.
    late: Vec<Note>,
    /// For the next block, and written straight into the memory they share.
    keyed: bool,
    song: u32,
    /// What it moved itself, for [`Plugin::take_param_edits`].
    edits: Vec<(u32, f32)>,
    /// Since when an answer has been owed.
    owed: Option<Instant>,
}

/// What the plugin said of itself when it was made.
pub(crate) struct About {
    pub kind: PluginKind,
    pub name: String,
    pub follows: bool,
    pub latency: u32,
    pub params: Vec<ParamInfo>,
    pub outs: Vec<Out>,
}

impl NearPlugin {
    pub fn new(berth: Arc<Berth>, about: About) -> Self {
        Self {
            asker: Asker::new(Arc::clone(&berth.map)),
            berth,
            kind: about.kind,
            name: about.name,
            follows: about.follows,
            params: about.params,
            outs: about.outs,
            latency: about.latency,
            moves: Vec::with_capacity(block::MOVES),
            late: Vec::with_capacity(block::NOTES),
            keyed: false,
            song: 0,
            edits: Vec::with_capacity(block::EDITS),
            owed: None,
        }
    }

    /// Wait for what is owed, and take in all of it but the sound.
    fn collect(&mut self, patience: Patience) -> Came {
        let came = self.asker.wait(patience);
        if came == Came::Answer {
            self.owed = None;
            if let Some((_, from)) = self.asker.reply() {
                self.latency = from.latency;
                let n = (from.edits_n as usize).min(block::EDITS);
                let room = self.edits.capacity() - self.edits.len();
                let new = from.edits[..n].iter().take(room);
                self.edits.extend(new.map(|e| (e.id, e.value)));
            }
        }
        came
    }

    /// The answer has not come. Whether to give up on it.
    fn owe(&mut self) {
        let now = Instant::now();
        let since = *self.owed.get_or_insert(now);
        self.berth.late();
        let most = match clock::is_live() {
            true => HUNG,
            false => Duration::ZERO, // it has had its time already
        };
        if now - since >= most {
            self.berth.give_up();
        }
    }

    /// Hand over the moves there is no room for beside a block.
    fn make_room(&mut self, patience: &impl Fn() -> Patience) -> Came {
        while self.moves.len() > block::MOVES {
            let Some((to, _)) = self.asker.question() else {
                return Came::Nothing;
            };
            to.op = op::MOVE;
            to.moves_n = block::MOVES as u32;
            to.moves.copy_from_slice(&self.moves[..block::MOVES]);
            self.moves.drain(..block::MOVES);
            self.asker.ask();
            match self.collect(patience()) {
                Came::Answer => {}
                other => return other,
            }
        }
        Came::Answer
    }

    /// Play `l` and `r` there. Anything but an answer leaves them as they are.
    fn play(
        &mut self,
        l: &mut [f32],
        r: &mut [f32],
        notes: &[NoteEvent],
        outs: &mut Outs<'_>,
    ) -> Came {
        // Asked for as it is needed: after a first plugin has kept everybody
        // waiting, the next still has a moment of its own.
        let patience = || match clock::until() {
            Some(at) => Patience::Until(at),
            None => Patience::Within(HUNG_UNHEARD),
        };
        if !self.asker.settled() {
            // Waited for once already. Now it is here or it is not.
            let had = match clock::is_live() {
                true => Patience::Within(Duration::ZERO),
                false => patience(),
            };
            let came = self.collect(had);
            if came != Came::Answer {
                self.keep(notes);
                return came;
            }
        }
        // As in `keep`: what was kept and what is new go over together, and
        // if they do not fit, better none of what was kept than the newest of
        // the new, the ends of notes, left off. Before the room is made for
        // the hush that says so.
        let new = notes.iter().filter_map(Note::of).count();
        if self.late.len() + new > block::NOTES {
            self.all_notes_off();
        }
        match self.make_room(&patience) {
            Came::Answer => {}
            other => {
                self.keep(notes);
                return other;
            }
        }
        let (policy, priority) = clock::scheduled();
        let n = l.len();
        let Some((to, sound)) = self.asker.question() else {
            return Came::Nothing; // settled, above
        };
        to.op = op::PLAY;
        to.frames = n as u32;
        (to.policy, to.priority) = (policy, priority);
        to.keyed = self.keyed.into();
        to.song_n = self.song;
        to.outs_n = outs.ids().len().min(OUTS) as u32;
        to.outs.iter_mut().zip(outs.ids()).for_each(|(to, &id)| *to = id.into());
        to.moves_n = self.moves.len() as u32;
        to.moves[..self.moves.len()].copy_from_slice(&self.moves);
        let new = notes.iter().filter_map(Note::of);
        let all = self.late.iter().copied().chain(new);
        let mut count = 0;
        for (slot, note) in to.notes.iter_mut().zip(all) {
            *slot = note;
            count += 1;
        }
        to.notes_n = count;
        sound.l[..n].copy_from_slice(l);
        sound.r[..n].copy_from_slice(r);
        self.asker.ask();

        self.moves.clear();
        self.late.clear();
        (self.keyed, self.song) = (false, 0);
        let came = self.collect(patience());
        if came == Came::Answer {
            if let Some((sound, _)) = self.asker.reply() {
                l.copy_from_slice(&sound.l[..n]);
                r.copy_from_slice(&sound.r[..n]);
                for (place, from) in sound.outs.iter().enumerate().take(outs.ids().len()) {
                    for (to, from) in outs.at(place).into_iter().zip(from) {
                        to[..n].copy_from_slice(&from[..n]);
                    }
                }
            }
        }
        came
    }

    /// Notes of a block it is not going to play, for the next one it does.
    fn keep(&mut self, notes: &[NoteEvent]) {
        (self.keyed, self.song) = (false, 0);
        let new = notes.iter().filter_map(Note::of);
        if self.late.len() + new.clone().count() > self.late.capacity() {
            // More than it can be told. Better none of them than some of them
            // without their ends.
            self.all_notes_off();
            return;
        }
        self.late.extend(new.map(Note::now));
    }
}

impl Plugin for NearPlugin {
    fn kind(&self) -> PluginKind {
        self.kind
    }

    fn name(&self) -> &str {
        &self.name
    }

    /// It was made for the rate and the block it is to have, and no format
    /// takes another afterwards.
    fn prepare(&mut self, _sample_rate: f32, _max_block: usize) {}

    fn outs(&self) -> Vec<Out> {
        self.outs.clone()
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], notes: &[NoteEvent]) {
        self.process_outs(l, r, notes, &mut Outs::none());
    }

    fn process_outs(
        &mut self,
        l: &mut [f32],
        r: &mut [f32],
        notes: &[NoteEvent],
        outs: &mut Outs<'_>,
    ) {
        let n = l.len().min(r.len()).min(MAX_BLOCK);
        let (l, r) = (&mut l[..n], &mut r[..n]);
        match self.play(l, r, notes, outs) {
            Came::Answer => return,
            Came::Nothing => self.owe(),
            Came::Gone => {}
        }
        if self.kind == PluginKind::Instrument {
            l.fill(0.0);
            r.fill(0.0);
        }
    }

    fn params(&self) -> Vec<ParamInfo> {
        self.params.clone()
    }

    fn set_param(&mut self, id: u32, value: f32) {
        self.moved(how::SET, id, value);
    }

    fn turn(&mut self, id: u32, value: f32) {
        self.moved(how::TURN, id, value);
    }

    fn take_param_edits(&mut self, report: &mut dyn FnMut(u32, f32)) {
        for (id, value) in self.edits.drain(..) {
            report(id, value);
        }
    }

    fn set_sidechain(&mut self, detector: &[f32]) {
        // While an answer is owed there is nowhere to put it, and the block is
        // most likely not going to be played.
        if let Some((to, _)) = self.asker.question() {
            let n = detector.len().min(MAX_BLOCK);
            to.key[..n].copy_from_slice(&detector[..n]);
            to.key[n..].fill(0.0);
            self.keyed = true;
        }
    }

    fn follows_song(&self) -> bool {
        self.follows
    }

    fn set_song(&mut self, song: &[SongPosition]) {
        if let Some((to, _)) = self.asker.question() {
            self.song = song.len().min(block::SONG) as u32;
            for (slot, at) in to.song.iter_mut().zip(song) {
                *slot = Where::of(at);
            }
        }
    }

    fn all_notes_off(&mut self) {
        self.late.clear();
        self.moved(how::HUSH, 0, 0.0);
    }

    fn latency(&self) -> u32 {
        self.latency
    }
}

impl NearPlugin {
    fn moved(&mut self, how: u32, id: u32, value: f32) {
        let it = Move { how, id, value };
        // Off the audio thread there can be any number: a project's own values,
        // when the plugin has just been made. On it there is this much room, and
        // a flood past it, with nothing being played, keeps the newest of each.
        if self.moves.len() < self.moves.capacity() || !clock::is_live() {
            self.moves.push(it);
            return;
        }
        let same = |m: &&mut Move| (m.id, m.how == how::HUSH) == (id, how == how::HUSH);
        match self.moves.iter_mut().rev().find(same) {
            Some(last) => *last = it,
            // A note that never ends is worse than a knob that is not where it
            // should be.
            None if how == how::HUSH => self.moves[0] = it,
            None => {}
        }
    }
}

impl Drop for NearPlugin {
    /// Not on the audio thread: the engine hands what it has finished with to
    /// another.
    fn drop(&mut self) {
        let a_moment = Patience::Within(Duration::from_millis(100));
        if self.asker.settled() || self.asker.wait(a_moment) == Came::Answer {
            if let Some((to, _)) = self.asker.question() {
                to.op = op::END;
                (to.moves_n, to.notes_n) = (0, 0);
                self.asker.ask();
            }
        }
    }
}
