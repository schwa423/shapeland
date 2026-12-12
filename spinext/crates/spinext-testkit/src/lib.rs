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

pub mod compare;
pub mod conformance;
pub mod corpus;
pub mod exact_area;
pub mod fixtures;
