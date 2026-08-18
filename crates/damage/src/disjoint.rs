// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Pairwise-disjoint views of a damage list, via a coarse tile bitmask.
//!
//! Stored damage rects may overlap (design/001, "Overlap policy"), but some
//! consumers require pairwise-disjoint rects (notably vello_hybrid's
//! scissored-render API, PR #1737). Rather than exact region algebra, the
//! rects are rasterized into a stack-allocated tile bitmask (always at most
//! 64×64 *tiles*, 512 bytes, with the tile size in pixels scaling to the
//! target), and rects are extracted by row runs with adjacent identical
//! rows merged into bands: zero heap, near-minimal counts on realistic
//! damage shapes. The exact-minimal partition stays an offline test oracle
//! (research/region-representations.md).

use crate::{Damage, PixelRect};

/// Tile-grid dimension (64): at most `GRID × GRID` tiles cover the target.
/// Each grid row is stored as one `u64` with one bit per tile column, so
/// the dimension *is* the row type's bit width; deriving it makes the two
/// impossible to desynchronize.
const GRID: usize = u64::BITS as usize;

/// A pairwise-disjoint, tile-granular view of a [`Damage`] within a target,
/// built by [`Damage::disjoint`].
///
/// The model: a fixed grid of at most `GRID`×`GRID` (64×64) **tiles** is
/// stretched over the target, so it is the tile's *pixel size* that scales
/// with the target, never the tile count or the bitmask size. Each tile is
/// `ceil(target_width / 64)` × `ceil(target_height / 64)` pixels: a 640×480
/// target has 10×8-pixel tiles, a 4096×4096 target 64×64-pixel tiles, and
/// any target ≤ 64 pixels per axis has 1-pixel tiles, making the view
/// pixel-exact there. There is no upper limit on target size; granularity
/// just coarsens proportionally. Bit `tx` of `rows[ty]` marks tile
/// `(tx, ty)` damaged: rects are rasterized in with outward rounding to
/// tile boundaries, and the iterator extracts disjoint rects, mapping tile
/// coordinates back to pixels clamped to the target edge.
///
/// The emitted rects are a **partition** of the damaged tiles: every
/// damaged tile lands in exactly one rect, so a single iteration yields the
/// complete disjoint decomposition; mutual disjointness and full coverage
/// are the same guarantee. Conservative at tile granularity: the rects
/// cover at least the damaged pixels within the target, over-covering by
/// less than one tile at each rect edge. `Copy`, 512-byte bitmask, no
/// allocation.
#[derive(Clone, Copy, Debug)]
pub struct DisjointRects {
    /// One bit per tile; row `ty`, bit `tx`.
    rows: [u64; GRID],
    /// Rows actually covering the target (`ceil(height / tile_h)`).
    used_rows: u32,
    target_bounds: PixelRect,
    tile_w: i64,
    tile_h: i64,
}

impl DisjointRects {
    pub(crate) fn new(damage: &Damage, target_bounds: PixelRect) -> Self {
        let mut view = Self {
            rows: [0; GRID],
            used_rows: 0,
            target_bounds,
            tile_w: 1,
            tile_h: 1,
        };
        if target_bounds.is_empty() {
            return view;
        }
        // Ceil divisions run in u64: everything here is non-negative, and
        // i64::div_ceil is not yet stable.
        view.tile_w = (target_bounds.width() as u64).div_ceil(GRID as u64) as i64;
        view.tile_h = (target_bounds.height() as u64).div_ceil(GRID as u64) as i64;
        view.used_rows = (target_bounds.height() as u64).div_ceil(view.tile_h as u64) as u32;
        for r in damage.iter_clamped(target_bounds) {
            // Clamped rects lie within the target, so tile spans fit the grid.
            let tx0 = ((r.x0 as i64 - target_bounds.x0 as i64) / view.tile_w) as u32;
            let tx1 = ((r.x1 as i64 - target_bounds.x0 as i64) as u64).div_ceil(view.tile_w as u64)
                as u32;
            let ty0 = ((r.y0 as i64 - target_bounds.y0 as i64) / view.tile_h) as usize;
            let ty1 = ((r.y1 as i64 - target_bounds.y0 as i64) as u64).div_ceil(view.tile_h as u64)
                as usize;
            // One rect always covers one contiguous span of tile columns,
            // expressed as a one-row bitmask. (Noncontiguous row patterns
            // arise only from several rects accumulating into the same row.)
            let mask = span_mask(tx0, tx1);
            // OR the span into each tile row the rect covers.
            for row in &mut view.rows[ty0..ty1] {
                *row |= mask;
            }
        }
        view
    }

    /// Iterates the disjoint rects, in row-major band order.
    pub fn iter(&self) -> DisjointIter<'_> {
        DisjointIter {
            view: self,
            band_start: 0,
            band_end: 0,
            mask: 0,
        }
    }
}

impl<'a> IntoIterator for &'a DisjointRects {
    type Item = PixelRect;
    type IntoIter = DisjointIter<'a>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// Iterator over the rects of a [`DisjointRects`] view.
///
/// Extraction is y-x banding on the bitmask: maximal groups of consecutive
/// identical rows form a band, and each horizontal run of set bits in the
/// band becomes one rect.
#[derive(Clone, Debug)]
pub struct DisjointIter<'a> {
    view: &'a DisjointRects,
    /// Current band's row range; `mask` holds its not-yet-emitted runs.
    band_start: usize,
    band_end: usize,
    mask: u64,
}

impl DisjointIter<'_> {
    /// The pixel rect for tile columns `tx0..tx1` of the current band.
    fn tile_rect(&self, tx0: u32, tx1: u32) -> PixelRect {
        let v = self.view;
        let t = v.target_bounds;
        let x0 = t.x0 as i64 + tx0 as i64 * v.tile_w;
        let x1 = (t.x0 as i64 + tx1 as i64 * v.tile_w).min(t.x1 as i64);
        let y0 = t.y0 as i64 + self.band_start as i64 * v.tile_h;
        let y1 = (t.y0 as i64 + self.band_end as i64 * v.tile_h).min(t.y1 as i64);
        // All values lie within the target, so the casts cannot truncate.
        PixelRect::new(x0 as i32, y0 as i32, x1 as i32, y1 as i32)
    }
}

impl Iterator for DisjointIter<'_> {
    type Item = PixelRect;

    fn next(&mut self) -> Option<PixelRect> {
        loop {
            if self.mask != 0 {
                // Emit the lowest run of set bits, corresponding to the
                // leftmost unemitted rect of the current band. Before
                // returning, clear the run; if the band holds another rect,
                // it becomes the new lowest run of set bits.
                let tx0 = self.mask.trailing_zeros();
                let run = (!(self.mask >> tx0)).trailing_zeros();
                let tx1 = tx0 + run;
                self.mask &= !span_mask(tx0, tx1);
                return Some(self.tile_rect(tx0, tx1));
            }
            // Search for the next band.
            if self.band_end >= self.view.used_rows as usize {
                // No rows left: there is no next band.
                return None;
            }
            let row_mask = self.view.rows[self.band_end];
            if row_mask == 0 {
                // Empty row, so no band starts here; try the next row.
                self.band_end += 1;
                continue;
            }
            // This row starts a new band: extend it downward across the
            // consecutive rows sharing an identical pattern. Bands are
            // vertically contiguous by construction (any differing row,
            // including an empty one, ends the band), but the shared row
            // *pattern* may have horizontal gaps, which is why one band can
            // emit several rects (one per run of set bits).
            self.band_start = self.band_end;
            self.band_end += 1;
            while self.band_end < self.view.used_rows as usize
                && self.view.rows[self.band_end] == row_mask
            {
                self.band_end += 1;
            }
            self.mask = row_mask;
        }
    }
}

/// Bits `a..b` set (`a < b <= u64::BITS`).
///
/// A pure `u64` bit helper: the 64 here is the row type's width, not `GRID`
/// (though `GRID` is derived from that same width, which keeps grid callers
/// in range by construction).
pub(crate) fn span_mask(a: u32, b: u32) -> u64 {
    debug_assert!(a < b && b <= u64::BITS);
    let up_to_b = if b >= u64::BITS {
        u64::MAX
    } else {
        (1u64 << b) - 1
    };
    up_to_b & !((1u64 << a) - 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TARGET: PixelRect = PixelRect::new(0, 0, 64, 64);

    fn collect<const N: usize>(view: &DisjointRects) -> ([PixelRect; N], usize) {
        let mut out = [PixelRect::EMPTY; N];
        let mut n = 0;
        for r in view {
            out[n] = r;
            n += 1;
        }
        (out, n)
    }

    #[test]
    fn span_mask_edges() {
        assert_eq!(span_mask(0, 64), u64::MAX);
        assert_eq!(span_mask(0, 1), 1);
        assert_eq!(span_mask(63, 64), 1 << 63);
        assert_eq!(span_mask(4, 8), 0b1111_0000);
    }

    #[test]
    fn empty_cases() {
        assert_eq!(Damage::EMPTY.disjoint(TARGET).iter().count(), 0);
        assert_eq!(Damage::Full.disjoint(PixelRect::EMPTY).iter().count(), 0);
    }

    #[test]
    fn full_yields_target() {
        // All rows identical ⇒ one band ⇒ exactly the target rect.
        let view = Damage::Full.disjoint(TARGET);
        let (rects, n) = collect::<4>(&view);
        assert_eq!((n, rects[0]), (1, TARGET));
    }

    #[test]
    fn single_rect_is_exact_on_fine_grid() {
        // A 64×64 target has 1-pixel tiles, so the view is exact.
        let mut d = Damage::EMPTY;
        let r = PixelRect::new(3, 5, 17, 29);
        d.add(r);
        let view = d.disjoint(TARGET);
        let (rects, n) = collect::<4>(&view);
        assert_eq!((n, rects[0]), (1, r));
    }

    #[test]
    fn cross_decomposes_into_three_bands() {
        let mut d = Damage::EMPTY;
        d.add(PixelRect::new(30, 0, 34, 64)); // vertical bar
        d.add(PixelRect::new(0, 30, 64, 34)); // horizontal bar
        let view = d.disjoint(TARGET);
        let (rects, n) = collect::<8>(&view);
        assert_eq!(
            &rects[..n],
            &[
                PixelRect::new(30, 0, 34, 30),
                PixelRect::new(0, 30, 64, 34),
                PixelRect::new(30, 34, 34, 64),
            ]
        );
    }

    #[test]
    fn coarse_grid_rounds_outward() {
        // 640×640 target ⇒ 10-pixel tiles; the rect snaps outward to tile
        // boundaries but never past the target edge.
        let target_bounds = PixelRect::new(0, 0, 640, 640);
        let mut d = Damage::EMPTY;
        d.add(PixelRect::new(5, 5, 15, 15));
        d.add(PixelRect::new(631, 631, 640, 640));
        let view = d.disjoint(target_bounds);
        let (rects, n) = collect::<4>(&view);
        assert_eq!(
            &rects[..n],
            &[
                PixelRect::new(0, 0, 20, 20),
                PixelRect::new(630, 630, 640, 640),
            ]
        );
    }

    #[test]
    fn offset_target_maps_back_to_pixel_space() {
        let target_bounds = PixelRect::new(100, 200, 164, 264);
        let mut d = Damage::EMPTY;
        let r = PixelRect::new(110, 210, 120, 220);
        d.add(r);
        let view = d.disjoint(target_bounds);
        let (rects, n) = collect::<4>(&view);
        assert_eq!((n, rects[0]), (1, r));
    }
}
