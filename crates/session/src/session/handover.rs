//! **Two projects, one machine** — opening a session beside another, and
//! handing the machine from one to the other.
//!
//! A [`Session`] is one project, and everything it holds is one of two kinds.
//! The document, the history, the live plugins and the audio are the
//! project's. The soundcard, the MIDI ports, which inputs are on, whether they
//! are monitored and the list of installed plugins are the *machine's*: there
//! is one of each however many projects are open. New and Open already keep
//! the second kind while replacing the first ([`Session::new_project`]); this
//! is the same line drawn between two sessions that are both open.
//!
//! # One of them has the sound
//!
//! [`Session::hand_over`] moves the machine in one call, so it always belongs
//! to somebody and never to two. The stream is not closed: the device is told
//! to play another engine ([`Device::plug`](crate::Device)), and the MIDI
//! ring's reading end is lifted out of one engine and put in the other, so the
//! ports stay connected.
//!
//! # What becomes of the one that loses it
//!
//! It stops, as if Stop had been pressed: the transport, anything sounding,
//! and any recording — whose take is kept and put on the timeline, because a
//! pass is the one thing here that cannot be done again. Record is switched
//! off with it, so coming back and pressing play does not roll over the take.
//! Nothing keeps playing in the background: there is one transport bar, and
//! sound with no button on screen to stop it is a fault report.
//!
//! Its plugins stay loaded and its engine stays built, so coming back costs
//! nothing, and it can be edited, saved and bounced meanwhile like any session
//! that never opened a device.

use std::sync::Arc;
use std::time::{Duration, Instant};

use applause_model::{Event, TransientCommand};

use super::{song_preview, Session};

/// How long a hand-over waits for the capture thread to finish assembling a
/// pass that was still being recorded. It takes milliseconds; a take later
/// than this arrives at the next [`Session::poll`] instead.
pub(super) const TAKE_PATIENCE: Duration = Duration::from_millis(500);

impl Session {
    /// A new, empty session on the same machine as this one: built at the same
    /// rate, with the same plugin list and the same folder for takes.
    ///
    /// Without the device and the MIDI ports — there is one of each, and
    /// [`hand_over`](Self::hand_over) is what moves them.
    pub fn beside(&self) -> Session {
        let mut s = Session::new(self.cfg);
        s.catalogue = self.catalogue.clone();
        s.scanner = self.scanner.clone();
        s.ignored = self.ignored.clone();
        s.plugins.hosting = self.plugins.hosting.clone();
        s.takes_dir = self.takes_dir.clone();
        s.unpacked_dir = self.unpacked_dir.clone();
        s._own_takes = Arc::clone(&self._own_takes);
        s.song_preview = song_preview::SongPreview::like(&self.song_preview);
        s
    }

    /// Give everything that is the machine's rather than the project's to
    /// `to`: the open device, the MIDI ports, the inputs and monitoring chosen
    /// for them, the plugin list and any scan under way. See the module docs
    /// for what is stopped here.
    ///
    /// `to` is reconfigured to the device first, so it is at the device's rate
    /// before the callback ever plays it. That rebuilds its plugins if the
    /// rate has changed since it last had the device, and costs nothing if it
    /// has not.
    ///
    /// Returns what happened to *this* document — the take of a pass that was
    /// being recorded.
    pub fn hand_over(&mut self, to: &mut Session) -> Vec<Event> {
        self.audition(None);
        self.stop_preview();
        to.want_engine();
        self.probe(&[]);
        self.transport(TransientCommand::Stop);

        to.reconfigure(self.cfg);
        to.request = self.request.clone();
        to.set_song_previews(self.song_preview.is_on());
        to.device = self.device.take();
        if let Some(device) = &mut to.device {
            device.plug(&to.cell);
        }

        // Nothing else drains this engine from here on, so the stop sent above
        // is applied on this thread. The callback may be finishing one more
        // block of it; the cell is what keeps the two apart.
        self.deliver();
        let mut events = self.absorb_takes();
        events.extend(self.settle_loops().0);
        let deadline = Instant::now() + TAKE_PATIENCE;
        while self.handle.takes_pending() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
            events.extend(self.absorb_takes());
        }
        // Asked first, as the publish below is: each is a compile, and this is
        // done on a click.
        if self.transient.recording {
            self.transport(TransientCommand::SetRecording { recording: false });
        }

        // What came in is remembered by whoever has the device: this one
        // lets its memory go now, not when it is next looked at.
        to.set_memory_seconds(self.memory_seconds().0);
        self.tend_memory();
        to.tend_memory();
        to.lost = self.lost.take();

        // The ports, with their ring. The far ends stay connected.
        to.midi = self.midi.take();
        to.readers = std::mem::take(&mut self.readers);
        to.typed = self.typed.take();
        let rx = self.cell.take().take_midi_input();
        to.cell.take().set_midi_input(rx);
        let clocks = self.outside.rest();
        to.outside.wake(clocks, to.history.document(), &to.cell);

        let listens = (&self.record.inputs, self.record.monitor);
        let differs = (&to.record.inputs, to.record.monitor) != listens;
        to.record.inputs = self.record.inputs.clone();
        to.record.monitor = self.record.monitor;

        std::mem::swap(&mut to.catalogue, &mut self.catalogue);
        std::mem::swap(&mut to.scanner, &mut self.scanner);
        std::mem::swap(&mut to.ignored, &mut self.ignored);
        if to.apart() != self.apart() {
            to.set_apart(self.apart().clone());
        }
        to.scanning = self.scanning.take();

        // Edits made while nothing was rendering may have filled the ring, in
        // which case the engine is behind the document. Caught up here rather
        // than at the next poll, so the first block is the project as it is.
        to.cell.take().drain_updates();
        if to.behind || differs {
            to.publish();
            to.cell.take().drain_updates();
        }
        events
    }
}
