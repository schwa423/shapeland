// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The CPU model of the look-back path (`model::lookback_pass` and its
//! parts) against the first version's model and the oracle, under
//! interleavings that make blocks find earlier blocks not posted, and
//! with the test-only faults the kernel's test variant has.

use spinext_sort::model::{
    self, AGGREGATE, FAULT_DELAY, FAULT_DELAY_PARTIAL, FAULT_DIGIT0_ONLY, FAULT_POST_PLUS_ONE,
    FAULT_WITHHOLD, INCLUSIVE, LookBackCounters, LookBackPass, MAX_LOOKBACK_BLOCK, Schedule,
    block_count,
};
use spinext_sort::suite::Rng;
use spinext_sort::{Digit, RADIX, SortedBits, sort_reference};

fn random_keys(n: usize, seed: u64) -> Vec<u64> {
    let mut rng = Rng::new(seed);
    (0..n).map(|_| rng.next_u64()).collect()
}

/// Digits of width 8 and narrower top digits.
fn digits() -> [Digit; 4] {
    [
        SortedBits::new(0).unwrap().digit(0),
        SortedBits::new(1).unwrap().digit(7),
        SortedBits::new(29).unwrap().digit(4),
        SortedBits::new(63).unwrap().digit(0),
    ]
}

/// Fault patterns by block, for `blocks` blocks: none, every third
/// withheld, a seeded random set withheld, the first withheld, every
/// second posting digit 0 only, and delays (which the model shows only
/// as digit 0 posted first).
fn fault_sets(blocks: usize, seed: u64) -> Vec<(&'static str, Vec<u32>)> {
    let mut rng = Rng::new(seed);
    vec![
        ("none", vec![0; blocks]),
        (
            "every 3rd withheld",
            (0..blocks)
                .map(|b| if b % 3 == 1 { FAULT_WITHHOLD } else { 0 })
                .collect(),
        ),
        (
            "random withheld",
            (0..blocks)
                .map(|_| if rng.below(4) == 0 { FAULT_WITHHOLD } else { 0 })
                .collect(),
        ),
        (
            "first withheld",
            (0..blocks)
                .map(|b| if b == 0 { FAULT_WITHHOLD } else { 0 })
                .collect(),
        ),
        (
            "every 2nd digit 0 only",
            (0..blocks)
                .map(|b| if b % 2 == 0 { FAULT_DIGIT0_ONLY } else { 0 })
                .collect(),
        ),
        (
            "delays",
            (0..blocks)
                .map(|b| match b % 3 {
                    0 => FAULT_DELAY,
                    1 => FAULT_DELAY_PARTIAL,
                    _ => 0,
                })
                .collect(),
        ),
    ]
}

/// The blocks that post at most part of their words and are not the
/// last, each of which a fallback must post for.
fn unposted_not_last(faults: &[u32]) -> u64 {
    let blocks = faults.len();
    faults[..blocks.saturating_sub(1)]
        .iter()
        .filter(|&&f| f & (FAULT_WITHHOLD | FAULT_DIGIT0_ONLY) != 0)
        .count() as u64
}

/// The first version's model of one pass: count, scan, scatter.
fn first_version_pass(src: &[u64], digit: Digit, block_size: usize, dst: &mut [u64]) {
    let blocks = block_count(src.len(), block_size);
    let mut table = vec![0u32; blocks * RADIX];
    model::count(src, digit, block_size, &mut table);
    model::scan(&mut table, blocks);
    model::scatter(src, dst, digit, block_size, &table);
}

fn check_counters(what: &str, c: &LookBackCounters, rereads: u32, faults: &[u32]) {
    assert_eq!(c.mismatches, 0, "{what}: {c:?}");
    assert_eq!(c.started, c.completed, "{what}: {c:?}");
    assert!(
        c.insertions >= unposted_not_last(faults),
        "{what}: fewer insertions than unposted blocks: {c:?}"
    );
    assert!(
        c.rereads <= u64::from(rereads) * c.waits,
        "{what}: more re-reads than the limit allows: {c:?}"
    );
    assert!(
        c.rereads >= u64::from(rereads) * c.exhausted,
        "{what}: a word given up before the limit: {c:?}"
    );
    assert!(c.insertions <= c.exhausted, "{what}: {c:?}");
    assert!(
        (c.started == 0) == (c.exhausted == 0),
        "{what}: a fallback without an exhausted word, or the reverse: {c:?}"
    );
}

/// One pass under every schedule, re-read limit and fault set: the
/// output equals the first version's, the status words equal
/// `lookback_final_status`, and the counters are consistent.
#[test]
fn pass_matches_first_version_under_every_schedule() {
    let configs: [(usize, usize); 7] = [
        (1, 9),
        (7, 50),
        (32, 32 * 6),
        (100, 100 * 4 + 3),
        (256, 256 * 5 + 255),
        (1000, 3001),
        (MAX_LOOKBACK_BLOCK, MAX_LOOKBACK_BLOCK * 3 + 1),
    ];
    let mut fallbacks = 0;
    for (c, &(block_size, count)) in configs.iter().enumerate() {
        let blocks = block_count(count, block_size);
        for (g, digit) in digits().into_iter().enumerate() {
            let seed = 0x6c6b_6261 ^ ((c as u64) << 8) ^ g as u64;
            let src = random_keys(count, seed);
            let mut expected = random_keys(count, !seed);
            first_version_pass(&src, digit, block_size, &mut expected);
            let hist = model::histograms(&src, SortedBits::new(digit.shift).unwrap());
            let starts = model::digit_starts(&hist[0]);
            for (name, faults) in fault_sets(blocks, seed) {
                let final_status = model::lookback_final_status(&src, digit, block_size, &faults);
                for rereads in [0, 1, 4] {
                    for schedule in [
                        Schedule::InOrder,
                        Schedule::Reverse,
                        Schedule::Random(seed ^ 1),
                        Schedule::Random(seed ^ 2),
                    ] {
                        let what = format!(
                            "block {block_size}, count {count}, {digit:?}, {name}, \
                             rereads {rereads}, {schedule:?}"
                        );
                        let pass = LookBackPass {
                            src: &src,
                            digit,
                            block_size,
                            starts: &starts,
                            rereads,
                            faults: &faults,
                        };
                        let mut dst = random_keys(count, !seed);
                        let (status, counters) = model::lookback_pass(&pass, &mut dst, schedule);
                        assert!(dst == expected, "{what}: output differs");
                        assert!(status == final_status, "{what}: status words differ");
                        check_counters(&what, &counters, rereads, &faults);
                        fallbacks += counters.completed;
                        if schedule == Schedule::InOrder && name == "none" {
                            // Each block but the first visits its predecessor
                            // only, which has posted inclusive values.
                            let expected = LookBackCounters {
                                visits: blocks as u64 - 1,
                                ..LookBackCounters::default()
                            };
                            assert_eq!(counters, expected, "{what}");
                        }
                        if schedule == Schedule::Reverse && blocks > 1 {
                            assert!(counters.completed > 0, "{what}: no fallback");
                        }
                    }
                }
            }
        }
    }
    assert!(fallbacks > 0);
}

/// A fallback counts exactly the block's row of the first version's
/// count table.
#[test]
fn block_counts_match_count_table() {
    for (block_size, count) in [(1, 5), (7, 50), (256, 1000), (1024, 5000)] {
        for digit in digits() {
            let src = random_keys(count, count as u64);
            let blocks = block_count(count, block_size);
            let mut table = vec![0u32; blocks * RADIX];
            model::count(&src, digit, block_size, &mut table);
            for b in 0..blocks {
                assert_eq!(
                    model::block_counts(&src, digit, block_size, b),
                    table[b * RADIX..][..RADIX],
                    "block {b} of {block_size}, {digit:?}"
                );
            }
        }
    }
}

/// Every pass's histogram from one read equals the column totals of
/// that pass's count table, and the digit starts are their exclusive
/// prefix.
#[test]
fn histograms_match_count_tables() {
    for lo in [0, 7, 28, 63] {
        let bits = SortedBits::new(lo).unwrap();
        let keys = random_keys(3000, u64::from(lo));
        let hist = model::histograms(&keys, bits);
        assert_eq!(hist.len(), bits.passes() as usize);
        for (p, digit) in bits.digits().enumerate() {
            let mut table = vec![0u32; RADIX];
            model::count(&keys, digit, keys.len(), &mut table);
            assert_eq!(hist[p][..], table[..], "lo {lo}, pass {p}");
            let starts = model::digit_starts(&hist[p]);
            let mut running = 0;
            for d in 0..RADIX {
                assert_eq!(starts[d], running);
                running += hist[p][d];
            }
            assert_eq!(running as usize, keys.len());
        }
    }
}

/// Whole sorts by the model equal the oracle under each schedule and
/// with faults.
#[test]
fn sort_matches_reference() {
    for (count, block_size) in [(0, 4), (1, 4), (37, 4), (600, 32), (2000, 256)] {
        for lo in [0, 1, 28, 56, 63] {
            let bits = SortedBits::new(lo).unwrap();
            let keys = random_keys(count, (count as u64) << 8 ^ u64::from(lo));
            let mut expected = keys.clone();
            sort_reference(&mut expected, lo);
            let blocks = block_count(count, block_size);
            for (name, faults) in fault_sets(blocks, u64::from(lo)) {
                for schedule in [Schedule::InOrder, Schedule::Random(7)] {
                    let mut a = keys.clone();
                    let mut b = vec![0u64; count];
                    let (result, counters) = model::lookback_sort(
                        &mut a, &mut b, count, bits, block_size, 2, &faults, schedule,
                    );
                    assert_eq!(result, bits.result_buffer());
                    let out = match result {
                        spinext_sort::ResultBuffer::A => &a,
                        spinext_sort::ResultBuffer::B => &b,
                    };
                    let what =
                        format!("count {count}, block {block_size}, lo {lo}, {name}, {schedule:?}");
                    assert!(*out == expected, "{what}");
                    assert_eq!(counters.mismatches, 0, "{what}");
                    assert!(
                        counters.insertions
                            >= u64::from(bits.passes()) * unposted_not_last(&faults),
                        "{what}: {counters:?}"
                    );
                }
            }
        }
    }
}

/// A block that posts some words and not others: the readers use the
/// posted ones and fall back for the rest. With digit 0 the only word
/// posted, a reader that took the block's post as complete once one of
/// its words is posted would read the others as zero.
#[test]
fn partial_posts_are_not_used_as_complete() {
    let block_size = 64;
    let count = block_size * 12;
    let digit = SortedBits::new(0).unwrap().digit(0);
    // Keys with only digits 0 and 1, so that every block has keys with a
    // digit other than 0.
    let src: Vec<u64> = random_keys(count, 3)
        .into_iter()
        .map(|k| (k & !0xff) | (k & 1))
        .collect();
    let blocks = block_count(count, block_size);
    let faults: Vec<u32> = (0..blocks)
        .map(|b| if b % 2 == 0 { FAULT_DIGIT0_ONLY } else { 0 })
        .collect();
    let mut expected = vec![0u64; count];
    first_version_pass(&src, digit, block_size, &mut expected);
    let hist = model::histograms(&src, SortedBits::new(0).unwrap());
    let starts = model::digit_starts(&hist[0]);
    for seed in 0..20 {
        for rereads in [0, 3] {
            let pass = LookBackPass {
                src: &src,
                digit,
                block_size,
                starts: &starts,
                rereads,
                faults: &faults,
            };
            let mut dst = vec![0u64; count];
            let (status, counters) = model::lookback_pass(&pass, &mut dst, Schedule::Random(seed));
            assert!(dst == expected, "seed {seed}, rereads {rereads}");
            // Every partly posted block but the last ends with its digit 1
            // word posted by a fallback.
            for b in (0..blocks - 1).step_by(2) {
                assert_eq!(status[b * RADIX] & !model::COUNT_MASK, INCLUSIVE);
                assert_eq!(status[b * RADIX + 1] & !model::COUNT_MASK, AGGREGATE);
            }
            check_counters("partial", &counters, rereads, &faults);
        }
    }
}

/// A post whose count differs from a fallback's is counted as a
/// mismatch. Block 1 posts its count plus one (`FAULT_POST_PLUS_ONE`);
/// under the reverse schedule with a re-read limit of zero the last block
/// runs first, finds block 1 not posted and posts block 1's true counts
/// as a fallback, so block 1's own post then replaces a word holding a
/// different count for every digit: exactly 256 mismatches in the pass.
/// The output is still the first version's, since every reader of block
/// 1's words read the fallback's counts. This pins the post-site
/// increment; `a_fallback_that_differs_from_a_post_is_a_mismatch` pins
/// the fallback site. Mutation checked: deleting the `mismatches += 1`
/// in `Phase::PostAggregate` in `src/model.rs` (the post site) alone
/// fails this test.
#[test]
fn a_post_that_differs_from_a_fallback_is_a_mismatch() {
    for (block_size, count) in [(7, 7 * 3), (64, 64 * 5 + 9), (256, 256 * 4)] {
        for digit in digits() {
            let what = format!("block {block_size}, count {count}, {digit:?}");
            let src = random_keys(count, 0x706c_7573 ^ count as u64);
            let blocks = block_count(count, block_size);
            let mut faults = vec![0u32; blocks];
            faults[1] = FAULT_POST_PLUS_ONE;
            let mut expected = vec![0u64; count];
            first_version_pass(&src, digit, block_size, &mut expected);
            let hist = model::histograms(&src, SortedBits::new(digit.shift).unwrap());
            let starts = model::digit_starts(&hist[0]);
            let pass = LookBackPass {
                src: &src,
                digit,
                block_size,
                starts: &starts,
                rereads: 0,
                faults: &faults,
            };
            let mut dst = vec![0u64; count];
            let (_, c) = model::lookback_pass(&pass, &mut dst, Schedule::Reverse);
            assert_eq!(c.mismatches, RADIX as u64, "{what}: {c:?}");
            assert!(c.found_posted > 0, "{what}: {c:?}");
            assert!(dst == expected, "{what}: output differs");
        }
    }
}

/// A fallback whose count differs from a post already made is counted as
/// a mismatch at the fallback's post. Block 1 posts its count plus one
/// (`FAULT_POST_PLUS_ONE`); with a re-read limit of zero, a seeded random
/// schedule is searched for one in which a later block finds some of
/// block 1's words not posted, block 1 then posts them, and the later
/// block's fallback posts the true counts over them. In such a schedule
/// no block's own post finds a word already posted (`found_posted` is
/// zero), so every mismatch counted was counted at a fallback's post.
/// The search is deterministic, so the seed it finds is fixed. Mutation
/// checked: deleting the `mismatches += 1` in `Phase::FallbackPost` in
/// `src/model.rs` (the fallback site) alone fails this test.
#[test]
fn a_fallback_that_differs_from_a_post_is_a_mismatch() {
    let (block_size, count) = (7, 7 * 3);
    let digit = SortedBits::new(0).unwrap().digit(0);
    let src = random_keys(count, 0x6661_6c6c);
    let blocks = block_count(count, block_size);
    let mut faults = vec![0u32; blocks];
    faults[1] = FAULT_POST_PLUS_ONE;
    let hist = model::histograms(&src, SortedBits::new(0).unwrap());
    let starts = model::digit_starts(&hist[0]);
    let pass = LookBackPass {
        src: &src,
        digit,
        block_size,
        starts: &starts,
        rereads: 0,
        faults: &faults,
    };
    let found = (0..10_000u64).find_map(|seed| {
        let mut dst = vec![0u64; count];
        let (_, c) = model::lookback_pass(&pass, &mut dst, Schedule::Random(seed));
        (c.found_posted == 0 && c.mismatches > 0).then_some((seed, c))
    });
    let Some((seed, c)) = found else {
        panic!("no seed below 10000 gives a mismatch at a fallback's post");
    };
    println!("seed {seed}: {c:?}");
    assert!(c.started > 0 && c.completed > 0, "seed {seed}: {c:?}");
}

/// `LookBackCounters::add` adds every field: two values with distinct
/// non-zero fields sum field by field. Mutation checked: deleting
/// `self.delays += other.delays` in `src/model.rs` fails this test.
#[test]
fn counters_add_sums_every_field() {
    let a = LookBackCounters {
        started: 1,
        completed: 2,
        insertions: 3,
        found_posted: 4,
        mismatches: 5,
        rereads: 6,
        exhausted: 7,
        waits: 8,
        visits: 9,
        delays: 10,
    };
    let b = LookBackCounters {
        started: 100,
        completed: 200,
        insertions: 300,
        found_posted: 400,
        mismatches: 500,
        rereads: 600,
        exhausted: 700,
        waits: 800,
        visits: 900,
        delays: 1000,
    };
    let mut sum = a;
    sum.add(&b);
    assert_eq!(
        sum,
        LookBackCounters {
            started: 101,
            completed: 202,
            insertions: 303,
            found_posted: 404,
            mismatches: 505,
            rereads: 606,
            exhausted: 707,
            waits: 808,
            visits: 909,
            delays: 1010,
        }
    );
}
