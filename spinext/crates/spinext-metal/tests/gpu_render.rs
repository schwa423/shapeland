// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `MetalRenderer` on this machine's GPU (design/006, "Testing plan"), as
//! cases of the GPU harness (`harness`, described in `gpu.rs`): each in a
//! child process, under API and shader validation unless it says
//! otherwise, killed at its timeout, run only when
//! `SPINEXT_REQUIRE_METAL=1` is set (D-21) and otherwise printing a skip
//! line and passing.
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
//! - `forced_capacity::*`: at the place and all selections (design/007,
//!   "Capacity without a measuring pass"), every play of the equals-`cpu`
//!   cases with the most keys one pass holds forced small (from the
//!   model's candidates), and the banded plays (`stage_check::banded_frames`,
//!   whose every damaged pixel changes each frame) at a capacity of whole
//!   tile rows and at one that splits a row by columns: every render's key
//!   log equals the model's bands (each band's tiles, candidates and
//!   capacity, sorted bits and sort passes), no tile is rendered twice,
//!   every frame equals `cpu`'s, and at the place selection every band's
//!   place, sort and segment equal the model's packed stages; unforced,
//!   every render is one pass whose capacity is its candidates.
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
mod image_cases;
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
/// Check 15: about 1,800 cases, a minute in the child on the M1 Max.
const CHECK_15: Duration = Duration::from_secs(15 * MIN);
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

            /// Check 15: frames with images, each compared with `cpu`'s.
            #[test]
            #[ignore = "i5"]
            fn conformance_15_images() {
                run_in_child(concat!($selection, "/conformance_15"), CHECK_15);
            }

            /// Check 15's renders into images.
            #[test]
            #[ignore = "i5"]
            fn conformance_15_renders_into_images() {
                run_in_child(concat!($selection, "/into_images"), CHECK_MEDIUM);
            }

            /// The goldens of scenes with images.
            #[test]
            #[ignore = "i5"]
            fn image_goldens() {
                run_in_child(concat!($selection, "/image_goldens"), CHECK_SMALL);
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

/// A forced small key capacity draws frames in the model's bands from
/// candidates, each fitting it, and changes no byte against `cpu`;
/// unforced, every render is one pass at its candidates.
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
    fn once_under_full_validation() {
        run_in_child("repeat/once", REPEAT_ONCE);
    }

    /// Twenty runs under full validation.
    #[test]
    fn twenty_under_full_validation() {
        run_in_child("repeat/twenty", REPEAT_TWENTY);
    }

    /// 200 runs under API validation only. Release only: in debug it
    /// refuses to run, with the variable set. The one run and the twenty
    /// runs under full validation are the two tests above.
    #[test]
    fn two_hundred_under_api_validation_in_release() {
        if require_metal() && cfg!(debug_assertions) {
            panic!(
                "the 200 repeated runs run in release only: \
                 cargo test --release -p spinext-metal --test gpu_render"
            );
        }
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
    use std::collections::BTreeMap;

    use spinext_core::layout::{MAX_KEY_CAPACITY, PlaceItem};
    use spinext_core::{
        Color, Error, FillRule, Frame, Group, PreparedFill, RasterId, RasterValue, Rect, Renderer,
        SurfaceSize, Target, TileSize,
    };
    use spinext_cpu::CpuRenderer;
    use spinext_metal::metal::MTLCreateSystemDefaultDevice;
    use spinext_metal::model::band::Band;
    use spinext_metal::model::composite::{self, CompositeInputs, Rgba8};
    use spinext_metal::model::packed::{self, RasterBound};
    use spinext_metal::model::place::{self, Damage};
    use spinext_metal::model::pool::RasterPool;
    use spinext_metal::model::rasterize::RasterBuffers;
    use spinext_metal::model::{rasterize, sort};
    use spinext_metal::renderer::MetalRenderer;
    use spinext_metal::renderer::testing::{Hooks, KeyLog, KeyPass, Stages};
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
    use super::image_cases::AsKit;
    use super::stage_check::{
        BANDED_PLAYS, BandedCapacity, MODES, Staged, all_staged, assert_buffers_equal,
        banded_fills, banded_frames, composite_buffers, fill, packed_place_buffers,
        packed_sort_buffers, place_buffers, rasterize_buffers, rect, scenes, segment_buffers,
        sort_buffers, target_pattern,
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
            "conformance_15" => one(
                Check::Images,
                conformance::check_images_against(
                    prepare,
                    &mut renderer(stages),
                    &mut CpuRenderer::new(),
                ),
            ),
            "into_images" => one(
                Check::Images,
                conformance::check_renders_into_images(prepare, &mut AsKit(renderer(stages))),
            ),
            "image_goldens" => {
                let report = goldens::check_goldens_images(&mut renderer(stages));
                conformance::assert_conforms(&report);
                let list = goldens::load_image_list().expect("goldens-images.txt");
                let cases = report.summary(Check::Goldens).map_or(0, |s| s.cases);
                assert_eq!(cases, list.len(), "every golden compared\n{report}");
            }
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

    /// What a renderer under [`Planned`] reports of its keys.
    trait KeyLogged: Renderer {
        /// The last render's key log; `None` for `cpu`, which has none.
        fn logged(&self) -> Option<KeyLog>;
    }

    impl KeyLogged for CpuRenderer {
        fn logged(&self) -> Option<KeyLog> {
            None
        }
    }

    impl KeyLogged for MetalRenderer {
        fn logged(&self) -> Option<KeyLog> {
            Some(self.key_log())
        }
    }

    /// A raster a [`Planned`] renderer holds, as the model has it.
    struct HeldRaster {
        /// The model's raster: its header gives the exact bound.
        raster: RasterBuffers,
        /// The bound the renderer records when it queues the fill.
        queued_bound: RasterBound,
        /// Queued and not yet flushed (all stages on the GPU only).
        queued: bool,
        /// Its header known to the CPU, so the exact bound is used.
        learned: bool,
    }

    /// One render as the model plans it (design/007, "Capacity without a
    /// measuring pass").
    struct Plan {
        /// The key log the renderer must report.
        log: KeyLog,
        /// The most candidates any one damaged tile has.
        largest_tile: u64,
        /// The most candidates any one tile row of D_T's box has.
        largest_row: u64,
    }

    /// `inner` with the model's plan of every render beside it: the
    /// bound of each raster as the renderer knows it (with all stages on
    /// the GPU, the queued fill's bound until a release or raster value
    /// read has read its header; the header's otherwise), the place items from
    /// those bounds, one pass when their candidates fit `max`, else the
    /// bands of `packed::candidate_bands`, each pass's capacity its
    /// candidates and its key `packed::frame_key`'s. A Metal renderer's
    /// key log must equal the plan after every render; with `stage_gpu`,
    /// every band of a banded render also runs place, sort and segment
    /// alone on that renderer, equal to the model's packed stages.
    struct Planned<'a, R> {
        what: String,
        inner: R,
        stages: Stages,
        max: u32,
        held: BTreeMap<RasterId, HeldRaster>,
        plans: Vec<Plan>,
        stage_gpu: Option<&'a mut MetalRenderer>,
    }

    impl<'a, R: KeyLogged> Planned<'a, R> {
        fn new(what: &str, inner: R, stages: Stages, max: u32) -> Self {
            Self {
                what: what.to_string(),
                inner,
                stages,
                max,
                held: BTreeMap::new(),
                plans: Vec::new(),
                stage_gpu: None,
            }
        }

        /// What a release or read of `raster` does to the bounds: flushes
        /// the queue when `raster` is queued, then reads the header of
        /// every raster flushed.
        fn sync(&mut self, raster: RasterId) {
            if self.held[&raster].queued {
                self.held.values_mut().for_each(|h| h.queued = false);
            }
            for h in self.held.values_mut() {
                h.learned |= !h.queued;
            }
        }

        /// The renders drawn in more than one pass.
        fn banded(&self) -> usize {
            self.plans.iter().filter(|p| p.log.passes.len() > 1).count()
        }

        /// The model's plan of rendering `frame` at tile size `tile`.
        fn plan(&mut self, frame: &Frame, tile: TileSize) -> Plan {
            let what = format!("{}, frame {}", self.what, self.plans.len());
            let ids: Vec<RasterId> = self.held.keys().copied().collect();
            let bounds: Vec<RasterBound> = self
                .held
                .values()
                .map(|h| {
                    if h.learned {
                        RasterBound::of_header(&h.raster.header)
                    } else {
                        h.queued_bound
                    }
                })
                .collect();
            let tables = place::frame_tables(frame, |id| {
                ids.binary_search(&id).expect("a held raster") as u32
            });
            let size = frame.size;
            let damage = Damage::of(&frame.damage, tile, size);
            let mut plan = Plan {
                log: KeyLog {
                    max_capacity: self.max,
                    ..KeyLog::default()
                },
                largest_tile: 0,
                largest_row: 0,
            };
            if damage.tiles.is_empty() {
                return plan;
            }
            let items = packed::place_items_from_bounds(&tables, &bounds, &damage, tile, size);
            plan.log.candidates = packed::candidates(&items);
            plan.largest_row = packed::candidates_per_row(&items, &damage)
                .into_iter()
                .max()
                .unwrap_or(0);
            plan.largest_tile = largest_tile(&items, &damage);
            let mut passes = Vec::new();
            match packed::key_capacity(plan.log.candidates, self.max) {
                Some(_) => passes.push((Band::of(&damage), damage.clone(), items)),
                None => {
                    for band in packed::candidate_bands(&items, &damage, self.max) {
                        let d = damage.band(band);
                        if d.tiles.is_empty() {
                            continue;
                        }
                        let items =
                            packed::place_items_from_bounds(&tables, &bounds, &d, tile, size);
                        passes.push((band, d, items));
                    }
                }
            }
            for (band, d, items) in &passes {
                let candidates = packed::candidates(items);
                assert!(
                    candidates <= u64::from(self.max),
                    "{what}: the model's band {band:?} holds {candidates} candidates, over {}",
                    self.max
                );
                let key = packed::frame_key(&tables, items, d);
                plan.log.passes.push(KeyPass {
                    band: *band,
                    candidates,
                    capacity: u32::try_from(candidates).expect("candidates within a pass"),
                    sorted_bits: key.sorted_bits(),
                    sort_passes: (key.row_bits() + key.column_bits()).div_ceil(8),
                });
            }
            for &word in &damage.tiles {
                let tx = TILE.field("tx").get(word.into()) as u32;
                let ty = TILE.field("ty").get(word.into()) as u32;
                let n = passes.iter().filter(|p| p.0.contains(tx, ty)).count();
                assert_eq!(n, 1, "{what}: the model's tile ({tx}, {ty}) in {n} bands");
            }
            if let (Some(gpu), true) = (self.stage_gpu.as_deref_mut(), passes.len() > 1) {
                let mut pool = RasterPool::default();
                for (n, h) in self.held.values().enumerate() {
                    assert_eq!(pool.add(h.raster.clone()), n as u32, "header index");
                }
                let view = pool.view();
                for (n, (band, d, items)) in passes.iter().enumerate() {
                    let what = format!("{what}, band {n} {band:?}");
                    let key = packed::frame_key(&tables, items, d);
                    let placed = packed::place_packed(items, &tables, &view, d, tile, key);
                    let got = gpu.run_place_packed(items, &tables, &view, d, tile, key);
                    assert_buffers_equal(
                        &what,
                        &packed_place_buffers(&got, tile, key),
                        &packed_place_buffers(&placed, tile, key),
                    );
                    let sorted = packed::sort_packed(&placed.keys, key);
                    let got = gpu.run_sort_packed(&placed.keys, key);
                    assert_buffers_equal(
                        &what,
                        &packed_sort_buffers(&got, key),
                        &packed_sort_buffers(&sorted, key),
                    );
                    let ranges = packed::segment_packed(&sorted, d, key);
                    let got = gpu.run_segment_packed(&sorted, d, key);
                    assert_buffers_equal(&what, &segment_buffers(&got), &segment_buffers(&ranges));
                }
            }
            plan
        }
    }

    /// The most candidates any one tile of D_T's box has: the items whose
    /// rectangle holds it.
    fn largest_tile(items: &[PlaceItem], damage: &Damage) -> u64 {
        let w = (damage.tx1 - damage.tx0) as usize;
        let mut counts = vec![0u64; w * (damage.ty1 - damage.ty0) as usize];
        for i in items {
            for ty in i.ty0..i.ty1 {
                let row = (ty - damage.ty0) as usize * w;
                for tx in i.tx0..i.tx1 {
                    counts[row + (tx - damage.tx0) as usize] += 1;
                }
            }
        }
        counts.into_iter().max().unwrap_or(0)
    }

    impl<R: KeyLogged> Renderer for Planned<'_, R> {
        fn name(&self) -> &str {
            self.inner.name()
        }

        fn rasterize(&mut self, fill: &PreparedFill) -> Result<RasterId, Error> {
            let id = self.inner.rasterize(fill)?;
            let segments = rasterize::segments_of(fill);
            let (raster, _) = rasterize::rasterize(&segments, rasterize::rule_word(fill.rule));
            let queued = self.stages == Stages::All;
            self.held.insert(
                id,
                HeldRaster {
                    raster,
                    queued_bound: RasterBound::of_segments(&segments),
                    queued,
                    learned: !queued,
                },
            );
            Ok(id)
        }

        fn release(&mut self, raster: RasterId) -> Result<(), Error> {
            self.inner.release(raster)?;
            self.sync(raster);
            self.held.remove(&raster);
            Ok(())
        }

        fn raster_value(&mut self, raster: RasterId) -> Result<RasterValue, Error> {
            let value = self.inner.raster_value(raster)?;
            self.sync(raster);
            Ok(value)
        }

        fn render(
            &mut self,
            frame: &Frame,
            tile: TileSize,
            target: &mut Target,
        ) -> Result<(), Error> {
            let plan = self.plan(frame, tile);
            self.inner.render(frame, tile, target)?;
            // A render flushes the queue; it reads no header.
            self.held.values_mut().for_each(|h| h.queued = false);
            if let Some(log) = self.inner.logged() {
                assert_eq!(
                    log,
                    plan.log,
                    "{}, frame {}: the key log differs from the model's",
                    self.what,
                    self.plans.len()
                );
            }
            self.plans.push(plan);
            Ok(())
        }
    }

    /// The capacity a forced play uses, from the model's plans of the
    /// play unforced: the most candidates of any one tile, or a quarter
    /// of the largest render's, or 2, whichever is most, so that every
    /// band holds a tile and the largest render needs a few bands.
    fn forced_max(what: &str, plans: &[Plan]) -> u32 {
        let largest = plans.iter().map(|p| p.log.candidates).max().unwrap_or(0);
        let tile = plans.iter().map(|p| p.largest_tile).max().unwrap_or(0);
        let max = tile.max(largest / 4).max(2);
        assert!(
            largest > max,
            "{what}: no render's {largest} candidates exceed a capacity of {max}"
        );
        u32::try_from(max)
            .expect("a capacity within u32")
            .min(MAX_KEY_CAPACITY)
    }

    /// For each case, tile size and mode: the play beside `cpu` (whose
    /// plans choose the capacity), then on the GPU with the maximum key
    /// capacity forced to [`forced_max`], every render's key log equal to
    /// the model's bands, some render banded, every frame equal to
    /// `cpu`'s; at the place selection every band's place, sort and
    /// segment equal the model's. Then unforced: every render one pass
    /// whose capacity is its candidates, every frame equal to `cpu`'s.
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
        let mut stage_gpu = renderer(stages);
        for case in &cases {
            for tile in TileSize::ALL {
                for (reuse, damage) in MODES {
                    let what = format!("{}, T{}, {reuse:?} {damage:?}", case.name, tile.pixels());
                    let mut cpu = Planned::new(&what, CpuRenderer::new(), stages, MAX_KEY_CAPACITY);
                    let want = play_ok(&what, &case.sequence, &mut cpu, reuse, damage, tile);
                    let max = forced_max(&what, &cpu.plans);

                    let forced_what = format!("{what}, capacity forced to {max}");
                    let mut r = renderer(stages);
                    r.force_key_capacity(max);
                    let mut forced = Planned::new(&forced_what, r, stages, max);
                    if stages == Stages::Place {
                        forced.stage_gpu = Some(&mut stage_gpu);
                    }
                    let got = play_ok(
                        &forced_what,
                        &case.sequence,
                        &mut forced,
                        reuse,
                        damage,
                        tile,
                    );
                    assert_frames_equal(&forced_what, &got, &want);
                    assert!(forced.banded() > 0, "{forced_what}: no render banded");

                    let mut unforced =
                        Planned::new(&what, renderer(stages), stages, MAX_KEY_CAPACITY);
                    let got = play_ok(&what, &case.sequence, &mut unforced, reuse, damage, tile);
                    assert_frames_equal(&what, &got, &want);
                    for (k, p) in unforced.plans.iter().enumerate() {
                        assert!(
                            p.log.passes.len() <= 1
                                && p.log
                                    .passes
                                    .iter()
                                    .all(|q| u64::from(q.capacity) == q.candidates),
                            "{what}, frame {k}: unforced, not one pass at its candidates: {:?}",
                            p.log
                        );
                    }
                    println!(
                        "{forced_what}: {} of {} renders banded",
                        forced.banded(),
                        forced.plans.len()
                    );
                }
            }
        }
    }

    /// The banded plays at each tile size, at a capacity from the
    /// model's candidates: the largest tile row's or a quarter of the
    /// largest render's, whichever is more (bands of whole rows), or one
    /// less than the largest tile row's (that row split by columns).
    /// Every render's key log equals the model's bands, every frame
    /// equals `cpu`'s, some render is banded, and at the second capacity
    /// some band is part of a row. At the place selection every band's
    /// place, sort and segment equal the model's.
    fn banded(stages: Stages) {
        let fills = banded_fills();
        let mut stage_gpu = renderer(stages);
        for tile in TileSize::ALL {
            for (damage, capacity) in BANDED_PLAYS {
                let frames = banded_frames(damage);
                let what = format!("banded, T{}, {damage:?} {capacity:?}", tile.pixels());
                let mut cpu = Planned::new(&what, CpuRenderer::new(), stages, MAX_KEY_CAPACITY);
                let mut want = Vec::new();
                play_frames(&mut cpu, &fills, &frames, tile, &mut want);
                let row = cpu.plans.iter().map(|p| p.largest_row).max().unwrap_or(0);
                let largest = cpu
                    .plans
                    .iter()
                    .map(|p| p.log.candidates)
                    .max()
                    .unwrap_or(0);
                let largest_tile = cpu.plans.iter().map(|p| p.largest_tile).max().unwrap_or(0);
                let max = match capacity {
                    BandedCapacity::Rows => row.max(largest / 4),
                    BandedCapacity::Split => row - 1,
                };
                assert!(
                    max >= largest_tile.max(1),
                    "{what}: a capacity of {max} below the largest tile's {largest_tile}"
                );
                let max = u32::try_from(max).expect("a capacity within u32");
                let what = format!("{what}, capacity forced to {max}");
                let mut r = renderer(stages);
                r.force_key_capacity(max);
                let mut forced = Planned::new(&what, r, stages, max);
                if stages == Stages::Place {
                    forced.stage_gpu = Some(&mut stage_gpu);
                }
                let mut got = Vec::new();
                play_frames(&mut forced, &fills, &frames, tile, &mut got);
                for (k, (g, w)) in got.iter().zip(&want).enumerate() {
                    let cmp = compare_exact(g, w);
                    assert!(cmp.equal(), "{what}, frame {k}: differs from cpu: {cmp}");
                }
                assert!(forced.banded() > 0, "{what}: no render banded");
                let split = forced.plans.iter().any(|p| {
                    p.log.passes.iter().any(|a| {
                        a.band.height() == 1
                            && p.log
                                .passes
                                .iter()
                                .any(|b| b.band.ty0 == a.band.ty0 && b != a)
                    })
                });
                if capacity == BandedCapacity::Split {
                    assert!(split, "{what}: no row split by columns");
                }
                let bands: Vec<usize> = forced.plans.iter().map(|p| p.log.passes.len()).collect();
                println!("{what}: passes per render {bands:?}");
            }
        }
    }

    /// Rasterizes `fills` on `r` (fill `n` as `RasterId(n)`) and renders
    /// `frames` in turn into one target, pushing each frame's pixels.
    fn play_frames<R: KeyLogged>(
        r: &mut Planned<'_, R>,
        fills: &[PreparedFill],
        frames: &[Frame],
        tile: TileSize,
        out: &mut Vec<Target>,
    ) {
        for (n, f) in fills.iter().enumerate() {
            assert_eq!(r.rasterize(f).expect("rasterize"), RasterId(n as u32));
        }
        let mut target = Target::new(frames[0].size);
        for frame in frames {
            r.render(frame, tile, &mut target).expect("render");
            out.push(target.clone());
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
