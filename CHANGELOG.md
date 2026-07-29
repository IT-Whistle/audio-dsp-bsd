# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.3.0] - 2026-07-29
### Added
- `DspProcessor` trait — higher-level in-place DSP interface (distinct from `audio_core_bsd::AudioNode`).
- `GainProcessor` — sample-accurate gain node implementing `AudioNode`, with `AudioParam` linear-ramp automation and click-prevention.
- `AudioParam` — scheduled scalar automation with `set_value_at_time` and `linear_ramp_to_value_at_time`.
- `Mixer` — N-input summing mixer implementing `AudioNode`.
- `StereoToMono` — stereo-to-mono downmix `(L+R)/2` implementing `AudioNode`.
- `FirFilter` — direct-form FIR filter implementing `DspProcessor`, pre-allocated per-channel delay lines.
- `IirFilter` — direct-form II transposed IIR filter implementing `DspProcessor`, `a[0]`-normalised coefficients.
- `SpectrumAnalyzer` — realfft-based magnitude spectrum analyser (analysis-thread-only, Hann window).

[Unreleased]: https://github.com/IT-Whistle/audio-dsp-bsd/compare/v0.3.0...HEAD
[0.3.0]: https://github.com/IT-Whistle/audio-dsp-bsd/releases/tag/v0.3.0
