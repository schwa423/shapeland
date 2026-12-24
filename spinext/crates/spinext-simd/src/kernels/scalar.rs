// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The scalar row kernels: the definition each vector form is tested
//! against, and the forms used on targets without vector forms or when
//! [`super::Kernels::Scalar`] is chosen.

use spinext_core::FillRule;

use super::{coverage, div255, scale, source_color, source_over};

/// R31 to R33 over one row of a raster tile: `cover` and `area` are the
/// row's raster value at consecutive columns, `carry` is the sum of the
/// covers of every column of the raster row left of the slice. Writes
/// each column's coverage into `out` and returns the carry past the
/// slice's last column.
pub(crate) fn coverage_row(
    cover: &[i32],
    area: &[i32],
    carry: i64,
    rule: FillRule,
    out: &mut [u8],
) -> i64 {
    debug_assert!(cover.len() == area.len() && area.len() == out.len());
    let mut left = carry;
    for ((&c, &a), o) in cover.iter().zip(area).zip(out.iter_mut()) {
        left += i64::from(c);
        // R31: V(i, j) = 64·Σ_{i' ≤ i} cover(i', j) − area(i, j).
        *o = coverage(64 * left - i64::from(a), rule);
    }
    left
}

/// R48: a group's factor f_g = div255(c_g·o_g) for each clip coverage in
/// `clip`, into `out`.
pub(crate) fn group_factor_row(clip: &[u8], o: u8, out: &mut [u8]) {
    debug_assert_eq!(clip.len(), out.len());
    for (f, &c) in out.iter_mut().zip(clip) {
        *f = div255(u32::from(c) * u32::from(o)) as u8;
    }
}

/// R38, R39, R40 step 2c over a row slice that one level receives in
/// full: composites the src of an instance with coverages `cov`, opacity
/// `o` and colour `color` onto `dst`. Pixels with coverage 0 are
/// skipped, which R41 allows (src is then (0, 0, 0, 0)).
pub(crate) fn blend_row(dst: &mut [[u8; 4]], cov: &[u8], o: u8, color: [u8; 4]) {
    debug_assert_eq!(dst.len(), cov.len());
    for (d, &c) in dst.iter_mut().zip(cov) {
        if c != 0 {
            *d = source_over(source_color(c, o, color), *d);
        }
    }
}

/// [`blend_row`] with a colour a pixel, `colors`.
pub(crate) fn blend_colors_row(dst: &mut [[u8; 4]], colors: &[[u8; 4]], cov: &[u8], o: u8) {
    debug_assert!(dst.len() == colors.len() && colors.len() == cov.len());
    for ((d, &p), &c) in dst.iter_mut().zip(colors).zip(cov) {
        if c != 0 {
            *d = source_over(source_color(c, o, p), *d);
        }
    }
}

/// R40 step 4 over a row slice with one factor per pixel: where the
/// group is isolated with a nonzero factor (0 < f < 255), composites t
/// scaled by f onto dst. Where f = 255 the group is passed through and
/// its buffer was never composited into; where f = 0 the scaled colour
/// is (0, 0, 0, 0) and leaves dst unchanged (R39, R4).
pub(crate) fn close_row(dst: &mut [[u8; 4]], t: &[[u8; 4]], f: &[u8]) {
    debug_assert!(dst.len() == t.len() && t.len() == f.len());
    for ((d, &t), &f) in dst.iter_mut().zip(t).zip(f) {
        if f != 0 && f != 255 {
            *d = source_over(scale(t, f), *d);
        }
    }
}

/// [`close_row`] with the same factor `f` at every pixel, 0 < f < 255.
pub(crate) fn close_row_uniform(dst: &mut [[u8; 4]], t: &[[u8; 4]], f: u8) {
    debug_assert_eq!(dst.len(), t.len());
    debug_assert!(f != 0 && f != 255);
    for (d, &t) in dst.iter_mut().zip(t) {
        *d = source_over(scale(t, f), *d);
    }
}
