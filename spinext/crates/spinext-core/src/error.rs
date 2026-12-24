// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The one error type for every failure `SPEC.md` defines (R7).

use core::fmt;

use crate::color::Color;
use crate::flat_renderer::FlatId;
use crate::frame::{RasterId, Rect, SurfaceSize};
use crate::image::{ImageId, TexelRect};

/// Where a colour that failed R5 came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ColorSite {
    /// A colour checked on its own, outside any frame.
    Standalone,
    /// The frame's background colour (R14).
    Background,
    /// The colour of the instance at this index in the frame (R12).
    Instance(usize),
}

/// R9: the ways a path's command sequence can be malformed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PathGrammarError {
    /// A drawing command (`LineTo`, `QuadTo`, `CubicTo`) is the first
    /// command, so no `MoveTo` started its subpath.
    DrawingWithoutMoveTo,
    /// A command other than `MoveTo` follows `Close`.
    CommandAfterClose,
    /// `Close` is the first command, so there is no subpath to close.
    CloseWithoutMoveTo,
}

/// R19b G2 to G7: why placing a flattened path refused it. A refusal is
/// not an error of the fill: the caller may prepare it by R19 instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Refusal {
    /// G2: ‖M‖_F exceeds the level.
    Level,
    /// G3: a corner of the box under (M, t) is not finite or lies beyond
    /// 2^20 − 2 subpixels.
    Range,
    /// G4: Σ_0 or Σ_1 exceeds 2^36.
    Origin,
    /// G5: some |A_ij| is at least 2^62, or rnd is given a non-finite
    /// value.
    Matrix,
    /// G6: a row sum is at least 2^63.
    Rows,
    /// G7: the error budget ε exceeds 2^−8.
    Budget,
}

/// design/028, sections 3 and 5: why a copy from a producer's texture, or
/// an import of one, was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OutsideRefusal {
    /// The image to copy into is not one the renderer holds in its image
    /// pool.
    Image,
    /// The rectangle to copy into is one that
    /// [`crate::ImageDesc::validate_write`] refuses.
    Rect,
    /// The rectangle to copy into shares a texel with that of an earlier
    /// copy of the call into the same image.
    Overlap,
    /// The texture cannot be read as the design asks (two-dimensional, one
    /// sample, level 0, readable by a shader, on the renderer's device), or
    /// its format is not one for the image's kind.
    Format,
    /// The rectangle to copy from is not inside the texture; or the texture
    /// to import is not of the image's size.
    Extent,
    /// The texture to import is imported already.
    Imported,
}

/// Every error the specification defines, and [`Error::GpuFailed`], which
/// it does not. An error in preparing or rasterizing a fill fails that
/// fill; an error in a frame fails the whole frame and leaves the target
/// unchanged (R7).
///
/// Indices name positions in the input: `command` in a path's command
/// list, `instance` in a frame's instance list, `index` in its damage
/// list, `paint` in its paint list. Groups are numbered from 1 (R13).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Error {
    /// R7: surface width or height outside 1..=8192.
    SurfaceSize {
        /// The surface width.
        width: u32,
        /// The surface height.
        height: u32,
    },
    /// R5: a colour with r, g or b greater than a.
    InvalidColor {
        /// Where the colour came from.
        site: ColorSite,
        /// The colour.
        color: Color,
    },
    /// R9: a malformed command sequence.
    PathGrammar {
        /// Index of the first offending command.
        command: usize,
        /// What is wrong with it.
        error: PathGrammarError,
    },
    /// R17: a transform entry is not finite.
    NonFiniteTransform,
    /// R7, R17: a transformed control point is not finite, or has
    /// |32·x| or |32·y| greater than 2^20.
    ControlPointOutOfRange {
        /// Index of the path command holding the point.
        command: usize,
    },
    /// R7, R20: a prepared vertex has |X| or |Y| greater than 2^20.
    PreparedVertexOutOfRange {
        /// The vertex's x, in subpixels.
        x: i64,
        /// The vertex's y, in subpixels.
        y: i64,
    },
    /// R7, R21: a prepared fill has more than 2^20 segments; from
    /// [`crate::flatten()`], R19b F2: a curve with r > 2^20, or more than
    /// 2^20 stored segments.
    TooManySegments {
        /// The number of segments. From [`crate::prepare()`], the count at
        /// which preparation stopped (2^20 + 1), a lower bound on the
        /// fill's. From [`crate::flatten()`], for a curve with r > 2^20,
        /// 2^20 + 1, a lower bound on that curve's n; for the path, its
        /// stored segment count.
        count: usize,
    },
    /// R19b F1: a coordinate of a path command is not finite.
    NonFinitePoint {
        /// Index of the path command holding the coordinate.
        command: usize,
    },
    /// R19b F1: the level s is not finite, or not greater than 0.
    InvalidLevel,
    /// R19b F5: the half-extent h is neither 0 nor within
    /// 2^−960 ≤ h < 2^960; R19b F6: a stored vertex has a coordinate that
    /// is not finite.
    ExtentOutOfRange,
    /// R19b G2 to G7: [`crate::place()`] refused the placement.
    Refused(Refusal),
    /// R7: a frame has more than 2^20 instances.
    TooManyInstances {
        /// The number of instances.
        count: usize,
    },
    /// R7: a frame has more than 2^16 groups.
    TooManyGroups {
        /// The number of groups.
        count: usize,
    },
    /// R7: a frame has more than 2^16 damage rectangles.
    TooManyDamageRects {
        /// The number of damage rectangles.
        count: usize,
    },
    /// R13: group `group` has a parent that is not less than `group`.
    InvalidParent {
        /// The group, numbered from 1.
        group: u32,
        /// Its parent.
        parent: u32,
    },
    /// R7, R13: group `group` is nested deeper than 32.
    GroupTooDeep {
        /// The group, numbered from 1.
        group: u32,
        /// The length of its chain.
        depth: usize,
    },
    /// R12, R13: an instance names a group that the frame does not have.
    UnknownGroup {
        /// The instance's index.
        instance: usize,
        /// The group it names.
        group: u32,
    },
    /// R7, R12: an instance offset with |dx| or |dy| greater than 2^20.
    InstanceOffsetOutOfRange {
        /// The instance's index.
        instance: usize,
        /// The offset's x.
        dx: i32,
        /// The offset's y.
        dy: i32,
    },
    /// R7, R13: group `group` has a clip whose offset has |dx| or |dy|
    /// greater than 2^20.
    GroupClipOffsetOutOfRange {
        /// The group, numbered from 1.
        group: u32,
        /// The clip offset's x.
        dx: i32,
        /// The clip offset's y.
        dy: i32,
    },
    /// R7, R12: a clip rectangle coordinate with |v| greater than 2^30.
    ClipOutOfRange {
        /// The instance's index.
        instance: usize,
        /// The clip rectangle.
        rect: Rect,
    },
    /// R7, R14: a damage rectangle coordinate with |v| greater than 2^30.
    DamageOutOfRange {
        /// The damage rectangle's index.
        index: usize,
        /// The damage rectangle.
        rect: Rect,
    },
    /// R15: the instances of group `group` are not consecutive; instance
    /// `instance` reopens it after another group's instance closed it.
    NotContiguous {
        /// The group, numbered from 1.
        group: u32,
        /// The instance that reopens it.
        instance: usize,
    },
    /// A raster handle the implementation does not hold (released, or
    /// never returned by it).
    UnknownRaster {
        /// The handle.
        raster: RasterId,
        /// The instance that refers to it, when the handle came from a
        /// frame.
        instance: Option<usize>,
    },
    /// R13: group `group` has a clip naming a raster handle the
    /// implementation does not hold, an invalid group structure.
    UnknownGroupClipRaster {
        /// The group, numbered from 1.
        group: u32,
        /// The clip's raster handle.
        raster: RasterId,
    },
    /// R44: the target's size differs from the frame's surface size.
    TargetSizeMismatch {
        /// The target's size.
        target: SurfaceSize,
        /// The frame's surface size.
        frame: SurfaceSize,
    },
    /// design/017: a flat handle the renderer does not hold (released, or
    /// never returned by it).
    UnknownFlat(FlatId),
    /// design/017: a `FlatPath` failed `validate_flat`.
    InvalidFlatPath,
    /// design/017: a `Placed` failed `validate_placed`.
    PlacedOutOfRange,
    /// design/017: the renderer has no flat handle left to issue.
    FlatIdsExhausted,
    /// R7: the renderer holds no images.
    NoImages,
    /// R7, R49: an image width or height outside 1..=8192, or more than
    /// 2^25 texels.
    ImageSize {
        /// The width asked for.
        width: u32,
        /// The height asked for.
        height: u32,
    },
    /// R7: an image handle the renderer does not hold (released, or never
    /// returned by it).
    UnknownImage {
        /// The handle.
        image: ImageId,
        /// The paint that refers to it, when the handle came from a
        /// frame.
        paint: Option<usize>,
    },
    /// R7: a rectangle to write that is empty or not inside the image.
    TexelRectOutOfImage {
        /// The rectangle.
        rect: TexelRect,
        /// The image's width.
        width: u32,
        /// The image's height.
        height: u32,
    },
    /// R7: the bytes given for a rectangle to write are not its size.
    TexelBytes {
        /// The rectangle's size in bytes.
        expected: usize,
        /// The number of bytes given.
        actual: usize,
    },
    /// R7: a rectangle of a coverage image to write whose u0 is not a
    /// multiple of 4, or whose u1 is neither a multiple of 4 nor W_I.
    TexelRectUnaligned {
        /// The rectangle.
        rect: TexelRect,
    },
    /// design/028: a producer's texture that cannot be copied from or
    /// imported.
    OutsideFormat {
        /// The copy's index in its call; `None` from an import.
        copy: Option<usize>,
        /// What is wrong with it.
        why: OutsideRefusal,
    },
    /// design/028: an image that is borrowed, and may not be written,
    /// released or borrowed again before it is given back.
    ImageBorrowed {
        /// The image.
        image: ImageId,
    },
    /// design/028: as many images are borrowed as one frame can read.
    TooManyBorrowed {
        /// The image that was not borrowed.
        image: ImageId,
    },
    /// R7, R14: a paint names an instance that the frame does not have.
    PaintUnknownInstance {
        /// The paint's index.
        paint: usize,
        /// The instance it names.
        instance: u32,
    },
    /// R7, R14: a paint's instance is not above the previous paint's.
    PaintsOutOfOrder {
        /// The paint's index.
        paint: usize,
        /// The instance it names.
        instance: u32,
    },
    /// R7, R50: a paint's source rectangle is empty or not inside its
    /// image.
    PaintSourceOutOfImage {
        /// The paint's index.
        paint: usize,
        /// The source rectangle.
        source: TexelRect,
    },
    /// R7, R50: a paint's enlargement m greater than 8.
    PaintEnlargement {
        /// The paint's index.
        paint: usize,
        /// The enlargement.
        m: u8,
    },
    /// R7, R50: a paint's origin with |ax| or |ay| greater than 2^20.
    PaintOriginOutOfRange {
        /// The paint's index.
        paint: usize,
        /// The origin's x.
        ax: i32,
        /// The origin's y.
        ay: i32,
    },
    /// R7: a render into an image whose size is not the frame's surface
    /// size.
    ImageSizeMismatch {
        /// The image rendered into.
        image: ImageId,
        /// The image's width.
        width: u32,
        /// The image's height.
        height: u32,
        /// The frame's surface size.
        frame: SurfaceSize,
    },
    /// R7: a render into a coverage image.
    RenderIntoCoverage {
        /// The image.
        image: ImageId,
    },
    /// R7: a render into an image that a paint of the frame names.
    PaintReadsTarget {
        /// The paint's index.
        paint: usize,
        /// The image.
        image: ImageId,
    },
    /// design/030: a batch of the renderer's work on the GPU ended in
    /// error, in this call or before it. The call that meets the failure
    /// and every later one that would commit work or read what the GPU
    /// wrote return this, and no byte the GPU wrote is read.
    GpuFailed,
}

impl fmt::Display for PathGrammarError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::DrawingWithoutMoveTo => "drawing command before any MoveTo",
            Self::CommandAfterClose => "command other than MoveTo after Close",
            Self::CloseWithoutMoveTo => "Close before any MoveTo",
        })
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::SurfaceSize { width, height } => {
                write!(f, "surface size {width}×{height} outside 1..=8192 (R7)")
            }
            Self::InvalidColor { site, color } => write!(
                f,
                "invalid colour {:?} at {site:?}: a colour byte exceeds alpha (R5)",
                color.to_bytes()
            ),
            Self::PathGrammar { command, error } => {
                write!(f, "path command {command}: {error} (R9)")
            }
            Self::NonFiniteTransform => f.write_str("transform entry not finite (R17)"),
            Self::ControlPointOutOfRange { command } => write!(
                f,
                "path command {command}: transformed point not finite or beyond 2^20 subpixels (R17)"
            ),
            Self::PreparedVertexOutOfRange { x, y } => {
                write!(f, "prepared vertex ({x}, {y}) beyond 2^20 subpixels (R20)")
            }
            Self::TooManySegments { count } => {
                write!(f, "{count} prepared segments, more than 2^20 (R21)")
            }
            Self::NonFinitePoint { command } => {
                write!(f, "path command {command}: coordinate not finite (R19b F1)")
            }
            Self::InvalidLevel => f.write_str("level not finite and greater than 0 (R19b F1)"),
            Self::ExtentOutOfRange => f.write_str(
                "half-extent outside 2^-960..2^960, or a stored vertex not finite (R19b F5, F6)",
            ),
            Self::Refused(r) => write!(f, "placement refused: {r:?} (R19b G2 to G7)"),
            Self::TooManyInstances { count } => {
                write!(f, "{count} instances, more than 2^20 (R7)")
            }
            Self::TooManyGroups { count } => write!(f, "{count} groups, more than 2^16 (R7)"),
            Self::TooManyDamageRects { count } => {
                write!(f, "{count} damage rectangles, more than 2^16 (R7)")
            }
            Self::InvalidParent { group, parent } => write!(
                f,
                "group {group} has parent {parent}, which is not less than it (R13)"
            ),
            Self::GroupTooDeep { group, depth } => {
                write!(
                    f,
                    "group {group} nested at depth {depth}, more than 32 (R13)"
                )
            }
            Self::UnknownGroup { instance, group } => {
                write!(f, "instance {instance} names unknown group {group} (R12)")
            }
            Self::InstanceOffsetOutOfRange { instance, dx, dy } => write!(
                f,
                "instance {instance} offset ({dx}, {dy}) beyond 2^20 pixels (R7)"
            ),
            Self::GroupClipOffsetOutOfRange { group, dx, dy } => write!(
                f,
                "group {group} clip offset ({dx}, {dy}) beyond 2^20 pixels (R7)"
            ),
            Self::ClipOutOfRange { instance, rect } => write!(
                f,
                "instance {instance} clip {rect:?} has a coordinate beyond 2^30 (R7)"
            ),
            Self::DamageOutOfRange { index, rect } => write!(
                f,
                "damage rectangle {index} {rect:?} has a coordinate beyond 2^30 (R7)"
            ),
            Self::NotContiguous { group, instance } => write!(
                f,
                "instances of group {group} are not consecutive: instance {instance} reopens it (R15)"
            ),
            Self::UnknownRaster { raster, instance } => match instance {
                Some(k) => write!(f, "instance {k} refers to unknown raster {}", raster.0),
                None => write!(f, "unknown raster {}", raster.0),
            },
            Self::UnknownGroupClipRaster { group, raster } => write!(
                f,
                "group {group} clip refers to unknown raster {} (R13)",
                raster.0
            ),
            Self::TargetSizeMismatch { target, frame } => write!(
                f,
                "target is {}×{} but the frame surface is {}×{}",
                target.width, target.height, frame.width, frame.height
            ),
            Self::UnknownFlat(id) => write!(f, "unknown flat path {}", id.0),
            Self::InvalidFlatPath => write!(f, "flattened path fails the upload checks"),
            Self::PlacedOutOfRange => write!(
                f,
                "placement out of range: a row past G6 or a corner vertex beyond 2^20 (R19b)"
            ),
            Self::FlatIdsExhausted => {
                write!(f, "flat path ids exhausted: ids are never reused")
            }
            Self::NoImages => f.write_str("the renderer holds no images (R7)"),
            Self::ImageSize { width, height } => write!(
                f,
                "image size {width}×{height} outside 1..=8192, or more than 2^25 texels (R7)"
            ),
            Self::UnknownImage { image, paint } => match paint {
                Some(k) => write!(f, "paint {k} refers to unknown image {}", image.0),
                None => write!(f, "unknown image {}", image.0),
            },
            Self::TexelRectOutOfImage {
                rect,
                width,
                height,
            } => write!(
                f,
                "{rect:?} is empty or not inside the {width}×{height} image (R7)"
            ),
            Self::TexelBytes { expected, actual } => {
                write!(f, "{actual} bytes for a rectangle of {expected} (R7)")
            }
            Self::TexelRectUnaligned { rect } => write!(
                f,
                "{rect:?} of a coverage image does not begin and end on a multiple of 4 texels (R7)"
            ),
            Self::OutsideFormat { copy, why } => match copy {
                Some(k) => write!(f, "copy {k} from a texture refused: {why:?}"),
                None => write!(f, "import of a texture refused: {why:?}"),
            },
            Self::ImageBorrowed { image } => write!(f, "image {} is borrowed", image.0),
            Self::TooManyBorrowed { image } => {
                write!(f, "image {} not borrowed: too many are", image.0)
            }
            Self::PaintUnknownInstance { paint, instance } => {
                write!(f, "paint {paint} names unknown instance {instance} (R7)")
            }
            Self::PaintsOutOfOrder { paint, instance } => write!(
                f,
                "paint {paint} names instance {instance}, which is not above the previous paint's (R7)"
            ),
            Self::PaintSourceOutOfImage { paint, source } => write!(
                f,
                "paint {paint} source {source:?} is empty or not inside its image (R7)"
            ),
            Self::PaintEnlargement { paint, m } => {
                write!(f, "paint {paint} enlargement m = {m}, more than 8 (R7)")
            }
            Self::PaintOriginOutOfRange { paint, ax, ay } => write!(
                f,
                "paint {paint} origin ({ax}, {ay}) beyond 2^20 pixels (R7)"
            ),
            Self::ImageSizeMismatch {
                image,
                width,
                height,
                frame,
            } => write!(
                f,
                "image {} is {width}×{height} but the frame surface is {}×{} (R7)",
                image.0, frame.width, frame.height
            ),
            Self::RenderIntoCoverage { image } => {
                write!(f, "render into image {}, a coverage image (R7)", image.0)
            }
            Self::PaintReadsTarget { paint, image } => write!(
                f,
                "paint {paint} refers to image {}, which the render writes (R7)",
                image.0
            ),
            Self::GpuFailed => {
                f.write_str("the GPU ended the renderer's work in error (design/030)")
            }
        }
    }
}

impl core::error::Error for Error {}
