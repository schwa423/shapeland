// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The model's walk of R24 to R26 against literals: the cases worked by
//! hand in `spinext/reports/rule-i/cases.md`, by whole segments, by cell
//! runs and in a batch; and the condition for a walk in 32 bits on both
//! sides of its width and slope limits. `gpu_rule_walk.rs` holds the
//! kernels to the same inputs.

mod rule_cases;

use spinext_core::layout::{ITEM_CELLS, RULE_NON_ZERO, Segment};
use spinext_metal::model::batch::{batch_tables, emit_batch};
use spinext_metal::model::rasterize::{emit_pieces, unpack_piece, walk_fits_32};
use spinext_metal::model::testing::{
    FillSegments, count_item_pieces, emit_batch_items, item_pieces, segment_items,
};

use rule_cases::{Piece, by_fill, limit_segments, worked_cases};

/// The pieces of `s`'s cell runs, in order.
fn item_walk(s: &Segment) -> Vec<Piece> {
    let mut out = Vec::new();
    for item in segment_items(s, 0) {
        item_pieces(s, item.first, ITEM_CELLS, |i, j, c, a| {
            let v = |v: i64| i32::try_from(v).expect("a piece's field");
            out.push((v(i), v(j), v(c), v(a)));
        });
    }
    out
}

#[test]
fn worked_cases_by_segment_and_by_cell_run() {
    for case in worked_cases() {
        let got: Vec<Piece> = emit_pieces(&[case.segment])
            .into_iter()
            .map(unpack_piece)
            .collect();
        case.check("the whole segment", &got);
        case.check("the cell runs", &item_walk(&case.segment));
    }
}

#[test]
fn worked_cases_in_one_batch() {
    let cases = worked_cases();
    let fills: Vec<FillSegments<'_>> = cases
        .iter()
        .enumerate()
        .map(|(n, case)| FillSegments {
            segments: core::slice::from_ref(&case.segment),
            rule: RULE_NON_ZERO,
            header: n as u32,
        })
        .collect();
    let batch = batch_tables(&fills);
    for (what, pieces) in [
        ("a batch by segment", emit_batch(&batch)),
        ("a batch by cell run", emit_batch_items(&batch)),
    ] {
        for (case, got) in cases.iter().zip(by_fill(&batch, &pieces)) {
            case.check(what, &got);
        }
    }
}

/// Case 23's first pair other than (0, 0) is at its 46th column: its first
/// five cell runs emit nothing, and the sixth, of columns 40 to 47, one.
#[test]
fn a_cell_run_may_emit_no_key() {
    let s = worked_cases()
        .into_iter()
        .find(|c| c.number == 23)
        .expect("case 23")
        .segment;
    let counts: Vec<u32> = (0..6)
        .map(|n| count_item_pieces(&s, n * ITEM_CELLS, ITEM_CELLS))
        .collect();
    assert_eq!(ITEM_CELLS, 8, "the columns above are of runs of 8");
    assert_eq!(counts, [0, 0, 0, 0, 0, 1]);
}

#[test]
fn walk_fits_32_at_the_width_and_slope_limits() {
    for (s, narrow) in limit_segments() {
        assert_eq!(walk_fits_32(&s), narrow, "{s:?}");
    }
}
