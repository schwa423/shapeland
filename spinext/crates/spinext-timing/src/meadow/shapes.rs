// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the meadow is drawn with: affine maps, the outlines its art is
//! made of, and a drawing, a list of fills and groups in paint order. y
//! grows downwards, and every outline runs clockwise on the screen, so
//! that overlapping parts of one path add up under the non-zero rule.

use std::f64::consts::TAU;

use spinext_core::{Color, Path, Point, Transform};

/// x' = m₀x + m₁y + t₀, y' = m₂x + m₃y + t₁.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine {
    /// The linear part, by rows.
    pub m: [f64; 4],
    /// The translation.
    pub t: [f64; 2],
}

impl Affine {
    /// The identity.
    pub const ID: Affine = Affine {
        m: [1.0, 0.0, 0.0, 1.0],
        t: [0.0, 0.0],
    };

    /// The image of (x, y).
    pub fn apply(self, [x, y]: [f64; 2]) -> [f64; 2] {
        let [a, b, c, d] = self.m;
        [a * x + b * y + self.t[0], c * x + d * y + self.t[1]]
    }

    /// `inner`, then `self`.
    pub fn over(self, inner: Affine) -> Affine {
        let [a, b, c, d] = self.m;
        let [e, f, g, h] = inner.m;
        Affine {
            m: [a * e + b * g, a * f + b * h, c * e + d * g, c * f + d * h],
            t: self.apply(inner.t),
        }
    }

    /// The origin moved to (x, y).
    pub fn at(self, x: f64, y: f64) -> Affine {
        Affine {
            m: self.m,
            t: self.apply([x, y]),
        }
    }

    /// The axes scaled about the origin.
    pub fn scale(self, sx: f64, sy: f64) -> Affine {
        let [a, b, c, d] = self.m;
        Affine {
            m: [a * sx, b * sy, c * sx, d * sy],
            t: self.t,
        }
    }

    /// Turned about the origin by `angle` radians, clockwise on the screen.
    pub fn turn(self, angle: f64) -> Affine {
        let (sin, cos) = angle.sin_cos();
        self.over(Affine {
            m: [cos, -sin, sin, cos],
            t: [0.0; 2],
        })
    }

    /// The linear part as the renderers take it.
    pub fn linear(self) -> Transform {
        let [a, b, c, d] = self.m;
        Transform::new(a, b, c, d)
    }
}

/// A shape: a path of [`Shapes`] by its index.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Shape(pub usize);

/// The paths of the meadow, filled with the non-zero rule.
#[derive(Clone, Debug, Default)]
pub struct Shapes {
    /// Each shape's path.
    pub paths: Vec<Path>,
}

impl Shapes {
    /// Adds the outline `o`.
    pub fn add(&mut self, o: Outline) -> Shape {
        self.paths.push(o.0);
        Shape(self.paths.len() - 1)
    }
}

/// The distance of a cubic's control points from its ends for a quarter of
/// a circle of radius 1.
const KAPPA: f64 = 0.552_284_749_830_793_6;

/// An outline under construction.
#[derive(Clone, Debug, Default)]
pub struct Outline(pub Path);

impl Outline {
    /// An empty outline.
    pub fn new() -> Outline {
        Outline::default()
    }

    /// Starts a contour at (x, y).
    pub fn m(mut self, x: f64, y: f64) -> Self {
        self.0.move_to(x, y);
        self
    }

    /// A line to (x, y).
    pub fn l(mut self, x: f64, y: f64) -> Self {
        self.0.line_to(x, y);
        self
    }

    /// A quadratic by (a, b) to (x, y).
    pub fn q(mut self, a: f64, b: f64, x: f64, y: f64) -> Self {
        self.0.quad_to(Point::new(a, b), Point::new(x, y));
        self
    }

    /// A cubic by `c1` and `c2` to `p`.
    pub fn c(mut self, c1: [f64; 2], c2: [f64; 2], p: [f64; 2]) -> Self {
        let [c1, c2, p] = [c1, c2, p].map(|[x, y]| Point::new(x, y));
        self.0.cubic_to(c1, c2, p);
        self
    }

    /// Closes the contour.
    pub fn z(mut self) -> Self {
        self.0.close();
        self
    }

    /// The circle of radius 1 under `a`, which must keep the orientation.
    pub fn oval(self, a: Affine) -> Self {
        let p = |x: f64, y: f64| a.apply([x, y]);
        let [x, y] = p(1.0, 0.0);
        self.m(x, y)
            .c(p(1.0, KAPPA), p(KAPPA, 1.0), p(0.0, 1.0))
            .c(p(-KAPPA, 1.0), p(-1.0, KAPPA), p(-1.0, 0.0))
            .c(p(-1.0, -KAPPA), p(-KAPPA, -1.0), p(0.0, -1.0))
            .c(p(KAPPA, -1.0), p(1.0, -KAPPA), p(1.0, 0.0))
            .z()
    }

    /// A circle about (x, y).
    pub fn circle(self, [x, y, r]: [f64; 3]) -> Self {
        self.oval(Affine::ID.at(x, y).scale(r, r))
    }

    /// Circles, (x, y, r) each.
    pub fn circles(self, of: &[[f64; 3]]) -> Self {
        of.iter().fold(self, |o, &c| o.circle(c))
    }

    /// The box (x0, y0) to (x1, y1), its corners rounded by `r`.
    pub fn slab(self, [x0, y0, x1, y1]: [f64; 4], r: f64) -> Self {
        let k = r * (1.0 - KAPPA);
        self.m(x0 + r, y0)
            .l(x1 - r, y0)
            .c([x1 - k, y0], [x1, y0 + k], [x1, y0 + r])
            .l(x1, y1 - r)
            .c([x1, y1 - k], [x1 - k, y1], [x1 - r, y1])
            .l(x0 + r, y1)
            .c([x0 + k, y1], [x0, y1 - k], [x0, y1 - r])
            .l(x0, y0 + r)
            .c([x0, y0 + k], [x0 + k, y0], [x0 + r, y0])
            .z()
    }

    /// A leaf from the origin to (length, 0), `width` across, under `a`.
    pub fn leaf(self, a: Affine, length: f64, width: f64) -> Self {
        let p = |x: f64, y: f64| a.apply([x * length, y * width]);
        let [x, y] = p(0.0, 0.0);
        self.m(x, y)
            .c(p(0.2, -0.75), p(0.7, -0.6), p(1.0, 0.0))
            .c(p(0.7, 0.6), p(0.2, 0.75), p(0.0, 0.0))
            .z()
    }

    /// A petalled ring: `n` ovals `long` by `wide` (their radii), their
    /// centres at the distance `out` from the origin.
    pub fn petals(self, n: usize, out: f64, long: f64, wide: f64) -> Self {
        (0..n).fold(self, |o, i| {
            let a = Affine::ID.turn(TAU * i as f64 / n as f64);
            o.oval(a.at(out, 0.0).scale(long, wide))
        })
    }

    /// A star of `n` rounded points between the radii `inner` and `outer`,
    /// one of them up.
    pub fn star(self, n: usize, outer: f64, inner: f64) -> Self {
        let corner = |i: usize| {
            let r = if i.is_multiple_of(2) { outer } else { inner };
            let (sin, cos) = (TAU * (i as f64 / (2 * n) as f64 - 0.25)).sin_cos();
            [r * cos, r * sin]
        };
        // From a point near the corner before to one near the next.
        let mix =
            |a: [f64; 2], b: [f64; 2], t: f64| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
        let [x, y] = mix(corner(0), corner(1), 0.3);
        let o = (1..2 * n).fold(self.m(x, y), |o, i| {
            let [cx, cy] = corner(i);
            let t = if i.is_multiple_of(2) { 0.3 } else { 0.15 };
            let ([ax, ay], [bx, by]) = (
                mix(corner(i), corner(i - 1), t),
                mix(corner(i), corner(i + 1), t),
            );
            o.l(ax, ay).q(cx, cy, bx, by)
        });
        let ([ax, ay], [cx, cy]) = (mix(corner(0), corner(2 * n - 1), 0.3), corner(0));
        o.l(ax, ay).q(cx, cy, x, y).z()
    }

    /// A hill about x = 0: a bell `h` high whose foot is `a` to either
    /// side, on a block `depth` deep.
    pub fn bell(self, a: f64, h: f64, depth: f64) -> Self {
        self.m(-a, 0.0)
            .c([-BELL[0] * a, 0.0], [-BELL[1] * a, -h], [0.0, -h])
            .c([BELL[1] * a, -h], [BELL[0] * a, 0.0], [a, 0.0])
            .l(a, depth)
            .l(-a, depth)
            .z()
    }

    /// A strip from (0, 0) to (width, height) whose lower edge hangs in
    /// scallops `pitch` wide, `depth` deep, every second one half as deep
    /// again. The width is a whole number of pairs of them.
    pub fn fringe(self, width: f64, height: f64, pitch: f64, depth: f64) -> Self {
        let n = (width / pitch).round() as usize;
        let o = self.m(0.0, 0.0).l(width, 0.0).l(width, height);
        let o = (0..n).rev().fold(o, |o, i| {
            let d = height + depth * if i % 2 == 0 { 1.33 } else { 2.0 };
            let (x0, x1) = (i as f64 * pitch, (i + 1) as f64 * pitch);
            let k = 0.12 * pitch;
            o.c([x1 - k, d], [x0 + k, d], [x0, height])
        });
        o.z()
    }

    /// What is below a smooth curve near y(x) from 0 to `width`, down to
    /// `bottom`.
    pub fn below(self, width: f64, step: f64, bottom: f64, y: impl Fn(f64) -> f64) -> Self {
        let n = (width / step).ceil() as usize;
        let mut o = self.m(0.0, y(0.0));
        for i in 0..n {
            let (x, next) = (i as f64 * step, (i + 1) as f64 * step);
            let mid = (x + next) / 2.0;
            // The middle's height is met, the ends' are the controls.
            o = o.q(x, y(x), mid, (y(x) + y(next)) / 2.0);
        }
        let end = n as f64 * step;
        o.l(end, y(end)).l(end, bottom).l(0.0, bottom).z()
    }

    /// Blades of grass on y = 0: (x, height, lean, half width) each.
    pub fn blades(self, of: &[[f64; 4]]) -> Self {
        of.iter().fold(self, |o, &[x, h, lean, w]| {
            o.m(x - w, 4.0)
                .q(x - w + 0.1 * lean, -0.6 * h, x + lean, -h)
                .q(x + w + 0.35 * lean, -0.5 * h, x + w, 4.0)
                .z()
        })
    }

    /// A smile: a crescent from (-w, 0) to (w, 0) hanging `h` down, `t`
    /// thick in the middle, its ends rounded.
    pub fn smile(self, w: f64, h: f64, t: f64) -> Self {
        let r = 0.42 * t;
        self.circle([-w, 0.0, r])
            .circle([w, 0.0, r])
            .m(-w, -r)
            .q(0.0, 2.0 * h - t, w, -r)
            .l(w, r)
            .q(0.0, 2.0 * h + t, -w, r)
            .z()
    }
}

/// The control points of a [`Outline::bell`]'s side, shares of its half
/// width.
const BELL: [f64; 2] = [0.5, 0.42];

/// How high a [`Outline::bell`] of half width `a` and height `h` is at `x`
/// from its middle; 0 beyond its foot.
pub fn bell_height(a: f64, h: f64, x: f64) -> f64 {
    let x = (x.abs() / a).min(1.0);
    // From the foot (u = 0, x = 1) to the top (u = 1, x = 0).
    let along = |u: f64| {
        let v = 1.0 - u;
        v * v * v + 3.0 * v * v * u * BELL[0] + 3.0 * v * u * u * BELL[1]
    };
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..40 {
        let mid = (lo + hi) / 2.0;
        if along(mid) > x { lo = mid } else { hi = mid }
    }
    h * lo * lo * (3.0 - 2.0 * lo)
}

/// One step of a [`Drawing`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Op {
    /// A shape filled.
    Fill {
        /// The shape.
        shape: Shape,
        /// Where it goes.
        at: Affine,
        /// Its colour, opaque.
        color: Color,
        /// Its opacity.
        opacity: u8,
    },
    /// Opens a group, which lasts to its [`Op::End`].
    Group {
        /// Its opacity.
        opacity: u8,
        /// What it is clipped to.
        clip: Option<(Shape, Affine)>,
    },
    /// Closes the last group opened.
    End,
}

/// Fills and groups in paint order.
#[derive(Clone, Debug, Default)]
pub struct Drawing {
    /// The steps.
    pub ops: Vec<Op>,
}

impl Drawing {
    /// Fills `shape` at `at`.
    pub fn fill(&mut self, shape: Shape, at: Affine, color: Color) {
        self.faint(shape, at, color, 255);
    }

    /// Fills `shape` at `at` with an opacity; nothing at 0.
    pub fn faint(&mut self, shape: Shape, at: Affine, color: Color, opacity: u8) {
        if opacity > 0 {
            self.ops.push(Op::Fill {
                shape,
                at,
                color,
                opacity,
            });
        }
    }

    /// Opens a group clipped to `shape`.
    pub fn inside(&mut self, shape: Shape, at: Affine) {
        let clip = Some((shape, at));
        self.ops.push(Op::Group { opacity: 255, clip });
    }

    /// Opens a group of the opacity `opacity`.
    pub fn group(&mut self, opacity: u8) {
        let clip = None;
        self.ops.push(Op::Group { opacity, clip });
    }

    /// Closes the last group opened.
    pub fn end(&mut self) {
        self.ops.push(Op::End);
    }

    /// `shape` in three tones, each inside it: all of it in the first, then
    /// itself moved by `by` in the second and by twice as much in the
    /// third.
    pub fn toned(&mut self, shape: Shape, at: Affine, tones: [Color; 3], by: [f64; 2]) {
        self.fill(shape, at, tones[0]);
        self.inside(shape, at);
        self.fill(shape, at.at(by[0], by[1]), tones[1]);
        self.fill(shape, at.at(2.0 * by[0], 2.0 * by[1]), tones[2]);
        self.end();
    }
}

/// The opaque colour 0xRRGGBB.
pub const fn rgb(v: u32) -> Color {
    Color::new((v >> 16) as u8, (v >> 8) as u8, v as u8, 255)
}

/// A number in [0, 1) that looks random, the same for the same `i`.
pub fn hash(i: u64) -> f64 {
    let mut z = i.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
}
