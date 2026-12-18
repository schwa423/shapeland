// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The busy loop of `run --busy-loop F`, a test aid (design/009, "Testing
//! plan", step t5's injected slowdown), off by default.
//!
//! With the flag, each block that times CPU-side spans (rows `{span}_wall`
//! and `{span}_cpu`: the paced full redraw's `frame`, the stage set's
//! 16.7 ms `render`, `in_place_wait`, `pixels` and `tile_copy`) spins on
//! the measuring thread at the end of each such span of each timed frame,
//! inside the span's timed region and after its GPU work has completed.
//! The spin's length for a span is `F` times the median of the span's
//! `{span}_wall` over the block's warm-up frames ([`busy_plan`]), so the
//! span's wall time grows by about `F` and its thread CPU time by the same
//! absolute amount. Blocks whose rows are GPU times only have no such span
//! and are not touched. The loop changes nothing the GPU is given.
//!
//! The loop is bounded twice: it ends when the clock has passed its length
//! or after [`MAX_ITERATIONS`] iterations, whichever comes first, and a
//! length is at most [`MAX_SPIN_US`].

use crate::stats::median;

#[cfg(target_os = "macos")]
pub(crate) use measuring::{ClearOnDrop, set_plan, spin};

/// The largest fraction `--busy-loop` takes.
pub const MAX_FRACTION: f64 = 0.5;
/// The longest one spin may be, microseconds.
pub const MAX_SPIN_US: f64 = 50_000.0;
/// The most iterations one spin makes (each reads the clock once).
pub const MAX_ITERATIONS: u64 = 20_000_000;

/// The spin's length per span: for each row of `warmup` (the rows of the
/// block's warm-up frames, one list per frame) named `{span}_wall`, in the
/// order first seen, `(span, us)` where `us` is `fraction` times the
/// [`median`] of that row's values over the warm-up frames that have it,
/// clamped to at most [`MAX_SPIN_US`]. Rows not ending in `_wall` are
/// ignored. Empty when `fraction` is not above 0. A pure function.
///
/// ```
/// use spinext_timing::workloads::busy::busy_plan;
/// let f = |w: f64| vec![("render_wall".to_string(), w), ("render_cpu".to_string(), 1.0),
///     ("gpu_cb".to_string(), 9.0)];
/// let plan = busy_plan(&[f(100.0), f(300.0), f(200.0)], 0.05);
/// assert_eq!(plan, vec![("render".to_string(), 10.0)]);
/// ```
pub fn busy_plan(warmup: &[Vec<(String, f64)>], fraction: f64) -> Vec<(String, f64)> {
    if fraction.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) {
        return Vec::new();
    }
    let mut spans: Vec<(String, Vec<f64>)> = Vec::new();
    for frame in warmup {
        for (row, v) in frame {
            let Some(span) = row.strip_suffix("_wall") else {
                continue;
            };
            match spans.iter_mut().find(|(s, _)| s == span) {
                Some((_, vs)) => vs.push(*v),
                None => spans.push((span.to_string(), vec![*v])),
            }
        }
    }
    spans
        .into_iter()
        .filter_map(|(s, vs)| Some((s, (fraction * median(&vs)?).min(MAX_SPIN_US))))
        .collect()
}

/// The block's [`busy_plan`] as a `runs.tsv` item: `fraction F;` then
/// `{span} {us} us` per span (one decimal), separated by `, `, or `no
/// span` when the plan is empty.
pub fn plan_item(fraction: f64, plan: &[(String, f64)]) -> String {
    let spans = if plan.is_empty() {
        "no span".to_string()
    } else {
        plan.iter()
            .map(|(s, us)| format!("{s} {us:.1} us"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    format!("fraction {fraction}; {spans}")
}

/// The measuring thread's side: the plan in a thread-local, and the spin.
#[cfg(target_os = "macos")]
mod measuring {
    use std::cell::RefCell;
    use std::hint::black_box;
    use std::time::{Duration, Instant};

    use super::{MAX_ITERATIONS, MAX_SPIN_US};

    thread_local! {
        /// The measuring thread's current plan; empty outside a block's timed
        /// frames.
        static PLAN: RefCell<Vec<(String, f64)>> = const { RefCell::new(Vec::new()) };
    }

    /// Sets the calling thread's plan; [`spin`] reads it.
    pub(crate) fn set_plan(plan: Vec<(String, f64)>) {
        PLAN.with(|p| *p.borrow_mut() = plan);
    }

    /// Clears the calling thread's plan when dropped, so that no spin
    /// outlives its block, on every path out of it.
    pub(crate) struct ClearOnDrop;

    impl Drop for ClearOnDrop {
        fn drop(&mut self) {
            set_plan(Vec::new());
        }
    }

    /// Spins for the length the calling thread's plan gives `span`; returns at
    /// once when the plan has none. Ends when the clock has passed the length
    /// or after [`MAX_ITERATIONS`] iterations.
    pub(crate) fn spin(span: &str) {
        let us = PLAN.with(|p| {
            p.borrow()
                .iter()
                .find(|(s, _)| s == span)
                .map(|(_, us)| *us)
        });
        let Some(us) = us.filter(|us| *us > 0.0) else {
            return;
        };
        let length = Duration::from_secs_f64(us.min(MAX_SPIN_US) / 1e6);
        let t0 = Instant::now();
        let mut x = 1.0f64;
        for _ in 0..MAX_ITERATIONS {
            x = black_box(x * 1.000_000_1 + 0.000_000_1);
            if t0.elapsed() >= length {
                break;
            }
        }
        black_box(x);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(pairs: &[(&str, f64)]) -> Vec<(String, f64)> {
        pairs.iter().map(|(n, v)| (n.to_string(), *v)).collect()
    }

    /// The plan: per `{span}_wall` row in first-seen order, the fraction
    /// of its warm-up median (the upper median), clamped; other rows
    /// ignored; nothing for a fraction of 0.
    #[test]
    fn plan_from_warm_up() {
        let warm = [
            rows(&[
                ("in_place_wait_wall", 1000.0),
                ("pixels_wall", 400.0),
                ("gpu_cb", 5.0),
            ]),
            rows(&[("in_place_wait_wall", 3000.0), ("pixels_wall", 200.0)]),
            rows(&[("in_place_wait_wall", 2000.0), ("pixels_wall", 1e9)]),
            rows(&[("in_place_wait_wall", 4000.0)]),
        ];
        let plan = busy_plan(&warm, 0.05);
        assert_eq!(
            plan,
            vec![
                ("in_place_wait".to_string(), 150.0),
                ("pixels".to_string(), 20.0)
            ]
        );
        let big = busy_plan(&[rows(&[("frame_wall", 1e9)])], 0.5);
        assert_eq!(big, vec![("frame".to_string(), MAX_SPIN_US)]);
        assert!(busy_plan(&warm, 0.0).is_empty());
        assert_eq!(
            plan_item(0.05, &plan),
            "fraction 0.05; in_place_wait 150.0 us, pixels 20.0 us"
        );
    }
}
