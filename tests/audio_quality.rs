//! Layer 3 audio-quality acceptance tests (M03).
//!
//! Exact-ish numeric checks of the M03 acceptance criteria: gain accuracy
//! within ±1% across channels, exact stereo downmix `(L+R)/2`, click-free
//! linear ramps, and unity-gain transparency. See P11 §7a-M03 acceptance
//! criteria.

use std::f32::consts::PI;

use audio_core_bsd::{AudioFrame, AudioNode, ProcessContext};
use audio_dsp_bsd::{GainProcessor, StereoToMono};

/// Tolerance used for the M03 ±1% amplitude acceptance band.
const ONE_PERCENT: f32 = 0.01;

/// A 2-channel DC signal at 1.0 with gain 0.5 settles so that BOTH channels are
/// ≈ 0.5 within the M03 ±1% acceptance band.
#[test]
fn gain_half_halves_amplitude_on_stereo_within_one_percent() {
    let mut proc = GainProcessor::new(2);
    proc.set_gain(0.5);
    let n = 256;
    let mut ctx = ProcessContext::new(n, 0, 48_000);
    // Planar stereo: [ch0: 1.0 × 256, ch1: 1.0 × 256].
    let inp = AudioFrame::from_planar(2, 48_000, vec![1.0; 512]);
    let mut out = [AudioFrame::silence(2, n, 48_000)];

    // Two blocks so the gain fully settles.
    proc.process(&mut ctx, std::slice::from_ref(&inp), &mut out);
    proc.process(&mut ctx, std::slice::from_ref(&inp), &mut out);

    for ch in 0..2 {
        for &s in out[0].channel_slice(ch) {
            assert!(
                (s - 0.5).abs() < ONE_PERCENT,
                "channel {ch}: expected ~0.5, got {s}"
            );
        }
    }
}

/// `StereoToMono` produces exactly `(L + R) * 0.5` on every frame (within 1e-6).
#[test]
fn stereo_downmix_is_exact_half_sum() {
    let l = [0.2_f32, -0.4, 0.6, 1.0, -1.0, 0.3, 0.0, 0.9];
    let r = [0.8_f32, 0.1, -0.5, 0.25, 0.75, -0.3, 1.0, 0.1];
    let n = l.len();
    assert_eq!(n, r.len());

    let mut stereo = Vec::with_capacity(2 * n);
    stereo.extend_from_slice(&l);
    stereo.extend_from_slice(&r);

    let mut dm = StereoToMono::new();
    let mut ctx = ProcessContext::new(n, 0, 48_000);
    let inp = AudioFrame::from_planar(2, 48_000, stereo);
    let mut out = [AudioFrame::silence(1, n, 48_000)];
    dm.process(&mut ctx, std::slice::from_ref(&inp), &mut out);

    let mono = out[0].channel_slice(0);
    for (i, ((&li, &ri), &m)) in l.iter().zip(r.iter()).zip(mono.iter()).enumerate() {
        let expected = (li + ri) * 0.5;
        assert!(
            (m - expected).abs() < 1e-6,
            "frame {i}: expected {expected}, got {m}"
        );
    }
}

/// A 0 -> 1 linear gain ramp is click-free: no single-sample step exceeds the
/// per-sample ramp slope, and the output is monotonically non-decreasing.
#[test]
fn gain_ramp_is_click_free_by_energy() {
    let n = 256;
    let inp = AudioFrame::from_planar(1, 48_000, vec![1.0; n]);

    let mut proc = GainProcessor::new(1);
    proc.set_gain(0.0);

    // Settle at 0 over two blocks at sample position 0.
    let mut ctx0 = ProcessContext::new(n, 0, 48_000);
    let mut frames0 = [AudioFrame::silence(1, n, 48_000)];
    proc.process(&mut ctx0, std::slice::from_ref(&inp), &mut frames0);
    proc.process(&mut ctx0, std::slice::from_ref(&inp), &mut frames0);

    // Schedule a 0 -> 1 ramp over the next block (samples n .. 2n-1).
    proc.param_mut()
        .linear_ramp_to_value_at_time(1.0, (2 * n - 1) as u64);

    let mut ctx = ProcessContext::new(n, n as u64, 48_000);
    let mut frames = [AudioFrame::silence(1, n, 48_000)];
    proc.process(&mut ctx, std::slice::from_ref(&inp), &mut frames);

    let s = &frames[0].samples;
    // Per-sample ramp slope = 1/n (+ tiny epsilon for float rounding).
    let max_slope = 1.0 / n as f32 + 1e-5;

    for w in s.windows(2) {
        let step = (w[1] - w[0]).abs();
        assert!(
            step <= max_slope,
            "click detected: single-sample step {step} exceeds ramp slope {max_slope}"
        );
        assert!(
            w[1] >= w[0] - 1e-6,
            "expected monotonic non-decrease: {} -> {}",
            w[0],
            w[1]
        );
    }

    // The ramp should reach close to its 1.0 target by the block end.
    assert!(
        s[n - 1] > 0.9,
        "expected ramp near 1.0 at block end, got {}",
        s[n - 1]
    );
}

/// Unity gain (settled) preserves an arbitrary sine-like input within 1e-5.
#[test]
fn unity_gain_preserves_signal_to_within_tolerance() {
    let n = 256;
    let xs: Vec<f32> = (0..n)
        .map(|i| (2.0 * PI * i as f32 / n as f32).sin() * 0.8)
        .collect();

    let mut proc = GainProcessor::new(1);
    proc.set_gain(1.0);
    let inp = AudioFrame::from_planar(1, 48_000, xs.clone());
    let mut out = [AudioFrame::silence(1, n, 48_000)];
    let mut ctx = ProcessContext::new(n, 0, 48_000);

    // Two blocks so the gain fully settles.
    proc.process(&mut ctx, std::slice::from_ref(&inp), &mut out);
    proc.process(&mut ctx, std::slice::from_ref(&inp), &mut out);

    for (i, (&o, &x)) in out[0].samples.iter().zip(&xs).enumerate() {
        assert!((o - x).abs() < 1e-5, "frame {i}: expected {x}, got {o}");
    }
}
