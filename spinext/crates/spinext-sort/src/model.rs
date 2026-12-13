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
