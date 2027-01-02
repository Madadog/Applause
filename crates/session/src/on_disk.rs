//! **Long recordings on the disk.**
//!
//! What a song plays is held in memory, as plain samples, until there is more of it than
//! [`ENOUGH`]. From then on the longest recordings are written to a file without a name, which
//! is mapped: to whoever reads them nothing has changed, and the system keeps as much of them
//! in memory as there is room for, and lets go of it when somebody needs the room.
//!
//! What it let go of would have to be fetched in the middle of a block. So a thread goes
//! [`AHEAD`] of the song and has a look at what is played next ([`Reader`]).

use std::path::Path;
use std::sync::Arc;

use applause_engine::{Program, Source};

/// How many samples are held before any go to the disk: half a gigabyte of them, which is three
/// quarters of an hour of one microphone. A recording shorter than a 32nd of that, a minute and a
/// half, is not worth a file.
pub(crate) const ENOUGH: usize = 128 << 20;
/// How far the reader is ahead of the song, in seconds.
const AHEAD: f64 = 10.0;
/// And how far past where a loop begins, for the song gets there without a warning.
const AGAIN: f64 = 3.0;

/// How many samples there are in `source` that take up memory.
pub(crate) fn holds(source: &Source) -> usize {
    match source.is_lent() {
        true => 0,
        false => source.frames() * source.channels(),
    }
}

/// `source` with its samples in a file, in the folder `dir`, that is gone when it is.
#[cfg(not(target_os = "emscripten"))]
pub(crate) fn moved(source: &Source, dir: &Path) -> std::io::Result<Arc<Source>> {
    use applause_engine::Lent;
    use memmap2::Mmap;
    use std::io::{BufWriter, Write};

    /// How many bytes a sample has.
    const EACH: usize = size_of::<f32>();

    struct Part {
        file: Arc<Mmap>,
        from: usize,
        len: usize,
    }

    impl Lent for Part {
        fn samples(&self) -> &[f32] {
            // SAFETY: the file is this process's own, has no name for another to find it by,
            // and is not written to again. It is as long as what was written, which is every
            // channel whole, and a map begins on a page, so each sample is where one may be;
            // and every four bytes are some `f32`.
            unsafe {
                let first = self.file.as_ptr().cast::<f32>().add(self.from);
                std::slice::from_raw_parts(first, self.len)
            }
        }
    }

    std::fs::create_dir_all(dir)?;
    let file = tempfile::tempfile_in(dir)?;
    let mut to = BufWriter::with_capacity(1 << 20, file);
    for c in 0..source.channels() {
        for some in source.channel(c).chunks(1024) {
            let mut bytes = [0u8; 1024 * EACH];
            for (to, x) in bytes.chunks_exact_mut(EACH).zip(some) {
                to.copy_from_slice(&x.to_ne_bytes());
            }
            to.write_all(&bytes[..some.len() * EACH])?;
        }
    }
    let file = to.into_inner().map_err(|e| e.into_error())?;
    // SAFETY: nobody else has this file, and here it is not written to any more.
    let map = Arc::new(unsafe { Mmap::map(&file)? });
    let len = source.frames();
    if map.len() != len * source.channels() * EACH {
        return Err(std::io::ErrorKind::UnexpectedEof.into());
    }
    let part = |c| Box::new(Part { file: Arc::clone(&map), from: c * len, len }) as Box<dyn Lent>;
    Ok(Source::lent((0..source.channels()).map(part).collect()))
}

#[cfg(target_os = "emscripten")]
pub(crate) fn moved(_: &Source, _: &Path) -> std::io::Result<Arc<Source>> {
    Err(std::io::ErrorKind::Unsupported.into())
}

/// A stretch of the song, and what of a source is heard in it.
struct Heard {
    at: u64,
    len: u64,
    source: Arc<Source>,
    /// Where in the source it is at first and at last.
    from: f64,
    to: f64,
}

/// What has to be fetched: from one place in a source to another.
type Errand = (Arc<Source>, usize, usize);

/// Goes ahead of the song.
#[derive(Default)]
pub(crate) struct Reader {
    plays: Vec<Heard>,
    rate: f64,
    again: Option<u64>,
    goes_to: Option<u64>,
    /// Where the song was when there was a look last.
    looked: Option<u64>,
    thread: Option<std::sync::mpsc::Sender<Vec<Errand>>>,
}

impl Reader {
    /// The song is another.
    pub fn plays(&mut self, program: &Program, rate: f64) {
        self.looked = None;
        self.rate = rate;
        self.again = program.loop_region().map(|(from, _)| from);
        self.plays.clear();
        for node in program.nodes() {
            for span in node.spans.iter().chain(node.under.iter()) {
                let clip = &node.clips[span.clip as usize];
                if !clip.source.is_lent() {
                    continue;
                }
                let (from, to) = (clip.reads(span.rel), clip.reads(span.rel + span.len));
                self.plays.push(Heard { at: span.at, len: span.len, source: Arc::clone(&clip.source), from, to });
            }
        }
    }

    /// It is known to go on from there next.
    pub fn goes_to(&mut self, to: Option<u64>) {
        if to != self.goes_to {
            self.goes_to = to;
            self.looked = None;
        }
    }

    /// The song is at `at`. To be called often.
    pub fn follow(&mut self, at: u64) {
        let step = (AHEAD / 4.0 * self.rate) as u64;
        let near = self.looked.is_some_and(|l| (l..l + step).contains(&at));
        if self.plays.is_empty() || near {
            return;
        }
        self.looked = Some(at);
        let errands = self.errands(at);
        if errands.is_empty() {
            return;
        }
        let thread = self.thread.get_or_insert_with(|| {
            let (tx, rx) = std::sync::mpsc::channel::<Vec<Errand>>();
            let fetch = move || rx.into_iter().flatten().for_each(|e| look(&e));
            // With none the song fetches for itself, as it can.
            let _ = std::thread::Builder::new().name("read ahead".into()).spawn(fetch);
            tx
        });
        let _ = thread.send(errands);
    }

    fn errands(&self, at: u64) -> Vec<Errand> {
        let long = |seconds: f64| (seconds * self.rate) as u64;
        let again = self.again.into_iter().chain(self.goes_to).map(|from| (from, from + long(AGAIN)));
        let mut errands = Vec::new();
        for (from, to) in std::iter::once((at, at + long(AHEAD))).chain(again) {
            for p in self.plays.iter().filter(|p| p.at < to && from < p.at + p.len) {
                let part = |t: u64| {
                    let along = (t.clamp(p.at, p.at + p.len) - p.at) as f64 / p.len.max(1) as f64;
                    p.from + (p.to - p.from) * along
                };
                let (a, b) = (part(from), part(to));
                // A clip that is played backwards is read from its end.
                let (a, b) = (a.min(b).max(0.0) as usize, a.max(b).max(0.0) as usize + 64);
                errands.push((Arc::clone(&p.source), a.saturating_sub(64), b.min(p.source.frames())));
            }
        }
        errands
    }
}

/// Look at what there is, one sample a page, which is as good as all of them.
fn look((source, from, to): &Errand) {
    for c in 0..source.channels() {
        let all = source.channel(c);
        for x in all.get(*from..*to).into_iter().flatten().step_by(1024) {
            std::hint::black_box(*x);
        }
    }
}

#[cfg(all(test, not(target_os = "emscripten")))]
mod tests {
    use super::*;
    use applause_engine::{ClipSpec, NodeId, NodeSpec, ProgramBuilder};

    #[test]
    fn what_is_moved_is_the_same_to_the_last_bit() {
        let side = |by: f32| (0..10_001).map(|i| (i as f32 * by).sin()).collect::<Vec<_>>();
        let source = Source::stereo(side(0.1), side(0.3));
        let there = moved(&source, &std::env::temp_dir()).unwrap();
        assert!(there.is_lent() && holds(&there) == 0 && holds(&source) == 20_002);
        assert_eq!((there.frames(), there.channels()), (10_001, 2));
        for c in 0..2 {
            assert!(there.channel(c) == source.channel(c));
        }
        assert_eq!(there.frame(10_000), source.frame(10_000));
    }

    #[test]
    fn nowhere_to_put_it_is_said() {
        let file = tempfile::NamedTempFile::new().unwrap();
        assert!(moved(&Source::mono(vec![0.0; 10]), file.path()).is_err());
    }

    #[test]
    fn the_reader_is_where_the_song_will_be() {
        let dir = std::env::temp_dir();
        let source = moved(&Source::mono(vec![0.5; 100_000]), &dir).unwrap();
        // A second is a hundred samples here.
        let mut clip = ClipSpec::new(Arc::clone(&source), 5_000, 50_000);
        clip.offset = 1_000;
        let held = ClipSpec::new(Source::mono(vec![0.5; 100_000]), 0, 50_000);
        let mut b = ProgramBuilder::new(1);
        b.node(NodeSpec::new(NodeId(1)).clips([clip.clone()]));
        b.node(NodeSpec::new(NodeId(2)).clips([held]));
        clip.reversed = true;
        b.node(NodeSpec::new(NodeId(3)).clips([clip]));
        let mut reader = Reader::default();
        reader.plays(&b.build().unwrap(), 100.0);
        assert!(reader.errands(0).is_empty(), "it is not near yet");
        let parts: Vec<_> = reader.errands(6_000).iter().map(|(_, a, b)| (*a, *b)).collect();
        // A thousand samples each, from what is played there, and a little on both sides.
        assert_eq!(parts[0], (1_936, 3_064));
        assert!(parts[1].0 < 48_999 + 64 && parts[1].1 >= 50_000 && parts[1].1 - parts[1].0 < 1_200, "{parts:?}");
        assert_eq!(parts.len(), 2, "what is held is there anyway");
    }
}
