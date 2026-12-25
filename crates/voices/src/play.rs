//! **An instrument small enough to hold in one hand**: plays a bank from
//! beginning to end the way a real one does, for tests and examples, and for
//! anybody who only wants the samples.

use applause_speech::{voice::OWN, Bank, Bend, Body, Coming, Now, Speaks};

/// The lines, one after another, at the bank's own rate; that rate; and where in
/// the samples each sound of each began. What the bank needs to work out
/// beforehand is waited for, as long as `patience` says.
pub fn play(
    bank: &dyn Bank,
    lines: &[Coming],
    body: &Body,
    own: &[f32; OWN],
    patience: std::time::Duration,
) -> Result<Played, String> {
    bank.expect(lines, body, own);
    let began = std::time::Instant::now();
    while bank.waiting() > 0 {
        if began.elapsed() > patience {
            return Err(format!("{} was not ready in time", bank.name()));
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let mut speaker = bank.speaker();
    Ok(perform(speaker.as_mut(), lines, body, own))
}

/// What came of [`play`].
pub struct Played {
    pub rate: f32,
    pub samples: Vec<f32>,
    pub starts: Vec<Vec<usize>>,
}

/// Seconds at a time, as an instrument asks for them.
const PIECE: f32 = 0.0025;

fn perform(speaker: &mut dyn Speaks, lines: &[Coming], body: &Body, own: &[f32; OWN]) -> Played {
    let rate = speaker.rate(body, own);
    let mut samples: Vec<f32> = Vec::new();
    let mut starts = Vec::new();
    let mut fresh = true;
    for coming in lines {
        if coming.gap > 0.0 || fresh {
            samples.resize(samples.len() + (coming.gap * rate) as usize, 0.0);
            speaker.begin();
        }
        let line = &coming.line;
        let key = line.key();
        let began = samples.len();
        let mut edges = vec![0.0f32];
        for p in &line.phones {
            edges.push(edges[edges.len() - 1] + p.long);
        }
        starts.push(edges.iter().map(|e| began + (e * rate) as usize).collect());
        let total = edges[edges.len() - 1];
        let mut t = 0.0;
        while t < total {
            let n = ((PIECE.min(total - t) * rate).ceil() as usize).max(1);
            let next = (t + n as f32 / rate).min(total);
            let at = edges
                .partition_point(|&e| e <= t)
                .clamp(1, line.phones.len())
                - 1;
            let pitch = |t: f32| {
                let at = edges
                    .partition_point(|&e| e <= t)
                    .clamp(1, line.phones.len())
                    - 1;
                let through = (t - edges[at]) / line.phones[at].long.max(1e-6);
                coming.hz * 2f32.powf(tune(&line.melody, at as f32 + through) / 12.0)
            };
            let from = samples.len();
            samples.resize(from + n, 0.0);
            speaker.speak(
                &Now {
                    phones: &line.phones,
                    melody: &line.melody,
                    key,
                    joined: coming.gap <= 0.0 && !fresh,
                    free: coming.free,
                    at,
                    into: t - edges[at],
                    left: edges[at + 1] - t,
                    hz: [pitch(t), pitch(next)],
                    loud: [1.0; 2],
                    body: *body,
                    own,
                },
                &mut samples[from..],
            );
            t = next;
        }
        fresh = false;
    }
    Played {
        rate,
        samples,
        starts,
    }
}

/// The melody at a place, in semitones; sounds are one apart.
pub(crate) fn tune(melody: &[Bend], at: f32) -> f32 {
    let place = |b: &Bend| f32::from(b.phone) + b.through;
    let i = melody.partition_point(|b| place(b) <= at);
    match (i.checked_sub(1).map(|i| melody[i]), melody.get(i)) {
        (Some(a), Some(b)) => {
            let f = (at - place(&a)) / (place(b) - place(&a)).max(1e-6);
            a.semis + (b.semis - a.semis) * f
        }
        (Some(b), None) => b.semis,
        (None, Some(b)) => b.semis,
        (None, None) => 0.0,
    }
}
