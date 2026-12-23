// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Spinext's Metal renderer (design/006, restructured by design/007 and
//! design/008): [`renderer::MetalRenderer`], its kernels, and the staged
//! model they are checked against.
//!
//! On every host: [`msl`], the MSL declarations generated from
//! `spinext_core::layout` and the constants shared by kernels and Rust,
//! and [`model`], the staged model. On macOS: [`metal`], the helpers its
//! kernels and GPU tests use, and [`renderer`], the Metal renderer and its
//! test seams.
//!
//! # Stages
//!
//! In data-flow order, each with its input and output buffers, its Rust
//! module, its kernel source and its model module. design/006's section
//! titles number the stages from composite ("Stage 1") back to rasterize
//! ("Stage 4"), the order the design ported them in.
//!
//! 1. **Rasterize**, once per new fill: a fill's segments and its cell
//!    runs to an entry list, a row table and a raster header in the
//!    pool. `batch` (a flush's chains) and `raster` (a fill rasterized
//!    alone or in chunks); `rasterize.metal`; [`model::rasterize`],
//!    [`model::batch`], [`model::pool`].
//! 2. **Place**, per render: the frame tables (instances, groups), the
//!    place items, the pool's rasters and the damage bitmask to keys,
//!    records and the counts buffer (the key total and per-row counts).
//!    `kernels`; `place.metal`; [`model::place`], [`model::packed`],
//!    [`model::solid`].
//! 3. **Sort**: the keys and their total to sorted keys, on the bits the
//!    frame uses. `spinext-sort`'s `MetalSorter`; [`model::sort`].
//! 4. **Segment**: the sorted keys to each damaged tile's range of keys.
//!    `kernels`; `composite.metal`; [`model::sort`].
//! 5. **Composite**: the sorted keys, ranges, records, rasters and frame
//!    tables to the target's pixels of the damage. `kernels`;
//!    `composite.metal`; [`model::composite`].
//!
//! Place and rasterize share one block scan (`scan.metal`).
//!
//! # Terms
//!
//! - **Pool**: the rasters' entries, row words and headers in persistent
//!   GPU buffers, a header per slot; rasterize writes at its end, and a
//!   compaction moves the held rasters to the front.
//! - **Image pool**: the images' texels in one GPU buffer, written by the
//!   CPU in place, by an upload dispatch at the head of a command buffer
//!   that names the image, or by a render into the image (`images`,
//!   design/024).
//! - **Queue and flush**: a fill is queued when it is given and
//!   rasterized at the next flush (made by a render, `raster_value()`
//!   or an explicit `flush()`; a `release()` drops it), which cuts the
//!   queue into **chains**, each one rasterize stage over several fills.
//! - **Cell run**: up to `ITEM_CELLS` cells of one segment along its
//!   major axis, the unit of work of one count or emit thread
//!   (`spinext_core::layout::BatchItem`, design/008's "item").
//! - **Band**: a range of tile rows rendered as its own pass when a
//!   frame's candidates exceed what one pass holds ([`model::band`]).
//! - **Packed frame key**: a pass's keys hold only the bits its damage
//!   box, instance count and clip groups need, and the sort runs on
//!   those bits ([`model::packed`]).
//! - **Solid mark**: place marks a record whose key covers its tile
//!   fully and opaquely, and segment moves the tile's range start up to
//!   it, so composite skips the keys it hides ([`model::solid`]).
//! - **Frame slot**: one of the sets of buffers the CPU writes for a
//!   render, so that a render may be encoded while the one before it
//!   still runs.
//!
//! # Why a staged model
//!
//! The model writes, at every stage boundary, exactly the bytes the
//! kernels must write, in plain Rust on every host. Each GPU stage is
//! checked against the model's buffer for that stage, so a difference
//! names the stage that made it; the renderer can also run the stages
//! not yet selected on the model ([`renderer::testing`]).

mod batch_hooks;
mod frame_hooks;
mod image_hooks;
pub mod model;
pub mod msl;
#[doc(hidden)]
pub mod xform_hooks;

#[cfg(target_os = "macos")]
mod batch;
#[cfg(target_os = "macos")]
mod flat;
#[cfg(target_os = "macos")]
pub mod images;
#[cfg(target_os = "macos")]
mod kernels;
#[cfg(target_os = "macos")]
pub mod metal;
#[cfg(target_os = "macos")]
mod raster;
#[cfg(target_os = "macos")]
pub mod renderer;
