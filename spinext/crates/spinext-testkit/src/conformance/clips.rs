// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Check 14: frames with group clips (R47 item 11: R48, R40, P5, P6).

use std::collections::BTreeMap;

use num_bigint::BigInt;
use num_rational::BigRational;
use num_traits::Signed;
use spinext_core::limits::{MAX_INSTANCE_OFFSET, SUBPIXELS_PER_PIXEL};
use spinext_core::{
    Color, Error, FillRule, Frame, Group, GroupClip, Instance, PreparedFill, RasterId, Rect,
    Renderer, Segment, SurfaceSize, Target, TileSize,
};

use super::geometry::{self, Box2, Seg};
use super::{
    Check, PrepareFn, Recorder, Report, Rng, in_d_t, observe_coverage, rasterize, release, render,
};
use crate::compare::compare_exact;
use crate::exact_area::{self, exact_area};
use crate::fixtures::{self, FrameCase};
use crate::generate::{self, Options};
use crate::play::{DamageMode, Reuse, play};
use crate::scene::{FillId, SceneDesc, div255, intersect};

/// Subpixels per pixel.
const S: i32 = SUBPIXELS_PER_PIXEL;

/// Check 14: frames with group clips.
///
/// - R48 and R40: every clip fixture ([`fixtures::frame_clip_cases`]) with
///   each tile size, byte for byte, with its own damage.
/// - R44: every clip fixture whose damage covers the surface, so that its
///   expected target is F everywhere, rendered again with seeded damage
///   with each tile size: F on D_T and the previous bytes elsewhere.
/// - P5: whole-pixel rectangular clips, placed by a nonzero clip offset,
///   on a top-level group and on a group nested in an isolated one, at
///   group opacities 255, 128 and 0: the clipped frame renders the same
///   bytes as the frame without the clip whose instances in the group
///   have their clip rectangles intersected with the clip's rectangle.
/// - P6: a group of opacity 255 without a clip, alone, nested inside an
///   isolated group, around an isolated group and around a clipped
///   group: the frame renders the same bytes as the frame with the group
///   removed.
/// - R48 and R40 at seams ([`seam_cases`]): two opaque instances that
///   abut, or overlap, across a fractional clip edge in a clipped group
///   of opacity 255: wherever the clip coverage c is below 255 the output
///   is the group's content scaled by c over the background, so the
///   background's share is exactly 255 − c, also where the instances
///   meet.
/// - R48 and R36 ([`clip_coverage_cases`]): the coverage of seeded convex
///   polygons on the subpixel grid, read through a group clip, is within
///   R36's bound of the exact-area oracle at every pixel.
/// - R48 and R36 ([`clip_rule_cases`]): the same for a pentagram, whose
///   inner pentagon NonZero covers and EvenOdd does not, at the pixels
///   where R36's bound applies.
/// - R13, R7 and R48 on validation: a clip naming an unknown or released
///   raster fails with [`Error::UnknownGroupClipRaster`], a clip offset past
///   2^20 with [`Error::GroupClipOffsetOutOfRange`], each leaving the
///   target unchanged (R7); valid clipped frames (offset at the limit,
///   a clip raster no instance uses, one an instance also uses) render
///   the stated bytes.
/// - R47 item 9 on generated clipped scenes ([`generated_scenes`]):
///   damage-only renders equal F on D_T and leave other pixels untouched
///   (R44), whole-frame renders at tile sizes 4, 8 and 16 agree (R45),
///   and renders with retained rasters equal renders with rebuilt ones
///   (R46).
/// - R47 item 10 on generated clipped sequences ([`clipped_sequences`]),
///   with clips added, removed, moved by whole pixels and given new
///   rasters: incremental equals fresh, as check 11 tests it (R44, R46).
/// - P5 with far clip offsets ([`p5_far_cases`]): whole-pixel rectangular
///   clips moved vertically by at least 16 pixels, down from a raster
///   near the top and up from one lower down, so that the clip lies in
///   tile rows its raster's bounds do not reach at every tile size, with
///   the group's instances covering those rows inside and outside the
///   clip: compared as P5 is, at group opacities 255 and 128.
///
/// Both sides of the P5 and P6 comparisons are rendered by the renderer
/// under test, onto the same seeded previous target, with whole-surface
/// damage.
///
/// The fills of the generated scenes and sequences are prepared with
/// `prepare`; the other cases use prepared fills.
pub fn check_clipped_frames(prepare: PrepareFn, r: &mut dyn Renderer) -> Report {
    let mut rec = Recorder::new(Check::ClippedFrames);
    clip_fixtures(&mut rec, r);
    p5_cases(&mut rec, r);
    p6_cases(&mut rec, r);
    clip_validation(&mut rec, r);
    generated_scenes(&mut rec, prepare, r);
    clipped_sequences(&mut rec, prepare, r);
    // After the generated cases, so that what those cases meet is
    // unchanged by these, including the raster ids a renderer that
    // reuses released ids hands out to them.
    seam_cases(&mut rec, r);
    clip_coverage_cases(&mut rec, r);
    clip_rule_cases(&mut rec, r);
    p5_far_cases(&mut rec, r);
    rec.finish()
}

// ------------------------------------------------------------------ helpers

// `rasterize_all`, `release_all`, `noise` and `seeded_damage` are copies
// of `frames.rs`'s, and `render_and_compare` and `expect_render_error`
// differ from theirs only in return type and in where the size comes
// from. They are copied, not shared, because sharing them would edit
// `frames.rs`, an existing conformance check that this check leaves as
// it is; a fix to one copy belongs in the other too.

/// Rasterizes every fill, recording failures. Returns the ids, or `None`
/// (after releasing what was made) if any fill was refused.
fn rasterize_all(
    rec: &mut Recorder,
    r: &mut dyn Renderer,
    rule: &'static str,
    case: &str,
    fills: &[PreparedFill],
) -> Option<Vec<RasterId>> {
    let mut ids = Vec::with_capacity(fills.len());
    for fill in fills {
        match rasterize(rec, r, rule, case, fill) {
            Some(id) => ids.push(id),
            None => {
                release_all(rec, r, rule, case, &ids);
                return None;
            }
        }
    }
    Some(ids)
}

fn release_all(
    rec: &mut Recorder,
    r: &mut dyn Renderer,
    rule: &'static str,
    case: &str,
    ids: &[RasterId],
) {
    for &id in ids {
        release(rec, r, rule, case, id);
    }
}

/// A previous target with recognisable, seeded bytes.
fn noise(size: SurfaceSize, seed: u64) -> Target {
    let mut rng = Rng::new(seed);
    let bytes = (0..size.width as usize * size.height as usize * 4)
        .map(|_| rng.next_u64() as u8)
        .collect();
    Target::from_bytes(size, bytes)
}

/// Seeded damage rectangles, some empty, some past the surface.
fn seeded_damage(rng: &mut Rng, size: SurfaceSize) -> Vec<Rect> {
    let (w, h) = (i64::from(size.width), i64::from(size.height));
    (0..rng.range(1, 4))
        .map(|_| {
            let (x0, y0) = (rng.range(-5, w + 1), rng.range(-5, h + 1));
            Rect::new(
                x0 as i32,
                y0 as i32,
                (x0 + rng.range(-1, w)) as i32,
                (y0 + rng.range(-1, h)) as i32,
            )
        })
        .collect()
}

/// Renders `frame` onto a copy of `previous` and compares the whole
/// target with `expected`, recording a failure under `rule`.
#[allow(clippy::too_many_arguments)]
fn render_and_compare(
    rec: &mut Recorder,
    r: &mut dyn Renderer,
    rule: &'static str,
    case: &str,
    frame: &Frame,
    tile: TileSize,
    previous: &Target,
    expected: &Target,
) {
    let mut target = previous.clone();
    if !render(rec, r, rule, case, frame, tile, &mut target) {
        return;
    }
    let cmp = compare_exact(&target, expected);
    if !cmp.equal() {
        let _ = crate::compare::dump_on_failure(case, &target, expected);
        rec.fail(rule, case, "the expected target", cmp);
    }
}

/// Clockwise rectangles with corners (x0, y0) and (x1, y1) in subpixels,
/// one subpath each, under NonZero.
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

/// A closed polygon through `points`, in subpixels.
fn polygon(points: &[(i32, i32)], rule: FillRule) -> PreparedFill {
    let n = points.len();
    PreparedFill {
        segments: (0..n)
            .map(|k| {
                let (a, b) = (points[k], points[(k + 1) % n]);
                Segment::new(a.0, a.1, b.0, b.1)
            })
            .collect(),
        rule,
    }
}

fn instance(raster: RasterId, color: Color, group: u32, clip: Rect) -> Instance {
    Instance {
        raster,
        dx: 0,
        dy: 0,
        color,
        opacity: 255,
        clip,
        group,
    }
}

fn group(parent: u32, opacity: u8, clip: Option<GroupClip>) -> Group {
    Group {
        parent,
        opacity,
        clip,
    }
}

/// Renders `a` and `b` onto the same previous target with each tile size
/// and records a failure under `rule` where they differ.
fn compare_frames(
    rec: &mut Recorder,
    r: &mut dyn Renderer,
    rule: &'static str,
    case: &str,
    a: &Frame,
    b: &Frame,
    seed: u64,
) {
    let previous = noise(a.size, seed);
    for tile in TileSize::ALL {
        rec.case();
        let name = format!("{case} T{}", tile.pixels());
        let mut ta = previous.clone();
        let mut tb = previous.clone();
        if !render(rec, r, rule, &name, a, tile, &mut ta)
            || !render(rec, r, rule, &name, b, tile, &mut tb)
        {
            continue;
        }
        let cmp = compare_exact(&ta, &tb);
        if !cmp.equal() {
            rec.fail(rule, &name, "the bytes of the equivalent frame", cmp);
        }
    }
}

// ----------------------------------------------------------------- fixtures

/// The clip fixtures with their own damage (R48, R40), then seeded damage
/// on those whose damage covers the surface (R44).
fn clip_fixtures(rec: &mut Recorder, r: &mut dyn Renderer) {
    let mut rng = Rng::new(0x5EED_1301);
    for case in fixtures::frame_clip_cases() {
        let name = format!("clip fixture {}", case.name);
        let Some(ids) = rasterize_all(rec, r, "R48", &name, &case.rasters) else {
            continue;
        };
        let frame = case.frame_with(&ids);
        for (tile, expected) in &case.expected {
            rec.case();
            render_and_compare(
                rec,
                r,
                "R48",
                &format!("{name} T{}", tile.pixels()),
                &frame,
                *tile,
                &case.previous,
                expected,
            );
        }
        if covers_surface(case) {
            for k in 0..2 {
                let damage = seeded_damage(&mut rng, frame.size);
                damage_case(
                    rec,
                    r,
                    &format!("{name}, seeded damage {k}"),
                    case,
                    &frame,
                    &damage,
                );
            }
        }
        release_all(rec, r, "R48", &name, &ids);
    }
}

/// Whether the case's own damage covers its whole surface, so that its
/// expected target is F at every pixel.
fn covers_surface(case: &FrameCase) -> bool {
    let size = case.frame.size;
    (0..size.height).all(|y| {
        (0..size.width).all(|x| {
            case.frame
                .damage
                .iter()
                .any(|d| d.contains(x as i32, y as i32))
        })
    })
}

/// Renders `frame` with `damage` onto the case's previous target with
/// each tile size: F (the case's expected target) on D_T and the previous
/// bytes elsewhere (R44).
fn damage_case(
    rec: &mut Recorder,
    r: &mut dyn Renderer,
    name: &str,
    case: &FrameCase,
    frame: &Frame,
    damage: &[Rect],
) {
    let size = frame.size;
    let f_full = case.expected_for(TileSize::T16);
    let mut damaged = frame.clone();
    damaged.damage = damage.to_vec();
    for tile in TileSize::ALL {
        rec.case();
        let name = format!("{name} T{}", tile.pixels());
        let mut expected = case.previous.clone();
        for y in 0..size.height {
            for x in 0..size.width {
                if in_d_t(damage, tile, size, x.into(), y.into()) {
                    expected.set_pixel(x, y, f_full.pixel(x, y));
                }
            }
        }
        render_and_compare(
            rec,
            r,
            "R44",
            &name,
            &damaged,
            tile,
            &case.previous,
            &expected,
        );
    }
}

// ----------------------------------------------------------------------- P5

/// The fills of the P5 frames, on a 12 × 10 surface: a rectangle over the
/// surface, a triangle with slanted edges across the clip's edges, a
/// rectangle with half-pixel edges, and the clip: a whole-pixel rectangle
/// [0, 6) × [0, 5) in its own grid, placed at offset (3, 2), so that it
/// covers Q = [3, 9) × [2, 7) of the surface with coverage 255 and
/// nothing else (R35).
fn p5_fills() -> Vec<PreparedFill> {
    vec![
        rects(&[[0, 0, 12 * S, 10 * S]]),
        polygon(
            &[
                (S / 2, 9 * S + 7),
                (6 * S + 5, S / 3),
                (11 * S + 20, 8 * S + 3),
            ],
            FillRule::NonZero,
        ),
        rects(&[[2 * S + S / 2, S, 8 * S + S / 2, 8 * S]]),
        rects(&[[0, 0, 6 * S, 5 * S]]),
    ]
}

const P5_SIZE: SurfaceSize = SurfaceSize::new(12, 10);
const P5_CLIP_OFFSET: (i32, i32) = (3, 2);
const P5_Q: Rect = Rect::new(3, 2, 9, 7);

/// A P5 frame. With `nested`, the clipped group g is group 2, inside
/// group 1 of opacity 200, which also holds instances before and after
/// g's; otherwise g is group 1. g has opacity `opacity` and holds three
/// instances, the last in a subgroup of opacity 170 without a clip. Two
/// instances outside g, at the root, come before and after.
fn p5_frame(ids: &[RasterId], opacity: u8, nested: bool) -> (Frame, u32) {
    let size = P5_SIZE;
    let all = Rect::of_surface(size);
    let clip = GroupClip {
        raster: ids[3],
        dx: P5_CLIP_OFFSET.0,
        dy: P5_CLIP_OFFSET.1,
    };
    let mut f = Frame::new(size, Color::new(200, 200, 200, 255));
    let g = if nested { 2 } else { 1 };
    if nested {
        f.groups = vec![
            group(0, 200, None),
            group(1, opacity, Some(clip)),
            group(2, 170, None),
        ];
    } else {
        f.groups = vec![group(0, opacity, Some(clip)), group(1, 170, None)];
    }
    let sub = g + 1;
    f.instances.push(instance(
        ids[2],
        Color::new(0, 60, 0, 90),
        0,
        Rect::new(0, 0, 12, 4),
    ));
    if nested {
        f.instances
            .push(instance(ids[1], Color::new(30, 0, 60, 100), 1, all));
    }
    f.instances.push(instance(
        ids[0],
        Color::new(128, 0, 0, 128),
        g,
        Rect::new(1, -3, 7, 20),
    ));
    f.instances
        .push(instance(ids[1], Color::new(0, 0, 128, 128), g, all));
    f.instances.push(instance(
        ids[2],
        Color::new(20, 90, 40, 140),
        sub,
        Rect::new(4, 0, 12, 9),
    ));
    if nested {
        f.instances
            .push(instance(ids[0], Color::new(10, 10, 0, 40), 1, all));
    }
    f.instances
        .push(instance(ids[1], Color::new(0, 50, 50, 70), 0, all));
    (f, g)
}

/// The frame P5 names: g without its clip, and every instance whose chain
/// contains g with its clip rectangle intersected with `q`.
fn p5_rectangles(frame: &Frame, g: u32, q: Rect) -> Frame {
    let mut f = frame.clone();
    f.groups[g as usize - 1].clip = None;
    for inst in &mut f.instances {
        if frame.chain(inst.group).contains(&g) {
            inst.clip = intersect(inst.clip, q);
        }
    }
    f
}

fn p5_cases(rec: &mut Recorder, r: &mut dyn Renderer) {
    let Some(ids) = rasterize_all(rec, r, "P5", "P5 frames", &p5_fills()) else {
        return;
    };
    for nested in [false, true] {
        for opacity in [255, 128, 0] {
            let (clipped, g) = p5_frame(&ids, opacity, nested);
            let rectangles = p5_rectangles(&clipped, g, P5_Q);
            let place = if nested {
                "nested in an isolated group"
            } else {
                "top level"
            };
            compare_frames(
                rec,
                r,
                "P5",
                &format!("P5, rectangular clip on a group at {place}, opacity {opacity}"),
                &clipped,
                &rectangles,
                0x5EED_1302,
            );
        }
    }
    release_all(rec, r, "P5", "P5 frames", &ids);
}

// ------------------------------------------------- P5, far clip offsets

/// The fills of the far-offset P5 frames, on a 20 × 64 surface: a
/// rectangle over the surface, a triangle with slanted edges spanning its
/// height, a rectangle with half-pixel edges, and two clip rasters, each
/// a whole-pixel rectangle in its own grid: [2, 14) × [1, 9) near the
/// top and [2, 14) × [50, 60) lower down.
fn p5_far_fills() -> Vec<PreparedFill> {
    vec![
        rects(&[[0, 0, 20 * S, 64 * S]]),
        polygon(
            &[
                (S / 2, 63 * S + 7),
                (10 * S + 5, S / 3),
                (19 * S + 20, 40 * S + 3),
            ],
            FillRule::NonZero,
        ),
        rects(&[[2 * S + S / 2, 3 * S, 16 * S + S / 2, 61 * S]]),
        rects(&[[2 * S, S, 14 * S, 9 * S]]),
        rects(&[[2 * S, 50 * S, 14 * S, 60 * S]]),
    ]
}

const P5_FAR_SIZE: SurfaceSize = SurfaceSize::new(20, 64);

/// The far-offset clips: the index of the clip raster's fill, the clip
/// offset (dx, dy), and the rectangle Q of the surface the clip covers
/// with coverage 255 (R35). At tile size 16 the raster near the top
/// lies in tile row 0 and is moved to rows 1 and 2; the one lower down
/// lies in tile row 3 and is moved to rows 1 and 0.
const P5_FAR_CLIPS: [(usize, i32, i32, Rect); 4] = [
    (3, 0, 16, Rect::new(2, 17, 14, 25)),
    (3, 3, 37, Rect::new(5, 38, 17, 46)),
    (4, -1, -32, Rect::new(1, 18, 13, 28)),
    (4, 2, -45, Rect::new(4, 5, 16, 15)),
];

/// A far-offset P5 frame, shaped as [`p5_frame`]'s: with `nested`, the
/// clipped group g is group 2, inside group 1 of opacity 200, which also
/// holds instances before and after g's; otherwise g is group 1. g has
/// opacity `opacity` and holds three instances, the last in a subgroup
/// of opacity 170 without a clip, whose content covers every row of Q
/// and rows above and below it. Two instances outside g, at the root,
/// come before and after.
fn p5_far_frame(ids: &[RasterId], clip: GroupClip, opacity: u8, nested: bool) -> (Frame, u32) {
    let size = P5_FAR_SIZE;
    let all = Rect::of_surface(size);
    let mut f = Frame::new(size, Color::new(200, 200, 200, 255));
    let g = if nested { 2 } else { 1 };
    if nested {
        f.groups = vec![
            group(0, 200, None),
            group(1, opacity, Some(clip)),
            group(2, 170, None),
        ];
    } else {
        f.groups = vec![group(0, opacity, Some(clip)), group(1, 170, None)];
    }
    let sub = g + 1;
    f.instances.push(instance(
        ids[2],
        Color::new(0, 60, 0, 90),
        0,
        Rect::new(0, 0, 20, 30),
    ));
    if nested {
        f.instances
            .push(instance(ids[1], Color::new(30, 0, 60, 100), 1, all));
    }
    f.instances.push(instance(
        ids[0],
        Color::new(128, 0, 0, 128),
        g,
        Rect::new(1, -3, 11, 70),
    ));
    f.instances
        .push(instance(ids[1], Color::new(0, 0, 128, 128), g, all));
    f.instances.push(instance(
        ids[2],
        Color::new(20, 90, 40, 140),
        sub,
        Rect::new(4, 2, 20, 50),
    ));
    if nested {
        f.instances
            .push(instance(ids[0], Color::new(10, 10, 0, 40), 1, all));
    }
    f.instances
        .push(instance(ids[1], Color::new(0, 50, 50, 70), 0, all));
    (f, g)
}

/// P5 with clips moved by at least one tile row at tile size 16, so that
/// a renderer that places the clip, or culls the group, by the clip
/// raster's bounds without the offset renders different bytes.
fn p5_far_cases(rec: &mut Recorder, r: &mut dyn Renderer) {
    let Some(ids) = rasterize_all(rec, r, "P5", "P5 far-offset frames", &p5_far_fills()) else {
        return;
    };
    for (raster, dx, dy, q) in P5_FAR_CLIPS {
        let clip = GroupClip {
            raster: ids[raster],
            dx,
            dy,
        };
        for nested in [false, true] {
            for opacity in [255, 128] {
                let (clipped, g) = p5_far_frame(&ids, clip, opacity, nested);
                let rectangles = p5_rectangles(&clipped, g, q);
                let place = if nested {
                    "nested in an isolated group"
                } else {
                    "top level"
                };
                compare_frames(
                    rec,
                    r,
                    "P5",
                    &format!(
                        "P5, rectangular clip offset by ({dx}, {dy}) on a group at {place}, \
                         opacity {opacity}"
                    ),
                    &clipped,
                    &rectangles,
                    0x5EED_1307,
                );
            }
        }
    }
    release_all(rec, r, "P5", "P5 far-offset frames", &ids);
}

// ----------------------------------------------------------------------- P6

/// The fills of the P6 frames, on an 8 × 6 surface: a rectangle over the
/// surface, a triangle with slanted edges, a rectangle with half-pixel
/// edges, and a clip covering the left half of the surface and half of
/// pixel column 4.
fn p6_fills() -> Vec<PreparedFill> {
    vec![
        rects(&[[0, 0, 8 * S, 6 * S]]),
        polygon(
            &[
                (S / 3, 5 * S + 9),
                (4 * S + 7, S / 4),
                (7 * S + 25, 4 * S + 11),
            ],
            FillRule::NonZero,
        ),
        rects(&[[S + S / 2, S, 6 * S + S / 2, 5 * S]]),
        rects(&[[0, 0, 4 * S + S / 2, 6 * S]]),
    ]
}

const P6_SIZE: SurfaceSize = SurfaceSize::new(8, 6);

/// The frame P6 names: group g removed, its instances and subgroups given
/// to p(g), and the groups after g renumbered down by one.
fn remove_group(frame: &Frame, g: u32) -> Frame {
    let parent = frame.groups[g as usize - 1].parent;
    let renumber = |h: u32| match h.cmp(&g) {
        std::cmp::Ordering::Less => h,
        std::cmp::Ordering::Equal => parent,
        std::cmp::Ordering::Greater => h - 1,
    };
    let mut f = frame.clone();
    f.groups = frame
        .groups
        .iter()
        .enumerate()
        .filter(|(i, _)| *i as u32 + 1 != g)
        .map(|(_, grp)| Group {
            parent: renumber(grp.parent),
            ..*grp
        })
        .collect();
    for inst in &mut f.instances {
        inst.group = renumber(inst.group);
    }
    f
}

/// The P6 frames: (description, frame, g). In each, g has opacity 255 and
/// no clip and holds overlapping instances of partial alpha, as example
/// 9.7's A and B, so isolating it would change bytes.
fn p6_frames(ids: &[RasterId]) -> Vec<(&'static str, Frame, u32)> {
    let size = P6_SIZE;
    let all = Rect::of_surface(size);
    let a = Color::new(128, 0, 0, 128);
    let b = Color::new(0, 0, 128, 128);
    let c = Color::new(40, 70, 0, 110);
    let d = Color::new(0, 30, 30, 60);
    let base = || Frame::new(size, Color::new(200, 200, 200, 255));
    let clip = GroupClip {
        raster: ids[3],
        dx: 0,
        dy: 0,
    };
    let mut out = Vec::new();

    // Alone: g = 1 at the root, between two root instances.
    let mut f = base();
    f.groups = vec![group(0, 255, None)];
    f.instances = vec![
        instance(ids[2], d, 0, all),
        instance(ids[0], a, 1, all),
        instance(ids[0], b, 1, all),
        instance(ids[1], c, 1, Rect::new(1, 0, 7, 6)),
        instance(ids[1], d, 0, all),
    ];
    out.push(("alone", f, 1));

    // Inside an isolated group: g = 2 in group 1 of opacity 140.
    let mut f = base();
    f.groups = vec![group(0, 140, None), group(1, 255, None)];
    f.instances = vec![
        instance(ids[1], d, 1, all),
        instance(ids[0], a, 2, all),
        instance(ids[0], b, 2, all),
        instance(ids[2], c, 2, all),
        instance(ids[0], d, 1, Rect::new(0, 2, 8, 6)),
    ];
    out.push(("inside an isolated group", f, 2));

    // Around an isolated group: g = 1 holding group 2 of opacity 120.
    let mut f = base();
    f.groups = vec![group(0, 255, None), group(1, 120, None)];
    f.instances = vec![
        instance(ids[0], a, 1, all),
        instance(ids[0], b, 2, all),
        instance(ids[1], c, 2, all),
        instance(ids[2], b, 1, all),
        instance(ids[0], d, 0, all),
    ];
    out.push(("around an isolated group", f, 1));

    // Around a clipped group: g = 1 holding group 2 of opacity 255 with a
    // clip whose edge crosses pixel column 4.
    let mut f = base();
    f.groups = vec![group(0, 255, None), group(1, 255, Some(clip))];
    f.instances = vec![
        instance(ids[0], a, 1, all),
        instance(ids[0], b, 2, all),
        instance(ids[1], a, 2, all),
        instance(ids[2], c, 1, all),
    ];
    out.push(("around a clipped group", f, 1));
    out
}

fn p6_cases(rec: &mut Recorder, r: &mut dyn Renderer) {
    let Some(ids) = rasterize_all(rec, r, "P6", "P6 frames", &p6_fills()) else {
        return;
    };
    for (place, frame, g) in p6_frames(&ids) {
        let removed = remove_group(&frame, g);
        compare_frames(
            rec,
            r,
            "P6",
            &format!("P6, opaque group without a clip, {place}"),
            &frame,
            &removed,
            0x5EED_1303,
        );
    }
    release_all(rec, r, "P6", "P6 frames", &ids);
}

// --------------------------------------------------------------------- seams

/// The surface of the seam cases.
const SEAM_SIZE: SurfaceSize = SurfaceSize::new(12, 6);

/// R40 step 4 and R39: `t` scaled by `f`, composited onto `dst`.
fn scaled_over(t: [u8; 4], f: u8, dst: [u8; 4]) -> [u8; 4] {
    let t = t.map(|c| div255(u32::from(c) * u32::from(f)) as u8);
    let inv = 255 - u32::from(t[3]);
    std::array::from_fn(|c| (u32::from(t[c]) + div255(u32::from(dst[c]) * inv)) as u8)
}

/// Seams: two opaque instances meeting along x = 5.3125 (abutting) or
/// overlapping over [4.1875, 6.59375), in a group of opacity 255 whose
/// clip has a slanted edge crossing that line, over an opaque
/// background. Wherever the clip coverage c is below 255 the group is
/// isolated with f = c (R48), so each output pixel is the group's
/// content t scaled by c over the background (R40 step 4): the
/// background's share is exactly 255 − c, with no extra background
/// where the instances meet. t is read from the instances rendered
/// without the group onto (0, 0, 0, 0), which composites them as the
/// group's buffer does, and c from the clip raster rendered as a lone
/// white instance ([`observe_coverage`]). Clipping each instance by itself
/// instead lets background through along the line where they meet.
/// Pixels where c = 255 are left to the other cases: there the group is
/// passed through, and its content is not composited as a unit.
fn seam_cases(rec: &mut Recorder, r: &mut dyn Renderer) {
    let size = SEAM_SIZE;
    let (w, h) = (12 * S, 6 * S);
    // The clip lies below the line from (0, 1.40625) to (12, 4.6875).
    let clip = polygon(&[(0, 45), (w, 150), (w, h), (0, h)], FillRule::NonZero);
    let background = Color::new(40, 160, 60, 255);
    let colors = [Color::new(200, 40, 30, 255), Color::new(30, 60, 210, 255)];
    for (name, left, right) in [
        ("abutting", [0, 0, 170, h], [170, 0, w, h]),
        ("overlapping", [0, 0, 211, h], [134, 0, w, h]),
    ] {
        let case = format!("seam, {name} instances");
        let fills = [clip.clone(), rects(&[left]), rects(&[right])];
        let Some(ids) = rasterize_all(rec, r, "R48", &case, &fills) else {
            continue;
        };
        let all = Rect::of_surface(size);
        let mut content = Frame::new(size, Color::TRANSPARENT);
        content.instances = vec![
            instance(ids[1], colors[0], 0, all),
            instance(ids[2], colors[1], 0, all),
        ];
        let mut clipped = content.clone();
        clipped.background = background;
        clipped.groups = vec![group(
            0,
            255,
            Some(GroupClip {
                raster: ids[0],
                dx: 0,
                dy: 0,
            }),
        )];
        for inst in &mut clipped.instances {
            inst.group = 1;
        }
        if let Some(c) = observe_coverage(rec, r, &case, ids[0], size, (0, 0)) {
            for tile in TileSize::ALL {
                rec.case();
                let name = format!("{case} T{}", tile.pixels());
                let mut t = Target::new(size);
                let mut out = noise(size, 0x5EED_1305);
                if !render(rec, r, "R48", &name, &content, tile, &mut t)
                    || !render(rec, r, "R48", &name, &clipped, tile, &mut out)
                {
                    continue;
                }
                let mut wrong = Vec::new();
                for y in 0..size.height {
                    for x in 0..size.width {
                        let c = c[(y * size.width + x) as usize];
                        if c == 255 {
                            continue;
                        }
                        let expected =
                            scaled_over(t.pixel(x, y).to_bytes(), c, background.to_bytes());
                        let got = out.pixel(x, y).to_bytes();
                        if got != expected {
                            wrong.push(format!("({x}, {y}) c {c}: {got:?} not {expected:?}"));
                        }
                    }
                }
                if !wrong.is_empty() {
                    rec.fail(
                        "R48",
                        &name,
                        "content scaled by c over the background where c < 255",
                        format!("{} pixels, first {}", wrong.len(), wrong[0]),
                    );
                }
            }
        }
        release_all(rec, r, "R48", &case, &ids);
    }
}

// ----------------------------------------------------------- clip coverage

/// The surface side of the clip coverage cases, in pixels.
const COVERAGE_SIDE: u32 = 10;
/// The number of seeded polygons; each is checked under both rules.
const COVERAGE_POLYGONS: usize = 8;

/// R36's bound, in coverage levels, at a pixel that `n_c` prepared
/// segments meet, with n_v = 0: 1/2 + 255·n_c·129/8192.
fn coverage_bound(n_c: i64) -> BigRational {
    BigRational::new(BigInt::from(4096 + 255 * 129 * n_c), BigInt::from(8192))
}

/// Clip coverage against the exact-area oracle (R36 through R48). Each
/// seeded triangle has its vertices on the subpixel grid inside the
/// surface and is used directly as a prepared fill, so its edges are the
/// prepared segments and n_v = 0; being a simple polygon its winding
/// number is 0 or 1, so R36's bound applies at every pixel. It clips a
/// group of opacity 255, at a seeded offset, holding one opaque white
/// instance over the surface on a (0, 0, 0, 0) background: each output
/// channel is then f = div255(c·255) = c. Each pixel's c must be within
/// 1/2 + 255·n_c·129/8192 of 255 times the exact covered fraction, with
/// n_c the number of edges meeting the pixel's closed square, as check 7
/// bounds instance coverage.
fn clip_coverage_cases(rec: &mut Recorder, r: &mut dyn Renderer) {
    let mut rng = Rng::new(0x5EED_1306);
    let side = i64::from(COVERAGE_SIDE);
    let size = SurfaceSize::new(COVERAGE_SIDE, COVERAGE_SIDE);
    let sub = i64::from(S);
    let Some(white) = rasterize(
        rec,
        r,
        "R48",
        "clip coverage",
        &rects(&[[0, 0, S * COVERAGE_SIDE as i32, S * COVERAGE_SIDE as i32]]),
    ) else {
        return;
    };
    for n in 0..COVERAGE_POLYGONS {
        let (dx, dy) = (rng.range(-2, 2) as i32, rng.range(-2, 2) as i32);
        // Vertices of the placed triangle, in subpixels, a quarter pixel
        // inside the surface; the raster's are moved back by the offset.
        let placed: Vec<(i64, i64)> = (0..3)
            .map(|_| {
                (
                    rng.range(sub / 4, side * sub - sub / 4),
                    rng.range(sub / 4, side * sub - sub / 4),
                )
            })
            .collect();
        let own: Vec<(i32, i32)> = placed
            .iter()
            .map(|&(x, y)| (x as i32 - dx * S, y as i32 - dy * S))
            .collect();
        for rule in [FillRule::NonZero, FillRule::EvenOdd] {
            rec.case();
            let case = format!("clip coverage, triangle {n} {rule:?} {placed:?} at ({dx}, {dy})");
            let Some(clip) = rasterize(rec, r, "R48", &case, &polygon(&own, rule)) else {
                continue;
            };
            let mut frame = Frame::new(size, Color::TRANSPARENT);
            frame.groups = vec![group(
                0,
                255,
                Some(GroupClip {
                    raster: clip,
                    dx,
                    dy,
                }),
            )];
            frame.instances = vec![instance(white, Color::WHITE, 1, Rect::of_surface(size))];
            let mut target = Target::new(size);
            let rendered = render(rec, r, "R48", &case, &frame, TileSize::T8, &mut target);
            release(rec, r, "R48", &case, clip);
            if !rendered {
                continue;
            }
            let points: Vec<(f64, f64)> = placed
                .iter()
                .map(|&(x, y)| (x as f64 / sub as f64, y as f64 / sub as f64))
                .collect();
            let oracle_rule = match rule {
                FillRule::NonZero => exact_area::FillRule::NonZero,
                FillRule::EvenOdd => exact_area::FillRule::EvenOdd,
            };
            let exact = match exact_area(&[&points], oracle_rule, COVERAGE_SIDE, COVERAGE_SIDE) {
                Ok(e) => e,
                Err(e) => {
                    rec.fail("R48", &case, "the oracle accepts the polygon", e);
                    continue;
                }
            };
            let edges: Vec<Seg> = (0..3)
                .map(|k| {
                    let (a, b) = (placed[k], placed[(k + 1) % 3]);
                    Seg {
                        x0: a.0,
                        y0: a.1,
                        x1: b.0,
                        y1: b.1,
                    }
                })
                .collect();
            for j in 0..COVERAGE_SIDE {
                for i in 0..COVERAGE_SIDE {
                    let (x0, y0) = (sub * i64::from(i), sub * i64::from(j));
                    let square = Box2 {
                        x0,
                        y0,
                        x1: x0 + sub,
                        y1: y0 + sub,
                        open: false,
                    };
                    let n_c = edges
                        .iter()
                        .filter(|e| geometry::meets(**e, square))
                        .count() as i64;
                    let bound = coverage_bound(n_c);
                    let p = target.pixel(i, j).to_bytes();
                    let got = p[0];
                    let ideal = exact.exact(i, j) * BigInt::from(255);
                    let error = (BigRational::from_integer(BigInt::from(got)) - &ideal).abs();
                    if p.iter().any(|&v| v != got) || error > bound {
                        rec.fail(
                            "R48",
                            format!("{case} pixel ({i}, {j}), n_c {n_c}"),
                            format!("equal channels within {bound} of {ideal}"),
                            format!("{p:?}"),
                        );
                    }
                }
            }
        }
    }
    release(rec, r, "R48", "clip coverage", white);
}

/// A pentagram in subpixels, centred on (5.5, 5.5) px with its points
/// 4.25 px out, each vertex joined to the second one after it. Its inner
/// pentagon has winding number 2, so NonZero covers it and EvenOdd does
/// not; pixel (5, 5) lies inside that pentagon.
const PENTAGRAM: [(i32, i32); 5] = [(176, 40), (256, 286), (47, 134), (305, 134), (96, 286)];
/// The clip offsets of the pentagram cases, in pixels: each rule's
/// cases take every other one. They are distinct, so no two of the clip
/// rasters these cases make have the same bounds.
const PENTAGRAM_OFFSETS: [(i32, i32); 4] = [(1, -2), (-2, 1), (2, 2), (-1, 0)];

/// Clip coverage of a polygon on which the two fill rules differ, against
/// the exact-area oracle (R36 through R48), so that a renderer reading a
/// clip under the wrong rule fails. Set up as [`clip_coverage_cases`]
/// sets up its triangles, with [`PENTAGRAM`] at each of
/// [`PENTAGRAM_OFFSETS`], under NonZero and EvenOdd in turn. R36's bound
/// is checked only where the winding number provably takes at most two
/// consecutive values (no edge meets the pixel's closed square, or
/// exactly one does with neither end point inside it), as check 7
/// decides it; other pixels are skipped.
fn clip_rule_cases(rec: &mut Recorder, r: &mut dyn Renderer) {
    let size = SurfaceSize::new(COVERAGE_SIDE, COVERAGE_SIDE);
    let sub = i64::from(S);
    let Some(white) = rasterize(
        rec,
        r,
        "R48",
        "clip coverage",
        &rects(&[[0, 0, S * COVERAGE_SIDE as i32, S * COVERAGE_SIDE as i32]]),
    ) else {
        return;
    };
    let placed: Vec<(i64, i64)> = PENTAGRAM
        .iter()
        .map(|&(x, y)| (i64::from(x), i64::from(y)))
        .collect();
    let points: Vec<(f64, f64)> = placed
        .iter()
        .map(|&(x, y)| (x as f64 / sub as f64, y as f64 / sub as f64))
        .collect();
    let edges: Vec<Seg> = (0..placed.len())
        .map(|k| {
            let (a, b) = (placed[k], placed[(k + 1) % placed.len()]);
            Seg {
                x0: a.0,
                y0: a.1,
                x1: b.0,
                y1: b.1,
            }
        })
        .collect();
    for (k, &(dx, dy)) in PENTAGRAM_OFFSETS.iter().enumerate() {
        let rule = [FillRule::NonZero, FillRule::EvenOdd][k % 2];
        let own: Vec<(i32, i32)> = PENTAGRAM
            .iter()
            .map(|&(x, y)| (x - dx * S, y - dy * S))
            .collect();
        rec.case();
        let case = format!("clip coverage, pentagram {rule:?} at ({dx}, {dy})");
        let Some(clip) = rasterize(rec, r, "R48", &case, &polygon(&own, rule)) else {
            continue;
        };
        let mut frame = Frame::new(size, Color::TRANSPARENT);
        frame.groups = vec![group(
            0,
            255,
            Some(GroupClip {
                raster: clip,
                dx,
                dy,
            }),
        )];
        frame.instances = vec![instance(white, Color::WHITE, 1, Rect::of_surface(size))];
        let mut target = Target::new(size);
        let rendered = render(rec, r, "R48", &case, &frame, TileSize::T8, &mut target);
        release(rec, r, "R48", &case, clip);
        if !rendered {
            continue;
        }
        let oracle_rule = match rule {
            FillRule::NonZero => exact_area::FillRule::NonZero,
            FillRule::EvenOdd => exact_area::FillRule::EvenOdd,
        };
        let exact = match exact_area(&[&points], oracle_rule, COVERAGE_SIDE, COVERAGE_SIDE) {
            Ok(e) => e,
            Err(e) => {
                rec.fail("R48", &case, "the oracle accepts the polygon", e);
                continue;
            }
        };
        for j in 0..COVERAGE_SIDE {
            for i in 0..COVERAGE_SIDE {
                let (x0, y0) = (sub * i64::from(i), sub * i64::from(j));
                let square = Box2 {
                    x0,
                    y0,
                    x1: x0 + sub,
                    y1: y0 + sub,
                    open: false,
                };
                let meeting: Vec<&Seg> = edges
                    .iter()
                    .filter(|e| geometry::meets(**e, square))
                    .collect();
                let two_values = match meeting.as_slice() {
                    [] => true,
                    [e] => {
                        !geometry::point_in(e.x0, e.y0, square)
                            && !geometry::point_in(e.x1, e.y1, square)
                    }
                    _ => false,
                };
                if !two_values {
                    continue;
                }
                // R36 counts only non-horizontal segments.
                let n_c = meeting.iter().filter(|e| e.y0 != e.y1).count() as i64;
                let bound = coverage_bound(n_c);
                let p = target.pixel(i, j).to_bytes();
                let got = p[0];
                let ideal = exact.exact(i, j) * BigInt::from(255);
                let error = (BigRational::from_integer(BigInt::from(got)) - &ideal).abs();
                if p.iter().any(|&v| v != got) || error > bound {
                    rec.fail(
                        "R48",
                        format!("{case} pixel ({i}, {j}), n_c {n_c}"),
                        format!("equal channels within {bound} of {ideal}"),
                        format!("{p:?}"),
                    );
                }
            }
        }
    }
    release(rec, r, "R48", "clip coverage", white);
}

// --------------------------------------------------------------- validation

/// Renders a frame that must fail with `error`; the target must be
/// unchanged (R7).
fn expect_render_error(
    rec: &mut Recorder,
    r: &mut dyn Renderer,
    rule: &'static str,
    case: &str,
    frame: &Frame,
    error: Error,
) {
    rec.case();
    let previous = noise(frame.size, 0x5EED_1304);
    let mut target = previous.clone();
    match r.render(frame, TileSize::T8, &mut target) {
        Err(e) => {
            rec.expect_eq(rule, case, &error, &e);
        }
        Ok(()) => rec.fail(rule, case, format!("error {error:?}"), "Ok"),
    }
    if target != previous {
        rec.fail(
            "R7",
            case,
            "target unchanged after an error",
            compare_exact(&target, &previous),
        );
    }
}

/// The validation cases: the two clip errors, and valid clipped frames
/// accepted with the bytes R48 gives.
fn clip_validation(rec: &mut Recorder, r: &mut dyn Renderer) {
    let size = SurfaceSize::new(4, 4);
    let all = Rect::of_surface(size);
    let name = "clip validation";
    // 0: the surface; 1: the left half of the surface; 2: released.
    let Some(ids) = rasterize_all(
        rec,
        r,
        "R13",
        name,
        &[
            rects(&[[0, 0, 4 * S, 4 * S]]),
            rects(&[[0, 0, 2 * S, 4 * S]]),
            rects(&[[0, 0, S, S]]),
        ],
    ) else {
        return;
    };
    let (surface, left, released) = (ids[0], ids[1], ids[2]);
    release(rec, r, "R13", name, released);
    let red = Color::new(255, 0, 0, 255);
    let white = Color::WHITE;
    let clipped = |clip: GroupClip, nested: bool| {
        let mut f = Frame::new(size, white);
        let g = if nested {
            f.groups = vec![group(0, 255, None), group(1, 255, Some(clip))];
            2
        } else {
            f.groups = vec![group(0, 255, Some(clip))];
            1
        };
        f.instances = vec![instance(surface, red, g, all)];
        f
    };
    let at = |raster: RasterId, dx: i32, dy: i32| GroupClip { raster, dx, dy };

    // A raster id never handed out: none is held but `surface` and `left`.
    let unknown = RasterId(surface.0.max(left.0).wrapping_add(1_000_003));
    expect_render_error(
        rec,
        r,
        "R13",
        "clip naming an unknown raster",
        &clipped(at(unknown, 0, 0), false),
        Error::UnknownGroupClipRaster {
            group: 1,
            raster: unknown,
        },
    );
    expect_render_error(
        rec,
        r,
        "R13",
        "clip naming a released raster, on group 2",
        &clipped(at(released, 0, 0), true),
        Error::UnknownGroupClipRaster {
            group: 2,
            raster: released,
        },
    );
    let past = MAX_INSTANCE_OFFSET + 1;
    for (dx, dy) in [(past, 0), (0, -past)] {
        expect_render_error(
            rec,
            r,
            "R7",
            &format!("clip offset ({dx}, {dy}) beyond 2^20"),
            &clipped(at(left, dx, dy), false),
            Error::GroupClipOffsetOutOfRange { group: 1, dx, dy },
        );
    }

    // Valid frames, accepted with the bytes R48 gives.
    let previous = noise(size, 0x5EED_1305);
    let left_red = {
        let mut t = Target::filled(size, white);
        for y in 0..4 {
            for x in 0..2 {
                t.set_pixel(x, y, red);
            }
        }
        t
    };
    let valid: [(&str, Frame, Target); 4] = [
        (
            "clip at offset (2^20, -2^20), covering no pixel",
            clipped(at(left, MAX_INSTANCE_OFFSET, -MAX_INSTANCE_OFFSET), false),
            Target::filled(size, white),
        ),
        (
            "clip raster no instance uses",
            clipped(at(left, 0, 0), false),
            left_red.clone(),
        ),
        (
            "clip raster also used by the group's instance",
            clipped(at(surface, 0, 0), true),
            Target::filled(size, red),
        ),
        (
            "clip at offset (-2, 0), covering no pixel",
            clipped(at(left, -2, 0), true),
            Target::filled(size, white),
        ),
    ];
    for (case, frame, expected) in &valid {
        rec.case();
        let mut target = previous.clone();
        // A refused render fails R13, which makes these frames valid.
        if !render(rec, r, "R13", case, frame, TileSize::T4, &mut target) {
            continue;
        }
        let cmp = compare_exact(&target, expected);
        if !cmp.equal() {
            rec.fail("R48", *case, "the expected target", cmp);
        }
    }
    release_all(rec, r, "R13", name, &[surface, left]);
}

// ---------------------------------------------------------- generated scenes

/// The surface of the generated clipped scenes and sequences: not a
/// multiple of any tile size, as check 11's.
const GENERATED_SURFACE: SurfaceSize = SurfaceSize::new(37, 29);

/// The seeds of the generated clipped scenes ([`generated_scenes`]).
const GENERATED_SCENE_SEEDS: [u64; 8] = [
    0xC11_0001, 0xC11_0002, 0xC11_0003, 0xC11_0004, 0xC11_0005, 0xC11_0006, 0xC11_0007, 0xC11_0008,
];

/// The seeds of the generated clipped sequences ([`clipped_sequences`]).
const CLIPPED_SEQUENCE_SEEDS: [u64; 6] = [
    0xC5E_0001, 0xC5E_0002, 0xC5E_0003, 0xC5E_0004, 0xC5E_0005, 0xC5E_0006,
];

/// The number of steps in each generated clipped sequence.
const CLIPPED_SEQUENCE_STEPS: usize = 24;

/// The generator options with clips on.
const CLIPS: Options = Options { clips: true };

/// Rasters made for a generated scene, by fill id.
type Held = BTreeMap<FillId, RasterId>;

/// Prepares with `prepare` and rasterizes every fill of `scene`,
/// recording a failure under `rule`. Returns the rasters, or `None`
/// (after releasing what was made) if any fill was refused.
fn rasterize_scene(
    rec: &mut Recorder,
    prepare: PrepareFn,
    r: &mut dyn Renderer,
    rule: &'static str,
    case: &str,
    scene: &SceneDesc,
) -> Option<Held> {
    let mut held = Held::new();
    for (&id, fill) in &scene.fills {
        let made = match prepare(fill) {
            Ok(prepared) => rasterize(rec, r, rule, case, &prepared),
            Err(e) => {
                rec.fail(rule, case, format!("{id} prepares"), format!("error: {e}"));
                None
            }
        };
        match made {
            Some(raster) => {
                held.insert(id, raster);
            }
            None => {
                release_held(rec, r, rule, case, &held);
                return None;
            }
        }
    }
    Some(held)
}

fn release_held(
    rec: &mut Recorder,
    r: &mut dyn Renderer,
    rule: &'static str,
    case: &str,
    held: &Held,
) {
    for &id in held.values() {
        release(rec, r, rule, case, id);
    }
}

/// `previous` with the pixels of D_T for `damage` taken from `full`.
fn with_d_t(previous: &Target, full: &Target, damage: &[Rect], tile: TileSize) -> Target {
    let size = previous.size();
    let mut out = previous.clone();
    for y in 0..size.height {
        for x in 0..size.width {
            if in_d_t(damage, tile, size, x.into(), y.into()) {
                out.set_pixel(x, y, full.pixel(x, y));
            }
        }
    }
    out
}

/// R47 item 9 on generated clipped scenes, for each seed of
/// [`GENERATED_SCENE_SEEDS`] ([`generate::scene_with`] with clips on) on
/// a [`GENERATED_SURFACE`] surface, onto a seeded previous target, with
/// fills prepared by `prepare`:
///
/// 1. With the scene's fills rasterized, for each tile size, two seeded
///    damage-only renders, then a whole-frame render. The damage-only
///    renders come first, so that anything a renderer keeps from a
///    partial render is used by the renders after it.
/// 2. With every raster released and made again, a whole-frame render at
///    each tile size: the reference.
///
/// Then the references at tile sizes 8 and 16 equal the one at 4 (R45);
/// each whole-frame render of step 1 equals the reference at its tile
/// size (R46: retained rasters behave as rebuilt ones); and each
/// damage-only render equals the reference on D_T and the previous target
/// elsewhere (R44).
fn generated_scenes(rec: &mut Recorder, prepare: PrepareFn, r: &mut dyn Renderer) {
    let size = GENERATED_SURFACE;
    for seed in GENERATED_SCENE_SEEDS {
        let name = format!("generated clipped scene {seed:#x}");
        let scene = generate::scene_with(seed, size, CLIPS);
        let mut rng = Rng::new(seed ^ 0x00DA_4A6E);
        let previous = noise(size, seed);
        let damages: Vec<Vec<Rect>> = (0..2).map(|_| seeded_damage(&mut rng, size)).collect();

        // Step 1: damage-only renders, then whole-frame renders.
        let Some(held) = rasterize_scene(rec, prepare, r, "R44", &name, &scene) else {
            continue;
        };
        let frame = scene.to_frame(&held).expect("every fill was rasterized");
        let mut partial: Vec<(TileSize, usize, Option<Target>)> = Vec::new();
        let mut retained: Vec<(TileSize, Option<Target>)> = Vec::new();
        for tile in TileSize::ALL {
            for (k, damage) in damages.iter().enumerate() {
                let mut damaged = frame.clone();
                damaged.damage = damage.clone();
                let mut target = previous.clone();
                let case = format!("{name}, seeded damage {k} T{}", tile.pixels());
                let ok = render(rec, r, "R44", &case, &damaged, tile, &mut target);
                partial.push((tile, k, ok.then_some(target)));
            }
            let mut target = previous.clone();
            let case = format!("{name}, whole frame T{}", tile.pixels());
            let ok = render(rec, r, "R46", &case, &frame, tile, &mut target);
            retained.push((tile, ok.then_some(target)));
        }
        release_held(rec, r, "R44", &name, &held);

        // Step 2: the references, from rasters made again.
        let Some(held) = rasterize_scene(rec, prepare, r, "R46", &name, &scene) else {
            continue;
        };
        let frame = scene.to_frame(&held).expect("every fill was rasterized");
        let mut reference: Vec<(TileSize, Option<Target>)> = Vec::new();
        for tile in TileSize::ALL {
            let mut target = previous.clone();
            let case = format!("{name}, reference T{}", tile.pixels());
            let ok = render(rec, r, "R45", &case, &frame, tile, &mut target);
            reference.push((tile, ok.then_some(target)));
        }
        release_held(rec, r, "R46", &name, &held);

        let reference_at = |tile: TileSize| {
            reference
                .iter()
                .find(|(t, _)| *t == tile)
                .and_then(|(_, t)| t.as_ref())
        };
        if let Some(t4) = reference_at(TileSize::T4) {
            for tile in [TileSize::T8, TileSize::T16] {
                rec.case();
                if let Some(other) = reference_at(tile) {
                    let cmp = compare_exact(other, t4);
                    if !cmp.equal() {
                        rec.fail(
                            "R45",
                            format!("{name}, whole frame T{} against T4", tile.pixels()),
                            "the bytes at tile size 4",
                            cmp,
                        );
                    }
                }
            }
        }
        for (tile, target) in &retained {
            rec.case();
            if let (Some(target), Some(expected)) = (target, reference_at(*tile)) {
                let cmp = compare_exact(target, expected);
                if !cmp.equal() {
                    rec.fail(
                        "R46",
                        format!(
                            "{name}, whole frame T{} after damage-only renders",
                            tile.pixels()
                        ),
                        "the bytes rendered from rasters made again",
                        cmp,
                    );
                }
            }
        }
        for (tile, k, target) in &partial {
            rec.case();
            if let (Some(target), Some(full)) = (target, reference_at(*tile)) {
                let expected = with_d_t(&previous, full, &damages[*k], *tile);
                let cmp = compare_exact(target, &expected);
                if !cmp.equal() {
                    rec.fail(
                        "R44",
                        format!("{name}, seeded damage {k} T{}", tile.pixels()),
                        "F on D_T and the previous bytes elsewhere",
                        cmp,
                    );
                }
            }
        }
    }
}

// ------------------------------------------------------- generated sequences

/// R47 item 10 on clipped frames: for each seed of
/// [`CLIPPED_SEQUENCE_SEEDS`] ([`generate::sequence_with`] with clips on,
/// [`CLIPPED_SEQUENCE_STEPS`] steps, among them clips added, removed,
/// moved by whole pixels and given new rasters) and each tile size, the
/// sequence played by [`play`] with fills prepared by `prepare`, with
/// retained rasters and each step's damage, equals,
/// frame by frame, the sequence played with every raster rebuilt and the
/// whole surface damaged, as check 11 tests sequences without clips. A
/// difference is attributed as there, by also playing rebuilt rasters
/// with each step's damage: R46 if that play differs from the retained
/// one, else R44. A play that fails is an R46 failure.
fn clipped_sequences(rec: &mut Recorder, prepare: PrepareFn, r: &mut dyn Renderer) {
    for seed in CLIPPED_SEQUENCE_SEEDS {
        let sequence =
            generate::sequence_with(seed, GENERATED_SURFACE, CLIPPED_SEQUENCE_STEPS, CLIPS);
        for tile in TileSize::ALL {
            let name = format!("clipped sequence seed {seed:#x} T{}", tile.pixels());
            let mut run = |rec: &mut Recorder, reuse, damage| match play(
                &sequence, prepare, r, reuse, damage, tile,
            ) {
                Ok(targets) => Some(targets),
                Err(e) => {
                    rec.fail(
                        "R46",
                        format!("{name}, {reuse:?} {damage:?}"),
                        "the sequence plays",
                        e,
                    );
                    None
                }
            };
            let incremental = run(rec, Reuse::Retain, DamageMode::Minimal);
            let fresh = run(rec, Reuse::Rebuild, DamageMode::Full);
            let (Some(incremental), Some(fresh)) = (incremental, fresh) else {
                rec.case();
                continue;
            };
            let mut rebuilt_minimal = None;
            for (k, (a, b)) in incremental.iter().zip(&fresh).enumerate() {
                rec.case();
                let cmp = compare_exact(a, b);
                if cmp.equal() {
                    continue;
                }
                let kind = match k {
                    0 => "initial frame".to_owned(),
                    _ => format!("after step {}", sequence.steps[k - 1].kind),
                };
                let c = rebuilt_minimal
                    .get_or_insert_with(|| run(rec, Reuse::Rebuild, DamageMode::Minimal));
                let expected = "the frame rebuilt with full damage";
                let (rule, expected) = match c {
                    Some(c) if !compare_exact(a, &c[k]).equal() => ("R46", expected.to_owned()),
                    Some(_) => ("R44", expected.to_owned()),
                    None => (
                        "R46",
                        format!("{expected} (attribution play failed, so not attributed)"),
                    ),
                };
                rec.fail(
                    rule,
                    format!("{name}, frame {k} ({kind}), retained with minimal damage"),
                    expected,
                    cmp,
                );
            }
        }
    }
}
