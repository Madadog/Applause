//! **How often a picture that moves by itself is drawn.**
//!
//! Playing, the playhead and the meters move whether or not anybody touches
//! anything, and "as often as the screen can" is the easy answer. On a fast
//! screen it is three times the work for a line that is at the same pixel in two
//! frames of every three: at a usual zoom a song goes by at fifty or a hundred
//! pixels a second.
//!
//! So a frame that only time asks for may wait for [`STEP`], as long as nothing
//! would go further than a pixel in that time. That draws 60 times a second at
//! 60 Hz, as before, under 100 at 180, and every frame the screen has when the zoom
//! makes the playhead run. A frame for something the person does is never put off:
//! that one is asked for by the event.

use std::time::Duration;

/// The longest a moving picture waits for its next frame. More than the frame of
/// a 120 Hz screen and less than one at 60 Hz, which so misses none.
pub const STEP: Duration = Duration::from_millis(10);

/// How long the next frame may wait with the fastest thing on screen moving at
/// `speed` pixels a second.
pub fn wait(speed: f64) -> Duration {
    match speed.abs() * STEP.as_secs_f64() <= 1.0 {
        true => STEP,
        false => Duration::ZERO,
    }
}

/// Ask for that frame. Not with `request_repaint_after` alone, which waits for
/// none when told to wait sixteen milliseconds: see below.
pub fn next(ctx: &egui::Context, speed: f64) {
    match wait(speed) {
        Duration::ZERO => ctx.request_repaint(),
        // egui takes a frame off what it is asked for, taking one to last
        // this long, so as not to be late.
        wait => {
            let early = ctx.input(|i| i.predicted_dt).max(0.0);
            ctx.request_repaint_after(wait + Duration::from_secs_f32(early));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_moves_less_than_a_pixel_waits() {
        // Two seconds a bar, at 128 pixels a bar and at 1,280.
        assert_eq!(wait(64.0), STEP);
        assert_eq!(wait(640.0), Duration::ZERO);
        assert_eq!(wait(0.0), STEP, "meters, with the transport stopped");
    }

    #[test]
    fn a_usual_screen_misses_no_frame_and_a_fast_one_does() {
        let refresh = |hz: u32| Duration::from_secs(1) / hz;
        // With time to spare for drawing the frame that asks.
        let slow = Duration::from_millis(3);
        assert!(STEP + slow < refresh(60));
        assert!(STEP + slow < refresh(75));
        assert!(STEP > refresh(120));
    }
}
