// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `simd` against `cpu`, byte for byte, on frames whose groups have a
//! factor that differs from pixel to pixel within a region (R40, R48):
//! path clips nested two and three deep with their edges crossing the
//! same tile rows, uniform groups inside clipped groups and clipped
//! groups inside uniform groups, and instances that start and end inside,
//! outside and across the clips' partly covered pixels. Each frame is
//! rendered whole and with partial damage that cuts the clips' edges, at
//! tile sizes 4, 8 and 16, at 1 and 8 threads, with the scalar and the
//! vector kernels.
//!
//! Mutations checked: building the receiving levels innermost group
//! first, giving a run the level of the pixel after it, treating a factor
//! of 254 as passed through, skipping a uniform group's close onto levels
//! with per-pixel factors, and not rebuilding the receiving levels when a
//! group is opened each fail these tests.

use spinext_core::{
    Color, Fill, FillRule, Frame, Group, GroupClip, Instance, Path, RasterId, Rect, Renderer,
    SurfaceSize, Target, TileSize, Transform, prepare,
};
use spinext_cpu::CpuRenderer;
use spinext_testkit::rng::Rng;

use crate::{Kernels, SimdRenderer};

/// Not a multiple of any tile size, so the last tile row and column are
/// cut by the surface's edges.
const SIZE: SurfaceSize = SurfaceSize::new(53, 45);

/// The renderer settings compared with `cpu`.
const SETTINGS: [(usize, Kernels); 4] = [
    (1, Kernels::Scalar),
    (1, Kernels::Vector),
    (8, Kernels::Scalar),
    (8, Kernels::Vector),
];

/// What the target holds before a render, so that pixels a render must
/// leave alone are compared too.
const MARKER: Color = Color::new(3, 7, 11, 13);

/// The clip fills, in raster id order. Each is rasterized first, so its
/// raster id is its index here on both renderers.
const CLIP_ELLIPSE: u32 = 0;
const CLIP_QUAD: u32 = 1;
const CLIP_RING: u32 = 2;

/// The instance fills, after the clips.
const BAR_1PX: u32 = 3;
const BAR_FRACTIONAL: u32 = 4;
const BAR_WIDE: u32 = 5;
const TRIANGLE: u32 = 6;
const BLOCK: u32 = 7;

fn polygon(points: &[(f64, f64)], path: &mut Path) {
    let (x, y) = points[0];
    path.move_to(x, y);
    for &(x, y) in &points[1..] {
        path.line_to(x, y);
    }
    path.close();
}

fn circle(cx: f64, cy: f64, rx: f64, ry: f64, n: usize) -> Vec<(f64, f64)> {
    (0..n)
        .map(|k| {
            let a = std::f64::consts::TAU * k as f64 / n as f64;
            (cx + rx * a.cos(), cy + ry * a.sin())
        })
        .collect()
}

fn fill(rule: FillRule, subpaths: &[Vec<(f64, f64)>]) -> Fill {
    let mut path = Path::new();
    for s in subpaths {
        polygon(s, &mut path);
    }
    Fill {
        path,
        rule,
        transform: Transform::IDENTITY,
    }
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<(f64, f64)> {
    vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
}

/// The fills, in raster id order.
fn fills() -> Vec<Fill> {
    vec![
        // An ellipse whose edge crosses every tile row it meets on both
        // sides.
        fill(FillRule::NonZero, &[circle(25.3, 21.6, 20.2, 17.4, 48)]),
        // A slanted quadrilateral, its edges crossing the ellipse's.
        fill(
            FillRule::NonZero,
            &[vec![(9.3, 3.6), (47.2, 9.1), (41.7, 39.4), (5.1, 34.8)]],
        ),
        // A ring: two circles under EvenOdd, so a row passes outside,
        // inside, through the hole, inside and outside again.
        fill(
            FillRule::EvenOdd,
            &[
                circle(29.5, 23.2, 14.6, 13.1, 40),
                circle(29.5, 23.2, 5.3, 4.8, 24),
            ],
        ),
        // One pixel wide, on whole pixels.
        fill(FillRule::NonZero, &[rect(0.0, 0.0, 1.0, 37.0)]),
        // Fractional edges on all four sides.
        fill(FillRule::NonZero, &[rect(0.3, 0.45, 4.7, 21.6)]),
        // Wider than any clip, so it starts and ends outside them.
        fill(FillRule::NonZero, &[rect(0.0, 0.25, 61.5, 5.75)]),
        // Slanted edges.
        fill(
            FillRule::NonZero,
            &[vec![(0.0, 0.0), (17.5, 3.2), (6.4, 15.9)]],
        ),
        fill(FillRule::NonZero, &[rect(0.5, 0.5, 9.5, 8.5)]),
    ]
}

/// A random premultiplied colour, a quarter of the time opaque.
fn color(rng: &mut Rng) -> Color {
    let a = if rng.below(4) == 0 {
        255
    } else {
        rng.range(1, 255) as u8
    };
    let c = |rng: &mut Rng| rng.range(0, i64::from(a)) as u8;
    Color::new(c(rng), c(rng), c(rng), a)
}

/// An opacity, half the time 255.
fn opacity(rng: &mut Rng) -> u8 {
    if rng.below(2) == 0 {
        255
    } else {
        rng.range(1, 254) as u8
    }
}

/// The clip rectangle of most instances: none.
const NO_CLIP: Rect = Rect::new(-1000, -1000, 1000, 1000);

/// Appends to `frame` instances of group `g`: one-pixel bars at every
/// other column and fractional bars every fifth, so that some start and
/// end in each of the clips' partly covered pixels, then wide bars,
/// triangles and blocks at random places, some with a clip rectangle.
fn add_instances(frame: &mut Frame, g: u32, rng: &mut Rng) {
    let push = |frame: &mut Frame, raster: u32, dx: i32, dy: i32, clip: Rect, rng: &mut Rng| {
        frame.instances.push(Instance {
            raster: RasterId(raster),
            dx,
            dy,
            color: color(rng),
            opacity: opacity(rng),
            clip,
            group: g,
        });
    };
    let w = SIZE.width as i32;
    let h = SIZE.height as i32;
    for x in (rng.below(2) as i32..w).step_by(2) {
        let dy = rng.range(-4, 12) as i32;
        push(frame, BAR_1PX, x, dy, NO_CLIP, rng);
    }
    for x in (rng.below(5) as i32 - 3..w).step_by(5) {
        let dy = rng.range(-2, 30) as i32;
        push(frame, BAR_FRACTIONAL, x, dy, NO_CLIP, rng);
    }
    for _ in 0..4 {
        let dy = rng.range(-3, i64::from(h)) as i32;
        push(frame, BAR_WIDE, -4, dy, NO_CLIP, rng);
    }
    for _ in 0..6 {
        let raster = if rng.below(2) == 0 { TRIANGLE } else { BLOCK };
        let dx = rng.range(-6, i64::from(w)) as i32;
        let dy = rng.range(-6, i64::from(h)) as i32;
        let clip = if rng.below(3) == 0 {
            let x0 = rng.range(-2, i64::from(w)) as i32;
            let y0 = rng.range(-2, i64::from(h)) as i32;
            Rect::new(
                x0,
                y0,
                x0 + rng.range(1, 20) as i32,
                y0 + rng.range(1, 20) as i32,
            )
        } else {
            NO_CLIP
        };
        push(frame, raster, dx, dy, clip, rng);
    }
}

fn clip(raster: u32, dx: i32, dy: i32) -> Option<GroupClip> {
    Some(GroupClip {
        raster: RasterId(raster),
        dx,
        dy,
    })
}

/// A frame from its groups and, for each step, the group whose instances
/// are appended next; every group's instances, its subgroups' included,
/// must be consecutive (R15).
fn frame(seed: u64, groups: Vec<Group>, order: &[u32]) -> Frame {
    let mut rng = Rng::new(seed);
    let mut frame = Frame::new(SIZE, Color::new(40, 60, 80, 255));
    frame.groups = groups;
    for &g in order {
        add_instances(&mut frame, g, &mut rng);
    }
    frame
}

/// Damage: the whole surface; rectangles cutting the ellipse's and the
/// quadrilateral's left and right edges, two of them in the same tile
/// rows so that a tile row has two regions; and a small rectangle across
/// the ring's hole.
fn damages() -> Vec<Vec<Rect>> {
    vec![
        vec![Rect::of_surface(SIZE)],
        vec![Rect::new(3, 9, 14, 30), Rect::new(37, 2, 46, 19)],
        vec![Rect::new(21, 18, 27, 27)],
        vec![Rect::new(0, 33, 53, 41)],
    ]
}

/// Renders `frame` with every damage of [`damages`] at every tile size
/// on `cpu` and on `simd` in every setting of [`SETTINGS`], onto targets
/// holding [`MARKER`], and requires equal bytes.
#[track_caller]
fn assert_equals_cpu(what: &str, frame: &Frame) {
    let fills = fills();
    let prepared: Vec<_> = fills
        .iter()
        .map(|f| prepare(f).expect("the test fills prepare"))
        .collect();
    let rasterize = |r: &mut dyn Renderer| {
        for (k, p) in prepared.iter().enumerate() {
            let id = r.rasterize(p).expect("the test fills rasterize");
            assert_eq!(id, RasterId(k as u32), "raster ids follow the fills");
        }
    };
    let mut cpu = CpuRenderer::new();
    rasterize(&mut cpu);
    let mut simds: Vec<SimdRenderer> = SETTINGS
        .iter()
        .map(|&(n, kernels)| {
            let mut r = SimdRenderer::with_threads_and_kernels(n, kernels);
            rasterize(&mut r);
            r
        })
        .collect();
    let mut frame = frame.clone();
    for damage in damages() {
        frame.damage = damage;
        for tile in TileSize::ALL {
            let mut expected = Target::filled(SIZE, MARKER);
            cpu.render(&frame, tile, &mut expected)
                .unwrap_or_else(|e| panic!("{what}: cpu render: {e}"));
            for (simd, &(n, kernels)) in simds.iter_mut().zip(&SETTINGS) {
                let mut got = Target::filled(SIZE, MARKER);
                simd.render(&frame, tile, &mut got)
                    .unwrap_or_else(|e| panic!("{what}: simd render: {e}"));
                if got.as_bytes() != expected.as_bytes() {
                    let first = got
                        .as_bytes()
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .zip(expected.as_bytes().as_chunks::<4>().0)
                        .position(|(a, b)| a != b)
                        .expect("the bytes differ");
                    let w = SIZE.width as usize;
                    panic!(
                        "{what}: damage {:?}, T{}, {n} threads, {kernels:?}: simd differs \
                         from cpu, first at pixel ({}, {}): {:?} against {:?}",
                        frame.damage,
                        tile.pixels(),
                        first % w,
                        first / w,
                        &got.as_bytes()[4 * first..4 * first + 4],
                        &expected.as_bytes()[4 * first..4 * first + 4],
                    );
                }
            }
        }
    }
}

fn group(parent: u32, opacity: u8, clip: Option<GroupClip>) -> Group {
    Group {
        parent,
        opacity,
        clip,
    }
}

/// Two clipped groups, one inside the other, their edges crossing in the
/// same tile rows; the inner one with opacity below 255. Instances
/// before, inside and after each.
#[test]
fn two_nested_clips_equal_cpu() {
    for (seed, outer_opacity) in [(0x51D_3501, 255), (0x51D_3502, 210)] {
        let f = frame(
            seed,
            vec![
                group(0, outer_opacity, clip(CLIP_ELLIPSE, 0, 0)),
                group(1, 170, clip(CLIP_QUAD, 1, -1)),
            ],
            &[0, 1, 2, 2, 1, 0],
        );
        assert_equals_cpu(&format!("two nested clips, seed {seed:#x}"), &f);
    }
}

/// Three clipped groups nested in one another, the innermost a ring with
/// a hole, opacities 200, 255 and 120; and the same three with the ring
/// outermost and every opacity 255.
#[test]
fn three_nested_clips_equal_cpu() {
    let f = frame(
        0x51D_3503,
        vec![
            group(0, 200, clip(CLIP_ELLIPSE, 0, 0)),
            group(1, 255, clip(CLIP_QUAD, 0, 0)),
            group(2, 120, clip(CLIP_RING, -2, 1)),
        ],
        &[0, 1, 2, 3, 3, 2, 1, 0],
    );
    assert_equals_cpu("three nested clips", &f);
    let f = frame(
        0x51D_3504,
        vec![
            group(0, 255, clip(CLIP_RING, 0, 0)),
            group(1, 255, clip(CLIP_ELLIPSE, 2, 1)),
            group(2, 255, clip(CLIP_QUAD, -1, 0)),
        ],
        &[1, 2, 3, 3, 2, 1],
    );
    assert_equals_cpu("three nested clips, opaque", &f);
}

/// A uniform group (opacity 150, no clip) inside a clipped group, with a
/// clipped group inside the uniform one; and a clipped group inside a
/// uniform group at the top level, with a uniform group and a clipped
/// group inside it in turn.
#[test]
fn uniform_and_clipped_groups_nested_equal_cpu() {
    let f = frame(
        0x51D_3505,
        vec![
            group(0, 255, clip(CLIP_ELLIPSE, 0, 0)),
            group(1, 150, None),
            group(2, 255, clip(CLIP_RING, 1, 0)),
        ],
        &[0, 1, 2, 3, 3, 2, 1, 0],
    );
    assert_equals_cpu("uniform inside clipped", &f);
    let f = frame(
        0x51D_3506,
        vec![
            group(0, 180, None),
            group(1, 255, clip(CLIP_QUAD, 0, 0)),
            group(2, 100, None),
            group(3, 230, clip(CLIP_RING, -1, 2)),
        ],
        &[0, 1, 2, 3, 4, 4, 3, 2, 1, 0],
    );
    assert_equals_cpu("clipped inside uniform", &f);
}

/// Two clipped groups side by side inside a clipped group, and a clipped
/// group whose clip lies partly outside the surface.
#[test]
fn sibling_and_offset_clips_equal_cpu() {
    let f = frame(
        0x51D_3507,
        vec![
            group(0, 240, clip(CLIP_ELLIPSE, 0, 0)),
            group(1, 255, clip(CLIP_QUAD, 0, 0)),
            group(1, 90, clip(CLIP_RING, 0, 0)),
            group(0, 255, clip(CLIP_ELLIPSE, 30, -20)),
        ],
        &[0, 1, 2, 1, 3, 1, 4, 0],
    );
    assert_equals_cpu("siblings and an offset clip", &f);
}
