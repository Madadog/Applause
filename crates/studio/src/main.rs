//! The `studio` binary: the app in a window (`desktop.rs`), or, built for a
//! browser, in a page ([`applause_studio::web`]).

#[cfg(not(target_os = "emscripten"))]
mod desktop;

#[cfg(not(target_os = "emscripten"))]
fn main() -> eframe::Result<()> {
    desktop::main()
}

#[cfg(target_os = "emscripten")]
fn main() {
    applause_studio::web::main();
}
