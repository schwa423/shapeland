// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The second preparation, R19b (design/016): a path flattened once per
//! level ([`flatten`]) and placed under any transform ([`place`]), with
//! the exact per-point transform ([`transform_point`],
//! [`transform_flat`]).
//!
//! Skeleton only (step p3-t1): the public signatures of design/016's API
//! section, so that the tests compile. The bodies are written by steps
//! p3-1 (`flatten`) and p3-2 (`place`, `transform_point`,
//! `transform_flat`).

use alloc::vec::Vec;

use crate::error::Error;
use crate::path::{FillRule, Path, Transform};
use crate::prepared::PreparedFill;

/// A path flattened at a level (R19b F1 to F6). Immutable.
#[derive(Clone, Debug, PartialEq)]
pub struct FlatPath {
    /// The fill rule.
    pub rule: FillRule,
    /// The level s.
    pub level: f64,
    /// x_min, x_max, y_min, y_max (F3).
    pub bbox: [f64; 4],
    /// o (F4).
    pub origin: [f64; 2],
    /// h (F4).
    pub half_extent: f64,
    /// e (F5).
    pub exp: i32,
    /// Q_x, Q_y (F6).
    pub q_max: [u32; 2],
    /// The stored points, subpaths in order.
    pub points: Vec<[i32; 2]>,
    /// One past each subpath's last point.
    pub subpath_ends: Vec<u32>,
}

/// A flattened path's integers under one placement (G5); k is 39.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placed {
    /// A00, A01, A10, A11.
    pub a: [i64; 4],
    /// C_x, C_y.
    pub c: [i64; 2],
}

/// Flattens a path at level `level` (R19b F1 to F6).
pub fn flatten(path: &Path, rule: FillRule, level: f64) -> Result<FlatPath, Error> {
    let _ = (path, rule, level);
    unimplemented!("p3-1: flatten")
}

/// Places a flattened path under (M, t) (R19b G1 to G7).
pub fn place(flat: &FlatPath, m: Transform, t: [f64; 2]) -> Result<Placed, Error> {
    let _ = (flat, m, t);
    unimplemented!("p3-2: place")
}

/// The vertex of one stored point under a placed fill (R19b's vertex
/// rule).
pub fn transform_point(p: &Placed, q: [i32; 2]) -> [i32; 2] {
    let _ = (p, q);
    unimplemented!("p3-2: transform_point")
}

/// The prepared fill of a flattened path under a placed fill.
pub fn transform_flat(flat: &FlatPath, p: &Placed) -> PreparedFill {
    let _ = (flat, p);
    unimplemented!("p3-2: transform_flat")
}
