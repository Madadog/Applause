//! **Running a network**: a file in the ONNX format, opened and run with `rten`.
//!
//! `rten` is written in Rust throughout, so nothing has to be fetched or built
//! that the rest of the program is not; on the voices tried it agrees with
//! Microsoft's reference runtime to the fourth decimal.
//!
//! A voice comes as one long sum from letters to samples, but it can be
//! entered and left anywhere: a value in the middle can be asked for, or put
//! in instead of being worked out. That is how a singer is told how long each
//! sound is. What the places are called differs from one exporter to the next,
//! so they are looked for by what is done there: [`Outline`] is the list of
//! steps, read from the file itself.

use std::collections::{HashMap, HashSet};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::sync::Arc;

use rten::{Model, ModelOptions, NodeId, RunOptions, ThreadPool, Value, ValueOrView};
use rten_tensor::Tensor;

/// No voice in use is half as large.
const LARGEST: u64 = 1 << 30;
/// How many threads a voice is worked out on. Two take half the time of one;
/// more would be taken from the song that is playing.
const THREADS: usize = 2;

pub(crate) struct Net {
    model: Model,
    pool: Arc<ThreadPool>,
    pub outline: Outline,
}

impl Net {
    /// Meant to be run on the thread that will use it: the threads it works
    /// with are started here and stand as far back as this one.
    pub fn open(path: &Path) -> Result<Self, String> {
        let name = crate::file_name(path);
        let size = std::fs::metadata(path)
            .map_err(|e| format!("{name} cannot be opened: {e}"))?
            .len();
        if size > LARGEST {
            return Err(format!("{name} is too large to be a voice"));
        }
        let data = std::fs::read(path).map_err(|e| format!("{name} cannot be read: {e}"))?;
        let broken =
            || format!("{name} is not a network that can be read: it may be damaged or cut short");
        let outline = Outline::read(&data).ok_or_else(broken)?;
        // Run as it is written. To have it rearranged first is no quicker on
        // the voices tried, and takes away places that are asked for here.
        let load = AssertUnwindSafe(|| {
            let mut options = ModelOptions::with_all_ops();
            options.enable_optimization(false);
            options.load(data)
        });
        let model = match catch_unwind(load) {
            Ok(Ok(model)) => model,
            Ok(Err(e)) if e.to_string().contains("operator") => {
                return Err(format!("{name} uses a step that is not known here ({e})"));
            }
            Ok(Err(e)) => return Err(format!("{} ({e})", broken())),
            Err(_) => return Err(broken()),
        };
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
        Ok(Self {
            model,
            pool: Arc::new(ThreadPool::with_num_threads(
                THREADS.min(threads.div_ceil(2)),
            )),
            outline,
        })
    }

    pub fn has(&self, name: &str) -> bool {
        self.model.find_node(name).is_some()
    }

    fn id(&self, name: &str) -> Result<NodeId, String> {
        self.model
            .find_node(name)
            .ok_or_else(|| format!("the network has no “{name}”"))
    }

    /// What `outputs` are when the inputs are these.
    pub fn run(
        &self,
        inputs: Vec<(&str, ValueOrView<'_>)>,
        outputs: &[&str],
    ) -> Result<Vec<Value>, String> {
        let inputs: Vec<_> = inputs
            .into_iter()
            .map(|(n, v)| Ok((self.id(n)?, v)))
            .collect::<Result<_, String>>()?;
        let outputs: Vec<NodeId> = outputs
            .iter()
            .map(|n| self.id(n))
            .collect::<Result<_, _>>()?;
        let options = RunOptions::default().with_thread_pool(Some(self.pool.clone()));
        let run = AssertUnwindSafe(|| self.model.run(inputs, &outputs, Some(options)));
        match catch_unwind(run) {
            Ok(Ok(values)) => Ok(values),
            Ok(Err(e)) => Err(format!("the network could not be run: {e}")),
            Err(_) => Err("the network could not be run".into()),
        }
    }

    /// Whether an input wants whole numbers.
    pub fn is_whole(&self, name: &str) -> bool {
        let info = self
            .model
            .find_node(name)
            .and_then(|id| self.model.node_info(id));
        let kind = info.and_then(|i| i.dtype());
        matches!(kind, Some(rten::ValueType::Tensor(rten::DataType::Int32)))
    }
}

/// A run that stops at places on the way, to see what is there or to change it,
/// and goes on from where it was.
pub(crate) struct Partway<'a> {
    net: &'a Net,
    known: HashMap<String, Value>,
}

impl<'a> Partway<'a> {
    pub fn new(net: &'a Net, inputs: Vec<(&str, Value)>) -> Self {
        let known = inputs.into_iter().map(|(n, v)| (n.to_string(), v));
        Self {
            net,
            known: known.collect(),
        }
    }

    /// Go on as far as `place`, and take what is there. It has to be put back,
    /// changed or not, before going on.
    pub fn to(&mut self, place: &str) -> Result<Value, String> {
        let mut ask = self.net.outline.carried(place);
        ask.retain(|v| !self.known.contains_key(v));
        ask.push(place.to_string());
        let told = self
            .known
            .iter()
            .map(|(n, v)| (n.as_str(), v.as_view().into()));
        let names: Vec<&str> = ask.iter().map(String::as_str).collect();
        let mut found = self.net.run(told.collect(), &names)?;
        let at = found.pop().ok_or("the network stopped half way")?;
        self.known.extend(ask.into_iter().zip(found));
        Ok(at)
    }

    pub fn put(&mut self, place: &str, value: Value) {
        self.known.insert(place.to_string(), value);
    }
}

/// A value as decimals, with its shape.
pub(crate) fn floats(value: Value) -> Result<Tensor<f32>, String> {
    value
        .try_into()
        .map_err(|_| "the network answered with something else than sound".to_string())
}

pub(crate) fn whole(shape: &[usize], data: Vec<i32>) -> Value {
    Tensor::from_data(shape, data).into()
}

pub(crate) fn decimals(shape: &[usize], data: Vec<f32>) -> Value {
    Tensor::from_data(shape, data).into()
}

/// One step of a network.
#[derive(Debug, Default)]
pub(crate) struct Step {
    pub does: String,
    pub from: Vec<String>,
    pub to: Vec<String>,
}

/// The steps of a network, in order, and what goes in and comes out.
#[derive(Debug, Default)]
pub(crate) struct Outline {
    pub steps: Vec<Step>,
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
}

impl Outline {
    /// ONNX files are protocol buffers; the numbers of the fields are in
    /// `onnx.proto3`.
    fn read(data: &[u8]) -> Option<Self> {
        let mut out = Self::default();
        let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
        each(data, |field, body| {
            if field == 7 {
                each(body, |field, body| {
                    match field {
                        1 => {
                            let mut step = Step::default();
                            each(body, |field, body| {
                                match field {
                                    1 => step.from.push(text(body)),
                                    2 => step.to.push(text(body)),
                                    4 => step.does = text(body),
                                    _ => {}
                                }
                                Some(())
                            })?;
                            out.steps.push(step);
                        }
                        11 | 12 => each(body, |f, body| {
                            if f == 1 {
                                let list = if field == 11 {
                                    &mut out.inputs
                                } else {
                                    &mut out.outputs
                                };
                                list.push(text(body));
                            }
                            Some(())
                        })?,
                        _ => {}
                    }
                    Some(())
                })?;
            }
            Some(())
        })?;
        (!out.steps.is_empty()).then_some(out)
    }

    /// The steps that do this.
    pub fn all(&self, does: &str) -> impl Iterator<Item = &Step> {
        let does = does.to_string();
        self.steps.iter().filter(move |s| s.does == does)
    }

    /// What has been worked out by the time `changed` is, and is needed for what
    /// comes of it. Whoever asks for these together with `changed` can go on
    /// from there as often as they like and not begin again.
    pub fn carried(&self, changed: &str) -> Vec<String> {
        let change = [changed.to_string()];
        let (touched, told) = (self.after(&change), self.after(&self.inputs));
        let mut out: Vec<String> = Vec::new();
        let makes = |s: &Step| s.to.iter().any(|v| v == changed);
        let later = |s: &&Step| !makes(s) && s.to.iter().any(|v| touched.contains(v.as_str()));
        let later = self.steps.iter().filter(later);
        for v in later.flat_map(|s| &s.from) {
            let before = !touched.contains(v.as_str()) && told.contains(v.as_str());
            if before && !self.inputs.contains(v) && !out.contains(v) {
                out.push(v.clone());
            }
        }
        out
    }

    /// These and everything that comes of them.
    fn after<'a>(&'a self, first: &'a [String]) -> HashSet<&'a str> {
        let mut known: HashSet<&str> = first.iter().map(String::as_str).collect();
        for s in &self.steps {
            if s.from.iter().any(|v| known.contains(v.as_str())) {
                known.extend(s.to.iter().map(String::as_str));
            }
        }
        known
    }

    /// The one step that does this, if there is one only.
    pub fn only(&self, does: &str) -> Option<&Step> {
        let mut all = self.all(does);
        all.next().filter(|_| all.next().is_none())
    }
}

/// The fields of a protocol buffer that have a length; the others are passed
/// over. `None` if it does not add up.
fn each<'a>(mut data: &'a [u8], mut f: impl FnMut(u32, &'a [u8]) -> Option<()>) -> Option<()> {
    let number = |data: &mut &'a [u8]| {
        let mut out = 0u64;
        for shift in (0..64).step_by(7) {
            let (&b, rest) = data.split_first()?;
            *data = rest;
            out |= u64::from(b & 0x7f) << shift;
            if b < 0x80 {
                return Some(out);
            }
        }
        None
    };
    while !data.is_empty() {
        let tag = number(&mut data)?;
        let field = u32::try_from(tag >> 3).ok()?;
        let n = match tag & 7 {
            0 => {
                number(&mut data)?;
                continue;
            }
            1 => 8,
            5 => 4,
            2 => {
                let n = usize::try_from(number(&mut data)?).ok()?;
                let body = data.get(..n)?;
                f(field, body)?;
                n
            }
            _ => return None,
        };
        data = data.get(n..)?;
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(n: u8, body: &[u8]) -> Vec<u8> {
        let mut out = vec![n << 3 | 2, body.len() as u8];
        out.extend(body);
        out
    }

    #[test]
    fn the_steps_of_a_network_can_be_read_from_its_file() {
        let step = [
            field(1, b"x"),
            field(2, b"y"),
            field(3, b"name"),
            field(4, b"Ceil"),
        ]
        .concat();
        let graph = [
            field(1, &step),
            field(11, &field(1, b"x")),
            field(12, &field(1, b"y")),
        ]
        .concat();
        let note = [field(1, b"sample_rate"), field(2, b"22050")].concat();
        let file = [vec![0x08, 0x08], field(7, &graph), field(14, &note)].concat();
        let o = Outline::read(&file).unwrap();
        let ceil = o.only("Ceil").unwrap();
        assert_eq!((ceil.from[0].as_str(), ceil.to[0].as_str()), ("x", "y"));
        assert_eq!((o.inputs[0].as_str(), o.outputs[0].as_str()), ("x", "y"));
        for n in 0..file.len() {
            let _ = Outline::read(&file[..n]);
            let mut bent = file.clone();
            bent[n] ^= 0xff;
            let _ = Outline::read(&bent);
        }
    }
}
