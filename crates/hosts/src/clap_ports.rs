//! **Every audio port a CLAP plugin has**, and room for what goes through it.
//!
//! `clap_process` carries an array of ports each way, and a plugin reads it by
//! its own count, not by ours: told of fewer ports than it declared, it reads
//! past the end of the array. So all of them are there, each as wide as it said.
//! The first output is the one a track has. What comes out of the others is heard where a
//! track of its own asks for it and is dropped where none does, and an input nothing is
//! wired to is silent.

use applause_plugin::MAX_BLOCK;
use clack_host::prelude::*;

/// The ports on one side of a plugin. Sized when the plugin is made: nothing
/// here allocates after that.
pub(crate) struct Ports {
    /// How many channels each port has.
    widths: Vec<usize>,
    /// The channels of them all, one port after another.
    channels: Vec<Vec<f32>>,
    wires: AudioPorts,
}

impl Ports {
    /// For blocks of up to `block` frames.
    pub fn new(widths: Vec<usize>, block: usize) -> Self {
        let total = widths.iter().sum();
        Self {
            channels: vec![vec![0.0; block.max(MAX_BLOCK)]; total],
            wires: AudioPorts::with_capacity(total, widths.len()),
            widths,
        }
    }

    /// The longest block there is room for; with no ports, any.
    pub fn room(&self) -> usize {
        self.channels.first().map_or(usize::MAX, Vec::len)
    }

    /// The channels of port `k`: none if it has none, or is not there.
    pub fn port(&mut self, k: usize) -> &mut [Vec<f32>] {
        let Some(&width) = self.widths.get(k) else {
            return &mut [];
        };
        let first: usize = self.widths[..k].iter().sum();
        &mut self.channels[first..first + width]
    }

    /// The first `n` frames of every port made silent.
    pub fn hush(&mut self, n: usize) {
        for c in &mut self.channels {
            c[..n].fill(0.0);
        }
    }

    /// Stereo into port 0, whatever its width.
    pub fn put(&mut self, l: &[f32], r: &[f32]) {
        let n = l.len();
        match self.port(0) {
            [] => {}
            [mono] => {
                for (m, (l, r)) in mono.iter_mut().zip(l.iter().zip(r)) {
                    *m = (l + r) * 0.5;
                }
            }
            [left, right, ..] => {
                left[..n].copy_from_slice(l);
                right[..n].copy_from_slice(r);
            }
        }
    }

    /// Port `k` as stereo. `false` if there is no such port, and nothing is done.
    pub fn take(&mut self, k: usize, l: &mut [f32], r: &mut [f32]) -> bool {
        let n = l.len();
        let (left, right) = match self.port(k) {
            [] => return false,
            [mono] => (&mono[..n], &mono[..n]),
            [left, right, ..] => (&left[..n], &right[..n]),
        };
        l.copy_from_slice(left);
        r.copy_from_slice(right);
        true
    }

    /// Each port's channels, `n` frames of them.
    fn each(&mut self, n: usize) -> (&mut AudioPorts, impl ExactSizeIterator<Item = Channels<'_>>) {
        let mut rest = &mut self.channels[..];
        let ports = self.widths.iter().map(move |&width| {
            let (these, others) = std::mem::take(&mut rest).split_at_mut(width);
            rest = others;
            Channels(these.iter_mut(), n)
        });
        (&mut self.wires, ports)
    }

    pub fn inputs(&mut self, n: usize) -> InputAudioBuffers<'_> {
        let (wires, ports) = self.each(n);
        wires.with_input_buffers(ports.map(|channels| AudioPortBuffer {
            latency: 0,
            channels: AudioPortBufferType::f32_input_only(channels.map(InputChannel::variable)),
        }))
    }

    pub fn outputs(&mut self, n: usize) -> OutputAudioBuffers<'_> {
        let (wires, ports) = self.each(n);
        wires.with_output_buffers(ports.map(|channels| AudioPortBuffer {
            latency: 0,
            channels: AudioPortBufferType::f32_output_only(channels),
        }))
    }
}

/// The channels of one port, cut to the block.
struct Channels<'a>(std::slice::IterMut<'a, Vec<f32>>, usize);

impl<'a> Iterator for Channels<'a> {
    type Item = &'a mut [f32];
    fn next(&mut self) -> Option<&'a mut [f32]> {
        self.0.next().map(|c| &mut c[..self.1])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What Shortcircuit XT crashed for want of: it has twenty-one outputs and
    /// was handed one.
    #[test]
    fn a_plugin_is_handed_every_port_it_has_at_the_width_it_said() {
        let mut ports = Ports::new(vec![2, 1, 0, 4], 64);
        let given = ports.outputs(64);
        let widths: Vec<_> = given.port_infos().map(|p| p.channel_count()).collect();
        assert_eq!(widths, [2, 1, 0, 4]);
        let given = ports.inputs(64);
        let widths: Vec<_> = given.port_infos().map(|p| p.channel_count()).collect();
        assert_eq!(widths, [2, 1, 0, 4]);
    }

    #[test]
    fn no_two_ports_share_a_channel() {
        let mut ports = Ports::new(vec![2, 1, 3], 8);
        for k in 0..3 {
            for c in ports.port(k) {
                c.fill(1.0 + k as f32);
            }
        }
        let first: Vec<f32> = ports.channels.iter().map(|c| c[0]).collect();
        assert_eq!(first, [1.0, 1.0, 2.0, 3.0, 3.0, 3.0]);
        assert!(ports.port(3).is_empty());
    }

    #[test]
    fn a_mono_port_hears_both_sides_and_is_heard_on_both() {
        let mut ports = Ports::new(vec![1], 4);
        ports.put(&[1.0; 4], &[0.0; 4]);
        assert_eq!(ports.port(0)[0][..4], [0.5; 4]);
        let (mut l, mut r) = ([9.0; 4], [9.0; 4]);
        assert!(ports.take(0, &mut l, &mut r));
        assert_eq!((l, r), ([0.5; 4], [0.5; 4]));
        assert!(!Ports::new(vec![], 4).take(0, &mut l, &mut r));
    }

    #[test]
    fn filling_and_handing_over_the_ports_costs_no_allocation() {
        let mut ports = Ports::new(vec![2; 21], 256);
        let (mut l, mut r) = ([0.5; 256], [0.5; 256]);
        let (_, report) = applause_rt::alloc::count_allocs(|| {
            ports.hush(256);
            ports.put(&l, &r);
            let _ = ports.inputs(256);
            let _ = ports.outputs(256);
            ports.take(0, &mut l, &mut r);
        });
        assert_eq!(report.count, 0, "{report}");
    }
}
