// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A sorter that sorts with the oracle and honours the GPU sorters'
//! contract: same argument checks, result in the buffer the pass count
//! names, nothing written at or after the count.

use crate::suite::SorterUnderTest;
use crate::{
    MAX_COUNT, ResultBuffer, SortError, SortedBits, check_direct, check_indirect, check_maximum,
    clamp_count, read_count, sort_reference,
};

/// [`sort_reference`] behind the [`SorterUnderTest`] seam.
#[derive(Debug)]
pub struct ReferenceSorter {
    block_size: usize,
    maximum: usize,
}

impl ReferenceSorter {
    /// A reference sorter taking at most `maximum` keys. It has no
    /// blocks; `block_size` only chooses the suite's sizes.
    pub fn new(block_size: usize, maximum: usize) -> Result<Self, SortError> {
        if block_size == 0 {
            return Err(SortError::BlockSizeZero);
        }
        check_maximum(maximum)?;
        Ok(Self {
            block_size,
            maximum,
        })
    }
}

impl Default for ReferenceSorter {
    /// Blocks of 256 keys and the maximum count [`MAX_COUNT`].
    fn default() -> Self {
        Self {
            block_size: 256,
            maximum: MAX_COUNT,
        }
    }
}

fn sort_into_result(a: &mut [u64], b: &mut [u64], count: usize, bits: SortedBits) -> ResultBuffer {
    sort_reference(&mut a[..count], bits.lo());
    let result = bits.result_buffer();
    if result == ResultBuffer::B {
        b[..count].copy_from_slice(&a[..count]);
    }
    result
}

impl SorterUnderTest for ReferenceSorter {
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
        Ok(sort_into_result(a, b, count, bits))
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
        Ok(sort_into_result(a, b, count, bits))
    }
}
