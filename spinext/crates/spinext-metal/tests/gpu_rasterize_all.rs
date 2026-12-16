// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `Renderer::rasterize_all` on `MetalRenderer` at the all-GPU selection
//! (design/006, step s4-10), as cases of the GPU harness (`harness`,
//! described in `gpu.rs`): each in a child process under API and shader
//! validation, killed at its timeout, run only when
//! `SPINEXT_REQUIRE_METAL=1` is set (D-21) and otherwise printing a skip
//! line and passing.
//!
//! The checks are those of `spinext-cpu/tests/rasterize_all.rs`, against
//! `metal`'s own one-at-a-time `rasterize`: on the fills of `common`'s
//! generated and multi-app cases the batched rasters have the values of
//! one call per fill on a second renderer and on `cpu`, and frames
//! rendered from either set are equal; the empty slice, one fill, the
//! same fill twice, and an invalid fill first, in the middle and last.
//! One more case batches the fills (about 300) of the glyph-granularity
//! multi-app scene, most of them glyphs, in one call.
//!
//! Timeouts assume, in debug under shader validation, at most 3 s to
//! make a renderer and 0.1 s per GPU call, as `gpu_render.rs` does, and
//! are about 1.5 times that estimate or more.

mod common;
mod harness;

use std::env;
use std::time::Duration;

use harness::{CASE_VAR, run_in_child};

const MIN: u64 = 60;

/// A case of a few fills: two or three renderers, under 100 calls.
const SMALL: Duration = Duration::from_secs(2 * MIN);
/// The generated cases: 12 renderers, about 1,000 calls.
const GENERATED: Duration = Duration::from_secs(10 * MIN);
/// The multi-app cases, plain or rounded: 6 renderers, about 1,000
/// rasterize calls, and `cpu`'s.
const MULTIAPP: Duration = Duration::from_secs(20 * MIN);
/// The glyph slice: two renderers, about 600 rasterize calls.
const GLYPHS: Duration = Duration::from_secs(5 * MIN);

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

#[test]
#[ignore = "s4-10"]
fn generated_sequences() {
    run_in_child("rasterize_all/generated", GENERATED);
}

#[test]
#[ignore = "s4-10"]
fn multiapp_scenes() {
    run_in_child("rasterize_all/multiapp", MULTIAPP);
}

#[test]
#[ignore = "s4-10"]
fn rounded_multiapp_scenes() {
    run_in_child("rasterize_all/rounded_multiapp", MULTIAPP);
}

/// A few hundred fills in one call, so that one command buffer holds
/// many fills.
#[test]
#[ignore = "s4-10"]
fn glyph_slice() {
    run_in_child("rasterize_all/glyphs", GLYPHS);
}

#[test]
#[ignore = "s4-10"]
fn empty_slice() {
    run_in_child("rasterize_all/empty", SMALL);
}

#[test]
#[ignore = "s4-10"]
fn one_fill() {
    run_in_child("rasterize_all/one", SMALL);
}

#[test]
#[ignore = "s4-10"]
fn same_fill_twice() {
    run_in_child("rasterize_all/twice", SMALL);
}

#[test]
#[ignore = "s4-10"]
fn invalid_fill_first() {
    run_in_child("rasterize_all/invalid_first", SMALL);
}

#[test]
#[ignore = "s4-10"]
fn invalid_fill_in_the_middle() {
    run_in_child("rasterize_all/invalid_middle", SMALL);
}

#[test]
#[ignore = "s4-10"]
fn invalid_fill_last() {
    run_in_child("rasterize_all/invalid_last", SMALL);
}

#[cfg(target_os = "macos")]
mod cases {
    use std::collections::BTreeMap;

    use objc2::rc::autoreleasepool;
    use spinext_core::{
        Error, FillRule, PreparedFill, RasterId, Rect, Renderer, Segment, Target, TileSize,
        validate_prepared_fill,
    };
    use spinext_cpu::CpuRenderer;
    use spinext_metal::metal::MTLCreateSystemDefaultDevice;
    use spinext_metal::renderer::MetalRenderer;
    use spinext_metal::renderer::testing::Stages;
    use spinext_testkit::compare::compare_exact;
    use spinext_testkit::generate::Sequence;
    use spinext_testkit::scene::FillId;

    use super::common::{generated_cases, multiapp_cases, rounded_multiapp_cases};
    use super::harness::{NO_DEVICE, PASSED};

    pub fn run(case: &str) {
        if MTLCreateSystemDefaultDevice().is_none() {
            println!("{NO_DEVICE}");
            return;
        }
        let name = case
            .strip_prefix("rasterize_all/")
            .unwrap_or_else(|| panic!("GPU case {case}: not a rasterize_all case"));
        autoreleasepool(|_| match name {
            "generated" => {
                for case in generated_cases() {
                    assert_batch_equals_one_at_a_time(&case.name, &case.sequence);
                }
            }
            "multiapp" => {
                for case in multiapp_cases(None) {
                    assert_batch_equals_one_at_a_time(&case.name, &case.sequence);
                }
            }
            "rounded_multiapp" => {
                for case in rounded_multiapp_cases() {
                    assert_batch_equals_one_at_a_time(&case.name, &case.sequence);
                }
            }
            "glyphs" => glyphs(),
            "empty" => empty_slice(),
            "one" => one_fill(),
            "twice" => same_fill_twice(),
            "invalid_first" => assert_invalid_at(0, false),
            "invalid_middle" => assert_invalid_at(3, false),
            "invalid_last" => {
                let n = some_fills().len();
                assert_invalid_at(n, true);
            }
            _ => panic!("unknown GPU case {case}"),
        });
        println!("{PASSED}: {case}");
    }

    fn make() -> MetalRenderer {
        MetalRenderer::with_stages(Stages::All).expect("a Metal device")
    }

    // ------------------------------------------------------------ helpers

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

    /// One `rasterize` call per fill, in slice order.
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

    #[track_caller]
    fn assert_distinct(what: &str, ids: &[RasterId], earlier: &[RasterId]) {
        for (k, id) in ids.iter().enumerate() {
            assert!(
                !ids[..k].contains(id) && !earlier.contains(id),
                "{what}: id {id:?} at {k} is returned twice"
            );
        }
    }

    /// Requires `got`'s raster `a[k]` to have the value of `want`'s raster
    /// `b[k]`, for every k.
    #[track_caller]
    fn assert_values_equal(
        what: &str,
        got: &mut dyn Renderer,
        a: &[RasterId],
        want: &mut dyn Renderer,
        b: &[RasterId],
    ) {
        assert_eq!(a.len(), b.len(), "{what}: raster count");
        for (k, (&x, &y)) in a.iter().zip(b).enumerate() {
            let gv = got
                .raster_value(x)
                .unwrap_or_else(|e| panic!("{what}: {} raster_value of fill {k}: {e}", got.name()));
            let wv = want.raster_value(y).unwrap_or_else(|e| {
                panic!("{what}: {} raster_value of fill {k}: {e}", want.name())
            });
            assert!(
                gv == wv,
                "{what}: fill {k}: the batched raster's value differs from one rasterize call's"
            );
        }
    }

    /// Requires `r` to hold exactly `held` among the ids 0 to `bound`.
    #[track_caller]
    fn assert_holds_only(what: &str, r: &mut dyn Renderer, held: &[RasterId], bound: u32) {
        for n in 0..=bound {
            let id = RasterId(n);
            let known = r.raster_value(id).is_ok();
            assert_eq!(
                known,
                held.contains(&id),
                "{what}: {} holds {id:?}: {known}",
                r.name()
            );
        }
    }

    /// An id bound past every id `held` and `extra` more.
    fn probe_bound(held: &[RasterId], extra: usize) -> u32 {
        held.iter().map(|id| id.0).max().unwrap_or(0) + 4 * extra as u32 + 64
    }

    /// On a fresh renderer, `rasterize_all` of every fill `sequence` uses
    /// gives rasters whose values equal those of one `rasterize` per fill on
    /// a second fresh renderer and on `cpu`, and every frame of the sequence, rendered
    /// whole at each tile size from either set, is equal.
    #[track_caller]
    fn assert_batch_equals_one_at_a_time(what: &str, sequence: &Sequence) {
        let (ids, fills): (Vec<FillId>, Vec<PreparedFill>) =
            prepared_fills(sequence).into_iter().unzip();
        let (mut a, mut b) = (make(), make());
        let batched = a
            .rasterize_all(&fills)
            .unwrap_or_else(|e| panic!("{what}: rasterize_all: {e}"));
        assert_eq!(batched.len(), fills.len(), "{what}: id count");
        assert_distinct(what, &batched, &[]);
        let single = one_at_a_time(&mut b, &fills);
        assert_values_equal(what, &mut a, &batched, &mut b, &single);
        let mut cpu = CpuRenderer::new();
        let on_cpu = one_at_a_time(&mut cpu, &fills);
        assert_values_equal(what, &mut a, &batched, &mut cpu, &on_cpu);

        let a_map: BTreeMap<FillId, RasterId> = ids.iter().copied().zip(batched).collect();
        let b_map: BTreeMap<FillId, RasterId> = ids.iter().copied().zip(single).collect();
        for (n, scene) in sequence.scenes().enumerate() {
            for tile in TileSize::ALL {
                let what = format!("{what}, frame {n}, T{}", tile.pixels());
                let mut targets = Vec::new();
                for (r, map) in [(&mut a, &a_map), (&mut b, &b_map)] {
                    let mut frame = scene
                        .to_frame(map)
                        .unwrap_or_else(|f| panic!("{what}: no raster for {f}"));
                    frame.damage = vec![Rect::of_surface(frame.size)];
                    let mut target = Target::new(frame.size);
                    r.render(&frame, tile, &mut target)
                        .unwrap_or_else(|e| panic!("{what}: render: {e}"));
                    targets.push(target);
                }
                let cmp = compare_exact(&targets[0], &targets[1]);
                assert!(cmp.equal(), "{what}: frames differ: {cmp}");
            }
        }
    }

    /// A few valid fills from the first generated sequence.
    fn some_fills() -> Vec<PreparedFill> {
        let sequence = generated_cases().swap_remove(0).sequence;
        let fills: Vec<PreparedFill> = prepared_fills(&sequence)
            .into_iter()
            .map(|(_, f)| f)
            .take(6)
            .collect();
        assert!(fills.len() >= 3, "the first generated case has few fills");
        fills
    }

    /// A fill with a vertex beyond 2^20 subpixels at `(x, y)`.
    fn invalid_fill(x: i32, y: i32) -> PreparedFill {
        PreparedFill {
            segments: vec![Segment::new(0, 0, 64, 64), Segment::new(64, 64, x, y)],
            rule: FillRule::NonZero,
        }
    }

    /// With rasters already held, a slice with an invalid fill at `at` (and,
    /// unless it is last, a second invalid fill after it) fails with the
    /// first invalid fill's error, retains nothing, and leaves the held
    /// rasters as they were; the renderer then rasterizes the valid fills as
    /// a fresh one does.
    #[track_caller]
    fn assert_invalid_at(at: usize, last: bool) {
        let valid = some_fills();
        let first = invalid_fill(1 << 21, 32);
        let second = invalid_fill(32, -(1 << 21));
        let want: Error = validate_prepared_fill(&first).expect_err("the first fill is invalid");
        assert_ne!(
            Err(want),
            validate_prepared_fill(&second),
            "the two invalid fills give different errors"
        );
        let mut slice = valid.clone();
        slice.insert(at, first);
        if !last {
            slice.push(second);
        }
        let what = format!("invalid fill at {at} of {}", slice.len());

        let mut r = make();
        let mut reference = make();
        let held = one_at_a_time(&mut r, &valid[..2]);
        let held_ref = one_at_a_time(&mut reference, &valid[..2]);
        assert_eq!(r.rasterize_all(&slice), Err(want), "{what}: the error");
        assert_holds_only(&what, &mut r, &held, probe_bound(&held, slice.len()));
        assert_values_equal(&what, &mut r, &held, &mut reference, &held_ref);

        let after = r
            .rasterize_all(&valid)
            .unwrap_or_else(|e| panic!("{what}: rasterize_all of the valid fills after: {e}"));
        assert_distinct(&what, &after, &held);
        let fresh = one_at_a_time(&mut reference, &valid);
        assert_values_equal(&what, &mut r, &after, &mut reference, &fresh);
    }

    /// The fills of the glyph-granularity multi-app scene, about 300 of them
    /// and most of them glyphs, in one call: their values equal those of
    /// one call per fill on a second renderer and on `cpu`.
    fn glyphs() {
        let case = multiapp_cases(None).swap_remove(0);
        assert!(
            case.name.contains("Glyph"),
            "the first multi-app case is {}",
            case.name
        );
        let fills: Vec<PreparedFill> = prepared_fills(&case.sequence)
            .into_iter()
            .map(|(_, f)| f)
            .collect();
        assert!(fills.len() >= 250, "{}: {} fills", case.name, fills.len());
        let what = format!("{}, {} fills in one call", case.name, fills.len());
        let (mut a, mut b) = (make(), make());
        let batched = a
            .rasterize_all(&fills)
            .unwrap_or_else(|e| panic!("{what}: rasterize_all: {e}"));
        assert_distinct(&what, &batched, &[]);
        let single = one_at_a_time(&mut b, &fills);
        assert_values_equal(&what, &mut a, &batched, &mut b, &single);
        let mut cpu = CpuRenderer::new();
        let on_cpu = one_at_a_time(&mut cpu, &fills);
        assert_values_equal(&what, &mut a, &batched, &mut cpu, &on_cpu);
    }

    /// An empty slice gives no ids and retains nothing, on a fresh
    /// renderer and on one holding rasters.
    fn empty_slice() {
        let mut r = make();
        assert_eq!(r.rasterize_all(&[]), Ok(Vec::new()));
        assert_holds_only("empty slice, fresh", &mut r, &[], probe_bound(&[], 0));
        let held = one_at_a_time(&mut r, &some_fills()[..2]);
        assert_eq!(r.rasterize_all(&[]), Ok(Vec::new()));
        assert_holds_only("empty slice, held", &mut r, &held, probe_bound(&held, 0));
    }

    /// One fill gives one raster, with the value of one `rasterize`
    /// call, which can be released.
    fn one_fill() {
        let fills = some_fills();
        let (mut r, mut reference) = (make(), make());
        let got = r.rasterize_all(&fills[..1]).expect("rasterize_all");
        assert_eq!(got.len(), 1);
        let want = one_at_a_time(&mut reference, &fills[..1]);
        assert_values_equal("one fill", &mut r, &got, &mut reference, &want);
        assert_eq!(r.release(got[0]), Ok(()));
        assert_holds_only("one fill, released", &mut r, &[], probe_bound(&got, 1));
    }

    /// The same fill twice gives two rasters under distinct ids, each
    /// with the fill's value; releasing one leaves the other.
    fn same_fill_twice() {
        let fill = some_fills().swap_remove(1);
        let (mut r, mut reference) = (make(), make());
        let got = r
            .rasterize_all(&[fill.clone(), fill.clone()])
            .expect("rasterize_all");
        assert_eq!(got.len(), 2);
        assert_distinct("same fill twice", &got, &[]);
        let want = one_at_a_time(&mut reference, &[fill.clone(), fill]);
        assert_values_equal("same fill twice", &mut r, &got, &mut reference, &want);
        assert_eq!(r.release(got[0]), Ok(()));
        assert_values_equal(
            "same fill twice, one released",
            &mut r,
            &got[1..],
            &mut reference,
            &want[1..],
        );
        assert_holds_only(
            "same fill twice, one released",
            &mut r,
            &got[1..],
            probe_bound(&got, 2),
        );
    }
}
