// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rasterize kernels' walk of R24 to R26 (`walk()` in
//! `rasterize.metal`) against the model, every input dispatched twice, as
//! cases of the GPU harness (`harness`): the two dispatches' buffers equal
//! each other and the model's byte for byte, in the batch chain
//! (`raster_count`, `batch_emit`) and in the per-fill one
//! (`raster_count`, `raster_emit`).
//!
//! - `rule_walk/worked`: example 9.2, both ways round and on negative
//!   coordinates, and a rectangle.
//! - `rule_walk/seeded`: seeded segments over R7's range: flat ones, whose
//!   covers lie past their first column and some of whose cell runs emit
//!   nothing, steep ones, segments through lattice points, and segments on
//!   both sides of the narrow walk's slope and width.
//! - `rule_walk/scenes`: the fills of the generated sequences and of the
//!   multi-app scenes, a batch each.
//!
//! Each runs under shader validation and again without it, since
//! validation compiles the kernels to other code.

mod common;
mod harness;
mod stage_check;

use std::env;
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

fn both_ways(case: &str) {
    for validation in [Validation::Full, Validation::ApiOnly] {
        if let Err(failure) = run_case(case, TIMEOUT, validation) {
            panic!("{validation:?}: {failure}");
        }
    }
}

#[test]
fn the_worked_example_equals_the_model() {
    both_ways("rule_walk/worked");
}

#[test]
fn seeded_segments_equal_the_model() {
    both_ways("rule_walk/seeded");
}

#[test]
fn scenes_equal_the_model() {
    both_ways("rule_walk/scenes");
}

#[cfg(target_os = "macos")]
mod cases {
    use objc2::rc::autoreleasepool;
    use spinext_core::layout::{RULE_EVEN_ODD, RULE_NON_ZERO, Segment};
    use spinext_metal::metal::MTLCreateSystemDefaultDevice;
    use spinext_metal::model::batch::batch_tables;
    use spinext_metal::model::pool::PoolBuffers;
    use spinext_metal::model::rasterize;
    use spinext_metal::model::testing::{FillSegments, item_counts, rasterize_batch};
    use spinext_metal::renderer::MetalRenderer;
    use spinext_metal::renderer::testing::{Hooks, Stages};
    use spinext_testkit::rng::Rng;

    use super::common::{generated_cases, multiapp_cases, sequence_fills};
    use super::harness::{NO_DEVICE, PASSED};
    use super::stage_check::{
        assert_buffers_equal, batch_buffers, item_buffers, pool_buffers, rasterize_buffers,
    };

    pub fn run(case: &str) {
        if MTLCreateSystemDefaultDevice().is_none() {
            println!("{NO_DEVICE}");
            return;
        }
        autoreleasepool(|_| match case {
            "rule_walk/worked" => worked(),
            "rule_walk/seeded" => seeded(),
            "rule_walk/scenes" => scenes(),
            _ => panic!("unknown GPU case {case}"),
        });
        println!("{PASSED}: {case}");
    }

    fn renderer() -> MetalRenderer {
        <MetalRenderer as Hooks>::with_stages(Stages::All).expect("a Metal device")
    }

    fn seg(x0: i32, y0: i32, x1: i32, y1: i32) -> Segment {
        Segment { x0, y0, x1, y1 }
    }

    type Fill = (Vec<Segment>, u32);

    /// `fills` in one chain, twice, against the model. Returns how many
    /// cell runs emitted nothing.
    fn check_batch(r: &mut MetalRenderer, what: &str, fills: &[Fill]) -> usize {
        let fs: Vec<FillSegments<'_>> = fills
            .iter()
            .enumerate()
            .map(|(n, (segments, rule))| FillSegments {
                segments,
                rule: *rule,
                header: n as u32,
            })
            .collect();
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

    fn worked() {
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
        let fills: Vec<Fill> = vec![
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
        ];
        let mut r = renderer();
        for (n, fill) in fills.iter().enumerate() {
            check_batch(
                &mut r,
                &format!("fill {n} alone"),
                core::slice::from_ref(fill),
            );
            check_fill(&mut r, &format!("fill {n}"), fill);
        }
        check_batch(&mut r, "all", &fills);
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

    fn seeded() {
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
        let mut r = renderer();
        let mut empty = 0;
        for (n, chain) in fills.chunks(8).enumerate() {
            empty += check_batch(&mut r, &format!("chain {n}"), chain);
        }
        assert!(empty > 10, "only {empty} cell runs emitted nothing");
        for (n, fill) in fills.iter().enumerate() {
            check_fill(&mut r, &format!("fill {n}"), fill);
        }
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
