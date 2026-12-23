// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Images as scene items (design/024, "The abstraction's text"), and the
//! word a renderer says about how much of one it can draw.
//!
//! No renderer type appears here. An image is made through the
//! [`Engine`](crate::Engine), which hands out a [`SceneImageId`]; an
//! [`ImageItem`] then draws it. A renderer is asked for nothing beyond the
//! [`ImageSupport`] it reports: the engine refuses the rest first.

use shapeland_damage::{Damage, PixelRect};

use crate::scene::{Color, Shape};

/// The longest side of an image, in texels.
pub const MAX_IMAGE_SIDE: u32 = 8192;

/// The most texels an image may have.
pub const MAX_IMAGE_TEXELS: u32 = 1 << 25;

/// The largest [`ImageItem::m`]: 256 pixels a texel.
pub const MAX_IMAGE_M: u8 = 8;

/// The largest absolute value of a coordinate of [`ImageItem::origin`].
pub const MAX_IMAGE_ORIGIN: i32 = 1 << 20;

/// An image held by an [`Engine`](crate::Engine), for use in its scenes.
/// Given out by [`Engine::create_image`](crate::Engine::create_image) and
/// never given out again, also after the image is released.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SceneImageId(pub(crate) u64);

/// What an image's texels are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ImageKind {
    /// Four bytes a texel, red, green, blue, alpha: sRGB-encoded and
    /// premultiplied, so that no channel exceeds its alpha.
    Color,
    /// One byte a texel, 0 to 255: how much of the item's colour shows.
    Coverage,
}

impl ImageKind {
    /// The bytes of one texel.
    pub const fn texel_bytes(self) -> usize {
        match self {
            Self::Color => 4,
            Self::Coverage => 1,
        }
    }
}

/// What an image is, apart from its texels. Whether it is opaque is not
/// said here but at each use ([`ImageItem::opaque`], decision D-130).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ImageDesc {
    /// Width in texels, 1 to [`MAX_IMAGE_SIDE`].
    pub width: u32,
    /// Height in texels, 1 to [`MAX_IMAGE_SIDE`].
    pub height: u32,
    /// Colour or coverage.
    pub kind: ImageKind,
}

/// A rectangle of an image's texels, `u0 <= u < u1` and `v0 <= v < v1`. It
/// is empty when `u1 <= u0` or `v1 <= v0`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TexelRect {
    /// Left edge (inclusive).
    pub u0: u32,
    /// Top edge (inclusive).
    pub v0: u32,
    /// Right edge (exclusive).
    pub u1: u32,
    /// Bottom edge (exclusive).
    pub v1: u32,
}

impl TexelRect {
    /// The rectangle from `(u0, v0)` to `(u1, v1)`.
    pub const fn new(u0: u32, v0: u32, u1: u32, v1: u32) -> Self {
        Self { u0, v0, u1, v1 }
    }

    /// Every texel of an image.
    pub const fn of_image(desc: ImageDesc) -> Self {
        Self::new(0, 0, desc.width, desc.height)
    }

    /// Whether the rectangle holds no texel.
    pub const fn is_empty(self) -> bool {
        self.u1 <= self.u0 || self.v1 <= self.v0
    }
}

/// How much of an [`ImageItem`] a renderer can draw. Each word includes the
/// one before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ImageSupport {
    /// No image at all.
    None,
    /// A colour image, one texel a pixel, moved by whole pixels, with or
    /// without a shape; no opacity and no colour.
    Plain,
    /// Plain, and enlargement by 2^m with linear filtering, an opacity, and
    /// coverage images with a colour.
    Scaled,
}

/// One draw of an image.
///
/// Texel `(source.u0, source.v0)` lands on the pixel `origin`, and each
/// texel covers 2^m × 2^m pixels. The pixels the source rectangle lands on
/// are its *footprint*; nothing is drawn outside it, and no texel outside
/// the source rectangle shows. An empty source rectangle draws nothing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImageItem {
    /// The image. The engine must hold it when the scene is drawn.
    pub image: SceneImageId,
    /// The texels drawn: inside the image, or empty.
    pub source: TexelRect,
    /// Where the source rectangle's first texel lands, in device pixels:
    /// x, then y. At most [`MAX_IMAGE_ORIGIN`] in absolute value.
    pub origin: (i32, i32),
    /// The enlargement's exponent, at most [`MAX_IMAGE_M`]; 0 is one texel
    /// a pixel.
    pub m: u8,
    /// How much of the item shows, in `[0, 1]`.
    pub opacity: f32,
    /// The colour a coverage image is drawn with; `None` for a colour
    /// image, and only for that.
    pub color: Option<Color>,
    /// The shape the footprint is cut to, in device pixels, independent of
    /// `origin`; `None` draws the whole footprint.
    pub shape: Option<Shape>,
    /// The caller's statement that every texel of `source` has alpha 255,
    /// in this use of the image (D-130). It is not a blend mode: a renderer
    /// may use it to skip what is below, or ignore it. A true statement
    /// changes no pixel. Under a false one the pixels are the renderer's
    /// own, but a redraw inside the damage still equals a full redraw.
    pub opaque: bool,
}

impl ImageItem {
    /// All of an image at one texel a pixel, its first texel at `origin`:
    /// opacity 1, no colour, no shape, not stated opaque.
    pub const fn new(image: SceneImageId, desc: ImageDesc, origin: (i32, i32)) -> Self {
        Self {
            image,
            source: TexelRect::of_image(desc),
            origin,
            m: 0,
            opacity: 1.0,
            color: None,
            shape: None,
            opaque: false,
        }
    }

    /// The least [`ImageSupport`] that can draw this item, its image being
    /// of `kind`: [`ImageSupport::Scaled`] when m is above 0, the opacity is
    /// not 1, a colour is given or the image is a coverage image, else
    /// [`ImageSupport::Plain`].
    pub fn needs(&self, kind: ImageKind) -> ImageSupport {
        let _ = kind;
        todo!("i6")
    }

    /// Every pixel the item may change: its footprint, cut to the pixels
    /// its shape may reach (rounded outward, a pixel of antialiasing
    /// included). Not clamped to any target. Empty when the source rectangle
    /// is. Never panics: an edge beyond the range of `i32` is held at it.
    pub fn bounds(&self) -> PixelRect {
        todo!("i6")
    }

    /// The damage of replacing `before` by `after`, `None` being no item:
    /// both places. An item whose image was given new texels, though it did
    /// not move itself, is passed as both.
    pub fn damage(before: Option<&Self>, after: Option<&Self>) -> Damage {
        let _ = (before, after);
        todo!("i6")
    }
}

/// Why an image was not made or not written. Nothing was changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageError {
    /// The renderer reports `support`, under which no image of `kind` can
    /// be drawn.
    Unsupported {
        /// The kind asked for.
        kind: ImageKind,
        /// What the renderer reports.
        support: ImageSupport,
    },
    /// The size is outside the limits, or beyond what this renderer holds.
    Size {
        /// Width asked for.
        width: u32,
        /// Height asked for.
        height: u32,
    },
    /// The bytes are not the image's size.
    Bytes {
        /// Bytes the image has.
        expected: usize,
        /// Bytes given.
        got: usize,
    },
    /// The engine does not hold this image.
    Unknown(SceneImageId),
}

impl std::fmt::Display for ImageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unsupported { kind, support } => {
                write!(
                    f,
                    "no {kind:?} image on a renderer that reports {support:?}"
                )
            }
            Self::Size { width, height } => write!(f, "no image of {width} x {height} texels"),
            Self::Bytes { expected, got } => {
                write!(f, "the image has {expected} bytes, {got} were given")
            }
            Self::Unknown(id) => write!(f, "{id:?} is not held"),
        }
    }
}

impl std::error::Error for ImageError {}

/// Why a scene was refused: its first image item that cannot be drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SceneError {
    /// The item's index in [`Scene::items`](crate::Scene::items).
    pub item: usize,
    /// What is wrong with it.
    pub refusal: Refusal,
}

/// Why an [`ImageItem`] was refused. The checks are made in this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The engine does not hold the image.
    UnknownImage(SceneImageId),
    /// The source rectangle has texels outside the image.
    SourceOutsideImage,
    /// m is above [`MAX_IMAGE_M`].
    Enlargement(u8),
    /// The origin is beyond [`MAX_IMAGE_ORIGIN`].
    Origin,
    /// The opacity is not a number in `[0, 1]`.
    Opacity,
    /// A coverage image without a colour, or a colour image with one.
    Color,
    /// The renderer can do less than the item needs.
    Unsupported {
        /// What the item needs.
        needs: ImageSupport,
        /// What the renderer reports.
        support: ImageSupport,
    },
}

impl std::fmt::Display for SceneError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "scene item {}: ", self.item)?;
        match self.refusal {
            Refusal::UnknownImage(id) => write!(f, "{id:?} is not held"),
            Refusal::SourceOutsideImage => write!(f, "the source rectangle leaves the image"),
            Refusal::Enlargement(m) => write!(f, "m = {m} is above {MAX_IMAGE_M}"),
            Refusal::Origin => write!(f, "the origin is beyond {MAX_IMAGE_ORIGIN}"),
            Refusal::Opacity => write!(f, "the opacity is not in [0, 1]"),
            Refusal::Color => write!(f, "a colour goes with a coverage image, and only with it"),
            Refusal::Unsupported { needs, support } => {
                write!(
                    f,
                    "it needs {needs:?}, the renderer reports {support:?} images"
                )
            }
        }
    }
}

impl std::error::Error for SceneError {}
