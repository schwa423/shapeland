// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! [`MetalRenderer`]: Spinext's Metal renderer (design/006), and its test
//! seams in [`testing`].
//!
//! Every body is `unimplemented!` with the step that implements it; the
//! tests that call them come first (design/006, step s4-5).

use spinext_core::{Error, Frame, PreparedFill, RasterId, RasterValue, Renderer, Target, TileSize};

/// The Metal renderer: rasterize, place, sort, segment and composite on
/// the system's default Metal device (design/006, "The pipeline, and what
/// stays on the CPU").
///
/// Its pixels and raster values equal `cpu`'s. Validation, damage growth,
/// the frame tables, allocation and readback stay on the CPU; `render`
/// and `rasterize` wait for their command buffers. A command buffer that
/// does not complete, or a kernel that sets the counts buffer's error
/// word, is an internal error and panics, with the error's text in the
/// message.
#[derive(Debug)]
pub struct MetalRenderer {
    _private: (),
}

impl MetalRenderer {
    /// A renderer on the system's default Metal device holding no
    /// rasters, every stage on the GPU, with the starting key capacity
    /// design/006 gives ("Capacity, overflow and bands"). `None` when
    /// there is no default device.
    pub fn new() -> Option<Self> {
        unimplemented!("s4-6")
    }
}

impl Renderer for MetalRenderer {
    /// `"metal"`.
    fn name(&self) -> &str {
        unimplemented!("s4-6")
    }

    /// Validates the fill as `validate_prepared_fill` does, then runs the
    /// rasterize stage (on the model when it is not selected, see
    /// [`testing::Stages`]) and places the raster's entry list, row table
    /// and header in the Metal raster pool.
    fn rasterize(&mut self, _fill: &PreparedFill) -> Result<RasterId, Error> {
        unimplemented!("s4-6")
    }

    /// Releases a held raster; its id becomes unknown.
    fn release(&mut self, _raster: RasterId) -> Result<(), Error> {
        unimplemented!("s4-6")
    }

    /// The raster value read back from the raster's entry list in the
    /// Metal raster pool.
    fn raster_value(&mut self, _raster: RasterId) -> Result<RasterValue, Error> {
        unimplemented!("s4-6")
    }

    /// Validates as `validate_render` does, then runs place, sort,
    /// segment and composite at tile size `tile` (each on the model when
    /// it is not selected), growing the key capacity or rendering in
    /// bands when a pass overflows, and copies the target buffer's pixels
    /// of D_T into `target`.
    ///
    /// # Panics
    ///
    /// On an internal error: a command buffer that does not complete, or
    /// a set error word.
    fn render(
        &mut self,
        _frame: &Frame,
        _tile: TileSize,
        _target: &mut Target,
    ) -> Result<(), Error> {
        unimplemented!("s4-6")
    }
}

/// Test seams: which stages run on the GPU, a forced key capacity, a
/// render that skips frame validation, and each stage run alone on
/// buffers the caller supplies. Not a stable interface; kept after S4 for
/// diagnosing a stage (design/006, "Feeding stages from the model during
/// bring-up").
///
/// Every buffer is in the format of `spinext_core::layout`, and every
/// stage function takes the arguments of the model's function for that
/// stage (in [`crate::model`]) and returns what it returns, so a test
/// compares the two directly.
pub mod testing {
    use spinext_core::layout::{PlaceItem, Segment, TileRange};
    use spinext_core::{Frame, Target, TileSize};

    use super::MetalRenderer;
    use crate::model::composite::CompositeInputs;
    use crate::model::place::{Damage, FrameTables, Placed};
    use crate::model::pool::PoolView;
    use crate::model::rasterize::RasterBuffers;

    /// Which stages run on the GPU: a suffix of the pipeline (design/006,
    /// "Feeding stages from the model during bring-up"). For the stages
    /// not selected the staged model writes their output into the same
    /// Metal buffers the GPU stages read.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Stages {
        /// Segment and composite (step s4-6).
        Composite,
        /// Sort, segment and composite (step s4-7).
        Sort,
        /// Place, sort, segment and composite (step s4-8).
        Place,
        /// Every stage, rasterize included (step s4-9): the default.
        All,
    }

    /// A forced key capacity, so that the grow and band paths run on
    /// ordinary scenes (design/006, "Capacity, overflow and bands").
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Capacity {
        /// The capacity of the next pass, in keys, at least 1.
        pub start: u32,
        /// The most it grows to, in place of 2^21, at least `start`. A
        /// frame whose keys exceed it renders in bands. Every tile of
        /// every frame rendered must have at most `max` keys, since a
        /// band holds at least one tile.
        pub max: u32,
    }

    /// What the capacity did over every render since the renderer was
    /// made or its capacity forced.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct PassLog {
        /// Render passes run: one per band, plus one per pass that
        /// overflowed.
        pub passes: u32,
        /// Passes that overflowed and made the capacity grow.
        pub grows: u32,
        /// Renders drawn in more than one band.
        pub banded_renders: u32,
    }

    /// Every output buffer of the rasterize stage for one fill.
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct RasterizeOutput {
        /// The piece buffer after emit, as `PIECE_KEY` words: the model's
        /// `rasterize::emit_pieces`.
        pub pieces: Vec<u64>,
        /// The pieces after the piece sort: `rasterize::sort_pieces`.
        pub sorted_pieces: Vec<u64>,
        /// The entry list, row table and header after reduce, with
        /// `entry_base` and `row_base` 0: `rasterize::reduce`.
        pub raster: RasterBuffers,
    }

    impl MetalRenderer {
        /// [`MetalRenderer::new`] with only `stages` on the GPU. `None`
        /// when there is no default device.
        pub fn with_stages(_stages: Stages) -> Option<Self> {
            unimplemented!("s4-6")
        }

        /// Forces the key capacity: the next pass holds `capacity.start`
        /// keys, an overflow doubles it up to `capacity.max`, and a frame
        /// that needs more renders in bands. Resets [`Self::pass_log`].
        pub fn force_capacity(&mut self, _capacity: Capacity) {
            unimplemented!("s4-8")
        }

        /// What the key capacity did since the renderer was made or its
        /// capacity last forced.
        pub fn pass_log(&self) -> PassLog {
            unimplemented!("s4-8")
        }

        /// Renders as `render` does but without `validate_render`, for
        /// frames built past validation (a chain of groups deeper than R7
        /// allows), and without panicking on the error word: returns the
        /// counts buffer's error word, non-zero when a kernel stopped on
        /// an internal error such as a push beyond `MAX_LEVELS` levels.
        /// Writes only pixels of D_T into `target`, whose values are
        /// unspecified when the error word is set; writes no byte outside
        /// the target buffer. Every raster the frame names must be held.
        pub fn render_unchecked(
            &mut self,
            _frame: &Frame,
            _tile: TileSize,
            _target: &mut Target,
        ) -> u32 {
            unimplemented!("s4-6")
        }

        /// The rasterize stage alone on the GPU: count, scan and emit the
        /// pieces of `segments`, sort them and reduce them under fill
        /// rule `rule` (`RULE_NON_ZERO` or `RULE_EVEN_ODD`). Holds no
        /// raster afterwards.
        pub fn run_rasterize(&mut self, _segments: &[Segment], _rule: u32) -> RasterizeOutput {
            unimplemented!("s4-9")
        }

        /// The place stage alone on the GPU, as the model's
        /// `place::place`: from the place items, frame tables, a raster
        /// pool and the damage, the keys and records written below
        /// `capacity` (the first min(total, capacity) of each) and the
        /// counts buffer (true total, error word 0, per-tile-row counts).
        pub fn run_place(
            &mut self,
            _items: &[PlaceItem],
            _tables: &FrameTables,
            _pool: &PoolView<'_>,
            _damage: &Damage,
            _tile: TileSize,
            _capacity: u32,
        ) -> Placed {
            unimplemented!("s4-8")
        }

        /// The sort stage alone on the GPU, as the model's
        /// `sort::sort_keys`: `keys` sorted stably on bits `KEY_SORT_LO`
        /// to 63 by `sort_indirect`, the count read on the GPU.
        pub fn run_sort(&mut self, _keys: &[u64]) -> Vec<u64> {
            unimplemented!("s4-7")
        }

        /// The segment kernel alone on the GPU, as the model's
        /// `sort::segment`: one range per tile of D_T's box, every range
        /// (0, 0) when `total` exceeds the keys given (an overflowed
        /// pass).
        pub fn run_segment(
            &mut self,
            _sorted: &[u64],
            _damage: &Damage,
            _total: u32,
        ) -> Vec<TileRange> {
            unimplemented!("s4-6")
        }

        /// The composite kernel alone on the GPU, as the model's
        /// `composite::composite` at `Rgba8`: `target` (W × H `RGBA8`
        /// words) is uploaded, composite writes the pixels of every
        /// damaged tile and no other, and the target buffer is read back
        /// into `target`; `counts` likewise, composite setting its error
        /// word on a push beyond `MAX_LEVELS`. Writes nothing when the
        /// count buffer's total exceeds the sorted keys given.
        pub fn run_composite(
            &mut self,
            _inputs: &CompositeInputs<'_>,
            _target: &mut [u32],
            _counts: &mut [u32],
        ) {
            unimplemented!("s4-6")
        }
    }
}
