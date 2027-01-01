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
//! Linux only, as the rest of hosting is. In a browser there are no processes and
//! no plugins from elsewhere, and `nowhere` says so.

#[cfg(target_os = "emscripten")]
mod nowhere;
#[cfg(target_os = "emscripten")]
pub use nowhere::{child, live, ApartHandle, Keeper, Lent, Live, Program};

#[cfg(not(target_os = "emscripten"))]
mod block;
#[cfg(not(target_os = "emscripten"))]
pub mod child;
#[cfg(not(target_os = "emscripten"))]
mod clock;
#[cfg(not(target_os = "emscripten"))]
mod handle;
#[cfg(not(target_os = "emscripten"))]
mod near;
#[cfg(not(target_os = "emscripten"))]
mod process;
#[cfg(not(target_os = "emscripten"))]
mod wire;

#[cfg(all(test, not(target_os = "emscripten")))]
mod tests;

#[cfg(not(target_os = "emscripten"))]
pub use clock::{live, Lent, Live};
#[cfg(not(target_os = "emscripten"))]
pub use handle::ApartHandle;
#[cfg(not(target_os = "emscripten"))]
pub use process::{Keeper, Program};

/// What is wrong with a plugin in a process of its own.
#[derive(Clone, Debug, PartialEq)]
pub enum Trouble {
    /// Its process has ended, and how. It is silent, or lets its input by.
    Ended(String),
    /// It plays, but nothing else can be asked of it now.
    Quiet,
}
