// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! design/017 step g2-t, the flat stage on the GPU (step g3): the hook
//! `run_flat_stage` equals the model, `flat_stage(flat_tables(..))`, word
//! for word ("Test surfaces", "The GPU stage"), as cases of the GPU
//! harness (`harness`, described in `gpu.rs`): each in a child process
//! under API and shader validation, killed at its timeout, run only when
//! `SPINEXT_REQUIRE_METAL=1` is set (D-21) and otherwise printing a skip
//! line and passing. The model is itself checked against
//! `transform_flat` and `segment_items` in `model_flat.rs`.
//!
//! - `flat_stage/by_hand`: the by-hand shapes, with zero-segment fills
//!   between them, in one chain, chains of 3, a chain each.
//! - `flat_stage/layout`: chains that fill exactly, an empty chain
//!   between others, and no fill at all.
//! - `flat_stage/seeded`: seeded paths and placements in seeded cuts.
//! - `flat_stage/large`: chains of many fills and segments, so that the
//!   transform's searches and the scan run over many threadgroups and
//!   scan blocks.
//! - `flat_stage/chain_keys`: `run_flat_chains` on the by-hand shapes
//!   with zero-segment fills between them and seeded paths, in several
//!   chains: each chain's keys equal to `flat_chain_keys` of the model's
//!   `flat_batch`, word for word, and its counts words to the model's.
//! - `flat_stage/corpus`: the corpus's fills in chains of 64; skipped
//!   when the corpus is absent unless `SPINEXT_REQUIRE_CORPUS=1`.
//!
//! Every test is ignored until step g3 builds the stage
//! (`#[ignore = "g3"]`). Tiger and Paris are
//! `spinext-timing/tests/gpu_flat_scenes.rs`'s; the forced reserves
//! `gpu_flat_bounds.rs`'s.
//!
//! Each test's comment names the mutation it is meant to catch. Every
//! mutation named of a kernel keeps each index in bounds and each loop
//! bounded by CPU-written data (D-21): none removes or weakens a clamp,
//! nor changes where a loop length or an index comes from.

mod flat_common;
mod harness;

use std::env;
use std::time::Duration;

use harness::{CASE_VAR, SMALL, run_in_child};

const MIN: u64 = 60;

/// The seeded cases in three cuts and two seeds.
const SEEDED: Duration = Duration::from_secs(5 * MIN);
/// About 600,000 segments in a few chains, and the model's run of them.
const LARGE: Duration = Duration::from_secs(5 * MIN);
/// 2,331 paths of the corpus.
const CORPUS: Duration = Duration::from_secs(10 * MIN);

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

/// The by-hand shapes on the GPU equal the model.
///
/// Mutations caught (each a kernel change that keeps every index in
/// bounds): the vertex rule's tie term dropped (square 9.10 at t = (1/64,
/// 0)); the closing segment to the subpath's second point; ⌊ for ⌈ in
/// the item count (the 8- and 9-cell segments); `flat_expand`'s `first` off by one cell; the
/// output written at the dense index g rather than `out_base` + l (the
/// padding); the fill index written as the row rather than its `fill`;
/// the scan bound at offset 0 rather than the chain's (a second chain's
/// counts).
#[test]
#[ignore = "g3"]
fn by_hand_shapes() {
    run_in_child("flat_stage/by_hand", SMALL);
}

/// The layout's edge cases on the GPU equal the model.
///
/// Mutations caught: a chain's items written from item 0 of the flush
/// rather than its `item_base`; an empty chain's counts row left
/// unwritten (`RC_FLAT_LEN`); `RC_ITEMS` written as the total rather than
/// min(total, I).
#[test]
#[ignore = "g3"]
fn layout_edge_cases() {
    run_in_child("flat_stage/layout", SMALL);
}

/// Seeded paths and placements on the GPU equal the model.
///
/// Mutations caught: as [`by_hand_shapes`], on many subpaths and
/// placements of every kind (shears, reflections, fractional t); the
/// vertex rule's product in 32 bits (the low word of a `long`).
#[test]
#[ignore = "g3"]
fn seeded_paths() {
    run_in_child("flat_stage/seeded", SEEDED);
}

/// Chains of many fills and segments on the GPU equal the model.
///
/// Mutations caught: the fill search taking the first row rather than the
/// last whose dense base is at most g (every thread past row 0 reads row
/// 0); the subpath search taking the first end at least l rather than
/// greater than it (a subpath's last point closes to the next subpath's
/// first); the scan's block sums not added (a chain past one scan block
/// of counts); `flat_expand`'s search taking the first segment whose
/// position is at most gid (a zero-count segment wins).
#[test]
#[ignore = "g3"]
fn large_chains() {
    run_in_child("flat_stage/large", LARGE);
}

/// Every flat chain's sorted keys equal the model's, unforced, over
/// several chains.
///
/// Mutations caught (each keeps every index in bounds): a flat fill's
/// `BatchFill` box other than its corner box (rows and columns packed
/// differently); `row_base` without the plus 1; `header` the fill's
/// index in the flush rather than its chain; a chain's items read from
/// the flush's item 0 rather than its `item_base`; `batch_emit` gating
/// on the dispatch size rather than `RC_ITEMS`.
#[test]
#[ignore = "g3"]
fn chain_keys() {
    run_in_child("flat_stage/chain_keys", SEEDED);
}

/// The corpus's fills on the GPU equal the model.
///
/// Mutations caught: as [`seeded_paths`], on the corpus's paths.
#[test]
#[ignore = "g3"]
fn corpus_paths() {
    run_in_child("flat_stage/corpus", CORPUS);
}

#[cfg(target_os = "macos")]
mod cases {
    use spinext_metal::metal::MTLCreateSystemDefaultDevice;
    use spinext_metal::model::flat::{flat_batch, flat_chain_keys, flat_stage, flat_tables};
    use spinext_metal::msl::RC_KEYS;
    use spinext_metal::renderer::MetalRenderer;
    use spinext_metal::renderer::testing::{Hooks, Stages};
    use spinext_testkit::rng::Rng;

    use super::flat_common::{
        FlatCase, NO_RESERVE, UNIT, assert_stage_eq, by_hand_cases, case, chains_of, corpus_cases,
        flat_of, pairs, seeded_cases, square, triangle, word, zero_segment_cases,
    };
    use super::harness::{NO_DEVICE, PASSED};

    pub fn run(case: &str) {
        if MTLCreateSystemDefaultDevice().is_none() {
            println!("{NO_DEVICE}");
            return;
        }
        objc2::rc::autoreleasepool(|_| match case {
            "flat_stage/by_hand" => by_hand(),
            "flat_stage/layout" => layout(),
            "flat_stage/seeded" => seeded(),
            "flat_stage/large" => large(),
            "flat_stage/chain_keys" => chain_keys(),
            "flat_stage/corpus" => corpus(),
            _ => panic!("unknown GPU case {case}"),
        });
        println!("{PASSED}: {case}");
    }

    fn renderer() -> MetalRenderer {
        <MetalRenderer as Hooks>::with_stages(Stages::All).expect("a Metal device")
    }

    /// The stage on the GPU for `cases` cut into `chains`, against the
    /// model under no forced reserve.
    fn check(what: &str, r: &mut MetalRenderer, cases: &[FlatCase], chains: &[usize]) {
        let fills = pairs(cases);
        let got = r.run_flat_stage(&fills, chains);
        let want = flat_stage(flat_tables(&fills, chains, NO_RESERVE));
        assert_stage_eq(what, &got, &want);
    }

    /// Seeded chain lengths summing to `n`, each 1 to `most`.
    fn seeded_cuts(rng: &mut Rng, n: usize, most: usize) -> Vec<usize> {
        let mut out = Vec::new();
        let mut left = n;
        while left > 0 {
            let k = (1 + rng.below(most)).min(left);
            out.push(k);
            left -= k;
        }
        out
    }

    fn by_hand() {
        let mut r = renderer();
        let cases = by_hand_cases();
        let n = cases.len();
        check("by hand, one chain", &mut r, &cases, &[n]);
        check("by hand, a chain each", &mut r, &cases, &vec![1; n]);
        let zeros = zero_segment_cases();
        let mut between = Vec::new();
        for (k, c) in cases.into_iter().enumerate() {
            between.push(c);
            between.push(zeros[k % zeros.len()].clone());
        }
        let m = between.len();
        check("with zeros, one chain", &mut r, &between, &[m]);
        check(
            "with zeros, chains of 3",
            &mut r,
            &between,
            &chains_of(m, 3),
        );
    }

    fn layout() {
        let mut r = renderer();
        let mut exact: Vec<FlatCase> = (0..18).map(|_| case("square", square(), UNIT)).collect();
        exact.extend((0..4).map(|_| case("triangle", triangle(), UNIT)));
        check("chains that fill exactly", &mut r, &exact, &[16, 5, 1]);
        let zeros = zero_segment_cases();
        let empty_chain = vec![
            case("square", square(), UNIT),
            zeros[0].clone(),
            zeros[1].clone(),
            case("triangle", triangle(), UNIT),
        ];
        check(
            "an empty chain between others",
            &mut r,
            &empty_chain,
            &[1, 2, 1],
        );
        check("zero-segment fills only", &mut r, &zeros, &[zeros.len()]);
        check("no fill", &mut r, &[], &[]);
    }

    fn seeded() {
        let mut r = renderer();
        for seed in [0x017_3001u64, 0x017_3002] {
            let cases = seeded_cases(seed, 60);
            let n = cases.len();
            let mut rng = Rng::new(seed);
            check(&format!("{seed:#x}, one chain"), &mut r, &cases, &[n]);
            check(
                &format!("{seed:#x}, chains of 1"),
                &mut r,
                &cases,
                &vec![1; n],
            );
            let cuts = seeded_cuts(&mut rng, n, 9);
            check(&format!("{seed:#x}, seeded cuts"), &mut r, &cases, &cuts);
        }
    }

    /// A closed polygon of `n` points on a circle of radius `radius`
    /// subpixels about `centre`, in `subpaths` subpaths of equal arcs.
    fn circle(n: usize, radius: f64, centre: [i32; 2], subpaths: usize) -> spinext_core::FlatPath {
        let points: Vec<[i32; 2]> = (0..n)
            .map(|i| {
                let a = std::f64::consts::TAU * i as f64 / n as f64;
                [
                    centre[0] + (radius * a.cos()).round() as i32,
                    centre[1] + (radius * a.sin()).round() as i32,
                ]
            })
            .collect();
        let ends = (1..=subpaths).map(|k| (n * k / subpaths) as u32).collect();
        flat_of(points, ends)
    }

    fn large() {
        let mut r = renderer();
        let mut rng = Rng::new(0x017_3003);
        let mut cases = Vec::new();
        for k in 0..1500 {
            let n = 64 + rng.below(700);
            let subpaths = 1 + rng.below(5);
            let radius = 200.0 + rng.uniform(0.0, 20_000.0);
            let centre = [rng.range(-1000, 1000) as i32, rng.range(-1000, 1000) as i32];
            cases.push(case(
                &format!("circle {k}"),
                circle(n, radius, centre, subpaths),
                UNIT,
            ));
            if k % 7 == 0 {
                cases.push(zero_segment_cases()[k % 4].clone());
            }
        }
        let n = cases.len();
        check("large, one chain", &mut r, &cases, &[n]);
        check("large, chains of 300", &mut r, &cases, &chains_of(n, 300));
        let cuts = seeded_cuts(&mut rng, n, 120);
        check("large, seeded cuts", &mut r, &cases, &cuts);
    }

    fn chain_keys() {
        let mut r = renderer();
        let zeros = zero_segment_cases();
        let mut cases = Vec::new();
        for (k, c) in by_hand_cases().into_iter().enumerate() {
            cases.push(c);
            cases.push(zeros[k % zeros.len()].clone());
        }
        cases.extend(seeded_cases(0x017_3004, 40));
        let n = cases.len();
        let fills = pairs(&cases);
        let mut rng = Rng::new(0x017_3005);
        for chains in [chains_of(n, 5), seeded_cuts(&mut rng, n, 20)] {
            let got = r.run_flat_chains(&fills, &chains);
            let model = flat_stage(flat_tables(&fills, &chains, NO_RESERVE));
            let what = format!("{} chains", chains.len());
            assert_stage_eq(&what, &got.stage, &model);
            assert!(got.guards_intact, "{what}: a guard word changed");
            assert_eq!(got.keys.len(), chains.len(), "{what}: chains");
            for (c, chain) in model.tables.chains.iter().enumerate() {
                let b = flat_batch(&fills, &chains, &model, c);
                let want = flat_chain_keys(&b, chain.piece_bound);
                assert_eq!(
                    word(&got.rc[c][..], RC_KEYS) as usize,
                    want.len(),
                    "{what}: chain {c}: RC_KEYS"
                );
                assert!(got.keys[c] == want, "{what}: chain {c}: keys differ");
            }
        }
    }

    fn corpus() {
        let Some(cases) = corpus_cases() else {
            return;
        };
        assert!(cases.len() > 1000, "only {} corpus fills", cases.len());
        let mut r = renderer();
        check("corpus", &mut r, &cases, &chains_of(cases.len(), 64));
    }
}
