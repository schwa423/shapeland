// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The suite tested: each faulty sorter is the CPU model with one small
//! change, and the suite must fail it with the check named for its fault
//! among the failures.

use spinext_sort::model::{self, block_count};
use spinext_sort::suite::{self, Check, SorterUnderTest};
use spinext_sort::{
    Digit, MAX_COUNT, RADIX, ResultBuffer, SortError, SortedBits, check_direct, check_indirect,
    clamp_count, read_count,
};

const BLOCK: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fault {
    /// The scatter reads each block's keys in reverse order, so ties
    /// within a block come out reversed.
    Unstable,
    /// Digits start at `lo` rounded down to a whole byte, so up to 7 bits
    /// below `lo` are compared.
    ComparesBelowLo,
    /// Only whole blocks are sorted; the keys of a last partial block are
    /// not moved.
    DropsLastPartialBlock,
    /// Reports the buffer that does not hold the result.
    WrongResultBuffer,
    /// Pads `A` after the count with all-ones keys up to a whole block.
    WritesPastCountInA,
    /// Clears `B` after the count up to a whole block.
    WritesPastCountInB,
    /// An indirect sort uses the count read without clamping it to the
    /// maximum (only to the buffer length).
    IndirectNoClamp,
    /// An indirect sort sorts the maximum count, whatever count it read.
    IndirectIgnoresCount,
    /// An indirect sort takes a count of zero to mean the maximum.
    IndirectZeroMeansMaximum,
    /// A pass counter kept across sorts is not reset, so later sorts skip
    /// the passes earlier sorts ran.
    LeftoverState,
    /// The narrower top digit is read as the 8 bits 56 to 63.
    TopDigitEightWide,
    /// `lo` of 64 or more is accepted, as a sort of no bits.
    AcceptsLoAbove63,
    /// A direct sort of zero keys is rejected.
    RejectsEmptySort,
    /// Clears `B` before checking the arguments, so a rejected call has
    /// already written.
    WritesBeforeChecking,
}

struct Faulty {
    fault: Fault,
    table: Vec<u32>,
    passes_run: u32,
}

impl Faulty {
    fn new(fault: Fault) -> Self {
        Self {
            fault,
            table: Vec::new(),
            passes_run: 0,
        }
    }

    fn digits(&self, lo: u32) -> Vec<Digit> {
        match self.fault {
            Fault::ComparesBelowLo => SortedBits::new(lo & !7).unwrap().digits().collect(),
            Fault::TopDigitEightWide => SortedBits::new(lo)
                .unwrap()
                .digits()
                .map(|d| {
                    if d.width < 8 {
                        Digit {
                            shift: 56,
                            width: 8,
                        }
                    } else {
                        d
                    }
                })
                .collect(),
            _ => SortedBits::new(lo).unwrap().digits().collect(),
        }
    }

    fn sort_count(&mut self, a: &mut [u64], b: &mut [u64], count: usize, lo: u32) -> ResultBuffer {
        let rounded = count.next_multiple_of(BLOCK);
        match self.fault {
            Fault::WritesPastCountInA => {
                let end = rounded.min(a.len());
                a[count..end].fill(u64::MAX);
            }
            Fault::WritesPastCountInB => {
                let end = rounded.min(b.len());
                b[count..end].fill(0);
            }
            _ => {}
        }
        let n = if self.fault == Fault::DropsLastPartialBlock {
            count - count % BLOCK
        } else {
            count
        };
        let digits = self.digits(lo);
        self.table.resize(block_count(n, BLOCK) * RADIX, 0);
        let mut in_a = true;
        for (pass, &digit) in digits.iter().enumerate() {
            let skip = self.fault == Fault::LeftoverState && (pass as u32) < self.passes_run;
            if !skip {
                let (src, dst) = if in_a {
                    (&a[..n], &mut b[..n])
                } else {
                    (&b[..n], &mut a[..n])
                };
                model::count(src, digit, BLOCK, &mut self.table);
                model::scan(&mut self.table, block_count(n, BLOCK));
                if self.fault == Fault::Unstable {
                    scatter_reversed(src, dst, digit, &self.table);
                } else {
                    model::scatter(src, dst, digit, BLOCK, &self.table);
                }
            }
            in_a = !in_a;
        }
        self.passes_run = self.passes_run.max(digits.len() as u32);
        let result = SortedBits::new(lo).unwrap().result_buffer();
        if self.fault == Fault::WrongResultBuffer {
            result.other()
        } else {
            result
        }
    }
}

fn scatter_reversed(src: &[u64], dst: &mut [u64], digit: Digit, table: &[u32]) {
    for block in 0..block_count(src.len(), BLOCK) {
        let mut next = [0u32; RADIX];
        next.copy_from_slice(&table[block * RADIX..][..RADIX]);
        let start = block * BLOCK;
        let end = src.len().min(start + BLOCK);
        for &key in src[start..end].iter().rev() {
            let d = digit.of(key);
            dst[next[d] as usize] = key;
            next[d] += 1;
        }
    }
}

impl SorterUnderTest for Faulty {
    fn block_size(&self) -> usize {
        BLOCK
    }

    fn max_count(&self) -> usize {
        MAX_COUNT
    }

    fn sort(
        &mut self,
        a: &mut [u64],
        b: &mut [u64],
        count: usize,
        lo: u32,
    ) -> Result<ResultBuffer, SortError> {
        if self.fault == Fault::AcceptsLoAbove63 && lo > 63 {
            return Ok(ResultBuffer::A);
        }
        if self.fault == Fault::WritesBeforeChecking {
            b.fill(0);
        }
        if self.fault == Fault::RejectsEmptySort && count == 0 {
            return Err(SortError::CountAboveMaximum {
                count,
                maximum: MAX_COUNT,
            });
        }
        check_direct(lo, count, MAX_COUNT, a.len(), b.len())?;
        Ok(self.sort_count(a, b, count, lo))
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
        if self.fault == Fault::AcceptsLoAbove63 && lo > 63 {
            return Ok(ResultBuffer::A);
        }
        check_indirect(
            lo,
            max_count,
            MAX_COUNT,
            a.len(),
            b.len(),
            count_offset,
            count_source.len(),
        )?;
        let read = read_count(count_source, count_offset)?;
        let count = match self.fault {
            Fault::IndirectNoClamp => (read as usize).min(a.len()).min(b.len()),
            Fault::IndirectIgnoresCount => max_count,
            Fault::IndirectZeroMeansMaximum if read == 0 => max_count,
            _ => clamp_count(read, max_count),
        };
        Ok(self.sort_count(a, b, count, lo))
    }
}

fn assert_caught(fault: Fault, checks: &[Check]) {
    let report = suite::run(&mut Faulty::new(fault));
    assert!(!report.passed(), "{fault:?} passed the suite\n{report}");
    let failed = report.failed_checks();
    for check in checks {
        assert!(
            failed.contains(check),
            "{fault:?} was not caught by {check}; failed checks {failed:?}\n{report}"
        );
    }
}

#[test]
fn unstable_is_caught_by_stable() {
    assert_caught(Fault::Unstable, &[Check::Stable]);
}

#[test]
fn comparing_below_lo_is_caught_by_matches_reference() {
    assert_caught(Fault::ComparesBelowLo, &[Check::MatchesReference]);
}

#[test]
fn comparing_below_lo_is_also_caught_by_stable() {
    assert_caught(Fault::ComparesBelowLo, &[Check::Stable]);
}

#[test]
fn dropping_the_last_partial_block_is_caught_by_matches_reference() {
    assert_caught(Fault::DropsLastPartialBlock, &[Check::MatchesReference]);
}

#[test]
fn wrong_result_buffer_is_caught_by_result_buffer() {
    assert_caught(Fault::WrongResultBuffer, &[Check::ResultBuffer]);
}

#[test]
fn writing_past_count_in_a_is_caught_by_guard_a() {
    assert_caught(Fault::WritesPastCountInA, &[Check::GuardA]);
}

#[test]
fn writing_past_count_in_b_is_caught_by_guard_b() {
    assert_caught(Fault::WritesPastCountInB, &[Check::GuardB]);
}

#[test]
fn indirect_without_clamp_is_caught_by_indirect_clamp() {
    assert_caught(Fault::IndirectNoClamp, &[Check::IndirectClamp]);
}

#[test]
fn indirect_ignoring_the_count_is_caught_by_indirect_ordinary() {
    assert_caught(Fault::IndirectIgnoresCount, &[Check::IndirectOrdinary]);
}

#[test]
fn indirect_zero_as_maximum_is_caught_by_indirect_zero() {
    assert_caught(Fault::IndirectZeroMeansMaximum, &[Check::IndirectZero]);
}

#[test]
fn leftover_state_is_caught_by_reuse_repeat_and_reuse_sequence() {
    assert_caught(
        Fault::LeftoverState,
        &[Check::ReuseRepeat, Check::ReuseSequence],
    );
}

#[test]
fn eight_bit_top_digit_is_caught_by_matches_reference() {
    assert_caught(Fault::TopDigitEightWide, &[Check::MatchesReference]);
}

#[test]
fn accepting_lo_above_63_is_caught_by_rejects_bad_arguments() {
    assert_caught(Fault::AcceptsLoAbove63, &[Check::RejectsBadArguments]);
}

#[test]
fn rejecting_an_empty_sort_is_caught_by_sort_succeeds() {
    assert_caught(Fault::RejectsEmptySort, &[Check::SortSucceeds]);
}

#[test]
fn writing_before_checking_is_caught_by_rejects_bad_arguments() {
    assert_caught(Fault::WritesBeforeChecking, &[Check::RejectsBadArguments]);
}
