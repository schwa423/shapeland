// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The ends of what the passes in plain Rust may be asked, on `cpu`
//! (design/022, step e6). What each test catches is said at its case, in
//! `edge_cases/mod.rs`. Run in release.

mod common;
mod edge_cases;

use common::cpu;
use spinext_cpu::CpuRenderer;
use spinext_effects::CpuPasses;

/// 1 by 1, 1 by n and odd images, and negative corners.
#[test]
fn small_and_odd_images() {
    edge_cases::small_and_odd_images(cpu);
}

/// 255 and 256 texels; 257 falls back.
#[test]
fn reaches_at_the_limit() {
    edge_cases::reaches_at_the_limit(cpu);
}

/// m = 6 to 8 and the longest reach against the Gaussian.
#[test]
fn seen_at_the_largest() {
    let sigmas = [
        ([170.0; 2], 6),
        ([330.0; 2], 7),
        ([640.0; 2], 8),
        ([1.0, 85.3], 0),
        ([170.6, 5.0], 1),
    ];
    edge_cases::seen_at_the_largest(cpu, &sigmas);
}

/// Cut by the surface and by a clip, against the uncut Gaussian.
#[test]
fn cut_at_every_edge() {
    edge_cases::cut_at_every_edge(cpu);
}

/// The scratch's size does not follow sigma frame by frame.
#[test]
fn scratch_grows_in_steps() {
    edge_cases::scratch_grows_in_steps(cpu);
}

/// Images and scratch within the allowance, the hidden first to go.
#[test]
fn the_allowance_holds() {
    let met = [100, 130, 400].map(|percent| {
        let (mut r, mut passes) = (CpuRenderer::new(), CpuPasses::new());
        edge_cases::the_allowance_holds(&mut passes.on(&mut r), percent)
    });
    edge_cases::is_met(&met);
}
