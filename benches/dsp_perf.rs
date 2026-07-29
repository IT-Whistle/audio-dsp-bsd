//! RT-path micro-benchmarks for `audio-dsp` primitives (criterion).
//!
//! Each benchmark pre-allocates every buffer outside the measured closure and
//! warms the processor up with a single `process()` call (criterion performs
//! its own iteration). Covers `GainProcessor`, `Mixer`, `FirFilter`, and
//! `IirFilter` at 256 frames / 48 kHz.
//!
//! Compile-check with `cargo bench --no-run`.

use audio_core_bsd::{AudioFrame, AudioNode, ProcessContext};
use audio_dsp_bsd::{DspProcessor, FirFilter, GainProcessor, IirFilter, Mixer};
use criterion::{black_box, criterion_group, criterion_main, Criterion};

/// Frames per processing block (256 @ 48 kHz ~ 5.3 ms latency).
const N: usize = 256;
/// Sample rate (Hz).
const RATE: u32 = 48_000;

/// Builds a deterministic test signal: alternating +0.5/-0.5 on every channel,
/// planar layout.
fn test_signal(channels: u16, frames: usize) -> AudioFrame {
    let samples: Vec<f32> = (0..usize::from(channels))
        .flat_map(|_| (0..frames).map(|i| if i % 2 == 0 { 0.5 } else { -0.5 }))
        .collect();
    AudioFrame::from_planar(channels, RATE, samples)
}

/// Benches `GainProcessor` (2 channels, 256 frames) on the RT path.
fn bench_gain(c: &mut Criterion) {
    let mut proc = GainProcessor::new(2);
    proc.set_gain(0.8);
    let mut ctx = ProcessContext::new(N, 0, RATE);
    let input = [test_signal(2, N)];
    let mut output = [AudioFrame::silence(2, N, RATE)];
    // Warm-up: settle the gain ramp before measurement.
    proc.process(&mut ctx, black_box(&input), black_box(&mut output));
    c.bench_function("gain_processor_2ch_256frames", move |b| {
        b.iter(|| {
            proc.process(
                black_box(&mut ctx),
                black_box(&input),
                black_box(&mut output),
            );
        });
    });
}

/// Benches a 4-input mono `Mixer` (256 frames) on the RT path.
fn bench_mixer(c: &mut Criterion) {
    let mut mixer = Mixer::new(4, 1);
    let mut ctx = ProcessContext::new(N, 0, RATE);
    let inputs = [
        test_signal(1, N),
        test_signal(1, N),
        test_signal(1, N),
        test_signal(1, N),
    ];
    let mut output = [AudioFrame::silence(1, N, RATE)];
    mixer.process(&mut ctx, black_box(&inputs), black_box(&mut output));
    c.bench_function("mixer_4input_1ch_256frames", move |b| {
        b.iter(|| {
            mixer.process(
                black_box(&mut ctx),
                black_box(&inputs),
                black_box(&mut output),
            );
        });
    });
}

/// Benches a 64-tap FIR filter (2 channels, 256 frames), in-place RT path.
fn bench_fir(c: &mut Criterion) {
    // 64-tap moving-average filter (all weights 1/64).
    let coeffs: Vec<f32> = (0..64).map(|_| 1.0 / 64.0).collect();
    let mut filter = FirFilter::new(coeffs, 2);
    let ctx = ProcessContext::new(N, 0, RATE);
    let mut frames = [test_signal(2, N)];
    // Warm-up (in-place).
    filter.process(black_box(&ctx), black_box(&mut frames));
    c.bench_function("fir_filter_64tap_2ch", move |b| {
        b.iter(|| {
            filter.process(black_box(&ctx), black_box(&mut frames));
        });
    });
}

/// Benches a stable biquad IIR filter (2 channels, 256 frames), in-place RT path.
fn bench_iir(c: &mut Criterion) {
    // Stable biquad: b = [0.25, 0.5, 0.25], a = [1.0, -0.4, 0.2]
    // (complex-conjugate poles of magnitude sqrt(0.2) ~ 0.447 < 1).
    let mut filter = IirFilter::new(vec![0.25, 0.5, 0.25], vec![1.0, -0.4, 0.2], 2);
    let ctx = ProcessContext::new(N, 0, RATE);
    let mut frames = [test_signal(2, N)];
    filter.process(black_box(&ctx), black_box(&mut frames));
    c.bench_function("iir_filter_biquad_2ch", move |b| {
        b.iter(|| {
            filter.process(black_box(&ctx), black_box(&mut frames));
        });
    });
}

criterion_group!(benches, bench_gain, bench_mixer, bench_fir, bench_iir);
criterion_main!(benches);
