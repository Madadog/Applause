//! **The wire between a running LV2 plugin and its open editor.**
//!
//! An LV2 editor is a separate library that knows only the plugin's URI. What
//! it shows of the sound — a tuner's needle, a meter, a scope — is whatever
//! the *host* carries over from the instance, which lives on the audio thread.
//! [`link`] makes the two ends: [`DspEnd`] goes with the instance, and
//! [`UiEnd`] is parked with the handle for as long as the plugin lives, so an
//! editor can be closed and opened again.
//!
//! Three things cross:
//!
//! - **Control ports, out.** The latest value of every one, inputs and outputs
//!   alike, in a [`Levels`] table. Outputs are the meters. Inputs are there so
//!   the editor's knobs follow an automation lane, which moves a port on the
//!   audio thread and tells nobody.
//! - **Atoms, out.** Every event the plugin writes to an atom output port,
//!   whole and in order: spectra, scope data, the answer to a request. A byte
//!   ring; when it is full the newest is dropped.
//! - **Atoms, in.** What the editor writes with `atom:eventTransfer`, handed
//!   to the plugin at the start of the next block. Plugins that draw usually
//!   send nothing until their editor has said "I am open" this way.
//!
//! The audio thread's side neither allocates nor waits, and with no editor
//! open costs a load of [`Shared::open`] and a look at an empty ring.
//!
//! Atom sequences are read and written here as bytes, checked against the
//! buffer they are in. The sizes in them are the plugin's word for it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use crate::mirror::Levels;

/// `LV2_Atom`: a size and a type, ahead of the body.
const ATOM: usize = 8;
/// `LV2_Atom_Sequence`: an atom, then a unit and a pad.
const SEQUENCE: usize = 16;
/// `LV2_Atom_Event`'s timestamp, ahead of its atom.
const STAMP: usize = 8;
/// Our own framing on both rings: port and length.
const FRAME: usize = 8;

/// The least either ring holds. A scope sending stereo audio at 48 kHz fills
/// 40 KB in the tenth of a second a busy frame can take.
const RING_FLOOR: usize = 64 * 1024;
/// And the most, however much a plugin's ports ask for.
const RING_CEILING: usize = 4 * 1024 * 1024;

struct Shared {
    /// An editor is open, so there is somebody to tell.
    open: AtomicBool,
    levels: Levels,
}

/// What the link needs to know about a plugin's ports.
pub(crate) struct Ports<'a> {
    /// Overall indices of every control port, input and output.
    pub controls: &'a [u32],
    /// Bytes of sequence the atom outputs hold between them.
    pub atom_out: usize,
    /// Index of each atom input, and the largest atom an editor may send it.
    pub atom_in: &'a [(u32, usize)],
}

pub(crate) fn link(ports: Ports, sample_rate: f32) -> (DspEnd, Arc<UiEnd>) {
    let shared = Arc::new(Shared {
        open: AtomicBool::new(false),
        levels: Levels::new(ports.controls.iter().copied()),
    });
    // Four blocks of the most a plugin can say in one. A ring nothing can use
    // holds nothing.
    let ring = |bytes: usize| match bytes {
        0 => rtrb::RingBuffer::new(0),
        n => rtrb::RingBuffer::new((n * 4).clamp(RING_FLOOR, RING_CEILING)),
    };
    let (to_ui, from_dsp) = ring(ports.atom_out);
    let (to_dsp, from_ui) = ring(ports.atom_in.iter().map(|(_, n)| n).sum());
    (
        DspEnd {
            shared: Arc::clone(&shared),
            to_ui,
            from_ui,
        },
        Arc::new(UiEnd {
            shared,
            from_dsp: Mutex::new(from_dsp),
            to_dsp: Mutex::new(to_dsp),
            atom_in: ports.atom_in.to_vec(),
            sample_rate,
        }),
    )
}

// ---------------------------------------------------------------------------
// the audio thread's end
// ---------------------------------------------------------------------------

pub(crate) struct DspEnd {
    shared: Arc<Shared>,
    to_ui: rtrb::Producer<u8>,
    from_ui: rtrb::Consumer<u8>,
}

impl DspEnd {
    /// Whether an editor is open. Nothing need be published while none is.
    pub fn open(&self) -> bool {
        self.shared.open.load(Ordering::Acquire)
    }

    /// Where control port `port` is kept, for [`publish`](Self::publish).
    pub fn slot(&self, port: u32) -> Option<usize> {
        self.shared.levels.slot(port)
    }

    pub fn publish(&self, slot: usize, value: f32) {
        self.shared.levels.set(slot, value as f64);
    }

    /// Send every event in `seq`, which the plugin has just written to `port`.
    /// `sequence` is the URID of `atom:Sequence`: an output the plugin left
    /// alone is still the empty chunk the host gave it.
    pub fn send(&mut self, port: u32, seq: &[u8], sequence: u32) {
        for atom in events(seq, sequence) {
            push(&mut self.to_ui, port, atom);
        }
    }

    /// Move what the editor has written into the plugin's input sequences,
    /// which must have been cleared and not yet written to: these are stamped
    /// frame 0 and a sequence is in time order.
    ///
    /// `offer` is given a port and an atom in pieces, puts it there with
    /// [`offer`], and passes on the answer.
    pub fn receive(&mut self, mut offer: impl FnMut(u32, &[&[u8]]) -> bool) {
        while let Some((port, len)) = peek(&mut self.from_ui) {
            let Ok(chunk) = self.from_ui.read_chunk(FRAME + len) else {
                return;
            };
            let (a, b) = chunk.as_slices();
            // Past the frame, which may straddle the ring's end.
            let done = match a.len() >= FRAME {
                true => offer(port, &[&a[FRAME..], b]),
                false => offer(port, &[&b[FRAME - a.len()..]]),
            };
            if !done {
                return;
            }
            chunk.commit_all();
        }
    }
}

/// Put an atom into `seq`, of which an editor may fill `limit` bytes. `false`
/// is "not this block": it stays where it is for the next. One that does not
/// fit an empty sequence never will, and is dropped.
pub(crate) fn offer(seq: &mut [u8], limit: usize, atom: &[&[u8]]) -> bool {
    let empty = used(seq) == SEQUENCE;
    append(seq, limit, atom) || empty
}

// ---------------------------------------------------------------------------
// the editor's end
// ---------------------------------------------------------------------------

/// Parked with the plugin's handle. The locks are never contended by the audio
/// thread, which has the other end of each ring; they are there because an
/// editor may write from a thread of its own.
pub struct UiEnd {
    shared: Arc<Shared>,
    from_dsp: Mutex<rtrb::Consumer<u8>>,
    to_dsp: Mutex<rtrb::Producer<u8>>,
    atom_in: Vec<(u32, usize)>,
    /// What the instance runs at, for an editor that draws time or frequency.
    pub(crate) sample_rate: f32,
}

impl UiEnd {
    /// An editor is about to open. It gets every value afresh, and none of
    /// what was meant for the one before it.
    pub(crate) fn open(&self) {
        let mut ring = self.from_dsp.lock().unwrap();
        let stale = ring.slots();
        if let Ok(chunk) = ring.read_chunk(stale) {
            chunk.commit_all();
        }
        self.shared.levels.forget();
        self.shared.open.store(true, Ordering::Release);
    }

    /// The editor has gone. Anything it wrote on its way out still arrives.
    pub(crate) fn close(&self) {
        self.shared.open.store(false, Ordering::Release);
    }

    /// Every control port that moved since the last call.
    pub(crate) fn levels(&self, each: impl FnMut(u32, f64)) {
        self.shared.levels.take(each);
    }

    /// Hand every atom waiting to `each`, as `(port, the whole atom)`, aligned
    /// as an `LV2_Atom` has to be.
    ///
    /// No lock is held during the call, so an editor may answer from inside
    /// it; and it stops at what was waiting when it was called, so a chatty
    /// plugin cannot keep the window's thread here.
    pub(crate) fn atoms(&self, scratch: &mut Vec<u64>, mut each: impl FnMut(u32, &[u8])) {
        let mut waiting = self.from_dsp.lock().unwrap().slots();
        while waiting > 0 {
            let (port, len) = {
                let mut ring = self.from_dsp.lock().unwrap();
                let Some((port, len)) = peek(&mut ring) else {
                    return;
                };
                if scratch.len() * 8 < len {
                    scratch.resize(len.div_ceil(8), 0);
                }
                if let Ok(frame) = ring.read_chunk(FRAME) {
                    frame.commit_all();
                }
                if ring
                    .pop_entire_slice(&mut bytes_mut(scratch)[..len])
                    .is_err()
                {
                    return;
                }
                (port, len)
            };
            waiting = waiting.saturating_sub(FRAME + len);
            each(port, &bytes_mut(scratch)[..len]);
        }
    }

    /// Queue `atom` (header and body) for the plugin's input `port`. `false`
    /// if it was dropped: the port is not an atom input, the atom is malformed
    /// or too big for the port's buffer, or the plugin is not being run and
    /// the queue is full.
    pub(crate) fn write(&self, port: u32, atom: &[u8]) -> bool {
        let Some(&(_, limit)) = self.atom_in.iter().find(|(p, _)| *p == port) else {
            return false;
        };
        let Some(whole) = whole_atom(atom) else {
            return false;
        };
        whole.len() <= limit && push(&mut self.to_dsp.lock().unwrap(), port, whole)
    }
}

// ---------------------------------------------------------------------------
// framing on the rings
// ---------------------------------------------------------------------------

/// All of it or none of it. The other end may see the frame a moment before
/// the atom behind it, and waits.
fn push(ring: &mut rtrb::Producer<u8>, port: u32, atom: &[u8]) -> bool {
    if ring.slots() < FRAME + atom.len() {
        return false;
    }
    let mut frame = [0u8; FRAME];
    frame[..4].copy_from_slice(&port.to_ne_bytes());
    frame[4..].copy_from_slice(&(atom.len() as u32).to_ne_bytes());
    ring.push_entire_slice(&frame).is_ok() && ring.push_entire_slice(atom).is_ok()
}

/// The frame at the head of the ring, left there, if all of its atom has
/// arrived as well.
fn peek(ring: &mut rtrb::Consumer<u8>) -> Option<(u32, usize)> {
    let ready = ring.slots();
    let chunk = ring.read_chunk(FRAME).ok()?;
    let (a, b) = chunk.as_slices();
    let mut frame = [0u8; FRAME];
    frame[..a.len()].copy_from_slice(a);
    frame[a.len()..].copy_from_slice(b);
    let len = word(&frame, 4)? as usize;
    (ready >= FRAME + len).then_some((word(&frame, 0)?, len))
}

// ---------------------------------------------------------------------------
// atoms, as bytes
// ---------------------------------------------------------------------------

fn word(bytes: &[u8], at: usize) -> Option<u32> {
    let four = bytes.get(at..at + 4)?;
    Some(u32::from_ne_bytes(four.try_into().ok()?))
}

/// Everything in LV2 sits on an eight-byte boundary.
fn padded(n: usize) -> usize {
    n.div_ceil(8) * 8
}

/// The atom at the head of `bytes`, header and body, or `None` if it claims to
/// be bigger than they are.
fn whole_atom(bytes: &[u8]) -> Option<&[u8]> {
    bytes.get(..ATOM.checked_add(word(bytes, 0)? as usize)?)
}

/// The atoms of the events in `seq`, a buffer holding an `LV2_Atom_Sequence`.
/// Stops at the first thing that does not add up.
fn events(seq: &[u8], sequence: u32) -> impl Iterator<Item = &[u8]> {
    let end = match word(seq, 4) {
        Some(kind) if kind == sequence => used(seq).min(seq.len()),
        _ => 0,
    };
    let mut at = SEQUENCE;
    std::iter::from_fn(move || {
        let atom = whole_atom(seq.get(at + STAMP..end)?)?;
        at += padded(STAMP + atom.len());
        Some(atom)
    })
}

/// How much of `seq` is in use: its header and every event so far.
fn used(seq: &[u8]) -> usize {
    ATOM + word(seq, 0).unwrap_or(0) as usize
}

/// Add an event at frame 0 holding the atom whose bytes are `parts`, one after
/// the other, if it fits in the first `limit` bytes.
fn append(seq: &mut [u8], limit: usize, parts: &[&[u8]]) -> bool {
    let at = used(seq);
    let len = STAMP + parts.iter().map(|p| p.len()).sum::<usize>();
    let end = at + padded(len);
    if end > limit.min(seq.len()) {
        return false;
    }
    seq[at..end].fill(0);
    let mut to = at + STAMP;
    for part in parts {
        seq[to..to + part.len()].copy_from_slice(part);
        to += part.len();
    }
    seq[..4].copy_from_slice(&((end - ATOM) as u32).to_ne_bytes());
    true
}

/// Eight-byte-aligned storage as the bytes it is.
fn bytes_mut(words: &mut [u64]) -> &mut [u8] {
    // SAFETY: any bytes are valid `u64`s and the other way round, `u8` needs
    // no alignment, and the length is the same memory counted in bytes.
    unsafe { std::slice::from_raw_parts_mut(words.as_mut_ptr().cast(), words.len() * 8) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEQ: u32 = 7;
    const THING: u32 = 42;

    fn atom(kind: u32, body: &[u8]) -> Vec<u8> {
        let mut out = (body.len() as u32).to_ne_bytes().to_vec();
        out.extend(kind.to_ne_bytes());
        out.extend(body);
        out
    }

    /// An empty sequence in a buffer of `size` bytes, as the host clears one.
    fn sequence(size: usize) -> Vec<u8> {
        let mut seq = vec![0u8; size];
        seq[..4].copy_from_slice(&((SEQUENCE - ATOM) as u32).to_ne_bytes());
        seq[4..8].copy_from_slice(&SEQ.to_ne_bytes());
        seq
    }

    fn wire() -> (DspEnd, Arc<UiEnd>) {
        link(
            Ports {
                controls: &[4, 6],
                atom_out: 4096,
                atom_in: &[(0, 1024)],
            },
            48_000.0,
        )
    }

    fn heard(ui: &UiEnd) -> Vec<(u32, Vec<u8>)> {
        let mut out = Vec::new();
        ui.atoms(&mut Vec::new(), |port, a| {
            assert_eq!(a.as_ptr() as usize % 8, 0, "an LV2_Atom is aligned");
            out.push((port, a.to_vec()));
        });
        out
    }

    #[test]
    fn every_atom_the_plugin_writes_reaches_the_editor_in_order() {
        let (mut dsp, ui) = wire();
        ui.open();
        let mut sent = Vec::new();
        // Far more than the ring holds, so frames straddle its end at every
        // offset; and odd sizes, so padding is exercised.
        for i in 0..4000usize {
            let mut seq = sequence(4096);
            let two = [atom(THING, &vec![i as u8; i % 97]), atom(THING, b"tail")];
            for a in &two {
                assert!(append(&mut seq, 4096, &[a]));
            }
            dsp.send(1, &seq, SEQ);
            sent.extend(two.map(|a| (1, a)));
            if i % 7 == 0 {
                assert_eq!(heard(&ui), std::mem::take(&mut sent));
            }
        }
    }

    #[test]
    fn a_full_ring_drops_whole_events_and_never_half_of_one() {
        let (mut dsp, ui) = wire();
        ui.open();
        let a = atom(THING, &[9; 1000]);
        let mut seq = sequence(4096);
        assert!(append(&mut seq, 4096, &[&a]));
        for _ in 0..1000 {
            dsp.send(1, &seq, SEQ);
        }
        let got = heard(&ui);
        assert!(!got.is_empty() && got.len() < 1000);
        assert!(got.iter().all(|(_, g)| *g == a));
        // And it carries on afterwards.
        dsp.send(1, &seq, SEQ);
        assert_eq!(heard(&ui).len(), 1);
    }

    #[test]
    fn a_sequence_that_lies_about_its_size_is_not_believed() {
        let good = {
            let mut seq = sequence(256);
            assert!(append(&mut seq, 256, &[&atom(THING, b"ok")]));
            seq
        };
        assert_eq!(events(&good, SEQ).count(), 1);

        // Left as the chunk it was handed: the plugin wrote nothing.
        assert_eq!(events(&good, SEQ + 1).count(), 0);

        let mut past_the_end = good.clone();
        past_the_end[..4].copy_from_slice(&u32::MAX.to_ne_bytes());
        // The first event is genuine; what follows is zeroes, an empty atom
        // at a time, and must stop at the end of the buffer.
        assert!(events(&past_the_end, SEQ).count() < 256);

        let mut huge_event = good;
        let size = SEQUENCE + STAMP;
        huge_event[size..size + 4].copy_from_slice(&u32::MAX.to_ne_bytes());
        assert_eq!(events(&huge_event, SEQ).count(), 0);
        assert_eq!(events(&[], SEQ).count(), 0);
    }

    #[test]
    fn what_the_editor_writes_is_in_the_plugins_next_block() {
        let (mut dsp, ui) = wire();
        // With no editor registered as open: the last thing one says is
        // "I am closing", and that has to arrive too.
        let (hello, bye) = (atom(THING, b"ui on"), atom(THING, b"ui off"));
        assert!(ui.write(0, &hello));
        assert!(ui.write(0, &bye));
        assert!(!ui.write(3, &hello), "port 3 takes no atoms");
        assert!(!ui.write(0, &hello[..10]), "half an atom");
        assert!(!ui.write(0, &atom(THING, &[0; 2000])), "more than it holds");

        let mut seq = sequence(2048);
        dsp.receive(|port, atom| {
            assert_eq!(port, 0);
            offer(&mut seq, 1024, atom)
        });
        let got: Vec<&[u8]> = events(&seq, SEQ).collect();
        assert_eq!(got, vec![&hello[..], &bye[..]]);

        let mut next = sequence(2048);
        dsp.receive(|_, atom| offer(&mut next, 1024, atom));
        assert_eq!(events(&next, SEQ).count(), 0, "delivered once");
    }

    #[test]
    fn what_does_not_fit_this_block_is_in_the_next() {
        let (mut dsp, ui) = wire();
        let a = atom(THING, &[1; 600]);
        assert!(ui.write(0, &a));
        assert!(ui.write(0, &a));
        for _ in 0..2 {
            let mut seq = sequence(2048);
            dsp.receive(|_, atom| offer(&mut seq, 1024, atom));
            assert_eq!(events(&seq, SEQ).count(), 1);
        }
        let mut seq = sequence(2048);
        dsp.receive(|_, atom| offer(&mut seq, 1024, atom));
        assert_eq!(events(&seq, SEQ).count(), 0);
    }

    #[test]
    fn a_new_editor_is_told_everything_and_nothing_meant_for_the_last() {
        let (mut dsp, ui) = wire();
        assert!(!dsp.open());
        ui.open();
        assert!(dsp.open());
        let (four, six) = (dsp.slot(4).unwrap(), dsp.slot(6).unwrap());
        dsp.publish(four, 440.0);
        dsp.publish(six, -12.0);
        let mut seq = sequence(256);
        assert!(append(&mut seq, 256, &[&atom(THING, b"stale")]));
        dsp.send(1, &seq, SEQ);
        ui.close();
        assert!(!dsp.open());

        ui.open();
        assert_eq!(heard(&ui), vec![]);
        dsp.publish(four, 440.0);
        let mut got = Vec::new();
        ui.levels(|p, v| got.push((p, v)));
        assert_eq!(got, vec![(4, 440.0)]);
    }

    #[test]
    fn the_audio_threads_end_never_allocates() {
        let (mut dsp, ui) = wire();
        ui.open();
        let a = atom(THING, &[3; 333]);
        let mut out = sequence(4096);
        assert!(append(&mut out, 4096, &[&a]));
        let mut input = sequence(2048);
        let empty = input.clone();
        let slot = dsp.slot(6).unwrap();
        for i in 0..500 {
            ui.write(0, &a);
            input.copy_from_slice(&empty);
            let (_, report) = applause_rt::alloc::count_allocs(|| {
                dsp.receive(|_, atom| offer(&mut input, 1024, atom));
                dsp.publish(slot, i as f32);
                dsp.send(1, &out, SEQ);
            });
            assert_eq!(report.count, 0, "block {i}: {report}");
        }
    }
}
