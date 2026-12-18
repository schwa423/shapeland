// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Spinext's retention layer, rasters only (design/015).
//!
//! A [`Layer`] maps a caller's key to a renderer-issued [`RasterId`]. A
//! frame is built by requests, one per key it needs: a hit returns the
//! held raster's [`Want`] without preparing anything; a miss lends the
//! layer's [`Preparer`] to the caller's closure, which prepares the fill.
//! [`Layer::commit`] rasterizes the frame's misses in one
//! [`Renderer::rasterize_all`] and retires every held raster the frame did
//! not request. A retiree is tagged with the value of the last render
//! issued ([`Layer::issued`]) and released by [`Layer::release_due`] once
//! the renderer has completed that value.
//!
//! The contract on keys: equal keys give bit-identical prepared fills.
//! The layer keeps no budget; [`Layer::bytes_held`] reports.
//!
//! This is the skeleton of step rl1-t: the public items with their
//! signatures; step rl1 supplies the bodies.

use std::hash::{BuildHasher, Hash};
use std::marker::PhantomData;

use spinext_core::{
    Error, Intermediates, PreparedFill, Preparer, RasterBytes, RasterId, Renderer, TimelineValue,
};

/// A request's result: the index of its key in the frame's list of
/// distinct keys, resolved to a [`RasterId`] at [`Layer::commit`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Want(u32);

/// What [`Layer::commit`] returns for the frame it ends.
pub struct Committed<V> {
    /// Each want's raster and the caller's value, in want order.
    pub rasters: Vec<(RasterId, V)>,
    /// Misses prepared and rasterized; their segments.
    pub prepared: usize,
    /// The segments of the fills prepared for the misses.
    pub segments: usize,
}

/// The retention layer: a map from the caller's key `K` to a held raster
/// and the caller's per-raster value `V`, hashed by `S`; the frame being
/// built (its distinct keys and its misses); the retirees with their
/// tags; and the [`Preparer`] lent to miss closures.
pub struct Layer<K, V = (), S = WordBuild> {
    // Step rl1 replaces this with the map, the frame list, the misses,
    // the retirees and the `Preparer`.
    _state: PhantomData<(K, V, S)>,
}

#[allow(clippy::new_without_default, clippy::len_without_is_empty)]
impl<K: Copy + Eq + Hash, V: Copy, S: BuildHasher + Default> Layer<K, V, S> {
    /// An empty layer.
    pub fn new() -> Self {
        unimplemented!()
    }

    /// A hit returns its want without calling `make`; a miss calls it
    /// once. A key requested twice in a frame is one want. On `Err`
    /// every request of the frame is dropped.
    pub fn request<E>(
        &mut self,
        key: K,
        make: impl FnOnce(&mut Preparer) -> Result<(PreparedFill, V), E>,
    ) -> Result<Want, E> {
        let _ = (key, make);
        unimplemented!()
    }

    /// One `rasterize_all` of the misses in request order, then every
    /// held key not requested is retired, tagged with the last value
    /// given to `issued`. On `Err` nothing is rasterized, retired or
    /// kept: the layer is as before the frame's first request.
    pub fn commit<R: Renderer + ?Sized>(&mut self, r: &mut R) -> Result<Committed<V>, Error> {
        let _ = r;
        unimplemented!()
    }

    /// Drops the frame's requests (a frame abandoned before commit).
    pub fn abandon(&mut self) {
        unimplemented!()
    }

    /// The value of the render that names the frame just committed.
    pub fn issued(&mut self, value: TimelineValue) {
        let _ = value;
        unimplemented!()
    }

    /// The retirees, for a caller that releases them itself.
    pub fn take_retired(&mut self) -> Vec<RasterId> {
        unimplemented!()
    }

    /// Releases every retiree whose tag is complete; never waits.
    pub fn release_due<R: Intermediates + ?Sized>(&mut self, r: &mut R) -> Result<usize, Error> {
        let _ = r;
        unimplemented!()
    }

    /// Empties the layer, returning every raster held or retired.
    pub fn take_all(&mut self) -> Vec<RasterId> {
        unimplemented!()
    }

    /// Empties the layer without releasing (its renderer was dropped).
    pub fn forget_all(&mut self) {
        unimplemented!()
    }

    /// The number of rasters held (not counting retirees).
    pub fn len(&self) -> usize {
        unimplemented!()
    }

    /// The sum of `bytes` over the rasters held, and whether exact.
    pub fn bytes_held<R: Intermediates + ?Sized>(&self, r: &R) -> Result<RasterBytes, Error> {
        let _ = r;
        unimplemented!()
    }
}

/// The hasher builder of the layer's map: the word hasher moved from the
/// demo (`demo/frame.rs`), FxHash's word step with a final rotate. No
/// defence against chosen keys.
#[derive(Clone, Copy, Debug, Default)]
pub struct WordBuild;

impl BuildHasher for WordBuild {
    // Step rl1 replaces this with the word hasher.
    type Hasher = std::collections::hash_map::DefaultHasher;

    fn build_hasher(&self) -> Self::Hasher {
        unimplemented!()
    }
}
