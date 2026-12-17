// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Capacity from candidates and packed keys on the GPU (design/007, step
//! p5: "Capacity without a measuring pass", "Keys packed into the bits a
//! frame uses", "Rules every stage obeys"), as cases of the GPU harness
//! (`harness`, described in `gpu.rs`): each in a child process under API
//! and shader validation, killed at its timeout, run only when
//! `SPINEXT_REQUIRE_METAL=1` is set (D-21) and otherwise printing a skip
//! line and passing.
//!
//! - Stage equality: place, sort, segment and composite on packed keys,
//!   each alone on the GPU, equal the model's packed stages
//!   (`stage_check::PackedStaged`) byte for byte on the per-stage scenes
//!   at every tile size and damage list.
//! - Pixels and passes: the generated sequences and the multi-app scenes
//!   (plain and rounded), played beside `cpu` with rasters added before
//!   the frames that use them, equal `cpu` frame by frame; every render
//!   draws in one pass over D_T's box, renders no tile twice, holds its
//!   candidates, and sorts ⌈sorted bits / 8⌉ passes with the narrowest
//!   key for the box, the instance count and the clip groups.
//! - Sort passes on the Glyph scene at 1280 × 800, T16: 4 over the
//!   whole surface, 3 over the timing programs' 640 × 400 damage, each
//!   ⌈sorted bits / 8⌉ of the model's key.
//! - A forced small capacity: frames whose candidates exceed it draw in
//!   bands that each fit it and together cover D_T once, render no tile
//!   twice, and equal `cpu`.
//! - `render_in_place` straight after `rasterize_all` makes no wait, and
//!   its pixels, after its own wait, equal `cpu`'s.
//! - A steady frame creates no buffer.
//!
//! Every case is ignored until step p5 implements the hooks it calls.
//! Timeouts assume, in debug under shader validation, at most 3 s to
//! make a renderer and 0.1 s per GPU call, as `gpu_render.rs` does, and
//! are about 1.5 times that estimate or more.

mod common;
mod harness;
mod stage_check;

use std::env;
use std::time::Duration;

use harness::{CASE_VAR, run_in_child};

const MIN: u64 = 60;

/// The per-stage scenes: 48 small runs per stage.
const STAGE: Duration = Duration::from_secs(3 * MIN);
/// The generated sequences: 18 plays of up to 23 frames.
const GENERATED: Duration = Duration::from_secs(10 * MIN);
/// The multi-app scenes, plain or rounded: 9 plays of 4 frames and
/// several hundred fills.
const MULTIAPP: Duration = Duration::from_secs(20 * MIN);
/// The Glyph scene, a few renders.
const GLYPH: Duration = Duration::from_secs(5 * MIN);
/// Forced capacity: many bands per render.
const FORCED: Duration = Duration::from_secs(20 * MIN);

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

// ------------------------------------------------------ stage equality

/// Place on packed keys: keys, records and counts.
#[test]
fn stage_place() {
    run_in_child("packed/stage_place", STAGE);
}

/// The sort on bits `lo` to 63 of packed keys.
#[test]
fn stage_sort() {
    run_in_child("packed/stage_sort", STAGE);
}

/// Segment on packed keys: the tile ranges.
#[test]
fn stage_segment() {
    run_in_child("packed/stage_segment", STAGE);
}

/// Composite on packed keys: the whole target buffer and the counts.
#[test]
fn stage_composite() {
    run_in_child("packed/stage_composite", STAGE);
}

// ------------------------------------------------- pixels and passes

/// The generated sequences equal `cpu`, one pass per render, sort passes
/// from the key's bits.
#[test]
fn generated_equal_cpu_in_one_pass() {
    run_in_child("packed/generated", GENERATED);
}

/// The multi-app scenes, plain windows.
#[test]
fn multiapp_equal_cpu_in_one_pass() {
    run_in_child("packed/multiapp", MULTIAPP);
}

/// The multi-app scenes, rounded windows.
#[test]
fn multiapp_rounded_equal_cpu_in_one_pass() {
    run_in_child("packed/multiapp_rounded", MULTIAPP);
}

/// The Glyph scene at 1280 × 800, T16, sorts in 4 passes over the whole
/// surface and 3 over the timing programs' 640 × 400 damage, plain and
/// rounded, each ⌈sorted bits / 8⌉ of the model's key.
#[test]
fn glyph_sort_passes() {
    run_in_child("packed/glyph_passes", GLYPH);
}

// ----------------------------------------------------------- bands

/// The banded frames at a capacity of their item count draw in bands
/// that fit and equal `cpu`.
#[test]
fn forced_capacity_banded_frames() {
    run_in_child("packed/forced_banded", FORCED);
}

/// The generated sequences at a capacity of their item count.
#[test]
fn forced_capacity_generated() {
    run_in_child("packed/forced_generated", FORCED);
}

// ------------------------------------------------------- waits, buffers

/// `render_in_place` straight after `rasterize_all` waits for nothing and
/// gives `cpu`'s pixels after its own wait.
#[test]
fn in_place_after_rasterize_all_makes_no_wait() {
    run_in_child("packed/in_place_unflushed", MULTIAPP);
}

/// A steady frame creates no buffer and renders in one pass.
#[test]
fn steady_frame_creates_no_buffer() {
    run_in_child("packed/steady", GLYPH);
}

#[cfg(target_os = "macos")]
mod cases {
    use std::collections::BTreeMap;

    use spinext_core::layout::{FrameKey, MAX_KEY_CAPACITY, TILE};
    use spinext_core::{
        Frame, PreparedFill, RasterId, Rect, Renderer, SurfaceSize, Target, TileSize,
    };
    use spinext_cpu::CpuRenderer;
    use spinext_metal::metal::MTLCreateSystemDefaultDevice;
    use spinext_metal::model::band::Band;
    use spinext_metal::model::packed;
    use spinext_metal::model::place::{self, Damage};
    use spinext_metal::renderer::MetalRenderer;
    use spinext_metal::renderer::testing::KeyLog;
    use spinext_testkit::compare::compare_exact;
    use spinext_testkit::generate::Sequence;
    use spinext_testkit::multiapp::{Config, Granularity, MultiApp, WINDOW_RADIUS};
    use spinext_testkit::scene::{FillId, SceneDesc};

    use super::common::{
        Case, first_instance, generated_cases, multiapp_cases, play_beside, rounded_multiapp_cases,
        sequence_fills,
    };
    use super::harness::{NO_DEVICE, PASSED};
    use super::stage_check::{
        BandedDamage, all_packed_staged, assert_buffers_equal, banded_fills, banded_frames,
        composite_buffers, fill_bounds, packed_place_buffers, packed_sort_buffers, segment_buffers,
    };

    pub fn run(case: &str) {
        if MTLCreateSystemDefaultDevice().is_none() {
            println!("{NO_DEVICE}");
            return;
        }
        let name = case
            .strip_prefix("packed/")
            .unwrap_or_else(|| panic!("GPU case {case}: not packed/"));
        objc2::rc::autoreleasepool(|_| match name {
            "stage_place" | "stage_sort" | "stage_segment" | "stage_composite" => stage(name),
            "generated" => one_pass(&generated_cases()),
            "multiapp" => one_pass(&multiapp_cases(None)),
            "multiapp_rounded" => one_pass(&rounded_multiapp_cases()),
            "glyph_passes" => glyph_passes(),
            "forced_banded" => forced_banded(),
            "forced_generated" => forced_generated(),
            "in_place_unflushed" => in_place_unflushed(),
            "steady" => steady(),
            _ => panic!("unknown GPU case {case}"),
        });
        println!("{PASSED}: {case}");
    }

    fn renderer() -> MetalRenderer {
        MetalRenderer::new().expect("a Metal device")
    }

    // ------------------------------------------------------- stages

    fn stage(name: &str) {
        let staged = all_packed_staged();
        let mut r = renderer();
        for s in staged {
            let what = &s.what;
            match name {
                "stage_place" => {
                    let pool = s.pool.view();
                    let got =
                        r.run_place_packed(&s.items, &s.tables, &pool, &s.damage, s.tile, s.key);
                    assert_buffers_equal(
                        what,
                        &packed_place_buffers(&got, s.tile, s.key),
                        &packed_place_buffers(&s.placed, s.tile, s.key),
                    );
                }
                "stage_sort" => {
                    let got = r.run_sort_packed(&s.placed.keys, s.key);
                    assert_buffers_equal(
                        what,
                        &packed_sort_buffers(&got, s.key),
                        &packed_sort_buffers(&s.sorted, s.key),
                    );
                }
                "stage_segment" => {
                    let got = r.run_segment_packed(&s.sorted, &s.damage, s.key);
                    assert_buffers_equal(what, &segment_buffers(&got), &segment_buffers(&s.ranges));
                }
                _ => {
                    let w = s.size.width;
                    let mut target = s.target_in.clone();
                    let mut counts = s.placed.counts.clone();
                    r.run_composite_packed(&s.composite_inputs(), s.key, &mut target, &mut counts);
                    assert_buffers_equal(
                        what,
                        &composite_buffers(&target, &counts, w),
                        &composite_buffers(&s.target_out, &s.counts_out, w),
                    );
                }
            }
        }
    }

    // ------------------------------------------------------ the log

    /// Whether `frame` has clip keys: some clipped group has an instance.
    fn has_clip_group(frame: &Frame) -> bool {
        (1..=frame.groups.len() as u32).any(|g| {
            frame.group(g).is_some_and(|grp| grp.clip.is_some())
                && first_instance(frame, g).is_some()
        })
    }

    /// The checks every render's key log meets: each pass's band holds
    /// damaged tiles of no other pass and together they hold every
    /// damaged tile; each pass holds its candidates within the maximum,
    /// fits its band's narrowest key and sorts ⌈sorted bits / 8⌉ passes;
    /// no tile is rendered twice. Returns the passes.
    #[track_caller]
    fn check_log(what: &str, log: &KeyLog, frame: &Frame, tile: TileSize) -> usize {
        assert!(!log.repeated, "{what}: a tile rendered twice: {log:?}");
        let damage = Damage::of(&frame.damage, tile, frame.size);
        if damage.tiles.is_empty() {
            assert!(
                log.passes.is_empty(),
                "{what}: passes without damage: {log:?}"
            );
            return 0;
        }
        assert!(!log.passes.is_empty(), "{what}: no pass: {log:?}");
        let instances = frame.instances.len() as u32;
        let clip = has_clip_group(frame);
        for (n, p) in log.passes.iter().enumerate() {
            let what = format!("{what}, pass {n} {p:?}");
            assert!(
                p.candidates <= u64::from(p.capacity) && p.capacity <= log.max_capacity,
                "{what}: candidates, capacity and maximum {}",
                log.max_capacity
            );
            assert!(log.max_capacity <= MAX_KEY_CAPACITY, "{what}: maximum");
            let bd = damage.band(p.band);
            let key = FrameKey::for_frame(bd.height(), bd.width(), instances, clip);
            assert_eq!(p.sorted_bits, key.sorted_bits(), "{what}: sorted bits");
            assert_eq!(
                p.sort_passes,
                p.sorted_bits.div_ceil(8),
                "{what}: sort passes"
            );
        }
        for &word in &damage.tiles {
            let tx = TILE.field("tx").get(word.into()) as u32;
            let ty = TILE.field("ty").get(word.into()) as u32;
            let n = log
                .passes
                .iter()
                .filter(|p| p.band.contains(tx, ty))
                .count();
            assert_eq!(n, 1, "{what}: tile ({tx}, {ty}) in {n} passes: {log:?}");
        }
        if log.passes.len() == 1 {
            assert_eq!(
                log.passes[0].band,
                Band::of(&damage),
                "{what}: one pass's band"
            );
            assert_eq!(
                log.passes[0].candidates, log.candidates,
                "{what}: candidates"
            );
        }
        log.passes.len()
    }

    /// Plays each case at each tile size beside `cpu`: every frame equals
    /// `cpu`'s and is drawn in one pass.
    fn one_pass(cases: &[Case]) {
        for case in cases {
            for tile in TileSize::ALL {
                let mut r = renderer();
                play_beside(&case.name, &case.sequence, tile, &mut r, |s| {
                    let cmp = compare_exact(s.target, s.cpu_target);
                    assert!(cmp.equal(), "{}: differs from cpu: {cmp}", s.what);
                    let log = s.r.key_log();
                    let passes = check_log(&s.what, &log, s.frame, tile);
                    assert!(passes <= 1, "{}: {passes} passes unforced: {log:?}", s.what);
                    assert_eq!(log.max_capacity, MAX_KEY_CAPACITY, "{}: maximum", s.what);
                });
                println!(
                    "{}, T{}: equal to cpu, one pass a render",
                    case.name,
                    tile.pixels()
                );
            }
        }
    }

    // ---------------------------------------------------- the Glyph

    /// The prepared fills of `sequence`, by id.
    fn prepared(sequence: &Sequence) -> BTreeMap<FillId, PreparedFill> {
        sequence_fills(sequence)
            .into_iter()
            .map(|(id, fill)| (id, spinext_core::prepare(&fill).expect("a valid fill")))
            .collect()
    }

    /// Rasterizes every fill of `fills` on `r` in one batch, and returns
    /// the ids by fill.
    fn rasterize_all(
        r: &mut dyn Renderer,
        fills: &BTreeMap<FillId, PreparedFill>,
    ) -> BTreeMap<FillId, RasterId> {
        let list: Vec<PreparedFill> = fills.values().cloned().collect();
        let ids = r.rasterize_all(&list).expect("the fills rasterize");
        fills.keys().copied().zip(ids).collect()
    }

    /// The Glyph multi-app scene, plain or rounded.
    fn glyph_case(rounded: bool) -> Case {
        let cases = if rounded {
            rounded_multiapp_cases()
        } else {
            multiapp_cases(None)
        };
        cases
            .into_iter()
            .find(|c| c.name.contains("Glyph"))
            .expect("the Glyph scene")
    }

    /// The 640 × 400 damage at the surface's middle.
    fn window(size: SurfaceSize) -> Vec<Rect> {
        let (w, h) = (640, 400);
        let x = (size.width as i32 - w) / 2;
        let y = (size.height as i32 - h) / 2;
        vec![Rect::new(x, y, x + w, y + h)]
    }

    /// `frame` with `damage`.
    fn damaged(frame: &Frame, damage: &[Rect]) -> Frame {
        let mut f = frame.clone();
        f.damage = damage.to_vec();
        f
    }

    /// The Glyph multi-app scene as the timing programs build it:
    /// 1280 × 800, plain or rounded.
    fn glyph_scene(rounded: bool) -> SceneDesc {
        let mut app = MultiApp::new(Config {
            granularity: Granularity::Glyph,
            ..Config::default()
        })
        .expect("synthetic glyphs need no font");
        app.set_window_radius(rounded.then_some(WINDOW_RADIUS));
        app.scene().0
    }

    /// The timing programs' 640 × 400 damage (`reference_timing.rs`,
    /// `window_damage`).
    fn timing_window(size: SurfaceSize) -> Rect {
        let (w, h) = (size.width as i32, size.height as i32);
        Rect::new(w / 3 + 1, h / 3 + 1, w / 3 + 1 + w / 2, h / 3 + 1 + h / 2)
    }

    /// The Glyph scene at 1280 × 800, T16, plain and rounded, each damage
    /// on a fresh renderer: one pass sorting 4 radix passes over the whole
    /// surface and 3 over the timing window, each ⌈sorted bits / 8⌉ of
    /// the model's key for the frame (the queued fills' bounds, as a
    /// first render has them), with the narrowest key ([`check_log`]).
    fn glyph_passes() {
        let tile = TileSize::ALL[2];
        assert_eq!(tile.pixels(), 16);
        for rounded in [false, true] {
            let desc = glyph_scene(rounded);
            let fills: Vec<PreparedFill> = desc
                .fills
                .values()
                .map(|f| spinext_core::prepare(f).expect("a valid fill"))
                .collect();
            let bounds = fill_bounds(&fills);
            let size = desc.frame.size;
            assert_eq!((size.width, size.height), (1280, 800), "the timing size");
            for (name, damage, passes) in [
                ("whole", Rect::of_surface(size), 4),
                ("640x400", timing_window(size), 3),
            ] {
                assert!(
                    name == "whole" || (damage.x1 - damage.x0, damage.y1 - damage.y0) == (640, 400),
                    "the window's size"
                );
                let what = format!("Glyph, rounded {rounded}, 1280x800, T16, {name}");
                let mut r = renderer();
                let ids: BTreeMap<FillId, RasterId> = desc
                    .fills
                    .keys()
                    .copied()
                    .zip(r.rasterize_all(&fills).expect("the fills rasterize"))
                    .collect();
                let mut frame = desc.to_frame(&ids).expect("every fill held");
                frame.damage = vec![damage];
                // The model's key: fill n is header n of the bounds.
                let order: Vec<RasterId> = ids.values().copied().collect();
                let tables = place::frame_tables(&frame, |id| {
                    order.iter().position(|&o| o == id).expect("held") as u32
                });
                let d = Damage::of(&frame.damage, tile, size);
                let items = packed::place_items_from_bounds(&tables, &bounds, &d, tile, size);
                let key = packed::frame_key(&tables, &items, &d);
                let mut target = Target::new(size);
                r.render(&frame, tile, &mut target).expect("render");
                let log = r.key_log();
                println!("{what}: {log:?}");
                assert_eq!(check_log(&what, &log, &frame, tile), 1, "{what}: one pass");
                assert_eq!(
                    log.passes[0].sort_passes,
                    key.sorted_bits().div_ceil(8),
                    "{what}: sort passes against the model's key {key:?}"
                );
                assert_eq!(log.passes[0].sort_passes, passes, "{what}: sort passes");
            }
        }
    }

    // ------------------------------------------------------- bands

    /// Renders `frames` on a renderer holding `fills` (fill `n` as
    /// `RasterId(n)`) at a forced capacity of `capacity`, beside `cpu`;
    /// every frame equals `cpu`'s and meets [`check_log`]. Returns the
    /// renders drawn in more than one pass.
    fn forced_frames(
        what: &str,
        fills: &[PreparedFill],
        frames: &[Frame],
        tile: TileSize,
        capacity: u32,
    ) -> u32 {
        let mut cpu = CpuRenderer::new();
        let mut r = renderer();
        for (n, f) in fills.iter().enumerate() {
            let id = RasterId(n as u32);
            assert_eq!(cpu.rasterize(f).expect("cpu rasterize"), id);
            assert_eq!(r.rasterize(f).expect("rasterize"), id);
        }
        r.force_key_capacity(capacity);
        let size = frames[0].size;
        let mut got = Target::new(size);
        let mut want = Target::new(size);
        let mut banded = 0;
        for (k, frame) in frames.iter().enumerate() {
            let what = format!("{what}, T{}, capacity {capacity}, frame {k}", tile.pixels());
            cpu.render(frame, tile, &mut want).expect("cpu render");
            r.render(frame, tile, &mut got).expect("render");
            let log = r.key_log();
            let cmp = compare_exact(&got, &want);
            assert!(cmp.equal(), "{what}: differs from cpu: {cmp}");
            assert_eq!(log.max_capacity, capacity, "{what}: maximum");
            if check_log(&what, &log, frame, tile) > 1 {
                banded += 1;
            }
        }
        banded
    }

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

    fn forced_banded() {
        let mut banded = 0;
        for tile in TileSize::ALL {
            for damage in [BandedDamage::Full, BandedDamage::Part] {
                let frames = banded_frames(damage);
                let what = format!("banded {damage:?}");
                banded += forced_frames(&what, &banded_fills(), &frames, tile, most_items(&frames));
            }
        }
        assert!(banded > 0, "no banded frame was drawn in bands");
    }

    fn forced_generated() {
        let mut banded = 0;
        for case in generated_cases() {
            let fills = prepared(&case.sequence);
            let list: Vec<PreparedFill> = fills.values().cloned().collect();
            let ids: BTreeMap<FillId, RasterId> = fills
                .keys()
                .enumerate()
                .map(|(n, &id)| (id, RasterId(n as u32)))
                .collect();
            let frames: Vec<Frame> = case
                .sequence
                .scenes()
                .enumerate()
                .map(|(k, scene)| {
                    let mut f = scene.to_frame(&ids).expect("every fill held");
                    if k == 0 {
                        f.damage = vec![Rect::of_surface(f.size)];
                    }
                    f
                })
                .collect();
            for tile in TileSize::ALL {
                banded += forced_frames(&case.name, &list, &frames, tile, most_items(&frames));
            }
        }
        assert!(banded > 0, "no generated frame was drawn in bands");
    }

    // ------------------------------------------------ waits, buffers

    /// For the multi-app scenes (plain and rounded) and the generated
    /// sequences' first frames, at each tile size: a fresh renderer queues
    /// every fill with `rasterize_all` and renders the first frame in
    /// place with the whole surface damaged. That render waits for
    /// nothing and draws in one pass; after the token's wait, the target
    /// buffer equals `cpu`'s render.
    fn in_place_unflushed() {
        let mut cases = multiapp_cases(None);
        cases.extend(rounded_multiapp_cases());
        cases.extend(generated_cases());
        for case in &cases {
            let fills = prepared(&case.sequence);
            for tile in TileSize::ALL {
                let what = format!("{}, T{}", case.name, tile.pixels());
                let mut cpu = CpuRenderer::new();
                let cpu_ids = rasterize_all(&mut cpu, &fills);
                let mut r = renderer();
                let ids = rasterize_all(&mut r, &fills);
                let size = case.sequence.initial.frame.size;
                let damage = vec![Rect::of_surface(size)];
                let frame = damaged(
                    &case
                        .sequence
                        .initial
                        .to_frame(&ids)
                        .expect("every fill held"),
                    &damage,
                );
                let cpu_frame = damaged(
                    &case
                        .sequence
                        .initial
                        .to_frame(&cpu_ids)
                        .expect("every fill held"),
                    &damage,
                );
                let token = r.render_in_place(&frame, tile, &damage).expect("in place");
                let frame_log = r.frame_log();
                let log = r.key_log();
                assert_eq!(
                    frame_log.waits, 0,
                    "{what}: in place after rasterize_all: {frame_log:?}"
                );
                assert_eq!(check_log(&what, &log, &frame, tile), 1, "{what}: one pass");
                token.wait();
                let mut want = Target::new(size);
                cpu.render(&cpu_frame, tile, &mut want).expect("cpu render");
                let pixels = token.pixels();
                if let Some(at) = pixels.iter().zip(want.as_bytes()).position(|(a, b)| a != b) {
                    let w = size.width as usize;
                    panic!(
                        "{what}: differs from cpu at ({}, {})",
                        (at / 4) % w,
                        (at / 4) / w
                    );
                }
                assert_eq!(pixels.len(), want.as_bytes().len(), "{what}: pixel bytes");
                println!("{what}: no wait, equal to cpu");
            }
        }
    }

    /// The Glyph scene, plain, at each tile size, whole and 640 × 400: the
    /// second of two identical renders creates no buffer and draws in one
    /// pass; with both frame slots used once, two renders in place issued
    /// back to back create no buffer.
    fn steady() {
        let case = glyph_case(false);
        let fills = prepared(&case.sequence);
        let mut r = renderer();
        let ids = rasterize_all(&mut r, &fills);
        let frame = case
            .sequence
            .initial
            .to_frame(&ids)
            .expect("every fill held");
        let size = frame.size;
        for tile in TileSize::ALL {
            for (name, damage) in [
                ("whole", vec![Rect::of_surface(size)]),
                ("640x400", window(size)),
            ] {
                let what = format!("Glyph, T{}, {name}", tile.pixels());
                let frame = damaged(&frame, &damage);
                let mut target = Target::new(size);
                r.render(&frame, tile, &mut target).expect("render");
                r.render(&frame, tile, &mut target).expect("render");
                let log = r.key_log();
                let frame_log = r.frame_log();
                assert_eq!(check_log(&what, &log, &frame, tile), 1, "{what}: one pass");
                assert_eq!(
                    frame_log.buffers_created, 0,
                    "{what}: steady render: {frame_log:?}"
                );
                // Both frame slots sized for this frame, then two more
                // back to back.
                let a = r.render_in_place(&frame, tile, &damage).expect("in place");
                let b = r.render_in_place(&frame, tile, &damage).expect("in place");
                a.wait();
                b.wait();
                let a = r.render_in_place(&frame, tile, &damage).expect("in place");
                let first = r.frame_log();
                let b = r.render_in_place(&frame, tile, &damage).expect("in place");
                let second = r.frame_log();
                a.wait();
                b.wait();
                for l in [first, second] {
                    assert_eq!(
                        l.buffers_created, 0,
                        "{what}: steady render in place: {l:?}"
                    );
                }
                println!("{what}: steady {frame_log:?}, {log:?}");
            }
        }
    }
}
