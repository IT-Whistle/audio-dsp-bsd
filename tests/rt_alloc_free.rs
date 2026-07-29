//! RT-safety gate (RT-Safety=5) — verifies that the real-time `process()` paths
//! of every RT-designated node are **allocation-free**.
//!
//! Uses a [`CountingAllocator`] wrapping the system allocator. The arming flag
//! is **thread-scoped** (a thread-local): only the thread executing the measured
//! `process()` loop sets it, so allocations performed by any other thread —
//! including the parallel test-harness workers and the result-reporting thread
//! under `cargo test`'s default parallel execution — are never counted. This is
//! what makes the gate robust without forcing `--test-threads=1`.
//!
//! Each node is warmed up once outside measurement, then exercised for 100
//! cycles inside the measured window; any allocation observed during that
//! window fails the test.
//!
//! `SpectrumAnalyzer` is deliberately excluded — it is analysis-thread-only:
//! its `realfft` planner allocates at construction and its per-block FFT cost
//! exceeds the xrun-free RT budget (see `SpectrumAnalyzer`'s doc comment). It is
//! therefore not covered by the RT alloc=0 gate. See P11 §7a-M03 and
//! TESTING-STANDARDS §3.2.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};

use audio_core_bsd::{AudioFrame, AudioNode, ProcessContext};
use audio_dsp_bsd::{DspProcessor, FirFilter, GainProcessor, IirFilter, Mixer, StereoToMono};

struct CountingAllocator;

/// Global running count of allocations observed while a thread has armed its
/// [`COUNTING`] flag.
static ALLOC_COUNT: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    /// Per-thread arming flag. Only the thread running the measured `process()`
    /// loop sets this to `true`; every other thread sees `false`, so its
    /// allocations are never counted. `try_with` (not `with`) is used inside
    /// `alloc` to stay panic-free and re-entrancy-safe during thread-local
    /// initialisation.
    static COUNTING: Cell<bool> = const { Cell::new(false) };
}

unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if COUNTING.try_with(|c| c.get()).unwrap_or(false) {
            ALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
        }
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        System.dealloc(ptr, layout)
    }
}

#[global_allocator]
static A: CountingAllocator = CountingAllocator;

/// Runs `f`, returning the number of heap allocations performed by **this
/// thread** while `f` executed.
///
/// The thread-local flag is armed (and primed) with `.with`, which is safe to
/// call from normal code; `alloc` itself only ever uses `try_with`. Any
/// allocation incurred while initialising the thread-local happens before the
/// flag is set, so it is never counted.
fn measure_allocs<F: FnMut()>(mut f: F) -> usize {
    ALLOC_COUNT.store(0, Ordering::SeqCst);
    COUNTING.with(|c| c.set(true));
    f();
    COUNTING.with(|c| c.set(false));
    ALLOC_COUNT.load(Ordering::SeqCst)
}

/// `GainProcessor::process` must not allocate on the RT path.
/// (P11 §7a-M03 / TESTING-STANDARDS §3.2 — RT-Safety=5 gate.)
#[test]
fn gain_processor_process_is_alloc_free() {
    let mut node = GainProcessor::new(2);
    node.set_gain(0.5);
    let mut ctx = ProcessContext::new(256, 0, 48_000);
    let inp = AudioFrame::silence(2, 256, 48_000);
    let mut out = [AudioFrame::silence(2, 256, 48_000)];

    // Warmup (any first-touch initialisation happens outside measurement).
    node.process(&mut ctx, std::slice::from_ref(&inp), &mut out);

    let n = measure_allocs(|| {
        for _ in 0..100 {
            node.process(&mut ctx, std::slice::from_ref(&inp), &mut out);
        }
    });
    assert_eq!(
        n, 0,
        "GainProcessor::process allocated {n} times on the RT path"
    );
}

/// `Mixer::process` must not allocate on the RT path.
/// (P11 §7a-M03 / TESTING-STANDARDS §3.2 — RT-Safety=5 gate.)
#[test]
fn mixer_process_is_alloc_free() {
    let mut node = Mixer::new(3, 1);
    let mut ctx = ProcessContext::new(128, 0, 48_000);
    let inputs = [
        AudioFrame::silence(1, 128, 48_000),
        AudioFrame::silence(1, 128, 48_000),
        AudioFrame::silence(1, 128, 48_000),
    ];
    let mut out = [AudioFrame::silence(1, 128, 48_000)];

    node.process(&mut ctx, &inputs, &mut out);

    let n = measure_allocs(|| {
        for _ in 0..100 {
            node.process(&mut ctx, &inputs, &mut out);
        }
    });
    assert_eq!(n, 0, "Mixer::process allocated {n} times on the RT path");
}

/// `StereoToMono::process` must not allocate on the RT path.
/// (P11 §7a-M03 / TESTING-STANDARDS §3.2 — RT-Safety=5 gate.)
#[test]
fn stereo_to_mono_process_is_alloc_free() {
    let mut node = StereoToMono::new();
    let mut ctx = ProcessContext::new(128, 0, 48_000);
    let inp = AudioFrame::silence(2, 128, 48_000);
    let mut out = [AudioFrame::silence(1, 128, 48_000)];

    node.process(&mut ctx, std::slice::from_ref(&inp), &mut out);

    let n = measure_allocs(|| {
        for _ in 0..100 {
            node.process(&mut ctx, std::slice::from_ref(&inp), &mut out);
        }
    });
    assert_eq!(
        n, 0,
        "StereoToMono::process allocated {n} times on the RT path"
    );
}

/// `FirFilter::process` must not allocate on the RT path.
/// (P11 §7a-M03 / TESTING-STANDARDS §3.2 — RT-Safety=5 gate.)
#[test]
fn fir_filter_process_is_alloc_free() {
    let mut node = FirFilter::new(vec![0.2, 0.3, 0.2], 2);
    let ctx = ProcessContext::new(256, 0, 48_000);
    let mut frames = [AudioFrame::silence(2, 256, 48_000)];

    node.process(&ctx, &mut frames);

    let n = measure_allocs(|| {
        for _ in 0..100 {
            node.process(&ctx, &mut frames);
        }
    });
    assert_eq!(
        n, 0,
        "FirFilter::process allocated {n} times on the RT path"
    );
}

/// `IirFilter::process` must not allocate on the RT path.
/// (P11 §7a-M03 / TESTING-STANDARDS §3.2 — RT-Safety=5 gate.)
#[test]
fn iir_filter_process_is_alloc_free() {
    let mut node = IirFilter::new(vec![0.5], vec![1.0, -0.5], 2);
    let ctx = ProcessContext::new(256, 0, 48_000);
    let mut frames = [AudioFrame::silence(2, 256, 48_000)];

    node.process(&ctx, &mut frames);

    let n = measure_allocs(|| {
        for _ in 0..100 {
            node.process(&ctx, &mut frames);
        }
    });
    assert_eq!(
        n, 0,
        "IirFilter::process allocated {n} times on the RT path"
    );
}
