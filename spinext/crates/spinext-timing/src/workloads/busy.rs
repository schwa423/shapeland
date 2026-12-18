// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The busy loop of `run --busy-loop F`, a test aid (design/009, "Testing
//! plan", step t5's injected slowdown), off by default.
//!
//! With the flag, each block that times CPU-side spans (rows `{span}_wall`
//! and `{span}_cpu`: the paced full redraw's, the back-to-back
//! whole-frame blocks' and the `damage` and `typing` blocks' `frame`, the
//! stage set's 16.7 ms `render`,
//! `in_place_wait`, `pixels` and `tile_copy`) spins on
//! the measuring thread at the end of each such span of each timed frame,
//! inside the span's timed region and after its GPU work has completed.
//! The spin's length is `F` times the span's own elapsed wall time at the
//! moment the spin starts ([`spin_length_us`]), so that frame by frame the
//! span's wall time grows by `F` and its thread CPU time by the same
//! absolute amount. Warm-up frames do not spin. Blocks whose rows are GPU
//! times only have no such span and are not touched. The loop changes
//! nothing the GPU is given.
//!
//! The loop is bounded twice: it ends when the clock has passed its length
//! or after [`MAX_ITERATIONS`] iterations, whichever comes first, and a
//! length is at most [`MAX_SPIN_US`].

#[cfg(target_os = "macos")]
pub(crate) use measuring::{ClearOnDrop, set_fraction, spin, take_spans};

/// The largest fraction `--busy-loop` takes.
pub const MAX_FRACTION: f64 = 0.5;
/// The longest one spin may be, microseconds.
pub const MAX_SPIN_US: f64 = 50_000.0;
/// The most iterations one spin makes (each reads the clock once).
pub const MAX_ITERATIONS: u64 = 20_000_000;

/// The length of one spin, microseconds: `fraction` times `elapsed_us`
/// (the span's wall time from its start to the spin's start), clamped to
/// 0 to [`MAX_SPIN_US`]; 0 when either is not above 0 or is not a number.
/// A pure function.
///
/// ```
/// use spinext_timing::workloads::busy::{spin_length_us, MAX_SPIN_US};
/// assert_eq!(spin_length_us(0.05, 4000.0), 200.0);
/// assert_eq!(spin_length_us(0.25, 1e9), MAX_SPIN_US);
/// assert_eq!(spin_length_us(0.0, 4000.0), 0.0);
/// assert_eq!(spin_length_us(0.05, f64::NAN), 0.0);
/// ```
pub fn spin_length_us(fraction: f64, elapsed_us: f64) -> f64 {
    let us = fraction * elapsed_us;
    if fraction > 0.0 && elapsed_us > 0.0 && us > 0.0 {
        us.min(MAX_SPIN_US)
    } else {
        0.0
    }
}

/// A block's busy loop as a `runs.tsv` item: `fraction F of each span's
/// wall time at the spin's start, at most 50000 us; spans: S, S` with the
/// spans that spun in the block's timed frames, in the order first seen,
/// or `; no span` when none did.
///
/// ```
/// use spinext_timing::workloads::busy::plan_item;
/// assert_eq!(plan_item(0.05, &["frame".to_string()]),
///     "fraction 0.05 of each span's wall time at the spin's start, at most 50000 us; \
///      spans: frame");
/// ```
pub fn plan_item(fraction: f64, spans: &[String]) -> String {
    let spans = if spans.is_empty() {
        "no span".to_string()
    } else {
        format!("spans: {}", spans.join(", "))
    };
    format!(
        "fraction {fraction} of each span's wall time at the spin's start, at most {MAX_SPIN_US} \
         us; {spans}"
    )
}

/// The measuring thread's side: the fraction and the spans that spun in a
/// thread-local, and the spin.
#[cfg(target_os = "macos")]
mod measuring {
    use std::cell::RefCell;
    use std::hint::black_box;
    use std::time::{Duration, Instant};

    use super::{MAX_ITERATIONS, spin_length_us};

    /// The measuring thread's busy loop: the fraction (0 outside a block's
    /// timed frames) and the spans that spun since it was set.
    struct State {
        fraction: f64,
        spans: Vec<String>,
    }

    thread_local! {
        static STATE: RefCell<State> = const {
            RefCell::new(State { fraction: 0.0, spans: Vec::new() })
        };
    }

    /// Sets the calling thread's fraction and forgets the spans that spun;
    /// [`spin`] reads it. 0 turns the loop off.
    pub(crate) fn set_fraction(fraction: f64) {
        STATE.with(|s| {
            let mut s = s.borrow_mut();
            s.fraction = fraction;
            s.spans.clear();
        });
    }

    /// The spans that spun since the fraction was last set, in the order
    /// first seen; forgets them.
    pub(crate) fn take_spans() -> Vec<String> {
        STATE.with(|s| std::mem::take(&mut s.borrow_mut().spans))
    }

    /// Turns the calling thread's loop off when dropped, so that no spin
    /// outlives its block, on every path out of it.
    pub(crate) struct ClearOnDrop;

    impl Drop for ClearOnDrop {
        fn drop(&mut self) {
            set_fraction(0.0);
        }
    }

    /// Spins at the end of `span`, which started at `t0`, for
    /// [`spin_length_us`] of the thread's fraction and the span's elapsed
    /// time now; returns at once when the fraction is 0. Ends when the
    /// clock has passed the length or after [`MAX_ITERATIONS`] iterations.
    pub(crate) fn spin(span: &str, t0: Instant) {
        let fraction = STATE.with(|s| {
            let mut s = s.borrow_mut();
            if s.fraction > 0.0 && !s.spans.iter().any(|x| x == span) {
                s.spans.push(span.to_string());
            }
            s.fraction
        });
        if fraction <= 0.0 {
            return;
        }
        let start = Instant::now();
        let elapsed_us = start.duration_since(t0).as_secs_f64() * 1e6;
        let us = spin_length_us(fraction, elapsed_us);
        if us <= 0.0 {
            return;
        }
        let length = Duration::from_secs_f64(us / 1e6);
        let mut x = 1.0f64;
        for _ in 0..MAX_ITERATIONS {
            x = black_box(x * 1.000_000_1 + 0.000_000_1);
            if start.elapsed() >= length {
                break;
            }
        }
        black_box(x);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The spin's length: the fraction of the elapsed time, clamped to
    /// [`MAX_SPIN_US`], 0 for a fraction or elapsed time not above 0.
    /// Mutation run: `us.min(MAX_SPIN_US)` replaced by `us` (fails the
    /// clamp's assertion); restored.
    #[test]
    fn length_is_fraction_of_elapsed() {
        assert_eq!(spin_length_us(0.25, 2000.0), 500.0);
        assert_eq!(spin_length_us(0.5, 200_000.0), MAX_SPIN_US);
        assert_eq!(spin_length_us(-0.1, 2000.0), 0.0);
        assert_eq!(spin_length_us(0.1, -5.0), 0.0);
        assert_eq!(
            plan_item(0.25, &[]),
            "fraction 0.25 of each span's wall time at the spin's start, at most 50000 us; \
             no span"
        );
    }
}
