// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A frame without images costs what it did before `metal` could draw one
//! (design/024, section 5), as cases of the GPU harness (`harness`,
//! described in `gpu.rs`): run only when `SPINEXT_REQUIRE_METAL=1` is set
//! (D-21) and otherwise printing a skip line and passing.
//!
//! - `images/sources`: every source a new renderer gives the compiler is,
//!   without its image blocks, one of the stored ones (`image_sources`).
//! - `images/encodes`: frames without paints encode the stored list of
//!   dispatches: kernels, bindings, sizes, in order.

mod harness;
mod image_sources;
mod stage_check;

use std::env;
use std::time::Duration;

use harness::{CASE_VAR, run_in_child};

const TIMEOUT: Duration = Duration::from_secs(2 * 60);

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

/// Mutations: a line of `composite.metal` changed outside a block; the
/// plain form compiled with the image blocks in it.
#[test]
fn the_renderer_compiles_the_stored_sources() {
    run_in_child("images/sources", TIMEOUT);
}

/// Mutations: a twelfth buffer bound to the plain composite; an upload
/// dispatch with no word encoded; composite's image form used for a frame
/// without a paint.
#[test]
fn a_frame_without_paints_encodes_what_it_did() {
    run_in_child("images/encodes", TIMEOUT);
}

#[cfg(target_os = "macos")]
mod cases {
    use spinext_core::{Color, Frame, RasterId, Rect, Renderer, SurfaceSize, TileSize};
    use spinext_metal::metal::MTLCreateSystemDefaultDevice;
    use spinext_metal::msl;
    use spinext_metal::renderer::MetalRenderer;
    use spinext_metal::renderer::testing::{Hooks, record, take_recording};

    use super::harness::{NO_DEVICE, PASSED};
    use super::image_sources::stripped;
    use super::stage_check::{group, instance, overlap, triangle};

    pub fn run(case: &str) {
        if MTLCreateSystemDefaultDevice().is_none() {
            println!("{NO_DEVICE}");
            return;
        }
        objc2::rc::autoreleasepool(|_| match case {
            "images/sources" => sources(),
            "images/encodes" => encodes(),
            _ => panic!("unknown GPU case {case}"),
        });
        println!("{PASSED}: {case}");
    }

    /// The files a renderer compiles at its start; `xform.metal` is an
    /// experiment's.
    const COMPILED: [&str; 4] = [
        "composite.metal",
        "place.metal",
        "rasterize.metal",
        "flat.metal",
    ];

    /// A kernel file of image kernels only is wholly inside a block.
    fn sources() {
        record(true);
        let r = MetalRenderer::new().expect("a Metal device");
        let compiled = take_recording().sources;
        record(false);
        drop(r);
        println!("{} sources compiled", compiled.len());
        let mut known: Vec<String> = Vec::new();
        for (name, text) in super::image_sources::sources() {
            let plain = stripped(&text);
            assert!(
                !COMPILED.contains(&name) || compiled.contains(&plain),
                "{name}: its source without image blocks is not compiled"
            );
            known.push(plain.trim_end().to_owned());
        }
        known.push(msl::kernel_source("").trim_end().to_owned());
        for (i, source) in compiled.iter().enumerate() {
            assert!(
                known.iter().any(|k| k == stripped(source).trim_end()),
                "source {i} is, without its image blocks, no kernel file's"
            );
        }
    }

    /// What the frames of [`encodes`] encode, a line per dispatch: the
    /// kernel, what is bound at 0, 1, and so on (a buffer by the order in
    /// which the frame first binds it), and the threadgroups by their
    /// threads.
    const FRAMES: [(&str, &[&str]); 3] = [
        (
            "queued fills",
            &[
                "batch_init =40 b0 1x256",
                "raster_count b1 b2 b3 b4 1x256",
                "raster_scan_reduce b4 =12 b3 b5 1x256",
                "raster_scan_sums b5 =12 b3 1x256",
                "raster_scan_blocks b4 =12 b3 b5 b6 1x256",
                "batch_emit b1 b2 b3 b6 b7 b8 =40 b9 1x256",
                "sort 52 b9 b10 0x0",
                "batch_heads b9 b3 =40 b11 1x256",
                "raster_scan_reduce b11 =12 b3 b5 1x256",
                "raster_scan_sums b5 =12 b3 1x256",
                "raster_scan_blocks b11 =12 b3 b5 b6 1x256",
                "raster_run_starts b11 b6 b3 b12 1x256",
                "raster_run_sums b9 b12 b3 =24 b13 b13 b11 1x256",
                "raster_scan_reduce b11 =12 b3 b5 1x256",
                "raster_scan_sums b5 =12 b3 1x256",
                "raster_scan_blocks b11 =12 b3 b5 b6 1x256",
                "batch_compact b9 b12 b13 b11 b6 b3 =40 b8 b14 b15 b16 b17 1x256",
                "batch_prefix b16 b17 b3 b14 b15 b0 =40 1x256",
                "batch_header b8 =40 b3 b14 b16 b17 b0 b18 1x256",
                "batch_row_words b8 =40 b3 b14 b0 b17 b19 1x256",
                "batch_advance b3 =40 b14 1x256",
                "place_count b20 b21 b22 b18 b15 b19 b23 b24 b25 1x256",
                "place_reduce b25 b24 b26 1x256",
                "place_scan_sums b26 b24 b27 1x256",
                "place_scan_blocks b25 b24 b26 b28 1x256",
                "place_write b20 b21 b22 b18 b15 b19 b23 b24 b25 b28 b27 b29 b30 1x256",
                "place_given b27 b31 b32 b33 1x1",
                "sort 58 b29 b34 0x0",
                "segment b34 b27 b32 b35 b30 1x64",
                "composite b34 b35 b30 b15 b18 b21 b22 b36 b33 b27 b37 35x256",
            ],
        ),
        (
            "part",
            &[
                "place_count b0 b1 b2 b3 b4 b5 b6 b7 b8 1x256",
                "place_reduce b8 b7 b9 1x256",
                "place_scan_sums b9 b7 b10 1x256",
                "place_scan_blocks b8 b7 b9 b11 1x256",
                "place_write b0 b1 b2 b3 b4 b5 b6 b7 b8 b11 b10 b12 b13 1x256",
                "place_given b10 b14 b15 b16 1x1",
                "sort 56 b12 b17 0x0",
                "segment b17 b10 b15 b18 b13 2x64",
                "composite b17 b18 b13 b4 b3 b1 b2 b19 b16 b10 b20 40x64",
            ],
        ),
        (
            "bands",
            &[
                "place_count b0 b1 b2 b3 b4 b5 b6 b7 b8 1x256",
                "place_reduce b8 b7 b9 1x256",
                "place_scan_sums b9 b7 b10 1x256",
                "place_scan_blocks b8 b7 b9 b11 1x256",
                "place_write b0 b1 b2 b3 b4 b5 b6 b7 b8 b11 b10 b12 b13 1x256",
                "place_given b10 b14 b15 b16 1x1",
                "sort 60 b12 b17 0x0",
                "segment b17 b10 b15 b18 b13 1x64",
                "composite b17 b18 b13 b4 b3 b1 b2 b19 b16 b10 b20 13x64",
                "place_count b21 b1 b2 b3 b4 b5 b22 b23 b8 1x256",
                "place_reduce b8 b23 b9 1x256",
                "place_scan_sums b9 b23 b24 1x256",
                "place_scan_blocks b8 b23 b9 b11 1x256",
                "place_write b21 b1 b2 b3 b4 b5 b22 b23 b8 b11 b24 b12 b13 1x256",
                "place_given b24 b25 b26 b27 1x1",
                "sort 60 b12 b17 0x0",
                "segment b17 b24 b26 b18 b13 1x64",
                "composite b17 b18 b13 b4 b3 b1 b2 b28 b27 b24 b20 13x64",
                "place_count b29 b1 b2 b3 b4 b5 b30 b31 b8 1x256",
                "place_reduce b8 b31 b9 1x256",
                "place_scan_sums b9 b31 b32 1x256",
                "place_scan_blocks b8 b31 b9 b11 1x256",
                "place_write b29 b1 b2 b3 b4 b5 b30 b31 b8 b11 b32 b12 b13 1x256",
                "place_given b32 b33 b34 b35 1x1",
                "sort 57 b12 b17 0x0",
                "segment b17 b32 b34 b18 b13 2x64",
                "composite b17 b18 b13 b4 b3 b1 b2 b36 b35 b32 b20 91x64",
            ],
        ),
    ];

    /// Three fills queued and drawn with a clipped and a plain group; then
    /// the same rasters over part of the surface at another tile size;
    /// then in bands.
    fn encodes() {
        record(true);
        let mut r = MetalRenderer::new().expect("a Metal device");
        let fills = [triangle(), overlap(), triangle()];
        let ids: Vec<RasterId> = r.rasterize_all(&fills).expect("the fills rasterize");
        let mut frame = Frame::new(SurfaceSize::new(100, 70), Color::new(9, 9, 9, 255));
        frame.groups = vec![group(0, 255, Some((ids[2], 3, 1))), group(0, 90, None)];
        let color = Color::new(10, 90, 40, 200);
        frame.instances = vec![
            instance(ids[0], 0, 0, Color::WHITE, 0),
            instance(ids[1], 5, 4, color, 1),
            instance(ids[0], 40, -6, color, 2),
        ];
        let whole = [Rect::of_surface(frame.size)];
        let part = [Rect::new(-3, 5, 40, 30), Rect::new(60, 40, 90, 70)];
        let mut got = Vec::new();
        let mut draw = |r: &mut MetalRenderer, name, tile, damage: &[Rect]| {
            take_recording();
            let token = r.render_in_place(&frame, tile, damage).expect("a frame");
            token.wait();
            let lines: Vec<String> = take_recording()
                .encoded
                .iter()
                .map(ToString::to_string)
                .collect();
            got.push((name, lines));
        };
        draw(&mut r, "queued fills", TileSize::T16, &whole);
        draw(&mut r, "part", TileSize::T8, &part);
        r.force_key_capacity(16);
        draw(&mut r, "bands", TileSize::T8, &whole);
        record(false);
        for (name, lines) in &got {
            println!("(\"{name}\", &[");
            for l in lines {
                println!("    \"{l}\",");
            }
            println!("]),");
        }
        let want: Vec<(&str, Vec<String>)> = FRAMES
            .iter()
            .map(|(n, l)| (*n, l.iter().map(|&l| l.to_owned()).collect()))
            .collect();
        assert!(got == want, "the dispatches differ from the stored ones");
    }
}
