// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Images (R49) and paints (R50), and the checks of them that R7 states
//! (design/024).
//!
//! The renderer holds the texels; a frame names an image by its
//! [`ImageId`] in a [`Paint`]. [`crate::validate_frame_with_images`]
//! checks a frame's paints, given what each held image is.

use crate::error::Error;
use crate::frame::Frame;
use crate::limits::{
    MAX_IMAGE_DIMENSION, MAX_IMAGE_TEXELS, MAX_PAINT_ENLARGEMENT, MAX_PAINT_ORIGIN,
    MIN_IMAGE_DIMENSION,
};

/// R16, R49: a handle to an image that a renderer holds. A plain id, as
/// [`crate::RasterId`]: only the renderer that returned it can resolve
/// it, and an id is never reused within a renderer's lifetime.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ImageId(pub u32);

/// R49: what an image's texels are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ImageKind {
    /// A texel is four bytes r, g, b, a, read as a colour of R5. They
    /// need not satisfy R5: R50 says what is drawn.
    Color,
    /// A texel is one byte 0..=255, drawn with the instance's colour.
    Coverage,
}

impl ImageKind {
    /// The bytes of one texel: 4 or 1.
    pub const fn texel_bytes(self) -> usize {
        match self {
            Self::Color => 4,
            Self::Coverage => 1,
        }
    }
}

/// R49: what an image is, apart from its texels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ImageDesc {
    /// Width W_I in texels.
    pub width: u32,
    /// Height H_I in texels.
    pub height: u32,
    /// Colour or coverage.
    pub kind: ImageKind,
}

impl ImageDesc {
    /// R7: checks 1 ≤ W_I, H_I ≤ 8192 and W_I·H_I ≤ 2^25; the error is
    /// [`Error::ImageSize`].
    pub fn validate(self) -> Result<(), Error> {
        let side = MIN_IMAGE_DIMENSION..=MAX_IMAGE_DIMENSION;
        // Sides within range, so the product is at most 2^26.
        if side.contains(&self.width)
            && side.contains(&self.height)
            && self.width * self.height <= MAX_IMAGE_TEXELS
        {
            Ok(())
        } else {
            Err(Error::ImageSize {
                width: self.width,
                height: self.height,
            })
        }
    }

    /// R7: checks a write of `len` bytes to `rect` of this image, in this
    /// order: `rect` is not empty and lies inside the image
    /// ([`Error::TexelRectOutOfImage`]); `len` is the rectangle's texels
    /// times [`ImageKind::texel_bytes`] ([`Error::TexelBytes`]); for a
    /// coverage image, u0 is a multiple of 4, and u1 is a multiple of 4
    /// or W_I ([`Error::TexelRectUnaligned`]).
    pub fn validate_write(self, rect: TexelRect, len: usize) -> Result<(), Error> {
        if !rect.is_inside(self) {
            return Err(Error::TexelRectOutOfImage {
                rect,
                width: self.width,
                height: self.height,
            });
        }
        let texels = (rect.u1 - rect.u0) as usize * (rect.v1 - rect.v0) as usize;
        let expected = texels * self.kind.texel_bytes();
        if len != expected {
            return Err(Error::TexelBytes {
                expected,
                actual: len,
            });
        }
        let aligned = |u: u32| u.is_multiple_of(4);
        if self.kind == ImageKind::Coverage
            && !(aligned(rect.u0) && (aligned(rect.u1) || rect.u1 == self.width))
        {
            return Err(Error::TexelRectUnaligned { rect });
        }
        Ok(())
    }
}

/// R7, R50: a rectangle [u0, u1) × [v0, v1) of an image's texels. It is
/// empty when u0 ≥ u1 or v0 ≥ v1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TexelRect {
    /// Left edge, inclusive.
    pub u0: u32,
    /// Top edge, inclusive.
    pub v0: u32,
    /// Right edge, exclusive.
    pub u1: u32,
    /// Bottom edge, exclusive.
    pub v1: u32,
}

impl TexelRect {
    /// The rectangle [u0, u1) × [v0, v1). As [`crate::Rect::new`], both
    /// corners, top-left first.
    pub const fn new(u0: u32, v0: u32, u1: u32, v1: u32) -> Self {
        Self { u0, v0, u1, v1 }
    }

    /// Every texel of an image.
    pub const fn of_image(desc: ImageDesc) -> Self {
        Self::new(0, 0, desc.width, desc.height)
    }

    /// Whether the rectangle is not empty and lies inside an image of
    /// `desc`.
    fn is_inside(self, desc: ImageDesc) -> bool {
        self.u0 < self.u1 && self.u1 <= desc.width && self.v0 < self.v1 && self.v1 <= desc.height
    }
}

/// R50: a paint. The instance's colour at a pixel is read from an image
/// enlarged by S = 2^m; its coverage is cut to the paint's footprint, the
/// surface pixels [ax, ax + S·(u1 − u0)) × [ay, ay + S·(v1 − v0)) (R37).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Paint {
    /// The index of the instance painted. A frame's paints are in
    /// increasing order of it, at most one an instance (R14).
    pub instance: u32,
    /// The image. It must be held by the renderer.
    pub image: ImageId,
    /// The source rectangle: not empty and inside the image. No texel
    /// outside it is read.
    pub source: TexelRect,
    /// The origin's x in surface coordinates, independent of the
    /// instance's offset. R7: |ax| ≤ 2^20.
    pub ax: i32,
    /// The origin's y. R7: |ay| ≤ 2^20.
    pub ay: i32,
    /// The enlargement's exponent m, 0..=8 (R7).
    pub m: u8,
    /// Whether the texels are read as opaque: every value of a colour
    /// image has alpha 255 (R50), whatever alpha its texels hold. It has
    /// no effect on a coverage image. Another paint of the same image, in
    /// the same frame too, may say otherwise.
    pub opaque: bool,
}

/// R7: checks a frame's paints in list order, each in this order, and
/// returns the first error:
///
/// 1. its instance exists ([`Error::PaintUnknownInstance`]) and is above
///    the previous paint's ([`Error::PaintsOutOfOrder`]);
/// 2. its image is held ([`Error::UnknownImage`]): `image_of` gives what
///    a held image is and `None` for any other id;
/// 3. its source rectangle is not empty and lies inside the image
///    ([`Error::PaintSourceOutOfImage`]);
/// 4. m ([`Error::PaintEnlargement`]);
/// 5. the origin ([`Error::PaintOriginOutOfRange`]).
pub(crate) fn validate_paints(
    frame: &Frame,
    mut image_of: impl FnMut(ImageId) -> Option<ImageDesc>,
) -> Result<(), Error> {
    let mut previous: Option<u32> = None;
    for (k, p) in frame.paints.iter().enumerate() {
        if p.instance as usize >= frame.instances.len() {
            return Err(Error::PaintUnknownInstance {
                paint: k,
                instance: p.instance,
            });
        }
        if previous.is_some_and(|i| p.instance <= i) {
            return Err(Error::PaintsOutOfOrder {
                paint: k,
                instance: p.instance,
            });
        }
        previous = Some(p.instance);
        let desc = image_of(p.image).ok_or(Error::UnknownImage {
            image: p.image,
            paint: Some(k),
        })?;
        if !p.source.is_inside(desc) {
            return Err(Error::PaintSourceOutOfImage {
                paint: k,
                source: p.source,
            });
        }
        if p.m > MAX_PAINT_ENLARGEMENT {
            return Err(Error::PaintEnlargement { paint: k, m: p.m });
        }
        let limit = MAX_PAINT_ORIGIN as u32;
        if p.ax.unsigned_abs() > limit || p.ay.unsigned_abs() > limit {
            return Err(Error::PaintOriginOutOfRange {
                paint: k,
                ax: p.ax,
                ay: p.ay,
            });
        }
    }
    Ok(())
}
