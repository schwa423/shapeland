// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The sort stage (design/006, "Stage 2") and the segment kernel's work
//! (design/006, "Stage 1": the tile ranges).

use spinext_core::layout::{KEY, KEY_SORT_LO, TileRange};

use super::place::Damage;

/// The sort stage: `spinext_sort::sort_reference` on bits
/// [`KEY_SORT_LO`] to 63, the bytes `sort_indirect` must give.
pub fn sort_keys(keys: &[u64]) -> Vec<u64> {
    let mut sorted = keys.to_vec();
    spinext_sort::sort_reference(&mut sorted, KEY_SORT_LO);
    sorted
}

/// The segment stage: one range per tile of D_T's box, row-major, each
/// the run of sorted keys with that tile, or (0, 0) for a tile with no
/// keys. `total` is the count buffer's true total: when it exceeds the
/// keys written (the pass overflowed), every range is (0, 0).
pub fn segment(sorted: &[u64], damage: &Damage, total: u32) -> Vec<TileRange> {
    let mut ranges = vec![TileRange::default(); (damage.width() * damage.height()) as usize];
    if total as usize > sorted.len() {
        return ranges;
    }
    let tile_of = |k: u64| k >> KEY.field("tx").shift;
    let mut start = 0;
    while start < sorted.len() {
        let tile = tile_of(sorted[start]);
        let mut end = start + 1;
        while end < sorted.len() && tile_of(sorted[end]) == tile {
            end += 1;
        }
        let tx = KEY.field("tx").get(sorted[start]) as u32;
        let ty = KEY.field("ty").get(sorted[start]) as u32;
        ranges[damage.index(tx, ty)] = TileRange {
            start: start as u32,
            end: end as u32,
        };
        start = end;
    }
    ranges
}
