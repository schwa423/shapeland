// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Images on the GPU (design/024, section 2): a render into an image, and
//! a pass of the caller's own work on images, on the renderer's one queue.

use core::marker::PhantomData;

use objc2::rc::Retained;
use spinext_core::{Error, Frame, ImageId, Rect, SurfaceSize, TileSize, TimelineValue};

use crate::metal::{Buffer, CommandBuffer};
use crate::renderer::MetalRenderer;

/// A render into an image committed by [`MetalRenderer::render_to_image`].
///
/// It holds no pixels: they are the image's texels, for every later render
/// or pass that names the image. It holds the renderer's timeline, not the
/// renderer.
#[derive(Debug)]
#[must_use = "a render into an image is waited for through its token"]
pub struct ImageRender {
    value: TimelineValue,
}

impl ImageRender {
    /// The render's value on the renderer's timeline: once
    /// [`MetalRenderer::completed`] is at least it, the render has
    /// completed. When there was nothing to render (no damaged tile), the
    /// value issued when the call returned, as `InPlace::value`. Never
    /// polls, never blocks.
    pub fn value(&self) -> TimelineValue {
        self.value
    }

    /// Whether the render has finished on the GPU. Polls, never blocks.
    ///
    /// # Panics
    ///
    /// At a command buffer up to the render's that ended in error.
    pub fn is_complete(&self) -> bool {
        todo!("i5")
    }

    /// Waits until the render has completed.
    ///
    /// # Panics
    ///
    /// On an internal error: a command buffer that does not complete, or
    /// a set error word.
    pub fn wait(&self) {
        todo!("i5")
    }
}

/// Where an image lies, for the length of one [`ImagePass`].
#[derive(Clone, Debug)]
pub struct ImageRegion {
    /// The buffer that holds it, with others.
    pub buffer: Retained<Buffer>,
    /// The byte of texel (0, 0): for a colour image a multiple of four
    /// times [`crate::model::image::COLOR_ALIGN`].
    pub offset: usize,
    /// The bytes from a row to the next: four a texel of a colour image,
    /// and for a coverage image one a texel, padded to a multiple of four.
    pub row_bytes: usize,
    /// The image's size in texels.
    pub size: SurfaceSize,
}

/// A command buffer of the renderer's for the caller's own work on images:
/// it runs after every command buffer the renderer committed before it and
/// before every later one, so a later render sees what it wrote.
///
/// The images' pending uploads are at its head. The renderer is borrowed
/// until [`Self::commit`]; a pass dropped without it commits nothing and
/// leaves those uploads pending.
///
/// The caller must not commit the command buffer itself, leave an encoder
/// open, or write outside the regions of the images it named under
/// `writes`.
pub struct ImagePass<'a> {
    renderer: PhantomData<&'a mut MetalRenderer>,
}

impl core::fmt::Debug for ImagePass<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ImagePass").finish_non_exhaustive()
    }
}

impl ImagePass<'_> {
    /// The command buffer to encode into.
    pub fn command_buffer(&self) -> &CommandBuffer {
        let _ = self.renderer;
        todo!("i5")
    }

    /// Where `image` lies until [`Self::commit`]; `None` if the pass named
    /// it neither under `reads` nor under `writes`.
    pub fn region(&self, image: ImageId) -> Option<ImageRegion> {
        let _ = image;
        todo!("i5")
    }

    /// Commits the pass and returns its value.
    pub fn commit(self) -> TimelineValue {
        todo!("i5")
    }
}

impl MetalRenderer {
    /// Renders `frame` with `damage` in place of its own into the colour
    /// image `image`, whose size is the frame's surface: the pixels of D_T
    /// become its texels, and every other texel is left as it is. Encodes
    /// and commits as [`Self::render_in_place`] does, and waits only where
    /// that does; reads nothing back.
    ///
    /// # Errors
    ///
    /// The first of: the frame's (`validate_frame_with_images`); more than
    /// `MAX_DAMAGE_RECTS` rectangles in `damage`, then the first out of
    /// range; [`Error::UnknownImage`] for an image not held;
    /// [`Error::ImageSizeMismatch`]; [`Error::RenderIntoCoverage`];
    /// [`Error::PaintReadsTarget`]. Nothing is then committed and the image
    /// is unchanged.
    ///
    /// # Panics
    ///
    /// As [`Self::render_in_place`].
    pub fn render_to_image(
        &mut self,
        frame: &Frame,
        tile: TileSize,
        damage: &[Rect],
        image: ImageId,
    ) -> Result<ImageRender, Error> {
        let _ = (frame, tile, damage, image);
        todo!("i5")
    }

    /// Opens a pass that reads the images `reads` and writes the images
    /// `writes`; an image may be in both.
    ///
    /// # Errors
    ///
    /// [`Error::UnknownImage`] for the first image not held, `reads` before
    /// `writes`.
    pub fn image_pass(
        &mut self,
        reads: &[ImageId],
        writes: &[ImageId],
    ) -> Result<ImagePass<'_>, Error> {
        let _ = (reads, writes);
        todo!("i5")
    }
}
