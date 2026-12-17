// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rasterize kernels' loops whose lengths an earlier kernel writes,
//! each bounded by a clamp to a bound the CPU wrote (design/006,
//! "Protecting the machine"), as cases of the GPU harness (`harness`,
//! described in `gpu.rs`): each in a child process under API and shader
//! validation, killed at its timeout, run only when
//! `SPINEXT_REQUIRE_METAL=1` is set (D-21) and otherwise printing a skip
//! line and passing.
//!
//! Each case runs one kernel alone through the `run_loop_kernel` hook,
//! on buffers sized as production sizes them for a small bound, with a
//! word an earlier kernel would write (a count of the counts buffer, a
//! run start, an entry's row, a merge key's index) given a wrong value
//! by the CPU. Every input word lies inside its buffer; only its value is
//! wrong. Each case asserts that the command buffer completed, that
//! validation reported nothing (the harness fails the case on any
//! validation message) and the words the clamped kernel writes.
//!
//! A clamp cannot be checked by removing it: without it the wrong input
//! is the unbounded loop or the access past a buffer the clamp prevents.
//! Each case's comment says, as checked by reading, what the input would
//! do without its clamp.

mod harness;

use std::env;
use std::time::Duration;

use harness::{CASE_VAR, SMALL, run_in_child};

/// One kernel dispatch on buffers of at most 2048 words: under 10 s in
/// debug under shader validation, renderer creation included, with a
/// wide margin.
const TIMEOUT: Duration = SMALL;

/// The child: runs the case its environment names, or nothing.
#[test]
fn child() {
    let Ok(case) = env::var(CASE_VAR) else {
        return;
    };
    #[cfg(target_os = "macos")]
    cases::run(&case);
    #[cfg(not(target_os = "macos"))]
    panic!("GPU case {case} in a child on a host without Metal");
}

/// `raster_run_sums()` with 64 piece keys, `rc[RC_KEYS]` 64,
/// `rc[RC_RUNS]` 2 and `run_start` `[0, 0xFFFF_FFF0]`: run 0 sums all 64
/// keys and run 1 is empty, (0, 0) and not kept.
///
/// Clamp checked by reading: run 0's end is `run_start[1]` clamped to
/// the key count, 64. Run 1 is empty by its loop's condition, its start
/// past its end, so the case decides only run 0's end clamp. Without
/// that clamp run 0 would loop from 0 to 0xFFFF_FFF0, reading `keys`
/// past its 64 keys.
#[test]
fn run_sums_clamp_a_run_start_past_the_keys() {
    run_in_child("bounded_loops/run_sums_run_start", TIMEOUT);
}

/// `raster_run_sums()` with 64 piece keys, `rc[RC_KEYS]` `u32::MAX` and
/// one run starting at 0: the run sums the 64 keys.
///
/// Clamp checked by reading: the key count is `rc[RC_KEYS]` clamped to
/// `keys_cap`, 64, and the last run ends there. Without the clamp the run
/// would loop to `u32::MAX`, reading `keys` past its 64 keys.
#[test]
fn run_sums_clamp_the_key_count() {
    run_in_child("bounded_loops/run_sums_key_count", TIMEOUT);
}

/// `raster_run_sums()` with `from_values`, 64 partial sums and a run of
/// two merge keys, one indexing value 5 and one indexing value 1000: the
/// run sums value 5 and the last value, 63.
///
/// Clamp checked by reading: a merge key's index is clamped to
/// `values_cap - 1`, 63. Without the clamp the second key would read
/// value 1000 of a buffer of 64.
#[test]
fn run_sums_clamp_a_merge_keys_index() {
    run_in_child("bounded_loops/run_sums_value_index", TIMEOUT);
}

/// `raster_rows()` with two entries whose rows descend (`entry_rows`
/// `[7, 3]`) and a row table of 4 row starts: the kernel completes and
/// writes the row starts `[0, 1, 1, 1]`, none at or past 4.
///
/// Clamp checked by reading: the second entry's count of row starts,
/// `row - above` = 3 − 7 as a `uint`, 2^32 − 4, is clamped to the row
/// starts left from its first, 4 − 1 = 3. Without the clamp its loop
/// would run about 2^32 steps (the write guard keeping each store inside
/// the table, but not the loop's length).
#[test]
fn rows_clamp_the_row_start_count() {
    run_in_child("bounded_loops/rows_row_starts", TIMEOUT);
}

/// `raster_rows()` with `rc[RC_ENTRIES]` `u32::MAX` and 64 entries on
/// one row: the running cover sums cover exactly the 64 entries, and the
/// raster is marked open.
///
/// Clamp checked by reading: the entry count is `rc[RC_ENTRIES]` clamped
/// to `keys_cap`, 64, so threads from 64 return and the first entry's
/// walk stops at 64. Without the clamp those threads would read
/// `entry_rows` past its 64 words, and the walk would read `entry_rows`
/// and `entries` past theirs.
#[test]
fn rows_clamp_the_entry_count() {
    run_in_child("bounded_loops/rows_prefix", TIMEOUT);
}

/// `batch_prefix()` with `rc[RC_ENTRIES]` `u32::MAX` and 64 entries of
/// one fill and one row: the running cover sums cover exactly the 64
/// entries (`pieces_cap`), and the fill is marked open.
///
/// Clamp checked by reading: the entry count is `rc[RC_ENTRIES]` clamped
/// to `pieces_cap`, 64. Without the clamp threads from 64 would read
/// `entry_fill` past its 64 words, and the first entry's walk would read
/// `entry_fill`, `entry_row` and `entries` past theirs.
#[test]
fn batch_prefix_clamps_the_entry_count() {
    run_in_child("bounded_loops/batch_prefix", TIMEOUT);
}

/// The scan of 2048 values, each 1, with its length word `u32::MAX`, and
/// again with it 2^31, and `cap` 2048: the positions are 0 to 2047 and
/// the total written is 2048.
///
/// Clamp checked by reading: each of the three kernels clamps the length
/// to `cap`, 2048, so `raster_scan_sums()` scans 2 block sums, the
/// `sums` buffer's length. Without the clamp a length of 2^31 would make
/// `raster_scan_sums()` read and write about 2^21 block sums of a buffer
/// of 2, and a length of `u32::MAX` would wrap its block count to 0 and
/// leave the total and positions wrong.
#[test]
fn scan_clamps_its_length() {
    run_in_child("bounded_loops/scan", TIMEOUT);
}

/// The scan of 2000 values, each 1, at bound 2000 (`cap` 2000, two
/// blocks, the second partial), with its length word `u32::MAX`: the
/// positions are 0 to 1999 and the total written is 2000.
///
/// Clamp checked by reading: `raster_scan_reduce()` and
/// `raster_scan_blocks()` clamp the length to `cap`, 2000, so the second
/// block reads and writes only its first 976 values. Without the reduce's
/// or the blocks kernel's clamp the second block would read `values` 2000
/// to 2047, past its 2000 words, and the blocks kernel would write
/// `positions` there.
#[test]
fn scan_clamps_its_length_in_a_partial_block() {
    run_in_child("bounded_loops/scan_partial", TIMEOUT);
}

/// `raster_run_sums()` with the 64 keys of one pixel, each its own run
/// (`run_start` 0 to 63), `rc[RC_KEYS]` 64 and `rc[RC_RUNS]` `u32::MAX`:
/// run `i` sums key `i`'s cover and area, and is kept exactly when that
/// sum is not (0, 0).
///
/// Clamp checked by reading: the run count is `rc[RC_RUNS]` clamped to
/// `keys_cap`, 64, so threads from 64 return. Without the clamp threads
/// 64 to 255 of the dispatch would read `run_start` and write `run_sums`
/// and `keep` past their 64 words.
///
/// Mutation checked: `uint runs = min(rc[RC_RUNS], p.keys_cap - 1u);` in
/// `raster_run_sums()` makes this case fail: run 62, then the last,
/// sums keys 62 and 63, and run 63 is not summed or kept.
#[test]
fn run_sums_clamp_the_run_count() {
    run_in_child("bounded_loops/run_sums_run_count", TIMEOUT);
}

/// `raster_rows()` with `entry_rows` `[0, 9, 3]`, three entries of covers
/// 1, 2 and -1, `rc[RC_ENTRIES]` 3 and a row table of 4 row starts: the
/// row starts are `[0, 1, 1, 1]`, and each entry's prefix is its own
/// cover, each alone on its row.
///
/// Clamp checked by reading: the third entry's first row start, `first`,
/// is 10, past `rows_cap`, 4; its count of row starts is clamped to
/// `rows_cap - min(first, rows_cap)`, 0. Without the inner `min` that
/// count would be the lesser of `row - above` = 3 − 9 and
/// `rows_cap - first` = 4 − 10, each 2^32 − 6 as a `uint`, and the loop
/// would run about 2^32 steps (the write guard keeping each store inside
/// the table, but not the loop's length).
#[test]
fn rows_clamp_a_first_row_start_past_the_table() {
    run_in_child("bounded_loops/rows_first_past", TIMEOUT);
}

#[cfg(target_os = "macos")]
mod cases {
    use spinext_core::layout::{
        Entry, PIECE_AREA_BIAS, PIECE_COVER_BIAS, PIECE_KEY, PIECE_SORT_LO, PIECE_XY_BIAS,
    };
    use spinext_metal::metal::MTLCreateSystemDefaultDevice;
    use spinext_metal::msl::{FILL_WORDS, RC_ENTRIES, RC_KEYS, RC_OPEN, RC_RUNS, RC_WORDS};
    use spinext_metal::renderer::MetalRenderer;
    use spinext_metal::renderer::testing::{Hooks, LoopKernel, LoopOutput};

    use super::harness::{COMMAND_BUFFER_ERROR, NO_DEVICE, PASSED};

    /// The key bound of every case but the scan's.
    const BOUND: usize = 64;

    pub fn run(case: &str) {
        if MTLCreateSystemDefaultDevice().is_none() {
            println!("{NO_DEVICE}");
            return;
        }
        let mut r = MetalRenderer::new().expect("a Metal device");
        let mut go = |kernel: &LoopKernel, bound: usize, rc: [u32; RC_WORDS]| {
            let out = r.run_loop_kernel(kernel, bound, rc);
            if let Err(e) = &out.completed {
                println!("{COMMAND_BUFFER_ERROR}: {case}: {e}");
            }
            assert!(
                out.completed.is_ok(),
                "{case}: the command buffer completed"
            );
            out
        };
        match case {
            "bounded_loops/run_sums_run_start" => run_sums_run_start(&mut go),
            "bounded_loops/run_sums_key_count" => run_sums_key_count(&mut go),
            "bounded_loops/run_sums_value_index" => run_sums_value_index(&mut go),
            "bounded_loops/rows_row_starts" => rows_row_starts(&mut go),
            "bounded_loops/rows_prefix" => rows_prefix(&mut go),
            "bounded_loops/batch_prefix" => batch_prefix(&mut go),
            "bounded_loops/scan" => scan(&mut go),
            "bounded_loops/scan_partial" => scan_partial(&mut go),
            "bounded_loops/run_sums_run_count" => run_sums_run_count(&mut go),
            "bounded_loops/rows_first_past" => rows_first_past(&mut go),
            _ => panic!("unknown GPU case {case}"),
        }
        println!("{PASSED}: {case}");
    }

    type Go<'a> = dyn FnMut(&LoopKernel, usize, [u32; RC_WORDS]) -> LoopOutput + 'a;

    /// A counts buffer of zeros but for `words`.
    fn counts(words: &[(u32, u32)]) -> [u32; RC_WORDS] {
        let mut rc = [0u32; RC_WORDS];
        for &(word, value) in words {
            rc[word as usize] = value;
        }
        rc
    }

    /// A piece key of pixel (3, 4) with `cover` and `area`.
    fn piece(cover: i32, area: i32) -> u64 {
        let f = |name| PIECE_KEY.field(name);
        f("px").put(u64::from(3 + PIECE_XY_BIAS))
            | f("py").put(u64::from(4 + PIECE_XY_BIAS))
            | f("cover").put((cover + PIECE_COVER_BIAS as i32) as u64)
            | f("area").put((area + PIECE_AREA_BIAS as i32) as u64)
    }

    /// 64 piece keys of one pixel and their summed cover and area.
    fn pieces() -> (Vec<u64>, [i32; 2]) {
        let mut sum = [0, 0];
        let keys = (0..BOUND as i32)
            .map(|i| {
                let (cover, area) = (i % 5 - 1, i - 20);
                sum[0] += cover;
                sum[1] += area;
                piece(cover, area)
            })
            .collect();
        (keys, sum)
    }

    /// Run `run`'s cover and area in a run sums output.
    fn run_sum(out: &LoopOutput, run: usize) -> [i32; 2] {
        [out.words[2 * run] as i32, out.words[2 * run + 1] as i32]
    }

    fn run_sums_run_start(go: &mut Go<'_>) {
        let (keys, sum) = pieces();
        assert_ne!(sum, [0, 0], "the keys sum to a kept run");
        let kernel = LoopKernel::RunSums {
            keys,
            run_start: vec![0, 0xFFFF_FFF0],
            values: None,
        };
        let out = go(&kernel, BOUND, counts(&[(RC_KEYS, 64), (RC_RUNS, 2)]));
        assert_eq!(run_sum(&out, 0), sum, "run 0 sums every key");
        assert_eq!(run_sum(&out, 1), [0, 0], "run 1 is empty");
        assert_eq!(&out.keep[..2], &[1, 0], "run 0 kept, run 1 not");
    }

    fn run_sums_key_count(go: &mut Go<'_>) {
        let (keys, sum) = pieces();
        let kernel = LoopKernel::RunSums {
            keys,
            run_start: vec![0],
            values: None,
        };
        let out = go(&kernel, BOUND, counts(&[(RC_KEYS, u32::MAX), (RC_RUNS, 1)]));
        assert_eq!(run_sum(&out, 0), sum, "the run sums the 64 keys");
        assert_eq!(out.keep[0], 1, "the run is kept");
    }

    fn run_sums_value_index(go: &mut Go<'_>) {
        let values: Vec<[i32; 2]> = (0..BOUND as i32).map(|i| [i + 1, 3 * i - 7]).collect();
        let pixel = piece(0, 0) & !((1u64 << PIECE_SORT_LO) - 1);
        let kernel = LoopKernel::RunSums {
            keys: vec![pixel | 5, pixel | 1000],
            run_start: vec![0],
            values: Some(values.clone()),
        };
        let out = go(&kernel, BOUND, counts(&[(RC_KEYS, 2), (RC_RUNS, 1)]));
        let want = [values[5][0] + values[63][0], values[5][1] + values[63][1]];
        assert_eq!(run_sum(&out, 0), want, "value 5 and the last value");
    }

    fn rows_row_starts(go: &mut Go<'_>) {
        let entry = |cover| Entry {
            cover,
            ..Entry::default()
        };
        let kernel = LoopKernel::Rows {
            entry_rows: vec![7, 3],
            entries: vec![entry(1), entry(-1)],
            rows_cap: 4,
        };
        let out = go(&kernel, BOUND, counts(&[(RC_ENTRIES, 2)]));
        assert_eq!(out.words, vec![0, 1, 1, 1], "the row starts below 4");
        assert_eq!(out.entries[0].prefix, 1, "entry 0's row sum");
        assert_eq!(out.entries[1].prefix, -1, "entry 1's row sum");
    }

    fn rows_prefix(go: &mut Go<'_>) {
        let covers: Vec<i32> = (0..BOUND as i32).map(|i| i % 3 - 1 + i % 2).collect();
        let entries = covers
            .iter()
            .enumerate()
            .map(|(i, &cover)| Entry {
                i: i as i32,
                cover,
                ..Entry::default()
            })
            .collect();
        let kernel = LoopKernel::Rows {
            entry_rows: vec![5; BOUND],
            entries,
            rows_cap: 4,
        };
        let out = go(&kernel, BOUND, counts(&[(RC_ENTRIES, u32::MAX)]));
        let mut prefix = 0;
        for (e, &cover) in out.entries.iter().zip(&covers) {
            prefix += cover;
            assert_eq!(e.prefix, prefix, "entry {}'s running sum", e.i);
        }
        assert_ne!(prefix, 0, "the row does not sum to zero");
        assert_eq!(out.rc[RC_OPEN as usize], 1, "the raster is open");
        // The hook's row table starts zeroed, so this checks only that no
        // row start but the first was written.
        assert_eq!(
            out.words,
            vec![0, 0, 0, 0],
            "no row start but the first written"
        );
    }

    fn batch_prefix(go: &mut Go<'_>) {
        let covers: Vec<i32> = (0..BOUND as i32).map(|i| 2 - i % 4).collect();
        let entries = covers
            .iter()
            .map(|&cover| Entry {
                cover,
                ..Entry::default()
            })
            .collect();
        let kernel = LoopKernel::BatchPrefix {
            entry_fill: vec![0; BOUND],
            entry_row: vec![0; BOUND],
            entries,
        };
        let out = go(&kernel, BOUND, counts(&[(RC_ENTRIES, u32::MAX)]));
        let mut prefix = 0;
        for (i, (e, &cover)) in out.entries.iter().zip(&covers).enumerate() {
            prefix += cover;
            assert_eq!(e.prefix, prefix, "entry {i}'s running sum");
        }
        assert_ne!(prefix, 0, "the row does not sum to zero");
        assert_eq!(out.words[2], 1, "the fill is open");
        assert!(
            out.words[FILL_WORDS..].iter().all(|&w| w == 0),
            "no other fill's scratch written"
        );
    }

    fn scan(go: &mut Go<'_>) {
        const VALUES: usize = 2048;
        for len in [u32::MAX, 1 << 31] {
            let kernel = LoopKernel::Scan {
                values: vec![1; VALUES],
                len_word: RC_KEYS,
                total_word: RC_RUNS,
            };
            let out = go(&kernel, VALUES, counts(&[(RC_KEYS, len)]));
            let want: Vec<u32> = (0..VALUES as u32).collect();
            assert_eq!(out.words, want, "positions with length {len:#x}");
            assert_eq!(out.rc[RC_RUNS as usize], 2048, "total with length {len:#x}");
        }
    }

    fn scan_partial(go: &mut Go<'_>) {
        const VALUES: usize = 2000;
        let kernel = LoopKernel::Scan {
            values: vec![1; VALUES],
            len_word: RC_KEYS,
            total_word: RC_RUNS,
        };
        let out = go(&kernel, VALUES, counts(&[(RC_KEYS, u32::MAX)]));
        let want: Vec<u32> = (0..VALUES as u32).collect();
        assert_eq!(out.words, want, "positions 0 to 1999");
        assert_eq!(out.rc[RC_RUNS as usize], 2000, "the total");
    }

    fn run_sums_run_count(go: &mut Go<'_>) {
        let (keys, _) = pieces();
        let field = |key: u64, name, bias: i32| PIECE_KEY.field(name).get(key) as i32 - bias;
        let want: Vec<[i32; 2]> = keys
            .iter()
            .map(|&key| {
                [
                    field(key, "cover", PIECE_COVER_BIAS as i32),
                    field(key, "area", PIECE_AREA_BIAS as i32),
                ]
            })
            .collect();
        let kernel = LoopKernel::RunSums {
            keys,
            run_start: (0..BOUND as u32).collect(),
            values: None,
        };
        let out = go(
            &kernel,
            BOUND,
            counts(&[(RC_KEYS, BOUND as u32), (RC_RUNS, u32::MAX)]),
        );
        for (i, &sum) in want.iter().enumerate() {
            assert_eq!(run_sum(&out, i), sum, "run {i} sums key {i}");
            let kept = u32::from(sum != [0, 0]);
            assert_eq!(out.keep[i], kept, "run {i} kept exactly when not (0, 0)");
        }
    }

    fn rows_first_past(go: &mut Go<'_>) {
        let entry = |cover| Entry {
            cover,
            ..Entry::default()
        };
        let covers = [1, 2, -1];
        let kernel = LoopKernel::Rows {
            entry_rows: vec![0, 9, 3],
            entries: covers.iter().map(|&c| entry(c)).collect(),
            rows_cap: 4,
        };
        let out = go(&kernel, BOUND, counts(&[(RC_ENTRIES, 3)]));
        assert_eq!(out.words, vec![0, 1, 1, 1], "the row starts below 4");
        for (i, &cover) in covers.iter().enumerate() {
            assert_eq!(out.entries[i].prefix, cover, "entry {i} alone on its row");
        }
    }
}
