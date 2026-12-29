//! **A WAV of samples that are whole numbers already**, written as they are,
//! with what [`Marks`] say of them.

use std::io;

use crate::Marks;

/// How whole samples are kept.
#[derive(Clone, Copy, Debug)]
pub struct Pcm {
    pub channels: u16,
    pub rate: u32,
    /// 16 or 24.
    pub bits: u16,
}

/// The file, of the bytes of each of its channels.
pub fn wav(format: &Pcm, channels: &[Vec<u8>], marks: &Marks) -> io::Result<Vec<u8>> {
    let wide = usize::from(format.bits / 8);
    let frames = channels.iter().map(|c| c.len() / wide).min().unwrap_or(0);
    let align = u32::from(format.channels) * u32::from(format.bits / 8);
    let marks = sampler(format.rate, marks);
    let long = frames as u64 * u64::from(align);
    let Ok(size) = u32::try_from(long + marks.len() as u64 + 44 + 1) else {
        let why = "it is past the 4 GB a WAV can hold";
        return Err(io::Error::new(io::ErrorKind::InvalidData, why));
    };
    let mut out = Vec::with_capacity(size as usize);
    out.extend(b"RIFF\0\0\0\0WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(format.channels.to_le_bytes());
    out.extend(format.rate.to_le_bytes());
    out.extend(format.rate.wrapping_mul(align).to_le_bytes());
    out.extend((align as u16).to_le_bytes());
    out.extend(format.bits.to_le_bytes());
    out.extend(marks);
    out.extend(b"data");
    out.extend((long as u32).to_le_bytes());
    match channels {
        [one] => out.extend(&one[..frames * wide]),
        _ => {
            for n in 0..frames {
                let each = channels.iter().map(|c| &c[n * wide..(n + 1) * wide]);
                each.for_each(|sample| out.extend(sample));
            }
        }
    }
    out.resize(out.len() + out.len() % 2, 0);
    let whole = out.len() as u32 - 8;
    out[4..8].copy_from_slice(&whole.to_le_bytes());
    Ok(out)
}

/// The `smpl` chunk: the note a recording is at and where it goes round.
fn sampler(rate: u32, marks: &Marks) -> Vec<u8> {
    let Some((key, cents)) = marks.root else {
        return Vec::new();
    };
    // It is said as a note and how far over that it was recorded.
    let at = f64::from(key) - f64::from(cents) / 100.0;
    let note = at.floor().clamp(0.0, 127.0);
    let over = ((at - note).clamp(0.0, 1.0) * f64::from(u32::MAX)).round();
    let mut words = vec![
        0,
        0,
        1_000_000_000 / rate.max(1),
        note as u32,
        over as u32,
        0,
        0,
        marks.loops.len() as u32,
        0,
    ];
    for (n, l) in marks.loops.iter().enumerate() {
        // The last sample of it, where ours is the first after.
        let last = l.to.saturating_sub(1);
        words.extend([
            n as u32,
            u32::from(l.both),
            l.from as u32,
            last as u32,
            0,
            0,
        ]);
    }
    let mut chunk = b"smpl".to_vec();
    chunk.extend((words.len() as u32 * 4).to_le_bytes());
    chunk.extend(words.iter().flat_map(|w| w.to_le_bytes()));
    chunk
}
