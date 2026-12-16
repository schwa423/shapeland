// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The staged model against `cpu`, byte for byte (R46), on the cases
//! `simd` is compared with `cpu` on (`common`, copied from
//! `spinext-simd/tests/common/mod.rs`): seeded frame sequences, with and
//! without group clips, and the three multi-app scenes, with and without
//! rounded window clips, at tile sizes 4, 8 and 16. Every frame equals
//! `cpu`'s, both rendered whole with rebuilt rasters and rendered with
//! retained rasters and only each step's damage, and every raster's
//! value equals `cpu`'s.
//!
//! The comparisons take the renderer as a parameter;
//! `helpers_pass_on_cpu` runs them with `cpu` itself in the renderer's
//! place, so that a failure of the ignored tests is the model's.

mod common;

use common::{
    assert_cases_equal_cpu, assert_raster_values_equal_cpu, generated_cases, multiapp_cases,
    rounded_multiapp_cases,
};
use spinext_core::Renderer;
use spinext_cpu::CpuRenderer;
use spinext_metal::model::ModelRenderer;

fn model() -> Box<dyn Renderer> {
    Box::new(ModelRenderer::new())
}

fn cpu() -> Box<dyn Renderer> {
    Box::new(CpuRenderer::new())
}

/// The comparisons with `cpu` in the model's place, on the generated
/// cases: every frame and every raster value equal `cpu`'s. Shows the
/// helpers and cases run as they stand. The multi-app cases go through
/// the same helpers.
#[test]
fn helpers_pass_on_cpu() {
    assert_cases_equal_cpu(&generated_cases(), &cpu);
    assert_raster_values_equal_cpu(&generated_cases(), &cpu);
}

/// Seeded sequences, half of them with group clips: every frame, whole
/// and damage-only, equals `cpu`'s.
#[test]
#[ignore = "s4-4"]
fn generated_sequences_equal_cpu() {
    assert_cases_equal_cpu(&generated_cases(), &model);
}

/// Seeded sequences: every raster's value equals `cpu`'s.
#[test]
#[ignore = "s4-4"]
fn generated_raster_values_equal_cpu() {
    assert_raster_values_equal_cpu(&generated_cases(), &model);
}

/// The three multi-app scenes without window clips, and three frames of
/// interaction after each: every frame equals `cpu`'s.
#[test]
#[ignore = "s4-4"]
fn multiapp_scenes_equal_cpu() {
    assert_cases_equal_cpu(&multiapp_cases(None), &model);
}

/// The three multi-app scenes with rounded window clips, and three frames
/// of interaction after each: every frame equals `cpu`'s.
#[test]
#[ignore = "s4-4"]
fn multiapp_scenes_with_rounded_windows_equal_cpu() {
    assert_cases_equal_cpu(&rounded_multiapp_cases(), &model);
}

/// The multi-app scenes with and without window clips: every raster's
/// value, the window clips' included, equals `cpu`'s.
#[test]
#[ignore = "s4-4"]
fn multiapp_raster_values_equal_cpu() {
    assert_raster_values_equal_cpu(&multiapp_cases(None), &model);
    assert_raster_values_equal_cpu(&rounded_multiapp_cases(), &model);
}
