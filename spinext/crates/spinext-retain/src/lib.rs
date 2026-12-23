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
//! [`RasterId`]: spinext_core::RasterId
//! [`Preparer`]: spinext_core::Preparer
//! [`Renderer::rasterize_all`]: spinext_core::Renderer::rasterize_all

mod hasher;
mod layer;

pub use hasher::{WordBuild, WordHasher};
pub use layer::SHARED_LEVEL;
pub use layer::{Committed, CommittedFlats, FlatRef, Flats, Layer, Make, Want};
