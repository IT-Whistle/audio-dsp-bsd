//! `Mixer` + `GainProcessor` + `AudioParam` linear-ramp demo.
//!
//! Builds two mono inputs (a 440 Hz-ish sine and a constant offset), sums
//! them through a 2-input `Mixer`, then applies a `GainProcessor` whose
//! `AudioParam` ramps gain 0 -> 0.8 across the block.
//!
//! Run with `cargo run --example mixer_demo`.

#![warn(clippy::pedantic)]

use audio_core_bsd::{AudioFrame, AudioNode, ProcessContext};
use audio_dsp_bsd::{GainProcessor, Mixer};

/// Frames per processing block (256 @ 48 kHz ~ 5.3 ms latency).
const N: usize = 256;
/// Sample rate (Hz).
const RATE: u32 = 48_000;
/// Per-sample phase advance for the 440 Hz sine.
const PHASE_INC: f32 = std::f32::consts::TAU * 440.0 / 48_000.0;

fn main() {
    // 1. Two mono inputs: a 440 Hz-ish sine (amplitude 0.5) and a +0.2 offset.
    let mut phase = 0.0_f32;
    let sine_samples: Vec<f32> = (0..N)
        .map(|_| {
            let v = phase.sin() * 0.5;
            phase += PHASE_INC;
            v
        })
        .collect();
    let sine = AudioFrame::from_planar(1, RATE, sine_samples);
    let offset = AudioFrame::from_planar(1, RATE, vec![0.2; N]);

    // 2. Sum both inputs through a 2-input mono mixer.
    let mut mixer = Mixer::new(2, 1);
    let mut mix_ctx = ProcessContext::new(N, 0, RATE);
    let mut mixed_out = [AudioFrame::silence(1, N, RATE)];
    mixer.process(&mut mix_ctx, &[sine, offset], &mut mixed_out);
    println!(
        "mixed (first 4):    {:?}",
        &mixed_out[0].channel_slice(0)[..4]
    );

    // 3. Apply a GainProcessor whose AudioParam ramps 0 -> 0.8 across the
    //    block. A priming block first settles the gain at 0.0 so the next
    //    block shows a clean linear ramp (the processor ramps from the
    //    last-applied gain to the param's target).
    let mut gain = GainProcessor::new(1);
    gain.set_gain(0.0);
    let mut prime_ctx = ProcessContext::new(N, 0, RATE);
    let mut prime_out = [AudioFrame::silence(1, N, RATE)];
    gain.process(
        &mut prime_ctx,
        &[AudioFrame::silence(1, N, RATE)],
        &mut prime_out,
    );

    gain.param_mut()
        .linear_ramp_to_value_at_time(0.8, (2 * N - 1) as u64);
    let mut gain_ctx = ProcessContext::new(N, N as u64, RATE);
    let mut gained = [AudioFrame::silence(1, N, RATE)];
    gain.process(&mut gain_ctx, &mixed_out, &mut gained);

    let out = gained[0].channel_slice(0);
    println!("after ramp (first 4): {:?}", &out[..4]);
    println!("after ramp (last 4):  {:?}", &out[N - 4..]);
}
