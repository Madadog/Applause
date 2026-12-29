//! **Packets of one length**: MP3, AAC and ALAC, each of whose packets gives
//! as many samples as the last. Where the packets are is a list, whatever kind
//! of file it was found in, so any of them can be gone to at once.

use std::io;

use symphonia_core::codecs::audio::well_known::{CODEC_ID_AAC, CODEC_ID_ALAC, CODEC_ID_MP3};
use symphonia_core::codecs::audio::{AudioCodecParameters, AudioDecoder, AudioDecoderOptions};
use symphonia_core::packet::PacketRef;
use symphonia_core::units::{Duration, Timestamp};

use crate::mpeg::Scan;
use crate::packed::Unpack;
use crate::source::{bad, Window};

/// Where one is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Packet {
    pub at: u64,
    pub size: u32,
}

/// The longest there is any reason for.
pub(crate) const LONGEST: u32 = 1 << 20;

/// What unpacks one.
pub(crate) type Decoder = Box<dyn AudioDecoder>;

pub(crate) fn said(e: symphonia_core::errors::Error) -> io::Error {
    match e {
        symphonia_core::errors::Error::IoError(e) => e,
        e => bad(e.to_string()),
    }
}

pub(crate) fn mp3(rate: u32) -> io::Result<Decoder> {
    let mut about = AudioCodecParameters::new();
    about.for_codec(CODEC_ID_MP3).with_sample_rate(rate);
    let new = symphonia_bundle_mp3::MpaDecoder::try_new(&about, &AudioDecoderOptions::default());
    Ok(Box::new(new.map_err(said)?))
}

/// `config` is what the file says about how it was packed.
pub(crate) fn aac(config: &[u8]) -> io::Result<Decoder> {
    let mut about = AudioCodecParameters::new();
    about.for_codec(CODEC_ID_AAC).with_extra_data(config.into());
    let new = symphonia_codec_aac::AacDecoder::try_new(&about, &AudioDecoderOptions::default());
    Ok(Box::new(new.map_err(said)?))
}

pub(crate) fn alac(config: &[u8]) -> io::Result<Decoder> {
    let mut about = AudioCodecParameters::new();
    about
        .for_codec(CODEC_ID_ALAC)
        .with_extra_data(config.into());
    let new = symphonia_codec_alac::AlacDecoder::try_new(&about, &AudioDecoderOptions::default());
    Ok(Box::new(new.map_err(said)?))
}

pub(crate) struct Table<'a> {
    src: Window<'a>,
    packets: Vec<Packet>,
    /// Finds more of them, where they are not known from the beginning.
    scan: Option<Scan>,
    decoder: Decoder,
    channels: usize,
    /// Frames in each.
    each: u64,
    next: usize,
    /// What of those before one has to be unpacked for it to be right.
    lead: Lead,
    /// How many have been unpacked in vain, until one has not been.
    failed: Option<usize>,
}

/// What a packet needs of the ones before it, when they were not unpacked.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Lead {
    Nothing,
    /// The one before, with which it is mixed.
    One,
    /// That, and what that one needs: as many bytes before it, in which it may
    /// have begun.
    Bytes(u32),
}

/// After so many damaged packets and not a good one it is something else.
const PATIENCE: usize = 64;

impl<'a> Table<'a> {
    pub fn new(
        src: Window<'a>,
        packets: Vec<Packet>,
        scan: Option<Scan>,
        decoder: Decoder,
        channels: u16,
        each: u32,
        lead: Lead,
    ) -> Self {
        Self {
            src,
            packets,
            scan,
            decoder,
            channels: channels.into(),
            each: each.into(),
            next: 0,
            lead,
            failed: Some(0),
        }
    }

    /// The packet to begin with for number `n` to be right.
    fn lead(&self, n: usize) -> usize {
        let (one, mut bytes) = match self.lead {
            Lead::Nothing => return n,
            Lead::One => (1, 0),
            Lead::Bytes(bytes) => (1, i64::from(bytes)),
        };
        let mut first = n.saturating_sub(one);
        while bytes > 0 && first > 0 {
            first -= 1;
            // What is in front of a packet is not of those bytes.
            bytes -= (i64::from(self.packets[first].size) - 38).max(1);
        }
        first
    }

    fn packet(&mut self, n: usize) -> io::Result<Option<Packet>> {
        while self.packets.len() <= n {
            let Some(scan) = &mut self.scan else {
                return Ok(None);
            };
            match scan.next(&mut self.src)? {
                Some(packet) => self.packets.push(packet),
                None => self.scan = None,
            }
        }
        Ok(Some(self.packets[n]))
    }

    /// Unpack one, if it can be.
    fn unpack(&mut self, packet: Packet, out: &mut Vec<f32>) -> Result<(), String> {
        let bytes = match self.src.get(packet.at, packet.size as usize) {
            Ok(Some(bytes)) => bytes,
            Ok(None) => return Err("it is cut short".into()),
            Err(e) => return Err(e.to_string()),
        };
        let packet = PacketRef::new(0, Timestamp::ZERO, Duration::from(self.each), bytes);
        let got = self.decoder.decode_ref(&packet);
        let got = got.map_err(|e| e.to_string())?;
        if got.num_planes() != self.channels {
            return Err("it changes its number of channels".into());
        }
        let from = out.len();
        out.resize(from + got.samples_interleaved(), 0.0);
        got.copy_to_slice_interleaved(&mut out[from..]);
        Ok(())
    }
}

impl Unpack for Table<'_> {
    fn more(&mut self, out: &mut Vec<f32>) -> io::Result<Option<u64>> {
        let n = self.next;
        let Some(packet) = self.packet(n)? else {
            return match self.failed {
                Some(failed) if failed > 0 => Err(bad("it is damaged")),
                _ => Ok(None),
            };
        };
        self.next += 1;
        match (self.unpack(packet, out), self.failed) {
            (Ok(()), _) => self.failed = None,
            (Err(why), Some(failed)) if failed >= PATIENCE => return Err(bad(why)),
            (Err(_), failed) => {
                self.failed = failed.map(|n| n + 1);
                out.clear();
                out.resize(self.each as usize * self.channels, 0.0);
            }
        }
        Ok(Some(n as u64 * self.each))
    }

    fn go(&mut self, frame: u64) -> io::Result<()> {
        let n = (frame / self.each) as usize;
        self.packet(n)?;
        let n = n.min(self.packets.len());
        let first = self.lead(n);
        self.decoder.reset();
        // What comes of these is wrong, and is not wanted.
        let mut out = Vec::new();
        for packet in first..n {
            let _ = self.unpack(self.packets[packet], &mut out);
            out.clear();
        }
        self.next = n;
        Ok(())
    }
}
