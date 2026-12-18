// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The demo's scene loader (design/013, "The scene loader" and the
//! Testing plan's loader bullet), on SVG snippets written here: never the
//! bench scenes' files. Expected values are worked by hand from the
//! snippets: boxes, areas, transformed corners, ellipse points.
//!
//! - a filled rectangle; fill and stroke on one path, in paint order;
//! - a straight stroke with butt caps (area l·w within the tolerance);
//!   each cap (area and box) and each join (points inside or outside the
//!   corner);
//! - `fill-opacity` (the fill's own opacity) and `opacity` (a group);
//! - a `matrix` on a path, a y flip on a group;
//! - an arc against its ellipse;
//! - anchoring: each fill's control-point box centred on the origin, the
//!   anchored path placed at its anchor giving the original points;
//! - a gradient refused with `Unsupported::Gradient`;
//! - the stroke tolerance: finer gives more segments, and the existing
//!   entry points are unchanged.

use std::f64::consts::PI;

use kurbo::{BezPath, PathEl, Point, Shape};
use spinext_core::PathCommand;
use spinext_testkit::corpus::{
    self, ClipPaths, CorpusScene, FillRule, Item, STROKE_TOLERANCE_PX, SvgFill, SvgGroup,
    Unsupported,
};
use spinext_testkit::scene::{anchor_fills, from_corpus};

fn svg(body: &str) -> String {
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100" viewBox="0 0 100 100">{body}</svg>"#
    )
}

fn load(body: &str) -> CorpusScene {
    corpus::load_svg_str_with_tolerance(&svg(body), None, ClipPaths::Map, STROKE_TOLERANCE_PX)
        .unwrap()
}

/// Every fill in paint order, with the opacities of the groups above it
/// (outermost first, the root's included).
fn fills(scene: &CorpusScene) -> Vec<(SvgFill, Vec<f32>)> {
    fn walk(g: &SvgGroup, chain: &mut Vec<f32>, out: &mut Vec<(SvgFill, Vec<f32>)>) {
        chain.push(g.opacity);
        for item in &g.children {
            match item {
                Item::Group(child) => walk(child, chain, out),
                Item::Fill(f) => out.push((f.clone(), chain.clone())),
            }
        }
        chain.pop();
    }
    let mut out = Vec::new();
    walk(&scene.root, &mut Vec::new(), &mut out);
    out
}

/// The control-point box (x0, y0, x1, y1), worked from the elements.
fn bbox(path: &BezPath) -> [f64; 4] {
    let mut b = [f64::INFINITY, f64::INFINITY, -f64::INFINITY, -f64::INFINITY];
    for p in points(path) {
        b = [b[0].min(p.x), b[1].min(p.y), b[2].max(p.x), b[3].max(p.y)];
    }
    b
}

fn points(path: &BezPath) -> Vec<Point> {
    path.elements()
        .iter()
        .flat_map(|el| match *el {
            PathEl::MoveTo(p) | PathEl::LineTo(p) => vec![p],
            PathEl::QuadTo(a, p) => vec![a, p],
            PathEl::CurveTo(a, b, p) => vec![a, b, p],
            PathEl::ClosePath => vec![],
        })
        .collect()
}

fn near(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol
}

fn assert_box(got: [f64; 4], want: [f64; 4], tol: f64) {
    assert!(
        got.iter().zip(&want).all(|(g, w)| near(*g, *w, tol)),
        "box {got:?}, want {want:?}"
    );
}

/// A filled rectangle: one fill, its colour, opacity 1, nonzero, its
/// corners, area w·h, the root's size.
#[test]
fn a_filled_rectangle() {
    let s = load(r##"<rect x="10" y="20" width="30" height="40" fill="#ff8000"/>"##);
    assert_eq!((s.width, s.height), (100, 100));
    let f = fills(&s);
    assert_eq!(f.len(), 1);
    let (fill, _) = &f[0];
    assert_eq!(fill.color, [255, 128, 0, 255]);
    assert_eq!(fill.opacity, 1.0);
    assert_eq!(fill.rule, FillRule::NonZero);
    assert_box(bbox(&fill.path), [10.0, 20.0, 40.0, 60.0], 0.0);
    assert!(near(fill.path.area().abs(), 1200.0, 1e-9));
}

/// Fill and stroke on one path are two fills in paint order: the fill,
/// then the stroke's outline; `paint-order="stroke"` reverses them.
#[test]
fn fill_and_stroke_in_paint_order() {
    let path = |order: &str| {
        format!(
            r##"<path d="M 10 10 L 50 10 L 50 50 Z" fill="#00ff00" stroke="#0000ff" stroke-width="4" {order}/>"##
        )
    };
    let s = load(&path(""));
    let f = fills(&s);
    assert_eq!(f.len(), 2);
    assert_eq!(f[0].0.color, [0, 255, 0, 255], "the fill first");
    assert_eq!(f[1].0.color, [0, 0, 255, 255], "the stroke second");
    // The fill is the triangle: area 40·40/2.
    assert!(near(f[0].0.path.area().abs(), 800.0, 1e-9));
    // The stroke's outline reaches half the width beyond the triangle.
    let b = bbox(&f[1].0.path);
    assert!(b[0] <= 8.0 + 1e-9 && b[3] >= 52.0 - 1e-9, "{b:?}");

    let s = load(&path(r#"paint-order="stroke""#));
    let f = fills(&s);
    assert_eq!(f[0].0.color, [0, 0, 255, 255], "the stroke first");
    assert_eq!(f[1].0.color, [0, 255, 0, 255], "the fill second");
}

/// A straight stroke of width w and length l: butt caps give area l·w,
/// square caps (l + w)·w, round caps l·w + π(w/2)², each within the
/// outline's tolerance times its perimeter; butt caps end at the line's
/// ends, the others half a width beyond.
#[test]
fn straight_strokes_and_caps() {
    let (l, w) = (60.0, 6.0);
    for (cap, area, reach) in [
        ("butt", l * w, 0.0),
        ("square", (l + w) * w, w / 2.0),
        ("round", l * w + PI * (w / 2.0) * (w / 2.0), w / 2.0),
    ] {
        let s = load(&format!(
            r##"<path d="M 10 50 L 70 50" fill="none" stroke="#000" stroke-width="6" stroke-linecap="{cap}"/>"##
        ));
        let f = fills(&s);
        assert_eq!(f.len(), 1, "{cap}");
        let out = &f[0].0.path;
        let perimeter = 2.0 * (l + 2.0 * reach) + 2.0 * w;
        let tol = perimeter * STROKE_TOLERANCE_PX;
        let got = out.area().abs();
        assert!(
            near(got, area, tol),
            "{cap}: area {got}, want {area} ± {tol}"
        );
        assert_box(
            bbox(out),
            [10.0 - reach, 47.0, 70.0 + reach, 53.0],
            STROKE_TOLERANCE_PX,
        );
    }
}

/// Each join on a right-angled corner (50, 10) of width 4: the outer
/// corner's square [50, 52] × [8, 10] is covered by a miter, by a round
/// join within radius 2 of the corner, by a bevel below the line from
/// (50, 8) to (52, 10). Points: (51.8, 8.2) is inside the miter only;
/// (51.3, 8.7) inside miter and round; (51, 9.5) inside all three.
#[test]
fn joins() {
    let inside = |path: &BezPath, p: (f64, f64)| path.winding(Point::new(p.0, p.1)) != 0;
    for (join, want) in [
        ("miter", [true, true, true]),
        ("round", [false, true, true]),
        ("bevel", [false, false, true]),
    ] {
        let s = load(&format!(
            r##"<path d="M 10 10 L 50 10 L 50 50" fill="none" stroke="#000" stroke-width="4" stroke-linejoin="{join}"/>"##
        ));
        let f = fills(&s);
        assert_eq!(f.len(), 1);
        let out = &f[0].0.path;
        let got = [(51.8, 8.2), (51.3, 8.7), (51.0, 9.5)].map(|p| inside(out, p));
        assert_eq!(got, want, "{join}");
        // The arms themselves, away from the corner.
        assert!(
            inside(out, (30.0, 11.5)) && inside(out, (51.5, 30.0)),
            "{join}"
        );
        assert!(
            !inside(out, (30.0, 12.5)) && !inside(out, (52.5, 30.0)),
            "{join}"
        );
    }
    // `miter-clip` is refused by name.
    let e = corpus::load_svg_str_with_tolerance(
        &svg(
            r##"<path d="M 10 10 L 50 10 L 50 50" fill="none" stroke="#000" stroke-width="4" stroke-linejoin="miter-clip"/>"##,
        ),
        None,
        ClipPaths::Map,
        STROKE_TOLERANCE_PX,
    );
    assert_eq!(e.unwrap_err(), Unsupported::MiterClipJoin);
}

/// `fill-opacity` is the fill's own opacity (the instance's, 0.5 · 255
/// rounded to 128), `stroke-opacity` the outline's; `opacity` makes a
/// group of that opacity (0.25 · 255 rounded to 64) around a fill of
/// opacity 1.
#[test]
fn fill_opacity_and_opacity() {
    let s = load(
        r##"<rect x="0" y="0" width="10" height="10" fill="#ff0000" fill-opacity="0.5"/>
            <rect x="20" y="0" width="10" height="10" fill="#00ff00" opacity="0.25"/>
            <path d="M 0 50 L 40 50" stroke="#0000ff" stroke-width="2" stroke-opacity="0.75" fill="none"/>"##,
    );
    let f = fills(&s);
    assert_eq!(f.len(), 3);
    let (red, red_chain) = &f[0];
    assert_eq!((red.color, red.opacity), ([255, 0, 0, 255], 0.5));
    assert!(red_chain.iter().all(|o| *o == 1.0), "{red_chain:?}");
    let (green, green_chain) = &f[1];
    assert_eq!((green.color, green.opacity), ([0, 255, 0, 255], 1.0));
    assert_eq!(green_chain.iter().filter(|o| **o != 1.0).count(), 1);
    assert!(green_chain.contains(&0.25), "{green_chain:?}");
    let (blue, _) = &f[2];
    assert_eq!((blue.color, blue.opacity), ([0, 0, 255, 255], 0.75));

    // Through `from_corpus`: instance opacities and one group of 64.
    let desc = from_corpus(&s);
    let ops: Vec<u8> = desc.frame.instances.iter().map(|i| i.opacity).collect();
    assert_eq!(ops, vec![128, 255, 191]);
    let green_group = desc.frame.instances[1].group;
    assert_ne!(green_group, 0);
    assert_eq!(desc.frame.groups[green_group as usize - 1].opacity, 64);
    for i in [0, 2] {
        let g = desc.frame.instances[i].group;
        assert!(
            desc.frame
                .chain(g)
                .iter()
                .all(|&n| n == 0 || desc.frame.groups[n as usize - 1].opacity == 255)
        );
    }
}

/// A `matrix` on a path: matrix(0 1 −1 0 50 10) maps (x, y) to
/// (50 − y, x + 10), so the rectangle (0, 0)-(10, 5) has the corners
/// (50, 10), (50, 20), (45, 20), (45, 10). A y flip on a group,
/// matrix(1 0 0 −1 0 100), maps y to 100 − y: the rectangle y 20..30
/// lies at y 70..80, wound the other way.
#[test]
fn matrix_on_a_path_and_y_flip_on_a_group() {
    let s = load(
        r##"<rect x="0" y="0" width="10" height="5" fill="#000" transform="matrix(0 1 -1 0 50 10)"/>"##,
    );
    let p = &fills(&s)[0].0.path;
    let mut got: Vec<(f64, f64)> = points(p).iter().map(|q| (q.x, q.y)).collect();
    got.sort_by(|a, b| a.partial_cmp(b).unwrap());
    got.dedup();
    assert_eq!(
        got,
        vec![(45.0, 10.0), (45.0, 20.0), (50.0, 10.0), (50.0, 20.0)]
    );

    let plain = load(r##"<rect x="10" y="20" width="30" height="10" fill="#000"/>"##);
    let flipped = load(
        r##"<g transform="matrix(1 0 0 -1 0 100)"><rect x="10" y="20" width="30" height="10" fill="#000"/></g>"##,
    );
    let (a, b) = (&fills(&plain)[0].0.path, &fills(&flipped)[0].0.path);
    assert_box(bbox(b), [10.0, 70.0, 40.0, 80.0], 0.0);
    for (p, q) in points(a).iter().zip(points(b)) {
        assert_eq!((q.x, q.y), (p.x, 100.0 - p.y));
    }
    assert!(near(a.area(), -b.area(), 1e-9) && a.area().abs() == 300.0);
}

/// An arc against its ellipse: two half arcs of radii 30 and 20 about
/// (50, 50), rotated by 30°. Every point the curve passes (sampled along
/// each segment) lies on the ellipse to 10⁻³ of its radius; the area is
/// π·30·20 to 10⁻³ relative; the four extreme points of the rotated
/// ellipse lie on the curve's tight box.
#[test]
fn an_arc_against_its_ellipse() {
    let (cx, cy, rx, ry, phi) = (50.0f64, 50.0f64, 30.0f64, 20.0f64, 30f64.to_radians());
    let (s30, c30) = phi.sin_cos();
    // The ends: the ellipse's points at parameters 0 and π.
    let at = |t: f64| {
        let (x, y) = (rx * t.cos(), ry * t.sin());
        (cx + c30 * x - s30 * y, cy + s30 * x + c30 * y)
    };
    let (a, b) = (at(0.0), at(PI));
    let s = load(&format!(
        r##"<path d="M {} {} A 30 20 30 0 1 {} {} A 30 20 30 0 1 {} {} Z" fill="#000"/>"##,
        a.0, a.1, b.0, b.1, a.0, a.1
    ));
    let path = &fills(&s)[0].0.path;
    // The normalized radius of a point: 1 on the ellipse.
    let radius = |p: Point| {
        let (dx, dy) = (p.x - cx, p.y - cy);
        let (u, v) = (c30 * dx + s30 * dy, -s30 * dx + c30 * dy);
        ((u / rx).powi(2) + (v / ry).powi(2)).sqrt()
    };
    let mut n = 0;
    for seg in path.segments() {
        for k in 0..=16 {
            let p = kurbo::ParamCurve::eval(&seg, f64::from(k) / 16.0);
            assert!(near(radius(p), 1.0, 1e-3), "{p:?}: {}", radius(p));
            n += 1;
        }
    }
    assert!(n > 17, "more than one segment");
    let area = path.area().abs();
    assert!(near(area, PI * rx * ry, 1e-3 * PI * rx * ry), "{area}");
    // The rotated ellipse's half extents: √(rx²cos² + ry²sin²) in x and
    // √(rx²sin² + ry²cos²) in y.
    let hx = (rx * rx * c30 * c30 + ry * ry * s30 * s30).sqrt();
    let hy = (rx * rx * s30 * s30 + ry * ry * c30 * c30).sqrt();
    let tight = path.bounding_box();
    assert_box(
        [tight.x0, tight.y0, tight.x1, tight.y1],
        [cx - hx, cy - hy, cx + hx, cy + hy],
        0.02,
    );
}

/// Anchoring: each fill's control-point box (control points included,
/// not the curve's tight box) is centred on the origin, the anchor is
/// that box's centre in the original coordinates, and every anchored
/// point plus its anchor is the original point.
#[test]
fn anchoring_centres_each_control_point_box() {
    let s = load(
        r##"<rect x="10" y="20" width="30" height="40" fill="#000"/>
            <path d="M 10 10 L 50 10 L 50 50 Z" fill="#000"/>
            <path d="M 0 0 C 40 -20 60 80 100 0" fill="#000"/>
            <path d="M 10 90 L 50 90" stroke="#000" stroke-width="2" fill="none"/>"##,
    );
    let plain = from_corpus(&s);
    let mut desc = plain.clone();
    let anchors = anchor_fills(&mut desc);
    assert_eq!(anchors.len(), 4);
    let ids: Vec<_> = plain.fills.keys().copied().collect();
    // By hand: the rectangle's box (10, 20)-(40, 60); the triangle's
    // (10, 10)-(50, 50); the cubic's control points span x 0..100,
    // y −20..80; the stroke's outline (10, 89)-(50, 91).
    let want = [(25.0, 40.0), (30.0, 30.0), (50.0, 30.0), (30.0, 90.0)];
    for (k, id) in ids.iter().enumerate() {
        let a = anchors[id];
        assert!(
            near(a.x, want[k].0, 1e-6) && near(a.y, want[k].1, 1e-6),
            "fill {k}: anchor {a:?}, want {:?}",
            want[k]
        );
        let cmds = |p: &spinext_core::Path| -> Vec<spinext_core::Point> {
            p.commands
                .iter()
                .flat_map(|c| match *c {
                    PathCommand::MoveTo(p) | PathCommand::LineTo(p) => vec![p],
                    PathCommand::QuadTo(a, p) => vec![a, p],
                    PathCommand::CubicTo(a, b, p) => vec![a, b, p],
                    PathCommand::Close => vec![],
                })
                .collect()
        };
        let (orig, moved) = (cmds(&plain.fills[id].path), cmds(&desc.fills[id].path));
        assert_eq!(orig.len(), moved.len());
        let mut b = [f64::INFINITY, f64::INFINITY, -f64::INFINITY, -f64::INFINITY];
        for (o, m) in orig.iter().zip(&moved) {
            b = [b[0].min(m.x), b[1].min(m.y), b[2].max(m.x), b[3].max(m.y)];
            assert!(
                near(m.x + a.x, o.x, 1e-12) && near(m.y + a.y, o.y, 1e-12),
                "fill {k}: {m:?} + {a:?} is not {o:?}"
            );
        }
        assert!(
            near(b[0] + b[2], 0.0, 1e-12) && near(b[1] + b[3], 0.0, 1e-12),
            "fill {k}: box {b:?} not centred"
        );
        // Rules, transforms and the frame are unchanged.
        assert_eq!(desc.fills[id].rule, plain.fills[id].rule);
        assert_eq!(desc.fills[id].transform, plain.fills[id].transform);
    }
    assert_eq!(desc.frame, plain.frame);
}

/// A gradient, as a fill or a stroke, is refused with `Unsupported`.
#[test]
fn a_gradient_is_refused() {
    let defs = r##"<defs><linearGradient id="g"><stop offset="0" stop-color="#000"/><stop offset="1" stop-color="#fff"/></linearGradient></defs>"##;
    for shape in [
        r##"<rect x="0" y="0" width="10" height="10" fill="url(#g)"/>"##,
        r##"<path d="M 0 0 L 10 10" stroke="url(#g)" fill="none"/>"##,
    ] {
        for tol in [STROKE_TOLERANCE_PX, 1e-4] {
            let e = corpus::load_svg_str_with_tolerance(
                &svg(&format!("{defs}{shape}")),
                None,
                ClipPaths::Map,
                tol,
            );
            assert_eq!(e.unwrap_err(), Unsupported::Gradient, "{shape}");
        }
    }
}

/// The stroke tolerance: a finer one gives at least as many outline
/// segments, and strictly more on a curved stroke from 1 to 10⁻⁶; the
/// outline's area stays the band's, width times length; the existing
/// entry points are the tolerance of `STROKE_TOLERANCE_PX`, unchanged;
/// a tolerance that is not finite and positive is refused.
#[test]
fn the_stroke_tolerance() {
    let text = svg(
        r##"<circle cx="50" cy="50" r="40" fill="none" stroke="#000" stroke-width="2" stroke-dasharray="none"/>
            <path d="M 10 90 C 30 60 70 120 90 90" fill="none" stroke="#000" stroke-width="3" stroke-linecap="round"/>"##,
    );
    let segs = |tol: f64| -> Vec<usize> {
        let s = corpus::load_svg_str_with_tolerance(&text, None, ClipPaths::Map, tol).unwrap();
        fills(&s)
            .iter()
            .map(|(f, _)| f.path.segments().count())
            .collect()
    };
    let tols = [1.0, 0.1, STROKE_TOLERANCE_PX, 1e-4, 1e-6];
    let counts: Vec<Vec<usize>> = tols.iter().map(|&t| segs(t)).collect();
    for w in counts.windows(2) {
        for k in 0..2 {
            assert!(w[1][k] >= w[0][k], "{counts:?}");
        }
    }
    for k in 0..2 {
        assert!(counts[4][k] > counts[0][k], "{counts:?}");
    }
    // The ring: width 2 times the centreline's length 2π·40, to the
    // circle's own cubic approximation.
    let s = corpus::load_svg_str_with_tolerance(&text, None, ClipPaths::Map, 1e-6).unwrap();
    let ring = fills(&s)[0].0.path.area().abs();
    assert!(near(ring, 2.0 * 2.0 * PI * 40.0, 0.1), "{ring}");

    let show = |r: Result<CorpusScene, Unsupported>| format!("{r:?}");
    for clip in [ClipPaths::Map, ClipPaths::Refuse] {
        assert_eq!(
            show(corpus::load_svg_str_with(&text, None, clip)),
            show(corpus::load_svg_str_with_tolerance(
                &text,
                None,
                clip,
                STROKE_TOLERANCE_PX
            ))
        );
    }
    assert_eq!(
        show(corpus::load_svg_str(&text, None)),
        show(corpus::load_svg_str_with_tolerance(
            &text,
            None,
            ClipPaths::Refuse,
            STROKE_TOLERANCE_PX
        ))
    );
    assert_eq!(STROKE_TOLERANCE_PX, 0.01);
    for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert!(matches!(
            corpus::load_svg_str_with_tolerance(&text, None, ClipPaths::Map, bad),
            Err(Unsupported::Unreadable(_))
        ));
    }
}
