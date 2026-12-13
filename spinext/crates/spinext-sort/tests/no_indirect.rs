// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A sorter that declares no indirect form has exactly its indirect cases
//! skipped: it still fails every direct check a faulty sorter trips, the
//! same checks as the same faulty sorter with an indirect form.
//!
//! The faulty sorters here sort with the oracle and then apply one fault,
//! so each fault is independent of the model's code.

use spinext_sort::suite::{self, Check, Report, SkipReason, SorterUnderTest};
use spinext_sort::{
    ResultBuffer, SortError, SortedBits, check_direct, check_indirect, clamp_count, read_count,
    sort_reference,
};
use std::collections::BTreeSet;

const BLOCK: usize = 16;

/// Small enough that the suite's largest size is skipped, so that each
/// run is quick.
const MAXIMUM: usize = 1 << 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fault {
    None,
    /// Each run of keys that tie on the sorted bits is reversed.
    Unstable,
    /// Sorts on `lo` rounded down to a whole byte.
    ComparesBelowLo,
    /// Keys of a last partial block are not moved.
    DropsLastPartialBlock,
    /// Reports the other buffer.
    WrongResultBuffer,
    /// Writes a key after the count in `A`.
    WritesPastCountInA,
    /// Writes a key after the count in `B`.
    WritesPastCountInB,
    /// Sorts only on its first use.
    SortsOnce,
    /// Accepts `lo` above 63 as a sort of no bits.
    AcceptsLoAbove63,
    /// Rejects a sort of no keys.
    RejectsEmptySort,
    /// Clears `B` before checking the arguments.
    WritesBeforeChecking,
}

struct Faulty {
    fault: Fault,
    indirect: bool,
    sorts: usize,
}

impl Faulty {
    fn sort_count(&mut self, a: &mut [u64], b: &mut [u64], count: usize, lo: u32) -> ResultBuffer {
        let bits = SortedBits::new(lo).unwrap();
        self.sorts += 1;
        let skip = self.fault == Fault::SortsOnce && self.sorts > 1;
        let n = if self.fault == Fault::DropsLastPartialBlock {
            count - count % BLOCK
        } else {
            count
        };
        if !skip {
            let sort_lo = if self.fault == Fault::ComparesBelowLo {
                lo & !7
            } else {
                lo
            };
            sort_reference(&mut a[..n], sort_lo);
            if self.fault == Fault::Unstable {
                let mut start = 0;
                while start < n {
                    let mut end = start + 1;
                    while end < n && a[end] >> lo == a[start] >> lo {
                        end += 1;
                    }
                    a[start..end].reverse();
                    start = end;
                }
            }
        }
        if bits.result_buffer() == ResultBuffer::B {
            b[..count].copy_from_slice(&a[..count]);
        }
        match self.fault {
            Fault::WritesPastCountInA if a.len() > count => a[count] = !a[count],
            Fault::WritesPastCountInB if b.len() > count => b[count] = !b[count],
            _ => {}
        }
        if self.fault == Fault::WrongResultBuffer {
            bits.result_buffer().other()
        } else {
            bits.result_buffer()
        }
    }
}

impl SorterUnderTest for Faulty {
    fn block_size(&self) -> usize {
        BLOCK
    }

    fn max_count(&self) -> usize {
        MAXIMUM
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
                maximum: MAXIMUM,
            });
        }
        check_direct(lo, count, MAXIMUM, a.len(), b.len())?;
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
        check_indirect(
            lo,
            max_count,
            MAXIMUM,
            a.len(),
            b.len(),
            count_offset,
            count_source.len(),
        )?;
        assert!(self.indirect, "an indirect sort on a sorter without one");
        let count = clamp_count(read_count(count_source, count_offset)?, max_count);
        Ok(self.sort_count(a, b, count, lo))
    }

    fn has_indirect(&self) -> bool {
        self.indirect
    }
}

fn run(fault: Fault, indirect: bool) -> Report {
    suite::run(&mut Faulty {
        fault,
        indirect,
        sorts: 0,
    })
}

fn is_indirect(check: Check) -> bool {
    matches!(
        check,
        Check::IndirectZero | Check::IndirectOrdinary | Check::IndirectClamp
    )
}

fn direct_failures(report: &Report) -> BTreeSet<Check> {
    report
        .failed_checks()
        .into_iter()
        .filter(|&c| !is_indirect(c))
        .collect()
}

/// Runs `fault` with and without an indirect form, and checks that the
/// form without one fails `expected` and the same direct checks as the
/// form with one, and that only its indirect cases were skipped.
fn assert_same_direct_failures(fault: Fault, expected: &[Check]) {
    let with = run(fault, true);
    let without = run(fault, false);
    let failed = direct_failures(&without);
    for check in expected {
        assert!(
            failed.contains(check),
            "{fault:?} without an indirect form was not caught by {check}\n{without}"
        );
    }
    assert_eq!(
        failed,
        direct_failures(&with),
        "{fault:?}: direct failures differ\nwith an indirect form:\n{with}\nwithout:\n{without}"
    );
    assert!(
        without.failed_checks().iter().all(|&c| !is_indirect(c)),
        "{without}"
    );
    let indirect_skips = without.skipped.get(&SkipReason::NoIndirectForm).copied();
    assert!(indirect_skips.is_some_and(|n| n > 0), "{without}");
    assert!(!with.skipped.contains_key(&SkipReason::NoIndirectForm));
    // The skipped cases are exactly the indirect cases the form with one
    // ran.
    assert_eq!(
        with.cases_run - without.cases_run,
        indirect_skips.unwrap(),
        "{fault:?}"
    );
    for (reason, n) in &with.skipped {
        assert_eq!(without.skipped.get(reason), Some(n), "{fault:?}");
    }
}

#[test]
fn without_faults_only_indirect_cases_are_skipped() {
    assert_same_direct_failures(Fault::None, &[]);
    let report = run(Fault::None, false);
    assert!(report.passed(), "{report}");
}

#[test]
fn unstable() {
    assert_same_direct_failures(Fault::Unstable, &[Check::Stable]);
}

#[test]
fn compares_below_lo() {
    assert_same_direct_failures(
        Fault::ComparesBelowLo,
        &[Check::MatchesReference, Check::Stable],
    );
}

#[test]
fn drops_last_partial_block() {
    assert_same_direct_failures(Fault::DropsLastPartialBlock, &[Check::MatchesReference]);
}

#[test]
fn wrong_result_buffer() {
    assert_same_direct_failures(Fault::WrongResultBuffer, &[Check::ResultBuffer]);
}

#[test]
fn writes_past_count() {
    assert_same_direct_failures(Fault::WritesPastCountInA, &[Check::GuardA]);
    assert_same_direct_failures(Fault::WritesPastCountInB, &[Check::GuardB]);
}

#[test]
fn sorts_once() {
    assert_same_direct_failures(
        Fault::SortsOnce,
        &[Check::ReuseSequence, Check::ReuseRepeat],
    );
}

#[test]
fn bad_arguments() {
    assert_same_direct_failures(Fault::AcceptsLoAbove63, &[Check::RejectsBadArguments]);
    assert_same_direct_failures(Fault::WritesBeforeChecking, &[Check::RejectsBadArguments]);
}

#[test]
fn rejects_empty_sort() {
    assert_same_direct_failures(Fault::RejectsEmptySort, &[Check::SortSucceeds]);
}
