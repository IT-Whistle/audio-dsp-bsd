# audio-dsp-bsd

[![License: BSD-2-Clause](https://img.shields.io/badge/license-BSD--2--Clause-blue.svg)](./LICENSE)
[![Crates.io](https://img.shields.io/crates/v/audio-dsp-bsd.svg)](https://crates.io/crates/audio-dsp-bsd)

RT-safe DSP primitives — mixer, gain/`AudioParam` automation, FIR/IIR filters,
and spectrum analysis — for graph-based real-time audio processing in Rust.

> **Note:** The doc comments on each public item are the primary reference.
> This README is an overview only.

## Role

This crate provides reusable DSP building blocks that operate on
[`audio_core_bsd::AudioFrame`]s. Some implement `audio_core_bsd::AudioNode` (the graph
binding contract) so they plug directly into an `audio-graph` engine; others
implement the lighter-weight [`DspProcessor`] trait for standalone DSP chains.

## Core types

| Type | Trait | Description |
|------|-------|-------------|
| [`DspProcessor`] | — | Higher-level in-place DSP trait (distinct from `AudioNode`). |
| [`GainProcessor`] | `AudioNode` | Sample-accurate gain with `AudioParam` ramp automation + click-prevention. |
| [`AudioParam`] | — | Scheduled scalar automation (`set_value_at_time`, `linear_ramp_to_value_at_time`). |
| [`Mixer`] | `AudioNode` | N-input summing mixer. |
| [`StereoToMono`] | `AudioNode` | Stereo→mono downmix `(L+R)/2`. |
| [`FirFilter`] | `DspProcessor` | Direct-form FIR filter, pre-allocated per-channel delay lines. |
| [`IirFilter`] | `DspProcessor` | Direct-form II transposed IIR filter, `a[0]`-normalised. |
| [`SpectrumAnalyzer`] | — | realfft-based magnitude spectrum analyser (analysis-thread-only). |

## Dependencies

| Dependency | Version | Purpose |
|------------|---------|---------|
| `audio-core-bsd` | 0.1.0 | Shared types (`AudioFrame`, `AudioNode`, `ProcessContext`, …). |
| `realfft` | 3.5 | Real-to-complex FFT for `SpectrumAnalyzer`. |

`realfft` is pure Rust (MIT), so it cross-compiles to FreeBSD with no system
dependencies.

## Status

**0.x — experimental.** The API is not yet frozen. Breaking changes are
expected before a 1.0 release.

- edition: 2021
- MSRV: 1.85
- license: BSD-2-Clause

## Example

```rust
use audio_core_bsd::{AudioFrame, AudioNode, ProcessContext};
use audio_dsp_bsd::GainProcessor;

let mut gain = GainProcessor::new(2); // stereo
gain.set_gain(0.5);

let mut ctx = ProcessContext::new(256, 0, 48_000);
let input = AudioFrame::from_planar(2, 48_000, vec![1.0; 512]);
let mut output = AudioFrame::silence(2, 256, 48_000);
gain.process(&mut ctx, &[input], &mut [output]);
// output samples are now ~0.5 (ramped from 1.0 across the first block).
```

## Real-time safety boundary

`GainProcessor`, `Mixer`, `StereoToMono`, `FirFilter`, and `IirFilter` have
alloc-free `process()` paths — all buffers are pre-allocated during
construction and reused. `SpectrumAnalyzer` is **analysis-thread-only**: it
uses `realfft` whose planner allocates during construction; although the
pre-planned `process()` reuses pre-allocated buffers, this module is
explicitly excluded from the RT alloc=0 gate and must not be called on the
real-time audio thread.

## License

BSD-2-Clause. See [`LICENSE`](./LICENSE).
