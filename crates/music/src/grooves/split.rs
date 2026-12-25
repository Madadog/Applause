//! One part of a pattern: only the hats, everything but the kick.

use crate::drums::{Family, Piece};
use crate::pattern::Pattern;

impl Pattern {
    /// The drums this pattern uses, in General MIDI order. Reads the notes as
    /// drums; notes that name none are skipped.
    pub fn pieces(&self) -> Vec<Piece> {
        let mut found: Vec<Piece> = self
            .notes
            .iter()
            .filter_map(|n| Piece::from_gm(n.pitch))
            .collect();
        found.sort_unstable();
        found.dedup();
        found
    }

    /// The families those drums belong to.
    pub fn families(&self) -> Vec<Family> {
        let mut found: Vec<Family> = self.pieces().into_iter().map(Piece::family).collect();
        found.sort_unstable();
        found.dedup();
        found
    }

    /// Only these drums. Length and meter stay, so the result still lines up
    /// with what it came out of.
    pub fn only(&self, pieces: &[Piece]) -> Pattern {
        self.where_piece(|p| p.is_some_and(|p| pieces.contains(&p)))
    }

    /// Everything but these drums.
    pub fn without(&self, pieces: &[Piece]) -> Pattern {
        self.where_piece(|p| p.is_none_or(|p| !pieces.contains(&p)))
    }

    /// Only these families: one track for the cymbals.
    pub fn only_families(&self, families: &[Family]) -> Pattern {
        self.where_piece(|p| p.is_some_and(|p| families.contains(&p.family())))
    }

    /// Everything but these families.
    pub fn without_families(&self, families: &[Family]) -> Pattern {
        self.where_piece(|p| p.is_none_or(|p| !families.contains(&p.family())))
    }

    /// One pattern per family it uses, for putting each on a track of its own.
    pub fn split_by_family(&self) -> Vec<(Family, Pattern)> {
        self.families()
            .into_iter()
            .map(|f| {
                let mut p = self.only_families(&[f]);
                p.name = format!("{} - {}", self.name, f.name());
                (f, p)
            })
            .collect()
    }

    fn where_piece(&self, keep: impl Fn(Option<Piece>) -> bool) -> Pattern {
        let mut out = self.clone();
        out.notes.retain(|n| keep(Piece::from_gm(n.pitch)));
        out
    }
}
