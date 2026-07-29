//! Layer 2 property tests — algebraic and stability invariants of the DSP nodes.
//!
//! Uses `proptest` with bounded frame sizes (1..=256) to stay well under the
//! <1s/case budget. Covers mixer linearity/associativity, gain homogeneity, and
//! FIR BIBO stability. See TESTING-STANDARDS (Layer 2 — property tests).

use proptest::collection::vec as pvec;
use proptest::prelude::*;

use audio_core_bsd::{AudioFrame, AudioNode, ProcessContext};
use audio_dsp_bsd::{DspProcessor, FirFilter, GainProcessor, Mixer};

/// Builds a single-channel [`AudioFrame`] (48 kHz) from a sample slice.
fn af(samples: &[f32]) -> AudioFrame {
    AudioFrame::from_planar(1, 48_000, samples.to_vec())
}

/// Strategy producing a bounded `[-1, 1]` mono signal of length 1..=256.
fn signal() -> impl Strategy<Value = Vec<f32>> {
    pvec(-1.0_f32..=1.0, 1..=256)
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 64,
        ..ProptestConfig::default()
    })]

    /// `mixer(a·x + a·y) == a · mixer(x + y)` — summing is linear in the scalar.
    #[test]
    fn mixer_summation_is_linear(
        a in -2.0_f32..=2.0,
        xs in signal(),
        ys in signal(),
    ) {
        let n = xs.len().min(ys.len());
        let xs = &xs[..n];
        let ys = &ys[..n];

        let mut mixer = Mixer::new(2, 1);
        let mut ctx = ProcessContext::new(n, 0, 48_000);

        // Scaled inputs: a·x, a·y.
        let sx: Vec<f32> = xs.iter().map(|&v| a * v).collect();
        let sy: Vec<f32> = ys.iter().map(|&v| a * v).collect();
        let in_scaled = [af(&sx), af(&sy)];
        let mut out_scaled = [AudioFrame::silence(1, n, 48_000)];
        mixer.process(&mut ctx, &in_scaled, &mut out_scaled);

        // Base sum, then scale.
        let in_base = [af(xs), af(ys)];
        let mut out_base = [AudioFrame::silence(1, n, 48_000)];
        mixer.process(&mut ctx, &in_base, &mut out_base);

        for (i, (&base, &scaled)) in
            out_base[0].samples.iter().zip(&out_scaled[0].samples).enumerate()
        {
            let expected = a * base;
            prop_assert!(
                (scaled - expected).abs() < 1e-4,
                "linearity broken at {i}: got {scaled}, expected {expected}"
            );
        }
    }

    /// `mixer3(a,b,c) == mixer2(mixer2(a,b), c)` — summation is associative.
    #[test]
    fn mixer_summation_is_associative(
        a in signal(),
        b in signal(),
        c in signal(),
    ) {
        let n = a.len().min(b.len()).min(c.len());
        let a = &a[..n];
        let b = &b[..n];
        let c = &c[..n];
        let mut ctx = ProcessContext::new(n, 0, 48_000);

        // Direct 3-input sum.
        let mut m3 = Mixer::new(3, 1);
        let mut out3 = [AudioFrame::silence(1, n, 48_000)];
        m3.process(&mut ctx, &[af(a), af(b), af(c)], &mut out3);

        // Grouped: (a + b), then ((a + b) + c).
        let mut m2a = Mixer::new(2, 1);
        let mut ab = [AudioFrame::silence(1, n, 48_000)];
        m2a.process(&mut ctx, &[af(a), af(b)], &mut ab);

        let mut m2b = Mixer::new(2, 1);
        let mut abc = [AudioFrame::silence(1, n, 48_000)];
        m2b.process(&mut ctx, &[ab[0].clone(), af(c)], &mut abc);

        for (i, (&direct, &grouped)) in
            out3[0].samples.iter().zip(&abc[0].samples).enumerate()
        {
            prop_assert!(
                (direct - grouped).abs() < 1e-4,
                "associativity broken at {i}: direct {direct}, grouped {grouped}"
            );
        }
    }

    /// A settled gain `g` is homogeneous: `gain(x) == g · x` within ±1%.
    #[test]
    fn gain_scaling_is_homogeneous(
        g in 0.0_f32..=2.0,
        xs in signal(),
    ) {
        let n = xs.len();
        let mut proc = GainProcessor::new(1);
        proc.set_gain(g);
        let inp = AudioFrame::from_planar(1, 48_000, xs.clone());
        let mut out = [AudioFrame::silence(1, n, 48_000)];
        let mut ctx = ProcessContext::new(n, 0, 48_000);

        // Two blocks so the gain fully settles (block 1 ramps 1.0 -> g).
        proc.process(&mut ctx, std::slice::from_ref(&inp), &mut out);
        proc.process(&mut ctx, std::slice::from_ref(&inp), &mut out);

        for (i, (&x, &got)) in xs.iter().zip(&out[0].samples).enumerate() {
            let expected = g * x;
            // ±1% relative, with an absolute floor for near-zero samples.
            let tol = (expected.abs() * 0.01).max(1e-6);
            prop_assert!(
                (got - expected).abs() <= tol,
                "homogeneity broken at {i}: got {got}, expected {expected}"
            );
        }
    }

    /// BIBO stability: a bounded input through an FIR whose coefficients sum to
    /// <= 2.0 stays bounded by `2.0 * input_bound`.
    #[test]
    fn fir_filter_is_bounded_for_bounded_input(
        xs in signal(),
    ) {
        let n = xs.len();
        // coeffs sum to 1.0 (<= 2.0); input bounded by 1.0.
        let mut filt = FirFilter::new(vec![0.5, 0.3, 0.2], 1);
        let ctx = ProcessContext::new(n, 0, 48_000);
        let mut frames = [AudioFrame::from_planar(1, 48_000, xs.clone())];
        filt.process(&ctx, &mut frames);

        let bound = 2.0_f32 + 1e-5;
        for (i, &s) in frames[0].samples.iter().enumerate() {
            prop_assert!(
                s.abs() <= bound,
                "BIBO violated at {i}: |{s}| > {bound}"
            );
        }
    }
}
