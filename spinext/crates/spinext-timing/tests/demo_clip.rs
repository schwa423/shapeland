// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The demo's third step (design/013, "Clipping oversized fills", "With
//! anchoring and culling", "Scenes and files outside git", Testing plan's
//! clipper and files bullets), macOS only. Expected values are worked by
//! hand from the design, never read back from the function under test.
//!
//! The clipper, on small hand-written paths under views R17 accepts (so
//! that the unclipped fill exists), with G set around a small view as if
//! the fill were oversized: G = the 64 × 48 view grown by half its width
//! and height on each side, (−32, −24) to (96, 72), O its centre (32,
//! 24); in subpixels relative to O, (−2048, −1536) to (2048, 1536).
//!
//! - the R18 to R20 copy equals `prepare`'s segments bit for bit;
//! - the clipped fill, placed at O, draws every pixel at least one pixel
//!   inside G (the view among them) as the unclipped fill placed at d
//!   draws it, through `cpu`, NonZero and EvenOdd, for polygons and
//!   cubics crossing each of G's edges, a path crossing a corner region
//!   diagonally, a path winding twice, a subpath wholly outside, a path
//!   enclosing the view, self-intersecting and oppositely wound subpaths,
//!   a curve replaced by its chord;
//! - every vertex the clipper adds is on G's border; a polygon enclosing
//!   G becomes G's border wound as it was;
//! - a segment only touching G is not kept, so step 4 never shortens it;
//! - a long kept segment shortened by step 4: its new end the nearest
//!   lattice point to where it leaves R7's box; at most 4 coverage levels
//!   off on the pixels it crosses, none elsewhere, none at all when the
//!   new end is exact;
//! - the seeded generator's fills (`spinext-testkit`'s `generate::fill`)
//!   under random views, the same equality (10^4 by default;
//!   `SPINEXT_DM23_FILLS` sets another count).
//!
//! Then culling on synthetic boxes, G made again exactly when the view
//! comes within a pixel of its edge, the oversized threshold (2^14 px),
//! invalid fills giving errors and no panic, and Paris's table entry
//! with a missing and an altered temporary file.

#![cfg(target_os = "macos")]

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

use spinext_core::{
    Color, Fill, FillRule, Frame, Instance, Path, Point, PreparedFill, Rect, Renderer, SurfaceSize,
    Target, TileSize, Transform, prepare,
};
use spinext_cpu::CpuRenderer;
use spinext_testkit::generate;
use spinext_testkit::rng::Rng;
use spinext_timing::demo::clip::{
    Region, clip_fill, copy_matches_prepare, is_oversized, prepare_copy, transformed_box,
};
use spinext_timing::demo::frame::{RasterCache, build_frame, build_frame_guarded, load_scene};
use spinext_timing::demo::scenes::{Home, PARIS, read_checked};
use spinext_timing::demo::view::{Guard, View};

/// G, device px.
const G: [i64; 4] = [-32, -24, 96, 72];
/// O, device px.
const O: [i64; 2] = [32, 24];
/// G in subpixels relative to O.
const GS: [i64; 4] = [-2048, -1536, 2048, 1536];
/// R7's vertex range, subpixels.
const RANGE: i64 = 1 << 20;

/// A command of a path written in device pixels.
#[derive(Clone, Copy, Debug)]
enum Cmd {
    M(f64, f64),
    L(f64, f64),
    Q(f64, f64, f64, f64),
    C(f64, f64, f64, f64, f64, f64),
    Z,
}
use Cmd::{C, L, M, Q, Z};

/// A view's L, its shift (L⁻¹·f, path units) and the placement d.
#[derive(Clone, Copy, Debug)]
struct Setup {
    name: &'static str,
    l: [[f64; 2]; 2],
    shift: [f64; 2],
    d: [i64; 2],
}

/// z·R_θ·H_s, worked here.
fn lmat(z: f64, deg: f64, s: f64) -> [[f64; 2]; 2] {
    let (sn, c) = deg.to_radians().sin_cos();
    [[z * c, z * c * s - z * sn], [z * sn, z * sn * s + z * c]]
}

fn setups() -> Vec<Setup> {
    vec![
        Setup {
            name: "identity",
            l: lmat(1.0, 0.0, 0.0),
            shift: [0.0, 0.0],
            d: [0, 0],
        },
        Setup {
            name: "zoom 1.7 rotation 30",
            l: lmat(1.7, 30.0, 0.0),
            shift: [0.13, -0.29],
            d: [5, 3],
        },
        Setup {
            name: "shear 0.4",
            l: lmat(1.3, -20.0, 0.4),
            shift: [-0.31, 0.07],
            d: [10, -7],
        },
        Setup {
            name: "d far from O",
            l: lmat(0.9, 75.0, -0.2),
            shift: [0.25, 0.5],
            d: [-300, 211],
        },
    ]
}

/// The path of `cmds` (device px) in path units for `s`: p ↦ L⁻¹·(p −
/// d) − shift, so that L·(p' + shift) + d = p.
fn path_for(cmds: &[Cmd], s: &Setup) -> Path {
    let l = s.l;
    let det = l[0][0] * l[1][1] - l[0][1] * l[1][0];
    let to = |x: f64, y: f64| {
        let (u, v) = (x - s.d[0] as f64, y - s.d[1] as f64);
        Point::new(
            (l[1][1] * u - l[0][1] * v) / det - s.shift[0],
            (-l[1][0] * u + l[0][0] * v) / det - s.shift[1],
        )
    };
    let mut p = Path::new();
    for c in cmds {
        match *c {
            M(x, y) => {
                let q = to(x, y);
                p.move_to(q.x, q.y);
            }
            L(x, y) => {
                let q = to(x, y);
                p.line_to(q.x, q.y);
            }
            Q(a, b, x, y) => {
                p.quad_to(to(a, b), to(x, y));
            }
            C(a, b, c2, d2, x, y) => {
                p.cubic_to(to(a, b), to(c2, d2), to(x, y));
            }
            Z => {
                p.close();
            }
        }
    }
    p
}

/// The path with every point moved by `shift`.
fn shifted(path: &Path, shift: [f64; 2]) -> Path {
    spinext_testkit::scene::map_points(path, |q| Point::new(q.x + shift[0], q.y + shift[1]))
}

fn transform(l: [[f64; 2]; 2]) -> Transform {
    Transform::new(l[0][0], l[0][1], l[1][0], l[1][1])
}

/// The unclipped fill as specified: `prepare` on the shifted path with M
/// = L.
fn unclipped(path: &Path, rule: FillRule, l: [[f64; 2]; 2], shift: [f64; 2]) -> PreparedFill {
    prepare(&Fill {
        path: shifted(path, shift),
        rule,
        transform: transform(l),
    })
    .expect("R17 accepts the unclipped fill")
}

/// The pixels of `fill` placed at `at` (device px), opaque white on
/// transparent through `cpu`, on the target `t` (x0, y0, x1, y1 device
/// px): each byte is the coverage.
fn draw(fill: &PreparedFill, at: [i64; 2], t: [i64; 4]) -> Vec<u8> {
    let size = SurfaceSize::new((t[2] - t[0]) as u32, (t[3] - t[1]) as u32);
    let mut r = CpuRenderer::new();
    let id = r.rasterize_all(std::slice::from_ref(fill)).unwrap()[0];
    let frame = Frame {
        size,
        background: Color::TRANSPARENT,
        instances: vec![Instance {
            raster: id,
            dx: (at[0] - t[0]) as i32,
            dy: (at[1] - t[1]) as i32,
            color: Color::WHITE,
            opacity: 255,
            clip: Rect::of_surface(size),
            group: 0,
        }],
        groups: vec![],
        damage: vec![Rect::of_surface(size)],
        paints: Vec::new(),
    };
    let mut target = Target::new(size);
    r.render(&frame, TileSize::T16, &mut target).unwrap();
    r.release(id).unwrap();
    target.into_bytes()
}

/// The pixels at least one pixel inside `g`: `g` shrunk by one.
fn inner(g: [i64; 4]) -> [i64; 4] {
    [g[0] + 1, g[1] + 1, g[2] - 1, g[3] - 1]
}

/// The vertices of `fill`'s segments, moved by `by` subpixels.
fn vertices(fill: &PreparedFill, by: [i64; 2]) -> BTreeSet<[i64; 2]> {
    fill.segments
        .iter()
        .flat_map(|s| {
            [
                [i64::from(s.x0) + by[0], i64::from(s.y0) + by[1]],
                [i64::from(s.x1) + by[0], i64::from(s.y1) + by[1]],
            ]
        })
        .collect()
}

fn on_border(v: [i64; 2], g: [i64; 4]) -> bool {
    let within = g[0] <= v[0] && v[0] <= g[2] && g[1] <= v[1] && v[1] <= g[3];
    within && (v[0] == g[0] || v[0] == g[2] || v[1] == g[1] || v[1] == g[3])
}

/// How many pixels differ, and the first.
fn diff(a: &[u8], b: &[u8], w: i64, t: [i64; 4]) -> Option<(usize, [i64; 2])> {
    let n = a.chunks(4).zip(b.chunks(4)).filter(|(p, q)| p != q).count();
    (n > 0).then(|| {
        let i = (a.iter().zip(b).position(|(p, q)| p != q).unwrap() / 4) as i64;
        (n, [t[0] + i % w, t[1] + i / w])
    })
}

/// Clips `path` (path units) for `s` against G and checks: no segment
/// shortened; the clipped fill at O draws G's inner pixels as the
/// unclipped fill at d; every vertex of the clipped fill is one of the
/// unclipped fill's (moved to O) or on G's border. Returns the clipped
/// fill and whether the unclipped one drew anything there.
fn check(name: &str, path: &Path, rule: FillRule, s: &Setup) -> (PreparedFill, bool) {
    let what = format!("{name}, {}, {rule:?}", s.name);
    let u = unclipped(path, rule, s.l, s.shift);
    let c = clip_fill(
        path,
        rule,
        s.l,
        s.shift,
        &Region {
            guard: G,
            origin: O,
            offset: s.d,
        },
    )
    .unwrap_or_else(|e| panic!("{what}: {e}"));
    assert_eq!(c.shortened, 0, "{what}");
    let t = inner(G);
    let want = draw(&u, s.d, t);
    let got = draw(&c.fill, O, t);
    if let Some((n, at)) = diff(&got, &want, t[2] - t[0], t) {
        panic!("{what}: the clipped fill differs at {n} pixels, first {at:?}");
    }
    let moved = [32 * (s.d[0] - O[0]), 32 * (s.d[1] - O[1])];
    let original = vertices(&u, moved);
    for v in vertices(&c.fill, [0, 0]) {
        assert!(
            original.contains(&v) || on_border(v, GS),
            "{what}: vertex {v:?} is neither the fill's nor on G's border"
        );
    }
    (c.fill, want.iter().any(|&b| b != 0))
}

/// The hand-written paths, device px; G is (−32, −24) to (96, 72), the
/// view (0, 0) to (64, 48).
fn paths() -> Vec<(&'static str, Vec<Cmd>)> {
    vec![
        (
            "polygon across the left edge",
            vec![
                M(-60.0, 10.0),
                L(20.0, 12.0),
                L(25.0, 30.0),
                L(-55.0, 35.0),
                Z,
            ],
        ),
        (
            "polygon across the right edge",
            vec![
                M(40.0, 5.0),
                L(130.0, 8.0),
                L(120.0, 40.0),
                L(45.0, 38.0),
                Z,
            ],
        ),
        (
            "polygon across the top edge",
            vec![
                M(10.0, -60.0),
                L(30.0, -55.0),
                L(40.0, 20.0),
                L(12.0, 25.0),
                Z,
            ],
        ),
        (
            "polygon across the bottom edge",
            vec![
                M(10.0, 20.0),
                L(40.0, 22.0),
                L(38.0, 110.0),
                L(8.0, 100.0),
                Z,
            ],
        ),
        (
            "cubic across all four edges",
            vec![
                M(-80.0, 20.0),
                C(-20.0, -90.0, 160.0, -70.0, 150.0, 30.0),
                C(140.0, 130.0, -50.0, 140.0, -80.0, 20.0),
                Z,
            ],
        ),
        (
            "a cubic across each edge",
            vec![
                M(20.0, 10.0),
                C(-90.0, 0.0, -90.0, 40.0, 20.0, 40.0),
                Z,
                M(44.0, 10.0),
                C(150.0, 0.0, 150.0, 40.0, 44.0, 40.0),
                Z,
                M(20.0, 20.0),
                C(10.0, -90.0, 50.0, -90.0, 44.0, 20.0),
                Z,
                M(20.0, 30.0),
                C(10.0, 140.0, 50.0, 140.0, 44.0, 30.0),
                Z,
            ],
        ),
        (
            "quadratics across edges",
            vec![
                M(-50.0, 0.0),
                Q(30.0, -90.0, 110.0, 10.0),
                Q(30.0, 150.0, -50.0, 0.0),
                Z,
            ],
        ),
        (
            "edges across the corner regions diagonally",
            vec![
                M(-60.0, 0.0),
                L(0.0, -60.0),
                L(40.0, 40.0),
                Z,
                M(150.0, 40.0),
                L(60.0, 110.0),
                L(20.0, 20.0),
                Z,
                M(-70.0, 50.0),
                L(-10.0, 110.0),
                L(30.0, 30.0),
                Z,
                M(70.0, -70.0),
                L(130.0, -10.0),
                L(50.0, 30.0),
                Z,
            ],
        ),
        (
            "a thin band through two corner regions",
            vec![
                M(-200.0, -160.0),
                L(-190.0, -170.0),
                L(310.0, 230.0),
                L(300.0, 240.0),
                Z,
            ],
        ),
        (
            "winding twice",
            vec![
                M(10.0, -50.0),
                L(120.0, -50.0),
                L(120.0, 30.0),
                L(10.0, 30.0),
                L(10.0, -50.0),
                L(120.0, -50.0),
                L(120.0, 30.0),
                L(10.0, 30.0),
                Z,
            ],
        ),
        (
            "enclosing G twice",
            vec![
                M(-100.0, -90.0),
                L(200.0, -90.0),
                L(200.0, 150.0),
                L(-100.0, 150.0),
                L(-100.0, -90.0),
                L(200.0, -90.0),
                L(200.0, 150.0),
                L(-100.0, 150.0),
                Z,
            ],
        ),
        (
            "a subpath wholly outside",
            vec![
                M(10.0, 10.0),
                L(50.0, 12.0),
                L(30.0, 40.0),
                Z,
                M(200.0, 200.0),
                L(260.0, 210.0),
                L(230.0, 260.0),
                Z,
                M(-300.0, -10.0),
                L(-250.0, 0.0),
                L(-280.0, 60.0),
                Z,
            ],
        ),
        (
            "enclosing the view",
            vec![
                M(-1000.0, -1000.0),
                L(1000.0, -1000.0),
                L(1000.0, 1000.0),
                L(-1000.0, 1000.0),
                Z,
            ],
        ),
        (
            "enclosing the view, reversed, with a curve",
            vec![
                M(-400.0, -300.0),
                L(-400.0, 400.0),
                C(0.0, 600.0, 300.0, 600.0, 500.0, 400.0),
                L(500.0, -300.0),
                Z,
            ],
        ),
        (
            "a self-intersecting star",
            vec![
                M(32.0, -126.0),
                L(120.2, 145.4),
                L(-110.7, -22.4),
                L(174.7, -22.4),
                L(-56.2, 145.4),
                Z,
            ],
        ),
        (
            "oppositely wound subpaths",
            vec![
                M(-60.0, -50.0),
                L(130.0, -50.0),
                L(130.0, 100.0),
                L(-60.0, 100.0),
                Z,
                M(0.0, 0.0),
                L(0.0, 40.0),
                L(60.0, 40.0),
                L(60.0, 0.0),
                Z,
                M(-45.0, 15.0),
                L(-45.0, 30.0),
                L(110.0, 30.0),
                L(110.0, 15.0),
                Z,
            ],
        ),
        (
            "a curve outside replaced by its chord",
            vec![
                M(-40.0, 10.0),
                C(-300.0, -200.0, -300.0, 250.0, -40.0, 40.0),
                L(30.0, 40.0),
                L(30.0, 10.0),
                Z,
            ],
        ),
        (
            "an open subpath",
            vec![M(-50.0, -10.0), L(70.0, 20.0), L(20.0, 90.0)],
        ),
    ]
}

/// The copy of R18 to R20 equals `prepare` segment for segment, bit for
/// bit, on every hand-written path under every view (as `prepare` takes
/// the fill: M = L, the path shifted), and on points at R20's ties.
#[test]
fn the_copy_equals_prepare() {
    let mut fills: Vec<(String, Fill)> = Vec::new();
    for s in setups() {
        for (name, cmds) in paths() {
            for rule in [FillRule::NonZero, FillRule::EvenOdd] {
                fills.push((
                    format!("{name}, {}", s.name),
                    Fill {
                        path: shifted(&path_for(&cmds, &s), s.shift),
                        rule,
                        transform: transform(s.l),
                    },
                ));
            }
        }
    }
    // Ties: ±1/64 px is ±0.5 subpixel, rounded toward +∞ (R20).
    let mut ties = Path::new();
    ties.move_to(0.015625, -0.015625)
        .line_to(10.046875, -0.046875)
        .line_to(-3.015625, 7.984375)
        .close();
    fills.push((
        "ties".into(),
        Fill {
            path: ties,
            rule: FillRule::NonZero,
            transform: Transform::IDENTITY,
        },
    ));
    for (name, fill) in &fills {
        let want = prepare(fill).unwrap();
        let got = prepare_copy(fill).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(got.rule, want.rule, "{name}");
        assert_eq!(got.segments, want.segments, "{name}");
        assert_eq!(copy_matches_prepare(fill), Ok(()), "{name}");
    }
    // By hand: the ties' first vertex (0.5, −0.5) subpixels rounds to (1,
    // 0); (10.046875, −0.046875) px is (321.5, −1.5), so (322, −1).
    let p = prepare_copy(&fills.last().unwrap().1).unwrap();
    assert_eq!(
        (
            p.segments[0].x0,
            p.segments[0].y0,
            p.segments[0].x1,
            p.segments[0].y1
        ),
        (1, 0, 322, -1)
    );
}

/// Every hand-written path under every view, NonZero and EvenOdd: the
/// clipped fill draws G's inner pixels as the unclipped fill, and adds
/// vertices only on G's border.
#[test]
fn clipped_frames_equal_unclipped() {
    let mut drew = 0;
    let mut total = 0;
    for s in setups() {
        for (name, cmds) in paths() {
            let path = path_for(&cmds, &s);
            for rule in [FillRule::NonZero, FillRule::EvenOdd] {
                let (_, any) = check(name, &path, rule, &s);
                drew += usize::from(any);
                total += 1;
            }
        }
    }
    assert!(drew * 10 >= total * 9, "{drew} of {total} drew in the view");
}

/// Shoelace area of segments, subpixels²: positive for a loop clockwise
/// on the screen (y down).
fn area2(fill: &PreparedFill) -> i128 {
    fill.segments
        .iter()
        .map(|s| i128::from(s.x0) * i128::from(s.y1) - i128::from(s.x1) * i128::from(s.y0))
        .sum()
}

/// A polygon enclosing G becomes G's border, wound as it was: every
/// vertex a corner of G and the area G's, of the polygon's sign; a
/// triangle wholly in a corner region becomes nothing; a triangle
/// outside wrapping around a corner encloses no point of G.
#[test]
fn projections_by_hand() {
    let id = &setups()[0];
    let corners: BTreeSet<[i64; 2]> = [
        [GS[0], GS[1]],
        [GS[2], GS[1]],
        [GS[2], GS[3]],
        [GS[0], GS[3]],
    ]
    .into();
    let g_area2 = 2 * i128::from(GS[2] - GS[0]) * i128::from(GS[3] - GS[1]);
    for (cmds, sign) in [
        (
            vec![
                M(-1000.0, -1000.0),
                L(1000.0, -1000.0),
                L(1000.0, 1000.0),
                L(-1000.0, 1000.0),
                Z,
            ],
            1,
        ),
        (
            vec![
                M(-1000.0, -1000.0),
                L(-1000.0, 1000.0),
                L(1000.0, 1000.0),
                L(1000.0, -1000.0),
                Z,
            ],
            -1,
        ),
    ] {
        for rule in [FillRule::NonZero, FillRule::EvenOdd] {
            let (c, _) = check("enclosing", &path_for(&cmds, id), rule, id);
            assert_eq!(vertices(&c, [0, 0]), corners);
            assert_eq!(area2(&c), sign * g_area2);
        }
    }
    // Wholly in the top-left corner region: every point projects to the
    // corner.
    let tri = vec![M(-100.0, -100.0), L(-50.0, -90.0), L(-90.0, -40.0), Z];
    let (c, any) = check("corner", &path_for(&tri, id), FillRule::NonZero, id);
    assert!(c.segments.is_empty(), "{:?}", c.segments);
    assert!(!any);
    // Around the corner, outside G: the projection runs along the border
    // and back, enclosing nothing.
    let wrap = vec![
        M(-100.0, 0.0),
        L(-60.0, -60.0),
        L(0.0, -100.0),
        L(-40.0, -40.0),
        Z,
    ];
    let (c, any) = check(
        "around the corner",
        &path_for(&wrap, id),
        FillRule::NonZero,
        id,
    );
    assert_eq!(area2(&c), 0);
    assert!(!any);
    assert!(vertices(&c, [0, 0]).iter().all(|&v| on_border(v, GS)));
}

/// A polygon of vertices given in subpixels relative to O, for d with
/// d − O = `rel` px, L the identity: path units are px relative to d.
fn subpixel_polygon(vs: &[[i64; 2]], rel: [i64; 2]) -> Path {
    let mut p = Path::new();
    for (i, v) in vs.iter().enumerate() {
        let x = (v[0] - 32 * rel[0]) as f64 / 32.0;
        let y = (v[1] - 32 * rel[1]) as f64 / 32.0;
        if i == 0 {
            p.move_to(x, y);
        } else {
            p.line_to(x, y);
        }
    }
    p.close();
    p
}

/// Segments that only touch G (along an edge's line, or through a corner
/// alone), with ends far beyond R7's range around O, are not kept
/// (design: kept is "meets G's open interior"), so step 4 shortens none
/// of them; the fills draw nothing in G either way.
#[test]
fn touching_segments_are_not_kept() {
    // Along G's top edge line y = −1536, from far left to past the right
    // edge; d − O = (−10000, 0) px.
    let rel = [-10_000, 0];
    let along = [[-1_300_000, -1536], [3000, -1536], [3000, -5000]];
    // Through G's top-left corner (−2048, −1536) alone, direction (1, −1);
    // d − O = (−10000, 10000) px.
    let rel2 = [-10_000, 10_000];
    let corner = [[-1_298_048, 1_294_464], [952, -4536], [-500_000, -4536]];
    for (name, vs, rel) in [
        ("along an edge", &along, rel),
        ("through a corner", &corner, rel2),
    ] {
        let s = Setup {
            name,
            l: lmat(1.0, 0.0, 0.0),
            shift: [0.0, 0.0],
            d: [O[0] + rel[0], O[1] + rel[1]],
        };
        let path = subpixel_polygon(vs, rel);
        for rule in [FillRule::NonZero, FillRule::EvenOdd] {
            let (c, any) = check(name, &path, rule, &s);
            assert!(!any, "{name}");
            for v in vertices(&c, [0, 0]) {
                assert!(on_border(v, GS), "{name}: {v:?}");
            }
        }
    }
}

/// Whether the line through `a` and `b` (device px) passes through the
/// pixel square at (x, y).
fn crosses(a: [f64; 2], b: [f64; 2], x: f64, y: f64) -> bool {
    let side = |px: f64, py: f64| (b[0] - a[0]) * (py - a[1]) - (b[1] - a[1]) * (px - a[0]);
    let s = [
        side(x, y),
        side(x + 1.0, y),
        side(x, y + 1.0),
        side(x + 1.0, y + 1.0),
    ];
    s.iter().any(|&v| v >= 0.0) && s.iter().any(|&v| v <= 0.0)
}

/// The new ends of the clipped fill's segments on R7's box edge x =
/// −2^20.
fn ends_on_left_of_range(fill: &PreparedFill) -> BTreeSet<[i64; 2]> {
    vertices(fill, [0, 0])
        .into_iter()
        .filter(|v| v[0] == -RANGE)
        .collect()
}

/// Step 4 (Q8), a triangle A, B, C with A some 40,600 px left of O (d −
/// O = (−10000, 0) px keeps the unclipped fill within R17) and B, C in G:
/// both kept segments at A are shortened to x = −2^20 subpixels.
///
/// A = (−1300000, −8998), B = (2000, 500), C = (1500, 1300) subpixels
/// relative to O. A → B leaves the box at t = 251424/1302000, y = −8998 +
/// t·9498 = −7163.879..., rounded to −7164; C → A at y = −7008.630...,
/// rounded to −7009. The frames differ by at most 4 levels on pixels the
/// two lines cross, by none elsewhere.
#[test]
fn long_kept_segments_are_shortened() {
    let rel = [-10_000, 0];
    let s = Setup {
        name: "far",
        l: lmat(1.0, 0.0, 0.0),
        shift: [0.0, 0.0],
        d: [O[0] + rel[0], O[1] + rel[1]],
    };
    let a = [-1_300_000, -8998];
    let b = [2000, 500];
    let c = [1500, 1300];
    let path = subpixel_polygon(&[a, b, c], rel);
    let px = |v: [i64; 2]| {
        [
            O[0] as f64 + v[0] as f64 / 32.0,
            O[1] as f64 + v[1] as f64 / 32.0,
        ]
    };
    for rule in [FillRule::NonZero, FillRule::EvenOdd] {
        let u = unclipped(&path, rule, s.l, s.shift);
        let got = clip_fill(
            &path,
            rule,
            s.l,
            s.shift,
            &Region {
                guard: G,
                origin: O,
                offset: s.d,
            },
        )
        .unwrap();
        assert_eq!(got.shortened, 2, "{rule:?}");
        assert_eq!(
            ends_on_left_of_range(&got.fill),
            [[-RANGE, -7164], [-RANGE, -7009]].into(),
            "{rule:?}"
        );
        for v in vertices(&got.fill, [0, 0]) {
            assert!(v[0].abs() <= RANGE && v[1].abs() <= RANGE, "{v:?}");
        }
        let t = inner(G);
        let want = draw(&u, s.d, t);
        let have = draw(&got.fill, O, t);
        assert!(want.iter().filter(|&&v| v != 0).count() > 100, "{rule:?}");
        let w = t[2] - t[0];
        for (i, (p, q)) in have.chunks(4).zip(want.chunks(4)).enumerate() {
            let (x, y) = ((t[0] + i as i64 % w) as f64, (t[1] + i as i64 / w) as f64);
            let on_line = crosses(px(a), px(b), x, y) || crosses(px(c), px(a), x, y);
            for k in 0..4 {
                let dv = (i32::from(p[k]) - i32::from(q[k])).abs();
                if on_line {
                    assert!(dv <= 4, "{rule:?}: {dv} levels at ({x}, {y})");
                } else {
                    assert_eq!(dv, 0, "{rule:?}: off the lines at ({x}, {y})");
                }
            }
        }
    }
}

/// Step 4 with new ends at lattice points: A = (−1298576, −8750), B =
/// (1424, 350), C = (1424, −950) subpixels relative to O; A → B passes
/// through (−2^20, −7000) (direction (1000, 7)), C → A through (−2^20,
/// −7250) (direction (1000, 6)). Both are shortened to those points
/// exactly, and the frames are equal on every inner pixel of G.
#[test]
fn lattice_shortening_changes_nothing() {
    let rel = [-10_000, 0];
    let d = [O[0] + rel[0], O[1] + rel[1]];
    let path = subpixel_polygon(&[[-1_298_576, -8750], [1424, 350], [1424, -950]], rel);
    for rule in [FillRule::NonZero, FillRule::EvenOdd] {
        let l = lmat(1.0, 0.0, 0.0);
        let u = unclipped(&path, rule, l, [0.0, 0.0]);
        let got = clip_fill(
            &path,
            rule,
            l,
            [0.0, 0.0],
            &Region {
                guard: G,
                origin: O,
                offset: d,
            },
        )
        .unwrap();
        assert_eq!(got.shortened, 2);
        assert_eq!(
            ends_on_left_of_range(&got.fill),
            [[-RANGE, -7250], [-RANGE, -7000]].into()
        );
        let t = inner(G);
        let want = draw(&u, d, t);
        assert!(want.iter().filter(|&&v| v != 0).count() > 100);
        let have = draw(&got.fill, O, t);
        if let Some((n, at)) = diff(&have, &want, t[2] - t[0], t) {
            panic!("{rule:?}: differs at {n} pixels, first {at:?}");
        }
    }
}

/// The number of fills of the generated run: `SPINEXT_DM23_FILLS`, else
/// 10^4.
fn generated_count() -> usize {
    std::env::var("SPINEXT_DM23_FILLS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(10_000)
}

/// The seeded generator's fills (`generate::fill`, its own transform as
/// L) under random views: a view of random size, G around it (grown by
/// half its width and height, rounded up, on each side), O G's centre, a
/// random placement d and phase shift. Wherever R17 accepts the
/// unclipped fill, the clipped one draws G's inner pixels as it does.
#[test]
fn generated_clipped_equals_unclipped() {
    let n = generated_count();
    let start = std::time::Instant::now();
    let mut rng = Rng::new(0xd23c_11e9);
    let gen_size = SurfaceSize::new(192, 144);
    let (mut compared, mut cut, mut drew) = (0usize, 0usize, 0usize);
    for i in 0..n {
        let fill = generate::fill(&mut rng, gen_size);
        let w = rng.range(8, 80);
        let h = rng.range(8, 60);
        let (gx, gy) = ((w + 1) / 2, (h + 1) / 2);
        let g = [-gx, -gy, w + gx, h + gy];
        let o = [(g[0] + g[2]).div_euclid(2), (g[1] + g[3]).div_euclid(2)];
        let d = [rng.range(-130, 10), rng.range(-100, 10)];
        let shift = [rng.uniform(-0.5, 0.5), rng.uniform(-0.5, 0.5)];
        let t = fill.transform;
        let l = [[t.m00, t.m01], [t.m10, t.m11]];
        let Ok(u) = prepare(&Fill {
            path: shifted(&fill.path, shift),
            rule: fill.rule,
            transform: t,
        }) else {
            continue;
        };
        let c = clip_fill(
            &fill.path,
            fill.rule,
            l,
            shift,
            &Region {
                guard: g,
                origin: o,
                offset: d,
            },
        )
        .unwrap_or_else(|e| panic!("fill {i}: {e}"));
        assert_eq!(c.shortened, 0, "fill {i}");
        let tr = inner(g);
        let want = draw(&u, d, tr);
        let got = draw(&c.fill, o, tr);
        if let Some((k, at)) = diff(&got, &want, tr[2] - tr[0], tr) {
            panic!("fill {i}: the clipped fill differs at {k} pixels, first {at:?}");
        }
        let gs = [
            32 * (g[0] - o[0]),
            32 * (g[1] - o[1]),
            32 * (g[2] - o[0]),
            32 * (g[3] - o[1]),
        ];
        let original = vertices(&u, [32 * (d[0] - o[0]), 32 * (d[1] - o[1])]);
        let clipped = vertices(&c.fill, [0, 0]);
        for v in &clipped {
            assert!(
                original.contains(v) || on_border(*v, gs),
                "fill {i}: vertex {v:?} neither the fill's nor on G's border"
            );
        }
        compared += 1;
        cut += usize::from(!clipped.is_subset(&original));
        drew += usize::from(want.iter().any(|&b| b != 0));
    }
    eprintln!(
        "generated: {compared} of {n} fills compared, {cut} cut by G, {drew} drawing in G, in {:.1} s",
        start.elapsed().as_secs_f64()
    );
    assert!(compared * 10 >= n * 9, "{compared} of {n} compared");
    assert!(cut * 10 >= n, "{cut} of {n} cut by G");
    assert!(drew * 4 >= n, "{drew} of {n} drew in G");
}

/// A fill is oversized when a control point, transformed by L relative to
/// its anchor, reaches more than 2^14 px from it: 16384 is not, 16384.5
/// is, on either axis and side; under L = 2·I, 8192 is not and 8192.25
/// is; a box by hand.
#[test]
fn the_oversized_threshold() {
    let line = |x: f64, y: f64| {
        let mut p = Path::new();
        p.move_to(0.0, 0.0).line_to(x, y).line_to(1.0, 1.0).close();
        p
    };
    let id = [[1.0, 0.0], [0.0, 1.0]];
    let two = [[2.0, 0.0], [0.0, 2.0]];
    for (x, y, l, want) in [
        (16384.0, 0.0, id, false),
        (16384.5, 0.0, id, true),
        (-16384.0, 0.0, id, false),
        (-16384.5, 0.0, id, true),
        (0.0, 16384.0, id, false),
        (0.0, -16385.0, id, true),
        (8192.0, -8192.0, two, false),
        (8192.25, 0.0, two, true),
        (0.0, -8192.25, two, true),
    ] {
        assert_eq!(is_oversized(&line(x, y), l), want, "({x}, {y}) {l:?}");
    }
    // The box of (0, 0), (3, −4), (1, 1) under [[2, 1], [0, 3]]: (0, 0),
    // (2, −12), (3, 3).
    assert_eq!(
        transformed_box(&line(3.0, -4.0), [[2.0, 1.0], [0.0, 3.0]]),
        Some([0.0, -12.0, 3.0, 3.0])
    );
    assert_eq!(transformed_box(&Path::new(), id), None);
}

/// Through the demo's frame: a rectangle reaching 16385 px from its
/// anchor (its centre) is clipped, one reaching 16383 px is not; the
/// guarded frame draws what the unguarded one does.
#[test]
fn oversized_fills_are_clipped_in_the_frame() {
    let size = SurfaceSize::new(64, 48);
    let id = View::new(1.0, 0.0, [0.0, 0.0]).unwrap();
    for (half, want) in [(16385, 1), (16383, 0)] {
        let svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="48"><rect x="{}" y="10" width="{}" height="20" fill="#000000"/></svg>"##,
            30 - 2 * half + 10,
            2 * half
        );
        let scene = load_scene("wide", &svg, Home::SceneSize, 0).unwrap();
        let mut r = CpuRenderer::new();
        let mut cache = RasterCache::new();
        let b = build_frame_guarded(&scene, &id, size, Color::WHITE, &mut r, &mut cache).unwrap();
        assert_eq!(b.clipped, want, "half-width {half}");
        assert_eq!(b.frame.instances.len(), 1);
        let mut t = Target::new(size);
        r.render(&b.frame, TileSize::T16, &mut t).unwrap();
        let mut r2 = CpuRenderer::new();
        let mut cache2 = RasterCache::new();
        let u = build_frame(&scene, &id, size, Color::WHITE, &mut r2, &mut cache2).unwrap();
        let mut t2 = Target::new(size);
        r2.render(&u.frame, TileSize::T16, &mut t2).unwrap();
        assert!(t.into_bytes() == t2.into_bytes(), "half-width {half}");
    }
}

/// Rectangles written for culling, on a 64 × 48 surface under the
/// identity, G (−32, −24) to (96, 72): (name, x, y, w, h, kept).
const BOXES: [(&str, f64, f64, f64, f64, bool); 11] = [
    ("inside the view", 10.0, 10.0, 20.0, 10.0, true),
    ("between the view and G", -20.0, 5.0, 10.0, 10.0, true),
    ("below the view, in G", 10.0, 55.0, 10.0, 10.0, true),
    ("straddling G's left edge", -40.0, 5.0, 20.0, 10.0, true),
    ("on G's left edge", -50.0, 5.0, 18.0, 10.0, true),
    ("on G's bottom edge", 10.0, 72.0, 10.0, 6.0, true),
    ("just left of G", -50.0, 5.0, 17.5, 10.0, false),
    ("left of G", -60.0, 5.0, 20.0, 10.0, false),
    ("right of G", 100.0, 10.0, 10.0, 10.0, false),
    ("above G", 10.0, -40.0, 10.0, 10.0, false),
    ("below G", 10.0, 80.0, 10.0, 10.0, false),
];

fn boxes_scene() -> spinext_timing::demo::frame::DemoScene {
    let mut svg =
        String::from(r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="48">"#);
    for (_, x, y, w, h, _) in BOXES {
        svg.push_str(&format!(
            r##"<rect x="{x}" y="{y}" width="{w}" height="{h}" fill="#102030"/>"##
        ));
    }
    svg.push_str("</svg>");
    load_scene("boxes", &svg, Home::SceneSize, 0).unwrap()
}

/// Culling on synthetic boxes: a box missing G is not prepared and has
/// no instance; one inside, between the view and G, straddling G's edge
/// or on its border is kept. After a whole-pixel pan within G's margin G
/// moves with the scene: the same boxes culled, nothing prepared.
#[test]
fn culling_on_synthetic_boxes() {
    let scene = boxes_scene();
    assert_eq!(scene.desc.frame.instances.len(), BOXES.len());
    let size = SurfaceSize::new(64, 48);
    let id = View::new(1.0, 0.0, [0.0, 0.0]).unwrap();
    let mut r = CpuRenderer::new();
    let mut cache = RasterCache::new();
    let b = build_frame_guarded(&scene, &id, size, Color::WHITE, &mut r, &mut cache).unwrap();
    let kept: Vec<&str> = BOXES.iter().filter(|b| b.5).map(|b| b.0).collect();
    assert_eq!(b.frame.instances.len(), kept.len(), "kept {kept:?}");
    assert_eq!(b.culled, BOXES.len() - kept.len());
    assert_eq!(b.prepared, kept.len());
    assert_eq!(cache.len(), kept.len());
    // The kept instances are the kept boxes: each at its box's centre.
    let mut offsets: Vec<(i32, i32)> = b.frame.instances.iter().map(|i| (i.dx, i.dy)).collect();
    offsets.sort();
    let mut want: Vec<(i32, i32)> = BOXES
        .iter()
        .filter(|b| b.5)
        .map(|b| {
            (
                (b.1 + b.3 / 2.0).round() as i32,
                (b.2 + b.4 / 2.0).round() as i32,
            )
        })
        .collect();
    want.sort();
    assert_eq!(offsets, want);
    let mut panned = id;
    assert!(panned.pan_whole([20, -15]));
    let p = build_frame_guarded(&scene, &panned, size, Color::WHITE, &mut r, &mut cache).unwrap();
    assert!(!p.reguarded);
    assert_eq!((p.prepared, p.culled), (0, b.culled));
    assert_eq!(p.frame.instances.len(), kept.len());
}

/// G by hand for a 64 × 48 surface: (−32, −24) to (96, 72), O (32, 24);
/// after a whole-pixel pan by (dx, dy) both move by it; G serves the view
/// while every edge of the surface is more than one pixel inside G's, so
/// for |dx| ≤ 30 and |dy| ≤ 22, not at 31 or 23; another L or t's
/// fraction, not at all.
#[test]
fn the_guard_by_hand() {
    let size = (64, 48);
    let v = View::new(1.0, 0.0, [5.0, -3.0]).unwrap();
    let g = Guard::around(&v, size);
    assert_eq!(g.rect(&v), Some(G));
    assert_eq!(g.origin(&v), Some(O));
    let panned = |d: [i64; 2]| {
        let mut p = v;
        assert!(p.pan_whole(d));
        p
    };
    let p = panned([7, -4]);
    assert_eq!(g.rect(&p), Some([-25, -28, 103, 68]));
    assert_eq!(g.origin(&p), Some([39, 20]));
    for (d, holds) in [
        ([30, 0], true),
        ([31, 0], false),
        ([-30, 0], true),
        ([-31, 0], false),
        ([0, 22], true),
        ([0, 23], false),
        ([0, -22], true),
        ([0, -23], false),
        ([30, -22], true),
        ([-30, 23], false),
    ] {
        assert_eq!(g.holds(&panned(d), size), holds, "{d:?}");
    }
    let mut z = v;
    assert!(z.zoom_about(1.25, [32.0, 24.0]));
    assert!(!g.holds(&z, size));
    assert_eq!(g.rect(&z), None);
    let mut f = v;
    assert!(f.pan_by([0.25, 0.0]));
    assert!(!g.holds(&f, size));
}

/// G is made again exactly when the view comes within a pixel of its
/// edge, and not before: pans of one pixel to the right keep it for 30
/// steps and make it again at the 31st; the same then holds from the new
/// G, and leftward, upward and downward (22 steps, again at the 23rd);
/// any other change of view makes it again.
#[test]
fn the_guard_is_made_again_at_the_edge() {
    let scene = boxes_scene();
    let size = SurfaceSize::new(64, 48);
    let mut r = CpuRenderer::new();
    let mut cache = RasterCache::new();
    let mut v = View::new(1.0, 0.0, [0.0, 0.0]).unwrap();
    let mut frame = |v: &View, cache: &mut RasterCache| {
        let b = build_frame_guarded(&scene, v, size, Color::WHITE, &mut r, cache).unwrap();
        for id in &b.stale {
            r.release(*id).unwrap();
        }
        b.reguarded
    };
    assert!(frame(&v, &mut cache), "the first guarded frame makes G");
    for (step, keep) in [
        ([1, 0], 30),
        ([1, 0], 30),
        ([-1, 0], 30),
        ([0, 1], 22),
        ([0, -1], 22),
    ] {
        for k in 1..=keep {
            assert!(v.pan_whole(step));
            assert!(
                !frame(&v, &mut cache),
                "{step:?} step {k}: made again too soon"
            );
        }
        assert!(v.pan_whole(step));
        assert!(
            frame(&v, &mut cache),
            "{step:?} step {}: not made again",
            keep + 1
        );
        assert_eq!(
            cache.guard().unwrap().rect(&v),
            Some(G),
            "made around the view"
        );
    }
    let mut z = v;
    assert!(z.zoom_about(1.1, [3.0, 4.0]));
    assert!(frame(&z, &mut cache));
    let mut f = z;
    assert!(f.pan_by([0.5, 0.0]));
    assert!(frame(&f, &mut cache));
}

/// Invalid fills give errors, not panics: a point that is not finite, an
/// L that is not finite, a vertex beyond the clipper's range, a curve
/// needing more points than it evaluates, an empty G; and through the
/// demo's frame a fill with a point that is not finite, leaving the cache
/// as it was.
#[test]
fn invalid_fills_are_errors() {
    let region = Region {
        guard: G,
        origin: O,
        offset: [0, 0],
    };
    let id = [[1.0, 0.0], [0.0, 1.0]];
    let tri = |x: f64| {
        let mut p = Path::new();
        p.move_to(0.0, 0.0)
            .line_to(x, 10.0)
            .line_to(10.0, 30.0)
            .close();
        p
    };
    for (name, path, l, shift, r) in [
        ("NaN point", tri(f64::NAN), id, [0.0, 0.0], region),
        ("infinite point", tri(f64::INFINITY), id, [0.0, 0.0], region),
        (
            "NaN in L",
            tri(5.0),
            [[f64::NAN, 0.0], [0.0, 1.0]],
            [0.0, 0.0],
            region,
        ),
        (
            "infinite L",
            tri(5.0),
            [[1.0, f64::INFINITY], [0.0, 1.0]],
            [0.0, 0.0],
            region,
        ),
        ("NaN shift", tri(5.0), id, [f64::NAN, 0.0], region),
        ("a vertex past the range", tri(1e15), id, [0.0, 0.0], region),
        (
            "an empty G",
            tri(5.0),
            id,
            [0.0, 0.0],
            Region {
                guard: [10, 10, 10, 20],
                ..region
            },
        ),
    ] {
        let e = clip_fill(&path, FillRule::NonZero, l, shift, &r);
        assert!(e.is_err(), "{name}: {e:?}");
    }
    // A cubic across G with a second difference of about 3·10^13 px: R19
    // asks for some 2·10^7 points.
    let mut big = Path::new();
    big.move_to(-1e13, 0.0)
        .cubic_to(
            Point::new(0.0, 1e13),
            Point::new(0.0, -1e13),
            Point::new(1e13, 0.0),
        )
        .close();
    assert!(clip_fill(&big, FillRule::NonZero, id, [0.0, 0.0], &region).is_err());

    // Through the frame.
    let mut scene = boxes_scene();
    let size = SurfaceSize::new(64, 48);
    let v = View::new(1.0, 0.0, [0.0, 0.0]).unwrap();
    let mut r = CpuRenderer::new();
    let mut cache = RasterCache::new();
    build_frame_guarded(&scene, &v, size, Color::WHITE, &mut r, &mut cache).unwrap();
    let held = cache.len();
    let first = *scene.desc.fills.keys().next().unwrap();
    let f = scene.desc.fills[&first].clone();
    let mut path = f.path.clone();
    path.line_to(f64::NAN, 1.0);
    scene.desc.fills.insert(
        first,
        Arc::new(Fill {
            path,
            rule: f.rule,
            transform: f.transform,
        }),
    );
    let mut z = v;
    assert!(z.zoom_about(1.5, [10.0, 10.0]));
    // A zoom (the cache's rasters and boxes are for another L), then a
    // fresh cache under the identity.
    let e = build_frame_guarded(&scene, &z, size, Color::WHITE, &mut r, &mut cache);
    assert!(e.is_err(), "{e:?}");
    assert_eq!(cache.len(), held);
    let mut fresh = RasterCache::new();
    let e = build_frame_guarded(&scene, &v, size, Color::WHITE, &mut r, &mut fresh);
    assert!(e.is_err(), "{e:?}");
    assert!(fresh.is_empty() && fresh.guard().is_none());
}

/// A fresh temporary directory of this test's own, removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let d = std::env::temp_dir().join(format!("spinext-dm23-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        TempDir(d)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Paris's table entry with a missing and an altered temporary file (never
/// the real one): the message names the path, Paris's SHA-256 and URL,
/// and that fetching needs the owner's approval; the altered one says it
/// differs.
#[test]
fn paris_entry_gives_the_message() {
    let dir = TempDir::new("paris");
    let missing = dir.0.join("paris-30k.svg");
    let altered = dir.0.join("altered.svg");
    std::fs::write(&altered, "<svg xmlns=\"http://www.w3.org/2000/svg\"/>\n").unwrap();
    for (path, what) in [(&missing, "missing"), (&altered, "altered")] {
        let e = read_checked(&PARIS, path).unwrap_err();
        for part in [
            path.display().to_string().as_str(),
            PARIS.sha256,
            PARIS.url,
            "owner's approval",
            "paris",
        ] {
            assert!(e.contains(part), "{what}: {e:?} lacks {part:?}");
        }
        assert!(!e.contains('\n'), "{what}: one line");
        if what == "altered" {
            assert!(e.contains("differs"), "{e}");
        }
    }
    assert_eq!(PARIS.sha256.len(), 64);
    assert!(PARIS.path.starts_with("target/bench-scenes/"));
}

/// Where segment p → q, p inside R7's box around O and q outside it,
/// leaves the box, exactly: each coordinate as num/den, den > 0 (worked
/// here, Liang–Barsky from p).
fn exit_point(p: [i64; 2], q: [i64; 2]) -> ([i128; 2], i128) {
    let r = i128::from(RANGE);
    // t = tn/td, the smallest exit parameter over the axes.
    let mut t: Option<(i128, i128)> = None;
    for axis in 0..2 {
        let d = i128::from(q[axis] - p[axis]);
        if d == 0 {
            continue;
        }
        let bound = if d > 0 { r } else { -r };
        let (tn, td) = if d > 0 {
            (bound - i128::from(p[axis]), d)
        } else {
            (i128::from(p[axis]) - bound, -d)
        };
        t = Some(match t {
            Some((n0, d0)) if n0 * td <= tn * d0 => (n0, d0),
            _ => (tn, td),
        });
    }
    let (tn, td) = t.expect("q differs from p");
    let c = |axis: usize| i128::from(p[axis]) * td + tn * i128::from(q[axis] - p[axis]);
    ([c(0), c(1)], td)
}

/// Whether integer `v` is within 1/2 of num/den: |2·v·den − 2·num| ≤ den.
fn within_half(v: i64, num: i128, den: i128) -> bool {
    (2 * i128::from(v) * den - 2 * num).abs() <= den
}

/// Clips the triangle A, B, C (subpixels relative to O, d = O, L the
/// identity) against G, with B and C in G and A outside R7's box, and
/// returns the new ends of A → B and C → A that step 4 made: each
/// coordinate within 1/2 of the exact exit point (design/013, step 4
/// moves an end "by at most half a subpixel"), inside the box.
fn shortened_ends(a: [i64; 2], b: [i64; 2], c: [i64; 2]) -> [[i64; 2]; 2] {
    let path = subpixel_polygon(&[a, b, c], [0, 0]);
    let got = clip_fill(
        &path,
        FillRule::NonZero,
        lmat(1.0, 0.0, 0.0),
        [0.0, 0.0],
        &Region {
            guard: G,
            origin: O,
            offset: O,
        },
    )
    .unwrap_or_else(|e| panic!("{a:?} {b:?} {c:?}: {e}"));
    assert_eq!(got.shortened, 2, "{a:?} {b:?} {c:?}");
    let vs = vertices(&got.fill, [0, 0]);
    for v in &vs {
        assert!(v[0].abs() <= RANGE && v[1].abs() <= RANGE, "{v:?}");
    }
    let on_box: Vec<[i64; 2]> = vs
        .into_iter()
        .filter(|v| v[0].abs().max(v[1].abs()) == RANGE)
        .collect();
    [(b, a), (c, a)].map(|(p, q)| {
        let (num, den) = exit_point(p, q);
        *on_box
            .iter()
            .find(|v| within_half(v[0], num[0], den) && within_half(v[1], num[1], den))
            .unwrap_or_else(|| {
                panic!(
                    "{p:?} -> {q:?}: no new end within 1/2 of ({}/{den}, {}/{den}); ends \
                     on the box {on_box:?}",
                    num[0], num[1]
                )
            })
    })
}

/// Step 4's rounding by hand, A → B with B = (2000, 500), C = (1500,
/// 1300), leaving the box at x = −2^20 (t = 251424/1302000):
///
/// - A = (−1300000, 9004): y = 199689548/27125 = 7361.83, so 7362;
/// - A = (−1300000, 9002): y = 7360.21, so 7360;
/// - A = (−1300000, −9400): y = −8124752/1085 = −7488.25, so −7488;
/// - A = (−1300000, −9398): y = −29010718/3875 = −7486.64, so −7487.
///
/// Ties: A = (−2^20 − 2, 100 ∓ K/2), K = 2^19 + 1024, with B = (2046,
/// 100): A → B leaves the box at t = 1/K, y = A.y ± 1/2 exactly
/// (−262555.5 and 262755.5). The design
/// says only that the end is "rounded" (Q8: "with one rounding"), not
/// which way a tie goes (the source's doc says toward +∞), so for the
/// ties only the half-unit bound is asserted.
#[test]
fn shortened_ends_round_to_nearest_by_hand() {
    let (b, c) = ([2000, 500], [1500, 1300]);
    for (ay, want) in [(9004, 7362), (9002, 7360), (-9400, -7488), (-9398, -7487)] {
        let [ab, _] = shortened_ends([-1_300_000, ay], b, c);
        assert_eq!(ab, [-RANGE, want], "A.y {ay}");
    }
    let b = [2046, 100];
    let k: i64 = (1 << 19) + 1024;
    for (ay, ends) in [
        (100 - k / 2, [-262_556, -262_555]),
        (100 + k / 2, [262_755, 262_756]),
    ] {
        let a = [-RANGE - 2, ay];
        let (num, den) = exit_point(b, a);
        // The exit point is a tie: y·2 is odd.
        assert_eq!(2 * num[1] % den, 0);
        assert_eq!((2 * num[1] / den).rem_euclid(2), 1, "{a:?}");
        let [ab, _] = shortened_ends(a, b, [1500, 1300]);
        assert_eq!(ab[0], -RANGE);
        assert!(ends.contains(&ab[1]), "{a:?}: {ab:?}");
    }
}

/// A seeded run over long segments: A anywhere from just outside R7's
/// box to four times its size, B and C in G; both new ends of every
/// triangle within 1/2 of the exact exit point, inside the box.
#[test]
fn shortened_ends_are_within_half_a_subpixel() {
    let mut rng = Rng::new(0x5407_e4d5);
    let r = RANGE;
    let mut n = 0;
    while n < 3000 {
        let far = [rng.range(-4 * r, 4 * r), rng.range(-4 * r, 4 * r)];
        if far[0].abs().max(far[1].abs()) <= r + 1 {
            continue;
        }
        let b = [rng.range(-2000, 2000), rng.range(-1500, 1500)];
        let c = [rng.range(-2000, 2000), rng.range(-1500, 1500)];
        // A proper triangle: no two vertices equal, not collinear.
        let cross = i128::from(b[0] - far[0]) * i128::from(c[1] - far[1])
            - i128::from(b[1] - far[1]) * i128::from(c[0] - far[0]);
        if b == c || cross == 0 {
            continue;
        }
        shortened_ends(far, b, c);
        n += 1;
    }
}
