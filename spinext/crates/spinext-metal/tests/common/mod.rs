// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Helpers shared by the model's integration tests: the cases compared
//! with `cpu`, and the comparisons themselves.
//!
//! The cases (`generated_cases`, `multiapp_cases`,
//! `rounded_multiapp_cases`) are copied unchanged from
//! `spinext-simd/tests/common/mod.rs`; the comparisons are the same, with
//! the renderer under test made by a function instead of being `simd` at
//! a thread count.

// Each test file includes this module and uses only part of it.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::sync::Arc;

use spinext_core::{
    Fill, FillRule, Frame, PreparedFill, RasterId, RasterValue, Rect, Renderer, SurfaceSize,
    Target, TileSize,
};
use spinext_cpu::CpuRenderer;
use spinext_testkit::compare::compare_exact;
use spinext_testkit::generate::{self, Options, Sequence};
use spinext_testkit::goldens::pinned_multiapp_config;
use spinext_testkit::multiapp::{
    Granularity, Interaction, MultiApp, Phase, WINDOW_RADIUS, WindowKind,
};
use spinext_testkit::play::{DamageMode, Reuse, play};
use spinext_testkit::scene::FillId;

/// A named frame sequence that the renderer under test must render as `cpu` does.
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

/// Makes a fresh renderer under test.
pub type Make<'a> = &'a dyn Fn() -> Box<dyn Renderer>;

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

/// Requires the frames the renderer under test gave to equal `cpu`'s
/// byte for byte.
#[track_caller]
pub fn assert_frames_equal(what: &str, got: &[Target], cpu: &[Target]) {
    assert_eq!(got.len(), cpu.len(), "{what}: frame count");
    for (k, (s, c)) in got.iter().zip(cpu).enumerate() {
        let cmp = compare_exact(s, c);
        assert!(cmp.equal(), "{what}, frame {k}: differs from cpu: {cmp}");
    }
}

/// For each case, at each tile size: the sequence played on a renderer
/// from `make` equals `cpu`'s play frame by frame, both with retained
/// rasters and each step's damage (damage-only renders after the first
/// frame) and with rebuilt rasters and the whole surface damaged every
/// frame (whole renders). Each play uses a fresh renderer.
#[track_caller]
pub fn assert_cases_equal_cpu(cases: &[Case], make: Make) {
    const MODES: [(Reuse, DamageMode); 2] = [
        (Reuse::Retain, DamageMode::Minimal),
        (Reuse::Rebuild, DamageMode::Full),
    ];
    for case in cases {
        for tile in TileSize::ALL {
            for (reuse, damage) in MODES {
                let mut cpu = CpuRenderer::new();
                let expected = play_ok(&case.name, &case.sequence, &mut cpu, reuse, damage, tile);
                let mut r = make();
                let what = format!(
                    "{}, {}, T{}, {reuse:?} {damage:?}",
                    case.name,
                    r.name(),
                    tile.pixels()
                );
                let got = play_ok(&what, &case.sequence, r.as_mut(), reuse, damage, tile);
                assert_frames_equal(&what, &got, &expected);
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

/// For each case: every fill the case uses, prepared and rasterized, has
/// the same `raster_value()` on a renderer from `make` as on `cpu`. Each
/// raster is released after the comparison.
#[track_caller]
pub fn assert_raster_values_equal_cpu(cases: &[Case], make: Make) {
    for case in cases {
        let fills = sequence_fills(&case.sequence);
        let mut cpu = CpuRenderer::new();
        let mut r = make();
        for (id, fill) in &fills {
            let what = format!("{}, {id}, {}", case.name, r.name());
            let prepared =
                spinext_core::prepare(fill).unwrap_or_else(|e| panic!("{what}: preparing: {e}"));
            let c = cpu
                .rasterize(&prepared)
                .unwrap_or_else(|e| panic!("{what}: cpu rasterize: {e}"));
            let s = r
                .rasterize(&prepared)
                .unwrap_or_else(|e| panic!("{what}: rasterize: {e}"));
            let expected = cpu.raster_value(c).expect("cpu raster value");
            let got = r
                .raster_value(s)
                .unwrap_or_else(|e| panic!("{what}: raster_value: {e}"));
            assert!(got == expected, "{what}: raster value differs from cpu's");
            cpu.release(c).expect("cpu release");
            r.release(s)
                .unwrap_or_else(|e| panic!("{what}: release: {e}"));
        }
    }
}

/// One render of [`play_beside`] or [`render_beside`]: the renderer under
/// test and `cpu`, each after rendering the same frame onto its own
/// carried target.
pub struct Step<'a, R> {
    /// Names the step in failure messages.
    pub what: String,
    /// The renderer under test.
    pub r: &'a R,
    /// The frame it rendered, with its raster ids.
    pub frame: &'a Frame,
    /// Its target after the render.
    pub target: &'a Target,
    /// The reference.
    pub cpu: &'a CpuRenderer,
    /// The same frame with `cpu`'s raster ids.
    pub cpu_frame: &'a Frame,
    /// `cpu`'s target after the render.
    pub cpu_target: &'a Target,
    /// `cpu`'s raster value of every raster held, by the id the renderer
    /// under test gave it.
    pub values: &'a BTreeMap<RasterId, RasterValue>,
    /// The rasters made for this step: the renderer's id, `cpu`'s id and
    /// the fill rule.
    pub new: &'a [(RasterId, RasterId, FillRule)],
}

/// Rasterizes `prepared` on `r` and on `cpu`, and records `cpu`'s raster
/// value under `r`'s id.
#[track_caller]
fn make_both<R: Renderer>(
    what: &str,
    prepared: &PreparedFill,
    r: &mut R,
    cpu: &mut CpuRenderer,
    values: &mut BTreeMap<RasterId, RasterValue>,
) -> (RasterId, RasterId, FillRule) {
    let a = r
        .rasterize(prepared)
        .unwrap_or_else(|e| panic!("{what}: {} rasterize: {e}", r.name()));
    let b = cpu
        .rasterize(prepared)
        .unwrap_or_else(|e| panic!("{what}: cpu rasterize: {e}"));
    values.insert(a, cpu.raster_value(b).expect("cpu raster value"));
    (a, b, prepared.rule)
}

/// Plays `sequence` on `r` and on `cpu` side by side at tile size `tile`,
/// with retained rasters and minimal damage (frame 0 whole, then each
/// step's damage), and calls `each` after every frame. Rasters are kept
/// to the end.
#[track_caller]
pub fn play_beside<R: Renderer>(
    name: &str,
    sequence: &Sequence,
    tile: TileSize,
    r: &mut R,
    mut each: impl FnMut(&Step<'_, R>),
) {
    let size = sequence.initial.frame.size;
    let mut target = Target::new(size);
    let mut cpu_target = Target::new(size);
    let mut cpu = CpuRenderer::new();
    let mut held: BTreeMap<FillId, (RasterId, RasterId)> = BTreeMap::new();
    let mut values = BTreeMap::new();
    for (k, scene) in sequence.scenes().enumerate() {
        let what = format!("{name}, T{}, frame {k}", tile.pixels());
        let mut new = Vec::new();
        for id in scene.frame.used_fills() {
            if held.contains_key(&id) {
                continue;
            }
            let prepared = spinext_core::prepare(&scene.fills[&id])
                .unwrap_or_else(|e| panic!("{what}: preparing {id}: {e}"));
            let made = make_both(&what, &prepared, r, &mut cpu, &mut values);
            held.insert(id, (made.0, made.1));
            new.push(made);
        }
        let mine: BTreeMap<_, _> = held.iter().map(|(&f, &(a, _))| (f, a)).collect();
        let theirs: BTreeMap<_, _> = held.iter().map(|(&f, &(_, b))| (f, b)).collect();
        let mut frame = scene.to_frame(&mine).expect("every fill held");
        let mut cpu_frame = scene.to_frame(&theirs).expect("every fill held");
        let damage = if k == 0 {
            vec![Rect::of_surface(size)]
        } else {
            scene.frame.damage.clone()
        };
        frame.damage.clone_from(&damage);
        cpu_frame.damage = damage;
        r.render(&frame, tile, &mut target)
            .unwrap_or_else(|e| panic!("{what}: {} render: {e}", r.name()));
        cpu.render(&cpu_frame, tile, &mut cpu_target)
            .unwrap_or_else(|e| panic!("{what}: cpu render: {e}"));
        each(&Step {
            what,
            r,
            frame: &frame,
            target: &target,
            cpu: &cpu,
            cpu_frame: &cpu_frame,
            cpu_target: &cpu_target,
            values: &values,
            new: &new,
        });
    }
}

/// Rasterizes `fills` on `r` and on `cpu`, then for each damage list of
/// `damages` renders the frame `build` makes from the rasters' ids, with
/// that damage, on both at tile size `tile` onto targets carried from
/// render to render, and calls `each` after every render. The first
/// step's `new` lists every raster.
#[track_caller]
pub fn render_beside<R: Renderer>(
    name: &str,
    fills: &[PreparedFill],
    build: &dyn Fn(&[RasterId]) -> Frame,
    damages: &[Vec<Rect>],
    tile: TileSize,
    r: &mut R,
    mut each: impl FnMut(&Step<'_, R>),
) {
    let mut cpu = CpuRenderer::new();
    let mut values = BTreeMap::new();
    let made: Vec<_> = fills
        .iter()
        .map(|f| make_both(name, f, r, &mut cpu, &mut values))
        .collect();
    let mine: Vec<_> = made.iter().map(|m| m.0).collect();
    let theirs: Vec<_> = made.iter().map(|m| m.1).collect();
    let size = build(&mine).size;
    let mut target = Target::new(size);
    let mut cpu_target = Target::new(size);
    for (k, damage) in damages.iter().enumerate() {
        let what = format!("{name}, T{}, damage {k} {damage:?}", tile.pixels());
        let mut frame = build(&mine);
        let mut cpu_frame = build(&theirs);
        frame.damage.clone_from(damage);
        cpu_frame.damage.clone_from(damage);
        r.render(&frame, tile, &mut target)
            .unwrap_or_else(|e| panic!("{what}: {} render: {e}", r.name()));
        cpu.render(&cpu_frame, tile, &mut cpu_target)
            .unwrap_or_else(|e| panic!("{what}: cpu render: {e}"));
        each(&Step {
            what,
            r,
            frame: &frame,
            target: &target,
            cpu: &cpu,
            cpu_frame: &cpu_frame,
            cpu_target: &cpu_target,
            values: &values,
            new: if k == 0 { &made } else { &[] },
        });
    }
}

/// True when every group with a clip has an instance whose chain
/// contains it, so that `COUNTERS.md`'s clip keys (counted for every
/// clipped group) are the keys a pipeline places (only for clipped
/// groups with instances).
pub fn clipped_groups_have_instances(frame: &Frame) -> bool {
    (1..=frame.groups.len() as u32)
        .filter(|&g| frame.group(g).is_some_and(|grp| grp.clip.is_some()))
        .all(|g| first_instance(frame, g).is_some())
}

/// The lowest instance index whose chain contains group `g`, if any.
pub fn first_instance(frame: &Frame, g: u32) -> Option<u32> {
    let mut chain = Vec::new();
    frame
        .instances
        .iter()
        .position(|ins| {
            frame.chain_into(ins.group, &mut chain);
            chain.contains(&g)
        })
        .map(|k| k as u32)
}
