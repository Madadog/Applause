//! **Where the parts of a RIFF file are**, found without reading what is in them.

use std::io::{self, Read, Seek, SeekFrom};

/// The most chunks looked for in one list. There are about twenty in a SoundFont.
const MOST: usize = 1_000;

/// A named stretch of a file, in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chunk {
    pub id: [u8; 4],
    pub at: u64,
    pub size: u64,
}

impl Chunk {
    pub fn end(&self) -> u64 {
        self.at + self.size
    }

    /// What is in it, or as much as `most` bytes of that.
    pub fn read(&self, src: &mut (impl Read + Seek), most: u64) -> io::Result<Vec<u8>> {
        let mut bytes = vec![0; self.size.min(most) as usize];
        src.seek(SeekFrom::Start(self.at))?;
        src.read_exact(&mut bytes)?;
        Ok(bytes)
    }
}

/// The chunks from `from` to `to`, which is in the file. One that says it is
/// longer than what is left is what is left.
pub fn chunks(src: &mut (impl Read + Seek), from: u64, to: u64) -> io::Result<Vec<Chunk>> {
    let mut found = Vec::new();
    let mut at = from;
    while at + 8 <= to && found.len() < MOST {
        src.seek(SeekFrom::Start(at))?;
        let mut head = [0; 8];
        src.read_exact(&mut head)?;
        let [a, b, c, d, size @ ..] = head;
        let chunk = Chunk {
            id: [a, b, c, d],
            at: at + 8,
            size: u64::from(u32::from_le_bytes(size)).min(to - at - 8),
        };
        found.push(chunk);
        at = after(src, &chunk, to)?;
    }
    Ok(found)
}

/// Where the chunk after `chunk` begins. An odd one is made even by a nought;
/// some programs that write SoundFonts leave it out.
fn after(src: &mut (impl Read + Seek), chunk: &Chunk, to: u64) -> io::Result<u64> {
    let end = chunk.end();
    if chunk.size % 2 == 0 || end + 4 > to {
        return Ok(end + chunk.size % 2);
    }
    let mut next = [0; 4];
    src.seek(SeekFrom::Start(end))?;
    src.read_exact(&mut next)?;
    let is_name = next.iter().all(|c| c.is_ascii_alphanumeric());
    Ok(end + u64::from(!is_name))
}
