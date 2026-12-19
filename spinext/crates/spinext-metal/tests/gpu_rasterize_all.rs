// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `Renderer::rasterize_all` on `MetalRenderer` at the all-GPU selection
//! (design/006), as cases of the GPU harness (`harness`,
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
//! The group cases force a small piece capacity, so that one call runs
//! many groups of fills, each in a command buffer, and fills over the
//! capacity alone in chunks. The renderer does not report its groups, so
//! the test computes them from each fill's piece bound (design/006,
//! stage 4: per segment with pieces, the pixel rows plus the pixel
//! columns it crosses plus one), and checks each bound against
//! `rasterize_chunks`: one `rasterize` at a capacity equal to the bound
//! takes one chunk, and below it more than one.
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
/// The hand-made group cases: a few dozen fills, about 200 calls.
const HANDMADE: Duration = Duration::from_secs(5 * MIN);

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
fn generated_sequences() {
    run_in_child("rasterize_all/generated", GENERATED);
}

#[test]
fn multiapp_scenes() {
    run_in_child("rasterize_all/multiapp", MULTIAPP);
}

#[test]
fn rounded_multiapp_scenes() {
    run_in_child("rasterize_all/rounded_multiapp", MULTIAPP);
}

/// A few hundred fills in one call, so that one command buffer holds
/// many fills.
#[test]
fn glyph_slice() {
    run_in_child("rasterize_all/glyphs", GLYPHS);
}

#[test]
fn empty_slice() {
    run_in_child("rasterize_all/empty", SMALL);
}

#[test]
fn one_fill() {
    run_in_child("rasterize_all/one", SMALL);
}

#[test]
fn same_fill_twice() {
    run_in_child("rasterize_all/twice", SMALL);
}

#[test]
fn invalid_fill_first() {
    run_in_child("rasterize_all/invalid_first", SMALL);
}

#[test]
fn invalid_fill_in_the_middle() {
    run_in_child("rasterize_all/invalid_middle", SMALL);
}

#[test]
fn invalid_fill_last() {
    run_in_child("rasterize_all/invalid_last", SMALL);
}

/// Hand-made fills at forced capacities whose groups hold one fill, two,
/// three, and uneven numbers.
#[test]
fn group_capacities() {
    run_in_child("rasterize_all/group_capacities", HANDMADE);
}

/// The fills of two multi-app scenes at several forced capacities, some
/// below the largest fill's bound.
#[test]
fn multiapp_group_capacities() {
    run_in_child("rasterize_all/multiapp_groups", MULTIAPP);
}

/// A fill over the capacity first, between two groups, after a full
/// group, twice in a row, and last.
///
/// Mutation checked, each in `MetalRenderer::rasterize_all`: a group
/// starting one fill late; a chunked fill rasterized again in the next
/// group; the group before a chunked fill left out; a chunked fill's
/// raster placed before the group that precedes it. Each fails this
/// case, `frames_from_small_groups`, `invalid_fill_after_groups` and
/// `multiapp_group_capacities`, and passes the cases written before
/// the capacity could be forced.
#[test]
fn chunked_fill_positions() {
    run_in_child("rasterize_all/chunked_positions", HANDMADE);
}

#[test]
fn every_fill_chunked() {
    run_in_child("rasterize_all/all_chunked", HANDMADE);
}

/// Frames rendered from rasters made in small groups and chunks equal
/// `cpu`'s.
#[test]
fn frames_from_small_groups() {
    run_in_child("rasterize_all/groups_frames", MULTIAPP);
}

#[test]
fn invalid_fill_after_groups() {
    run_in_child("rasterize_all/invalid_after_groups", HANDMADE);
}

#[cfg(target_os = "macos")]
mod cases {
    use std::collections::{BTreeMap, BTreeSet};
    use std::ops::Range;

    use objc2::rc::autoreleasepool;
    use spinext_core::{
        Error, FillRule, PreparedFill, RasterId, Rect, Renderer, Segment, Target, TileSize,
        validate_prepared_fill,
    };
    use spinext_cpu::CpuRenderer;
    use spinext_metal::metal::MTLCreateSystemDefaultDevice;
    use spinext_metal::model::rasterize::segments_of;
    use spinext_metal::renderer::MetalRenderer;
    use spinext_metal::renderer::testing::{Hooks, Stages};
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
            "group_capacities" => group_capacities(),
            "multiapp_groups" => multiapp_groups(),
            "chunked_positions" => chunked_positions(),
            "all_chunked" => all_chunked(),
            "groups_frames" => groups_frames(),
            "invalid_after_groups" => invalid_after_groups(),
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

    // ------------------------------------------------- groups and chunks

    /// The pixel grid lines (multiples of 32 subpixels) strictly between
    /// `a` and `b`.
    fn lines_between(a: i32, b: i32) -> u64 {
        let (lo, hi) = (i64::from(a.min(b)), i64::from(a.max(b)));
        let first = lo.div_euclid(32) + 1;
        let last = (hi - 1).div_euclid(32);
        u64::try_from(last - first + 1).unwrap_or(0)
    }

    /// Each segment's piece bound: 0 for a horizontal segment, else the
    /// pixel rows plus the pixel columns it crosses plus one.
    fn segment_bounds(fill: &PreparedFill) -> Vec<u64> {
        segments_of(fill)
            .iter()
            .map(|s| {
                if s.y0 == s.y1 {
                    0
                } else {
                    lines_between(s.y0, s.y1) + lines_between(s.x0, s.x1) + 1
                }
            })
            .collect()
    }

    fn piece_bound(fill: &PreparedFill) -> u64 {
        segment_bounds(fill).iter().sum()
    }

    /// The chunks one `rasterize` of `fill` takes at forced capacity
    /// `capacity`; the raster is released.
    fn chunks_at(probe: &mut MetalRenderer, fill: &PreparedFill, capacity: u64) -> u32 {
        probe.force_piece_capacity(u32::try_from(capacity).expect("a small capacity"));
        let id = probe.rasterize(fill).expect("rasterize on the probe");
        probe.flush();
        probe.release(id).expect("release on the probe");
        probe.rasterize_chunks()
    }

    /// Whether `fill` has two or more segments with pieces, so that a
    /// capacity below its bound splits it into two or more chunks.
    fn splits(fill: &PreparedFill) -> bool {
        segment_bounds(fill).iter().filter(|&&b| b > 0).count() >= 2
    }

    /// Each fill's piece bound, checked on `probe`: at a capacity equal
    /// to it the fill takes one chunk, and one below it, more than one.
    fn checked_bounds(what: &str, probe: &mut MetalRenderer, fills: &[PreparedFill]) -> Vec<u64> {
        fills
            .iter()
            .enumerate()
            .map(|(k, f)| {
                let b = piece_bound(f);
                if b >= 1 {
                    assert_eq!(
                        chunks_at(probe, f, b),
                        1,
                        "{what}: fill {k} at a capacity of its bound {b}"
                    );
                }
                if b >= 2 && splits(f) {
                    assert!(
                        chunks_at(probe, f, b - 1) >= 2,
                        "{what}: fill {k} at a capacity one below its bound {b}"
                    );
                }
                b
            })
            .collect()
    }

    /// One unit of a batched call: a group of fills sharing a command
    /// buffer, or a fill over the capacity rasterized alone in chunks.
    #[derive(Clone, Debug, PartialEq, Eq)]
    enum Unit {
        Group(Range<usize>),
        Chunked(usize),
    }

    /// The units `rasterize_all` makes of fills with piece bounds
    /// `bounds` at capacity `capacity`: consecutive fills while their
    /// bounds add to at most the capacity, and a fill over it alone.
    fn plan(bounds: &[u64], capacity: u64) -> Vec<Unit> {
        let mut out = Vec::new();
        let (mut start, mut sum) = (0, 0);
        for (k, &b) in bounds.iter().enumerate() {
            if b > capacity {
                if start < k {
                    out.push(Unit::Group(start..k));
                }
                out.push(Unit::Chunked(k));
                (start, sum) = (k + 1, 0);
            } else if sum + b > capacity {
                out.push(Unit::Group(start..k));
                (start, sum) = (k, b);
            } else {
                sum += b;
            }
        }
        if start < bounds.len() {
            out.push(Unit::Group(start..bounds.len()));
        }
        out
    }

    /// The sizes of the groups of `units`, in order.
    fn group_sizes(units: &[Unit]) -> Vec<usize> {
        units
            .iter()
            .filter_map(|u| match u {
                Unit::Group(r) => Some(r.len()),
                Unit::Chunked(_) => None,
            })
            .collect()
    }

    fn chunked(units: &[Unit]) -> Vec<usize> {
        units
            .iter()
            .filter_map(|u| match u {
                Unit::Chunked(k) => Some(*k),
                Unit::Group(_) => None,
            })
            .collect()
    }

    /// On one renderer, `rasterize_all` of `fills` at each forced capacity
    /// in turn gives ids distinct from each other and from every earlier
    /// call's, and rasters whose values equal those of one `rasterize`
    /// per fill on a `metal` renderer at the default capacity and on
    /// `cpu`, fill by fill. Each fill the plan puts alone is checked to
    /// take more than one chunk at that capacity. Returns each capacity's
    /// plan.
    fn assert_batches(what: &str, fills: &[PreparedFill], capacities: &[u64]) -> Vec<Vec<Unit>> {
        let mut probe = make();
        let bounds = checked_bounds(what, &mut probe, fills);
        let mut reference = make();
        let single = one_at_a_time(&mut reference, fills);
        let mut cpu = CpuRenderer::new();
        let on_cpu = one_at_a_time(&mut cpu, fills);
        let mut r = make();
        let mut earlier = Vec::new();
        let mut plans = Vec::new();
        for &c in capacities {
            let units = plan(&bounds, c);
            let what = format!(
                "{what}, capacity {c}: groups of {:?}, chunked {:?}",
                group_sizes(&units),
                chunked(&units)
            );
            for k in chunked(&units) {
                if splits(&fills[k]) {
                    assert!(
                        chunks_at(&mut probe, &fills[k], c) >= 2,
                        "{what}: fill {k} takes one chunk"
                    );
                }
            }
            r.force_piece_capacity(u32::try_from(c).expect("a small capacity"));
            let got = r
                .rasterize_all(fills)
                .unwrap_or_else(|e| panic!("{what}: rasterize_all: {e}"));
            assert_eq!(got.len(), fills.len(), "{what}: id count");
            assert_distinct(&what, &got, &earlier);
            assert_values_equal(&what, &mut r, &got, &mut reference, &single);
            assert_values_equal(&what, &mut r, &got, &mut cpu, &on_cpu);
            earlier.extend(got);
            plans.push(units);
        }
        plans
    }

    /// A rectangle 2 pixels wide and `h` tall at pixel column `col`, its
    /// left edge one segment per pixel row when `split`: its piece bound
    /// is 2h either way.
    fn column(col: i32, h: i32, split: bool) -> PreparedFill {
        let (x0, x1, y0, y1) = (32 * col, 32 * (col + 2), 32, 32 * (h + 1));
        let mut segments = Vec::new();
        if split {
            for row in 0..h {
                let y = y0 + 32 * row;
                segments.push(Segment::new(x0, y, x0, y + 32));
            }
        } else {
            segments.push(Segment::new(x0, y0, x0, y1));
        }
        segments.push(Segment::new(x0, y1, x1, y1));
        segments.push(Segment::new(x1, y1, x1, y0));
        segments.push(Segment::new(x1, y0, x0, y0));
        PreparedFill {
            segments,
            rule: FillRule::NonZero,
        }
    }

    /// Columns of piece bounds `bounds` (each even), side by side; those
    /// over `capacity` have their left edge split, so that they take
    /// several chunks of several segments.
    fn columns(bounds: &[i32], capacity: i32) -> Vec<PreparedFill> {
        bounds
            .iter()
            .enumerate()
            .map(|(k, &b)| column(3 * k as i32, b / 2, b > capacity))
            .collect()
    }

    /// Groups of one fill, of two, of three, and of uneven numbers.
    fn group_capacities() {
        let uniform = columns(&[10; 12], 1 << 20);
        let plans = assert_batches("12 fills of bound 10", &uniform, &[10, 20, 30, 70]);
        let sizes: Vec<Vec<usize>> = plans.iter().map(|p| group_sizes(p)).collect();
        assert_eq!(
            sizes,
            [vec![1; 12], vec![2; 6], vec![3; 4], vec![7, 5]],
            "the plans of the uniform fills"
        );

        let varied = columns(&[2, 8, 4, 6, 10, 2, 2, 2, 12, 4, 14, 2], 1 << 20);
        let plans = assert_batches("12 fills of varied bounds", &varied, &[14, 16, 24]);
        for p in &plans {
            let sizes = group_sizes(p);
            assert!(chunked(p).is_empty(), "no fill is over the capacity");
            let distinct: BTreeSet<usize> = sizes.iter().copied().collect();
            assert!(distinct.len() >= 2, "uneven groups: {sizes:?}");
        }
    }

    /// The fills of the glyph and of the next granularity's multi-app
    /// scene, at capacities from below the median fill bound to three
    /// times the largest.
    fn multiapp_groups() {
        for case in multiapp_cases(None).into_iter().take(2) {
            let fills: Vec<PreparedFill> = prepared_fills(&case.sequence)
                .into_iter()
                .map(|(_, f)| f)
                .collect();
            let capacities = multiapp_capacities(&fills);
            let what = format!("{}, {} fills", case.name, fills.len());
            let plans = assert_batches(&what, &fills, &capacities);
            assert!(
                plans.iter().any(|p| !chunked(p).is_empty()),
                "{what}: no capacity chunks a fill"
            );
            for (p, c) in plans.iter().zip(&capacities) {
                assert!(group_sizes(p).len() >= 2, "{what}, capacity {c}: one group");
            }
            assert!(
                plans.iter().any(|p| {
                    let sizes: BTreeSet<usize> = group_sizes(p).into_iter().collect();
                    sizes.len() >= 3
                }),
                "{what}: no capacity gives groups of three sizes"
            );
        }
    }

    /// Capacities for `fills`, none below a segment's bound: the median
    /// and upper-quartile fill bounds, the largest, and 4/3, 2 and 3
    /// times it.
    fn multiapp_capacities(fills: &[PreparedFill]) -> Vec<u64> {
        let segment_max = fills.iter().flat_map(segment_bounds).max().expect("a fill");
        let mut bounds: Vec<u64> = fills.iter().map(piece_bound).collect();
        bounds.sort_unstable();
        let n = bounds.len();
        let max = bounds[n - 1];
        let mut out: Vec<u64> = [
            bounds[n / 2],
            bounds[3 * n / 4],
            max,
            max + max / 3,
            2 * max,
            3 * max,
        ]
        .into_iter()
        .map(|c| c.max(segment_max).max(1))
        .collect();
        out.dedup();
        out
    }

    const POSITIONS_CAPACITY: i32 = 20;

    /// Fills over capacity 20 first; between a group of three and a full
    /// group of two; directly after that full group, twice in a row; then
    /// a full group of three, a group of two, and one last.
    fn position_fills() -> Vec<PreparedFill> {
        let fills = columns(
            &[30, 6, 6, 6, 24, 10, 10, 40, 22, 4, 4, 12, 2, 6, 30],
            POSITIONS_CAPACITY,
        );
        let bounds: Vec<u64> = fills.iter().map(piece_bound).collect();
        assert_eq!(
            plan(&bounds, POSITIONS_CAPACITY as u64),
            [
                Unit::Chunked(0),
                Unit::Group(1..4),
                Unit::Chunked(4),
                Unit::Group(5..7),
                Unit::Chunked(7),
                Unit::Chunked(8),
                Unit::Group(9..12),
                Unit::Group(12..14),
                Unit::Chunked(14),
            ],
            "the plan of the position fills"
        );
        fills
    }

    fn chunked_positions() {
        let fills = position_fills();
        assert_batches(
            "chunked fills at every position",
            &fills,
            &[POSITIONS_CAPACITY as u64],
        );
        // The same fills again, one after the other, so that the last
        // chunked fill of the first copy precedes the first of the second.
        let twice: Vec<PreparedFill> = fills.iter().chain(&fills).cloned().collect();
        assert_batches(
            "the position fills twice",
            &twice,
            &[POSITIONS_CAPACITY as u64],
        );
    }

    /// Every fill over the capacity, at two capacities.
    fn all_chunked() {
        let fills = columns(&[12, 14, 16, 18, 20, 20, 12], 10);
        let plans = assert_batches("every fill chunked", &fills, &[10, 11]);
        for p in plans {
            assert_eq!(chunked(&p), (0..fills.len()).collect::<Vec<_>>());
        }
    }

    /// Every frame of the plain multi-app scene, rendered whole at each
    /// tile size from rasters made by `rasterize_all` at a capacity that
    /// gives groups of several fills and chunked fills, equals `cpu`'s
    /// frame from its own rasters.
    fn groups_frames() {
        let case = multiapp_cases(None).swap_remove(1);
        let (ids, fills): (Vec<FillId>, Vec<PreparedFill>) =
            prepared_fills(&case.sequence).into_iter().unzip();
        let capacity = multiapp_capacities(&fills)[0];
        let mut probe = make();
        let bounds = checked_bounds(&case.name, &mut probe, &fills);
        let units = plan(&bounds, capacity);
        let what = format!(
            "{}, capacity {capacity}: groups of {:?}, chunked {:?}",
            case.name,
            group_sizes(&units),
            chunked(&units)
        );
        assert!(!chunked(&units).is_empty(), "{what}: no chunked fill");
        assert!(
            group_sizes(&units).iter().any(|&n| n >= 2),
            "{what}: no group of several fills"
        );

        let mut a = make();
        a.force_piece_capacity(u32::try_from(capacity).expect("a small capacity"));
        let batched = a
            .rasterize_all(&fills)
            .unwrap_or_else(|e| panic!("{what}: rasterize_all: {e}"));
        let mut cpu = CpuRenderer::new();
        let on_cpu = one_at_a_time(&mut cpu, &fills);
        let a_map: BTreeMap<FillId, RasterId> = ids.iter().copied().zip(batched).collect();
        let c_map: BTreeMap<FillId, RasterId> = ids.iter().copied().zip(on_cpu).collect();
        for (n, scene) in case.sequence.scenes().enumerate() {
            for tile in TileSize::ALL {
                let what = format!("{what}, frame {n}, T{}", tile.pixels());
                let mut targets = Vec::new();
                for (r, map) in [
                    (&mut a as &mut dyn Renderer, &a_map),
                    (&mut cpu as &mut dyn Renderer, &c_map),
                ] {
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
                assert!(cmp.equal(), "{what}: frames differ from cpu's: {cmp}");
            }
        }
    }

    /// At capacity 20, with rasters already held, the position fills
    /// (nine groups and chunked fills' worth), then an invalid fill, three
    /// valid fills and a second invalid fill: the call fails with the
    /// first invalid fill's error, retains nothing and leaves the held
    /// rasters as they were; the renderer then rasterizes the position
    /// fills as a fresh one does.
    fn invalid_after_groups() {
        let valid = position_fills();
        let first = invalid_fill(1 << 21, 32);
        let second = invalid_fill(32, -(1 << 21));
        let want: Error = validate_prepared_fill(&first).expect_err("the first fill is invalid");
        let mut slice = valid.clone();
        slice.push(first);
        slice.extend_from_slice(&valid[1..4]);
        slice.push(second);
        let what = format!("invalid fill at {} of {}", valid.len(), slice.len());

        let mut r = make();
        r.force_piece_capacity(POSITIONS_CAPACITY as u32);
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
}
