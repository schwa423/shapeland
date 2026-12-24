// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The clipper with the loops off G left out against the clipper on the
//! whole path: the pixels of all of G through `cpu`, the counters, and
//! how many loops are walked, on paths written by hand, on seeded ones and
//! on whole frames.
//!
//! G is that of `tests/demo_clip.rs`: the 64 × 48 view grown to (−32,
//! −24) to (96, 72), O its centre (32, 24). Expected loops are worked by
//! hand from the boxes, never read back.

use std::borrow::Cow;

use spinext_core::{
    Color, FillRule, Frame, Instance, Path, Point, PreparedFill, Rect, Renderer, SurfaceSize,
    Target, TileSize,
};
use spinext_cpu::CpuRenderer;
use spinext_testkit::rng::Rng;
use spinext_testkit::scene::FillId;

use super::{Loops, MIN_COMMANDS, misses};
use crate::demo::Preparation;
use crate::demo::clip::{Clipped, Region, clip_fill};
use crate::demo::frame::{
    Built, DemoRenderer, DemoScene, RasterCache, Stage, build_frame, build_frame_guarded,
    build_frame_second, load_scene,
};
use crate::demo::scenes::{Home, PARIS, stroke_level};
use crate::demo::view::{Guard, RendererKind, View, place};
use crate::workloads::bench::{BenchKind, read_bench, scripted_views};

const G: [i64; 4] = [-32, -24, 96, 72];
const O: [i64; 2] = [32, 24];
const RULES: [FillRule; 2] = [FillRule::NonZero, FillRule::EvenOdd];

/// How a path is placed: L, the shift and the offset d.
#[derive(Clone, Copy, Debug)]
struct At {
    l: [[f64; 2]; 2],
    shift: [f64; 2],
    d: [i64; 2],
}

/// z times a rotation by `deg` degrees times a shear by `s`.
fn at(z: f64, deg: f64, s: f64, shift: [f64; 2], d: [i64; 2]) -> At {
    let (sn, c) = deg.to_radians().sin_cos();
    At {
        l: [[z * c, z * c * s - z * sn], [z * sn, z * sn * s + z * c]],
        shift,
        d,
    }
}

const IDENTITY: At = At {
    l: [[1.0, 0.0], [0.0, 1.0]],
    shift: [0.0, 0.0],
    d: [0, 0],
};

fn views() -> Vec<At> {
    vec![
        IDENTITY,
        at(1.7, 30.0, 0.0, [0.13, -0.29], [5, 3]),
        at(0.01, 45.0, 0.0, [0.4, 0.3], [40, 20]),
        at(300.0, -100.0, 0.0, [0.001, -0.001], [-9, 31]),
        at(1.3, -20.0, 0.4, [-3.0, 8.0], [10, -7]),
        at(0.9, 180.0, -0.2, [20.0, -11.0], [-300, 211]),
    ]
}

impl At {
    fn region(&self) -> Region {
        Region {
            guard: G,
            origin: O,
            offset: self.d,
        }
    }

    /// The point in path units that this places at (x, y), device px.
    fn back(&self, x: f64, y: f64) -> Point {
        let l = self.l;
        let det = l[0][0] * l[1][1] - l[0][1] * l[1][0];
        let (u, v) = (x - self.d[0] as f64, y - self.d[1] as f64);
        Point::new(
            (l[1][1] * u - l[0][1] * v) / det - self.shift[0],
            (-l[1][0] * u + l[0][0] * v) / det - self.shift[1],
        )
    }
}

/// A loop, its points in device px.
#[derive(Clone, Debug)]
enum Loop {
    /// The box x0, y0, x1, y1, clockwise on the screen, closed.
    Square(f64, f64, f64, f64),
    /// The same, the other way round.
    Hole(f64, f64, f64, f64),
    /// As `Square`, without its `Close`.
    Open(f64, f64, f64, f64),
    /// Two cubics from (x, y0) to (x, y1) and back that reach `reach` px
    /// to the left and right by their control points.
    Lens(f64, f64, f64, f64),
    /// A quadratic from (x0, y) to (x1, y) with its control point at y −
    /// `rise`, closed.
    Arch(f64, f64, f64, f64),
    /// A `MoveTo` alone.
    Point(f64, f64),
    /// `MoveTo`, `Close`.
    Dot(f64, f64),
}
use Loop::{Arch, Dot, Hole, Lens, Open, Point as Alone, Square};

impl Loop {
    fn commands(&self) -> usize {
        match self {
            Square(..) | Hole(..) => 5,
            Open(..) | Lens(..) => 4,
            Arch(..) => 3,
            Alone(..) => 1,
            Dot(..) => 2,
        }
    }

    fn add(&self, to: &At, p: &mut Path) {
        let polygon = |p: &mut Path, q: [(f64, f64); 4]| {
            for (i, (x, y)) in q.into_iter().enumerate() {
                let v = to.back(x, y);
                if i == 0 {
                    p.move_to(v.x, v.y);
                } else {
                    p.line_to(v.x, v.y);
                }
            }
        };
        match *self {
            Square(x0, y0, x1, y1) => {
                polygon(p, [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]);
                p.close();
            }
            Open(x0, y0, x1, y1) => polygon(p, [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]),
            Hole(x0, y0, x1, y1) => {
                polygon(p, [(x0, y0), (x0, y1), (x1, y1), (x1, y0)]);
                p.close();
            }
            Lens(x, y0, y1, reach) => {
                let (a, b) = (to.back(x, y0), to.back(x, y1));
                let (l0, l1) = (to.back(x - reach, y0), to.back(x - reach, y1));
                let (r0, r1) = (to.back(x + reach, y0), to.back(x + reach, y1));
                p.move_to(a.x, a.y).cubic_to(r0, r1, b).cubic_to(l1, l0, a);
                p.close();
            }
            Arch(x0, x1, y, rise) => {
                let a = to.back(x0, y);
                p.move_to(a.x, a.y);
                p.quad_to(to.back((x0 + x1) / 2.0, y - rise), to.back(x1, y));
                p.close();
            }
            Alone(x, y) => {
                let a = to.back(x, y);
                p.move_to(a.x, a.y);
            }
            Dot(x, y) => {
                let a = to.back(x, y);
                p.move_to(a.x, a.y).close();
            }
        }
    }
}

/// Small loops far to the right and above, as many as bring a path to
/// [`MIN_COMMANDS`].
fn padding() -> Vec<Loop> {
    (0..52)
        .map(|i| {
            let (i, y) = (f64::from(i), -400.0 + 3.0 * f64::from(i));
            Square(300.0 + 5.0 * i, y, 303.0 + 5.0 * i, y + 2.0)
        })
        .collect()
}

/// The paths by hand, [`padding`] first: a name, the loops, and for each
/// whether G keeps it at the identity.
fn cases() -> Vec<(&'static str, Vec<(Loop, bool)>)> {
    let inside = (Square(5.0, 5.0, 40.0, 30.0), true);
    vec![
        (
            "one loop wholly on each side",
            vec![
                inside.clone(),
                (Square(-90.0, 0.0, -60.0, 40.0), false),
                (Square(120.0, 3.0, 150.0, 44.0), false),
                (Square(10.0, -80.0, 50.0, -40.0), false),
                (Square(12.0, 90.0, 44.0, 130.0), false),
                (Square(-90.0, -80.0, -60.0, -50.0), false),
            ],
        ),
        (
            "loops touching G's edges",
            vec![
                (Square(-60.0, 0.0, -32.0, 40.0), true),
                (Square(96.0, 3.0, 150.0, 44.0), true),
                (Square(10.0, -80.0, 50.0, -24.0), true),
                (Square(12.0, 72.0, 44.0, 130.0), true),
                (Hole(-33.0, 70.0, 0.0, 100.0), true),
            ],
        ),
        (
            "loops a pixel off G, and a little more",
            vec![
                inside.clone(),
                (Square(-60.0, 0.0, -33.0, 40.0), true),
                (Square(97.0, 3.0, 150.0, 44.0), true),
                (Square(10.0, -80.0, 50.0, -25.0), true),
                (Square(12.0, 73.0, 44.0, 130.0), true),
                (Square(-60.0, 0.0, -33.25, 40.0), false),
                (Square(97.25, 3.0, 150.0, 44.0), false),
                (Square(10.0, -80.0, 50.0, -25.25), false),
                (Square(12.0, 73.25, 44.0, 130.0), false),
            ],
        ),
        (
            "nested loops around G, in it and beside it",
            vec![
                (Square(-200.0, -200.0, 200.0, 200.0), true),
                (Hole(-150.0, -150.0, 150.0, 150.0), true),
                (Square(0.0, 0.0, 50.0, 40.0), true),
                (Hole(10.0, 10.0, 40.0, 30.0), true),
                (Square(15.0, 12.0, 35.0, 28.0), true),
                (Square(-90.0, 0.0, -50.0, 40.0), false),
                (Hole(-80.0, 10.0, -60.0, 30.0), false),
                (Square(110.0, 0.0, 190.0, 40.0), false),
                (Hole(120.0, 10.0, 180.0, 30.0), false),
            ],
        ),
        (
            "loops all the way round, wound twice",
            vec![
                (Square(-60.0, -60.0, 160.0, 160.0), true),
                (Square(-50.0, -50.0, 150.0, 150.0), true),
                (Hole(-10.0, -10.0, 20.0, 20.0), true),
                (Square(-140.0, 0.0, -100.0, 40.0), false),
            ],
        ),
        (
            "an unclosed last loop in G",
            vec![
                (Square(-90.0, 0.0, -60.0, 40.0), false),
                (Open(-50.0, 5.0, 30.0, 31.0), true),
            ],
        ),
        (
            "an unclosed last loop off G",
            vec![inside.clone(), (Open(-90.0, 5.0, -60.0, 31.0), false)],
        ),
        (
            "unclosed loops between others",
            vec![
                (Open(-90.0, 5.0, -60.0, 31.0), false),
                (Open(5.0, 5.0, 30.0, 31.0), true),
                (Open(120.0, 5.0, 160.0, 31.0), false),
                (Hole(7.0, 7.0, 20.0, 40.0), true),
            ],
        ),
        (
            "empty loops",
            vec![
                (Alone(20.0, 20.0), true),
                (Dot(21.0, 20.0), true),
                (Alone(-90.0, 20.0), false),
                (Dot(130.0, 20.0), false),
                inside.clone(),
                (Alone(10.0, 200.0), false),
            ],
        ),
        (
            "curves that reach G, and curves whose control points do",
            vec![
                (Lens(-60.0, 0.0, 40.0, 60.0), true),
                (Lens(-60.0, 0.0, 40.0, 20.0), false),
                (Arch(10.0, 60.0, 90.0, 80.0), true),
                (Arch(10.0, 60.0, 90.0, 10.0), false),
            ],
        ),
        (
            "no loop near G",
            vec![(Square(-90.0, 0.0, -60.0, 40.0), false)],
        ),
    ]
}

fn path_of(loops: &[Loop], to: &At) -> Path {
    let mut p = Path::new();
    for l in loops {
        l.add(to, &mut p);
    }
    p
}

fn clip(path: &Path, rule: FillRule, to: &At) -> Result<Clipped, String> {
    clip_fill(path, rule, to.l, to.shift, &to.region())
}

/// The pixels of all of G, `fill` placed at O.
fn draw(fill: &PreparedFill) -> Vec<u8> {
    let size = SurfaceSize::new((G[2] - G[0]) as u32, (G[3] - G[1]) as u32);
    let mut r = CpuRenderer::new();
    let id = r.rasterize_all(std::slice::from_ref(fill)).unwrap()[0];
    let frame = Frame {
        size,
        background: Color::TRANSPARENT,
        instances: vec![Instance {
            raster: id,
            dx: (O[0] - G[0]) as i32,
            dy: (O[1] - G[1]) as i32,
            color: Color::WHITE,
            opacity: 255,
            clip: Rect::of_surface(size),
            group: 0,
        }],
        groups: vec![],
        damage: vec![Rect::of_surface(size)],
        paints: Vec::new(),
    };
    pixels(&mut r, &frame)
}

fn pixels(r: &mut CpuRenderer, frame: &Frame) -> Vec<u8> {
    let mut target = Target::new(frame.size);
    r.render(frame, TileSize::T16, &mut target).unwrap();
    target.into_bytes()
}

/// The path `path` clipped whole and without the loops off G: the same
/// pixels in all of G, the same segments shortened, no more segments.
/// Returns the commands walked and whether anything was drawn.
fn same(what: &str, path: &Path, rule: FillRule, to: &At) -> (usize, bool) {
    let loops = Loops::of(path).unwrap_or_else(|| panic!("{what}: no loops"));
    let near = loops.near(path, to.l, to.shift, &to.region());
    let whole = clip(path, rule, to).unwrap_or_else(|e| panic!("{what}: {e}"));
    let some = clip(&near, rule, to).unwrap_or_else(|e| panic!("{what}, near: {e}"));
    assert_eq!(some.shortened, whole.shortened, "{what}: shortened");
    assert!(
        some.fill.segments.len() <= whole.fill.segments.len(),
        "{what}: more segments"
    );
    let want = draw(&whole.fill);
    assert!(draw(&some.fill) == want, "{what}: the pixels differ");
    (near.commands.len(), want.iter().any(|&b| b != 0))
}

/// Every path by hand under every view and both rules draws the same
/// pixels; at the identity exactly the loops the table names are walked.
///
/// Mutations: a loop off G stays in the run after it (`from = i`); a
/// box of two opposite corners only; a quadratic's or cubic's control
/// points left out of the box; one side's test dropped; the margin
/// dropped.
#[test]
fn hand_paths_draw_the_same() {
    let mut drew = 0;
    for (name, case) in cases() {
        // With the padding after the loops too, so that the last loop of
        // the path is one case and a loop before others another.
        for order in ["padding first", "padding last"] {
            let mut all: Vec<(Loop, bool)> = padding().into_iter().map(|l| (l, false)).collect();
            if order == "padding first" {
                all.extend(case.clone());
            } else {
                all.splice(0..0, case.clone());
            }
            let loops: Vec<Loop> = all.iter().map(|l| l.0.clone()).collect();
            let walked: usize = all.iter().filter(|l| l.1).map(|l| l.0.commands()).sum();
            for to in views() {
                let path = path_of(&loops, &to);
                assert!(path.commands.len() >= MIN_COMMANDS);
                for rule in RULES {
                    let what = format!("{name}, {order}, {to:?}, {rule:?}");
                    let (n, any) = same(&what, &path, rule, &to);
                    drew += usize::from(any);
                    if to.l == IDENTITY.l {
                        assert_eq!(n, walked, "{what}: commands walked");
                    }
                    assert!(n < path.commands.len(), "{what}: nothing left out");
                }
            }
        }
    }
    // Two of the cases draw nothing in G.
    assert!(drew >= 9 * 2 * 6 * 2 - 24, "{drew} pictures not empty");
}

/// Seeded loops of lines and curves, most near G's edges, under seeded
/// views, shifts of several pixels among them: the same pixels.
///
/// Mutation: the shift left out of the box.
#[test]
fn seeded_paths_draw_the_same() {
    let mut rng = Rng::new(0x1007_5eed);
    let (mut drew, mut left_out) = (0, 0);
    for n in 0..300 {
        let to = at(
            2f64.powf(rng.uniform(-6.0, 10.0)),
            rng.uniform(-180.0, 180.0),
            rng.uniform(-0.5, 0.5),
            [0.0; 2],
            [rng.range(-500, 500), rng.range(-500, 500)],
        );
        // The shift, up to 40 px.
        let px = 40.0 / to.l.iter().flatten().fold(0.0f64, |a, v| a.max(v.abs()));
        let to = At {
            shift: [rng.uniform(-px, px), rng.uniform(-px, px)],
            ..to
        };
        let mut path = Path::new();
        while path.commands.len() < MIN_COMMANDS {
            let c = (rng.uniform(-120.0, 184.0), rng.uniform(-110.0, 158.0));
            let r = 2f64.powf(rng.uniform(0.0, 6.0));
            let mut q = || to.back(c.0 + rng.uniform(-r, r), c.1 + rng.uniform(-r, r));
            let p = q();
            path.move_to(p.x, p.y);
            for _ in 0..2 {
                let (a, b, c, d) = (q(), q(), q(), q());
                path.line_to(a.x, a.y).quad_to(b, c).cubic_to(a, c, d);
            }
            if n % 3 != 0 {
                path.close();
            }
        }
        for rule in RULES {
            let (walked, any) = same(&format!("seeded {n}, {to:?}, {rule:?}"), &path, rule, &to);
            drew += usize::from(any);
            left_out += usize::from(walked < path.commands.len());
        }
    }
    assert!(drew > 550, "{drew} pictures not empty");
    assert!(left_out > 300, "{left_out} with a loop left out");
}

/// When every loop is near G the path itself is given back, not a copy.
#[test]
fn a_path_all_near_is_not_copied() {
    let loops: Vec<Loop> = (0..52)
        .map(|i| Square(f64::from(i), 1.0, f64::from(i) + 0.5, 9.0))
        .collect();
    let path = path_of(&loops, &IDENTITY);
    let found = Loops::of(&path).unwrap();
    let near = found.near(&path, IDENTITY.l, IDENTITY.shift, &IDENTITY.region());
    assert!(matches!(near, Cow::Borrowed(p) if std::ptr::eq(p, &path)));
}

/// Which paths have no loops: too short, one loop, refused by R9, a
/// point that is not finite. The clipper then gives the error it gives
/// for the path.
///
/// Mutations: the finite test dropped; `validate_path` dropped.
#[test]
fn paths_without_loops() {
    let pad = path_of(&padding(), &IDENTITY);
    assert_eq!(pad.commands.len(), 260);
    assert_eq!(Loops::of(&pad).unwrap().boxes.len(), 52);
    let mut short = pad.clone();
    short.commands.truncate(255);
    assert_eq!(Loops::of(&short), None);
    short.commands.push(pad.commands[255]);
    assert_eq!(Loops::of(&short).unwrap().boxes.len(), 52);

    let mut one = Path::new();
    one.move_to(-60.0, 0.0);
    for i in 0..400 {
        one.line_to(f64::from(i), f64::from(i % 7));
    }
    one.close();
    assert_eq!(Loops::of(&one), None);

    let mut grammar = pad.clone();
    grammar.line_to(1.0, 1.0);
    assert_eq!(Loops::of(&grammar), None);
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let mut p = pad.clone();
        p.move_to(500.0, 500.0).line_to(bad, 1.0).close();
        assert_eq!(Loops::of(&p), None, "{bad}");
        p.commands.truncate(260);
        p.move_to(500.0, 500.0).line_to(1.0, bad).close();
        assert_eq!(Loops::of(&p), None, "{bad}");
    }
}

/// A loop beyond the vertices the clipper takes, 2^52 subpixels or about
/// 1.407e14 px, is walked, so the fill is refused with the same error as
/// without the boxes: a loop too far from its anchor, and one within that
/// range of its anchor but not of O, d being 1e13 px.
///
/// Mutations: the range test dropped; its half from O dropped.
#[test]
fn a_loop_out_of_range_is_still_refused() {
    let far = At {
        d: [10_000_000_000_000, 0],
        ..IDENTITY
    };
    for (x, to) in [(1e15, IDENTITY), (1.4e14, far)] {
        let mut path = path_of(&padding(), &IDENTITY);
        path.move_to(x, 0.0).line_to(x, 9.0).line_to(x + 9.0, 4.0);
        let near = Loops::of(&path)
            .unwrap()
            .near(&path, to.l, to.shift, &to.region());
        assert_eq!(near.commands.len(), 3, "{x}");
        let want = clip(&path, FillRule::NonZero, &to).unwrap_err();
        assert_eq!(clip(&near, FillRule::NonZero, &to).unwrap_err(), want);
    }
}

/// The path is copied only when a quarter of its commands or more goes. A
/// coast of 2^20 points across G, one loop, with an islet off it: nothing
/// is copied. 300 commands near and 100 off: 100 of 400 go; with one more
/// near, none.
///
/// Mutations: no least share; the share a half.
#[test]
fn a_small_share_is_not_copied() {
    let near = |path: &Path| match Loops::of(path).unwrap().near(
        path,
        IDENTITY.l,
        IDENTITY.shift,
        &IDENTITY.region(),
    ) {
        Cow::Borrowed(p) => {
            assert!(std::ptr::eq(p, path));
            None
        }
        Cow::Owned(p) => Some(p.commands.len()),
    };
    let mut coast = Path::new();
    coast.move_to(-500.0, 10.0);
    for i in 1..1 << 20 {
        let t = f64::from(i) / f64::from(1 << 20);
        coast.line_to(-500.0 + 1000.0 * t, 10.0 + f64::from(i % 5));
    }
    coast.close();
    Square(-90.0, 0.0, -60.0, 40.0).add(&IDENTITY, &mut coast);
    assert_eq!(coast.commands.len(), (1 << 20) + 1 + 5);
    assert_eq!(near(&coast), None);

    let mut loops = vec![Square(5.0, 5.0, 40.0, 30.0); 60];
    loops.extend(vec![Square(120.0, 3.0, 150.0, 44.0); 20]);
    assert_eq!(near(&path_of(&loops, &IDENTITY)), Some(300));
    loops.push(Alone(6.0, 6.0));
    assert_eq!(near(&path_of(&loops, &IDENTITY)), None);
}

/// The box test by hand, one side at a time, G's edge plus and minus the
/// margin, with an offset and a shift that move the box by (10, −7).
#[test]
fn the_box_test_by_hand() {
    let to = At {
        l: IDENTITY.l,
        shift: [4.0, -2.0],
        d: [6, -5],
    };
    let off = |b: [f64; 4]| {
        let b = [b[0] - 10.0, b[1] + 7.0, b[2] - 10.0, b[3] + 7.0];
        misses(b, to.l, to.shift, &to.region())
    };
    assert!(!off([0.0, 0.0, 9.0, 9.0]));
    assert!(!off([-500.0, -500.0, 500.0, 500.0]));
    assert!(!off([-50.0, 0.0, -33.0, 9.0]) && off([-50.0, 0.0, -33.1, 9.0]));
    assert!(!off([97.0, 0.0, 150.0, 9.0]) && off([97.1, 0.0, 150.0, 9.0]));
    assert!(!off([0.0, -50.0, 9.0, -25.0]) && off([0.0, -50.0, 9.0, -25.1]));
    assert!(!off([0.0, 73.0, 9.0, 99.0]) && off([0.0, 73.1, 9.0, 99.0]));
}

const SMALL: SurfaceSize = SurfaceSize::new(320, 200);

/// 80 squares of side 0.3 at (48.35 + i/2, 38.1 + j/2), i < 10, j < 8,
/// and a triangle at each corner of the 100 × 80 scene, which makes the
/// shape oversized from 328 px a unit on. `hole` adds to each square one
/// of side 0.1 in it.
fn grid(hole: bool) -> String {
    let mut d = String::from("M0 0L1 0L0 1ZM100 80L99 80L100 79Z");
    for i in 0..10 {
        for j in 0..8 {
            let (x, y) = (48.35 + 0.5 * f64::from(i), 38.1 + 0.5 * f64::from(j));
            d.push_str(&format!("M{x:.2} {y:.2}h.3v.3h-.3z"));
            if hole {
                d.push_str(&format!("M{:.2} {:.2}h.1v.1h-.1z", x + 0.1, y + 0.1));
            }
        }
    }
    d
}

fn scene(name: &str, body: &str) -> DemoScene {
    let svg =
        format!(r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 80">{body}</svg>"##);
    load_scene(name, &svg, Home::SceneSize, 0).unwrap()
}

fn grid_scene() -> DemoScene {
    scene(
        "grid",
        &format!(r##"<path d="{}" fill="#204060"/>"##, grid(false)),
    )
}

/// The grid as a fill of each rule and as a group's clip of each rule.
fn mixed_scene() -> DemoScene {
    let (plain, holes) = (grid(false), grid(true));
    scene(
        "mixed",
        &format!(
            r##"<clipPath id="a"><path d="{plain}"/></clipPath>
  <clipPath id="b"><path d="{holes}" clip-rule="evenodd"/></clipPath>
  <rect x="-300" y="-300" width="700" height="700" fill="#e0e0f0"/>
  <path d="{holes}" fill="#2050c0" fill-rule="evenodd" transform="translate(.17 .09)"/>
  <g clip-path="url(#a)" opacity="0.7">
    <circle cx="50" cy="40" r="0.6" fill="#c03020"/>
    <g clip-path="url(#b)"><rect x="0" y="0" width="100" height="80" fill="#20a040"/></g>
  </g>
  <path d="{holes}" fill="#804000" transform="translate(-.11 .21)"/>"##
        ),
    )
}

/// The view with the scene's (50, 40) at the centre of [`SMALL`].
fn deep(scale: f64) -> View {
    View::new(scale, 0.0, [160.0 - scale * 50.0, 100.0 - scale * 40.0]).unwrap()
}

/// The home view, then deep ones: zooms, pans within G and beyond it, a
/// fractional pan, turns.
fn walk(home: View) -> Vec<View> {
    let mut out = vec![home, deep(400.0), deep(420.0), deep(1500.0)];
    let mut v = deep(400.0);
    for d in [[3, 1], [200, 0], [0, -150], [-450, 260]] {
        assert!(v.pan_whole(d));
        out.push(v);
    }
    assert!(v.pan_by([0.25, -0.4]));
    out.push(v);
    let mut v = deep(700.0);
    for _ in 0..4 {
        assert!(v.rotate_about(0.7, [150.0, 90.0]));
        out.push(v);
    }
    out
}

/// One frame of `scene` at [`SMALL`], its pixels, and its stale rasters
/// released.
fn frame(
    scene: &DemoScene,
    view: &View,
    p: Preparation,
    r: &mut CpuRenderer,
    cache: &mut RasterCache,
) -> (Built, Vec<u8>) {
    frame_at(scene, view, p, SMALL, r, cache)
}

fn frame_at(
    scene: &DemoScene,
    view: &View,
    p: Preparation,
    size: SurfaceSize,
    r: &mut CpuRenderer,
    cache: &mut RasterCache,
) -> (Built, Vec<u8>) {
    let b = match p {
        Preparation::First => build_frame_guarded(scene, view, size, scene.background, r, cache),
        Preparation::Second => {
            build_frame_second(scene, view, size, scene.background, r, cache).map(|b| b.0)
        }
    }
    .unwrap();
    let out = pixels(r, &b.frame);
    for id in &b.stale {
        r.release(*id).unwrap();
    }
    (b, out)
}

fn home(scene: &DemoScene) -> View {
    View::home(scene.home, (SMALL.width, SMALL.height)).unwrap()
}

/// Frames of the mixed scene, fills and group clips of both rules, built
/// with the loops and with every fill's loops taken away: the same
/// frames, pixels and counters but [`Built::segments`], which is lower
/// where a loop is left out.
#[test]
fn frames_are_the_same_with_and_without() {
    let scene = mixed_scene();
    for p in [Preparation::First, Preparation::Second] {
        let mut a = (CpuRenderer::new(), RasterCache::new());
        let mut b = (CpuRenderer::new(), RasterCache::new());
        let (mut fewer, mut clipped) = (0, 0);
        for (n, v) in walk(home(&scene)).iter().enumerate() {
            if n > 0 {
                // From the second frame on the cache knows the scene.
                for &id in scene.desc.fills.keys() {
                    b.1.loops.of.insert(id, None);
                }
            }
            let what = format!("{p:?} view {n}");
            let (x, px) = frame(&scene, v, p, &mut a.0, &mut a.1);
            let (y, py) = frame(&scene, v, p, &mut b.0, &mut b.1);
            assert!(x.frame == y.frame, "{what}: the frames differ");
            assert!(px == py, "{what}: the pixels differ");
            assert_eq!(
                (
                    x.prepared,
                    x.culled,
                    x.clipped,
                    x.shortened,
                    x.reguarded,
                    x.stale
                ),
                (
                    y.prepared,
                    y.culled,
                    y.clipped,
                    y.shortened,
                    y.reguarded,
                    y.stale
                ),
                "{what}"
            );
            assert!(x.segments <= y.segments, "{what}: more segments");
            fewer += usize::from(x.segments < y.segments);
            clipped += usize::from(x.clipped >= 5);
        }
        assert!(b.1.loops.of.values().all(Option::is_none));
        assert_eq!(a.1.loops.of.values().flatten().count(), 4, "{p:?}");
        assert!(fewer >= 10 && clipped >= 10, "{p:?}: {fewer} {clipped}");
    }
}

/// The clipped frame against the whole fills prepared as specified, where
/// R17 still takes them: the grid at 400 and 420 px a unit, 2^14 to 2^15
/// px from its anchor.
#[test]
fn frames_equal_unclipped() {
    let scene = grid_scene();
    let mut r = CpuRenderer::new();
    let mut whole = CpuRenderer::new();
    for scale in [400.0, 420.0] {
        let v = deep(scale);
        let (b, got) = frame(
            &scene,
            &v,
            Preparation::First,
            &mut r,
            &mut RasterCache::new(),
        );
        assert_eq!(b.clipped, 1);
        let w = build_frame(
            &scene,
            &v,
            SMALL,
            scene.background,
            &mut whole,
            &mut RasterCache::new(),
        )
        .unwrap();
        assert!(got == pixels(&mut whole, &w.frame), "{scale}");
    }
}

/// How much a frame walks, by hand. At 400 px a unit G is the scene's
/// (49.2, 39.5) to (50.8, 40.5): the squares from x = 49.35, 49.85 and
/// 50.35 and y = 39.6 and 40.1 lie in it, their neighbours 20 or 40 px
/// off it, so the fill has 6 squares' 24 segments of the grid's 326.
/// 40 px to the left and 240 up, the last pan far enough to make G again,
/// G is (49.3, 40.1) to (50.9, 41.1). The squares at x = 48.85 are 60 px
/// off it and those at y = 39.6 80 px; the others near, by row:
///
/// - y = 40.1, tops on G's edge: three with 4 segments each; the one at x
///   = 50.85, cut by G's right edge, has its bottom and left side, and
///   three on the border back to its bottom's start: 5.
/// - y = 40.6: three with 4; the one at 50.85 has its top, bottom and left
///   side and three to go round along the border: 6.
/// - y = 41.1, tops on G's lower edge, so near but with nothing kept: four
///   projections, a line there and back: 2 each.
///
/// 12 + 5 + 12 + 6 + 8 = 43.
///
/// Mutations: no loop ever misses G; one side's test dropped.
#[test]
fn only_the_loops_near_are_walked() {
    let scene = grid_scene();
    for p in [Preparation::First, Preparation::Second] {
        let (mut r, mut cache) = (CpuRenderer::new(), RasterCache::new());
        let mut v = deep(400.0);
        let (b, _) = frame(&scene, &v, p, &mut r, &mut cache);
        assert_eq!((b.clipped, b.segments), (1, 24), "{p:?}");
        assert!(v.pan_whole([-40, -240]));
        let (b, _) = frame(&scene, &v, p, &mut r, &mut cache);
        assert!(b.reguarded);
        let (fill, f) = scene.desc.fills.iter().next().unwrap();
        let loops = cache.loops.of[fill].as_ref().unwrap();
        assert_eq!((loops.boxes.len(), f.path.commands.len()), (82, 408));
        assert_eq!(b.segments, 43, "{p:?}");
    }
}

/// A scene none of whose fills is clipped finds no loops, whatever the
/// view; nor does a path below the size when it is.
///
/// Mutation: the loops found for a fill that is prepared whole.
#[test]
fn nothing_clipped_nothing_kept() {
    let scene = mixed_scene();
    for p in [Preparation::First, Preparation::Second] {
        let (mut r, mut cache) = (CpuRenderer::new(), RasterCache::new());
        let mut v = home(&scene);
        for step in 0..6 {
            assert!(v.zoom_about(1.3, [120.0, 90.0]) && v.rotate_about(0.2, [10.0, 0.0]));
            assert!(v.pan_whole([90 * (step % 2), 0]));
            let (b, _) = frame(&scene, &v, p, &mut r, &mut cache);
            assert_eq!(b.clipped, 0);
        }
        assert_eq!(cache.loops.of.capacity(), 0, "{p:?}");
    }
    let plain = scene_of_rect();
    let (mut r, mut cache) = (CpuRenderer::new(), RasterCache::new());
    let v = deep(400.0);
    let (b, _) = frame(&plain, &v, Preparation::Second, &mut r, &mut cache);
    assert_eq!(b.clipped, 1);
    assert!(cache.loops.of.values().all(Option::is_none));
}

fn scene_of_rect() -> DemoScene {
    scene(
        "rect",
        r##"<rect width="100" height="80" fill="#e0e0f0"/>"##,
    )
}

/// The loops go with the scene's rasters: at a clear, at a renderer
/// switch, and when the cache is given another scene without a clear,
/// whose fills have the same ids.
///
/// Mutations: `take_all` leaves them; another scene leaves them.
#[test]
fn released_with_the_scene() {
    let scene = grid_scene();
    for p in [Preparation::First, Preparation::Second] {
        let mut s = Stage::with_preparation(RendererKind::Cpu, p).unwrap();
        let held = |s: &Stage| s.cache().loops.of.values().flatten().count();
        let build = |s: &mut Stage, v: &View| s.build(&scene, v, SMALL, scene.background).unwrap();
        build(&mut s, &deep(400.0));
        assert_eq!(held(&s), 1);
        build(&mut s, &deep(420.0));
        build(&mut s, &home(&scene));
        assert_eq!(held(&s), 1, "kept while the scene is");
        s.clear().unwrap();
        assert_eq!(s.cache().loops.of.capacity(), 0, "after a clear");
        build(&mut s, &deep(400.0));
        assert_eq!(held(&s), 1);
        s.switch(RendererKind::Cpu).unwrap();
        assert_eq!(s.cache().loops.of.capacity(), 0, "after a switch");
    }

    // Another scene, its only fill the same id, a longer path whose
    // squares are elsewhere.
    let other = scene_with_ids_of(&scene);
    let (mut r, mut cache) = (CpuRenderer::new(), RasterCache::new());
    frame(&scene, &deep(400.0), Preparation::First, &mut r, &mut cache);
    let v = deep(401.0);
    let (_, got) = frame(&other, &v, Preparation::First, &mut r, &mut cache);
    let mut fresh = (CpuRenderer::new(), RasterCache::new());
    let (_, want) = frame(&other, &v, Preparation::First, &mut fresh.0, &mut fresh.1);
    assert!(got == want, "the other scene drawn with the first's loops");
    assert_eq!(
        cache
            .loops
            .of
            .values()
            .flatten()
            .next()
            .unwrap()
            .boxes
            .len(),
        162
    );
}

fn scene_with_ids_of(a: &DemoScene) -> DemoScene {
    let b = scene(
        "grid",
        &format!(r##"<path d="{}" fill="#204060"/>"##, grid(true)),
    );
    let ids = |s: &DemoScene| s.desc.fills.keys().copied().collect::<Vec<FillId>>();
    assert_eq!(ids(a), ids(&b));
    b
}

/// Paris loaded as the bench loads it, and its home view, at `size`;
/// `None`, with a skip line naming `test`, when the file (not in git) is
/// missing.
fn paris(test: &str, size: SurfaceSize) -> Option<(DemoScene, View)> {
    let var = std::env::var_os("SPINEXT_BENCH_SCENES");
    let bytes = match read_bench(&PARIS, var.as_deref()) {
        Ok((b, _)) => b,
        Err(e) => {
            println!("SKIPPED: {test}: {e}");
            return None;
        }
    };
    let text = String::from_utf8(bytes).unwrap();
    let first = load_scene(PARIS.name, &text, PARIS.home, 0).unwrap();
    let home = View::home(first.home, (size.width, size.height)).unwrap();
    let scene = match stroke_level(home.scale) {
        level if level != 0 && PARIS.strokes => {
            load_scene(PARIS.name, &text, PARIS.home, level).unwrap()
        }
        _ => first,
    };
    Some((scene, home))
}

/// Paris's deep zoom at 1280 × 800, the bench's two views, with the loops
/// and without: the same frames, pixels and counters, and of the more than
/// 60,000 commands of the fills with loops less than a twentieth walked.
#[test]
fn paris_deep_zoom_is_the_same() {
    let size = SurfaceSize::new(1280, 800);
    let Some((scene, home)) = paris("paris_deep_zoom_is_the_same", size) else {
        return;
    };
    let views = scripted_views(BenchKind::DeepZoom, home, (size.width, size.height)).unwrap();
    let mut with = (CpuRenderer::new(), RasterCache::new());
    let mut without = (CpuRenderer::new(), RasterCache::new());
    let build = |v: &View, s: &mut (CpuRenderer, RasterCache)| {
        let (r, c) = s;
        let (b, _) = build_frame_second(&scene, v, size, scene.background, r, c).unwrap();
        for id in &b.stale {
            r.release(*id).unwrap();
        }
        let out = pixels(r, &b.frame);
        (b, out)
    };
    // The cache knows the scene from its first frame on.
    build(&views[1], &mut with);
    build(&views[1], &mut without);
    assert!(with.1.loops.of.len() > 20, "{}", with.1.loops.of.len());
    for l in without.1.loops.of.values_mut() {
        *l = None;
    }
    for v in views {
        let (x, px) = build(&v, &mut with);
        let (y, py) = build(&v, &mut without);
        assert!(x.frame == y.frame && px == py);
        assert_eq!(
            (x.prepared, x.culled, x.clipped, x.shortened),
            (y.prepared, y.culled, y.clipped, y.shortened)
        );
        assert!(x.segments < y.segments);
        // The commands of the fills with loops, and those of the loops
        // walked, each fill placed as the builder places it in a new G.
        let g = Guard::around(&v, (size.width, size.height));
        let m = v.matrix();
        let l = [[m[0][0], m[0][1]], [m[1][0], m[1][1]]];
        let (mut all, mut walked) = (0, 0);
        for i in &scene.desc.frame.instances {
            let Some(Some(loops)) = with.1.loops.of.get(&i.fill) else {
                continue;
            };
            let a = scene.anchors[&i.fill];
            let p = place(&v, [a[0] + f64::from(i.dx), a[1] + f64::from(i.dy)]).unwrap();
            let region = Region {
                guard: g.rect(&v).unwrap(),
                origin: g.origin(&v).unwrap(),
                offset: p.offset,
            };
            let path = &scene.desc.fills[&i.fill].path;
            all += path.commands.len();
            let near = loops.near(path, l, v.inverse_linear(p.phase), &region);
            walked += near.commands.len();
        }
        println!(
            "paris deep zoom: {} fills clipped; {walked} of {all} commands walked; {} segments, \
             {} without the loops",
            x.clipped, x.segments, y.segments
        );
        assert!(all > 60_000 && walked * 20 < all, "{walked} of {all}");
    }
}

/// A shape and a group's clip, both the grid, over a rectangle, with a
/// rectangle in the group.
fn emptied_scene() -> DemoScene {
    let d = grid(false);
    scene(
        "emptied",
        &format!(
            r##"<clipPath id="a"><path d="{d}"/></clipPath>
  <rect x="-300" y="-300" width="700" height="700" fill="#e0e0f0"/>
  <path d="{d}" fill="#2050c0"/>
  <g clip-path="url(#a)" opacity="0.7">
    <rect x="-100" y="-100" width="300" height="300" fill="#c03020"/>
  </g>"##
        ),
    )
}

/// One frame of `scene` on `stage`: what it built and its pixels, in place
/// on `metal`.
fn on_stage(stage: &mut Stage, scene: &DemoScene, v: &View, size: SurfaceSize) -> (Built, Vec<u8>) {
    let b = stage.build(scene, v, size, scene.background).unwrap();
    let out = match stage.renderer() {
        DemoRenderer::Metal(m) => {
            let token = m
                .render_in_place(&b.frame, TileSize::T16, &b.frame.damage)
                .unwrap();
            token.pixels()
        }
        r => {
            let mut target = Target::new(size);
            r.renderer()
                .render(&b.frame, TileSize::T16, &mut target)
                .unwrap();
            target.into_bytes()
        }
    };
    stage.release(&b.stale).unwrap();
    (b, out)
}

/// Frames with loops left out on `cpu`, `simd` and `metal` have the bytes
/// of `cpu` with every loop walked: the grid scenes, one view of them in a
/// gap beside a row of squares, 0.2 units or 1,600 px wide, where a shape and
/// a group's clip that G meets are left with no segment at all (the two
/// rectangles, all round G, have 4 each); and Paris's deep zoom.
///
/// Mutation: loops up to 100 px inside G's edges left out.
#[test]
fn gpu_skipped_loops_on_every_renderer() {
    let test = "gpu_skipped_loops_on_every_renderer";
    let mut kinds = vec![RendererKind::Cpu, RendererKind::Simd];
    if std::env::var_os("SPINEXT_REQUIRE_METAL").is_some() {
        kinds.push(RendererKind::Metal);
    } else {
        println!("SKIPPED: {test} (metal part): SPINEXT_REQUIRE_METAL is not set");
    }
    let gap = View::new(
        8000.0,
        0.0,
        [160.0 - 8000.0 * 49.75, 100.0 - 8000.0 * 40.25],
    )
    .unwrap();
    let mut cases = vec![
        ("emptied", emptied_scene(), SMALL, vec![deep(400.0), gap]),
        ("mixed", mixed_scene(), SMALL, {
            let scene = mixed_scene();
            walk(home(&scene)).split_off(1)
        }),
    ];
    let large = SurfaceSize::new(1280, 800);
    if let Some((scene, home)) = paris(test, large) {
        let views = scripted_views(BenchKind::DeepZoom, home, (1280, 800)).unwrap();
        cases.push(("paris", scene, large, views.to_vec()));
    }
    for (name, scene, size, views) in &cases {
        for p in [Preparation::First, Preparation::Second] {
            let mut stages: Vec<Stage> = kinds
                .iter()
                .map(|&k| Stage::with_preparation(k, p).unwrap())
                .collect();
            let mut whole = (CpuRenderer::new(), RasterCache::new());
            // Its cache knows the scene from the first frame on.
            frame_at(scene, &views[1], p, *size, &mut whole.0, &mut whole.1);
            for &id in scene.desc.fills.keys() {
                whole.1.loops.of.insert(id, None);
            }
            for (n, v) in views.iter().enumerate() {
                let what = format!("{name}, {p:?}, view {n}");
                let (w, want) = frame_at(scene, v, p, *size, &mut whole.0, &mut whole.1);
                for s in &mut stages {
                    let (b, got) = on_stage(s, scene, v, *size);
                    assert!(got == want, "{what}: {:?} differs", s.kind());
                    assert!(b.segments < w.segments, "{what}: no loop left out");
                    if *name == "emptied" && n == 1 {
                        assert_eq!((b.clipped, b.segments), (4, 8), "{what}");
                    }
                }
            }
        }
    }
}
