// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! design/017 "The API": flattened paths kept by a renderer and
//! rasterized under a placement. A skeleton for step g1-t: the trait's
//! implementations are step g1's (`cpu`, `simd`) and g4's (`metal`).

use alloc::collections::BTreeMap;
use alloc::vec::Vec;

use crate::error::Error;
use crate::flat::{FlatFigures, FlatPath, Placed};
use crate::frame::RasterId;
use crate::renderer::Renderer;

/// A renderer's handle for an uploaded flattened path: issued 0, 1, 2,
/// ... per renderer; never reused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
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
    /// The arena's bytes for `flat`: 8·n + 4·subpaths, on every renderer.
    fn flat_bytes(&self, flat: FlatId) -> Result<u64, Error>;
}

/// `cpu`'s and `simd`'s uploads (design/017 "The API"): `upload` is
/// `validate_flat` and a clone, with ids in order and
/// [`Error::FlatIdsExhausted`] once id `u32::MAX` would be issued; `get`,
/// `release` and `bytes` return [`Error::UnknownFlat`] for an id not
/// held. A skeleton for step g1-t; step g1 implements it.
#[derive(Default)]
pub struct FlatStore {
    /// The paths held, with their figures.
    paths: BTreeMap<FlatId, (FlatPath, FlatFigures)>,
    /// The next id to issue.
    next: u32,
}

#[allow(clippy::len_without_is_empty)]
impl FlatStore {
    /// An empty store whose first id is 0.
    pub fn new() -> Self {
        unimplemented!("design/017 step g1: FlatStore::new")
    }

    /// An empty store whose first id is `next`, for the exhaustion test.
    pub fn starting_at(next: u32) -> Self {
        let _ = next;
        unimplemented!("design/017 step g1: FlatStore::starting_at")
    }

    /// `validate_flat`, then a clone under the next id.
    pub fn upload(&mut self, f: &FlatPath) -> Result<FlatId, Error> {
        let _ = (f, &self.paths, self.next);
        unimplemented!("design/017 step g1: FlatStore::upload")
    }

    /// The path held under `id` and its figures.
    pub fn get(&self, id: FlatId) -> Result<(&FlatPath, &FlatFigures), Error> {
        let _ = id;
        unimplemented!("design/017 step g1: FlatStore::get")
    }

    /// Forgets `id`.
    pub fn release(&mut self, id: FlatId) -> Result<(), Error> {
        let _ = id;
        unimplemented!("design/017 step g1: FlatStore::release")
    }

    /// `flat_bytes` of `id`: 8·n + 4·subpaths.
    pub fn bytes(&self, id: FlatId) -> Result<u64, Error> {
        let _ = id;
        unimplemented!("design/017 step g1: FlatStore::bytes")
    }

    /// The paths held.
    pub fn len(&self) -> usize {
        unimplemented!("design/017 step g1: FlatStore::len")
    }
}
