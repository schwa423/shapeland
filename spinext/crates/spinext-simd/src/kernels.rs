// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The per-pixel kernels: integer arithmetic of SPEC sections 1, 5 and 6,
//! each over a slice of pixels of any length: the coverage kernel over one
//! raster tile row, the compositing kernels over spans of region rows or
//! over whole region buffers, so the vector forms must handle any length.
//! Each row kernel has a scalar form (`scalar`), the definition, and a
//! vector form; [`Kernels`] chooses between them. The vector forms of the
//! compositing kernels use intrinsics (`neon` on AArch64, `sse2` on
//! x86-64); that of the coverage kernel is portable code the compiler
//! vectorizes.
//!
//! The kernels' preconditions (equal slice lengths, and 0 < f < 255 for
//! `close_row_uniform`) are checked only in debug builds: no memory
//! safety depends on them, since every load and store is on a whole
//! chunk, and a call that broke one in a release build would composite
//! wrong pixels without a panic.

use spinext_core::FillRule;

mod scalar;

#[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
mod neon;
#[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
use neon as vector;

#[cfg(all(target_arch = "x86_64", target_feature = "sse2"))]
mod sse2;
#[cfg(all(target_arch = "x86_64", target_feature = "sse2"))]
use sse2 as vector;

#[cfg(not(any(
    all(target_arch = "aarch64", target_feature = "neon"),
    all(target_arch = "x86_64", target_feature = "sse2"),
)))]
use scalar as vector;

/// R4: div255(v), the integer nearest to v / 255, by the formula R4
/// allows for 0 ≤ v ≤ 65025.
#[inline]
pub(crate) fn div255(v: u32) -> u32 {
    debug_assert!(v <= 65025);
    (v + 128 + ((v + 128) >> 8)) >> 8
}

/// R32, R33: the coverage 0..=255 of a pixel with accumulated value `v`
/// under `rule`.
#[inline]
pub(crate) fn coverage(v: i64, rule: FillRule) -> u8 {
    let v = match rule {
        // R32: v = min(|V|, 2048).
        FillRule::NonZero => v.unsigned_abs().min(2048),
        // R33: v = |V| mod 4096; if v > 2048 then v = 4096 − v.
        FillRule::EvenOdd => {
            let m = v.unsigned_abs() % 4096;
            if m > 2048 { 4096 - m } else { m }
        }
    };
    // ⌊(255·v + 1024) / 2048⌋ with v ≤ 2048, so at most 255.
    ((255 * v + 1024) / 2048) as u8
}

/// R38: the source colour of an instance with coverage `cov`, opacity
/// `o` and colour `color`.
#[inline]
pub(crate) fn source_color(cov: u8, o: u8, color: [u8; 4]) -> [u8; 4] {
    // R38: s = div255(cov·o).
    let s = div255(u32::from(cov) * u32::from(o));
    // R38: src = (div255(r·s), div255(g·s), div255(b·s), div255(a·s)).
    color.map(|c| div255(u32::from(c) * s) as u8)
}

/// R39: src composited onto dst, per channel
/// out_c = src_c + div255(dst_c·(255 − src_a)).
#[inline]
pub(crate) fn source_over(src: [u8; 4], dst: [u8; 4]) -> [u8; 4] {
    let inv = 255 - u32::from(src[3]);
    std::array::from_fn(|c| (u32::from(src[c]) + div255(u32::from(dst[c]) * inv)) as u8)
}

/// R40 step 4: t' = (div255(t_r·f), div255(t_g·f), div255(t_b·f),
/// div255(t_a·f)).
#[inline]
pub(crate) fn scale(t: [u8; 4], f: u8) -> [u8; 4] {
    t.map(|c| div255(u32::from(c) * u32::from(f)) as u8)
}

/// Which forms of the row kernels a renderer runs. Both give the same
/// bytes for every input; the choice changes only speed. It exists to
/// measure the vector forms' gain and to check them against their
/// definitions, the scalar forms; [`crate::SimdRenderer::with_threads`],
/// which runs the default, is the production constructor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Kernels {
    /// The scalar forms, on every target: one pixel at a time.
    Scalar,
    /// The vector forms: NEON intrinsics on AArch64 and SSE2 intrinsics
    /// on x86-64 for the compositing kernels, and for the coverage kernel
    /// a blocked form the compiler vectorizes. On other targets the
    /// compositing kernels are the scalar forms.
    #[default]
    Vector,
}

impl Kernels {
    /// R31 to R33 over one row of a raster tile: `cover` and `area` are
    /// the row's raster value at consecutive columns, `carry` is the sum
    /// of the covers of every column of the raster row left of the slice.
    /// Writes each column's coverage into `out` and returns the carry past
    /// the slice's last column. The forms agree whenever every
    /// accumulated value V fits in i64 (within R7 it fits in 33 bits,
    /// R8).
    #[inline]
    pub(crate) fn coverage_row(
        self,
        cover: &[i32],
        area: &[i32],
        carry: i64,
        rule: FillRule,
        out: &mut [u8],
    ) -> i64 {
        match self {
            Kernels::Scalar => scalar::coverage_row(cover, area, carry, rule, out),
            Kernels::Vector => coverage_row_blocked(cover, area, carry, rule, out),
        }
    }

    /// R48: a group's factor f_g = div255(c_g·o_g) for each clip coverage
    /// in `clip`, into `out`.
    #[inline]
    pub(crate) fn group_factor_row(self, clip: &[u8], o: u8, out: &mut [u8]) {
        match self {
            Kernels::Scalar => scalar::group_factor_row(clip, o, out),
            Kernels::Vector => vector::group_factor_row(clip, o, out),
        }
    }

    /// R38, R39, R40 step 2c over a row slice that one level receives in
    /// full: composites the src of an instance with coverages `cov`,
    /// opacity `o` and colour `color` onto `dst`.
    #[inline]
    pub(crate) fn blend_row(self, dst: &mut [[u8; 4]], cov: &[u8], o: u8, color: [u8; 4]) {
        match self {
            Kernels::Scalar => scalar::blend_row(dst, cov, o, color),
            Kernels::Vector => vector::blend_row(dst, cov, o, color),
        }
    }

    /// [`Kernels::blend_row`] with a colour a pixel, `colors`: an instance
    /// painted by a colour image (R38, R50).
    #[inline]
    pub(crate) fn blend_colors_row(
        self,
        dst: &mut [[u8; 4]],
        colors: &[[u8; 4]],
        cov: &[u8],
        o: u8,
    ) {
        match self {
            Kernels::Scalar => scalar::blend_colors_row(dst, colors, cov, o),
            Kernels::Vector => vector::blend_colors_row(dst, colors, cov, o),
        }
    }

    /// R40 step 4 over a row slice with one factor per pixel: where the
    /// group is isolated (f < 255), composites t scaled by f onto dst;
    /// where f = 255 dst is unchanged.
    #[inline]
    pub(crate) fn close_row(self, dst: &mut [[u8; 4]], t: &[[u8; 4]], f: &[u8]) {
        match self {
            Kernels::Scalar => scalar::close_row(dst, t, f),
            Kernels::Vector => vector::close_row(dst, t, f),
        }
    }

    /// R40 step 4 with the same factor `f` at every pixel, 0 < f < 255.
    #[inline]
    pub(crate) fn close_row_uniform(self, dst: &mut [[u8; 4]], t: &[[u8; 4]], f: u8) {
        match self {
            Kernels::Scalar => scalar::close_row_uniform(dst, t, f),
            Kernels::Vector => vector::close_row_uniform(dst, t, f),
        }
    }
}

/// Pixels per block of [`coverage_row_blocked`].
const COVERAGE_BLOCK: usize = 16;

/// [`scalar::coverage_row`] in blocks of [`COVERAGE_BLOCK`] pixels, each in
/// two passes. The first, serial in the running sum, reduces each V to a
/// small i32 from which the coverage follows: clamped to ±2048 under
/// NonZero (R32 uses min(|V|, 2048)), and V mod 4096 under EvenOdd (R33's
/// fold of |V| mod 4096 equals that of V mod 4096, since folding maps m
/// and 4096 − m alike). The second pass, free of dependencies between
/// pixels, maps those to coverage and is vectorized by the compiler.
fn coverage_row_blocked(
    cover: &[i32],
    area: &[i32],
    carry: i64,
    rule: FillRule,
    out: &mut [u8],
) -> i64 {
    debug_assert!(cover.len() == area.len() && area.len() == out.len());
    let mut left = carry;
    let mut block = [0i32; COVERAGE_BLOCK];
    let blocks = cover
        .chunks(COVERAGE_BLOCK)
        .zip(area.chunks(COVERAGE_BLOCK))
        .zip(out.chunks_mut(COVERAGE_BLOCK));
    for ((cover, area), out) in blocks {
        let u = &mut block[..cover.len()];
        match rule {
            FillRule::NonZero => {
                for ((&c, &a), u) in cover.iter().zip(area).zip(u.iter_mut()) {
                    left += i64::from(c);
                    *u = (64 * left - i64::from(a)).clamp(-2048, 2048) as i32;
                }
                for (&u, o) in u.iter().zip(out.iter_mut()) {
                    // R32: ⌊(255·v + 1024) / 2048⌋ with v = |u| ≤ 2048.
                    *o = ((255 * u.unsigned_abs() + 1024) >> 11) as u8;
                }
            }
            FillRule::EvenOdd => {
                for ((&c, &a), u) in cover.iter().zip(area).zip(u.iter_mut()) {
                    left += i64::from(c);
                    *u = ((64 * left - i64::from(a)) & 4095) as i32;
                }
                for (&u, o) in u.iter().zip(out.iter_mut()) {
                    // R33: v = u, or 4096 − u when u > 2048.
                    let v = u.min(4096 - u);
                    *o = ((255 * v + 1024) >> 11) as u8;
                }
            }
        }
    }
    left
}

#[cfg(test)]
mod vector_tests;

#[cfg(test)]
mod tests {
    use super::*;

    /// R4's examples, and div255(v) within ½ of v / 255 for every v.
    ///
    /// Mutation checked: div255 as (v + 128) >> 8 fails this test.
    #[test]
    fn r4_div255() {
        assert_eq!(div255(16384), 64);
        assert_eq!(div255(26035), 102);
        for v in 0..=65025u32 {
            let q = div255(v);
            let diff = 2 * i64::from(v) - 2 * 255 * i64::from(q);
            assert!(-255 < diff && diff < 255, "div255({v}) = {q}");
        }
    }

    /// R32's and R33's examples.
    ///
    /// Mutation checked: `coverage()` without the rounding term (+ 1024)
    /// fails this test.
    #[test]
    fn r32_r33_examples() {
        for rule in [FillRule::NonZero, FillRule::EvenOdd] {
            assert_eq!(coverage(-2048, rule), 255);
            assert_eq!(coverage(-1024, rule), 128);
            assert_eq!(coverage(-672, rule), 84);
            assert_eq!(coverage(0, rule), 0);
        }
        assert_eq!(coverage(-3072, FillRule::NonZero), 255);
        assert_eq!(coverage(-3072, FillRule::EvenOdd), 128);
        assert_eq!(coverage(6144, FillRule::EvenOdd), 255);
    }

    /// Example 9.2, row 1, from its raster value: covers and areas at
    /// columns 0..6 with no carry, split across two slices to show the
    /// carry passing between them.
    ///
    /// Mutation checked: the scalar `coverage_row` returning the carry it
    /// was given in place of the carry past its last column fails this
    /// test.
    #[test]
    fn r31_coverage_row_example_9_2() {
        let cover = [-26, 0, 7, 12, 7, 0];
        let area = [-832, 0, 329, 384, 133, 0];
        let mut out = [0u8; 6];
        let carry =
            scalar::coverage_row(&cover[..2], &area[..2], 0, FillRule::NonZero, &mut out[..2]);
        assert_eq!(carry, -26);
        let end = scalar::coverage_row(
            &cover[2..],
            &area[2..],
            carry,
            FillRule::NonZero,
            &mut out[2..],
        );
        assert_eq!(end, 0);
        assert_eq!(out, [104, 207, 192, 104, 17, 0]);
    }

    /// Examples 9.4, 9.5 and 9.7 through the row kernels.
    ///
    /// Mutation checked: compositing in `close_row` where f = 255 (a
    /// passed-through pixel) fails this test.
    #[test]
    fn r38_r39_r40_examples() {
        // 9.4.
        let mut dst = [[255u8; 4]];
        scalar::blend_row(&mut dst, &[255], 255, [128, 0, 0, 128]);
        assert_eq!(dst, [[255, 127, 127, 255]]);
        scalar::blend_row(&mut dst, &[128], 128, [0, 0, 200, 200]);
        assert_eq!(dst, [[205, 102, 152, 255]]);
        // 9.5: a group buffer of opaque blue, scaled by 128 onto white.
        let mut dst = [[255u8; 4]];
        scalar::close_row_uniform(&mut dst, &[[0, 0, 255, 255]], 128);
        assert_eq!(dst, [[127, 127, 255, 255]]);
        // 9.7 pixel 1 and the per-pixel factors 255 and 0, which leave dst
        // unchanged.
        let bg = [200, 200, 200, 255];
        let mut dst = [bg; 3];
        let t = [[64, 0, 128, 192]; 3];
        scalar::close_row(&mut dst, &t, &[255, 128, 0]);
        assert_eq!(dst, [bg, [157, 125, 189, 255], bg]);
        // Coverage 0 is skipped: src would be (0, 0, 0, 0).
        let mut dst = [[9, 8, 7, 10]];
        scalar::blend_row(&mut dst, &[0], 255, [255, 255, 255, 255]);
        assert_eq!(dst, [[9, 8, 7, 10]]);
    }

    /// R48's factors from clip coverages and opacities.
    ///
    /// Mutation checked: the scalar `group_factor_row` ignoring `o`
    /// (taking 255) fails this test.
    #[test]
    fn r48_group_factor_row() {
        let mut f = [0u8; 4];
        scalar::group_factor_row(&[255, 128, 0, 255], 255, &mut f);
        assert_eq!(f, [255, 128, 0, 255]);
        scalar::group_factor_row(&[255, 128, 0, 128], 128, &mut f);
        assert_eq!(f, [128, 64, 0, 64]);
        scalar::group_factor_row(&[128, 128, 128, 128], 200, &mut f);
        assert_eq!(f, [100; 4]);
    }
}
