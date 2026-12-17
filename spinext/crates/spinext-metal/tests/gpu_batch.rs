// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The deferred, batched rasterize on the GPU (design/007,
//! "Rasterize: deferred, batched, written into the pool", "Rules every
//! stage obeys"), as cases of the GPU harness (`harness`, described in
//! `gpu.rs`): each in a child process under API and shader validation,
//! killed at its timeout, run only when `SPINEXT_REQUIRE_METAL=1` is set
//! (D-21) and otherwise printing a skip line and passing.
//!
//! - Stage equality: a batch run on the GPU (`run_batch`) gives the
//!   model's `rasterize_batch` byte for byte in every buffer (the CPU's
//!   tables, the pieces after emit and after the sort, the pool's
//!   entries, row words, headers and state), for batches of hand-made
//!   fills, of the generated sequences and of the multi-app scenes; a
//!   batch appended to a non-empty pool; two batches against one.
//! - Deferred behaviour through the `Renderer` trait: ids are valid at
//!   once, a render straight after queueing gives `cpu`'s pixels, a
//!   queued fill's `raster_value` is `cpu`'s, a fill released while
//!   queued is rejected as `cpu` rejects it, invalid fills are refused at
//!   the call with `cpu`'s errors and queue nothing, and rasterizing
//!   between renders gives `cpu`'s frames.
//! - Counts: the Glyph scene's fills flush as one chain in one command
//!   buffer, with dispatches independent of the fill count, ⌈sorted bits
//!   / 8⌉ sort passes and nothing read back; a second flush of the same
//!   size creates no buffer.
//! - Cuts and chunks: at a small forced piece capacity a flush is cut
//!   into several chains in one command buffer and leaves the pool the
//!   uncut flush leaves; at a small forced key width limit a flush is
//!   cut on the widths too; a fill over the capacity is chunked and has
//!   `cpu`'s value.
//! - Pool growth and compaction: growth keeps earlier values, also when
//!   it runs on the CPU's estimate of the pool's ends; a forced
//!   compaction and one triggered by the threshold (holes exceed the
//!   live size) keep every live value and render as `cpu` does.
//!
//! A fresh renderer gives header slots 0, 1, 2 and so on in queue order
//! (the hooks' module, `batch_hooks.rs`, says so), so its pool is
//! compared with the model's run on the same slots.
//!
//! Timeouts assume, in debug under shader validation, at most 3 s to
//! make a renderer and 0.1 s per GPU call, as `gpu_render.rs` does, and
//! are about 1.5 times that estimate or more.

mod common;
mod harness;
mod stage_check;

use std::env;
use std::time::Duration;

use harness::{CASE_VAR, run_in_child};

const MIN: u64 = 60;

/// A few fills, a few renderers.
const SMALL: Duration = Duration::from_secs(3 * MIN);
/// The Glyph scene's fills, a few flushes and value read-backs.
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

// ------------------------------------------------------ stage equality

/// Hand-made batches: each small fill alone, the huge fill, pairs, the
/// same fill twice, all together, 330 small fills and the huge one.
#[test]
fn stage_hand_made_batches() {
    run_in_child("batch/stage_hand", MANY);
}

/// One batch per generated sequence, of every fill it uses.
#[test]
fn stage_generated_batches() {
    run_in_child("batch/stage_generated", MANY);
}

/// One batch per multi-app scene, plain and rounded: several hundred
/// fills each.
#[test]
fn stage_multiapp_batches() {
    run_in_child("batch/stage_multiapp", MANY);
}

/// A batch appended to a pool that holds an earlier batch, with header
/// slots out of order and one past a gap.
#[test]
fn stage_batch_appended_to_a_non_empty_pool() {
    run_in_child("batch/stage_appended", MANY);
}

/// Two batches on the GPU leave the pool one batch of both leaves in the
/// model.
#[test]
fn stage_two_batches_against_one() {
    run_in_child("batch/stage_two", MANY);
}

// ------------------------------------------------- deferred behaviour

/// Ids from `rasterize_all` are valid at once; the render that follows,
/// with no flush, gives `cpu`'s pixels and empties the queue.
#[test]
fn render_straight_after_queueing() {
    run_in_child("batch/render_unflushed", GLYPHS);
}

/// `raster_value` of a queued fill is `cpu`'s, and flushes the queue.
#[test]
fn raster_value_of_a_queued_fill() {
    run_in_child("batch/value_queued", GLYPHS);
}

/// A fill released while queued is rejected as `cpu` rejects a released
/// raster, by `raster_value`, `release` and `render`; the others render
/// as on `cpu`.
#[test]
fn fill_released_while_queued() {
    run_in_child("batch/release_queued", SMALL);
}

/// Invalid fills are refused at the call with `cpu`'s errors and queue
/// nothing.
#[test]
fn invalid_fills_queue_nothing() {
    run_in_child("batch/invalid", SMALL);
}

/// Rasterize, render, rasterize more, render again: sequences played
/// beside `cpu` with rasters retained, the queue empty after each render.
#[test]
fn rasterize_between_renders() {
    run_in_child("batch/between_renders", MANY);
}

// ------------------------------- reads after a frame carrying a batch

/// On the Glyph multi-app scene at 1280 × 800 and on a generated
/// sequence's first scene: `rasterize_all` of its fills, then
/// `render_in_place` of the scene, its token not waited for, then at once
/// `raster_value` of every new fill is `cpu`'s. The frame's command
/// buffer holds the batch, so the read waits for it.
#[test]
fn raster_value_straight_after_a_frame_carrying_a_batch() {
    run_in_child("batch/after_frame_values", GLYPHS);
}

/// As [`raster_value_straight_after_a_frame_carrying_a_batch`], then at
/// once `release` of every third new fill, `rasterize_all` of those
/// fills again, another `render_in_place` of the scene and its wait: the
/// pixels are `cpu`'s and every live raster's value is `cpu`'s.
#[test]
fn release_and_rasterize_straight_after_a_frame_carrying_a_batch() {
    run_in_child("batch/after_frame_release", GLYPHS);
}

/// As [`raster_value_straight_after_a_frame_carrying_a_batch`], then at
/// once the `flush` hook (nothing queued): the pool read back equals the
/// model's after the batch.
#[test]
fn flush_straight_after_a_frame_carrying_a_batch() {
    run_in_child("batch/after_frame_flush", GLYPHS);
}

/// `rasterize_all` of 200 rectangles, then `render_in_place` of a frame
/// of them with an empty damage argument, its token not waited for, then
/// at once `raster_value` of each is `cpu`'s. The frame draws no tile, so
/// its command buffer holds only the batch, and the reads wait for it.
///
/// Mutation checked: with the frame's command buffer not kept as a flush
/// when the damage is empty, the reads do not wait for the batch and
/// this case fails.
#[test]
fn raster_value_straight_after_an_empty_damage_frame_carrying_a_batch() {
    run_in_child("batch/after_frame_empty_damage", SMALL);
}

/// `rasterize_all` of 400 rectangles, `render_in_place` of a frame of
/// them, its token not waited for, then `rasterize_all` of 400 more and
/// at once `raster_value` of one of the second set, which flushes while
/// the frame carrying the first batch may still read the staging
/// buffers: every raster of the first set is `cpu`'s, and so is every
/// other, and the pool equals the model's after both batches.
///
/// Mutation checked: with the wait for earlier flushes at the top of
/// `flush_queue` deleted, this case fails (a raster of the first set
/// differs from `cpu`'s).
#[test]
fn raster_value_flushes_after_a_frame_carrying_a_batch() {
    run_in_child("batch/after_frame_second_value", SMALL);
}

/// As [`raster_value_flushes_after_a_frame_carrying_a_batch`], the
/// second flush made by `release` of a queued fill of the second set in
/// place of a read.
///
/// Mutation checked: with the wait for earlier flushes at the top of
/// `flush_queue` deleted, this case fails (a raster of the first set
/// differs from `cpu`'s).
#[test]
fn release_flushes_after_a_frame_carrying_a_batch() {
    run_in_child("batch/after_frame_second_release", SMALL);
}

// -------------------------------------------------------------- counts

/// The Glyph scene's fills flush as one chain: one command buffer, one
/// sort of ⌈sorted bits / 8⌉ passes, no byte read back; the pool equals
/// the model's.
///
/// Mutation to check: one chain per fill fails this case.
#[test]
fn glyph_scene_flushes_as_one_chain() {
    run_in_child("batch/one_chain", GLYPHS);
}

/// The chain's dispatches are the same for 1, 40 and every fill of the
/// Glyph scene.
#[test]
fn dispatches_do_not_follow_the_fill_count() {
    run_in_child("batch/dispatches", GLYPHS);
}

/// A second flush of the same size, into a pool with room, creates no
/// buffer.
#[test]
fn second_flush_creates_no_buffer() {
    run_in_child("batch/no_buffer", GLYPHS);
}

/// Three flushes of 1030, 1060 and 1090 equal 2 × 2 pixel squares, into
/// a pool forced large enough for all three: each flush's piece bound is
/// a few percent above the last's, and only the first creates buffers
/// (the piece keys `A` and `B` grow by doubling, past the later bounds);
/// the pool equals the model's.
///
/// Mutation checked: with `PieceKeys::reserve` growing `A` and `B` to
/// exactly the bound, this case fails (the second flush creates 2
/// buffers).
#[test]
fn piece_keys_grow_by_doubling() {
    run_in_child("batch/keys_doubling", GLYPHS);
}

// ---------------------------------------------------- cuts and chunks

/// At a forced small piece capacity the Glyph scene's flush is cut into
/// several chains, in one command buffer, and the pool equals the uncut
/// flush's and the model's.
#[test]
fn cut_batches_equal_the_uncut_batch() {
    run_in_child("batch/cuts", GLYPHS);
}

/// At a key width limit forced to 12 bits, two small rectangles and a
/// 40 × 40 pixel one flush as two chains (the third fill would take the
/// first chain's widths past the limit) in one command buffer; every
/// value is `cpu`'s, and the pool equals the uncut flush's and the
/// model's.
///
/// Mutation checked: with the width condition in `ChainLayout::takes()`
/// loosened to `widths <= max_bits + 64`, this case fails (one chain).
#[test]
fn width_limit_cuts_a_chain() {
    run_in_child("batch/width_cut", SMALL);
}

/// Five equal 4 × 4 pixel rectangles at a key width limit of one bit
/// more than one fill's row and column widths: a chain holds two fills
/// (the fill field's 1 bit), and a third would need a second fill bit,
/// so the flush cuts on the fill count alone into chains of 2, 2 and 1.
/// Every value is `cpu`'s, and the pool equals the uncut flush's.
///
/// Mutation checked: with the width condition in `ChainLayout::takes()`
/// counting the chain without the fill about to join
/// (`bits_for(self.fill_count())`), this case fails (2 chains, not 3).
/// The values and pool do not tell the mutation apart (a chain of three
/// is within `BATCH_PIECE_MAX_BITS` and rasterizes correctly); the chain
/// count decides. No hook exposes
/// where a cut falls, so the count is asserted, and the five fills make
/// it differ (2, 2, 1 against 3, 2).
#[test]
fn fill_count_cuts_a_chain() {
    run_in_child("batch/fill_count_cut", SMALL);
}

/// A fill over the forced capacity takes the chunked path, in a command
/// buffer of its own, beside a chain of the others; every value is
/// `cpu`'s.
#[test]
fn fill_over_the_capacity_is_chunked() {
    run_in_child("batch/chunked", SMALL);
}

/// A pool forced small holds 24 squares; 18 are released, so a
/// compaction is pending. Then the huge fill, over a forced piece
/// capacity (it reuses a released slot), and 40 more squares are queued
/// and rendered: the render's flush compacts, grows the pool and
/// rasterizes the huge fill in one command buffer of its own, the only
/// one it commits (the compaction and growth go into the chunked fill's
/// first command buffer, the chains into the render's), and the render
/// and every live raster's value are `cpu`'s. The order of the chunked
/// fills and the chains (the chunked fills' sorts encoded and run
/// before the chains') gives equal output either way, by design; no
/// test separates it.
///
/// Mutation checked: with the compaction and growth encoded into the
/// render's command buffer (so after the chunked fill), this case fails.
#[test]
fn chunked_fill_after_a_compaction_in_a_render() {
    run_in_child("batch/chunked_compaction", SMALL);
}

// -------------------------------------------- pool growth, compaction

/// A pool forced small grows over four flushes; every raster keeps its
/// value and the pool equals the model's.
#[test]
fn pool_growth_keeps_earlier_rasters() {
    run_in_child("batch/growth", GLYPHS);
}

/// A pool forced to 4096 entries and 8 row words, then 60 frames, each
/// after `rasterize` of one 2 × 1 pixel rectangle, with no raster read
/// between, so that the pool grows on the CPU's estimate of its ends:
/// every frame is `cpu`'s, shader validation finds nothing, and the pool
/// equals the model's.
///
/// Mutation checked: with the `+ 1` dropped from `chain_rows` in
/// `encode_and_commit()`, this case fails (shader validation reports a
/// store out of bounds in `batch_row_words`, or a frame differs).
#[test]
fn pool_growth_on_estimated_ends() {
    run_in_child("batch/growth_estimated", SMALL);
}

/// As `pool_growth_on_estimated_ends`, every fill chunked (the piece
/// capacity a third of the smallest fill's piece bound): 24 frames, each
/// after `rasterize` of one 2 × 4 pixel rectangle, with no raster read
/// between. After each frame's render, before the next fill is queued,
/// the CPU's estimated row end is at least the model pool's for the
/// fills so far, and the frame is `cpu`'s; at the end the pool equals
/// the model's.
///
/// Mutation checked: with the `+ 1` dropped from the chunked loop's
/// `self.pool.flushed(&[q.header], bound, u64::from(q.rows) + 1)` in
/// `encode_and_commit()`, this case fails at the first frame's estimate.
#[test]
fn pool_growth_on_estimated_ends_chunked() {
    run_in_child("batch/growth_estimated_chunked", SMALL);
}

/// After releases below the threshold, a forced compaction leaves the
/// live size, every live value and a render equal to `cpu`'s.
#[test]
fn forced_compaction_keeps_live_rasters() {
    run_in_child("batch/forced_compaction", GLYPHS);
}

/// Releases compact the pool exactly when the holes first exceed the
/// live size, without forcing.
#[test]
fn compaction_threshold_triggers_one() {
    run_in_child("batch/threshold", GLYPHS);
}

/// A pool forced to one row word (and one header slot) holds 1024
/// squares one pixel tall and one rectangle 3000 pixels tall, flushed at
/// once: the header buffer holds 2048 slots, the 1025 slots rounded up
/// to a power of two, while the row buffer holds far more words; the
/// pool equals the model's and the tall raster's value is `cpu`'s.
///
/// Mutation checked: with `encode_grow` sizing the headers for one slot
/// fewer than the slots made, this case fails (shader validation reports
/// `batch_header`'s store out of bounds).
#[test]
fn pool_headers_sized_by_slots() {
    run_in_child("batch/header_slots", GLYPHS);
}

#[cfg(target_os = "macos")]
mod cases {
    use std::collections::BTreeMap;

    use objc2::rc::autoreleasepool;
    use spinext_core::layout::{PoolState, Segment as LayoutSegment};
    use spinext_core::{
        Color, Error, FillRule, Frame, PreparedFill, RasterId, Rect, Renderer, Segment,
        SurfaceSize, Target, TileSize,
    };
    use spinext_cpu::CpuRenderer;
    use spinext_metal::metal::MTLCreateSystemDefaultDevice;
    use spinext_metal::model::batch::{FillSegments, batch_tables, rasterize_batch};
    use spinext_metal::model::pool::PoolBuffers;
    use spinext_metal::model::rasterize;
    use spinext_metal::renderer::testing::Hooks;
    use spinext_metal::renderer::{InPlace, MetalRenderer};
    use spinext_testkit::compare::compare_exact;
    use spinext_testkit::generate::Sequence;
    use spinext_testkit::multiapp::{Config, Granularity, MultiApp};
    use spinext_testkit::scene::{FillId, SceneDesc};

    use super::common::{generated_cases, multiapp_cases, play_beside, rounded_multiapp_cases};
    use super::harness::{NO_DEVICE, PASSED};
    use super::stage_check::{
        S, assert_buffers_equal, batch_buffers, cancel_rows, fill, horizontal_pieces, instance,
        only_cancelling, open_twice, overlap, pool_buffers, rect, triangle,
    };

    pub fn run(case: &str) {
        if MTLCreateSystemDefaultDevice().is_none() {
            println!("{NO_DEVICE}");
            return;
        }
        let name = case
            .strip_prefix("batch/")
            .unwrap_or_else(|| panic!("GPU case {case}: not a batch case"));
        autoreleasepool(|_| match name {
            "stage_hand" => stage_batches(&hand_batches()),
            "stage_generated" => stage_batches(&generated_batches()),
            "stage_multiapp" => stage_batches(&multiapp_batches()),
            "stage_appended" => stage_appended(),
            "stage_two" => stage_two_against_one(),
            "render_unflushed" => render_unflushed(),
            "value_queued" => value_queued(),
            "release_queued" => release_queued(),
            "invalid" => invalid(),
            "between_renders" => between_renders(),
            "after_frame_values" => after_frame_values(),
            "after_frame_release" => after_frame_release(),
            "after_frame_flush" => after_frame_flush(),
            "after_frame_empty_damage" => after_frame_empty_damage(),
            "after_frame_second_value" => after_frame_second_batch(false),
            "after_frame_second_release" => after_frame_second_batch(true),
            "one_chain" => one_chain(),
            "dispatches" => dispatches(),
            "no_buffer" => no_buffer(),
            "keys_doubling" => keys_doubling(),
            "chunked_compaction" => chunked_compaction(),
            "header_slots" => header_slots(),
            "cuts" => cuts(),
            "chunked" => chunked(),
            "width_cut" => width_cut(),
            "fill_count_cut" => fill_count_cut(),
            "growth" => growth(),
            "growth_estimated" => growth_estimated(),
            "growth_estimated_chunked" => growth_estimated_chunked(),
            "forced_compaction" => forced_compaction(),
            "threshold" => threshold(),
            _ => panic!("unknown GPU case {case}"),
        });
        println!("{PASSED}: {case}");
    }

    fn make() -> MetalRenderer {
        MetalRenderer::new().expect("a Metal device")
    }

    /// A fresh renderer, its queue checked empty.
    #[track_caller]
    fn fresh() -> MetalRenderer {
        let r = make();
        assert_eq!(r.queued_fills(), 0, "a fresh renderer queues nothing");
        r
    }

    // ------------------------------------------------------------ fills

    /// A named batch of prepared fills.
    struct NamedBatch {
        name: String,
        fills: Vec<PreparedFill>,
    }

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

    /// The batch's fills with header slots `headers`.
    fn with_headers<'a>(q: &'a [Queued], headers: &[u32]) -> Vec<FillSegments<'a>> {
        assert_eq!(q.len(), headers.len());
        q.iter()
            .zip(headers)
            .map(|(q, &header)| FillSegments {
                segments: &q.segments,
                rule: q.rule,
                header,
            })
            .collect()
    }

    /// Header slots `first..first + n`.
    fn slots(first: u32, n: usize) -> Vec<u32> {
        (first..first + n as u32).collect()
    }

    /// The model's pool after `batches`, in order, with slots following
    /// one another from 0: what a fresh renderer's pool holds after
    /// flushing them.
    fn model_pool(batches: &[&[PreparedFill]]) -> PoolBuffers {
        let mut pool = PoolBuffers::default();
        let mut next = 0;
        for b in batches {
            let q = queued(b);
            rasterize_batch(&with_headers(&q, &slots(next, q.len())), &mut pool);
            next += q.len() as u32;
        }
        pool
    }

    /// R20's largest coordinate.
    const M: i32 = 1 << 20;

    /// `f` moved by (`dx`, `dy`) pixels.
    fn moved(f: &PreparedFill, dx: i32, dy: i32) -> PreparedFill {
        fill(
            f.segments
                .iter()
                .map(|s| Segment::new(s.x0 + dx * S, s.y0 + dy * S, s.x1 + dx * S, s.y1 + dy * S))
                .collect(),
            f.rule,
        )
    }

    /// A triangle over the whole of R20's range.
    fn huge() -> PreparedFill {
        fill(
            vec![
                Segment::new(-M, -M, M, M),
                Segment::new(M, M, -M, M),
                Segment::new(-M, M, -M, -M),
            ],
            FillRule::NonZero,
        )
    }

    /// One vertical piece inside pixel (0, 1).
    fn one_piece() -> PreparedFill {
        fill(vec![Segment::new(8, 40, 8, 52)], FillRule::NonZero)
    }

    /// The small hand-made fills of `model_batch.rs`, by name.
    fn small_fills() -> Vec<(&'static str, PreparedFill)> {
        vec![
            ("empty", fill(vec![], FillRule::NonZero)),
            (
                "only horizontal",
                fill(
                    vec![Segment::new(0, 5 * S, 10 * S, 5 * S)],
                    FillRule::EvenOdd,
                ),
            ),
            ("only cancelling", only_cancelling(FillRule::NonZero)),
            ("cancel rows, non-zero", cancel_rows(FillRule::NonZero)),
            ("cancel rows, even-odd", cancel_rows(FillRule::EvenOdd)),
            ("open twice", open_twice(FillRule::NonZero)),
            ("one piece", one_piece()),
            ("triangle", triangle()),
            ("overlap", overlap()),
            ("horizontal pieces", horizontal_pieces(FillRule::NonZero)),
            ("negative", fill(rect(-20, -7, -3, 5), FillRule::NonZero)),
        ]
    }

    /// The hand-made batches of `model_batch.rs`.
    fn hand_batches() -> Vec<NamedBatch> {
        let small = small_fills();
        let mut out = Vec::new();
        for (name, f) in &small {
            out.push(NamedBatch {
                name: format!("{name} alone"),
                fills: vec![f.clone()],
            });
        }
        out.push(NamedBatch {
            name: "huge alone".into(),
            fills: vec![huge()],
        });
        out.push(NamedBatch {
            name: "empty, triangle".into(),
            fills: vec![fill(vec![], FillRule::EvenOdd), triangle()],
        });
        out.push(NamedBatch {
            name: "triangle twice".into(),
            fills: vec![triangle(), triangle()],
        });
        out.push(NamedBatch {
            name: "one piece, huge, one piece".into(),
            fills: vec![one_piece(), huge(), one_piece()],
        });
        let mut all: Vec<PreparedFill> = small.iter().map(|(_, f)| f.clone()).collect();
        all.push(huge());
        all.push(triangle());
        out.push(NamedBatch {
            name: "every hand-made fill".into(),
            fills: all,
        });
        let mut many = Vec::new();
        for k in 0..330 {
            let f = &small[k % small.len()].1;
            many.push(moved(
                f,
                (k as i32 * 37) % 211 - 90,
                (k as i32 * 53) % 149 - 60,
            ));
        }
        many.push(huge());
        out.push(NamedBatch {
            name: "330 small fills and the huge one".into(),
            fills: many,
        });
        out
    }

    /// Every distinct fill the frames of `sequence` use, prepared, in id
    /// order.
    fn prepared_fills(sequence: &Sequence) -> Vec<(FillId, PreparedFill)> {
        let mut out = BTreeMap::new();
        for scene in sequence.scenes() {
            for id in scene.frame.used_fills() {
                out.entry(id).or_insert_with(|| {
                    spinext_core::prepare(&scene.fills[&id])
                        .unwrap_or_else(|e| panic!("{id}: preparing: {e}"))
                });
            }
        }
        out.into_iter().collect()
    }

    fn fills_of(sequence: &Sequence) -> Vec<PreparedFill> {
        prepared_fills(sequence)
            .into_iter()
            .map(|(_, f)| f)
            .collect()
    }

    fn generated_batches() -> Vec<NamedBatch> {
        generated_cases()
            .into_iter()
            .map(|case| NamedBatch {
                fills: fills_of(&case.sequence),
                name: case.name,
            })
            .collect()
    }

    fn multiapp_batches() -> Vec<NamedBatch> {
        multiapp_cases(None)
            .into_iter()
            .chain(rounded_multiapp_cases())
            .map(|case| NamedBatch {
                fills: fills_of(&case.sequence),
                name: case.name,
            })
            .collect()
    }

    /// The Glyph scene: its name, every fill it uses and its surface.
    fn glyph_scene() -> (String, Vec<PreparedFill>, SurfaceSize) {
        let case = multiapp_cases(None).swap_remove(0);
        assert!(
            case.name.contains("Glyph"),
            "the first multi-app case is {}",
            case.name
        );
        let fills = fills_of(&case.sequence);
        assert!(fills.len() >= 250, "{}: {} fills", case.name, fills.len());
        (case.name, fills, case.sequence.initial.frame.size)
    }

    /// design/006's piece bound of `f` alone.
    fn piece_bound(f: &PreparedFill) -> u64 {
        let q = queued(std::slice::from_ref(f));
        batch_tables(&with_headers(&q, &[0])).pieces_bound
    }

    /// The sort passes of a batch of `fills`: ⌈sorted bits / 8⌉.
    fn sort_passes(fills: &[PreparedFill]) -> u32 {
        let q = queued(fills);
        batch_tables(&with_headers(&q, &slots(0, q.len())))
            .key
            .sorted_bits()
            .div_ceil(8)
    }

    /// A fill with a vertex beyond 2^20 subpixels at `(x, y)`.
    fn invalid_fill(x: i32, y: i32) -> PreparedFill {
        fill(
            vec![Segment::new(0, 0, 64, 64), Segment::new(64, 64, x, y)],
            FillRule::NonZero,
        )
    }

    // ---------------------------------------------------- comparisons

    /// Requires the GPU's run of one batch of `fills` on a pool loaded
    /// from `before` to equal the model's, buffer for buffer, and returns
    /// the pool the GPU left.
    #[track_caller]
    fn check_stage(
        what: &str,
        r: &mut MetalRenderer,
        fills: &[FillSegments<'_>],
        before: &PoolBuffers,
    ) -> PoolBuffers {
        let mut want_pool = before.clone();
        let want = rasterize_batch(fills, &mut want_pool);
        let mut got_pool = before.clone();
        let got = r.run_batch(fills, &mut got_pool);
        assert_eq!(got.batch.key, want.batch.key, "{what}: key widths");
        assert_eq!(
            got.batch.pieces_bound, want.batch.pieces_bound,
            "{what}: piece bound"
        );
        assert_eq!(
            got.batch.row_words, want.batch.row_words,
            "{what}: row words"
        );
        assert_buffers_equal(what, &batch_buffers(&got), &batch_buffers(&want));
        assert_buffers_equal(what, &pool_buffers(&got_pool), &pool_buffers(&want_pool));
        got_pool
    }

    #[track_caller]
    fn assert_pools_equal(what: &str, got: &PoolBuffers, want: &PoolBuffers) {
        assert_buffers_equal(what, &pool_buffers(got), &pool_buffers(want));
    }

    /// One `rasterize` per fill on `r`, in order.
    fn one_at_a_time(r: &mut dyn Renderer, fills: &[PreparedFill]) -> Vec<RasterId> {
        fills
            .iter()
            .enumerate()
            .map(|(k, f)| {
                r.rasterize(f)
                    .unwrap_or_else(|e| panic!("{}: rasterize of fill {k}: {e}", r.name()))
            })
            .collect()
    }

    /// Requires `r`'s raster `a[k]` to have `cpu`'s value of `b[k]`, for
    /// each k in `which`.
    #[track_caller]
    fn assert_values_cpu(
        what: &str,
        r: &mut MetalRenderer,
        a: &[RasterId],
        cpu: &mut CpuRenderer,
        b: &[RasterId],
        which: impl IntoIterator<Item = usize>,
    ) {
        for k in which {
            let got = r
                .raster_value(a[k])
                .unwrap_or_else(|e| panic!("{what}: raster_value of fill {k}: {e}"));
            let want = cpu.raster_value(b[k]).expect("cpu raster value");
            assert!(got == want, "{what}: fill {k}: value differs from cpu's");
        }
    }

    /// `e` with the raster it names replaced by `id`: `cpu`'s error for a
    /// raster under the id the renderer under test gave it.
    fn naming(e: Error, id: RasterId) -> Error {
        match e {
            Error::UnknownRaster { instance, .. } => Error::UnknownRaster {
                raster: id,
                instance,
            },
            other => other,
        }
    }

    /// A frame of size `size` with one instance of each raster of `ids`
    /// at its own place, colours cycling, the whole surface damaged.
    fn frame_of(ids: &[RasterId], size: SurfaceSize) -> Frame {
        const COLORS: [Color; 3] = [
            Color::new(200, 0, 0, 200),
            Color::new(0, 180, 0, 255),
            Color::new(0, 0, 255, 255),
        ];
        let mut f = Frame::new(size, Color::new(10, 10, 10, 255));
        f.instances = ids
            .iter()
            .enumerate()
            .map(|(k, &id)| instance(id, 0, 0, COLORS[k % 3], 0))
            .collect();
        f.damage = vec![Rect::of_surface(size)];
        f
    }

    /// Requires `r`'s render of the rasters `a` to equal `cpu`'s of `b`.
    #[track_caller]
    fn assert_render_cpu(
        what: &str,
        r: &mut MetalRenderer,
        a: &[RasterId],
        cpu: &mut CpuRenderer,
        b: &[RasterId],
        size: SurfaceSize,
    ) {
        let tile = TileSize::T16;
        let mut got = Target::new(size);
        r.render(&frame_of(a, size), tile, &mut got)
            .unwrap_or_else(|e| panic!("{what}: render: {e}"));
        let mut want = Target::new(size);
        cpu.render(&frame_of(b, size), tile, &mut want)
            .unwrap_or_else(|e| panic!("{what}: cpu render: {e}"));
        let cmp = compare_exact(&got, &want);
        assert!(cmp.equal(), "{what}: differs from cpu: {cmp}");
    }

    // ------------------------------------------------- stage equality

    fn stage_batches(batches: &[NamedBatch]) {
        let mut r = fresh();
        for b in batches {
            let q = queued(&b.fills);
            check_stage(
                &b.name,
                &mut r,
                &with_headers(&q, &slots(0, q.len())),
                &PoolBuffers::default(),
            );
        }
    }

    fn stage_appended() {
        let mut r = fresh();
        let hand = hand_batches();
        let first = &hand[hand.len() - 2];
        let q0 = queued(&first.fills);
        let earlier = check_stage(
            &first.name,
            &mut r,
            &with_headers(&q0, &slots(0, q0.len())),
            &PoolBuffers::default(),
        );
        for b in generated_batches()
            .into_iter()
            .chain(multiapp_batches().into_iter().take(1))
        {
            let q = queued(&b.fills);
            let mut headers = slots(earlier.headers.len() as u32, q.len());
            headers.reverse();
            if let Some(h) = headers.first_mut() {
                *h += 5;
            }
            let what = format!("{} after {}", b.name, first.name);
            check_stage(&what, &mut r, &with_headers(&q, &headers), &earlier);
        }
    }

    fn stage_two_against_one() {
        let mut r = fresh();
        let hand = hand_batches();
        let generated = generated_batches();
        let multiapp = multiapp_batches();
        let mut pairs: Vec<(String, Vec<PreparedFill>, Vec<PreparedFill>)> = vec![
            (
                "hand-made, then multi-app".into(),
                hand[hand.len() - 3].fills.clone(),
                multiapp[0].fills.clone(),
            ),
            (
                "two generated".into(),
                generated[0].fills.clone(),
                generated[1].fills.clone(),
            ),
            (
                "one fill, then the rest".into(),
                vec![one_piece()],
                hand[hand.len() - 1].fills.clone(),
            ),
            (
                "an empty batch, then the rest".into(),
                vec![],
                generated[2].fills.clone(),
            ),
        ];
        let split = multiapp[1].fills.clone();
        let (a, c) = split.split_at(split.len() / 2);
        pairs.push(("a multi-app scene halved".into(), a.to_vec(), c.to_vec()));
        for (what, a, c) in pairs {
            let (qa, qc) = (queued(&a), queued(&c));
            let mut two = PoolBuffers::default();
            r.run_batch(&with_headers(&qa, &slots(0, qa.len())), &mut two);
            r.run_batch(
                &with_headers(&qc, &slots(qa.len() as u32, qc.len())),
                &mut two,
            );
            let one = model_pool(&[&a, &c]);
            let both: Vec<PreparedFill> = a.iter().chain(&c).cloned().collect();
            assert_pools_equal(&what, &two, &model_pool(&[&both]));
            assert_pools_equal(&what, &two, &one);
        }
    }

    // --------------------------------------------- deferred behaviour

    fn render_unflushed() {
        let glyph = multiapp_cases(None).swap_remove(0);
        let generated = generated_cases().swap_remove(0);
        for (case, tile) in [(generated, TileSize::T8), (glyph, TileSize::T16)] {
            let what = &case.name;
            let mut r = fresh();
            let scene = &case.sequence.initial;
            let fills: Vec<(FillId, PreparedFill)> = scene
                .frame
                .used_fills()
                .into_iter()
                .map(|id| {
                    let f = spinext_core::prepare(&scene.fills[&id])
                        .unwrap_or_else(|e| panic!("{what}: preparing {id}: {e}"));
                    (id, f)
                })
                .collect();
            let prepared: Vec<PreparedFill> = fills.iter().map(|(_, f)| f.clone()).collect();
            let ids = r
                .rasterize_all(&prepared)
                .unwrap_or_else(|e| panic!("{what}: rasterize_all: {e}"));
            assert_eq!(ids.len(), prepared.len(), "{what}: id count");
            assert_eq!(
                r.queued_fills() as usize,
                prepared.len(),
                "{what}: every fill queued, none rasterized"
            );
            let mut cpu = CpuRenderer::new();
            let cpu_ids = one_at_a_time(&mut cpu, &prepared);
            let map = |ids: &[RasterId]| -> BTreeMap<FillId, RasterId> {
                fills
                    .iter()
                    .map(|(f, _)| *f)
                    .zip(ids.iter().copied())
                    .collect()
            };
            let size = scene.frame.size;
            let mut frames = Vec::new();
            for ids in [&ids, &cpu_ids] {
                let mut frame = scene
                    .to_frame(&map(ids))
                    .unwrap_or_else(|f| panic!("{what}: no raster for {f}"));
                frame.damage = vec![Rect::of_surface(size)];
                frames.push(frame);
            }
            let mut got = Target::new(size);
            r.render(&frames[0], tile, &mut got)
                .unwrap_or_else(|e| panic!("{what}: render of queued fills: {e}"));
            assert_eq!(r.queued_fills(), 0, "{what}: the render flushed the queue");
            let mut want = Target::new(size);
            cpu.render(&frames[1], tile, &mut want)
                .unwrap_or_else(|e| panic!("{what}: cpu render: {e}"));
            let cmp = compare_exact(&got, &want);
            assert!(cmp.equal(), "{what}: differs from cpu: {cmp}");
        }
    }

    fn value_queued() {
        let (name, glyphs, _) = glyph_scene();
        let mut fills: Vec<PreparedFill> = glyphs.into_iter().take(40).collect();
        fills.extend(small_fills().into_iter().map(|(_, f)| f));
        let what = format!("{name}, 40 fills and the small hand-made ones");
        let mut r = fresh();
        let ids = one_at_a_time(&mut r, &fills);
        assert_eq!(
            r.queued_fills() as usize,
            fills.len(),
            "{what}: every fill queued"
        );
        let mut cpu = CpuRenderer::new();
        let cpu_ids = one_at_a_time(&mut cpu, &fills);
        let k = fills.len() / 2;
        assert_values_cpu(&what, &mut r, &ids, &mut cpu, &cpu_ids, [k]);
        assert_eq!(
            r.queued_fills(),
            0,
            "{what}: raster_value of a queued fill flushed the queue"
        );
        assert_values_cpu(&what, &mut r, &ids, &mut cpu, &cpu_ids, 0..fills.len());
    }

    fn release_queued() {
        let fills = vec![
            fill(rect(3, 2, 30, 21), FillRule::NonZero),
            triangle(),
            overlap(),
        ];
        let size = SurfaceSize::new(37, 29);
        let what = "triangle released while queued";
        let mut r = fresh();
        let ids = one_at_a_time(&mut r, &fills);
        assert_eq!(r.queued_fills(), 3, "{what}: queued");
        let mut cpu = CpuRenderer::new();
        let cpu_ids = one_at_a_time(&mut cpu, &fills);
        r.release(ids[1])
            .unwrap_or_else(|e| panic!("{what}: release of a queued fill: {e}"));
        cpu.release(cpu_ids[1]).expect("cpu release");
        let want = cpu.raster_value(cpu_ids[1]).expect_err("cpu: released");
        assert_eq!(
            r.raster_value(ids[1]).err(),
            Some(naming(want, ids[1])),
            "{what}: raster_value"
        );
        let want = cpu.release(cpu_ids[1]).expect_err("cpu: released twice");
        assert_eq!(
            r.release(ids[1]).err(),
            Some(naming(want, ids[1])),
            "{what}: release again"
        );
        let mut want_target = Target::new(size);
        let want = cpu
            .render(&frame_of(&cpu_ids, size), TileSize::T8, &mut want_target)
            .expect_err("cpu: a frame naming a released raster");
        let mut got_target = Target::new(size);
        assert_eq!(
            r.render(&frame_of(&ids, size), TileSize::T8, &mut got_target)
                .err(),
            Some(naming(want, ids[1])),
            "{what}: render of a frame naming it"
        );
        let live = [ids[0], ids[2]];
        let cpu_live = [cpu_ids[0], cpu_ids[2]];
        assert_render_cpu(what, &mut r, &live, &mut cpu, &cpu_live, size);
        assert_values_cpu(what, &mut r, &live, &mut cpu, &cpu_live, 0..2);
    }

    fn invalid() {
        let valid = vec![
            triangle(),
            overlap(),
            fill(rect(1, 1, 9, 9), FillRule::EvenOdd),
        ];
        let first = invalid_fill(1 << 21, 32);
        let second = invalid_fill(32, -(1 << 21));
        let mut r = fresh();
        let mut cpu = CpuRenderer::new();
        let ids = one_at_a_time(&mut r, &valid[..2]);
        let cpu_ids = one_at_a_time(&mut cpu, &valid[..2]);
        assert_eq!(r.queued_fills(), 2, "two valid fills queued");
        for bad in [&first, &second] {
            let want = cpu.rasterize(bad).expect_err("cpu: invalid");
            assert_eq!(r.rasterize(bad), Err(want), "rasterize of an invalid fill");
            assert_eq!(r.queued_fills(), 2, "an invalid fill queued nothing");
        }
        let slice = vec![
            valid[2].clone(),
            first.clone(),
            valid[0].clone(),
            second.clone(),
        ];
        let want = cpu.rasterize_all(&slice).expect_err("cpu: invalid slice");
        assert_eq!(
            r.rasterize_all(&slice),
            Err(want),
            "rasterize_all with an invalid fill"
        );
        assert_eq!(r.queued_fills(), 2, "an invalid slice queued nothing");
        r.flush();
        assert_eq!(r.queued_fills(), 0, "flushed");
        let log = r.flush_log();
        assert_eq!(log.fills, 2, "the flush rasterized the two valid fills");
        assert_values_cpu(
            "after invalid fills",
            &mut r,
            &ids,
            &mut cpu,
            &cpu_ids,
            0..2,
        );
        let more = r
            .rasterize_all(&valid)
            .unwrap_or_else(|e| panic!("rasterize_all of the valid fills after: {e}"));
        let cpu_more = one_at_a_time(&mut cpu, &valid);
        assert_values_cpu(
            "valid fills after invalid ones",
            &mut r,
            &more,
            &mut cpu,
            &cpu_more,
            0..valid.len(),
        );
    }

    fn between_renders() {
        let mut cases = generated_cases();
        cases.truncate(2);
        cases.push(multiapp_cases(None).swap_remove(0));
        for case in &cases {
            let mut r = fresh();
            play_beside(&case.name, &case.sequence, TileSize::T16, &mut r, |step| {
                assert_eq!(
                    step.r.queued_fills(),
                    0,
                    "{}: the render flushed the queue",
                    step.what
                );
                let cmp = compare_exact(step.target, step.cpu_target);
                assert!(cmp.equal(), "{}: differs from cpu: {cmp}", step.what);
            });
        }
    }

    // --------------------------- reads after a frame carrying a batch

    /// The Glyph multi-app scene at 1280 × 800 and the first generated
    /// sequence's first scene, each with its name.
    fn after_frame_cases() -> Vec<(String, SceneDesc)> {
        let mut app = MultiApp::new(Config {
            granularity: Granularity::Glyph,
            ..Config::default()
        })
        .expect("synthetic glyphs need no font");
        let glyph = app.scene().0;
        assert_eq!(
            glyph.frame.size,
            SurfaceSize::new(1280, 800),
            "the Glyph scene's surface"
        );
        let generated = generated_cases().swap_remove(0);
        vec![
            ("multi-app Glyph scene".to_string(), glyph),
            (generated.name, generated.sequence.initial),
        ]
    }

    /// The tile size of the frames.
    const AFTER_TILE: TileSize = TileSize::T16;

    /// A renderer and `cpu` holding a scene's fills, just after a frame
    /// that carried their batch, its token not waited for.
    struct AfterFrame {
        what: String,
        scene: SceneDesc,
        fills: Vec<(FillId, PreparedFill)>,
        r: MetalRenderer,
        cpu: CpuRenderer,
        ids: Vec<RasterId>,
        cpu_ids: Vec<RasterId>,
        token: InPlace,
    }

    /// `scene`'s frame with fill `fills[k]` as raster `ids[k]`, its whole
    /// surface damaged.
    fn scene_frame(
        what: &str,
        scene: &SceneDesc,
        fills: &[(FillId, PreparedFill)],
        ids: &[RasterId],
    ) -> Frame {
        let map: BTreeMap<FillId, RasterId> = fills
            .iter()
            .map(|(f, _)| *f)
            .zip(ids.iter().copied())
            .collect();
        let mut frame = scene
            .to_frame(&map)
            .unwrap_or_else(|f| panic!("{what}: no raster for {f}"));
        frame.damage = vec![Rect::of_surface(frame.size)];
        frame
    }

    /// A fresh renderer: `rasterize_all` of every fill `scene` uses, then
    /// `render_in_place` of `scene`, not waited for; `cpu` holds the same
    /// fills.
    fn after_frame((what, scene): &(String, SceneDesc)) -> AfterFrame {
        let (what, scene) = (what.clone(), scene.clone());
        let fills: Vec<(FillId, PreparedFill)> = scene
            .frame
            .used_fills()
            .into_iter()
            .map(|id| {
                let f = spinext_core::prepare(&scene.fills[&id])
                    .unwrap_or_else(|e| panic!("{what}: preparing {id}: {e}"));
                (id, f)
            })
            .collect();
        let prepared: Vec<PreparedFill> = fills.iter().map(|(_, f)| f.clone()).collect();
        let mut r = fresh();
        let ids = r
            .rasterize_all(&prepared)
            .unwrap_or_else(|e| panic!("{what}: rasterize_all: {e}"));
        let mut cpu = CpuRenderer::new();
        let cpu_ids = one_at_a_time(&mut cpu, &prepared);
        let frame = scene_frame(&what, &scene, &fills, &ids);
        let token = r
            .render_in_place(&frame, AFTER_TILE, &frame.damage)
            .unwrap_or_else(|e| panic!("{what}: render_in_place: {e}"));
        assert_eq!(r.queued_fills(), 0, "{what}: the frame took the queue");
        AfterFrame {
            what,
            scene,
            fills,
            r,
            cpu,
            ids,
            cpu_ids,
            token,
        }
    }

    fn after_frame_values() {
        for case in &after_frame_cases() {
            let mut a = after_frame(case);
            let n = a.ids.len();
            assert_values_cpu(&a.what, &mut a.r, &a.ids, &mut a.cpu, &a.cpu_ids, 0..n);
            a.token.wait();
        }
    }

    fn after_frame_release() {
        for case in &after_frame_cases() {
            let mut a = after_frame(case);
            let what = format!("{}, every third fill released and rasterized again", a.what);
            let again: Vec<usize> = (0..a.ids.len()).filter(|k| k % 3 == 1).collect();
            for &k in &again {
                a.r.release(a.ids[k])
                    .unwrap_or_else(|e| panic!("{what}: release of fill {k}: {e}"));
                a.cpu.release(a.cpu_ids[k]).expect("cpu release");
            }
            let prepared: Vec<PreparedFill> = again.iter().map(|&k| a.fills[k].1.clone()).collect();
            let ids =
                a.r.rasterize_all(&prepared)
                    .unwrap_or_else(|e| panic!("{what}: rasterize_all: {e}"));
            let cpu_ids = one_at_a_time(&mut a.cpu, &prepared);
            for (n, &k) in again.iter().enumerate() {
                a.ids[k] = ids[n];
                a.cpu_ids[k] = cpu_ids[n];
            }
            let frame = scene_frame(&what, &a.scene, &a.fills, &a.ids);
            let token =
                a.r.render_in_place(&frame, AFTER_TILE, &frame.damage)
                    .unwrap_or_else(|e| panic!("{what}: render_in_place: {e}"));
            token.wait();
            let size = frame.size;
            let mut want = Target::new(size);
            a.cpu
                .render(
                    &scene_frame(&what, &a.scene, &a.fills, &a.cpu_ids),
                    AFTER_TILE,
                    &mut want,
                )
                .unwrap_or_else(|e| panic!("{what}: cpu render: {e}"));
            let pixels = token.pixels();
            assert_eq!(pixels.len(), want.as_bytes().len(), "{what}: pixel bytes");
            if let Some(at) = pixels.iter().zip(want.as_bytes()).position(|(a, b)| a != b) {
                let w = size.width as usize;
                panic!(
                    "{what}: differs from cpu at ({}, {})",
                    (at / 4) % w,
                    (at / 4) / w
                );
            }
            let n = a.ids.len();
            assert_values_cpu(&what, &mut a.r, &a.ids, &mut a.cpu, &a.cpu_ids, 0..n);
            a.token.wait();
        }
    }

    fn after_frame_flush() {
        for case in &after_frame_cases() {
            let mut a = after_frame(case);
            a.r.flush();
            let prepared: Vec<PreparedFill> = a.fills.iter().map(|(_, f)| f.clone()).collect();
            assert_pools_equal(&a.what, &a.r.pool(), &model_pool(&[&prepared]));
            a.token.wait();
        }
    }

    fn after_frame_empty_damage() {
        let what = "200 rectangles, a frame with empty damage";
        let size = SurfaceSize::new(256, 256);
        let prepared: Vec<PreparedFill> = (0..200)
            .map(|k| {
                let (x, y) = (k % 20 * 12, k / 20 * 24);
                fill(rect(x, y, x + 3 + k % 7, y + 5 + k % 11), FillRule::NonZero)
            })
            .collect();
        let mut r = fresh();
        let ids = r
            .rasterize_all(&prepared)
            .unwrap_or_else(|e| panic!("{what}: rasterize_all: {e}"));
        let mut cpu = CpuRenderer::new();
        let cpu_ids = one_at_a_time(&mut cpu, &prepared);
        let token = r
            .render_in_place(&frame_of(&ids, size), AFTER_TILE, &[])
            .unwrap_or_else(|e| panic!("{what}: render_in_place: {e}"));
        assert_eq!(r.queued_fills(), 0, "{what}: the frame took the queue");
        let n = ids.len();
        assert_values_cpu(what, &mut r, &ids, &mut cpu, &cpu_ids, 0..n);
        token.wait();
    }

    /// 400 rectangles on a 256 × 512 surface; with `smaller`, each a
    /// little smaller and moved right by one pixel, so that their batch
    /// needs no more staging than the other's.
    fn rectangles(smaller: bool) -> Vec<PreparedFill> {
        (0..400)
            .map(|k| {
                let (x, y) = (k % 20 * 12, k / 20 * 24);
                if smaller {
                    fill(
                        rect(x + 1, y, x + 3 + k % 5, y + 4 + k % 9),
                        FillRule::NonZero,
                    )
                } else {
                    fill(rect(x, y, x + 3 + k % 7, y + 5 + k % 11), FillRule::NonZero)
                }
            })
            .collect()
    }

    /// A frame carrying a batch of 400 rectangles, not waited for, then
    /// a second batch flushed at once by `raster_value` (or, with
    /// `release`, by `release`) of one of its fills.
    fn after_frame_second_batch(release: bool) {
        let what = if release {
            "a second batch flushed by a release after a frame"
        } else {
            "a second batch flushed by a read after a frame"
        };
        let size = SurfaceSize::new(256, 512);
        let first = rectangles(false);
        let second = rectangles(true);
        let mut r = fresh();
        let mut cpu = CpuRenderer::new();
        let mut ids = r
            .rasterize_all(&first)
            .unwrap_or_else(|e| panic!("{what}: rasterize_all of the first: {e}"));
        let mut cpu_ids = one_at_a_time(&mut cpu, &first);
        let frame = frame_of(&ids, size);
        let token = r
            .render_in_place(&frame, AFTER_TILE, &frame.damage)
            .unwrap_or_else(|e| panic!("{what}: render_in_place: {e}"));
        assert_eq!(r.queued_fills(), 0, "{what}: the frame took the queue");
        ids.extend(
            r.rasterize_all(&second)
                .unwrap_or_else(|e| panic!("{what}: rasterize_all of the second: {e}")),
        );
        cpu_ids.extend(one_at_a_time(&mut cpu, &second));
        let k = first.len() + 7;
        let mut live: Vec<usize> = (0..ids.len()).collect();
        if release {
            r.release(ids[k])
                .unwrap_or_else(|e| panic!("{what}: release of fill {k}: {e}"));
            cpu.release(cpu_ids[k]).expect("cpu release");
            live.retain(|&n| n != k);
        } else {
            let got = r
                .raster_value(ids[k])
                .unwrap_or_else(|e| panic!("{what}: raster_value of fill {k}: {e}"));
            let want = cpu.raster_value(cpu_ids[k]).expect("cpu raster value");
            assert!(got == want, "{what}: fill {k}: value differs from cpu's");
        }
        assert_eq!(r.queued_fills(), 0, "{what}: the second batch flushed");
        assert_values_cpu(what, &mut r, &ids, &mut cpu, &cpu_ids, 0..first.len());
        assert_values_cpu(what, &mut r, &ids, &mut cpu, &cpu_ids, live);
        let mut got = r.pool();
        let mut want = model_pool(&[&first, &second]);
        if release {
            // A released slot's header is unspecified.
            got.headers[k] = Default::default();
            want.headers[k] = Default::default();
        }
        assert_pools_equal(what, &got, &want);
        token.wait();
    }

    // ---------------------------------------------------------- counts

    fn one_chain() {
        let (name, fills, _) = glyph_scene();
        let what = format!("{name}, {} fills", fills.len());
        let mut r = fresh();
        r.rasterize_all(&fills)
            .unwrap_or_else(|e| panic!("{what}: rasterize_all: {e}"));
        assert_eq!(r.queued_fills() as usize, fills.len(), "{what}: queued");
        r.flush();
        assert_eq!(r.queued_fills(), 0, "{what}: flushed");
        let log = r.flush_log();
        assert_eq!(log.fills as usize, fills.len(), "{what}: fills");
        assert_eq!(log.chains, 1, "{what}: chains");
        assert_eq!(log.chunked_fills, 0, "{what}: chunked fills");
        assert_eq!(log.command_buffers, 1, "{what}: command buffers");
        assert_eq!(log.sorts, 1, "{what}: sorts");
        assert_eq!(log.sort_passes, sort_passes(&fills), "{what}: sort passes");
        assert_eq!(log.bytes_read_back, 0, "{what}: bytes read back");
        assert!(log.dispatches > 0, "{what}: no dispatch counted");
        assert_pools_equal(&what, &r.pool(), &model_pool(&[&fills]));
    }

    fn dispatches() {
        let (name, fills, _) = glyph_scene();
        let mut seen = Vec::new();
        for n in [1, 40, fills.len()] {
            let what = format!("{name}, {n} fills");
            let batch = &fills[..n];
            let mut r = fresh();
            r.rasterize_all(batch)
                .unwrap_or_else(|e| panic!("{what}: rasterize_all: {e}"));
            r.flush();
            let log = r.flush_log();
            assert_eq!(log.chains, 1, "{what}: chains");
            assert_eq!(log.command_buffers, 1, "{what}: command buffers");
            let passes = sort_passes(batch);
            assert_eq!(log.sorts, u32::from(passes > 0), "{what}: sorts");
            assert_eq!(log.sort_passes, passes, "{what}: sort passes");
            assert_eq!(log.bytes_read_back, 0, "{what}: bytes read back");
            seen.push((n, log.dispatches));
        }
        assert!(
            seen.iter().all(|&(_, d)| d == seen[0].1),
            "{name}: dispatches by fill count {seen:?}"
        );
    }

    fn no_buffer() {
        let (name, fills, _) = glyph_scene();
        let what = format!("{name}, {} fills twice", fills.len());
        let want = model_pool(&[&fills, &fills]);
        let mut r = fresh();
        r.force_pool_capacity(
            (2 * want.state.entry_end).max(1),
            (2 * want.state.row_end).max(1),
        );
        for k in 0..2 {
            r.rasterize_all(&fills)
                .unwrap_or_else(|e| panic!("{what}: rasterize_all {k}: {e}"));
            r.flush();
        }
        let log = r.flush_log();
        assert_eq!(log.fills as usize, fills.len(), "{what}: fills");
        assert_eq!(log.buffers_created, 0, "{what}: buffers created");
        assert_eq!(log.bytes_read_back, 0, "{what}: bytes read back");
        assert_eq!(r.pool_log().grows, 0, "{what}: pool growth");
        assert_pools_equal(&what, &r.pool(), &want);
    }

    /// `n` 2 × 2 pixel squares, 40 to a row, each 4 pixels from the next.
    fn squares(n: usize) -> Vec<PreparedFill> {
        (0..n as i32)
            .map(|k| {
                let (x, y) = (k % 40 * 4, k / 40 * 4);
                fill(rect(x, y, x + 2, y + 2), FillRule::NonZero)
            })
            .collect()
    }

    fn keys_doubling() {
        let batches: Vec<Vec<PreparedFill>> = [1030, 1060, 1090].map(squares).into();
        let bounds: Vec<u64> = batches
            .iter()
            .map(|b| b.iter().map(piece_bound).sum())
            .collect();
        assert!(
            bounds[0] < bounds[1]
                && bounds[1] < bounds[2]
                && bounds[2] <= bounds[0].next_power_of_two(),
            "piece bounds {bounds:?}"
        );
        let parts: Vec<&[PreparedFill]> = batches.iter().map(Vec::as_slice).collect();
        let want = model_pool(&parts);
        let what = format!("three flushes of piece bounds {bounds:?}");
        let mut r = fresh();
        // A flush grows the pool to hold its piece bound, an upper bound
        // of its entries.
        let entries = bounds.iter().sum::<u64>() as u32;
        r.force_pool_capacity(entries, want.state.row_end);
        let mut created = Vec::new();
        for (k, b) in batches.iter().enumerate() {
            r.rasterize_all(b)
                .unwrap_or_else(|e| panic!("{what}: rasterize_all {k}: {e}"));
            r.flush();
            created.push(r.flush_log().buffers_created);
        }
        assert!(created[0] > 0, "{what}: buffers created {created:?}");
        assert_eq!(&created[1..], [0, 0], "{what}: buffers created");
        assert_eq!(r.pool_log().grows, 0, "{what}: pool growth");
        assert_pools_equal(&what, &r.pool(), &want);
    }

    // ------------------------------------------------ cuts and chunks

    /// The chains a capacity of `capacity` cuts `fills` into: greedily, in
    /// order, each chain the longest run whose bounds sum to at most the
    /// capacity.
    fn chains(fills: &[PreparedFill], capacity: u64) -> Vec<std::ops::Range<usize>> {
        let mut out = Vec::new();
        let (mut start, mut sum) = (0, 0);
        for (k, f) in fills.iter().enumerate() {
            let b = piece_bound(f);
            assert!(b <= capacity, "fill {k} is over the capacity");
            if sum + b > capacity {
                out.push(start..k);
                (start, sum) = (k, 0);
            }
            sum += b;
        }
        if start < fills.len() {
            out.push(start..fills.len());
        }
        out
    }

    fn cuts() {
        let (name, fills, _) = glyph_scene();
        let bounds: Vec<u64> = fills.iter().map(piece_bound).collect();
        let total: u64 = bounds.iter().sum();
        let capacity = (total / 5).max(*bounds.iter().max().unwrap_or(&1)).max(1);
        let cut = chains(&fills, capacity);
        assert!(cut.len() >= 3, "{name}: {} chains", cut.len());
        let what = format!("{name} at a piece capacity of {capacity}");
        let mut r = fresh();
        r.force_piece_capacity(capacity as u32);
        r.rasterize_all(&fills)
            .unwrap_or_else(|e| panic!("{what}: rasterize_all: {e}"));
        r.flush();
        let log = r.flush_log();
        assert_eq!(log.chains as usize, cut.len(), "{what}: chains");
        assert_eq!(log.command_buffers, 1, "{what}: command buffers");
        assert_eq!(log.chunked_fills, 0, "{what}: chunked fills");
        assert_eq!(log.sorts as usize, cut.len(), "{what}: sorts");
        let passes: u32 = cut.iter().map(|c| sort_passes(&fills[c.clone()])).sum();
        assert_eq!(log.sort_passes, passes, "{what}: sort passes");
        assert_eq!(log.bytes_read_back, 0, "{what}: bytes read back");
        let mut uncut = fresh();
        uncut
            .rasterize_all(&fills)
            .unwrap_or_else(|e| panic!("{name}: rasterize_all: {e}"));
        uncut.flush();
        assert_eq!(uncut.flush_log().chains, 1, "{name}: uncut chains");
        let want = uncut.pool();
        assert_pools_equal(&what, &r.pool(), &want);
        assert_pools_equal(&name, &want, &model_pool(&[&fills]));
    }

    fn chunked() {
        let big = huge();
        let fills = vec![triangle(), big.clone(), overlap()];
        let bound = piece_bound(&big);
        let capacity = bound / 3;
        let small = piece_bound(&fills[0]) + piece_bound(&fills[2]);
        assert!(small <= capacity && capacity < bound, "capacity {capacity}");
        let what = format!("the huge fill at a piece capacity of {capacity}");
        let mut r = fresh();
        r.force_piece_capacity(capacity as u32);
        let ids = r
            .rasterize_all(&fills)
            .unwrap_or_else(|e| panic!("{what}: rasterize_all: {e}"));
        r.flush();
        let log = r.flush_log();
        assert_eq!(log.fills, 3, "{what}: fills");
        assert_eq!(log.chunked_fills, 1, "{what}: chunked fills");
        assert_eq!(log.chains, 1, "{what}: chains of the others");
        assert_eq!(log.command_buffers, 2, "{what}: command buffers");
        let mut cpu = CpuRenderer::new();
        let cpu_ids = one_at_a_time(&mut cpu, &fills);
        assert_values_cpu(&what, &mut r, &ids, &mut cpu, &cpu_ids, 0..3);
    }

    fn chunked_compaction() {
        let size = SurfaceSize::new(256, 128);
        let big = huge();
        let capacity = piece_bound(&big) / 3;
        let first = squares(24);
        let second: Vec<PreparedFill> = std::iter::once(big)
            .chain(squares(64).into_iter().skip(24))
            .collect();
        assert!(
            second[1..].iter().map(piece_bound).sum::<u64>() <= capacity,
            "the squares fit one chain"
        );
        let what = format!("a chunked fill after a compaction, at a capacity of {capacity}");
        let mut r = fresh();
        r.force_piece_capacity(capacity as u32);
        let start = model_pool(&[&first]).state;
        r.force_pool_capacity(start.entry_end, start.row_end);
        let mut cpu = CpuRenderer::new();
        let mut ids = r
            .rasterize_all(&first)
            .unwrap_or_else(|e| panic!("{what}: rasterize_all of the first: {e}"));
        let mut cpu_ids = one_at_a_time(&mut cpu, &first);
        r.flush();
        let mut live: Vec<usize> = Vec::new();
        for k in 0..first.len() {
            if k % 4 == 0 {
                live.push(k);
                continue;
            }
            r.release(ids[k])
                .unwrap_or_else(|e| panic!("{what}: release of fill {k}: {e}"));
            cpu.release(cpu_ids[k]).expect("cpu release");
        }
        assert_eq!(r.pool_log().compactions, 0, "{what}: compacted early");
        let grows = r.pool_log().grows;
        live.extend(ids.len()..ids.len() + second.len());
        ids.extend(
            r.rasterize_all(&second)
                .unwrap_or_else(|e| panic!("{what}: rasterize_all of the second: {e}")),
        );
        cpu_ids.extend(one_at_a_time(&mut cpu, &second));
        let a: Vec<RasterId> = live.iter().map(|&k| ids[k]).collect();
        let b: Vec<RasterId> = live.iter().map(|&k| cpu_ids[k]).collect();
        assert_render_cpu(&what, &mut r, &a, &mut cpu, &b, size);
        let log = r.flush_log();
        assert_eq!(log.fills as usize, second.len(), "{what}: fills");
        assert_eq!(log.chunked_fills, 1, "{what}: chunked fills");
        assert_eq!(log.chains, 1, "{what}: chains");
        assert_eq!(log.command_buffers, 1, "{what}: command buffers");
        let pool = r.pool_log();
        assert_eq!(pool.compactions, 1, "{what}: compactions");
        assert!(pool.grows > grows, "{what}: the pool did not grow");
        assert_values_cpu(&what, &mut r, &ids, &mut cpu, &cpu_ids, live);
    }

    fn width_cut() {
        let fills = vec![
            fill(rect(0, 0, 4, 4), FillRule::NonZero),
            fill(rect(6, 1, 10, 5), FillRule::EvenOdd),
            fill(rect(2, 8, 42, 48), FillRule::NonZero),
        ];
        let what = "three rectangles at a key width limit of 12 bits";
        let mut r = fresh();
        r.force_piece_bits(12);
        let ids = r
            .rasterize_all(&fills)
            .unwrap_or_else(|e| panic!("{what}: rasterize_all: {e}"));
        r.flush();
        let log = r.flush_log();
        assert_eq!(log.fills, 3, "{what}: fills");
        assert_eq!(log.chains, 2, "{what}: chains");
        assert_eq!(log.chunked_fills, 0, "{what}: chunked fills");
        assert_eq!(log.command_buffers, 1, "{what}: command buffers");
        let mut cpu = CpuRenderer::new();
        let cpu_ids = one_at_a_time(&mut cpu, &fills);
        assert_values_cpu(what, &mut r, &ids, &mut cpu, &cpu_ids, 0..fills.len());
        let mut uncut = fresh();
        uncut
            .rasterize_all(&fills)
            .unwrap_or_else(|e| panic!("{what}: uncut rasterize_all: {e}"));
        uncut.flush();
        assert_eq!(uncut.flush_log().chains, 1, "{what}: uncut chains");
        let want = uncut.pool();
        assert_pools_equal(what, &r.pool(), &want);
        assert_pools_equal(what, &want, &model_pool(&[&fills]));
    }

    fn fill_count_cut() {
        let fills: Vec<PreparedFill> = (0..5)
            .map(|k| fill(rect(k * 6, 2, k * 6 + 4, 6), FillRule::NonZero))
            .collect();
        let q = queued(&fills[..1]);
        let one = batch_tables(&with_headers(&q, &[0])).key;
        assert_eq!(one.fill_bits(), 0, "one fill's fill bits");
        let limit = one.row_bits() + one.column_bits() + 1;
        for f in &fills[1..] {
            let q = queued(std::slice::from_ref(f));
            let key = batch_tables(&with_headers(&q, &[0])).key;
            assert_eq!(
                (key.row_bits(), key.column_bits()),
                (one.row_bits(), one.column_bits()),
                "the fills' widths are equal"
            );
        }
        let what = format!("five equal rectangles at a key width limit of {limit} bits");
        let mut r = fresh();
        r.force_piece_bits(limit);
        let ids = r
            .rasterize_all(&fills)
            .unwrap_or_else(|e| panic!("{what}: rasterize_all: {e}"));
        r.flush();
        let log = r.flush_log();
        assert_eq!(log.fills, 5, "{what}: fills");
        assert_eq!(log.chains, 3, "{what}: chains (of 2, 2 and 1 fills)");
        assert_eq!(log.chunked_fills, 0, "{what}: chunked fills");
        assert_eq!(log.command_buffers, 1, "{what}: command buffers");
        let mut cpu = CpuRenderer::new();
        let cpu_ids = one_at_a_time(&mut cpu, &fills);
        assert_values_cpu(&what, &mut r, &ids, &mut cpu, &cpu_ids, 0..fills.len());
        let mut uncut = fresh();
        uncut
            .rasterize_all(&fills)
            .unwrap_or_else(|e| panic!("{what}: uncut rasterize_all: {e}"));
        uncut.flush();
        assert_eq!(uncut.flush_log().chains, 1, "{what}: uncut chains");
        let want = uncut.pool();
        assert_pools_equal(&what, &r.pool(), &want);
        assert_pools_equal(&what, &want, &model_pool(&[&fills]));
    }

    // ------------------------------------------ pool growth, compaction

    fn growth_estimated() {
        let what = "60 frames, each after one 2 × 1 pixel rectangle";
        let size = SurfaceSize::new(128, 64);
        let mut r = fresh();
        r.force_pool_capacity(4096, 8);
        let mut cpu = CpuRenderer::new();
        let (mut fills, mut ids, mut cpu_ids) = (Vec::new(), Vec::new(), Vec::new());
        for k in 0..60 {
            let (x, y) = (k % 20 * 6, k / 20 * 4);
            let f = fill(rect(x, y, x + 2, y + 1), FillRule::NonZero);
            ids.push(
                r.rasterize(&f)
                    .unwrap_or_else(|e| panic!("{what}: rasterize {k}: {e}")),
            );
            cpu_ids.push(cpu.rasterize(&f).expect("cpu rasterize"));
            fills.push(f);
            let frame = format!("{what}: frame {k}");
            assert_render_cpu(&frame, &mut r, &ids, &mut cpu, &cpu_ids, size);
        }
        assert!(r.pool_log().grows >= 1, "{what}: the pool did not grow");
        let batches: Vec<&[PreparedFill]> = fills.chunks(1).collect();
        assert_pools_equal(what, &r.pool(), &model_pool(&batches));
    }

    /// The estimate is checked after each render, before the next flush
    /// grows the pool from it.
    fn growth_estimated_chunked() {
        let what = "24 frames, each after one chunked 2 × 4 pixel rectangle";
        let size = SurfaceSize::new(128, 64);
        let fills: Vec<PreparedFill> = (0..24)
            .map(|k| {
                let (x, y) = (k % 20 * 6, k / 20 * 6);
                fill(rect(x, y, x + 2, y + 4), FillRule::NonZero)
            })
            .collect();
        let capacity = fills.iter().map(piece_bound).min().expect("fills") / 3;
        assert!(capacity >= 1, "{what}: a piece capacity of {capacity}");
        let mut r = fresh();
        r.force_pool_capacity(4096, 8);
        r.force_piece_capacity(capacity as u32);
        let mut cpu = CpuRenderer::new();
        let (mut ids, mut cpu_ids) = (Vec::new(), Vec::new());
        for (k, f) in fills.iter().enumerate() {
            let frame = format!("{what}: frame {k}");
            assert!(piece_bound(f) > capacity, "{frame}: not chunked");
            ids.push(
                r.rasterize(f)
                    .unwrap_or_else(|e| panic!("{frame}: rasterize: {e}")),
            );
            cpu_ids.push(cpu.rasterize(f).expect("cpu rasterize"));
            let tile = TileSize::T16;
            let mut got = Target::new(size);
            r.render(&frame_of(&ids, size), tile, &mut got)
                .unwrap_or_else(|e| panic!("{frame}: render: {e}"));
            let batches: Vec<&[PreparedFill]> = fills[..=k].chunks(1).collect();
            let model = model_pool(&batches).state;
            let (entries, row_words) = r.pool_estimated_ends();
            assert!(
                row_words >= u64::from(model.row_end),
                "{frame}: estimated row end {row_words} below the model's {}",
                model.row_end
            );
            assert!(
                entries >= u64::from(model.entry_end),
                "{frame}: estimated entry end {entries} below the model's {}",
                model.entry_end
            );
            let mut want = Target::new(size);
            cpu.render(&frame_of(&cpu_ids, size), tile, &mut want)
                .unwrap_or_else(|e| panic!("{frame}: cpu render: {e}"));
            let cmp = compare_exact(&got, &want);
            assert!(cmp.equal(), "{frame}: differs from cpu: {cmp}");
        }
        assert!(r.pool_log().grows >= 1, "{what}: the pool did not grow");
        let batches: Vec<&[PreparedFill]> = fills.chunks(1).collect();
        assert_pools_equal(what, &r.pool(), &model_pool(&batches));
    }

    fn growth() {
        let (name, fills, size) = glyph_scene();
        let quarter = fills.len().div_ceil(4);
        let parts: Vec<&[PreparedFill]> = fills.chunks(quarter).collect();
        let first = model_pool(&parts[..1]);
        let what = format!("{name} in {} flushes", parts.len());
        let mut r = fresh();
        r.force_pool_capacity(first.state.entry_end.max(1), first.state.row_end.max(1));
        let mut ids = Vec::new();
        for (k, part) in parts.iter().enumerate() {
            ids.extend(
                r.rasterize_all(part)
                    .unwrap_or_else(|e| panic!("{what}: rasterize_all {k}: {e}")),
            );
            r.flush();
        }
        let pool = r.pool();
        let log = r.pool_log();
        assert!(log.grows >= 1, "{what}: the pool did not grow");
        assert!(
            log.entry_capacity >= pool.state.entry_end && log.row_capacity >= pool.state.row_end,
            "{what}: capacity {log:?} below the pool's ends {:?}",
            pool.state
        );
        assert_pools_equal(&what, &pool, &model_pool(&parts));
        let mut cpu = CpuRenderer::new();
        let cpu_ids = one_at_a_time(&mut cpu, &fills);
        assert_values_cpu(&what, &mut r, &ids, &mut cpu, &cpu_ids, 0..fills.len());
        assert_render_cpu(&what, &mut r, &ids, &mut cpu, &cpu_ids, size);
    }

    /// Each fill's size in the pool: its entries plus its row words (its
    /// bound's `rows + 1`).
    fn pool_sizes(fills: &[PreparedFill]) -> Vec<(u32, u32)> {
        fills
            .iter()
            .map(|f| {
                let q = queued(std::slice::from_ref(f));
                let entries = rasterize::rasterize(&q[0].segments, q[0].rule)
                    .0
                    .entries
                    .len() as u32;
                (entries, batch_tables(&with_headers(&q, &[0])).row_words)
            })
            .collect()
    }

    /// The live size (entries, row words) of the fills not `released`.
    fn live_size(sizes: &[(u32, u32)], released: &[bool]) -> PoolState {
        let mut s = PoolState::default();
        for (&(e, w), &gone) in sizes.iter().zip(released) {
            if !gone {
                s.entry_end += e;
                s.row_end += w;
            }
        }
        s
    }

    /// After the pool holds only the rasters not `released`: its ends are
    /// their size, their values and a render of them are `cpu`'s, and the
    /// released ids are unknown.
    #[track_caller]
    #[allow(clippy::too_many_arguments)]
    fn check_live(
        what: &str,
        r: &mut MetalRenderer,
        ids: &[RasterId],
        cpu: &mut CpuRenderer,
        cpu_ids: &[RasterId],
        sizes: &[(u32, u32)],
        released: &[bool],
        size: SurfaceSize,
    ) {
        assert_eq!(
            r.pool().state,
            live_size(sizes, released),
            "{what}: the pool's ends after compaction"
        );
        let live: Vec<usize> = (0..ids.len()).filter(|&k| !released[k]).collect();
        assert_values_cpu(what, r, ids, cpu, cpu_ids, live.iter().copied());
        for k in (0..ids.len()).filter(|&k| released[k]) {
            assert_eq!(
                r.raster_value(ids[k]).err(),
                Some(Error::UnknownRaster {
                    raster: ids[k],
                    instance: None
                }),
                "{what}: released fill {k}"
            );
        }
        let a: Vec<RasterId> = live.iter().map(|&k| ids[k]).collect();
        let b: Vec<RasterId> = live.iter().map(|&k| cpu_ids[k]).collect();
        assert_render_cpu(what, r, &a, cpu, &b, size);
    }

    fn holes_exceed_live(sizes: &[(u32, u32)], released: &[bool]) -> bool {
        let live = live_size(sizes, released);
        let all = live_size(sizes, &vec![false; sizes.len()]);
        let holes = (all.entry_end - live.entry_end) + (all.row_end - live.row_end);
        holes > live.entry_end + live.row_end
    }

    fn forced_compaction() {
        let (name, fills, size) = glyph_scene();
        let sizes = pool_sizes(&fills);
        let what = format!("{name}, every third fill released");
        let mut r = fresh();
        let ids = r
            .rasterize_all(&fills)
            .unwrap_or_else(|e| panic!("{what}: rasterize_all: {e}"));
        r.flush();
        let mut cpu = CpuRenderer::new();
        let cpu_ids = one_at_a_time(&mut cpu, &fills);
        let mut released = vec![false; fills.len()];
        for k in (0..fills.len()).step_by(3) {
            r.release(ids[k])
                .unwrap_or_else(|e| panic!("{what}: release of fill {k}: {e}"));
            cpu.release(cpu_ids[k]).expect("cpu release");
            released[k] = true;
        }
        assert!(
            !holes_exceed_live(&sizes, &released),
            "{what}: the releases reach the threshold"
        );
        r.flush();
        assert_eq!(r.pool_log().compactions, 0, "{what}: below the threshold");
        r.force_compaction();
        assert_eq!(r.pool_log().compactions, 1, "{what}: forced");
        check_live(
            &what, &mut r, &ids, &mut cpu, &cpu_ids, &sizes, &released, size,
        );
    }

    fn threshold() {
        let (name, fills, size) = glyph_scene();
        let sizes = pool_sizes(&fills);
        let mut r = fresh();
        let ids = r
            .rasterize_all(&fills)
            .unwrap_or_else(|e| panic!("{name}: rasterize_all: {e}"));
        r.flush();
        let mut cpu = CpuRenderer::new();
        let cpu_ids = one_at_a_time(&mut cpu, &fills);
        let mut released = vec![false; fills.len()];
        for k in 0..fills.len() {
            let what = format!("{name}, fills 0 to {k} released");
            r.release(ids[k])
                .unwrap_or_else(|e| panic!("{what}: release: {e}"));
            cpu.release(cpu_ids[k]).expect("cpu release");
            released[k] = true;
            r.flush();
            let compactions = r.pool_log().compactions;
            if !holes_exceed_live(&sizes, &released) {
                assert_eq!(compactions, 0, "{what}: below the threshold");
                continue;
            }
            assert_eq!(compactions, 1, "{what}: past the threshold");
            check_live(
                &what, &mut r, &ids, &mut cpu, &cpu_ids, &sizes, &released, size,
            );
            return;
        }
        panic!("{name}: the releases never passed the threshold");
    }

    fn header_slots() {
        let mut fills: Vec<PreparedFill> = (0..1024)
            .map(|k| {
                let (x, y) = (k % 64 * 4, k / 64 * 2);
                fill(rect(x, y, x + 2, y + 1), FillRule::NonZero)
            })
            .collect();
        fills.push(fill(rect(300, 0, 302, 3000), FillRule::NonZero));
        let what = "1024 short rasters and one tall one";
        let want = model_pool(&[&fills]);
        let mut r = fresh();
        r.force_pool_capacity(want.state.entry_end, 1);
        let ids = r
            .rasterize_all(&fills)
            .unwrap_or_else(|e| panic!("{what}: rasterize_all: {e}"));
        r.flush();
        let log = r.pool_log();
        assert_eq!(log.header_capacity, 2048, "{what}: header slots");
        assert!(
            log.row_capacity >= 4 * log.header_capacity,
            "{what}: row words {log:?}"
        );
        assert_pools_equal(what, &r.pool(), &want);
        let mut cpu = CpuRenderer::new();
        let cpu_ids = one_at_a_time(&mut cpu, &fills);
        let n = fills.len();
        assert_values_cpu(what, &mut r, &ids, &mut cpu, &cpu_ids, [0, n - 2, n - 1]);
    }
}
