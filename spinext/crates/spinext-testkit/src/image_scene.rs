// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Renderer-neutral scenes with images (R49, R50; design/024).
//!
//! An [`ImageSceneDesc`] is a [`SceneDesc`] with images and paints beside
//! it. It is a type of its own, so that the scenes, sequences and goldens
//! built on [`SceneDesc`] are not affected by it.
//!
//! In a scene description a paint names its image by index: its `image`
//! field holds `ImageId(index)` into the scene's list, and
//! [`with_images`] puts the ids a renderer gave in their place, as
//! [`crate::fixtures::with_rasters`] does for rasters.

use std::collections::BTreeMap;
use std::sync::Arc;

use spinext_core::{Frame, ImageDesc, ImageId, ImageKind, Paint, RasterId, Rect, TexelRect};

use crate::rng::Rng;
use crate::scene::{FillId, SceneDesc, intersect};

/// What an image is and its texels: rows from the top with no padding,
/// [`ImageKind::texel_bytes`] a texel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageContent {
    /// The image's size, kind and mark.
    pub desc: ImageDesc,
    /// Every texel's bytes.
    pub texels: Arc<Vec<u8>>,
}

impl ImageContent {
    /// The image of `desc` with `texels`.
    ///
    /// # Panics
    ///
    /// If `texels` is not the image's size.
    pub fn new(desc: ImageDesc, texels: Vec<u8>) -> Self {
        assert_eq!(
            texels.len(),
            desc.width as usize * desc.height as usize * desc.kind.texel_bytes(),
            "texels of {desc:?}"
        );
        Self {
            desc,
            texels: Arc::new(texels),
        }
    }

    /// Where texel (u, v)'s bytes are in [`Self::texels`].
    fn at(&self, u: u32, v: u32) -> usize {
        (v as usize * self.desc.width as usize + u as usize) * self.desc.kind.texel_bytes()
    }

    /// The bytes of texel (u, v): four or one.
    pub fn texel(&self, u: u32, v: u32) -> &[u8] {
        let i = self.at(u, v);
        &self.texels[i..i + self.desc.kind.texel_bytes()]
    }

    /// The rows of `rect`, as [`spinext_core::Renderer::write_image`]
    /// takes them.
    pub fn rows(&self, rect: TexelRect) -> Vec<u8> {
        (rect.v0..rect.v1)
            .flat_map(|v| &self.texels[self.at(rect.u0, v)..self.at(rect.u1, v)])
            .copied()
            .collect()
    }

    /// Replaces the rows of `rect`.
    pub fn write(&mut self, rect: TexelRect, rows: &[u8]) {
        let n = (rect.u1 - rect.u0) as usize * self.desc.kind.texel_bytes();
        let start = |v| self.at(rect.u0, v);
        let starts: Vec<usize> = (rect.v0..rect.v1).map(start).collect();
        assert_eq!(rows.len(), n * starts.len());
        let texels = Arc::make_mut(&mut self.texels);
        for (row, at) in rows.chunks_exact(n).zip(starts) {
            texels[at..at + n].copy_from_slice(row);
        }
    }
}

/// A random rectangle that R7 lets [`spinext_core::Renderer::write_image`]
/// write: any that is not empty, and for a coverage image one whose u0 is
/// a multiple of 4 and whose u1 is one or W_I.
pub fn random_write_rect(rng: &mut Rng, desc: ImageDesc) -> TexelRect {
    let step = match desc.kind {
        ImageKind::Color => 1,
        ImageKind::Coverage => 4,
    };
    let columns = desc.width.div_ceil(step);
    let c0 = rng.below(columns as usize) as u32;
    let c1 = c0 + 1 + rng.below((columns - c0) as usize) as u32;
    let v0 = rng.below(desc.height as usize) as u32;
    let v1 = v0 + 1 + rng.below((desc.height - v0) as usize) as u32;
    TexelRect::new(c0 * step, v0, (c1 * step).min(desc.width), v1)
}

/// A scene (R16) with images: a scene description, images, and paints that
/// name the images by index.
#[derive(Clone, Debug, PartialEq)]
pub struct ImageSceneDesc {
    /// The fills and the frame without its paints.
    pub scene: SceneDesc,
    /// The images.
    pub images: Vec<ImageContent>,
    /// The paints, in increasing instance order. `image` is an index into
    /// [`Self::images`], as `ImageId(index)`.
    pub paints: Vec<Paint>,
}

impl ImageSceneDesc {
    /// The frame, with each fill replaced by its raster and each image by
    /// its id in `images`. Fails with the first fill id that `rasters`
    /// lacks.
    pub fn to_frame(
        &self,
        rasters: &BTreeMap<FillId, RasterId>,
        images: &[ImageId],
    ) -> Result<Frame, FillId> {
        let mut frame = self.scene.to_frame(rasters)?;
        frame.paints.clone_from(&self.paints);
        Ok(with_images(&frame, images))
    }

    /// The surface pixels paint `k` can change: its footprint within the
    /// conservative bounds of its instance.
    pub fn paint_bounds(&self, k: usize) -> Rect {
        let p = &self.paints[k];
        intersect(
            footprint(p),
            self.scene.instance_bounds(p.instance as usize),
        )
    }
}

/// A copy of `frame` with each placeholder image id `ImageId(index)` of
/// its paints replaced by `ids[index]`.
pub fn with_images(frame: &Frame, ids: &[ImageId]) -> Frame {
    let mut frame = frame.clone();
    for p in &mut frame.paints {
        p.image = ids[p.image.0 as usize];
    }
    frame
}

/// R50: a valid paint's footprint.
pub fn footprint(p: &Paint) -> Rect {
    let s = 1i32 << p.m;
    let (w, h) = (p.source.u1 - p.source.u0, p.source.v1 - p.source.v0);
    Rect::new(p.ax, p.ay, p.ax + s * w as i32, p.ay + s * h as i32)
}

/// The pixels of a valid paint's footprint that read a texel of
/// `changed`, a rectangle of its image: SPEC's note after R45. It is what
/// a caller damages when those texels change. May be empty.
pub fn pixels_reading(p: &Paint, changed: TexelRect) -> Rect {
    let s = 1i32 << p.m;
    let axis = |origin: i32, (c0, c1): (u32, u32), (t0, t1): (u32, u32)| {
        let (a, b) = (c0.max(t0), c1.min(t1));
        if a >= b {
            return (0, 0);
        }
        // The first and the last changed texel, counted in the source.
        let (a, b) = ((a - t0) as i32, (b - 1 - t0) as i32);
        if p.m == 0 {
            (origin + a, origin + b + 1)
        } else {
            (origin + s * a - s / 2, origin + s * b + 3 * s / 2)
        }
    };
    let t = p.source;
    let (x0, x1) = axis(p.ax, (changed.u0, changed.u1), (t.u0, t.u1));
    let (y0, y1) = axis(p.ay, (changed.v0, changed.v1), (t.v0, t.v1));
    intersect(Rect::new(x0, y0, x1, y1), footprint(p))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn content(width: u32, height: u32, kind: ImageKind) -> ImageContent {
        let desc = ImageDesc {
            width,
            height,
            kind,
            opaque: false,
        };
        let n = width as usize * height as usize * kind.texel_bytes();
        ImageContent::new(desc, (0..n).map(|i| i as u8).collect())
    }

    #[test]
    fn rows_and_write_round_trip() {
        for kind in [ImageKind::Color, ImageKind::Coverage] {
            let a = content(5, 4, kind);
            let r = TexelRect::new(1, 1, 4, 3);
            let rows = a.rows(r);
            assert_eq!(rows.len(), 6 * kind.texel_bytes());
            assert_eq!(&rows[..kind.texel_bytes()], a.texel(1, 1));
            assert_eq!(&rows[rows.len() - kind.texel_bytes()..], a.texel(3, 2));
            let mut b = ImageContent::new(a.desc, vec![0; a.texels.len()]);
            b.write(r, &rows);
            for v in 0..4 {
                for u in 0..5 {
                    let inside = (1..4).contains(&u) && (1..3).contains(&v);
                    let zero = vec![0; kind.texel_bytes()];
                    let expected = if inside { a.texel(u, v) } else { &zero };
                    assert_eq!(b.texel(u, v), expected, "({u}, {v})");
                }
            }
        }
    }

    /// The rectangles are writable by R7, and some span the image's
    /// width and some its height, also where a coverage image's width is
    /// no multiple of 4.
    #[test]
    fn random_write_rects_are_writable() {
        let mut rng = Rng::new(7);
        for (w, h) in [(1, 1), (3, 2), (4, 1), (10, 6), (12, 3)] {
            for kind in [ImageKind::Color, ImageKind::Coverage] {
                let desc = content(w, h, kind).desc;
                let (mut last, mut wide, mut high) = (false, false, false);
                for _ in 0..400 {
                    let r = random_write_rect(&mut rng, desc);
                    assert!(
                        r.u0 < r.u1 && r.u1 <= w && r.v0 < r.v1 && r.v1 <= h,
                        "{r:?}"
                    );
                    if kind == ImageKind::Coverage {
                        assert!(
                            r.u0.is_multiple_of(4) && (r.u1.is_multiple_of(4) || r.u1 == w),
                            "{r:?}"
                        );
                    }
                    last |= r.u1 == w;
                    wide |= r.u0 == 0 && r.u1 == w;
                    high |= r.v0 == 0 && r.v1 == h;
                }
                assert!(last && wide && high, "{w}×{h} {kind:?}");
            }
        }
    }

    /// By hand from the note after R45. At m = 1 (S = 2), texel u reads at
    /// 2u − 1 ≤ x − ax < 2u + 3; at m = 0 at x − ax = u − u0.
    #[test]
    fn pixels_reading_by_hand() {
        let paint = |m| Paint {
            instance: 0,
            image: ImageId(0),
            source: TexelRect::new(2, 1, 7, 5),
            ax: 10,
            ay: -20,
            m,
        };
        assert_eq!(footprint(&paint(1)), Rect::new(10, -20, 20, -12));
        assert_eq!(
            pixels_reading(&paint(0), TexelRect::new(4, 0, 6, 2)),
            Rect::new(12, -20, 14, -19)
        );
        assert_eq!(
            pixels_reading(&paint(1), TexelRect::new(4, 3, 5, 4)),
            Rect::new(13, -17, 17, -13)
        );
        // At the edge the set is cut to the footprint.
        assert_eq!(
            pixels_reading(&paint(1), TexelRect::new(0, 0, 3, 2)),
            Rect::new(10, -20, 13, -17)
        );
        // Texels outside the source are read by no pixel.
        for r in [TexelRect::new(0, 0, 2, 9), TexelRect::new(7, 0, 9, 9)] {
            assert!(pixels_reading(&paint(3), r).is_empty(), "{r:?}");
        }
    }
}
