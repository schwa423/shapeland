// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Renderer abstraction: vello_hybrid (vendored, with the damage-rects PR
//! stack) behind a narrow trait.
//!
//! Boundary rules (CLAUDE.md): this is the *only* crate that may depend on
//! Vello/wgpu types; nothing renderer-specific may leak out. The trait
//! contract is consume-hints, "backend leaves the target containing the
//! result"; see `design/002-rendering-harness.md`. Forma must remain a
//! plausible drop-in behind this boundary, unmodified.
//!
//! The pieces:
//!
//! - [`SceneSpec`]: the renderer-agnostic display list (M1-minimal), and
//!   [`Scene`], the same with images among its items ([`ImageItem`]).
//! - [`ImageSupport`]: what a renderer says it can do with an image; the
//!   engine refuses anything beyond it before the renderer sees it.
//! - [`Renderer`]: the narrow seam; [`RenderTarget`] is its opaque target.
//! - [`Engine`]: owns [`Gpu`], the A/B images, and a renderer; executes the
//!   frameloop's pixel operations and presents via [`PresentSurface`].
//! - [`pixels_match`] and friends: readback, byte-exact compare, PNG dumps.

#![forbid(unsafe_code)]

pub use shapeland_damage as damage;
pub use shapeland_frameloop as frameloop;

mod engine;
mod gpu;
mod images;
mod pixels;
mod renderer;
mod scene;
mod scene_image;

#[cfg(test)]
mod image_tests;

pub use engine::{Counters, Engine};
pub use gpu::{Gpu, GpuError, PresentSurface};
pub use pixels::{Pixels, PixelsMismatch, pixels_match, read_png, write_png};
pub use renderer::{RenderTarget, Renderer};
pub use scene::{Color, Item, Scene, SceneItem, SceneSpec, Shape};
pub use scene_image::{
    ImageDesc, ImageError, ImageItem, ImageKind, ImageSupport, MAX_IMAGE_M, MAX_IMAGE_ORIGIN,
    MAX_IMAGE_SIDE, MAX_IMAGE_TEXELS, Refusal, SceneError, SceneImageId, TexelRect,
};
