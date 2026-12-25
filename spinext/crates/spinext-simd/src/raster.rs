// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Rasterization (SPEC section 4) into a tiled raster, and the raster's
//! coverage (section 5).
//!
//! A raster is stored per tile of its own pixel grid, in tiles of
//! [`RT`] × [`RT`] pixels. Only tiles that some piece contributes to are
//! stored. Tiles are grouped into bands (one per tile row of the grid),
//! bands in ascending tile row and tiles in ascending tile column. Each
//! stored tile holds its raster value (cover and area per pixel) and the
//! coverage of each of its pixels, computed once at rasterization with
//! the raster's fill rule. Pixels between stored tiles of a band, and
//! right of its last tile, have a coverage that is constant along each
//! raster row (R31: no entry, so V is 64 times the covers to the left),
//! and that coverage is stored per row too.

use std::collections::HashMap;

use rayon::prelude::*;
use spinext_core::limits::SUBPIXELS_PER_PIXEL;
use spinext_core::{FillRule, RasterValue, Segment};

use crate::kernels::{Kernels, coverage};

/// The raster tile size in pixels, in both directions.
const RT: i32 = 16;

/// Pixels per raster tile row.
const RTU: usize = RT as usize;

/// Pixels per raster tile.
const RT2: usize = RTU * RTU;

/// Subpixels per pixel (R2).
const SUB: i32 = SUBPIXELS_PER_PIXEL;

/// Segments per unit of parallel work when one raster's pieces are found
/// on several threads. Smaller chunks share the work more evenly; each
/// chunk's sums must then be merged, so larger ones cost less to merge.
/// Not tuned: no measurement varies it.
const SEGMENTS_PER_CHUNK: usize = 1024;

/// A fill with at least this many segments is rasterized on several
/// threads when the renderer has them. Below it, starting work on the
/// pool and merging the chunks' sums would outweigh what the threads
/// save. Not tuned: no measurement varies it. Public, hidden from the
/// documentation, so that a test of the crate's thread pool can choose
/// fills that reach it.
pub const PARALLEL_SEGMENTS: usize = 4 * SEGMENTS_PER_CHUNK;

/// The pool a fill of `segments` segments is rasterized on: `pool`, when
/// the fill is large enough to share among its threads, else none.
pub(crate) fn parallel_pool(
    pool: Option<&rayon::ThreadPool>,
    segments: usize,
) -> Option<&rayon::ThreadPool> {
    pool.filter(|_| segments >= PARALLEL_SEGMENTS)
}

/// A stored tile: its column in the band, each pixel's coverage, row
/// major, and the coverage of the pixels between the previous stored
/// tile (or the row's start) and this one, per row.
#[derive(Clone, Debug)]
struct Tile {
    tx: i32,
    cov: [u8; RT2],
    gap: [u8; RTU],
}

/// A stored tile's raster value (R29), row major. Within R7 every sum
/// fits in i32 (R8).
#[derive(Clone, Debug)]
struct TileValue {
    cover: [i32; RT2],
    area: [i32; RT2],
}

impl TileValue {
    fn zero() -> Box<Self> {
        Box::new(Self {
            cover: [0; RT2],
            area: [0; RT2],
        })
    }

    fn add(&mut self, other: &TileValue) {
        for (a, b) in self.cover.iter_mut().zip(&other.cover) {
            *a += b;
        }
        for (a, b) in self.area.iter_mut().zip(&other.area) {
            *a += b;
        }
    }
}

/// One tile row of the raster grid that holds stored tiles.
#[derive(Clone, Debug)]
struct Band {
    ty: i32,
    tiles: Vec<Tile>,
    values: Vec<TileValue>,
    /// The coverage right of the last stored tile, per row: 0 for every
    /// closed fill (P3).
    after: [u8; RTU],
}

/// The pixels of the raster grid where coverage can be nonzero: columns
/// [i0, i1) and rows [j0, j1). `i1` is `i64::MAX` when some row has
/// nonzero coverage right of its last stored tile (a fill that is not
/// closed).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Bounds {
    pub(crate) i0: i64,
    pub(crate) j0: i64,
    pub(crate) i1: i64,
    pub(crate) j1: i64,
}

/// R11: a retained raster, tiled.
#[derive(Clone, Debug)]
pub(crate) struct Raster {
    bands: Vec<Band>,
    bounds: Option<Bounds>,
}

impl Raster {
    /// R29 to R33: rasterizes `segments` with fill rule `rule`, taking
    /// coverage with the row kernels `kernels`. With `pool`, a fill of
    /// many segments has its pieces found on the pool's threads in fixed
    /// chunks, and their sums merged in chunk order.
    pub(crate) fn new(
        segments: &[Segment],
        rule: FillRule,
        pool: Option<&rayon::ThreadPool>,
        kernels: Kernels,
    ) -> Self {
        let par = parallel_pool(pool, segments.len());
        let acc = match par {
            Some(pool) => pool.install(|| {
                let parts: Vec<Accumulator> = segments
                    .par_chunks(SEGMENTS_PER_CHUNK)
                    .map(Accumulator::of)
                    .collect();
                let mut parts = parts.into_iter();
                let mut acc = parts.next().unwrap_or_default();
                for part in parts {
                    acc.merge(part);
                }
                acc
            }),
            None => Accumulator::of(segments),
        };
        let mut tiles = acc.tiles;
        tiles.sort_unstable_by_key(|(key, _)| *key);
        let mut bands: Vec<Band> = Vec::new();
        for ((ty, tx), value) in tiles {
            match bands.last_mut() {
                Some(b) if b.ty == ty => {}
                _ => bands.push(Band {
                    ty,
                    tiles: Vec::new(),
                    values: Vec::new(),
                    after: [0; RTU],
                }),
            }
            let band = bands.last_mut().expect("pushed above");
            band.tiles.push(Tile {
                tx,
                cov: [0; RT2],
                gap: [0; RTU],
            });
            band.values.push(*value);
        }
        match par {
            Some(pool) => pool.install(|| {
                bands.par_iter_mut().for_each(|b| b.finish(rule, kernels));
            }),
            None => bands.iter_mut().for_each(|b| b.finish(rule, kernels)),
        }
        let bounds = Self::bounds_of(&bands);
        Self { bands, bounds }
    }

    fn bounds_of(bands: &[Band]) -> Option<Bounds> {
        let (first, last) = (bands.first()?, bands.last()?);
        let mut i0 = i64::MAX;
        let mut i1 = i64::MIN;
        for b in bands {
            let (Some(l), Some(r)) = (b.tiles.first(), b.tiles.last()) else {
                continue;
            };
            i0 = i0.min(i64::from(l.tx) * i64::from(RT));
            i1 = i1.max(i64::from(r.tx + 1) * i64::from(RT));
            if b.after.iter().any(|&c| c != 0) {
                i1 = i64::MAX;
            }
        }
        Some(Bounds {
            i0,
            j0: i64::from(first.ty) * i64::from(RT),
            i1,
            j1: i64::from(last.ty + 1) * i64::from(RT),
        })
    }

    /// Where the raster's coverage can be nonzero, or `None` for an empty
    /// raster.
    pub(crate) fn bounds(&self) -> Option<Bounds> {
        self.bounds
    }

    /// The entry count and row count of [`Self::value`] without building
    /// it: the pixels whose (cover, area) is not (0, 0), and the rows from
    /// the first holding one to the last (0 for none). One pass over the
    /// stored tiles, O(tiles × [`RT2`]).
    pub(crate) fn counts(&self) -> (u64, u64) {
        let mut entries = 0u64;
        let mut rows: Option<(i32, i32)> = None;
        for b in &self.bands {
            for v in &b.values {
                for (p, (&c, &a)) in v.cover.iter().zip(&v.area).enumerate() {
                    if c == 0 && a == 0 {
                        continue;
                    }
                    entries += 1;
                    let j = b.ty * RT + (p / RTU) as i32;
                    rows = Some(rows.map_or((j, j), |(lo, hi)| (lo.min(j), hi.max(j))));
                }
            }
        }
        let rows = rows.map_or(0, |(lo, hi)| u64::from(hi.abs_diff(lo)) + 1);
        (entries, rows)
    }

    /// R29, R30: the raster value in canonical form.
    pub(crate) fn value(&self) -> RasterValue {
        let mut value = RasterValue::new();
        for b in &self.bands {
            for (t, v) in b.tiles.iter().zip(&b.values) {
                for (p, (&c, &a)) in v.cover.iter().zip(&v.area).enumerate() {
                    let i = t.tx * RT + (p % RTU) as i32;
                    let j = b.ty * RT + (p / RTU) as i32;
                    value.add(i, j, c.into(), a.into());
                }
            }
        }
        value
    }

    /// R31 to R33: the coverage of raster pixels (i0, j), (i0 + 1, j),
    /// ... into `out`, one per element.
    pub(crate) fn coverage_into(&self, j: i32, i0: i32, out: &mut [u8]) {
        let ty = j.div_euclid(RT);
        let Ok(b) = self.bands.binary_search_by_key(&ty, |b| b.ty) else {
            // No piece contributes to this row: V = 0 throughout.
            out.fill(0);
            return;
        };
        let band = &self.bands[b];
        let r = (j - ty * RT) as usize;
        // The first stored tile that ends right of i0.
        let mut t = band.tiles.partition_point(|t| t.tx * RT + RT <= i0);
        let mut i = i0;
        let mut k = 0;
        let n = out.len();
        while k < n {
            let Some(tile) = band.tiles.get(t) else {
                out[k..].fill(band.after[r]);
                return;
            };
            let start = tile.tx * RT;
            if i < start {
                let m = (n - k).min((start - i) as usize);
                out[k..k + m].fill(tile.gap[r]);
                k += m;
                i += m as i32;
                continue;
            }
            let off = (i - start) as usize;
            let m = (n - k).min(RTU - off);
            let row = r * RTU + off;
            out[k..k + m].copy_from_slice(&tile.cov[row..row + m]);
            k += m;
            i += m as i32;
            t += 1;
        }
    }
}

impl Band {
    /// R31 to R33: each stored tile's coverage, the coverage of the gaps
    /// before each tile and after the last, row by row from left to right.
    fn finish(&mut self, rule: FillRule, kernels: Kernels) {
        for r in 0..RTU {
            let row = r * RTU..(r + 1) * RTU;
            let mut carry = 0i64;
            for (tile, value) in self.tiles.iter_mut().zip(&self.values) {
                tile.gap[r] = coverage(64 * carry, rule);
                carry = kernels.coverage_row(
                    &value.cover[row.clone()],
                    &value.area[row.clone()],
                    carry,
                    rule,
                    &mut tile.cov[row.clone()],
                );
            }
            self.after[r] = coverage(64 * carry, rule);
        }
    }
}

/// The tiles some pieces contributed to, keyed by (tile row, tile
/// column), in no particular order.
#[derive(Default)]
struct Accumulator {
    tiles: Vec<((i32, i32), Box<TileValue>)>,
    index: HashMap<(i32, i32), usize>,
}

impl Accumulator {
    /// R23 to R27: the contributions of every band piece of `segments`.
    fn of(segments: &[Segment]) -> Self {
        let mut acc = Self::default();
        let mut last: Option<((i32, i32), usize)> = None;
        for s in segments {
            for_each_piece(s, |px, py, cover, area| {
                let key = (py.div_euclid(RT), px.div_euclid(RT));
                let slot = match last {
                    Some((k, slot)) if k == key => slot,
                    _ => {
                        let slot = acc.slot(key);
                        last = Some((key, slot));
                        slot
                    }
                };
                let p = (py - key.0 * RT) as usize * RTU + (px - key.1 * RT) as usize;
                let v = &mut acc.tiles[slot].1;
                v.cover[p] += cover;
                v.area[p] += area;
            });
        }
        acc
    }

    /// The index in `tiles` of the tile `key`, added with zero sums when no
    /// piece has touched it yet. Out of line, so that `of`'s common case, a
    /// contribution to the tile of the one before it, stays short.
    #[cold]
    #[inline(never)]
    fn slot(&mut self, key: (i32, i32)) -> usize {
        *self.index.entry(key).or_insert_with(|| {
            self.tiles.push((key, TileValue::zero()));
            self.tiles.len() - 1
        })
    }

    /// Adds `other`'s contributions (R27: sums of integers, exact in any
    /// order).
    fn merge(&mut self, other: Accumulator) {
        for (key, value) in other.tiles {
            let slot = self.slot(key);
            self.tiles[slot].1.add(&value);
        }
    }
}

/// R3: rhu(n, d), the integer nearest to n / d with ties toward +∞,
/// computed exactly as ⌊(2n + d) / (2d)⌋, for d > 0. Within R7
/// |2n + d| < 2^44 (R8).
fn rhu(n: i64, d: i64) -> i64 {
    debug_assert!(d > 0);
    (2 * n + d).div_euclid(2 * d)
}

/// R24 to R27: calls `emit(i, j, cover, area)` for each contribution of
/// `s` other than (0, 0), by increasing row and, within a row, by
/// increasing column. Of a long, nearly horizontal band piece it may pass
/// on some that are (0, 0), which change no sum.
fn for_each_piece(s: &Segment, mut emit: impl FnMut(i32, i32, i32, i32)) {
    // R23: a horizontal segment contributes nothing.
    if s.y0 == s.y1 {
        return;
    }
    // R24: a segment that goes up is taken from its other end, sign -1.
    let (s, sign) = if s.y0 > s.y1 {
        (s.reversed(), -1)
    } else {
        (*s, 1)
    };
    let (dx, dy) = (i64::from(s.x1 - s.x0), i64::from(s.y1 - s.y0));
    let (mut xa, mut ya) = (s.x0, s.y0);
    let mut j = ya.div_euclid(SUB);
    while ya < s.y1 {
        // R24: the band piece (xa, ya) → (xb, yb) of row j. Its lower end
        // is the upper end of the next one.
        let yb = s.y1.min(SUB * j + SUB);
        let xb = if yb == s.y1 {
            s.x1
        } else if dx == 0 {
            // rhu(0, dy) = 0: a vertical segment needs no division.
            s.x0
        } else {
            s.x0 + rhu(dx * i64::from(yb - s.y0), dy) as i32
        };
        let (h, xl, xr) = (yb - ya, xa.min(xb), xa.max(xb));
        let p = xl.div_euclid(SUB);
        if xr <= SUB * p + SUB {
            // No column line crossed: 64·h − T(p) is h times the sum of
            // the two ends' distances from the pixel's left side.
            let cover = sign * h;
            emit(p, j, cover, cover * (xl + xr - 2 * SUB * p));
        } else {
            for_each_column(xl, xr, h, |i, cover, area| {
                emit(i, j, sign * cover, sign * area);
            });
        }
        (xa, ya) = (xb, yb);
        j += 1;
    }
}

/// R25, R26: calls `emit(i, cover, area)` for each contribution other than
/// (0, 0), and for some that are (0, 0), of a band piece of sign +1 that
/// crosses a column line, by increasing column. `xl`, `xr` and `h` are
/// R24's.
#[inline]
fn for_each_column(xl: i32, xr: i32, h: i32, mut emit: impl FnMut(i32, i32, i32)) {
    let w = xr - xl;
    // R25 at c = xl + d, 0 < d < w. Where w < 2^13 the product is below
    // 2^31.
    let inside = |d: i32| -> i32 {
        if w < 1 << 13 {
            ((h * d * d) as u32 / w as u32) as i32
        } else {
            (i64::from(h) * i64::from(d) * i64::from(d) / i64::from(w)) as i32
        }
    };

    // Column p. `before` is K at the left side of the column being done.
    let mut i = xl.div_euclid(SUB);
    let d = SUB * i + SUB - xl;
    debug_assert!(0 < d && d <= SUB && d < w);
    // d ≤ 32, so the product is at most 2^15 whatever w is.
    let mut before = ((h * d * d) as u32 / w as u32) as i32;
    if before != 0 {
        emit(i, h, 2 * SUB * h - before);
    } else {
        // T(p) = 0, so the cover goes to R26's q, the first column after p
        // that meets the inequality. Left of it T is 0 or 1.
        let need = (w as u32).div_ceil(h as u32) as i32;
        loop {
            i += 1;
            if 2 * SUB * (SUB * i - xl) + SUB * SUB >= need {
                break;
            }
            // q ≤ r − 1, so this column's right side is left of xr.
            let after = inside(SUB * i + SUB - xl);
            if after != before {
                emit(i, 0, before - after);
            }
            before = after;
        }
        let c = SUB * i + SUB;
        let after = if c < xr {
            inside(c - xl)
        } else {
            h * w + 2 * h * (c - xr)
        };
        emit(i, h, 2 * SUB * h - (after - before));
        before = after;
        if c >= xr {
            return;
        }
    }
    // The columns after q whose right side the piece crosses. Where
    // w > 1024·h, T is 64·h in some of them; their (0, 0) is not tested for.
    loop {
        i += 1;
        let c = SUB * i + SUB;
        if c >= xr {
            break;
        }
        let after = inside(c - xl);
        emit(i, 0, 2 * SUB * h - (after - before));
        before = after;
    }
    // Column r − 1, whose pair is often (0, 0). Passing that on would change
    // no raster value and no pixel: the test only avoids storing a tile that
    // holds nothing else.
    let after = h * w + 2 * h * (SUB * i + SUB - xr);
    let area = 2 * SUB * h - (after - before);
    if area != 0 {
        emit(i, 0, area);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use spinext_testkit::rng::Rng;

    /// R31 to R33 straight from a raster value, pixel by pixel.
    fn reference_coverage(value: &RasterValue, rule: FillRule, i: i32, j: i32) -> u8 {
        let left: i64 = value
            .iter()
            .filter(|&(i2, j2, _, _)| j2 == j && i2 <= i)
            .map(|(_, _, c, _)| c)
            .sum();
        coverage(64 * left - value.get(i, j).1, rule)
    }

    fn segments(rng: &mut Rng, n: usize, span: i64, closed: bool) -> Vec<Segment> {
        let verts: Vec<(i32, i32)> = (0..n)
            .map(|_| (rng.range(-span, span) as i32, rng.range(-span, span) as i32))
            .collect();
        let edges = if closed { n } else { n - 1 };
        (0..edges)
            .map(|k| {
                let (a, b) = (verts[k], verts[(k + 1) % n]);
                Segment::new(a.0, a.1, b.0, b.1)
            })
            .collect()
    }

    /// The tiled storage gives every pixel the coverage R31 to R33 give
    /// from the raster value: in stored tiles, in the gaps between them,
    /// left of the first and right of the last (also for fills that are
    /// not closed), on negative coordinates, for reads that start
    /// anywhere and cross tiles. The raster value round-trips.
    ///
    /// Mutation checked: storing each gap's coverage from the carry after
    /// the tile instead of before it fails this test.
    #[test]
    fn tiled_coverage_matches_the_raster_value() {
        let mut rng = Rng::new(0x51D_7001);
        for round in 0..40 {
            let closed = round % 4 != 3;
            let rule = if round % 2 == 0 {
                FillRule::NonZero
            } else {
                FillRule::EvenOdd
            };
            let segs = segments(&mut rng, 7, 40 * 32, closed);
            let raster = Raster::new(&segs, rule, None, Kernels::Vector);
            let mut expected = RasterValue::new();
            for s in &segs {
                for_each_piece(s, |px, py, c, a| expected.add(px, py, c.into(), a.into()));
            }
            assert_eq!(raster.value(), expected, "round {round}");
            let mut out = vec![0u8; 37];
            for j in -45..45 {
                let i0 = rng.range(-60, 20) as i32;
                raster.coverage_into(j, i0, &mut out);
                for (k, &got) in out.iter().enumerate() {
                    let i = i0 + k as i32;
                    assert_eq!(
                        got,
                        reference_coverage(&expected, rule, i, j),
                        "round {round}, pixel ({i}, {j})"
                    );
                }
            }
            // The bounds hold every pixel of nonzero coverage.
            if let Some(b) = raster.bounds() {
                for j in -45..45 {
                    for i in -45..45 {
                        let inside = (b.i0..b.i1).contains(&i64::from(i))
                            && (b.j0..b.j1).contains(&i64::from(j));
                        if !inside {
                            assert_eq!(reference_coverage(&expected, rule, i, j), 0);
                        }
                    }
                }
            } else {
                assert!(expected.is_empty());
            }
        }
    }

    /// Example 9.2's pieces, by increasing row and column.
    #[test]
    fn r24_to_r26_example_9_2_pieces() {
        let mut got = Vec::new();
        for_each_piece(&Segment::new(16, 8, 147, 58), |px, py, c, a| {
            got.push((px, py, c, a));
        });
        assert_eq!(
            got,
            vec![
                (0, 0, 24, 1439),
                (1, 0, 0, 756),
                (2, 0, 0, 85),
                (2, 1, 26, 1554),
                (3, 1, 0, 856),
                (4, 1, 0, 138),
            ]
        );
        let mut got = Vec::new();
        for_each_piece(&Segment::new(16, 58, 16, 8), |px, py, c, a| {
            got.push((px, py, c, a));
        });
        assert_eq!(got, vec![(0, 0, -24, -768), (0, 1, -26, -832)]);
    }

    /// A fill of [`PARALLEL_SEGMENTS`] segments or more is rasterized on
    /// the renderer's pool; a smaller one, or any fill without a pool, is
    /// not.
    ///
    /// Mutation checked: `parallel_pool()` returning `None`
    /// unconditionally fails this test.
    #[test]
    fn parallel_pool_from_the_threshold() {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(2)
            .build()
            .expect("a pool");
        assert!(parallel_pool(Some(&pool), PARALLEL_SEGMENTS - 1).is_none());
        assert!(parallel_pool(Some(&pool), PARALLEL_SEGMENTS).is_some());
        assert!(parallel_pool(None, PARALLEL_SEGMENTS).is_none());
    }

    /// A fill rasterized in parallel chunks has the raster value it has
    /// on one thread.
    ///
    /// Mutation checked: dropping the last chunk's contributions in the
    /// merge fails this test, and so does `parallel_pool()` returning
    /// `None` unconditionally.
    #[test]
    fn parallel_rasterization_equals_serial() {
        let mut rng = Rng::new(0x51D_7002);
        let segs = segments(&mut rng, PARALLEL_SEGMENTS + 777, 300 * 32, true);
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(3)
            .build()
            .expect("a pool");
        assert!(
            parallel_pool(Some(&pool), segs.len()).is_some(),
            "this fill must take the parallel path"
        );
        let serial = Raster::new(&segs, FillRule::EvenOdd, None, Kernels::Vector);
        let parallel = Raster::new(&segs, FillRule::EvenOdd, Some(&pool), Kernels::Vector);
        assert_eq!(parallel.value(), serial.value());
        assert_eq!(parallel.bounds(), serial.bounds());
        let mut a = vec![0u8; 64];
        let mut b = vec![0u8; 64];
        for j in (-310..310).step_by(7) {
            serial.coverage_into(j, -40, &mut a);
            parallel.coverage_into(j, -40, &mut b);
            assert_eq!(a, b, "row {j}");
        }
    }
}
