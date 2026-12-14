// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `simd` against `cpu`, byte for byte (R46): seeded frame sequences, with
//! and without group clips, and the three multi-app scenes, with and
//! without rounded window clips, at tile sizes 4, 8 and 16 and at several
//! thread counts. Every frame equals `cpu`'s, both rendered whole and
//! rendered with only each step's damage, and every raster's value equals
//! `cpu`'s.

mod common;

use common::{
    assert_cases_equal_cpu, assert_raster_values_equal_cpu, generated_cases, multiapp_cases,
    rounded_multiapp_cases,
};

/// The thread counts compared with `cpu`. 1 runs everything on the
/// calling thread. 3 is in the list because it divides none of the tile
/// row counts of these surfaces (8, 4 and 2 rows on 37 × 29 at tile sizes
/// 4, 8 and 16; 13, 7 and 4 on 61 × 50; 100, 50 and 25 on the multi-app
/// surface, 640 × 400), so the rows cannot be shared evenly among the
/// threads. 8 is more threads than 37 × 29 has tile rows at tile sizes 8
/// and 16.
const THREADS: [usize; 4] = [1, 2, 3, 8];

/// Seeded sequences, half of them with group clips: every frame, whole
/// and damage-only, equals `cpu`'s.
#[test]
#[ignore = "simd: not implemented until step s3-2"]
fn generated_sequences_equal_cpu() {
    assert_cases_equal_cpu(&generated_cases(), &THREADS);
}

/// Seeded sequences: every raster's value equals `cpu`'s.
#[test]
#[ignore = "simd: not implemented until step s3-2"]
fn generated_raster_values_equal_cpu() {
    assert_raster_values_equal_cpu(&generated_cases(), &THREADS);
}

/// The three multi-app scenes without window clips, and three frames of
/// interaction after each: every frame equals `cpu`'s.
#[test]
#[ignore = "simd: not implemented until step s3-2"]
fn multiapp_scenes_equal_cpu() {
    assert_cases_equal_cpu(&multiapp_cases(None), &THREADS);
}

/// The three multi-app scenes with rounded window clips, and three frames
/// of interaction after each: every frame equals `cpu`'s.
#[test]
#[ignore = "simd: not implemented until step s3-2"]
fn multiapp_scenes_with_rounded_windows_equal_cpu() {
    assert_cases_equal_cpu(&rounded_multiapp_cases(), &THREADS);
}

/// The multi-app scenes with and without window clips: every raster's
/// value, the window clips' included, equals `cpu`'s.
#[test]
#[ignore = "simd: not implemented until step s3-2"]
fn multiapp_raster_values_equal_cpu() {
    assert_raster_values_equal_cpu(&multiapp_cases(None), &THREADS);
    assert_raster_values_equal_cpu(&rounded_multiapp_cases(), &THREADS);
}
