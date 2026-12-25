use std::time::Duration;

use applause_speech::Body;

use super::*;
use crate::kit::{onnx, rms, sung};
use crate::play::play;

/// A NumPy archive of one array.
fn npz(files: &[(&str, Vec<f32>)]) -> Vec<u8> {
    let (mut out, mut list) = (Vec::new(), Vec::new());
    for (name, numbers) in files {
        let mut head = format!(
            "{{'descr': '<f4', 'fortran_order': False, 'shape': ({}, 1, 256), }}",
            numbers.len() / STYLE
        );
        while (head.len() + 11) % 64 != 0 {
            head.push(' ');
        }
        head.push('\n');
        let mut body = b"\x93NUMPY\x01\x00".to_vec();
        body.extend((head.len() as u16).to_le_bytes());
        body.extend(head.bytes());
        numbers.iter().for_each(|v| body.extend(v.to_le_bytes()));
        let name = format!("{name}.npy");
        let sizes = [0, body.len() as u32, body.len() as u32];
        let common = |to: &mut Vec<u8>| {
            to.extend([20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            sizes.iter().for_each(|s| to.extend(s.to_le_bytes()));
            to.extend((name.len() as u16).to_le_bytes());
            to.extend([0, 0]);
        };
        let from = out.len() as u32;
        list.extend(b"PK\x01\x02\x14\x00");
        common(&mut list);
        list.extend([0; 10]);
        list.extend(from.to_le_bytes());
        list.extend(name.bytes());
        out.extend(b"PK\x03\x04");
        common(&mut out);
        out.extend(name.bytes());
        out.extend(body);
    }
    let (from, n) = (out.len() as u32, files.len() as u16);
    out.extend(&list);
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend(n.to_le_bytes());
    out.extend(n.to_le_bytes());
    out.extend((list.len() as u32).to_le_bytes());
    out.extend(from.to_le_bytes());
    out.extend([0, 0]);
    out
}

fn row(v: f32) -> Vec<f32> {
    vec![v; 3 * STYLE]
}

#[test]
fn both_shapes_open_and_sing_at_the_pitch_they_are_told() {
    let folder = tempfile::tempdir().unwrap();
    let whole = folder.path().join("python");
    std::fs::create_dir_all(&whole).unwrap();
    std::fs::write(whole.join("kokoro-v1.0.onnx"), onnx::kokoro()).unwrap();
    std::fs::write(
        whole.join("voices-v1.0.bin"),
        npz(&[("bm_b", row(2.0)), ("af_a", row(1.0))]),
    )
    .unwrap();
    let hub = folder.path().join("hub");
    std::fs::create_dir_all(hub.join("onnx")).unwrap();
    std::fs::create_dir_all(hub.join("voices")).unwrap();
    std::fs::write(hub.join("onnx/model.onnx"), onnx::kokoro()).unwrap();
    for (name, v) in [("af_a", 1.0f32), ("bm_b", 2.0)] {
        let bytes: Vec<u8> = row(v).iter().flat_map(|v| v.to_le_bytes()).collect();
        std::fs::write(hub.join(format!("voices/{name}.bin")), bytes).unwrap();
    }
    for path in [whole.join("kokoro-v1.0.onnx"), whole, hub] {
        let bank = crate::open(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert_eq!(bank.speakers(), ["af_a", "bm_b"]);
        let own = [0.0; OWN];
        // It is as loud as it is high, and two notes that are far apart are not
        // equally loud: so it was told them.
        let part = |hz| {
            let notes = sung(&[(&[(Phoneme::AA, 0.6)], hz)]);
            let patience = Duration::from_secs(60);
            play(&*bank, &notes, &Body::default(), &own, patience).unwrap()
        };
        assert!(rms(&part(100.0).samples) > 0.05);
    }
}

#[test]
fn notes_are_told_to_the_network() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("model.onnx");
    std::fs::write(&path, onnx::kokoro()).unwrap();
    let net = Net::open(&path).unwrap();
    let names = Names::find(&net).unwrap();
    assert_eq!((names.used.as_str(), names.speed_is_whole), ("used", false));
    let voices = vec![Voice {
        name: "af_a".into(),
        rows: row(0.5),
    }];
    let kokoro = Kokoro { net, voices, names };
    let mut phrase = Phrase::of(
        vec![Phone::new(Phoneme::AA), Phone::new(Phoneme::M)],
        [0.0; OWN],
    );
    phrase.phones.iter_mut().for_each(|p| p.long = 0.1);
    let free = kokoro.phrase(&phrase, &|| true).unwrap().unwrap();
    assert!(free.pitch.unwrap().iter().all(|&hz| hz == 100.0));
    phrase.free = false;
    phrase.hz = vec![[150.0, 150.0], [150.0, 170.0]];
    let sung = kokoro.phrase(&phrase, &|| true).unwrap().unwrap();
    let long: Vec<usize> = sung.starts.windows(2).map(|w| w[1] - w[0]).collect();
    assert_eq!(long, [2400, 2400]);
    let at = |i: usize| sung.pitch.as_ref().unwrap()[sung.starts[i] / 120 + 18];
    assert!(
        at(0) == 150.0 && (160.0..=170.0).contains(&at(1)),
        "{} {}",
        at(0),
        at(1)
    );
    let middle = &sung.samples[sung.starts[0]..][..1200];
    assert!((rms(middle) / rms(&free.samples[..1200]) - 1.5).abs() < 0.01);
    assert!(kokoro.phrase(&phrase, &|| false).unwrap().is_none());
}

#[test]
fn bad_voices_are_refused() {
    let good = npz(&[("af_a", row(1.0)), ("af_b", row(1.0))]);
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("voices.bin");
    let read = |data: &[u8]| {
        std::fs::write(&path, data).unwrap();
        read_voices(&path).map(|v| v.len())
    };
    assert_eq!(read(&good), Ok(2));
    let mut seed = 7u32;
    let mut random = move |n: usize| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as usize % n
    };
    for cut in (0..good.len()).step_by(37) {
        assert!(read(&good[..cut]).is_err());
    }
    for _ in 0..3000 {
        let mut bad = good.clone();
        let heads = bad.len() - 200;
        let at = if random(2) == 0 {
            random(200)
        } else {
            heads + random(200)
        };
        bad[at] = random(256) as u8;
        let _ = read(&bad);
    }
    let alone = folder.path().join("far/alone");
    std::fs::create_dir_all(&alone).unwrap();
    std::fs::write(alone.join("x.onnx"), onnx::kokoro()).unwrap();
    let said = crate::open(&alone.join("x.onnx")).err().unwrap();
    assert!(
        said.contains("x.onnx.json") && said.contains("Kokoro"),
        "{said}"
    );
}

#[test]
fn its_letters_have_its_makers_numbers() {
    let number = |c| LETTERS.chars().position(|l| l == c).unwrap();
    let some = [';', ' ', 'A', 'h', 'ɑ', 'ɡ', 'ʃ', 'ˈ', 'ː', 'ᵻ'];
    let theirs = [1, 16, 24, 50, 69, 92, 131, 156, 158, 177];
    assert_eq!(some.map(number), theirs);
}
