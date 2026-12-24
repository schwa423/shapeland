// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Images (R49) and the value of a paint at a pixel (R50), by the rules'
//! letter: each pixel is computed on its own from four texels.

use spinext_core::{ImageDesc, ImageKind, Instance, Paint, TexelRect};

use crate::arith::{div255, floor_div};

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

    /// Where texel (u, v)'s bytes start.
    fn at(&self, u: u32, v: u32) -> usize {
        (v as usize * self.desc.width as usize + u as usize) * self.desc.kind.texel_bytes()
    }

    /// Replaces the texels of `rect` by the rows `bytes`, a write that
    /// [`ImageDesc::validate_write`] accepts.
    pub fn write(&mut self, rect: TexelRect, bytes: &[u8]) {
        let n = (rect.u1 - rect.u0) as usize * self.desc.kind.texel_bytes();
        for (v, row) in (rect.v0..rect.v1).zip(bytes.chunks_exact(n)) {
            let at = self.at(rect.u0, v);
            self.texels[at..at + n].copy_from_slice(row);
        }
    }

    /// Byte `c` of texel (u, v).
    fn byte(&self, u: i64, v: i64, c: usize) -> i64 {
        self.texels[self.at(u as u32, v as u32) + c].into()
    }
}

/// The pixels where instance `k`, painted by `paint` if it has one, can
/// have nonzero coverage (R37): its clip rectangle, cut to the paint's
/// footprint (R50), as (x0, y0, x1, y1). It is empty when x0 ≥ x1 or
/// y0 ≥ y1.
pub(crate) fn painted_clip(k: &Instance, paint: Option<&Paint>) -> (i64, i64, i64, i64) {
    let (x0, y0) = (i64::from(k.clip.x0), i64::from(k.clip.y0));
    let (x1, y1) = (i64::from(k.clip.x1), i64::from(k.clip.y1));
    let Some(p) = paint else {
        return (x0, y0, x1, y1);
    };
    // R50: the footprint is [ax, ax + S·(u1 − u0)) × [ay, ay + S·(v1 − v0)).
    let s = 1i64 << p.m;
    let (ax, ay) = (i64::from(p.ax), i64::from(p.ay));
    let (w, h) = (p.source.u1 - p.source.u0, p.source.v1 - p.source.v0);
    (
        x0.max(ax),
        y0.max(ay),
        x1.min(ax + s * i64::from(w)),
        y1.min(ay + s * i64::from(h)),
    )
}

/// R50 on one axis, at `d` pixels from the origin, for a source of `n`
/// texels from `t0` enlarged by `s`: the two texels read, and the weight
/// w of the second in units of 1/2S; the first's is 2S − w.
fn axis(d: i64, s: i64, t0: u32, n: u32) -> (i64, i64, i64) {
    // nx = 2·(x − ax) + 1 − S, i = ⌊nx / 2S⌋, wx = nx − 2S·i.
    let nx = 2 * d + 1 - s;
    let i = floor_div(nx, 2 * s);
    let w = nx - 2 * s * i;
    let clamp = |k: i64| i64::from(t0) + k.max(0).min(i64::from(n) - 1);
    (clamp(i), clamp(i + 1), w)
}

/// R50: byte `c` of the value of `paint`, whose image is `image`, at
/// surface pixel (x, y), before R50's last two steps: alpha 255 for an
/// opaque paint and the minimum with alpha.
fn filtered(paint: &Paint, image: &Image, x: i64, y: i64, c: usize) -> u8 {
    let s = 1i64 << paint.m;
    let r = paint.source;
    let (u0, u1, wx) = axis(x - i64::from(paint.ax), s, r.u0, r.u1 - r.u0);
    let (v0, v1, wy) = axis(y - i64::from(paint.ay), s, r.v0, r.v1 - r.v0);
    let sum = (2 * s - wx) * (2 * s - wy) * image.byte(u0, v0, c)
        + wx * (2 * s - wy) * image.byte(u1, v0, c)
        + (2 * s - wx) * wy * image.byte(u0, v1, c)
        + wx * wy * image.byte(u1, v1, c);
    // The weights sum to 4S², so the quotient is at most 255.
    floor_div(sum + 2 * s * s, 4 * s * s) as u8
}

/// R38 for an instance with a paint: the coverage and the colour that take
/// the place of `cov` and the instance's `color` at surface pixel (x, y).
pub(crate) fn painted(
    paint: &Paint,
    image: &Image,
    x: i64,
    y: i64,
    cov: u8,
    color: [u8; 4],
) -> (u8, [u8; 4]) {
    match image.desc.kind {
        ImageKind::Color => {
            let mut p: [u8; 4] = std::array::from_fn(|c| filtered(paint, image, x, y, c));
            // R50: an opaque paint's alpha first, then the minimum with it.
            if paint.opaque {
                p[3] = 255;
            }
            let a = p[3];
            (cov, p.map(|c| c.min(a)))
        }
        // R38: s = div255(div255(cov·p)·o).
        ImageKind::Coverage => {
            let p = filtered(paint, image, x, y, 0);
            (div255(u32::from(cov) * u32::from(p)) as u8, color)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use spinext_core::ImageId;

    /// Example 9.11: the values of row 0, and the coverage paint.
    ///
    /// Mutations checked: the rounding term dropped; the weights of x
    /// taken for the other texel.
    #[test]
    fn example_9_11() {
        let desc = ImageDesc {
            width: 2,
            height: 1,
            kind: ImageKind::Color,
        };
        let paint = Paint {
            instance: 0,
            image: ImageId(0),
            source: TexelRect::of_image(desc),
            ax: 0,
            ay: 0,
            m: 1,
            opaque: false,
        };
        let mut image = Image::new(desc);
        assert_eq!(painted(&paint, &image, 1, 0, 9, [7; 4]), (9, [0; 4]));
        image.write(paint.source, &[200, 0, 0, 200, 0, 0, 100, 255]);
        let row: Vec<_> = (0..4)
            .map(|x| painted(&paint, &image, x, 0, 255, [7; 4]).1)
            .collect();
        assert_eq!(
            row,
            [
                [200, 0, 0, 200],
                [150, 0, 25, 214],
                [50, 0, 75, 241],
                [0, 0, 100, 255]
            ]
        );
        let mut image = Image::new(ImageDesc {
            kind: ImageKind::Coverage,
            ..desc
        });
        image.write(paint.source, &[96, 96]);
        assert_eq!(painted(&paint, &image, 2, 1, 255, [7; 4]), (96, [7; 4]));
    }
}
