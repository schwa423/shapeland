// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `cpu` on group clips and pass-through groups (R13, R40, R46, R48, P5,
//! P6): SPEC examples 9.7 to 9.9 pixel for pixel, and the properties on
//! small hand-built frames.
//!
//! Every raster here is a set of axis-aligned rectangles whose coverage
//! the SPEC states: 255 or 0 at a pixel no edge enters (R35), and 128 at
//! a pixel whose left or right half is covered (V = −1024, R32, as in
//! examples 9.4 and 9.7).
//!
//! The tests are ignored until `cpu` implements group clips (step c-3).

use spinext_core::{
    Color, FillRule, Frame, Group, GroupClip, Instance, PreparedFill, RasterId, Rect, Renderer,
    Segment, SurfaceSize, Target, TileSize,
};
use spinext_cpu::CpuRenderer;

/// Subpixels per pixel (R2).
const S: i32 = 32;

/// Clockwise rectangles, one subpath each, with corners (x0, y0) and
/// (x1, y1) in subpixels, under NonZero.
fn rects(rs: &[[i32; 4]]) -> PreparedFill {
    let mut segments = Vec::new();
    for &[x0, y0, x1, y1] in rs {
        segments.extend([
            Segment::new(x0, y0, x1, y0),
            Segment::new(x1, y0, x1, y1),
            Segment::new(x1, y1, x0, y1),
            Segment::new(x0, y1, x0, y0),
        ]);
    }
    PreparedFill {
        segments,
        rule: FillRule::NonZero,
    }
}

/// One rectangle, as [`rects`].
fn rect(x0: i32, y0: i32, x1: i32, y1: i32) -> PreparedFill {
    rects(&[[x0, y0, x1, y1]])
}

/// Pixel (0, 0) whole: coverage 255 there and 0 elsewhere (R35).
fn whole_pixel() -> PreparedFill {
    rect(0, 0, S, S)
}

/// The left half of pixel (0, 0): coverage 128 there (V = −1024).
fn left_half() -> PreparedFill {
    rect(0, 0, S / 2, S)
}

/// The right half of pixel (0, 0): coverage 128 there (V = −1024).
fn right_half() -> PreparedFill {
    rect(S / 2, 0, S, S)
}

fn group(parent: u32, opacity: u8, clip: Option<RasterId>) -> Group {
    Group {
        parent,
        opacity,
        clip: clip.map(|raster| GroupClip {
            raster,
            dx: 0,
            dy: 0,
        }),
    }
}

/// An instance of `raster` at offset (dx, dy), opacity 255, with a clip
/// rectangle covering the surface.
fn instance(raster: RasterId, dx: i32, color: [u8; 4], g: u32, size: SurfaceSize) -> Instance {
    let [r, gr, b, a] = color;
    Instance {
        raster,
        dx,
        dy: 0,
        color: Color::new(r, gr, b, a),
        opacity: 255,
        clip: Rect::of_surface(size),
        group: g,
    }
}

fn frame(size: SurfaceSize, background: [u8; 4], groups: Vec<Group>) -> Frame {
    let [r, g, b, a] = background;
    let mut f = Frame::new(size, Color::new(r, g, b, a));
    f.groups = groups;
    f
}

/// Renders `frame` in full with each tile size, requires the three to
/// agree (R45), and returns the pixels in row-major order.
fn render(r: &mut CpuRenderer, frame: &Frame) -> Vec<[u8; 4]> {
    let mut out: Option<Vec<[u8; 4]>> = None;
    for tile in TileSize::ALL {
        let mut target = Target::new(frame.size);
        r.render(frame, tile, &mut target).unwrap();
        let px: Vec<[u8; 4]> = target.as_bytes().as_chunks::<4>().0.to_vec();
        if let Some(first) = &out {
            assert_eq!(&px, first, "{tile:?} differs from T4");
        } else {
            out = Some(px);
        }
    }
    out.expect("TileSize::ALL is not empty")
}

const GREY: [u8; 4] = [200, 200, 200, 255];
const WHITE: [u8; 4] = [255, 255, 255, 255];
const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const HALF_RED: [u8; 4] = [128, 0, 0, 128];
const HALF_BLUE: [u8; 4] = [0, 0, 128, 128];

/// Example 9.7's frame: 3 × 1 on grey, group 1 of opacity `opacity`,
/// clipped (when `clipped`) by a raster of coverage 255, 128 and 0 at
/// pixels 0, 1 and 2, holding A then B over all three pixels.
fn example_9_7(r: &mut CpuRenderer, opacity: u8, clipped: bool) -> Frame {
    let size = SurfaceSize::new(3, 1);
    // Pixel 0 whole and the left half of pixel 1.
    let clip = r.rasterize(&rect(0, 0, S + S / 2, S)).unwrap();
    let all = r.rasterize(&rect(0, 0, 3 * S, S)).unwrap();
    let mut f = frame(size, GREY, vec![group(0, opacity, clipped.then_some(clip))]);
    f.instances = vec![
        instance(all, 0, HALF_RED, 1, size),
        instance(all, 0, HALF_BLUE, 1, size),
    ];
    f
}

#[test]
#[ignore = "c-3"]
fn r48_example_9_7_clipped_group() {
    let mut r = CpuRenderer::new();
    let f = example_9_7(&mut r, 255, true);
    assert_eq!(
        render(&mut r, &f),
        [
            [114, 50, 178, 255],
            [157, 125, 189, 255],
            [200, 200, 200, 255]
        ]
    );
}

#[test]
#[ignore = "c-3"]
fn r48_example_9_7_clipped_group_of_opacity_128() {
    let mut r = CpuRenderer::new();
    let f = example_9_7(&mut r, 128, true);
    assert_eq!(
        render(&mut r, &f),
        [
            [157, 125, 189, 255],
            [178, 162, 194, 255],
            [200, 200, 200, 255]
        ]
    );
}

#[test]
#[ignore = "c-3"]
fn r48_p6_example_9_7_without_clip_is_passed_through() {
    // f = 255 at every pixel, so no pixel is isolated; isolating would
    // give (113, 49, 177, 255).
    let mut r = CpuRenderer::new();
    let f = example_9_7(&mut r, 255, false);
    assert_eq!(render(&mut r, &f), [[114, 50, 178, 255]; 3]);
}

#[test]
#[ignore = "c-3"]
fn r48_example_9_7_without_clip_of_opacity_128() {
    // f = 128 at every pixel: each is example 9.7's pixel 1.
    let mut r = CpuRenderer::new();
    let f = example_9_7(&mut r, 128, false);
    assert_eq!(render(&mut r, &f), [[157, 125, 189, 255]; 3]);
}

/// Example 9.8's frame: one pixel on white, group 1 (opacity 255, clip
/// `clip_1`) holding red, then group 2 inside it (opacity `opacity_2`,
/// clip coverage 128) holding blue.
fn example_9_8(r: &mut CpuRenderer, clip_1: &PreparedFill, opacity_2: u8) -> Frame {
    let size = SurfaceSize::new(1, 1);
    let c1 = r.rasterize(clip_1).unwrap();
    let c2 = r.rasterize(&left_half()).unwrap();
    let whole = r.rasterize(&whole_pixel()).unwrap();
    let mut f = frame(
        size,
        WHITE,
        vec![group(0, 255, Some(c1)), group(1, opacity_2, Some(c2))],
    );
    f.instances = vec![
        instance(whole, 0, RED, 1, size),
        instance(whole, 0, BLUE, 2, size),
    ];
    f
}

#[test]
#[ignore = "c-3"]
fn r48_example_9_8_nested_clips() {
    let mut r = CpuRenderer::new();
    let f = example_9_8(&mut r, &left_half(), 200);
    assert_eq!(render(&mut r, &f), [[205, 127, 177, 255]]);
}

#[test]
#[ignore = "c-3"]
fn r48_example_9_8_outer_clip_covering_the_pixel() {
    // Group 1's clip coverage is 255, so it is passed through; group 2
    // has opacity 255 and f_2 = 128.
    let mut r = CpuRenderer::new();
    let f = example_9_8(&mut r, &whole_pixel(), 255);
    assert_eq!(render(&mut r, &f), [[127, 0, 128, 255]]);
}

#[test]
#[ignore = "c-3"]
fn r48_example_9_9_coverage_at_a_clip_edge() {
    // Three pixels on white; group 1 (opacity 255) is clipped to the left
    // half of each. Red in it covers the same half of pixel 0 (erosion),
    // the opposite half of pixel 1 (leak), and all of pixel 2.
    let size = SurfaceSize::new(3, 1);
    let mut r = CpuRenderer::new();
    let clip = r
        .rasterize(&rects(&[
            [0, 0, S / 2, S],
            [S, 0, S + S / 2, S],
            [2 * S, 0, 2 * S + S / 2, S],
        ]))
        .unwrap();
    let left = r.rasterize(&left_half()).unwrap();
    let right = r.rasterize(&right_half()).unwrap();
    let whole = r.rasterize(&whole_pixel()).unwrap();
    let mut f = frame(size, WHITE, vec![group(0, 255, Some(clip))]);
    f.instances = vec![
        instance(left, 0, RED, 1, size),
        instance(right, 1, RED, 1, size),
        instance(whole, 2, RED, 1, size),
    ];
    assert_eq!(
        render(&mut r, &f),
        [
            [255, 191, 191, 255],
            [255, 191, 191, 255],
            [255, 127, 127, 255]
        ]
    );
}

/// The intersection of two rectangles; empty ones stay empty.
fn intersect(a: Rect, b: Rect) -> Rect {
    Rect::new(
        a.x0.max(b.x0),
        a.y0.max(b.y0),
        a.x1.min(b.x1),
        a.y1.min(b.y1),
    )
}

#[test]
#[ignore = "c-3"]
fn p5_whole_pixel_rectangular_clip_equals_clip_rectangles() {
    // Surface 8 × 6. Group 1 is clipped by the rectangle [1, 5) × [1, 4)
    // in its raster's grid, placed at (1, 1): Q = [2, 6) × [2, 5). It
    // holds overlapping translucent instances with half-pixel edges that
    // cross Q's border, an opaque subgroup (passed through), and a
    // translucent subgroup; root instances lie below and above it.
    let size = SurfaceSize::new(8, 6);
    let q = Rect::new(2, 2, 6, 5);
    let mut r = CpuRenderer::new();
    let clip = r.rasterize(&rect(S, S, 5 * S, 4 * S)).unwrap();
    let all = r.rasterize(&rect(0, 0, 8 * S, 6 * S)).unwrap();
    let a = r.rasterize(&rect(16, 16, 7 * S + 16, 3 * S + 16)).unwrap();
    let b = r
        .rasterize(&rect(S + 16, 48, 4 * S + 16, 5 * S + 16))
        .unwrap();
    let c = r.rasterize(&rect(3 * S, 0, 3 * S + 16, 6 * S)).unwrap();
    for opacity in [255, 128, 0] {
        let mut clipped = frame(
            size,
            GREY,
            vec![
                group(0, opacity, None),
                group(1, 255, None),
                group(1, 100, None),
            ],
        );
        clipped.groups[0].clip = Some(GroupClip {
            raster: clip,
            dx: 1,
            dy: 1,
        });
        clipped.instances = vec![
            instance(c, 0, [0, 60, 0, 90], 0, size),
            instance(all, 0, [0, 90, 0, 180], 1, size),
            instance(a, 0, HALF_RED, 1, size),
            instance(b, 0, HALF_BLUE, 2, size),
            instance(a, 1, [40, 40, 0, 100], 2, size),
            instance(c, -1, [0, 0, 200, 200], 3, size),
            instance(b, 2, HALF_RED, 1, size),
            instance(a, 0, [10, 20, 30, 40], 0, size),
        ];
        // One instance in the group already has a narrower clip
        // rectangle that crosses Q's border.
        clipped.instances[4].clip = Rect::new(0, 0, 4, 6);
        let mut rects_only = clipped.clone();
        rects_only.groups[0].clip = None;
        for k in &mut rects_only.instances {
            if k.group != 0 {
                k.clip = intersect(k.clip, q);
            }
        }
        assert_eq!(
            render(&mut r, &clipped),
            render(&mut r, &rects_only),
            "opacity {opacity}"
        );
    }
}

/// The frame with group `g` removed: its instances and subgroups belong
/// to its parent, and later groups are renumbered down by one (P6).
fn remove_group(f: &Frame, g: u32) -> Frame {
    let p = f.groups[g as usize - 1].parent;
    let renumber = |n: u32| match n.cmp(&g) {
        std::cmp::Ordering::Less => n,
        std::cmp::Ordering::Equal => p,
        std::cmp::Ordering::Greater => n - 1,
    };
    let mut out = f.clone();
    out.groups.remove(g as usize - 1);
    for h in &mut out.groups {
        h.parent = renumber(h.parent);
    }
    for k in &mut out.instances {
        k.group = renumber(k.group);
    }
    out
}

#[test]
#[ignore = "c-3"]
fn p6_opaque_group_without_clip_is_no_group() {
    // Group 2 (opacity 255) sits inside isolated group 1 and around
    // isolated group 3; group 4 (opacity 255) is at the top level around
    // isolated group 5. Translucent instances overlap inside each, and
    // the levels they composite onto already hold translucent colour, so
    // isolating an opaque group would change bytes.
    let size = SurfaceSize::new(4, 2);
    let mut r = CpuRenderer::new();
    let all = r.rasterize(&rect(0, 0, 4 * S, 2 * S)).unwrap();
    let left = r.rasterize(&rect(0, 0, 2 * S + 16, 2 * S)).unwrap();
    let right = r.rasterize(&rect(S + 16, 0, 4 * S, S + 16)).unwrap();
    let mut f = frame(
        size,
        GREY,
        vec![
            group(0, 128, None),
            group(1, 255, None),
            group(2, 100, None),
            group(0, 255, None),
            group(4, 77, None),
        ],
    );
    f.instances = vec![
        instance(all, 0, [0, 100, 0, 150], 1, size),
        instance(left, 0, HALF_RED, 2, size),
        instance(right, 0, HALF_BLUE, 2, size),
        instance(all, 0, [60, 0, 60, 120], 3, size),
        instance(left, 1, [0, 70, 70, 140], 2, size),
        instance(right, -1, HALF_RED, 1, size),
        instance(all, 0, [30, 30, 0, 60], 0, size),
        instance(left, 0, HALF_BLUE, 4, size),
        instance(right, 0, HALF_RED, 4, size),
        instance(all, 0, [0, 90, 90, 180], 5, size),
        instance(left, 2, [100, 0, 0, 130], 4, size),
    ];
    let full = render(&mut r, &f);
    let without_4 = remove_group(&f, 4);
    let without_2 = remove_group(&f, 2);
    let without_both = remove_group(&without_4, 2);
    // Group 4, group 2, and both removed.
    let removed = [without_4, without_2, without_both].map(|g| render(&mut r, &g));
    assert_eq!(removed, [full.clone(), full.clone(), full]);
}

#[test]
#[ignore = "c-3"]
fn r46_clip_raster_also_used_by_an_instance() {
    // Example 9.7's clip raster, also drawn by an instance inside the
    // clipped group and by one at the root, gives the bytes that an
    // equal raster made separately gives.
    let size = SurfaceSize::new(3, 1);
    let mut r = CpuRenderer::new();
    let shape = rect(0, 0, S + S / 2, S);
    let shared = r.rasterize(&shape).unwrap();
    let separate = r.rasterize(&shape).unwrap();
    let all = r.rasterize(&rect(0, 0, 3 * S, S)).unwrap();
    for opacity in [255, 128] {
        let build = |clip: RasterId, drawn: RasterId| {
            let mut f = frame(size, GREY, vec![group(0, opacity, Some(clip))]);
            f.instances = vec![
                instance(drawn, 1, HALF_BLUE, 0, size),
                instance(all, 0, HALF_RED, 1, size),
                instance(drawn, 0, HALF_BLUE, 1, size),
                instance(drawn, 1, [0, 50, 0, 100], 1, size),
            ];
            f
        };
        let reference = render(&mut r, &build(shared, separate));
        assert_eq!(
            render(&mut r, &build(shared, shared)),
            reference,
            "{opacity}"
        );
        assert_eq!(
            render(&mut r, &build(separate, shared)),
            reference,
            "{opacity}"
        );
    }
}
