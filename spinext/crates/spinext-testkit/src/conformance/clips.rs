// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Check 14: frames with group clips (R47 item 11: R48, R40, P5, P6).

use spinext_core::limits::{MAX_INSTANCE_OFFSET, SUBPIXELS_PER_PIXEL};
use spinext_core::{
    Color, Error, FillRule, Frame, Group, GroupClip, Instance, PreparedFill, RasterId, Rect,
    Renderer, Segment, SurfaceSize, Target, TileSize,
};

use super::{Check, Recorder, Report, Rng, in_d_t, rasterize, release, render};
use crate::compare::compare_exact;
use crate::fixtures::{self, FrameCase};
use crate::scene::intersect;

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
/// - R13, R7 and R48 on validation: a clip naming an unknown or released
///   raster fails with [`Error::UnknownClipRaster`], a clip offset past
///   2^20 with [`Error::GroupClipOffsetOutOfRange`], each leaving the
///   target unchanged (R7); valid clipped frames (offset at the limit,
///   a clip raster no instance uses, one an instance also uses) render
///   the stated bytes.
///
/// Both sides of the P5 and P6 comparisons are rendered by the renderer
/// under test, onto the same seeded previous target, with whole-surface
/// damage.
pub fn check_clipped_frames(r: &mut dyn Renderer) -> Report {
    let mut rec = Recorder::new(Check::ClippedFrames);
    clip_fixtures(&mut rec, r);
    p5_cases(&mut rec, r);
    p6_cases(&mut rec, r);
    clip_validation(&mut rec, r);
    rec.finish()
}

// ------------------------------------------------------------------ helpers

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

/// A copy of `frame` with every placeholder raster id `RasterId(index)`,
/// of instances and of group clips, replaced by `ids[index]`.
fn substitute(frame: &Frame, ids: &[RasterId]) -> Frame {
    let mut frame = fixtures::with_rasters(frame, ids);
    for g in &mut frame.groups {
        if let Some(clip) = &mut g.clip {
            clip.raster = ids[clip.raster.0 as usize];
        }
    }
    frame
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
        let frame = substitute(&case.frame, &ids);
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
        Error::UnknownClipRaster {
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
        Error::UnknownClipRaster {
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
