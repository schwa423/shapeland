// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The per-pixel kernels: integer arithmetic of SPEC sections 1, 5 and 6,
//! each over a slice of one row within one tile. Every kernel is a small
//! scalar function with the same signature its vector form will have.

use spinext_core::FillRule;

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

#[cfg(test)]
mod tests {
    use super::*;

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
    #[test]
    fn r31_coverage_row_example_9_2() {
        let cover = [-26, 0, 7, 12, 7, 0];
        let area = [-832, 0, 329, 384, 133, 0];
        let mut out = [0u8; 6];
        let carry = coverage_row(&cover[..2], &area[..2], 0, FillRule::NonZero, &mut out[..2]);
        assert_eq!(carry, -26);
        let end = coverage_row(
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
        blend_row(&mut dst, &[255], 255, [128, 0, 0, 128]);
        assert_eq!(dst, [[255, 127, 127, 255]]);
        blend_row(&mut dst, &[128], 128, [0, 0, 200, 200]);
        assert_eq!(dst, [[205, 102, 152, 255]]);
        // 9.5: a group buffer of opaque blue, scaled by 128 onto white.
        let mut dst = [[255u8; 4]];
        close_row_uniform(&mut dst, &[[0, 0, 255, 255]], 128);
        assert_eq!(dst, [[127, 127, 255, 255]]);
        // 9.7 pixel 1 and the per-pixel factors 255 and 0, which leave dst
        // unchanged.
        let bg = [200, 200, 200, 255];
        let mut dst = [bg; 3];
        let t = [[64, 0, 128, 192]; 3];
        close_row(&mut dst, &t, &[255, 128, 0]);
        assert_eq!(dst, [bg, [157, 125, 189, 255], bg]);
        // Coverage 0 is skipped: src would be (0, 0, 0, 0).
        let mut dst = [[9, 8, 7, 10]];
        blend_row(&mut dst, &[0], 255, [255, 255, 255, 255]);
        assert_eq!(dst, [[9, 8, 7, 10]]);
    }

    #[test]
    fn r48_group_factor_row() {
        let mut f = [0u8; 4];
        group_factor_row(&[255, 128, 0, 255], 255, &mut f);
        assert_eq!(f, [255, 128, 0, 255]);
        group_factor_row(&[255, 128, 0, 128], 128, &mut f);
        assert_eq!(f, [128, 64, 0, 64]);
        group_factor_row(&[128, 128, 128, 128], 200, &mut f);
        assert_eq!(f, [100; 4]);
    }
}
