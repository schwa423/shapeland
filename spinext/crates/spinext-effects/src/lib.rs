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
//!
//! What a frame costs (design/035) is told in the records of
//! `shapeland-effects`. Before it is made: the entries of [`Blurs`] and
//! [`Backdrops`] hold each node's charge, and `decide` lists what is not
//! drawn. When it is made: [`BlurFrame::work`] and [`BackdropFrame::work`].
//! Once the GPU has finished it: `MetalPasses::take_costs`, for a frame that
//! was asked for by `MetalPasses::start_frame` and ended by
//! `MetalPasses::end_frame`, or given up on an error; on the CPU there are
//! no times (`Times::Unavailable`). Work and times are for the root session,
//! which `shapeland_effects::tell` sees to.

mod backdrop;
mod blurs;
mod costs;
pub mod coverage;
mod cpu;
mod geometry;
#[cfg(target_os = "macos")]
mod gpu;
mod passes;

pub use backdrop::{BackdropFrame, BackdropNode, BackdropRegion, Backdrops, Beneath};
pub use blurs::{BlurFrame, BlurNode, Blurs, Content, Held, HeldImage, Made};
#[cfg(target_os = "macos")]
pub use costs::CostError;
pub use cpu::{CpuPasses, OnCpu};
pub use geometry::MOST_REACH;
#[cfg(target_os = "macos")]
pub use gpu::{MetalPasses, OnMetal, PassKind, PassTime};
pub use passes::{BlurJob, CopyJob, FRAGMENT_TILE, PassLog, Passes, ShadowJob};
