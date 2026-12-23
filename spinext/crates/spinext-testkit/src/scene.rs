// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Renderer-neutral scene descriptions.
//!
//! A [`SceneDesc`] is a scene (R16) before any implementation has made
//! rasters for it: its fills, each under a stable [`FillId`], and a
//! [`FrameDesc`] whose instances and group clips name fills where a
//! [`spinext_core::Frame`] names rasters ([`clip_of`], [`clip_fill`]).
//! [`SceneDesc::to_frame`] makes the frame once the fills have been
//! rasterized. [`from_corpus`] turns a [`CorpusScene`] into a scene
//! description, its clips included.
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
    Color, Fill, Frame, Group, GroupClip, Instance, Path, PathCommand, Point, RasterId, Rect,
    SurfaceSize, Transform,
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
    ///
    /// A group clip here names a fill, not a raster: its `raster` field
    /// holds the number of the fill, `RasterId(fill.0)`. [`clip_of`]
    /// makes such a clip and [`clip_fill`] reads it. [`FrameDesc::to_frame`]
    /// replaces it with the fill's raster and [`FrameDesc::used_fills`]
    /// lists it. Scene descriptions share the core [`Group`] type with
    /// frames so that [`FrameDesc::to_frame`] copies the groups and maps
    /// their fills in one pass, and so that the many `Group { .. }`
    /// literals building descriptions need no second type.
    pub groups: Vec<Group>,
    /// Damage rectangles in surface coordinates (R43).
    pub damage: Vec<Rect>,
}

/// The fill a group clip names in a scene description ([`FrameDesc::groups`]):
/// the clip's `raster` holds the fill's number. `None` for a group without
/// a clip.
pub fn clip_fill(group: &Group) -> Option<FillId> {
    group.clip.map(|c| FillId(c.raster.0))
}

/// The clip of a scene description that names `fill` at offset (dx, dy)
/// ([`FrameDesc::groups`]).
pub fn clip_of(fill: FillId, dx: i32, dy: i32) -> GroupClip {
    GroupClip {
        raster: RasterId(fill.0),
        dx,
        dy,
    }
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

    /// The frame with each fill, of an instance or of a group clip,
    /// replaced by its raster from `rasters`. Fails with the first fill id
    /// that `rasters` lacks: instances first, in z-order, then clips, in
    /// group order.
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
        let mut groups = self.groups.clone();
        for g in &mut groups {
            if let Some(clip) = &mut g.clip {
                let fill = FillId(clip.raster.0);
                clip.raster = *rasters.get(&fill).ok_or(fill)?;
            }
        }
        Ok(Frame {
            size: self.size,
            background: self.background,
            instances,
            groups,
            damage: self.damage.clone(),
            paints: Vec::new(),
        })
    }

    /// The group of number `g` (1-based), or `None` for the root and for
    /// numbers beyond G, as [`Frame::group`].
    pub fn group(&self, g: u32) -> Option<&Group> {
        (g as usize).checked_sub(1).and_then(|i| self.groups.get(i))
    }

    /// [`FrameDesc::group`], mutable.
    pub fn group_mut(&mut self, g: u32) -> Option<&mut Group> {
        (g as usize)
            .checked_sub(1)
            .and_then(|i| self.groups.get_mut(i))
    }

    /// The fills the instances and the group clips name, without repeats.
    pub fn used_fills(&self) -> BTreeSet<FillId> {
        let mut used: BTreeSet<FillId> = self.instance_fills();
        used.extend(self.groups.iter().filter_map(clip_fill));
        used
    }

    /// The fills the instances name, without repeats; group clips are
    /// left out.
    pub fn instance_fills(&self) -> BTreeSet<FillId> {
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
    /// The frame with each fill, of an instance or of a group clip,
    /// replaced by its raster from `rasters`; see [`FrameDesc::to_frame`].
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
///
/// A group's clips ([`corpus::SvgGroup::clips`]) become group clips
/// (R13): each clip outline is a fill, as the instances' are, under the
/// next id when the group is reached, placed at offset (0, 0). The frame
/// group made for a nested group takes its first clip along with its
/// opacity; each further clip, and each clip of the root, is a group of
/// opacity 255 with that clip around the contents. Without clips the
/// result is as before clips were mapped.
pub fn from_corpus(scene: &CorpusScene) -> SceneDesc {
    let size = SurfaceSize::new(scene.width, scene.height);
    let mut desc = SceneDesc {
        fills: BTreeMap::new(),
        frame: FrameDesc::new(size, Color::TRANSPARENT),
    };
    let inner = add_clip_groups(&scene.root.clips, 0, &mut desc);
    add_corpus_group(&scene.root, inner, &mut desc);
    desc
}

/// The fill of a corpus outline: the outline with the identity
/// transform, under the next fill id, which is returned.
fn add_corpus_fill(
    path: &kurbo::BezPath,
    rule: spinext_core::FillRule,
    desc: &mut SceneDesc,
) -> FillId {
    let id = FillId(desc.fills.len() as u32);
    desc.fills.insert(
        id,
        Arc::new(Fill {
            path: path_from_bezpath(path),
            rule,
            transform: Transform::IDENTITY,
        }),
    );
    id
}

/// A group clip at offset (0, 0) of a new fill of `clip`.
fn add_corpus_clip(clip: &corpus::SvgClip, desc: &mut SceneDesc) -> GroupClip {
    clip_of(add_corpus_fill(&clip.path, clip.rule, desc), 0, 0)
}

/// Adds, under group `parent`, a chain of groups of opacity 255, one per
/// clip of `clips` in order, each inside the one before. Returns the
/// innermost group's number, or `parent` when `clips` is empty.
fn add_clip_groups(clips: &[corpus::SvgClip], parent: u32, desc: &mut SceneDesc) -> u32 {
    let mut inner = parent;
    for clip in clips {
        let clip = add_corpus_clip(clip, desc);
        desc.frame.groups.push(Group {
            parent: inner,
            opacity: 255,
            clip: Some(clip),
        });
        inner = desc.frame.groups.len() as u32;
    }
    inner
}

fn add_corpus_group(group: &corpus::SvgGroup, number: u32, desc: &mut SceneDesc) {
    for item in &group.children {
        match item {
            corpus::Item::Group(child) => {
                let (first, rest) = match child.clips.split_first() {
                    Some((first, rest)) => (Some(add_corpus_clip(first, desc)), rest),
                    None => (None, &[][..]),
                };
                desc.frame.groups.push(Group {
                    parent: number,
                    opacity: opacity_byte(child.opacity),
                    clip: first,
                });
                let child_number = desc.frame.groups.len() as u32;
                let inner = add_clip_groups(rest, child_number, desc);
                add_corpus_group(child, inner, desc);
            }
            corpus::Item::Fill(fill) => {
                let id = add_corpus_fill(&fill.path, fill.rule, desc);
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

// ---------------------------------------------------------------- anchoring

/// The centre of the box around every point of `path`, control points
/// included; `None` for a path with no points.
pub fn control_box_centre(path: &Path) -> Option<Point> {
    let mut points = path.commands.iter().flat_map(|cmd| match *cmd {
        PathCommand::MoveTo(p) | PathCommand::LineTo(p) => [Some(p), None, None],
        PathCommand::QuadTo(c, p) => [Some(c), Some(p), None],
        PathCommand::CubicTo(c1, c2, p) => [Some(c1), Some(c2), Some(p)],
        PathCommand::Close => [None, None, None],
    });
    let first = points.find_map(|p| p)?;
    let (mut x0, mut y0, mut x1, mut y1) = (first.x, first.y, first.x, first.y);
    for p in points.flatten() {
        x0 = x0.min(p.x);
        y0 = y0.min(p.y);
        x1 = x1.max(p.x);
        y1 = y1.max(p.y);
    }
    Some(Point::new((x0 + x1) / 2.0, (y0 + y1) / 2.0))
}

/// Anchors every fill of `desc` (design/013, "Terms"): moves each fill's
/// path by minus the centre of its control-point box
/// ([`control_box_centre`]), so that the box is centred on the origin,
/// and returns those centres, the anchors, by fill id. A fill with no
/// points keeps its path and has the anchor (0, 0). Instances, groups and
/// fill transforms are unchanged, so a fill with the identity transform
/// drawn at its anchor plus its instance's offset covers what it covered
/// before, up to the rounding of the subtraction.
pub fn anchor_fills(desc: &mut SceneDesc) -> BTreeMap<FillId, Point> {
    let mut anchors = BTreeMap::new();
    for (&id, fill) in desc.fills.iter_mut() {
        let anchor = control_box_centre(&fill.path).unwrap_or(Point::new(0.0, 0.0));
        if anchor != Point::new(0.0, 0.0) {
            let path = map_points(&fill.path, |p| Point::new(p.x - anchor.x, p.y - anchor.y));
            *fill = Arc::new(Fill {
                path,
                rule: fill.rule,
                transform: fill.transform,
            });
        }
        anchors.insert(id, anchor);
    }
    anchors
}

#[cfg(test)]
mod tests {
    use super::*;
    use spinext_core::FillRule;

    /// Anchoring centres each fill's control-point box on the origin,
    /// returns the centres, and keeps every point's position relative to
    /// its anchor; a fill with no points keeps the anchor (0, 0).
    /// Mutation, run and restored (D-19): x moved by the anchor's y fails
    /// here.
    #[test]
    fn anchoring_centres_each_fill() {
        let mut p = rect_path(2.0, 4.0, 10.0, 6.0);
        p.move_to(2.0, 4.0).cubic_to(
            Point::new(12.0, -2.0),
            Point::new(3.0, 5.0),
            Point::new(2.0, 4.0),
        );
        let mut desc = SceneDesc {
            fills: BTreeMap::new(),
            frame: FrameDesc::new(SurfaceSize::new(4, 4), Color::WHITE),
        };
        for (id, path) in [
            (1, p.clone()),
            (5, rect_path(-3.0, -1.0, 1.0, 7.0)),
            (6, Path::new()),
        ] {
            desc.fills.insert(
                FillId(id),
                Arc::new(Fill {
                    path,
                    rule: FillRule::EvenOdd,
                    transform: Transform::IDENTITY,
                }),
            );
        }
        let before = desc.clone();
        let anchors = anchor_fills(&mut desc);
        assert_eq!(anchors[&FillId(1)], Point::new(7.0, 2.0));
        assert_eq!(anchors[&FillId(5)], Point::new(-1.0, 3.0));
        assert_eq!(anchors[&FillId(6)], Point::new(0.0, 0.0));
        for (id, fill) in &desc.fills {
            if !fill.path.commands.is_empty() {
                assert_eq!(control_box_centre(&fill.path), Some(Point::new(0.0, 0.0)));
            }
            let a = anchors[id];
            let back = map_points(&fill.path, |q| Point::new(q.x + a.x, q.y + a.y));
            assert_eq!(back, before.fills[id].path, "{id}");
            assert_eq!(fill.rule, FillRule::EvenOdd);
        }
        assert_eq!(desc.frame, before.frame);
    }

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
    fn to_frame_maps_clip_fills_and_used_fills_lists_them() {
        let size = SurfaceSize::new(4, 4);
        let mut frame = FrameDesc::new(size, Color::WHITE);
        frame.groups = vec![
            Group {
                parent: 0,
                opacity: 200,
                clip: Some(clip_of(FillId(9), -2, 3)),
            },
            Group {
                parent: 1,
                opacity: 255,
                clip: None,
            },
            Group {
                parent: 2,
                opacity: 255,
                clip: Some(clip_of(FillId(3), 0, 0)),
            },
        ];
        frame.instances.push(InstanceDesc {
            fill: FillId(3),
            dx: 0,
            dy: 0,
            color: Color::WHITE,
            opacity: 255,
            clip: Rect::of_surface(size),
            group: 3,
        });
        assert_eq!(clip_fill(&frame.groups[0]), Some(FillId(9)));
        assert_eq!(clip_fill(&frame.groups[1]), None);
        assert_eq!(frame.used_fills(), BTreeSet::from([FillId(3), FillId(9)]));
        assert_eq!(frame.instance_fills(), BTreeSet::from([FillId(3)]));

        // Instances are mapped first, then clips in group order.
        let mut map = BTreeMap::new();
        assert_eq!(frame.to_frame(&map), Err(FillId(3)));
        map.insert(FillId(3), RasterId(30));
        assert_eq!(frame.to_frame(&map), Err(FillId(9)));
        map.insert(FillId(9), RasterId(90));
        let f = frame.to_frame(&map).unwrap();
        assert_eq!(
            f.groups[0].clip,
            Some(GroupClip {
                raster: RasterId(90),
                dx: -2,
                dy: 3,
            })
        );
        assert_eq!(f.groups[1].clip, None);
        assert_eq!(
            f.groups[2].clip,
            Some(GroupClip {
                raster: RasterId(30),
                dx: 0,
                dy: 0,
            })
        );
        assert_eq!(
            (f.groups[0].parent, f.groups[0].opacity),
            (0, 200),
            "only the clip's raster changes"
        );
        assert_eq!(f.instances[0].raster, RasterId(30));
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
