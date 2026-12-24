// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Images from outside (design/028, sections 3 and 5) in the renderer's
//! bookkeeping, as plain Rust on every host: which command buffer reads a
//! producer's texture, and the done value after which none does.
//!
//! - **Copied.** A copy is an upload whose words come from a texture and not
//!   from the caller's bytes: a command buffer of its own, committed at once,
//!   with the pending growth copy and the pending uploads of its images at
//!   its head, as a pass that writes them has.
//! - **In place.** An imported texture is an image only while it is
//!   borrowed. The value it is given back with is that of the last command
//!   buffer that named it.
//!
//! [`OutsideModel`] keeps this against a [`Timeline`] over a
//! [`ScriptedQueue`], with the image pool's own [`Ranges`] and [`Uploads`].
//! A command buffer reads and writes the pool and the textures when a test
//! lets it finish, not when it is committed, so an access in the wrong order
//! gives wrong texels.

use core::ops::Range;
use std::collections::{BTreeMap, VecDeque};

use spinext_core::{Error, ImageDesc, ImageId, ImageKind, OutsideRefusal, TexelRect};

use super::image::{
    CopyRow, ImageRow, Ranges, UploadWord, Uploads, align_of, copy_live, copy_table, grown_words,
    image_row, upload,
};
use super::timeline::{QueueError, ScriptedQueue, Timeline, TimelineValue};

/// The images borrowed at one time (design/028, section 5).
pub const MAX_BORROWED: usize = 8;

/// A producer's texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TextureId(pub u32);

/// What a texture's texels are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextureFormat {
    /// Four bytes r, g, b, a: `RGBA8Unorm`.
    Rgba8,
    /// Four bytes b, g, r, a: `BGRA8Unorm`. Each channel is read as that
    /// channel of the image.
    Bgra8,
    /// One byte: `R8Unorm`.
    R8,
    /// Any other, and any texture that the renderer cannot read as section 3
    /// asks. Four bytes a texel here, which nothing reads.
    Other,
}

impl TextureFormat {
    fn texel_bytes(self) -> usize {
        if self == Self::R8 { 1 } else { 4 }
    }

    fn suits(self, kind: ImageKind) -> bool {
        matches!(
            (self, kind),
            (Self::Rgba8 | Self::Bgra8, ImageKind::Color) | (Self::R8, ImageKind::Coverage)
        )
    }
}

/// What a texture is, apart from its texels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TextureDesc {
    /// Width in texels.
    pub width: u32,
    /// Height in texels.
    pub height: u32,
    /// Its format.
    pub format: TextureFormat,
}

/// A rectangle to copy from a texture into an image.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ImageCopy {
    /// The image, one of the image pool.
    pub image: ImageId,
    /// The rectangle, in the image's texels.
    pub rect: TexelRect,
    /// The texture.
    pub from: TextureId,
    /// The texel (x, y) of the texture that goes to the rectangle's first.
    pub origin: (u32, u32),
}

/// Checks the copies of one call in list order, each in the order of
/// [`OutsideRefusal`]'s variants, and returns the first refusal, an
/// [`Error::OutsideFormat`] with the copy's index. `image_of` says what an
/// image of the pool is, `None` for any other id.
pub fn validate_copies(
    copies: &[ImageCopy],
    mut image_of: impl FnMut(ImageId) -> Option<ImageDesc>,
    mut texture_of: impl FnMut(TextureId) -> TextureDesc,
) -> Result<(), Error> {
    for (k, c) in copies.iter().enumerate() {
        let refused = |why| Error::OutsideFormat { copy: Some(k), why };
        let desc = image_of(c.image).ok_or(refused(OutsideRefusal::Image))?;
        let r = c.rect;
        let (w, h) = (r.u1.saturating_sub(r.u0), r.v1.saturating_sub(r.v0));
        // The bytes `validate_write` expects wherever it looks at them.
        let bytes = (w as usize)
            .wrapping_mul(h as usize)
            .wrapping_mul(desc.kind.texel_bytes());
        if desc.validate_write(r, bytes).is_err() {
            return Err(refused(OutsideRefusal::Rect));
        }
        let mut earlier = copies[..k].iter().filter(|e| e.image == c.image);
        if earlier.any(|e| {
            let e = e.rect;
            e.u0 < r.u1 && r.u0 < e.u1 && e.v0 < r.v1 && r.v0 < e.v1
        }) {
            return Err(refused(OutsideRefusal::Overlap));
        }
        let t = texture_of(c.from);
        if !t.format.suits(desc.kind) {
            return Err(refused(OutsideRefusal::Format));
        }
        let inside = |from: u32, n: u32, side: u32| from.checked_add(n).is_some_and(|e| e <= side);
        if !(inside(c.origin.0, w, t.width) && inside(c.origin.1, h, t.height)) {
            return Err(refused(OutsideRefusal::Extent));
        }
    }
    Ok(())
}

#[derive(Debug)]
struct Texture {
    desc: TextureDesc,
    texels: Vec<u8>,
}

impl Texture {
    /// The texels of a rectangle, row by row, as an image holds them.
    fn read(&self, (x, y): (u32, u32), width: u32, height: u32) -> Vec<u8> {
        let texel = self.desc.format.texel_bytes();
        let line = texel * width as usize;
        let mut out = Vec::with_capacity(line * height as usize);
        for row in y..y + height {
            let first = texel * (row as usize * self.desc.width as usize + x as usize);
            out.extend_from_slice(&self.texels[first..first + line]);
        }
        if self.desc.format == TextureFormat::Bgra8 {
            for t in out.as_chunks_mut::<4>().0 {
                t.swap(0, 2);
            }
        }
        out
    }
}

/// An image of the pool.
#[derive(Clone, Copy, Debug)]
struct Held {
    desc: ImageDesc,
    row: ImageRow,
    /// The value of the last command buffer that named it or held a growth
    /// copy.
    busy_until: TimelineValue,
}

/// An imported texture.
#[derive(Clone, Copy, Debug)]
struct Imported {
    texture: TextureId,
    borrowed: bool,
    /// The value of the last command buffer that named it.
    named: TimelineValue,
}

/// A pool replaced, and the ranges the images held in it.
#[derive(Debug)]
struct Growth {
    old: usize,
    live: Vec<Range<u32>>,
}

/// What a command buffer does when it runs. `pool` is an index of
/// `OutsideModel::pools`.
#[derive(Debug)]
enum Work {
    Grow {
        old: usize,
        pool: usize,
        rows: Vec<CopyRow>,
        words: u32,
    },
    Upload {
        pool: usize,
        words: Vec<UploadWord>,
    },
    Copy {
        pool: usize,
        held: Held,
        copy: ImageCopy,
    },
    ReadPool {
        pool: usize,
        held: Held,
        image: ImageId,
    },
    ReadTexture {
        texture: TextureId,
        image: ImageId,
    },
}

/// A word of a pool that nothing has written: it shows where a zeroing or a
/// copy is missing.
const UNWRITTEN: u32 = 0xDEAD_BEEF;

/// The renderer's images, a producer's textures and the queue between them.
///
/// Every operation is total but for a [`TextureId`] that the model did not
/// return, which panics.
#[derive(Debug)]
pub struct OutsideModel {
    timeline: Timeline<ScriptedQueue>,
    /// The command buffers that have not run, in commit order.
    queued: VecDeque<(TimelineValue, Vec<Work>)>,
    textures: Vec<Texture>,
    /// Every pool made, the one in use last.
    pools: Vec<Vec<u32>>,
    ranges: Ranges,
    uploads: Uploads,
    growth: Option<Growth>,
    /// The id the next image gets; ids are never reused.
    next_id: u32,
    held: BTreeMap<ImageId, Held>,
    imported: BTreeMap<ImageId, Imported>,
    /// What each render read of each image.
    read: BTreeMap<(TimelineValue, ImageId), Vec<u8>>,
}

impl OutsideModel {
    /// A renderer whose image pool has `words` words.
    pub fn new(words: u32) -> Self {
        Self {
            timeline: Timeline::new(ScriptedQueue::new()),
            queued: VecDeque::new(),
            textures: Vec::new(),
            pools: vec![vec![UNWRITTEN; words as usize]],
            ranges: Ranges::new(words),
            uploads: Uploads::new(),
            growth: None,
            next_id: 0,
            held: BTreeMap::new(),
            imported: BTreeMap::new(),
            read: BTreeMap::new(),
        }
    }

    // ---------------------------------------------------- the producer

    /// Makes a texture of zeros.
    pub fn texture(&mut self, desc: TextureDesc) -> TextureId {
        let texels = desc.width as usize * desc.height as usize;
        self.textures.push(Texture {
            desc,
            texels: vec![0; texels * desc.format.texel_bytes()],
        });
        TextureId(self.textures.len() as u32 - 1)
    }

    /// Writes every texel of a texture at once, as a producer may while no
    /// content of its own is in use, and as this model lets it at any time.
    ///
    /// # Panics
    ///
    /// If `texels` is not the texture's size.
    pub fn produce(&mut self, texture: TextureId, texels: &[u8]) {
        self.textures[texture.0 as usize]
            .texels
            .copy_from_slice(texels);
    }

    // ------------------------------------------------------- the queue

    /// Lets the command buffer of `value` finish. The queue is serial, so it
    /// and every earlier one have then run. The statuses of earlier ones are
    /// not changed, so [`Self::completed`] waits for theirs.
    pub fn finish(&mut self, value: TimelineValue) -> Result<(), QueueError> {
        self.timeline.source_mut().finish(value.get())?;
        while self.queued.front().is_some_and(|(v, _)| *v <= value) {
            let (value, work) = self.queued.pop_front().expect("seen above");
            for w in work {
                self.run(value, w);
            }
        }
        Ok(())
    }

    /// The completed value, after a poll.
    pub fn completed(&mut self) -> TimelineValue {
        self.timeline.poll()
    }

    /// The value of the last command buffer committed.
    pub fn issued(&self) -> TimelineValue {
        self.timeline.issued()
    }

    fn run(&mut self, value: TimelineValue, work: Work) {
        match work {
            Work::Grow {
                old,
                pool,
                rows,
                words,
            } => {
                // Whatever read the old pool was committed earlier.
                let old = core::mem::take(&mut self.pools[old]);
                copy_live(&rows, words, &old, &mut self.pools[pool]);
            }
            Work::Upload { pool, words } => upload(&words, &mut self.pools[pool]),
            Work::Copy { pool, held, copy } => {
                let r = copy.rect;
                let texture = &self.textures[copy.from.0 as usize];
                let texels = texture.read(copy.origin, r.u1 - r.u0, r.v1 - r.v0);
                let words = words_of(copy.image, &held, r, &texels);
                upload(&words, &mut self.pools[pool]);
            }
            Work::ReadPool { pool, held, image } => {
                let Held { desc, row, .. } = held;
                let words = &self.pools[pool][row.base as usize..][..row.words as usize];
                let line = desc.width as usize * desc.kind.texel_bytes();
                let texels = words.chunks_exact(row.stride as usize).flat_map(|words| {
                    let bytes = words.iter().flat_map(|w| w.to_le_bytes());
                    bytes.take(line)
                });
                self.read.insert((value, image), texels.collect());
            }
            Work::ReadTexture { texture, image } => {
                let t = &self.textures[texture.0 as usize];
                let texels = t.read((0, 0), t.desc.width, t.desc.height);
                self.read.insert((value, image), texels);
            }
        }
    }

    /// Commits a command buffer that names the pool's images `named` and
    /// does `then`, with what is pending of theirs at its head.
    fn commit(&mut self, named: &[ImageId], then: Vec<Work>) -> TimelineValue {
        let pool = self.pool();
        let mut work = Vec::new();
        let mut copied = false;
        if !named.is_empty() {
            if let Some(Growth { old, live }) = self.growth.take() {
                let (rows, words) = copy_table(&live);
                work.push(Work::Grow {
                    old,
                    pool,
                    rows,
                    words,
                });
                copied = true;
            }
            let words = self.uploads.take(named);
            if !words.is_empty() {
                work.push(Work::Upload { pool, words });
            }
        }
        work.extend(then);
        let ticket = self.timeline.source_mut().ticket();
        let value = self.timeline.commit(ticket);
        if copied {
            for h in self.held.values_mut() {
                h.busy_until = value;
            }
            self.ranges.committed(value);
        }
        for image in named {
            let h = self.held.get_mut(image);
            h.expect("a named image is held").busy_until = value;
        }
        self.queued.push_back((value, work));
        value
    }

    // ------------------------------------------- images of the pool

    /// The index of the pool in use.
    fn pool(&self) -> usize {
        self.pools.len() - 1
    }

    fn new_id(&mut self) -> ImageId {
        let id = ImageId(self.next_id);
        self.next_id += 1;
        id
    }

    /// As [`spinext_core::Renderer::create_image`]. The pool grows if the
    /// image does not fit.
    pub fn create(&mut self, desc: ImageDesc) -> Result<ImageId, Error> {
        desc.validate()?;
        let completed = self.timeline.poll();
        let mut row = image_row(desc, 0);
        let align = align_of(desc.kind);
        row.base = match self.ranges.take(row.words, align, completed) {
            Some(base) => base,
            None => {
                self.grow(grown_words(self.ranges.words(), row.words, align));
                self.ranges
                    .take(row.words, align, completed)
                    .expect("the pool was grown for these words")
            }
        };
        let image = self.new_id();
        if self.growth.is_some() {
            self.uploads.stage_zeros(image, &row);
        } else {
            let pool = self.pool();
            self.pools[pool][row.base as usize..][..row.words as usize].fill(0);
        }
        let busy_until = TimelineValue::ZERO;
        self.held.insert(
            image,
            Held {
                desc,
                row,
                busy_until,
            },
        );
        Ok(image)
    }

    /// Replaces the pool; the copy of what the images hold is left pending.
    fn grow(&mut self, words: u32) {
        let old = self.pool();
        let live = self.ranges.live();
        self.pools.push(vec![UNWRITTEN; words as usize]);
        if self.growth.is_none() && !live.is_empty() {
            self.growth = Some(Growth { old, live });
        }
        self.ranges.grow(words);
    }

    /// Whether a growth copy is pending.
    pub fn growth_is_pending(&self) -> bool {
        self.growth.is_some()
    }

    /// As [`spinext_core::Renderer::write_image`]; an imported image is
    /// refused, with [`Error::ImageBorrowed`] while it is borrowed.
    pub fn write(&mut self, image: ImageId, rect: TexelRect, bytes: &[u8]) -> Result<(), Error> {
        if self.is_borrowed(image) {
            return Err(Error::ImageBorrowed { image });
        }
        let held = *self.held.get(&image).ok_or(unknown(image))?;
        held.desc.validate_write(rect, bytes.len())?;
        let idle = held.busy_until <= self.timeline.poll();
        if idle && self.growth.is_none() && !self.uploads.is_pending(image) {
            let pool = self.pool();
            upload(&words_of(image, &held, rect, bytes), &mut self.pools[pool]);
        } else {
            self.uploads.stage(image, &held.row, held.desc, rect, bytes);
        }
        Ok(())
    }

    /// Copies rectangles of textures into images of the pool, in one command
    /// buffer committed at once, and returns the done value of every content
    /// copied from; zero, with nothing committed, for no copy.
    ///
    /// Fails as [`validate_copies`], with nothing committed.
    pub fn copy_into_images(&mut self, copies: &[ImageCopy]) -> Result<TimelineValue, Error> {
        validate_copies(
            copies,
            |image| self.held.get(&image).map(|h| h.desc),
            |texture| self.textures[texture.0 as usize].desc,
        )?;
        if copies.is_empty() {
            return Ok(TimelineValue::ZERO);
        }
        let pool = self.pool();
        let named: Vec<ImageId> = copies.iter().map(|c| c.image).collect();
        let work = copies.iter().map(|&copy| Work::Copy {
            pool,
            held: self.held[&copy.image],
            copy,
        });
        let work = work.collect();
        Ok(self.commit(&named, work))
    }

    // ------------------------------------------------ images in place

    fn is_borrowed(&self, image: ImageId) -> bool {
        self.imported.get(&image).is_some_and(|i| i.borrowed)
    }

    /// Makes an image of a texture. It is known to renders only while it is
    /// borrowed. Fails, and then holds nothing, with [`Error::ImageSize`],
    /// or with [`Error::OutsideFormat`] without an index: the format, then
    /// the size, then a texture imported already.
    pub fn import(&mut self, desc: ImageDesc, texture: TextureId) -> Result<ImageId, Error> {
        desc.validate()?;
        let t = self.textures[texture.0 as usize].desc;
        let refused = |why| Err(Error::OutsideFormat { copy: None, why });
        if !t.format.suits(desc.kind) {
            return refused(OutsideRefusal::Format);
        }
        if (t.width, t.height) != (desc.width, desc.height) {
            return refused(OutsideRefusal::Extent);
        }
        if self.imported.values().any(|i| i.texture == texture) {
            return refused(OutsideRefusal::Imported);
        }
        let image = self.new_id();
        self.imported.insert(
            image,
            Imported {
                texture,
                borrowed: false,
                named: TimelineValue::ZERO,
            },
        );
        Ok(image)
    }

    /// States that the texture's content is complete and will not be written
    /// until it is given back. Fails with [`Error::UnknownImage`],
    /// [`Error::ImageBorrowed`] or, past [`MAX_BORROWED`],
    /// [`Error::TooManyBorrowed`].
    pub fn borrow_image(&mut self, image: ImageId) -> Result<(), Error> {
        let borrowed = self.imported.values().filter(|i| i.borrowed).count();
        let i = self.imported.get_mut(&image).ok_or(unknown(image))?;
        if i.borrowed {
            return Err(Error::ImageBorrowed { image });
        }
        if borrowed == MAX_BORROWED {
            return Err(Error::TooManyBorrowed { image });
        }
        i.borrowed = true;
        Ok(())
    }

    /// Ends the loan and returns its done value: that of the last command
    /// buffer that named the image, in this loan or an earlier one; zero if
    /// none did. Fails with [`Error::UnknownImage`] if it is not borrowed.
    ///
    /// A producer writes a texture again only once the largest done value it
    /// was ever given for it is reached, not the last one: the value counts
    /// this id alone, so after a release and a new import of the texture, or
    /// a copy from it, a later loan can end with a smaller value than one
    /// that is still running.
    pub fn give_back_image(&mut self, image: ImageId) -> Result<TimelineValue, Error> {
        let i = self.imported.get_mut(&image).filter(|i| i.borrowed);
        let i = i.ok_or(unknown(image))?;
        i.borrowed = false;
        Ok(i.named)
    }

    // ------------------------------------------------------ both forms

    /// As [`spinext_core::Renderer::release_image`]. Fails with
    /// [`Error::ImageBorrowed`] while the image is borrowed.
    pub fn release(&mut self, image: ImageId) -> Result<(), Error> {
        if self.is_borrowed(image) {
            return Err(Error::ImageBorrowed { image });
        }
        if self.imported.remove(&image).is_some() {
            return Ok(());
        }
        let held = self.held.remove(&image).ok_or(unknown(image))?;
        self.uploads.forget(image);
        // The pending copy will have a value above the image's own.
        let until = self.growth.is_none().then_some(held.busy_until);
        self.ranges.give(held.row.base, until);
        Ok(())
    }

    /// Commits a render whose paint k names `images[k]`, and returns its
    /// value. Fails with [`Error::UnknownImage`] at the first image that is
    /// neither of the pool nor borrowed, with nothing committed.
    pub fn render(&mut self, images: &[ImageId]) -> Result<TimelineValue, Error> {
        let pool = self.pool();
        let mut named = Vec::new();
        let mut work = Vec::new();
        for (k, &image) in images.iter().enumerate() {
            if let Some(&held) = self.held.get(&image) {
                named.push(image);
                work.push(Work::ReadPool { pool, held, image });
            } else if let Some(i) = self.imported.get(&image).filter(|i| i.borrowed) {
                let texture = i.texture;
                work.push(Work::ReadTexture { texture, image });
            } else {
                let paint = Some(k);
                return Err(Error::UnknownImage { image, paint });
            }
        }
        let value = self.commit(&named, work);
        for image in images {
            if let Some(i) = self.imported.get_mut(image) {
                i.named = value;
            }
        }
        Ok(value)
    }

    /// The texels of `image`, as `write` takes them, that the render of
    /// `value` read; `None` if it named another or has not run.
    pub fn drawn(&self, value: TimelineValue, image: ImageId) -> Option<&[u8]> {
        self.read.get(&(value, image)).map(Vec::as_slice)
    }
}

/// The pool's words that a write of `texels` to `rect` of an image sets.
fn words_of(image: ImageId, held: &Held, rect: TexelRect, texels: &[u8]) -> Vec<UploadWord> {
    let mut write = Uploads::new();
    write.stage(image, &held.row, held.desc, rect, texels);
    write.take(&[image])
}

fn unknown(image: ImageId) -> Error {
    Error::UnknownImage { image, paint: None }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desc(width: u32, height: u32, kind: ImageKind) -> ImageDesc {
        ImageDesc {
            width,
            height,
            kind,
        }
    }

    fn texture(m: &mut OutsideModel, side: u32, format: TextureFormat) -> TextureId {
        m.texture(TextureDesc {
            width: side,
            height: side,
            format,
        })
    }

    /// Writes `value` to every byte of `rect` of an image of `d`, and to
    /// `texels`, what the image is to hold.
    fn fill(texels: &mut [u8], d: ImageDesc, r: TexelRect, value: u8) -> Vec<u8> {
        let n = d.kind.texel_bytes();
        let line = n * (r.u1 - r.u0) as usize;
        for v in r.v0..r.v1 {
            let at = n * (v * d.width + r.u0) as usize;
            texels[at..at + line].fill(value);
        }
        vec![value; line * (r.v1 - r.v0) as usize]
    }

    /// A copy lands after the uploads made before it and before those made
    /// after, with the pool grown in between, and the render after all of
    /// them sees each. Its done value is reached only with every command
    /// buffer before it.
    ///
    /// Mutations: the growth or the uploads left out of the copy's head; the
    /// image not busy with the copy, so that the write after it is made in
    /// place; the copy's texture read when it is committed.
    #[test]
    fn a_copy_keeps_its_place_among_uploads_and_a_growth() {
        for (kind, format) in [
            (ImageKind::Color, TextureFormat::Rgba8),
            (ImageKind::Coverage, TextureFormat::R8),
        ] {
            let d = desc(8, 8, kind);
            let mut m = OutsideModel::new(64);
            let a = m.create(d).unwrap();
            let mut texels = vec![0; 64 * kind.texel_bytes()];
            let bytes = fill(&mut texels, d, TexelRect::of_image(d), 1);
            m.write(a, TexelRect::of_image(d), &bytes).unwrap();
            let earlier = m.render(&[a]).unwrap();
            let first = texels.clone();

            // No room for it beside `a`.
            let b = m.create(desc(16, 16, ImageKind::Color)).unwrap();
            assert!(m.growth_is_pending());
            let before = TexelRect::new(0, 0, 8, 2);
            let bytes = fill(&mut texels, d, before, 2);
            m.write(a, before, &bytes).unwrap();

            let t = texture(&mut m, 8, format);
            m.produce(t, &vec![9; texels.len()]);
            let copy = ImageCopy {
                image: a,
                rect: TexelRect::new(4, 1, 8, 5),
                from: t,
                origin: (3, 4),
            };
            let done = m.copy_into_images(&[copy]).unwrap();
            fill(&mut texels, d, copy.rect, 9);
            assert!(!m.growth_is_pending());

            let after = TexelRect::new(4, 4, 8, 8);
            let bytes = fill(&mut texels, d, after, 3);
            m.write(a, after, &bytes).unwrap();
            let value = m.render(&[a, b]).unwrap();
            assert_eq!(m.drawn(value, a), None);

            m.finish(done).unwrap();
            assert_eq!(m.completed(), TimelineValue::ZERO);
            m.finish(earlier).unwrap();
            assert_eq!(m.completed(), done);
            // The producer has its texture back.
            m.produce(t, &vec![7; texels.len()]);
            m.finish(value).unwrap();
            assert_eq!(m.drawn(earlier, a), Some(&first[..]));
            assert_eq!(m.drawn(value, a), Some(&texels[..]));
            assert_eq!(m.drawn(value, b), Some(&[0; 1024][..]));

            // Again, with no growth copy to mark every image busy.
            m.copy_into_images(&[copy]).unwrap();
            fill(&mut texels, d, copy.rect, 7);
            let bytes = fill(&mut texels, d, after, 4);
            m.write(a, after, &bytes).unwrap();
            let value = m.render(&[a]).unwrap();
            m.finish(value).unwrap();
            assert_eq!(m.drawn(value, a), Some(&texels[..]));
        }
    }

    /// The done value of a loan is that of the last command buffer that
    /// named the image, and no other command buffer's; the texture is read
    /// when that one runs, channel by channel.
    ///
    /// Mutations: the last value issued given back; a growth or a copy that
    /// raises it; the channels of `Bgra8` as stored; a loan not needed.
    #[test]
    fn a_loan_ends_with_the_last_render_that_named_it() {
        let d = desc(2, 2, ImageKind::Color);
        let mut m = OutsideModel::new(64);
        let t = texture(&mut m, 2, TextureFormat::Bgra8);
        m.produce(t, &[1, 2, 3, 4].repeat(4));
        let id = m.import(d, t).unwrap();
        let unheld = |paint| Error::UnknownImage { image: id, paint };
        assert_eq!(m.render(&[id]), Err(unheld(Some(0))));
        assert_eq!(m.give_back_image(id), Err(unheld(None)));
        m.borrow_image(id).unwrap();
        assert_eq!(m.give_back_image(id), Ok(TimelineValue::ZERO));

        m.borrow_image(id).unwrap();
        let pooled = m.create(d).unwrap();
        let value = m.render(&[pooled, id]).unwrap();
        m.create(desc(16, 16, ImageKind::Color)).unwrap();
        let copy = ImageCopy {
            image: pooled,
            rect: TexelRect::of_image(d),
            from: t,
            origin: (0, 0),
        };
        assert!(m.copy_into_images(&[copy]).unwrap() > value);
        assert!(m.render(&[pooled]).unwrap() > value);

        let busy = Error::ImageBorrowed { image: id };
        assert_eq!(m.release(id), Err(busy));
        assert_eq!(m.borrow_image(id), Err(busy));
        assert_eq!(m.write(id, TexelRect::of_image(d), &[0; 16]), Err(busy));
        assert_eq!(m.give_back_image(id), Ok(value));
        m.finish(value).unwrap();
        assert_eq!(m.drawn(value, id), Some(&[3, 2, 1, 4].repeat(4)[..]));
        m.release(id).unwrap();
        assert_eq!(m.borrow_image(id), Err(unheld(None)));
    }

    /// Mutations: the bound one lower or higher; a loan given back still
    /// counted.
    #[test]
    fn at_most_eight_images_are_borrowed() {
        let mut m = OutsideModel::new(64);
        let ids: Vec<ImageId> = (0..=MAX_BORROWED)
            .map(|_| {
                let t = texture(&mut m, 1, TextureFormat::R8);
                m.import(desc(1, 1, ImageKind::Coverage), t).unwrap()
            })
            .collect();
        let (&last, first) = ids.split_last().unwrap();
        for &id in first {
            m.borrow_image(id).unwrap();
        }
        let refused = Err(Error::TooManyBorrowed { image: last });
        assert_eq!(m.borrow_image(last), refused);
        m.give_back_image(first[3]).unwrap();
        assert_eq!(m.borrow_image(last), Ok(()));
    }

    /// Each reason to refuse a copy or an import, with nothing committed.
    ///
    /// Mutations: a check left out; the index of another copy.
    #[test]
    fn refused_copies_and_imports_name_their_reason() {
        use OutsideRefusal as Why;
        let mut m = OutsideModel::new(256);
        let color = m.create(desc(8, 8, ImageKind::Color)).unwrap();
        let coverage = m.create(desc(8, 8, ImageKind::Coverage)).unwrap();
        let rgba = texture(&mut m, 8, TextureFormat::Rgba8);
        let r8 = texture(&mut m, 8, TextureFormat::R8);
        let other = texture(&mut m, 8, TextureFormat::Other);
        let imported = m.import(desc(8, 8, ImageKind::Color), rgba).unwrap();
        let copy = |image, (u0, v0, u1, v1), from, origin| ImageCopy {
            image,
            rect: TexelRect::new(u0, v0, u1, v1),
            from,
            origin,
        };
        let fine = copy(color, (0, 0, 4, 4), rgba, (4, 4));
        for (bad, why) in [
            (copy(imported, (4, 0, 8, 4), rgba, (0, 0)), Why::Image),
            (copy(ImageId(99), (4, 0, 8, 4), rgba, (0, 0)), Why::Image),
            (copy(color, (4, 0, 4, 4), rgba, (0, 0)), Why::Rect),
            (copy(color, (4, 0, 9, 4), rgba, (0, 0)), Why::Rect),
            (
                copy(color, (0, 0, u32::MAX, u32::MAX), rgba, (0, 0)),
                Why::Rect,
            ),
            (copy(coverage, (2, 0, 8, 4), r8, (0, 0)), Why::Rect),
            (copy(color, (3, 3, 8, 8), rgba, (0, 0)), Why::Overlap),
            (copy(color, (4, 0, 8, 4), r8, (0, 0)), Why::Format),
            (copy(color, (4, 0, 8, 4), other, (0, 0)), Why::Format),
            (copy(coverage, (4, 0, 8, 4), rgba, (0, 0)), Why::Format),
            (copy(color, (4, 0, 8, 4), rgba, (5, 0)), Why::Extent),
            (copy(color, (4, 0, 8, 4), rgba, (0, u32::MAX)), Why::Extent),
        ] {
            let copy = Some(1);
            let refused = Err(Error::OutsideFormat { copy, why });
            assert_eq!(m.copy_into_images(&[fine, bad]), refused, "{bad:?}");
        }
        for (d, t, why) in [
            (desc(8, 8, ImageKind::Coverage), rgba, Why::Format),
            (desc(8, 7, ImageKind::Coverage), r8, Why::Extent),
            (desc(8, 8, ImageKind::Color), rgba, Why::Imported),
        ] {
            let refused = Err(Error::OutsideFormat { copy: None, why });
            assert_eq!(m.import(d, t), refused);
        }
        assert_eq!(m.issued(), TimelineValue::ZERO);
        assert_eq!(m.copy_into_images(&[]), Ok(TimelineValue::ZERO));
        assert_eq!(m.copy_into_images(&[fine]), Ok(TimelineValue::new(1)));
    }
}
