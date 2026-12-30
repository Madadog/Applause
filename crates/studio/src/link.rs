//! What a script ([`qa`](crate::qa)) and the app say to each other.

use std::path::PathBuf;

/// What the script and the app say to each other. The runner lives inside
/// egui, which the app cannot reach, so the two meet here.
#[derive(Debug, Default)]
pub struct Link {
    /// Actions to run, in order: the app dispatches them at the top of its
    /// next frame.
    pub acts: Vec<String>,
    /// Where to write the state, at the top of the app's next frame.
    pub dumps: Vec<PathBuf>,
    /// What to tell the soundcard that is not one — see [`crate::fake`].
    pub fakes: Vec<String>,
    /// The app's status line, as of its last frame, for `expect status`.
    pub status: String,
    /// Close the app, without asking.
    pub quit: bool,
    /// How many expectations have failed.
    pub failures: u32,
    /// The script has run out of steps. Without a window to leave open, that
    /// is the end of the run.
    pub finished: bool,
}
