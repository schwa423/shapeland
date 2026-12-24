// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The model of images from outside (design/028, sections 1, 3 and 5, step
//! o2) against a shadow of every image and texture, and the latch of
//! `spinext-core` in front of it. No GPU work.
//!
//! Expected, from the design alone:
//!
//! - A render reads of each image the texels that the writes and copies
//!   called before it left there, and none of later ones, whatever is in
//!   flight and in whatever order the command buffers' statuses arrive.
//! - The completed value is the end of the prefix of finished command
//!   buffers.
//! - A copy's done value is its own command buffer's. A loan's is that of
//!   the last command buffer that named the image, zero if none did. A
//!   producer that overwrites its texture once that value is completed
//!   changes no pixel; one step before, it does.
//! - A refused call commits nothing and changes nothing.
//!
//! Most of it runs in a pool that never grows: a pending growth makes every
//! image busy, so an order lost between a copy and a write would not show.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::ops::RangeInclusive;

use spinext_core::latch::{
    Changed, ContentId, CounterId, HandOver, Latch, PaintKey, ReadyPoint, Settled, Update,
};
use spinext_core::{
    Error, ImageDesc, ImageId, ImageKind, OutsideRefusal, Paint, TexelRect, TimelineValue,
};
use spinext_metal::model::outside::{
    ImageCopy, MAX_BORROWED, OutsideModel, TextureDesc, TextureFormat, TextureId, validate_copies,
};

/// SplitMix64: a fixed, seeded sequence.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn within(&mut self, range: RangeInclusive<u32>) -> u32 {
        let n = u64::from(range.end() - range.start()) + 1;
        range.start() + (self.next() % n) as u32
    }

    fn percent(&mut self, p: u32) -> bool {
        self.within(0..=99) < p
    }

    fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| self.next() as u8).collect()
    }

    fn pick<'a, T>(&mut self, from: &'a [T]) -> Option<&'a T> {
        let last = u32::try_from(from.len()).unwrap().checked_sub(1)?;
        Some(&from[self.within(0..=last) as usize])
    }
}

const ZERO: TimelineValue = TimelineValue::ZERO;

fn size(desc: ImageDesc) -> usize {
    desc.width as usize * desc.height as usize * desc.kind.texel_bytes()
}

/// Texels as an image has them, as a texture of `format` stores them. One
/// that nothing can read holds zeros.
fn as_stored(format: TextureFormat, texels: &[u8], count: u32) -> Vec<u8> {
    if format == TextureFormat::Other {
        return vec![0; 4 * count as usize];
    }
    let mut out = texels.to_vec();
    if format == TextureFormat::Bgra8 {
        for t in out.as_chunks_mut::<4>().0 {
            t.swap(0, 2);
        }
    }
    out
}

fn kind_of(format: TextureFormat) -> ImageKind {
    match format {
        TextureFormat::R8 => ImageKind::Coverage,
        _ => ImageKind::Color,
    }
}

/// Copies a rectangle of `from`, `from_width` texels wide, to `rect` of `to`.
fn blit(
    kind: ImageKind,
    (from, from_width, origin): (&[u8], u32, (u32, u32)),
    (to, to_width, rect): (&mut [u8], u32, TexelRect),
) {
    let n = kind.texel_bytes();
    for v in rect.v0..rect.v1 {
        for u in rect.u0..rect.u1 {
            let a = n * ((v - rect.v0 + origin.1) * from_width + u - rect.u0 + origin.0) as usize;
            let b = n * (v * to_width + u) as usize;
            to[b..b + n].copy_from_slice(&from[a..a + n]);
        }
    }
}

/// A rectangle that a write or a copy may name.
fn rect_in(rng: &mut Rng, desc: ImageDesc) -> TexelRect {
    let step = if desc.kind == ImageKind::Coverage {
        4
    } else {
        1
    };
    let columns = desc.width.div_ceil(step);
    let u0 = rng.within(0..=columns - 1);
    let u1 = rng.within(u0 + 1..=columns);
    let v0 = rng.within(0..=desc.height - 1);
    let v1 = rng.within(v0 + 1..=desc.height);
    TexelRect::new(step * u0, v0, (step * u1).min(desc.width), v1)
}

fn meet(a: TexelRect, b: TexelRect) -> bool {
    a.u0 < b.u1 && b.u0 < a.u1 && a.v0 < b.v1 && b.v0 < a.v1
}

struct Texture {
    id: TextureId,
    desc: TextureDesc,
    /// Its texels now, as an image has them.
    texels: Vec<u8>,
    /// The largest done value given for it.
    done: TimelineValue,
    /// The id it is imported as.
    image: Option<ImageId>,
    borrowed: bool,
    /// The last render that named `image`.
    named: TimelineValue,
}

impl Texture {
    fn image_desc(&self) -> ImageDesc {
        ImageDesc {
            width: self.desc.width,
            height: self.desc.height,
            kind: kind_of(self.desc.format),
        }
    }
}

#[derive(Default)]
struct Seen {
    renders: usize,
    copies: usize,
    copies_at_growth: usize,
    copies_behind_a_write: usize,
    writes_behind_a_copy: usize,
    loans: usize,
    loans_drawn: usize,
    overwrites: usize,
    overwrites_with_work_in_flight: usize,
    out_of_order: usize,
    refused: usize,
    released_busy: usize,
}

/// The model beside a shadow that does each call at once.
struct Pair {
    rng: Rng,
    model: OutsideModel,
    images: BTreeMap<ImageId, (ImageDesc, Vec<u8>)>,
    textures: Vec<Texture>,
    /// What each render that has not run is to read.
    expected: BTreeMap<(TimelineValue, ImageId), Vec<u8>>,
    issued: u64,
    unfinished: BTreeSet<u64>,
    /// The last copy into each image, and the images written since a render
    /// named them: only to count what was reached.
    copied_at: BTreeMap<ImageId, u64>,
    written: BTreeSet<ImageId>,
    dead: Vec<ImageId>,
    seen: Seen,
}

impl Pair {
    fn new(seed: u64, words: u32) -> Self {
        let mut p = Self {
            rng: Rng(seed),
            model: OutsideModel::new(words),
            images: BTreeMap::new(),
            textures: Vec::new(),
            expected: BTreeMap::new(),
            issued: 0,
            unfinished: BTreeSet::new(),
            copied_at: BTreeMap::new(),
            written: BTreeSet::new(),
            dead: vec![ImageId(9999)],
            seen: Seen::default(),
        };
        for _ in 0..5 {
            p.texture();
        }
        p
    }

    fn texture(&mut self) -> usize {
        let format = *self
            .rng
            .pick(&[
                TextureFormat::Rgba8,
                TextureFormat::Bgra8,
                TextureFormat::R8,
            ])
            .unwrap();
        let desc = TextureDesc {
            width: self.rng.within(1..=11),
            height: self.rng.within(1..=6),
            format,
        };
        let id = self.model.texture(desc);
        self.textures.push(Texture {
            id,
            desc,
            texels: Vec::new(),
            done: ZERO,
            image: None,
            borrowed: false,
            named: ZERO,
        });
        let k = self.textures.len() - 1;
        let texels = self.rng.bytes(size(self.textures[k].image_desc()));
        self.produce(k, texels);
        k
    }

    /// The producer writes its texture, allowed or not.
    fn produce(&mut self, k: usize, texels: Vec<u8>) {
        let t = &mut self.textures[k];
        self.model.produce(
            t.id,
            &as_stored(t.desc.format, &texels, t.desc.width * t.desc.height),
        );
        t.texels = texels;
    }

    /// A command buffer was committed.
    fn committed(&mut self, value: TimelineValue) {
        self.issued += 1;
        assert_eq!(value, TimelineValue::new(self.issued));
        assert_eq!(self.model.issued(), value);
        self.unfinished.insert(self.issued);
    }

    /// The end of the prefix of finished command buffers.
    fn completed(&mut self) -> TimelineValue {
        let first = self.unfinished.first().copied();
        let value = TimelineValue::new(first.map_or(self.issued, |f| f - 1));
        assert_eq!(self.model.completed(), value);
        value
    }

    fn finish(&mut self, value: u64) {
        self.unfinished.remove(&value);
        self.seen.out_of_order += usize::from(self.unfinished.range(..value).next().is_some());
        let value = TimelineValue::new(value);
        self.model.finish(value).unwrap();
        let later = self.expected.split_off(&(value.next(), ImageId(0)));
        for ((v, image), texels) in std::mem::replace(&mut self.expected, later) {
            assert_eq!(
                self.model.drawn(v, image),
                Some(&texels[..]),
                "{v:?} {image:?}"
            );
        }
        for &(v, image) in self.expected.keys().take(3) {
            assert_eq!(self.model.drawn(v, image), None);
        }
    }

    fn finish_any(&mut self) {
        let running: Vec<u64> = self.unfinished.iter().copied().collect();
        if let Some(&value) = self.rng.pick(&running) {
            self.finish(value);
        }
    }

    /// Finishes every command buffer up to `value`, in any order.
    fn finish_up_to(&mut self, value: u64) {
        loop {
            let running: Vec<u64> = self.unfinished.range(..=value).copied().collect();
            let Some(&v) = self.rng.pick(&running) else {
                return;
            };
            self.finish(v);
        }
    }

    fn any_image(&mut self) -> Option<ImageId> {
        let ids: Vec<_> = self.images.keys().copied().collect();
        self.rng.pick(&ids).copied()
    }

    fn create(&mut self, desc: ImageDesc) -> ImageId {
        let id = self.model.create(desc).unwrap();
        assert!(
            self.images
                .insert(id, (desc, vec![0; size(desc)]))
                .is_none()
        );
        id
    }

    fn create_any(&mut self) {
        let kind = if self.rng.percent(60) {
            ImageKind::Color
        } else {
            ImageKind::Coverage
        };
        let desc = ImageDesc {
            width: self.rng.within(1..=11),
            height: self.rng.within(1..=6),
            kind,
        };
        self.create(desc);
    }

    fn write(&mut self) {
        let Some(image) = self.any_image() else {
            return;
        };
        let (desc, _) = self.images[&image];
        let rect = rect_in(&mut self.rng, desc);
        let (w, h) = (rect.u1 - rect.u0, rect.v1 - rect.v0);
        let bytes = self.rng.bytes((w * h) as usize * desc.kind.texel_bytes());
        self.model.write(image, rect, &bytes).unwrap();
        let texels = &mut self.images.get_mut(&image).unwrap().1;
        blit(desc.kind, (&bytes, w, (0, 0)), (texels, desc.width, rect));
        let behind = self.copied_at.get(&image);
        self.seen.writes_behind_a_copy +=
            usize::from(behind.is_some_and(|v| self.unfinished.contains(v)));
        self.written.insert(image);
    }

    /// One call with up to four copies.
    fn copy(&mut self) {
        let mut copies: Vec<ImageCopy> = Vec::new();
        let mut from = Vec::new();
        for _ in 0..self.rng.within(1..=4) {
            let Some(image) = self.any_image() else {
                return;
            };
            let (desc, _) = self.images[&image];
            let k = self.rng.within(0..=self.textures.len() as u32 - 1) as usize;
            let t = &self.textures[k];
            if kind_of(t.desc.format) != desc.kind {
                continue;
            }
            let rect = rect_in(&mut self.rng, desc);
            let (w, h) = (rect.u1 - rect.u0, rect.v1 - rect.v0);
            let t = &self.textures[k];
            if w > t.desc.width || h > t.desc.height {
                continue;
            }
            if copies
                .iter()
                .any(|c| c.image == image && meet(c.rect, rect))
            {
                continue;
            }
            let origin = (
                self.rng.within(0..=t.desc.width - w),
                self.rng.within(0..=t.desc.height - h),
            );
            copies.push(ImageCopy {
                image,
                rect,
                from: t.id,
                origin,
            });
            from.push(k);
        }
        let growth = self.model.growth_is_pending();
        let done = self.model.copy_into_images(&copies).unwrap();
        if copies.is_empty() {
            assert_eq!(done, ZERO);
            return;
        }
        self.seen.copies += 1;
        self.seen.copies_at_growth += usize::from(growth);
        assert!(!self.model.growth_is_pending());
        self.committed(done);
        for (c, &k) in copies.iter().zip(&from) {
            let (desc, texels) = self.images.get_mut(&c.image).unwrap();
            let t = &mut self.textures[k];
            t.done = done;
            let from = (&t.texels[..], t.desc.width, c.origin);
            blit(desc.kind, from, (texels, desc.width, c.rect));
            self.seen.copies_behind_a_write += usize::from(self.written.contains(&c.image));
            self.copied_at.insert(c.image, done.get());
        }
    }

    /// The ids that a render may name now.
    fn drawable(&self) -> Vec<ImageId> {
        let borrowed = self.textures.iter().filter(|t| t.borrowed);
        let borrowed = borrowed.filter_map(|t| t.image);
        self.images.keys().copied().chain(borrowed).collect()
    }

    fn render(&mut self, names: &[ImageId]) -> TimelineValue {
        let value = self.model.render(names).unwrap();
        self.committed(value);
        self.seen.renders += 1;
        for &image in names {
            let texels = match self.images.get(&image) {
                Some((_, texels)) => texels.clone(),
                None => {
                    let mut all = self.textures.iter_mut();
                    let t = all.find(|t| t.image == Some(image)).unwrap();
                    self.seen.loans_drawn += usize::from(t.named < value);
                    t.named = value;
                    t.texels.clone()
                }
            };
            self.written.remove(&image);
            self.expected.insert((value, image), texels);
        }
        value
    }

    fn render_any(&mut self) {
        let mut all = self.drawable();
        let n = self.rng.within(0..=4) as usize;
        let mut names = Vec::new();
        while names.len() < n && !all.is_empty() {
            let k = self.rng.within(0..=all.len() as u32 - 1) as usize;
            names.push(all[k]);
            // Two paints may name one image.
            if self.rng.percent(80) {
                all.swap_remove(k);
            }
        }
        self.render(&names);
    }

    fn release(&mut self) {
        let Some(image) = self.any_image() else {
            return;
        };
        self.model.release(image).unwrap();
        self.images.remove(&image);
        self.seen.released_busy += usize::from(!self.unfinished.is_empty());
        self.dead.push(image);
    }

    /// Imports, borrows, gives back or releases a texture.
    fn loan(&mut self) {
        let k = self.rng.within(0..=self.textures.len() as u32 - 1) as usize;
        let on_loan = self.textures.iter().filter(|t| t.borrowed).count();
        let desc = self.textures[k].image_desc();
        let t = &mut self.textures[k];
        match (t.image, t.borrowed) {
            (None, _) => {
                t.image = Some(self.model.import(desc, t.id).unwrap());
                t.named = ZERO;
            }
            (Some(image), true) => {
                let done = self.model.give_back_image(image).unwrap();
                assert_eq!(done, t.named);
                t.done = t.done.max(done);
                t.borrowed = false;
            }
            (Some(image), false) if self.rng.percent(20) => {
                self.model.release(image).unwrap();
                t.image = None;
                self.dead.push(image);
            }
            (Some(image), false) if on_loan < MAX_BORROWED => {
                self.model.borrow_image(image).unwrap();
                t.borrowed = true;
                self.seen.loans += 1;
            }
            _ => {}
        }
    }

    /// A producer that may write its texture does.
    fn overwrite(&mut self) {
        let completed = self.completed();
        let k = self.rng.within(0..=self.textures.len() as u32 - 1) as usize;
        let t = &self.textures[k];
        if t.borrowed || t.done > completed {
            return;
        }
        let n = t.texels.len();
        let texels = self.rng.bytes(n);
        self.produce(k, texels);
        self.seen.overwrites += 1;
        self.seen.overwrites_with_work_in_flight += usize::from(!self.unfinished.is_empty());
    }

    /// Calls that must be refused, and then change nothing.
    fn refused(&mut self) {
        let dead = *self.rng.pick(&self.dead).unwrap();
        let unknown = |paint| Error::UnknownImage { image: dead, paint };
        let r = TexelRect::new(0, 0, 1, 1);
        let m = &mut self.model;
        assert_eq!(m.write(dead, r, &[0; 4]), Err(unknown(None)));
        assert_eq!(m.release(dead), Err(unknown(None)));
        assert_eq!(m.borrow_image(dead), Err(unknown(None)));
        assert_eq!(m.give_back_image(dead), Err(unknown(None)));
        let mut names: Vec<_> = self.images.keys().copied().take(2).collect();
        names.push(dead);
        let at = Some(names.len() - 1);
        assert_eq!(m.render(&names), Err(unknown(at)));
        // A good copy, then one into an image that is not of the pool.
        let mut copies = Vec::new();
        for t in &self.textures {
            let mut held = self.images.iter();
            if let Some((&image, (desc, _))) =
                held.find(|(_, (d, _))| d.kind == kind_of(t.desc.format))
            {
                let rect = TexelRect::new(0, 0, desc.width.min(4), 1);
                if desc.width.min(4) <= t.desc.width {
                    copies.push(ImageCopy {
                        image,
                        rect,
                        from: t.id,
                        origin: (0, 0),
                    });
                    break;
                }
            }
        }
        let bad_copy = |image| ImageCopy {
            image,
            rect: r,
            from: self.textures[0].id,
            origin: (0, 0),
        };
        let refusal = |k| Error::OutsideFormat {
            copy: Some(k),
            why: OutsideRefusal::Image,
        };
        let n = copies.len();
        copies.push(bad_copy(dead));
        assert_eq!(m.copy_into_images(&copies), Err(refusal(n)));
        for t in &self.textures {
            let Some(image) = t.image else { continue };
            copies[n] = bad_copy(image);
            assert_eq!(m.copy_into_images(&copies), Err(refusal(n)));
            assert!(matches!(
                m.import(t.image_desc(), t.id),
                Err(Error::OutsideFormat {
                    copy: None,
                    why: OutsideRefusal::Imported
                })
            ));
            if t.borrowed {
                let lent = Err(Error::ImageBorrowed { image });
                assert_eq!(m.write(image, r, &[0; 4]), lent);
                assert_eq!(m.release(image), lent);
                assert_eq!(m.borrow_image(image), lent);
            } else {
                let unknown = |paint| Error::UnknownImage { image, paint };
                assert_eq!(m.write(image, r, &[0; 4]), Err(unknown(None)));
                assert_eq!(m.give_back_image(image), Err(unknown(None)));
                assert_eq!(m.render(&[image]), Err(unknown(Some(0))));
            }
        }
        assert_eq!(m.issued().get(), self.issued);
        self.seen.refused += 1;
    }

    fn step(&mut self) {
        match self.rng.within(0..=99) {
            0..=5 if self.images.len() < 7 => self.create_any(),
            0..=22 => self.write(),
            23..=40 => self.copy(),
            41..=56 => self.render_any(),
            57..=60 => self.release(),
            61..=72 => self.loan(),
            73..=82 => self.overwrite(),
            83..=85 => self.refused(),
            _ => self.finish_any(),
        }
        self.completed();
    }

    /// Runs everything, then draws every image once more.
    fn end(mut self) -> Seen {
        let all = self.drawable();
        self.render(&all);
        self.finish_up_to(self.issued);
        assert!(self.expected.is_empty());
        assert_eq!(self.completed().get(), self.issued);
        self.seen
    }
}

fn random_runs(first_seed: u64, words: u32, grows: bool) {
    let mut sum = [0usize; 12];
    for seed in 0..1500 {
        let mut p = Pair::new(first_seed + seed, words);
        for _ in 0..200 {
            p.step();
            assert!(grows || !p.model.growth_is_pending());
        }
        let s = p.end();
        let counts = [
            s.renders,
            s.copies,
            s.copies_at_growth,
            s.copies_behind_a_write,
            s.writes_behind_a_copy,
            s.loans,
            s.loans_drawn,
            s.overwrites,
            s.overwrites_with_work_in_flight,
            s.out_of_order,
            s.refused,
            s.released_busy,
        ];
        for (a, b) in sum.iter_mut().zip(counts) {
            *a += b;
        }
    }
    println!("{sum:?}");
    for (k, n) in sum.into_iter().enumerate() {
        if k == 2 {
            assert_eq!(n >= 100, grows, "{sum:?}");
        } else {
            assert!(n >= 200, "{k}: {sum:?}");
        }
    }
}

#[test]
fn random_calls_in_a_pool_that_never_grows() {
    random_runs(0x0280_6000, 1 << 13, false);
}

#[test]
fn random_calls_in_a_pool_that_grows() {
    random_runs(0x0281_0000, 1, true);
}

/// The done value is the first at which the producer may write again: at it
/// no pixel changes, one step before it the reader sees the new texels.
#[test]
fn overwriting_at_the_done_value_and_one_step_before() {
    for seed in 0..1500 {
        for in_place in [false, true] {
            for before in [false, true] {
                overwrite_once(0x0282_0000 + seed, in_place, before);
            }
        }
    }
}

fn overwrite_once(seed: u64, in_place: bool, before: bool) {
    let mut p = Pair::new(seed, 1 << 13);
    for _ in 0..40 {
        p.step();
    }
    let k = p.texture();
    let desc = p.textures[k].image_desc();
    let old = p.textures[k].texels.clone();
    let target = if in_place {
        while p.textures.iter().filter(|t| t.borrowed).count() == MAX_BORROWED {
            p.loan();
        }
        let image = p.model.import(desc, p.textures[k].id).unwrap();
        p.textures[k].image = Some(image);
        p.model.borrow_image(image).unwrap();
        p.textures[k].borrowed = true;
        image
    } else {
        p.create(desc)
    };
    let (read_at, done);
    if in_place {
        p.render(&[target]);
        p.render_any();
        let others: Vec<_> = p.images.keys().copied().take(2).collect();
        read_at = p.render(&[&[target], &others[..]].concat());
        // Later command buffers that do not name it do not hold it.
        p.render(&others);
        p.copy();
        done = p.model.give_back_image(target).unwrap();
        assert_eq!(done, read_at);
        p.textures[k].borrowed = false;
        p.textures[k].done = done;
    } else {
        p.render(&[target]);
        let copy = ImageCopy {
            image: target,
            rect: TexelRect::new(0, 0, desc.width, desc.height),
            from: p.textures[k].id,
            origin: (0, 0),
        };
        done = p.model.copy_into_images(&[copy]).unwrap();
        p.committed(done);
        p.images.get_mut(&target).unwrap().1 = old.clone();
        read_at = p.render(&[target]);
        assert!(read_at > done);
    }
    let last = p.issued;
    let new: Vec<u8> = old.iter().map(|b| !b).collect();
    // Its own status first: the prefix still ends before it.
    let ahead = !before && p.unfinished.contains(&(done.get() - 1)) && p.rng.percent(50);
    if ahead {
        p.finish(done.get());
        assert!(p.completed() < done);
    }
    p.finish_up_to(done.get() - 1);
    if before {
        assert_eq!(p.completed().next(), done);
        p.produce(k, new.clone());
        for v in done.get()..=read_at.get() {
            p.model.finish(TimelineValue::new(v)).unwrap();
        }
        assert_eq!(p.model.drawn(read_at, target), Some(&new[..]));
    } else {
        if !ahead {
            p.finish(done.get());
        }
        assert!(p.completed() >= done);
        p.produce(k, new);
        p.finish_up_to(last);
        assert_eq!(p.model.drawn(read_at, target), Some(&old[..]));
    }
}

/// A copy between two writes of the same image, with a render in flight
/// before them and no growth: each render reads what was called before it.
#[test]
fn a_copy_between_two_writes_without_growth() {
    let desc = ImageDesc {
        width: 3,
        height: 1,
        kind: ImageKind::Color,
    };
    let texture = TextureDesc {
        width: 3,
        height: 1,
        format: TextureFormat::Rgba8,
    };
    // Whether a render is in flight at the first write, and whether each
    // command buffer finishes at once.
    for (busy, at_once) in [(false, false), (true, false), (true, true), (false, true)] {
        let mut m = OutsideModel::new(1 << 10);
        let t = m.texture(texture);
        m.produce(t, &[7; 12]);
        let image = m.create(desc).unwrap();
        let mut renders = Vec::new();
        let settle = |m: &mut OutsideModel, v: TimelineValue| {
            if at_once {
                m.finish(v).unwrap();
            }
        };
        if busy {
            let v = m.render(&[image]).unwrap();
            settle(&mut m, v);
            renders.push((v, [0, 0, 0]));
        }
        m.write(image, TexelRect::new(0, 0, 2, 1), &[1; 8]).unwrap();
        let copy = ImageCopy {
            image,
            rect: TexelRect::new(1, 0, 3, 1),
            from: t,
            origin: (0, 0),
        };
        let v = m.copy_into_images(&[copy]).unwrap();
        settle(&mut m, v);
        m.write(image, TexelRect::new(2, 0, 3, 1), &[2; 4]).unwrap();
        let v = m.render(&[image]).unwrap();
        settle(&mut m, v);
        renders.push((v, [1, 7, 2]));
        assert!(!m.growth_is_pending());
        if !at_once {
            m.finish(m.issued()).unwrap();
        }
        for (v, texels) in renders {
            let expected: Vec<u8> = texels.iter().flat_map(|&b| [b; 4]).collect();
            assert_eq!(m.drawn(v, image), Some(&expected[..]), "{busy} {at_once}");
        }
    }
}

#[test]
fn at_most_eight_loans() {
    let mut m = OutsideModel::new(64);
    let desc = TextureDesc {
        width: 2,
        height: 2,
        format: TextureFormat::Bgra8,
    };
    let image = ImageDesc {
        width: 2,
        height: 2,
        kind: ImageKind::Color,
    };
    let images: Vec<_> = (0..10)
        .map(|_| {
            let t = m.texture(desc);
            m.import(image, t).unwrap()
        })
        .collect();
    for &i in &images[..8] {
        m.borrow_image(i).unwrap();
    }
    let too_many = |image| Err(Error::TooManyBorrowed { image });
    assert_eq!(m.borrow_image(images[8]), too_many(images[8]));
    let value = m.render(&images[..8]).unwrap();
    assert_eq!(m.give_back_image(images[3]), Ok(value));
    m.borrow_image(images[8]).unwrap();
    assert_eq!(m.borrow_image(images[9]), too_many(images[9]));
    // One that nothing named goes back at zero.
    assert_eq!(m.give_back_image(images[8]), Ok(ZERO));
}

/// `validate_copies` against the design's list of checks: the first copy
/// that fails any is named, with a check that it does fail.
#[test]
fn copies_are_checked() {
    let mut rng = Rng(0x0283_0000);
    let image_of = |i: ImageId| {
        let (width, height, kind) = *[
            (5, 4, ImageKind::Color),
            (7, 3, ImageKind::Coverage),
            (8, 2, ImageKind::Coverage),
        ]
        .get(i.0 as usize)?;
        Some(ImageDesc {
            width,
            height,
            kind,
        })
    };
    let texture_of = |t: TextureId| TextureDesc {
        width: 6,
        height: 3,
        format: [
            TextureFormat::Rgba8,
            TextureFormat::Bgra8,
            TextureFormat::R8,
            TextureFormat::Other,
        ][t.0 as usize],
    };
    let mut seen = BTreeMap::new();
    for _ in 0..20_000 {
        let copies: Vec<_> = (0..rng.within(0..=4))
            .map(|_| {
                let image = ImageId(if rng.percent(97) {
                    rng.within(0..=2)
                } else {
                    3
                });
                let rect = match image_of(image) {
                    Some(desc) if rng.percent(85) => rect_in(&mut rng, desc),
                    _ => {
                        let mut edge = || match rng.within(0..=20) {
                            20 => u32::MAX,
                            n => n % 9,
                        };
                        TexelRect::new(edge(), edge(), edge(), edge())
                    }
                };
                let color = image.0 == 0;
                let from = match rng.within(0..=19) {
                    0 => 3,
                    1 => rng.within(0..=2),
                    n if color => n % 2,
                    _ => 2,
                };
                let origin = match rng.within(0..=19) {
                    0 => (u32::MAX, 0),
                    1 => (0, u32::MAX),
                    2..=4 => (rng.within(0..=6), rng.within(0..=3)),
                    _ => (0, 0),
                };
                ImageCopy {
                    image,
                    rect,
                    from: TextureId(from),
                    origin,
                }
            })
            .collect();
        let wrong = |k: usize| {
            let c = &copies[k];
            let r = c.rect;
            let mut out = Vec::new();
            let Some(desc) = image_of(c.image) else {
                return vec![OutsideRefusal::Image];
            };
            let coverage = desc.kind == ImageKind::Coverage;
            let empty = r.u0 >= r.u1 || r.v0 >= r.v1;
            let off_word = r.u0 % 4 != 0 || (r.u1 % 4 != 0 && r.u1 != desc.width);
            if empty || r.u1 > desc.width || r.v1 > desc.height || (coverage && off_word) {
                out.push(OutsideRefusal::Rect);
            }
            let earlier = &copies[..k];
            if earlier
                .iter()
                .any(|e| e.image == c.image && meet(e.rect, r))
            {
                out.push(OutsideRefusal::Overlap);
            }
            let t = texture_of(c.from);
            let suits = match t.format {
                TextureFormat::R8 => coverage,
                TextureFormat::Other => false,
                _ => !coverage,
            };
            if !suits {
                out.push(OutsideRefusal::Format);
            }
            let end = |o: u32, a: u32, b: u32| u64::from(o) + u64::from(b.saturating_sub(a));
            if end(c.origin.0, r.u0, r.u1) > t.width.into()
                || end(c.origin.1, r.v0, r.v1) > t.height.into()
            {
                out.push(OutsideRefusal::Extent);
            }
            out
        };
        let first = (0..copies.len()).find(|&k| !wrong(k).is_empty());
        match (validate_copies(&copies, image_of, texture_of), first) {
            (Ok(()), None) => *seen.entry(None).or_insert(0) += 1,
            (Err(Error::OutsideFormat { copy: Some(k), why }), Some(first)) => {
                assert_eq!(k, first, "{copies:?}");
                assert!(wrong(k).contains(&why), "{why:?} {copies:?}");
                *seen.entry(Some(format!("{why:?}"))).or_insert(0) += 1;
            }
            (got, first) => panic!("{got:?}, {first:?} {copies:?}"),
        }
    }
    assert_eq!(seen.len(), 6, "{seen:?}");
    assert!(seen.values().all(|&n| n > 100), "{seen:?}");
}

// ------------------------------------------------- the whole protocol

/// What a producer's texture is doing.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Use {
    /// Given back: free once the value is completed.
    Free(TimelineValue),
    /// Handed over, its texels not there before the point is reached.
    Late(ContentId),
    /// Complete, and not to be written.
    Ready(ContentId),
}

struct Producer {
    desc: ImageDesc,
    /// The pool image that contents are copied into; the latch's name.
    image: ImageId,
    /// Each texture with the id it is imported as, `None` for one that the
    /// renderer cannot read.
    textures: Vec<(TextureId, TextureFormat, Option<ImageId>)>,
    uses: Vec<Use>,
    newest: Vec<u8>,
}

/// Producers, a latch and the renderer's model: the latch decides, the model
/// gives done values, and a producer starts to overwrite a texture as soon
/// as its done value is completed. No render ever reads anything but the
/// content that the latch says it draws.
struct Protocol {
    rng: Rng,
    model: OutsideModel,
    latch: Latch,
    producers: Vec<Producer>,
    /// The texels of each content, and where it is.
    truth: Vec<(Vec<u8>, usize, usize)>,
    ready: BTreeSet<ContentId>,
    given_back: BTreeSet<ContentId>,
    expected: VecDeque<(TimelineValue, ImageId, ContentId)>,
    unfinished: BTreeSet<u64>,
    copied: usize,
    borrowed: usize,
    refused: usize,
    reused: usize,
}

impl Protocol {
    fn new(seed: u64) -> Self {
        let mut p = Self {
            rng: Rng(seed),
            model: OutsideModel::new(1 << 12),
            latch: Latch::new(),
            producers: Vec::new(),
            truth: Vec::new(),
            ready: BTreeSet::new(),
            given_back: BTreeSet::new(),
            expected: VecDeque::new(),
            unfinished: BTreeSet::new(),
            copied: 0,
            borrowed: 0,
            refused: 0,
            reused: 0,
        };
        for (width, height, format) in [
            (5, 4, TextureFormat::Rgba8),
            (9, 3, TextureFormat::R8),
            (3, 3, TextureFormat::Bgra8),
        ] {
            let desc = ImageDesc {
                width,
                height,
                kind: kind_of(format),
            };
            let image = p.model.create(desc).unwrap();
            let count = p.rng.within(2..=4);
            let textures: Vec<_> = (0..count)
                .map(|k| {
                    // Now and then one that neither form can read.
                    let format = if k == 3 { TextureFormat::Other } else { format };
                    let t = p.model.texture(TextureDesc {
                        width,
                        height,
                        format,
                    });
                    (t, format, p.model.import(desc, t).ok())
                })
                .collect();
            p.producers.push(Producer {
                desc,
                image,
                uses: vec![Use::Free(ZERO); textures.len()],
                textures,
                newest: vec![0; size(desc)],
            });
        }
        p
    }

    /// A producer takes a texture that is free, spoils it, and hands over
    /// the content it will draw there.
    fn hand_over(&mut self, k: usize) -> Option<HandOver> {
        let completed = self.model.completed();
        let p = &mut self.producers[k];
        let free = |u: &Use| matches!(u, Use::Free(done) if *done <= completed);
        let at = p.uses.iter().position(free)?;
        self.reused += usize::from(p.uses[at] != Use::Free(ZERO));
        let content = ContentId(self.truth.len() as u64);
        let changed = if self.rng.percent(10) {
            p.newest = self.rng.bytes(size(p.desc));
            Changed::All
        } else {
            let rects: Vec<_> = (0..self.rng.within(1..=3))
                .map(|_| rect_in(&mut self.rng, p.desc))
                .collect();
            for &rect in &rects {
                let (w, h) = (rect.u1 - rect.u0, rect.v1 - rect.v0);
                let n = (w * h) as usize * p.desc.kind.texel_bytes();
                let bytes = self.rng.bytes(n);
                let to = (&mut p.newest[..], p.desc.width, rect);
                blit(p.desc.kind, (&bytes, w, (0, 0)), to);
            }
            Changed::Rects(rects)
        };
        p.uses[at] = Use::Late(content);
        let image = p.image;
        let (texture, format, _) = p.textures[at];
        let count = p.desc.width * p.desc.height;
        let spoiled = as_stored(format, &self.rng.bytes(size(p.desc)), count);
        self.model.produce(texture, &spoiled);
        self.truth.push((p.newest.clone(), k, at));
        Some(HandOver {
            image,
            content,
            ready: ReadyPoint {
                counter: CounterId(content.0),
                value: 1,
            },
            changed,
        })
    }

    fn push(&mut self) {
        let mut update = Update::default();
        for k in 0..self.producers.len() {
            if self.rng.percent(50) {
                update.contents.extend(self.hand_over(k));
            }
        }
        if self.truth.len() < 6 || self.rng.percent(20) {
            let k = self.rng.within(0..=2);
            let p = &self.producers[k as usize];
            update.paints.push((
                PaintKey(k.into()),
                Some(Paint {
                    instance: k,
                    image: p.image,
                    source: TexelRect::new(0, 0, p.desc.width, p.desc.height),
                    ax: 0,
                    ay: 0,
                    m: 0,
                    opaque: false,
                }),
            ));
        }
        self.latch.push(update);
    }

    /// A producer finishes a content: only now are its texels there.
    fn complete(&mut self) {
        let late: Vec<(usize, usize, ContentId)> = (0..self.producers.len())
            .flat_map(|k| {
                let uses = self.producers[k].uses.iter().enumerate();
                uses.filter_map(move |(at, u)| match *u {
                    Use::Late(content) => Some((k, at, content)),
                    _ => None,
                })
            })
            .collect();
        if let Some(&(k, at, content)) = self.rng.pick(&late) {
            let p = &mut self.producers[k];
            let (texture, format, _) = p.textures[at];
            let texels = &self.truth[content.0 as usize].0;
            self.model.produce(
                texture,
                &as_stored(format, texels, p.desc.width * p.desc.height),
            );
            p.uses[at] = Use::Ready(content);
            self.ready.insert(content);
        }
    }

    fn give_back(&mut self, content: ContentId, done: TimelineValue) {
        assert!(self.given_back.insert(content), "{content:?} twice");
        let (_, k, at) = self.truth[content.0 as usize];
        self.producers[k].uses[at] = Use::Free(done);
    }

    fn committed(&mut self, value: TimelineValue) {
        assert!(self.unfinished.insert(value.get()));
    }

    fn imported(&self, content: ContentId) -> Option<ImageId> {
        let (_, k, at) = self.truth[content.0 as usize];
        self.producers[k].textures[at].2
    }

    fn latch(&mut self) {
        let mut latch = std::mem::take(&mut self.latch);
        let ready = self.ready.clone();
        let latched = latch.latch(
            |p| ready.contains(&ContentId(p.counter.0)),
            |takes| {
                let mut answers = Vec::new();
                let mut copies: Vec<(usize, ImageCopy)> = Vec::new();
                for (n, take) in takes.iter().enumerate() {
                    let (_, k, at) = self.truth[take.content.0 as usize];
                    let texture = self.producers[k].textures[at].0;
                    let desc = self.producers[k].desc;
                    if self.rng.percent(50) {
                        answers.push(Settled::Copied);
                        let rects = match &take.copy {
                            Changed::All => vec![TexelRect::new(0, 0, desc.width, desc.height)],
                            Changed::Rects(r) => r.clone(),
                        };
                        copies.extend(rects.into_iter().map(|rect| {
                            let copy = ImageCopy {
                                image: take.image,
                                rect,
                                from: texture,
                                origin: (rect.u0, rect.v0),
                            };
                            (n, copy)
                        }));
                        continue;
                    }
                    let Some(image) = self.imported(take.content) else {
                        answers.push(Settled::Refused);
                        continue;
                    };
                    answers.push(Settled::Borrowed);
                    self.model.borrow_image(image).unwrap();
                }
                // The caller drops what the copy refuses and calls again.
                let done = loop {
                    let call: Vec<_> = copies.iter().map(|c| c.1).collect();
                    match self.model.copy_into_images(&call) {
                        Ok(done) => break done,
                        Err(Error::OutsideFormat { copy: Some(k), .. }) => {
                            let n = copies[k].0;
                            answers[n] = Settled::Refused;
                            copies.retain(|c| c.0 != n);
                        }
                        Err(e) => panic!("{e}"),
                    }
                };
                if !copies.is_empty() {
                    self.committed(done);
                }
                for (n, (take, answer)) in takes.iter().zip(&answers).enumerate() {
                    match answer {
                        Settled::Copied => {
                            self.copied += 1;
                            let read = copies.iter().any(|c| c.0 == n);
                            self.give_back(take.content, if read { done } else { ZERO });
                        }
                        Settled::Borrowed => self.borrowed += 1,
                        Settled::Refused => {
                            self.refused += 1;
                            continue;
                        }
                    }
                    if let Some(old) = take.replaces {
                        self.return_loan(old);
                    }
                }
                answers
            },
        );
        self.latch = latch;
        for content in latched.unread {
            self.give_back(content, ZERO);
        }
    }

    fn return_loan(&mut self, content: ContentId) {
        let image = self.imported(content).unwrap();
        let done = self.model.give_back_image(image).unwrap();
        self.give_back(content, done);
    }

    fn render(&mut self) {
        let drawn = self.latch.drawn();
        let mut names = Vec::new();
        let mut contents = Vec::new();
        for (_, d) in drawn.paints() {
            names.push(if d.borrowed {
                self.imported(d.content).unwrap()
            } else {
                d.paint.image
            });
            contents.push(d.content);
        }
        let value = self.model.render(&names).unwrap();
        self.committed(value);
        for (image, content) in names.into_iter().zip(contents) {
            self.expected.push_back((value, image, content));
        }
    }

    fn finish(&mut self) {
        let running: Vec<u64> = self.unfinished.iter().copied().collect();
        if let Some(&v) = self.rng.pick(&running) {
            self.unfinished.remove(&v);
            self.model.finish(TimelineValue::new(v)).unwrap();
        }
    }

    fn end(mut self) -> [usize; 4] {
        // One image is released, as if its layer went away; then the rest.
        let k = self.rng.within(0..=2) as usize;
        let image = self.producers[k].image;
        let one = self.latch.release(image);
        self.model.render(&[]).unwrap();
        let rest = std::mem::take(&mut self.latch).close();
        for released in [one, rest] {
            for content in released.unread {
                self.give_back(content, ZERO);
            }
            for (_, content) in released.borrowed {
                self.return_loan(content);
            }
        }
        for p in &self.producers {
            self.model.release(p.image).unwrap();
            assert!(p.uses.iter().all(|u| matches!(u, Use::Free(_))));
        }
        self.model.finish(self.model.issued()).unwrap();
        for (value, image, content) in &self.expected {
            let texels = &self.truth[content.0 as usize].0;
            assert_eq!(self.model.drawn(*value, *image), Some(&texels[..]));
        }
        assert_eq!(self.given_back.len(), self.truth.len());
        [self.copied, self.borrowed, self.refused, self.reused]
    }
}

#[test]
fn producers_a_latch_and_the_renderer() {
    let mut sum = [0; 4];
    for seed in 0..1500 {
        let mut p = Protocol::new(0x0284_0000 + seed);
        for _ in 0..200 {
            match p.rng.within(0..=9) {
                0..=1 => p.push(),
                2..=4 => p.complete(),
                5..=6 => {
                    p.latch();
                    // One frame in five is refused.
                    if p.rng.percent(80) {
                        p.render();
                    }
                }
                _ => p.finish(),
            }
        }
        for (a, b) in sum.iter_mut().zip(p.end()) {
            *a += b;
        }
    }
    println!("copied, borrowed, refused, reused: {sum:?}");
    assert!(sum.iter().all(|&n| n > 300), "{sum:?}");
}
