// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Images on the GPU (design/024, section 2): a render into an image, and
//! a pass of the caller's own work on images, on the renderer's one queue;
//! and the image pool that holds them (`ImagePool`).
//!
//! **Who writes what, and when** (design/014's I2: the CPU writes a buffer
//! only once the GPU is done with it):
//!
//! | Buffer | The CPU writes it | Once |
//! |---|---|---|
//! | the image pool | an image's own words, by a write or a new image's zeroing | the image's busy-until is complete, no upload to it is pending and no growth copy is pending; a new image's words are free only when the last user of theirs is complete |
//! | the pool a growth replaced | never again | |
//! | a growth copy's table | when made, for one command buffer | never rewritten |
//! | a buffer of staged words | whole | its busy-until, the value of the command buffer that last read it, is complete; if none is, another buffer is made |
//! | a frame's image and paint rows | whole | its frame slot is reclaimed, as the frame's other tables |
//!
//! Each busy-until is given where the command buffer is committed
//! (`ImagePool::committed`), to every image when the growth copy is in
//! it, since the copy writes them all.

use core::ops::Range;
use std::collections::BTreeMap;

use objc2::rc::Retained;
use objc2_metal::{
    MTLBuffer, MTLCommandBuffer, MTLCommandBufferStatus, MTLCommandEncoder, MTLDevice,
    MTLResourceOptions,
};
use spinext_core::{
    Error, Frame, ImageDesc, ImageId, Rect, SurfaceSize, TexelRect, TileSize, TimelineValue,
    validate_frame_with_images,
};

use crate::batch::{Arg, Grown, overwrite, run, write_at, zero_at};
use crate::image_hooks::ImageLog;
use crate::kernels::{Kernels, bytes_of};
use crate::metal::{
    Buffer, CommandBuffer, Device, compute_encoder, is_finished, shared_buffer, wait,
};
use crate::model::image::{
    self, ImageRow, Ranges, Uploads, align_of, copy_table, grown_words, write_rows,
};
use crate::msl::{CopyParams, UploadParams};
use crate::renderer::{ErrorWords, MetalRenderer, SharedTimeline};

/// The words of the first image pool, unless its first image needs more:
/// 256 KB. Chosen, not measured; the pool doubles from there.
const POOL_WORDS: u32 = 1 << 16;

/// The longest buffer of staged words kept for a later upload; a longer one
/// is let go with the command buffer that reads it. Chosen, not measured.
const KEPT_STAGED_BYTES: usize = 16 << 20;

/// An image held.
struct Held {
    desc: ImageDesc,
    row: ImageRow,
    /// The value of the last command buffer that named the image, or that
    /// held a growth copy: the CPU writes the image in place, and its range
    /// is given out again, only once it is complete.
    busy_until: TimelineValue,
}

/// A growth copy not yet in a committed command buffer.
struct PendingCopy {
    /// The pool the images are in: the one before the first growth since
    /// the last copy. No later growth's pool holds anything until a copy
    /// has run, so one copy serves them all.
    old: Retained<Buffer>,
    /// The ranges live images held at that growth.
    live: Vec<Range<u32>>,
}

/// A shared buffer the CPU writes staged words into.
struct Staged {
    buffer: Grown,
    /// The value of the command buffer that last read it.
    busy_until: TimelineValue,
}

/// What the head of a command buffer that names images holds of theirs:
/// given to [`ImagePool::committed`] once it is committed, or dropped with
/// it.
#[derive(Default)]
pub(crate) struct Head {
    named: Vec<ImageId>,
    /// Whether the pending growth copy is in it.
    copied: bool,
    /// The buffer of staged words its upload reads.
    staged: Option<usize>,
    /// Whether an encoder was made for them.
    pub(crate) encoded: bool,
    /// Metal buffers created and bytes written, for the frame's log.
    pub(crate) buffers_created: u32,
    pub(crate) bytes_uploaded: u64,
}

/// The images a renderer holds and the buffer their texels are in
/// (design/024, sections 2 and 3).
#[derive(Default)]
pub(crate) struct ImagePool {
    /// The id the next image gets; ids are never reused.
    next_id: u32,
    held: BTreeMap<ImageId, Held>,
    /// The pool, of `ranges`' words; `None` before it is first needed.
    buffer: Option<Retained<Buffer>>,
    ranges: Ranges,
    uploads: Uploads,
    copy: Option<PendingCopy>,
    staged: Vec<Staged>,
    /// See `ImageHooks::hold_images`: whether every image counts as busy,
    /// and the ranges released meanwhile, each with what it waits for.
    hold: bool,
    held_back: Vec<(u32, Option<TimelineValue>)>,
    /// See `ImageHooks::force_image_form`.
    pub(crate) force_form: bool,
    log: ImageLog,
}

impl ImagePool {
    fn unknown(image: ImageId) -> Error {
        Error::UnknownImage { image, paint: None }
    }

    /// What `image` is; `None` if it is not held.
    pub(crate) fn desc(&self, image: ImageId) -> Option<ImageDesc> {
        self.held.get(&image).map(|h| h.desc)
    }

    /// The row and the description of a held image.
    ///
    /// # Panics
    ///
    /// If it is not held: validation refuses a frame that names one.
    pub(crate) fn row(&self, image: ImageId) -> (ImageRow, ImageDesc) {
        let h = &self.held[&image];
        (h.row, h.desc)
    }

    /// The pool and its words, made if no image was.
    pub(crate) fn pool(&mut self, device: &Device) -> (Retained<Buffer>, u32) {
        if self.buffer.is_none() {
            self.grow(device, POOL_WORDS);
        }
        let buffer = self.buffer.clone().expect("made above");
        (buffer, self.ranges.words())
    }

    /// Makes the pool `words` words long, its first buffer or a larger one;
    /// the copy of what the live images hold is left pending.
    fn grow(&mut self, device: &Device, words: u32) {
        let new = device
            .newBufferWithLength_options(4 * words as usize, MTLResourceOptions::StorageModeShared)
            .expect("an image pool's buffer");
        if let Some(old) = self.buffer.replace(new) {
            self.log.grows += 1;
            let live = self.ranges.live();
            if self.copy.is_none() && !live.is_empty() {
                self.copy = Some(PendingCopy { old, live });
                // A range held back is among the live ones, so the copy
                // writes it.
                for (_, until) in &mut self.held_back {
                    *until = None;
                }
            }
        }
        self.ranges.grow(words);
        self.log.pool_words = words;
    }

    /// An image of the valid `desc`, every texel zero.
    fn create(&mut self, device: &Device, desc: ImageDesc, completed: TimelineValue) -> ImageId {
        let id = ImageId(self.next_id);
        self.next_id = self
            .next_id
            .checked_add(1)
            .expect("image ids exhausted: ids are never reused");
        let mut row = image::image_row(desc, 0);
        let align = align_of(desc.kind);
        row.base = match self.ranges.take(row.words, align, completed) {
            Some(base) => base,
            None => {
                let first = self.buffer.is_none();
                let words = grown_words(self.ranges.words(), row.words, align);
                self.grow(device, if first { words.max(POOL_WORDS) } else { words });
                self.ranges
                    .take(row.words, align, completed)
                    .expect("internal error: the pool was grown for these words")
            }
        };
        if self.copy.is_some() {
            self.uploads.stage_zeros(id, &row);
        } else {
            // No command buffer uses the range: whatever did is complete,
            // or the range would not be free.
            let buffer = self.buffer.as_ref().expect("a range was taken");
            zero_at(buffer, 4 * row.base as usize, 4 * row.words as usize);
        }
        let busy_until = TimelineValue::ZERO;
        self.held.insert(
            id,
            Held {
                desc,
                row,
                busy_until,
            },
        );
        id
    }

    /// Writes `bytes` to `rect` of `image`: in place when nothing the GPU
    /// has yet to do names the image and no upload to it is pending, else
    /// staged behind those (O3).
    fn write(
        &mut self,
        image: ImageId,
        rect: TexelRect,
        bytes: &[u8],
        completed: TimelineValue,
    ) -> Result<(), Error> {
        let h = self.held.get(&image).ok_or(Self::unknown(image))?;
        h.desc.validate_write(rect, bytes.len())?;
        let idle = !self.hold && h.busy_until <= completed;
        if !idle || self.copy.is_some() || self.uploads.is_pending(image) {
            self.uploads.stage(image, &h.row, h.desc, rect, bytes);
            self.log.staged += 1;
            return Ok(());
        }
        let buffer = self.buffer.as_ref().expect("an image is held");
        for (at, line) in write_rows(&h.row, h.desc, rect, bytes) {
            let at = 4 * at as usize;
            write_at(buffer, at, line);
            zero_at(
                buffer,
                at + line.len(),
                line.len().next_multiple_of(4) - line.len(),
            );
        }
        self.log.in_place += 1;
        Ok(())
    }

    /// Forgets `image`; its range is given out again once every command
    /// buffer that named it, and a growth copy that writes it, is complete.
    fn release(&mut self, image: ImageId) -> Result<(), Error> {
        let h = self.held.remove(&image).ok_or(Self::unknown(image))?;
        self.uploads.forget(image);
        // The pending copy will have a value above the image's own.
        let until = self.copy.is_none().then_some(h.busy_until);
        if self.hold {
            self.held_back.push((h.row.base, until));
        } else {
            self.ranges.give(h.row.base, until);
        }
        Ok(())
    }

    /// Encodes into `command_buffer`, which will name the images `named`,
    /// the pending growth copy and then their pending uploads: one dispatch
    /// each, in one encoder, or nothing where there is nothing. What is
    /// pending stays so until [`Self::committed`].
    pub(crate) fn encode_head(
        &mut self,
        k: &Kernels,
        command_buffer: &CommandBuffer,
        mut named: Vec<ImageId>,
        completed: TimelineValue,
    ) -> Head {
        named.sort_unstable();
        named.dedup();
        let mut head = Head::default();
        if named.is_empty() {
            return head;
        }
        let words = self.uploads.words(&named);
        head.named = named;
        if self.copy.is_none() && words.is_empty() {
            return head;
        }
        let pool = self.buffer.as_ref().expect("an image is held");
        let encoder = compute_encoder(command_buffer);
        head.encoded = true;
        if let Some(copy) = &self.copy {
            let (rows, words) = copy_table(&copy.live);
            let params = CopyParams {
                rows: rows.len() as u32,
                words,
                old_words: (copy.old.length() / 4) as u32,
                pad: 0,
            };
            let table = shared_buffer(&k.device, bytes_of(&rows));
            head.buffers_created += 1;
            head.bytes_uploaded += size_of_val(&rows[..]) as u64;
            let args = [
                Arg::Buf(&table),
                Arg::Bytes(bytes_of(core::slice::from_ref(&params))),
                Arg::Buf(&copy.old),
                Arg::Buf(pool),
            ];
            run(&encoder, &k.image_copy, &args, words as usize);
            head.copied = true;
        }
        if !words.is_empty() {
            let free = self.staged.iter().position(|s| s.busy_until <= completed);
            let index = free.unwrap_or_else(|| {
                self.staged.push(Staged {
                    buffer: Grown::shared(),
                    busy_until: TimelineValue::ZERO,
                });
                self.staged.len() - 1
            });
            let bytes = size_of_val(&words[..]);
            let staged =
                self.staged[index]
                    .buffer
                    .reserve(&k.device, bytes, &mut head.buffers_created);
            write_at(&staged, 0, &words);
            head.bytes_uploaded += bytes as u64;
            let params = UploadParams {
                words: words.len() as u32,
                pool_words: self.ranges.words(),
            };
            let args = [
                Arg::Buf(&staged),
                Arg::Bytes(bytes_of(core::slice::from_ref(&params))),
                Arg::Buf(pool),
            ];
            run(&encoder, &k.image_upload, &args, words.len());
            head.staged = Some(index);
        }
        encoder.endEncoding();
        head
    }

    /// The command buffer that holds `head` was committed with `value`.
    pub(crate) fn committed(&mut self, head: Head, value: TimelineValue) {
        if head.copied {
            for h in self.held.values_mut() {
                h.busy_until = value;
            }
            self.ranges.committed(value);
            for (_, until) in &mut self.held_back {
                until.get_or_insert(value);
            }
            self.copy = None;
            self.log.copy_dispatches += 1;
        }
        for image in &head.named {
            let h = self.held.get_mut(image);
            h.expect("a named image is held").busy_until = value;
        }
        if let Some(index) = head.staged {
            for &image in &head.named {
                self.uploads.forget(image);
            }
            self.log.upload_dispatches += 1;
            self.staged[index].busy_until = value;
            if self.staged[index].buffer.length() > KEPT_STAGED_BYTES {
                self.staged.swap_remove(index);
            }
        }
    }

    /// Forgets every image and what is pending for them (design/030,
    /// section 3), every command buffer that named one having finished.
    /// The next id, the pool's buffer and the counts stay; a new image is
    /// zeroed when made.
    pub(crate) fn reset(&mut self) {
        self.held.clear();
        self.ranges = Ranges::new(self.ranges.words());
        self.uploads = Uploads::default();
        self.copy = None;
        self.held_back.clear();
    }

    /// [`overwrite`]s the pool with `word`.
    pub(crate) fn overwrite(&self, word: u32) {
        if let Some(buffer) = &self.buffer {
            overwrite(buffer, word);
        }
    }

    /// See `ImageHooks::force_image_pool`.
    pub(crate) fn force_words(&mut self, device: &Device, words: u32) {
        assert!(
            self.next_id == 0 && self.buffer.is_none(),
            "an image was made already"
        );
        self.grow(device, words);
    }

    /// See `ImageHooks::hold_images`.
    pub(crate) fn hold(&mut self, held: bool) {
        self.hold = held;
        if !held {
            for (base, until) in self.held_back.drain(..) {
                self.ranges.give(base, until);
            }
        }
    }

    /// See `ImageHooks::image_log`.
    pub(crate) fn log(&self) -> ImageLog {
        self.log
    }
}

/// A render into an image committed by [`MetalRenderer::render_to_image`].
///
/// It holds no pixels: they are the image's texels, for every later render
/// or pass that names the image. It holds the renderer's timeline, not the
/// renderer.
#[must_use = "a render into an image is waited for through its token"]
pub struct ImageRender {
    value: TimelineValue,
    timeline: SharedTimeline,
    /// `None` when there was nothing to render.
    command_buffer: Option<Retained<CommandBuffer>>,
    /// `None` when there was nothing to render.
    error: Option<ErrorWords>,
}

impl core::fmt::Debug for ImageRender {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ImageRender")
            .field("value", &self.value)
            .finish_non_exhaustive()
    }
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

    /// Whether the render has completed on the GPU; false for good once a
    /// failed command buffer lost it (design/030). Polls, never blocks.
    pub fn is_complete(&self) -> bool {
        self.timeline.poll_for(self.value)
    }

    /// The render's GPU time in seconds: from the start to the end of its
    /// command buffer, as the driver records them. `None` until the GPU has
    /// finished it; 0 at once when there was nothing to render. Never blocks,
    /// and reads nothing of the GPU's: a render whose time nobody asks for
    /// costs what it would without this call.
    ///
    /// It is the time of the command buffer, which also holds what waited
    /// for the next one when the render was issued, whoever asked for it: the
    /// fills that were queued, whether or not the frame draws them, the copy
    /// of all images into a pool that has grown, and the uploads into the
    /// images that this render draws or writes. What was committed apart is
    /// not in the time: fills flushed before the render, and a fill over the
    /// piece capacity.
    ///
    /// It asks this command buffer alone. A poll of the timeline, as
    /// [`Self::is_complete`] makes, panics at whichever command buffer failed,
    /// also one committed after this render, and a time that is good would be
    /// lost with it.
    ///
    /// # Errors
    ///
    /// The driver's text if this command buffer ended in error, at every
    /// call. The error words that [`Self::wait`] checks are not read.
    pub fn gpu_seconds(&self) -> Result<Option<f64>, String> {
        let Some(commands) = &self.command_buffer else {
            return Ok(Some(0.0));
        };
        if !is_finished(commands) {
            return Ok(None);
        }
        if commands.status() == MTLCommandBufferStatus::Error {
            // It has finished, so this returns at once, with the text. It
            // counts as a wait, which is why the good ones do not come here.
            wait(commands)?;
        }
        Ok(Some(commands.GPUEndTime() - commands.GPUStartTime()))
    }

    /// Waits until the render has completed.
    ///
    /// # Panics
    ///
    /// Where [`Self::try_wait`] fails, and on an internal error: a set
    /// error word.
    pub fn wait(&self) {
        self.timeline.or_panic(self.try_wait());
    }

    /// [`Self::wait`], a failed command buffer an error.
    ///
    /// # Errors
    ///
    /// [`Error::GpuFailed`] from a failed command buffer until the
    /// renderer recovers ([`MetalRenderer::recover`]), and for good if it
    /// lost the render.
    ///
    /// # Panics
    ///
    /// On an internal error: a set error word.
    pub fn try_wait(&self) -> Result<(), Error> {
        self.timeline.check_kept(&[self.value])?;
        self.timeline.try_wait_until(self.value)?;
        if let Some(error) = &self.error {
            error.check();
        }
        Ok(())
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
    renderer: &'a mut MetalRenderer,
    command_buffer: Retained<CommandBuffer>,
    head: Head,
}

impl core::fmt::Debug for ImagePass<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ImagePass")
            .field("images", &self.head.named)
            .finish_non_exhaustive()
    }
}

impl ImagePass<'_> {
    /// The command buffer to encode into.
    pub fn command_buffer(&self) -> &CommandBuffer {
        &self.command_buffer
    }

    /// Where `image` lies until [`Self::commit`]; `None` if the pass named
    /// it neither under `reads` nor under `writes`.
    pub fn region(&self, image: ImageId) -> Option<ImageRegion> {
        if self.head.named.binary_search(&image).is_err() {
            return None;
        }
        let images = &self.renderer.images;
        let (row, desc) = images.row(image);
        Some(ImageRegion {
            buffer: images.buffer.clone().expect("an image is held"),
            offset: 4 * row.base as usize,
            row_bytes: 4 * row.stride as usize,
            size: SurfaceSize::new(desc.width, desc.height),
        })
    }

    /// Commits the pass and returns its value, which is lost if a command
    /// buffer before it failed ([`MetalRenderer::is_lost`]). Never polls.
    pub fn commit(self) -> TimelineValue {
        self.command_buffer.commit();
        let value = self.renderer.timeline.commit(self.command_buffer);
        self.renderer.images.committed(self.head, value);
        value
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
    /// is unchanged. Before them all [`Error::GpuFailed`], as
    /// [`Self::render_in_place`].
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
        self.timeline.check()?;
        validate_frame_with_images(
            frame,
            |id| self.header_of(id).is_some(),
            |id| self.images.desc(id),
        )?;
        image::validate_render_into(frame, damage, image, self.images.desc(image))?;
        self.count_reads_and_waits(|r| {
            let rendered = r.render_unwaited(frame, tile, damage, Some(image))?;
            let timeline = r.timeline.clone();
            Ok(match rendered {
                Some(u) => ImageRender {
                    value: u.value,
                    timeline,
                    command_buffer: Some(u.command_buffer),
                    error: Some(u.error),
                },
                None => ImageRender {
                    value: timeline.issued(),
                    timeline,
                    command_buffer: None,
                    error: None,
                },
            })
        })
    }

    /// Opens a pass that reads the images `reads` and writes the images
    /// `writes`; an image may be in both.
    ///
    /// # Errors
    ///
    /// [`Error::GpuFailed`] at a failed command buffer, seen here or
    /// before (design/030); [`Error::UnknownImage`] for the first image not
    /// held, `reads` before `writes`.
    pub fn image_pass(
        &mut self,
        reads: &[ImageId],
        writes: &[ImageId],
    ) -> Result<ImagePass<'_>, Error> {
        self.timeline.check()?;
        let named: Vec<ImageId> = reads.iter().chain(writes).copied().collect();
        if let Some(&image) = named.iter().find(|&&i| self.images.desc(i).is_none()) {
            return Err(ImagePool::unknown(image));
        }
        let command_buffer = self.kernels.command_buffer();
        let completed = self.timeline.try_poll()?;
        let head = self
            .images
            .encode_head(&self.kernels, &command_buffer, named, completed);
        Ok(ImagePass {
            renderer: self,
            command_buffer,
            head,
        })
    }

    /// [`spinext_core::Renderer::create_image`].
    pub(crate) fn make_image(&mut self, desc: ImageDesc) -> Result<ImageId, Error> {
        self.timeline.check()?;
        desc.validate()?;
        let completed = self.timeline.try_poll()?;
        Ok(self.images.create(&self.kernels.device, desc, completed))
    }

    /// [`spinext_core::Renderer::write_image`].
    pub(crate) fn upload_to_image(
        &mut self,
        image: ImageId,
        rect: TexelRect,
        bytes: &[u8],
    ) -> Result<(), Error> {
        let completed = self.timeline.try_poll()?;
        self.images.write(image, rect, bytes, completed)
    }

    /// [`spinext_core::Renderer::release_image`].
    pub(crate) fn drop_image(&mut self, image: ImageId) -> Result<(), Error> {
        self.images.release(image)
    }
}
