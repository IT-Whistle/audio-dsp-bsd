//! Layer 1 integration tests — end-to-end multi-node audio flows.
//!
//! Chains nodes via [`audio_core_bsd::AudioNode::process`] with real
//! [`audio_core_bsd::ProcessContext`]s: mixer -> gain and stereo -> mono -> gain,
//! validating the multi-node graph flow end-to-end. See TESTING-STANDARDS
//! (Layer 1 — integration).

use audio_core_bsd::{AudioFrame, AudioNode, ProcessContext};
use audio_dsp_bsd::{GainProcessor, Mixer, StereoToMono};

/// Two distinct sources (a ramp and a constant) through a 2-input `Mixer`, then
/// through a settled `GainProcessor` at 0.5, yields `(a + b) * 0.5`.
#[test]
fn two_sources_through_mixer_then_gain() {
    let n = 128;
    let ramp: Vec<f32> = (0..n).map(|i| i as f32 * 0.001).collect();
    let constant = vec![0.5; n];

    let mut ctx = ProcessContext::new(n, 0, 48_000);

    // 1) Mix the two sources.
    let mut mixer = Mixer::new(2, 1);
    let in_a = AudioFrame::from_planar(1, 48_000, ramp.clone());
    let in_b = AudioFrame::from_planar(1, 48_000, constant.clone());
    let mut mixed = [AudioFrame::silence(1, n, 48_000)];
    mixer.process(&mut ctx, &[in_a, in_b], &mut mixed);

    // 2) Gain the mixed signal by 0.5 (settle over two blocks).
    let mut gain = GainProcessor::new(1);
    gain.set_gain(0.5);
    let mut out = [AudioFrame::silence(1, n, 48_000)];
    gain.process(&mut ctx, std::slice::from_ref(&mixed[0]), &mut out);
    gain.process(&mut ctx, std::slice::from_ref(&mixed[0]), &mut out);

    // Final == (ramp + constant) * 0.5.
    for (i, ((&rp, &c), &got)) in ramp
        .iter()
        .zip(&constant)
        .zip(out[0].samples.iter())
        .enumerate()
    {
        let expected = (rp + c) * 0.5;
        assert!(
            (got - expected).abs() < 1e-4,
            "frame {i}: expected {expected}, got {got}"
        );
    }
}

/// A stereo frame through `StereoToMono` then a settled `GainProcessor` at 0.5
/// yields `(L + R) * 0.25`.
#[test]
fn stereo_to_mono_then_gain_flow() {
    let n = 64;
    let l: Vec<f32> = (0..n).map(|i| (i as f32 / n as f32) * 0.9).collect();
    let r: Vec<f32> = vec![0.3; n];

    let mut stereo = Vec::with_capacity(2 * n);
    stereo.extend_from_slice(&l);
    stereo.extend_from_slice(&r);

    let mut ctx = ProcessContext::new(n, 0, 48_000);

    // 1) Downmix stereo -> mono.
    let mut dm = StereoToMono::new();
    let inp = AudioFrame::from_planar(2, 48_000, stereo);
    let mut mono = [AudioFrame::silence(1, n, 48_000)];
    dm.process(&mut ctx, std::slice::from_ref(&inp), &mut mono);

    // 2) Gain the mono signal by 0.5 (settle over two blocks).
    let mut gain = GainProcessor::new(1);
    gain.set_gain(0.5);
    let mut out = [AudioFrame::silence(1, n, 48_000)];
    gain.process(&mut ctx, std::slice::from_ref(&mono[0]), &mut out);
    gain.process(&mut ctx, std::slice::from_ref(&mono[0]), &mut out);

    // Final == (L + R) * 0.5 * 0.5 == (L + R) * 0.25.
    for (i, ((&li, &ri), &got)) in l.iter().zip(&r).zip(out[0].samples.iter()).enumerate() {
        let expected = (li + ri) * 0.25;
        assert!(
            (got - expected).abs() < 1e-4,
            "frame {i}: expected {expected}, got {got}"
        );
    }
}
