// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The staged model (design/006, "Terms"): plain Rust, built on every
//! host, that runs the four stages (rasterize, place, sort, composite,
//! with segment between sort and composite) on the CPU and writes exactly
//! the bytes the kernels must write at every stage boundary, in the
//! formats of `spinext_core::layout`.
//!
//! [`ModelRenderer`] is a complete renderer under SPEC: its pixels and
//! raster values must equal `cpu`'s. Its stage outputs are read through
//! the accessors of [`testing`].

use spinext_core::{Error, Frame, PreparedFill, RasterId, RasterValue, Renderer, Target, TileSize};

/// The staged model as a [`Renderer`]. `rasterize` runs prepare's
/// output through the rasterize stage and keeps the raster in a raster
/// pool as an entry list; `render` runs place, sort, segment and
/// composite over the damaged tiles and copies the target buffer's
/// pixels of D_T into the caller's target.
#[derive(Debug)]
pub struct ModelRenderer {
    _unbuilt: (),
}

impl ModelRenderer {
    /// A renderer holding no rasters, with no render yet: every render
    /// accessor of [`testing`] returns an empty slice until the first
    /// render.
    pub fn new() -> Self {
        unimplemented!("s4-4")
    }
}

impl Default for ModelRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl Renderer for ModelRenderer {
    /// `"model"`.
    fn name(&self) -> &str {
        unimplemented!("s4-4")
    }

    /// Validates the fill as `validate_prepared_fill` does, then runs the
    /// rasterize stage and stores the raster's entry list, row table and
    /// header in the pool.
    fn rasterize(&mut self, _fill: &PreparedFill) -> Result<RasterId, Error> {
        unimplemented!("s4-4")
    }

    /// Releases a held raster; its id becomes unknown.
    fn release(&mut self, _raster: RasterId) -> Result<(), Error> {
        unimplemented!("s4-4")
    }

    /// The raster value built from the stored entry list: entry (i, j)
    /// with its cover and area for every entry of every row.
    fn raster_value(&mut self, _raster: RasterId) -> Result<RasterValue, Error> {
        unimplemented!("s4-4")
    }

    /// Validates as `validate_render` does, then runs place, sort,
    /// segment and composite at tile size `tile` and copies the pixels of
    /// D_T from the target buffer into `target`. The stage outputs stay
    /// readable through [`testing`] until the next render.
    fn render(
        &mut self,
        _frame: &Frame,
        _tile: TileSize,
        _target: &mut Target,
    ) -> Result<(), Error> {
        unimplemented!("s4-4")
    }
}

/// Test seams: the model's stage outputs, in the formats of
/// `spinext_core::layout`. Not a stable interface.
///
/// The raster accessors describe a held raster as the next render reads
/// it. The render accessors describe the last successful render and are
/// empty before the first. "The box" is the bounding box of D_T in whole
/// tiles; its tiles are numbered row-major from its top-left tile, and it
/// is empty when D_T is.
pub mod testing {
    use spinext_core::RasterId;
    use spinext_core::layout::{Entry, PlaceItem, RasterHeader, TileRange};

    use super::ModelRenderer;

    impl ModelRenderer {
        /// The raster's header: `entry_base` and `row_base` are its
        /// positions in the pool (a record's `first` minus `entry_base`
        /// indexes [`ModelRenderer::raster_entries`]), `j0` and `rows`
        /// its rows, `i0` and `i1` its entries' extreme columns, `rule`
        /// its fill rule, `open` 1 when some row's covers do not sum to
        /// 0. `None` if the id is not held.
        pub fn raster_header(&self, _raster: RasterId) -> Option<RasterHeader> {
            unimplemented!("s4-4")
        }

        /// The raster's entry list: every pixel whose (cover, area) is not
        /// (0, 0), in row-major order (ascending row, then column), each
        /// with `prefix` the sum of its row's covers up to and including
        /// it. `None` if the id is not held.
        pub fn raster_entries(&self, _raster: RasterId) -> Option<&[Entry]> {
            unimplemented!("s4-4")
        }

        /// The raster's row table: `rows + 1` starts relative to its first
        /// entry; row `j0 + r` holds entries `starts[r]..starts[r + 1]`.
        /// `None` if the id is not held.
        pub fn raster_row_starts(&self, _raster: RasterId) -> Option<&[u32]> {
            unimplemented!("s4-4")
        }

        /// The number of pieces (R25) the rasterize stage emitted for the
        /// raster: `COUNTERS.md`'s `pieces`. `None` if the id is not held.
        pub fn raster_pieces(&self, _raster: RasterId) -> Option<u64> {
            unimplemented!("s4-4")
        }

        /// The place items: clipped groups with at least one instance in
        /// ascending group index, then every instance in ascending index,
        /// each with its tile rectangle and the exclusive prefix of the
        /// rectangles' tile counts.
        pub fn place_items(&self) -> &[PlaceItem] {
            unimplemented!("s4-4")
        }

        /// Place's keys in the order place wrote them, as `KEY` words:
        /// one per (item, damaged tile) where the item's raster has an
        /// entry or a nonzero carry in some row of the tile. Its length
        /// is the key count.
        pub fn keys(&self) -> &[u64] {
            unimplemented!("s4-4")
        }

        /// Place's records as 32-bit words, `record_words(T)` per record,
        /// one record per key: record r starts at word
        /// `r · record_words(T)` and is a `RecordHead` then T `RecordRow`s.
        pub fn records(&self) -> &[u32] {
            unimplemented!("s4-4")
        }

        /// The counts buffer: `COUNT_TOTAL` the number of keys,
        /// `COUNT_ERROR` 0, then one word per tile row of the box (from
        /// its top) holding that row's number of keys.
        pub fn counts(&self) -> &[u32] {
            unimplemented!("s4-4")
        }

        /// The keys after the sort: [`ModelRenderer::keys`] sorted stably
        /// on bits `KEY_SORT_LO` to 63.
        pub fn sorted_keys(&self) -> &[u64] {
            unimplemented!("s4-4")
        }

        /// Segment's output: one range per tile of the box, the run of
        /// sorted keys with that tile, or an empty range for a tile with
        /// no keys.
        pub fn tile_ranges(&self) -> &[TileRange] {
            unimplemented!("s4-4")
        }

        /// The target buffer after composite: W × H `RGBA8` words, row
        /// major. Its pixels of D_T are what the render wrote into the
        /// caller's target; its other pixels are unspecified.
        pub fn target(&self) -> &[u32] {
            unimplemented!("s4-4")
        }
    }
}
