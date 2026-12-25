//! **A plugin in a process of its own**, so that when it crashes or hangs, that is
//! all that does.
//!
//! What comes back from [`Keeper::make`] is what [`crate::instantiate_plugin_ref`]
//! gives: something for the engine to play and something for the main thread to
//! keep. Neither the engine nor the session can tell, except that this one can be
//! in [`Trouble`]. Over there the plugin is hosted by the same code as here, so
//! there is one way each format is spoken to.
//!
//! ```text
//!   this process                              the plugin's
//!   ────────────                              ────────────
//!   engine ── near ──▶ block  ═ shared memory ═ block ──▶ its audio thread ──▶ Plugin
//!   session ─ handle ─▶ process ═══ socket ════ child ──▶ its main thread ───▶ PluginHandle
//!                         │                        │
//!                  waits for its end          waits for ours
//! ```
//!
//! | file | |
//! |---|---|
//! | `block` | the memory the sound goes through, and how each side waits for the other |
//! | `near` | the engine's half: what is asked, and what happens when no answer comes |
//! | `clock` | whether a sound card is waiting for the block, and until when |
//! | `wire` | messages for everything else |
//! | `process` | starting processes, asking them things, and how they end |
//! | `handle` | the main thread's half |
//! | `child` | what the other process does |
//!
//! It is not a wall. The process runs as the user, with the user's files; what
//! is kept in is crashing and hanging, not bad intentions.
//!
//! Linux only, as the rest of hosting is.

mod block;
pub mod child;
mod clock;
mod handle;
mod near;
mod process;
mod wire;

#[cfg(test)]
mod tests;

pub use clock::{live, Live};
pub use handle::{ApartHandle, Trouble};
pub use process::{Keeper, Program};
