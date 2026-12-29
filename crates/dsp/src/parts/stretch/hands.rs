//! **Work shared out among the cores there are.**

use std::sync::Mutex;

/// Below this many seconds of sound it is not worth calling anyone.
const WORTH: f32 = 2.0;
/// No more than this many: what is left to do one after the other takes as long by then.
const MOST: usize = 8;

/// How many cores to put to a recording `long` samples long: one fewer than there are, which
/// is for the song that may be playing.
pub fn there_are(long: usize, rate: f32) -> usize {
    if (long as f32) < WORTH * rate {
        return 1;
    }
    let all = std::thread::available_parallelism().map_or(1, |n| n.get());
    (all - 1).clamp(1, MOST)
}

/// `work` done to each of `all`, by whichever of `hands` is free, and what came of it in the
/// order they were in.
pub fn each<H: Send, T: Send, R: Send>(
    hands: &mut [H],
    all: Vec<T>,
    work: impl Fn(&mut H, T) -> R + Sync,
) -> Vec<R> {
    if hands.len() < 2 || all.len() < 2 {
        let hand = &mut hands[0];
        return all.into_iter().map(|one| work(hand, one)).collect();
    }
    let mut done: Vec<Option<R>> = all.iter().map(|_| None).collect();
    let left = Mutex::new(all.into_iter().zip(&mut done));
    let toil = |hand: &mut H| loop {
        // Let go of before the work begins.
        let next = left.lock().unwrap_or_else(|e| e.into_inner()).next();
        let Some((one, to)) = next else { return };
        *to = Some(work(hand, one));
    };
    std::thread::scope(|on| {
        let (first, rest) = hands.split_at_mut(1);
        for hand in rest {
            // No thread to be had: then there is one fewer.
            let named = std::thread::Builder::new().name("stretch".into());
            let _ = named.spawn_scoped(on, || toil(hand));
        }
        toil(&mut first[0]);
    });
    drop(left);
    done.into_iter().flatten().collect()
}
