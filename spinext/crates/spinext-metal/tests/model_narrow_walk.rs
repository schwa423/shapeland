// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Step n2 on the CPU: the condition under which `walk()` may run in 32
//! bits (`spinext_metal::model::rasterize::walk_fits_32`), the walk in
//! checked 32-bit arithmetic that the condition must admit
//! (`narrow_walk::narrow_item`), and the families of segments and
//! fills the GPU tests (`gpu_narrow_walk.rs`) compare with `cpu`.
//!
//! Passing today (they pin the audit and the families):
//! - `stated_condition_matches_the_boundary_table`: the audit's condition
//!   gives the table's values at |dx|·|dy| = 2^31, at the width and slope
//!   limits and at R7's ends.
//! - `narrow_walk_equals_the_model_inside_the_stated_condition`: for every
//!   item of every family segment and seeded segment inside the audit's
//!   condition, the checked 32-bit walk fits and gives `item_points` and
//!   `item_pieces`.
//! - `the_wide_walk_is_reachable_through_prepared_fills`: segments that
//!   `validate_prepared_fill` accepts on which the checked 32-bit walk
//!   overflows, so the 64-bit walk stays a path that real fills take.
//! - `families_on_the_model_equal_cpu`: the model's raster of every family
//!   fill has `cpu`'s value, pieces and entries.
//!
//! fails today at the skeleton's `todo!`):
//! - `walk_fits_32_rejects_what_the_stated_condition_rejects`: never true
//!   where the audit's condition is false (the builder may narrow it).
//! - `walk_fits_32_accepts_the_stated_condition`: true wherever the audit's
//!   condition is true (fails if the builder narrows the condition; then
//!   the narrowing is reported and this test ruled on, not edited).
//! - `walk_fits_32_admits_only_walks_that_fit`: wherever it is true, the
//!   checked 32-bit walk fits and equals `item_points` and `item_pieces`,
//!   over segments on both sides, at R7's ends and past them (the hooks
//!   take any i32).
//!
//! Mutations of `walk_fits_32`, each failing at least one of the three
//! ignored tests (CPU side only; no kernel runs a mutated condition): the
//! product bound as ≤ 2^31 (the table), as < 2^32 or computed in wrapping
//! 32-bit arithmetic (the table and the checked walk); max(|dx|, |dy|) <
//! 2^16 or |dx| + |dy| < 2^17 in place of the product (all three); the
//! coordinate check dropped (the table and the checked walk) or widened
//! to 2^21 (the table).

mod narrow_walk;

use spinext_core::layout::{ITEM_CELLS, Segment as LayoutSegment};
use spinext_core::{RasterValue, Renderer, validate_prepared_fill};
use spinext_cpu::CpuRenderer;
use spinext_metal::model::rasterize::{self, walk_fits_32};
use spinext_metal::model::testing::{cell_count, item_pieces, item_points};

use narrow_walk::{
    SPANS, boundary_table, family_fills, item_firsts, layout, narrow_item, seeded_segments,
    span_segments, stated_condition,
};

/// Every family segment, the boundary table's and seeded ones, in the
/// rasterize stage's format.
fn all_segments() -> Vec<LayoutSegment> {
    let mut out: Vec<LayoutSegment> = SPANS
        .iter()
        .flat_map(|&(adx, ady)| span_segments(adx, ady))
        .map(|s| layout(&s))
        .collect();
    out.extend(boundary_table().into_iter().map(|(_, s, _)| s));
    out.extend(seeded_segments(0x0002_0001, 96));
    out
}

/// Whether every item of `s` (non-horizontal) walks in checked 32 bits
/// to `item_points` and `item_pieces`; panics if one walks to others.
#[track_caller]
fn narrow_fits(s: &LayoutSegment) -> bool {
    for first in item_firsts(cell_count(s)) {
        match narrow_item(s, first, ITEM_CELLS) {
            None => return false,
            Some(item) => {
                assert_eq!(
                    item.points,
                    item_points(s, first, ITEM_CELLS),
                    "{s:?}: the item from cell {first} walks to other points in 32 bits"
                );
                let mut pieces = Vec::new();
                item_pieces(s, first, ITEM_CELLS, |i, j, cover, area| {
                    pieces.push((i, j, cover, area));
                });
                assert_eq!(
                    item.pieces, pieces,
                    "{s:?}: the item from cell {first} has other pieces in 32 bits"
                );
            }
        }
    }
    true
}

/// Whether `s` has a walk at all (R23).
fn walks(s: &LayoutSegment) -> bool {
    s.y0 != s.y1
}

#[test]
fn stated_condition_matches_the_boundary_table() {
    for (name, s, want) in boundary_table() {
        assert_eq!(stated_condition(&s), want, "{name}: {s:?}");
    }
}

#[test]
fn narrow_walk_equals_the_model_inside_the_stated_condition() {
    let mut walked = 0;
    for s in all_segments() {
        // Segments past R7 have no `item_points` within the model's
        // stated range; the condition excludes them anyway.
        if walks(&s) && stated_condition(&s) {
            assert!(
                narrow_fits(&s),
                "{s:?}: overflows 32 bits inside the condition"
            );
            walked += 1;
        }
    }
    assert!(walked > 150, "only {walked} segments inside the condition");
}

#[test]
fn the_wide_walk_is_reachable_through_prepared_fills() {
    let m = narrow_walk::M;
    let witnesses = [
        LayoutSegment {
            x0: 7,
            y0: -13,
            x1: 65_543,
            y1: 65_523,
        },
        LayoutSegment {
            x0: -m,
            y0: -m,
            x1: m,
            y1: m,
        },
        LayoutSegment {
            x0: m,
            y0: -m,
            x1: -m,
            y1: -m + 1024 * 32,
        },
        LayoutSegment {
            x0: 0,
            y0: m,
            x1: 3 << 16,
            y1: m - (3 << 16),
        },
        // Within the product bound, but a band piece of 2^21.
        LayoutSegment {
            x0: -m,
            y0: 0,
            x1: m,
            y1: 1,
        },
    ];
    for s in witnesses {
        let fill = narrow_walk::fill(vec![spinext_core::Segment::new(s.x0, s.y0, s.x1, s.y1)]);
        assert_eq!(
            validate_prepared_fill(&fill),
            Ok(()),
            "{s:?}: a valid prepared fill"
        );
        assert!(!stated_condition(&s), "{s:?}: outside the condition");
        assert!(!narrow_fits(&s), "{s:?}: fits 32 bits after all");
    }
}

/// The model's raster as a raster value.
fn model_value(buffers: &rasterize::RasterBuffers) -> RasterValue {
    let mut v = RasterValue::new();
    let h = buffers.header;
    for r in 0..h.rows as usize {
        let (a, b) = (buffers.row_starts[r], buffers.row_starts[r + 1]);
        for e in &buffers.entries[a as usize..b as usize] {
            v.add(e.i, h.j0 + r as i32, e.cover.into(), e.area.into());
        }
    }
    v
}

#[test]
fn families_on_the_model_equal_cpu() {
    let mut cpu = CpuRenderer::new();
    for (name, f) in family_fills() {
        let segments = rasterize::segments_of(&f);
        let (buffers, pieces) = rasterize::rasterize(&segments, rasterize::rule_word(f.rule));
        let id = cpu
            .rasterize(&f)
            .unwrap_or_else(|e| panic!("{name}: cpu: {e}"));
        let want = cpu.raster_counts(id).expect("held");
        assert_eq!(pieces, want.pieces, "{name}: pieces");
        assert_eq!(
            buffers.entries.len() as u64,
            want.entries,
            "{name}: entries"
        );
        assert!(
            model_value(&buffers) == cpu.raster_value(id).expect("held"),
            "{name}: the model's raster value differs from cpu's"
        );
        cpu.release(id).expect("held");
    }
}

#[test]
fn walk_fits_32_rejects_what_the_stated_condition_rejects() {
    for (name, s, want) in boundary_table() {
        if !want {
            assert!(!walk_fits_32(&s), "{name}: {s:?} accepted");
        }
    }
    for s in all_segments() {
        if !stated_condition(&s) {
            assert!(!walk_fits_32(&s), "{s:?}: accepted outside the condition");
        }
    }
}

#[test]
fn walk_fits_32_accepts_the_stated_condition() {
    for (name, s, want) in boundary_table() {
        if want {
            assert!(walk_fits_32(&s), "{name}: {s:?} rejected");
        }
    }
    for s in all_segments() {
        if stated_condition(&s) {
            assert!(walk_fits_32(&s), "{s:?}: rejected inside the condition");
        }
    }
}

#[test]
fn walk_fits_32_admits_only_walks_that_fit() {
    let mut extra = all_segments();
    // Spans just past the product bound and past the coordinate bound,
    // where a looser condition would admit a walk that overflows.
    extra.extend([
        LayoutSegment {
            x0: 0,
            y0: 0,
            x1: 65_535,
            y1: 65_535,
        },
        LayoutSegment {
            x0: 0,
            y0: 0,
            x1: 65_535,
            y1: -65_537,
        },
        LayoutSegment {
            x0: 100,
            y0: 0,
            x1: 100 - (1 << 21),
            y1: 1 << 21,
        },
        LayoutSegment {
            x0: 0,
            y0: 0,
            x1: 98_000,
            y1: 90_000,
        },
        LayoutSegment {
            x0: i32::MAX - 100,
            y0: 0,
            x1: i32::MAX - 3,
            y1: 90,
        },
        LayoutSegment {
            x0: 0,
            y0: i32::MIN + 1,
            x1: 40,
            y1: i32::MIN + 90,
        },
    ]);
    let mut admitted = 0;
    for s in extra {
        if walks(&s) && walk_fits_32(&s) {
            assert!(
                narrow_fits(&s),
                "{s:?}: admitted, but its walk overflows 32 bits"
            );
            admitted += 1;
        }
    }
    assert!(admitted > 150, "only {admitted} segments admitted");
}
