// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Helpers shared by `simd`'s integration tests: the cases compared with
//! `cpu`, and the comparisons themselves.

// Each test file includes this module and uses only part of it.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::sync::Arc;

use spinext_core::{Fill, Renderer, SurfaceSize, Target, TileSize};
use spinext_cpu::CpuRenderer;
use spinext_simd::SimdRenderer;
use spinext_testkit::compare::compare_exact;
use spinext_testkit::generate::{self, Options, Sequence};
use spinext_testkit::goldens::pinned_multiapp_config;
use spinext_testkit::multiapp::{
    Granularity, Interaction, MultiApp, Phase, WINDOW_RADIUS, WindowKind,
};
use spinext_testkit::play::{DamageMode, Reuse, play};
use spinext_testkit::scene::FillId;

/// A named frame sequence that `simd` must render as `cpu` does.
pub struct Case {
    /// Names the case in failure messages.
    pub name: String,
    /// The frames.
    pub sequence: Sequence,
}

/// The surfaces of the generated cases. Neither is a multiple of any
/// tile size, so grown damage is clipped at the right and bottom edges.
/// 37 × 29 has 8, 4 and 2 tile rows at tile sizes 4, 8 and 16; 61 × 50
/// has 13, 7 and 4.
pub const GENERATED_SURFACES: [SurfaceSize; 2] =
    [SurfaceSize::new(37, 29), SurfaceSize::new(61, 50)];

/// Seeded sequences: six seeds, lengths 12 to 22 steps, alternating the
/// two surfaces of [`GENERATED_SURFACES`], with group clips
/// (`Options { clips: true }`) in every other one. Sized like the test
/// kit's sequence check (24 steps on 37 × 29).
pub fn generated_cases() -> Vec<Case> {
    const SEEDS: [(u64, usize); 6] = [
        (0x51D_0001, 12),
        (0x51D_0002, 16),
        (0x51D_0003, 20),
        (0x51D_0004, 14),
        (0x51D_0005, 22),
        (0x51D_0006, 18),
    ];
    SEEDS
        .iter()
        .enumerate()
        .map(|(k, &(seed, steps))| {
            let size = GENERATED_SURFACES[k % 2];
            let clips = k % 2 == 1;
            Case {
                name: format!(
                    "generated seed {seed:#x}, {steps} steps, {}×{}, clips {clips}",
                    size.width, size.height
                ),
                sequence: generate::sequence_with(seed, size, steps, Options { clips }),
            }
        })
        .collect()
}

/// The three multi-app scenes of the goldens (one per text granularity,
/// [`pinned_multiapp_config`]), with windows rounded by `radius` or not
/// clipped (`None`), each followed by three frames of interaction: the
/// form dragged, the document faded while typed into, the list
/// scrolled. Each case has four frames.
pub fn multiapp_cases(radius: Option<u32>) -> Vec<Case> {
    Granularity::ALL
        .into_iter()
        .map(|g| {
            let mut app =
                MultiApp::new(pinned_multiapp_config(g)).expect("synthetic glyphs need no font");
            app.set_window_radius(radius);
            let doc = app.window_of(WindowKind::Document).expect("a document");
            let list = app.window_of(WindowKind::List).expect("a list");
            let form = app.window_of(WindowKind::Form).expect("a form");
            let rec = app.record(&[
                Phase::new(
                    Interaction::Drag {
                        window: form,
                        dx: -5,
                        dy: 3,
                    },
                    1,
                ),
                Phase {
                    interactions: vec![
                        Interaction::Fade {
                            window: doc,
                            to: 120,
                        },
                        Interaction::Type {
                            window: doc,
                            chars: 2,
                        },
                    ],
                    frames: 1,
                },
                Phase::new(
                    Interaction::Scroll {
                        window: list,
                        pixels: 6,
                    },
                    1,
                ),
            ]);
            Case {
                name: format!("multiapp {g:?}, window radius {radius:?}"),
                sequence: rec.sequence,
            }
        })
        .collect()
}

/// [`multiapp_cases`] with rounded windows of [`WINDOW_RADIUS`].
pub fn rounded_multiapp_cases() -> Vec<Case> {
    multiapp_cases(Some(WINDOW_RADIUS))
}

/// Plays `sequence` on `r`, panicking with `what` if the play fails.
#[track_caller]
pub fn play_ok(
    what: &str,
    sequence: &Sequence,
    r: &mut dyn Renderer,
    reuse: Reuse,
    damage: DamageMode,
    tile: TileSize,
) -> Vec<Target> {
    play(sequence, spinext_core::prepare, r, reuse, damage, tile).unwrap_or_else(|e| {
        panic!(
            "{what}: {} failed to play ({reuse:?}, {damage:?}, T{}): {e}",
            r.name(),
            tile.pixels()
        )
    })
}

/// Requires the frames `simd` gave to equal `cpu`'s byte for byte.
#[track_caller]
pub fn assert_frames_equal(what: &str, simd: &[Target], cpu: &[Target]) {
    assert_eq!(simd.len(), cpu.len(), "{what}: frame count");
    for (k, (s, c)) in simd.iter().zip(cpu).enumerate() {
        let cmp = compare_exact(s, c);
        assert!(
            cmp.equal(),
            "{what}, frame {k}: simd differs from cpu: {cmp}"
        );
    }
}

/// For each case, at each tile size and each thread count of `threads`:
/// the sequence played on `simd` equals `cpu`'s play frame by frame, both
/// with retained rasters and each step's damage (damage-only renders
/// after the first frame) and with rebuilt rasters and the whole surface
/// damaged every frame (whole renders). `cpu` plays each case once per
/// tile size and mode.
#[track_caller]
pub fn assert_cases_equal_cpu(cases: &[Case], threads: &[usize]) {
    const MODES: [(Reuse, DamageMode); 2] = [
        (Reuse::Retain, DamageMode::Minimal),
        (Reuse::Rebuild, DamageMode::Full),
    ];
    for case in cases {
        for tile in TileSize::ALL {
            for (reuse, damage) in MODES {
                let mut cpu = CpuRenderer::new();
                let expected = play_ok(&case.name, &case.sequence, &mut cpu, reuse, damage, tile);
                for &n in threads {
                    let what = format!(
                        "{}, T{}, {n} threads, {reuse:?} {damage:?}",
                        case.name,
                        tile.pixels()
                    );
                    let mut simd = SimdRenderer::with_threads(n);
                    let got = play_ok(&what, &case.sequence, &mut simd, reuse, damage, tile);
                    assert_frames_equal(&what, &got, &expected);
                }
            }
        }
    }
}

/// Every distinct fill the frames of `sequence` use, by id. A sequence
/// never gives one id two contents (the test kit's `play` refuses that).
pub fn sequence_fills(sequence: &Sequence) -> BTreeMap<FillId, Arc<Fill>> {
    let mut out = BTreeMap::new();
    for scene in sequence.scenes() {
        for id in scene.frame.used_fills() {
            out.entry(id)
                .or_insert_with(|| Arc::clone(&scene.fills[&id]));
        }
    }
    out
}

/// For each case and each thread count of `threads`: every fill the case
/// uses, prepared and rasterized, has the same `raster_value()` on `simd`
/// as on `cpu`. Each raster is released after the comparison.
#[track_caller]
pub fn assert_raster_values_equal_cpu(cases: &[Case], threads: &[usize]) {
    for case in cases {
        let fills = sequence_fills(&case.sequence);
        let mut cpu = CpuRenderer::new();
        for &n in threads {
            let mut simd = SimdRenderer::with_threads(n);
            for (id, fill) in &fills {
                let what = format!("{}, {id}, {n} threads", case.name);
                let prepared = spinext_core::prepare(fill)
                    .unwrap_or_else(|e| panic!("{what}: preparing: {e}"));
                let c = cpu
                    .rasterize(&prepared)
                    .unwrap_or_else(|e| panic!("{what}: cpu rasterize: {e}"));
                let s = simd
                    .rasterize(&prepared)
                    .unwrap_or_else(|e| panic!("{what}: simd rasterize: {e}"));
                let expected = cpu.raster_value(c).expect("cpu raster value");
                let got = simd
                    .raster_value(s)
                    .unwrap_or_else(|e| panic!("{what}: simd raster_value: {e}"));
                assert!(
                    got == expected,
                    "{what}: simd's raster value differs from cpu's"
                );
                cpu.release(c).expect("cpu release");
                simd.release(s)
                    .unwrap_or_else(|e| panic!("{what}: simd release: {e}"));
            }
        }
    }
}
