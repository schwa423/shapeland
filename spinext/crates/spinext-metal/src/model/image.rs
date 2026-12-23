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
use std::collections::{BTreeMap, BTreeSet, HashMap};

use spinext_core::limits::{MAX_DAMAGE_RECTS, MAX_PAINT_ENLARGEMENT};
use spinext_core::{
    Error, Frame, ImageDesc, ImageId, ImageKind, Paint, Rect, TexelRect, TimelineValue,
};

pub use crate::msl::{CopyRow, ImageRow, PaintRow, UploadWord};

use super::composite::{CompositeInputs, Level, composite_sources, div255};
use super::place::{FrameTables, rgba8, unpack_key};
use crate::msl::{PAINT_COVERAGE, PAINT_OPAQUE};

/// The words a colour image's first word is a multiple of: 256 bytes, a
/// multiple of the offset alignment of a buffer binding on every Metal
/// device, since a region is bound as a target. A coverage image is never
/// a target and starts on any word.
pub const COLOR_ALIGN: u32 = 64;

/// The words that the first word of an image of `kind` is a multiple of.
pub fn align_of(kind: ImageKind) -> u32 {
    match kind {
        ImageKind::Color => COLOR_ALIGN,
        ImageKind::Coverage => 1,
    }
}

/// The texels of a coverage image in one word.
const TEXELS_A_WORD: u32 = 4;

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
    let stride = match desc.kind {
        ImageKind::Color => desc.width,
        ImageKind::Coverage => desc.width.div_ceil(TEXELS_A_WORD),
    };
    ImageRow {
        base,
        stride,
        words: stride * desc.height,
        page: 0,
    }
}

/// The image and paint rows of `frame`, `image_of` giving each image's
/// row and what it is; and, in `tables` ([`super::place::frame_tables`]'s
/// of the same frame), each painted instance's row changed so that place
/// and segment need not know of images:
///
/// - `reserved0` is the paint's index plus one;
/// - the clip rectangle is cut to the paint's footprint (R37);
/// - the colour word is alpha 255 for an opaque paint of a colour image,
///   else 0: the opaque skip reads only its alpha. A coverage image's
///   colour is in its paint row.
///
/// The rows of instances without a paint, the groups and the background
/// are left as they are. Checks nothing: the caller validates the frame.
pub fn image_tables(
    frame: &Frame,
    tables: &mut FrameTables,
    mut image_of: impl FnMut(ImageId) -> (ImageRow, ImageDesc),
) -> ImageTables {
    let mut out = ImageTables::default();
    // Each named image's row index and what it is.
    let mut named: HashMap<ImageId, (u32, ImageDesc)> = HashMap::new();
    for (k, p) in frame.paints.iter().enumerate() {
        let (image, desc) = *named.entry(p.image).or_insert_with(|| {
            let (row, desc) = image_of(p.image);
            out.images.push(row);
            (out.images.len() as u32 - 1, desc)
        });
        let r = p.source;
        out.paints.push(PaintRow {
            image,
            first: r.u0 | r.v0 << 16,
            end: r.u1 | r.v1 << 16,
            ax: p.ax as u32,
            ay: p.ay as u32,
            form: u32::from(p.m)
                | match desc.kind {
                    ImageKind::Coverage => PAINT_COVERAGE,
                    ImageKind::Color if p.opaque => PAINT_OPAQUE,
                    ImageKind::Color => 0,
                },
            color: rgba8(frame.instances[p.instance as usize].color),
            pad: 0,
        });
        let row = &mut tables.instances[p.instance as usize];
        let (x0, y0, x1, y1) = footprint(p);
        row.reserved0 = k as u32 + 1;
        row.clip_x0 = row.clip_x0.max(x0);
        row.clip_y0 = row.clip_y0.max(y0);
        row.clip_x1 = row.clip_x1.min(x1);
        row.clip_y1 = row.clip_y1.min(y1);
        row.color = if desc.kind == ImageKind::Color && p.opaque {
            0xFF00_0000
        } else {
            0
        };
    }
    out
}

/// Checks a render of the valid `frame` with `damage` in place of its own
/// into `image`, which is `desc` if it is held, in the order
/// `MetalRenderer::render_to_image` states.
pub(crate) fn validate_render_into(
    frame: &Frame,
    damage: &[Rect],
    image: ImageId,
    desc: Option<ImageDesc>,
) -> Result<(), Error> {
    validate_damage(damage)?;
    let desc = desc.ok_or(Error::UnknownImage { image, paint: None })?;
    if (desc.width, desc.height) != (frame.size.width, frame.size.height) {
        return Err(Error::ImageSizeMismatch {
            image,
            width: desc.width,
            height: desc.height,
            frame: frame.size,
        });
    }
    if desc.kind == ImageKind::Coverage {
        return Err(Error::RenderIntoCoverage { image });
    }
    match frame.paints.iter().position(|p| p.image == image) {
        Some(paint) => Err(Error::PaintReadsTarget { paint, image }),
        None => Ok(()),
    }
}

/// R7's checks of a list of damage rectangles: their count, then each
/// one's coordinates.
pub(crate) fn validate_damage(damage: &[Rect]) -> Result<(), Error> {
    if damage.len() > MAX_DAMAGE_RECTS {
        return Err(Error::TooManyDamageRects {
            count: damage.len(),
        });
    }
    match damage.iter().position(|r| !r.in_range()) {
        Some(index) => Err(Error::DamageOutOfRange {
            index,
            rect: damage[index],
        }),
        None => Ok(()),
    }
}

/// R50: a paint's footprint, [ax, ax + S·(u1 − u0)) × [ay, ay + S·(v1 − v0)),
/// as (x0, y0, x1, y1): within 2^20 + 2^8·2^13 of 0 under R7's limits.
fn footprint(p: &Paint) -> (i32, i32, i32, i32) {
    let (w, h) = (p.source.u1 - p.source.u0, p.source.v1 - p.source.v0);
    (
        p.ax,
        p.ay,
        p.ax + ((w << p.m) as i32),
        p.ay + ((h << p.m) as i32),
    )
}

/// The texels of the source rectangle read on one axis, and the weight of
/// the second.
struct Axis {
    first: u32,
    second: u32,
    weight: u32,
}

/// R50 on one axis, in the kernel's wrapping 32-bit arithmetic: at surface
/// coordinate `at` for the origin `origin` and the source's texels `first`
/// to `end`, enlarged by 2^m.
///
/// n = 2·(at − origin) + 1 − S, i = ⌊n / 2S⌋ (an arithmetic shift) and the
/// weight n mod 2S (a mask), both exact for a negative n.
fn axis(at: i32, origin: u32, first: u32, end: u32, m: u32) -> Axis {
    let s = 1u32 << m;
    let n = (at as u32)
        .wrapping_sub(origin)
        .wrapping_mul(2)
        .wrapping_add(1)
        .wrapping_sub(s);
    let i = (n as i32) >> (m + 1);
    // The clamp into the source rectangle: at most 2^16 texels.
    let last = end.saturating_sub(first).saturating_sub(1);
    let texel = |i: i32| first + (i.max(0) as u32).min(last);
    Axis {
        first: texel(i),
        second: texel(i.wrapping_add(1)),
        weight: n & (2 * s - 1),
    }
}

/// The word of the pool that holds texel (`u`, `v`) of `row`, clamped to
/// the image's words, then to the pool's.
fn texel_word(row: &ImageRow, coverage: bool, u: u32, v: u32, pool: &[u32]) -> u32 {
    let last = pool.len() as u32 - 1;
    let column = if coverage { u >> 2 } else { u };
    let offset = v
        .wrapping_mul(row.stride)
        .wrapping_add(column)
        .min(row.words.saturating_sub(1));
    let base = row.base.min(last);
    pool[(base + offset.min(last - base)) as usize]
}

/// The four channels of texel (`u`, `v`) of `row`; a coverage texel's
/// value in each.
fn texel(row: &ImageRow, coverage: bool, u: u32, v: u32, pool: &[u32]) -> [u32; 4] {
    let word = texel_word(row, coverage, u, v, pool);
    if coverage {
        [(word >> (8 * (u & 3))) & 0xFF; 4]
    } else {
        word.to_le_bytes().map(u32::from)
    }
}

/// R50: the value of paint row `paint` at surface pixel (`x`, `y`), after
/// alpha 255 for an opaque paint and the clamp to alpha, as an `RGBA8`
/// word; for a coverage image, the value p in each of the four bytes.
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
    let ImageTables {
        images: rows,
        paints,
    } = images.tables;
    let p = &paints[paint.min(paints.len() as u32 - 1) as usize];
    let row = &rows[p.image.min(rows.len() as u32 - 1) as usize];
    let coverage = p.form & PAINT_COVERAGE != 0;
    let m = (p.form & 0xF).min(MAX_PAINT_ENLARGEMENT.into());
    let u = axis(x, p.ax, p.first & 0xFFFF, p.end & 0xFFFF, m);
    let v = axis(y, p.ay, p.first >> 16, p.end >> 16, m);
    let at = |u: u32, v: u32| texel(row, coverage, u, v, images.pool);
    let mut value = at(u.first, v.first);
    if m != 0 {
        // The weights sum to 4S² ≤ 2^18, so a sum is below 2^26.
        let two = 2u32 << m;
        let texels = [
            (value, (two - u.weight) * (two - v.weight)),
            (at(u.second, v.first), u.weight * (two - v.weight)),
            (at(u.first, v.second), (two - u.weight) * v.weight),
            (at(u.second, v.second), u.weight * v.weight),
        ];
        value = core::array::from_fn(|c| {
            let sum: u32 = texels.iter().map(|(t, w)| t[c] * w).sum();
            (sum + (2 << (2 * m))) >> (2 * m + 2)
        });
    }
    if !coverage {
        // An opaque paint's alpha first, then the clamp to it.
        if p.form & PAINT_OPAQUE != 0 {
            value[3] = 255;
        }
        value = value.map(|c| c.min(value[3]));
    }
    u32::from_le_bytes(value.map(|c| c as u8))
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
    composite_sources::<L>(
        inp,
        target,
        counts,
        |key| {
            let f = unpack_key(key);
            (f.slot, f.record)
        },
        |ins, x, y, cov| {
            let opacity = ins.opacity as u8;
            if ins.reserved0 == 0 {
                return L::source(cov, opacity, ins.color);
            }
            let paint = ins.reserved0 - 1;
            let paints = &images.tables.paints;
            let p = &paints[paint.min(paints.len() as u32 - 1) as usize];
            let value = paint_value(images, paint, x, y);
            if p.form & PAINT_COVERAGE != 0 {
                // R38: s = div255(div255(cov·p)·o).
                let cov = div255(u32::from(cov) * (value & 0xFF)) as u8;
                L::source(cov, opacity, p.color)
            } else {
                L::source(cov, opacity, value)
            }
        },
    );
}

/// The upload: each staged word's value written to the pool's word `at`.
/// A word whose `at` is not in the pool is not written. No two staged
/// words have the same `at` ([`Uploads`]).
pub fn upload(words: &[UploadWord], pool: &mut [u32]) {
    for w in words {
        if let Some(word) = pool.get_mut(w.at as usize) {
            *word = w.value;
        }
    }
}

/// The growth copy: word i of `words`, which lies in the last row of
/// `rows` whose `first` is at most i, copies the old pool's word
/// `base + (i - first)` to the same word of `new`, and copies nothing when
/// that word is not in `old` or not in `new`. Rows are in ascending
/// `first`, the first one's 0.
pub fn copy_live(rows: &[CopyRow], words: u32, old: &[u32], new: &mut [u32]) {
    let end = old.len().min(new.len()) as u32;
    for i in 0..words {
        // The last row whose `first` is at most i; the first one's is 0.
        let r = rows[rows.partition_point(|r| r.first <= i) - 1];
        let k = i - r.first;
        if r.base < end && k < end - r.base {
            new[(r.base + k) as usize] = old[(r.base + k) as usize];
        }
    }
}

/// The rows of a growth copy of `live`, and the words it copies.
pub fn copy_table(live: &[Range<u32>]) -> (Vec<CopyRow>, u32) {
    let mut first = 0;
    let rows = live
        .iter()
        .map(|r| {
            let row = CopyRow {
                first,
                base: r.start,
            };
            first += r.end - r.start;
            row
        })
        .collect();
    (rows, first)
}

/// The words of the pool that takes the place of one of `have` words in
/// which `words` words at `align` were not found: `have` doubled until the
/// words it gains hold them wherever the old pool ends.
///
/// # Panics
///
/// If the pool would hold 2^32 words or more.
pub fn grown_words(have: u32, words: u32, align: u32) -> u32 {
    let need = u64::from(have).next_multiple_of(align.into()) + u64::from(words);
    let mut n = u64::from(have.max(1));
    while n < need {
        n *= 2;
    }
    u32::try_from(n).expect("an image pool within 2^32 words")
}

/// A range given back and not yet free.
#[derive(Clone, Copy, Debug)]
struct Waiting {
    base: u32,
    words: u32,
    /// The value it waits for; `None` until [`Ranges::committed`].
    until: Option<TimelineValue>,
}

/// The image pool's ranges (design/024, section 2, "Growth" and
/// "Release"), in words: first fit, never compacted.
#[derive(Debug, Default)]
pub struct Ranges {
    words: u32,
    /// Free ranges, first word to length; no two touch.
    free: BTreeMap<u32, u32>,
    /// Ranges taken, first word to length.
    taken: BTreeMap<u32, u32>,
    waiting: Vec<Waiting>,
}

impl Ranges {
    /// A pool of `words` words, all free.
    pub fn new(words: u32) -> Self {
        let mut r = Self::default();
        r.grow(words);
        r
    }

    /// The pool's words.
    pub fn words(&self) -> u32 {
        self.words
    }

    /// Takes `words` words from the lowest multiple of `align` where that
    /// many are free, and returns their first; `None` if there is none. A
    /// range given back is free once the value it waits for is at most
    /// `completed`; free ranges that touch are one.
    pub fn take(&mut self, words: u32, align: u32, completed: TimelineValue) -> Option<u32> {
        let waiting = core::mem::take(&mut self.waiting);
        for w in waiting {
            if w.until.is_some_and(|v| v <= completed) {
                self.free(w.base, w.words);
            } else {
                self.waiting.push(w);
            }
        }
        let (start, length, base) = self.free.iter().find_map(|(&start, &length)| {
            let base = u64::from(start).next_multiple_of(align.into());
            (base + u64::from(words) <= u64::from(start) + u64::from(length)).then_some((
                start,
                length,
                base as u32,
            ))
        })?;
        self.free.remove(&start);
        if base > start {
            self.free.insert(start, base - start);
        }
        let (end, free_end) = (base + words, start + length);
        if end < free_end {
            self.free.insert(end, free_end - end);
        }
        self.taken.insert(base, words);
        Some(base)
    }

    /// Adds a range to the free ones, as one with those it touches.
    fn free(&mut self, base: u32, words: u32) {
        let (mut start, mut end) = (base, base + words);
        if let Some((&b, &n)) = self.free.range(..base).next_back()
            && b + n == base
        {
            self.free.remove(&b);
            start = b;
        }
        if let Some(n) = self.free.remove(&end) {
            end += n;
        }
        self.free.insert(start, end - start);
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
        let words = self
            .taken
            .remove(&base)
            .unwrap_or_else(|| panic!("no range is taken at word {base}"));
        self.waiting.push(Waiting { base, words, until });
    }

    /// A command buffer that a range given back with `None` waits for was
    /// committed with `value`.
    pub fn committed(&mut self, value: TimelineValue) {
        for w in &mut self.waiting {
            w.until.get_or_insert(value);
        }
    }

    /// Makes the pool `words` words long; the words it gains are free.
    ///
    /// # Panics
    ///
    /// If the pool is longer already.
    pub fn grow(&mut self, words: u32) {
        assert!(words >= self.words, "a pool of {} words", self.words);
        let old = core::mem::replace(&mut self.words, words);
        if words > old {
            self.free(old, words - old);
        }
    }

    /// The ranges taken and not given back, ascending: what a growth
    /// copies.
    pub fn live(&self) -> Vec<Range<u32>> {
        self.taken.iter().map(|(&b, &n)| b..b + n).collect()
    }
}

/// A rectangle of an image's words: columns [x0, x1) of its rows
/// [y0, y1), a column a word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct WordRect {
    x0: u32,
    y0: u32,
    x1: u32,
    y1: u32,
}

impl WordRect {
    /// The words that hold `rect` of an image of `desc`.
    fn of(desc: ImageDesc, rect: TexelRect) -> Self {
        let (x0, x1) = match desc.kind {
            ImageKind::Color => (rect.u0, rect.u1),
            ImageKind::Coverage => (rect.u0 / TEXELS_A_WORD, rect.u1.div_ceil(TEXELS_A_WORD)),
        };
        Self {
            x0,
            y0: rect.v0,
            x1,
            y1: rect.v1,
        }
    }

    /// The parts of `self` outside `cut`, none of them empty.
    fn outside(self, cut: Self) -> impl Iterator<Item = Self> {
        let (y0, y1) = (cut.y0.max(self.y0), cut.y1.min(self.y1));
        let (x0, x1) = (cut.x0.max(self.x0), cut.x1.min(self.x1));
        let parts = if x0 >= x1 || y0 >= y1 {
            [Some(self), None, None, None]
        } else {
            let part = |x0, y0, x1, y1| (x0 < x1 && y0 < y1).then_some(Self { x0, y0, x1, y1 });
            [
                part(self.x0, self.y0, self.x1, y0),
                part(self.x0, y0, x0, y1),
                part(x1, y0, self.x1, y1),
                part(self.x0, y1, self.x1, self.y1),
            ]
        };
        parts.into_iter().flatten()
    }
}

/// The rows of a write of `rect` of an image of `desc` whose row is `row`:
/// for each, the pool's word where it starts and its bytes. `bytes` is as
/// `Renderer::write_image` takes it, and the write valid. A row starts on a
/// word; where it ends inside one, at a coverage image's edge, the word's
/// other bytes are 0.
pub(crate) fn write_rows<'a>(
    row: &ImageRow,
    desc: ImageDesc,
    rect: TexelRect,
    bytes: &'a [u8],
) -> impl Iterator<Item = (u32, &'a [u8])> {
    let at = WordRect::of(desc, rect);
    let first = row.base + at.y0 * row.stride + at.x0;
    let stride = row.stride;
    let line = (rect.u1 - rect.u0) as usize * desc.kind.texel_bytes();
    (0..)
        .zip(bytes.chunks_exact(line))
        .map(move |(y, line)| (first + y * stride, line))
}

/// One staged write: the words of a rectangle, and the parts of it that no
/// later write covers.
#[derive(Debug)]
struct Staged {
    at: WordRect,
    /// The rectangle's words, row by row; empty when each is 0.
    values: Vec<u32>,
    parts: Vec<WordRect>,
}

/// An image's staged writes, in call order.
#[derive(Debug)]
struct Pending {
    base: u32,
    stride: u32,
    writes: Vec<Staged>,
}

/// The uploads staged and not yet encoded (design/024, section 2, O3 and
/// "One dispatch for a command buffer's uploads").
///
/// For each image, no two of its pending words have the same destination:
/// a later write drops the words of earlier ones that it covers.
#[derive(Debug, Default)]
pub struct Uploads {
    pending: BTreeMap<ImageId, Pending>,
}

impl Uploads {
    /// No upload pending.
    pub fn new() -> Self {
        Self::default()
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
        let at = WordRect::of(desc, rect);
        let mut values = Vec::with_capacity(((at.x1 - at.x0) * (at.y1 - at.y0)) as usize);
        for (_, line) in write_rows(row, desc, rect, bytes) {
            values.extend(line.chunks(4).map(|bytes| {
                let mut word = [0; 4];
                word[..bytes.len()].copy_from_slice(bytes);
                u32::from_le_bytes(word)
            }));
        }
        self.push(image, row, at, values);
    }

    /// Stages a write of 0 to every word of `image`, whose row is `row`.
    pub fn stage_zeros(&mut self, image: ImageId, row: &ImageRow) {
        let at = WordRect {
            x0: 0,
            y0: 0,
            x1: row.stride,
            y1: row.words / row.stride,
        };
        self.push(image, row, at, Vec::new());
    }

    fn push(&mut self, image: ImageId, row: &ImageRow, at: WordRect, values: Vec<u32>) {
        let pending = self.pending.entry(image).or_insert_with(|| Pending {
            base: row.base,
            stride: row.stride,
            writes: Vec::new(),
        });
        pending.writes.retain_mut(|w| {
            w.parts = w.parts.iter().flat_map(|p| p.outside(at)).collect();
            !w.parts.is_empty()
        });
        pending.writes.push(Staged {
            at,
            values,
            parts: vec![at],
        });
    }

    /// Whether an upload to `image` is pending.
    pub fn is_pending(&self, image: ImageId) -> bool {
        self.pending.contains_key(&image)
    }

    /// The words of the pending uploads of `images`, which stay pending.
    pub fn words(&self, images: &[ImageId]) -> Vec<UploadWord> {
        let mut out = Vec::new();
        for image in images.iter().collect::<BTreeSet<_>>() {
            let Some(p) = self.pending.get(image) else {
                continue;
            };
            for w in &p.writes {
                for part in &w.parts {
                    for y in part.y0..part.y1 {
                        for x in part.x0..part.x1 {
                            let k = (y - w.at.y0) * (w.at.x1 - w.at.x0) + (x - w.at.x0);
                            out.push(UploadWord {
                                at: p.base + y * p.stride + x,
                                value: w.values.get(k as usize).copied().unwrap_or(0),
                            });
                        }
                    }
                }
            }
        }
        out
    }

    /// Removes the pending uploads of `images` and returns their words,
    /// in no particular order: the staged words of one dispatch.
    pub fn take(&mut self, images: &[ImageId]) -> Vec<UploadWord> {
        let words = self.words(images);
        for &image in images {
            self.forget(image);
        }
        words
    }

    /// Drops the pending uploads of a released image.
    pub fn forget(&mut self, image: ImageId) {
        self.pending.remove(&image);
    }
}
