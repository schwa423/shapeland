// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The shared preparation function of `SPEC.md` section 3, which every
//! implementation calls rather than writing its own.

use crate::error::Error;
use crate::path::Fill;
use crate::prepared::PreparedFill;

/// Prepares a fill (section 3): turns its path into the directed integer
/// line segments that rasterization consumes, with the fill's rule.
///
/// - R9: the path's command sequence must be well formed, as
///   [`crate::validate_path`] checks; otherwise [`Error::PathGrammar`].
/// - R17: the transform's entries must be finite, else
///   [`Error::NonFiniteTransform`]; every transformed control point must
///   be finite with |32·x|, |32·y| ≤ 2^20, else
///   [`Error::ControlPointOutOfRange`] naming its command.
/// - R18: every point of the path is transformed, each sum and product
///   in f64 in the order the rule writes them.
/// - R19: quadratic and cubic curves are flattened after transforming,
///   with the segment count of Wang's formula at tolerance 1/16 pixel,
///   evaluated as the rule writes it.
/// - R20: every vertex is rounded exactly to the subpixel grid (ties
///   toward +∞) and must satisfy |X|, |Y| ≤ 2^20, else
///   [`Error::PreparedVertexOutOfRange`]; each subpath becomes a closed
///   polygon, closing segment included, with zero-length segments
///   dropped.
/// - R21: the result holds the segments of all subpaths, in no meaningful
///   order, at most 2^20 of them, else [`Error::TooManySegments`].
/// - R22: an empty path, a single-vertex subpath, and a subpath whose
///   vertices round to one point give no segments; a singular transform
///   is allowed.
///
/// It uses only correctly rounded IEEE 754 binary64 arithmetic with no
/// fused multiply-add, so it gives identical results on every platform.
pub fn prepare(fill: &Fill) -> Result<PreparedFill, Error> {
    let _ = fill;
    unimplemented!("shared preparation (SPEC section 3)")
}
