//! RT-safe DSP primitives for graph-based real-time audio processing.
//!
//! This crate provides reusable DSP building blocks that operate on
//! [`audio_core_bsd::AudioFrame`]s:
//!
//! - **[`DspProcessor`]** — a higher-level in-place DSP trait, distinct from
//!   [`audio_core_bsd::AudioNode`] (the graph-engine binding contract).
//! - **[`GainProcessor`]** — sample-accurate gain implementing `AudioNode`,
//!   driven by [`AudioParam`] linear-ramp automation with click-prevention.
//! - **[`Mixer`]** / **[`StereoToMono`]** — N-input summing mixer and
//!   stereo→mono downmix `(L+R)/2`, both implementing `AudioNode`.
//! - **[`FirFilter`]** / **[`IirFilter`]** — direct-form filters implementing
//!   `DspProcessor`, with pre-allocated per-channel state.
//! - **[`SpectrumAnalyzer`]** — realfft-based magnitude spectrum analyser
//!   (analysis-thread-only, Hann window).
//!
//! ## Real-time safety boundary
//!
//! `GainProcessor`, `Mixer`, `StereoToMono`, `FirFilter`, and `IirFilter` have
//! **alloc-free** `process()` paths — every buffer is pre-allocated during
//! construction and reused. They must not allocate, lock, panic, or perform
//! I/O on the real-time audio thread. See the contract on
//! [`audio_core_bsd::AudioNode`] for the full specification.
//!
//! [`SpectrumAnalyzer`] is **analysis-thread-only**. Although its `process()`
//! reuses pre-allocated buffers, it is explicitly excluded from the RT alloc=0
//! gate and must not be called on the real-time audio thread.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![warn(missing_docs)]
#![warn(clippy::all, clippy::pedantic)]

pub mod analyze;
pub mod filter;
pub mod gain;
pub mod mixer;
pub mod processor;

pub use analyze::SpectrumAnalyzer;
pub use filter::{FirFilter, IirFilter};
pub use gain::{AudioParam, GainProcessor};
pub use mixer::{Mixer, StereoToMono};
pub use processor::DspProcessor;
