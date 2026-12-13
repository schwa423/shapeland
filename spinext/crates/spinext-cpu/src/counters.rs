// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The counters of `spinext/COUNTERS.md`: the work a tiled, key-sorting
//! pipeline would do on a raster or a frame, computed from raster values
//! and frames beside the renderer. Counting changes no pixel.
//!
//! The counts are read through [`CpuRenderer::raster_counts`],
//! [`CpuRenderer::raster_tiles`] and [`CpuRenderer::frame_counts`].
//!
//! [`CpuRenderer::raster_counts`]: crate::CpuRenderer::raster_counts
//! [`CpuRenderer::raster_tiles`]: crate::CpuRenderer::raster_tiles
//! [`CpuRenderer::frame_counts`]: crate::CpuRenderer::frame_counts

/// `COUNTERS.md` "Per raster": the counts of a raster that do not depend
/// on tiling.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct RasterCounts {
    /// The prepared fill's segment count (R21), horizontal segments
    /// included.
    pub segments: u64,
    /// The number of pieces (R25) over all segments. A piece whose cover
    /// and area are both 0 counts; a horizontal segment has none (R23).
    pub pieces: u64,
    /// The number of entries: pixels whose (cover, area) is not (0, 0).
    pub entries: u64,
}

/// `COUNTERS.md` "Per raster": a raster's tiles for one tile size T and
/// shift (sx, sy), under which raster pixel (i, j) is in tile
/// (⌊(i + sx)/T⌋, ⌊(j + sy)/T⌋).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct TileCounts {
    /// Tiles that contain at least one entry.
    pub edge_tiles: u64,
    /// Tiles that contain no entry and in which the accumulated value V
    /// (R31) of at least one pixel is not 0.
    pub span_tiles: u64,
}

impl TileCounts {
    /// `keys(T, sx, sy)`: `edge_tiles` + `span_tiles`, one key per tile
    /// the raster contributes anything to.
    pub fn keys(&self) -> u64 {
        unimplemented!("s2-3")
    }
}

/// `COUNTERS.md` "Per frame" and "Render-time translation": the counts of
/// one frame for one tile size T and one damage list, which give the
/// written set D_T (R43). Every count is over the frame's instances in
/// draw order.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct FrameCounts {
    /// Keys (placed tiles) of every instance, over the whole surface.
    pub keys_all: u64,
    /// Keys whose surface tile lies in D_T.
    pub keys_damage: u64,
    /// Instances with at least one key anywhere on the surface.
    pub instances_all: u64,
    /// Instances with at least one key in D_T.
    pub instances_damage: u64,
    /// Equal to `keys_all`: a sort handles each key once per pass.
    pub sorted_all: u64,
    /// Equal to `keys_damage`.
    pub sorted_damage: u64,
    /// Surface tiles of D_T: tiles that meet D_T, a tile cut by the
    /// surface's right or bottom side counting once.
    pub tiles: u64,
    /// Tiles of D_T with at least one key.
    pub tiles_touched: u64,
    /// Keys in D_T whose kind is edge.
    pub edge_keys: u64,
    /// Keys in D_T whose kind is span.
    pub span_keys: u64,
    /// The sum of `entries` (raster entries landing in the placed tile,
    /// before the clip) over the edge keys in D_T.
    pub entries_read: u64,
    /// The largest number of keys on one tile of D_T; 0 when D_T is
    /// empty.
    pub max_keys_per_tile: u64,
    /// The histogram of keys per tile over the tiles of D_T:
    /// `keys_per_tile[n]` is the number of tiles of D_T with exactly n
    /// keys. Its length is `max_keys_per_tile + 1`.
    pub keys_per_tile: Vec<u64>,
    /// Pairs (instance, pixel of D_T) whose instance coverage (R37) is not
    /// 0.
    pub blends: u64,
    /// The largest number of open groups (R40) when an instance with a key
    /// in D_T is composited; 0 when there is none.
    pub max_depth: u64,
    /// The sum, over instances and the surface tiles of D_T that meet the
    /// instance's clip, of the number of source tiles: the raster's tiles
    /// under shift (0, 0) that are edge or span tiles and overlap the
    /// surface tile's pixels moved back by the offset.
    pub source_reads: u64,
    /// The sum of the entries of the edge tiles among the source tiles
    /// counted by `source_reads`, each source tile's entries counted
    /// whole.
    pub source_entries_read: u64,
    /// For each (instance, surface tile) pair with at least one source
    /// tile: the number of the raster's edge tiles (shift (0, 0)) in the
    /// raster tile rows the moved-back pixels overlap, wholly left of the
    /// leftmost raster tile column they overlap.
    pub carry_reads: u64,
}
