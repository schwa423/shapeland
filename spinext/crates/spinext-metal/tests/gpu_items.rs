// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Count and emit per item on the GPU (design/008), as cases of the GPU
//! harness (`harness`, described in `gpu.rs`): each in a child process
//! under API and shader validation, killed at its timeout, run only when
//! `SPINEXT_REQUIRE_METAL=1` is set (D-21) and otherwise printing a skip
//! line and passing.
//!
//! - Stage equality: a batch run on the GPU (`run_batch_items`) gives the
//!   model's item table and per-item counts, and the model's
//!   `rasterize_batch` byte for byte in every other buffer (the CPU's
//!   tables, the pieces after emit and after the sort, the pool), for the
//!   hand-made batches of `gpu_batch.rs`, for batches of long segments
//!   across 1280 × 800 (a full-height vertical edge, the full-surface
//!   diagonals, a full-width near-horizontal line, each both ways) and of
//!   segments through grid corners, and for the generated sequences and
//!   the multi-app scenes. No item's count exceeds 2·`ITEM_CELLS`.
//! - The flush log: a flush through the `Renderer` trait of each of those
//!   batches, and of the Glyph scene, counts the model's items, and its
//!   largest walk is the model's largest per-item count, at most
//!   2·`ITEM_CELLS`.
//! - Dispatches: a chain is still 20 dispatches, the same for 1, 40 and
//!   every fill of the Glyph scene and for the long batches.
//!
//! Timeouts are those of `gpu_batch.rs` for the same batches.

mod common;
mod harness;
mod stage_check;

use std::env;
use std::time::Duration;

use harness::{CASE_VAR, run_in_child};

const MIN: u64 = 60;

/// A few small or long batches.
const SMALL: Duration = Duration::from_secs(3 * MIN);
/// The Glyph scene's fills, a few flushes.
const GLYPHS: Duration = Duration::from_secs(10 * MIN);
/// Many batches of several hundred fills.
const MANY: Duration = Duration::from_secs(20 * MIN);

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

/// The hand-made batches: items, counts and every stage output equal the
/// model's.
#[test]
#[ignore = "e1"]
fn item_stage_hand_made_batches() {
    run_in_child("items/stage_hand", MANY);
}

/// Batches of long segments and of segments through grid corners.
#[test]
#[ignore = "e1"]
fn item_stage_long_batches() {
    run_in_child("items/stage_long", SMALL);
}

/// One batch per generated sequence.
#[test]
#[ignore = "e1"]
fn item_stage_generated_batches() {
    run_in_child("items/stage_generated", MANY);
}

/// One batch per multi-app scene, plain and rounded.
#[test]
#[ignore = "e1"]
fn item_stage_multiapp_batches() {
    run_in_child("items/stage_multiapp", MANY);
}

/// The flush log counts the model's items and its largest walk is the
/// model's largest per-item count, at most 2·`ITEM_CELLS`.
#[test]
#[ignore = "e1"]
fn flush_log_counts_items_and_bounds_the_walk() {
    run_in_child("items/flush_log", GLYPHS);
}

/// A chain is 20 dispatches whatever its fill count and segment lengths.
#[test]
#[ignore = "e1"]
fn dispatches_stay_20_per_chain() {
    run_in_child("items/dispatches", GLYPHS);
}

#[cfg(target_os = "macos")]
mod cases {
    use std::collections::BTreeMap;

    use objc2::rc::autoreleasepool;
    use spinext_core::layout::{ITEM_CELLS, Segment as LayoutSegment};
    use spinext_core::{PreparedFill, Renderer};
    use spinext_metal::metal::MTLCreateSystemDefaultDevice;
    use spinext_metal::model::batch::batch_tables;
    use spinext_metal::model::pool::PoolBuffers;
    use spinext_metal::model::rasterize;
    use spinext_metal::model::testing::{FillSegments, batch_items, item_counts, rasterize_batch};
    use spinext_metal::renderer::MetalRenderer;
    use spinext_testkit::generate::Sequence;

    use super::common::{generated_cases, multiapp_cases, rounded_multiapp_cases};
    use super::harness::{NO_DEVICE, PASSED};
    use super::stage_check::{
        assert_buffers_equal, batch_buffers, hand_fill_batches, item_buffers, long_fill_batches,
        pool_buffers,
    };

    /// A chain's dispatches, the sort's own excluded: batch_init, count,
    /// the scan and emit (6), then reduce's 14 around the sort.
    const CHAIN_DISPATCHES: u32 = 20;

    pub fn run(case: &str) {
        if MTLCreateSystemDefaultDevice().is_none() {
            println!("{NO_DEVICE}");
            return;
        }
        let name = case
            .strip_prefix("items/")
            .unwrap_or_else(|| panic!("GPU case {case}: not an items case"));
        autoreleasepool(|_| match name {
            "stage_hand" => stage_batches(&hand_fill_batches()),
            "stage_long" => stage_batches(&long_fill_batches()),
            "stage_generated" => stage_batches(&generated_batches()),
            "stage_multiapp" => stage_batches(&multiapp_batches()),
            "flush_log" => flush_log(),
            "dispatches" => dispatches(),
            _ => panic!("unknown GPU case {case}"),
        });
        println!("{PASSED}: {case}");
    }

    fn fresh() -> MetalRenderer {
        let r = MetalRenderer::new().expect("a Metal device");
        assert_eq!(r.queued_fills(), 0, "a fresh renderer queues nothing");
        r
    }

    // ------------------------------------------------------------ fills

    /// A fill's segments and rule as the model takes them.
    struct Queued {
        segments: Vec<LayoutSegment>,
        rule: u32,
    }

    fn queued(fills: &[PreparedFill]) -> Vec<Queued> {
        fills
            .iter()
            .map(|f| Queued {
                segments: rasterize::segments_of(f),
                rule: rasterize::rule_word(f.rule),
            })
            .collect()
    }

    /// The batch's fills with header slots 0, 1, 2 and so on, as a fresh
    /// renderer assigns them.
    fn in_slots(q: &[Queued]) -> Vec<FillSegments<'_>> {
        q.iter()
            .enumerate()
            .map(|(n, q)| FillSegments {
                segments: &q.segments,
                rule: q.rule,
                header: n as u32,
            })
            .collect()
    }

    /// Every distinct fill the frames of `sequence` use, prepared, in id
    /// order.
    fn fills_of(sequence: &Sequence) -> Vec<PreparedFill> {
        let mut out = BTreeMap::new();
        for scene in sequence.scenes() {
            for id in scene.frame.used_fills() {
                out.entry(id).or_insert_with(|| {
                    spinext_core::prepare(&scene.fills[&id])
                        .unwrap_or_else(|e| panic!("{id}: preparing: {e}"))
                });
            }
        }
        out.into_values().collect()
    }

    fn generated_batches() -> Vec<(String, Vec<PreparedFill>)> {
        generated_cases()
            .into_iter()
            .map(|case| (case.name, fills_of(&case.sequence)))
            .collect()
    }

    fn multiapp_batches() -> Vec<(String, Vec<PreparedFill>)> {
        multiapp_cases(None)
            .into_iter()
            .chain(rounded_multiapp_cases())
            .map(|case| (case.name, fills_of(&case.sequence)))
            .collect()
    }

    /// The Glyph scene: its name and every fill it uses.
    fn glyph_scene() -> (String, Vec<PreparedFill>) {
        let case = multiapp_cases(None).swap_remove(0);
        assert!(
            case.name.contains("Glyph"),
            "the first multi-app case is {}",
            case.name
        );
        let fills = fills_of(&case.sequence);
        assert!(fills.len() >= 250, "{}: {} fills", case.name, fills.len());
        (case.name, fills)
    }

    /// The model's item count and largest per-item count of a batch of
    /// `fills`.
    fn model_items(fills: &[PreparedFill]) -> (u32, u32) {
        let q = queued(fills);
        let fs = in_slots(&q);
        let batch = batch_tables(&fs);
        let items = batch_items(&batch.segments);
        let counts = item_counts(&batch);
        assert_eq!(counts.len(), items.len(), "the model's counts");
        (
            items.len() as u32,
            counts.iter().copied().max().unwrap_or(0),
        )
    }

    // ----------------------------------------------------- comparisons

    fn stage_batches(batches: &[(String, Vec<PreparedFill>)]) {
        let mut r = fresh();
        for (name, fills) in batches {
            let q = queued(fills);
            let fs = in_slots(&q);
            let batch = batch_tables(&fs);
            let want_items = batch_items(&batch.segments);
            let want_counts = item_counts(&batch);
            let mut want_pool = PoolBuffers::default();
            let want = rasterize_batch(&fs, &mut want_pool);
            let mut got_pool = PoolBuffers::default();
            let (got, items, counts) = r.run_batch_items(&fs, &mut got_pool);
            assert_buffers_equal(
                name,
                &item_buffers(&items, &counts),
                &item_buffers(&want_items, &want_counts),
            );
            if let Some(&most) = counts.iter().max() {
                assert!(most <= 2 * ITEM_CELLS, "{name}: an item of {most} pieces");
            }
            assert_eq!(got.batch.key, want.batch.key, "{name}: key widths");
            assert_eq!(
                got.batch.pieces_bound, want.batch.pieces_bound,
                "{name}: piece bound"
            );
            assert_eq!(
                got.batch.row_words, want.batch.row_words,
                "{name}: row words"
            );
            assert_buffers_equal(name, &batch_buffers(&got), &batch_buffers(&want));
            assert_buffers_equal(name, &pool_buffers(&got_pool), &pool_buffers(&want_pool));
        }
    }

    // ------------------------------------------------------ the flush log

    /// Flushes `fills` on a fresh renderer as one chain and checks the
    /// log's items and largest walk against the model; returns the
    /// chain's dispatches.
    #[track_caller]
    fn flush_one_chain(what: &str, fills: &[PreparedFill]) -> u32 {
        let (want_items, want_walk) = model_items(fills);
        let mut r = fresh();
        r.rasterize_all(fills)
            .unwrap_or_else(|e| panic!("{what}: rasterize_all: {e}"));
        r.flush();
        let log = r.flush_log();
        assert_eq!(log.chains, 1, "{what}: chains");
        assert_eq!(log.chunked_fills, 0, "{what}: chunked fills");
        assert_eq!(log.items, want_items, "{what}: items");
        assert_eq!(log.largest_walk, want_walk, "{what}: largest walk");
        assert!(
            log.largest_walk <= 2 * ITEM_CELLS,
            "{what}: a walk of {} pieces",
            log.largest_walk
        );
        log.dispatches
    }

    fn flush_log() {
        let mut batches = hand_fill_batches();
        batches.extend(long_fill_batches());
        let (name, fills) = glyph_scene();
        batches.push((name, fills));
        for (name, fills) in &batches {
            flush_one_chain(name, fills);
        }
    }

    fn dispatches() {
        let (name, fills) = glyph_scene();
        let mut seen = Vec::new();
        for n in [1, 40, fills.len()] {
            let what = format!("{name}, {n} fills");
            seen.push((what.clone(), flush_one_chain(&what, &fills[..n])));
        }
        for (what, fills) in long_fill_batches() {
            seen.push((what.clone(), flush_one_chain(&what, &fills)));
        }
        assert!(
            seen.iter().all(|(_, d)| *d == CHAIN_DISPATCHES),
            "dispatches per chain {seen:?}"
        );
    }
}
