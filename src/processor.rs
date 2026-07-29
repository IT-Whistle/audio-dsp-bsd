//! The [`DspProcessor`] trait — a higher-level in-place DSP interface.
//!
//! This module defines a lightweight processing interface for standalone DSP
//! chains that do not need the full graph-engine machinery of
//! [`audio_core_bsd::AudioNode`]. See ADR-0006 for the design rationale.

/// Higher-level in-place DSP interface operating on a batch of
/// [`AudioFrame`](audio_core_bsd::AudioFrame)s within one RT cycle.
///
/// `DspProcessor` is intentionally distinct from
/// [`audio_core_bsd::AudioNode`]: `AudioNode` is the single binding contract that a
/// graph engine uses to drive nodes (it carries port metadata and separates
/// input/output slices), while `DspProcessor` is a simpler in-place interface
/// for standalone DSP chains. A concrete type may implement both — for example,
/// a filter that can be used either standalone or as a graph node.
///
/// # Real-time safety
///
/// Like `AudioNode::process`, [`DspProcessor::process`] is invoked on the RT
/// thread and **must not** allocate, lock, panic, or perform I/O. Pre-allocate
/// all state during construction.
///
/// [Source: BUILD-PLAN §2.6, ADR-0006.]
pub trait DspProcessor: Send {
    /// Process `frames` in place using per-cycle `ctx`.
    ///
    /// RT path: no allocation, locking, panicking, or I/O.
    fn process(
        &mut self,
        ctx: &audio_core_bsd::ProcessContext,
        frames: &mut [audio_core_bsd::AudioFrame],
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use audio_core_bsd::{AudioFrame, ProcessContext};

    /// A trivial processor that scales every sample by a fixed factor.
    struct Scale(f32);

    impl DspProcessor for Scale {
        fn process(&mut self, _ctx: &ProcessContext, frames: &mut [AudioFrame]) {
            for frame in frames {
                for s in &mut frame.samples {
                    *s *= self.0;
                }
            }
        }
    }

    #[test]
    fn scale_processor_doubles_samples() {
        let mut proc = Scale(2.0);
        let ctx = ProcessContext::new(4, 0, 48_000);
        let mut frames = [AudioFrame::from_planar(
            1,
            48_000,
            vec![1.0, 0.5, -0.25, 0.0],
        )];
        proc.process(&ctx, &mut frames);
        let result = &frames[0].samples;
        assert!((result[0] - 2.0).abs() < 1e-6);
        assert!((result[1] - 1.0).abs() < 1e-6);
        assert!((result[2] + 0.5).abs() < 1e-6);
        assert!(result[3].abs() < 1e-6);
    }
}
