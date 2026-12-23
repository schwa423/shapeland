// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The compositing row kernels with AArch64 NEON intrinsics, 16 pixels at
//! a time with a scalar tail. Compiled only where NEON is enabled at
//! build time, so every intrinsic's target feature is present.
//!
//! The arithmetic is R4's div255 on 16-bit lanes: for a product
//! x = a·b ≤ 65025 of two bytes, `vrshrq_n_u16::<8>(x)` is
//! (x + 128) >> 8 and `vraddhn_u16(x, y)` is (x + y + 128) >> 8 taken in
//! 16 bits, so the pair is (x + 128 + ((x + 128) >> 8)) >> 8, with every
//! intermediate at most 65407 < 2^16.

use core::arch::aarch64::*;

use super::scalar;

/// Pixels per vector step.
const N: usize = 16;

/// div255 of each 16-bit lane (each at most 65025), narrowed to bytes.
#[inline]
#[target_feature(enable = "neon")]
fn div255(x: uint16x8_t) -> uint8x8_t {
    vraddhn_u16(x, vrshrq_n_u16::<8>(x))
}

/// div255(a·b) for each of 16 byte lanes.
#[inline]
#[target_feature(enable = "neon")]
fn mul_div255(a: uint8x16_t, b: uint8x16_t) -> uint8x16_t {
    let lo = div255(vmull_u8(vget_low_u8(a), vget_low_u8(b)));
    let hi = div255(vmull_high_u8(a, b));
    vcombine_u8(lo, hi)
}

/// R39 per channel on 16 pixels in planar form: src + div255(dst·(255 −
/// src_a)).
#[inline]
#[target_feature(enable = "neon")]
fn over(src: uint8x16x4_t, dst: uint8x16x4_t) -> uint8x16x4_t {
    // 255 − src_a is the bitwise complement of a byte.
    let inv = vmvnq_u8(src.3);
    // For premultiplied colours each sum is at most 255 (R39); for others
    // the byte add wraps, as the scalar form's byte conversion does.
    uint8x16x4_t(
        vaddq_u8(src.0, mul_div255(dst.0, inv)),
        vaddq_u8(src.1, mul_div255(dst.1, inv)),
        vaddq_u8(src.2, mul_div255(dst.2, inv)),
        vaddq_u8(src.3, mul_div255(dst.3, inv)),
    )
}

/// Each channel of 16 planar pixels times its factor, through div255.
#[inline]
#[target_feature(enable = "neon")]
fn scale(t: uint8x16x4_t, f: uint8x16_t) -> uint8x16x4_t {
    uint8x16x4_t(
        mul_div255(t.0, f),
        mul_div255(t.1, f),
        mul_div255(t.2, f),
        mul_div255(t.3, f),
    )
}

/// 16 bytes.
#[inline]
#[target_feature(enable = "neon")]
fn load(p: &[u8; N]) -> uint8x16_t {
    // SAFETY: `p` is 16 readable bytes, and NEON is enabled (module cfg).
    unsafe { vld1q_u8(p.as_ptr()) }
}

/// 16 bytes into `p`.
#[inline]
#[target_feature(enable = "neon")]
fn store(p: &mut [u8; N], v: uint8x16_t) {
    // SAFETY: `p` is 16 writable bytes, and NEON is enabled (module cfg).
    unsafe { vst1q_u8(p.as_mut_ptr(), v) }
}

/// 16 pixels, split into one vector per channel.
#[inline]
#[target_feature(enable = "neon")]
fn load4(p: &[[u8; 4]; N]) -> uint8x16x4_t {
    // SAFETY: `p` is 64 readable bytes, and NEON is enabled (module cfg).
    unsafe { vld4q_u8(p.as_ptr().cast::<u8>()) }
}

/// 16 pixels into `p`, interleaved from one vector per channel.
#[inline]
#[target_feature(enable = "neon")]
fn store4(p: &mut [[u8; 4]; N], v: uint8x16x4_t) {
    // SAFETY: `p` is 64 writable bytes, and NEON is enabled (module cfg).
    unsafe { vst4q_u8(p.as_mut_ptr().cast::<u8>(), v) }
}

/// [`scalar::group_factor_row`].
pub(crate) fn group_factor_row(clip: &[u8], o: u8, out: &mut [u8]) {
    // SAFETY: NEON is enabled at build time (module cfg).
    unsafe { group_factor_row_neon(clip, o, out) }
}

#[target_feature(enable = "neon")]
fn group_factor_row_neon(clip: &[u8], o: u8, out: &mut [u8]) {
    debug_assert_eq!(clip.len(), out.len());
    let ov = vdupq_n_u8(o);
    let (c, c_tail) = clip.as_chunks::<N>();
    let (f, f_tail) = out.as_chunks_mut::<N>();
    for (c, f) in c.iter().zip(f) {
        store(f, mul_div255(load(c), ov));
    }
    scalar::group_factor_row(c_tail, o, f_tail);
}

/// [`scalar::blend_row`]. Pixels of coverage 0 are computed too: there
/// src is (0, 0, 0, 0) and R39 gives div255(dst_c·255) = dst_c.
pub(crate) fn blend_row(dst: &mut [[u8; 4]], cov: &[u8], o: u8, color: [u8; 4]) {
    // SAFETY: NEON is enabled at build time (module cfg).
    unsafe { blend_row_neon(dst, cov, o, color) }
}

#[target_feature(enable = "neon")]
fn blend_row_neon(dst: &mut [[u8; 4]], cov: &[u8], o: u8, color: [u8; 4]) {
    debug_assert_eq!(dst.len(), cov.len());
    let ov = vdupq_n_u8(o);
    let [r, g, b, a] = color.map(|c| vdupq_n_u8(c));
    let (d, d_tail) = dst.as_chunks_mut::<N>();
    let (c, c_tail) = cov.as_chunks::<N>();
    for (d, c) in d.iter_mut().zip(c) {
        // R38: s = div255(cov·o), src_c = div255(color_c·s).
        let s = mul_div255(load(c), ov);
        let src = uint8x16x4_t(
            mul_div255(r, s),
            mul_div255(g, s),
            mul_div255(b, s),
            mul_div255(a, s),
        );
        store4(d, over(src, load4(d)));
    }
    scalar::blend_row(d_tail, c_tail, o, color);
}

/// [`scalar::blend_colors_row`]. Pixels of coverage 0 are computed too,
/// as in [`blend_row`].
pub(crate) fn blend_colors_row(dst: &mut [[u8; 4]], colors: &[[u8; 4]], cov: &[u8], o: u8) {
    // SAFETY: NEON is enabled at build time (module cfg).
    unsafe { blend_colors_row_neon(dst, colors, cov, o) }
}

#[target_feature(enable = "neon")]
fn blend_colors_row_neon(dst: &mut [[u8; 4]], colors: &[[u8; 4]], cov: &[u8], o: u8) {
    debug_assert!(dst.len() == colors.len() && colors.len() == cov.len());
    let ov = vdupq_n_u8(o);
    let (d, d_tail) = dst.as_chunks_mut::<N>();
    let (p, p_tail) = colors.as_chunks::<N>();
    let (c, c_tail) = cov.as_chunks::<N>();
    for ((d, p), c) in d.iter_mut().zip(p).zip(c) {
        // R38: s = div255(cov·o), src_c = div255(p_c·s).
        let s = mul_div255(load(c), ov);
        store4(d, over(scale(load4(p), s), load4(d)));
    }
    scalar::blend_colors_row(d_tail, p_tail, c_tail, o);
}

/// [`scalar::close_row`]. Pixels of factor 0 are computed too (the scaled
/// colour is (0, 0, 0, 0), which leaves dst unchanged); pixels of factor
/// 255 keep dst.
pub(crate) fn close_row(dst: &mut [[u8; 4]], t: &[[u8; 4]], f: &[u8]) {
    // SAFETY: NEON is enabled at build time (module cfg).
    unsafe { close_row_neon(dst, t, f) }
}

#[target_feature(enable = "neon")]
fn close_row_neon(dst: &mut [[u8; 4]], t: &[[u8; 4]], f: &[u8]) {
    debug_assert!(dst.len() == t.len() && t.len() == f.len());
    let (d, d_tail) = dst.as_chunks_mut::<N>();
    let (tc, tc_tail) = t.as_chunks::<N>();
    let (fc, fc_tail) = f.as_chunks::<N>();
    for ((d, t), f) in d.iter_mut().zip(tc).zip(fc) {
        let f = load(f);
        let old = load4(d);
        let new = over(scale(load4(t), f), old);
        // Where f = 255 the group is passed through: keep dst.
        let pass = vceqq_u8(f, vdupq_n_u8(255));
        let out = uint8x16x4_t(
            vbslq_u8(pass, old.0, new.0),
            vbslq_u8(pass, old.1, new.1),
            vbslq_u8(pass, old.2, new.2),
            vbslq_u8(pass, old.3, new.3),
        );
        store4(d, out);
    }
    scalar::close_row(d_tail, tc_tail, fc_tail);
}

/// [`scalar::close_row_uniform`].
pub(crate) fn close_row_uniform(dst: &mut [[u8; 4]], t: &[[u8; 4]], f: u8) {
    // SAFETY: NEON is enabled at build time (module cfg).
    unsafe { close_row_uniform_neon(dst, t, f) }
}

#[target_feature(enable = "neon")]
fn close_row_uniform_neon(dst: &mut [[u8; 4]], t: &[[u8; 4]], f: u8) {
    debug_assert_eq!(dst.len(), t.len());
    debug_assert!(f != 0 && f != 255);
    let fv = vdupq_n_u8(f);
    let (d, d_tail) = dst.as_chunks_mut::<N>();
    let (tc, tc_tail) = t.as_chunks::<N>();
    for (d, t) in d.iter_mut().zip(tc) {
        let new = over(scale(load4(t), fv), load4(d));
        store4(d, new);
    }
    scalar::close_row_uniform(d_tail, tc_tail, f);
}
