// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rasterize kernels' walk of R24 to R26 (`walk()` in
//! `rasterize.metal`) against the model and against literals, every input
//! dispatched twice, as cases of the GPU harness (`harness`): the two
//! dispatches' buffers equal each other and the model's byte for byte.
//!
//! Both emits skip the keys past the piece bound and then set
//! `RC_OVERFLOW`. The batch chain (`raster_count`, `batch_emit`), its
//! cases under `rule_walk/batch/`:
//!
//! - `worked`: the cases worked by hand in
//!   `spinext/reports/rule-i/cases.md`, their pieces its literals too
//!   (`rule_cases`); example 9.2's triangle, both ways round and on
//!   negative coordinates, and a rectangle.
//! - `limits`: segments on both sides of the narrow walk's width and slope
//!   limits, in every direction and from both ends.
//! - `seeded`: seeded segments over R7's range: flat ones, whose covers lie
//!   past their first column and some of whose cell runs emit nothing,
//!   steep ones, segments through lattice points, and segments on both
//!   sides of the narrow walk's slope and width.
//! - `scenes`: the fills of the generated sequences and of the multi-app
//!   scenes, a batch each.
//! - `guards`: a triangle on each of the worked and limit segments, in a
//!   flat chain, whose hook has guard words past every buffer: with the
//!   keys' buffer and bound at the number of keys the model emits, no
//!   guard word changes, `RC_KEYS` is that number and `RC_OVERFLOW` is 0,
//!   as they are with the buffer at the CPU's bound.
//! - `overflow`: a prepared chain that reserves exactly its keys gives the
//!   raster `cpu` has; one that reserves one key fewer is a panic that
//!   names it, at `flush()` and at `raster_value()`, and counts one
//!   overflow; and the renderer then goes on, its reserve restored.
//!
//! The per-fill chain (`raster_count`, `raster_emit`), under
//! `rule_walk/fill/`: `worked`, `limits` and `seeded` again, and:
//!
//! - `guards`: the worked fills and the limit segments into key buffers
//!   with guard words past the keys reserved. With the CPU's bound
//!   reserved, and with exactly the model's number of keys, the buffers
//!   are the model's, `RC_KEYS` is that number and `RC_OVERFLOW` is 0; with
//!   one key fewer, the first keys are kept, `RC_KEYS` is the reserve and
//!   `RC_OVERFLOW` is 1. No guard word changes in any of them.
//! - `overflow`: a reserve one key short on the renderer's own paths is a
//!   panic that names it, never a raster that lacks pieces: of
//!   `run_rasterize`, whole and in chunks, and, for a fill rasterized in
//!   chunks into the pool, of the read of its value or of the renderer's
//!   drop. At a reserve just large enough each gives the whole raster.
//!
//! Each of these tests first runs `rule_walk/batch/worked`, once for them
//! all, and stops if that fails.
//!
//! Each runs under shader validation and again without it, since
//! validation compiles the kernels to other code.

mod common;
mod flat_common;
mod harness;
mod rule_cases;
mod stage_check;

use std::env;
use std::sync::OnceLock;
use std::time::Duration;

use harness::{CASE_VAR, Validation, run_case};

const TIMEOUT: Duration = Duration::from_secs(5 * 60);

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

/// `case` with shader validation and without it.
fn try_both_ways(case: &str) -> Result<(), String> {
    for validation in [Validation::Full, Validation::ApiOnly] {
        run_case(case, TIMEOUT, validation)
            .map_err(|failure| format!("{validation:?}: {failure}"))?;
    }
    Ok(())
}

#[track_caller]
fn both_ways(case: &str) {
    if let Err(failure) = try_both_ways(case) {
        panic!("{failure}");
    }
}

/// The batch chain's worked cases, run once in this process.
fn batch_worked() -> Result<(), String> {
    static RAN: OnceLock<Result<(), String>> = OnceLock::new();
    RAN.get_or_init(|| try_both_ways("rule_walk/batch/worked"))
        .clone()
}

/// A case of the per-fill chain, once the batch chain's worked cases
/// have passed.
#[track_caller]
fn after_the_batch(case: &str) {
    if let Err(failure) = batch_worked() {
        panic!("{case} not run, the batch chain's worked cases failed: {failure}");
    }
    both_ways(case);
}

#[test]
fn batch_worked_cases_equal_the_literals_and_the_model() {
    if let Err(failure) = batch_worked() {
        panic!("{failure}");
    }
}

#[test]
fn batch_limit_segments_equal_the_model() {
    both_ways("rule_walk/batch/limits");
}

#[test]
fn batch_seeded_segments_equal_the_model() {
    both_ways("rule_walk/batch/seeded");
}

#[test]
fn batch_scenes_equal_the_model() {
    both_ways("rule_walk/batch/scenes");
}

#[test]
fn batch_emit_writes_its_count_and_no_more() {
    both_ways("rule_walk/batch/guards");
}

#[test]
fn batch_overflow_panics() {
    both_ways("rule_walk/batch/overflow");
}

#[test]
fn fill_worked_cases_equal_the_literals_and_the_model() {
    after_the_batch("rule_walk/fill/worked");
}

#[test]
fn fill_limit_segments_equal_the_model() {
    after_the_batch("rule_walk/fill/limits");
}

#[test]
fn fill_emit_writes_its_count_and_no_more() {
    after_the_batch("rule_walk/fill/guards");
}

#[test]
fn fill_overflow_panics() {
    after_the_batch("rule_walk/fill/overflow");
}

#[test]
fn fill_seeded_segments_equal_the_model() {
    after_the_batch("rule_walk/fill/seeded");
}

#[cfg(target_os = "macos")]
mod cases {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    use objc2::rc::autoreleasepool;
    use spinext_core::layout::{RULE_EVEN_ODD, RULE_NON_ZERO, Segment};
    use spinext_core::{FillRule, FlatPath, Placed, PreparedFill, Renderer};
    use spinext_cpu::CpuRenderer;
    use spinext_metal::metal::MTLCreateSystemDefaultDevice;
    use spinext_metal::model::batch::batch_tables;
    use spinext_metal::model::flat::{flat_batch, flat_chain_keys, flat_stage, flat_tables};
    use spinext_metal::model::pool::PoolBuffers;
    use spinext_metal::model::rasterize;
    use spinext_metal::model::testing::{FillSegments, item_counts, rasterize_batch};
    use spinext_metal::msl::{RC_KEYS, RC_OVERFLOW};
    use spinext_metal::renderer::MetalRenderer;
    use spinext_metal::renderer::testing::{Hooks, Stages};
    use spinext_testkit::rng::Rng;

    use super::common::{generated_cases, multiapp_cases, sequence_fills};
    use super::flat_common::{NO_RESERVE, UNIT, assert_stage_eq, flat_of, word};
    use super::harness::{NO_DEVICE, PASSED};
    use super::rule_cases::{by_fill, limit_segments, seg, worked_cases};
    use super::stage_check::{
        assert_buffers_equal, batch_buffers, item_buffers, pool_buffers, rasterize_buffers,
    };

    pub fn run(case: &str) {
        if MTLCreateSystemDefaultDevice().is_none() {
            println!("{NO_DEVICE}");
            return;
        }
        autoreleasepool(|_| match case {
            "rule_walk/batch/worked" => batch_worked(),
            "rule_walk/batch/limits" => batch_limits(),
            "rule_walk/batch/seeded" => batch_seeded(),
            "rule_walk/batch/scenes" => scenes(),
            "rule_walk/batch/guards" => guards(),
            "rule_walk/batch/overflow" => batch_overflow(),
            "rule_walk/fill/worked" => fill_worked(),
            "rule_walk/fill/limits" => {
                check_fill(&mut renderer(), "the limits", &limits_fill());
            }
            "rule_walk/fill/guards" => fill_guards(),
            "rule_walk/fill/overflow" => fill_overflow(),
            "rule_walk/fill/seeded" => {
                let mut r = renderer();
                for (n, fill) in seeded_fills().iter().enumerate() {
                    check_fill(&mut r, &format!("fill {n}"), fill);
                }
            }
            _ => panic!("unknown GPU case {case}"),
        });
        println!("{PASSED}: {case}");
    }

    fn renderer() -> MetalRenderer {
        <MetalRenderer as Hooks>::with_stages(Stages::All).expect("a Metal device")
    }

    type Fill = (Vec<Segment>, u32);

    /// `fills` with header slots 0, 1, 2 and so on.
    fn in_slots(fills: &[Fill]) -> Vec<FillSegments<'_>> {
        fills
            .iter()
            .enumerate()
            .map(|(n, (segments, rule))| FillSegments {
                segments,
                rule: *rule,
                header: n as u32,
            })
            .collect()
    }

    /// `fills` in one chain, twice, against the model. Returns how many
    /// cell runs emitted nothing.
    fn check_batch(r: &mut MetalRenderer, what: &str, fills: &[Fill]) -> usize {
        let fs = in_slots(fills);
        let batch = batch_tables(&fs);
        let counts = item_counts(&batch);
        let mut pool = PoolBuffers::default();
        let want = rasterize_batch(&fs, &mut pool);
        for turn in ["first", "second"] {
            let what = format!("{what}, {turn} dispatch");
            let mut got_pool = PoolBuffers::default();
            let (got, items, got_counts) = r.run_batch_items(&fs, &mut got_pool);
            assert_buffers_equal(
                &what,
                &item_buffers(&items, &got_counts),
                &item_buffers(&batch.items, &counts),
            );
            assert_buffers_equal(&what, &batch_buffers(&got), &batch_buffers(&want));
            assert_buffers_equal(&what, &pool_buffers(&got_pool), &pool_buffers(&pool));
        }
        counts.iter().filter(|&&n| n == 0).count()
    }

    /// One fill through the per-fill kernels, twice, against the model.
    fn check_fill(r: &mut MetalRenderer, what: &str, (segments, rule): &Fill) {
        let pieces = rasterize::emit_pieces(segments);
        let sorted = rasterize::sort_pieces(&pieces);
        let raster = rasterize::reduce(&sorted, *rule);
        for turn in ["first", "second"] {
            let got = r.run_rasterize(segments, *rule);
            assert_buffers_equal(
                &format!("{what}, {turn} dispatch"),
                &rasterize_buffers(&got.pieces, &got.sorted_pieces, &got.raster),
                &rasterize_buffers(&pieces, &sorted, &raster),
            );
        }
    }

    /// Example 9.2 both ways round, here and on negative coordinates, and a
    /// rectangle on grid lines.
    fn example_fills() -> Vec<Fill> {
        let triangle = |ox: i32, oy: i32| {
            vec![
                seg(ox + 16, oy + 8, ox + 147, oy + 58),
                seg(ox + 147, oy + 58, ox + 16, oy + 58),
                seg(ox + 16, oy + 58, ox + 16, oy + 8),
            ]
        };
        let reversed = |s: &[Segment]| -> Vec<Segment> {
            s.iter().map(|s| seg(s.x1, s.y1, s.x0, s.y0)).collect()
        };
        let there = triangle(0, 0);
        let away = triangle(-1000, -777);
        vec![
            (there.clone(), RULE_NON_ZERO),
            (reversed(&there), RULE_NON_ZERO),
            (away.clone(), RULE_EVEN_ODD),
            (reversed(&away), RULE_NON_ZERO),
            (
                vec![
                    seg(32, 32, 96, 32),
                    seg(96, 32, 96, 64),
                    seg(96, 64, 32, 64),
                    seg(32, 64, 32, 32),
                ],
                RULE_NON_ZERO,
            ),
        ]
    }

    /// Each worked case's segment as a fill, in order.
    fn case_fills() -> Vec<Fill> {
        worked_cases()
            .iter()
            .map(|c| (vec![c.segment], RULE_NON_ZERO))
            .collect()
    }

    /// Example 9.2 first and alone, the smallest dispatches of this file;
    /// then the worked cases in one chain, whose pieces after emit
    /// `check_batch` has compared with the model's, against the literals.
    fn batch_worked() {
        let mut r = renderer();
        let fills = example_fills();
        for (n, fill) in fills.iter().enumerate() {
            check_batch(
                &mut r,
                &format!("fill {n} alone"),
                core::slice::from_ref(fill),
            );
        }
        check_batch(&mut r, "all", &fills);
        let fills = case_fills();
        check_batch(&mut r, "the worked cases", &fills);
        let fs = in_slots(&fills);
        let got = r.run_batch(&fs, &mut PoolBuffers::default());
        for (case, got) in worked_cases().iter().zip(by_fill(&got.batch, &got.pieces)) {
            case.check("the batch chain", &got);
        }
    }

    fn fill_worked() {
        let mut r = renderer();
        for (n, fill) in example_fills().iter().enumerate() {
            check_fill(&mut r, &format!("fill {n}"), fill);
        }
        for (case, fill) in worked_cases().iter().zip(case_fills()) {
            check_fill(&mut r, &format!("case {}", case.number), &fill);
            let got: Vec<_> = r
                .run_rasterize(&fill.0, fill.1)
                .pieces
                .into_iter()
                .map(rasterize::unpack_piece)
                .collect();
            case.check("the per-fill chain", &got);
        }
    }

    /// Every limit segment, in one fill.
    fn limits_fill() -> Fill {
        (
            limit_segments().into_iter().map(|(s, _)| s).collect(),
            RULE_NON_ZERO,
        )
    }

    fn batch_limits() {
        let fills: Vec<Fill> = limit_segments()
            .chunks(32)
            .map(|c| (c.iter().map(|&(s, _)| s).collect(), RULE_EVEN_ODD))
            .collect();
        check_batch(&mut renderer(), "the limits", &fills);
    }

    /// The triangle (x0, y0), (x1, y1), (x0, y1) on each limit segment and
    /// on each worked case's but 23, whose 2^16 columns would be most of
    /// the chain's keys.
    fn guard_paths() -> Vec<FlatPath> {
        worked_cases()
            .iter()
            .filter(|c| c.number != 23)
            .map(|c| c.segment)
            .chain(limit_segments().into_iter().map(|(s, _)| s))
            .map(|s| flat_of(vec![[s.x0, s.y0], [s.x1, s.y1], [s.x0, s.y1]], vec![3]))
            .collect()
    }

    fn guards() {
        let paths = guard_paths();
        let fills: Vec<(&FlatPath, Placed)> = paths.iter().map(|f| (f, UNIT)).collect();
        let n = fills.len();
        let free = flat_stage(flat_tables(&fills, &[n], NO_RESERVE));
        let bound = free.tables.chains[0].piece_bound;
        let count = flat_chain_keys(&flat_batch(&fills, &[n], &free, 0), bound).len() as u32;
        assert!(
            u64::from(count) < bound,
            "{count} keys at the bound {bound}"
        );
        let mut r = renderer();
        for (what, reserve) in [
            ("the CPU's bound", NO_RESERVE),
            ("a bound of the keys emitted", [count, u32::MAX]),
        ] {
            let want = flat_stage(flat_tables(&fills, &[n], reserve));
            let batch = flat_batch(&fills, &[n], &want, 0);
            let keys = flat_chain_keys(&batch, want.tables.chains[0].piece_bound);
            assert_eq!(keys.len(), count as usize, "{what}: the model's keys");
            r.force_flat_reserve(reserve[0], reserve[1]);
            for turn in ["first", "second"] {
                let what = format!("{what}, {turn} dispatch");
                let got = r.run_flat_chains(&fills, &[n]);
                assert_stage_eq(&what, &got.stage, &want);
                assert!(got.guards_intact, "{what}: a guard word changed");
                assert_eq!(word(&got.rc[0][..], RC_KEYS), count, "{what}: RC_KEYS");
                assert_eq!(word(&got.rc[0][..], RC_OVERFLOW), 0, "{what}: RC_OVERFLOW");
                assert!(got.keys[0] == keys, "{what}: keys differ");
            }
        }
        r.force_flat_reserve(u32::MAX, u32::MAX);
    }

    fn fill_guards() {
        let mut r = renderer();
        let mut fills = example_fills();
        fills.extend(case_fills());
        fills.push(limits_fill());
        let mut slack = 0;
        for (n, (segments, rule)) in fills.iter().enumerate() {
            let pieces = rasterize::emit_pieces(segments);
            let count = pieces.len() as u32;
            // The reserve, and how many keys it keeps.
            let mut reserves = vec![(u32::MAX, count)];
            if count > 0 {
                reserves.push((count, count));
            }
            if count > 1 {
                reserves.push((count - 1, count - 1));
            }
            for (reserve, kept) in reserves {
                let pieces = &pieces[..kept as usize];
                let sorted = rasterize::sort_pieces(pieces);
                let raster = rasterize::reduce(&sorted, *rule);
                for turn in ["first", "second"] {
                    let what = format!("fill {n}, reserve {reserve}, {turn} dispatch");
                    let got = r.run_rasterize_guarded(segments, *rule, reserve);
                    assert!(got.guards_intact, "{what}: a guard word changed");
                    if reserve == u32::MAX {
                        assert!(got.reserved >= count, "{what}: the bound {}", got.reserved);
                        slack += usize::from(got.reserved > count);
                    } else {
                        assert_eq!(got.reserved, reserve, "{what}: the keys reserved");
                    }
                    assert_eq!(word(&got.rc, RC_KEYS), kept, "{what}: RC_KEYS");
                    assert_eq!(
                        word(&got.rc, RC_OVERFLOW),
                        u32::from(kept < count),
                        "{what}: RC_OVERFLOW"
                    );
                    let out = &got.output;
                    assert_buffers_equal(
                        &what,
                        &rasterize_buffers(&out.pieces, &out.sorted_pieces, &out.raster),
                        &rasterize_buffers(pieces, &sorted, &raster),
                    );
                }
            }
        }
        assert!(slack > 0, "every fill has as many pieces as its bound");
    }

    /// The message of the panic when an emit of a fill or of a prepared
    /// chain found more pieces than its reserve.
    const OVERFLOW: &str = "a fill's pieces exceeded their bound";

    /// Runs `f`, requiring it to panic with [`OVERFLOW`].
    #[track_caller]
    fn assert_overflow_panic<T>(what: &str, f: impl FnOnce() -> T) {
        let Err(payload) = catch_unwind(AssertUnwindSafe(f)) else {
            panic!("{what}: returned, its pieces past the reserve lost");
        };
        let message = payload
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| payload.downcast_ref::<&str>().copied())
            .unwrap_or("");
        assert!(
            message.contains(OVERFLOW),
            "{what}: panicked with {message:?}, not on the overflow"
        );
    }

    /// A prepared fill of `segments` under NonZero.
    fn prepared(segments: &[Segment]) -> PreparedFill {
        PreparedFill {
            segments: segments
                .iter()
                .map(|s| spinext_core::Segment::new(s.x0, s.y0, s.x1, s.y1))
                .collect(),
            rule: FillRule::NonZero,
        }
    }

    fn batch_overflow() {
        let (segments, _) = example_fills().swap_remove(0);
        let count = rasterize::emit_pieces(&segments).len() as u32;
        let fill = prepared(&segments);
        let mut cpu = CpuRenderer::new();
        let id = cpu.rasterize(&fill).expect("cpu rasterize");
        let want = cpu.raster_value(id).expect("held");
        for at_flush in [true, false] {
            let what = if at_flush { "flush" } else { "raster_value" };
            let mut r = renderer();
            r.force_chain_reserve(count);
            let id = r.rasterize(&fill).expect("a valid fill");
            r.flush();
            let log = r.flush_log();
            assert_eq!((log.chains, log.chunked_fills), (1, 0), "{what}: {log:?}");
            assert!(
                r.raster_value(id).expect("held") == want,
                "{what}: a reserve of its pieces: the value differs from cpu's"
            );
            assert_eq!(r.bound_overflows(), 0, "{what}: a reserve of its pieces");

            r.force_chain_reserve(count - 1);
            let id = r.rasterize(&fill).expect("a valid fill");
            assert_overflow_panic(&format!("{what}, one key short"), || {
                if at_flush {
                    r.flush();
                } else {
                    r.raster_value(id).expect("held");
                }
            });
            assert_eq!(r.bound_overflows(), 1, "{what}: one key short");

            r.force_chain_reserve(u32::MAX);
            let id = r.rasterize(&fill).expect("a valid fill");
            r.flush();
            assert!(
                r.raster_value(id).expect("held") == want,
                "{what}: the reserve restored: the value differs from cpu's"
            );
            assert_eq!(r.bound_overflows(), 1, "{what}: the reserve restored");
        }
    }

    fn fill_overflow() {
        let fill = example_fills().swap_remove(0);
        let count = rasterize::emit_pieces(&fill.0).len() as u32;
        // The pieces of the segment that has the most: at this piece
        // capacity the fill takes two chunks, the first with that many.
        let most = fill
            .0
            .iter()
            .map(|s| rasterize::emit_pieces(core::slice::from_ref(s)).len() as u32)
            .max()
            .expect("three segments");
        assert!(1 < most && most < count, "{most} of {count} pieces");

        // `run_rasterize`, whole and then in chunks.
        let mut r = renderer();
        r.force_fill_reserve(count);
        check_fill(&mut r, "whole, a reserve of its pieces", &fill);
        r.force_fill_reserve(count - 1);
        assert_overflow_panic("whole, one key short", || r.run_rasterize(&fill.0, fill.1));
        r.force_fill_reserve(u32::MAX);
        check_fill(&mut r, "whole, no forced reserve", &fill);
        r.force_piece_capacity(most);
        r.force_fill_reserve(most - 1);
        assert_overflow_panic("in chunks, one key short", || {
            r.run_rasterize(&fill.0, fill.1)
        });

        // Placed in the pool, where no call of the rasterize waits for it.
        let prepared = prepared(&fill.0);
        let mut cpu = CpuRenderer::new();
        let id = cpu.rasterize(&prepared).expect("cpu rasterize");
        let want = cpu.raster_value(id).expect("held");
        for dropped in [false, true] {
            let mut r = renderer();
            r.force_piece_capacity(most);
            r.force_fill_reserve(most);
            let id = r.rasterize(&prepared).expect("a valid fill");
            r.flush();
            assert_eq!(r.flush_log().chunked_fills, 1, "chunked fills");
            assert!(
                r.raster_value(id).expect("held") == want,
                "in the pool, a reserve of its pieces: the value differs from cpu's"
            );
            assert_eq!(r.bound_overflows(), 0, "in the pool: overflows");
            r.force_fill_reserve(most - 1);
            if dropped {
                assert_overflow_panic("the renderer's drop, one key short", move || {
                    r.rasterize(&prepared).expect("a valid fill");
                    r.flush();
                    drop(r);
                });
                break;
            }
            assert_overflow_panic("the raster's value, one key short", || {
                let id = r.rasterize(&prepared).expect("a valid fill");
                r.flush();
                r.raster_value(id)
            });
            assert_eq!(
                r.bound_overflows(),
                1,
                "in the pool, one key short: overflows"
            );
        }
    }

    /// One segment of family `n` mod 7.
    fn seeded_segment(rng: &mut Rng, n: usize) -> Segment {
        const L: i64 = 1 << 20;
        let (x0, y0) = (rng.range(-L, L), rng.range(-L, L));
        let along = rng.range(-20_000, 20_000);
        let (dx, dy) = match n % 7 {
            0 => (along, rng.range(-20_000, 20_000)),
            1 => (along, rng.range(-3, 3)),
            2 => (rng.range(-3, 3), along),
            3 => (along, rng.range(-90, 90)),
            4 => {
                let (m, t) = (rng.range(1, 5), rng.range(-120, 120));
                return at(32 * (x0 / 32), 32 * (y0 / 32), 32 * t * m, 32 * t);
            }
            5 => {
                let h = rng.range(1, 40);
                (255 * h + rng.range(-2, 2), h)
            }
            _ => (rng.range(-90, 90), rng.range(-90, 90)),
        };
        at(x0, y0, dx, dy)
    }

    /// The segment from (x0, y0) by (dx, dy), its end kept within R7.
    fn at(x0: i64, y0: i64, dx: i64, dy: i64) -> Segment {
        let c = |v: i64| v.clamp(-(1 << 20), 1 << 20) as i32;
        seg(c(x0), c(y0), c(x0 + dx), c(y0 + dy))
    }

    fn seeded_fills() -> Vec<Fill> {
        let m = 1 << 20;
        let mut rng = Rng::new(0x5EED_0034);
        let mut fills: Vec<Fill> = (0..60)
            .map(|f| {
                let count = 60 + 7 * f;
                let segments = (0..count).map(|n| seeded_segment(&mut rng, n)).collect();
                (
                    segments,
                    if f % 2 == 0 {
                        RULE_NON_ZERO
                    } else {
                        RULE_EVEN_ODD
                    },
                )
            })
            .collect();
        fills.push((
            vec![
                seg(-m, 0, m, 1),
                seg(m, 1, -m, 0),
                seg(-m, m, m, m - 31),
                seg(-m, -m, m, -m + 1023),
                seg(-m, -m, m, -m + 1024),
                seg(m, -m, -m, m - 1),
                seg(-m, m, -m + 1023, -m),
                seg(m, -m, m, m),
            ],
            RULE_NON_ZERO,
        ));
        fills
    }

    fn batch_seeded() {
        let fills = seeded_fills();
        let mut r = renderer();
        let mut empty = 0;
        for (n, chain) in fills.chunks(8).enumerate() {
            empty += check_batch(&mut r, &format!("chain {n}"), chain);
        }
        assert!(empty > 10, "only {empty} cell runs emitted nothing");
    }

    fn scenes() {
        let mut r = renderer();
        for case in generated_cases().into_iter().chain(multiapp_cases(None)) {
            let fills: Vec<Fill> = sequence_fills(&case.sequence)
                .values()
                .map(|f| {
                    let f = spinext_core::prepare(f).expect("a valid fill");
                    (rasterize::segments_of(&f), rasterize::rule_word(f.rule))
                })
                .collect();
            check_batch(&mut r, &case.name, &fills);
        }
    }
}
