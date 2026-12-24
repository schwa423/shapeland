// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! design/017 "The API": flattened paths kept by a renderer and
//! rasterized under a placement. `cpu` and `simd` implement the trait
//! over a [`FlatStore`]; `metal` keeps its own arena (design/017 step g4).

use alloc::collections::BTreeMap;
use alloc::vec::Vec;

use crate::error::Error;
use crate::flat::{CheckedFlat, CheckedPlaced, FlatFigures, FlatPath, Placed, validate_flat};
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

    /// design/018 section 3: the upload of a path validated in its
    /// [`CheckedFlat`]. By default `upload_flat` of its path, which
    /// validates it again.
    fn upload_checked(&mut self, flat: &CheckedFlat) -> Result<FlatId, Error> {
        self.upload_flat(flat.path())
    }

    /// design/018 section 3: `rasterize_placed_all` of placements
    /// [`CheckedPlaced::new`] validated. By default `rasterize_placed_all`
    /// of their placements, which validates them again against the
    /// figures the renderer holds.
    fn rasterize_checked_all(
        &mut self,
        fills: &[(FlatId, CheckedPlaced)],
    ) -> Result<Vec<RasterId>, Error> {
        let v: Vec<(FlatId, Placed)> = fills.iter().map(|(i, c)| (*i, c.placed())).collect();
        self.rasterize_placed_all(&v)
    }
}

/// `cpu`'s and `simd`'s uploads (design/017 "The API"): `upload` is
/// `validate_flat` and a clone, with ids in order and
/// [`Error::FlatIdsExhausted`] once id `u32::MAX` would be issued; `get`,
/// `release` and `bytes` return [`Error::UnknownFlat`] for an id not
/// held. It neither grows a buffer nor compacts.
#[derive(Debug, Default)]
pub struct FlatStore {
    /// The paths held, with their figures.
    paths: BTreeMap<FlatId, (FlatPath, FlatFigures)>,
    /// The next id to issue. Ids are issued in increasing order, so a
    /// released id is never issued again.
    next: u32,
}

#[allow(clippy::len_without_is_empty)]
impl FlatStore {
    /// An empty store whose first id is 0.
    pub fn new() -> Self {
        Self::default()
    }

    /// An empty store whose first id is `next`, for the exhaustion test.
    pub fn starting_at(next: u32) -> Self {
        Self {
            paths: BTreeMap::new(),
            next,
        }
    }

    /// `validate_flat`, then a clone under the next id. A path that fails
    /// is [`Error::InvalidFlatPath`]; once the next id would be
    /// `u32::MAX`, [`Error::FlatIdsExhausted`]. Neither failure holds
    /// anything or uses an id.
    pub fn upload(&mut self, f: &FlatPath) -> Result<FlatId, Error> {
        let figures = validate_flat(f)?;
        if self.next == u32::MAX {
            return Err(Error::FlatIdsExhausted);
        }
        let id = FlatId(self.next);
        self.next += 1;
        self.paths.insert(id, (f.clone(), figures));
        Ok(id)
    }

    /// The path held under `id` and its figures.
    pub fn get(&self, id: FlatId) -> Result<(&FlatPath, &FlatFigures), Error> {
        self.paths
            .get(&id)
            .map(|(path, figures)| (path, figures))
            .ok_or(Error::UnknownFlat(id))
    }

    /// Forgets `id`.
    pub fn release(&mut self, id: FlatId) -> Result<(), Error> {
        self.paths
            .remove(&id)
            .map(|_| ())
            .ok_or(Error::UnknownFlat(id))
    }

    /// `flat_bytes` of `id`: 8·n + 4·subpaths, the arena's words for the
    /// path's kept points and subpath ends.
    pub fn bytes(&self, id: FlatId) -> Result<u64, Error> {
        let (_, f) = self.get(id)?;
        Ok(8 * u64::from(f.segments) + 4 * u64::from(f.subpaths))
    }

    /// The paths held.
    pub fn len(&self) -> usize {
        self.paths.len()
    }
}
