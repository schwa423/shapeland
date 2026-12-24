// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Effects computed around a Spinext renderer (design/022, step e6).
//! Prototype-only: nothing here belongs to the core-portable subset, and no
//! renderer knows of it.
//!
//! - [`Passes`]: what an effect asks for, on images of one renderer: a
//!   render of a fragment, a blur, the coverage of soft shadows.
//! - [`CpuPasses`]: the passes in plain Rust, for a renderer without a GPU
//!   (`cpu`, `simd`). It is the reference of the others.
//! - `MetalPasses` (macOS): the passes on the queue of a `MetalRenderer`,
//!   by its `image_pass` and `render_to_image` (design/024).
//! - [`coverage`]: the closed form of a soft shadow, which both evaluate.
//! - [`Blurs`]: the effect `Blur` with two kept levels. Which blurs are
//!   drawn, what is kept of them and what they damage is
//!   `shapeland-effects`'; here are the images.
//! - [`Backdrops`]: the effect `BackdropBlur` (step e8), by the same passes.

mod backdrop;
mod blurs;
pub mod coverage;
mod cpu;
mod geometry;
#[cfg(target_os = "macos")]
mod gpu;
mod passes;

pub use backdrop::{BackdropFrame, BackdropNode, BackdropRegion, Backdrops, Beneath};
pub use blurs::{BlurFrame, BlurNode, Blurs, Content, Held, HeldImage, Made};
pub use cpu::{CpuPasses, OnCpu};
pub use geometry::MOST_REACH;
#[cfg(target_os = "macos")]
pub use gpu::{MetalPasses, OnMetal, PassKind, PassTime};
pub use passes::{BlurJob, CopyJob, FRAGMENT_TILE, PassLog, Passes, ShadowJob};
