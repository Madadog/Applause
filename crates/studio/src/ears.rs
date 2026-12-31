//! **Who is listening to what** — one ear at the mix, shared by everything
//! that shows sound.
//!
//! The session listens to one list of points ([`Session::probe`]), and saying
//! a new list takes the old one away. The visualiser wants dozens, each
//! processor's window wants the two sides of its processor, and a picture in
//! one of those may want another track beside its own. So none of them asks
//! the session. Each says here what it wants, the app asks for all of it at
//! once, and every block that comes is handed to everybody.
//!
//! # Wanting is a level
//!
//! Like an audition: [`Ears::want`] is said every frame, and a want that is
//! not said again has gone by the next. A window that closes stops asking
//! because it is no longer drawn, and cannot take anybody else's points with
//! it. With nobody asking the session is told to stop, and the audio thread is
//! back to doing nothing for it.
//!
//! # When there are too many
//!
//! [`MAX_PROBES`] points can be heard at once. Past that the list is cut from
//! the end, and it is in the order of [`Ear`]: a window's own processor first,
//! because a meter is two points and is nothing without them; then whatever
//! else the pictures in those windows asked for; then the visualiser, whose
//! list runs from what matters most to the fortieth track of a mix. What was
//! cut is [`deaf`](Ears::deaf), and whoever wanted it **says so**: no sound and
//! no listening look the same, and only one of them is true.

use std::collections::BTreeMap;

use applause_model::document::Document;
use applause_model::ids::ProcessorId;
use applause_model::plugin::PluginSlot;
use applause_session::{Block, Point, Session, MAX_PROBES};

/// Somebody who listens. The order is who goes first when there is not room
/// for everybody.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Ear {
    /// A processor's window: what goes into it and what comes out.
    Window(ProcessorId),
    /// The picture in a processor's window, for anything beyond those two.
    Face(ProcessorId),
    Visualiser,
}

/// The two sides of a processor: what goes into it, and what comes out. An
/// instrument makes its sound, so it has only the second; a processor that has
/// gone has neither. What goes into the first effect on a part of a split is that
/// part.
pub fn sides(doc: &Document, processor: ProcessorId) -> Vec<Point> {
    for t in doc.strips() {
        let on_a_part = t.fx.iter().find(|p| p.id == processor).and_then(|p| p.within);
        if let Some(w) = on_a_part {
            let before = t.row_of(Some(w)).map(|i| t.fx[i].id).take_while(|id| *id != processor);
            let first = Point::Part(t.id, w.split, w.part);
            let before = before.last().map_or(first, |id| Point::After(t.id, id));
            return vec![before, Point::After(t.id, processor)];
        }
        let mut before = Point::Input(t.id);
        for (slot, p) in t.chain().filter(|(_, p)| p.within.is_none()) {
            let after = Point::After(t.id, p.id);
            if p.id == processor {
                return match slot {
                    PluginSlot::Instrument => vec![after],
                    PluginSlot::Fx(_) => vec![before, after],
                };
            }
            before = after;
        }
    }
    Vec::new()
}

/// What everybody wants to hear, and what of it there was room for.
#[derive(Default)]
pub struct Ears {
    /// Said since the last [`listen`](Self::listen).
    wants: BTreeMap<Ear, Vec<Point>>,
    heard: Vec<Point>,
    deaf: Vec<Point>,
}

impl Ears {
    /// `who` wants to hear `points`, the ones that matter most first. Any point
    /// there is, whether or not anything else is open on it. From the next
    /// [`listen`](Self::listen), and only until the one after unless it is said
    /// again.
    pub fn want(&mut self, who: Ear, points: &[Point]) {
        if points.is_empty() {
            self.wants.remove(&who);
        } else {
            self.wants.insert(who, points.to_vec());
        }
    }

    /// Ask the session for what is wanted, and hand `each` everything heard
    /// since the last time. A block has the points of **everybody** in it.
    pub fn listen(&mut self, session: &mut Session, each: impl FnMut(Block<'_>)) {
        self.heard.clear();
        self.deaf.clear();
        for point in std::mem::take(&mut self.wants).into_values().flatten() {
            if self.heard.contains(&point) || self.deaf.contains(&point) {
                continue;
            }
            match self.heard.len() < MAX_PROBES {
                true => self.heard.push(point),
                false => self.deaf.push(point),
            }
        }
        session.probe(&self.heard);
        if !self.heard.is_empty() {
            session.heard(each);
        }
    }

    /// Hand `each` what was heard since the last time, by whoever was listening
    /// then. For between two frames, when nobody has had the chance to say.
    pub fn again(&mut self, session: &mut Session, each: impl FnMut(Block<'_>)) {
        if !self.heard.is_empty() {
            session.heard(each);
        }
    }

    /// Listen to nothing: the project is being put aside.
    pub fn rest(&mut self, session: &mut Session) {
        *self = Self::default();
        session.probe(&[]);
    }

    /// Whether `point` was wanted and there was no room for it. To be drawn as
    /// that, and not as silence.
    pub fn deaf(&self, point: Point) -> bool {
        self.deaf.contains(&point)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_model::ids::TrackId;

    fn outputs(tracks: std::ops::Range<u64>) -> Vec<Point> {
        tracks.map(|t| Point::Output(TrackId(t))).collect()
    }

    #[test]
    fn everybody_hears_what_they_asked_for_and_a_shared_point_is_asked_for_once() {
        let mut session = crate::App::mix().session;
        let mut ears = Ears::default();
        let (a, b, c) = (outputs(1..3), outputs(2..4), outputs(1..4));
        ears.want(Ear::Visualiser, &a);
        ears.want(Ear::Window(ProcessorId(9)), &b);
        ears.listen(&mut session, |_| {});
        let mut asked = session.probing().to_vec();
        asked.sort();
        assert_eq!(asked, c);
    }

    #[test]
    fn a_want_that_is_not_said_again_goes_and_takes_nobody_elses_with_it() {
        let mut session = crate::App::mix().session;
        let mut ears = Ears::default();
        ears.want(Ear::Visualiser, &outputs(1..3));
        ears.want(Ear::Face(ProcessorId(9)), &outputs(5..6));
        ears.listen(&mut session, |_| {});
        assert_eq!(session.probing().len(), 3);
        ears.want(Ear::Face(ProcessorId(9)), &outputs(5..6));
        ears.listen(&mut session, |_| {});
        assert_eq!(session.probing(), outputs(5..6));
        ears.listen(&mut session, |_| {});
        assert!(session.probing().is_empty());
    }

    #[test]
    fn past_the_most_the_visualiser_gives_way_from_the_end_and_is_told() {
        let mut session = crate::App::mix().session;
        let mut ears = Ears::default();
        let many = outputs(1..1 + MAX_PROBES as u64);
        ears.want(Ear::Visualiser, &many);
        ears.listen(&mut session, |_| {});
        assert!(many.iter().all(|p| !ears.deaf(*p)));
        // A window opens: two points more than there are.
        let window = [Point::Input(TrackId(3)), Point::Output(TrackId(900))];
        ears.want(Ear::Visualiser, &many);
        ears.want(Ear::Window(ProcessorId(9)), &window);
        ears.listen(&mut session, |_| {});
        assert_eq!(session.probing().len(), MAX_PROBES);
        assert!(window.iter().all(|p| session.probing().contains(p)));
        let (kept, cut) = many.split_at(many.len() - 2);
        assert!(kept.iter().all(|p| !ears.deaf(*p)));
        assert!(cut.iter().all(|p| ears.deaf(*p)));
    }
}
