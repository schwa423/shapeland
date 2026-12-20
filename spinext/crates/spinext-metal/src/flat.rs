// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! design/017's flat stage on the GPU (`flat.metal`): the arena of
//! uploaded flattened paths, the CPU's tables for a flush's flat fills,
//! the stage's dispatches, and the test hooks that run it alone
//! (`run_flat_stage`, `run_flat_chains`).
//!
//! **The arena** ("What lives on the GPU"): one shared buffer of `u32`
//! words the CPU appends to and the GPU only reads. Per path, from its
//! base: the n points of its kept subpaths (subpaths of at least two
//! stored points), point i at words base + 2i (q_x) and base + 2i + 1
//! (q_y), then one word per kept subpath, its end counted from the path's
//! first kept point. A path with n = 0 takes no words. An upload writes at
//! the end, a range no command buffer reads: it neither waits nor
//! commits. A full arena is replaced by one of twice the size (doubled
//! until the path fits) holding the old used words verbatim, so bases do
//! not change; command buffers already committed retain the old buffer. A
//! release marks the path dead and adds its words to the holes; they are
//! never written again in that buffer. A compaction, due when the holes
//! exceed the live words, copies on the CPU every path that is live or
//! named by a queued fill into a new buffer of the same capacity, in base
//! order, and rewrites those bases.
//!
//! **The tables** ("Test surfaces", "The layout, exactly"): [`flat_rows`]
//! writes one [`FlatRow`] per fill with n > 0 and cuts the fills into
//! chains with their bases and bounds, which [`crate::model::flat`]'s
//! `flat_tables` states; [`flat_chain_fills`] gives a flat chain's
//! `BatchFill`s and key, as the model's `flat_batch`.
//!
//! **The dispatches**: [`encode_flat_transform`], one per flush, and per
//! flat chain [`encode_flat_items`], the scan over the chain's item counts
//! bound at its offset ([`crate::batch::scan_into`], with
//! [`flat_scan_params`]) and `flat_expand`. The chain's own twenty
//! dispatches and its sort follow unchanged
//! ([`crate::batch::encode_emit_into`],
//! [`crate::batch::encode_sort_reduce_into`]).

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

use objc2::rc::Retained;
use objc2_metal::{MTLBuffer, MTLCommandEncoder, MTLDevice, MTLResourceOptions};
use spinext_core::flat::{FlatFigures, PlacedBounds, validate_flat, validate_placed};
use spinext_core::layout::{
    BatchFill, BatchItem, BatchPieceKey, Entry, PoolState, RasterHeader, Segment, bits_for,
};
use spinext_core::{Error, FlatPath, Placed};

use crate::batch::{
    Arg, ChainInput, Grown, PoolTarget, Scratch, TABLE_ALIGN, encode_emit_into,
    encode_sort_reduce_into, fill_at, read_at, run, scan_into, scratch_bytes, write_at, write_each,
};
use crate::kernels::{Kernels, bytes_of, make_pipeline, upload};
use crate::metal::{
    Buffer, ComputeEncoder, Device, Pipeline, commit_and_wait, compile, compute_encoder,
};
use crate::model::flat::{
    FLAT_ITEM_ALIGN, FLAT_SEGMENT_ALIGN, FlatChain, FlatRow, FlatStageOutput, FlatTables,
};
use crate::model::rasterize::rule_word;
use crate::msl::{
    FlatExpandParams, FlatTransformParams, RASTER_SCAN_BLOCK, RASTER_THREADS, RC_FLAT_LEN,
    RC_FLAT_TOTAL, RC_LOOP_WORDS, RC_WORDS, ScanParams,
};
use crate::raster::{PIECE_CAPACITY, RC_KEYS};
use crate::renderer::MetalRenderer;
use crate::renderer::testing::{ArenaLog, FlatChainsOutput};

/// The flat kernels' source, after the generated header, the batch
/// structs, the flat counts words and the flat declarations.
pub const FLAT_SOURCE: &str = include_str!("flat.metal");

/// `flat.metal`'s pipelines.
pub(crate) struct FlatPipelines {
    transform: Retained<Pipeline>,
    expand: Retained<Pipeline>,
}

impl FlatPipelines {
    /// Compiles `flat.metal` on `device`.
    ///
    /// # Panics
    ///
    /// As [`make_pipeline`] does, or if the source does not compile.
    pub(crate) fn new(device: &Device) -> Self {
        let source = format!(
            "{}\n{}\n{}\n{}",
            crate::msl::batch_declarations(),
            crate::msl::flat_constants(),
            crate::msl::flat_declarations(),
            FLAT_SOURCE
        );
        let library = compile(device, &source).unwrap_or_else(|e| panic!("flat.metal: {e}"));
        let make = |name: &str| make_pipeline(device, &library, name, RASTER_THREADS);
        Self {
            transform: make("flat_transform"),
            expand: make("flat_expand"),
        }
    }
}

/// The scan's parameters with `len_word` and `total_word`, which must be
/// two distinct flat words: the scan's kernels index the counts buffer
/// with them unclamped, and the batch and raster kernels' loops never
/// name a flat word.
///
/// # Panics
///
/// If either word is outside `RC_LOOP_WORDS..RC_WORDS`, or they are
/// equal.
fn flat_words_params(len_word: u32, total_word: u32, cap: u32) -> ScanParams {
    let flat = RC_LOOP_WORDS..RC_WORDS;
    assert!(
        flat.contains(&(len_word as usize)),
        "the flat scan's len_word {len_word} is not a flat counts word"
    );
    assert!(
        flat.contains(&(total_word as usize)),
        "the flat scan's total_word {total_word} is not a flat counts word"
    );
    assert!(
        len_word != total_word,
        "the flat scan's len_word and total_word are both {len_word}"
    );
    ScanParams {
        len_word,
        total_word,
        cap,
    }
}

/// design/017: a flat chain's scan over its item counts: its length the
/// counts word `RC_FLAT_LEN`, its total to `RC_FLAT_TOTAL`, its cap
/// `cap`, the chain's segment count.
pub(crate) fn flat_scan_params(cap: u32) -> ScanParams {
    flat_words_params(RC_FLAT_LEN, RC_FLAT_TOTAL, cap)
}

// ------------------------------------------------------------- arena

/// The arena's capacity at its first upload, in words (256 KB).
const ARENA_START_WORDS: u64 = 1 << 16;

/// The renderer's record of one uploaded path.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ArenaRecord {
    /// Its figures.
    pub(crate) figures: FlatFigures,
    /// Its first word.
    pub(crate) base: u32,
    /// Its words: 2n + its kept subpaths.
    pub(crate) words: u32,
    /// Released.
    pub(crate) dead: bool,
    /// The queued fills naming it.
    pub(crate) queued: u32,
}

/// A hasher for flat ids: the id times a 64-bit odd constant, the
/// 128-bit product's halves xored, so that both the low bits (the
/// table's bucket) and the high bits (its tag) depend on every bit of
/// the id.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct IdHasher(u64);

impl IdHasher {
    const K: u64 = 0x9e37_79b9_7f4a_7c15;

    fn mix(&mut self, v: u64) {
        let p = u128::from(self.0 ^ v) * u128::from(Self::K);
        self.0 = (p as u64) ^ ((p >> 64) as u64);
    }
}

impl Hasher for IdHasher {
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.mix(u64::from(b));
        }
    }

    fn write_u32(&mut self, v: u32) {
        self.mix(u64::from(v));
    }

    fn finish(&self) -> u64 {
        self.0
    }
}

/// The book's records by flat id, with the operations of the ordered map
/// it replaces: `entries` in increasing id order (the order of
/// [`Self::retain`] and [`Self::iter_mut`]), and `index`, each held id's
/// position in `entries`, a hash table, so a lookup is O(1) expected and
/// no search of a tree. Memory is O(records held), whatever the ids'
/// values: a store whose ids start near `u32::MAX`, or that skips ids,
/// allocates nothing by an id's value. An insert above every held id
/// appends; one below shifts the entries above it and their positions,
/// O(records) (ids are issued in increasing order, so only a forced next
/// id does that).
#[derive(Debug, Default)]
pub(crate) struct FlatRecords {
    entries: Vec<(u32, ArenaRecord)>,
    index: HashMap<u32, u32, BuildHasherDefault<IdHasher>>,
}

impl FlatRecords {
    /// Holds `record` under `id`; returns the record it replaces.
    pub(crate) fn insert(&mut self, id: u32, record: ArenaRecord) -> Option<ArenaRecord> {
        if let Some(&at) = self.index.get(&id) {
            return Some(core::mem::replace(&mut self.entries[at as usize].1, record));
        }
        let at = self.entries.partition_point(|&(held, _)| held < id);
        self.entries.insert(at, (id, record));
        for (i, &(held, _)) in self.entries.iter().enumerate().skip(at) {
            self.index.insert(held, i as u32);
        }
        None
    }

    /// The record of `id`.
    pub(crate) fn get(&self, id: &u32) -> Option<&ArenaRecord> {
        let &at = self.index.get(id)?;
        Some(&self.entries[at as usize].1)
    }

    /// The record of `id`, mutable.
    pub(crate) fn get_mut(&mut self, id: &u32) -> Option<&mut ArenaRecord> {
        let &at = self.index.get(id)?;
        Some(&mut self.entries[at as usize].1)
    }

    /// Whether `id` is held.
    #[cfg(test)]
    pub(crate) fn contains_key(&self, id: &u32) -> bool {
        self.index.contains_key(id)
    }

    /// Keeps the records for which `keep` holds, visited in increasing id
    /// order.
    pub(crate) fn retain(&mut self, mut keep: impl FnMut(&u32, &mut ArenaRecord) -> bool) {
        let before = self.entries.len();
        self.entries.retain_mut(|(id, r)| keep(id, r));
        if self.entries.len() != before {
            self.index.clear();
            for (i, &(id, _)) in self.entries.iter().enumerate() {
                self.index.insert(id, i as u32);
            }
        }
    }

    /// The records, in increasing id order.
    pub(crate) fn iter_mut(&mut self) -> impl Iterator<Item = (u32, &mut ArenaRecord)> {
        self.entries.iter_mut().map(|(id, r)| (*id, r))
    }

    /// The records held.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }
}

/// The arena's layout and counts, apart from its buffer: where each path
/// is, the capacity, and what growth and compaction do.
#[derive(Debug, Default)]
pub(crate) struct ArenaBook {
    records: FlatRecords,
    /// The buffer's capacity in words.
    capacity: u64,
    /// Words appended: the next base.
    end: u64,
    live: u64,
    holes: u64,
    growths: u32,
    compactions: u32,
}

/// One path's words copied by a compaction: from `from` to `to`, `words`
/// of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Move {
    pub(crate) from: u32,
    pub(crate) to: u32,
    pub(crate) words: u32,
}

impl ArenaBook {
    /// An arena of `capacity` words holding nothing.
    pub(crate) fn with_capacity(capacity: u64) -> Self {
        Self {
            capacity,
            ..Self::default()
        }
    }

    /// Records the path `id` with `figures` at the end, and returns its
    /// base and, when it does not fit, the capacity of the arena that
    /// replaces this one: the capacity (at least [`ARENA_START_WORDS`])
    /// doubled until it holds the end and the path's words.
    ///
    /// # Panics
    ///
    /// If `id` is held, or the arena's words would reach 2^32.
    pub(crate) fn upload(&mut self, id: u32, figures: FlatFigures) -> (u32, Option<u64>) {
        let words = 2 * u64::from(figures.segments) + u64::from(figures.subpaths);
        let need = self.end + words;
        assert!(
            need < 1 << 32,
            "internal error: an arena of {need} words exceeds a u32 index"
        );
        let grow = (need > self.capacity).then(|| {
            let mut n = self.capacity.max(ARENA_START_WORDS);
            while n < need {
                n *= 2;
            }
            n
        });
        if let Some(n) = grow {
            self.capacity = n;
            self.growths += 1;
        }
        let base = self.end as u32;
        let old = self.records.insert(
            id,
            ArenaRecord {
                figures,
                base,
                words: words as u32,
                dead: false,
                queued: 0,
            },
        );
        assert!(old.is_none(), "internal error: flat id {id} uploaded twice");
        self.end = need;
        self.live += words;
        (base, grow)
    }

    /// The live record of `id`.
    ///
    /// # Errors
    ///
    /// `UnknownFlat` when `id` was never uploaded or is released.
    pub(crate) fn get(&self, id: u32) -> Result<&ArenaRecord, Error> {
        match self.records.get(&id) {
            Some(r) if !r.dead => Ok(r),
            _ => Err(Error::UnknownFlat(spinext_core::flat_renderer::FlatId(id))),
        }
    }

    /// The record of `id`, live or released, while the book keeps it: a
    /// released path stays until a compaction finds no queued fill
    /// naming it.
    pub(crate) fn record_mut(&mut self, id: u32) -> Option<&mut ArenaRecord> {
        self.records.get_mut(&id)
    }

    /// Marks `id` released: its words become holes.
    ///
    /// # Errors
    ///
    /// As [`Self::get`].
    pub(crate) fn release(&mut self, id: u32) -> Result<(), Error> {
        self.get(id)?;
        let r = self.records.get_mut(&id).expect("held above");
        r.dead = true;
        self.live -= u64::from(r.words);
        self.holes += u64::from(r.words);
        Ok(())
    }

    /// Whether the next flush compacts first: the holes exceed the live
    /// words.
    pub(crate) fn needs_compaction(&self) -> bool {
        self.holes > self.live
    }

    /// The compaction: every path live or named by a queued fill, in base
    /// order, moved to the front; the others forgotten. Returns the
    /// copies to make into a new buffer of the same capacity.
    pub(crate) fn compact(&mut self) -> Vec<Move> {
        self.records.retain(|_, r| !r.dead || r.queued > 0);
        // In id order, then stably by base: paths of equal base (n = 0)
        // keep their id order.
        let mut order: Vec<&mut ArenaRecord> = self.records.iter_mut().map(|(_, r)| r).collect();
        order.sort_by_key(|r| r.base);
        let mut moves = Vec::with_capacity(order.len());
        let (mut end, mut holes) = (0u64, 0u64);
        for r in order {
            moves.push(Move {
                from: r.base,
                to: end as u32,
                words: r.words,
            });
            r.base = end as u32;
            end += u64::from(r.words);
            if r.dead {
                holes += u64::from(r.words);
            }
        }
        self.end = end;
        self.holes = holes;
        self.compactions += 1;
        moves
    }

    /// The counts `arena_log` reports.
    pub(crate) fn log(&self) -> ArenaLog {
        ArenaLog {
            words: self.capacity,
            end: self.end,
            live: self.live,
            holes: self.holes,
            growths: self.growths,
            compactions: self.compactions,
        }
    }
}

/// The subpaths of `f` the arena keeps: those of at least two points, in
/// order.
fn kept_subpaths(f: &FlatPath) -> impl Iterator<Item = &[[i32; 2]]> + Clone {
    let mut start = 0usize;
    f.subpath_ends.iter().filter_map(move |&end| {
        let sub = &f.points[start..end as usize];
        start = end as usize;
        (sub.len() >= 2).then_some(sub)
    })
}

/// The number of words of `f`'s kept subpaths in the arena's layout, and
/// those words in order: their points, then one end per kept subpath
/// (the words [`arena_words`] collects).
fn path_words(f: &FlatPath) -> (usize, impl Iterator<Item = u32>) {
    let kept = kept_subpaths(f);
    let (points, subpaths) = kept
        .clone()
        .fold((0usize, 0usize), |(p, s), sub| (p + sub.len(), s + 1));
    let words = kept
        .clone()
        .flat_map(|sub| sub.iter().flat_map(|q| [q[0] as u32, q[1] as u32]))
        .chain(kept.scan(0u32, |n, sub| {
            *n += sub.len() as u32;
            Some(*n)
        }));
    (2 * points + subpaths, words)
}

/// The words of `f`'s kept subpaths in the arena's layout: their points,
/// then one end per kept subpath.
#[cfg(test)]
fn arena_words(f: &FlatPath, figures: &FlatFigures) -> Vec<u32> {
    let mut out = Vec::with_capacity(2 * figures.segments as usize + figures.subpaths as usize);
    let mut ends = Vec::with_capacity(figures.subpaths as usize);
    let (mut start, mut kept) = (0usize, 0u32);
    for &end in &f.subpath_ends {
        let sub = &f.points[start..end as usize];
        start = end as usize;
        if sub.len() < 2 {
            continue;
        }
        for q in sub {
            out.push(q[0] as u32);
            out.push(q[1] as u32);
        }
        kept += sub.len() as u32;
        ends.push(kept);
    }
    out.extend_from_slice(&ends);
    out
}

/// A shared buffer of `words` words, contents unspecified.
fn arena_buffer(device: &Device, words: u64) -> Retained<Buffer> {
    device
        .newBufferWithLength_options(
            (4 * words).max(16) as usize,
            MTLResourceOptions::StorageModeShared,
        )
        .expect("an arena buffer")
}

/// Copies `words` words from word `from` of `src` to word `to` of `dst`.
///
/// # Panics
///
/// If either range is past its buffer.
fn copy_words(src: &Buffer, from: u32, dst: &Buffer, to: u32, words: u32) {
    let (from, to, n) = (4 * from as usize, 4 * to as usize, 4 * words as usize);
    assert!(
        from + n <= src.length() && to + n <= dst.length(),
        "arena copy"
    );
    // SAFETY: both are shared buffers holding their ranges (checked
    // above); the GPU never writes an arena, so `src` is read while at
    // most other GPU reads use it, and `dst` is a new buffer no command
    // buffer uses yet; the buffers are distinct allocations and no Rust
    // reference covers either range.
    unsafe {
        core::ptr::copy_nonoverlapping(
            src.contents().as_ptr().cast::<u8>().add(from).cast_const(),
            dst.contents().as_ptr().cast::<u8>().add(to),
            n,
        );
    }
}

/// The arena: its buffer and its book.
pub(crate) struct Arena {
    buffer: Option<Retained<Buffer>>,
    pub(crate) book: ArenaBook,
}

impl Arena {
    /// An arena with no buffer until its first upload.
    pub(crate) fn new() -> Self {
        Self {
            buffer: None,
            book: ArenaBook::default(),
        }
    }

    /// An arena whose buffer holds `words` words, made now.
    pub(crate) fn with_capacity(device: &Device, words: u64) -> Self {
        Self {
            buffer: Some(arena_buffer(device, words)),
            book: ArenaBook::with_capacity(words),
        }
    }

    /// Appends `f`, whose `validate_flat` gave `figures`, as `id`; returns
    /// its base. Never waits and never commits: the words written lie past
    /// every range a command buffer reads, and a growth copies into a new
    /// buffer.
    pub(crate) fn upload(
        &mut self,
        device: &Device,
        id: u32,
        f: &FlatPath,
        figures: FlatFigures,
    ) -> u32 {
        let old_end = self.book.end as u32;
        let (base, grow) = self.book.upload(id, figures);
        if let Some(words) = grow {
            let buffer = arena_buffer(device, words);
            if let Some(old) = &self.buffer {
                copy_words(old, 0, &buffer, 0, old_end);
            }
            self.buffer = Some(buffer);
        }
        let (n, mut words) = path_words(f);
        if n > 0 {
            write_each(self.buffer(), 4 * base as usize, n, |_| {
                words.next().expect("a path's words as counted")
            });
        }
        base
    }

    /// The path of `record` as the arena holds it: its kept subpaths'
    /// points and ends, with its figures' other fields. `transform_flat`
    /// gives the uploaded path's segments for it, since a dropped
    /// single-vertex subpath gives none. Read on the CPU from the buffer,
    /// which no command buffer writes, so it neither waits nor counts a
    /// read back.
    ///
    /// # Panics
    ///
    /// If the record's words lie past the buffer.
    pub(crate) fn path(&self, record: &ArenaRecord) -> FlatPath {
        let fig = &record.figures;
        let n = fig.segments as usize;
        let words = record.words as usize;
        let mut w = vec![0u32; words];
        if words > 0 {
            let buffer = self.buffer();
            let from = 4 * record.base as usize;
            assert!(
                from + 4 * words <= buffer.length()
                    && 4 * u64::from(record.base) + 4 * words as u64 <= 4 * self.book.end,
                "internal error: a flat path's words past the arena"
            );
            // SAFETY: shared storage holding the range (checked above),
            // which no command buffer writes (the GPU only reads an
            // arena) and the CPU wrote at upload or compaction, before
            // this call; `w` is a distinct allocation of `words` words.
            unsafe {
                core::ptr::copy_nonoverlapping(
                    buffer
                        .contents()
                        .as_ptr()
                        .cast::<u8>()
                        .add(from)
                        .cast_const(),
                    w.as_mut_ptr().cast::<u8>(),
                    4 * words,
                );
            }
        }
        let points = w[..2 * n]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| [p[0] as i32, p[1] as i32])
            .collect();
        FlatPath {
            rule: fig.rule,
            level: fig.level,
            bbox: fig.bbox,
            origin: fig.origin,
            half_extent: fig.half_extent,
            exp: fig.exp,
            q_max: fig.q_max,
            points,
            subpath_ends: w[2 * n..].to_vec(),
        }
    }

    /// Compacts as [`ArenaBook::compact`] says, into a new buffer of the
    /// same capacity.
    pub(crate) fn compact(&mut self, device: &Device) {
        let moves = self.book.compact();
        let buffer = arena_buffer(device, self.book.capacity);
        for m in moves {
            copy_words(self.buffer(), m.from, &buffer, m.to, m.words);
        }
        self.buffer = Some(buffer);
    }

    /// The buffer.
    ///
    /// # Panics
    ///
    /// Before the first upload of an arena made by [`Self::new`].
    pub(crate) fn buffer(&self) -> &Buffer {
        self.buffer.as_deref().expect("an arena with a buffer")
    }

    /// The buffer, `None` before the first upload of a path with points.
    pub(crate) fn buffer_opt(&self) -> Option<&Buffer> {
        self.buffer.as_deref()
    }
}

// ------------------------------------------------------------ tables

/// One flat fill as the tables take it: where its path is and its
/// placement's bounds.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FlatFill {
    /// Its path's base in the arena.
    pub(crate) arena_base: u32,
    /// n.
    pub(crate) segments: u32,
    /// Its path's kept subpaths.
    pub(crate) subpaths: u32,
    /// Its path's fill rule, as a rule word.
    pub(crate) rule: u32,
    /// Its placement.
    pub(crate) placed: Placed,
    /// `validate_placed`'s bounds: the corner box, P and I.
    pub(crate) bounds: PlacedBounds,
}

/// What [`flat_rows`] laid out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct FlatLayout {
    /// The chains, in order.
    pub(crate) chains: Vec<FlatChain>,
    /// The rows written.
    pub(crate) rows: u32,
    /// Σ n: the transform's threads.
    pub(crate) segments: u32,
    /// The slots of the segment, fill-index and item-count buffers.
    pub(crate) slots: u32,
    /// The item slots.
    pub(crate) items: u32,
}

/// ⌈v / a⌉·a.
fn align_up(v: u32, a: u32) -> u32 {
    v.div_ceil(a) * a
}

/// The tables of `fills` cut into chains of `chains`' lengths, each
/// chain's bounds capped by `reserve` (pieces, items): calls `put(r, row)`
/// for each row r, in order, and returns the chains and sizes. A fill with
/// n = 0 keeps its index in its chain but has no row and no slot. Σ P and
/// Σ I saturate; the piece bound is capped at `reserve[0]`, at most
/// `u32::MAX`.
///
/// # Panics
///
/// If `chains` does not sum to the fills, or a size exceeds `u32::MAX`.
pub(crate) fn flat_rows(
    fills: &[FlatFill],
    chains: &[usize],
    reserve: [u32; 2],
    mut put: impl FnMut(u32, FlatRow),
) -> FlatLayout {
    assert_eq!(
        chains.iter().sum::<usize>(),
        fills.len(),
        "the chain lengths sum to the fills"
    );
    let mut layout = FlatLayout::default();
    let (mut segment_base, mut item_base) = (0u32, 0u32);
    let mut first = 0usize;
    for &len in chains {
        let rows_start = layout.rows;
        let mut in_chain = 0u32;
        let (mut pieces, mut items) = (0u64, 0u64);
        for (k, f) in fills[first..first + len].iter().enumerate() {
            pieces = pieces.saturating_add(f.bounds.pieces);
            items = items.saturating_add(f.bounds.items);
            if f.segments == 0 {
                continue;
            }
            put(
                layout.rows,
                FlatRow {
                    dense_base: layout.segments,
                    out_base: segment_base + in_chain,
                    arena_base: f.arena_base,
                    segments: f.segments,
                    ends_base: f.arena_base + 2 * f.segments,
                    subpaths: f.subpaths,
                    fill: u32::try_from(k).expect("a chain within 2^32 fills"),
                    pad: 0,
                    a: f.placed.a,
                    c: f.placed.c,
                },
            );
            layout.rows += 1;
            layout.segments = layout
                .segments
                .checked_add(f.segments)
                .expect("a flush within 2^32 segments");
            in_chain += f.segments;
        }
        first += len;
        let item_bound = items.min(u64::from(reserve[1])) as u32;
        layout.chains.push(FlatChain {
            rows: rows_start..layout.rows,
            segment_base,
            segments: in_chain,
            item_base,
            item_bound,
            piece_bound: pieces.min(u64::from(reserve[0])),
        });
        layout.slots = segment_base + in_chain;
        layout.items = item_base
            .checked_add(item_bound)
            .expect("a flush within 2^32 items");
        segment_base = align_up(layout.slots, FLAT_SEGMENT_ALIGN);
        item_base = align_up(layout.items, FLAT_ITEM_ALIGN);
    }
    layout
}

/// A flat chain's `BatchFill`s (its corner boxes, `row_base` the prefix
/// of rows + 1, `header` the fill's index in the chain, its rule), its row
/// words and its key: `for_batch` of the fill count and the largest
/// corner-box rows and columns.
pub(crate) fn flat_chain_fills(fills: &[FlatFill]) -> (Vec<BatchFill>, u32, BatchPieceKey) {
    let mut out = Vec::with_capacity(fills.len());
    let (mut row_words, mut rows, mut columns) = (0u32, 0u32, 0u32);
    for (k, f) in fills.iter().enumerate() {
        let b = f.bounds;
        out.push(BatchFill {
            row0: b.row0,
            column0: b.column0,
            rows: b.rows,
            columns: b.columns,
            row_base: row_words,
            header: k as u32,
            rule: f.rule,
            reserved0: 0,
        });
        row_words += b.rows + 1;
        rows = rows.max(b.rows);
        columns = columns.max(b.columns);
    }
    let key = BatchPieceKey::for_batch(fills.len() as u32, rows, columns);
    (out, row_words, key)
}

// -------------------------------------------------------- dispatches

/// Encodes `flat_transform` into `encoder`: one thread per dense segment
/// (`params.segments`).
#[expect(
    clippy::too_many_arguments,
    reason = "one buffer per binding of flat_transform"
)]
pub(crate) fn encode_flat_transform(
    k: &Kernels,
    encoder: &ComputeEncoder,
    rows: &Buffer,
    arena: &Buffer,
    params: FlatTransformParams,
    segments: &Buffer,
    fill_index: &Buffer,
    item_count: &Buffer,
) {
    run(
        encoder,
        &k.flat.transform,
        &[
            Arg::Buf(rows),
            Arg::Buf(arena),
            Arg::Bytes(bytes_of(core::slice::from_ref(&params))),
            Arg::Buf(segments),
            Arg::Buf(fill_index),
            Arg::Buf(item_count),
        ],
        params.segments as usize,
    );
}

/// The buffers a flat chain's scan and expand use besides its counts row.
pub(crate) struct ItemBuffers<'a> {
    /// The flush's item counts, one word per slot.
    pub(crate) item_count: &'a Buffer,
    /// The scan's positions: at least the chain's segments, in words.
    pub(crate) positions: &'a Buffer,
    /// The scan's block sums: at least ⌈segments / `RASTER_SCAN_BLOCK`⌉.
    pub(crate) sums: &'a Buffer,
    /// The flush's items.
    pub(crate) items: &'a Buffer,
}

/// Encodes a flat chain's items into `encoder`: the scan's three
/// dispatches over its item counts, `values` bound at its segment base,
/// then `flat_expand`, one thread per item slot of its item bound. `rc` is
/// its counts row, whose `RC_FLAT_LEN` holds its segment count.
pub(crate) fn encode_flat_items(
    k: &Kernels,
    encoder: &ComputeEncoder,
    chain: &FlatChain,
    rc: Arg<'_>,
    b: &ItemBuffers<'_>,
) {
    let bound = chain.segments as usize;
    scan_into(
        k,
        encoder,
        Arg::At(b.item_count, 4 * chain.segment_base as usize),
        rc,
        flat_scan_params(chain.segments),
        bound,
        b.sums,
        b.positions,
    );
    let params = FlatExpandParams {
        segments: chain.segments,
        items: chain.item_bound,
    };
    run(
        encoder,
        &k.flat.expand,
        &[
            Arg::Buf(b.positions),
            Arg::Bytes(bytes_of(core::slice::from_ref(&params))),
            rc,
            Arg::At(b.items, size_of::<BatchItem>() * chain.item_base as usize),
        ],
        chain.item_bound as usize,
    );
}

// ------------------------------------------------------------- hooks

/// Guard words past each hook buffer's used length.
const GUARD_WORDS: usize = 64;

/// The guard words' value.
const GUARD: u32 = 0x5AFE_6A4D;

/// The stride of the hooks' counts rows, in words: `TABLE_ALIGN` bytes.
const RC_STRIDE: usize = TABLE_ALIGN / 4;

/// A shared buffer of a hook: `used` bytes cleared, then
/// [`GUARD_WORDS`] guard words.
struct Guarded {
    buffer: Retained<Buffer>,
    used: usize,
}

impl Guarded {
    fn new(device: &Device, used: usize) -> Self {
        let used = used.next_multiple_of(4);
        let buffer = upload(device, &vec![0u32; used / 4 + GUARD_WORDS]);
        fill_at(&buffer, used, GUARD_WORDS, GUARD);
        Self { buffer, used }
    }

    fn of<T: crate::kernels::Plain>(device: &Device, values: &[T]) -> Self {
        let g = Self::new(device, size_of_val(values));
        write_at(&g.buffer, 0, values);
        g
    }

    fn intact(&self) -> bool {
        read_at::<u32>(&self.buffer, self.used, GUARD_WORDS)
            .iter()
            .all(|&w| w == GUARD)
    }
}

/// What the stage's hook left: its output, the buffers the chains read,
/// and its fills.
struct StageRun {
    output: FlatStageOutput,
    fills: Vec<FlatFill>,
    segments: Guarded,
    fill_index: Guarded,
    items: Guarded,
    rc: Guarded,
    /// The stage's other buffers, for the guard check after the chains.
    others: Vec<Guarded>,
}

impl StageRun {
    fn guards_intact(&self) -> bool {
        [&self.segments, &self.fill_index, &self.items, &self.rc]
            .into_iter()
            .chain(&self.others)
            .all(Guarded::intact)
    }
}

/// Commits `cb` and waits, panicking if it did not complete.
fn complete(cb: &crate::metal::CommandBuffer, what: &str) {
    commit_and_wait(cb).unwrap_or_else(|e| panic!("internal error: {what} did not complete: {e}"));
}

impl MetalRenderer {
    /// See [`crate::renderer::testing::Hooks::force_flat_reserve`].
    pub(crate) fn force_flat_reserve(&mut self, pieces: u32, items: u32) {
        assert!(
            pieces > 0 && items > 0,
            "a flat reserve of 0 ({pieces} pieces, {items} items)"
        );
        self.flat.reserve = [pieces, items];
    }

    /// See [`crate::renderer::testing::Hooks::arena_log`].
    pub(crate) fn arena_log(&self) -> ArenaLog {
        self.flat.arena.book.log()
    }

    /// See [`crate::renderer::testing::Hooks::force_next_flat_id`].
    pub(crate) fn force_next_flat_id(&mut self, next: u32) {
        self.flat.next_id = next;
    }

    /// See [`crate::renderer::testing::Hooks::run_flat_stage`].
    pub(crate) fn run_flat_stage(
        &mut self,
        fills: &[(&FlatPath, Placed)],
        chains: &[usize],
    ) -> FlatStageOutput {
        let run = self.flat_stage(fills, chains, false);
        assert!(
            run.guards_intact(),
            "internal error: a flat stage guard word changed"
        );
        run.output
    }

    /// See [`crate::renderer::testing::Hooks::run_flat_chains`].
    pub(crate) fn run_flat_chains(
        &mut self,
        fills: &[(&FlatPath, Placed)],
        chains: &[usize],
    ) -> FlatChainsOutput {
        let stage = self.flat_stage(fills, chains, true);
        let mut intact = stage.guards_intact();
        let k = &self.kernels;
        let device = &*k.device;
        let sorter = &self
            .sort
            .as_ref()
            .expect("run_flat_chains needs the sort on the GPU")
            .sorter;
        let mut rc_out = Vec::with_capacity(chains.len());
        let mut keys_out = Vec::with_capacity(chains.len());
        let mut first = 0usize;
        for (c, chain) in stage.output.tables.chains.iter().enumerate() {
            let chain_fills = &stage.fills[first..first + chains[c]];
            first += chains[c];
            let (batch_fills, row_words, key) = flat_chain_fills(chain_fills);
            let bound = chain.piece_bound as usize;
            let fills_table = Guarded::of(device, &batch_fills);
            let rc_offset = 4 * RC_STRIDE * c;
            let input = ChainInput {
                segments: (
                    &stage.segments.buffer,
                    size_of::<Segment>() * chain.segment_base as usize,
                ),
                fill_of: (&stage.fill_index.buffer, 4 * chain.segment_base as usize),
                cell_runs: (
                    &stage.items.buffer,
                    size_of::<BatchItem>() * chain.item_base as usize,
                ),
                fills: (&fills_table.buffer, 0),
                rc: (&stage.rc.buffer, rc_offset),
                cell_run_count: chain.item_bound as usize,
                fill_count: chains[c] as u32,
                row_words,
                key,
                pieces_bound: bound,
            };
            // Sized as the kernels' caps are: the piece bound and the
            // item bound taken as at least 1.
            let sizing = ChainInput {
                pieces_bound: bound.max(1),
                cell_run_count: input.cell_run_count.max(1),
                ..input
            };
            let [b0, b1, b2, b3, b4, b5, b6, b7, b8] =
                scratch_bytes(&sizing).map(|bytes| Guarded::new(device, bytes));
            let s = Scratch {
                counts: b0.buffer.clone(),
                positions: b1.buffer.clone(),
                sums: b2.buffer.clone(),
                flags: b3.buffer.clone(),
                run_start: b4.buffer.clone(),
                run_sums: b5.buffer.clone(),
                entry_fill: b6.buffer.clone(),
                entry_row: b7.buffer.clone(),
                fills: b8.buffer.clone(),
            };
            let keys_a = Guarded::new(device, 8 * bound.max(1));
            let keys_b = Guarded::new(device, 8 * bound.max(1));
            let entries = Guarded::new(device, size_of::<Entry>() * bound.max(1));
            let rows = Guarded::new(device, 4 * row_words as usize);
            let headers = Guarded::new(device, size_of::<RasterHeader>() * chain_fills.len());
            let state = Guarded::of(device, &[PoolState::default()]);
            let pool = PoolTarget {
                entries: &entries.buffer,
                rows: &rows.buffer,
                headers: &headers.buffer,
                state: &state.buffer,
            };
            let cb = k.command_buffer();
            let encoder = compute_encoder(&cb);
            encode_emit_into(k, &encoder, &s, &keys_a.buffer, &input);
            encoder.endEncoding();
            let reduced = encode_sort_reduce_into(
                k,
                sorter,
                &cb,
                &s,
                (&keys_a.buffer, &keys_b.buffer),
                &input,
                &pool,
            );
            complete(&cb, "a flat chain");
            let rc: Vec<u32> = read_at(&stage.rc.buffer, rc_offset, RC_WORDS);
            let sorted = match reduced.sorted {
                spinext_sort::metal::ResultBuffer::A => &keys_a.buffer,
                spinext_sort::metal::ResultBuffer::B => &keys_b.buffer,
            };
            let count = (rc[RC_KEYS as usize] as usize).min(bound);
            keys_out.push(read_at::<u64>(sorted, 0, count));
            rc_out.push(rc.try_into().expect("RC_WORDS words"));
            intact &= [
                &b0,
                &b1,
                &b2,
                &b3,
                &b4,
                &b5,
                &b6,
                &b7,
                &b8,
                &keys_a,
                &keys_b,
                &entries,
                &rows,
                &headers,
                &state,
                &fills_table,
            ]
            .into_iter()
            .all(Guarded::intact);
        }
        intact &= stage.guards_intact();
        FlatChainsOutput {
            stage: stage.output,
            rc: rc_out,
            keys: keys_out,
            guards_intact: intact,
        }
    }

    /// The stage alone on fresh buffers: validates every pair (panicking
    /// on a failure, before any buffer is made), uploads the paths to a
    /// fresh arena in order, writes the tables with [`flat_rows`] under
    /// the forced reserve, runs the transform and per chain the scan and
    /// `flat_expand` in one command buffer, waits, and reads everything
    /// back. With `chains_follow`, asserts each chain's Σ P is at most the
    /// sort's capacity, 2^21 keys.
    fn flat_stage(
        &mut self,
        fills: &[(&FlatPath, Placed)],
        chains: &[usize],
        chains_follow: bool,
    ) -> StageRun {
        assert_eq!(
            chains.iter().sum::<usize>(),
            fills.len(),
            "the chain lengths sum to the fills"
        );
        let checked: Vec<(FlatFigures, PlacedBounds)> = fills
            .iter()
            .enumerate()
            .map(|(i, (f, placed))| {
                let fig = validate_flat(f)
                    .unwrap_or_else(|e| panic!("pair {i}: validate_flat refused the path: {e:?}"));
                let b = validate_placed(&fig, placed).unwrap_or_else(|e| {
                    panic!("pair {i}: validate_placed refused the placement: {e:?}")
                });
                (fig, b)
            })
            .collect();
        let k = &self.kernels;
        let device = &*k.device;
        let words: u64 = checked
            .iter()
            .map(|(fig, _)| 2 * u64::from(fig.segments) + u64::from(fig.subpaths))
            .sum();
        let mut arena = Arena::with_capacity(device, words + GUARD_WORDS as u64);
        let mut flat_fills = Vec::with_capacity(fills.len());
        for (i, ((f, placed), (fig, b))) in fills.iter().zip(&checked).enumerate() {
            let base = arena.upload(device, i as u32, f, *fig);
            flat_fills.push(FlatFill {
                arena_base: base,
                segments: fig.segments,
                subpaths: fig.subpaths,
                rule: rule_word(fig.rule),
                placed: *placed,
                bounds: *b,
            });
        }
        let end = arena.book.end as usize;
        fill_at(arena.buffer(), 4 * end, GUARD_WORDS, GUARD);
        let mut rows = Vec::new();
        let layout = flat_rows(&flat_fills, chains, self.flat.reserve, |_, row| {
            rows.push(row)
        });
        if chains_follow {
            let mut first = 0usize;
            for (c, &len) in chains.iter().enumerate() {
                let p: u64 = checked[first..first + len]
                    .iter()
                    .fold(0u64, |s, (_, b)| s.saturating_add(b.pieces));
                first += len;
                assert!(
                    p <= u64::from(PIECE_CAPACITY),
                    "chain {c}: Σ P {p} exceeds the sort's capacity"
                );
            }
        }
        let rows_buffer = Guarded::of(device, &rows);
        let slots = layout.slots as usize;
        let segments = Guarded::new(device, size_of::<Segment>() * slots);
        let fill_index = Guarded::new(device, 4 * slots);
        let item_count = Guarded::new(device, 4 * slots);
        let items = Guarded::new(device, size_of::<BatchItem>() * layout.items as usize);
        let rc = Guarded::new(device, 4 * RC_STRIDE * layout.chains.len());
        for (c, chain) in layout.chains.iter().enumerate() {
            write_at(
                &rc.buffer,
                4 * (RC_STRIDE * c + RC_FLAT_LEN as usize),
                &[chain.segments],
            );
        }
        let longest = layout
            .chains
            .iter()
            .map(|c| c.segments as usize)
            .max()
            .unwrap_or(0);
        let positions = Guarded::new(device, 4 * longest);
        let sums = Guarded::new(device, 4 * longest.div_ceil(RASTER_SCAN_BLOCK).max(1));
        let cb = k.command_buffer();
        let encoder = compute_encoder(&cb);
        encode_flat_transform(
            k,
            &encoder,
            &rows_buffer.buffer,
            arena.buffer(),
            FlatTransformParams {
                segments: layout.segments,
                rows: layout.rows,
                arena_words: end as u32,
                slots: layout.slots,
            },
            &segments.buffer,
            &fill_index.buffer,
            &item_count.buffer,
        );
        let item_buffers = ItemBuffers {
            item_count: &item_count.buffer,
            positions: &positions.buffer,
            sums: &sums.buffer,
            items: &items.buffer,
        };
        for (c, chain) in layout.chains.iter().enumerate() {
            encode_flat_items(
                k,
                &encoder,
                chain,
                Arg::At(&rc.buffer, 4 * RC_STRIDE * c),
                &item_buffers,
            );
        }
        encoder.endEncoding();
        complete(&cb, "the flat stage");
        let arena_guard = read_at::<u32>(arena.buffer(), 4 * end, GUARD_WORDS)
            .iter()
            .all(|&w| w == GUARD);
        assert!(
            arena_guard,
            "internal error: the arena's guard words changed"
        );
        let output = FlatStageOutput {
            tables: FlatTables {
                arena: read_at(arena.buffer(), 0, end),
                rows: read_at(&rows_buffer.buffer, 0, rows.len()),
                chains: layout.chains.clone(),
            },
            segments: read_at(&segments.buffer, 0, slots),
            fill_index: read_at(&fill_index.buffer, 0, slots),
            item_count: read_at(&item_count.buffer, 0, slots),
            items: read_at(&items.buffer, 0, layout.items as usize),
            rc: (0..layout.chains.len())
                .map(|c| {
                    read_at::<u32>(&rc.buffer, 4 * RC_STRIDE * c, RC_WORDS)
                        .try_into()
                        .expect("RC_WORDS words")
                })
                .collect(),
        };
        StageRun {
            output,
            fills: flat_fills,
            segments,
            fill_index,
            items,
            rc,
            others: vec![rows_buffer, item_count, positions, sums],
        }
    }
}

/// A flat fill of the renderer's flat queue besides its [`FlatFill`]: its
/// header slot and its path's id.
#[derive(Clone, Copy, Debug)]
pub(crate) struct QueuedFlat {
    /// Its header slot in the pool.
    pub(crate) header: u32,
    /// Its path's id; the record's `queued` counts the fill.
    pub(crate) id: u32,
}

/// One flat chain of a flush ("Count"): its fills, a range of the flat
/// queue, and what they sum to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct FlatChainPlan {
    /// Its fills, in queue order.
    pub(crate) fills: core::ops::Range<usize>,
    /// Σ P over its fills.
    pub(crate) pieces: u64,
    /// Σ (rows + 1) over its fills' corner boxes.
    pub(crate) row_words: u32,
    /// The most rows of a fill's corner box, and the most columns.
    pub(crate) rows: u32,
    pub(crate) columns: u32,
}

impl FlatChainPlan {
    /// Whether a fill of bounds `b` may join it: Σ P stays within
    /// `capacity` and the key's widths within `max_bits`, as
    /// `plan_flush`'s rule for prepared fills.
    fn takes(&self, b: &PlacedBounds, capacity: u64, max_bits: u32) -> bool {
        let widths = bits_for(self.fills.len() as u32 + 1)
            + bits_for(self.rows.max(b.rows))
            + bits_for(self.columns.max(b.columns));
        self.pieces.saturating_add(b.pieces) <= capacity && widths <= max_bits
    }

    /// Adds the next fill, of bounds `b`.
    fn add(&mut self, b: &PlacedBounds) {
        self.fills.end += 1;
        self.pieces = self.pieces.saturating_add(b.pieces);
        self.row_words += b.rows + 1;
        self.rows = self.rows.max(b.rows);
        self.columns = self.columns.max(b.columns);
    }

    /// Its fill count.
    pub(crate) fn fill_count(&self) -> u32 {
        self.fills.len() as u32
    }

    /// Its piece key's widths: `for_batch` of the fill count and the
    /// largest corner-box rows and columns.
    pub(crate) fn key(&self) -> BatchPieceKey {
        BatchPieceKey::for_batch(self.fill_count(), self.rows, self.columns)
    }
}

/// Cuts the flat queue `fills`, in order, into flat chains (Q7 (a)) by
/// `plan_flush`'s rule: a chain closes before the fill whose P would take
/// its Σ P past `capacity` (2^21, the sort's capacity, unless forced), or
/// whose corner box would take the key's widths past `max_bits`. A fill
/// over `capacity` never reaches the flat queue (`rasterize_placed` sends
/// it to the CPU); one queued before the capacity was forced lower takes
/// a chain of its own.
pub(crate) fn cut_flat_chains(
    fills: &[FlatFill],
    capacity: u64,
    max_bits: u32,
) -> Vec<FlatChainPlan> {
    let mut chains = Vec::new();
    let mut open: Option<FlatChainPlan> = None;
    for (n, f) in fills.iter().enumerate() {
        if let Some(chain) = open.take_if(|c| !c.takes(&f.bounds, capacity, max_bits)) {
            chains.push(chain);
        }
        open.get_or_insert_with(|| FlatChainPlan {
            fills: n..n,
            ..FlatChainPlan::default()
        })
        .add(&f.bounds);
    }
    chains.extend(open);
    chains
}

/// A staging set's flat counts rows not yet read ("Reporting"): the `rc`
/// buffer the flush wrote them into, each row's byte offset in it, and
/// the value of the command buffer holding the chains, once committed.
pub(crate) struct UnreadWords {
    pub(crate) rc: Retained<Buffer>,
    pub(crate) offsets: Vec<usize>,
    pub(crate) value: Option<crate::model::timeline::TimelineValue>,
}

/// The flush's GPU-private flat buffers ("GPU-private tables and
/// alignment"), shared by every flush and ordered by Metal's hazard
/// tracking as the chain scratch is: segments, fill indices, item counts
/// and items of every flat chain, and the flat scan's positions and block
/// sums.
pub(crate) struct FlatScratch {
    pub(crate) segments: Grown,
    pub(crate) fill_index: Grown,
    pub(crate) item_count: Grown,
    pub(crate) items: Grown,
    pub(crate) positions: Grown,
    pub(crate) sums: Grown,
}

/// The renderer's flat state: the arena, the next id, the forced reserve,
/// the flat queue, the GPU-private buffers, the unread counts rows and the
/// overflow count.
pub(crate) struct FlatState {
    pub(crate) arena: Arena,
    /// The id the next upload gets.
    pub(crate) next_id: u32,
    /// The forced reserve (pieces, items); `[u32::MAX; 2]` for none.
    pub(crate) reserve: [u32; 2],
    /// The flat fills queued for the next flush, in order; their
    /// `arena_base` is their path's base when queued, rewritten by the
    /// flush when its compaction moves the path.
    pub(crate) queue: Vec<FlatFill>,
    /// Each queued flat fill's header slot and path.
    pub(crate) queued: Vec<QueuedFlat>,
    pub(crate) scratch: FlatScratch,
    /// Per staging set, its transform table: one `FlatRow` per flat fill
    /// with n > 0 of the flush that last took the set, made at the first
    /// flush with a flat chain to take it, under the set's busy-until as
    /// the set's other tables.
    pub(crate) rows: [Grown; crate::model::timeline::STAGING_SETS],
    /// Per staging set, the flat counts rows its last flush wrote and no
    /// read has seen.
    pub(crate) unread: [Option<UnreadWords>; crate::model::timeline::STAGING_SETS],
    /// The non-zero `RC_OVERFLOW` words read since the renderer was made;
    /// never reset.
    pub(crate) bound_overflows: u64,
}

impl FlatState {
    pub(crate) fn new() -> Self {
        Self {
            arena: Arena::new(),
            next_id: 0,
            reserve: [u32::MAX; 2],
            queue: Vec::new(),
            queued: Vec::new(),
            scratch: FlatScratch {
                segments: Grown::private(),
                fill_index: Grown::private(),
                item_count: Grown::private(),
                items: Grown::private(),
                positions: Grown::private(),
                sums: Grown::private(),
            },
            rows: core::array::from_fn(|_| Grown::shared()),
            unread: core::array::from_fn(|_| None),
            bound_overflows: 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::flat::flat_tables;
    use spinext_core::FillRule;

    /// A path of these points and ends, every other field valid.
    fn flat_of(points: Vec<[i32; 2]>, ends: Vec<u32>) -> FlatPath {
        let q = |i: usize| {
            points
                .iter()
                .map(|p| p[i].unsigned_abs())
                .max()
                .unwrap_or(0)
        };
        FlatPath {
            rule: FillRule::NonZero,
            level: 1.0,
            bbox: [-1.0, 1.0, -1.0, 1.0],
            origin: [0.0, 0.0],
            half_extent: 1.0,
            exp: 0,
            q_max: [q(0), q(1)],
            points,
            subpath_ends: ends,
        }
    }

    const UNIT: Placed = Placed {
        a: [1 << 39, 0, 0, 1 << 39],
        c: [0, 0],
    };

    /// The worked example's square, lone `MoveTo` and triangle, then a
    /// path with a single-vertex subpath between two others.
    fn paths() -> Vec<FlatPath> {
        vec![
            flat_of(vec![[0, 0], [10, 0], [10, 10], [0, 10]], vec![4]),
            flat_of(vec![[3, 4]], vec![1]),
            flat_of(vec![[0, 0], [64, 0], [0, 64]], vec![3]),
            flat_of(
                vec![[0, 0], [4, 0], [0, 3], [100, -100], [5, 5], [8, 5], [5, 8]],
                vec![3, 4, 7],
            ),
        ]
    }

    /// The fills of `paths` laid out as an arena from word 0 lays them out.
    fn fills_of(paths: &[FlatPath], placed: Placed) -> (Vec<u32>, Vec<FlatFill>) {
        let mut book = ArenaBook::default();
        let mut words = Vec::new();
        let mut fills = Vec::new();
        for (i, f) in paths.iter().enumerate() {
            let fig = validate_flat(f).expect("valid");
            let (base, _) = book.upload(i as u32, fig);
            assert_eq!(base as usize, words.len(), "bases are the words before");
            words.extend(arena_words(f, &fig));
            fills.push(FlatFill {
                arena_base: base,
                segments: fig.segments,
                subpaths: fig.subpaths,
                rule: rule_word(fig.rule),
                placed,
                bounds: validate_placed(&fig, &placed).expect("valid"),
            });
        }
        (words, fills)
    }

    /// `flat_scan_params` names the two flat words with the cap given; a
    /// word below `RC_LOOP_WORDS`, a word at `RC_WORDS`, or the two equal
    /// are refused.
    ///
    /// Mutations caught: the range check from 0 (the word below 8
    /// passes); `..=RC_WORDS` (the word at 11 passes); the distinctness
    /// check dropped (the equal words pass).
    #[test]
    fn flat_scan_params_names_the_flat_words() {
        let p = flat_scan_params(77);
        assert_eq!(
            (p.len_word, p.total_word, p.cap),
            (RC_FLAT_LEN, RC_FLAT_TOTAL, 77)
        );
        assert!(RC_LOOP_WORDS <= RC_FLAT_LEN as usize && (RC_FLAT_TOTAL as usize) < RC_WORDS);
    }

    #[test]
    #[should_panic(expected = "len_word 7 is not a flat counts word")]
    fn flat_scan_params_refuses_a_word_below_the_flat_words() {
        flat_words_params(7, RC_FLAT_TOTAL, 1);
    }

    #[test]
    #[should_panic(expected = "total_word 11 is not a flat counts word")]
    fn flat_scan_params_refuses_a_word_at_rc_words() {
        flat_words_params(RC_FLAT_LEN, RC_WORDS as u32, 1);
    }

    #[test]
    #[should_panic(expected = "are both 9")]
    fn flat_scan_params_refuses_two_equal_words() {
        flat_words_params(RC_FLAT_TOTAL, RC_FLAT_TOTAL, 1);
    }

    /// The arena's words and the writer's rows and chains equal the
    /// model's `flat_tables`, with and without a reserve, in one chain
    /// and in chains of 1, 2 and 1.
    ///
    /// Mutations caught: `ends_base` without the 2n; `out_base` from the
    /// flush's dense base; the segment base not aligned to 64; the item
    /// base aligned to the item bound unaligned; the reserve not applied
    /// to the item bound.
    #[test]
    fn writer_equals_the_model() {
        let paths = paths();
        let (words, fills) = fills_of(&paths, UNIT);
        let pairs: Vec<(&FlatPath, Placed)> = paths.iter().map(|f| (f, UNIT)).collect();
        for chains in [vec![4], vec![1, 2, 1]] {
            for reserve in [[u32::MAX; 2], [9, 5]] {
                let want = flat_tables(&pairs, &chains, reserve);
                let mut rows = Vec::new();
                let layout = flat_rows(&fills, &chains, reserve, |r, row| {
                    assert_eq!(r as usize, rows.len());
                    rows.push(row);
                });
                assert_eq!(words, want.arena, "arena");
                assert_eq!(rows, want.rows, "rows {chains:?} {reserve:?}");
                assert_eq!(layout.chains, want.chains, "chains {chains:?} {reserve:?}");
                let last = want.chains.last().expect("a chain");
                assert_eq!(layout.slots, last.segment_base + last.segments);
                assert_eq!(layout.items, last.item_base + last.item_bound);
                assert_eq!(layout.rows as usize, want.rows.len());
                assert_eq!(layout.segments, 4 + 3 + 6);
            }
        }
        let layout = flat_rows(&[], &[], [u32::MAX; 2], |_, _| unreachable!());
        assert_eq!(layout, FlatLayout::default(), "no chain");
    }

    /// A chain's `BatchFill`s, row words and key equal the model's
    /// `flat_batch`.
    ///
    /// Mutations caught: `row_base` without the plus 1; `header` the
    /// fill's index in the flush; the key from the last fill's box.
    #[test]
    fn chain_fills_equal_the_model() {
        use crate::model::flat::{flat_batch, flat_stage};
        let paths = paths();
        let placed = Placed {
            a: [1 << 40, 0, 0, 1 << 40],
            c: [5 << 39, -(40 << 39)],
        };
        let (_, fills) = fills_of(&paths, placed);
        let pairs: Vec<(&FlatPath, Placed)> = paths.iter().map(|f| (f, placed)).collect();
        let chains = [1, 3];
        let out = flat_stage(flat_tables(&pairs, &chains, [u32::MAX; 2]));
        let mut first = 0;
        for (c, &len) in chains.iter().enumerate() {
            let want = flat_batch(&pairs, &chains, &out, c);
            let (got, row_words, key) = flat_chain_fills(&fills[first..first + len]);
            first += len;
            assert_eq!(got, want.fills, "chain {c}");
            assert_eq!(row_words, want.row_words, "chain {c}");
            assert_eq!(key, want.key, "chain {c}");
        }
    }

    /// A flat fill of P `pieces` and a corner box of `rows` × `columns`,
    /// for the cut.
    fn bounded(pieces: u64, rows: u32, columns: u32) -> FlatFill {
        FlatFill {
            arena_base: 0,
            segments: 1,
            subpaths: 1,
            rule: 0,
            placed: UNIT,
            bounds: PlacedBounds {
                row0: 0,
                column0: 0,
                rows,
                columns,
                pieces,
                items: 1,
            },
        }
    }

    /// The fills of each chain of `cut_flat_chains`.
    fn cut(fills: &[FlatFill], capacity: u64, max_bits: u32) -> Vec<core::ops::Range<usize>> {
        cut_flat_chains(fills, capacity, max_bits)
            .into_iter()
            .map(|c| c.fills)
            .collect()
    }

    /// The flat queue is cut by `plan_flush`'s rule: Σ P exactly at the
    /// capacity joins, one over cuts; P is summed over the chain; the
    /// key's widths (fill count with the joining fill, the greatest rows
    /// and columns) at most `max_bits` join, one bit over cuts; a fill
    /// over the capacity (queued before a lower capacity was forced)
    /// takes a chain of its own; a chain's row words and key are its
    /// fills'.
    ///
    /// Mutations caught: `<` for `<=` at the capacity (the chain cut at
    /// 2^21 + 1's twin: Σ P = capacity cut); the chain's pieces from its
    /// last fill alone; the widths without the joining fill; the rows not
    /// kept as the greatest.
    #[test]
    fn flat_chains_cut_at_the_capacity_and_the_widths() {
        const BITS: u32 = 16;
        let at = [bounded(60, 1, 1), bounded(40, 1, 1)];
        assert_eq!(cut(&at, 100, BITS), vec![0..2]);
        let over = [bounded(60, 1, 1), bounded(41, 1, 1)];
        assert_eq!(cut(&over, 100, BITS), vec![0..1, 1..2]);
        let three = [bounded(40, 1, 1), bounded(40, 1, 1), bounded(40, 1, 1)];
        assert_eq!(cut(&three, 100, BITS), vec![0..2, 2..3]);
        let widths = [bounded(1, 128, 256), bounded(1, 1, 1)];
        assert_eq!(cut(&widths, 1000, BITS), vec![0..2]);
        let wider = [bounded(1, 129, 256), bounded(1, 1, 1)];
        assert_eq!(cut(&wider, 1000, BITS), vec![0..1, 1..2]);
        let greatest = [bounded(1, 128, 256), bounded(1, 1, 1), bounded(1, 1, 1)];
        assert_eq!(cut(&greatest, 1000, BITS), vec![0..2, 2..3]);
        let big = [bounded(10, 1, 1), bounded(200, 4, 4), bounded(10, 1, 1)];
        assert_eq!(cut(&big, 100, BITS), vec![0..1, 1..2, 2..3]);
        assert!(cut(&[], 100, BITS).is_empty());
        let chains = cut_flat_chains(&[bounded(5, 3, 7), bounded(6, 2, 9)], 100, BITS);
        assert_eq!(chains.len(), 1);
        assert_eq!(
            (
                chains[0].pieces,
                chains[0].row_words,
                chains[0].rows,
                chains[0].columns
            ),
            (11, 4 + 3, 3, 9)
        );
        assert_eq!(chains[0].key(), BatchPieceKey::for_batch(2, 3, 9));
    }

    fn figures(n: u32, subpaths: u32) -> FlatFigures {
        let mut f = validate_flat(&flat_of(vec![[0, 0], [1, 0]], vec![2])).expect("valid");
        f.segments = n;
        f.subpaths = subpaths;
        f
    }

    /// Uploads append at the end; the first upload grows the arena to
    /// its start capacity, a path past it doubles the capacity until it
    /// fits; release turns live words into holes; compaction is due when
    /// the holes exceed the live words, keeps live paths and dead ones a
    /// queued fill names, in base order, and counts.
    ///
    /// Mutations caught: growth by the path's words rather than doubling;
    /// a growth counted at every upload; the compaction keeping live
    /// paths only (the queued dead path lost); its holes reset to 0 with
    /// a dead path kept; `needs_compaction` at holes ≥ live.
    #[test]
    fn arena_book_grows_releases_and_compacts() {
        let mut book = ArenaBook::default();
        assert_eq!(book.upload(0, figures(4, 1)), (0, Some(ARENA_START_WORDS)));
        assert_eq!(book.upload(1, figures(0, 0)), (9, None));
        let big = ARENA_START_WORDS as u32;
        assert_eq!(
            book.upload(2, figures(big, 2)),
            (9, Some(4 * ARENA_START_WORDS))
        );
        assert_eq!(book.upload(3, figures(3, 1)), (9 + 2 * big + 2, None));
        let log = book.log();
        assert_eq!(
            (log.words, log.end, log.live, log.holes, log.growths),
            (
                4 * ARENA_START_WORDS,
                9 + 2 * u64::from(big) + 2 + 7,
                log.end,
                0,
                2
            )
        );
        assert!(book.get(1).is_ok(), "an n = 0 path is held");
        book.release(2).expect("held");
        assert!(matches!(book.get(2), Err(Error::UnknownFlat(_))));
        assert!(matches!(book.release(2), Err(Error::UnknownFlat(_))));
        assert!(book.needs_compaction(), "holes {} > live 16", 2 * big + 2);
        book.release(0).expect("held");
        book.records.get_mut(&0).expect("kept").queued = 1;
        let moves = book.compact();
        assert_eq!(
            moves,
            vec![
                Move {
                    from: 0,
                    to: 0,
                    words: 9
                },
                Move {
                    from: 9,
                    to: 9,
                    words: 0
                },
                Move {
                    from: 9 + 2 * big + 2,
                    to: 9,
                    words: 7
                },
            ]
        );
        let log = book.log();
        assert_eq!(
            (log.end, log.live, log.holes, log.compactions),
            (16, 7, 9, 1)
        );
        assert_eq!(book.get(3).expect("held").base, 9);
        assert!(book.get(0).is_err(), "released, kept for its queued fill");
        assert!(book.records.contains_key(&0));
        assert!(!book.records.contains_key(&2), "dropped");
        assert!(book.needs_compaction(), "holes 9 > live 7");
        let mut even = ArenaBook::default();
        even.upload(0, figures(4, 1));
        even.upload(1, figures(4, 1));
        even.release(0).expect("held");
        assert!(!even.needs_compaction(), "holes 9 = live 9 is not due");
    }

    /// The book as it was with an ordered map: the reference the
    /// `FlatRecords` book is checked against.
    #[derive(Default)]
    struct RefBook {
        records: std::collections::BTreeMap<u32, ArenaRecord>,
        end: u64,
        live: u64,
        holes: u64,
    }

    impl RefBook {
        fn upload(&mut self, id: u32, figures: FlatFigures) -> u32 {
            let words = 2 * figures.segments + figures.subpaths;
            let base = self.end as u32;
            let r = ArenaRecord {
                figures,
                base,
                words,
                dead: false,
                queued: 0,
            };
            assert!(self.records.insert(id, r).is_none());
            self.end += u64::from(words);
            self.live += u64::from(words);
            base
        }

        fn get(&self, id: u32) -> Option<&ArenaRecord> {
            self.records.get(&id).filter(|r| !r.dead)
        }

        fn release(&mut self, id: u32) -> bool {
            match self.records.get_mut(&id) {
                Some(r) if !r.dead => {
                    r.dead = true;
                    self.live -= u64::from(r.words);
                    self.holes += u64::from(r.words);
                    true
                }
                _ => false,
            }
        }

        fn compact(&mut self) -> Vec<Move> {
            self.records.retain(|_, r| !r.dead || r.queued > 0);
            let mut order: Vec<&mut ArenaRecord> = self.records.values_mut().collect();
            order.sort_by_key(|r| r.base);
            let mut moves = Vec::new();
            let (mut end, mut holes) = (0u64, 0u64);
            for r in order {
                moves.push(Move {
                    from: r.base,
                    to: end as u32,
                    words: r.words,
                });
                r.base = end as u32;
                end += u64::from(r.words);
                if r.dead {
                    holes += u64::from(r.words);
                }
            }
            self.end = end;
            self.holes = holes;
            moves
        }
    }

    /// A record's fields the book sets, for comparison.
    fn fields(r: &ArenaRecord) -> (u32, u32, bool, u32, u32, u32) {
        (
            r.base,
            r.words,
            r.dead,
            r.queued,
            r.figures.segments,
            r.figures.subpaths,
        )
    }

    /// Every record of `book` against `want`'s, in increasing id order.
    fn same_iteration(book: &mut ArenaBook, want: &RefBook, what: &str) {
        let got: Vec<_> = book
            .records
            .iter_mut()
            .map(|(id, r)| (id, fields(r)))
            .collect();
        let want: Vec<_> = want
            .records
            .iter()
            .map(|(&id, r)| (id, fields(r)))
            .collect();
        assert_eq!(got, want, "{what}: the ordered records");
        assert_eq!(book.records.len(), want.len(), "{what}: held");
    }

    /// Every lookup of `id` on `book` against `want`: `get` (live or
    /// `UnknownFlat`), `record_mut`, `contains_key`.
    fn same_lookup(book: &mut ArenaBook, want: &RefBook, id: u32, what: &str) {
        let got = book.get(id).ok().map(fields);
        assert_eq!(got, want.get(id).map(fields), "{what}: get({id})");
        if got.is_none() {
            assert!(
                matches!(book.get(id), Err(Error::UnknownFlat(f)) if f.0 == id),
                "{what}: get({id})'s error"
            );
        }
        assert_eq!(
            book.record_mut(id).map(|r| fields(r)),
            want.records.get(&id).map(fields),
            "{what}: record_mut({id})"
        );
        assert_eq!(
            book.records.contains_key(&id),
            want.records.contains_key(&id),
            "{what}: contains_key({id})"
        );
    }

    /// The ids a regime issues: in increasing order from `start`, the
    /// next `1 + rng % gap` above; with `below`, one upload in eight
    /// takes instead a fresh id below every id issued so far.
    struct Ids {
        next: u32,
        gap: u64,
        below: Option<u32>,
    }

    /// The `FlatRecords` book against an ordered map's under a seeded
    /// sequence of uploads, releases, queued counts, compactions and
    /// lookups, for ids dense from 0, sparse (gaps up to 2^16), from
    /// `u32::MAX` − 2100, and dense with uploads below the held ids:
    /// every lookup (held, released, dropped, never issued), every
    /// compaction's moves and the counts, and the records in id order,
    /// equal; the entries' capacity bounded by the records, not by the
    /// ids' values.
    ///
    /// Mutations caught: an insert below the held ids not shifting the
    /// positions above it; `retain` not rebuilding the index after a
    /// removal; `iter_mut` in decreasing id order (the compaction's
    /// moves of n = 0 paths of equal base reorder); `get_mut` reading
    /// the entry after the one indexed.
    #[test]
    fn flat_records_match_an_ordered_map() {
        let regimes = [
            (
                "dense",
                Ids {
                    next: 0,
                    gap: 1,
                    below: None,
                },
            ),
            (
                "sparse",
                Ids {
                    next: 7,
                    gap: 1 << 16,
                    below: None,
                },
            ),
            (
                "near u32::MAX",
                Ids {
                    next: u32::MAX - 2100,
                    gap: 1,
                    below: None,
                },
            ),
            (
                "below",
                Ids {
                    next: 1 << 20,
                    gap: 1,
                    below: Some((1 << 20) - 1),
                },
            ),
        ];
        for (seed, (what, mut ids)) in regimes.into_iter().enumerate() {
            let mut rng = 0x2545_f491_4f6c_dd1d_u64 ^ (seed as u64 + 1);
            let mut next = || {
                rng ^= rng << 13;
                rng ^= rng >> 7;
                rng ^= rng << 17;
                rng
            };
            let mut book = ArenaBook::default();
            let mut want = RefBook::default();
            let mut issued: Vec<u32> = Vec::new();
            let mut compactions = 0;
            for step in 0..3000 {
                let what = format!("{what}, step {step}");
                let pick = |issued: &[u32], r: u64| issued[(r % issued.len() as u64) as usize];
                match next() % 100 {
                    0..35 => {
                        let id = match ids.below {
                            Some(b) if next() % 8 == 0 => {
                                ids.below = Some(b - 1);
                                b
                            }
                            _ => {
                                let id = ids.next;
                                ids.next += (1 + next() % ids.gap) as u32;
                                id
                            }
                        };
                        let n = (next() % 6) as u32;
                        let fig = figures(n, u32::from(n > 0) + (next() % 2) as u32 * n.min(1));
                        let (base, _) = book.upload(id, fig);
                        assert_eq!(base, want.upload(id, fig), "{what}: upload's base");
                        issued.push(id);
                    }
                    35..55 if !issued.is_empty() => {
                        let id = pick(&issued, next());
                        let ok = want.release(id);
                        assert_eq!(book.release(id).is_ok(), ok, "{what}: release({id})");
                    }
                    55..65 if !issued.is_empty() => {
                        let id = pick(&issued, next());
                        if let Some(r) = want.records.get_mut(&id) {
                            r.queued += 1;
                        }
                        if let Some(r) = book.record_mut(id) {
                            r.queued += 1;
                        }
                    }
                    65..72 if !issued.is_empty() => {
                        let id = pick(&issued, next());
                        if let Some(r) = want.records.get_mut(&id).filter(|r| r.queued > 0) {
                            r.queued -= 1;
                        }
                        if let Some(r) = book.record_mut(id).filter(|r| r.queued > 0) {
                            r.queued -= 1;
                        }
                    }
                    72..76 => {
                        assert_eq!(
                            book.needs_compaction(),
                            want.holes > want.live,
                            "{what}: compaction due"
                        );
                        if book.needs_compaction() || next() % 2 == 0 {
                            assert_eq!(book.compact(), want.compact(), "{what}: moves");
                            compactions += 1;
                            same_iteration(&mut book, &want, &what);
                        }
                    }
                    _ => {}
                }
                let log = book.log();
                assert_eq!(
                    (log.end, log.live, log.holes),
                    (want.end, want.live, want.holes),
                    "{what}: counts"
                );
                let r = next();
                let probe = match r % 4 {
                    0 if !issued.is_empty() => pick(&issued, r >> 2),
                    1 if !issued.is_empty() => pick(&issued, r >> 2).wrapping_add(1),
                    2 => (r >> 32) as u32,
                    _ => ids.next,
                };
                same_lookup(&mut book, &want, probe, &what);
                if step % 50 == 0 {
                    same_iteration(&mut book, &want, &what);
                    for &id in &issued {
                        same_lookup(&mut book, &want, id, &what);
                    }
                }
            }
            same_iteration(&mut book, &want, what);
            for &id in &issued {
                same_lookup(&mut book, &want, id, what);
            }
            assert!(compactions > 10, "{what}: {compactions} compactions");
            assert!(
                book.records.entries.capacity() <= 2 * issued.len().max(4),
                "{what}: {} entries' capacity for {} ids",
                book.records.entries.capacity(),
                issued.len()
            );
        }
    }

    /// A path a compaction moved: its base read after the compaction, by
    /// `get` and `record_mut`, is the new one; a dead path a queued fill
    /// names keeps its record at its new base; ids from near `u32::MAX`.
    ///
    /// Mutations caught: `retain` not rebuilding the index after a
    /// removal (the moved path's position is stale); the compaction not
    /// rewriting bases.
    #[test]
    fn base_read_after_a_compaction_that_moved_the_path() {
        let top = u32::MAX - 3;
        let mut book = ArenaBook::default();
        for id in top..top + 3 {
            book.upload(id, figures(4, 1));
        }
        assert_eq!(book.get(top + 2).expect("held").base, 18);
        book.release(top).expect("held");
        book.release(top + 1).expect("held");
        book.record_mut(top + 1).expect("kept").queued = 1;
        assert!(book.needs_compaction());
        book.compact();
        assert!(!book.records.contains_key(&top), "dropped");
        assert_eq!(book.record_mut(top + 1).expect("queued").base, 0);
        assert_eq!(book.get(top + 2).expect("held").base, 9, "moved");
        assert_eq!(book.record_mut(top + 2).expect("held").base, 9);
        assert_eq!(book.records.len(), 2);
    }

    /// One step of a seeded arena sequence.
    enum ArenaStep {
        Upload(u32, FlatPath),
        Release(u32),
        Compact,
    }

    /// The figures `validate_flat` gives a path for the arena's counts:
    /// its kept points and kept subpaths.
    fn kept_figures(f: &FlatPath) -> FlatFigures {
        let (points, subpaths) =
            kept_subpaths(f).fold((0u32, 0u32), |(p, s), sub| (p + sub.len() as u32, s + 1));
        figures(points, subpaths)
    }

    /// A seeded sequence of uploads (paths with empty, single-point and
    /// longer subpaths, some long enough to grow the arena past a
    /// doubling), releases of held paths, and compactions when due.
    fn arena_steps() -> Vec<ArenaStep> {
        let mut rng = 0x2545_f491_4f6c_dd1d_u64;
        let mut next = move || {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            rng
        };
        let (mut steps, mut held, mut id) = (Vec::new(), Vec::new(), 7u32);
        let mut book = ArenaBook::default();
        for _ in 0..400 {
            let r = next();
            if r % 3 == 0 && !held.is_empty() {
                let at = (r >> 8) as usize % held.len();
                let gone: u32 = held.swap_remove(at);
                book.release(gone).expect("held");
                steps.push(ArenaStep::Release(gone));
                if book.needs_compaction() {
                    book.compact();
                    steps.push(ArenaStep::Compact);
                }
                continue;
            }
            let (mut points, mut ends) = (Vec::new(), Vec::new());
            for _ in 0..(r >> 8) % 5 {
                let len = match next() % 8 {
                    0 => 0,
                    1 => 1,
                    7 if next() % 16 == 0 => 30_000 + (next() % 50_000) as usize,
                    k => k as usize,
                };
                for _ in 0..len {
                    let v = next();
                    points.push([v as i32, (v >> 32) as i32]);
                }
                ends.push(points.len() as u32);
            }
            let f = flat_of(points, ends);
            book.upload(id, kept_figures(&f));
            steps.push(ArenaStep::Upload(id, f));
            held.push(id);
            id += 3;
        }
        steps
    }

    /// Plays `steps` on a book and an arena memory of words, writing each
    /// path's words with `write`, as `Arena` grows and compacts its
    /// buffer (`Arena::upload`, `Arena::compact`); `check` sees the book
    /// and the memory after every step. Words a buffer holds before they
    /// are written are `0xdead_beef`.
    fn play_arena(
        steps: &[ArenaStep],
        write: impl Fn(&FlatPath, &mut [u32]),
        mut check: impl FnMut(&ArenaBook, &[u32]),
    ) {
        let (mut book, mut mem) = (ArenaBook::default(), Vec::<u32>::new());
        for step in steps {
            match step {
                ArenaStep::Upload(id, f) => {
                    let old_end = book.end as usize;
                    let (base, grow) = book.upload(*id, kept_figures(f));
                    if let Some(words) = grow {
                        let mut new = vec![0xdead_beef; words as usize];
                        new[..old_end].copy_from_slice(&mem[..old_end]);
                        mem = new;
                    }
                    write(f, &mut mem[base as usize..]);
                }
                ArenaStep::Release(id) => book.release(*id).expect("held"),
                ArenaStep::Compact => {
                    let mut new = vec![0xdead_beef; book.capacity as usize];
                    for m in book.compact() {
                        let (from, to, n) = (m.from as usize, m.to as usize, m.words as usize);
                        new[to..to + n].copy_from_slice(&mem[from..from + n]);
                    }
                    mem = new;
                }
            }
            check(&book, &mem);
        }
    }

    /// The words `path_words` gives, written as `Arena::upload` writes
    /// them: none for a path of no words, else `n` words from the start
    /// of `at`.
    fn write_path_words(f: &FlatPath, at: &mut [u32]) {
        let (n, mut words) = path_words(f);
        if n > 0 {
            let dst = &mut at[..n];
            for w in dst.iter_mut() {
                *w = words.next().expect("a path's words as counted");
            }
        }
        assert!(words.next().is_none(), "more words than counted");
    }

    /// The words `arena_words` gives, written as the arena wrote them
    /// with `write_at`.
    fn write_arena_words(f: &FlatPath, at: &mut [u32]) {
        let words = arena_words(f, &kept_figures(f));
        if !words.is_empty() {
            at[..words.len()].copy_from_slice(&words);
        }
    }

    /// Under a seeded sequence of uploads, releases and compactions (with
    /// growths), the arena's words written through `path_words` equal,
    /// word for word over the whole buffer after every step, those
    /// written through `arena_words`, and every held path's words read
    /// back at its base are `arena_words` of it.
    ///
    /// Mutations caught: the single-point subpath kept
    /// (`sub.len() >= 1`); the points' halves swapped (`q[1], q[0]`); the
    /// ends counted per subpath rather than cumulatively (`*n =`); the
    /// count without the ends (`2 * points`); the count one word short
    /// (`+ subpaths - 1`).
    #[test]
    fn arena_words_written_directly_equal_the_vectors() {
        let steps = arena_steps();
        let mut want = Vec::new();
        play_arena(&steps, write_arena_words, |_, mem| want.push(mem.to_vec()));
        let paths: HashMap<u32, &FlatPath> = steps
            .iter()
            .filter_map(|s| match s {
                ArenaStep::Upload(id, f) => Some((*id, f)),
                _ => None,
            })
            .collect();
        let (mut at, mut growths, mut compactions) = (0usize, 0u32, 0u32);
        play_arena(&steps, write_path_words, |book, mem| {
            assert!(mem == want[at].as_slice(), "step {at}: the arena's words");
            for (id, r) in &book.records.entries {
                let base = r.base as usize;
                assert_eq!(
                    mem[base..base + r.words as usize],
                    arena_words(paths[id], &r.figures),
                    "step {at}: path {id}"
                );
            }
            (growths, compactions) = (book.growths, book.compactions);
            at += 1;
        });
        assert!(growths >= 3 && compactions >= 3, "{growths} {compactions}");
    }

    /// `Arena` itself on a Metal device: after every step of the seeded
    /// sequence, its buffer's used words equal those the arena wrote
    /// through `arena_words`. Runs only with `SPINEXT_REQUIRE_METAL=1`
    /// (D-21); it makes buffers and writes them on the CPU, and runs no
    /// kernel.
    #[test]
    fn the_arena_buffer_equals_the_vectors_on_a_device() {
        if std::env::var("SPINEXT_REQUIRE_METAL").as_deref() != Ok("1") {
            eprintln!("arena on a device skipped: set SPINEXT_REQUIRE_METAL=1 to run it");
            return;
        }
        let device = crate::metal::MTLCreateSystemDefaultDevice().expect("a Metal device");
        let steps = arena_steps();
        let mut want = Vec::new();
        play_arena(&steps, write_arena_words, |book, mem| {
            want.push(mem[..book.end as usize].to_vec());
        });
        let mut arena = Arena::new();
        for (at, step) in steps.iter().enumerate() {
            match step {
                ArenaStep::Upload(id, f) => {
                    arena.upload(&device, *id, f, kept_figures(f));
                }
                ArenaStep::Release(id) => arena.book.release(*id).expect("held"),
                ArenaStep::Compact => arena.compact(&device),
            }
            let end = arena.book.end as usize;
            let got: Vec<u32> = match arena.buffer_opt() {
                Some(buffer) => read_at(buffer, 0, end),
                None => Vec::new(),
            };
            assert!(got == want[at], "step {at}: the arena's buffer");
        }
    }
}
