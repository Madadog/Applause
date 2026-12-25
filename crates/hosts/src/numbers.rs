//! **No editor gets a window number that another has had.**
//!
//! An X server gives each connection a block of numbers for its windows, and
//! gives the lowest free block to the next that asks. A plugin that makes a
//! connection for each of its editors therefore gets, the second time, the very
//! number its first window had — and an editor made in Rust and drawn with GL
//! (Three Osc, Diopser, Crisp) then came up blank, every time. With a number
//! nobody had used it drew, every time. What in the process remembers the old
//! window is not known; it does not matter to this.
//!
//! So before an editor is opened, the blocks that earlier ones had and gave back
//! are taken, by connections of ours that do nothing else. A toolkit with one
//! connection for all its editors (JUCE) gives none back and costs none.

use std::collections::{BTreeSet, VecDeque};
use std::sync::Mutex;

use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::ConnectionExt as _;
use x11rb::rust_connection::RustConnection;

/// The most blocks kept, the oldest going first. A server has only so many for
/// the whole desktop (256 is usual), and a blank editor is better than a program
/// that cannot open a window.
const KEPT: usize = 32;

/// The blocks editors have had, by the first number of each, and the
/// connections that keep them.
struct Blocks<C> {
    had: BTreeSet<u32>,
    kept: VecDeque<C>,
}

static BLOCKS: Mutex<Blocks<RustConnection>> = Mutex::new(Blocks {
    had: BTreeSet::new(),
    kept: VecDeque::new(),
});

impl<C> Blocks<C> {
    /// Take what an earlier editor gave back, until the next block is a new one.
    fn fresh(&mut self, mut connect: impl FnMut() -> Option<(u32, C)>) {
        for _ in 0..KEPT {
            match connect() {
                Some((block, connection)) if self.had.contains(&block) => {
                    self.kept.push_back(connection);
                }
                _ => break,
            }
        }
        while self.kept.len() > KEPT {
            self.kept.pop_front();
        }
    }
}

/// Call before an editor is opened in a window of ours.
pub(crate) fn fresh() {
    let mut blocks = BLOCKS.lock().unwrap_or_else(|e| e.into_inner());
    // Nothing has been given back by an editor that never was.
    if blocks.had.is_empty() {
        return;
    }
    blocks.fresh(|| {
        let (x, _) = x11rb::connect(None).ok()?;
        Some((x.setup().resource_id_base, x))
    });
}

/// Call when an editor is open in `window`: what it put there is its own.
pub(crate) fn note(window: u32) {
    let Ok((x, _)) = x11rb::connect(None) else {
        return;
    };
    let Some(tree) = x.query_tree(window).ok().and_then(|t| t.reply().ok()) else {
        return;
    };
    let block = !x.setup().resource_id_mask;
    let mut blocks = BLOCKS.lock().unwrap_or_else(|e| e.into_inner());
    blocks.had.extend(tree.children.iter().map(|w| w & block));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    /// A server as X is: the lowest free block to whoever asks, and free again
    /// when the connection goes.
    #[derive(Clone, Default)]
    struct Server(Rc<RefCell<BTreeSet<u32>>>);

    struct Connection(Server, u32);

    impl Server {
        fn connect(&self) -> Connection {
            let mut taken = self.0.borrow_mut();
            let block = (1..).find(|b| !taken.contains(b)).unwrap();
            taken.insert(block);
            Connection(self.clone(), block)
        }
    }

    impl Drop for Connection {
        fn drop(&mut self) {
            self.0 .0.borrow_mut().remove(&self.1);
        }
    }

    fn blocks() -> Blocks<Connection> {
        Blocks {
            had: BTreeSet::new(),
            kept: VecDeque::new(),
        }
    }

    /// Open an editor and close it, and say which block it had.
    fn editor(server: &Server, blocks: &mut Blocks<Connection>) -> u32 {
        blocks.fresh(|| {
            let c = server.connect();
            Some((c.1, c))
        });
        let had = server.connect().1;
        blocks.had.insert(had);
        had
    }

    #[test]
    fn an_editor_opened_again_has_a_number_no_editor_had() {
        let (server, mut blocks) = (Server::default(), blocks());
        let had: Vec<u32> = (0..10).map(|_| editor(&server, &mut blocks)).collect();
        let different: BTreeSet<&u32> = had.iter().collect();
        assert_eq!(different.len(), had.len(), "{had:?}");
    }

    #[test]
    fn a_toolkit_that_keeps_its_connection_costs_none() {
        let (server, mut blocks) = (Server::default(), blocks());
        let toolkits = server.connect();
        for _ in 0..10 {
            blocks.had.insert(toolkits.1);
            blocks.fresh(|| {
                let c = server.connect();
                Some((c.1, c))
            });
        }
        assert!(blocks.kept.is_empty());
    }

    #[test]
    fn only_so_many_are_kept_from_the_rest_of_the_desktop() {
        let (server, mut blocks) = (Server::default(), blocks());
        for _ in 0..200 {
            editor(&server, &mut blocks);
        }
        assert!(blocks.kept.len() <= KEPT);
    }
}
