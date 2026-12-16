// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Spinext's Metal implementation (design/006).
//!
//! On every host: [`msl`], the MSL declarations generated from
//! `spinext_core::layout`. On macOS: [`metal`], the helpers its kernels
//! and GPU tests use. There is no renderer yet.

pub mod model;
pub mod msl;

#[cfg(target_os = "macos")]
pub mod metal;
