// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Images (R49) and paints (R50), a row of pixels at a time.
//!
//! Along a surface row the two texel rows and their weights are fixed, so
//! R50's sum is, for a pixel between texel columns i and i + 1,
//! (2S − wx)·A + wx·B, where A and B are the columns' weighted sums of
//! their two texels. A and B hold for the S pixels between two texel
//! centres, along which wx grows by 2, so the sum grows by 2·(B − A). The
//! integers are R50's, rounded once at the end. The largest is 255·4S² +
//! 2S² < 2^26, so 32 bits hold every one (R8).

use spinext_core::{ImageDesc, ImageKind, Paint, TexelRect};

use crate::kernels::div255;

/// R49: a held image: what it is, and its texels' bytes, rows from the
/// top with no padding.
#[derive(Debug)]
pub(crate) struct Image {
    pub desc: ImageDesc,
    texels: Vec<u8>,
}

impl Image {
    /// A new image of a valid `desc`: every texel is zero.
    pub fn new(desc: ImageDesc) -> Self {
        let n = desc.width as usize * desc.height as usize * desc.kind.texel_bytes();
        Self {
            desc,
            texels: vec![0; n],
        }
    }

    /// Replaces the texels of `rect` by the rows `bytes`, a write that
    /// [`ImageDesc::validate_write`] accepts.
    pub fn write(&mut self, rect: TexelRect, bytes: &[u8]) {
        let texel = self.desc.kind.texel_bytes();
        let pitch = self.desc.width as usize * texel;
        let n = (rect.u1 - rect.u0) as usize * texel;
        let start = rect.v0 as usize * pitch;
        for (to, from) in self.texels[start..]
            .chunks_exact_mut(pitch)
            .zip(bytes.chunks_exact(n))
        {
            let at = rect.u0 as usize * texel;
            to[at..at + n].copy_from_slice(from);
        }
    }

    /// Texels [u0, u1) of row `v`, `N` being the bytes of a texel.
    fn row<const N: usize>(&self, u0: u32, u1: u32, v: u32) -> &[[u8; N]] {
        debug_assert_eq!(N, self.desc.kind.texel_bytes());
        let row = v as usize * self.desc.width as usize;
        let bytes = &self.texels[(row + u0 as usize) * N..(row + u1 as usize) * N];
        bytes.as_chunks::<N>().0
    }
}

/// A valid paint with its image.
pub(crate) struct Painted<'a> {
    paint: Paint,
    image: &'a Image,
}

impl<'a> Painted<'a> {
    pub fn new(paint: Paint, image: &'a Image) -> Self {
        Self { paint, image }
    }

    pub fn kind(&self) -> ImageKind {
        self.image.desc.kind
    }

    /// Whether this is an opaque paint of a colour image: every value has
    /// alpha 255 (R50).
    pub fn opaque(&self) -> bool {
        self.paint.opaque && self.kind() == ImageKind::Color
    }

    /// R50: the footprint, as (x0, y0, x1, y1).
    pub fn footprint(&self) -> (i64, i64, i64, i64) {
        let p = &self.paint;
        let (x0, y0) = (i64::from(p.ax), i64::from(p.ay));
        let (w, h) = (p.source.u1 - p.source.u0, p.source.v1 - p.source.v0);
        (
            x0,
            y0,
            x0 + (i64::from(w) << p.m),
            y0 + (i64::from(h) << p.m),
        )
    }

    /// At m = 0, the texels at surface pixels (x, y), (x + 1, y), ..., `n`
    /// of them, all in the footprint (P7).
    fn texels<const N: usize>(&self, x: i64, y: i64, n: usize) -> &'a [[u8; N]] {
        let p = &self.paint;
        debug_assert_eq!(p.m, 0);
        let u = p.source.u0 + (x - i64::from(p.ax)) as u32;
        let v = p.source.v0 + (y - i64::from(p.ay)) as u32;
        debug_assert!(u + n as u32 <= p.source.u1 && v < p.source.v1);
        self.image.row(u, u + n as u32, v)
    }

    /// For m ≥ 1: R50's values at surface pixels (x, y), (x + 1, y), ...
    /// into `out`, all in the footprint, before R50's last two steps:
    /// alpha 255 for an opaque paint and the minimum with alpha.
    fn filter<const N: usize>(&self, x: i64, y: i64, out: &mut [[u8; N]]) {
        let p = &self.paint;
        let r = p.source;
        let m = u32::from(p.m);
        debug_assert!(m >= 1);
        let s2 = 2u32 << m;
        // On an axis, for a pixel d from the origin: i = ⌊nx / 2S⌋ and
        // w = nx − 2S·i. A pixel of the footprint is less than 2^21 from
        // the origin. w is odd, since nx is.
        let axis = |d: i64| {
            let nx = 2 * d as i32 + 1 - (1 << m);
            (nx >> (m + 1), (nx & (s2 as i32 - 1)) as u32)
        };
        let clamp = |k: i32, n: u32| k.clamp(0, n as i32 - 1) as u32;

        let (j, wy) = axis(y - i64::from(p.ay));
        let row = |j: i32| {
            self.image
                .row::<N>(r.u0, r.u1, r.v0 + clamp(j, r.v1 - r.v0))
        };
        let (top, bottom) = (row(j), row(j + 1));
        // The two texels of column i, weighted by y.
        let column = |i: i32| -> [u32; N] {
            let u = clamp(i, r.u1 - r.u0) as usize;
            std::array::from_fn(|c| (s2 - wy) * u32::from(top[u][c]) + wy * u32::from(bottom[u][c]))
        };

        let (mut i, mut wx) = axis(x - i64::from(p.ax));
        let (mut a, mut b) = (column(i), column(i + 1));
        let mut rest = out;
        while !rest.is_empty() {
            // The pixels left between the two columns: wx takes the odd
            // values up to 2S − 1.
            let run = ((s2 + 1 - wx) / 2) as usize;
            let (now, later) = rest.split_at_mut(run.min(rest.len()));
            let mut sum: [u32; N] =
                std::array::from_fn(|c| (s2 - wx) * a[c] + wx * b[c] + (s2 * s2) / 2);
            // B − A may be negative: the sums are right modulo 2^32.
            let step: [u32; N] = std::array::from_fn(|c| b[c].wrapping_sub(a[c]).wrapping_mul(2));
            for o in now {
                *o = sum.map(|v| (v >> (2 * m + 2)) as u8);
                for (v, d) in sum.iter_mut().zip(step) {
                    *v = v.wrapping_add(d);
                }
            }
            rest = later;
            wx = 1;
            i += 1;
            a = b;
            b = column(i + 1);
        }
    }

    /// A colour image's values p (R50) at surface pixels (x, y),
    /// (x + 1, y), ... into `out`, all in the footprint.
    pub fn colors(&self, x: i64, y: i64, out: &mut [[u8; 4]]) {
        if self.paint.m == 0 {
            out.copy_from_slice(self.texels(x, y, out.len()));
        } else {
            self.filter(x, y, out);
        }
        if self.paint.opaque {
            // Each colour byte is then at most its alpha.
            for p in out {
                p[3] = 255;
            }
        } else {
            for p in out {
                let a = p[3];
                *p = p.map(|c| c.min(a));
            }
        }
    }

    /// Scales the coverages `cov` of surface pixels (x, y), (x + 1, y),
    /// ..., all in the footprint, by a coverage image's values:
    /// div255(cov·p) (R38). `scratch` is reused.
    pub fn scale_coverage(&self, x: i64, y: i64, cov: &mut [u8], scratch: &mut Vec<[u8; 1]>) {
        let values = if self.paint.m == 0 {
            self.texels(x, y, cov.len())
        } else {
            scratch.resize(scratch.len().max(cov.len()), [0]);
            let values = &mut scratch[..cov.len()];
            self.filter(x, y, values);
            values
        };
        for (c, &[p]) in cov.iter_mut().zip(values) {
            *c = div255(u32::from(*c) * u32::from(p)) as u8;
        }
    }
}
