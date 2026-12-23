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
//!
//! [`Options::clips`], off by default, gives some groups a clip (R13,
//! R48); [`scene_with`] and [`sequence_with`] take the options. With it
//! off they give exactly what [`scene`] and [`sequence`] give: clips draw
//! from the random stream, so turning them on by default would change
//! every generated scene and sequence that tests pin. A group
//! clip in a scene description names a fill, as `FrameDesc::groups`
//! describes ([`clip_of`], [`clip_fill`]).
//!
//! [`image_scene`] and [`image_sequence`] make scenes with images and
//! paints (R49, R50), of types of their own; they add nothing to what the
//! generators above give.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use spinext_core::{
    Color, Fill, FillRule, Group, GroupClip, ImageDesc, ImageId, ImageKind, Paint, Path,
    PathCommand, Point, Rect, SurfaceSize, TexelRect, Transform,
};

use crate::image_scene::{
    ImageContent, ImageSceneDesc, footprint, pixels_reading, random_write_rect,
};
use crate::multiapp::text::KAPPA;
use crate::rng::Rng;
use crate::scene::{
    FillId, FrameDesc, InstanceDesc, SceneDesc, bounds_at, clip_fill, clip_of, fill_bounds,
    instance_bounds, intersect, map_points,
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

/// Settings for [`scene_with`] and [`sequence_with`]. The default is
/// what [`scene`] and [`sequence`] use.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Options {
    /// Give some groups a clip (R13, R48). Off by default, so that the
    /// scenes and sequences generated without options keep the values
    /// that tests pin. When on,
    /// scenes have clipped groups at opacity 255 and below, clipped groups
    /// nested in clipped groups, clips whose raster an instance also uses,
    /// clips with whole-pixel offsets that put them partly or wholly off
    /// the surface, and clipped groups with no instance; sequences also
    /// take the steps of [`StepKind::CLIPS`].
    pub clips: bool,
}

/// What [`frame_with`] needs to give groups clips.
struct ClipChoices<'a> {
    options: Options,
    /// Fills made for clips alone.
    clip_fills: &'a [FillId],
    /// A rectangle over most of the surface, the first instance of each
    /// window ([`add_window`]).
    backdrop: Option<FillId>,
}

/// A rectangle that contains every pixel, for [`bounds_at`] when nothing
/// clips.
const EVERYWHERE: Rect = Rect::new(i32::MIN, i32::MIN, i32::MAX, i32::MAX);

/// The conservative bounds of group `g`'s clip in surface pixels: the
/// clip fill's [`fill_bounds`] moved by the clip's offset. Outside it the
/// clip coverage is 0 (R48). `None` for a group without a clip, whose
/// clip coverage is 255 everywhere; empty for a clip fill with no points.
///
/// # Panics
///
/// If `g` is not in 1..=G, or the clip names a fill `scene` lacks.
pub fn clip_bounds(scene: &SceneDesc, g: u32) -> Option<Rect> {
    let group = scene.frame.group(g).expect("g is a group of the frame");
    let clip = group.clip?;
    let fill = &scene.fills[&clip_fill(group)?];
    Some(bounds_at(fill_bounds(fill), clip.dx, clip.dy, EVERYWHERE))
}

/// A clip offset: often none, sometimes a few pixels, sometimes far
/// enough to put the clip partly off the surface, and sometimes past the
/// 30000 pixels within which generated fills stay (module doc), and so
/// past every generated fill, which puts it wholly off.
fn clip_offset(rng: &mut Rng, size: SurfaceSize) -> (i32, i32) {
    let (w, h) = (i64::from(size.width), i64::from(size.height));
    match rng.below(8) {
        0..=2 => (0, 0),
        3 | 4 => (rng.range(-4, 4) as i32, rng.range(-4, 4) as i32),
        5 | 6 => (rng.range(-w, w) as i32, rng.range(-h, h) as i32),
        _ => {
            let far = pick(rng, &[-70_000, 70_000]);
            if one_in(rng, 2) {
                (far, rng.range(-h, h) as i32)
            } else {
                (rng.range(-w, w) as i32, far)
            }
        }
    }
}

/// A clip for a new group, or none: half of the groups get one. Its fill
/// is one of the frame's instance fills (so that a clip raster is also an
/// instance's) or one made for clips.
fn group_clip(
    rng: &mut Rng,
    size: SurfaceSize,
    fills: &[FillId],
    clip_fills: &[FillId],
) -> Option<GroupClip> {
    if one_in(rng, 2) {
        return None;
    }
    Some(forced_clip(rng, size, fills, clip_fills))
}

/// A clip, from one of `fills` or `clip_fills` (not both empty).
fn forced_clip(
    rng: &mut Rng,
    size: SurfaceSize,
    fills: &[FillId],
    clip_fills: &[FillId],
) -> GroupClip {
    let fill = if clip_fills.is_empty() || (!fills.is_empty() && one_in(rng, 3)) {
        pick(rng, fills)
    } else {
        pick(rng, clip_fills)
    };
    let (dx, dy) = clip_offset(rng, size);
    clip_of(fill, dx, dy)
}

/// A new group under `parent`: its opacity, then, with clips on, its clip.
fn new_group(
    rng: &mut Rng,
    size: SurfaceSize,
    fills: &[FillId],
    choices: &ClipChoices<'_>,
    parent: u32,
) -> Group {
    let opacity = opacity(rng);
    let clip = if choices.options.clips {
        group_clip(rng, size, fills, choices.clip_fills)
    } else {
        None
    };
    Group {
        parent,
        opacity,
        clip,
    }
}

/// Adds the contents of group `parent` (at nesting depth `depth`) in
/// z-order: instances and subgroups, each subgroup's contents right after
/// it is opened, so every group's instances are consecutive (R15). With
/// clips on, some subgroups are clipped groups left empty.
fn group_contents(
    rng: &mut Rng,
    frame: &mut FrameDesc,
    fills: &[FillId],
    choices: &ClipChoices<'_>,
    parent: u32,
    depth: usize,
    budget: &mut usize,
) {
    for _ in 0..rng.range(0, 4) {
        if *budget == 0 {
            return;
        }
        if depth < MAX_DEPTH && one_in(rng, 3) {
            let group = new_group(rng, frame.size, fills, choices, parent);
            frame.groups.push(group);
            let g = frame.groups.len() as u32;
            if choices.options.clips && one_in(rng, 6) {
                // A clipped group with no instance.
                let clip = forced_clip(rng, frame.size, fills, choices.clip_fills);
                frame.group_mut(g).expect("the group just added").clip = Some(clip);
                continue;
            }
            group_contents(rng, frame, fills, choices, g, depth + 1, budget);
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
    let choices = ClipChoices {
        options: Options::default(),
        clip_fills: &[],
        backdrop: None,
    };
    frame_with(rng, size, fills, &choices)
}

/// [`frame`] with clip choices. With clips on, half of the groups get a
/// clip ([`clip_fill`]) naming one of `fills` or of the fills made for
/// clips alone, and one or two windows ([`add_window`]) follow the rest;
/// with clips off the frame is [`frame`]'s.
fn frame_with(
    rng: &mut Rng,
    size: SurfaceSize,
    fills: &[FillId],
    choices: &ClipChoices<'_>,
) -> FrameDesc {
    let mut frame = FrameDesc::new(size, color(rng));
    let mut budget = rng.range(1, 12) as usize;
    while budget > 0 {
        if one_in(rng, 10) {
            // A deep chain with instances at its bottom.
            let depth = rng.range(2, MAX_DEPTH as i64) as usize;
            let mut parent = 0;
            for _ in 0..depth {
                let group = new_group(rng, size, fills, choices, parent);
                frame.groups.push(group);
                parent = frame.groups.len() as u32;
            }
            for _ in 0..rng.range(1, 2) {
                let f = pick(rng, fills);
                frame.instances.push(instance(rng, size, f, parent));
                budget = budget.saturating_sub(1);
            }
        } else {
            let before = budget;
            group_contents(rng, &mut frame, fills, choices, 0, 0, &mut budget);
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
    if choices.options.clips {
        for _ in 0..rng.range(1, 2) {
            add_window(rng, &mut frame, fills, choices);
        }
    }
    frame
}

/// An instance of a window: near its place, over the whole surface, and
/// visible: opacity and colour alpha above 0.
fn window_instance(rng: &mut Rng, size: SurfaceSize, fill: FillId, group: u32) -> InstanceDesc {
    let mut inst = instance(rng, size, fill, group);
    inst.dx = rng.range(-4, 4) as i32;
    inst.dy = rng.range(-4, 4) as i32;
    inst.clip = Rect::of_surface(size);
    inst.opacity = inst.opacity.max(1);
    if inst.color.a == 0 {
        inst.color = Color::new(40, 90, 160, 255);
    }
    inst
}

/// Appends a window at the root, as a scene layer would draw a view with
/// rounded corners: a clipped group, of opacity 255 or below, whose first
/// instance is the backdrop and the rest of `fills`, placed near their
/// own grid; sometimes a clipped group nested in it, and sometimes a
/// translucent group without a clip.
fn add_window(rng: &mut Rng, frame: &mut FrameDesc, fills: &[FillId], choices: &ClipChoices<'_>) {
    let size = frame.size;
    let backdrop = choices.backdrop.unwrap_or(fills[0]);
    let opacity = if one_in(rng, 2) { 255 } else { opacity(rng) };
    // `forced_clip` also draws an offset, which is replaced below; the call
    // is kept, not reduced to picking the fill, because its draws are part
    // of the random stream that every generated clipped scene, and the
    // check 14 cases and tests built on them, depend on.
    let clip = forced_clip(rng, size, &[], choices.clip_fills);
    // Windows stay on the surface, so that their clips have edges there.
    let clip = GroupClip {
        dx: rng.range(-3, 3) as i32,
        dy: rng.range(-3, 3) as i32,
        ..clip
    };
    frame.groups.push(Group {
        parent: 0,
        opacity,
        clip: Some(clip),
    });
    let g = frame.groups.len() as u32;
    let mut bg = window_instance(rng, size, backdrop, g);
    (bg.dx, bg.dy) = (0, 0);
    frame.instances.push(bg);
    for _ in 0..rng.range(1, 3) {
        let f = pick(rng, fills);
        frame.instances.push(window_instance(rng, size, f, g));
    }
    match rng.below(3) {
        0 => {
            // A clipped group nested in the window.
            let clip = forced_clip(rng, size, fills, choices.clip_fills);
            let o = opacity_of_nested(rng);
            frame.groups.push(Group {
                parent: g,
                opacity: o,
                clip: Some(clip),
            });
            let inner = frame.groups.len() as u32;
            for _ in 0..rng.range(1, 2) {
                let f = pick(rng, fills);
                frame.instances.push(window_instance(rng, size, f, inner));
            }
        }
        1 => {
            // A translucent group without a clip in the window.
            frame.groups.push(Group {
                parent: g,
                opacity: rng.range(1, 254) as u8,
                clip: None,
            });
            let inner = frame.groups.len() as u32;
            let f = pick(rng, fills);
            frame.instances.push(window_instance(rng, size, f, inner));
        }
        _ => {}
    }
    if one_in(rng, 2) {
        let f = pick(rng, fills);
        frame.instances.push(window_instance(rng, size, f, g));
    }
}

/// The opacity of a group nested in a window: 255 half of the time.
fn opacity_of_nested(rng: &mut Rng) -> u8 {
    if one_in(rng, 2) {
        255
    } else {
        rng.range(1, 254) as u8
    }
}

/// A rectangle with rounded corners (cubic arcs), as a window's clip
/// would be: anywhere from wholly inside the surface to past its edges,
/// with corners on whole pixels or not, and radius from 0 to half its
/// shorter side.
fn random_rounded_rect(rng: &mut Rng, size: SurfaceSize) -> Fill {
    let (w, h) = (f64::from(size.width), f64::from(size.height));
    let snap = one_in(rng, 2);
    let mut v = |lo: f64, hi: f64| {
        let x = rng.uniform(lo, hi);
        if snap { x.round() } else { x }
    };
    let (x0, y0) = (v(-w / 4.0, w * 0.6), v(-h / 4.0, h * 0.6));
    let (x1, y1) = (x0 + v(2.0, w), y0 + v(2.0, h));
    let r = rng.uniform(0.0, 0.5) * (x1 - x0).min(y1 - y0);
    // The cubic that approximates a quarter circle puts its control
    // points KAPPA times the radius from the arc's ends toward the
    // corner, so k = r·(1 − KAPPA) from the corner.
    let k = r * (1.0 - KAPPA);
    let mut path = Path::new();
    path.move_to(x0 + r, y0)
        .line_to(x1 - r, y0)
        .cubic_to(
            Point::new(x1 - k, y0),
            Point::new(x1, y0 + k),
            Point::new(x1, y0 + r),
        )
        .line_to(x1, y1 - r)
        .cubic_to(
            Point::new(x1, y1 - k),
            Point::new(x1 - k, y1),
            Point::new(x1 - r, y1),
        )
        .line_to(x0 + r, y1)
        .cubic_to(
            Point::new(x0 + k, y1),
            Point::new(x0, y1 - k),
            Point::new(x0, y1 - r),
        )
        .line_to(x0, y0 + r)
        .cubic_to(
            Point::new(x0, y0 + k),
            Point::new(x0 + k, y0),
            Point::new(x0 + r, y0),
        )
        .close();
    Fill {
        path,
        rule: if one_in(rng, 2) {
            FillRule::NonZero
        } else {
            FillRule::EvenOdd
        },
        transform: Transform::IDENTITY,
    }
}

/// A rectangle on whole pixels, so that its coverage is 0 or 255 at
/// every pixel (R35), as P5 assumes.
fn whole_pixel_rect(rng: &mut Rng, size: SurfaceSize) -> Fill {
    let (w, h) = (i64::from(size.width), i64::from(size.height));
    let (x0, y0) = (rng.range(-4, w), rng.range(-4, h));
    let (x1, y1) = (x0 + rng.range(1, w), y0 + rng.range(1, h));
    let mut path = Path::new();
    path.move_to(x0 as f64, y0 as f64)
        .line_to(x1 as f64, y0 as f64)
        .line_to(x1 as f64, y1 as f64)
        .line_to(x0 as f64, y1 as f64)
        .close();
    Fill {
        path,
        rule: FillRule::NonZero,
        transform: Transform::IDENTITY,
    }
}

/// A rectangle from a little outside the surface to a little inside its
/// far edges, with edges off the pixel grid: a window's background.
fn backdrop_rect(rng: &mut Rng, size: SurfaceSize) -> Fill {
    let (w, h) = (f64::from(size.width), f64::from(size.height));
    let (x0, y0) = (rng.uniform(-3.0, 2.0), rng.uniform(-3.0, 2.0));
    let (x1, y1) = (w - rng.uniform(-3.0, 2.0), h - rng.uniform(-3.0, 2.0));
    let mut path = Path::new();
    path.move_to(x0, y0)
        .line_to(x1, y0)
        .line_to(x1, y1)
        .line_to(x0, y1)
        .close();
    Fill {
        path,
        rule: FillRule::NonZero,
        transform: Transform::IDENTITY,
    }
}

/// A fill made for a clip: a rounded rectangle, a whole-pixel rectangle
/// or any fill [`fill`] makes.
fn random_clip_shape(rng: &mut Rng, size: SurfaceSize) -> Fill {
    match rng.below(4) {
        0 | 1 => random_rounded_rect(rng, size),
        2 => whole_pixel_rect(rng, size),
        _ => fill(rng, size),
    }
}

/// A random scene from `seed`: one to eight fills and a [`frame`] over
/// them. Fills no instance names are left out.
pub fn scene(seed: u64, size: SurfaceSize) -> SceneDesc {
    scene_with(seed, size, Options::default())
}

/// [`scene`] with `options`. With clips on, one to three fills made for
/// clips and a backdrop for windows follow the instance fills, and half
/// of the groups get a clip, as [`Options::clips`] describes; fills that
/// no instance or clip names are left out.
pub fn scene_with(seed: u64, size: SurfaceSize, options: Options) -> SceneDesc {
    let mut rng = Rng::new(seed);
    let n = rng.range(1, 8) as usize;
    let mut fills: BTreeMap<FillId, Arc<Fill>> = (0..n)
        .map(|i| (FillId(i as u32), Arc::new(fill(&mut rng, size))))
        .collect();
    let ids: Vec<FillId> = fills.keys().copied().collect();
    let mut clip_ids = Vec::new();
    let mut backdrop = None;
    if options.clips {
        for i in 0..rng.range(1, 3) as usize {
            let id = FillId((n + i) as u32);
            fills.insert(id, Arc::new(random_clip_shape(&mut rng, size)));
            clip_ids.push(id);
        }
        let id = FillId((n + clip_ids.len()) as u32);
        fills.insert(id, Arc::new(backdrop_rect(&mut rng, size)));
        backdrop = Some(id);
    }
    let choices = ClipChoices {
        options,
        clip_fills: &clip_ids,
        backdrop,
    };
    let frame = frame_with(&mut rng, size, &ids, &choices);
    let mut scene = SceneDesc { fills, frame };
    prune(&mut scene);
    scene
}

/// Removes fills that no instance or group clip names.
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
    /// Gives a group without a clip a clip ([`Options::clips`] only).
    ClipAdd,
    /// Removes a group's clip ([`Options::clips`] only).
    ClipRemove,
    /// Moves a group's clip by whole pixels: in x, in y or both; the same
    /// fill ([`Options::clips`] only).
    ClipMove,
    /// Gives a group's clip a fill under a new id, so that its raster is
    /// released and another made: the same content, the content moved by
    /// a fraction of a pixel, or a new shape ([`Options::clips`] only).
    ClipReplace,
}

impl StepKind {
    /// Every kind.
    pub const ALL: [Self; 15] = [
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
        Self::ClipAdd,
        Self::ClipRemove,
        Self::ClipMove,
        Self::ClipReplace,
    ];

    /// Every kind that changes no group clip: the kinds of a sequence
    /// without clips. [`StepKind::CLIPS`] lists the others.
    pub const UNCLIPPED: [Self; 11] = [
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

    /// The kinds that change group clips, taken only with
    /// [`Options::clips`].
    pub const CLIPS: [Self; 4] = [
        Self::ClipAdd,
        Self::ClipRemove,
        Self::ClipMove,
        Self::ClipReplace,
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

/// The groups of `scene`, numbered from 1, with or without a clip.
fn groups_where(scene: &SceneDesc, clipped: bool) -> Vec<u32> {
    (1..=scene.frame.groups.len() as u32)
        .filter(|&g| {
            scene
                .frame
                .group(g)
                .is_some_and(|group| group.clip.is_some() == clipped)
        })
        .collect()
}

/// A clipped group for a clip step to change: one with an instance on
/// the surface where there is one, so that most clip steps change pixels.
fn clipped_group(rng: &mut Rng, scene: &SceneDesc) -> u32 {
    let clipped = groups_where(scene, true);
    let surface = Rect::of_surface(scene.frame.size);
    let shown: Vec<u32> = clipped
        .iter()
        .copied()
        .filter(|&g| {
            members(&scene.frame, g)
                .into_iter()
                .any(|k| !intersect(scene.instance_bounds(k), surface).is_empty())
        })
        .collect();
    pick(rng, if shown.is_empty() { &clipped } else { &shown })
}

/// The step kinds that can apply to `scene`: those of
/// [`StepKind::UNCLIPPED`], then, with clips on, those of
/// [`StepKind::CLIPS`].
fn applicable(scene: &SceneDesc, options: Options) -> Vec<StepKind> {
    let has_instances = !scene.frame.instances.is_empty();
    let mut kinds: Vec<StepKind> = StepKind::UNCLIPPED
        .into_iter()
        .filter(|kind| match kind {
            StepKind::Add => scene.frame.instances.len() < MAX_SEQUENCE_INSTANCES,
            StepKind::GroupOpacity => !scene.frame.groups.is_empty(),
            StepKind::Nothing => true,
            _ => has_instances,
        })
        .collect();
    if options.clips {
        let unclipped = !groups_where(scene, false).is_empty();
        let clipped = !groups_where(scene, true).is_empty();
        kinds.extend(StepKind::CLIPS.into_iter().filter(|kind| match kind {
            StepKind::ClipAdd => unclipped,
            _ => clipped,
        }));
    }
    kinds
}

/// Adds to `damage` every pixel where group `g`'s clip can change the
/// frame: the bounds of each instance whose chain contains g, intersected
/// with the clip's bounds when it has a clip. Outside the instances'
/// bounds the group contributes nothing whatever its factor (R41), and
/// outside the clip's bounds its clip coverage is 0. Called with the clip
/// before a step and after it.
fn add_clip_damage(scene: &SceneDesc, g: u32, damage: &mut Damage) {
    let region = clip_bounds(scene, g);
    let mut added: Vec<Rect> = Vec::new();
    for k in members(&scene.frame, g) {
        let b = scene.instance_bounds(k);
        let r = region.map_or(b, |r| intersect(b, r));
        if !added.contains(&r) {
            added.push(r);
            damage.add(r);
        }
    }
}

/// Applies one random step to `scene`, setting its frame's damage, and
/// returns the step's kind.
fn step(rng: &mut Rng, scene: &mut SceneDesc, next_fill: &mut u32, options: Options) -> StepKind {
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
    let kind = pick(rng, &applicable(scene, options));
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
            scene
                .frame
                .group_mut(g)
                .expect("a group of the frame")
                .opacity = opacity(rng);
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
        StepKind::ClipAdd => {
            let g = pick(rng, &groups_where(scene, false));
            add_clip_damage(scene, g, &mut damage);
            let fills: Vec<FillId> = scene.frame.used_fills().into_iter().collect();
            // With no fill in use the clip needs a new fill, so that
            // `forced_clip` always has one to pick.
            let clip = if fills.is_empty() || one_in(rng, 3) {
                let f = random_clip_shape(rng, size);
                let id = new_fill(scene, f);
                let (dx, dy) = clip_offset(rng, size);
                clip_of(id, dx, dy)
            } else {
                forced_clip(rng, size, &fills, &[])
            };
            scene.frame.group_mut(g).expect("an unclipped group").clip = Some(clip);
            add_clip_damage(scene, g, &mut damage);
        }
        StepKind::ClipRemove => {
            let g = clipped_group(rng, scene);
            add_clip_damage(scene, g, &mut damage);
            scene.frame.group_mut(g).expect("a clipped group").clip = None;
            add_clip_damage(scene, g, &mut damage);
        }
        StepKind::ClipMove => {
            let g = clipped_group(rng, scene);
            add_clip_damage(scene, g, &mut damage);
            let axes = rng.below(3);
            let mut d = || {
                let v = rng.range(1, 5) as i32;
                if one_in(rng, 2) { -v } else { v }
            };
            let (ddx, ddy) = match axes {
                0 => (d(), 0),
                1 => (0, d()),
                _ => (d(), d()),
            };
            let clip = scene
                .frame
                .group_mut(g)
                .and_then(|group| group.clip.as_mut())
                .expect("a clipped group");
            clip.dx += ddx;
            clip.dy += ddy;
            add_clip_damage(scene, g, &mut damage);
        }
        StepKind::ClipReplace => {
            let g = clipped_group(rng, scene);
            add_clip_damage(scene, g, &mut damage);
            let group = *scene.frame.group(g).expect("a clipped group");
            let clip = group.clip.expect("a clipped group");
            let old = Arc::clone(&scene.fills[&clip_fill(&group).expect("a clipped group")]);
            let content = match rng.below(3) {
                0 => (*old).clone(),
                1 => {
                    // A few subpixels, so that the clip often keeps its
                    // pixel bounds while its coverage changes.
                    let sub = f64::from(spinext_core::limits::SUBPIXELS_PER_PIXEL);
                    let fx = rng.range(1, 6) as f64 / sub + rng.range(0, 99) as f64 / (100.0 * sub);
                    let fy = rng.range(-6, 6) as f64 / sub;
                    translated_fill(&old, fx, fy)
                }
                _ => random_clip_shape(rng, size),
            };
            let id = new_fill(scene, content);
            scene.frame.group_mut(g).expect("a clipped group").clip =
                Some(clip_of(id, clip.dx, clip.dy));
            add_clip_damage(scene, g, &mut damage);
        }
    }
    prune(scene);
    scene.frame.damage = damage.rects;
    kind
}

/// A seeded sequence of `steps` steps on a surface of `size`, starting
/// from [`scene`] with the same seed. Every step kind is equally likely
/// among those that apply.
pub fn sequence(seed: u64, size: SurfaceSize, steps: usize) -> Sequence {
    sequence_with(seed, size, steps, Options::default())
}

/// [`sequence`] with `options`, starting from [`scene_with`] with the
/// same seed and options. With clips on, the kinds of [`StepKind::CLIPS`]
/// are among those that may apply, and a step that changes a clip damages
/// what [`add_clip_damage`] gives before and after it. With clips off the
/// sequence is [`sequence`]'s.
pub fn sequence_with(seed: u64, size: SurfaceSize, steps: usize, options: Options) -> Sequence {
    let initial = scene_with(seed, size, options);
    let mut rng = Rng::new(seed ^ 0x5E0_0E4C_E5E0);
    let mut next_fill = initial.fills.keys().last().map_or(0, |id| id.0 + 1);
    let mut scene = initial.clone();
    let mut out = Vec::with_capacity(steps);
    for _ in 0..steps {
        let kind = step(&mut rng, &mut scene, &mut next_fill, options);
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

// ------------------------------------------------------------------- images

/// The largest enlargement R7 allows.
const MAX_M: i64 = spinext_core::limits::MAX_PAINT_ENLARGEMENT as i64;

/// Random texels of `desc`. A colour image's break R5 in half of the
/// images; every image has some texels of 0 and of 255.
fn image_texels(rng: &mut Rng, desc: ImageDesc) -> ImageContent {
    let n = desc.width as usize * desc.height as usize;
    let any_bytes = one_in(rng, 2);
    let mut texels = Vec::with_capacity(n * desc.kind.texel_bytes());
    for _ in 0..n {
        match desc.kind {
            ImageKind::Color if any_bytes => {
                texels.extend(rng.next_u64().to_le_bytes()[..4].iter().copied());
            }
            ImageKind::Color => texels.extend(color(rng).to_bytes()),
            ImageKind::Coverage => texels.push(opacity(rng)),
        }
    }
    ImageContent::new(desc, texels)
}

/// A random image, 1 to 12 texels a side, colour or coverage, and whether
/// its paints are to be opaque, as those of some colour images are.
fn image(rng: &mut Rng) -> (ImageContent, bool) {
    let mut side = || match rng.below(6) {
        0 => 1,
        _ => rng.range(2, 12) as u32,
    };
    let (width, height) = (side(), side());
    let kind = if one_in(rng, 3) {
        ImageKind::Coverage
    } else {
        ImageKind::Color
    };
    let opaque = kind == ImageKind::Color && one_in(rng, 3);
    let desc = ImageDesc {
        width,
        height,
        kind,
    };
    (image_texels(rng, desc), opaque)
}

/// A random source rectangle of an image: often the whole of it, else a
/// part, as an atlas has.
fn image_source(rng: &mut Rng, desc: ImageDesc) -> TexelRect {
    let mut span = |n: u32| {
        if one_in(rng, 3) {
            return (0, n);
        }
        let a = rng.below(n as usize) as u32;
        (a, a + 1 + rng.below((n - a) as usize) as u32)
    };
    let (u0, u1) = span(desc.width);
    let (v0, v1) = span(desc.height);
    TexelRect::new(u0, v0, u1, v1)
}

/// An origin that puts a footprint `length` pixels long somewhere over
/// [0, extent), at any place of it and so past either edge, or sometimes
/// just off the surface.
fn paint_origin(rng: &mut Rng, extent: u32, length: i64) -> i32 {
    let e = i64::from(extent);
    (match rng.below(16) {
        0 => -length - rng.range(0, 2),
        1 => e + rng.range(0, 2),
        2 => 0,
        _ => rng.range(0, e - 1) - rng.range(0, length - 1),
    }) as i32
}

/// A random paint of instance `k` with one of `images`, opaque if
/// `opaque` says so of that image.
fn image_paint(
    rng: &mut Rng,
    size: SurfaceSize,
    k: usize,
    images: &[ImageContent],
    opaque: &[bool],
) -> Paint {
    let image = rng.below(images.len());
    let source = image_source(rng, images[image].desc);
    let m = rng.range(0, MAX_M);
    let length = |a: u32, b: u32| i64::from(b - a) << m;
    Paint {
        instance: k as u32,
        image: ImageId(image as u32),
        source,
        ax: paint_origin(rng, size.width, length(source.u0, source.u1)),
        ay: paint_origin(rng, size.height, length(source.v0, source.v1)),
        m: m as u8,
        opaque: opaque[image],
    }
}

/// A random valid scene with images: [`scene_with`], with group clips in
/// half of the scenes, to which two to five instances of a rectangle over
/// the whole surface are added, each beside another instance and in its
/// group; one to four images, of both kinds, painted opaque or not, with
/// texels that break R5; and paints, on most of the added instances and
/// some of the others, with any m, sources that are part of an image,
/// and footprints past every edge of the surface. There is at least one
/// paint. The paints of one image are all opaque or none is. Damage is the
/// whole surface.
pub fn image_scene(seed: u64, size: SurfaceSize) -> ImageSceneDesc {
    image_scene_and_opaque(seed, size).0
}

/// [`image_scene`], and for each of its images, painted or not, whether
/// its paints are opaque.
fn image_scene_and_opaque(seed: u64, size: SurfaceSize) -> (ImageSceneDesc, Vec<bool>) {
    let mut rng = Rng::new(seed ^ 0x1AA_6E00);
    let options = Options {
        clips: one_in(&mut rng, 2),
    };
    let mut scene = scene_with(seed, size, options);
    let cover = FillId(scene.fills.keys().last().map_or(0, |f| f.0 + 1));
    let (w, h) = (f64::from(size.width), f64::from(size.height));
    let mut path = Path::new();
    path.move_to(-2.0, -2.0)
        .line_to(w + 2.0, -2.0)
        .line_to(w + 2.0, h + 2.0)
        .line_to(-2.0, h + 2.0)
        .close();
    scene.fills.insert(
        cover,
        Arc::new(Fill {
            path,
            rule: FillRule::NonZero,
            transform: Transform::IDENTITY,
        }),
    );
    for _ in 0..rng.range(2, 5) {
        let k = rng.below(scene.frame.instances.len());
        let mut inst = instance(&mut rng, size, cover, scene.frame.instances[k].group);
        (inst.dx, inst.dy) = (rng.range(-2, 2) as i32, rng.range(-2, 2) as i32);
        if inst.opacity == 0 {
            inst.opacity = 255;
        }
        scene
            .frame
            .instances
            .insert(k + usize::from(one_in(&mut rng, 2)), inst);
    }
    let (images, opaque): (Vec<ImageContent>, Vec<bool>) =
        (0..rng.range(1, 4)).map(|_| image(&mut rng)).unzip();
    let mut paints = Vec::new();
    for (k, inst) in scene.frame.instances.iter().enumerate() {
        let painted = if inst.fill == cover {
            !one_in(&mut rng, 8)
        } else {
            one_in(&mut rng, 3)
        };
        if painted {
            paints.push(image_paint(&mut rng, size, k, &images, &opaque));
        }
    }
    if paints.is_empty() {
        paints.push(image_paint(&mut rng, size, 0, &images, &opaque));
    }
    let scene = ImageSceneDesc {
        scene,
        images,
        paints,
    };
    (scene, opaque)
}

/// What an [`ImageStep`] changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ImageStepKind {
    /// A paint's origin moves by a few pixels.
    MoveOrigin,
    /// A paint's m changes, and its origin where the footprint would
    /// else be off the surface.
    Enlarge,
    /// A paint gets another image or another source rectangle.
    Reimage,
    /// An instance gets a paint, or loses the one it has.
    Toggle,
    /// A rectangle of an image's texels is written.
    WriteTexels,
    /// An image is made again with other texels, and the paints of a colour
    /// image become opaque if they were not, or the reverse.
    Remake,
    /// An image is made again as it was; nothing on the surface changes.
    MakeAgain,
    /// A painted instance's opacity and colour change.
    Restyle,
    /// A painted instance moves under its paint.
    MoveInstance,
}

impl ImageStepKind {
    /// Every kind.
    pub const ALL: [Self; 9] = [
        Self::MoveOrigin,
        Self::Enlarge,
        Self::Reimage,
        Self::Toggle,
        Self::WriteTexels,
        Self::Remake,
        Self::MakeAgain,
        Self::Restyle,
        Self::MoveInstance,
    ];
}

/// One step of an [`ImageSequence`]: the scene after it and what a
/// renderer that keeps its images does to get there.
#[derive(Clone, Debug, PartialEq)]
pub struct ImageStep {
    /// What changed.
    pub kind: ImageStepKind,
    /// The scene after the step. Its damage covers every pixel the step
    /// changed and little else. Its fills are the initial scene's.
    pub scene: ImageSceneDesc,
    /// Images, by index, made anew: released, created and written whole.
    pub made: Vec<usize>,
    /// Rectangles of kept images whose texels were written.
    pub written: Vec<(usize, TexelRect)>,
}

/// A scene with images and steps that change it.
#[derive(Clone, Debug, PartialEq)]
pub struct ImageSequence {
    /// The seed.
    pub seed: u64,
    /// The first scene; its damage is the whole surface.
    pub initial: ImageSceneDesc,
    /// The steps, in order.
    pub steps: Vec<ImageStep>,
}

/// A random sequence: [`image_scene`] and `steps` steps, each of a kind
/// drawn from [`ImageStepKind::ALL`].
pub fn image_sequence(seed: u64, size: SurfaceSize, steps: usize) -> ImageSequence {
    let mut rng = Rng::new(seed ^ 0x1AA_6E5E);
    let (initial, mut opaque) = image_scene_and_opaque(seed, size);
    let mut scene = initial.clone();
    let steps = (0..steps)
        .map(|_| {
            let kind = pick(&mut rng, &ImageStepKind::ALL);
            image_step(&mut rng, &mut scene, &mut opaque, kind)
        })
        .collect();
    ImageSequence {
        seed,
        initial,
        steps,
    }
}

/// Applies a step of `kind` to `desc`, damage included. `opaque` is whether
/// each image's paints are.
fn image_step(
    rng: &mut Rng,
    desc: &mut ImageSceneDesc,
    opaque: &mut [bool],
    kind: ImageStepKind,
) -> ImageStep {
    let size = desc.scene.frame.size;
    let mut damage: Vec<Rect> = Vec::new();
    let mut made = Vec::new();
    let mut written = Vec::new();
    let k = rng.below(desc.paints.len());
    match kind {
        ImageStepKind::MoveOrigin | ImageStepKind::Enlarge | ImageStepKind::Reimage => {
            damage.push(desc.paint_bounds(k));
            let old = desc.paints[k];
            let p = &mut desc.paints[k];
            match kind {
                ImageStepKind::MoveOrigin => {
                    p.ax += rng.range(-5, 5) as i32;
                    p.ay += rng.range(-5, 5) as i32;
                }
                ImageStepKind::Enlarge => {
                    p.m = ((i64::from(p.m) + rng.range(1, MAX_M)) % (MAX_M + 1)) as u8;
                    let at = intersect(footprint(p), Rect::of_surface(size));
                    if at.is_empty() {
                        let length = |a: u32, b: u32| i64::from(b - a) << p.m;
                        let (s, w, h) = (p.source, size.width, size.height);
                        (p.ax, p.ay) = (
                            paint_origin(rng, w, length(s.u0, s.u1)),
                            paint_origin(rng, h, length(s.v0, s.v1)),
                        );
                    }
                }
                _ => {
                    let other = image_paint(rng, size, old.instance as usize, &desc.images, opaque);
                    (p.image, p.source, p.opaque) = (other.image, other.source, other.opaque);
                }
            }
            damage.push(desc.paint_bounds(k));
        }
        ImageStepKind::Toggle => {
            let i = rng.below(desc.scene.frame.instances.len());
            match desc
                .paints
                .binary_search_by_key(&(i as u32), |p| p.instance)
            {
                Ok(at) if desc.paints.len() > 1 => {
                    desc.paints.remove(at);
                }
                Ok(_) => {}
                Err(at) => desc
                    .paints
                    .insert(at, image_paint(rng, size, i, &desc.images, opaque)),
            }
            damage.push(desc.scene.instance_bounds(i));
        }
        ImageStepKind::WriteTexels => {
            let image = desc.paints[k].image;
            let i = image.0 as usize;
            let rect = random_write_rect(rng, desc.images[i].desc);
            let fresh = image_texels(rng, desc.images[i].desc);
            desc.images[i].write(rect, &fresh.rows(rect));
            for (j, p) in desc.paints.iter().enumerate() {
                if p.image == image {
                    damage.push(intersect(pixels_reading(p, rect), desc.paint_bounds(j)));
                }
            }
            written.push((i, rect));
        }
        ImageStepKind::Remake | ImageStepKind::MakeAgain => {
            let image = desc.paints[k].image;
            let i = image.0 as usize;
            if kind == ImageStepKind::Remake {
                let d = desc.images[i].desc;
                opaque[i] = d.kind == ImageKind::Color && !opaque[i];
                desc.images[i] = image_texels(rng, d);
                for j in 0..desc.paints.len() {
                    if desc.paints[j].image == image {
                        desc.paints[j].opaque = opaque[i];
                        damage.push(desc.paint_bounds(j));
                    }
                }
            } else {
                let (x, y) = (
                    rng.below(size.width as usize) as i32,
                    rng.below(size.height as usize) as i32,
                );
                damage.push(Rect::new(x, y, x + 6, y + 3));
            }
            made.push(i);
        }
        ImageStepKind::Restyle => {
            damage.push(desc.paint_bounds(k));
            let (o, c) = (opacity(rng), color(rng));
            let inst = &mut desc.scene.frame.instances[desc.paints[k].instance as usize];
            (inst.opacity, inst.color) = (o, c);
        }
        ImageStepKind::MoveInstance => {
            damage.push(desc.paint_bounds(k));
            let inst = &mut desc.scene.frame.instances[desc.paints[k].instance as usize];
            inst.dx += rng.range(-3, 3) as i32;
            inst.dy += rng.range(-3, 3) as i32;
            damage.push(desc.paint_bounds(k));
        }
    }
    desc.scene.frame.damage = damage;
    ImageStep {
        kind,
        scene: desc.clone(),
        made,
        written,
    }
}
