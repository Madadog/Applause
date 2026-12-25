//! The workspace layering rules, checked by `cargo test`.
//!
//! `ARCHITECTURE.md` describes the crate tiers in prose. The rules that can be
//! checked mechanically live here as tests, so they cannot quietly drift.
//!
//! ```text
//!  4  apps        studio · cli · tracker
//!  3  client      edit                  — selection · focus · actions
//!  2  session     session               — the headless DAW
//!  1  domain      model · model-derive · engine
//!  0  foundation  time · midi · audio-file · stretch · plugin · dsp ·
//!                 hosts · scan · rt · io
//! ```
//!
//! A crate in `crates/` with no declared rank fails the test: adding a crate is
//! the moment to decide what it may depend on.
//!
//! "Arrows point down" is not the whole law, because it would still let an app
//! reach the engine directly. A second test says that **tier 3 and above** go
//! *through* `applause-session`: no engine, hosting, plugin scan or device
//! layer. Tier 3 is included because `applause-edit` is the crate most tempted
//! to reach: an action that wants the device's sample rate or wants to start a
//! bounce takes them as an input and returns a `Request` instead.
//!
//! This package ships no code. It is a home for `tests/layering.rs`, and for
//! two rules of the same kind that are not about layers: `tests/one_build.rs`
//! (the usual cargo commands share one build of every dependency) and
//! `tests/environment.rs` (only a program's `main` knows what machine it is
//! on).

// Named for its manifest alone: see `crates/one-build/Cargo.toml`.
use applause_one_build as _;
