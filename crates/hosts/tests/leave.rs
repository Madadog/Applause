//! SpectrumWorx aborts in its library's destructors, after the program has done
//! all it had to. This is a library that does the same, and a program that
//! leaves by `applause_hosts::leave`.
#![cfg(any(feature = "clap", feature = "lv2", feature = "vst3"))]

use std::process::Command;

const AGAIN: &str = "APPLAUSE_TEST_LEAVES";

extern "C" fn destructor() {
    std::process::abort();
}

#[test]
fn leaving_does_not_run_the_destructors_of_what_was_loaded() {
    if std::env::var_os(AGAIN).is_some() {
        // SAFETY: a function that takes nothing, which is what it wants.
        unsafe { libc::atexit(destructor) };
        applause_hosts::leave(7);
    }
    let name = "leaving_does_not_run_the_destructors_of_what_was_loaded";
    let mut child = Command::new(std::env::current_exe().unwrap());
    let status = child.args(["--exact", name]).env(AGAIN, "1").status();
    assert_eq!(status.unwrap().code(), Some(7));
}
