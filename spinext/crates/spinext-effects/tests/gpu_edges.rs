// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The ends of what the GPU's passes may be asked (design/022, step e6),
//! macOS only and only with `SPINEXT_REQUIRE_METAL=1` (otherwise a skip line
//! and a pass; with it a Metal device is required). What each test catches
//! is said at its case, in `edge_cases/mod.rs`. Nothing here sets a
//! validation layer; run `gpu_effects.rs`' `validated` first.

#![cfg(target_os = "macos")]

mod common;
mod edge_cases;

use common::{cases, metal};
use edge_cases::{image_of, noise};
use spinext_core::{ImageKind, TexelRect};
use spinext_effects::{CopyJob, MetalPasses};
use spinext_metal::renderer::MetalRenderer;
use spinext_testkit::rng::Rng;

const REQUIRE_VAR: &str = "SPINEXT_REQUIRE_METAL";

/// Whether to run `test`; says so if not.
fn runs(test: &str) -> bool {
    let runs = std::env::var(REQUIRE_VAR).is_ok_and(|v| v == "1");
    if !runs {
        eprintln!("SKIPPED: {test}: set {REQUIRE_VAR}=1 to run it");
    }
    runs
}

/// 1 by 1, 1 by n and odd images, and negative corners.
#[test]
fn small_and_odd_images() {
    if runs("small_and_odd_images") {
        edge_cases::small_and_odd_images(metal);
    }
}

/// 255 and 256 texels; 257 falls back.
#[test]
fn reaches_at_the_limit() {
    if runs("reaches_at_the_limit") {
        edge_cases::reaches_at_the_limit(metal);
    }
}

/// m = 6 and 7 and the longest reach against the Gaussian.
#[test]
fn seen_at_the_largest() {
    if runs("seen_at_the_largest") {
        let sigmas = [
            ([170.0; 2], 6),
            ([330.0; 2], 7),
            ([1.0, 85.3], 0),
            ([170.6, 5.0], 1),
        ];
        edge_cases::seen_at_the_largest(metal, &sigmas);
    }
}

/// m = 8, the most a paint enlarges by: an input of about 5,100 pixels a
/// side, 105 MB. By itself, for its memory.
#[test]
fn seen_at_the_very_largest() {
    if runs("seen_at_the_very_largest") {
        edge_cases::seen_at_the_largest(metal, &[([640.0; 2], 8)]);
    }
}

/// Cut by the surface and by a clip, against the uncut Gaussian.
#[test]
fn cut_at_every_edge() {
    if runs("cut_at_every_edge") {
        edge_cases::cut_at_every_edge(metal);
    }
}

/// Copies alone against a plain copy.
#[test]
fn copies_of_a_moving_region() {
    if runs("copies_of_a_moving_region") {
        edge_cases::copies_of_a_moving_region(metal);
    }
}

/// The scratch's size does not follow sigma frame by frame.
#[test]
fn scratch_grows_in_steps() {
    if runs("scratch_grows_in_steps") {
        edge_cases::scratch_grows_in_steps(metal);
    }
}

/// Images and scratch within the allowance, the hidden first to go.
#[test]
fn the_allowance_holds() {
    if runs("the_allowance_holds") {
        let met = [100, 130, 400].map(|percent| {
            let mut r = MetalRenderer::new().expect("a Metal device");
            let mut passes = MetalPasses::new(&mut r).expect("the kernels compile");
            edge_cases::the_allowance_holds(&mut passes.on(&mut r), percent)
        });
        edge_cases::is_met(&met);
    }
}

/// Each kernel twice on one renderer and the same realistic input, without
/// validation, equal both times: halving and blur over a page of text of 512
/// by 384 at six sigmas, ten soft shadows, and a copy of 501 by 379 texels.
///
/// Catches: a kernel whose compiled form is not repeatable; scratch or a
/// table read before it is written, which holds what the first run left.
#[test]
fn each_kernel_twice() {
    if !runs("each_kernel_twice") {
        return;
    }
    let mut rig = metal();
    let blurs = cases::blurs(&mut rig, [512, 384]);
    let shadows = cases::shadows(&mut rig);
    let mut rng = Rng::new(0x2);
    let texels = noise(&mut rng, 512 * 384);
    let from = image_of(&mut rig, [512, 384], &texels);
    let copied = |rig: &mut common::Rig| {
        let to = rig.image([501, 379], ImageKind::Color);
        let job = CopyJob {
            from,
            source: TexelRect::new(7, 3, 508, 382),
            to,
            at: [0, 0],
        };
        rig.with(|on| on.copy(&[job])).unwrap();
        let got = rig.texels(to, [501, 379]);
        rig.release_image(to);
        got
    };
    let copy = copied(&mut rig);
    assert!(
        blurs == cases::blurs(&mut rig, [512, 384]),
        "halve and blur"
    );
    assert!(shadows == cases::shadows(&mut rig), "shadow");
    assert!(copy == copied(&mut rig), "copy");
    let row = |y: usize| &texels[512 * (y + 3) + 7..][..501];
    let plain = (0..379).flat_map(row);
    assert!(copy.iter().eq(plain), "the copy is the source");
}
