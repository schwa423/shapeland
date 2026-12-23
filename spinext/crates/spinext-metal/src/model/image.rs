// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Images (design/024, sections 2 and 3): the image pool's bookkeeping,
//! the frame's image and paint rows, the image form of composite, the
//! upload and the growth copy, as plain Rust on every host.
//!
//! [`paint_value`], [`composite_images`], [`upload`] and [`copy_live`]
//! write what the kernels of the same work write, also on rows and words
//! no valid frame gives: every index is clamped or tested here where the
//! kernel clamps or tests it, so that no input reads or writes outside
//! the pool. [`Ranges`] and [`Uploads`] hold no Metal type and are the
//! renderer's own bookkeeping.

use core::ops::Range;

use spinext_core::{Frame, ImageDesc, ImageId, TexelRect, TimelineValue};

pub use crate::msl::{CopyRow, ImageRow, PaintRow, UploadWord};

use super::composite::{CompositeInputs, Level};
use super::place::FrameTables;

/// The words a colour image's first word is a multiple of: 256 bytes, a
/// multiple of the offset alignment of a buffer binding on every Metal
/// device, since a region is bound as a target. A coverage image is never
/// a target and starts on any word.
pub const COLOR_ALIGN: u32 = 64;

/// A frame's image and paint rows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImageTables {
    /// One row for each image the frame's paints name.
    pub images: Vec<ImageRow>,
    /// One row per paint, in the frame's order.
    pub paints: Vec<PaintRow>,
}

/// What the image form of composite reads besides [`CompositeInputs`].
#[derive(Clone, Copy, Debug)]
pub struct ImageInputs<'a> {
    /// The rows.
    pub tables: &'a ImageTables,
    /// The image pool.
    pub pool: &'a [u32],
}

/// The row of an image of `desc` whose texels start at the pool's word
/// `base`, in page 0.
pub fn image_row(desc: ImageDesc, base: u32) -> ImageRow {
    let _ = (desc, base);
    todo!("i5")
}

/// The image and paint rows of `frame`, `image_of` giving each image's
/// row and what it is; and, in `tables` ([`super::place::frame_tables`]'s
/// of the same frame), each painted instance's row changed so that place
/// and segment need not know of images:
///
/// - `reserved0` is the paint's index plus one;
/// - the clip rectangle is cut to the paint's footprint (R37);
/// - the colour word is alpha 255 for an image marked opaque, else 0: the
///   opaque skip reads only its alpha. A coverage image's colour is in its
///   paint row.
///
/// The rows of instances without a paint, the groups and the background
/// are left as they are. Checks nothing: the caller validates the frame.
pub fn image_tables(
    frame: &Frame,
    tables: &mut FrameTables,
    image_of: impl FnMut(ImageId) -> (ImageRow, ImageDesc),
) -> ImageTables {
    let _ = (frame, tables, image_of);
    todo!("i5")
}

/// R50: the value of paint row `paint` at surface pixel (`x`, `y`), after
/// the opaque mark and the clamp to alpha, as an `RGBA8` word; for a
/// coverage image, the value p in each of the four bytes.
///
/// The pixel is one of the paint's footprint; for any other, and for rows
/// no valid frame gives, the value is unspecified but the pool is read
/// inside its words only. In this order: `paint` is clamped to the last
/// paint row and the row's `image` to the last image row; m is the form's
/// low four bits, clamped to 8; texel columns and rows are clamped into
/// the source rectangle; the texel's word is clamped to the image's words
/// and then to the pool's.
///
/// # Panics
///
/// If there is no paint row, no image row or no pool word: composite calls
/// it only for an instance with a paint, and the caller binds none of the
/// three empty.
pub fn paint_value(images: &ImageInputs<'_>, paint: u32, x: i32, y: i32) -> u32 {
    let _ = (images, paint, x, y);
    todo!("i5")
}

/// The image form of [`super::composite::composite`]: the same on an
/// instance whose `reserved0` is 0; for any other, R38's source colour is
/// that of the paint whose index plus one it is.
pub fn composite_images<L: Level>(
    inp: &CompositeInputs<'_>,
    images: &ImageInputs<'_>,
    target: &mut [u32],
    counts: &mut [u32],
) {
    let _ = (inp, images, target, counts);
    todo!("i5")
}

/// The upload: each staged word's value written to the pool's word `at`.
/// A word whose `at` is not in the pool is not written. No two staged
/// words have the same `at` ([`Uploads`]).
pub fn upload(words: &[UploadWord], pool: &mut [u32]) {
    let _ = (words, pool);
    todo!("i5")
}

/// The growth copy: word i of `words`, which lies in the last row of
/// `rows` whose `first` is at most i, copies the old pool's word
/// `base + (i - first)` to the same word of `new`, and copies nothing when
/// that word is not in `old` or not in `new`. Rows are in ascending
/// `first`, the first one's 0.
pub fn copy_live(rows: &[CopyRow], words: u32, old: &[u32], new: &mut [u32]) {
    let _ = (rows, words, old, new);
    todo!("i5")
}

/// The image pool's ranges (design/024, section 2, "Growth" and
/// "Release"), in words: first fit, never compacted.
#[derive(Debug, Default)]
pub struct Ranges {}

impl Ranges {
    /// A pool of `words` words, all free.
    pub fn new(words: u32) -> Self {
        let _ = words;
        todo!("i5")
    }

    /// The pool's words.
    pub fn words(&self) -> u32 {
        todo!("i5")
    }

    /// Takes `words` words from the lowest multiple of `align` where that
    /// many are free, and returns their first; `None` if there is none. A
    /// range given back is free once the value it waits for is at most
    /// `completed`; free ranges that touch are one.
    pub fn take(&mut self, words: u32, align: u32, completed: TimelineValue) -> Option<u32> {
        let _ = (words, align, completed);
        todo!("i5")
    }

    /// Gives back the range taken at `base`. It is free once `until` is
    /// complete; with `None`, it waits for the next command buffer to be
    /// committed ([`Self::committed`]), as a range freed while a growth
    /// copy is not yet encoded does.
    ///
    /// # Panics
    ///
    /// If no range is taken there.
    pub fn give(&mut self, base: u32, until: Option<TimelineValue>) {
        let _ = (base, until);
        todo!("i5")
    }

    /// A command buffer that a range given back with `None` waits for was
    /// committed with `value`.
    pub fn committed(&mut self, value: TimelineValue) {
        let _ = value;
        todo!("i5")
    }

    /// Makes the pool `words` words long; the words it gains are free.
    ///
    /// # Panics
    ///
    /// If the pool is longer already.
    pub fn grow(&mut self, words: u32) {
        let _ = words;
        todo!("i5")
    }

    /// The ranges taken and not given back, ascending: what a growth
    /// copies.
    pub fn live(&self) -> Vec<Range<u32>> {
        todo!("i5")
    }
}

/// The uploads staged and not yet encoded (design/024, section 2, O3 and
/// "One dispatch for a command buffer's uploads").
///
/// For each image, no two of its pending words have the same destination:
/// a later write drops the words of earlier ones that it covers.
#[derive(Debug, Default)]
pub struct Uploads {}

impl Uploads {
    /// No upload pending.
    pub fn new() -> Self {
        todo!("i5")
    }

    /// Stages a write of `rect` of `image`, whose row is `row`, behind the
    /// image's pending ones. `bytes` is as `Renderer::write_image` takes
    /// it, and the write is valid (`ImageDesc::validate_write`). A row's
    /// last word of a coverage image holds 0 past the image's edge.
    pub fn stage(
        &mut self,
        image: ImageId,
        row: &ImageRow,
        desc: ImageDesc,
        rect: TexelRect,
        bytes: &[u8],
    ) {
        let _ = (image, row, desc, rect, bytes);
        todo!("i5")
    }

    /// Whether an upload to `image` is pending.
    pub fn is_pending(&self, image: ImageId) -> bool {
        let _ = image;
        todo!("i5")
    }

    /// Removes the pending uploads of `images` and returns their words,
    /// in no particular order: the staged words of one dispatch.
    pub fn take(&mut self, images: &[ImageId]) -> Vec<UploadWord> {
        let _ = images;
        todo!("i5")
    }

    /// Drops the pending uploads of a released image.
    pub fn forget(&mut self, image: ImageId) {
        let _ = image;
        todo!("i5")
    }
}
