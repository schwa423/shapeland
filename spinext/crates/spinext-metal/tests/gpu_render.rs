// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `MetalRenderer` on this machine's GPU (design/006, "Testing plan"), as
//! cases of the GPU harness (`harness`, described in `gpu.rs`): each in a
//! child process, under API and shader validation unless it says
//! otherwise, killed at its timeout, run only when
//! `SPINEXT_REQUIRE_METAL=1` is set (D-21) and otherwise printing a skip
//! line and passing.
//!
//! Each case is ignored with the step that first makes it pass: s4-6
//! (segment and composite), s4-7 (sort), s4-8 (place, the forced
//! capacity), s4-9 (rasterize, all stages), s4-11 (repeated runs).
//!
//! - `stage::*`: per-stage equality. Small scenes (`stage_check`) run
//!   through the model up to a stage's input; the stage runs alone on
//!   the GPU; every output buffer is compared with the model's byte for
//!   byte, the failure naming the buffer, element and field. Segment,
//!   composite and place also run an overflowed pass.
//! - `composite::*`, `sort::*`, `place::*`, `all::*`: the whole pipeline
//!   at each stage selection (design/006, "Feeding stages from the model
//!   during bring-up"): the conformance checks one by one and through
//!   `run_all`, the goldens at tile sizes 4, 8 and 16, the equals-`cpu`
//!   cases of `common` (retained rasters with minimal damage and rebuilt
//!   rasters with full damage, every tile size), the raster values of
//!   the fills they use, and the stack bound (a depth-32 chain renders as
//!   `cpu` does; a frame built past validation with a chain of 33 sets
//!   the error word and changes no pixel outside D_T).
//! - `forced_capacity::*`: at the place and all selections, a capacity
//!   of a few keys (`stage_check::forced_capacity`) makes every play of
//!   the equals-`cpu` cases grow and band as the model says, and changes
//!   no byte against `cpu`; and the banded plays
//!   (`stage_check::banded_play`), whose every damaged pixel changes each
//!   frame, at a forced capacity that draws three bands or more, a row
//!   split by columns in some, equal `cpu` frame by frame and pass as
//!   many times and band as often as the model says.
//! - `repeated::*`: SEQUENCE_SEEDS' sequences and the six generated
//!   cases, all stages on the GPU, retained rasters and minimal damage, a
//!   new renderer each run, every frame compared with run 1 and with
//!   `cpu`: once and 20 times under full validation, then 200 times under
//!   API validation only, in release.
//!
//! Timeouts assume, in debug under shader validation on the M1 Max, at
//! most 3 s to make a renderer (compiling its pipelines) and 0.1 s per
//! `rasterize` or `render` call (each waits for its command buffers),
//! counted per check on the model, plus twice the model's own time for
//! the check in debug; each timeout is about 1.5 times that estimate or
//! more. The 200 repeated runs assume, in release under API validation
//! only, 0.5 s per renderer and 10 ms per call.

mod common;
mod harness;
mod stage_check;

use std::env;
use std::time::Duration;

use harness::{CASE_VAR, Validation, require_metal, run_case, run_in_child};

const MIN: u64 = 60;

/// A per-stage case: 36 small renders, each stage call twice at most.
const STAGE: Duration = Duration::from_secs(3 * MIN);
/// A conformance check of under about 400 GPU calls (checks 2 to 8).
const CHECK_SMALL: Duration = Duration::from_secs(2 * MIN);
/// Checks 9 and 10: about 750 and 900 GPU calls.
const CHECK_MEDIUM: Duration = Duration::from_secs(4 * MIN);
/// Checks 11 and 12: about 4,100 and 3,000 GPU calls, check 12 with
/// 13 s of the model's own time.
const CHECK_LARGE: Duration = Duration::from_secs(10 * MIN);
/// Check 14: about 5,600 GPU calls.
const CHECK_14: Duration = Duration::from_secs(15 * MIN);
/// `run_all`: about 16,400 GPU calls and 21 s of the model's time.
const RUN_ALL: Duration = Duration::from_secs(45 * MIN);
/// The goldens: about 5,100 GPU calls and 29 s of the model's time.
const GOLDENS: Duration = Duration::from_secs(15 * MIN);
/// The generated cases: 36 renderers, about 2,800 GPU calls.
const GENERATED: Duration = Duration::from_secs(10 * MIN);
/// The multi-app cases, plain or rounded: 18 renderers, about 6,900 GPU
/// calls and 38 s of the model's time.
const MULTIAPP: Duration = Duration::from_secs(20 * MIN);
/// The raster values of the generated cases: 6 renderers, 59 calls.
const VALUES_GENERATED: Duration = Duration::from_secs(2 * MIN);
/// The raster values of the multi-app cases: 6 renderers, 917 calls.
const VALUES_MULTIAPP: Duration = Duration::from_secs(5 * MIN);
/// The stack bound: three renderers, nine calls.
const STACK: Duration = Duration::from_secs(2 * MIN);
/// Forced capacity on the generated cases: their GPU calls, each render
/// up to about ten passes, and the model's plays that choose the
/// capacity.
const FORCED_GENERATED: Duration = Duration::from_secs(20 * MIN);
/// Forced capacity on the multi-app cases, plain or rounded: up to about
/// twenty passes per render on large surfaces.
const FORCED_MULTIAPP: Duration = Duration::from_secs(40 * MIN);
/// The banded plays: 12 renderers, 4 renders each, up to about 40
/// passes per render.
const BANDED: Duration = Duration::from_secs(5 * MIN);
/// One run of the repeated sequences: 14 plays, about 60 calls each.
const REPEAT_ONCE: Duration = Duration::from_secs(10 * MIN);
/// Twenty runs under full validation.
const REPEAT_TWENTY: Duration = Duration::from_secs(90 * MIN);
/// Two hundred runs under API validation only, in release: 2,800 plays,
/// about 51 minutes at the assumed rates.
const REPEAT_TWO_HUNDRED: Duration = Duration::from_secs(180 * MIN);

/// Runs `case` under `validation` and fails the test if it does not pass.
fn run_under(case: &str, timeout: Duration, validation: Validation) {
    if let Err(failure) = run_case(case, timeout, validation) {
        panic!("{failure}");
    }
}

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

/// Per-stage equality: each stage alone on the GPU against the model.
mod stage {
    use super::*;

    /// The segment kernel: tile ranges, and all-empty ranges after an
    /// overflowed pass.
    #[test]
    fn segment() {
        run_in_child("stage/segment", STAGE);
    }

    /// The composite kernel: the whole target buffer (D_T written, every
    /// other pixel as it was) and the counts, open rows under both rules
    /// included; nothing written after an overflowed pass.
    #[test]
    fn composite() {
        run_in_child("stage/composite", STAGE);
    }

    /// The sort stage: the sorted keys.
    #[test]
    fn sort() {
        run_in_child("stage/sort", STAGE);
    }

    /// The place stage: keys, records and counts, at a capacity of the
    /// key count and at half of it.
    #[test]
    fn place() {
        run_in_child("stage/place", STAGE);
    }

    /// The rasterize stage: the piece buffer after emit and after the
    /// sort, the entry list, row table and header, for every fill of the
    /// scenes, open rows under both rules included.
    ///
    /// Mutation checked, each in `rasterize.metal`: emit leaving out a
    /// piece that stays in one row line (cover 0), and the per-run sum
    /// keeping a run that sums to (0, 0), each fail this case and pass
    /// the raster-value cases.
    #[test]
    fn rasterize() {
        run_in_child("stage/rasterize", STAGE);
    }
}

/// The whole-pipeline checks at one stage selection: a module of tests
/// named after the checks, each running the case `<selection>/<check>`.
macro_rules! selection {
    ($module:ident, $selection:literal, $(#[$ignore:meta])? $doc:literal) => {
        #[doc = $doc]
        mod $module {
            use super::*;

            /// Check 2: raster values.
            #[test]
            $(#[$ignore])?
            fn conformance_02_raster_values() {
                run_in_child(concat!($selection, "/conformance_02"), CHECK_SMALL);
            }

            /// Check 3: P1, segment order.
            #[test]
            $(#[$ignore])?
            fn conformance_03_p1_order() {
                run_in_child(concat!($selection, "/conformance_03"), CHECK_SMALL);
            }

            /// Check 4: P2, whole-pixel translation.
            #[test]
            $(#[$ignore])?
            fn conformance_04_p2_translation() {
                run_in_child(concat!($selection, "/conformance_04"), CHECK_SMALL);
            }

            /// Check 5: P3 and R35 coverage.
            #[test]
            $(#[$ignore])?
            fn conformance_05_p3_r35_coverage() {
                run_in_child(concat!($selection, "/conformance_05"), CHECK_SMALL);
            }

            /// Check 6: P4, shared edges cancel.
            #[test]
            $(#[$ignore])?
            fn conformance_06_p4_shared_edges() {
                run_in_child(concat!($selection, "/conformance_06"), CHECK_SMALL);
            }

            /// Check 7: the R36 accuracy bound.
            #[test]
            $(#[$ignore])?
            fn conformance_07_r36_accuracy() {
                run_in_child(concat!($selection, "/conformance_07"), CHECK_SMALL);
            }

            /// Check 8: frames, deep groups included.
            #[test]
            $(#[$ignore])?
            fn conformance_08_frames() {
                run_in_child(concat!($selection, "/conformance_08"), CHECK_SMALL);
            }

            /// Check 9: damage.
            #[test]
            $(#[$ignore])?
            fn conformance_09_damage() {
                run_in_child(concat!($selection, "/conformance_09"), CHECK_MEDIUM);
            }

            /// Check 10: reuse.
            #[test]
            $(#[$ignore])?
            fn conformance_10_reuse() {
                run_in_child(concat!($selection, "/conformance_10"), CHECK_MEDIUM);
            }

            /// Check 11: seeded sequences.
            #[test]
            $(#[$ignore])?
            fn conformance_11_sequences() {
                run_in_child(concat!($selection, "/conformance_11"), CHECK_LARGE);
            }

            /// Check 12: resvg's corpus (skipped when it is absent, unless
            /// required).
            #[test]
            $(#[$ignore])?
            fn conformance_12_corpus() {
                run_in_child(concat!($selection, "/conformance_12"), CHECK_LARGE);
            }

            /// Check 14: frames with group clips.
            #[test]
            $(#[$ignore])?
            fn conformance_14_clipped_frames() {
                run_in_child(concat!($selection, "/conformance_14"), CHECK_14);
            }

            /// The whole suite through `run_all`.
            #[test]
            $(#[$ignore])?
            fn conformance_run_all() {
                run_in_child(concat!($selection, "/conformance_all"), RUN_ALL);
            }

            /// The goldens (check 13) at tile sizes 4, 8 and 16.
            #[test]
            $(#[$ignore])?
            fn goldens() {
                run_in_child(concat!($selection, "/goldens"), GOLDENS);
            }

            /// The generated sequences equal `cpu`.
            #[test]
            $(#[$ignore])?
            fn generated_equal_cpu() {
                run_in_child(concat!($selection, "/generated"), GENERATED);
            }

            /// The multi-app scenes equal `cpu`.
            #[test]
            $(#[$ignore])?
            fn multiapp_equal_cpu() {
                run_in_child(concat!($selection, "/multiapp"), MULTIAPP);
            }

            /// The multi-app scenes with rounded windows equal `cpu`.
            #[test]
            $(#[$ignore])?
            fn multiapp_rounded_equal_cpu() {
                run_in_child(concat!($selection, "/multiapp_rounded"), MULTIAPP);
            }

            /// The generated sequences' raster values equal `cpu`'s.
            #[test]
            $(#[$ignore])?
            fn generated_raster_values() {
                run_in_child(concat!($selection, "/values_generated"), VALUES_GENERATED);
            }

            /// The multi-app scenes' raster values, window clips included,
            /// equal `cpu`'s.
            #[test]
            $(#[$ignore])?
            fn multiapp_raster_values() {
                run_in_child(concat!($selection, "/values_multiapp"), VALUES_MULTIAPP);
            }

            /// The stack bound: 33 levels suffice for a chain of 32, and a
            /// chain of 33 sets the error word and writes no pixel outside
            /// D_T.
            #[test]
            $(#[$ignore])?
            fn stack_bound() {
                run_in_child(concat!($selection, "/stack_bound"), STACK);
            }
        }
    };
}

selection!(
    composite,
    "composite",
    "The whole pipeline with segment and composite on the GPU."
);
selection!(
    sort,
    "sort",
    "The whole pipeline with sort, segment and composite on the GPU."
);
selection!(
    place,
    "place",
    "The whole pipeline with place, sort, segment and composite on the GPU."
);
selection!(all, "all", "The whole pipeline on the GPU.");

/// A forced capacity of a few keys makes every play grow and band, and
/// changes no byte against `cpu`; frames that change every pixel draw in
/// three bands or more, equal to `cpu`'s.
mod forced_capacity {
    use super::*;

    /// Place selection, the generated sequences.
    #[test]
    fn place_generated() {
        run_in_child("capacity/place/generated", FORCED_GENERATED);
    }

    /// Place selection, the multi-app scenes.
    #[test]
    fn place_multiapp() {
        run_in_child("capacity/place/multiapp", FORCED_MULTIAPP);
    }

    /// Place selection, the multi-app scenes with rounded windows.
    #[test]
    fn place_multiapp_rounded() {
        run_in_child("capacity/place/multiapp_rounded", FORCED_MULTIAPP);
    }

    /// Place selection, the banded plays.
    #[test]
    fn place_banded() {
        run_in_child("capacity/place/banded", BANDED);
    }

    /// All stages, the generated sequences.
    #[test]
    fn all_generated() {
        run_in_child("capacity/all/generated", FORCED_GENERATED);
    }

    /// All stages, the multi-app scenes.
    #[test]
    fn all_multiapp() {
        run_in_child("capacity/all/multiapp", FORCED_MULTIAPP);
    }

    /// All stages, the multi-app scenes with rounded windows.
    #[test]
    fn all_multiapp_rounded() {
        run_in_child("capacity/all/multiapp_rounded", FORCED_MULTIAPP);
    }

    /// All stages, the banded plays.
    #[test]
    fn all_banded() {
        run_in_child("capacity/all/banded", BANDED);
    }
}

/// Repeated runs (design/006 Q9): once and 20 times under full
/// validation, then 200 times under API validation only, in release.
mod repeated {
    use super::*;

    /// One run under full validation.
    #[test]
    #[ignore = "s4-11"]
    fn once_under_full_validation() {
        run_in_child("repeat/once", REPEAT_ONCE);
    }

    /// Twenty runs under full validation.
    #[test]
    #[ignore = "s4-11"]
    fn twenty_under_full_validation() {
        run_in_child("repeat/twenty", REPEAT_TWENTY);
    }

    /// One run and twenty runs under full validation, then 200 runs under
    /// API validation only. Release only: in debug it refuses to run,
    /// with the variable set.
    #[test]
    #[ignore = "s4-11"]
    fn two_hundred_under_api_validation_in_release() {
        if require_metal() && cfg!(debug_assertions) {
            panic!(
                "the 200 repeated runs run in release only: \
                 cargo test --release -p spinext-metal --test gpu_render"
            );
        }
        run_under("repeat/once", REPEAT_ONCE, Validation::Full);
        run_under("repeat/twenty", REPEAT_TWENTY, Validation::Full);
        run_under(
            "repeat/two_hundred",
            REPEAT_TWO_HUNDRED,
            Validation::ApiOnly,
        );
    }
}

#[cfg(target_os = "macos")]
mod cases {
    use objc2::rc::autoreleasepool;
    use spinext_core::layout::TILE;
    use spinext_core::{
        Color, FillRule, Frame, Group, RasterId, Rect, Renderer, SurfaceSize, Target, TileSize,
    };
    use spinext_cpu::CpuRenderer;
    use spinext_metal::metal::MTLCreateSystemDefaultDevice;
    use spinext_metal::model::composite::{self, CompositeInputs, Rgba8};
    use spinext_metal::model::place::{self, Damage};
    use spinext_metal::model::{rasterize, sort};
    use spinext_metal::renderer::MetalRenderer;
    use spinext_metal::renderer::testing::{Capacity, Stages};
    use spinext_testkit::compare::compare_exact;
    use spinext_testkit::conformance::{
        self, Check, Report, SEQUENCE_SEEDS, SEQUENCE_STEPS, SEQUENCE_SURFACE,
    };
    use spinext_testkit::generate::{self, Sequence};
    use spinext_testkit::goldens::{self, Source};
    use spinext_testkit::play::{DamageMode, Reuse};

    use super::common::{
        Case, assert_cases_equal_cpu, assert_frames_equal, assert_raster_values_equal_cpu,
        generated_cases, multiapp_cases, play_ok, rounded_multiapp_cases,
    };
    use super::harness::{NO_DEVICE, PASSED};
    use super::stage_check::{
        BANDED_PLAYS, BANDED_SURFACE, MODES, Staged, all_staged, assert_buffers_equal,
        banded_fills, banded_frames, banded_play, composite_buffers, fill, forced_capacity,
        place_buffers, rasterize_buffers, rect, scenes, segment_buffers, sort_buffers,
        target_pattern,
    };

    pub fn run(case: &str) {
        if MTLCreateSystemDefaultDevice().is_none() {
            println!("{NO_DEVICE}");
            return;
        }
        let (head, rest) = case
            .split_once('/')
            .unwrap_or_else(|| panic!("GPU case {case}: no '/'"));
        autoreleasepool(|_| match head {
            "stage" => stage(rest),
            "capacity" => {
                let (selection, set) = rest.split_once('/').expect("capacity/<selection>/<set>");
                capacity(stages(selection), set);
            }
            "repeat" => repeat(rest),
            selection => whole(stages(selection), rest),
        });
        println!("{PASSED}: {case}");
    }

    fn stages(name: &str) -> Stages {
        match name {
            "composite" => Stages::Composite,
            "sort" => Stages::Sort,
            "place" => Stages::Place,
            "all" => Stages::All,
            _ => panic!("unknown stage selection {name}"),
        }
    }

    fn renderer(stages: Stages) -> MetalRenderer {
        MetalRenderer::with_stages(stages).expect("a Metal device")
    }

    // --------------------------------------------------------- stages

    /// Every staged render of the per-stage scenes, made before the
    /// renderer so that the model's part runs first.
    fn staged() -> Vec<Staged> {
        all_staged()
            .into_iter()
            .flat_map(|(_, runs)| runs)
            .collect()
    }

    fn stage(name: &str) {
        match name {
            "segment" => {
                let staged = staged();
                let mut r = renderer(Stages::Composite);
                for s in staged {
                    let got = r.run_segment(&s.sorted, &s.damage, s.total());
                    assert_buffers_equal(
                        &s.what,
                        &segment_buffers(&got),
                        &segment_buffers(&s.ranges),
                    );
                    if s.total() >= 2 {
                        let half = &s.sorted[..s.sorted.len() / 2];
                        let want = sort::segment(half, &s.damage, s.total());
                        let got = r.run_segment(half, &s.damage, s.total());
                        let what = format!("{}, overflowed", s.what);
                        assert_buffers_equal(
                            &what,
                            &segment_buffers(&got),
                            &segment_buffers(&want),
                        );
                    }
                }
            }
            "composite" => {
                let staged = staged();
                let mut r = renderer(Stages::Composite);
                for s in staged {
                    let w = s.size.width;
                    let mut target = s.target_in.clone();
                    let mut counts = s.placed.counts.clone();
                    r.run_composite(&s.composite_inputs(), &mut target, &mut counts);
                    assert_buffers_equal(
                        &s.what,
                        &composite_buffers(&target, &counts, w),
                        &composite_buffers(&s.target_out, &s.counts_out, w),
                    );
                    if s.total() >= 2 {
                        let inputs = CompositeInputs {
                            sorted_keys: &s.sorted[..s.sorted.len() / 2],
                            ..s.composite_inputs()
                        };
                        let (mut want_t, mut want_c) =
                            (s.target_in.clone(), s.placed.counts.clone());
                        composite::composite::<Rgba8>(&inputs, &mut want_t, &mut want_c);
                        let (mut got_t, mut got_c) = (s.target_in.clone(), s.placed.counts.clone());
                        r.run_composite(&inputs, &mut got_t, &mut got_c);
                        assert_buffers_equal(
                            &format!("{}, overflowed", s.what),
                            &composite_buffers(&got_t, &got_c, w),
                            &composite_buffers(&want_t, &want_c, w),
                        );
                    }
                }
            }
            "sort" => {
                let staged = staged();
                let mut r = renderer(Stages::Sort);
                for s in staged {
                    let got = r.run_sort(&s.placed.keys);
                    assert_buffers_equal(&s.what, &sort_buffers(&got), &sort_buffers(&s.sorted));
                }
            }
            "place" => {
                let staged = staged();
                let mut r = renderer(Stages::Place);
                for s in staged {
                    let pool = s.pool.view();
                    let mut capacities = vec![s.total().max(1)];
                    if s.total() >= 2 {
                        capacities.push(s.total() / 2);
                    }
                    for capacity in capacities {
                        let want =
                            place::place(&s.items, &s.tables, &pool, &s.damage, s.tile, capacity);
                        let got =
                            r.run_place(&s.items, &s.tables, &pool, &s.damage, s.tile, capacity);
                        let what = format!("{}, capacity {capacity}", s.what);
                        assert_buffers_equal(
                            &what,
                            &place_buffers(&got, s.tile),
                            &place_buffers(&want, s.tile),
                        );
                    }
                }
            }
            "rasterize" => {
                let mut fills = Vec::new();
                for scene in scenes() {
                    for (n, f) in scene.fills.iter().enumerate() {
                        let what = format!("{}, fill {n} ({:?})", scene.name, f.rule);
                        let segments = rasterize::segments_of(f);
                        let rule = rasterize::rule_word(f.rule);
                        let pieces = rasterize::emit_pieces(&segments);
                        let sorted = rasterize::sort_pieces(&pieces);
                        let raster = rasterize::reduce(&sorted, rule);
                        let want = rasterize_buffers(&pieces, &sorted, &raster);
                        fills.push((what, segments, rule, want));
                    }
                }
                let mut r = renderer(Stages::All);
                for (what, segments, rule, want) in fills {
                    let got = r.run_rasterize(&segments, rule);
                    assert_buffers_equal(
                        &what,
                        &rasterize_buffers(&got.pieces, &got.sorted_pieces, &got.raster),
                        &want,
                    );
                }
            }
            _ => panic!("unknown stage case {name}"),
        }
    }

    // --------------------------------------------------- whole pipeline

    /// Whether `check` may have been skipped: only check 12, and only when
    /// the corpus is not required.
    fn may_skip(check: Check) -> bool {
        check == Check::Corpus && !conformance::corpus_required()
    }

    /// As `model_conformance.rs`: every check in `checks` ran cases, found
    /// no failures and was not skipped (check 12 may skip without the
    /// corpus), and the report is clean.
    #[track_caller]
    fn assert_clean(report: &Report, checks: &[Check]) {
        for &check in checks {
            let n = check.number();
            let summary = report
                .summary(check)
                .unwrap_or_else(|| panic!("check {n} did not report\n{report}"));
            if summary.skipped && may_skip(check) {
                continue;
            }
            assert!(!summary.skipped, "check {n} was skipped\n{report}");
            assert!(summary.cases > 0, "check {n} ran no cases\n{report}");
            assert_eq!(summary.failures, 0, "check {n} found failures\n{report}");
        }
        assert!(report.is_ok(), "conformance failures\n{report}");
        let skipped: Vec<Check> = report.skipped().filter(|&c| !may_skip(c)).collect();
        assert!(skipped.is_empty(), "checks {skipped:?} skipped\n{report}");
    }

    /// As `model_goldens.rs`: the goldens check ran with no failures and
    /// compared every golden, or every golden not from the corpus when
    /// the corpus is absent and not required.
    #[track_caller]
    fn assert_goldens_clean(report: &Report) {
        let summary = report
            .summary(Check::Goldens)
            .unwrap_or_else(|| panic!("the goldens check did not report\n{report}"));
        assert!(
            summary.cases > 0,
            "the goldens check ran no cases\n{report}"
        );
        conformance::assert_conforms(report);
        let list = goldens::load_list().expect("goldens.txt");
        let builtin = list
            .iter()
            .filter(|g| Source::of(&g.name) != Some(Source::Corpus))
            .count();
        let corpus_present = goldens::corpus_entries().is_ok()
            && spinext_testkit::corpus::corpus_tests_dir().is_dir();
        if corpus_present || conformance::corpus_required() {
            assert_eq!(summary.cases, list.len(), "every golden compared\n{report}");
        } else {
            assert_eq!(
                summary.cases, builtin,
                "every non-corpus golden compared\n{report}"
            );
        }
    }

    fn whole(stages: Stages, check: &str) {
        let prepare = spinext_core::prepare;
        let make = move || Box::new(renderer(stages)) as Box<dyn Renderer>;
        let one = |c: Check, report: Report| assert_clean(&report, &[c]);
        match check {
            "conformance_02" => one(
                Check::RasterValues,
                conformance::check_raster_values(&mut renderer(stages)),
            ),
            "conformance_03" => one(
                Check::P1Order,
                conformance::check_p1_order(&mut renderer(stages)),
            ),
            "conformance_04" => one(
                Check::P2Translation,
                conformance::check_p2_translation(&mut renderer(stages)),
            ),
            "conformance_05" => one(
                Check::P3R35Coverage,
                conformance::check_p3_r35_coverage(&mut renderer(stages)),
            ),
            "conformance_06" => one(
                Check::P4SharedEdges,
                conformance::check_p4_shared_edges(&mut renderer(stages)),
            ),
            "conformance_07" => one(
                Check::R36Accuracy,
                conformance::check_r36_accuracy(prepare, &mut renderer(stages)),
            ),
            "conformance_08" => one(
                Check::Frames,
                conformance::check_frames(&mut renderer(stages)),
            ),
            "conformance_09" => one(
                Check::Damage,
                conformance::check_damage(&mut renderer(stages)),
            ),
            "conformance_10" => one(
                Check::Reuse,
                conformance::check_reuse(&mut renderer(stages)),
            ),
            "conformance_11" => one(
                Check::Sequences,
                conformance::check_sequences(prepare, &mut renderer(stages)),
            ),
            "conformance_12" => one(
                Check::Corpus,
                conformance::check_corpus(prepare, &mut renderer(stages)),
            ),
            "conformance_14" => one(
                Check::ClippedFrames,
                conformance::check_clipped_frames(prepare, &mut renderer(stages)),
            ),
            "conformance_all" => {
                let report = conformance::run_all(prepare, &mut renderer(stages));
                conformance::assert_conforms(&report);
                assert_clean(&report, &Check::ALL);
            }
            "goldens" => {
                assert_goldens_clean(&goldens::check_goldens(prepare, &mut renderer(stages)));
            }
            "generated" => assert_cases_equal_cpu(&generated_cases(), &make),
            "multiapp" => assert_cases_equal_cpu(&multiapp_cases(None), &make),
            "multiapp_rounded" => assert_cases_equal_cpu(&rounded_multiapp_cases(), &make),
            "values_generated" => assert_raster_values_equal_cpu(&generated_cases(), &make),
            "values_multiapp" => {
                assert_raster_values_equal_cpu(&multiapp_cases(None), &make);
                assert_raster_values_equal_cpu(&rounded_multiapp_cases(), &make);
            }
            "stack_bound" => stack_bound(stages),
            _ => panic!("unknown check {check}"),
        }
    }

    /// `depth` groups nested in a chain, each of opacity 200 so that
    /// every one pushes a level, and one instance in the innermost, on a
    /// 40 × 30 surface.
    fn chain_frame(r: RasterId, depth: u32) -> Frame {
        let mut f = Frame::new(SurfaceSize::new(40, 30), Color::new(30, 30, 30, 255));
        f.groups = (0..depth)
            .map(|g| Group {
                parent: g,
                opacity: 200,
                clip: None,
            })
            .collect();
        let mut ins = super::stage_check::instance(r, 0, 0, Color::new(0, 120, 200, 220), depth);
        ins.opacity = 200;
        f.instances = vec![ins];
        f
    }

    /// At every tile size: a chain of 32 groups (33 levels) renders as
    /// `cpu` does, and `render_unchecked` of a chain of 33, damaged in
    /// one corner, returns a non-zero error word and leaves every pixel
    /// outside D_T as it was.
    fn stack_bound(stages: Stages) {
        let shape = fill(rect(1, 1, 38, 28), FillRule::NonZero);
        for tile in TileSize::ALL {
            let what = format!("stack bound, T{}", tile.pixels());
            let mut r = renderer(stages);
            let mut cpu = CpuRenderer::new();
            let id = r.rasterize(&shape).expect("rasterize");
            assert_eq!(cpu.rasterize(&shape).expect("cpu rasterize"), id);

            let mut deep = chain_frame(id, 32);
            deep.damage = vec![Rect::of_surface(deep.size)];
            let mut got = Target::new(deep.size);
            let mut want = Target::new(deep.size);
            r.render(&deep, tile, &mut got).expect("depth 32 renders");
            cpu.render(&deep, tile, &mut want)
                .expect("cpu renders depth 32");
            let cmp = compare_exact(&got, &want);
            assert!(cmp.equal(), "{what}: depth 32 differs from cpu: {cmp}");

            let mut over = chain_frame(id, 33);
            over.damage = vec![Rect::new(1, 1, 3, 3)];
            let mut target = Target::new(over.size);
            let pattern = target_pattern((over.size.width * over.size.height) as usize);
            for (px, word) in target
                .as_bytes_mut()
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(pattern)
            {
                px.copy_from_slice(&word.to_le_bytes());
            }
            let before = target.clone();
            let error = r.render_unchecked(&over, tile, &mut target);
            assert_ne!(error, 0, "{what}: a chain of 33 left the error word 0");
            let damage = Damage::of(&over.damage, tile, over.size);
            let t = tile.pixels();
            let w = over.size.width;
            for (q, (a, b)) in target
                .as_bytes()
                .as_chunks::<4>()
                .0
                .iter()
                .zip(before.as_bytes().as_chunks::<4>().0)
                .enumerate()
            {
                let (x, y) = (q as u32 % w, q as u32 / w);
                let in_dt = damage.tiles.iter().any(|&word| {
                    let tx = TILE.field("tx").get(word.into()) as u32;
                    let ty = TILE.field("ty").get(word.into()) as u32;
                    x / t == tx && y / t == ty
                });
                assert!(
                    in_dt || a == b,
                    "{what}: pixel ({x}, {y}) outside D_T written"
                );
            }
        }
    }

    // ------------------------------------------------- forced capacity

    fn capacity(stages: Stages, set: &str) {
        if set == "banded" {
            return banded(stages);
        }
        let cases = match set {
            "generated" => generated_cases(),
            "multiapp" => multiapp_cases(None),
            "multiapp_rounded" => rounded_multiapp_cases(),
            _ => panic!("unknown case set {set}"),
        };
        for case in &cases {
            for tile in TileSize::ALL {
                for (reuse, damage) in MODES {
                    let forced = forced_capacity(&case.sequence, reuse, damage, tile);
                    let what = format!(
                        "{}, T{}, {reuse:?} {damage:?}, forced capacity {} to {}",
                        case.name,
                        tile.pixels(),
                        forced.start,
                        forced.max
                    );
                    let mut cpu = CpuRenderer::new();
                    let want = play_ok(&what, &case.sequence, &mut cpu, reuse, damage, tile);
                    let mut r = renderer(stages);
                    r.force_capacity(Capacity {
                        start: forced.start,
                        max: forced.max,
                    });
                    let got = play_ok(&what, &case.sequence, &mut r, reuse, damage, tile);
                    assert_frames_equal(&what, &got, &want);
                    let log = r.pass_log();
                    assert_eq!(
                        (log.grows > 0, log.banded_renders > 0),
                        (forced.grows, forced.bands),
                        "{what}: (grew, banded) differs from the model's: {log:?}"
                    );
                    assert!(
                        forced.grows && forced.bands,
                        "{what}: the play does not both grow and band"
                    );
                }
            }
        }
    }

    /// The banded plays at each tile size: every frame equals `cpu`'s,
    /// and the pass log equals the model's.
    ///
    /// Mutation checked, each in `model::band::bands` (so the model's
    /// predicted log changes with it and only the pixels can tell): the
    /// last band not drawn, the first band not drawn, and a split row's
    /// second half not drawn each fail `forced_capacity::place_banded`
    /// and `place_generated` on a frame that differs from `cpu`'s.
    fn banded(stages: Stages) {
        for tile in TileSize::ALL {
            for (damage, capacity) in BANDED_PLAYS {
                let want_log = banded_play(damage, capacity, tile);
                let what = format!(
                    "banded, T{}, {damage:?} {capacity:?}, forced capacity {}",
                    tile.pixels(),
                    want_log.capacity
                );
                let mut cpu = CpuRenderer::new();
                let mut r = renderer(stages);
                for (n, f) in banded_fills().iter().enumerate() {
                    let id = RasterId(n as u32);
                    assert_eq!(cpu.rasterize(f).expect("cpu rasterize"), id);
                    assert_eq!(r.rasterize(f).expect("rasterize"), id);
                }
                r.force_capacity(Capacity {
                    start: want_log.capacity,
                    max: want_log.capacity,
                });
                let mut got = Target::new(BANDED_SURFACE);
                let mut want = Target::new(BANDED_SURFACE);
                for (k, frame) in banded_frames(damage).iter().enumerate() {
                    cpu.render(frame, tile, &mut want).expect("cpu render");
                    r.render(frame, tile, &mut got).expect("render");
                    let cmp = compare_exact(&got, &want);
                    assert!(cmp.equal(), "{what}, frame {k}: differs from cpu: {cmp}");
                }
                let log = r.pass_log();
                assert_eq!(
                    (log.passes, log.grows, log.banded_renders),
                    (want_log.passes, 0, want_log.banded_renders),
                    "{what}: the pass log differs from the model's {want_log:?}"
                );
                let bands: Vec<usize> = want_log.bands.iter().map(Vec::len).collect();
                println!("{what}: {log:?}, bands per render {bands:?}");
            }
        }
    }

    // ---------------------------------------------------- repeated runs

    /// SEQUENCE_SEEDS' sequences (check 11's) and the six generated
    /// cases, each at one tile size, taking 4, 8 and 16 in turn.
    fn repeated_cases() -> Vec<(Case, TileSize)> {
        let mut cases: Vec<Case> = SEQUENCE_SEEDS
            .iter()
            .map(|&seed| Case {
                name: format!("sequence seed {seed:#x}"),
                sequence: generate::sequence(seed, SEQUENCE_SURFACE, SEQUENCE_STEPS),
            })
            .collect();
        cases.extend(generated_cases());
        cases
            .into_iter()
            .enumerate()
            .map(|(n, c)| (c, TileSize::ALL[n % 3]))
            .collect()
    }

    /// Requires two plays' frames to be equal byte for byte.
    #[track_caller]
    fn assert_same_frames(what: &str, got: &[Target], first: &[Target]) {
        assert_eq!(got.len(), first.len(), "{what}: frame count");
        for (k, (a, b)) in got.iter().zip(first).enumerate() {
            let cmp = compare_exact(a, b);
            assert!(cmp.equal(), "{what}, frame {k}: differs from run 1: {cmp}");
        }
    }

    fn repeat(name: &str) {
        let runs = match name {
            "once" => 1,
            "twenty" => 20,
            "two_hundred" => {
                if cfg!(debug_assertions) {
                    panic!("the 200 repeated runs run in release only");
                }
                200
            }
            _ => panic!("unknown repeat case {name}"),
        };
        let (reuse, damage) = (Reuse::Retain, DamageMode::Minimal);
        for (case, tile) in repeated_cases() {
            let sequence: &Sequence = &case.sequence;
            let mut cpu = CpuRenderer::new();
            let what = format!("{}, T{}", case.name, tile.pixels());
            let want = play_ok(&what, sequence, &mut cpu, reuse, damage, tile);
            let mut first: Option<Vec<Target>> = None;
            for run in 1..=runs {
                let what = format!("{what}, run {run} of {runs}");
                let mut r = renderer(Stages::All);
                let got = play_ok(&what, sequence, &mut r, reuse, damage, tile);
                if let Some(f) = &first {
                    assert_same_frames(&what, &got, f);
                }
                assert_frames_equal(&what, &got, &want);
                if first.is_none() {
                    first = Some(got);
                }
            }
            println!("{what}: {runs} runs equal");
        }
    }
}
