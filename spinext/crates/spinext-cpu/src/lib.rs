// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `cpu`, Spinext's reference implementation of `spinext/SPEC.md`: a
//! scalar, single-threaded [`Renderer`] that the faster implementations
//! are compared against byte for byte.

use spinext_core::{Error, Frame, PreparedFill, RasterId, RasterValue, Renderer, Target, TileSize};

/// The `cpu` renderer. It rasterizes prepared fills (section 4), retains
/// their rasters, and composites frames (sections 5 to 7). Raster ids are
/// never reused within one renderer.
#[derive(Debug)]
pub struct CpuRenderer {
    _private: (),
}

impl CpuRenderer {
    /// A renderer holding no rasters.
    pub fn new() -> Self {
        unimplemented!("CpuRenderer::new")
    }
}

impl Default for CpuRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl Renderer for CpuRenderer {
    fn name(&self) -> &str {
        unimplemented!("CpuRenderer::name")
    }

    fn rasterize(&mut self, fill: &PreparedFill) -> Result<RasterId, Error> {
        let _ = fill;
        unimplemented!("CpuRenderer::rasterize")
    }

    fn release(&mut self, raster: RasterId) -> Result<(), Error> {
        let _ = raster;
        unimplemented!("CpuRenderer::release")
    }

    fn raster_value(&mut self, raster: RasterId) -> Result<RasterValue, Error> {
        let _ = raster;
        unimplemented!("CpuRenderer::raster_value")
    }

    fn render(&mut self, frame: &Frame, tile: TileSize, target: &mut Target) -> Result<(), Error> {
        let _ = (frame, tile, target);
        unimplemented!("CpuRenderer::render")
    }
}
