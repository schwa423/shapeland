// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `Intermediates` on `metal` (design/015, "The calls", step rl0-t), as
//! cases of the GPU harness (`harness`, described in `gpu.rs`): in a
//! child process under API and shader validation, killed at its timeout,
//! run only when `SPINEXT_REQUIRE_METAL=1` is set (D-21) and otherwise
//! printing a skip line and passing.
//!
//! - `bytes`, exact: once a raster's value has been read, `bytes` is
//!   exact and equals the canonical size computed from the value (16 per
//!   entry, 4 per row start with rows + 1 starts over the span of rows
//!   holding entries, 32 for the header), for every fill of the
//!   multi-app Glyph scene and of the corpus (skipped with a note when
//!   the corpus is absent and `SPINEXT_REQUIRE_CORPUS` is unset). This
//!   equality fails on `metal`, which counts the rows of the fill's row
//!   bound rather than those holding entries, so it is split: the
//!   `*_entries` cases require `bytes` exact, at least the formula, its
//!   entry term the value's and its row starts within the fill's row
//!   bound; the `*_exact` cases, full equality, are ignored ("rl0: metal
//!   rows").
//! - `bytes`, bound: while a fill is queued, and again after a flush not
//!   waited for has placed it but before anything read its size back,
//!   `bytes` is not exact and is at least the exact size read afterwards;
//!   for a chunked fill (the piece capacity forced below its bound) and
//!   the chained fills beside it, and for the Glyph scene's fills. No
//!   `bytes` call counts a wait in the thread's `Tally`.
//! - The trait against the inherent methods: through rasterize, flush,
//!   render in place, wait and release, `Intermediates::completed`,
//!   `ready_at` and `wait_until` give what `MetalRenderer`'s own give at
//!   the same points; `ready_at` and `bytes` of a released id and of one
//!   never given are `UnknownRaster`.
//! - `spinext_metal::renderer::TimelineValue` (macOS) and
//!   `spinext_metal::model::timeline::TimelineValue` are the core type
//!   (no GPU).
//!
//! Mutations checked (each applied to `spinext-metal/src/renderer.rs`
//! alone, CPU-side arithmetic only, then restored):
//! - The bound of a queued fill (not chunked) halved fails `bytes_bound`
//!   (a bound below the size).
//! - `bytes` claiming `exact` while queued (not chunked) fails
//!   `bytes_bound`.

mod harness;
mod stage_check;

use std::env;
use std::time::Duration;

use harness::{CASE_VAR, run_in_child};

/// A few small fills, or the Glyph scene.
const SMALL: Duration = Duration::from_secs(5 * 60);
/// Every corpus file, under shader validation.
const CORPUS: Duration = Duration::from_secs(20 * 60);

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

/// Exact `bytes` equal to the formula for every fill of the Glyph scene.
#[test]
#[ignore = "rl0: metal rows"]
fn glyph_bytes_exact() {
    run_in_child("intermediates/glyph_exact", SMALL);
}

/// Exact `bytes` for every fill of the Glyph scene, at least the formula,
/// its entry term the value's and its row starts within the fill's row
/// bound.
#[test]
fn glyph_bytes_entries() {
    run_in_child("intermediates/glyph_entries", SMALL);
}

/// Exact `bytes` equal to the formula for every fill of the corpus.
#[test]
#[ignore = "rl0: metal rows"]
fn corpus_bytes_exact() {
    run_in_child("intermediates/corpus_exact", CORPUS);
}

/// Exact `bytes` for every fill of the corpus, at least the formula, its
/// entry term the value's and its row starts within the fill's row bound.
#[test]
fn corpus_bytes_entries() {
    run_in_child("intermediates/corpus_entries", CORPUS);
}

/// A bound, not exact and at least the exact size, while queued and
/// while placed but not read back; no wait counted.
#[test]
fn bytes_bound() {
    run_in_child("intermediates/bound", SMALL);
}

/// The trait's queries equal the inherent methods'.
#[test]
fn trait_equals_inherent() {
    run_in_child("intermediates/trait", SMALL);
}

/// The model's `TimelineValue` is the core type: a function taking one
/// accepts the other.
#[test]
fn model_timeline_value_is_the_core_type() {
    fn core(v: spinext_core::TimelineValue) -> u64 {
        v.get()
    }
    fn model(v: spinext_metal::model::timeline::TimelineValue) -> u64 {
        v.get()
    }
    let a = spinext_core::TimelineValue::new(5);
    let c = spinext_metal::model::timeline::TimelineValue::new(7);
    assert_eq!([core(c), model(a)], [7, 5]);
    let same: [spinext_core::TimelineValue; 2] = [a, c];
    assert!(same[0] < same[1]);
}

/// The renderer's `TimelineValue` (macOS only, where the renderer is
/// built) is the core type: a function taking one accepts the others.
#[cfg(target_os = "macos")]
#[test]
fn renderer_timeline_value_is_the_core_type() {
    fn core(v: spinext_core::TimelineValue) -> u64 {
        v.get()
    }
    fn renderer(v: spinext_metal::renderer::TimelineValue) -> u64 {
        v.get()
    }
    fn model(v: spinext_metal::model::timeline::TimelineValue) -> u64 {
        v.get()
    }
    let a = spinext_core::TimelineValue::new(5);
    let b = spinext_metal::renderer::TimelineValue::new(6);
    let c = spinext_metal::model::timeline::TimelineValue::new(7);
    assert_eq!([core(b), core(c)], [6, 7]);
    assert_eq!([renderer(a), renderer(c)], [5, 7]);
    assert_eq!([model(a), model(b)], [5, 6]);
    let same: [spinext_core::TimelineValue; 3] = [a, b, c];
    assert!(same[0] < same[1] && same[1] < same[2]);
}

#[cfg(target_os = "macos")]
mod cases {
    use objc2::rc::autoreleasepool;
    use spinext_core::layout::Segment as LayoutSegment;
    use spinext_core::{
        Color, Error, FillRule, Frame, Intermediates, PreparedFill, RasterBytes, RasterId, Rect,
        Renderer, Segment, SurfaceSize, TileSize, TimelineValue,
    };
    use spinext_metal::metal::{MTLCreateSystemDefaultDevice, tally};
    use spinext_metal::model::batch::{FillSegments, batch_tables};
    use spinext_metal::model::rasterize;
    use spinext_metal::renderer::MetalRenderer;
    use spinext_metal::renderer::testing::Hooks;
    use spinext_testkit::intermediates::{BytesTally, corpus_fills, glyph_fills, tally_fills};

    use super::harness::{NO_DEVICE, PASSED};
    use super::stage_check::{fill, instance, overlap, triangle};

    pub fn run(case: &str) {
        if MTLCreateSystemDefaultDevice().is_none() {
            println!("{NO_DEVICE}");
            return;
        }
        autoreleasepool(|_| match case {
            "intermediates/glyph_exact" => assert_all_equal("metal, Glyph", &glyph()),
            "intermediates/glyph_entries" => assert_entries("metal, Glyph", &glyph()),
            "intermediates/corpus_exact" => {
                if let Some((what, tally)) = corpus() {
                    assert_all_equal(&what, &tally);
                }
            }
            "intermediates/corpus_entries" => {
                if let Some((what, tally)) = corpus() {
                    assert_entries(&what, &tally);
                }
            }
            "intermediates/bound" => bound(),
            "intermediates/trait" => trait_equals_inherent(),
            _ => panic!("unknown GPU case {case}"),
        });
        println!("{PASSED}: {case}");
    }

    const T16: TileSize = TileSize::T16;
    const BACKGROUND: Color = Color::new(10, 10, 10, 255);

    fn fresh() -> MetalRenderer {
        MetalRenderer::new().expect("a Metal device")
    }

    // ------------------------------------------------------- exact

    #[track_caller]
    fn assert_all_equal(what: &str, tally: &BytesTally) {
        println!("{what}: {tally}");
        assert!(tally.rasters > 0, "{what}: no raster checked");
        assert_eq!(tally.not_exact, 0, "{what}: {tally}");
        assert_eq!(tally.differ, 0, "{what}: {tally}");
    }

    /// Exact, the entry term the value's (the whole excess over the
    /// formula is row starts) and the row starts at most the fill's own
    /// row bound + 1; never below the formula. The split of design/015's
    /// equality that holds while `metal` counts the fill's rows rather
    /// than the span of rows holding entries.
    #[track_caller]
    fn assert_entries(what: &str, tally: &BytesTally) {
        println!("{what}: {tally}");
        assert!(tally.rasters > 0, "{what}: no raster checked");
        assert_eq!(tally.not_exact, 0, "{what}: {tally}");
        assert_eq!(tally.below, 0, "{what}: {tally}");
        assert_eq!(tally.not_rows, 0, "{what}: {tally}");
        assert_eq!(tally.rows_within_bound, tally.rasters, "{what}: {tally}");
    }

    fn glyph() -> BytesTally {
        let mut r = fresh();
        tally_fills("Glyph", &mut r, &glyph_fills())
    }

    fn corpus() -> Option<(String, BytesTally)> {
        let files = corpus_fills()?;
        let mut r = fresh();
        let mut tally = BytesTally::default();
        for (name, fills) in &files {
            tally.merge(&tally_fills(name, &mut r, fills));
        }
        Some((format!("metal, corpus ({} files)", files.len()), tally))
    }

    // ------------------------------------------------------- bound

    /// R20's largest coordinate.
    const M: i32 = 1 << 20;

    /// A triangle over the whole of R20's range: over any small piece
    /// capacity, so chunked.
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

    /// The piece bound of `f` alone, as a flush computes it.
    fn piece_bound(f: &PreparedFill) -> u64 {
        let segments: Vec<LayoutSegment> = rasterize::segments_of(f);
        batch_tables(&[FillSegments {
            segments: &segments,
            rule: rasterize::rule_word(f.rule),
            header: 0,
        }])
        .pieces_bound
    }

    /// `bytes` of each of `ids`, requiring that the calls count no wait.
    #[track_caller]
    fn bytes_unwaited(what: &str, r: &MetalRenderer, ids: &[RasterId]) -> Vec<RasterBytes> {
        let start = tally();
        let got: Vec<RasterBytes> = ids
            .iter()
            .map(|&id| {
                r.bytes(id)
                    .unwrap_or_else(|e| panic!("{what}: bytes({id:?}): {e}"))
            })
            .collect();
        let waits = tally().since(start).waits;
        assert_eq!(waits, 0, "{what}: bytes counted {waits} waits");
        got
    }

    /// On `r`, which has `fills` rasterized as `ids` and not flushed:
    /// `bytes` while queued, then after `flush_no_wait` (placed, not read
    /// back), is not exact and at least the exact size read after
    /// `raster_value`. Returns the largest
    /// excess of a queued bound and of a placed one over the exact size.
    #[track_caller]
    fn check_bound(
        what: &str,
        r: &mut MetalRenderer,
        fills: &[PreparedFill],
        ids: &[RasterId],
    ) -> (u64, u64) {
        assert_eq!(r.queued_fills() as usize, fills.len(), "{what}: queued");
        for &id in ids {
            assert_eq!(r.ready_at(id), Ok(None), "{what}: {id:?} queued");
        }
        let queued = bytes_unwaited(&format!("{what}, queued"), r, ids);
        r.flush_no_wait();
        let log = r.flush_log();
        println!("{what}: {log:?}");
        for &id in ids {
            assert!(
                matches!(r.ready_at(id), Ok(Some(_))),
                "{what}: {id:?} placed by the flush"
            );
        }
        let placed = bytes_unwaited(&format!("{what}, placed"), r, ids);
        let (mut over_queued, mut over_placed) = (0, 0);
        for (k, &id) in ids.iter().enumerate() {
            let value = r
                .raster_value(id)
                .unwrap_or_else(|e| panic!("{what}: raster_value({id:?}): {e}"));
            let exact = r.bytes(id).expect("bytes of a held raster");
            assert!(
                exact.exact,
                "{what}: fill {k}: not exact after raster_value"
            );
            // The exact size against the formula as the entries cases
            // check it (equality is the ignored cases').
            let mut one = BytesTally::default();
            one.add(&format!("{what}, fill {k}"), exact, &value, &fills[k]);
            assert!(
                one.below == 0 && one.rows_within_bound == 1,
                "{what}: fill {k}: the exact size: {one}"
            );
            for (when, b) in [("queued", queued[k]), ("placed", placed[k])] {
                assert!(!b.exact, "{what}: fill {k}: {when}: exact before the read");
                assert!(
                    b.bytes >= exact.bytes,
                    "{what}: fill {k}: {when}: bound {} below the size {}",
                    b.bytes,
                    exact.bytes
                );
            }
            over_queued = over_queued.max(queued[k].bytes - exact.bytes);
            over_placed = over_placed.max(placed[k].bytes - exact.bytes);
        }
        (over_queued, over_placed)
    }

    fn bound() {
        // A chunked fill between two chained ones.
        let big = huge();
        let fills = vec![triangle(), big.clone(), overlap()];
        let capacity = piece_bound(&big) / 3;
        let what = format!("the huge fill at a piece capacity of {capacity}");
        let mut r = fresh();
        r.force_piece_capacity(capacity as u32);
        let ids = r.rasterize_all(&fills).expect("the fills rasterize");
        let over = check_bound(&what, &mut r, &fills, &ids);
        assert_eq!(r.flush_log().chunked_fills, 1, "{what}: one chunked fill");
        println!(
            "{what}: largest excess queued {}, placed {}",
            over.0, over.1
        );

        // The same fills one at a time, on a renderer holding rasters
        // already, so the pool is not empty when they are placed.
        let mut r = fresh();
        r.force_piece_capacity(capacity as u32);
        let held = r.rasterize_all(&fills).expect("the fills rasterize");
        r.flush();
        for (k, f) in fills.iter().enumerate() {
            let what = format!("fill {k} alone after three held");
            let id = r.rasterize(f).expect("rasterize");
            let over = check_bound(&what, &mut r, std::slice::from_ref(f), &[id]);
            println!(
                "{what}: largest excess queued {}, placed {}",
                over.0, over.1
            );
        }
        for id in held {
            r.release(id).expect("release");
        }

        // The Glyph scene's fills, every one chained.
        let fills = glyph_fills();
        let what = format!("the Glyph scene's {} fills", fills.len());
        let mut r = fresh();
        let ids = r.rasterize_all(&fills).expect("the fills rasterize");
        let over = check_bound(&what, &mut r, &fills, &ids);
        assert_eq!(r.flush_log().chunked_fills, 0, "{what}: none chunked");
        println!(
            "{what}: largest excess queued {}, placed {}",
            over.0, over.1
        );
    }

    // ------------------------------------------------------- trait

    #[track_caller]
    fn assert_unknown<T: std::fmt::Debug>(what: &str, got: Result<T, Error>, id: RasterId) {
        match got {
            Err(Error::UnknownRaster { raster, instance }) => {
                assert_eq!(
                    (raster, instance),
                    (id, None),
                    "{what}: the error names the id"
                );
            }
            other => panic!("{what}: {other:?}, not UnknownRaster"),
        }
    }

    /// `completed` through the trait between two inherent reads: it is
    /// between them, and equal to both when they agree (`completed`
    /// polls, so it may advance between the calls).
    #[track_caller]
    fn assert_completed(what: &str, r: &MetalRenderer) {
        let before = MetalRenderer::completed(r);
        let got = Intermediates::completed(r);
        let after = MetalRenderer::completed(r);
        assert!(
            before <= got && got <= after,
            "{what}: completed: inherent {before:?} then {after:?}, trait {got:?}"
        );
    }

    /// `ready_at` through the trait equals the inherent one, for each of
    /// `ids`.
    #[track_caller]
    fn assert_ready_at(what: &str, r: &MetalRenderer, ids: &[RasterId]) {
        for &id in ids {
            assert_eq!(
                Intermediates::ready_at(r, id),
                MetalRenderer::ready_at(r, id),
                "{what}: ready_at({id:?})"
            );
        }
    }

    /// `wait_until(value)` through the trait or not, returning the
    /// `Tally` waits it counted and the completed value after it.
    fn wait(r: &MetalRenderer, value: TimelineValue, by_trait: bool) -> (u64, TimelineValue) {
        let start = tally();
        if by_trait {
            Intermediates::wait_until(r, value);
        } else {
            MetalRenderer::wait_until(r, value);
        }
        (tally().since(start).waits, MetalRenderer::completed(r))
    }

    fn trait_equals_inherent() {
        let what = "trait against inherent";
        let size = SurfaceSize::new(64, 64);
        let mut r = fresh();
        assert_completed(&format!("{what}, fresh"), &r);
        assert_eq!(
            Intermediates::completed(&r),
            TimelineValue::ZERO,
            "{what}: fresh"
        );
        assert_unknown(
            "fresh ready_at",
            Intermediates::ready_at(&r, RasterId(0)),
            RasterId(0),
        );
        assert_unknown(
            "fresh bytes",
            Intermediates::bytes(&r, RasterId(0)),
            RasterId(0),
        );
        assert_eq!(
            wait(&r, TimelineValue::ZERO, true),
            wait(&r, TimelineValue::ZERO, false),
            "{what}: wait_until(0) on a fresh renderer"
        );

        // Two fills flushed by flush(), then two carried by a render.
        let flushed = r
            .rasterize_all(&[triangle(), overlap()])
            .expect("rasterize");
        assert_ready_at(&format!("{what}, queued"), &r, &flushed);
        assert_eq!(Intermediates::ready_at(&r, flushed[0]), Ok(None));
        assert_completed(&format!("{what}, queued"), &r);
        r.flush();
        assert_ready_at(&format!("{what}, flushed"), &r, &flushed);
        assert_completed(&format!("{what}, flushed"), &r);
        let v = MetalRenderer::ready_at(&r, flushed[0])
            .expect("held")
            .expect("flushed");
        assert_eq!(
            wait(&r, v, true),
            wait(&r, v, false),
            "{what}: wait_until of a flushed fill's ready-at"
        );

        let carried = r
            .rasterize_all(&[overlap(), triangle()])
            .expect("rasterize");
        let mut frame = Frame::new(size, BACKGROUND);
        frame.instances = flushed
            .iter()
            .chain(&carried)
            .map(|&id| instance(id, 0, 0, Color::new(0, 120, 200, 255), 0))
            .collect();
        let all: Vec<RasterId> = flushed.iter().chain(&carried).copied().collect();
        assert_ready_at(&format!("{what}, two queued"), &r, &all);
        let token = r
            .render_in_place(&frame, T16, &[Rect::of_surface(size)])
            .expect("render in place");
        let rendered = token.value();
        assert_ready_at(&format!("{what}, rendered"), &r, &all);
        assert_completed(&format!("{what}, rendered"), &r);
        assert_eq!(
            Intermediates::ready_at(&r, carried[0]),
            Ok(Some(rendered)),
            "{what}: carried by the render"
        );
        let (waits, completed) = wait(&r, rendered, true);
        assert_eq!(waits, 1, "{what}: the trait's wait_until counts one wait");
        assert!(completed >= rendered, "{what}: completed {completed:?}");
        assert!(token.is_complete(), "{what}: the token is complete");
        assert_eq!(
            wait(&r, rendered, true),
            wait(&r, rendered, false),
            "{what}: wait_until of a complete value"
        );
        assert_completed(&format!("{what}, waited"), &r);

        // A second render, not waited: completed may lag; the trait reads
        // the same.
        let token = r
            .render_in_place(&frame, T16, &[Rect::new(0, 0, 16, 16)])
            .expect("render in place");
        assert_completed(&format!("{what}, second render"), &r);
        assert_ready_at(&format!("{what}, second render"), &r, &all);
        let (waits, completed) = wait(&r, token.value(), true);
        assert_eq!(waits, 1, "{what}: one wait");
        assert!(
            completed >= token.value(),
            "{what}: completed {completed:?}"
        );

        // Release.
        r.release(flushed[0]).expect("release");
        r.release(carried[1]).expect("release");
        for id in [flushed[0], carried[1], RasterId(1000)] {
            assert_unknown(
                &format!("{what}: ready_at"),
                Intermediates::ready_at(&r, id),
                id,
            );
            assert_unknown(&format!("{what}: bytes"), Intermediates::bytes(&r, id), id);
            assert_unknown(
                &format!("{what}: inherent ready_at"),
                MetalRenderer::ready_at(&r, id),
                id,
            );
        }
        assert_ready_at(&format!("{what}, released"), &r, &[flushed[1], carried[0]]);
        assert_completed(&format!("{what}, released"), &r);
    }
}
