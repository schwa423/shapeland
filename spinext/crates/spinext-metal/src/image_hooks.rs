// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Test hooks of images (design/024), re-exported from
//! [`crate::renderer::testing`]. Not a stable interface.
//!
//! The stage functions run one kernel alone on the GPU on buffers the
//! caller supplies, taking the arguments of the model's function for it in
//! [`crate::model::image`] and returning what that returns.

#![cfg(target_os = "macos")]

use core::ops::Range;

use spinext_core::ImageId;

use crate::model::composite::CompositeInputs;
use crate::model::image::{CopyRow, ImageInputs, UploadWord};
use crate::renderer::MetalRenderer;

/// What a renderer did with its image pool since it was made.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ImageLog {
    /// The pool's words.
    pub pool_words: u32,
    /// Times the pool grew after its first allocation.
    pub grows: u32,
    /// Writes made by the CPU in place, a new image's zeroing not counted.
    pub in_place: u64,
    /// Writes staged behind another command buffer, a new image's zeroing
    /// not counted.
    pub staged: u64,
    /// Upload dispatches encoded into a committed command buffer.
    pub upload_dispatches: u64,
    /// Growth copies encoded into a committed command buffer.
    pub copy_dispatches: u64,
}

/// The test hooks of a renderer's images.
pub trait ImageHooks {
    /// Makes the image pool `words` words long, so that a test can fill it.
    ///
    /// # Panics
    ///
    /// If an image was made already.
    fn force_image_pool(&mut self, words: u32);

    /// The pool's counts.
    fn image_log(&self) -> ImageLog;

    /// The pool's words that `image` holds; `None` if it is not held.
    fn image_words(&self, image: ImageId) -> Option<Range<u32>>;

    /// While `held`, every image counts as named by a command buffer in
    /// flight, so that a write is staged without a race, as
    /// [`crate::renderer::testing::Hooks::hold_early_set`] defers an early
    /// flush. A pool range released meanwhile is not given out.
    fn hold_images(&mut self, held: bool);

    /// While `on`, frames without paints are drawn with the image form of
    /// composite too. Prediction 4 is measured so.
    fn force_image_form(&mut self, on: bool);

    /// The image form of composite alone on the GPU, as the model's
    /// [`crate::model::image::composite_images`].
    fn run_composite_images(
        &mut self,
        inputs: &CompositeInputs<'_>,
        images: &ImageInputs<'_>,
        target: &mut [u32],
        counts: &mut [u32],
    );

    /// The upload kernel alone on the GPU, as the model's
    /// [`crate::model::image::upload`].
    fn run_upload(&mut self, words: &[UploadWord], pool: &mut [u32]);

    /// The growth copy alone on the GPU, as the model's
    /// [`crate::model::image::copy_live`].
    fn run_copy_live(&mut self, rows: &[CopyRow], words: u32, old: &[u32], new: &mut [u32]);
}

impl ImageHooks for MetalRenderer {
    fn force_image_pool(&mut self, words: u32) {
        let _ = words;
        todo!("i5")
    }

    fn image_log(&self) -> ImageLog {
        todo!("i5")
    }

    fn image_words(&self, image: ImageId) -> Option<Range<u32>> {
        let _ = image;
        todo!("i5")
    }

    fn hold_images(&mut self, held: bool) {
        let _ = held;
        todo!("i5")
    }

    fn force_image_form(&mut self, on: bool) {
        let _ = on;
        todo!("i5")
    }

    fn run_composite_images(
        &mut self,
        inputs: &CompositeInputs<'_>,
        images: &ImageInputs<'_>,
        target: &mut [u32],
        counts: &mut [u32],
    ) {
        let _ = (inputs, images, target, counts);
        todo!("i5")
    }

    fn run_upload(&mut self, words: &[UploadWord], pool: &mut [u32]) {
        let _ = (words, pool);
        todo!("i5")
    }

    fn run_copy_live(&mut self, rows: &[CopyRow], words: u32, old: &[u32], new: &mut [u32]) {
        let _ = (rows, words, old, new);
        todo!("i5")
    }
}
