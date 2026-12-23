// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The compositing row kernels with x86-64 SSE2 intrinsics, with a
//! scalar tail. SSE2 is part of the x86-64 baseline, and this module is
//! compiled only where it is enabled at build time, so every intrinsic's
//! target feature is present.
//!
//! Pixels stay interleaved (r, g, b, a): 4 pixels fill one 16-byte
//! register and widen to two registers of 16-bit lanes, 2 pixels each.
//! R4's div255 is taken on those lanes as
//! t = x + 128, (t + (t >> 8)) >> 8: for a product x ≤ 65025 of two
//! bytes every intermediate is at most 65407 < 2^16.

use core::arch::x86_64::*;

use super::scalar;

/// Pixels per step of the colour kernels.
const P: usize = 4;

/// Bytes per step of [`group_factor_row`].
const B: usize = 16;

/// div255 of each 16-bit lane, each at most 65025; the results are
/// 16-bit lanes at most 255.
#[inline]
#[target_feature(enable = "sse2")]
fn div255(x: __m128i) -> __m128i {
    let t = _mm_add_epi16(x, _mm_set1_epi16(128));
    _mm_srli_epi16::<8>(_mm_add_epi16(t, _mm_srli_epi16::<8>(t)))
}

/// div255(a·b) on 16-bit lanes, each at most 255.
#[inline]
#[target_feature(enable = "sse2")]
fn mul_div255(a: __m128i, b: __m128i) -> __m128i {
    div255(_mm_mullo_epi16(a, b))
}

/// The low 8 bytes as 16-bit lanes.
#[inline]
#[target_feature(enable = "sse2")]
fn widen_lo(v: __m128i) -> __m128i {
    _mm_unpacklo_epi8(v, _mm_setzero_si128())
}

/// The high 8 bytes as 16-bit lanes.
#[inline]
#[target_feature(enable = "sse2")]
fn widen_hi(v: __m128i) -> __m128i {
    _mm_unpackhi_epi8(v, _mm_setzero_si128())
}

/// Four bytes, each widened to 16 bits and repeated over the 4 lanes of
/// its pixel: (lanes of pixels 0 and 1, lanes of pixels 2 and 3).
#[inline]
#[target_feature(enable = "sse2")]
fn per_pixel(v: &[u8; P]) -> (__m128i, __m128i) {
    let w = widen_lo(_mm_cvtsi32_si128(i32::from_le_bytes(*v)));
    // v0 v0 v1 v1 v2 v2 v3 v3, then each pair repeated.
    let w = _mm_unpacklo_epi16(w, w);
    (_mm_unpacklo_epi32(w, w), _mm_unpackhi_epi32(w, w))
}

/// Each pixel's alpha lane repeated over its 4 lanes, for 2 pixels of
/// 16-bit lanes.
#[inline]
#[target_feature(enable = "sse2")]
fn alpha(v: __m128i) -> __m128i {
    // `_MM_SHUFFLE(3, 3, 3, 3)` on both halves.
    _mm_shufflehi_epi16::<0xFF>(_mm_shufflelo_epi16::<0xFF>(v))
}

/// R39 on 2 pixels of 16-bit lanes: src + div255(dst·(255 − src_a)),
/// modulo 256. For premultiplied colours the sum is at most 255 (R39);
/// for others it wraps as the scalar form's byte conversion does, rather
/// than saturating in the pack that follows.
#[inline]
#[target_feature(enable = "sse2")]
fn over(src: __m128i, dst: __m128i) -> __m128i {
    let inv = _mm_sub_epi16(_mm_set1_epi16(255), alpha(src));
    let sum = _mm_add_epi16(src, mul_div255(dst, inv));
    _mm_and_si128(sum, _mm_set1_epi16(0xFF))
}

/// 16 bytes.
#[inline]
#[target_feature(enable = "sse2")]
fn load(p: &[u8; B]) -> __m128i {
    // SAFETY: `p` is 16 readable bytes (an unaligned load), and SSE2 is
    // enabled (module cfg).
    unsafe { _mm_loadu_si128(p.as_ptr().cast()) }
}

/// 16 bytes into `p`.
#[inline]
#[target_feature(enable = "sse2")]
fn store(p: &mut [u8; B], v: __m128i) {
    // SAFETY: `p` is 16 writable bytes (an unaligned store), and SSE2 is
    // enabled (module cfg).
    unsafe { _mm_storeu_si128(p.as_mut_ptr().cast(), v) }
}

/// 4 pixels.
#[inline]
#[target_feature(enable = "sse2")]
fn load4(p: &[[u8; 4]; P]) -> __m128i {
    load(p.as_flattened().try_into().expect("16 bytes"))
}

/// 4 pixels into `p`.
#[inline]
#[target_feature(enable = "sse2")]
fn store4(p: &mut [[u8; 4]; P], v: __m128i) {
    store(p.as_flattened_mut().try_into().expect("16 bytes"), v);
}

/// [`scalar::group_factor_row`].
pub(crate) fn group_factor_row(clip: &[u8], o: u8, out: &mut [u8]) {
    // SAFETY: SSE2 is enabled at build time (module cfg).
    unsafe { group_factor_row_sse2(clip, o, out) }
}

#[target_feature(enable = "sse2")]
fn group_factor_row_sse2(clip: &[u8], o: u8, out: &mut [u8]) {
    debug_assert_eq!(clip.len(), out.len());
    let ov = _mm_set1_epi16(o.into());
    let (c, c_tail) = clip.as_chunks::<B>();
    let (f, f_tail) = out.as_chunks_mut::<B>();
    for (c, f) in c.iter().zip(f) {
        let c = load(c);
        let lo = mul_div255(widen_lo(c), ov);
        let hi = mul_div255(widen_hi(c), ov);
        store(f, _mm_packus_epi16(lo, hi));
    }
    scalar::group_factor_row(c_tail, o, f_tail);
}

/// [`scalar::blend_row`]. Pixels of coverage 0 are computed too: there
/// src is (0, 0, 0, 0) and R39 gives div255(dst_c·255) = dst_c.
pub(crate) fn blend_row(dst: &mut [[u8; 4]], cov: &[u8], o: u8, color: [u8; 4]) {
    // SAFETY: SSE2 is enabled at build time (module cfg).
    unsafe { blend_row_sse2(dst, cov, o, color) }
}

#[target_feature(enable = "sse2")]
fn blend_row_sse2(dst: &mut [[u8; 4]], cov: &[u8], o: u8, color: [u8; 4]) {
    debug_assert_eq!(dst.len(), cov.len());
    let ov = _mm_set1_epi16(o.into());
    let [r, g, b, a] = color.map(i16::from);
    let col = _mm_setr_epi16(r, g, b, a, r, g, b, a);
    let (d, d_tail) = dst.as_chunks_mut::<P>();
    let (c, c_tail) = cov.as_chunks::<P>();
    for (d, c) in d.iter_mut().zip(c) {
        let (c01, c23) = per_pixel(c);
        // R38: s = div255(cov·o), src_c = div255(color_c·s).
        let src01 = mul_div255(col, mul_div255(c01, ov));
        let src23 = mul_div255(col, mul_div255(c23, ov));
        let old = load4(d);
        let out01 = over(src01, widen_lo(old));
        let out23 = over(src23, widen_hi(old));
        store4(d, _mm_packus_epi16(out01, out23));
    }
    scalar::blend_row(d_tail, c_tail, o, color);
}

/// [`scalar::blend_colors_row`]. Pixels of coverage 0 are computed too,
/// as in [`blend_row`].
pub(crate) fn blend_colors_row(dst: &mut [[u8; 4]], colors: &[[u8; 4]], cov: &[u8], o: u8) {
    // SAFETY: SSE2 is enabled at build time (module cfg).
    unsafe { blend_colors_row_sse2(dst, colors, cov, o) }
}

#[target_feature(enable = "sse2")]
fn blend_colors_row_sse2(dst: &mut [[u8; 4]], colors: &[[u8; 4]], cov: &[u8], o: u8) {
    debug_assert!(dst.len() == colors.len() && colors.len() == cov.len());
    let ov = _mm_set1_epi16(o.into());
    let (d, d_tail) = dst.as_chunks_mut::<P>();
    let (p, p_tail) = colors.as_chunks::<P>();
    let (c, c_tail) = cov.as_chunks::<P>();
    for ((d, p), c) in d.iter_mut().zip(p).zip(c) {
        let (c01, c23) = per_pixel(c);
        let p = load4(p);
        // R38: s = div255(cov·o), src_c = div255(p_c·s).
        let src01 = mul_div255(widen_lo(p), mul_div255(c01, ov));
        let src23 = mul_div255(widen_hi(p), mul_div255(c23, ov));
        let old = load4(d);
        let out01 = over(src01, widen_lo(old));
        let out23 = over(src23, widen_hi(old));
        store4(d, _mm_packus_epi16(out01, out23));
    }
    scalar::blend_colors_row(d_tail, p_tail, c_tail, o);
}

/// [`scalar::close_row`]. Pixels of factor 0 are computed too (the scaled
/// colour is (0, 0, 0, 0), which leaves dst unchanged); pixels of factor
/// 255 keep dst.
pub(crate) fn close_row(dst: &mut [[u8; 4]], t: &[[u8; 4]], f: &[u8]) {
    // SAFETY: SSE2 is enabled at build time (module cfg).
    unsafe { close_row_sse2(dst, t, f) }
}

#[target_feature(enable = "sse2")]
fn close_row_sse2(dst: &mut [[u8; 4]], t: &[[u8; 4]], f: &[u8]) {
    debug_assert!(dst.len() == t.len() && t.len() == f.len());
    let (d, d_tail) = dst.as_chunks_mut::<P>();
    let (tc, tc_tail) = t.as_chunks::<P>();
    let (fc, fc_tail) = f.as_chunks::<P>();
    for ((d, t), f) in d.iter_mut().zip(tc).zip(fc) {
        let (f01, f23) = per_pixel(f);
        let t = load4(t);
        let old = load4(d);
        let out01 = over(mul_div255(widen_lo(t), f01), widen_lo(old));
        let out23 = over(mul_div255(widen_hi(t), f23), widen_hi(old));
        let new = _mm_packus_epi16(out01, out23);
        // Where f = 255 the group is passed through: keep dst. The mask
        // is each pixel's factor byte repeated over its 4 bytes.
        let fb = _mm_cvtsi32_si128(i32::from_le_bytes(*f));
        let fb = _mm_unpacklo_epi8(fb, fb);
        let fb = _mm_unpacklo_epi16(fb, fb);
        let pass = _mm_cmpeq_epi8(fb, _mm_set1_epi8(-1));
        let out = _mm_or_si128(_mm_and_si128(pass, old), _mm_andnot_si128(pass, new));
        store4(d, out);
    }
    scalar::close_row(d_tail, tc_tail, fc_tail);
}

/// [`scalar::close_row_uniform`].
pub(crate) fn close_row_uniform(dst: &mut [[u8; 4]], t: &[[u8; 4]], f: u8) {
    // SAFETY: SSE2 is enabled at build time (module cfg).
    unsafe { close_row_uniform_sse2(dst, t, f) }
}

#[target_feature(enable = "sse2")]
fn close_row_uniform_sse2(dst: &mut [[u8; 4]], t: &[[u8; 4]], f: u8) {
    debug_assert_eq!(dst.len(), t.len());
    debug_assert!(f != 0 && f != 255);
    let fv = _mm_set1_epi16(f.into());
    let (d, d_tail) = dst.as_chunks_mut::<P>();
    let (tc, tc_tail) = t.as_chunks::<P>();
    for (d, t) in d.iter_mut().zip(tc) {
        let t = load4(t);
        let old = load4(d);
        let out01 = over(mul_div255(widen_lo(t), fv), widen_lo(old));
        let out23 = over(mul_div255(widen_hi(t), fv), widen_hi(old));
        store4(d, _mm_packus_epi16(out01, out23));
    }
    scalar::close_row_uniform(d_tail, tc_tail, f);
}
