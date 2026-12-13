// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Renderer-neutral scene descriptions.
//!
//! A [`SceneDesc`] is a scene (R16) before any implementation has made
//! rasters for it: its fills, each under a stable [`FillId`], and a
//! [`FrameDesc`] whose instances name fills where a
//! [`spinext_core::Frame`] names rasters. [`SceneDesc::to_frame`] makes
//! the frame once the fills have been rasterized. [`from_corpus`] turns a
//! [`CorpusScene`] into a scene description.
//!
//! [`fill_bounds`] and [`instance_bounds`] (or [`bounds_at`], from cached
//! fill bounds) give the conservative boxes that the sequence generator,
//! the workload statistics and the multi-app generator use for damage and
//! culling. [`map_points`] maps every point of a path.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;

use kurbo::PathEl;
use spinext_core::{
    Color, Fill, Frame, Group, Instance, Path, PathCommand, Point, RasterId, Rect, SurfaceSize,
    Transform,
};

use crate::corpus::{self, CorpusScene};

/// A stable name for a fill within a scene or a sequence of scenes. A
/// fill id always names the same fill content: a generator that changes a
/// fill's content gives it a new id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FillId(pub u32);

impl fmt::Display for FillId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "fill {}", self.0)
    }
}

/// An instance (R12) that names a fill instead of a raster.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct InstanceDesc {
    /// The fill placed.
    pub fill: FillId,
    /// Offset x in whole pixels.
    pub dx: i32,
    /// Offset y in whole pixels.
    pub dy: i32,
    /// Colour (R5).
    pub color: Color,
    /// Opacity 0..=255.
    pub opacity: u8,
    /// Clip rectangle in surface coordinates.
    pub clip: Rect,
    /// The group: 0 for the root, else 1..=G (R13).
    pub group: u32,
}

impl InstanceDesc {
    /// The instance with `raster` in place of its fill.
    pub fn with_raster(&self, raster: RasterId) -> Instance {
        Instance {
            raster,
            dx: self.dx,
            dy: self.dy,
            color: self.color,
            opacity: self.opacity,
            clip: self.clip,
            group: self.group,
        }
    }
}

/// A frame (R14) whose instances name fills.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrameDesc {
    /// Surface size W × H.
    pub size: SurfaceSize,
    /// Background colour (R5).
    pub background: Color,
    /// Instances in z-order, first is bottom-most.
    pub instances: Vec<InstanceDesc>,
    /// Groups 1..=G; group g is `groups[g - 1]`.
    pub groups: Vec<Group>,
    /// Damage rectangles in surface coordinates (R43).
    pub damage: Vec<Rect>,
}

impl FrameDesc {
    /// A frame with no instances or groups and damage over the whole
    /// surface.
    pub fn new(size: SurfaceSize, background: Color) -> Self {
        Self {
            size,
            background,
            instances: Vec::new(),
            groups: Vec::new(),
            damage: vec![Rect::of_surface(size)],
        }
    }

    /// The frame with each fill replaced by its raster from `rasters`.
    /// Fails with the first fill id, in z-order, that `rasters` lacks.
    pub fn to_frame(&self, rasters: &BTreeMap<FillId, RasterId>) -> Result<Frame, FillId> {
        let instances = self
            .instances
            .iter()
            .map(|inst| {
                rasters
                    .get(&inst.fill)
                    .map(|&raster| inst.with_raster(raster))
                    .ok_or(inst.fill)
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Frame {
            size: self.size,
            background: self.background,
            instances,
            groups: self.groups.clone(),
            damage: self.damage.clone(),
        })
    }

    /// The fills the instances name, without repeats.
    pub fn used_fills(&self) -> BTreeSet<FillId> {
        self.instances.iter().map(|inst| inst.fill).collect()
    }

    /// The chain of group `g` (R13), outermost first; empty for the root.
    /// Assumes the group structure is valid.
    pub fn chain(&self, g: u32) -> Vec<u32> {
        let mut chain = Vec::new();
        let mut g = g;
        while g != 0 {
            chain.push(g);
            g = self.groups[g as usize - 1].parent;
        }
        chain.reverse();
        chain
    }
}

/// A scene (R16) before rasterizing: fills under stable ids and a frame
/// that names them.
#[derive(Clone, Debug, PartialEq)]
pub struct SceneDesc {
    /// The fills. Every fill an instance names is here. Fills are shared,
    /// so that the scenes of a sequence, which mostly use the same fills,
    /// hold one copy of each path between them.
    pub fills: BTreeMap<FillId, Arc<Fill>>,
    /// The frame.
    pub frame: FrameDesc,
}

impl SceneDesc {
    /// The frame with each fill replaced by its raster from `rasters`;
    /// see [`FrameDesc::to_frame`].
    pub fn to_frame(&self, rasters: &BTreeMap<FillId, RasterId>) -> Result<Frame, FillId> {
        self.frame.to_frame(rasters)
    }

    /// The conservative bounds of instance `k`; see [`instance_bounds`].
    ///
    /// # Panics
    ///
    /// If `k` is out of range or its fill is missing.
    pub fn instance_bounds(&self, k: usize) -> Rect {
        let inst = &self.frame.instances[k];
        instance_bounds(&self.fills[&inst.fill], inst)
    }
}

// ------------------------------------------------------------------ bounds

/// The path with every point, control points included, replaced by
/// `f(point)`.
pub fn map_points(path: &Path, f: impl Fn(Point) -> Point) -> Path {
    let commands = path
        .commands
        .iter()
        .map(|cmd| match *cmd {
            PathCommand::MoveTo(p) => PathCommand::MoveTo(f(p)),
            PathCommand::LineTo(p) => PathCommand::LineTo(f(p)),
            PathCommand::QuadTo(c, p) => PathCommand::QuadTo(f(c), f(p)),
            PathCommand::CubicTo(c1, c2, p) => PathCommand::CubicTo(f(c1), f(c2), f(p)),
            PathCommand::Close => PathCommand::Close,
        })
        .collect();
    Path { commands }
}

/// The control points of `fill` transformed as R18 does, in pixels.
pub fn transformed_points(fill: &Fill) -> Vec<(f64, f64)> {
    let m = fill.transform;
    let tr = |p: &Point| ((m.m00 * p.x) + (m.m01 * p.y), (m.m10 * p.x) + (m.m11 * p.y));
    let mut out = Vec::new();
    for cmd in &fill.path.commands {
        match cmd {
            PathCommand::MoveTo(p) | PathCommand::LineTo(p) => out.push(tr(p)),
            PathCommand::QuadTo(c, p) => out.extend([tr(c), tr(p)]),
            PathCommand::CubicTo(c1, c2, p) => out.extend([tr(c1), tr(c2), tr(p)]),
            PathCommand::Close => {}
        }
    }
    out
}

/// A box of whole pixels, in the fill's own grid, outside which the fill
/// has no coverage: the smallest box of whole pixels around its
/// transformed control points, grown by one pixel on every side. `None`
/// for a path with no points. Preparation rounds by at most half a
/// subpixel and flattened points stay within the control points' convex
/// hull (R19, R20), so the margin is generous. Assumes the points are
/// finite and within R7's limits.
pub fn fill_bounds(fill: &Fill) -> Option<Rect> {
    let points = transformed_points(fill);
    let (&first, rest) = points.split_first()?;
    let (mut x0, mut y0, mut x1, mut y1) = (first.0, first.1, first.0, first.1);
    for &(x, y) in rest {
        x0 = x0.min(x);
        y0 = y0.min(y);
        x1 = x1.max(x);
        y1 = y1.max(y);
    }
    Some(Rect::new(
        x0.floor() as i32 - 1,
        y0.floor() as i32 - 1,
        x1.ceil() as i32 + 1,
        y1.ceil() as i32 + 1,
    ))
}

/// The intersection of two rectangles; empty rectangles stay empty.
pub fn intersect(a: Rect, b: Rect) -> Rect {
    Rect::new(
        a.x0.max(b.x0),
        a.y0.max(b.y0),
        a.x1.min(b.x1),
        a.y1.min(b.y1),
    )
}

/// The conservative bounds of an instance of `fill`: [`fill_bounds`]
/// moved by the instance's offset and intersected with its clip. Outside
/// it the instance's coverage is 0 (R37), so it changes no pixel there.
/// May be empty.
pub fn instance_bounds(fill: &Fill, inst: &InstanceDesc) -> Rect {
    bounds_at(fill_bounds(fill), inst.dx, inst.dy, inst.clip)
}

/// [`instance_bounds`] from the fill's precomputed [`fill_bounds`], for
/// callers that cache them: `bounds` moved by (dx, dy), saturating, and
/// intersected with `clip`. Empty for `None`.
pub fn bounds_at(bounds: Option<Rect>, dx: i32, dy: i32, clip: Rect) -> Rect {
    let Some(b) = bounds else {
        return Rect::default();
    };
    let moved = Rect::new(
        b.x0.saturating_add(dx),
        b.y0.saturating_add(dy),
        b.x1.saturating_add(dx),
        b.y1.saturating_add(dy),
    );
    intersect(moved, clip)
}

// ------------------------------------------------------- corpus conversion

/// R4: the integer nearest to v / 255.
pub fn div255(v: u32) -> u32 {
    (v + 128 + ((v + 128) >> 8)) >> 8
}

/// The integer nearest to `opacity`·255, clamped to 0..=255.
fn opacity_byte(opacity: f32) -> u8 {
    (f64::from(opacity) * 255.0).round().clamp(0.0, 255.0) as u8
}

/// A straight-alpha colour premultiplied with div255(c·a) per channel
/// (R4, R5).
pub fn premultiply(straight: [u8; 4]) -> Color {
    let a = u32::from(straight[3]);
    let p = |c: u8| div255(u32::from(c) * a) as u8;
    Color::new(p(straight[0]), p(straight[1]), p(straight[2]), straight[3])
}

/// A corpus outline as a Spinext path with the same commands. A drawing
/// command that follows `Close`, or comes first, gets a `MoveTo` to the
/// current subpath's start (the origin if there is none), as R9 requires.
pub fn path_from_bezpath(path: &kurbo::BezPath) -> Path {
    let pt = |p: kurbo::Point| Point::new(p.x, p.y);
    let mut out = Path::new();
    let mut start = Point::new(0.0, 0.0);
    let mut need_move = true;
    for el in path.elements() {
        let drawing = !matches!(el, PathEl::MoveTo(_) | PathEl::ClosePath);
        if drawing && need_move {
            out.commands.push(PathCommand::MoveTo(start));
            need_move = false;
        }
        match *el {
            PathEl::MoveTo(p) => {
                start = pt(p);
                out.commands.push(PathCommand::MoveTo(start));
                need_move = false;
            }
            PathEl::LineTo(p) => {
                out.commands.push(PathCommand::LineTo(pt(p)));
            }
            PathEl::QuadTo(c, p) => {
                out.commands.push(PathCommand::QuadTo(pt(c), pt(p)));
            }
            PathEl::CurveTo(c1, c2, p) => {
                out.commands
                    .push(PathCommand::CubicTo(pt(c1), pt(c2), pt(p)));
            }
            PathEl::ClosePath => {
                if !need_move {
                    out.commands.push(PathCommand::Close);
                }
                need_move = true;
            }
        }
    }
    out
}

/// Converts a corpus scene. Fills keep the corpus outline with the
/// identity transform (it is already in surface pixels) and get ids 0, 1,
/// ... in paint order. Each fill becomes one instance at offset (0, 0)
/// with the colour premultiplied by [`premultiply`], opacity the nearest
/// integer to opacity·255, and the whole surface as clip. The root group
/// is the frame's root; every nested group becomes a frame group with the
/// same parent and its opacity converted the same way. The background is
/// (0, 0, 0, 0) and the damage is the whole surface.
pub fn from_corpus(scene: &CorpusScene) -> SceneDesc {
    let size = SurfaceSize::new(scene.width, scene.height);
    let mut desc = SceneDesc {
        fills: BTreeMap::new(),
        frame: FrameDesc::new(size, Color::TRANSPARENT),
    };
    add_corpus_group(&scene.root, 0, &mut desc);
    desc
}

fn add_corpus_group(group: &corpus::SvgGroup, number: u32, desc: &mut SceneDesc) {
    for item in &group.children {
        match item {
            corpus::Item::Group(child) => {
                desc.frame.groups.push(Group {
                    parent: number,
                    opacity: opacity_byte(child.opacity),
                    clip: None,
                });
                let child_number = desc.frame.groups.len() as u32;
                add_corpus_group(child, child_number, desc);
            }
            corpus::Item::Fill(fill) => {
                let id = FillId(desc.fills.len() as u32);
                desc.fills.insert(
                    id,
                    Arc::new(Fill {
                        path: path_from_bezpath(&fill.path),
                        rule: fill.rule,
                        transform: Transform::IDENTITY,
                    }),
                );
                desc.frame.instances.push(InstanceDesc {
                    fill: id,
                    dx: 0,
                    dy: 0,
                    color: premultiply(fill.color),
                    opacity: opacity_byte(fill.opacity),
                    clip: Rect::of_surface(desc.frame.size),
                    group: number,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use spinext_core::FillRule;

    fn rect_path(x0: f64, y0: f64, x1: f64, y1: f64) -> Path {
        let mut p = Path::new();
        p.move_to(x0, y0)
            .line_to(x1, y0)
            .line_to(x1, y1)
            .line_to(x0, y1)
            .close();
        p
    }

    #[test]
    fn div255_examples() {
        assert_eq!(div255(16384), 64);
        assert_eq!(div255(0), 0);
        assert_eq!(div255(65025), 255);
        for v in 0..=65025u32 {
            let exact = (2 * v + 255) / 510;
            assert_eq!(div255(v), exact, "{v}");
        }
    }

    #[test]
    fn bounds_cover_control_points_with_margin() {
        let fill = Fill {
            path: rect_path(0.5, 1.25, 3.0, 4.75),
            rule: FillRule::NonZero,
            transform: Transform::new(2.0, 0.0, 0.0, 1.0),
        };
        assert_eq!(fill_bounds(&fill), Some(Rect::new(0, 0, 7, 6)));
        let inst = InstanceDesc {
            fill: FillId(0),
            dx: 10,
            dy: -2,
            color: Color::WHITE,
            opacity: 255,
            clip: Rect::new(0, 0, 12, 100),
            group: 0,
        };
        assert_eq!(instance_bounds(&fill, &inst), Rect::new(10, 0, 12, 4));
        let empty = Fill {
            path: Path::new(),
            rule: FillRule::NonZero,
            transform: Transform::IDENTITY,
        };
        assert_eq!(fill_bounds(&empty), None);
        assert!(instance_bounds(&empty, &inst).is_empty());
    }

    #[test]
    fn to_frame_maps_fills_and_reports_missing() {
        let size = SurfaceSize::new(4, 4);
        let mut frame = FrameDesc::new(size, Color::WHITE);
        for fill in [FillId(3), FillId(7), FillId(3)] {
            frame.instances.push(InstanceDesc {
                fill,
                dx: 1,
                dy: 2,
                color: Color::WHITE,
                opacity: 9,
                clip: Rect::of_surface(size),
                group: 0,
            });
        }
        let mut map = BTreeMap::from([(FillId(3), RasterId(30))]);
        assert_eq!(frame.to_frame(&map), Err(FillId(7)));
        map.insert(FillId(7), RasterId(70));
        let f = frame.to_frame(&map).unwrap();
        let rasters: Vec<u32> = f.instances.iter().map(|i| i.raster.0).collect();
        assert_eq!(rasters, vec![30, 70, 30]);
        assert_eq!((f.instances[1].dx, f.instances[1].dy), (1, 2));
        assert_eq!(f.instances[1].opacity, 9);
        assert_eq!(frame.used_fills().len(), 2);
    }

    #[test]
    fn bezpath_conversion_follows_r9() {
        let mut b = kurbo::BezPath::new();
        b.move_to((1.0, 1.0));
        b.line_to((2.0, 1.0));
        b.close_path();
        b.line_to((3.0, 3.0));
        b.quad_to((4.0, 4.0), (5.0, 3.0));
        b.close_path();
        b.close_path();
        let p = path_from_bezpath(&b);
        assert_eq!(spinext_core::validate_path(&p), Ok(()));
        assert_eq!(
            p.commands,
            vec![
                PathCommand::MoveTo(Point::new(1.0, 1.0)),
                PathCommand::LineTo(Point::new(2.0, 1.0)),
                PathCommand::Close,
                PathCommand::MoveTo(Point::new(1.0, 1.0)),
                PathCommand::LineTo(Point::new(3.0, 3.0)),
                PathCommand::QuadTo(Point::new(4.0, 4.0), Point::new(5.0, 3.0)),
                PathCommand::Close,
            ]
        );
    }
}
