// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A fill's column bounds in the batched rasterize of the staged model
//! (design/007): for batches chosen for where a per-row fold of `i0` and
//! `i1` could go wrong (`fill_bounds`), the pool `rasterize_batch` leaves
//! holds, for every fill, `cpu`'s raster: every header word (`i0` and
//! `i1` among them), the entries, the row starts and the reserved row
//! words, and the pool's state.
//!
//! The mutations named below are of the model's header fold in
//! `reduce_runs` (`model/rasterize.rs`), each standing for a per-row fold
//! gone wrong:
//!
//! - wrong end: `i0` the least of each row's last entry's column, `i1`
//!   the greatest of each row's first;
//! - a row skipped: the fill's last row left out of both;
//! - stopping early: each row's walk ending one entry before its last.

mod fill_bounds;

use fill_bounds::{
    NamedBatch, check_chain_against_cpu, check_ends, empty_batches, extreme_batches, many_batches,
    many_small, neighbour_batches, open_batches, queued, range_batches, single_batches, with_slots,
};
use spinext_core::layout::PoolState;
use spinext_metal::model::batch::rasterize_batch;
use spinext_metal::model::pool::PoolBuffers;

/// Each batch alone into an empty pool, its slots from 0: the pool is
/// `cpu`'s rasters.
#[track_caller]
fn check_batches(batches: &[NamedBatch]) {
    assert!(!batches.is_empty());
    for b in batches {
        let q = queued(&b.fills);
        let mut pool = PoolBuffers::default();
        rasterize_batch(&with_slots(&q, 0), &mut pool);
        let state = check_chain_against_cpu(&b.name, &b.fills, 0, PoolState::default(), &pool);
        check_ends(&b.name, &pool, state);
        assert_eq!(pool.headers.len(), b.fills.len(), "{}: headers", b.name);
    }
}

/// A fill of one entry, a fill of one row, rows of one entry.
///
/// Mutations checked: wrong end, a row skipped and stopping early each
/// fail this test.
#[test]
fn one_entry_one_row_and_rows_of_one_entry() {
    check_batches(&single_batches());
}

/// The least column in a row that is not the first, the greatest in one
/// that is not the last, both in the same row.
///
/// Mutations checked: wrong end, a row skipped and stopping early each
/// fail this test.
#[test]
fn extremes_away_from_the_first_and_last_rows() {
    check_batches(&extreme_batches());
}

/// Fills with no entry, with the header's empty form, first, last and in
/// the middle of batches, beside fills with entries.
///
/// Mutations checked: wrong end, a row skipped and stopping early each
/// fail this test.
#[test]
fn fills_with_no_entry_first_last_and_in_the_middle() {
    check_batches(&empty_batches());
}

/// Neighbouring fills whose rows have the same numbers and whose columns
/// interleave.
///
/// Mutations checked: wrong end, a row skipped and stopping early each
/// fail this test.
#[test]
fn neighbouring_fills_with_interleaved_columns() {
    check_batches(&neighbour_batches());
}

/// Negative columns and columns at the ends of R20's range.
///
/// Mutations checked: wrong end, a row skipped and stopping early each
/// fail this test.
#[test]
fn negative_columns_and_the_ends_of_the_range() {
    check_batches(&range_batches());
}

/// Open fills, whose covers in some row do not sum to zero.
///
/// Mutations checked: wrong end, a row skipped and stopping early each
/// fail this test.
#[test]
fn open_fills() {
    check_batches(&open_batches());
}

/// Batches of several hundred small fills.
///
/// Mutations checked: wrong end, a row skipped and stopping early each
/// fail this test.
#[test]
fn several_hundred_small_fills() {
    check_batches(&many_batches());
}

/// One batch cut into two chains: the first 150 small fills reduced
/// into an empty pool, the other 150 after them with the slots that
/// follow, as a flush cut in two leaves them.
///
/// Mutations checked: wrong end, a row skipped and stopping early each
/// fail this test.
#[test]
fn a_batch_cut_into_two_chains() {
    let fills = many_small(300);
    let (a, b) = fills.split_at(150);
    let (qa, qb) = (queued(a), queued(b));
    let mut pool = PoolBuffers::default();
    rasterize_batch(&with_slots(&qa, 0), &mut pool);
    rasterize_batch(&with_slots(&qb, a.len() as u32), &mut pool);
    let mid = check_chain_against_cpu("first chain", a, 0, PoolState::default(), &pool);
    let end = check_chain_against_cpu("second chain", b, a.len() as u32, mid, &pool);
    check_ends("two chains", &pool, end);
    assert_eq!(pool.headers.len(), fills.len(), "headers");
}
