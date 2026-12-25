//! Putting the audio callback thread on the realtime scheduler.

/// Put the **calling** thread on the realtime scheduler (`SCHED_FIFO`) so it
/// isn't preempted by normal threads — a compositor, a game engine's renderer,
/// the OS — and underrun at small buffers.
///
/// **cpal's ALSA backend does not do this**; its callback thread runs at normal
/// priority, and nothing else in the stack will fix that for you. This crate's
/// stream builders call it once per stream from the first callback, which is
/// the only place you are guaranteed to be running *on* the audio thread.
///
/// Best-effort: silently a no-op if the process lacks the `rtprio` permission
/// (no `audio` group membership, no `limits.conf` entry). That is how a DAW
/// degrades — playback simply stays at normal priority — and it is a
/// permission the user has already granted if they run Ardour or JACK.
///
/// The priority chosen is high-but-not-maximum, leaving headroom for a JACK
/// server that must outrank its clients.
#[cfg(target_os = "linux")]
pub fn promote_to_realtime() {
    // SAFETY: scheduler syscalls targeting the current thread (pid 0); no shared
    // state touched. A `SCHED_FIFO` thread that blocks on the device (as an audio
    // callback thread does) cannot starve the system.
    unsafe {
        let max = libc::sched_get_priority_max(libc::SCHED_FIFO);
        let min = libc::sched_get_priority_min(libc::SCHED_FIFO);
        if max < 0 || min < 0 {
            return;
        }
        let prio = min + (max - min) * 3 / 4;
        let param = libc::sched_param {
            sched_priority: prio,
        };
        // Ignore the result: EPERM (no rtprio limit) is expected on locked-down
        // systems and must not be fatal.
        let _ = libc::sched_setscheduler(0, libc::SCHED_FIFO, &param);
    }
}

/// No-op off Linux: other platforms hand out realtime audio threads themselves.
#[cfg(not(target_os = "linux"))]
pub fn promote_to_realtime() {}
