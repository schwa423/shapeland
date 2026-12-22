// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Step n3 on the GPU: composite's per-pixel coverage (`record_coverage`
//! and `coverage` in `composite.metal`, for instances and for group
//! clips) on rasters whose accumulated value V = 64·p − a spans its whole
//! range, as cases of the GPU harness (`harness`, described in `gpu.rs`):
//! each in a child process under API and shader validation, killed at its
//! timeout, run only when `SPINEXT_REQUIRE_METAL=1` is set (D-21) and
//! otherwise printing a skip line and passing. None is ignored: the step
//! changes no behaviour, so each passes today.
//!
//! The fills (`extreme_fills`), each under NonZero and EvenOdd: open
//! stacks of n identical one-row vertical segments, n from 1 to 2^20 (R7's
//! segment limit, so a carry of ±2^25 and V = ±2^31 to its right, and an
//! area of 62·2^25 at x = 31), at x = 0, 16 and 31, down and up; a row of
//! 16 columns of 2^16 segments each (every column of a T16 tile an entry,
//! the carry growing to 2^25); columns alternating 65 down and 65 up
//! (V crossing ±2048 and back); 2^18 copies of one rectangle, each
//! orientation (closed contours of one winding, V = ±2^29 inside).
//!
//! - `narrow_coverage/extremes`: each fill in a 64 × 32 frame: at opacity
//!   255, at 200 with an instance clip, inside a group clipped by the same
//!   raster (opacity 255) and inside one of opacity 128 clipped by it at
//!   another offset; tile sizes 4, 8 and 16: `metal`'s pixels equal
//!   `cpu`'s.
//! - `narrow_coverage/offsets`: on an 8192 × 24 and a 24 × 8192 surface,
//!   rasters at R7's ends (±2^20 subpixels) brought across each edge of
//!   the surface by offsets of about ±2^15, offsets of ±2^20 (off the
//!   surface), and group clips at the same offsets: pixels equal `cpu`'s.
//! - `narrow_coverage/entry_points`: the extremes' frames through
//!   `render_in_place` (whole damage), through `render` with a damage of
//!   two rectangles, and on a renderer at `Stages::Composite` (the model's
//!   place, sort and segment, the GPU's composite): pixels equal `cpu`'s.
//!
//! Each case catches a 32-bit coverage that differs from the 64-bit one
//! (V formed in wrapping i32, a wrong clamp or remainder, the EvenOdd
//! residue taken after a wrapping |V|) and a raster column `x − dx`
//! formed so that it differs from the 64-bit one at the offsets the
//! interface allows. Flat rasters reach composite as every other raster
//! does (the same pool, entries and records), so no case of its own.
//! `gpu_bounded_loops.rs` has no composite case: composite's loops are
//! bounded by the clamped tile range, T and `MAX_LEVELS`, which a 32-bit
//! coverage does not change.

mod harness;

use std::env;
use std::time::Duration;

use harness::{CASE_VAR, run_in_child};

/// About twenty fills of up to 2^20 segments on `metal` and `cpu`.
const CASE: Duration = Duration::from_secs(15 * 60);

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

/// The extreme fills at both rules, opacities and clips.
#[test]
fn extremes_equal_cpu() {
    run_in_child("narrow_coverage/extremes", CASE);
}

/// Offsets at the interface's ends and across the surface's edges.
#[test]
fn offsets_equal_cpu() {
    run_in_child("narrow_coverage/offsets", CASE);
}

/// In place, with damage, and with only composite on the GPU.
#[test]
fn entry_points_equal_cpu() {
    run_in_child("narrow_coverage/entry_points", CASE);
}

#[cfg(target_os = "macos")]
mod cases {
    use objc2::rc::autoreleasepool;
    use spinext_core::{
        Color, FillRule, Frame, Group, GroupClip, Instance, PreparedFill, RasterId, Rect, Renderer,
        Segment, SurfaceSize, Target, TileSize,
    };
    use spinext_cpu::CpuRenderer;
    use spinext_metal::metal::MTLCreateSystemDefaultDevice;
    use spinext_metal::renderer::MetalRenderer;
    use spinext_metal::renderer::testing::{Hooks, Stages};
    use spinext_testkit::compare::compare_exact;

    use super::harness::{NO_DEVICE, PASSED};

    /// R7's segment limit.
    const N: usize = 1 << 20;
    /// R7's coordinate limit, in subpixels.
    const M: i32 = 1 << 20;

    pub fn run(case: &str) {
        if MTLCreateSystemDefaultDevice().is_none() {
            println!("{NO_DEVICE}");
            return;
        }
        autoreleasepool(|_| match case {
            "narrow_coverage/extremes" => extremes(),
            "narrow_coverage/offsets" => offsets(),
            "narrow_coverage/entry_points" => entry_points(),
            _ => panic!("unknown GPU case {case}"),
        });
        println!("{PASSED}: {case}");
    }

    fn renderer(stages: Stages) -> MetalRenderer {
        <MetalRenderer as Hooks>::with_stages(stages).expect("a Metal device")
    }

    // --------------------------------------------------------------- fills

    /// `n` copies of the one-row vertical segment at x = `x` (subpixels),
    /// from row `j`'s top down, or up.
    fn stack(n: usize, x: i32, j: i32, down: bool) -> Vec<Segment> {
        let (y0, y1) = if down {
            (32 * j, 32 * j + 32)
        } else {
            (32 * j + 32, 32 * j)
        };
        vec![Segment::new(x, y0, x, y1); n]
    }

    /// `n` copies of the rectangle from pixel (1, 1) to (4, 3), clockwise
    /// on the screen, or the other way.
    fn rectangles(n: usize, clockwise: bool) -> Vec<Segment> {
        let (x0, y0, x1, y1) = (32, 32, 128, 96);
        let mut one = vec![
            Segment::new(x0, y0, x1, y0),
            Segment::new(x1, y0, x1, y1),
            Segment::new(x1, y1, x0, y1),
            Segment::new(x0, y1, x0, y0),
        ];
        if !clockwise {
            one = one
                .iter()
                .rev()
                .map(|s| Segment::new(s.x1, s.y1, s.x0, s.y0))
                .collect();
        }
        one.iter().cycle().take(4 * n).copied().collect()
    }

    /// The fills of the module comment, one rule.
    fn fills_at(rule: FillRule) -> Vec<(String, PreparedFill)> {
        let mut out: Vec<(String, Vec<Segment>)> = Vec::new();
        for n in [1, 2, 63, 64, 65, 2047, 2048, 2049, 1 << 19, N - 1, N] {
            out.push((format!("{n} down at 31"), stack(n, 31, 0, true)));
        }
        for (n, x, down) in [
            (N, 31, false),
            (N, 16, true),
            (N, 0, true),
            (N, 0, false),
            (65, 16, false),
            (1 << 19, 7, false),
        ] {
            let dir = if down { "down" } else { "up" };
            out.push((format!("{n} {dir} at {x}"), stack(n, x, 0, down)));
        }
        let dense: Vec<Segment> = (0..16)
            .flat_map(|c| stack(1 << 16, 32 * c + 5, 0, true))
            .collect();
        out.push(("16 columns of 2^16 down".into(), dense));
        let alternating: Vec<Segment> = (0..16)
            .flat_map(|c| stack(65, 32 * c + 9, 0, c % 2 == 0))
            .collect();
        out.push(("columns of 65 alternating".into(), alternating));
        out.push(("2^18 rectangles".into(), rectangles(1 << 18, true)));
        out.push((
            "2^18 rectangles reversed".into(),
            rectangles(1 << 18, false),
        ));
        out.into_iter()
            .map(|(name, segments)| (format!("{name}, {rule:?}"), PreparedFill { segments, rule }))
            .collect()
    }

    fn extreme_fills() -> Vec<(String, PreparedFill)> {
        let mut out = fills_at(FillRule::NonZero);
        out.extend(fills_at(FillRule::EvenOdd));
        out
    }

    /// The fills rasterized on `r` and on `cpu`.
    fn held(
        fills: &[(String, PreparedFill)],
        r: &mut dyn Renderer,
        cpu: &mut CpuRenderer,
    ) -> Vec<(RasterId, RasterId)> {
        fills
            .iter()
            .map(|(name, f)| {
                let a = r
                    .rasterize(f)
                    .unwrap_or_else(|e| panic!("{name}: {}: {e}", r.name()));
                let b = cpu
                    .rasterize(f)
                    .unwrap_or_else(|e| panic!("{name}: cpu: {e}"));
                (a, b)
            })
            .collect()
    }

    // -------------------------------------------------------------- frames

    const WHITE: Color = Color::new(255, 255, 255, 255);
    const RED: Color = Color::new(200, 0, 0, 200);
    const GREEN: Color = Color::new(0, 180, 0, 255);
    const BLUE: Color = Color::new(0, 0, 120, 160);

    /// An instance with no clip rectangle to speak of.
    fn instance(
        raster: RasterId,
        dx: i32,
        dy: i32,
        color: Color,
        opacity: u8,
        group: u32,
    ) -> Instance {
        Instance {
            raster,
            dx,
            dy,
            color,
            opacity,
            clip: Rect::new(-1 << 20, -1 << 20, 1 << 20, 1 << 20),
            group,
        }
    }

    /// A group of the root.
    fn group(opacity: u8, clip: Option<(RasterId, i32, i32)>) -> Group {
        Group {
            parent: 0,
            opacity,
            clip: clip.map(|(raster, dx, dy)| GroupClip { raster, dx, dy }),
        }
    }

    /// `raster` (whose pixels lie in row 0, from column 0, but for the
    /// rectangles) at opacity 255; at 200 with an instance clip; in a
    /// group clipped by itself; in a group of opacity 128 clipped by
    /// itself at another offset. 64 × 32.
    fn extreme_frame(raster: RasterId) -> Frame {
        let mut f = Frame::new(SurfaceSize::new(64, 32), Color::new(10, 20, 30, 255));
        f.groups = vec![
            group(255, Some((raster, 20, 7))),
            group(128, Some((raster, 33, 15))),
        ];
        let mut clipped = instance(raster, 40, 3, RED, 200, 0);
        clipped.clip = Rect::new(44, 0, 60, 20);
        f.instances = vec![
            instance(raster, 8, 0, GREEN, 255, 0),
            clipped,
            instance(raster, 2, 7, WHITE, 255, 1),
            instance(raster, 10, 15, BLUE, 230, 2),
            instance(raster, -3, 24, GREEN, 255, 0),
        ];
        f
    }

    /// Renders `frame` (with `raster`s of `r`) and `cpu_frame` at `tile`
    /// on fresh targets and requires equal pixels.
    #[track_caller]
    fn assert_render(
        what: &str,
        r: &mut dyn Renderer,
        frame: &Frame,
        cpu: &mut CpuRenderer,
        cpu_frame: &Frame,
        tile: TileSize,
    ) -> bool {
        let mut a = Target::new(frame.size);
        r.render(frame, tile, &mut a)
            .unwrap_or_else(|e| panic!("{what}: {}: {e}", r.name()));
        let mut b = Target::new(cpu_frame.size);
        cpu.render(cpu_frame, tile, &mut b)
            .unwrap_or_else(|e| panic!("{what}: cpu: {e}"));
        let cmp = compare_exact(&a, &b);
        assert!(cmp.equal(), "{what}: pixels differ: {cmp}");
        shows_content(&b)
    }

    /// Whether `t` holds two different pixels: a frame that is all
    /// background compares equal however composite went wrong (EvenOdd
    /// rasters whose V is a multiple of 4096 everywhere are such).
    fn shows_content(t: &Target) -> bool {
        let bytes = t.as_bytes();
        bytes.chunks(4).any(|p| p != &bytes[..4])
    }

    /// Requires more than `share` of `shown` frames to show content.
    #[track_caller]
    fn assert_most_show(what: &str, shown: &[bool], share: f64) {
        let n = shown.iter().filter(|&&s| s).count();
        assert!(
            n as f64 > share * shown.len() as f64,
            "{what}: only {n} of {} frames show anything",
            shown.len()
        );
    }

    fn extremes() {
        let fills = extreme_fills();
        let mut r = renderer(Stages::All);
        let mut cpu = CpuRenderer::new();
        let ids = held(&fills, &mut r, &mut cpu);
        let mut shown = Vec::new();
        for ((name, _), (a, b)) in fills.iter().zip(ids) {
            for tile in TileSize::ALL {
                let what = format!("{name}, T{}", tile.pixels());
                shown.push(assert_render(
                    &what,
                    &mut r,
                    &extreme_frame(a),
                    &mut cpu,
                    &extreme_frame(b),
                    tile,
                ));
            }
        }
        assert_most_show("extremes", &shown, 0.5);
    }

    // ------------------------------------------------------------- offsets

    /// Fills at R7's ends: a stack of 2^20 at x = 2^20 − 1 (its pixel
    /// 32767) in row 1 down, and one at x = −2^20 + 3 (pixel −32768) in
    /// row −2 up; a small triangle near (2^20, 2^20) and one near
    /// (−2^20, −2^20).
    fn end_fills() -> Vec<(String, PreparedFill, (i32, i32))> {
        let tri = |x: i32, y: i32, s: i32| {
            vec![
                Segment::new(x, y, x + s * 700, y + s * 300),
                Segment::new(x + s * 700, y + s * 300, x, y + s * 300),
                Segment::new(x, y + s * 300, x, y),
            ]
        };
        let nz = FillRule::NonZero;
        vec![
            (
                "stack at +2^20".into(),
                PreparedFill {
                    segments: stack(N, M - 1, 1, true),
                    rule: nz,
                },
                (32767, 1),
            ),
            (
                "stack at −2^20".into(),
                PreparedFill {
                    segments: stack(N, -M + 3, -2, false),
                    rule: FillRule::EvenOdd,
                },
                (-32768, -2),
            ),
            (
                "triangle at +2^20".into(),
                PreparedFill {
                    segments: tri(M, M, -1),
                    rule: nz,
                },
                (32767, 32767),
            ),
            (
                "triangle at −2^20".into(),
                PreparedFill {
                    segments: tri(-M, -M, 1),
                    rule: nz,
                },
                (-32768, -32768),
            ),
        ]
    }

    /// `raster`, whose pixel `at` is a pixel of its content, placed with
    /// that pixel at each (x, y) of `spots`, and at offsets ±2^20; and in
    /// a group clipped by itself with the clip at the first spot.
    fn offset_frame(
        size: SurfaceSize,
        raster: RasterId,
        at: (i32, i32),
        spots: &[(i32, i32)],
    ) -> Frame {
        let mut f = Frame::new(size, Color::new(5, 5, 5, 255));
        let colors = [RED, GREEN, BLUE, WHITE];
        for (k, &(x, y)) in spots.iter().enumerate() {
            f.instances
                .push(instance(raster, x - at.0, y - at.1, colors[k % 4], 230, 0));
        }
        for (dx, dy) in [(M, M), (-M, -M), (M, -M), (-M, M)] {
            f.instances.push(instance(raster, dx, dy, RED, 255, 0));
        }
        let (x, y) = spots[0];
        f.groups = vec![group(200, Some((raster, x - at.0, y - at.1)))];
        f.instances
            .push(instance(raster, x - at.0 + 1, y - at.1, WHITE, 255, 1));
        f
    }

    fn offsets() {
        let ends = end_fills();
        let fills: Vec<(String, PreparedFill)> = ends
            .iter()
            .map(|(n, f, _)| (n.clone(), f.clone()))
            .collect();
        let mut r = renderer(Stages::All);
        let mut cpu = CpuRenderer::new();
        let ids = held(&fills, &mut r, &mut cpu);
        let wide = SurfaceSize::new(8192, 24);
        let tall = SurfaceSize::new(24, 8192);
        let spots_wide = [(8190, 3), (2, 9), (-1, 12), (8192, 20), (4096, 16)];
        let spots_tall = [(3, 8190), (9, 2), (12, -1), (20, 8192), (16, 4096)];
        let mut shown = Vec::new();
        for ((name, _, at), (a, b)) in ends.iter().zip(ids) {
            for (size, spots) in [(wide, &spots_wide), (tall, &spots_tall)] {
                for tile in TileSize::ALL {
                    let what =
                        format!("{name}, {}x{}, T{}", size.width, size.height, tile.pixels());
                    shown.push(assert_render(
                        &what,
                        &mut r,
                        &offset_frame(size, a, *at, spots),
                        &mut cpu,
                        &offset_frame(size, b, *at, spots),
                        tile,
                    ));
                }
            }
        }
        assert_most_show("offsets", &shown, 0.5);
    }

    // --------------------------------------------------------- entry points

    fn entry_points() {
        let fills = extreme_fills();
        let mut cpu = CpuRenderer::new();
        let mut r = renderer(Stages::All);
        let ids = held(&fills, &mut r, &mut cpu);
        let mut c = renderer(Stages::Composite);
        let mut cpu2 = CpuRenderer::new();
        let ids_c = held(&fills, &mut c, &mut cpu2);
        let damage = vec![Rect::new(3, 1, 40, 9), Rect::new(50, 20, 64, 32)];
        let mut shown = Vec::new();
        for (((name, _), (a, b)), (ac, bc)) in fills.iter().zip(ids).zip(ids_c) {
            for tile in TileSize::ALL {
                let what = format!("{name}, T{}", tile.pixels());
                // In place, whole damage.
                let frame = extreme_frame(a);
                let token = r
                    .render_in_place(&frame, tile, &frame.damage)
                    .unwrap_or_else(|e| panic!("{what}: in place: {e}"));
                let got = token.pixels();
                let mut want = Target::new(frame.size);
                cpu.render(&extreme_frame(b), tile, &mut want)
                    .expect("cpu render");
                assert!(
                    got.as_slice() == want.as_bytes(),
                    "{what}: in place: pixels differ"
                );
                shown.push(shows_content(&want));
                // A damage of two rectangles.
                let mut f = extreme_frame(a);
                f.damage = damage.clone();
                let mut g = extreme_frame(b);
                g.damage = damage.clone();
                shown.push(assert_render(
                    &format!("{what}, damage"),
                    &mut r,
                    &f,
                    &mut cpu,
                    &g,
                    tile,
                ));
                // Only composite on the GPU.
                shown.push(assert_render(
                    &format!("{what}, composite only"),
                    &mut c,
                    &extreme_frame(ac),
                    &mut cpu2,
                    &extreme_frame(bc),
                    tile,
                ));
            }
        }
        assert_most_show("entry points", &shown, 0.5);
    }
}
