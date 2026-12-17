// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The sort stage alone on the GPU (`testing::run_sort`) against the
//! oracle, `spinext_sort::sort_reference(keys, KEY_SORT_LO)`, on keys
//! made to order differently from the scenes' keys of `gpu_render.rs`'s
//! `stage::sort`: an instance key before the clip key it ties with above
//! the slot bit, tile rows with their top bits set, pseudo-random keys
//! over every sorted bit with ties, and no keys at all.
//!
//! Each case runs as a case of the GPU harness (`harness`, described in
//! `gpu.rs`): in a child process, under API and shader validation,
//! killed at its timeout, run only when `SPINEXT_REQUIRE_METAL=1` is set
//! (D-21) and otherwise printing a skip line and passing.

mod harness;
mod stage_check;

use std::env;
use std::time::Duration;

use harness::{CASE_VAR, run_in_child};

/// A renderer (about 3 s in debug under shader validation) and a few
/// sorts of at most a few thousand keys, with a wide margin.
const SORT: Duration = Duration::from_secs(120);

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

/// Catches a sort whose lowest sorted bit is one too high, leaving the
/// slot bit (bit 21) unsorted: in several tiles and at several `k`, each
/// instance key comes before the clip key of equal tile and `k` in the
/// input, so only sorting on the slot bit puts the clip key first.
///
/// Mutation checked: with `KEY_SORT_LO + 1` passed to `sort_indirect` in
/// the renderer's sort stage, this case fails (and no other case here).
#[test]
fn slot_bit() {
    run_in_child("sort_stage/slot_bit", SORT);
}

/// Catches a result read from the other of the sort's two buffers: tile
/// rows of 1024 and above, mixed with low rows, set the top bits of the
/// key, so the last pass moves keys and the two buffers differ.
///
/// Mutation checked: with the renderer's sort stage returning the other
/// buffer than the one the sorter names, this case and `random` fail.
#[test]
fn high_rows() {
    run_in_child("sort_stage/high_rows", SORT);
}

/// Catches the wrong result buffer, and other faults on arbitrary keys
/// (not the slot bit: its ties are whole repeats of the sorted bits, and
/// two keys that differ only in the slot are rare here): pseudo-random
/// keys over all 43 sorted bits, record indices random, with deliberate
/// ties on the sorted bits that must keep their input order, at 1, 2,
/// 1023, 1024, 1025 and 4099 keys.
#[test]
fn random() {
    run_in_child("sort_stage/random", SORT);
}

/// Catches a sort that returns anything for no keys: the result is empty.
#[test]
fn empty() {
    run_in_child("sort_stage/empty", SORT);
}

#[cfg(target_os = "macos")]
mod cases {
    use objc2::rc::autoreleasepool;
    use spinext_core::layout::{KEY, KEY_SORT_LO, SLOT_CLIP, SLOT_INSTANCE};
    use spinext_metal::metal::MTLCreateSystemDefaultDevice;
    use spinext_metal::renderer::MetalRenderer;
    use spinext_metal::renderer::testing::{Hooks, Stages};
    use spinext_sort::sort_reference;

    use super::harness::{NO_DEVICE, PASSED};
    use super::stage_check::{assert_buffers_equal, sort_buffers};

    pub fn run(case: &str) {
        if MTLCreateSystemDefaultDevice().is_none() {
            println!("{NO_DEVICE}");
            return;
        }
        autoreleasepool(|_| {
            let mut r = MetalRenderer::with_stages(Stages::Sort).expect("a Metal device");
            match case {
                "sort_stage/slot_bit" => check(&mut r, "slot bit", &slot_bit_keys()),
                "sort_stage/high_rows" => check(&mut r, "high rows", &high_row_keys()),
                "sort_stage/random" => {
                    for (seed, n) in [1usize, 2, 1023, 1024, 1025, 4099].into_iter().enumerate() {
                        let keys = random_keys(seed as u64 + 1, n);
                        check(&mut r, &format!("random, {n} keys"), &keys);
                    }
                }
                "sort_stage/empty" => check(&mut r, "no keys", &[]),
                _ => panic!("unknown GPU case {case}"),
            }
        });
        println!("{PASSED}: {case}");
    }

    /// Sorts `keys` on the GPU and compares the result with the oracle's.
    fn check(r: &mut MetalRenderer, what: &str, keys: &[u64]) {
        let mut want = keys.to_vec();
        sort_reference(&mut want, KEY_SORT_LO);
        let got = r.run_sort(keys);
        assert_buffers_equal(what, &sort_buffers(&got), &sort_buffers(&want));
    }

    fn key(ty: u64, tx: u64, k: u64, slot: u32, record: u64) -> u64 {
        KEY.field("ty").put(ty)
            | KEY.field("tx").put(tx)
            | KEY.field("k").put(k)
            | KEY.field("slot").put(u64::from(slot))
            | KEY.field("record").put(record)
    }

    /// splitmix64: a fixed, seeded sequence.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            z ^ (z >> 31)
        }

        fn below(&mut self, n: u64) -> u64 {
            self.next() % n
        }
    }

    /// Pairs of keys equal on tile and `k`, the instance key first, over
    /// several tiles and `k`s in descending order so that the sort moves
    /// every pair; record indices count up through the input.
    fn slot_bit_keys() -> Vec<u64> {
        let mut keys = Vec::new();
        let mut record = 0;
        for (ty, tx) in [(7, 3), (2, 9), (2, 1), (0, 0)] {
            for k in [40, 17, 5, 0] {
                for slot in [SLOT_INSTANCE, SLOT_CLIP] {
                    keys.push(key(ty, tx, k, slot, record));
                    record += 1;
                }
            }
        }
        // The case depends on the slot bit: sorting from one bit higher
        // leaves every pair in the wrong order.
        let (mut low, mut high) = (keys.clone(), keys.clone());
        sort_reference(&mut low, KEY_SORT_LO);
        sort_reference(&mut high, KEY_SORT_LO + 1);
        assert_ne!(low, high, "the slot bit decides the order");
        keys
    }

    /// Keys of rows 0 to 2047 interleaved, the high rows first in the
    /// input, so that the top bits of the tile row decide the order.
    fn high_row_keys() -> Vec<u64> {
        let mut rng = Rng(0x5eed_0001);
        let rows = [2047, 1024, 3, 1500, 0, 1025, 1, 2000, 512, 1023];
        let mut keys = Vec::new();
        for (record, i) in (0..200u64).enumerate() {
            let ty = rows[(i as usize * 7) % rows.len()];
            let tx = rng.below(2048);
            let k = rng.below(1 << 20);
            let slot = rng.below(2) as u32;
            keys.push(key(ty, tx, k, slot, record as u64));
        }
        assert!(
            keys.iter().any(|&k| KEY.field("ty").get(k) >= 1024),
            "some row has its top bit set"
        );
        keys
    }

    /// `n` keys random on all 43 sorted bits and on the record index,
    /// about a quarter of them repeating an earlier key's sorted bits
    /// with a new record index.
    fn random_keys(seed: u64, n: usize) -> Vec<u64> {
        let mut rng = Rng(seed);
        let record_mask = (1u64 << KEY_SORT_LO) - 1;
        let mut keys: Vec<u64> = Vec::with_capacity(n);
        for _ in 0..n {
            let sorted = if !keys.is_empty() && rng.below(4) == 0 {
                keys[rng.below(keys.len() as u64) as usize] & !record_mask
            } else {
                rng.next() & !record_mask
            };
            keys.push(sorted | (rng.next() & record_mask));
        }
        keys
    }
}
