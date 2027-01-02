//! **Take a recording apart**: `unmix song.f32 44100 out` reads 32-bit floats, left and right
//! in turn, and writes `out-Voice.f32` and the other three the same way.

use applause_dsp::unmix::{unmix, PARTS};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [song, rate, out] = &args[..] else {
        return eprintln!("unmix song.f32 RATE OUT");
    };
    let bytes = std::fs::read(song).expect("the song");
    let all: Vec<f32> = bytes.chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect();
    let side = |c: usize| all.iter().skip(c).step_by(2).copied().collect::<Vec<f32>>();
    let (l, r) = (side(0), side(1));
    let from = std::time::Instant::now();
    let parts = unmix(&[&l, &r], rate.parse().expect("a rate"), 4, |_| true).unwrap();
    eprintln!("{:.2} s for {:.1} s", from.elapsed().as_secs_f32(), l.len() as f32 / rate.parse::<f32>().unwrap());
    for (name, part) in PARTS.iter().zip(&parts) {
        let bytes: Vec<u8> = part[0].iter().zip(&part[1]).flat_map(|(l, r)| [l.to_le_bytes(), r.to_le_bytes()]).flatten().collect();
        std::fs::write(format!("{out}-{name}.f32"), bytes).expect("room for it");
    }
}
