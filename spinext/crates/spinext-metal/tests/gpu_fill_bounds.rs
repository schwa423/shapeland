// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A fill's column bounds in the batched rasterize on the GPU
//! (design/007), as cases of the GPU harness (`harness`, described in
//! `gpu.rs`): each in a child process under API and shader validation,
//! killed at its timeout, run only when `SPINEXT_REQUIRE_METAL=1` is set
//! (D-21) and otherwise printing a skip line and passing.
//!
//! For the batches of `fill_bounds`, chosen for where a per-row fold of
//! a header's `i0` and `i1` could go wrong, each case requires:
//!
//! - `run_batch` of each batch into an empty pool leaves, for every
//!   fill, `cpu`'s raster (every header word, the entries, the row starts
//!   and the reserved row words) and the pool's state, and equals the
//!   model's `rasterize_batch` byte for byte in every buffer;
//! - the batches queued on one fresh renderer, each flushed as one chain,
//!   leave in the renderer's pool every fill's `cpu` raster, the chains
//!   one after another (slots 0, 1, 2 and so on in queue order, as
//!   `batch_hooks.rs` says).
//!
//! The cut case flushes one batch as two chains at a forced piece
//! capacity and requires the same of the pool.
//!
//! Timeouts assume, in debug under shader validation, at most 3 s to
//! make a renderer and 0.1 s per GPU call, as `gpu_render.rs` does, and
//! are about 1.5 times that estimate or more.

mod fill_bounds;
mod harness;
mod stage_check;

use std::env;
use std::time::Duration;

use harness::{CASE_VAR, run_in_child};

const MIN: u64 = 60;

/// A few dozen batches of a few fills.
const SMALL: Duration = Duration::from_secs(3 * MIN);
/// Batches of several hundred fills.
const MANY: Duration = Duration::from_secs(10 * MIN);

/// The child: runs the case its environment names, or nothing.
#[test]
fn child() {
    let Ok(case) = env::var(CASE_VAR) else {
        return;
    };
    #[cfg(target_os = "macos")]
    cases::run(&case);
    #[cfg(not(target_os = "macos"))]
    panic!("GPU case {case} in a child on a host without Metal");
}

/// A fill of one entry, a fill of one row, rows of one entry.
#[test]
fn one_entry_one_row_and_rows_of_one_entry() {
    run_in_child("fill_bounds/single", SMALL);
}

/// The least column in a row that is not the first, the greatest in one
/// that is not the last, both in the same row.
#[test]
fn extremes_away_from_the_first_and_last_rows() {
    run_in_child("fill_bounds/extremes", SMALL);
}

/// Fills with no entry, with the header's empty form, first, last and in
/// the middle of batches, beside fills with entries.
#[test]
fn fills_with_no_entry_first_last_and_in_the_middle() {
    run_in_child("fill_bounds/empty", SMALL);
}

/// Neighbouring fills whose rows have the same numbers and whose columns
/// interleave: a row's walk ends at its fill's boundary.
#[test]
fn neighbouring_fills_with_interleaved_columns() {
    run_in_child("fill_bounds/neighbours", SMALL);
}

/// Negative columns and columns at the ends of R20's range.
#[test]
fn negative_columns_and_the_ends_of_the_range() {
    run_in_child("fill_bounds/range", SMALL);
}

/// Open fills, whose covers in some row do not sum to zero.
#[test]
fn open_fills() {
    run_in_child("fill_bounds/open", SMALL);
}

/// Batches of several hundred small fills.
#[test]
fn several_hundred_small_fills() {
    run_in_child("fill_bounds/many", MANY);
}

/// 300 small fills at a forced piece capacity of the larger of their two
/// halves' piece bounds flush as two chains in one command buffer: the
/// pool holds every fill's `cpu` raster and equals the model's after the
/// two chains as two batches.
#[test]
fn a_batch_cut_into_two_chains() {
    run_in_child("fill_bounds/cut", MANY);
}

#[cfg(target_os = "macos")]
mod cases {
    use objc2::rc::autoreleasepool;
    use spinext_core::layout::PoolState;
    use spinext_core::{PreparedFill, Renderer};
    use spinext_metal::metal::MTLCreateSystemDefaultDevice;
    use spinext_metal::model::batch::{batch_tables, rasterize_batch};
    use spinext_metal::model::pool::PoolBuffers;
    use spinext_metal::renderer::MetalRenderer;
    use spinext_metal::renderer::testing::Hooks;

    use super::fill_bounds::{
        NamedBatch, check_chain_against_cpu, check_ends, empty_batches, extreme_batches,
        many_batches, many_small, neighbour_batches, open_batches, queued, range_batches,
        single_batches, with_slots,
    };
    use super::harness::{NO_DEVICE, PASSED};
    use super::stage_check::{assert_buffers_equal, batch_buffers, pool_buffers};

    pub fn run(case: &str) {
        if MTLCreateSystemDefaultDevice().is_none() {
            println!("{NO_DEVICE}");
            return;
        }
        let name = case
            .strip_prefix("fill_bounds/")
            .unwrap_or_else(|| panic!("GPU case {case}: not a fill bounds case"));
        autoreleasepool(|_| match name {
            "single" => check_batches(&single_batches()),
            "extremes" => check_batches(&extreme_batches()),
            "empty" => check_batches(&empty_batches()),
            "neighbours" => check_batches(&neighbour_batches()),
            "range" => check_batches(&range_batches()),
            "open" => check_batches(&open_batches()),
            "many" => check_batches(&many_batches()),
            "cut" => cut(),
            _ => panic!("unknown GPU case {case}"),
        });
        println!("{PASSED}: {case}");
    }

    /// A fresh renderer, its queue checked empty.
    #[track_caller]
    fn fresh() -> MetalRenderer {
        let r = MetalRenderer::new().expect("a Metal device");
        assert_eq!(r.queued_fills(), 0, "a fresh renderer queues nothing");
        r
    }

    /// The model's pool after `chains`, in order, with slots following
    /// one another from 0.
    fn model_pool(chains: &[&[PreparedFill]]) -> PoolBuffers {
        let mut pool = PoolBuffers::default();
        let mut next = 0;
        for c in chains {
            let q = queued(c);
            rasterize_batch(&with_slots(&q, next), &mut pool);
            next += q.len() as u32;
        }
        pool
    }

    /// Each batch through `run_batch` into an empty pool, then all of
    /// them through one renderer's flushes, one chain each.
    fn check_batches(batches: &[NamedBatch]) {
        assert!(!batches.is_empty());
        let mut r = fresh();
        for b in batches {
            let what = format!("{}, run_batch", b.name);
            let q = queued(&b.fills);
            let fills = with_slots(&q, 0);
            let mut want_pool = PoolBuffers::default();
            let want = rasterize_batch(&fills, &mut want_pool);
            let mut got_pool = PoolBuffers::default();
            let got = r.run_batch(&fills, &mut got_pool);
            let state =
                check_chain_against_cpu(&what, &b.fills, 0, PoolState::default(), &got_pool);
            check_ends(&what, &got_pool, state);
            assert_eq!(got_pool.headers.len(), b.fills.len(), "{what}: headers");
            assert_buffers_equal(&what, &batch_buffers(&got), &batch_buffers(&want));
            assert_buffers_equal(&what, &pool_buffers(&got_pool), &pool_buffers(&want_pool));
        }
        let mut r = fresh();
        let mut state = PoolState::default();
        let mut slot = 0u32;
        let mut wants = Vec::new();
        for b in batches {
            r.rasterize_all(&b.fills)
                .unwrap_or_else(|e| panic!("{}: rasterize_all: {e}", b.name));
            r.flush();
            assert_eq!(r.flush_log().chains, 1, "{}: chains", b.name);
            assert_eq!(r.flush_log().chunked_fills, 0, "{}: chunked", b.name);
            wants.push((b, slot));
            slot += b.fills.len() as u32;
        }
        let pool = r.pool();
        for (b, first) in wants {
            let what = format!("{}, flushed at slot {first}", b.name);
            state = check_chain_against_cpu(&what, &b.fills, first, state, &pool);
        }
        check_ends("the flushed batches", &pool, state);
    }

    /// design/006's piece bound of `f` alone.
    fn piece_bound(f: &PreparedFill) -> u64 {
        let q = queued(std::slice::from_ref(f));
        batch_tables(&with_slots(&q, 0)).pieces_bound
    }

    fn cut() {
        let fills = many_small(300);
        let bounds: Vec<u64> = fills.iter().map(piece_bound).collect();
        // At the larger of the two halves' bounds, the first chain takes
        // at least the first half, and the rest fits the second.
        let half: u64 = bounds[..150].iter().sum();
        let rest: u64 = bounds[150..].iter().sum();
        let capacity = half.max(rest);
        // The renderer's cut: greedily, in order, each chain the longest
        // run whose bounds sum to at most the capacity.
        let mut sum = 0;
        let mut split = fills.len();
        for (k, &b) in bounds.iter().enumerate() {
            if sum + b > capacity {
                split = k;
                break;
            }
            sum += b;
        }
        assert!(
            split < fills.len() && bounds[split..].iter().sum::<u64>() <= capacity,
            "300 small fills at a capacity of {capacity}: not two chains"
        );
        let what = format!("300 small fills at a piece capacity of {capacity}");
        let mut r = fresh();
        r.force_piece_capacity(u32::try_from(capacity).expect("a capacity within u32"));
        r.rasterize_all(&fills)
            .unwrap_or_else(|e| panic!("{what}: rasterize_all: {e}"));
        r.flush();
        let log = r.flush_log();
        assert_eq!(log.chains, 2, "{what}: chains");
        assert_eq!(log.chunked_fills, 0, "{what}: chunked fills");
        assert_eq!(log.command_buffers, 1, "{what}: command buffers");
        let pool = r.pool();
        let (a, b) = fills.split_at(split);
        let mid = check_chain_against_cpu(
            &format!("{what}, first chain"),
            a,
            0,
            PoolState::default(),
            &pool,
        );
        let end = check_chain_against_cpu(
            &format!("{what}, second chain"),
            b,
            split as u32,
            mid,
            &pool,
        );
        check_ends(&what, &pool, end);
        assert_eq!(pool.headers.len(), fills.len(), "{what}: headers");
        assert_buffers_equal(
            &what,
            &pool_buffers(&pool),
            &pool_buffers(&model_pool(&[a, b])),
        );
    }
}
