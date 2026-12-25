//! Writes small networks in the ONNX format, shaped like the voices people use
//! but with nothing in them that was learned: each letter is a tone as loud as
//! its number.

/// A field of a protocol buffer.
fn field(no: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![no << 3 | 2];
    out.extend(number(body.len() as u64));
    out.extend(body);
    out
}

fn count(no: u8, v: i64) -> Vec<u8> {
    let mut out = vec![no << 3];
    out.extend(number(v as u64));
    out
}

fn number(mut v: u64) -> Vec<u8> {
    let mut out = Vec::new();
    while v > 127 {
        out.push(v as u8 | 128);
        v >>= 7;
    }
    out.push(v as u8);
    out
}

const FLOAT: i64 = 1;
const WHOLE: i64 = 7;

#[derive(Default)]
struct Graph {
    nodes: Vec<u8>,
    fixed: Vec<u8>,
    ends: Vec<u8>,
}

impl Graph {
    fn node(&mut self, does: &str, from: &[&str], to: &str, with: &[(&str, &[i64])]) {
        let mut body = Vec::new();
        from.iter()
            .for_each(|f| body.extend(field(1, f.as_bytes())));
        body.extend(field(2, to.as_bytes()));
        body.extend(field(3, to.as_bytes()));
        body.extend(field(4, does.as_bytes()));
        for (name, values) in with {
            let mut a = field(1, name.as_bytes());
            match values {
                [one] if *name != "strides" && *name != "kernel_shape" => {
                    a.extend(count(3, *one));
                    // The kind is field 20, which takes two bytes to say.
                    a.extend([0xa0, 1, 2]);
                }
                all => {
                    all.iter().for_each(|v| a.extend(count(8, *v)));
                    a.extend([0xa0, 1, 7]);
                }
            }
            body.extend(field(5, &a));
        }
        self.nodes.extend(field(1, &body));
    }

    fn numbers(&mut self, name: &str, shape: &[i64], values: &[f32]) {
        let raw: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
        self.tensor(name, shape, FLOAT, &raw);
    }

    fn wholes(&mut self, name: &str, shape: &[i64], values: &[i64]) {
        let raw: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
        self.tensor(name, shape, WHOLE, &raw);
    }

    fn tensor(&mut self, name: &str, shape: &[i64], kind: i64, raw: &[u8]) {
        let mut body: Vec<u8> = shape.iter().flat_map(|&d| count(1, d)).collect();
        body.extend(count(2, kind));
        body.extend(field(8, name.as_bytes()));
        body.extend(field(9, raw));
        self.fixed.extend(field(5, &body));
    }

    fn end(&mut self, no: u8, name: &str, kind: i64, dims: usize) {
        let dim = field(1, &field(2, b"n"));
        let mut tensor = count(1, kind);
        tensor.extend(field(2, &dim.repeat(dims)));
        let mut body = field(1, name.as_bytes());
        body.extend(field(2, &field(1, &tensor)));
        self.ends.extend(field(no, &body));
    }

    fn file(self) -> Vec<u8> {
        let mut graph = self.nodes;
        graph.extend(field(2, b"made up"));
        graph.extend(self.fixed);
        graph.extend(self.ends);
        let mut out = count(1, 8);
        out.extend(field(7, &graph));
        let mut set = field(1, b"");
        set.extend(count(2, 17));
        out.extend(field(8, &set));
        out
    }

    /// From frames for each letter, a row `[n]`, to the letter of each frame, a
    /// row of decimals as long as they are together.
    fn spread(&mut self, letters: &str, frames: &str) {
        self.wholes("zero", &[], &[0]);
        self.wholes("one", &[1], &[1]);
        self.numbers("from", &[], &[0.0]);
        self.numbers("step", &[], &[1.0]);
        self.node("CumSum", &[frames, "zero"], "ends", &[]);
        self.node("ReduceSum", &[frames], "total", &[("keepdims", &[0])]);
        self.node("Range", &["from", "total", "step"], "f", &[]);
        self.node("Unsqueeze", &["f", "one"], "f1", &[]);
        self.node("GreaterOrEqual", &["f1", "ends"], "past", &[]);
        self.node("Cast", &["past"], "pastf", &[("to", &[1])]);
        self.node(
            "ReduceSum",
            &["pastf", "one"],
            "which",
            &[("keepdims", &[0])],
        );
        self.node("Cast", &["which"], "whichi", &[("to", &[7])]);
        self.node("Gather", &[letters, "whichi"], "of", &[]);
    }
}

/// How many samples a frame of either is.
pub(crate) const HOP: usize = 256;

fn tone(hop: usize, around: usize, long: f32) -> Vec<f32> {
    let angle = |i| std::f32::consts::TAU * around as f32 * i as f32 / hop as f32;
    (0..hop)
        .map(|i| long * (angle(i).sin() + 0.5 * (2.0 * angle(i)).sin()))
        .collect()
}

/// A network in Piper's form: 2.4 frames to a letter, rounded up.
pub(crate) fn piper() -> Vec<u8> {
    let mut g = Graph::default();
    g.end(11, "input", WHOLE, 2);
    g.end(11, "input_lengths", WHOLE, 1);
    g.end(11, "scales", FLOAT, 1);
    g.end(12, "output", FLOAT, 3);
    g.wholes("one_", &[1], &[1]);
    g.wholes("two", &[2], &[0, 1]);
    g.numbers("nothing", &[], &[0.0]);
    g.numbers("long_", &[], &[2.4]);
    g.numbers("hundredth", &[], &[0.01]);
    g.numbers("same", &[1, 1, 1], &[1.0]);
    g.numbers("tone", &[1, 1, HOP as i64], &tone(HOP, 2, 1.0));
    g.node("Cast", &["input"], "x", &[("to", &[1])]);
    g.node("Unsqueeze", &["x", "one_"], "x3", &[]);
    g.node("Mul", &["x3", "nothing"], "z0", &[]);
    g.node("Add", &["z0", "long_"], "long", &[]);
    g.node("Ceil", &["long"], "rounded", &[]);
    g.node("Squeeze", &["rounded", "two"], "r", &[]);
    g.node("Squeeze", &["x3", "two"], "x1", &[]);
    g.spread("x1", "r");
    g.node("Mul", &["of", "hundredth"], "ofs", &[]);
    g.node("Unsqueeze", &["ofs", "two"], "mid", &[]);
    g.node("Conv", &["mid", "same"], "c1", &[("kernel_shape", &[1])]);
    let up: &[(&str, &[i64])] = &[("kernel_shape", &[HOP as i64]), ("strides", &[HOP as i64])];
    g.node("ConvTranspose", &["c1", "tone"], "output", up);
    g.file()
}

/// One in Kokoro's: 3 frames to a letter, of 600 samples, at 100 hertz all
/// through unless it is told another pitch, and as loud as that is high.
pub(crate) fn kokoro() -> Vec<u8> {
    let mut g = Graph::default();
    g.end(11, "input_ids", WHOLE, 2);
    g.end(11, "style", FLOAT, 2);
    g.end(11, "speed", FLOAT, 1);
    g.end(12, "waveform", FLOAT, 3);
    g.wholes("one_", &[1], &[1]);
    g.wholes("two", &[2], &[0, 1]);
    g.wholes("first", &[1], &[0]);
    g.wholes("flat", &[1], &[-1]);
    g.numbers("nothing", &[], &[0.0]);
    g.numbers("long_", &[], &[3.1]);
    g.numbers("least", &[], &[1.0]);
    g.numbers("thousandth", &[], &[0.001]);
    g.numbers("same", &[1, 1, 1], &[1.0]);
    g.numbers("tone", &[1, 1, 300], &tone(300, 2, 1.0));
    g.node("Cast", &["input_ids"], "x", &[("to", &[1])]);
    g.node("Mul", &["x", "nothing"], "z0", &[]);
    g.node("Add", &["z0", "long_"], "long", &[]);
    g.node("Round", &["long"], "rounded", &[]);
    g.node("Clip", &["rounded", "least"], "used", &[]);
    g.node("Squeeze", &["used", "first"], "r", &[]);
    g.node("Squeeze", &["x", "first"], "x1", &[]);
    g.spread("x1", "r");
    // Twice a frame.
    g.node("Unsqueeze", &["of", "one_"], "of2", &[]);
    g.node("Concat", &["of2", "of2"], "both", &[("axis", &[1])]);
    g.node("Reshape", &["both", "flat"], "row", &[]);
    g.node("Unsqueeze", &["row", "two"], "mid", &[]);
    g.node("Mul", &["mid", "nothing"], "mid0", &[]);
    g.numbers("hundred", &[1], &[100.0]);
    g.node(
        "Conv",
        &["mid0", "same", "hundred"],
        "/F0_proj/out",
        &[("kernel_shape", &[1])],
    );
    g.node("Mul", &["/F0_proj/out", "thousandth"], "loud", &[]);
    let up: &[(&str, &[i64])] = &[("kernel_shape", &[300]), ("strides", &[300])];
    g.node("ConvTranspose", &["loud", "tone"], "waveform", up);
    g.file()
}
