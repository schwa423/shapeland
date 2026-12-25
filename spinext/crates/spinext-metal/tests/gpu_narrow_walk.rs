// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Step n2 on the GPU: the rasterize kernels' walk (`walk()` in
//! `rasterize.metal`, reached by `raster_count`, `raster_emit` and
//! `batch_emit`) on segments on both sides of the condition under which
//! it may run in 32 bits (`narrow_walk`'s `stated_condition`: |dx|·|dy| <
//! 2^31 within R7, and no band piece of 2^13 or wider) and at it, through
//! every entry point that reaches the walk, as cases of the GPU harness
//! (`harness`, described in `gpu.rs`): each in a child process under API
//! and shader validation, killed at its timeout, run only when
//! `SPINEXT_REQUIRE_METAL=1` is set (D-21) and otherwise printing a skip
//! line and passing.
//!
//! The fills are `narrow_walk::family_fills()`: every segment of 30 spans
//! (short, long, steep, shallow, vertical, horizontal; products just
//! below, at and above 2^31; up to 2^21 on an axis) in each direction,
//! across the origin and touching R7's ends, each alone, in triangles
//! with a vertical and a horizontal edge, all of a span in one fill, and
//! the boundary spans together in one EvenOdd fill. None is ignored: the
//! step changes no behaviour, so each passes today.
//!
//! - `narrow_walk/values`: through `Renderer` (`rasterize_all`, then one
//!   `rasterize` a fill on a second renderer), every raster's value and
//!   entry count equal `cpu`'s, the queue cut into several chains and no
//!   fill chunked.
//! - `narrow_walk/pixels`: each raster placed three times on a 96 × 64
//!   surface (the first segment's middle at the surface's centre, at its
//!   top-left corner and at its bottom-right corner, so long segments
//!   cross every edge), at tile sizes 4, 8 and 16: `metal`'s pixels equal
//!   `cpu`'s.
//! - `narrow_walk/batch_stage`: `run_batch_items` (`raster_count`,
//!   `batch_emit`) of the fills packed into chains, and of each fill of
//!   fewer than 2^16 pieces alone, equals the model's `rasterize_batch`
//!   byte for byte in every buffer (items, counts, pieces after emit and
//!   after the sort, the pool), and its pieces and entries are `cpu`'s.
//! - `narrow_walk/single_fill`: `run_rasterize` (`raster_count`,
//!   `raster_emit`) of each fill equals the model's emit, sort and reduce
//!   byte for byte, and its pieces and entries are `cpu`'s.
//! - `narrow_walk/chunked`: with the piece capacity forced to 4,096 the
//!   long fills are rasterized in chunks (`raster_emit`) and the short
//!   ones in chains: every value `cpu`'s.
//! - `narrow_walk/flat`: each sloped segment's triangle, and the first
//!   one's reversed, as flat paths placed with A = 2^39·I: through
//!   `rasterize_placed_all` in flat chains (the GPU's segments into
//!   `batch_emit`), every value `cpu`'s and no bound overflow; and the
//!   boundary spans' triangles through `run_flat_chains` in one chain,
//!   unforced and with the keys forced to half their pieces (`walk()`'s
//!   `cap` skipping writes), equal to the model's stage and keys with
//!   every guard word intact.
//!
//! Each case catches a 32-bit walk that differs from the 64-bit one on a
//! segment it takes (a wrong cut, start or piece field), a condition that
//! sends a segment it cannot hold to the 32-bit walk (the spans above
//! 2^31 and the flat ones overflow it: `model_narrow_walk.rs`), and a
//! split that drops, repeats or reorders a cell run's pieces, in the entry point the
//! case names. `gpu_bounded_loops.rs` does not reach `walk()`: its loop
//! is bounded by the constant 2·`ITEM_CELLS`, not by a count a kernel
//! writes; the `cap` clamp in each walk is reached here (`flat`) and by
//! `gpu_flat_bounds.rs`.

mod harness;
mod narrow_walk;
mod stage_check;

mod flat_common;

use std::env;
use std::time::Duration;

use harness::{CASE_VAR, run_in_child};

const MIN: u64 = 60;

/// Several hundred fills, some of 2^17 pieces, on two renderers and `cpu`.
const FILLS: Duration = Duration::from_secs(10 * MIN);
/// The same fills rendered three times each at three tile sizes.
const PIXELS: Duration = Duration::from_secs(20 * MIN);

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

/// Values and entries through `Renderer`, batched and one at a time.
#[test]
fn values_equal_cpu() {
    run_in_child("narrow_walk/values", FILLS);
}

/// Pixels with the segments across the surface's edges.
#[test]
fn pixels_equal_cpu() {
    run_in_child("narrow_walk/pixels", PIXELS);
}

/// The batch chain's stage outputs.
#[test]
fn batch_stage_equals_the_model() {
    run_in_child("narrow_walk/batch_stage", FILLS);
}

/// The per-fill rasterize's stage outputs.
#[test]
fn single_fill_stage_equals_the_model() {
    run_in_child("narrow_walk/single_fill", FILLS);
}

/// Fills rasterized in chunks beside fills in chains.
#[test]
fn chunked_fills_equal_cpu() {
    run_in_child("narrow_walk/chunked", FILLS);
}

/// Flat fills in flat chains, and one chain's stage and keys.
#[test]
fn flat_chains_equal_cpu_and_the_model() {
    run_in_child("narrow_walk/flat", FILLS);
}

#[cfg(target_os = "macos")]
mod cases {
    use objc2::rc::autoreleasepool;
    use spinext_core::flat_renderer::FlatRenderer;
    use spinext_core::layout::Segment as LayoutSegment;
    use spinext_core::{
        Color, FlatPath, Frame, Instance, Placed, PreparedFill, RasterId, Rect, Renderer,
        SurfaceSize, Target, TileSize, transform_flat,
    };
    use spinext_cpu::CpuRenderer;
    use spinext_metal::metal::MTLCreateSystemDefaultDevice;
    use spinext_metal::model::batch::batch_tables;
    use spinext_metal::model::flat::{
        FlatStageOutput, flat_batch, flat_chain_keys, flat_stage, flat_tables,
    };
    use spinext_metal::model::pool::PoolBuffers;
    use spinext_metal::model::rasterize;
    use spinext_metal::model::testing::{
        FillSegments, batch_items, count_item_pieces, item_counts, rasterize_batch,
    };
    use spinext_metal::msl::{RC_FLAT_TOTAL, RC_KEYS, RC_OVERFLOW};
    use spinext_metal::renderer::MetalRenderer;
    use spinext_metal::renderer::testing::{Hooks, Stages};
    use spinext_testkit::compare::compare_exact;

    use super::flat_common::{NO_RESERVE, UNIT, assert_stage_eq, flat_of, word};
    use super::harness::{NO_DEVICE, PASSED};
    use super::narrow_walk::{SPANS, family_fills, piece_bound, span_segments, triangle};
    use super::stage_check::{
        assert_buffers_equal, batch_buffers, item_buffers, pool_buffers, rasterize_buffers,
    };

    pub fn run(case: &str) {
        if MTLCreateSystemDefaultDevice().is_none() {
            println!("{NO_DEVICE}");
            return;
        }
        autoreleasepool(|_| match case {
            "narrow_walk/values" => values(),
            "narrow_walk/pixels" => pixels(),
            "narrow_walk/batch_stage" => batch_stage(),
            "narrow_walk/single_fill" => single_fill(),
            "narrow_walk/chunked" => chunked(),
            "narrow_walk/flat" => flat(),
            _ => panic!("unknown GPU case {case}"),
        });
        println!("{PASSED}: {case}");
    }

    fn renderer() -> MetalRenderer {
        <MetalRenderer as Hooks>::with_stages(Stages::All).expect("a Metal device")
    }

    /// The fills and `cpu` holding each, in order.
    fn on_cpu() -> (Vec<(String, PreparedFill)>, CpuRenderer, Vec<RasterId>) {
        let fills = family_fills();
        let mut cpu = CpuRenderer::new();
        let ids = fills
            .iter()
            .map(|(name, f)| {
                cpu.rasterize(f)
                    .unwrap_or_else(|e| panic!("{name}: cpu: {e}"))
            })
            .collect();
        (fills, cpu, ids)
    }

    /// Requires `r`'s rasters `got` to have `cpu`'s values of `want`.
    #[track_caller]
    fn assert_values(
        what: &str,
        fills: &[(String, PreparedFill)],
        r: &mut dyn Renderer,
        got: &[RasterId],
        cpu: &mut CpuRenderer,
        want: &[RasterId],
    ) {
        assert_eq!(got.len(), fills.len(), "{what}: ids");
        for (((name, _), &g), &w) in fills.iter().zip(got).zip(want) {
            let gv = r
                .raster_value(g)
                .unwrap_or_else(|e| panic!("{what}, {name}: raster_value: {e}"));
            let wv = cpu.raster_value(w).expect("held");
            let entries = cpu.raster_counts(w).expect("held").entries;
            assert_eq!(gv.len() as u64, entries, "{what}, {name}: entries");
            assert!(
                gv == wv,
                "{what}, {name}: the raster value differs from cpu's"
            );
        }
    }

    fn values() {
        let (fills, mut cpu, want) = on_cpu();
        let prepared: Vec<PreparedFill> = fills.iter().map(|(_, f)| f.clone()).collect();
        let mut a = renderer();
        let batched = a.rasterize_all(&prepared).expect("valid fills");
        a.flush();
        let log = a.flush_log();
        assert!(log.chains >= 2, "the queue in {} chains", log.chains);
        assert_eq!(log.chunked_fills, 0, "chunked fills");
        assert_values("rasterize_all", &fills, &mut a, &batched, &mut cpu, &want);
        let mut b = renderer();
        let single: Vec<RasterId> = prepared
            .iter()
            .map(|f| b.rasterize(f).expect("a valid fill"))
            .collect();
        assert_values("rasterize", &fills, &mut b, &single, &mut cpu, &want);
    }

    // -------------------------------------------------------------- pixels

    const W: u32 = 96;
    const H: u32 = 64;

    /// The pixel holding the middle of `f`'s first segment.
    fn middle(f: &PreparedFill) -> (i32, i32) {
        let s = &f.segments[0];
        let mid = |a: i32, b: i32| ((i64::from(a) + i64::from(b)) / 2).div_euclid(32) as i32;
        (mid(s.x0, s.x1), mid(s.y0, s.y1))
    }

    /// `raster` three times: with `at` at the centre of the surface, at
    /// its top-left corner and at its bottom-right corner.
    fn frame(raster: RasterId, at: (i32, i32)) -> Frame {
        let mut f = Frame::new(SurfaceSize::new(W, H), Color::new(10, 20, 30, 255));
        let (w, h) = (W as i32, H as i32);
        let colors = [
            Color::new(200, 0, 0, 200),
            Color::new(0, 180, 0, 255),
            Color::new(0, 0, 120, 160),
        ];
        for ((x, y), color) in [(w / 2, h / 2), (0, 0), (w, h)].into_iter().zip(colors) {
            f.instances.push(Instance {
                raster,
                dx: x - at.0,
                dy: y - at.1,
                color,
                opacity: 230,
                clip: Rect::new(-1 << 20, -1 << 20, 1 << 20, 1 << 20),
                group: 0,
            });
        }
        f
    }

    fn pixels() {
        let (fills, mut cpu, want) = on_cpu();
        let prepared: Vec<PreparedFill> = fills.iter().map(|(_, f)| f.clone()).collect();
        let mut r = renderer();
        let got = r.rasterize_all(&prepared).expect("valid fills");
        for (((name, f), &g), &w) in fills.iter().zip(&got).zip(&want) {
            let at = middle(f);
            for tile in TileSize::ALL {
                let what = format!("{name}, T{}", tile.pixels());
                let mut a = Target::new(SurfaceSize::new(W, H));
                r.render(&frame(g, at), tile, &mut a)
                    .unwrap_or_else(|e| panic!("{what}: metal: {e}"));
                let mut b = Target::new(SurfaceSize::new(W, H));
                cpu.render(&frame(w, at), tile, &mut b)
                    .unwrap_or_else(|e| panic!("{what}: cpu: {e}"));
                let cmp = compare_exact(&a, &b);
                assert!(cmp.equal(), "{what}: pixels differ: {cmp}");
            }
        }
    }

    // ---------------------------------------------------------- the stages

    /// Fills in the rasterize stage's format.
    struct Queued {
        name: String,
        segments: Vec<LayoutSegment>,
        rule: u32,
        pieces: u64,
        entries: u64,
        bound: u64,
    }

    fn queued() -> Vec<Queued> {
        let (fills, cpu, ids) = on_cpu();
        fills
            .into_iter()
            .zip(ids)
            .map(|((name, f), id)| {
                let counts = cpu.raster_counts(id).expect("held");
                Queued {
                    name,
                    segments: rasterize::segments_of(&f),
                    rule: rasterize::rule_word(f.rule),
                    pieces: counts.pieces,
                    entries: counts.entries,
                    bound: piece_bound(&f),
                }
            })
            .collect()
    }

    /// One chain of `q` on the GPU against the model, byte for byte, with
    /// the chain's pieces and the pool's entries `cpu`'s.
    fn check_batch(r: &mut MetalRenderer, what: &str, q: &[&Queued]) {
        let fs: Vec<FillSegments<'_>> = q
            .iter()
            .enumerate()
            .map(|(n, q)| FillSegments {
                segments: &q.segments,
                rule: q.rule,
                header: n as u32,
            })
            .collect();
        let batch = batch_tables(&fs);
        let want_items = batch_items(&batch.segments);
        let want_counts = item_counts(&batch);
        let mut want_pool = PoolBuffers::default();
        let want = rasterize_batch(&fs, &mut want_pool);
        let mut got_pool = PoolBuffers::default();
        let (got, items, counts) = r.run_batch_items(&fs, &mut got_pool);
        assert_buffers_equal(
            what,
            &item_buffers(&items, &counts),
            &item_buffers(&want_items, &want_counts),
        );
        assert_buffers_equal(what, &batch_buffers(&got), &batch_buffers(&want));
        assert_buffers_equal(what, &pool_buffers(&got_pool), &pool_buffers(&want_pool));
        let pieces: u64 = q.iter().map(|q| q.pieces).sum();
        let entries: u64 = q.iter().map(|q| q.entries).sum();
        assert_eq!(got.pieces.len() as u64, pieces, "{what}: pieces");
        assert_eq!(
            u64::from(got_pool.state.entry_end),
            entries,
            "{what}: entries"
        );
    }

    /// The bound a chain of `run_batch` is packed under.
    const CHAIN_BOUND: u64 = 1 << 20;

    fn batch_stage() {
        let all = queued();
        let mut r = renderer();
        let mut chain: Vec<&Queued> = Vec::new();
        let mut bound = 0;
        let mut chains = 0;
        for q in &all {
            let b = q.bound;
            if b < 1 << 16 {
                check_batch(&mut r, &format!("{} alone", q.name), &[q]);
            }
            if !chain.is_empty() && bound + b > CHAIN_BOUND {
                check_batch(&mut r, &format!("chain {chains}"), &chain);
                chains += 1;
                chain.clear();
                bound = 0;
            }
            chain.push(q);
            bound += b;
        }
        check_batch(&mut r, &format!("chain {chains}"), &chain);
        assert!(chains >= 2, "{} chains", chains + 1);
    }

    fn single_fill() {
        let mut r = renderer();
        for q in queued() {
            let pieces = rasterize::emit_pieces(&q.segments);
            let sorted = rasterize::sort_pieces(&pieces);
            let raster = rasterize::reduce(&sorted, q.rule);
            let got = r.run_rasterize(&q.segments, q.rule);
            assert_buffers_equal(
                &q.name,
                &rasterize_buffers(&got.pieces, &got.sorted_pieces, &got.raster),
                &rasterize_buffers(&pieces, &sorted, &raster),
            );
            assert_eq!(got.pieces.len() as u64, q.pieces, "{}: pieces", q.name);
            assert_eq!(
                got.raster.entries.len() as u64,
                q.entries,
                "{}: entries",
                q.name
            );
        }
    }

    fn chunked() {
        let (fills, mut cpu, want) = on_cpu();
        let prepared: Vec<PreparedFill> = fills.iter().map(|(_, f)| f.clone()).collect();
        let mut r = renderer();
        r.force_piece_capacity(4096);
        let got = r.rasterize_all(&prepared).expect("valid fills");
        r.flush();
        let log = r.flush_log();
        let over = prepared.iter().filter(|f| piece_bound(f) > 4096).count() as u32;
        assert!(over >= 20, "{over} fills over the capacity");
        assert!(
            log.chunked_fills >= 20,
            "{} fills chunked",
            log.chunked_fills
        );
        assert!(log.chains >= 1, "chains");
        assert_values("chunked", &fills, &mut r, &got, &mut cpu, &want);
    }

    // ---------------------------------------------------------------- flat

    /// The flat path of the triangle with corners `p`.
    fn flat_triangle(p: [[i32; 2]; 3]) -> FlatPath {
        flat_of(p.to_vec(), vec![3])
    }

    /// Each sloped segment's triangle (x0, y0), (x1, y1), (x0, y1), and
    /// the first segment's of each span reversed, (x1, y1), (x0, y0),
    /// (x1, y0); with `small`, only the spans within 2^17.
    fn flat_cases(small: bool) -> Vec<(String, FlatPath)> {
        let mut out = Vec::new();
        for (adx, ady) in SPANS {
            if adx == 0 || ady == 0 || (small && (adx >= 1 << 17 || ady >= 1 << 17)) {
                continue;
            }
            for (k, s) in span_segments(adx, ady).iter().enumerate() {
                let t = triangle(s);
                out.push((
                    format!("{adx} × {ady} #{k}"),
                    flat_triangle([[t[0].x0, t[0].y0], [t[1].x0, t[1].y0], [t[2].x0, t[2].y0]]),
                ));
                if k == 0 {
                    out.push((
                        format!("{adx} × {ady} #0 reversed"),
                        flat_triangle([[s.x1, s.y1], [s.x0, s.y0], [s.x1, s.y0]]),
                    ));
                }
            }
        }
        out
    }

    /// The pieces the first `k` items of the stage's only chain emit.
    fn pieces_of_items(stage: &FlatStageOutput, k: usize) -> u32 {
        let chain = &stage.tables.chains[0];
        stage.items[chain.item_base as usize..]
            .iter()
            .take(k)
            .map(|i| {
                let s = &stage.segments[(chain.segment_base + i.segment) as usize];
                count_item_pieces(s, i.first, spinext_core::layout::ITEM_CELLS)
            })
            .sum()
    }

    fn flat() {
        // Every triangle through the renderer's flat chains.
        let cases = flat_cases(false);
        let mut r = renderer();
        let pairs: Vec<_> = cases
            .iter()
            .map(|(name, f)| {
                let id = r
                    .upload_flat(f)
                    .unwrap_or_else(|e| panic!("{name}: upload: {e:?}"));
                (id, UNIT)
            })
            .collect();
        let ids = r.rasterize_placed_all(&pairs).expect("valid placements");
        r.flush();
        let log = r.flush_log();
        assert_eq!(log.flat_fills as usize, cases.len(), "flat fills");
        assert!(log.flat_chains >= 1, "flat chains");
        let mut cpu = CpuRenderer::new();
        for ((name, f), id) in cases.iter().zip(ids) {
            let reference = transform_flat(f, &UNIT);
            let want = cpu.rasterize(&reference).expect("cpu");
            let gv = r.raster_value(id).expect("held");
            assert!(
                gv == cpu.raster_value(want).expect("held"),
                "{name}: the flat raster differs from cpu's"
            );
        }
        assert_eq!(r.bound_overflows(), 0, "bound_overflows");

        // The boundary spans' triangles in one chain, at the stage.
        let small = flat_cases(true);
        let fills: Vec<(&FlatPath, Placed)> = small.iter().map(|(_, f)| (f, UNIT)).collect();
        let n = fills.len();
        let model = flat_stage(flat_tables(&fills, &[n], NO_RESERVE));
        let free = r.run_flat_chains(&fills, &[n]);
        assert_stage_eq("unforced", &free.stage, &model);
        assert!(free.guards_intact, "unforced: a guard word changed");
        assert_eq!(free.keys.len(), 1, "one chain");
        let chain_keys = |out: &FlatStageOutput| {
            let b = flat_batch(&fills, &[n], out, 0);
            flat_chain_keys(&b, out.tables.chains[0].piece_bound)
        };
        assert!(free.keys[0] == chain_keys(&model), "unforced: keys differ");
        let pieces = word(&free.rc[0][..], RC_KEYS);
        let total = word(&model.rc[0][..], RC_FLAT_TOTAL) as usize;
        assert_eq!(pieces, pieces_of_items(&model, total), "unforced: RC_KEYS");
        let half = [pieces / 2, u32::MAX];
        r.force_flat_reserve(half[0], half[1]);
        let got = r.run_flat_chains(&fills, &[n]);
        let want = flat_stage(flat_tables(&fills, &[n], half));
        assert_stage_eq("keys halved", &got.stage, &want);
        assert!(got.guards_intact, "keys halved: a guard word changed");
        assert_eq!(
            word(&got.rc[0][..], RC_KEYS),
            half[0],
            "keys halved: RC_KEYS"
        );
        assert_eq!(
            word(&got.rc[0][..], RC_OVERFLOW),
            1,
            "keys halved: RC_OVERFLOW"
        );
        assert!(got.keys[0] == chain_keys(&want), "keys halved: keys differ");
        r.force_flat_reserve(u32::MAX, u32::MAX);
    }
}
