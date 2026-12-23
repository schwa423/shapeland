// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Instances, groups and frames (R12 to R16, R48), and frame validation.
//! Images and paints are in [`crate::image`].

use alloc::vec;
use alloc::vec::Vec;

use crate::color::{Color, validate_color};
use crate::error::{ColorSite, Error};
use crate::image::{ImageDesc, ImageId, Paint, validate_paints};
use crate::limits::{
    MAX_DAMAGE_RECTS, MAX_GROUP_DEPTH, MAX_GROUPS, MAX_INSTANCE_OFFSET, MAX_INSTANCES,
    MAX_RECT_COORDINATE, MAX_SURFACE_DIMENSION, MIN_SURFACE_DIMENSION,
};

/// R16: a handle to a raster that an implementation holds. Handles are
/// plain ids, so a frame can name rasters of any implementation; only the
/// implementation that returned a handle can resolve it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RasterId(pub u32);

/// R12, R14: a rectangle [x0, x1) × [y0, y1) of whole pixels. It is empty
/// when x0 ≥ x1 or y0 ≥ y1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Rect {
    /// Left edge, inclusive.
    pub x0: i32,
    /// Top edge, inclusive.
    pub y0: i32,
    /// Right edge, exclusive.
    pub x1: i32,
    /// Bottom edge, exclusive.
    pub y1: i32,
}

impl Rect {
    /// The rectangle [x0, x1) × [y0, y1). Note the argument order: both
    /// corners, top-left first.
    pub const fn new(x0: i32, y0: i32, x1: i32, y1: i32) -> Self {
        Self { x0, y0, x1, y1 }
    }

    /// [0, size.width) × [0, size.height).
    pub const fn of_surface(size: SurfaceSize) -> Self {
        Self::new(0, 0, size.width as i32, size.height as i32)
    }

    /// True when x0 ≥ x1 or y0 ≥ y1.
    pub const fn is_empty(&self) -> bool {
        self.x0 >= self.x1 || self.y0 >= self.y1
    }

    /// True when pixel (x, y) lies in the rectangle.
    pub const fn contains(&self, x: i32, y: i32) -> bool {
        self.x0 <= x && x < self.x1 && self.y0 <= y && y < self.y1
    }

    /// The number of pixels, 0 when empty.
    pub const fn area(&self) -> u64 {
        if self.is_empty() {
            0
        } else {
            (self.x1 as i64 - self.x0 as i64) as u64 * (self.y1 as i64 - self.y0 as i64) as u64
        }
    }

    /// R7: true when every coordinate has |v| ≤ 2^30.
    pub const fn in_range(&self) -> bool {
        self.x0.unsigned_abs() <= MAX_RECT_COORDINATE as u32
            && self.y0.unsigned_abs() <= MAX_RECT_COORDINATE as u32
            && self.x1.unsigned_abs() <= MAX_RECT_COORDINATE as u32
            && self.y1.unsigned_abs() <= MAX_RECT_COORDINATE as u32
    }
}

/// R7, R14: a surface size W × H in pixels; valid when 1 ≤ W, H ≤ 8192.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SurfaceSize {
    /// Width W.
    pub width: u32,
    /// Height H.
    pub height: u32,
}

impl SurfaceSize {
    /// A size from width and height. Does not validate.
    pub const fn new(width: u32, height: u32) -> Self {
        Self { width, height }
    }

    /// R7: checks 1 ≤ W, H ≤ 8192.
    pub fn validate(self) -> Result<(), Error> {
        let ok = |v: u32| (MIN_SURFACE_DIMENSION..=MAX_SURFACE_DIMENSION).contains(&v);
        if ok(self.width) && ok(self.height) {
            Ok(())
        } else {
            Err(Error::SurfaceSize {
                width: self.width,
                height: self.height,
            })
        }
    }
}

/// R12: one placement of a raster in a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Instance {
    /// The raster placed.
    pub raster: RasterId,
    /// Offset x in whole pixels: raster pixel (i, j) lands on surface pixel
    /// (i + dx, j + dy). R7: |dx| ≤ 2^20.
    pub dx: i32,
    /// Offset y in whole pixels. R7: |dy| ≤ 2^20.
    pub dy: i32,
    /// Colour (R5).
    pub color: Color,
    /// Opacity 0..=255 (R7, R38).
    pub opacity: u8,
    /// Clip rectangle in surface coordinates; may be empty or extend past
    /// the surface. R7: every coordinate has |v| ≤ 2^30.
    pub clip: Rect,
    /// The group: 0 for the root, else a group number 1..=G (R13).
    pub group: u32,
}

/// R13, R48: a group's clip, a raster placed at a whole-pixel offset.
/// Clip raster pixel (i, j) lands on surface pixel (i + dx, j + dy), and
/// its coverage there, with the clip raster's fill rule and no clip
/// rectangle, is the group's clip coverage c_g (R48).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GroupClip {
    /// The clip raster. It must be held by the implementation (R13); it
    /// may also be used by instances (R46).
    pub raster: RasterId,
    /// Offset x in whole pixels. R7: |dx| ≤ 2^20.
    pub dx: i32,
    /// Offset y in whole pixels. R7: |dy| ≤ 2^20.
    pub dy: i32,
}

/// R13: a group. Groups of a frame are numbered from 1; group g is
/// `Frame::groups[g - 1]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Group {
    /// Parent p(g), with 0 ≤ p(g) < g; 0 is the root.
    pub parent: u32,
    /// Opacity 0..=255, combined with the clip coverage into the group's
    /// factor (R48) and applied when the group closes (R40).
    pub opacity: u8,
    /// The optional clip (R13, R48). Without one, c_g = 255 at every
    /// pixel. The clip sits on the group, not on each instance, because
    /// clipping instances one by one leaves seams of background where
    /// clipped instances abut along the clip's edge, and a separate clip
    /// scope would cost a second level for a clipped translucent view.
    pub clip: Option<GroupClip>,
}

/// R14: a frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    /// Surface size W × H.
    pub size: SurfaceSize,
    /// Background colour (R5).
    pub background: Color,
    /// Instances in z-order, first is bottom-most.
    pub instances: Vec<Instance>,
    /// Groups 1..=G; group g is `groups[g - 1]`.
    pub groups: Vec<Group>,
    /// Damage rectangles in surface coordinates (R43).
    pub damage: Vec<Rect>,
    /// Paints (R50), each naming one instance, in increasing instance
    /// order, at most one an instance.
    pub paints: Vec<Paint>,
}

impl Frame {
    /// A frame with no instances, groups or paints and one damage rectangle
    /// covering the surface, which makes a render a full-frame render
    /// (R44).
    pub fn new(size: SurfaceSize, background: Color) -> Self {
        Self {
            size,
            background,
            instances: Vec::new(),
            groups: Vec::new(),
            damage: vec![Rect::of_surface(size)],
            paints: Vec::new(),
        }
    }

    /// The group of number `g` (1-based), or `None` for the root and for
    /// numbers beyond G.
    pub fn group(&self, g: u32) -> Option<&Group> {
        (g as usize).checked_sub(1).and_then(|i| self.groups.get(i))
    }

    /// R13: the chain of group `g`, outermost first: the groups from the
    /// top level down to `g` itself. Empty for the root, 0.
    ///
    /// # Panics
    ///
    /// If `g` or a group on its chain is not a group of the frame, or a
    /// group's parent is not below it. Meant for frames whose groups pass
    /// [`validate_frame`]'s R13 checks.
    pub fn chain(&self, g: u32) -> Vec<u32> {
        let mut chain = Vec::new();
        self.chain_into(g, &mut chain);
        chain
    }

    /// [`Frame::chain`] written into `out`, which is cleared first, so a
    /// caller walking many instances can reuse one buffer.
    ///
    /// # Panics
    ///
    /// As [`Frame::chain`].
    pub fn chain_into(&self, g: u32, out: &mut Vec<u32>) {
        out.clear();
        let mut g = g;
        while g != 0 {
            out.push(g);
            let group = self.group(g).expect("every group on a chain exists");
            assert!(group.parent < g, "R13: p(g) < g");
            g = group.parent;
        }
        out.reverse();
    }
}

/// Checks everything about a frame that can be checked without
/// rasterizing. `is_known` says whether a raster handle is held by the
/// implementation. Returns the first error found, checking in this order:
///
/// 1. surface size (R7);
/// 2. background colour (R5);
/// 3. counts: instances, then groups, then damage rectangles (R7);
/// 4. groups in ascending number: parent less than the group (R13), then
///    depth at most 32 (R7, R13), then, for a group with a clip, clip
///    raster known (R13), then clip offset range (R7);
/// 5. instances in z-order, each: group exists (R12), raster known,
///    offset range (R7), colour (R5), clip range (R7);
/// 6. contiguity (R15), scanning instances in z-order; the error names
///    the first instance that reopens a group and the outermost such
///    group;
/// 7. damage rectangles in order, range (R7);
/// 8. paints (R7), as [`validate_frame_with_images`] checks them with no
///    image held: a frame with a paint fails with [`Error::UnknownImage`]
///    unless its first paint's instance is in error.
pub fn validate_frame(frame: &Frame, is_known: impl FnMut(RasterId) -> bool) -> Result<(), Error> {
    validate_frame_with_images(frame, is_known, |_| None)
}

/// [`validate_frame`] for a renderer that holds images: `image_of` gives
/// what a held image is, and `None` for an id that is not held. The
/// checks are [`validate_frame`]'s, in its order; the paints come last, in
/// list order, each in this order: its instance exists and is above the
/// previous paint's; its image is held; its source rectangle is not empty
/// and lies inside the image; m; the origin (R7).
pub fn validate_frame_with_images(
    frame: &Frame,
    mut is_known: impl FnMut(RasterId) -> bool,
    image_of: impl FnMut(ImageId) -> Option<ImageDesc>,
) -> Result<(), Error> {
    frame.size.validate()?;
    validate_color(frame.background, ColorSite::Background)?;

    if frame.instances.len() > MAX_INSTANCES {
        return Err(Error::TooManyInstances {
            count: frame.instances.len(),
        });
    }
    if frame.groups.len() > MAX_GROUPS {
        return Err(Error::TooManyGroups {
            count: frame.groups.len(),
        });
    }
    if frame.damage.len() > MAX_DAMAGE_RECTS {
        return Err(Error::TooManyDamageRects {
            count: frame.damage.len(),
        });
    }

    // depth[g] is the chain length of group g; depth[0] = 0 is the root.
    let mut depth = vec![0usize; frame.groups.len() + 1];
    for (i, group) in frame.groups.iter().enumerate() {
        let g = i as u32 + 1;
        if group.parent >= g {
            return Err(Error::InvalidParent {
                group: g,
                parent: group.parent,
            });
        }
        let d = depth[group.parent as usize] + 1;
        if d > MAX_GROUP_DEPTH {
            return Err(Error::GroupTooDeep { group: g, depth: d });
        }
        depth[g as usize] = d;
        if let Some(clip) = group.clip {
            if !is_known(clip.raster) {
                return Err(Error::UnknownGroupClipRaster {
                    group: g,
                    raster: clip.raster,
                });
            }
            if clip.dx.unsigned_abs() > MAX_INSTANCE_OFFSET as u32
                || clip.dy.unsigned_abs() > MAX_INSTANCE_OFFSET as u32
            {
                return Err(Error::GroupClipOffsetOutOfRange {
                    group: g,
                    dx: clip.dx,
                    dy: clip.dy,
                });
            }
        }
    }

    for (k, inst) in frame.instances.iter().enumerate() {
        if inst.group as usize > frame.groups.len() {
            return Err(Error::UnknownGroup {
                instance: k,
                group: inst.group,
            });
        }
        if !is_known(inst.raster) {
            return Err(Error::UnknownRaster {
                raster: inst.raster,
                instance: Some(k),
            });
        }
        if inst.dx.unsigned_abs() > MAX_INSTANCE_OFFSET as u32
            || inst.dy.unsigned_abs() > MAX_INSTANCE_OFFSET as u32
        {
            return Err(Error::InstanceOffsetOutOfRange {
                instance: k,
                dx: inst.dx,
                dy: inst.dy,
            });
        }
        validate_color(inst.color, ColorSite::Instance(k))?;
        if !inst.clip.in_range() {
            return Err(Error::ClipOutOfRange {
                instance: k,
                rect: inst.clip,
            });
        }
    }

    check_contiguity(frame)?;

    for (index, rect) in frame.damage.iter().enumerate() {
        if !rect.in_range() {
            return Err(Error::DamageOutOfRange { index, rect: *rect });
        }
    }
    validate_paints(frame, image_of)
}

/// R15: walks the instances in z-order keeping the chain of open groups,
/// as R40 does. A group that has been closed must never be opened again.
/// Assumes the group structure and instance group numbers are valid.
fn check_contiguity(frame: &Frame) -> Result<(), Error> {
    let mut closed = vec![false; frame.groups.len() + 1];
    let mut open: Vec<u32> = Vec::with_capacity(MAX_GROUP_DEPTH);
    let mut chain: Vec<u32> = Vec::with_capacity(MAX_GROUP_DEPTH);
    for (k, inst) in frame.instances.iter().enumerate() {
        frame.chain_into(inst.group, &mut chain);
        let common = open
            .iter()
            .zip(chain.iter())
            .take_while(|(a, b)| a == b)
            .count();
        for g in open.drain(common..) {
            closed[g as usize] = true;
        }
        for &g in &chain[common..] {
            if closed[g as usize] {
                return Err(Error::NotContiguous {
                    group: g,
                    instance: k,
                });
            }
            open.push(g);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: Color = Color::new(255, 0, 0, 255);

    fn instance(group: u32) -> Instance {
        Instance {
            raster: RasterId(0),
            dx: 0,
            dy: 0,
            color: RED,
            opacity: 255,
            clip: Rect::new(0, 0, 10, 10),
            group,
        }
    }

    fn frame(groups: &[u32], instance_groups: &[u32]) -> Frame {
        let mut f = Frame::new(SurfaceSize::new(10, 10), Color::WHITE);
        f.groups = groups
            .iter()
            .map(|&parent| Group {
                parent,
                opacity: 128,
                clip: None,
            })
            .collect();
        f.instances = instance_groups.iter().map(|&g| instance(g)).collect();
        f
    }

    fn check(f: &Frame) -> Result<(), Error> {
        validate_frame(f, |id| id == RasterId(0))
    }

    #[test]
    fn empty_frame_is_valid() {
        assert_eq!(check(&frame(&[], &[])), Ok(()));
    }

    #[test]
    fn surface_size_limits() {
        for (w, h, ok) in [
            (1, 1, true),
            (8192, 8192, true),
            (8192, 1, true),
            (0, 1, false),
            (1, 0, false),
            (8193, 1, false),
            (1, 8193, false),
        ] {
            let mut f = frame(&[], &[]);
            f.size = SurfaceSize::new(w, h);
            let expected = if ok {
                Ok(())
            } else {
                Err(Error::SurfaceSize {
                    width: w,
                    height: h,
                })
            };
            assert_eq!(check(&f), expected, "{w}×{h}");
        }
    }

    #[test]
    fn instance_count_limit() {
        let mut f = frame(&[], &[]);
        f.instances = vec![instance(0); MAX_INSTANCES];
        assert_eq!(check(&f), Ok(()));
        f.instances.push(instance(0));
        assert_eq!(
            check(&f),
            Err(Error::TooManyInstances {
                count: MAX_INSTANCES + 1
            })
        );
    }

    #[test]
    fn group_count_limit() {
        let mut f = frame(&[], &[]);
        f.groups = vec![
            Group {
                parent: 0,
                opacity: 255,
                clip: None,
            };
            MAX_GROUPS
        ];
        assert_eq!(check(&f), Ok(()));
        f.groups.push(Group {
            parent: 0,
            opacity: 255,
            clip: None,
        });
        assert_eq!(
            check(&f),
            Err(Error::TooManyGroups {
                count: MAX_GROUPS + 1
            })
        );
    }

    #[test]
    fn damage_count_limit() {
        let mut f = frame(&[], &[]);
        f.damage = vec![Rect::new(0, 0, 1, 1); MAX_DAMAGE_RECTS];
        assert_eq!(check(&f), Ok(()));
        f.damage.push(Rect::new(0, 0, 1, 1));
        assert_eq!(
            check(&f),
            Err(Error::TooManyDamageRects {
                count: MAX_DAMAGE_RECTS + 1
            })
        );
    }

    /// A chain 1 ← 2 ← ... ← n.
    fn chain_groups(n: u32) -> Vec<u32> {
        (0..n).collect()
    }

    #[test]
    fn group_depth_limit() {
        let f = frame(&chain_groups(32), &[32, 32, 5]);
        assert_eq!(check(&f), Ok(()), "depth 32 with an instance at depth 32");
        let f = frame(&chain_groups(33), &[]);
        assert_eq!(
            check(&f),
            Err(Error::GroupTooDeep {
                group: 33,
                depth: 33
            })
        );
    }

    #[test]
    fn instance_offset_limit() {
        let m = MAX_INSTANCE_OFFSET;
        for (dx, dy) in [(m, m), (-m, -m), (m, -m)] {
            let mut f = frame(&[], &[0]);
            f.instances[0].dx = dx;
            f.instances[0].dy = dy;
            assert_eq!(check(&f), Ok(()), "({dx}, {dy})");
        }
        for (dx, dy) in [
            (m + 1, 0),
            (0, m + 1),
            (-m - 1, 0),
            (0, -m - 1),
            (i32::MIN, 0),
        ] {
            let mut f = frame(&[], &[0, 0]);
            f.instances[1].dx = dx;
            f.instances[1].dy = dy;
            assert_eq!(
                check(&f),
                Err(Error::InstanceOffsetOutOfRange {
                    instance: 1,
                    dx,
                    dy
                }),
                "({dx}, {dy})"
            );
        }
    }

    fn rects_at_limit() -> [Rect; 2] {
        let m = MAX_RECT_COORDINATE;
        [Rect::new(-m, -m, m, m), Rect::new(m, m, -m, -m)]
    }

    fn rects_past_limit() -> [Rect; 5] {
        let m = MAX_RECT_COORDINATE;
        [
            Rect::new(-m - 1, 0, 1, 1),
            Rect::new(0, -m - 1, 1, 1),
            Rect::new(0, 0, m + 1, 1),
            Rect::new(0, 0, 1, m + 1),
            Rect::new(0, 0, i32::MAX, 1),
        ]
    }

    #[test]
    fn clip_rect_limit() {
        for rect in rects_at_limit() {
            let mut f = frame(&[], &[0]);
            f.instances[0].clip = rect;
            assert_eq!(check(&f), Ok(()), "{rect:?}");
        }
        for rect in rects_past_limit() {
            let mut f = frame(&[], &[0, 0]);
            f.instances[1].clip = rect;
            assert_eq!(
                check(&f),
                Err(Error::ClipOutOfRange { instance: 1, rect }),
                "{rect:?}"
            );
        }
    }

    #[test]
    fn damage_rect_limit() {
        for rect in rects_at_limit() {
            let mut f = frame(&[], &[]);
            f.damage = vec![rect];
            assert_eq!(check(&f), Ok(()), "{rect:?}");
        }
        for rect in rects_past_limit() {
            let mut f = frame(&[], &[]);
            f.damage.push(rect);
            assert_eq!(
                check(&f),
                Err(Error::DamageOutOfRange { index: 1, rect }),
                "{rect:?}"
            );
        }
    }

    #[test]
    fn invalid_colors_in_frame() {
        let mut f = frame(&[], &[0]);
        f.background = Color::new(10, 0, 0, 9);
        assert_eq!(
            check(&f),
            Err(Error::InvalidColor {
                site: ColorSite::Background,
                color: f.background
            })
        );
        let mut f = frame(&[], &[0, 0]);
        f.instances[1].color = Color::new(0, 0, 3, 2);
        assert_eq!(
            check(&f),
            Err(Error::InvalidColor {
                site: ColorSite::Instance(1),
                color: Color::new(0, 0, 3, 2)
            })
        );
    }

    #[test]
    fn valid_nested_chains() {
        // 1 and 4 are top level; 2 and 3 nest in 1; 5 nests in 4.
        let groups = [0, 1, 1, 0, 4];
        for order in [
            &[0, 1, 2, 2, 1, 3, 0, 5, 4, 0][..],
            &[2, 3, 1, 4, 5],
            &[1, 1, 1],
            &[5],
            &[],
        ] {
            assert_eq!(check(&frame(&groups, order)), Ok(()), "{order:?}");
        }
        assert_eq!(check(&frame(&chain_groups(32), &[0, 1, 32, 10, 0])), Ok(()));
    }

    #[test]
    fn r13_chain() {
        // 1 and 3 are top level; 2 nests in 1; 4 nests in 2.
        let f = frame(&[0, 1, 0, 2], &[]);
        assert_eq!(f.chain(0), Vec::<u32>::new());
        assert_eq!(f.chain(1), vec![1]);
        assert_eq!(f.chain(2), vec![1, 2]);
        assert_eq!(f.chain(3), vec![3]);
        assert_eq!(f.chain(4), vec![1, 2, 4]);
        let deep = frame(&chain_groups(32), &[]);
        assert_eq!(deep.chain(32), (1..=32).collect::<Vec<u32>>());
    }

    #[test]
    #[should_panic(expected = "every group on a chain exists")]
    fn r13_chain_of_an_unknown_group_panics() {
        frame(&[0, 1], &[]).chain(3);
    }

    #[test]
    fn r13_chain_into_matches_chain_and_clears_its_buffer() {
        let f = frame(&[0, 1, 0, 2], &[]);
        let mut out = vec![7, 7, 7, 7, 7];
        for g in 0..=4 {
            f.chain_into(g, &mut out);
            assert_eq!(out, f.chain(g), "group {g}");
        }
    }

    #[test]
    #[should_panic(expected = "R13: p(g) < g")]
    fn r13_chain_of_a_group_that_is_its_own_parent_panics() {
        frame(&[1], &[]).chain(1);
    }

    #[test]
    fn empty_group_is_allowed() {
        assert_eq!(check(&frame(&[0, 0, 2], &[1, 1, 0])), Ok(()));
    }

    #[test]
    fn parent_not_less_than_group() {
        assert_eq!(
            check(&frame(&[0, 2], &[])),
            Err(Error::InvalidParent {
                group: 2,
                parent: 2
            })
        );
        assert_eq!(
            check(&frame(&[0, 0, 7], &[])),
            Err(Error::InvalidParent {
                group: 3,
                parent: 7
            })
        );
        assert_eq!(
            check(&frame(&[1], &[])),
            Err(Error::InvalidParent {
                group: 1,
                parent: 1
            })
        );
    }

    #[test]
    fn unknown_group() {
        assert_eq!(
            check(&frame(&[0], &[1, 2])),
            Err(Error::UnknownGroup {
                instance: 1,
                group: 2
            })
        );
    }

    #[test]
    fn unknown_raster() {
        let mut f = frame(&[], &[0, 0]);
        f.instances[1].raster = RasterId(9);
        assert_eq!(
            check(&f),
            Err(Error::UnknownRaster {
                raster: RasterId(9),
                instance: Some(1)
            })
        );
    }

    fn clip(raster: u32, dx: i32, dy: i32) -> Option<GroupClip> {
        Some(GroupClip {
            raster: RasterId(raster),
            dx,
            dy,
        })
    }

    #[test]
    fn r13_group_clip_with_a_known_raster_is_valid() {
        // Group 2 is clipped by the raster its own instance uses (R46).
        let mut f = frame(&[0, 1], &[2, 0]);
        f.groups[1].clip = clip(0, -3, 7);
        assert_eq!(check(&f), Ok(()));
    }

    #[test]
    fn r13_group_clip_raster_must_be_known() {
        let mut f = frame(&[0, 1, 0], &[2, 3]);
        f.groups[2].clip = clip(9, 0, 0);
        assert_eq!(
            check(&f),
            Err(Error::UnknownGroupClipRaster {
                group: 3,
                raster: RasterId(9)
            })
        );
        // The same raster is unknown even when no instance uses it.
        let mut f = frame(&[0], &[]);
        f.groups[0].clip = clip(1, 0, 0);
        assert_eq!(
            check(&f),
            Err(Error::UnknownGroupClipRaster {
                group: 1,
                raster: RasterId(1)
            })
        );
    }

    #[test]
    fn r7_group_clip_offset_limit() {
        let m = MAX_INSTANCE_OFFSET;
        for (dx, dy) in [(m, m), (-m, -m), (m, -m)] {
            let mut f = frame(&[0], &[1]);
            f.groups[0].clip = clip(0, dx, dy);
            assert_eq!(check(&f), Ok(()), "({dx}, {dy})");
        }
        for (dx, dy) in [
            (m + 1, 0),
            (0, m + 1),
            (-m - 1, 0),
            (0, -m - 1),
            (i32::MIN, 0),
        ] {
            let mut f = frame(&[0, 1], &[2]);
            f.groups[1].clip = clip(0, dx, dy);
            assert_eq!(
                check(&f),
                Err(Error::GroupClipOffsetOutOfRange { group: 2, dx, dy }),
                "({dx}, {dy})"
            );
        }
    }

    #[test]
    fn group_clip_validation_order() {
        // An unknown clip raster is reported before its offset's range.
        let mut f = frame(&[0], &[]);
        f.groups[0].clip = clip(9, i32::MAX, 0);
        assert!(matches!(
            check(&f),
            Err(Error::UnknownGroupClipRaster { .. })
        ));
        // Groups are checked in ascending number, each completely, before
        // any instance: group 1's clip before group 2's parent, and a
        // group's clip before an instance's raster.
        let mut f = frame(&[0, 5], &[0]);
        f.groups[0].clip = clip(9, 0, 0);
        assert!(matches!(
            check(&f),
            Err(Error::UnknownGroupClipRaster { .. })
        ));
        let mut f = frame(&[0, 0], &[0]);
        f.groups[1].clip = clip(0, i32::MAX, 0);
        f.instances[0].raster = RasterId(9);
        assert!(matches!(
            check(&f),
            Err(Error::GroupClipOffsetOutOfRange { group: 2, .. })
        ));
        // A clip error follows its own group's depth check.
        let mut f = frame(&chain_groups(33), &[]);
        f.groups[32].clip = clip(9, 0, 0);
        assert!(matches!(check(&f), Err(Error::GroupTooDeep { .. })));
    }

    #[test]
    fn broken_contiguity() {
        // Group 1's instances separated by group 2's.
        assert_eq!(
            check(&frame(&[0, 0], &[1, 2, 1])),
            Err(Error::NotContiguous {
                group: 1,
                instance: 2
            })
        );
        // Separated by a root instance.
        assert_eq!(
            check(&frame(&[0], &[1, 0, 1])),
            Err(Error::NotContiguous {
                group: 1,
                instance: 2
            })
        );
        // Group 1 holds 2 and 3; an instance of 3 between two of 2 breaks 2
        // but not 1.
        assert_eq!(
            check(&frame(&[0, 1, 1], &[2, 3, 2])),
            Err(Error::NotContiguous {
                group: 2,
                instance: 2
            })
        );
        // Instances of nested group 2 count as instances of group 1.
        assert_eq!(
            check(&frame(&[0, 1, 0], &[2, 3, 1])),
            Err(Error::NotContiguous {
                group: 1,
                instance: 2
            })
        );
    }

    #[test]
    fn validation_order() {
        // An invalid parent is reported before a bad instance offset.
        let mut f = frame(&[0, 5], &[0]);
        f.instances[0].dx = i32::MAX;
        assert!(matches!(check(&f), Err(Error::InvalidParent { .. })));
        // Contiguity is reported before damage range.
        let mut f = frame(&[0, 0], &[1, 2, 1]);
        f.damage.push(Rect::new(i32::MIN, 0, 0, 0));
        assert!(matches!(check(&f), Err(Error::NotContiguous { .. })));
    }
}
