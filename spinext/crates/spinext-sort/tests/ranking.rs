// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The CPU model of the ranking scatter (`model::rank_block`,
//! `model::ranked_scatter`) against the stable rank computed directly
//! and against the first version's scatter.

use spinext_sort::model::{self, MAX_RANK_THREADS, SIMD_WIDTH, rank_block, rank_threads};
use spinext_sort::suite::Rng;
use spinext_sort::{Digit, RADIX, SortedBits};

/// Each key's number of earlier keys with the same digit.
fn stable_ranks(digits: &[usize]) -> Vec<u32> {
    let mut seen = [0u32; RADIX];
    digits
        .iter()
        .map(|&d| {
            seen[d] += 1;
            seen[d] - 1
        })
        .collect()
}

/// Blocks of digits below `2^width` that stress the ranking: all equal,
/// all distinct (as far as the width allows), two digits alternating,
/// runs, one key, and random, each at several lengths around the
/// threadgroup's and a SIMD-group's size.
fn adversarial(width: u32, threads: usize, seed: u64) -> Vec<(String, Vec<usize>)> {
    let values = 1usize << width;
    let mut rng = Rng::new(seed);
    let mut out = Vec::new();
    let lens = [
        1,
        2,
        SIMD_WIDTH - 1,
        SIMD_WIDTH,
        SIMD_WIDTH + 1,
        threads - 1,
        threads,
        threads + 1,
        3 * threads + 17,
    ];
    for n in lens {
        out.push((format!("all equal, {n}"), vec![values - 1; n]));
        out.push((
            format!("all distinct, {n}"),
            (0..n).map(|i| values - 1 - i % values).collect(),
        ));
        out.push((
            format!("two alternating, {n}"),
            (0..n)
                .map(|i| if i % 2 == 0 { 0 } else { values - 1 })
                .collect(),
        ));
        out.push((
            format!("runs of 5, {n}"),
            (0..n).map(|i| (i / 5) % values).collect(),
        ));
        out.push((
            format!("random, {n}"),
            (0..n).map(|_| rng.below(values as u64) as usize).collect(),
        ));
    }
    out
}

#[test]
fn rank_block_is_the_stable_rank() {
    for threads in [SIMD_WIDTH, 2 * SIMD_WIDTH, 96, MAX_RANK_THREADS] {
        for width in [1, 3, 8] {
            for (what, digits) in adversarial(width, threads, 0x7261_6e6b ^ threads as u64) {
                assert_eq!(
                    rank_block(&digits, width, threads),
                    stable_ranks(&digits),
                    "{threads} threads, width {width}: {what}"
                );
            }
        }
    }
}

#[test]
fn rank_threads_rounds_up_to_simd_groups_and_caps() {
    assert_eq!(rank_threads(1), SIMD_WIDTH);
    assert_eq!(rank_threads(7), SIMD_WIDTH);
    assert_eq!(rank_threads(32), 32);
    assert_eq!(rank_threads(33), 64);
    assert_eq!(rank_threads(256), 256);
    assert_eq!(rank_threads(1024), MAX_RANK_THREADS);
}

/// The ranking scatter writes what the first version's scatter writes,
/// from the same table, over whole buffers of several blocks.
#[test]
fn ranked_scatter_matches_scatter() {
    let digits: Vec<Digit> = [(0, 0), (1, 7), (29, 4), (63, 0)]
        .map(|(lo, pass)| SortedBits::new(lo).unwrap().digit(pass))
        .to_vec();
    for (block_size, count) in [
        (1, 40),
        (7, 50),
        (32, 100),
        (256, 1000),
        (1000, 3001),
        (1024, 5000),
    ] {
        for (k, &digit) in digits.iter().enumerate() {
            let mut rng = Rng::new(0x7363_6174 ^ ((block_size as u64) << 8) ^ k as u64);
            let src: Vec<u64> = (0..count).map(|_| rng.next_u64()).collect();
            let blocks = model::block_count(count, block_size);
            let mut table = vec![0u32; blocks * RADIX];
            model::count(&src, digit, block_size, &mut table);
            model::scan(&mut table, blocks);
            let mut expected = vec![0u64; count];
            model::scatter(&src, &mut expected, digit, block_size, &table);
            let before = table.clone();
            let mut actual = vec![0u64; count];
            model::ranked_scatter(&src, &mut actual, digit, block_size, &table);
            assert_eq!(actual, expected, "block size {block_size}, {digit:?}");
            assert_eq!(table, before, "block size {block_size}: the table changed");
        }
    }
}
