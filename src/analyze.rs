//! realfft-based spectrum analysis (analysis-thread-only).
//!
//! [`SpectrumAnalyzer`] computes the magnitude spectrum of a real-valued input
//! signal using a Hann-windowed forward FFT. It is designed for the analysis
//! thread, **not** the real-time audio thread — see the RT-safety note on
//! [`SpectrumAnalyzer`].

use std::sync::Arc;

use realfft::{num_complex::Complex, RealFftPlanner, RealToComplex};

/// A real-to-complex FFT magnitude spectrum analyser.
///
/// **Analysis-thread-only.** Although the pre-planned `process()` reuses
/// pre-allocated buffers (and is likely alloc-free after construction), the
/// `realfft` planner allocates during [`SpectrumAnalyzer::new`], and the FFT
/// compute cost per block is too high for an xrun-free RT budget. It is
/// therefore designated analysis-thread-only by design; do **not** call it
/// from the real-time audio thread.
///
/// The analyser applies a Hann window to each input block before the forward
/// FFT, then returns the magnitude spectrum (`fft_size / 2 + 1` bins).
pub struct SpectrumAnalyzer {
    /// FFT size (number of real input samples per transform).
    fft_size: usize,
    /// Pre-planned forward FFT handle (allocates only during planning).
    r2c: Arc<dyn RealToComplex<f32>>,
    /// Real-valued input scratch buffer (windowed).
    scratch: Vec<f32>,
    /// Complex spectrum output buffer (`fft_size / 2 + 1` bins).
    spectrum: Vec<Complex<f32>>,
    /// Magnitude spectrum (`fft_size / 2 + 1` bins).
    magnitude: Vec<f32>,
    /// Pre-computed Hann window coefficients.
    window: Vec<f32>,
}

impl SpectrumAnalyzer {
    /// Creates an analyser for `fft_size` samples.
    ///
    /// `fft_size` must be a power of two and greater than zero. The FFT plan,
    /// all buffers, and the Hann window are pre-allocated here.
    ///
    /// # Panics
    ///
    /// Panics if `fft_size` is zero or not a power of two.
    #[must_use]
    pub fn new(fft_size: usize) -> Self {
        assert!(
            fft_size > 0 && fft_size.is_power_of_two(),
            "fft_size must be a positive power of two, got {fft_size}"
        );
        let mut planner = RealFftPlanner::<f32>::new();
        let r2c = planner.plan_fft_forward(fft_size);
        let scratch = r2c.make_input_vec();
        let spectrum = r2c.make_output_vec();
        let magnitude = vec![0.0_f32; spectrum.len()];
        let window = Self::hann_window(fft_size);
        Self {
            fft_size,
            r2c,
            scratch,
            spectrum,
            magnitude,
            window,
        }
    }

    /// Computes the Hann window of length `n`: `w[k] = 0.5*(1 - cos(2πk/(N-1)))`.
    #[allow(clippy::cast_precision_loss)]
    // FFT sizes are typically ≤ 2^20, well within f32's 24-bit exact range.
    fn hann_window(n: usize) -> Vec<f32> {
        if n == 1 {
            return vec![1.0];
        }
        let denom = (n - 1) as f32;
        (0..n)
            .map(|k| {
                let theta = 2.0 * std::f32::consts::PI * k as f32 / denom;
                0.5 * (1.0 - theta.cos())
            })
            .collect()
    }

    /// Processes `mono_input` and returns the magnitude spectrum.
    ///
    /// Copies (or zero-pads) `mono_input` into the internal scratch buffer,
    /// applies the Hann window, runs the forward FFT, and computes the
    /// magnitude (`sqrt(re² + im²)`) of each bin.
    ///
    /// The returned slice is borrowed from the analyser's internal buffer and
    /// remains valid until the next call to `process`.
    ///
    /// # Panics
    ///
    /// Panics if the internal FFT fails, which can only happen if the scratch
    /// or spectrum buffers are incorrectly sized — impossible when the analyser
    /// is constructed via [`SpectrumAnalyzer::new`].
    #[allow(clippy::cast_precision_loss)]
    // Index-to-f32 casts; bins are well within f32's exact integer range.
    pub fn process(&mut self, mono_input: &[f32]) -> &[f32] {
        let n = self.fft_size;
        // Copy / zero-pad input into scratch.
        for i in 0..n {
            self.scratch[i] = if i < mono_input.len() {
                mono_input[i]
            } else {
                0.0
            };
        }
        // Apply Hann window in place.
        for i in 0..n {
            self.scratch[i] *= self.window[i];
        }
        // Forward FFT. unwrap is safe here: buffers are correctly sized by
        // construction (analysis-thread-only, not RT).
        self.r2c
            .process(&mut self.scratch, &mut self.spectrum)
            .expect("FFT buffers are correctly sized by construction");
        // Compute magnitude spectrum.
        for (bin, mag) in self.spectrum.iter().zip(&mut self.magnitude) {
            *mag = (bin.re * bin.re + bin.im * bin.im).sqrt();
        }
        &self.magnitude
    }

    /// Returns the last computed magnitude spectrum.
    #[must_use]
    pub fn magnitude(&self) -> &[f32] {
        &self.magnitude
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dc_signal_energy_in_bin_zero() {
        // A pure DC signal (all ones) has its spectral energy concentrated at
        // DC (bin 0). With a Hann window, some energy leaks to adjacent bins,
        // but bin 0 must remain the largest.
        let mut analyser = SpectrumAnalyzer::new(256);
        let input = vec![1.0_f32; 256];
        let mag = analyser.process(&input);
        // Bin 0 (DC) should be the largest bin.
        let dc = mag[0];
        let others = &mag[1..];
        let max_other = others.iter().copied().fold(0.0_f32, f32::max);
        assert!(
            dc > max_other,
            "DC bin {dc} should be the largest bin (max other {max_other})"
        );
    }

    #[test]
    fn constructor_panics_on_non_power_of_two() {
        // 100 is not a power of two.
        let result = std::panic::catch_unwind(|| SpectrumAnalyzer::new(100));
        assert!(
            result.is_err(),
            "expected panic for non-power-of-two fft_size"
        );
    }

    #[test]
    fn constructor_panics_on_zero() {
        let result = std::panic::catch_unwind(|| SpectrumAnalyzer::new(0));
        assert!(result.is_err(), "expected panic for zero fft_size");
    }

    #[test]
    fn magnitude_accessor_returns_last_result() {
        let mut analyser = SpectrumAnalyzer::new(64);
        let input = vec![0.5_f32; 64];
        let returned = analyser.process(&input);
        let first_dc = returned[0];
        // After process, magnitude() should return the same buffer.
        let cached = analyser.magnitude();
        assert!(
            (cached[0] - first_dc).abs() < 1e-5,
            "magnitude() should match process() return"
        );
    }

    #[test]
    fn zero_input_produces_zero_magnitude() {
        let mut analyser = SpectrumAnalyzer::new(128);
        let input = vec![0.0_f32; 128];
        let mag = analyser.process(&input);
        for &m in mag {
            assert!(m < 1e-5, "expected ~0 magnitude for zero input, got {m}");
        }
    }
}
