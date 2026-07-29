//! Sample-accurate gain processing with [`AudioParam`] linear-ramp automation.
//!
//! [`GainProcessor`] implements [`audio_core_bsd::AudioNode`] and applies a
//! per-sample gain driven by an [`AudioParam`]. The param supports scheduled
//! linear ramps and instantaneous value changes; the processor prevents clicks
//! by ramping smoothly across each block whenever a discontinuity is detected.

use audio_core_bsd::{AudioFrame, AudioNode, PortDescriptor, ProcessContext, SampleFormat};

/// A scheduled linear ramp segment.
#[derive(Clone, Copy, Debug)]
struct LinearRamp {
    /// Gain value at [`LinearRamp::start_sample`].
    start_value: f32,
    /// Global sample index where the ramp begins.
    start_sample: u64,
    /// Target gain value at [`LinearRamp::end_sample`].
    target: f32,
    /// Global sample index where the ramp reaches `target`.
    end_sample: u64,
}

/// Scheduled scalar automation for one parameter.
///
/// `AudioParam` holds a base value plus at most one pending linear ramp. It is
/// sample-accurate: [`AudioParam::advance`] returns the value at any given
/// global sample position, advancing internal state.
///
/// For v0.3.0 only **linear** ramps are supported. Exponential /
/// `setTargetAtTime` (WebAudio-style) automation is future work (see
/// ADR-0006).
#[derive(Debug)]
pub struct AudioParam {
    /// Current base value (set by [`AudioParam::set_value_at_time`]).
    current_value: f32,
    /// Active linear ramp, if any.
    ramp: Option<LinearRamp>,
    /// Last global sample position passed to [`AudioParam::advance`].
    last_sample: u64,
}

impl AudioParam {
    /// Creates a param initialised to `initial`.
    #[must_use]
    pub fn new(initial: f32) -> Self {
        Self {
            current_value: initial,
            ramp: None,
            last_sample: 0,
        }
    }

    /// Sets the value to `value`, effective at `at_sample`.
    ///
    /// Cancels any pending ramp. This is the `WebAudio` `setValueAtTime`
    /// equivalent — the value jumps instantaneously at `at_sample`. Click
    /// prevention is handled by [`GainProcessor`], not here.
    pub fn set_value_at_time(&mut self, value: f32, at_sample: u64) {
        self.current_value = value;
        self.ramp = None;
        self.last_sample = at_sample;
    }

    /// Schedules a linear ramp from the current value to `target`, ending at
    /// `end_sample`.
    ///
    /// The ramp starts at the last sample position passed to
    /// [`AudioParam::advance`] (or `at_sample` from the most recent
    /// [`AudioParam::set_value_at_time`]). If a ramp is already active, the
    /// new ramp starts from the interpolated value at the current position.
    pub fn linear_ramp_to_value_at_time(&mut self, target: f32, end_sample: u64) {
        let start_sample = self.last_sample;
        let start_value = self.value_at(start_sample);
        self.ramp = Some(LinearRamp {
            start_value,
            start_sample,
            target,
            end_sample,
        });
    }

    /// Returns the param value at `sample` without mutating internal state.
    fn value_at(&self, sample: u64) -> f32 {
        match self.ramp {
            Some(r) => Self::interp(r, sample),
            None => self.current_value,
        }
    }

    /// Linear interpolation of a ramp segment at `sample`.
    #[allow(clippy::cast_precision_loss)]
    // Sample indices are well within f32's 24-bit exact integer range.
    fn interp(r: LinearRamp, sample: u64) -> f32 {
        if sample <= r.start_sample {
            r.start_value
        } else if sample >= r.end_sample {
            r.target
        } else {
            // sample is strictly between start_sample and end_sample.
            // Clamped by the guards above, so the denominator is > 0.
            let span = r.end_sample - r.start_sample;
            let elapsed = sample - r.start_sample;
            let t = elapsed as f32 / span as f32;
            r.start_value + t * (r.target - r.start_value)
        }
    }

    /// Returns the value at `current_sample`, advancing internal state.
    ///
    /// After the call, the param's `last_sample` is `current_sample`. If the
    /// ramp has been completed (sample ≥ end), the base value is updated to
    /// the target and the ramp is cleared.
    #[must_use]
    pub fn advance(&mut self, current_sample: u64) -> f32 {
        self.last_sample = current_sample;
        if let Some(ramp) = self.ramp {
            let v = Self::interp(ramp, current_sample);
            if current_sample >= ramp.end_sample {
                self.current_value = ramp.target;
                self.ramp = None;
            }
            v
        } else {
            self.current_value
        }
    }

    /// Returns the current base value (ignoring any in-flight ramp).
    #[must_use]
    pub fn value(&self) -> f32 {
        self.current_value
    }

    /// Sets the value immediately, cancelling any pending ramp.
    ///
    /// Convenience wrapper around [`AudioParam::set_value_at_time`] using the
    /// last-known sample position.
    pub fn set_value(&mut self, value: f32) {
        self.set_value_at_time(value, self.last_sample);
    }
}

impl Default for AudioParam {
    fn default() -> Self {
        Self::new(1.0)
    }
}

/// A sample-accurate gain node implementing [`AudioNode`].
///
/// `GainProcessor` multiplies each input sample by a per-sample gain derived
/// from its [`AudioParam`]. To prevent audible clicks, the processor ramps
/// smoothly from the last-applied gain to the param's target across each
/// block, even when the param value jumps instantaneously (via
/// [`AudioParam::set_value`] / [`GainProcessor::set_gain`]).
pub struct GainProcessor {
    /// The gain automation param.
    param: AudioParam,
    /// Number of channels (stored for port metadata).
    channels: u16,
    /// Gain applied to the last sample of the previous block (for continuity).
    last_applied_gain: f32,
    /// Input port descriptors.
    in_ports: Vec<PortDescriptor>,
    /// Output port descriptors.
    out_ports: Vec<PortDescriptor>,
}

impl GainProcessor {
    /// Creates a gain processor for `channels` channels, defaulting to unity
    /// gain (1.0).
    #[must_use]
    pub fn new(channels: u16) -> Self {
        Self {
            param: AudioParam::new(1.0),
            channels,
            last_applied_gain: 1.0,
            in_ports: vec![PortDescriptor::input(channels, SampleFormat::F32)],
            out_ports: vec![PortDescriptor::output(channels, SampleFormat::F32)],
        }
    }

    /// Returns the current base gain value.
    #[must_use]
    pub fn gain(&self) -> f32 {
        self.param.value()
    }

    /// Sets the gain immediately (click prevention is handled in `process`).
    pub fn set_gain(&mut self, g: f32) {
        self.param.set_value(g);
    }

    /// Returns a shared reference to the underlying [`AudioParam`].
    #[must_use]
    pub fn param(&self) -> &AudioParam {
        &self.param
    }

    /// Returns a mutable reference to the underlying [`AudioParam`].
    pub fn param_mut(&mut self) -> &mut AudioParam {
        &mut self.param
    }
}

impl AudioNode for GainProcessor {
    fn inputs(&self) -> &[PortDescriptor] {
        &self.in_ports
    }

    fn outputs(&self) -> &[PortDescriptor] {
        &self.out_ports
    }

    fn process(
        &mut self,
        ctx: &mut ProcessContext,
        in_frames: &[AudioFrame],
        out_frames: &mut [AudioFrame],
    ) {
        let Some(inp) = in_frames.first() else {
            return;
        };
        let Some(out) = out_frames.get_mut(0) else {
            return;
        };
        let n = ctx.num_frames;
        if n == 0 {
            return;
        }

        // Query the param's value at the block end. This advances the ramp
        // schedule so the next block continues smoothly. For linear ramps the
        // block-level query is exact (linear segments compose to a line).
        let block_end = ctx.sample_position.saturating_add(n as u64 - 1);
        let target_gain = self.param.advance(block_end);

        // Ramp from last-applied to target across the block. This prevents
        // clicks: even an instantaneous set_gain() produces a smooth ramp
        // rather than a step discontinuity.
        #[allow(clippy::cast_precision_loss)]
        // Block sizes are well within f32's exact integer range.
        let span = n as f32;
        let start = self.last_applied_gain;
        let slope = (target_gain - start) / span;
        let ch_count = usize::from(self.channels);

        for ch in 0..ch_count {
            let in_slice = inp.channel_slice(ch);
            let out_slice = out.channel_slice_mut(ch);
            let limit = in_slice.len().min(out_slice.len()).min(n);
            for (i, (&src, dst)) in in_slice[..limit]
                .iter()
                .zip(&mut out_slice[..limit])
                .enumerate()
            {
                #[allow(clippy::cast_precision_loss)]
                // Sample indices are well within f32's exact integer range.
                let g = start + slope * i as f32;
                *dst = src * g;
            }
        }

        self.last_applied_gain = target_gain;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use audio_core_bsd::{AudioFrame, ProcessContext};

    /// Tolerance for float comparisons in tests.
    const EPS: f32 = 1e-5;

    /// Runs gain over `input` for two blocks (so the gain settles) and returns
    /// the output samples.
    fn run_gain(gain: f32, input: &[f32], channels: u16) -> Vec<f32> {
        let mut proc = GainProcessor::new(channels);
        proc.set_gain(gain);
        let n = input.len() / usize::from(channels);
        let mut ctx = ProcessContext::new(n, 0, 48_000);
        let inp = AudioFrame::from_planar(channels, 48_000, input.to_vec());
        let mut frames = [AudioFrame::silence(channels, n, 48_000)];
        // Run twice so the gain settles (first block ramps from 1.0 to target).
        proc.process(&mut ctx, std::slice::from_ref(&inp), &mut frames);
        proc.process(&mut ctx, std::slice::from_ref(&inp), &mut frames);
        frames[0].samples.clone()
    }

    #[test]
    fn gain_half_halves_amplitude_within_tolerance() {
        // DC signal at 1.0, gain 0.5 → settled output ≈ 0.5 (within ±1%).
        let input = vec![1.0_f32; 256];
        let output = run_gain(0.5, &input, 1);
        // After two blocks, the gain has settled to 0.5.
        let settled = &output[128..];
        for &s in settled {
            assert!((s - 0.5).abs() < 0.01, "expected ~0.5, got {s}");
        }
    }

    #[test]
    fn gain_unity_passes_through() {
        let input = vec![0.3_f32, -0.7, 0.0, 1.0];
        let output = run_gain(1.0, &input, 1);
        // After settling, output should match input.
        for (&i, &o) in input.iter().zip(&output) {
            assert!((i - o).abs() < EPS, "expected {i}, got {o}");
        }
    }

    #[test]
    fn linear_ramp_is_monotonic() {
        let mut proc = GainProcessor::new(1);
        proc.set_gain(0.0);
        // Settle at 0.
        let mut ctx0 = ProcessContext::new(128, 0, 48_000);
        let inp0 = AudioFrame::from_planar(1, 48_000, vec![1.0; 128]);
        let mut frames0 = [AudioFrame::silence(1, 128, 48_000)];
        proc.process(&mut ctx0, std::slice::from_ref(&inp0), &mut frames0);
        proc.process(&mut ctx0, std::slice::from_ref(&inp0), &mut frames0);

        // Schedule a ramp from 0 to 1 over 256 samples, starting at sample 256.
        proc.param_mut()
            .linear_ramp_to_value_at_time(1.0, 256 + 256 - 1);

        let mut ctx = ProcessContext::new(256, 256, 48_000);
        let inp = AudioFrame::from_planar(1, 48_000, vec![1.0; 256]);
        let mut frames = [AudioFrame::silence(1, 256, 48_000)];
        proc.process(&mut ctx, &[inp], &mut frames);

        // The output should be monotonically non-decreasing.
        for w in frames[0].samples.windows(2) {
            assert!(
                w[1] >= w[0] - EPS,
                "expected monotonic increase: {} -> {}",
                w[0],
                w[1]
            );
        }
        // End value should be close to 1.0.
        assert!(
            (frames[0].samples[255] - 1.0).abs() < 0.05,
            "expected ramp to reach ~1.0, got {}",
            frames[0].samples[255]
        );
    }

    #[test]
    fn instantaneous_set_gain_produces_no_click() {
        // Start with gain 1.0, process a block, then set gain to 0.0 and
        // process another block. The transition must not produce a
        // single-sample discontinuity larger than the per-block ramp slope.
        let mut proc = GainProcessor::new(1);
        proc.set_gain(1.0);

        let mut ctx_a = ProcessContext::new(128, 0, 48_000);
        let inp = AudioFrame::from_planar(1, 48_000, vec![1.0; 128]);
        let mut frames_a = [AudioFrame::silence(1, 128, 48_000)];
        // Settle gain at 1.0.
        proc.process(&mut ctx_a, std::slice::from_ref(&inp), &mut frames_a);
        proc.process(&mut ctx_a, std::slice::from_ref(&inp), &mut frames_a);
        assert!((frames_a[0].samples[127] - 1.0).abs() < EPS);

        // Instantaneous jump to 0.0.
        proc.set_gain(0.0);
        let mut ctx_b = ProcessContext::new(128, 128, 48_000);
        let mut frames_b = [AudioFrame::silence(1, 128, 48_000)];
        proc.process(&mut ctx_b, &[inp], &mut frames_b);

        // Per-block ramp slope = |0.0 - 1.0| / 128 ≈ 0.0078.
        // No single-sample step should exceed this slope + tolerance.
        let max_slope = 1.0 / 128.0 + EPS;
        for w in frames_b[0].samples.windows(2) {
            let step = (w[1] - w[0]).abs();
            assert!(
                step <= max_slope,
                "click detected: step {step} exceeds max slope {max_slope}"
            );
        }
        // The output should start near 1.0 and end near 0.0.
        assert!(
            frames_b[0].samples[0] > 0.9,
            "expected first sample near 1.0, got {}",
            frames_b[0].samples[0]
        );
        assert!(
            frames_b[0].samples[127] < 0.1,
            "expected last sample near 0.0, got {}",
            frames_b[0].samples[127]
        );
    }

    #[test]
    fn audio_param_advance_holds_target_after_ramp() {
        let mut p = AudioParam::new(0.0);
        p.linear_ramp_to_value_at_time(1.0, 100);
        // Before ramp.
        assert!((p.advance(0) - 0.0).abs() < EPS);
        // Mid-ramp.
        let mid = p.advance(50);
        assert!(mid > 0.0 && mid < 1.0, "mid value {mid} should be in (0,1)");
        // After ramp.
        let after = p.advance(200);
        assert!(
            (after - 1.0).abs() < EPS,
            "expected 1.0 after ramp, got {after}"
        );
        // Stays at target.
        assert!((p.advance(300) - 1.0).abs() < EPS);
    }
}
