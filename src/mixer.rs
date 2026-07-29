//! Summing mixer and stereo-to-mono downmix.
//!
//! [`Mixer`] sums N input ports into one output port. [`StereoToMono`] performs
//! the standard equal-weight `(L+R)/2` downmix. Both implement
//! [`audio_core_bsd::AudioNode`]. All channel-count validation happens at
//! construction; `process()` never panics.

use audio_core_bsd::{AudioFrame, AudioNode, PortDescriptor, ProcessContext, SampleFormat};

/// An N-input summing mixer implementing [`AudioNode`].
///
/// Sums all input frames sample-wise into the single output frame. The output
/// may exceed `[-1, 1]`; clipping is the caller's responsibility (standard for
/// f32 DSP).
///
/// RT-safe: `process()` uses only bounded iteration over pre-sized slices.
pub struct Mixer {
    /// Input port descriptors (one per input).
    in_ports: Vec<PortDescriptor>,
    /// Output port descriptor.
    out_port: PortDescriptor,
}

impl Mixer {
    /// Creates a mixer with `num_inputs` input ports and one output port, all
    /// carrying `channels` channels of `F32` samples.
    ///
    /// # Panics
    ///
    /// Panics if `num_inputs` is zero (a mixer with no inputs is meaningless).
    #[must_use]
    pub fn new(num_inputs: usize, channels: u16) -> Self {
        assert!(num_inputs > 0, "a mixer must have at least one input");
        let in_ports = (0..num_inputs)
            .map(|_| PortDescriptor::input(channels, SampleFormat::F32))
            .collect();
        Self {
            in_ports,
            out_port: PortDescriptor::output(channels, SampleFormat::F32),
        }
    }
}

impl AudioNode for Mixer {
    fn inputs(&self) -> &[PortDescriptor] {
        &self.in_ports
    }

    fn outputs(&self) -> &[PortDescriptor] {
        std::slice::from_ref(&self.out_port)
    }

    fn process(
        &mut self,
        _ctx: &mut ProcessContext,
        in_frames: &[AudioFrame],
        out_frames: &mut [AudioFrame],
    ) {
        let Some(out) = out_frames.get_mut(0) else {
            return;
        };
        // Zero the output buffer.
        for s in &mut out.samples {
            *s = 0.0;
        }
        // Accumulate each input.
        for inp in in_frames {
            let limit = inp.samples.len().min(out.samples.len());
            for (o, &i) in out.samples[..limit].iter_mut().zip(&inp.samples[..limit]) {
                *o += i;
            }
        }
    }
}

/// A stereo-to-mono downmix node implementing [`AudioNode`].
///
/// Computes `out[i] = (left[i] + right[i]) * 0.5` — the equal-weight downmix
/// mandated by P11 §7a-M03.
///
/// RT-safe: `process()` uses only bounded iteration over pre-sized slices.
pub struct StereoToMono {
    /// Input port descriptor (2 channels).
    in_port: PortDescriptor,
    /// Output port descriptor (1 channel).
    out_port: PortDescriptor,
}

impl StereoToMono {
    /// Creates a stereo-to-mono downmix node (2 channels in, 1 channel out).
    #[must_use]
    pub fn new() -> Self {
        Self {
            in_port: PortDescriptor::input(2, SampleFormat::F32),
            out_port: PortDescriptor::output(1, SampleFormat::F32),
        }
    }
}

impl Default for StereoToMono {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioNode for StereoToMono {
    fn inputs(&self) -> &[PortDescriptor] {
        std::slice::from_ref(&self.in_port)
    }

    fn outputs(&self) -> &[PortDescriptor] {
        std::slice::from_ref(&self.out_port)
    }

    fn process(
        &mut self,
        _ctx: &mut ProcessContext,
        in_frames: &[AudioFrame],
        out_frames: &mut [AudioFrame],
    ) {
        let Some(inp) = in_frames.first() else {
            return;
        };
        let Some(out) = out_frames.get_mut(0) else {
            return;
        };
        let left = inp.channel_slice(0);
        let right = inp.channel_slice(1);
        let mono = out.channel_slice_mut(0);
        // zip stops at the shortest of the three — no out-of-bounds possible.
        for ((&l, &r), m) in left.iter().zip(right.iter()).zip(mono.iter_mut()) {
            *m = (l + r) * 0.5;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use audio_core_bsd::ProcessContext;

    #[test]
    fn two_input_sum_produces_addition() {
        let mut mixer = Mixer::new(2, 1);
        let mut ctx = ProcessContext::new(4, 0, 48_000);
        let a = AudioFrame::from_planar(1, 48_000, vec![0.1, 0.2, 0.3, 0.4]);
        let b = AudioFrame::from_planar(1, 48_000, vec![0.5, 0.6, 0.7, 0.8]);
        let mut frames = [AudioFrame::silence(1, 4, 48_000)];
        mixer.process(&mut ctx, &[a, b], &mut frames);
        let expected = [0.6, 0.8, 1.0, 1.2];
        for (&e, &s) in expected.iter().zip(&frames[0].samples) {
            assert!((e - s).abs() < 1e-6, "expected {e}, got {s}");
        }
    }

    #[test]
    fn three_input_sum_produces_addition() {
        let mut mixer = Mixer::new(3, 1);
        let mut ctx = ProcessContext::new(2, 0, 48_000);
        let a = AudioFrame::from_planar(1, 48_000, vec![0.1, 0.2]);
        let b = AudioFrame::from_planar(1, 48_000, vec![0.3, 0.4]);
        let c = AudioFrame::from_planar(1, 48_000, vec![0.5, 0.6]);
        let mut frames = [AudioFrame::silence(1, 2, 48_000)];
        mixer.process(&mut ctx, &[a, b, c], &mut frames);
        assert!((frames[0].samples[0] - 0.9).abs() < 1e-6);
        assert!((frames[0].samples[1] - 1.2).abs() < 1e-6);
    }

    #[test]
    fn stereo_to_mono_exact_half_sum() {
        let mut dm = StereoToMono::new();
        let mut ctx = ProcessContext::new(2, 0, 48_000);
        // Planar stereo: L=[0.2, 0.4], R=[0.6, 0.8].
        let inp = AudioFrame::from_planar(2, 48_000, vec![0.2, 0.4, 0.6, 0.8]);
        let mut frames = [AudioFrame::silence(1, 2, 48_000)];
        dm.process(&mut ctx, &[inp], &mut frames);
        assert!((frames[0].samples[0] - 0.4).abs() < 1e-6);
        assert!((frames[0].samples[1] - 0.6).abs() < 1e-6);
    }

    #[test]
    fn mixer_output_zeros_when_no_inputs_provided() {
        let mut mixer = Mixer::new(2, 1);
        let mut ctx = ProcessContext::new(4, 0, 48_000);
        let mut frames = [AudioFrame::silence(1, 4, 48_000)];
        // Poison the output to verify it gets zeroed.
        frames[0].samples.fill(99.0);
        mixer.process(&mut ctx, &[], &mut frames);
        for &s in &frames[0].samples {
            assert!(s.abs() < 1e-6, "expected 0.0, got {s}");
        }
    }
}
