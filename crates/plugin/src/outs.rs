//! **The separate outputs of an instrument**: the snare of a kit by itself, so that it
//! can have a channel and effects of its own.
//!
//! What is asked for goes there and *not* into the main output, which is all the rest.
//! So nothing is heard twice, and taking an output away again puts it back into the whole.

/// The most outputs of one instrument that are taken apart at once.
pub const OUTS: usize = 32;

/// One that an instrument has to offer.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Out {
    /// What a project knows it by: it must go on meaning the same.
    pub id: u16,
    pub name: String,
}

/// Where the outputs that are asked for go: see
/// [`Plugin::process_outs`](crate::Plugin::process_outs).
pub struct Outs<'a> {
    ids: &'a [u16],
    to: &'a mut [[Vec<f32>; 2]],
}

impl<'a> Outs<'a> {
    /// The outputs `ids`, each once, with somewhere for every one of them to go.
    pub fn new(ids: &'a [u16], to: &'a mut [[Vec<f32>; 2]]) -> Self {
        let n = ids.len().min(to.len());
        let (ids, to) = (&ids[..n], &mut to[..n]);
        Self { ids, to }
    }

    /// None at all: everything in the main output.
    pub fn none() -> Outs<'static> {
        Outs { ids: &[], to: &mut [] }
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// Which are asked for.
    pub fn ids(&self) -> &'a [u16] {
        self.ids
    }

    /// Which of them an output is, if it is one.
    pub fn place(&self, id: u16) -> Option<usize> {
        self.ids.iter().position(|i| *i == id)
    }

    /// Left and right of one of them, as long as the block at the least. They are silent
    /// before the instrument is asked, and it adds to them.
    pub fn at(&mut self, place: usize) -> [&mut [f32]; 2] {
        let [l, r] = &mut self.to[place];
        [l, r]
    }

    /// The same of an output by its id, and the main one where it is not asked for.
    pub fn or<'b>(&'b mut self, id: u16, from: usize, main: [&'b mut [f32]; 2]) -> [&'b mut [f32]; 2] {
        match self.place(id) {
            Some(k) => {
                let n = main[0].len();
                self.at(k).map(|x| &mut x[from..from + n])
            }
            None => main,
        }
    }
}
