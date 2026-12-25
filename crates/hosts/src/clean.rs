//! **A plugin is made in clean memory.**
//!
//! Memory a program gets for the first time is all zeros, and memory it has used
//! before is not. A plugin that forgets to set a field therefore works in every
//! test its authors do, which is to open it in a program just started, and goes
//! wrong in a project that has been open for a while. Surge XT Effects does: its
//! constructor loops from one field to another before either is set, and with
//! something left there it ran off the end of an array and ended the program.
//!
//! So what a plugin asks for while its object is being made is wiped first.
//! glibc has a setting for it, meant for finding the same mistake. Blocks of a
//! kilobyte or less may still come as they were left: those have a cache of
//! their own, which the setting does not reach.
//!
//! Only for the call that makes the object, and not for the setting up after it,
//! because it costs something: a plugin that reserves a lot of memory and leaves
//! it alone has it all for real (50 MB more for plugdata and Shortcircuit XT,
//! nothing for most). Giving the free memory back to the system beforehand costs
//! less, and one time in six was not enough.

use std::sync::{Mutex, MutexGuard};

/// How many plugins are being made: the setting is the whole process's.
static MAKING: Mutex<usize> = Mutex::new(0);

fn making() -> MutexGuard<'static, usize> {
    MAKING.lock().unwrap_or_else(|e| e.into_inner())
}

/// Held while a plugin is made.
pub(crate) struct Clean(());

pub(crate) fn memory() -> Clean {
    let mut making = making();
    if *making == 0 {
        wipe(true);
    }
    *making += 1;
    Clean(())
}

impl Drop for Clean {
    fn drop(&mut self) {
        let mut making = making();
        *making -= 1;
        if *making == 0 {
            wipe(false);
        }
    }
}

#[cfg(target_env = "gnu")]
fn wipe(on: bool) {
    // New memory is filled with the opposite of this byte, so with zeros.
    let byte = if on { 0xff } else { 0 };
    // SAFETY: takes two integers, and a lock of its own.
    unsafe { libc::mallopt(libc::M_PERTURB, byte) };
}

#[cfg(not(target_env = "gnu"))]
fn wipe(_: bool) {}

#[cfg(all(test, target_env = "gnu"))]
mod tests {
    use super::*;

    /// The size of Surge XT Effects, which comes from what others gave back.
    const SIZE: usize = 52_000;

    /// How many bytes of a new block are not zero, with used ones to be had.
    fn dirt() -> usize {
        // SAFETY: each block is written and read within its size and freed once.
        unsafe {
            let used: Vec<*mut u8> = (0..8).map(|_| libc::malloc(SIZE).cast()).collect();
            used.iter().for_each(|p| p.write_bytes(0xa5, SIZE));
            // Every other one, or they would be joined and given to the system.
            used.iter().step_by(2).for_each(|p| libc::free(p.cast()));
            let new: *mut u8 = libc::malloc(SIZE).cast();
            let dirt = (0..SIZE).filter(|&i| new.add(i).read() != 0).count();
            libc::free(new.cast());
            let rest = used.iter().skip(1).step_by(2);
            rest.for_each(|p| libc::free(p.cast()));
            dirt
        }
    }

    /// In time: other tests make plugins too, and the setting is everybody's.
    fn dirty() -> bool {
        (0..500).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(10));
            dirt() > SIZE / 2
        })
    }

    #[test]
    fn what_a_plugin_is_given_while_it_is_made_is_zeros() {
        assert!(dirty(), "there is nothing to clean");
        let one = memory();
        let another = memory();
        assert_eq!(dirt(), 0);
        drop(one);
        assert_eq!(dirt(), 0, "another is still being made");
        drop(another);
        assert!(dirty(), "nobody else pays for it");
    }
}
