// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The opaque skip on the GPU (design/007, step p6: "The opaque skip
//! (R41)"), as cases of the GPU harness (`harness`, described in
//! `gpu.rs`): each in a child process under API and shader validation,
//! killed at its timeout, run only when `SPINEXT_REQUIRE_METAL=1` is set
//! (D-21) and otherwise printing a skip line and passing.
//!
//! - Stage equality: place with the solid mark and segment with the
//!   skip, each alone on the GPU, equal the model's
//!   (`stage_check::SolidStaged`) byte for byte, and composite from the
//!   moved ranges and marked records equals the model's, on the
//!   hand-made frames of `stage_check::solid_cases` and the per-stage
//!   scenes at every tile size.
//! - Pixels and counts: the hand-made frames, the generated sequences
//!   and the multi-app scenes (plain and rounded), at each tile size,
//!   each frame with its own damage then the last with the whole surface,
//!   rendered through `render` and then through `render_in_place`, equal
//!   `cpu`'s pixels over D_T, and after each the keys skipped and the
//!   keys marked solid equal the model's for that frame.
//! - The Glyph multi-app scene at 1280 × 800 (as the timing programs
//!   build it), plain and rounded, T16, whole surface: the keys skipped
//!   equal the model's and are more than a third of its keys.
//! - A steady frame creates no buffer and still skips; `render_in_place`
//!   straight after `rasterize_all` makes no wait and, once its token
//!   completes, has skipped the model's count.
//!
//! Every case is ignored until step p6 implements the hooks it calls.
//! Timeouts assume, in debug under shader validation, at most 3 s to
//! make a renderer and 0.1 s per GPU call, as `gpu_render.rs` does, plus
//! the model's run of each frame, and are about 1.5 times that estimate
//! or more.

mod common;
mod harness;
mod stage_check;

use std::env;
use std::time::Duration;

use harness::{CASE_VAR, run_in_child};

const MIN: u64 = 60;

/// The hand-made frames and the per-stage scenes: about 110 small runs
/// per stage.
const STAGE: Duration = Duration::from_secs(5 * MIN);
/// The hand-made frames through both renders.
const HAND: Duration = Duration::from_secs(5 * MIN);
/// The generated sequences: 18 plays of up to 24 frames, two renders
/// and a model run each.
const GENERATED: Duration = Duration::from_secs(20 * MIN);
/// The multi-app scenes, plain or rounded: 9 plays of 5 frames and
/// several hundred fills, two renders and a model run each.
const MULTIAPP: Duration = Duration::from_secs(30 * MIN);
/// The Glyph scene, a few renders and model runs.
const GLYPH: Duration = Duration::from_secs(10 * MIN);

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

/// Place with the solid mark: keys, records and counts.
#[test]
fn stage_place() {
    run_in_child("solid/stage_place", STAGE);
}

/// Segment with the skip: the moved tile ranges.
#[test]
fn stage_segment() {
    run_in_child("solid/stage_segment", STAGE);
}

/// Composite from the moved ranges and marked records: the whole target
/// buffer and the counts.
#[test]
fn stage_composite() {
    run_in_child("solid/stage_composite", STAGE);
}

// ------------------------------------------------- pixels and counts

/// The hand-made frames equal `cpu` and skip the model's count, through
/// both renders.
#[test]
fn hand_made_equal_cpu_and_skip_the_models_count() {
    run_in_child("solid/hand", HAND);
}

/// The generated sequences.
#[test]
fn generated_equal_cpu_and_skip_the_models_count() {
    run_in_child("solid/generated", GENERATED);
}

/// The multi-app scenes, plain windows.
#[test]
fn multiapp_equal_cpu_and_skip_the_models_count() {
    run_in_child("solid/multiapp", MULTIAPP);
}

/// The multi-app scenes, rounded windows.
#[test]
fn multiapp_rounded_equal_cpu_and_skip_the_models_count() {
    run_in_child("solid/multiapp_rounded", MULTIAPP);
}

/// The Glyph scene at T16, plain and rounded, skips more than a third
/// of its keys.
#[test]
fn glyph_skips_over_a_third_of_its_keys() {
    run_in_child("solid/glyph", GLYPH);
}

// ------------------------------------------------------- waits, buffers

/// A steady frame creates no buffer; `render_in_place` after
/// `rasterize_all` makes no wait.
#[test]
fn steady_frame_creates_no_buffer_and_in_place_makes_no_wait() {
    run_in_child("solid/steady", GLYPH);
}

#[cfg(target_os = "macos")]
mod cases {
    use std::collections::BTreeMap;

    use spinext_core::layout::TILE;
    use spinext_core::{
        Frame, PreparedFill, RasterId, Rect, Renderer, SurfaceSize, Target, TileSize,
    };
    use spinext_cpu::CpuRenderer;
    use spinext_metal::metal::MTLCreateSystemDefaultDevice;
    use spinext_metal::model::place::Damage;
    use spinext_metal::renderer::MetalRenderer;
    use spinext_testkit::compare::compare_exact;
    use spinext_testkit::generate::Sequence;
    use spinext_testkit::multiapp::{Config, Granularity, MultiApp, WINDOW_RADIUS};
    use spinext_testkit::scene::FillId;

    use super::common::{
        Case, generated_cases, multiapp_cases, rounded_multiapp_cases, sequence_fills,
    };
    use super::harness::{NO_DEVICE, PASSED};
    use super::stage_check::{
        SolidStaged, all_solid_staged, assert_buffers_equal, composite_buffers,
        packed_place_buffers, segment_buffers, solid_cases,
    };

    pub fn run(case: &str) {
        if MTLCreateSystemDefaultDevice().is_none() {
            println!("{NO_DEVICE}");
            return;
        }
        let name = case
            .strip_prefix("solid/")
            .unwrap_or_else(|| panic!("GPU case {case}: not solid/"));
        objc2::rc::autoreleasepool(|_| match name {
            "stage_place" | "stage_segment" | "stage_composite" => stage(name),
            "hand" => hand(),
            "generated" => sequences(&generated_cases()),
            "multiapp" => sequences(&multiapp_cases(None)),
            "multiapp_rounded" => sequences(&rounded_multiapp_cases()),
            "glyph" => glyph(),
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
        let staged = all_solid_staged();
        let mut r = renderer();
        let mut solid = 0;
        for s in staged {
            let p = &s.packed;
            let what = &p.what;
            solid += s.solid;
            match name {
                "stage_place" => {
                    let pool = p.pool.view();
                    let got = r.run_place_solid(
                        &p.items, &p.tables, &pool, &p.damage, p.tile, p.size, p.key,
                    );
                    assert_buffers_equal(
                        what,
                        &packed_place_buffers(&got, p.tile, p.key),
                        &packed_place_buffers(&s.placed, p.tile, p.key),
                    );
                }
                "stage_segment" => {
                    let got =
                        r.run_segment_solid(&p.sorted, &s.placed.records, &p.damage, p.key, p.tile);
                    assert_buffers_equal(what, &segment_buffers(&got), &segment_buffers(&s.ranges));
                }
                _ => {
                    let w = p.size.width;
                    let mut target = p.target_in.clone();
                    let mut counts = s.placed.counts.clone();
                    r.run_composite_packed(&s.composite_inputs(), p.key, &mut target, &mut counts);
                    assert_buffers_equal(
                        what,
                        &composite_buffers(&target, &counts, w),
                        &composite_buffers(&s.target_out, &s.counts_out, w),
                    );
                }
            }
        }
        assert!(solid > 0, "no solid key among the staged runs");
    }

    // --------------------------------------------- pixels and counts

    /// `pixels` (a whole target buffer's bytes) equal `want`'s over D_T.
    #[track_caller]
    fn assert_dt_equal(what: &str, pixels: &[u8], want: &Target, frame: &Frame, tile: TileSize) {
        let size = frame.size;
        let t = tile.pixels();
        let bytes = want.as_bytes();
        assert_eq!(pixels.len(), bytes.len(), "{what}: pixel bytes");
        let damage = Damage::of(&frame.damage, tile, size);
        for &word in &damage.tiles {
            let tx = TILE.field("tx").get(word.into()) as u32;
            let ty = TILE.field("ty").get(word.into()) as u32;
            for y in ty * t..((ty + 1) * t).min(size.height) {
                for x in tx * t..((tx + 1) * t).min(size.width) {
                    let q = 4 * (y * size.width + x) as usize;
                    assert_eq!(
                        pixels[q..q + 4],
                        bytes[q..q + 4],
                        "{what}: pixel ({x}, {y}) differs from cpu's"
                    );
                }
            }
        }
    }

    /// Renders `frames` at `tile` on a fresh renderer and on `cpu`, both
    /// holding `fills` (fill `n` as `RasterId(n)`), each frame first
    /// through `render` and then through `render_in_place`: both equal
    /// `cpu` over D_T, and after each the keys skipped and marked solid
    /// equal the model's for the frame. Returns the keys skipped.
    fn play(what: &str, fills: &[PreparedFill], frames: &[Frame], tile: TileSize) -> u64 {
        let mut cpu = CpuRenderer::new();
        let mut r = renderer();
        for (n, f) in fills.iter().enumerate() {
            let id = RasterId(n as u32);
            assert_eq!(cpu.rasterize(f).expect("cpu rasterize"), id);
            assert_eq!(r.rasterize(f).expect("rasterize"), id);
        }
        let size = frames[0].size;
        let mut got = Target::new(size);
        let mut want = Target::new(size);
        let mut skipped = 0;
        for (k, frame) in frames.iter().enumerate() {
            let what = format!("{what}, T{}, frame {k}", tile.pixels());
            let model = SolidStaged::run(&what, fills, frame, tile);
            cpu.render(frame, tile, &mut want).expect("cpu render");
            r.render(frame, tile, &mut got).expect("render");
            let cmp = compare_exact(&got, &want);
            assert!(cmp.equal(), "{what}: render differs from cpu: {cmp}");
            assert_eq!(
                (r.keys_skipped(), r.solid_keys()),
                (model.skipped, model.solid),
                "{what}: render's keys skipped and solid, against the model's"
            );
            let token = r
                .render_in_place(frame, tile, &frame.damage)
                .expect("in place");
            token.wait();
            assert_dt_equal(&what, &token.pixels(), &want, frame, tile);
            assert_eq!(
                (r.keys_skipped(), r.solid_keys()),
                (model.skipped, model.solid),
                "{what}: in place, keys skipped and solid, against the model's"
            );
            skipped += model.skipped;
        }
        skipped
    }

    fn hand() {
        for case in solid_cases() {
            for tile in TileSize::ALL {
                let frames: Vec<Frame> = [
                    vec![Rect::of_surface(case.frame.size)],
                    vec![Rect::new(5, 5, 20, 13)],
                    vec![Rect::of_surface(case.frame.size)],
                ]
                .into_iter()
                .map(|damage| Frame {
                    damage,
                    ..case.frame.clone()
                })
                .collect();
                let skipped = play(case.name, &case.fills, &frames, tile);
                println!("{}, T{}: {skipped} keys skipped", case.name, tile.pixels());
            }
        }
    }

    /// A sequence's prepared fills in id order, and the raster id of
    /// each: fill `n` is `RasterId(n)`.
    fn sequence_held(sequence: &Sequence) -> (Vec<PreparedFill>, BTreeMap<FillId, RasterId>) {
        let mut fills = Vec::new();
        let mut ids = BTreeMap::new();
        for (n, (id, fill)) in sequence_fills(sequence).into_iter().enumerate() {
            fills.push(spinext_core::prepare(&fill).expect("a valid fill"));
            ids.insert(id, RasterId(n as u32));
        }
        (fills, ids)
    }

    /// Each frame of `sequence` with its own damage (frame 0 the whole
    /// surface), then its last frame again with the whole surface.
    fn sequence_frames(sequence: &Sequence, ids: &BTreeMap<FillId, RasterId>) -> Vec<Frame> {
        let mut frames: Vec<Frame> = sequence
            .scenes()
            .enumerate()
            .map(|(k, scene)| {
                let mut f = scene.to_frame(ids).expect("every fill held");
                if k == 0 {
                    f.damage = vec![Rect::of_surface(f.size)];
                }
                f
            })
            .collect();
        let mut last = frames.last().expect("a frame").clone();
        last.damage = vec![Rect::of_surface(last.size)];
        frames.push(last);
        frames
    }

    fn sequences(cases: &[Case]) {
        for case in cases {
            let (fills, ids) = sequence_held(&case.sequence);
            let frames = sequence_frames(&case.sequence, &ids);
            for tile in TileSize::ALL {
                let skipped = play(&case.name, &fills, &frames, tile);
                println!(
                    "{}, T{}: equal to cpu, {skipped} keys skipped as the model",
                    case.name,
                    tile.pixels()
                );
            }
        }
    }

    // ---------------------------------------------------- the Glyph

    /// The Glyph multi-app scene as the timing programs build it (1280 ×
    /// 800, windows rounded when `rounded`): its fills in id order and its
    /// frame with the whole surface damaged, fill `n` as `RasterId(n)`.
    fn glyph_frame(rounded: bool) -> (Vec<PreparedFill>, Frame) {
        let mut app = MultiApp::new(Config {
            granularity: Granularity::Glyph,
            ..Config::default()
        })
        .expect("synthetic glyphs need no font");
        app.set_window_radius(rounded.then_some(WINDOW_RADIUS));
        let desc = app.scene().0;
        let fills: Vec<PreparedFill> = desc
            .fills
            .values()
            .map(|f| spinext_core::prepare(f).expect("a valid fill"))
            .collect();
        let ids: BTreeMap<FillId, RasterId> = desc
            .fills
            .keys()
            .enumerate()
            .map(|(n, &id)| (id, RasterId(n as u32)))
            .collect();
        let mut frame = desc.to_frame(&ids).expect("every fill held");
        frame.damage = vec![Rect::of_surface(frame.size)];
        (fills, frame)
    }

    /// The 640 × 400 damage at the surface's middle.
    fn window(size: SurfaceSize) -> Vec<Rect> {
        let (w, h) = (640, 400);
        let x = (size.width as i32 - w) / 2;
        let y = (size.height as i32 - h) / 2;
        vec![Rect::new(x, y, x + w, y + h)]
    }

    /// A renderer holding `fills` as `RasterId(n)`, queued with
    /// `rasterize_all` and not yet flushed.
    fn queued(fills: &[PreparedFill]) -> MetalRenderer {
        let mut r = renderer();
        let ids = r.rasterize_all(fills).expect("the fills rasterize");
        for (n, id) in ids.iter().enumerate() {
            assert_eq!(*id, RasterId(n as u32), "the id of fill {n}");
        }
        r
    }

    fn glyph() {
        for rounded in [false, true] {
            let (fills, frame) = glyph_frame(rounded);
            let what = format!("Glyph, rounded {rounded}, T16, whole");
            assert_eq!(frame.size, SurfaceSize::new(1280, 800), "{what}: surface");
            let tile = TileSize::T16;
            let model = SolidStaged::run(&what, &fills, &frame, tile);
            let keys = model.packed.placed.keys.len() as u64;
            let mut r = queued(&fills);
            let mut target = Target::new(frame.size);
            r.render(&frame, tile, &mut target).expect("render");
            let skipped = r.keys_skipped();
            println!(
                "{what}: {skipped} of {keys} keys skipped, {} solid",
                r.solid_keys()
            );
            assert_eq!(skipped, model.skipped, "{what}: keys skipped");
            assert!(
                3 * skipped > keys,
                "{what}: {skipped} of {keys} keys skipped, not more than a third"
            );
        }
    }

    /// The Glyph scene, plain, at each tile size, whole and 640 × 400:
    /// `render_in_place` on a renderer whose fills are queued and not
    /// flushed makes no wait and, after its token's wait, has skipped the
    /// model's count; the second of two identical renders creates no
    /// buffer and skips the same keys; with both frame slots used once,
    /// two renders in place issued back to back create no buffer.
    fn steady() {
        let (fills, whole) = glyph_frame(false);
        let size = whole.size;
        for tile in TileSize::ALL {
            for (name, damage) in [
                ("whole", vec![Rect::of_surface(size)]),
                ("640x400", window(size)),
            ] {
                let what = format!("Glyph, T{}, {name}", tile.pixels());
                let frame = Frame {
                    damage: damage.clone(),
                    ..whole.clone()
                };
                let model = SolidStaged::run(&what, &fills, &frame, tile);
                assert!(model.skipped > 0, "{what}: the model skips nothing");

                let mut r = queued(&fills);
                let token = r.render_in_place(&frame, tile, &damage).expect("in place");
                let log = r.frame_log();
                assert_eq!(
                    log.waits, 0,
                    "{what}: in place after rasterize_all: {log:?}"
                );
                token.wait();
                assert_eq!(r.keys_skipped(), model.skipped, "{what}: in place, skipped");

                let mut target = Target::new(size);
                r.render(&frame, tile, &mut target).expect("render");
                r.render(&frame, tile, &mut target).expect("render");
                let log = r.frame_log();
                assert_eq!(log.buffers_created, 0, "{what}: steady render: {log:?}");
                assert_eq!(r.keys_skipped(), model.skipped, "{what}: steady, skipped");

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
                assert_eq!(r.keys_skipped(), model.skipped, "{what}: in place, skipped");
                println!("{what}: {} keys skipped, steady", model.skipped);
            }
        }
    }
}
