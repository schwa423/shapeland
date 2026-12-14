// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `simd`, Spinext's multithreaded, vectorized CPU implementation of
//! `spinext/SPEC.md`. Its output must equal `cpu`'s byte for byte at every
//! thread count and tile size (R46).
//!
//! Only the public surface exists so far; every method that would
//! rasterize or render panics as unimplemented.

use std::num::NonZeroUsize;

use spinext_core::{Error, Frame, PreparedFill, RasterId, RasterValue, Renderer, Target, TileSize};

/// The panic message of every method not yet implemented.
const NOT_YET: &str = "simd: not implemented until step s3-2";

/// The `simd` renderer: rasterizes prepared fills, retains their rasters
/// and composites frames, with its work spread over a fixed number of
/// worker threads.
#[derive(Debug)]
pub struct SimdRenderer {
    /// The number of worker threads, at least 1.
    threads: usize,
}

impl SimdRenderer {
    /// A renderer holding no rasters, with as many worker threads as the
    /// machine offers ([`std::thread::available_parallelism`], or 1 when
    /// that is unknown).
    pub fn new() -> Self {
        let n = std::thread::available_parallelism().map_or(1, NonZeroUsize::get);
        Self::with_threads(n)
    }

    /// A renderer holding no rasters, with exactly `n` worker threads.
    /// With `n` = 1 all work runs on the calling thread.
    ///
    /// # Panics
    ///
    /// If `n` is 0.
    pub fn with_threads(n: usize) -> Self {
        assert!(
            n >= 1,
            "SimdRenderer::with_threads: n must be at least 1, got {n}"
        );
        Self { threads: n }
    }

    /// The number of worker threads.
    pub fn threads(&self) -> usize {
        self.threads
    }
}

impl Default for SimdRenderer {
    /// [`SimdRenderer::new`].
    fn default() -> Self {
        Self::new()
    }
}

impl Renderer for SimdRenderer {
    fn name(&self) -> &str {
        "simd"
    }

    fn rasterize(&mut self, _fill: &PreparedFill) -> Result<RasterId, Error> {
        unimplemented!("{NOT_YET}")
    }

    fn release(&mut self, _raster: RasterId) -> Result<(), Error> {
        unimplemented!("{NOT_YET}")
    }

    fn raster_value(&mut self, _raster: RasterId) -> Result<RasterValue, Error> {
        unimplemented!("{NOT_YET}")
    }

    fn render(
        &mut self,
        _frame: &Frame,
        _tile: TileSize,
        _target: &mut Target,
    ) -> Result<(), Error> {
        unimplemented!("{NOT_YET}")
    }
}
