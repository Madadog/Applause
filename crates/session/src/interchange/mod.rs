//! **Whole songs to and from other programs**, as a `.dawproject`: the open format that
//! Bitwig Studio, Studio One and Cubase read and write. It is an archive with the song in
//! XML (`project.xml`), its recordings, and what each plugin had to say about itself.
//!
//! [`write`] and [`read`] are pure functions between a
//! [`Document`](applause_model::Document) and that text; [`xml`] is as much of XML as they
//! need, and [`presets`] the two kinds of file a plugin's state is kept in. Rendering what
//! only this program can play, and the files, are the session's
//! (`session/daw_project.rs`).

pub(crate) mod presets;
pub(crate) mod read;
pub(crate) mod write;
pub(crate) mod xml;
