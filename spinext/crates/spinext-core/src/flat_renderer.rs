// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! design/017 "The API": flattened paths kept by a renderer and
//! rasterized under a placement. A skeleton for step g1-t: the trait's
//! implementations are step g1's (`cpu`, `simd`) and g4's (`metal`).

use alloc::vec::Vec;

use crate::error::Error;
use crate::flat::{FlatPath, Placed};
use crate::frame::RasterId;
use crate::renderer::Renderer;

/// A renderer's handle for an uploaded flattened path; never reused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FlatId(pub u32);

/// A renderer that keeps flattened paths and rasterizes them under a
/// [`Placed`] (design/017 "The API").
pub trait FlatRenderer: Renderer {
    /// `validate_flat`, then a copy; never waits, never commits.
    fn upload_flat(&mut self, flat: &FlatPath) -> Result<FlatId, Error>;
    /// `validate_placed`, then as `rasterize` of
    /// `transform_flat(flat, placed)`.
    fn rasterize_placed(&mut self, flat: FlatId, placed: &Placed) -> Result<RasterId, Error>;
    /// Validates every pair first (none retained on failure), then
    /// one `rasterize_placed` per pair in order.
    fn rasterize_placed_all(&mut self, fills: &[(FlatId, Placed)]) -> Result<Vec<RasterId>, Error>;
    /// Forgets the handle; never waits, never commits.
    fn release_flat(&mut self, flat: FlatId) -> Result<(), Error>;
    /// design/017's `flat_bytes` (its meaning is not yet specified).
    fn flat_bytes(&self, flat: FlatId) -> Result<u64, Error>;
}
