// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Seeded generators of fills, frames, scenes and frame sequences.
//!
//! Every generator is a deterministic function of a `u64` seed, through
//! [`Rng`]. For surfaces up to 1024 pixels on a side, generated fills
//! stay within R7's limits (every transformed control point within 30000
//! pixels of the origin), and generated frames are valid (R7, R12 to R15)
//! once each fill is given a known raster.
//!
//! - [`fill`] and [`fills`]: convex and self-intersecting polygons, quadratic
//!   and cubic outlines, several subpaths, shapes much smaller than a pixel
//!   or far larger than the surface, shapes partly or wholly off the
//!   surface, and degenerate ones, under varied linear transforms.
//! - [`frame`] and [`scene`]: varied offsets, clips, colours, opacities,
//!   groups nested to random depth, and repeated fills.
//! - [`sequence`]: a scene and steps that change it ([`StepKind`]), each
//!   with damage covering everything it changed.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use spinext_core::{
    Color, Fill, FillRule, Group, Path, PathCommand, Point, Rect, SurfaceSize, Transform,
};

use crate::rng::Rng;
use crate::scene::{
    FillId, FrameDesc, InstanceDesc, SceneDesc, fill_bounds, instance_bounds, intersect, map_points,
};

/// The deepest group nesting R7 allows.
const MAX_DEPTH: usize = spinext_core::limits::MAX_GROUP_DEPTH;

/// Instances a sequence step will not add beyond.
const MAX_SEQUENCE_INSTANCES: usize = 24;

// ------------------------------------------------------------------ numbers

/// True with probability 1/n.
fn one_in(rng: &mut Rng, n: usize) -> bool {
    rng.below(n) == 0
}

fn pick<T: Copy>(rng: &mut Rng, items: &[T]) -> T {
    items[rng.below(items.len())]
}

// -------------------------------------------------------------------- fills

/// The kinds of fill [`fill`] makes, chosen with equal weight.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum FillKind {
    /// A convex polygon.
    Convex,
    /// A self-intersecting polygon (a star or shuffled vertices).
    SelfIntersecting,
    /// A closed outline of quadratic curves.
    Quadratic,
    /// A closed outline of cubic curves, some with loops.
    Cubic,
    /// Two to four subpaths of mixed kinds, some without `Close`.
    Subpaths,
    /// A shape much smaller than a pixel.
    Tiny,
    /// A shape far larger than the surface.
    Huge,
    /// An empty path, a single point, collinear points, or vertices that
    /// round to one point.
    Degenerate,
}

impl FillKind {
    /// Every kind.
    pub const ALL: [Self; 8] = [
        Self::Convex,
        Self::SelfIntersecting,
        Self::Quadratic,
        Self::Cubic,
        Self::Subpaths,
        Self::Tiny,
        Self::Huge,
        Self::Degenerate,
    ];
}

/// Where [`fill`] puts a shape relative to the surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Placement {
    /// Centred on a random point of the surface.
    Inside,
    /// Centred on a random point of the surface's edge.
    PartlyOff,
    /// Beside the surface: [`fill_bounds`] does not meet it. A singular
    /// transform is replaced by the identity when `clear_of_surface()`
    /// has to move the fill.
    WhollyOff,
}

/// A random linear transform: identity, scales, rotations, shears,
/// reflections, general matrices, and sometimes a singular one (R22).
fn transform(rng: &mut Rng) -> Transform {
    match rng.below(8) {
        0 => Transform::IDENTITY,
        1 => Transform::scale(rng.uniform(0.25, 3.0)),
        2 => Transform::new(rng.uniform(0.25, 3.0), 0.0, 0.0, rng.uniform(0.25, 3.0)),
        3 => {
            let a = rng.uniform(0.0, std::f64::consts::TAU);
            let s = rng.uniform(0.5, 2.0);
            Transform::new(s * a.cos(), -s * a.sin(), s * a.sin(), s * a.cos())
        }
        4 => Transform::new(1.0, rng.uniform(-1.5, 1.5), rng.uniform(-0.5, 0.5), 1.0),
        5 => Transform::new(-rng.uniform(0.5, 2.0), 0.0, 0.0, rng.uniform(0.5, 2.0)),
        6 => {
            let mut m;
            loop {
                m = Transform::new(
                    rng.uniform(-2.0, 2.0),
                    rng.uniform(-2.0, 2.0),
                    rng.uniform(-2.0, 2.0),
                    rng.uniform(-2.0, 2.0),
                );
                if determinant(m).abs() > 0.1 {
                    break m;
                }
            }
        }
        _ => {
            if one_in(rng, 4) {
                Transform::new(0.0, 0.0, 0.0, 0.0)
            } else {
                let (a, b) = (rng.uniform(-2.0, 2.0), rng.uniform(-2.0, 2.0));
                let k = rng.uniform(-1.5, 1.5);
                Transform::new(a, b, k * a, k * b)
            }
        }
    }
}

/// Below this |determinant| a transform counts as singular: [`units_for`]
/// and [`translated_fill`] do not invert it. [`transform`]'s singular
/// transforms (zero, or rank one) have determinants of 0 up to rounding,
/// a few times 10⁻¹⁵ at most, and its invertible ones have determinants
/// of at least 1/16, so any threshold between the two separates them;
/// this one leaves a wide margin on both sides.
const SINGULAR_DETERMINANT: f64 = 1e-9;

fn determinant(m: Transform) -> f64 {
    m.m00 * m.m11 - m.m01 * m.m10
}

/// The largest |entry| of the transform, a bound on how far it moves a
/// point of unit size along either axis, up to a factor 2.
fn norm(m: Transform) -> f64 {
    [m.m00, m.m01, m.m10, m.m11]
        .into_iter()
        .fold(0.0, |a, v| a.max(v.abs()))
}

/// Path units that the transform maps to the pixel offset (cx, cy). For
/// a singular transform, which has no inverse, a point that it maps no
/// farther from the origin than (cx, cy) along either axis.
fn units_for(m: Transform, cx: f64, cy: f64) -> (f64, f64) {
    let det = determinant(m);
    if det.abs() < SINGULAR_DETERMINANT {
        let s = 2.0 * norm(m).max(1.0);
        (cx / s, cy / s)
    } else {
        (
            (m.m11 * cx - m.m01 * cy) / det,
            (-m.m10 * cx + m.m00 * cy) / det,
        )
    }
}

/// `n` points on a circle of radius `r` around `c`, from a random angle.
fn circle(rng: &mut Rng, n: usize, r: f64, c: (f64, f64)) -> Vec<Point> {
    let a0 = rng.uniform(0.0, std::f64::consts::TAU);
    (0..n)
        .map(|i| {
            let a = a0 + std::f64::consts::TAU * i as f64 / n as f64;
            Point::new(c.0 + r * a.cos(), c.1 + r * a.sin())
        })
        .collect()
}

fn polygon(path: &mut Path, points: &[Point], close: bool) {
    path.commands.push(PathCommand::MoveTo(points[0]));
    for &p in &points[1..] {
        path.commands.push(PathCommand::LineTo(p));
    }
    if close {
        path.close();
    }
}

/// One subpath of the given kind with size `r` around `c`, in path units.
fn subpath(rng: &mut Rng, kind: FillKind, r: f64, c: (f64, f64), path: &mut Path) {
    let close = !one_in(rng, 4);
    match kind {
        FillKind::SelfIntersecting => {
            let n = rng.range(5, 9) as usize;
            let mut points = circle(rng, n, r, c);
            if one_in(rng, 2) {
                // A star polygon {n/k}: every k-th vertex.
                let k = if n % 2 == 1 { 2 } else { 3 };
                points = (0..n).map(|i| points[(i * k) % n]).collect();
            } else {
                rng.shuffle(&mut points);
            }
            polygon(path, &points, close);
        }
        FillKind::Quadratic => {
            let n = rng.range(2, 6) as usize;
            let points = circle(rng, n, r, c);
            path.commands.push(PathCommand::MoveTo(points[0]));
            for i in 0..n {
                let (a, b) = (points[i], points[(i + 1) % n]);
                let bulge = rng.uniform(-1.0, 1.5);
                let mid = Point::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
                let ctrl = Point::new(mid.x + bulge * (mid.x - c.0), mid.y + bulge * (mid.y - c.1));
                path.quad_to(ctrl, b);
            }
            if close {
                path.close();
            }
        }
        FillKind::Cubic => {
            let n = rng.range(1, 4) as usize;
            let points = circle(rng, n.max(2), r, c);
            path.commands.push(PathCommand::MoveTo(points[0]));
            for i in 0..n {
                let b = points[(i + 1) % points.len()];
                let mut ctrl = || {
                    Point::new(
                        c.0 + rng.uniform(-1.5, 1.5) * r,
                        c.1 + rng.uniform(-1.5, 1.5) * r,
                    )
                };
                let (c1, c2) = (ctrl(), ctrl());
                path.cubic_to(c1, c2, b);
            }
            if close {
                path.close();
            }
        }
        _ => {
            let n = rng.range(3, 10) as usize;
            let mut points = circle(rng, n, r, c);
            if one_in(rng, 2) {
                points.reverse();
            }
            polygon(path, &points, close);
        }
    }
}

/// A degenerate path (R22).
fn degenerate(rng: &mut Rng, c: (f64, f64)) -> Path {
    let mut path = Path::new();
    match rng.below(6) {
        0 => {}
        1 => {
            path.move_to(c.0, c.1);
        }
        2 => {
            path.move_to(c.0, c.1).close();
        }
        3 => {
            path.move_to(c.0, c.1).line_to(c.0, c.1).line_to(c.0, c.1);
        }
        4 => {
            // Collinear points along a random direction.
            let (dx, dy) = (rng.uniform(-3.0, 3.0), rng.uniform(-3.0, 3.0));
            path.move_to(c.0, c.1);
            for i in 1..rng.range(2, 5) {
                let t = i as f64 * if one_in(rng, 3) { -1.0 } else { 1.0 };
                path.line_to(c.0 + t * dx, c.1 + t * dy);
            }
            path.close();
        }
        _ => {
            // Vertices within a hundredth of a unit: they round together
            // under most transforms.
            path.move_to(c.0, c.1)
                .line_to(c.0 + 0.004, c.1)
                .line_to(c.0, c.1 + 0.004)
                .close();
        }
    }
    path
}

/// One random fill for a surface of `size`.
pub fn fill(rng: &mut Rng, size: SurfaceSize) -> Fill {
    let kind = pick(rng, &FillKind::ALL);
    fill_of_kind(rng, kind, size)
}

/// One random fill of the given kind for a surface of `size`.
pub fn fill_of_kind(rng: &mut Rng, kind: FillKind, size: SurfaceSize) -> Fill {
    placed_fill(rng, kind, None, size)
}

/// One random fill of the given kind and placement for a surface of
/// `size`.
pub fn fill_with_placement(
    rng: &mut Rng,
    kind: FillKind,
    placement: Placement,
    size: SurfaceSize,
) -> Fill {
    placed_fill(rng, kind, Some(placement), size)
}

/// One random fill of the given kind; the placement is random if `None`.
fn placed_fill(
    rng: &mut Rng,
    kind: FillKind,
    placement: Option<Placement>,
    size: SurfaceSize,
) -> Fill {
    let (w, h) = (f64::from(size.width), f64::from(size.height));
    let m = match kind {
        FillKind::Tiny => Transform::scale(rng.uniform(0.5, 1.5)),
        _ => transform(rng),
    };
    let rule = if one_in(rng, 2) {
        FillRule::NonZero
    } else {
        FillRule::EvenOdd
    };
    let scale = norm(m).max(0.25);
    // Size of the shape in pixels, then in path units.
    let r_px = match kind {
        FillKind::Tiny => rng.uniform(0.01, 0.2),
        FillKind::Huge => (rng.uniform(2.0, 40.0) * w.max(h)).min(2500.0),
        _ => rng.uniform(1.0, w.max(h) / 2.0),
    };
    let r = r_px / scale;
    let placement = placement.unwrap_or_else(|| match rng.below(6) {
        0 => Placement::PartlyOff,
        1 => Placement::WhollyOff,
        _ => Placement::Inside,
    });
    // A wholly-off shape starts with its centre this far beyond the edge,
    // which clears most shapes; `clear_of_surface()` moves the rest.
    let reach = 2.0 * r_px;
    let mut side = 0;
    let mut margin = 0.0;
    let (cx, cy) = match placement {
        Placement::Inside => (rng.uniform(0.0, w), rng.uniform(0.0, h)),
        Placement::PartlyOff => {
            if one_in(rng, 2) {
                (pick(rng, &[0.0, w]), rng.uniform(0.0, h))
            } else {
                (rng.uniform(0.0, w), pick(rng, &[0.0, h]))
            }
        }
        Placement::WhollyOff => {
            margin = rng.uniform(1.0, 50.0);
            let gap = reach + margin;
            side = rng.below(4);
            match side {
                0 => (-gap, rng.uniform(-h, 2.0 * h)),
                1 => (w + gap, rng.uniform(-h, 2.0 * h)),
                2 => (rng.uniform(-w, 2.0 * w), -gap),
                _ => (rng.uniform(-w, 2.0 * w), h + gap),
            }
        }
    };
    let c = units_for(m, cx, cy);
    let path = match kind {
        FillKind::Degenerate => degenerate(rng, c),
        FillKind::Subpaths => {
            let mut path = Path::new();
            for _ in 0..rng.range(2, 4) {
                let sub = pick(
                    rng,
                    &[
                        FillKind::Convex,
                        FillKind::SelfIntersecting,
                        FillKind::Quadratic,
                        FillKind::Cubic,
                    ],
                );
                let rs = r * rng.uniform(0.2, 1.0);
                let off = (c.0 + rng.uniform(-r, r), c.1 + rng.uniform(-r, r));
                subpath(rng, sub, rs, off, &mut path);
            }
            if one_in(rng, 3) {
                path.move_to(c.0, c.1);
            }
            path
        }
        FillKind::Tiny | FillKind::Huge => {
            let sub = pick(
                rng,
                &[FillKind::Convex, FillKind::Quadratic, FillKind::Cubic],
            );
            let mut path = Path::new();
            subpath(rng, sub, r, c, &mut path);
            path
        }
        _ => {
            let mut path = Path::new();
            subpath(rng, kind, r, c, &mut path);
            path
        }
    };
    let fill = Fill {
        path,
        rule,
        transform: m,
    };
    if placement == Placement::WhollyOff {
        clear_of_surface(fill, side, margin, size)
    } else {
        fill
    }
}

/// The fill moved away from the surface across side `side` (0 left, 1
/// right, 2 top, 3 bottom), if it must be, so that its [`fill_bounds`]
/// end at least ⌊`margin`⌋ pixels (so at least one, for `margin` ≥ 1)
/// beyond that edge; the bounds are rounded outward before and after the
/// move, so the full `margin` is not kept. A shape can reach several
/// times its nominal size from its centre (curve control points, subpath
/// offsets, rotation), so placing the centre alone is not enough.
///
/// A fill with no points has no bounds and is returned unchanged,
/// whatever its transform. A fill with a singular transform that has to
/// be moved is rewritten by [`translated_fill`] with the identity
/// transform. So a wholly-off fill with at least one point keeps a
/// singular transform only when its bounds already end the margin beyond
/// side `side`, never with the zero transform (whose bounds, around the
/// origin, always meet the surface); singular transforms still come from
/// the other placements.
fn clear_of_surface(fill: Fill, side: usize, margin: f64, size: SurfaceSize) -> Fill {
    let Some(b) = fill_bounds(&fill) else {
        return fill;
    };
    let (w, h) = (f64::from(size.width), f64::from(size.height));
    let (tx, ty) = match side {
        0 => ((-margin - f64::from(b.x1)).min(0.0), 0.0),
        1 => ((w + margin - f64::from(b.x0)).max(0.0), 0.0),
        2 => (0.0, (-margin - f64::from(b.y1)).min(0.0)),
        _ => (0.0, (h + margin - f64::from(b.y0)).max(0.0)),
    };
    if tx == 0.0 && ty == 0.0 {
        fill
    } else {
        translated_fill(&fill, tx, ty)
    }
}

/// `n` fills from `seed`, under ids 0..n.
pub fn fills(seed: u64, size: SurfaceSize, n: usize) -> BTreeMap<FillId, Fill> {
    let mut rng = Rng::new(seed);
    (0..n)
        .map(|i| (FillId(i as u32), fill(&mut rng, size)))
        .collect()
}

// ------------------------------------------------------------------- frames

fn color(rng: &mut Rng) -> Color {
    let a = match rng.below(5) {
        0 => 0,
        1 | 2 => 255,
        _ => rng.range(1, 254) as u8,
    };
    let mut ch = || rng.range(0, i64::from(a)) as u8;
    Color::new(ch(), ch(), ch(), a)
}

fn opacity(rng: &mut Rng) -> u8 {
    match rng.below(5) {
        0 => 0,
        1 | 2 => 255,
        _ => rng.range(1, 254) as u8,
    }
}

fn offset(rng: &mut Rng, extent: u32) -> i32 {
    let e = i64::from(extent);
    match rng.below(8) {
        0 => 0,
        1 => rng.range(-2000, 2000) as i32,
        _ => rng.range(-e / 2, e) as i32,
    }
}

fn clip(rng: &mut Rng, size: SurfaceSize) -> Rect {
    let (w, h) = (i64::from(size.width), i64::from(size.height));
    let big = spinext_core::limits::MAX_RECT_COORDINATE;
    match rng.below(8) {
        0 => {
            // Empty: x0 ≥ x1 or y0 ≥ y1.
            let x = rng.range(-4, w + 4) as i32;
            let y = rng.range(-4, h + 4) as i32;
            if one_in(rng, 2) {
                Rect::new(x, y, x - rng.range(0, 3) as i32, y + 5)
            } else {
                Rect::new(x, y, x + 5, y - rng.range(0, 3) as i32)
            }
        }
        1 => {
            // Wholly off the surface.
            let x0 = pick(rng, &[-40, w + 1]) as i32;
            Rect::new(x0, 0, x0 + 30, h as i32)
        }
        2 => Rect::new(-big, -big, big, big),
        3 | 4 => {
            let x0 = rng.range(-6, w) as i32;
            let y0 = rng.range(-6, h) as i32;
            Rect::new(
                x0,
                y0,
                x0 + rng.range(1, w + 6) as i32,
                y0 + rng.range(1, h + 6) as i32,
            )
        }
        _ => Rect::of_surface(size),
    }
}

fn instance(rng: &mut Rng, size: SurfaceSize, fill: FillId, group: u32) -> InstanceDesc {
    InstanceDesc {
        fill,
        dx: offset(rng, size.width),
        dy: offset(rng, size.height),
        color: color(rng),
        opacity: opacity(rng),
        clip: clip(rng, size),
        group,
    }
}

/// Adds the contents of group `parent` (at nesting depth `depth`) in
/// z-order: instances and subgroups, each subgroup's contents right after
/// it is opened, so every group's instances are consecutive (R15).
fn group_contents(
    rng: &mut Rng,
    frame: &mut FrameDesc,
    fills: &[FillId],
    parent: u32,
    depth: usize,
    budget: &mut usize,
) {
    for _ in 0..rng.range(0, 4) {
        if *budget == 0 {
            return;
        }
        if depth < MAX_DEPTH && one_in(rng, 3) {
            frame.groups.push(Group {
                parent,
                opacity: opacity(rng),
                clip: None,
            });
            let g = frame.groups.len() as u32;
            group_contents(rng, frame, fills, g, depth + 1, budget);
        } else {
            let f = pick(rng, fills);
            frame.instances.push(instance(rng, frame.size, f, parent));
            *budget -= 1;
        }
    }
}

/// A random valid frame over `fills` (which must not be empty): up to
/// about 12 instances, some naming the same fill, in groups nested to
/// random depth; sometimes a chain of groups 32 deep (R7's limit). Damage
/// is the whole surface.
pub fn frame(rng: &mut Rng, size: SurfaceSize, fills: &[FillId]) -> FrameDesc {
    let mut frame = FrameDesc::new(size, color(rng));
    let mut budget = rng.range(1, 12) as usize;
    while budget > 0 {
        if one_in(rng, 10) {
            // A deep chain with instances at its bottom.
            let depth = rng.range(2, MAX_DEPTH as i64) as usize;
            let mut parent = 0;
            for _ in 0..depth {
                frame.groups.push(Group {
                    parent,
                    opacity: opacity(rng),
                    clip: None,
                });
                parent = frame.groups.len() as u32;
            }
            for _ in 0..rng.range(1, 2) {
                let f = pick(rng, fills);
                frame.instances.push(instance(rng, size, f, parent));
                budget = budget.saturating_sub(1);
            }
        } else {
            let before = budget;
            group_contents(rng, &mut frame, fills, 0, 0, &mut budget);
            if budget == before {
                let f = pick(rng, fills);
                frame.instances.push(instance(rng, size, f, 0));
                budget -= 1;
            }
        }
    }
    // Several instances of one fill, side by side in the same group.
    if one_in(rng, 2) {
        let k = rng.below(frame.instances.len());
        let mut copy = frame.instances[k];
        copy.dx = offset(rng, size.width);
        copy.dy = offset(rng, size.height);
        frame.instances.insert(k + 1, copy);
    }
    frame
}

/// A random scene from `seed`: one to eight fills and a [`frame`] over
/// them. Fills no instance names are left out.
pub fn scene(seed: u64, size: SurfaceSize) -> SceneDesc {
    let mut rng = Rng::new(seed);
    let n = rng.range(1, 8) as usize;
    let fills: BTreeMap<FillId, Arc<Fill>> = (0..n)
        .map(|i| (FillId(i as u32), Arc::new(fill(&mut rng, size))))
        .collect();
    let ids: Vec<FillId> = fills.keys().copied().collect();
    let frame = frame(&mut rng, size, &ids);
    let mut scene = SceneDesc { fills, frame };
    prune(&mut scene);
    scene
}

/// Removes fills that no instance names.
fn prune(scene: &mut SceneDesc) {
    let used = scene.frame.used_fills();
    scene.fills.retain(|id, _| used.contains(id));
}

// ---------------------------------------------------------------- sequences

/// What a sequence step changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum StepKind {
    /// Moves an instance by whole pixels: a new offset, the same fill.
    MoveWhole,
    /// Moves an instance by a fraction of a pixel: a new fill with the
    /// translation folded into its path, under a new id (R10).
    MoveFraction,
    /// Adds an instance, of an existing fill or a new one.
    Add,
    /// Removes an instance.
    Remove,
    /// Changes an instance's colour.
    Recolor,
    /// Changes an instance's opacity.
    Opacity,
    /// Changes a group's opacity.
    GroupOpacity,
    /// Moves an instance to another place in z-order, keeping R15.
    Reorder,
    /// Replaces a fill with new content, under a new id, in every
    /// instance that names it.
    ReplaceFill,
    /// Gives an instance a new clip rectangle.
    ResizeClip,
    /// Changes nothing.
    Nothing,
}

impl StepKind {
    /// Every kind.
    pub const ALL: [Self; 11] = [
        Self::MoveWhole,
        Self::MoveFraction,
        Self::Add,
        Self::Remove,
        Self::Recolor,
        Self::Opacity,
        Self::GroupOpacity,
        Self::Reorder,
        Self::ReplaceFill,
        Self::ResizeClip,
        Self::Nothing,
    ];
}

impl fmt::Display for StepKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self, f)
    }
}

/// One step of a [`Sequence`].
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    /// What the step changed.
    pub kind: StepKind,
    /// The scene after the step. Its frame's damage is the step's
    /// damage: rectangles covering every pixel whose full-frame value
    /// (R40) can differ between the scene before the step and this one,
    /// the before and after bounds ([`instance_bounds`]) of every
    /// instance the step touched, clipped to the surface. Empty when
    /// nothing changed.
    pub scene: SceneDesc,
}

/// A seeded frame sequence: an initial scene and steps that change it.
#[derive(Clone, Debug, PartialEq)]
pub struct Sequence {
    /// The scene of the first frame. Its damage is the whole surface.
    pub initial: SceneDesc,
    /// The steps; frame k + 1 is `steps[k].scene`.
    pub steps: Vec<Step>,
}

impl Sequence {
    /// The scene of every frame, in order.
    pub fn scenes(&self) -> impl Iterator<Item = &SceneDesc> {
        std::iter::once(&self.initial).chain(self.steps.iter().map(|s| &s.scene))
    }

    /// The number of frames: one more than the number of steps.
    pub fn frame_count(&self) -> usize {
        self.steps.len() + 1
    }
}

/// Builds one step's damage.
struct Damage {
    size: SurfaceSize,
    rects: Vec<Rect>,
}

impl Damage {
    fn add(&mut self, r: Rect) {
        let r = intersect(r, Rect::of_surface(self.size));
        if !r.is_empty() {
            self.rects.push(r);
        }
    }
}

/// The instances whose chain contains group `g`.
fn members(frame: &FrameDesc, g: u32) -> Vec<usize> {
    (0..frame.instances.len())
        .filter(|&k| frame.chain(frame.instances[k].group).contains(&g))
        .collect()
}

/// The fill translated by (fx, fy) pixels, folded into its path: through
/// the inverse transform when the transform is invertible, otherwise by
/// mapping the path to pixels and using the identity.
fn translated_fill(fill: &Fill, fx: f64, fy: f64) -> Fill {
    let m = fill.transform;
    if determinant(m).abs() >= SINGULAR_DETERMINANT {
        let (ux, uy) = units_for(m, fx, fy);
        Fill {
            path: map_points(&fill.path, |p| Point::new(p.x + ux, p.y + uy)),
            rule: fill.rule,
            transform: m,
        }
    } else {
        let path = map_points(&fill.path, |p| {
            Point::new(
                ((m.m00 * p.x) + (m.m01 * p.y)) + fx,
                ((m.m10 * p.x) + (m.m11 * p.y)) + fy,
            )
        });
        Fill {
            path,
            rule: fill.rule,
            transform: Transform::IDENTITY,
        }
    }
}

/// The step kinds that can apply to `scene`.
fn applicable(scene: &SceneDesc) -> Vec<StepKind> {
    let has_instances = !scene.frame.instances.is_empty();
    StepKind::ALL
        .into_iter()
        .filter(|kind| match kind {
            StepKind::Add => scene.frame.instances.len() < MAX_SEQUENCE_INSTANCES,
            StepKind::GroupOpacity => !scene.frame.groups.is_empty(),
            StepKind::Nothing => true,
            _ => has_instances,
        })
        .collect()
}

/// Applies one random step to `scene`, setting its frame's damage, and
/// returns the step's kind.
fn step(rng: &mut Rng, scene: &mut SceneDesc, next_fill: &mut u32) -> StepKind {
    let size = scene.frame.size;
    let mut damage = Damage {
        size,
        rects: Vec::new(),
    };
    let mut new_fill = |scene: &mut SceneDesc, fill: Fill| {
        let id = FillId(*next_fill);
        *next_fill += 1;
        scene.fills.insert(id, Arc::new(fill));
        id
    };
    let kind = pick(rng, &applicable(scene));
    let n = scene.frame.instances.len();
    match kind {
        StepKind::MoveWhole => {
            let k = rng.below(n);
            damage.add(scene.instance_bounds(k));
            let inst = &mut scene.frame.instances[k];
            inst.dx += rng.range(-5, 5) as i32;
            inst.dy += rng.range(-5, 5) as i32;
            damage.add(scene.instance_bounds(k));
        }
        StepKind::MoveFraction => {
            let k = rng.below(n);
            damage.add(scene.instance_bounds(k));
            let old = &scene.fills[&scene.frame.instances[k].fill];
            // Whole subpixels, plus in x a part of a subpixel, so that
            // moves both on and off the subpixel grid occur.
            let sub = f64::from(spinext_core::limits::SUBPIXELS_PER_PIXEL);
            let (fx, fy) = (
                rng.range(1, 31) as f64 / sub + rng.range(0, 99) as f64 / (100.0 * sub),
                rng.range(-31, 31) as f64 / sub,
            );
            let moved = translated_fill(old, fx, fy);
            let id = new_fill(scene, moved);
            scene.frame.instances[k].fill = id;
            damage.add(scene.instance_bounds(k));
        }
        StepKind::Add => {
            let fid = if n == 0 || one_in(rng, 2) {
                let f = fill(rng, size);
                new_fill(scene, f)
            } else {
                scene.frame.instances[rng.below(n)].fill
            };
            // Inserting right after an instance, in its group, keeps every
            // group's instances consecutive (R15); so does inserting into
            // the root at either end.
            let (at, group) = if n == 0 || one_in(rng, 4) {
                (if one_in(rng, 2) { 0 } else { n }, 0)
            } else {
                let k = rng.below(n);
                (k + 1, scene.frame.instances[k].group)
            };
            let inst = instance(rng, size, fid, group);
            scene.frame.instances.insert(at, inst);
            damage.add(scene.instance_bounds(at));
        }
        StepKind::Remove => {
            let k = rng.below(n);
            damage.add(scene.instance_bounds(k));
            scene.frame.instances.remove(k);
        }
        StepKind::Recolor => {
            let k = rng.below(n);
            scene.frame.instances[k].color = color(rng);
            damage.add(scene.instance_bounds(k));
        }
        StepKind::Opacity => {
            let k = rng.below(n);
            scene.frame.instances[k].opacity = opacity(rng);
            damage.add(scene.instance_bounds(k));
        }
        StepKind::GroupOpacity => {
            let g = rng.below(scene.frame.groups.len()) as u32 + 1;
            scene.frame.groups[g as usize - 1].opacity = opacity(rng);
            for k in members(&scene.frame, g) {
                damage.add(scene.instance_bounds(k));
            }
        }
        StepKind::Reorder => {
            // Moves instance k next to another instance of the same group.
            // Outside its bounds instance k contributes nothing, so its
            // place in z-order changes no other pixel.
            let k = rng.below(n);
            let inst = scene.frame.instances.remove(k);
            damage.add(instance_bounds(&scene.fills[&inst.fill], &inst));
            let peers: Vec<usize> = (0..n - 1)
                .filter(|&j| scene.frame.instances[j].group == inst.group)
                .collect();
            let at = if peers.is_empty() {
                k
            } else {
                let j = pick(rng, &peers);
                if one_in(rng, 2) { j } else { j + 1 }
            };
            scene.frame.instances.insert(at, inst);
        }
        StepKind::ReplaceFill => {
            let old = scene.frame.instances[rng.below(n)].fill;
            let f = fill(rng, size);
            let id = new_fill(scene, f);
            for k in 0..n {
                if scene.frame.instances[k].fill == old {
                    damage.add(scene.instance_bounds(k));
                    scene.frame.instances[k].fill = id;
                    damage.add(scene.instance_bounds(k));
                }
            }
        }
        StepKind::ResizeClip => {
            let k = rng.below(n);
            damage.add(scene.instance_bounds(k));
            scene.frame.instances[k].clip = clip(rng, size);
            damage.add(scene.instance_bounds(k));
        }
        StepKind::Nothing => {}
    }
    prune(scene);
    scene.frame.damage = damage.rects;
    kind
}

/// A seeded sequence of `steps` steps on a surface of `size`, starting
/// from [`scene`] with the same seed. Every step kind is equally likely
/// among those that apply.
pub fn sequence(seed: u64, size: SurfaceSize, steps: usize) -> Sequence {
    let initial = scene(seed, size);
    let mut rng = Rng::new(seed ^ 0x5E0_0E4C_E5E0);
    let mut next_fill = initial.fills.keys().last().map_or(0, |id| id.0 + 1);
    let mut scene = initial.clone();
    let mut out = Vec::with_capacity(steps);
    for _ in 0..steps {
        let kind = step(&mut rng, &mut scene, &mut next_fill);
        out.push(Step {
            kind,
            scene: scene.clone(),
        });
    }
    Sequence {
        initial,
        steps: out,
    }
}
