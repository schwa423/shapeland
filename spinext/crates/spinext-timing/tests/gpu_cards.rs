// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The cards and their shadows on `metal` (design/022, step e5), macOS only
//! and only with `SPINEXT_REQUIRE_METAL=1` (otherwise a skip line and a
//! pass; with it a Metal device is required): P3's count of passes, taken
//! from the renderer's own log, and P8 for the scene, rendered in place.

#![cfg(target_os = "macos")]

mod cards_common;

use cards_common::{PAPER, cover, frame_of, node};
use shapeland_effects::Limits;
use spinext_core::{Color, SurfaceSize, Target, TileSize};
use spinext_cpu::CpuRenderer;
use spinext_metal::renderer::MetalRenderer;
use spinext_metal::renderer::testing::ImageHooks;
use spinext_timing::cards::play::Player;
use spinext_timing::cards::shadow::{ShadowNode, Shadows};

const REQUIRE_VAR: &str = "SPINEXT_REQUIRE_METAL";
const SIZE: SurfaceSize = SurfaceSize::new(400, 300);

fn metal(test: &str) -> Option<MetalRenderer> {
    if std::env::var(REQUIRE_VAR).map_or(true, |v| v != "1") {
        eprintln!("SKIPPED: {test}: set {REQUIRE_VAR}=1 to run it");
        return None;
    }
    Some(MetalRenderer::new().expect("a Metal device"))
}

/// Many shadows, whose places overlap.
fn shadows(n: u64) -> Vec<ShadowNode> {
    let at = |i: u64| {
        let mut s = node(i);
        s.position = [(37 * i % 300) as f64 + 0.25, (23 * i % 220) as f64 + 0.5];
        s
    };
    (0..n).map(at).collect()
}

/// P3: with every write staged, as behind a frame in flight, a frame in
/// which all of 1, 5 and 40 shadows are remade runs one pass over the image
/// pool, where the design allows 4; under animated colour, opacity and
/// whole-pixel moves of all of them, and at rest, none, and it writes
/// nothing.
///
/// Catches: a pass a shadow; a write for a free change.
#[test]
fn gpu_passes_do_not_grow_with_the_shadows() {
    let Some(mut r) = metal("gpu_passes_do_not_grow_with_the_shadows") else {
        return;
    };
    // Room for every image, since a range released while images are held
    // is not given out again: no growth, whose copy is a pass of its own.
    r.force_image_pool(1 << 22);
    let cover = cover(&mut r, SIZE);
    let mut limits = Limits::DEFAULT;
    limits.display_areas = 100;
    r.hold_images(true);
    for n in [1, 5, 40] {
        let mut kept = Shadows::new(SIZE, limits);
        let mut nodes = shadows(n);
        for f in 0..12 {
            let remakes = f % 3 == 0;
            for s in &mut nodes {
                match f % 6 {
                    0 => s.shadow.sigma += 0.5,
                    1 => {
                        s.shadow.color = Color::new(0, 20 * f as u8, 0, 250);
                        s.opacity -= 9;
                    }
                    2 => s.position = [s.position[0] + 3.0, s.position[1] - 2.0],
                    3 => s.shadow.caster.size[1] += 3.5,
                    4 => s.shadow.offset[1] += 1.0,
                    _ => {}
                }
            }
            let before = r.image_log();
            let shown = kept.frame(&mut r, &nodes).unwrap();
            assert!(shown.items.iter().all(Option::is_some), "{n}, frame {f}");
            let frame = frame_of(&shown, SIZE, PAPER, cover);
            let token = r
                .render_in_place(&frame, TileSize::T16, &frame.damage)
                .unwrap();
            token.wait();
            let after = r.image_log();
            let passes = after.upload_dispatches - before.upload_dispatches;
            let writes = after.staged + after.in_place - before.staged - before.in_place;
            assert_eq!(
                after.copy_dispatches, before.copy_dispatches,
                "the pool grew"
            );
            let want = if remakes { (1, n) } else { (0, 0) };
            assert_eq!((passes, writes), want, "{n} shadows, frame {f}");
        }
        kept.drop_images(&mut r).unwrap();
    }
    r.hold_images(false);
}

/// Frame `f` on `cpu`, drawn from nothing.
fn on_cpu(f: u64) -> Target {
    let mut r = CpuRenderer::new();
    let mut player = Player::new(&mut r, SIZE).unwrap();
    let mut target = Target::new(SIZE);
    player.draw(&mut r, f, TileSize::T16, &mut target).unwrap();
    target
}

/// P8 on `metal`: the scene's frames rendered in place by their damage
/// alone are byte for byte `cpu`'s drawn from nothing, and so are those of
/// a renderer whose images are dropped before each frame.
///
/// Catches: an image's row bytes padded or not by the writer; an image
/// released while a frame that names it runs.
#[test]
fn gpu_frames_from_what_is_kept() {
    let Some(mut r) = metal("gpu_frames_from_what_is_kept") else {
        return;
    };
    let mut other = metal("gpu_frames_from_what_is_kept").unwrap();
    let mut kept = Player::new(&mut r, SIZE).unwrap();
    let mut dropped = Player::new(&mut other, SIZE).unwrap();
    for f in [0, 1, 2, 3, 5, 5, 60, 61, 240, 241, 30] {
        let want = on_cpu(f);
        dropped.drop_images(&mut other).unwrap();
        for (player, r, name) in [
            (&mut kept, &mut r, "kept"),
            (&mut dropped, &mut other, "dropped"),
        ] {
            let frame = player.build(r, f).unwrap();
            let token = r
                .render_in_place(frame, TileSize::T8, &frame.damage)
                .unwrap();
            assert!(token.pixels() == want.as_bytes(), "{name}, frame {f}");
            player.release(r).unwrap();
        }
    }
    kept.close(&mut r).unwrap();
    dropped.close(&mut other).unwrap();
}

/// Frames issued one behind the other without a wait end in the last one's
/// pixels: images are written, made again larger and released while frames
/// that name them are in flight.
///
/// Catches: a write in place that a running frame reads; damage taken from
/// a frame that was not issued.
#[test]
fn gpu_frames_in_flight() {
    let Some(mut r) = metal("gpu_frames_in_flight") else {
        return;
    };
    let mut player = Player::new(&mut r, SIZE).unwrap();
    for run in 0..4 {
        let mut last = None;
        for f in 20 * run..20 * run + 12 {
            let frame = player.build(&mut r, f).unwrap();
            let token = r.render_in_place(frame, TileSize::T16, &frame.damage);
            last = Some((f, token.unwrap()));
            player.release(&mut r).unwrap();
        }
        let (f, token) = last.unwrap();
        assert!(token.pixels() == on_cpu(f).as_bytes(), "frame {f}");
    }
    player.close(&mut r).unwrap();
}
