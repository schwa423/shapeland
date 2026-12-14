// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A CPU model of the first version's algorithm (design/004,
//! "Algorithm"): per pass, a count, a scan and a scatter over fixed-size
//! blocks, alternating between buffers `A` and `B`.
//!
//! Each of [`count`], [`scan`] and [`scatter`] does what one dispatch of
//! a pass does, so a kernel's table or output can be compared with the
//! model's at any stage. The table has one row of [`RADIX`] counts per
//! block: entry `block * RADIX + digit`.
//!
//! [`rank_block`] and [`ranked_scatter`] model the second scatter, in
//! which a threadgroup ranks a block's keys together (the crate's README,
//! "Ranking by the threadgroup"): SIMD-group ballots, a prefix over
//! SIMD-groups, and rounds of one key per thread.
//!
//! [`histograms`], [`digit_starts`], [`block_counts`] and
//! [`lookback_pass`] model the third path (the crate's README, "Look-back
//! with Decoupled Fallback"): every pass's histogram from one read, and
//! per pass one scatter in which each block posts its digit counts, reads
//! what earlier blocks posted, and counts an earlier block's keys itself
//! when that block has not posted. [`lookback_pass`] runs the blocks of a
//! pass interleaved one status word at a time, in an order a
//! [`Schedule`] gives.

use crate::suite::{Rng, SorterUnderTest};
use crate::{
    Digit, RADIX, ResultBuffer, SortError, SortedBits, check_direct, check_indirect, check_maximum,
    clamp_count, read_count,
};

/// The number of blocks `count` keys fill, the last possibly partial.
pub fn block_count(count: usize, block_size: usize) -> usize {
    count.div_ceil(block_size)
}

/// The keys of block `block`: `block_size` keys, or fewer for the last
/// block.
fn block_range(block: usize, block_size: usize, count: usize) -> core::ops::Range<usize> {
    let start = block * block_size;
    start..count.min(start + block_size)
}

/// The count dispatch: for each block of `keys`, how many of its keys
/// have each digit value. `table` must hold
/// `block_count(keys.len(), block_size) * RADIX` entries; it is
/// overwritten.
pub fn count(keys: &[u64], digit: Digit, block_size: usize, table: &mut [u32]) {
    table.fill(0);
    for block in 0..block_count(keys.len(), block_size) {
        let row = &mut table[block * RADIX..][..RADIX];
        for &key in &keys[block_range(block, block_size, keys.len())] {
            row[digit.of(key)] += 1;
        }
    }
}

/// The scan dispatch: turns the counts of [`count`] into each block's
/// first output position for each digit, in place. The position for
/// block `b` and digit `d` is the number of keys with a digit below `d`
/// plus the number with digit `d` in blocks before `b`: an exclusive
/// prefix sum over the table taken digit by digit, block by block within
/// a digit.
pub fn scan(table: &mut [u32], blocks: usize) {
    let mut running = 0u32;
    for digit in 0..RADIX {
        for block in 0..blocks {
            let entry = &mut table[block * RADIX + digit];
            let n = *entry;
            *entry = running;
            running += n;
        }
    }
}

/// The scatter dispatch: each block reads its keys in input order and
/// writes each to its digit's next position, starting from the positions
/// [`scan`] produced.
pub fn scatter(src: &[u64], dst: &mut [u64], digit: Digit, block_size: usize, table: &[u32]) {
    for block in 0..block_count(src.len(), block_size) {
        let mut next = [0u32; RADIX];
        next.copy_from_slice(&table[block * RADIX..][..RADIX]);
        for &key in &src[block_range(block, block_size, src.len())] {
            let d = digit.of(key);
            dst[next[d] as usize] = key;
            next[d] += 1;
        }
    }
}

/// Lanes in one SIMD-group of the ranking scatter.
pub const SIMD_WIDTH: usize = 32;

/// The most threads in one threadgroup of the ranking scatter.
pub const MAX_RANK_THREADS: usize = 256;

/// The largest block the ranking scatter takes: its column entries are
/// 16-bit.
pub const MAX_RANKED_BLOCK: usize = 1 << 16;

/// The threads of the ranking scatter's threadgroup for blocks of
/// `block_size` keys: the block size rounded up to a multiple of
/// [`SIMD_WIDTH`], at most [`MAX_RANK_THREADS`].
pub fn rank_threads(block_size: usize) -> usize {
    block_size
        .max(1)
        .next_multiple_of(SIMD_WIDTH)
        .min(MAX_RANK_THREADS)
}

/// The ballot of one SIMD-group: bit `l` set when lane `l` holds a key
/// and `holds(l)` is true.
fn ballot(lanes: &[Option<usize>], holds: impl Fn(usize) -> bool) -> u32 {
    lanes
        .iter()
        .enumerate()
        .filter(|&(_, d)| d.is_some_and(&holds))
        .fold(0, |mask, (l, _)| mask | (1 << l))
}

/// The rank of each of a block's keys among the block's keys with the
/// same digit, as the ranking scatter computes it with `threads` threads
/// (a multiple of [`SIMD_WIDTH`]); `digits` holds the keys' digits, each
/// below `2^width`, in input order.
///
/// The keys are taken in rounds of `threads`; in each, lane `l` of
/// SIMD-group `s` holds the key at `round * threads + s * 32 + l`. Within
/// a SIMD-group, one ballot per digit bit gives each lane the mask of
/// lanes with its digit, and its rank there is the number of those lanes
/// below it. Across SIMD-groups, each digit's per-SIMD-group counts are
/// summed in SIMD-group order on top of the digit's count from earlier
/// rounds.
///
/// # Panics
///
/// If `threads` is not a positive multiple of [`SIMD_WIDTH`], `width` is
/// above 8, or a digit is not below `2^width`.
pub fn rank_block(digits: &[usize], width: u32, threads: usize) -> Vec<u32> {
    assert!(
        threads > 0 && threads.is_multiple_of(SIMD_WIDTH),
        "{threads} threads is not a positive multiple of {SIMD_WIDTH}"
    );
    assert!(width <= 8, "digit width {width} above 8");
    assert!(
        digits.iter().all(|&d| d < 1 << width),
        "a digit at or above 2^{width}"
    );
    let simds = threads / SIMD_WIDTH;
    let mut ranks = vec![0u32; digits.len()];
    let mut seen = [0u32; RADIX];
    for (round, keys) in digits.chunks(threads).enumerate() {
        let mut counts = vec![[0u32; RADIX]; simds];
        let mut in_simd = vec![0u32; keys.len()];
        for (s, lanes) in keys.chunks(SIMD_WIDTH).enumerate() {
            let lanes: Vec<Option<usize>> =
                (0..SIMD_WIDTH).map(|l| lanes.get(l).copied()).collect();
            for (l, &d) in lanes.iter().enumerate() {
                let Some(d) = d else { continue };
                let mut same = ballot(&lanes, |_| true);
                for b in 0..width {
                    let set = ballot(&lanes, |e| (e >> b) & 1 == 1);
                    same &= if (d >> b) & 1 == 1 { set } else { !set };
                }
                let rank = (same & ((1u32 << l) - 1)).count_ones();
                in_simd[s * SIMD_WIDTH + l] = rank;
                if rank == 0 {
                    counts[s][d] = same.count_ones();
                }
            }
        }
        for (d, seen) in seen.iter_mut().enumerate() {
            for row in counts.iter_mut() {
                let c = row[d];
                row[d] = *seen;
                *seen += c;
            }
        }
        for (i, &d) in keys.iter().enumerate() {
            ranks[round * threads + i] = counts[i / SIMD_WIDTH][d] + in_simd[i];
        }
    }
    ranks
}

/// The ranking scatter: each block's keys go to the block's position for
/// their digit in `table` plus their [`rank_block`] rank, with the
/// threads [`rank_threads`] gives. Writes what [`scatter`] writes and
/// leaves `table` unchanged.
pub fn ranked_scatter(
    src: &[u64],
    dst: &mut [u64],
    digit: Digit,
    block_size: usize,
    table: &[u32],
) {
    let threads = rank_threads(block_size);
    for block in 0..block_count(src.len(), block_size) {
        let keys = &src[block_range(block, block_size, src.len())];
        let digits: Vec<usize> = keys.iter().map(|&k| digit.of(k)).collect();
        let ranks = rank_block(&digits, digit.width, threads);
        for ((&key, &d), rank) in keys.iter().zip(&digits).zip(ranks) {
            dst[(table[block * RADIX + d] + rank) as usize] = key;
        }
    }
}

/// Sorts `a[..count]` on `bits`, pass by pass, alternating between `a`
/// and `b`, and returns the buffer holding the result. Touches nothing at
/// or after `count` in either buffer. `table` is resized as needed.
///
/// # Panics
///
/// If either buffer is shorter than `count` or `block_size` is zero.
pub fn sort_passes(
    a: &mut [u64],
    b: &mut [u64],
    count: usize,
    bits: SortedBits,
    block_size: usize,
    table: &mut Vec<u32>,
) -> ResultBuffer {
    assert!(block_size > 0, "block size is zero");
    let blocks = block_count(count, block_size);
    table.resize(blocks * RADIX, 0);
    let mut in_a = true;
    for digit in bits.digits() {
        let (src, dst) = if in_a {
            (&a[..count], &mut b[..count])
        } else {
            (&b[..count], &mut a[..count])
        };
        count_scan_scatter(src, dst, digit, block_size, table);
        in_a = !in_a;
    }
    if in_a {
        ResultBuffer::A
    } else {
        ResultBuffer::B
    }
}

fn count_scan_scatter(
    src: &[u64],
    dst: &mut [u64],
    digit: Digit,
    block_size: usize,
    table: &mut [u32],
) {
    count(src, digit, block_size, table);
    scan(table, block_count(src.len(), block_size));
    scatter(src, dst, digit, block_size, table);
}

/// The model as a [`SorterUnderTest`], with the block size a parameter.
#[derive(Debug)]
pub struct ModelSorter {
    block_size: usize,
    maximum: usize,
    table: Vec<u32>,
}

impl ModelSorter {
    /// A model sorter with blocks of `block_size` keys, taking at most
    /// `maximum` keys per sort.
    pub fn new(block_size: usize, maximum: usize) -> Result<Self, SortError> {
        if block_size == 0 {
            return Err(SortError::BlockSizeZero);
        }
        check_maximum(maximum)?;
        Ok(Self {
            block_size,
            maximum,
            table: Vec::new(),
        })
    }
}

impl SorterUnderTest for ModelSorter {
    fn block_size(&self) -> usize {
        self.block_size
    }

    fn max_count(&self) -> usize {
        self.maximum
    }

    fn sort(
        &mut self,
        a: &mut [u64],
        b: &mut [u64],
        count: usize,
        lo: u32,
    ) -> Result<ResultBuffer, SortError> {
        let bits = check_direct(lo, count, self.maximum, a.len(), b.len())?;
        Ok(sort_passes(
            a,
            b,
            count,
            bits,
            self.block_size,
            &mut self.table,
        ))
    }

    fn sort_indirect(
        &mut self,
        a: &mut [u64],
        b: &mut [u64],
        count_source: &[u8],
        count_offset: usize,
        max_count: usize,
        lo: u32,
    ) -> Result<ResultBuffer, SortError> {
        let bits = check_indirect(
            lo,
            max_count,
            self.maximum,
            a.len(),
            b.len(),
            count_offset,
            count_source.len(),
        )?;
        let count = clamp_count(read_count(count_source, count_offset)?, max_count);
        Ok(sort_passes(
            a,
            b,
            count,
            bits,
            self.block_size,
            &mut self.table,
        ))
    }
}

// ---- The look-back path ----

/// The largest block of the look-back path's kernel as first built: each
/// thread of a threadgroup of at most [`MAX_RANK_THREADS`] holds at most 4
/// keys. Larger blocks, up to [`MAX_LARGE_LOOKBACK_BLOCK`], compile the
/// kernel with more rounds.
pub const MAX_LOOKBACK_BLOCK: usize = 4 * MAX_RANK_THREADS;

/// The largest block the look-back path takes: each thread of a
/// threadgroup of [`MAX_RANK_THREADS`] holds at most 32 keys and their
/// ranks in its own arrays.
pub const MAX_LARGE_LOOKBACK_BLOCK: usize = 32 * MAX_RANK_THREADS;

/// The largest block a staged scatter (`metal::WriteOut::Staged`) is
/// compiled for: its keys alone, at 8 bytes each, then fill the 32 KB of
/// threadgroup memory an Apple GPU threadgroup has. Whether a block up to
/// this size fits beside the kernel's other threadgroup memory is checked
/// against the compiled pipeline and the device.
pub const MAX_STAGED_BLOCK: usize = 4096;

/// The state of a status word that holds a block's own count of a digit.
pub const AGGREGATE: u32 = 1 << 30;

/// The state of a status word that holds the count of a digit over the
/// block and every earlier block.
pub const INCLUSIVE: u32 = 2 << 30;

/// The count bits of a status word; a word with none of the state bits
/// set is not posted.
pub const COUNT_MASK: u32 = AGGREGATE - 1;

/// Fault flag: the block posts nothing.
pub const FAULT_WITHHOLD: u32 = 1;
/// Fault flag: a bounded busy loop before the block posts.
pub const FAULT_DELAY: u32 = 2;
/// Fault flag: a bounded busy loop before each digit's post but digit
/// 0's, so that digit 0 is posted first.
pub const FAULT_DELAY_PARTIAL: u32 = 4;
/// Fault flag: the block posts its digit 0 words only.
pub const FAULT_DIGIT0_ONLY: u32 = 8;
/// Fault flag: the block posts its count plus one as its aggregate for
/// every digit, and compares the word it replaces with that value, so
/// that a fallback's post for it (the true count) and its own post
/// mismatch. A pass with this flag may write a wrong result.
pub const FAULT_POST_PLUS_ONE: u32 = 16;

/// A status word's state bits: 0 (not posted), [`AGGREGATE`] or
/// [`INCLUSIVE`].
pub fn post_state(word: u32) -> u32 {
    word & !COUNT_MASK
}

/// A status word's count.
pub fn post_count(word: u32) -> u32 {
    word & COUNT_MASK
}

/// Every pass's digit histogram of `keys`, from one read: entry `[pass][d]`
/// is the number of keys whose digit of pass `pass` is `d`.
pub fn histograms(keys: &[u64], bits: SortedBits) -> Vec<[u32; RADIX]> {
    let digits: Vec<Digit> = bits.digits().collect();
    let mut out = vec![[0u32; RADIX]; digits.len()];
    for &key in keys {
        for (h, digit) in out.iter_mut().zip(&digits) {
            h[digit.of(key)] += 1;
        }
    }
    out
}

/// Each digit's first output position: the exclusive prefix of
/// `histogram` over digits.
pub fn digit_starts(histogram: &[u32; RADIX]) -> [u32; RADIX] {
    let mut out = [0u32; RADIX];
    let mut running = 0;
    for (o, &n) in out.iter_mut().zip(histogram) {
        *o = running;
        running += n;
    }
    out
}

/// What a fallback computes for block `block`: the number of its keys
/// with each digit, counted from the pass's input `src`.
pub fn block_counts(src: &[u64], digit: Digit, block_size: usize, block: usize) -> [u32; RADIX] {
    let mut out = [0u32; RADIX];
    for &key in &src[block_range(block, block_size, src.len())] {
        out[digit.of(key)] += 1;
    }
    out
}

/// What the look-back kernel counts in one pass or sort. `rereads`,
/// `exhausted` and `waits` are counted only by the kernel's test variant
/// (and always by the model); `delays` only by the test variant.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LookBackCounters {
    /// Fallbacks started: a block found an earlier block's word still
    /// not posted after the re-read limit and began counting its keys.
    pub started: u64,
    /// Fallbacks that counted and posted.
    pub completed: u64,
    /// Fallback posts that found the word not posted.
    pub insertions: u64,
    /// Blocks whose own first post found a word already posted.
    pub found_posted: u64,
    /// Posts that replaced a word holding a different count.
    pub mismatches: u64,
    /// Reads of a word after its first read in one visit.
    pub rereads: u64,
    /// Words still not posted after the re-read limit.
    pub exhausted: u64,
    /// Words whose first read in a visit found them not posted.
    pub waits: u64,
    /// Earlier blocks the look-backs visited.
    pub visits: u64,
    /// Block-passes in which a fault's busy loop ran (the kernel's test
    /// variant only; the model has no busy loop and leaves it zero).
    pub delays: u64,
}

impl LookBackCounters {
    /// Adds `other`'s counts to these.
    pub fn add(&mut self, other: &Self) {
        self.started += other.started;
        self.completed += other.completed;
        self.insertions += other.insertions;
        self.found_posted += other.found_posted;
        self.mismatches += other.mismatches;
        self.rereads += other.rereads;
        self.exhausted += other.exhausted;
        self.waits += other.waits;
        self.visits += other.visits;
        self.delays += other.delays;
    }
}

/// The order in which [`lookback_pass`] runs the blocks' steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Schedule {
    /// Each block runs to its end before the next starts, in index order:
    /// no block ever finds an earlier one not posted.
    InOrder,
    /// Each block runs to its end before the next starts, last block
    /// first: every block finds every earlier one not posted.
    Reverse,
    /// Each step is taken by a block chosen at random among those not
    /// finished, from a generator seeded with the value.
    Random(u64),
}

/// One pass of the look-back path, as [`lookback_pass`] runs it.
#[derive(Clone, Copy, Debug)]
pub struct LookBackPass<'a> {
    /// The pass's input.
    pub src: &'a [u64],
    /// The pass's digit.
    pub digit: Digit,
    /// Keys per block, 1 to [`MAX_LARGE_LOOKBACK_BLOCK`].
    pub block_size: usize,
    /// Each digit's first output position ([`digit_starts`]).
    pub starts: &'a [u32; RADIX],
    /// Reads of a word not posted after the first, before a fallback.
    pub rereads: u32,
    /// Fault flags by block index; a block past the end has none.
    pub faults: &'a [u32],
}

/// Where one block is in its program.
#[derive(Clone, Copy, Debug)]
enum Phase {
    Rank,
    /// Posting the counts, the next word at this index of the post
    /// order.
    PostAggregate(usize),
    /// Reading block `j`'s words: the next unresolved digit at or after
    /// `d`, read `reads` times so far.
    Read {
        j: usize,
        d: usize,
        reads: u32,
    },
    /// Counting block `j`'s keys.
    Fallback {
        j: usize,
    },
    /// Posting the counted values for the stalled digits at or after `d`.
    FallbackPost {
        j: usize,
        d: usize,
    },
    PostInclusive(usize),
    Write,
    Done,
}

/// One block's state in [`lookback_pass`].
struct BlockRun {
    block: usize,
    phase: Phase,
    ranks: Vec<u32>,
    counts: [u32; RADIX],
    /// Each digit's count over the earlier blocks visited so far.
    sum: [u32; RADIX],
    resolved: [bool; RADIX],
    stalled: [bool; RADIX],
    fallback: [u32; RADIX],
    /// The order in which the block posts its digits' words.
    order: Vec<usize>,
    /// Added to each count the block posts as its aggregate
    /// ([`FAULT_POST_PLUS_ONE`]).
    extra: u32,
    found: bool,
    /// Whether the current visit has been counted.
    visiting: bool,
}

/// Posts `word` with an atomic maximum and returns the word it replaced.
fn post(status: &mut [u32], i: usize, word: u32) -> u32 {
    let old = status[i];
    status[i] = old.max(word);
    old
}

impl BlockRun {
    fn new(pass: &LookBackPass, block: usize, rng: Option<&mut Rng>) -> Self {
        let faults = pass.faults.get(block).copied().unwrap_or(0);
        let mut order: Vec<usize> = (0..RADIX).collect();
        if let Some(rng) = rng {
            for i in (1..RADIX).rev() {
                order.swap(i, rng.below(i as u64 + 1) as usize);
            }
        }
        if faults & FAULT_DELAY_PARTIAL != 0 {
            order.retain(|&d| d != 0);
            order.insert(0, 0);
        }
        if faults & FAULT_DIGIT0_ONLY != 0 {
            order = vec![0];
        }
        if faults & FAULT_WITHHOLD != 0 {
            order.clear();
        }
        Self {
            block,
            phase: Phase::Rank,
            ranks: Vec::new(),
            counts: [0; RADIX],
            sum: [0; RADIX],
            resolved: [block == 0; RADIX],
            stalled: [false; RADIX],
            fallback: [0; RADIX],
            order,
            extra: u32::from(faults & FAULT_POST_PLUS_ONE != 0),
            found: false,
            visiting: false,
        }
    }

    /// The phase after the walk has finished with block `j`.
    fn after_visit(&mut self, j: usize) -> Phase {
        self.visiting = false;
        if j == 0 || self.resolved.iter().all(|&r| r) {
            Phase::PostInclusive(0)
        } else {
            Phase::Read {
                j: j - 1,
                d: 0,
                reads: 0,
            }
        }
    }

    /// Takes one step: at most one read or post of a status word.
    fn step(
        &mut self,
        pass: &LookBackPass,
        status: &mut [u32],
        dst: &mut [u64],
        c: &mut LookBackCounters,
    ) {
        let b = self.block;
        let keys = &pass.src[block_range(b, pass.block_size, pass.src.len())];
        self.phase = match self.phase {
            Phase::Rank => {
                let digits: Vec<usize> = keys.iter().map(|&k| pass.digit.of(k)).collect();
                self.ranks = rank_block(&digits, pass.digit.width, rank_threads(pass.block_size));
                for &d in &digits {
                    self.counts[d] += 1;
                }
                Phase::PostAggregate(0)
            }
            Phase::PostAggregate(i) if i < self.order.len() => {
                let d = self.order[i];
                let state = if b == 0 { INCLUSIVE } else { AGGREGATE };
                let count = self.counts[d] + self.extra;
                let old = post(status, b * RADIX + d, state | count);
                if old != 0 {
                    self.found = true;
                    if post_count(old) != count {
                        c.mismatches += 1;
                    }
                }
                Phase::PostAggregate(i + 1)
            }
            Phase::PostAggregate(_) => {
                if self.found {
                    c.found_posted += 1;
                }
                if b == 0 {
                    Phase::Write
                } else {
                    Phase::Read {
                        j: b - 1,
                        d: 0,
                        reads: 0,
                    }
                }
            }
            Phase::Read { j, d: 0, reads: 0 } if !self.visiting => {
                self.visiting = true;
                c.visits += 1;
                Phase::Read { j, d: 0, reads: 0 }
            }
            Phase::Read { j, d, reads } => match (d..RADIX).find(|&e| !self.resolved[e]) {
                None if self.stalled.iter().any(|&s| s) => Phase::Fallback { j },
                None => self.after_visit(j),
                Some(d) => {
                    let w = status[j * RADIX + d];
                    if reads > 0 {
                        c.rereads += 1;
                    }
                    if post_state(w) != 0 {
                        self.sum[d] += post_count(w);
                        if post_state(w) == INCLUSIVE || j == 0 {
                            self.resolved[d] = true;
                        }
                        Phase::Read {
                            j,
                            d: d + 1,
                            reads: 0,
                        }
                    } else {
                        if reads == 0 {
                            c.waits += 1;
                        }
                        if reads < pass.rereads {
                            Phase::Read {
                                j,
                                d,
                                reads: reads + 1,
                            }
                        } else {
                            c.exhausted += 1;
                            self.stalled[d] = true;
                            Phase::Read {
                                j,
                                d: d + 1,
                                reads: 0,
                            }
                        }
                    }
                }
            },
            Phase::Fallback { j } => {
                c.started += 1;
                self.fallback = block_counts(pass.src, pass.digit, pass.block_size, j);
                Phase::FallbackPost { j, d: 0 }
            }
            Phase::FallbackPost { j, d } => match (d..RADIX).find(|&e| self.stalled[e]) {
                None => {
                    c.completed += 1;
                    self.after_visit(j)
                }
                Some(d) => {
                    self.stalled[d] = false;
                    let count = self.fallback[d];
                    let old = post(status, j * RADIX + d, AGGREGATE | count);
                    if old == 0 {
                        c.insertions += 1;
                    } else if post_count(old) != count && post_state(old) == AGGREGATE {
                        c.mismatches += 1;
                    }
                    if post_state(old) == INCLUSIVE {
                        self.sum[d] += post_count(old);
                        self.resolved[d] = true;
                    } else {
                        self.sum[d] += count;
                        if j == 0 {
                            self.resolved[d] = true;
                        }
                    }
                    Phase::FallbackPost { j, d: d + 1 }
                }
            },
            Phase::PostInclusive(i) if b > 0 && i < self.order.len() => {
                let d = self.order[i];
                let word = INCLUSIVE | (self.sum[d] + self.counts[d]);
                let old = post(status, b * RADIX + d, word);
                // Only the block itself writes an inclusive word to its own
                // words, so this counts only a defect; no test fault
                // reaches it.
                if post_state(old) == INCLUSIVE && old != word {
                    c.mismatches += 1;
                }
                Phase::PostInclusive(i + 1)
            }
            Phase::PostInclusive(_) => Phase::Write,
            Phase::Write => {
                for (&key, &rank) in keys.iter().zip(&self.ranks) {
                    let d = pass.digit.of(key);
                    dst[(pass.starts[d] + self.sum[d] + rank) as usize] = key;
                }
                Phase::Done
            }
            Phase::Done => Phase::Done,
        };
    }
}

/// One pass of the look-back path: writes `pass.src` to `dst` (of the
/// same length) as the pass's scatter does, running the blocks' steps in
/// the order `schedule` gives, each step at most one read or post of a
/// status word (or a block's ranking, a fallback's count, or its writes).
/// Returns the pass's status words after the pass (`blocks * 256`) and
/// what the kernel would count.
///
/// # Panics
///
/// If the block size is not 1 to [`MAX_LARGE_LOOKBACK_BLOCK`], or `dst`
/// is shorter than `src`.
pub fn lookback_pass(
    pass: &LookBackPass,
    dst: &mut [u64],
    schedule: Schedule,
) -> (Vec<u32>, LookBackCounters) {
    assert!(
        (1..=MAX_LARGE_LOOKBACK_BLOCK).contains(&pass.block_size),
        "block size {} not 1 to {MAX_LARGE_LOOKBACK_BLOCK}",
        pass.block_size
    );
    assert!(dst.len() >= pass.src.len(), "destination too short");
    let blocks = block_count(pass.src.len(), pass.block_size);
    let mut status = vec![0u32; blocks * RADIX];
    let mut counters = LookBackCounters::default();
    let mut rng = match schedule {
        Schedule::Random(seed) => Some(Rng::new(seed)),
        _ => None,
    };
    let mut runs: Vec<BlockRun> = (0..blocks)
        .map(|b| BlockRun::new(pass, b, rng.as_mut()))
        .collect();
    let mut live: Vec<usize> = (0..blocks).collect();
    while !live.is_empty() {
        let i = match schedule {
            Schedule::InOrder => 0,
            Schedule::Reverse => live.len() - 1,
            Schedule::Random(_) => rng.as_mut().map_or(0, |r| r.below(live.len() as u64)) as usize,
        };
        let run = &mut runs[live[i]];
        run.step(pass, &mut status, dst, &mut counters);
        if matches!(run.phase, Phase::Done) {
            live.remove(i);
        }
    }
    (status, counters)
}

/// The status words a pass leaves, whatever the interleaving: for each
/// block that posts all its words, inclusive values; for a block that
/// posts none (or digit 0's only) and is not the last, its counts as
/// aggregates where it did not post (a fallback must have posted them,
/// since the next block reads them); the last block's unposted words stay
/// zero. It does not apply to faults with [`FAULT_POST_PLUS_ONE`]: later
/// blocks' inclusive words then depend on whether they read that block's
/// post or a fallback's, that is on the interleaving.
///
/// # Panics
///
/// If a fault has [`FAULT_POST_PLUS_ONE`].
pub fn lookback_final_status(
    src: &[u64],
    digit: Digit,
    block_size: usize,
    faults: &[u32],
) -> Vec<u32> {
    assert!(
        faults.iter().all(|&f| f & FAULT_POST_PLUS_ONE == 0),
        "the final status words of a pass with FAULT_POST_PLUS_ONE depend on the interleaving"
    );
    let blocks = block_count(src.len(), block_size);
    let mut out = vec![0u32; blocks * RADIX];
    let mut running = [0u32; RADIX];
    for b in 0..blocks {
        let counts = block_counts(src, digit, block_size, b);
        let f = faults.get(b).copied().unwrap_or(0);
        for d in 0..RADIX {
            running[d] += counts[d];
            let posts = f & FAULT_WITHHOLD == 0 && (f & FAULT_DIGIT0_ONLY == 0 || d == 0);
            out[b * RADIX + d] = if posts {
                INCLUSIVE | running[d]
            } else if b + 1 < blocks {
                AGGREGATE | counts[d]
            } else {
                0
            };
        }
    }
    out
}

/// A whole sort by the look-back path's model: per pass, the digit
/// starts from [`histograms`] of the input and a [`lookback_pass`].
/// Returns the buffer holding the result and the counters summed over
/// the passes.
///
/// # Panics
///
/// As [`lookback_pass`] panics, or if a buffer is shorter than `count`.
#[allow(clippy::too_many_arguments)]
pub fn lookback_sort(
    a: &mut [u64],
    b: &mut [u64],
    count: usize,
    bits: SortedBits,
    block_size: usize,
    rereads: u32,
    faults: &[u32],
    schedule: Schedule,
) -> (ResultBuffer, LookBackCounters) {
    let hist = histograms(&a[..count], bits);
    let mut total = LookBackCounters::default();
    let mut in_a = true;
    for (p, digit) in bits.digits().enumerate() {
        let (src, dst) = if in_a {
            (&a[..count], &mut b[..count])
        } else {
            (&b[..count], &mut a[..count])
        };
        let starts = digit_starts(&hist[p]);
        let pass = LookBackPass {
            src,
            digit,
            block_size,
            starts: &starts,
            rereads,
            faults,
        };
        let schedule = match schedule {
            Schedule::Random(seed) => Schedule::Random(seed ^ p as u64),
            other => other,
        };
        let (_, c) = lookback_pass(&pass, dst, schedule);
        total.add(&c);
        in_a = !in_a;
    }
    let result = if in_a {
        ResultBuffer::A
    } else {
        ResultBuffer::B
    };
    (result, total)
}
