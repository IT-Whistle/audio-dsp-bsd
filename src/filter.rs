//! FIR and IIR digital filters implementing [`DspProcessor`].
//!
//! Both filters store coefficients as struct fields (built at construction) and
//! pre-allocate per-channel state (delay lines / state registers). The
//! `process()` method iterates by index over pre-sized slices and **never
//! allocates** — fully RT-safe.

use audio_core_bsd::{AudioFrame, ProcessContext};

use crate::DspProcessor;

/// A direct-form FIR (finite impulse response) filter.
///
/// Coefficients and per-channel delay lines are pre-allocated in [`FirFilter::new`].
/// The `process()` method convolves each input sample with the coefficient set
/// using a shift-register delay line — no allocation on the RT path.
pub struct FirFilter {
    /// Feedforward coefficients (coeff[0] is the most-recent-sample weight).
    coeffs: Vec<f32>,
    /// Per-channel delay lines, each of length `coeffs.len()`.
    delay: Vec<Vec<f32>>,
}

impl FirFilter {
    /// Creates an FIR filter with the given `coeffs` and `channels` count.
    ///
    /// Each channel gets its own pre-zeroed delay line of length `coeffs.len()`.
    #[must_use]
    pub fn new(coeffs: Vec<f32>, channels: u16) -> Self {
        let delay = (0..usize::from(channels))
            .map(|_| vec![0.0_f32; coeffs.len()])
            .collect();
        Self { coeffs, delay }
    }
}

impl DspProcessor for FirFilter {
    fn process(&mut self, _ctx: &ProcessContext, frames: &mut [AudioFrame]) {
        for frame in frames {
            let nf = frame.num_frames();
            for ch in 0..self.delay.len() {
                let offset = ch * nf;
                let delay = &mut self.delay[ch];
                let ncoeffs = self.coeffs.len();
                if ncoeffs == 0 || nf == 0 {
                    continue;
                }
                for i in 0..nf {
                    // Read input sample (Copy — borrow ends immediately).
                    let x = frame.samples[offset + i];
                    // Shift delay line right: [d0,d1,...] -> [x,d0,d1,...]
                    delay.rotate_right(1);
                    delay[0] = x;
                    // Convolve: y = sum(d_k * c_k).
                    let mut y = 0.0_f32;
                    for (k, &c) in self.coeffs.iter().enumerate() {
                        y += delay[k] * c;
                    }
                    frame.samples[offset + i] = y;
                }
            }
        }
    }
}

/// A direct-form II transposed IIR (infinite impulse response) filter.
///
/// Coefficients `b` (feedforward / numerator) and `a` (feedback / denominator)
/// are normalised so that `a[0] == 1.0` at construction. Per-channel state
/// registers are pre-allocated. The `process()` method applies the difference
/// equation sample-by-sample — no allocation on the RT path.
pub struct IirFilter {
    /// Normalised feedforward coefficients (b[0]..b[order]).
    b: Vec<f32>,
    /// Normalised feedback coefficients (a[0]==1.0, a[1]..a[order]).
    a: Vec<f32>,
    /// Filter order = `b.len() - 1` (== `a.len() - 1`).
    order: usize,
    /// Per-channel state registers, each of length `order`.
    state: Vec<Vec<f32>>,
}

impl IirFilter {
    /// Creates an IIR filter from numerator `b` and denominator `a`.
    ///
    /// If `a[0] != 1.0`, both `b` and `a` are divided by `a[0]` at
    /// construction. Both vectors are padded to the same length
    /// (`max(b.len, a.len)`) with zeros.
    ///
    /// # Panics
    ///
    /// Panics if `a` is empty or `a[0]` is zero.
    #[must_use]
    pub fn new(mut b: Vec<f32>, mut a: Vec<f32>, channels: u16) -> Self {
        assert!(
            !a.is_empty(),
            "denominator `a` must have at least one element"
        );
        assert!(a[0] != 0.0, "a[0] must be non-zero");
        // Pad to the same length.
        let len = b.len().max(a.len());
        b.resize(len, 0.0);
        a.resize(len, 0.0);
        // Normalise by a[0].
        let a0 = a[0];
        for v in &mut b {
            *v /= a0;
        }
        for v in &mut a {
            *v /= a0;
        }
        let order = len.saturating_sub(1);
        let state = (0..usize::from(channels))
            .map(|_| vec![0.0_f32; order])
            .collect();
        Self { b, a, order, state }
    }
}

impl DspProcessor for IirFilter {
    fn process(&mut self, _ctx: &ProcessContext, frames: &mut [AudioFrame]) {
        for frame in frames {
            let nf = frame.num_frames();
            for ch in 0..self.state.len() {
                let offset = ch * nf;
                let state = &mut self.state[ch];

                if self.order == 0 {
                    // Pure gain: y = b[0] * x (a[0] == 1.0 after normalisation).
                    for i in 0..nf {
                        let x = frame.samples[offset + i];
                        frame.samples[offset + i] = self.b[0] * x;
                    }
                    continue;
                }

                // Direct-form II transposed difference equation.
                let order = self.order;
                let b = &self.b;
                let a = &self.a;
                for i in 0..nf {
                    let x = frame.samples[offset + i];
                    let y = b[0] * x + state[0];
                    for k in 0..(order - 1) {
                        state[k] = state[k + 1] + b[k + 1] * x - a[k + 1] * y;
                    }
                    state[order - 1] = b[order] * x - a[order] * y;
                    frame.samples[offset + i] = y;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use audio_core_bsd::AudioFrame;

    #[test]
    fn fir_identity_with_single_unit_coeff() {
        // coeffs = [1.0] → identity (y = x).
        let mut filt = FirFilter::new(vec![1.0], 1);
        let ctx = ProcessContext::new(4, 0, 48_000);
        let mut frames = [AudioFrame::from_planar(
            1,
            48_000,
            vec![0.1, 0.5, -0.3, 0.9],
        )];
        filt.process(&ctx, &mut frames);
        let orig = [0.1_f32, 0.5, -0.3, 0.9];
        for (&o, &s) in orig.iter().zip(&frames[0].samples) {
            assert!((o - s).abs() < 1e-6, "expected {o}, got {s}");
        }
    }

    #[test]
    fn fir_delay_with_unit_impulse() {
        // coeffs = [0.0, 1.0] → one-sample delay (y[n] = x[n-1]).
        let mut filt = FirFilter::new(vec![0.0, 1.0], 1);
        let ctx = ProcessContext::new(4, 0, 48_000);
        let mut frames = [AudioFrame::from_planar(1, 48_000, vec![1.0, 2.0, 3.0, 4.0])];
        filt.process(&ctx, &mut frames);
        let s = &frames[0].samples;
        // y[0] = 0.0*1.0 + 1.0*0.0(delay) = 0.0
        // y[1] = 0.0*2.0 + 1.0*1.0 = 1.0
        // y[2] = 0.0*3.0 + 1.0*2.0 = 2.0
        // y[3] = 0.0*4.0 + 1.0*3.0 = 3.0
        assert!((s[0] - 0.0).abs() < 1e-6);
        assert!((s[1] - 1.0).abs() < 1e-6);
        assert!((s[2] - 2.0).abs() < 1e-6);
        assert!((s[3] - 3.0).abs() < 1e-6);
    }

    #[test]
    fn iir_pure_gain() {
        // b=[0.5], a=[1.0] → gain of 0.5.
        let mut filt = IirFilter::new(vec![0.5], vec![1.0], 1);
        let ctx = ProcessContext::new(4, 0, 48_000);
        let mut frames = [AudioFrame::from_planar(1, 48_000, vec![0.2, 0.4, 0.6, 0.8])];
        filt.process(&ctx, &mut frames);
        for (i, &s) in frames[0].samples.iter().enumerate() {
            let expected = [0.1_f32, 0.2, 0.3, 0.4][i];
            assert!((s - expected).abs() < 1e-6, "expected {expected}, got {s}");
        }
    }

    #[test]
    fn iir_one_pole_lowpass_is_stable() {
        // b=[0.5], a=[1.0, -0.5] → stable one-pole lowpass.
        // y[n] = 0.5*x[n] + 0.5*y[n-1]
        let mut filt = IirFilter::new(vec![0.5], vec![1.0, -0.5], 1);
        let ctx = ProcessContext::new(8, 0, 48_000);
        // Step input: all 1.0. Output should converge to 1.0 (DC gain = 1.0).
        let mut frames = [AudioFrame::from_planar(1, 48_000, vec![1.0; 8])];
        filt.process(&ctx, &mut frames);
        let s = &frames[0].samples;
        // y[0] = 0.5*1 + 0.5*0 = 0.5
        assert!((s[0] - 0.5).abs() < 1e-6, "expected 0.5, got {}", s[0]);
        // y[1] = 0.5*1 + 0.5*0.5 = 0.75
        assert!((s[1] - 0.75).abs() < 1e-6, "expected 0.75, got {}", s[1]);
        // Monotonically approaching 1.0, bounded.
        for w in s.windows(2) {
            assert!(w[1] >= w[0] - 1e-6, "expected monotonic increase");
            assert!(w[1] <= 1.0 + 1e-6, "expected bounded by 1.0");
        }
        // After 8 samples, close to steady state.
        assert!(s[7] > 0.99, "expected convergence near 1.0, got {}", s[7]);
    }
}
