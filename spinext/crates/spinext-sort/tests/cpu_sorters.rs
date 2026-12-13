// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The suite passes the reference sorter and the CPU model.

use spinext_sort::model::ModelSorter;
use spinext_sort::suite::{self, SkipReason};
use spinext_sort::{MAX_COUNT, ReferenceSorter};

#[test]
fn reference_passes() {
    let report = suite::run(&mut ReferenceSorter::default());
    assert!(report.passed(), "{report}");
    assert!(report.skipped.is_empty(), "{report}");
    assert!(report.cases_run > 500, "{report}");
}

/// Blocks of 1 and 7 keys make a table of `count / block` rows of 256
/// counts, so those models take a smaller maximum and the large size is
/// skipped.
fn model_passes(block_size: usize, maximum: usize) {
    let report = suite::run(&mut ModelSorter::new(block_size, maximum).unwrap());
    assert!(report.passed(), "block size {block_size}:\n{report}");
    let skipped = report.skipped.values().sum::<usize>();
    if maximum < suite::LARGE_SIZE {
        let reason = SkipReason::AboveMaximum { maximum };
        assert!(
            report.skipped.get(&reason).is_some_and(|&n| n > 0),
            "{report}"
        );
    } else {
        assert_eq!(skipped, 0, "{report}");
    }
}

#[test]
fn model_block_1_passes() {
    model_passes(1, 1 << 14);
}

#[test]
fn model_block_7_passes() {
    model_passes(7, 1 << 16);
}

#[test]
fn model_block_256_passes() {
    model_passes(256, MAX_COUNT);
}

#[test]
fn model_block_1024_passes() {
    model_passes(1024, MAX_COUNT);
}
