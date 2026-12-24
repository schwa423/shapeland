// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Shared definitions for every Spinext implementation.
//!
//! This crate holds the data of `spinext/SPEC.md` sections 1 and 2, the
//! limits of R7, the checks that need no rasterizing, the canonical raster
//! value of R29 and R30, the damage growth of R43, the shared
//! preparation function [`prepare()`] of SPEC section 3, which every
//! implementation calls rather than writing its own, and the [`Renderer`]
//! trait that the `cpu`, `simd` and `metal` implementations share so that
//! one conformance suite can test all of them.
//!
//! It contains no rasterizing or compositing code. It is `no_std` and
//! needs only `alloc`.

#![no_std]

extern crate alloc;

#[cfg(test)]
extern crate std;

pub mod color;
pub mod damage;
pub mod error;
pub mod flat;
pub mod flat_renderer;
mod float;
pub mod frame;
pub mod image;
pub mod latch;
pub mod layout;
pub mod limits;
pub mod path;
pub mod prepare;
pub mod prepared;
pub mod raster;
pub mod renderer;
pub mod target;
pub mod timeline;

pub use color::{Color, validate_color};
pub use damage::{TileSize, grow_damage, in_written_set};
pub use error::{ColorSite, Error, OutsideRefusal, PathGrammarError, Refusal};
pub use flat::{FlatPath, Placed, flatten, place, transform_flat, transform_point};
pub use frame::{
    Frame, Group, GroupClip, Instance, RasterId, Rect, SurfaceSize, validate_frame,
    validate_frame_with_images,
};
pub use image::{ImageDesc, ImageId, ImageKind, Paint, TexelRect};
pub use path::{Fill, FillRule, Path, PathCommand, Point, Transform, validate_path};
pub use prepare::{Preparer, prepare};
pub use prepared::{PreparedFill, Segment, validate_prepared_fill};
pub use raster::RasterValue;
pub use renderer::{
    Intermediates, RasterBytes, Renderer, validate_render, validate_render_with_images,
};
pub use target::Target;
pub use timeline::TimelineValue;
