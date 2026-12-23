// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Test oracles and the conformance suite for Spinext.
//!
//! [`exact_area`] depends on no renderer; it is ground truth that
//! renderers are checked against. [`corpus`] loads resvg's SVG test suite
//! as renderer-neutral scenes and renders resvg's own reference images.
//! [`conformance`] is the suite every implementation must pass, with
//! expected data from [`fixtures`]. [`compare`] compares rendered targets
//! exactly or against a reference renderer.
//!
//! [`scene`] describes scenes independently of any renderer, naming fills
//! where frames name rasters; [`generate`] makes seeded fills, frames and
//! frame sequences; [`play`] renders a sequence with or without raster
//! reuse and with full or minimal damage. [`image_scene`] describes
//! scenes with images and paints.
//!
//! [`multiapp`] makes plausible desktop content (a system UI, a launcher
//! and app windows with text) and sequences of typical interactions on
//! it; [`workload`] classifies what changes from frame to frame.
//!
//! [`goldens`] holds `cpu`'s frozen whole-frame output and the check
//! that compares an implementation with it.
//!
//! [`rng`] is the seeded random source every generator uses, and
//! [`hash`] the FNV-1a hash the goldens and the multi-app keys use.
//!
//! Implementation crates may depend on this crate only as a
//! dev-dependency: it pulls in `usvg` and `resvg`, which are for tests and
//! baselines only and must not reach an implementation.

pub mod compare;
pub mod conformance;
pub mod corpus;
pub mod exact_area;
pub mod fixtures;
pub mod flat;
pub mod flat_checked;
pub mod flat_reference;
pub mod flat_renderer;
pub mod generate;
pub mod goldens;
pub mod hash;
pub mod image_scene;
pub mod intermediates;
pub mod multiapp;
pub mod play;
pub mod prepare_reference;
pub mod rng;
pub mod scene;
pub mod textpage;
pub mod workload;

pub use prepare_reference::prepare_reference;
use spinext_core::{Error, Fill, PreparedFill};

/// A preparation function under test (section 3). Implementations pass
/// `spinext-core`'s shared preparation function; the parameter exists so
/// that the conformance suite can also run against deliberately wrong
/// fakes.
pub type PrepareFn = fn(&Fill) -> Result<PreparedFill, Error>;
