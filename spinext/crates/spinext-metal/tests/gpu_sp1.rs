// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Step sp1 of design/010 on the GPU ("Testing plan", sp1), as cases of
//! the GPU harness (`harness`, described in `gpu.rs`): each in a child
//! process under API and shader validation, killed at its timeout, run
//! only when `SPINEXT_REQUIRE_METAL=1` is set (D-21) and otherwise
//! printing a skip line and passing.
//!
//! - The frame's sort alone (`run_sort_frame`) equals
//!   `sort_reference(keys, key.lo())` on the placed keys of every pass of
//!   `sp1_sets` (the per-stage scenes, banded and tied-clip frames, the
//!   generated sequences, the multi-app scenes plain and rounded, resvg's
//!   corpus; T4, T8, T16; own and whole damage; one pass and bands), and
//!   on those keys reversed equals the model's `sort_frame`. The
//!   per-stage scenes run at each selection with the sort on the GPU.
//! - Every selection the existing tests use (composite, sort, place,
//!   all), the composite one sorting on the CPU with `sort_packed` at the
//!   full `lo`, gives `cpu`'s pixels on the per-stage scenes, the banded
//!   frames at a forced capacity, the tied-clip frames and the corpus's
//!   clipped entries.
//! - The key log's `sort_passes` is ⌈tile bits / 8⌉ (the bits from
//!   `tile_lo` up) on every pass at the selections with the sort on the
//!   GPU; ignored until sp1 is built.
//!
//! Timeouts assume, in debug under shader validation, at most 3 s to
//! make a renderer and 0.1 s per GPU call, as `gpu_render.rs` does, with
//! a wide margin.

mod common;
mod harness;
mod sp1_sets;
mod stage_check;

use std::env;
use std::time::Duration;

use harness::{CASE_VAR, run_in_child};

const MIN: u64 = 60;

/// The per-stage scenes, banded and tied-clip frames: a few hundred
/// passes, at three selections.
const SCENES: Duration = Duration::from_secs(10 * MIN);
/// The generated sequences: a few thousand passes.
const GENERATED: Duration = Duration::from_secs(15 * MIN);
/// The multi-app scenes, plain or rounded.
const MULTIAPP: Duration = Duration::from_secs(20 * MIN);
/// resvg's corpus: about 700 frames.
const CORPUS: Duration = Duration::from_secs(30 * MIN);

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

// ------------------------------------------------- the sort alone

/// `run_sort_frame` against the full sort: the per-stage scenes, banded
/// and tied-clip frames, at the sort, place and all selections.
#[test]
fn sort_frame_scenes() {
    run_in_child("sp1/sort_frame_scenes", SCENES);
}

/// `run_sort_frame` against the full sort: the generated sequences.
#[test]
fn sort_frame_generated() {
    run_in_child("sp1/sort_frame_generated", GENERATED);
}

/// `run_sort_frame` against the full sort: the multi-app scenes, plain.
#[test]
fn sort_frame_multiapp() {
    run_in_child("sp1/sort_frame_multiapp", MULTIAPP);
}

/// `run_sort_frame` against the full sort: the multi-app scenes, rounded.
#[test]
fn sort_frame_multiapp_rounded() {
    run_in_child("sp1/sort_frame_multiapp_rounded", MULTIAPP);
}

/// `run_sort_frame` against the full sort: resvg's corpus.
#[test]
fn sort_frame_corpus() {
    run_in_child("sp1/sort_frame_corpus", CORPUS);
}

// ----------------------------------------------- whole renders

/// Every selection gives `cpu`'s pixels: the per-stage scenes, banded
/// frames at a forced capacity, the tied-clip frames.
#[test]
fn selections_equal_cpu_scenes() {
    run_in_child("sp1/selections_scenes", SCENES);
}

/// Every selection gives `cpu`'s pixels: the corpus's clipped entries.
#[test]
fn selections_equal_cpu_corpus() {
    run_in_child("sp1/selections_corpus", CORPUS);
}

/// The key log's sort passes are the tile bits': the per-stage scenes,
/// banded frames at a forced capacity, the tied-clip frames, the
/// generated sequences, at the sort, place and all selections.
///
/// Fails today: the renderer sorts from `key.lo()`, ⌈sorted bits / 8⌉
/// passes (the mutation "the renderer still at `key.lo()`").
#[test]
#[ignore = "sp1"]
fn sort_passes_are_the_tile_bits_scenes() {
    run_in_child("sp1/sort_passes_scenes", GENERATED);
}

/// The key log's sort passes are the tile bits': the rounded multi-app
/// scenes at the all selection and the corpus's clipped entries at the
/// sort, place and all selections.
///
/// Fails today, as [`sort_passes_are_the_tile_bits_scenes`].
#[test]
#[ignore = "sp1"]
fn sort_passes_are_the_tile_bits_clipped() {
    run_in_child("sp1/sort_passes_clipped", CORPUS);
}

#[cfg(target_os = "macos")]
mod cases {
    use spinext_core::layout::{FrameKey, MAX_KEY_CAPACITY};
    use spinext_core::{Frame, RasterId, Renderer, Target, TileSize};
    use spinext_cpu::CpuRenderer;
    use spinext_metal::metal::MTLCreateSystemDefaultDevice;
    use spinext_metal::model::packed;
    use spinext_metal::model::place::Damage;
    use spinext_metal::renderer::MetalRenderer;
    use spinext_metal::renderer::testing::{Hooks, KeyLog, Stages};
    use spinext_testkit::compare::compare_exact;

    use super::harness::{NO_DEVICE, PASSED};
    use super::sp1_sets::{
        FrameSet, banded_sets, corpus_sets, for_each_pass, generated_sets, has_clip_groups,
        multiapp_sets, per_stage_sets, rounded_multiapp_sets, tied_clip_set,
    };

    pub fn run(case: &str) {
        if MTLCreateSystemDefaultDevice().is_none() {
            println!("{NO_DEVICE}");
            return;
        }
        let name = case
            .strip_prefix("sp1/")
            .unwrap_or_else(|| panic!("GPU case {case}: not sp1/"));
        objc2::rc::autoreleasepool(|_| match name {
            "sort_frame_scenes" => {
                for stages in [Stages::Sort, Stages::Place, Stages::All] {
                    sort_frame(&scene_sets(), stages);
                }
            }
            "sort_frame_generated" => sort_frame(&generated_sets(), Stages::All),
            "sort_frame_multiapp" => sort_frame(&multiapp_sets(), Stages::All),
            "sort_frame_multiapp_rounded" => sort_frame(&rounded_multiapp_sets(), Stages::All),
            "sort_frame_corpus" => sort_frame(&corpus_sets(false), Stages::All),
            "selections_scenes" => {
                for stages in ALL_SELECTIONS {
                    renders(&scene_sets(), stages, false);
                }
            }
            "selections_corpus" => {
                for stages in ALL_SELECTIONS {
                    renders(&corpus_sets(true), stages, false);
                }
            }
            "sort_passes_scenes" => {
                let mut sets = scene_sets();
                sets.extend(generated_sets());
                for stages in GPU_SORT {
                    renders(&sets, stages, true);
                }
            }
            "sort_passes_clipped" => {
                renders(&rounded_multiapp_sets(), Stages::All, true);
                for stages in GPU_SORT {
                    renders(&corpus_sets(true), stages, true);
                }
            }
            _ => panic!("unknown GPU case {case}"),
        });
        println!("{PASSED}: {case}");
    }

    /// The selections the existing tests use.
    const ALL_SELECTIONS: [Stages; 4] =
        [Stages::Composite, Stages::Sort, Stages::Place, Stages::All];
    /// The selections with the frame's sort on the GPU.
    const GPU_SORT: [Stages; 3] = [Stages::Sort, Stages::Place, Stages::All];

    fn renderer(stages: Stages) -> MetalRenderer {
        MetalRenderer::with_stages(stages).expect("a Metal device")
    }

    /// The per-stage scenes, the banded frames and the tied-clip frames.
    fn scene_sets() -> Vec<FrameSet> {
        let mut sets = per_stage_sets();
        sets.extend(banded_sets());
        sets.push(tied_clip_set());
        sets
    }

    // ------------------------------------------------ the sort alone

    /// On every pass of `sets` whose keys fit the sort's buffers:
    /// `run_sort_frame` on the placed keys equals `sort_reference` at the
    /// key's full `lo`, and on the keys reversed equals the model's
    /// `sort_frame`.
    fn sort_frame(sets: &[FrameSet], stages: Stages) {
        let mut r = renderer(stages);
        let mut over = 0;
        let mut clipped = 0;
        let cov = for_each_pass(sets, |p| {
            if p.placed.keys.len() > MAX_KEY_CAPACITY as usize {
                over += 1;
                return;
            }
            let what = format!("{}, {stages:?}", p.what);
            let mut want = p.placed.keys.clone();
            spinext_sort::sort_reference(&mut want, p.key.lo());
            let got = r.run_sort_frame(&p.placed.keys, p.key);
            assert!(
                got == want,
                "{what}: run_sort_frame differs from the sort at lo = {} (key {:?})",
                p.key.lo(),
                p.key
            );
            let mut reversed = p.placed.keys.clone();
            reversed.reverse();
            assert!(
                r.run_sort_frame(&reversed, p.key) == packed::sort_frame(&reversed, p.key),
                "{what}: run_sort_frame on reversed keys differs from sort_frame"
            );
            clipped += usize::from(p.clip());
        });
        println!(
            "run_sort_frame at {stages:?}: {} frames, {} passes ({} in bands, {} with clip \
             items, {clipped} of them checked), {over} over the maximum capacity skipped",
            cov.frames, cov.passes, cov.banded_passes, cov.clipped_passes
        );
        assert!(cov.passes > over, "no pass checked");
    }

    // ------------------------------------------------ whole renders

    /// The most place items a frame of `frames` has: its instances and
    /// groups. No tile meets more.
    fn most_items(frames: &[Frame]) -> u32 {
        frames
            .iter()
            .map(|f| (f.instances.len() + f.groups.len()) as u32)
            .max()
            .unwrap_or(0)
            .max(1)
    }

    /// `frame` with every raster id `RasterId(n)`, of an instance or of a
    /// group clip, replaced by `ids[n]`.
    fn remapped(frame: &Frame, ids: &[RasterId]) -> Frame {
        let mut f = frame.clone();
        for i in &mut f.instances {
            i.raster = ids[i.raster.0 as usize];
        }
        for g in &mut f.groups {
            if let Some(c) = &mut g.clip {
                c.raster = ids[c.raster.0 as usize];
            }
        }
        f
    }

    /// Renders every set's frames at every tile size on a renderer at
    /// `stages`, beside `cpu`, each set's fills rasterized before its
    /// frames and released after (one renderer per tile size), the
    /// banded sets at a forced capacity of their most items: every frame
    /// equals `cpu`'s. With `passes`, every pass of the key log sorts
    /// ⌈tile bits / 8⌉ radix passes.
    fn renders(sets: &[FrameSet], stages: Stages, passes: bool) {
        let mut frames = 0;
        let mut logged = 0;
        let mut fewer = 0;
        for tile in TileSize::ALL {
            let mut cpu = CpuRenderer::new();
            let mut r = renderer(stages);
            for set in sets {
                let cpu_ids: Vec<RasterId> = set
                    .fills
                    .iter()
                    .map(|f| cpu.rasterize(f).expect("cpu rasterize"))
                    .collect();
                let ids: Vec<RasterId> = set
                    .fills
                    .iter()
                    .map(|f| r.rasterize(f).expect("rasterize"))
                    .collect();
                r.force_key_capacity(if set.name.starts_with("banded") {
                    most_items(&set.frames)
                } else {
                    MAX_KEY_CAPACITY
                });
                let size = set.frames[0].size;
                let mut got = Target::new(size);
                let mut want = Target::new(size);
                for (k, frame) in set.frames.iter().enumerate() {
                    let what = format!("{}, {stages:?}, T{}, frame {k}", set.name, tile.pixels());
                    cpu.render(&remapped(frame, &cpu_ids), tile, &mut want)
                        .expect("cpu render");
                    r.render(&remapped(frame, &ids), tile, &mut got)
                        .expect("render");
                    let cmp = compare_exact(&got, &want);
                    assert!(cmp.equal(), "{what}: differs from cpu: {cmp}");
                    frames += 1;
                    if passes {
                        let (n, f) = check_sort_passes(&what, &r.key_log(), frame, tile);
                        logged += n;
                        fewer += f;
                    }
                }
                for id in cpu_ids {
                    cpu.release(id).expect("cpu release");
                }
                for id in ids {
                    r.release(id).expect("release");
                }
            }
        }
        println!(
            "{stages:?}: {frames} renders equal to cpu; {logged} passes' sort passes checked, \
             {fewer} of them fewer than the sorted bits'"
        );
        if passes {
            assert!(
                fewer > 0,
                "no pass sorts fewer passes than its sorted bits'"
            );
        }
    }

    /// Every pass of `log` sorts ⌈tile bits / 8⌉ radix passes, the tile
    /// bits those of its band's narrowest key. Returns the passes and
    /// those whose tile bits take fewer passes than the sorted bits.
    #[track_caller]
    fn check_sort_passes(
        what: &str,
        log: &KeyLog,
        frame: &Frame,
        tile: TileSize,
    ) -> (usize, usize) {
        let damage = Damage::of(&frame.damage, tile, frame.size);
        let instances = frame.instances.len() as u32;
        let clip = has_clip_groups(frame);
        let mut fewer = 0;
        for (n, p) in log.passes.iter().enumerate() {
            let bd = damage.band(p.band);
            let key = FrameKey::for_frame(bd.height(), bd.width(), instances, clip);
            let tile_bits = 64 - key.tile_lo();
            assert_eq!(
                p.sorted_bits,
                key.sorted_bits(),
                "{what}, pass {n}: sorted bits"
            );
            assert_eq!(
                p.sort_passes,
                tile_bits.div_ceil(8),
                "{what}, pass {n} {p:?}: sort passes for {tile_bits} tile bits (key {key:?})"
            );
            fewer += usize::from(tile_bits.div_ceil(8) < key.sorted_bits().div_ceil(8));
        }
        (log.passes.len(), fewer)
    }
}
