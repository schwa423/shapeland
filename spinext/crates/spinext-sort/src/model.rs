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

use crate::suite::SorterUnderTest;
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
