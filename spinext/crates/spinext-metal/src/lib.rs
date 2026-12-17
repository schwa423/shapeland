// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Spinext's Metal implementation (design/006).
//!
//! On every host: [`msl`], the MSL declarations generated from
//! `spinext_core::layout`, and [`model`], the staged model. On macOS:
//! [`metal`], the helpers its kernels and GPU tests use, and [`renderer`],
//! the Metal renderer and its test seams.

mod batch_hooks;
mod frame_hooks;
pub mod model;
pub mod msl;

#[cfg(target_os = "macos")]
mod batch;
#[cfg(target_os = "macos")]
mod kernels;
#[cfg(target_os = "macos")]
pub mod metal;
#[cfg(target_os = "macos")]
mod raster;
#[cfg(target_os = "macos")]
pub mod renderer;
