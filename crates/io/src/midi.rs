//! Hardware MIDI, in and [out](Out), via `midir` (ALSA seq on Linux; WinMM / CoreMIDI elsewhere).
//!
//! Enumerate the input ports, open one into an `rtrb` ring, drain the ring from
//! wherever your engine lives. Only **channel-voice** messages are forwarded —
//! clock, sysex and active-sensing are dropped at the callback, so the ring
//! carries nothing you'd have to filter out on the audio thread.
//!
//! A `midir` connection is `Send + !Sync` and **closes when dropped**, so the
//! caller must park it somewhere main-thread-pinned for as long as it wants
//! input from that port — the same discipline the cpal streams need.
use crate::midir::{Ignore, MidiInput, MidiInputConnection};

use crate::error::IoError;
use rtrb::Producer;

use applause_midi::{clock, RawMidi};

/// Where a port's messages go: called on the `midir` callback thread with each
/// channel-voice message. Must never block for long — see [`open_input_port`].
pub type Sink = Box<dyn FnMut(RawMidi) + Send>;

/// A live MIDI input connection: the `midir` callback hands each channel-voice
/// message to a [`Sink`] — usually a push into an `rtrb` ring whose consumer
/// the engine drains. **Dropping this closes the port** (stops callbacks) —
/// keep it alive for as long as input is wanted from that port.
pub type MidiConnection = MidiInputConnection<Sink>;

/// The client name shown to the OS / ALSA sequencer for our MIDI input.
const CLIENT: &str = "Applause";

/// List the names of the available MIDI input ports, in `midir`'s port order (the
/// index a later [`open_input_port`] resolves against). A fresh throwaway client —
/// `midir` requires a `MidiInput` to enumerate. Empty if MIDI is unavailable.
pub fn list_input_ports() -> Vec<String> {
    let Ok(midi) = MidiInput::new(CLIENT) else {
        return Vec::new();
    };
    midi.ports()
        .iter()
        .filter_map(|p| midi.port_name(p).ok())
        .collect()
}

/// Open the MIDI input port named `port_name` (matched against [`list_input_ports`])
/// and feed its channel-voice messages into `producer`. Returns the live connection
/// (which the caller must keep alive) and the port's display name. Matching by name
/// (not a positional index) keeps a click robust if the port list reordered since the
/// picker was drawn (hot-plug) — see the review's device-index finding.
///
/// The callback forwards 1–3 byte **channel-voice** messages (status `0x80..=0xEF`)
/// verbatim — the channel nibble is preserved in `data[0]` so a per-track source can
/// filter by channel, stamped with when the port had it ([`Stamps`]). System
/// messages (clock, sysex, active-sensing) are dropped.
pub fn open_input_port(
    port_name: &str,
    mut producer: Producer<RawMidi>,
) -> Result<(MidiConnection, String), IoError> {
    // Drop on a full ring — a momentary backlog must never block the MIDI
    // callback thread (same wait-free discipline as audio input).
    open_input_port_with(
        port_name,
        Box::new(move |raw| {
            let _ = producer.push(raw);
        }),
    )
}

/// [`open_input_port`] into any [`Sink`] — for several ports feeding one
/// ring, each through a share of its sending end.
pub fn open_input_port_with(
    port_name: &str,
    sink: Sink,
) -> Result<(MidiConnection, String), IoError> {
    let mut midi = MidiInput::new(CLIENT).map_err(|e| IoError::Midi(e.to_string()))?;
    midi.ignore(Ignore::None); // deliver everything; we filter to channel-voice below
    let ports = midi.ports();
    let port = ports
        .iter()
        .find(|p| midi.port_name(p).map(|n| n == port_name).unwrap_or(false))
        .cloned()
        .ok_or_else(|| IoError::Midi(format!("input port {port_name:?} not found")))?;
    let name = midi
        .port_name(&port)
        .unwrap_or_else(|_| port_name.to_string());
    let mut stamps = Stamps::default();
    // `connect` consumes `midi` and moves `producer` in as the callback's user-data.
    let conn = midi
        .connect(
            &port,
            "applause-midi-in",
            move |came, message, sink: &mut Sink| {
                if let Some(mut raw) = channel_voice(message) {
                    raw.frame = stamps.ours(came, clock());
                    sink(raw);
                }
            },
            sink,
        )
        // ConnectError wraps the (!Sync) MidiInput, so format it into a fresh
        // error rather than carrying it — an error type must stay Send + Sync.
        .map_err(|e| IoError::Midi(format!("connect to {name:?} failed: {e}")))?;
    Ok((conn, name))
}

/// Something MIDI messages can be sent to. Sent at once: when that is to be is for
/// whoever sends to wait for. Dropping it closes it.
pub trait Out: Send {
    fn send(&mut self, message: &[u8]);
}

#[cfg(not(target_os = "emscripten"))]
mod out {
    use super::{IoError, Out, CLIENT};
    use crate::midir::{MidiOutput, MidiOutputConnection};

    impl Out for MidiOutputConnection {
        fn send(&mut self, message: &[u8]) {
            // A cable that has been pulled is found out by looking at the list.
            let _ = MidiOutputConnection::send(self, message);
        }
    }

    /// The names of the ports there are to send to, other than this program's own.
    pub fn list_output_ports() -> Vec<String> {
        let Ok(midi) = MidiOutput::new(CLIENT) else {
            return Vec::new();
        };
        let names = midi.ports().into_iter().filter_map(|p| midi.port_name(&p).ok());
        names.filter(|n| !n.starts_with(CLIENT)).collect()
    }

    /// Open the one that is called `port_name`.
    pub fn open_output_port(port_name: &str) -> Result<Box<dyn Out>, IoError> {
        let midi = MidiOutput::new(CLIENT).map_err(|e| IoError::Midi(e.to_string()))?;
        let port = midi
            .ports()
            .into_iter()
            .find(|p| midi.port_name(p).is_ok_and(|n| n == port_name))
            .ok_or_else(|| IoError::Midi(format!("output port {port_name:?} not found")))?;
        let conn = midi
            .connect(&port, "applause-midi-out")
            .map_err(|e| IoError::Midi(format!("connect to {port_name:?} failed: {e}")))?;
        Ok(Box::new(conn))
    }
}

/// A page has nothing to send with yet.
#[cfg(target_os = "emscripten")]
mod out {
    use super::{IoError, Out};

    pub fn list_output_ports() -> Vec<String> {
        Vec::new()
    }

    pub fn open_output_port(port_name: &str) -> Result<Box<dyn Out>, IoError> {
        Err(IoError::Midi(format!("no way to {port_name:?} from a browser")))
    }
}

pub use out::{list_output_ports, open_output_port};

/// A port's own times, in microseconds from whenever it likes, as times on
/// [`clock`].
///
/// The port's say when a message came. This thread is told of it a little later,
/// and how much later is up to what else the machine is doing. It is never told
/// sooner, so the least there has been between the two clocks is how far apart
/// they are.
#[derive(Default)]
struct Stamps {
    /// What was last asked: the port's time, and how far ahead ours was.
    last: Option<(u64, u32)>,
}

/// One clock may run this much faster than the other: a millisecond in twenty
/// seconds, which is more than any two do.
const DRIFT: u64 = 20_000;

impl Stamps {
    fn ours(&mut self, came: u64, now: u32) -> u32 {
        let ahead = now.wrapping_sub(came as u32);
        let ahead = match self.last {
            Some((before, least)) if came >= before => {
                let drifted = least.wrapping_add(((came - before) / DRIFT) as u32);
                // Whichever is less, on a clock that goes round.
                match (ahead.wrapping_sub(drifted) as i32) < 0 {
                    true => ahead,
                    false => drifted,
                }
            }
            // Another clock than it was, or the first there has been.
            _ => ahead,
        };
        self.last = Some((came, ahead));
        applause_midi::stamp(u64::from((came as u32).wrapping_add(ahead)))
    }
}

/// Pack a raw MIDI message into a [`RawMidi`] iff it is a channel-voice message
/// (status `0x80..=0xEF`): note on/off, poly/channel pressure, CC, program change,
/// pitch-bend. Returns `None` for system messages. `data[0]` keeps the full status
/// byte (channel nibble intact) for later per-track channel filtering.
fn channel_voice(message: &[u8]) -> Option<RawMidi> {
    let status = *message.first()?;
    if !(0x80..=0xEF).contains(&status) {
        return None;
    }
    let mut data = [0u8; 3];
    let len = message.len().min(3);
    data[..len].copy_from_slice(&message[..len]);
    Some(RawMidi {
        frame: 0,
        data,
        len: len as u8,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channel_voice_keeps_note_on_with_channel_intact() {
        // Note On, channel 3 (status 0x92), note 60, velocity 100.
        let raw = channel_voice(&[0x92, 60, 100]).expect("channel-voice accepted");
        assert_eq!(raw.len, 3);
        assert_eq!(raw.data, [0x92, 60, 100]);
        assert_eq!(raw.data[0] & 0x0F, 2, "channel nibble (0-based) preserved");
    }

    #[test]
    fn a_message_is_stamped_with_when_the_port_had_it() {
        // A port whose clock began at another moment, and a thread that is told
        // up to five milliseconds late: a message every hundred, for an hour
        // and a half, which is over where the clock goes round.
        let mut stamps = Stamps::default();
        let late = |k: u64| (k * 7919) % 5_000;
        let mut worst = 0;
        for k in 0..54_000u64 {
            let came = 1_000 + k * 100_000;
            let ours = 77_000_000 + came;
            let says = stamps.ours(came, (ours + late(k)) as u32);
            if k > 20 {
                worst = worst.max((says.wrapping_sub(ours as u32) as i32).abs());
            }
        }
        assert!(worst < 500, "{worst} microseconds out");
        // A port that begins again from nothing is taken as it comes.
        assert_eq!(stamps.ours(5, 9_000), 9_000);
    }

    #[test]
    fn channel_voice_packs_two_byte_messages() {
        // Program change (status 0xC0) is 2 bytes.
        let raw = channel_voice(&[0xC0, 7]).expect("program change accepted");
        assert_eq!(raw.len, 2);
        assert_eq!(raw.data, [0xC0, 7, 0]);
    }

    #[test]
    fn channel_voice_drops_system_messages() {
        assert!(channel_voice(&[0xF8]).is_none(), "timing clock dropped");
        assert!(
            channel_voice(&[0xF0, 0x7E, 0xF7]).is_none(),
            "sysex dropped"
        );
        assert!(channel_voice(&[]).is_none(), "empty dropped");
    }
}
