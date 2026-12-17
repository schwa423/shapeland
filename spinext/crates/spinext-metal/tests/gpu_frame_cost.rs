// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a frame costs in GPU objects, and the render that stays on the
//! GPU (design/007, step p2), as cases of the GPU harness (`harness`,
//! described in `gpu.rs`): in a child process under API and shader
//! validation, killed at its timeout, run only when
//! `SPINEXT_REQUIRE_METAL=1` is set (D-21) and otherwise printing a skip
//! line and passing.
//!
//! - A steady retained frame (the same frame rendered again) creates no
//!   buffer, commits one command buffer, waits once and encodes four
//!   compute passes; rendered in place it waits for nothing.
//! - A frame after one added raster uploads the frame tables and the
//!   new fill's segments and batch tables (its queued rasterize), and no
//!   raster bytes; after its release, only the frame tables.
//! - `render_in_place` followed by its wait leaves the pixels of
//!   `render` and of `cpu`, on the generated sequences and the multi-app
//!   scenes (plain and rounded) at each tile size, with each step's
//!   partial damage, both waited for one at a time and issued three at a
//!   time back to back.
//!
//! Mutations checked: a frame table written into a new buffer each
//! render (`Persistent::write` dropping the buffer first) fails `steady`
//! on buffers created; the pool uploaded whole after any added raster
//! (`sync_pool` treating every sync as a full one) fails `added_raster`
//! on bytes uploaded; `render_in_place` waiting for its own pass fails
//! `steady` on the in-place waits; an `InPlace` that does not wait for
//! the renders issued before it fails `in_place/generated` back to back
//! (GPU writes reach the CPU when their own command buffer completes);
//! composite left out of the pass fails `in_place/generated` on pixels.
//! Not caught: `free_slot` reusing a slot whose render still runs
//! without waiting for it, since on these scenes the older render has
//! finished by the time a third is encoded.

mod common;
mod harness;

use std::env;
use std::time::Duration;

use harness::{CASE_VAR, run_in_child};

/// The cost cases: a few renders of one multi-app scene.
const COST_TIMEOUT: Duration = Duration::from_secs(5 * 60);
/// The in-place plays: three renderers and `cpu` on every case at every
/// tile size, under shader validation.
const PLAY_TIMEOUT: Duration = Duration::from_secs(20 * 60);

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

/// A steady retained frame creates no buffer, and uses one command
/// buffer and one wait.
#[test]
fn steady() {
    run_in_child("frame_cost/steady", COST_TIMEOUT);
}

/// A frame after one added raster uploads the frame tables and the new
/// fill's segments and batch tables, and no raster bytes.
#[test]
fn added_raster() {
    run_in_child("frame_cost/added_raster", COST_TIMEOUT);
}

/// `render_in_place` equals `render` and `cpu` on the generated
/// sequences.
#[test]
fn in_place_generated() {
    run_in_child("in_place/generated", PLAY_TIMEOUT);
}

/// `render_in_place` equals `render` and `cpu` on the multi-app scenes,
/// plain and rounded.
#[test]
fn in_place_multiapp() {
    run_in_child("in_place/multiapp", PLAY_TIMEOUT);
}

#[cfg(target_os = "macos")]
mod cases {
    use std::collections::BTreeMap;

    use spinext_core::layout::{BatchFill, Segment};
    use spinext_core::{
        Frame, PreparedFill, RasterId, Rect, Renderer, SurfaceSize, Target, TileSize,
    };
    use spinext_cpu::CpuRenderer;
    use spinext_metal::metal::MTLCreateSystemDefaultDevice;
    use spinext_metal::renderer::MetalRenderer;
    use spinext_metal::renderer::testing::{CHAIN_COUNT_BYTES, FrameLog};
    use spinext_testkit::compare::compare_exact;
    use spinext_testkit::generate::Sequence;
    use spinext_testkit::scene::FillId;

    use super::common::{
        Case, generated_cases, multiapp_cases, rounded_multiapp_cases, sequence_fills,
    };
    use super::harness::{NO_DEVICE, PASSED};

    pub fn run(case: &str) {
        if MTLCreateSystemDefaultDevice().is_none() {
            println!("{NO_DEVICE}");
            return;
        }
        match case {
            "frame_cost/steady" => steady(),
            "frame_cost/added_raster" => added_raster(),
            "in_place/generated" => in_place(&generated_cases()),
            "in_place/multiapp" => {
                let mut cases = multiapp_cases(None);
                cases.extend(rounded_multiapp_cases());
                in_place(&cases);
            }
            _ => panic!("unknown GPU case {case}"),
        }
        println!("{PASSED}: {case}");
    }

    /// Renders in place issued back to back: one more than the frame
    /// slots, so that the last waits for the first's slot.
    const GROUP: usize = 3;

    /// The compute passes of a pass with place on the GPU: place, sort,
    /// segment, composite.
    const PASSES: u32 = 4;

    /// The partial damage of the cost cases: 640 × 400 at the surface's
    /// middle.
    fn window(size: SurfaceSize) -> Vec<Rect> {
        let (w, h) = (640, 400);
        let x = (size.width as i32 - w) / 2;
        let y = (size.height as i32 - h) / 2;
        vec![Rect::new(x, y, x + w, y + h)]
    }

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

    /// The Glyph multi-app scene's first frame on a fresh renderer that
    /// holds its fills.
    fn glyph_scene() -> (MetalRenderer, Frame, BTreeMap<FillId, PreparedFill>) {
        let case = multiapp_cases(None)
            .into_iter()
            .find(|c| c.name.contains("Glyph"))
            .expect("the Glyph scene");
        let fills = prepared(&case.sequence);
        let mut r = MetalRenderer::new().expect("a Metal device");
        let ids = rasterize_all(&mut r, &fills);
        let frame = case
            .sequence
            .initial
            .to_frame(&ids)
            .expect("every fill held");
        (r, frame, fills)
    }

    /// The log of `r.render(frame)` with `damage`.
    fn render_log(
        r: &mut MetalRenderer,
        frame: &Frame,
        damage: &[Rect],
        tile: TileSize,
    ) -> FrameLog {
        let mut frame = frame.clone();
        frame.damage = damage.to_vec();
        let mut target = Target::new(frame.size);
        r.render(&frame, tile, &mut target).expect("render");
        r.frame_log()
    }

    /// At each tile size, for the whole surface and a 640 × 400 window:
    /// the second of two identical renders creates no buffer and uses
    /// one command buffer, one wait and [`PASSES`] compute passes; then,
    /// with both frame slots used once, two renders in place issued back
    /// to back create no buffer and wait for nothing.
    fn steady() {
        let (mut r, frame, _) = glyph_scene();
        let size = frame.size;
        for tile in TileSize::ALL {
            for (name, damage) in [
                ("whole", vec![Rect::of_surface(size)]),
                ("640x400", window(size)),
            ] {
                let what = format!("Glyph, T{}, {name}", tile.pixels());
                let first = render_log(&mut r, &frame, &damage, tile);
                let log = render_log(&mut r, &frame, &damage, tile);
                println!("{what}: first {first:?}; steady {log:?}");
                assert_eq!(log.buffers_created, 0, "{what}: steady render: {log:?}");
                assert_eq!(log.command_buffers, 1, "{what}: steady render: {log:?}");
                assert_eq!(log.waits, 1, "{what}: steady render: {log:?}");
                assert_eq!(log.compute_passes, PASSES, "{what}: steady render: {log:?}");

                // Both slots sized for this frame.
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
                println!("{what}: in place, back to back: {first:?}; {second:?}");
                for log in [first, second] {
                    assert_eq!(
                        (log.buffers_created, log.command_buffers, log.waits),
                        (0, 1, 0),
                        "{what}: steady render in place: {log:?}"
                    );
                }
            }
        }
    }

    /// The bytes a flush of `fill` alone writes (design/007, "Rasterize:
    /// deferred, batched, written into the pool"): its segments, one fill
    /// word per segment, its row of the fill table and the chain's
    /// counts words. No raster bytes: rasterize writes the raster into
    /// the pool on the GPU.
    fn batch_bytes(fill: &PreparedFill) -> u64 {
        let segments = fill.segments.len();
        (segments * (size_of::<Segment>() + 4) + size_of::<BatchFill>()) as u64 + CHAIN_COUNT_BYTES
    }

    /// At T16, whole and windowed: a steady render uploads the frame
    /// tables, S bytes; after one more fill is queued (one not in the
    /// frame), the next render of the same frame flushes it, uploading S
    /// plus that fill's segments and batch tables and none of its
    /// raster, and creates no buffer; after its release, S again.
    fn added_raster() {
        let (mut r, frame, fills) = glyph_scene();
        let tile = TileSize::ALL[2];
        let fill = fills.values().next().expect("a fill");
        let bytes = batch_bytes(fill);
        for (name, damage) in [
            ("whole", vec![Rect::of_surface(frame.size)]),
            ("640x400", window(frame.size)),
        ] {
            let what = format!("Glyph, T{}, {name}", tile.pixels());
            render_log(&mut r, &frame, &damage, tile);
            let steady = render_log(&mut r, &frame, &damage, tile);
            let id = r.rasterize(fill).expect("rasterize");
            let added = render_log(&mut r, &frame, &damage, tile);
            r.release(id).expect("release");
            let released = render_log(&mut r, &frame, &damage, tile);
            println!(
                "{what}: batch {bytes} bytes; steady {steady:?}; added {added:?}; \
                 released {released:?}"
            );
            assert_eq!(
                added.bytes_uploaded,
                steady.bytes_uploaded + bytes,
                "{what}: a render after one queued fill of {bytes} batch bytes: {added:?}, \
                 steady {steady:?}"
            );
            assert_eq!(added.buffers_created, 0, "{what}: {added:?}");
            assert_eq!(
                released.bytes_uploaded, steady.bytes_uploaded,
                "{what}: a render after a release: {released:?}"
            );
        }
    }

    /// For each case at each tile size, with every fill held from the
    /// start: frame 0 with the whole surface damaged, then each step's
    /// damage. `render` and `cpu` render each frame onto carried targets;
    /// one renderer renders each frame in place and waits; another
    /// issues the frames [`GROUP`] at a time, back to back, and waits for
    /// the last. After each frame (each group), the target buffers equal
    /// `render`'s target and `cpu`'s.
    fn in_place(cases: &[Case]) {
        for case in cases {
            let fills = prepared(&case.sequence);
            for tile in TileSize::ALL {
                let what = format!("{}, T{}", case.name, tile.pixels());
                let mut cpu = CpuRenderer::new();
                let mut waited = MetalRenderer::new().expect("a Metal device");
                let mut single = MetalRenderer::new().expect("a Metal device");
                let mut backed = MetalRenderer::new().expect("a Metal device");
                let cpu_ids = rasterize_all(&mut cpu, &fills);
                let ids = rasterize_all(&mut waited, &fills);
                assert_eq!(ids, rasterize_all(&mut single, &fills), "{what}: ids");
                assert_eq!(ids, rasterize_all(&mut backed, &fills), "{what}: ids");
                let size = case.sequence.initial.frame.size;
                let mut cpu_target = Target::new(size);
                let mut target = Target::new(size);
                let mut grouped = Vec::with_capacity(GROUP);
                for (k, scene) in case.sequence.scenes().enumerate() {
                    let what = format!("{what}, frame {k}");
                    let damage = if k == 0 {
                        vec![Rect::of_surface(size)]
                    } else {
                        scene.frame.damage.clone()
                    };
                    let mut cpu_frame = scene.to_frame(&cpu_ids).expect("every fill held");
                    cpu_frame.damage.clone_from(&damage);
                    let mut frame = scene.to_frame(&ids).expect("every fill held");
                    frame.damage.clone_from(&damage);
                    cpu.render(&cpu_frame, tile, &mut cpu_target)
                        .expect("cpu render");
                    waited.render(&frame, tile, &mut target).expect("render");
                    let cmp = compare_exact(&target, &cpu_target);
                    assert!(cmp.equal(), "{what}: render differs from cpu: {cmp}");

                    let one = single
                        .render_in_place(&frame, tile, &damage)
                        .expect("render in place");
                    assert_pixels(&what, "in place", &one.pixels(), &target);

                    // Frames 3m, 3m + 1 and 3m + 2 back to back: the
                    // third reuses the first's frame slot.
                    grouped.push(
                        backed
                            .render_in_place(&frame, tile, &damage)
                            .expect("render in place"),
                    );
                    if grouped.len() == GROUP {
                        let last = grouped.last().expect("a render");
                        assert_pixels(&what, "back to back", &last.pixels(), &target);
                        grouped.clear();
                    }
                }
                if let Some(last) = grouped.last() {
                    assert_pixels(&what, "the last group", &last.pixels(), &target);
                }
                println!("{what}: in place equals render and cpu, singly and three back to back");
            }
        }
    }

    /// `pixels` equal `target`'s bytes (which equal `cpu`'s).
    #[track_caller]
    fn assert_pixels(what: &str, how: &str, pixels: &[u8], target: &Target) {
        let expected = target.as_bytes();
        assert_eq!(pixels.len(), expected.len(), "{what}: {how}: pixel bytes");
        if let Some(at) = pixels.iter().zip(expected).position(|(a, b)| a != b) {
            let w = target.size().width as usize;
            let (x, y) = ((at / 4) % w, (at / 4) / w);
            panic!(
                "{what}: {how}: the target buffer differs from render's at ({x}, {y}): \
                 {:?} against {:?}",
                &pixels[at - at % 4..][..4],
                &expected[at - at % 4..][..4]
            );
        }
    }
}
