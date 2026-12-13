// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Checks 8 to 10: frames, damage and reuse (R47 items 8 to 10).

use std::collections::BTreeSet;

use spinext_core::{
    Color, Error, Frame, Group, Instance, PreparedFill, RasterId, Rect, Renderer, SurfaceSize,
    Target, TileSize,
};

use spinext_core::limits::{
    MAX_GROUP_DEPTH, MAX_INSTANCE_OFFSET, MAX_RECT_COORDINATE, MAX_SURFACE_DIMENSION,
    SUBPIXELS_PER_PIXEL,
};

use super::{Check, Recorder, Report, Rng, in_d_t, rasterize, release, render};
use crate::compare::compare_exact;
use crate::fixtures::{self, FrameCase, examples};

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

/// Renders and compares the whole target with `expected`.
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
) -> Option<Target> {
    let mut target = previous.clone();
    if !render(rec, r, rule, case, frame, tile, &mut target) {
        return None;
    }
    let cmp = compare_exact(&target, expected);
    if !cmp.equal() {
        let _ = crate::compare::dump_on_failure(case, &target, expected);
        rec.fail(rule, case, "the expected target", cmp);
    }
    Some(target)
}

/// A clockwise rectangle covering pixels [0, w) × [0, h): coverage 255.
fn rect_fill(w: i32, h: i32) -> PreparedFill {
    let (x1, y1) = (SUBPIXELS_PER_PIXEL * w, SUBPIXELS_PER_PIXEL * h);
    PreparedFill {
        segments: vec![
            spinext_core::Segment::new(0, 0, x1, 0),
            spinext_core::Segment::new(x1, 0, x1, y1),
            spinext_core::Segment::new(x1, y1, 0, y1),
            spinext_core::Segment::new(0, y1, 0, 0),
        ],
        rule: spinext_core::FillRule::NonZero,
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

fn instance(raster: RasterId, color: Color, group: u32, size: SurfaceSize) -> Instance {
    Instance {
        raster,
        dx: 0,
        dy: 0,
        color,
        opacity: 255,
        clip: Rect::of_surface(size),
        group,
    }
}

/// Check 8: every frame fixture with each tile size, byte for byte;
/// examples 9.4 and 9.5; groups nested to the depth limit
/// ([`MAX_GROUP_DEPTH`]); and errors: a frame breaking R5, R7, R12 to
/// R15, or naming an unknown or released raster, fails with the expected
/// error and leaves the target unchanged (R7). A raster made after the
/// releases reuses no id the check has released, and a released id stays
/// unknown (R16), as the [`Renderer`] contract promises. Ids released
/// after a refused rasterization are not tracked, since the refusal
/// already fails the check.
pub fn check_frames(r: &mut dyn Renderer) -> Report {
    let mut rec = Recorder::new(Check::Frames);
    // Every id this check has released, for R16's reuse case, except
    // those released after a refused rasterization, which already fails
    // the check.
    let mut released = BTreeSet::new();

    for case in fixtures::frame_cases() {
        let name = format!("frame fixture {}", case.name);
        let Some(ids) = rasterize_all(&mut rec, r, "R40", &name, &case.rasters) else {
            continue;
        };
        let frame = case.frame_with(&ids);
        for (tile, expected) in &case.expected {
            rec.case();
            let name = format!("{name} T{}", tile.pixels());
            render_and_compare(
                &mut rec,
                r,
                "R40",
                &name,
                &frame,
                *tile,
                &case.previous,
                expected,
            );
        }
        release_all(&mut rec, r, "R40", &name, &ids);
        released.extend(ids);
    }

    for ex in examples::frame_examples() {
        rec.case();
        let name = format!("example {}", ex.name);
        let Some(ids) = rasterize_all(&mut rec, r, "R40", &name, &ex.rasters) else {
            continue;
        };
        let frame = fixtures::with_rasters(&ex.frame, &ids);
        let previous = noise(frame.size, 0x5EED_0801);
        let expected = Target::filled(frame.size, ex.expected);
        render_and_compare(
            &mut rec,
            r,
            "R40",
            &name,
            &frame,
            TileSize::T4,
            &previous,
            &expected,
        );
        release_all(&mut rec, r, "R40", &name, &ids);
        released.extend(ids);
    }

    // The depth limit (R13, R40, R41): groups 1 ← 2 ← ... ← MAX_GROUP_DEPTH
    // of opacity 255 with one instance in the deepest. A group of opacity
    // 255 holding one instance passes it through unchanged (R41), so the
    // result is the instance composited onto the background: for
    // (128, 0, 0, 128) over white, (255, 127, 127, 255) as in example 9.4;
    // for opaque red, red.
    let size = SurfaceSize::new(3, 2);
    let depth_name = format!("depth {MAX_GROUP_DEPTH}");
    if let Some(ids) = rasterize_all(&mut rec, r, "R41", &depth_name, &[rect_fill(3, 2)]) {
        for (color, result) in [
            (Color::new(128, 0, 0, 128), Color::new(255, 127, 127, 255)),
            (Color::new(255, 0, 0, 255), Color::new(255, 0, 0, 255)),
        ] {
            rec.case();
            let mut frame = Frame::new(size, Color::WHITE);
            frame.groups = (0..MAX_GROUP_DEPTH as u32)
                .map(|parent| Group {
                    parent,
                    opacity: 255,
                    clip: None,
                })
                .collect();
            frame.instances = vec![instance(ids[0], color, MAX_GROUP_DEPTH as u32, size)];
            render_and_compare(
                &mut rec,
                r,
                "R41",
                &format!("{depth_name}, colour {:?}", color.to_bytes()),
                &frame,
                TileSize::T8,
                &noise(size, 0x5EED_0802),
                &Target::filled(size, result),
            );
        }
        release_all(&mut rec, r, "R41", &depth_name, &ids);
        released.extend(ids);
    }

    frame_errors(&mut rec, r, &mut released);
    rec.finish()
}

/// Renders a frame that must fail with `error`; the target must be
/// unchanged.
fn expect_render_error(
    rec: &mut Recorder,
    r: &mut dyn Renderer,
    rule: &'static str,
    case: &str,
    frame: &Frame,
    target_size: SurfaceSize,
    error: Error,
) {
    rec.case();
    let previous = noise(target_size, 0x5EED_0803);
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

/// The error cases of check 8. `all_released` holds the ids the check has
/// released before; the id released here is added to it.
fn frame_errors(rec: &mut Recorder, r: &mut dyn Renderer, all_released: &mut BTreeSet<RasterId>) {
    let size = SurfaceSize::new(4, 4);
    let Some(ids) = rasterize_all(
        rec,
        r,
        "R7",
        "frame errors",
        &[rect_fill(2, 2), rect_fill(1, 3)],
    ) else {
        return;
    };
    let (held, released) = (ids[0], ids[1]);
    release(rec, r, "R7", "frame errors", released);
    all_released.insert(released);
    let base = {
        let mut f = Frame::new(size, Color::WHITE);
        f.instances = vec![
            instance(held, Color::new(0, 0, 128, 128), 0, size),
            instance(held, Color::new(10, 0, 0, 255), 0, size),
        ];
        f
    };
    let too_deep_name = format!("groups nested to depth {}", MAX_GROUP_DEPTH + 1);
    let mut cases: Vec<(&'static str, &str, Frame, SurfaceSize, Error)> = Vec::new();

    // A raster id never handed out: none is held but `held`.
    let unknown = RasterId(held.0.wrapping_add(1_000_003));
    let mut f = base.clone();
    f.instances[1].raster = unknown;
    cases.push((
        "R16",
        "unknown raster id",
        f,
        size,
        Error::UnknownRaster {
            raster: unknown,
            instance: Some(1),
        },
    ));
    let mut f = base.clone();
    f.instances[0].raster = released;
    cases.push((
        "R16",
        "released raster id",
        f,
        size,
        Error::UnknownRaster {
            raster: released,
            instance: Some(0),
        },
    ));
    let mut f = base.clone();
    f.background = Color::new(10, 0, 0, 9);
    cases.push((
        "R5",
        "invalid background colour",
        f,
        size,
        Error::InvalidColor {
            site: spinext_core::ColorSite::Background,
            color: Color::new(10, 0, 0, 9),
        },
    ));
    let mut f = base.clone();
    f.instances[1].color = Color::new(0, 200, 0, 199);
    cases.push((
        "R5",
        "invalid instance colour",
        f,
        size,
        Error::InvalidColor {
            site: spinext_core::ColorSite::Instance(1),
            color: Color::new(0, 200, 0, 199),
        },
    ));
    let too_deep = MAX_GROUP_DEPTH + 1;
    let mut f = base.clone();
    f.groups = (0..too_deep as u32)
        .map(|parent| Group {
            parent,
            opacity: 255,
            clip: None,
        })
        .collect();
    cases.push((
        "R13",
        &too_deep_name,
        f,
        size,
        Error::GroupTooDeep {
            group: too_deep as u32,
            depth: too_deep,
        },
    ));
    let mut f = base.clone();
    f.groups = vec![Group {
        parent: 1,
        opacity: 255,
        clip: None,
    }];
    cases.push((
        "R13",
        "parent not less than group",
        f,
        size,
        Error::InvalidParent {
            group: 1,
            parent: 1,
        },
    ));
    let mut f = base.clone();
    f.groups = vec![Group {
        parent: 0,
        opacity: 255,
        clip: None,
    }];
    f.instances[1].group = 2;
    cases.push((
        "R12",
        "unknown group",
        f,
        size,
        Error::UnknownGroup {
            instance: 1,
            group: 2,
        },
    ));
    let mut f = base.clone();
    f.groups = vec![Group {
        parent: 0,
        opacity: 255,
        clip: None,
    }];
    f.instances[0].group = 1;
    f.instances.push(instance(held, Color::WHITE, 1, size));
    cases.push((
        "R15",
        "group not contiguous",
        f,
        size,
        Error::NotContiguous {
            group: 1,
            instance: 2,
        },
    ));
    let mut f = base.clone();
    f.instances[0].dx = MAX_INSTANCE_OFFSET + 1;
    cases.push((
        "R7",
        "instance offset beyond 2^20",
        f,
        size,
        Error::InstanceOffsetOutOfRange {
            instance: 0,
            dx: MAX_INSTANCE_OFFSET + 1,
            dy: 0,
        },
    ));
    let bad = Rect::new(0, 0, MAX_RECT_COORDINATE + 1, 4);
    let mut f = base.clone();
    f.instances[1].clip = bad;
    cases.push((
        "R7",
        "clip beyond 2^30",
        f,
        size,
        Error::ClipOutOfRange {
            instance: 1,
            rect: bad,
        },
    ));
    let mut f = base.clone();
    f.damage.push(bad);
    cases.push((
        "R7",
        "damage beyond 2^30",
        f,
        size,
        Error::DamageOutOfRange {
            index: 1,
            rect: bad,
        },
    ));
    cases.push((
        "R14",
        "target size differs from the frame's",
        base.clone(),
        SurfaceSize::new(4, 3),
        Error::TargetSizeMismatch {
            target: SurfaceSize::new(4, 3),
            frame: size,
        },
    ));
    let mut f = base.clone();
    f.size = SurfaceSize::new(MAX_SURFACE_DIMENSION + 1, 4);
    cases.push((
        "R7",
        "surface wider than 8192",
        f,
        size,
        Error::SurfaceSize {
            width: MAX_SURFACE_DIMENSION + 1,
            height: 4,
        },
    ));
    for (rule, name, frame, target_size, error) in &cases {
        expect_render_error(rec, r, rule, name, frame, *target_size, *error);
    }

    // A raster made after the releases gets an id none of them had; the
    // released id stays unknown, as the checks below require.
    rec.case();
    let later = rasterize(
        rec,
        r,
        "R7",
        "a raster made after a release",
        &rect_fill(3, 1),
    );
    let reused = later.filter(|id| all_released.contains(id));
    if let Some(id) = reused {
        rec.fail(
            "R16",
            "a raster made after a release",
            "an id other than those released",
            format!("{id:?}, released earlier, again"),
        );
    }

    // The released id is unknown to the other methods too.
    rec.case();
    let unknown_err = Error::UnknownRaster {
        raster: released,
        instance: None,
    };
    match r.raster_value(released) {
        Err(e) => {
            rec.expect_eq("R16", "raster_value of a released raster", &unknown_err, &e);
        }
        Ok(_) => rec.fail(
            "R16",
            "raster_value of a released raster",
            format!("error {unknown_err:?}"),
            "a raster value",
        ),
    }
    rec.case();
    match r.release(released) {
        Err(e) => {
            rec.expect_eq("R16", "releasing a raster twice", &unknown_err, &e);
        }
        Ok(()) => rec.fail(
            "R16",
            "releasing a raster twice",
            format!("error {unknown_err:?}"),
            "Ok",
        ),
    }
    release(rec, r, "R16", "frame errors", held);
    // A renderer that handed `released` out again has had it released
    // by the double-release case above.
    if let Some(later) = later.filter(|&id| id != released) {
        release(rec, r, "R16", "a raster made after a release", later);
    }
}

/// The frame with its damage replaced by the whole surface.
fn full(frame: &Frame) -> Frame {
    let mut f = frame.clone();
    f.damage = vec![Rect::of_surface(frame.size)];
    f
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

/// Check 9 (R43 to R45). For each frame fixture, with its own damage and
/// with seeded damage: the full-frame render gives F; for each tile size
/// a damage render onto the same previous target equals F on D_T and the
/// previous bytes elsewhere (R44); the three tile sizes agree on D_4
/// (R45). Example 9.6: the pixels written are exactly D_T.
pub fn check_damage(r: &mut dyn Renderer) -> Report {
    let mut rec = Recorder::new(Check::Damage);
    let mut rng = Rng::new(0x5EED_0901);

    for case in fixtures::frame_cases() {
        let base = format!("frame fixture {}", case.name);
        let Some(ids) = rasterize_all(&mut rec, r, "R44", &base, &case.rasters) else {
            continue;
        };
        let frame = case.frame_with(&ids);
        let mut variants = vec![("own damage".to_owned(), frame.damage.clone())];
        for k in 0..2 {
            variants.push((
                format!("seeded damage {k}"),
                seeded_damage(&mut rng, frame.size),
            ));
        }
        for (label, damage) in variants {
            rec.case();
            let name = format!("{base}, {label}");
            damage_case(&mut rec, r, &name, case, &frame, &damage);
        }
        release_all(&mut rec, r, "R44", &base, &ids);
    }

    // Example 9.6: a frame that writes the background (0, 0, 255, 255)
    // onto a target holding (1, 2, 3, 4) everywhere, so the written pixels
    // are exactly those that change.
    let ex = examples::example_9_6();
    let marker = Color::new(1, 2, 3, 4);
    for (tile, grown, count) in &ex.grown {
        rec.case();
        let name = format!("example 9.6 T{}", tile.pixels());
        let mut frame = Frame::new(ex.size, Color::new(0, 0, 255, 255));
        frame.damage = ex.damage.clone();
        let mut target = Target::filled(ex.size, marker);
        if !render(&mut rec, r, "R43", &name, &frame, *tile, &mut target) {
            continue;
        }
        let mut written = 0;
        let mut wrong = Vec::new();
        for y in 0..ex.size.height {
            for x in 0..ex.size.width {
                let changed = target.pixel(x, y) != marker;
                written += usize::from(changed);
                let should = grown.iter().any(|g| g.contains(x as i32, y as i32));
                if changed != should {
                    wrong.push((x, y));
                }
            }
        }
        if written != *count || !wrong.is_empty() {
            rec.fail(
                "R43",
                &name,
                format!("{count} pixels written: {grown:?}"),
                format!(
                    "{written} written; wrong at e.g. {:?}",
                    &wrong[..wrong.len().min(4)]
                ),
            );
        }
        let ((px, py), probes) = ex.probe;
        let should = probes.iter().any(|(t, w)| t == tile && *w);
        let changed = target.pixel(px, py) != marker;
        if changed != should {
            rec.fail(
                "R43",
                &name,
                format!("pixel ({px}, {py}) written: {should}"),
                format!("written: {changed}"),
            );
        }
    }
    rec.finish()
}

fn damage_case(
    rec: &mut Recorder,
    r: &mut dyn Renderer,
    name: &str,
    case: &FrameCase,
    frame: &Frame,
    damage: &[Rect],
) {
    let size = frame.size;
    let mut f_full = case.previous.clone();
    if !render(
        rec,
        r,
        "R44",
        name,
        &full(frame),
        TileSize::T16,
        &mut f_full,
    ) {
        return;
    }
    let mut damaged = frame.clone();
    damaged.damage = damage.to_vec();
    let mut outs = Vec::new();
    for tile in TileSize::ALL {
        let mut target = case.previous.clone();
        if !render(rec, r, "R44", name, &damaged, tile, &mut target) {
            return;
        }
        let mut bad = Vec::new();
        for y in 0..size.height {
            for x in 0..size.width {
                let inside = in_d_t(damage, tile, size, x.into(), y.into());
                let want = if inside {
                    f_full.pixel(x, y)
                } else {
                    case.previous.pixel(x, y)
                };
                if target.pixel(x, y) != want {
                    bad.push((x, y, inside, want.to_bytes(), target.pixel(x, y).to_bytes()));
                }
            }
        }
        if !bad.is_empty() {
            rec.fail(
                "R44",
                format!("{name} T{}", tile.pixels()),
                "F on D_T, previous bytes elsewhere",
                format!(
                    "{} pixels wrong, e.g. (x, y, in D_T, expected, got) {:?}",
                    bad.len(),
                    &bad[..bad.len().min(3)]
                ),
            );
        }
        outs.push((tile, target));
    }
    for y in 0..size.height {
        for x in 0..size.width {
            if !in_d_t(damage, TileSize::T4, size, x.into(), y.into()) {
                continue;
            }
            let values: Vec<_> = outs.iter().map(|(_, t)| t.pixel(x, y)).collect();
            if values.windows(2).any(|w| w[0] != w[1]) {
                rec.fail(
                    "R45",
                    name,
                    format!("tile sizes agree at ({x}, {y}) in D_4"),
                    format!("{values:?}"),
                );
                return;
            }
        }
    }
}

/// A seeded sequence of frames on a 16 × 16 surface, each with its tile
/// size. Instance raster ids are placeholders: indices into a pool of
/// `pool` fills.
fn seeded_sequence(pool: usize, frames: usize) -> Vec<(Frame, TileSize)> {
    let mut rng = Rng::new(0x5EED_1001);
    let size = SurfaceSize::new(16, 16);
    let mut out = Vec::new();
    for n in 0..frames {
        let mut frame = Frame::new(
            size,
            Color::new(
                rng.range(0, 40) as u8,
                rng.range(0, 40) as u8,
                rng.range(0, 40) as u8,
                rng.range(40, 255) as u8,
            ),
        );
        let in_group = rng.range(0, 3) as usize;
        frame.groups = vec![Group {
            parent: 0,
            opacity: rng.range(0, 255) as u8,
            clip: None,
        }];
        for k in 0..rng.range(2, 7) as usize {
            let a = rng.range(0, 255) as u8;
            frame.instances.push(Instance {
                raster: RasterId(rng.below(pool) as u32),
                dx: rng.range(-6, 14) as i32,
                dy: rng.range(-6, 14) as i32,
                color: Color::new(
                    rng.range(0, a.into()) as u8,
                    rng.range(0, a.into()) as u8,
                    rng.range(0, a.into()) as u8,
                    a,
                ),
                opacity: rng.range(0, 255) as u8,
                clip: Rect::new(
                    rng.range(-2, 6) as i32,
                    rng.range(-2, 6) as i32,
                    rng.range(8, 20) as i32,
                    rng.range(8, 20) as i32,
                ),
                // Instances 1..=in_group are in group 1, contiguously.
                group: u32::from(k >= 1 && k <= in_group),
            });
        }
        if n > 0 {
            frame.damage = seeded_damage(&mut rng, size);
        }
        out.push((frame, TileSize::ALL[rng.below(3)]));
    }
    out
}

/// Check 10 (R46, and P2's consequence for placement).
///
/// - Every frame fixture, rendered in sequence with all rasters made once
///   up front and retained, with half the instances referring to an
///   equal raster made separately, gives the fixture's bytes.
/// - Every frame fixture with each instance's raster replaced by the fill
///   moved by the instance's offset, placed at offset (0, 0), gives the
///   fixture's bytes.
/// - A seeded sequence of frames rendered with retained rasters equals
///   the same sequence with every raster rebuilt for every frame, and a
///   repeated run gives identical bytes.
pub fn check_reuse(r: &mut dyn Renderer) -> Report {
    let mut rec = Recorder::new(Check::Reuse);
    reuse_fixtures(&mut rec, r);
    reuse_seeded(&mut rec, r);
    rec.finish()
}

/// The seeded-sequence part of check 10 alone, reported under
/// [`Check::Reuse`]: retained rasters, rebuilt rasters and a repeated
/// retained run of the same seeded frames give identical bytes (R46).
/// [`check_reuse`] runs it after the fixture parts. It exists so that the
/// suite's own tests can show this part passing or failing on a fake that
/// cannot render the fixtures.
pub fn check_reuse_seeded(r: &mut dyn Renderer) -> Report {
    let mut rec = Recorder::new(Check::Reuse);
    reuse_seeded(&mut rec, r);
    rec.finish()
}

/// Check 10's fixture parts: retained and duplicate rasters, and fills
/// moved by the instance offset (P2).
fn reuse_fixtures(rec: &mut Recorder, r: &mut dyn Renderer) {
    let cases = fixtures::frame_cases();

    // Retained across all fixtures, with equal duplicates.
    let fills: Vec<PreparedFill> = cases.iter().flat_map(|c| c.rasters.clone()).collect();
    if let Some(ids) = rasterize_all(rec, r, "R46", "retained fixtures", &fills) {
        if let Some(dups) = rasterize_all(rec, r, "R46", "retained fixtures", &fills) {
            let mut start = 0;
            for case in cases {
                let n = case.rasters.len();
                let mut frame = case.frame_with(&ids[start..start + n]);
                for (k, inst) in frame.instances.iter_mut().enumerate() {
                    if k % 2 == 1 {
                        let idx = case.frame.instances[k].raster.0 as usize;
                        inst.raster = dups[start + idx];
                    }
                }
                for (tile, expected) in &case.expected {
                    rec.case();
                    let name = format!(
                        "retained raster, frame fixture {} T{}",
                        case.name,
                        tile.pixels()
                    );
                    render_and_compare(
                        rec,
                        r,
                        "R46",
                        &name,
                        &frame,
                        *tile,
                        &case.previous,
                        expected,
                    );
                }
                start += n;
            }
            release_all(rec, r, "R46", "retained fixtures", &dups);
        }
        release_all(rec, r, "R46", "retained fixtures", &ids);
    }

    // Placement at an offset equals rasterizing the moved fill (P2).
    for case in cases {
        rec.case();
        let name = format!("moved fills, frame fixture {}", case.name);
        let moved: Vec<PreparedFill> = case
            .frame
            .instances
            .iter()
            .map(|inst| PreparedFill {
                segments: case.rasters[inst.raster.0 as usize]
                    .segments
                    .iter()
                    .map(|s| s.translated_pixels(inst.dx, inst.dy))
                    .collect(),
                rule: case.rasters[inst.raster.0 as usize].rule,
            })
            .collect();
        let Some(ids) = rasterize_all(rec, r, "P2", &name, &moved) else {
            continue;
        };
        let mut frame = case.frame.clone();
        for (inst, &id) in frame.instances.iter_mut().zip(&ids) {
            inst.raster = id;
            inst.dx = 0;
            inst.dy = 0;
        }
        render_and_compare(
            rec,
            r,
            "P2",
            &name,
            &frame,
            TileSize::T8,
            &case.previous,
            case.expected_for(TileSize::T8),
        );
        release_all(rec, r, "P2", &name, &ids);
    }
}

/// Check 10's seeded sequence: retained, rebuilt, retained again.
fn reuse_seeded(rec: &mut Recorder, r: &mut dyn Renderer) {
    let cases = fixtures::frame_cases();
    let pool: Vec<PreparedFill> = cases
        .iter()
        .flat_map(|c| c.rasters.clone())
        .take(24)
        .collect();
    let sequence = seeded_sequence(pool.len(), 8);
    let retained = |rec: &mut Recorder, r: &mut dyn Renderer| -> Option<Vec<Target>> {
        let ids = rasterize_all(rec, r, "R46", "seeded sequence", &pool)?;
        let mut target = Target::new(SurfaceSize::new(16, 16));
        let mut out = Vec::new();
        for (n, (frame, tile)) in sequence.iter().enumerate() {
            let frame = fixtures::with_rasters(frame, &ids);
            if !render(
                rec,
                r,
                "R46",
                &format!("seeded sequence frame {n}"),
                &frame,
                *tile,
                &mut target,
            ) {
                release_all(rec, r, "R46", "seeded sequence", &ids);
                return None;
            }
            out.push(target.clone());
        }
        release_all(rec, r, "R46", "seeded sequence", &ids);
        Some(out)
    };
    let first = retained(rec, r);
    let mut rebuilt = Some(Vec::new());
    let mut target = Target::new(SurfaceSize::new(16, 16));
    for (n, (frame, tile)) in sequence.iter().enumerate() {
        let name = format!("seeded sequence frame {n}, rebuilt");
        let Some(ids) = rasterize_all(rec, r, "R46", &name, &pool) else {
            rebuilt = None;
            break;
        };
        let frame = fixtures::with_rasters(frame, &ids);
        let ok = render(rec, r, "R46", &name, &frame, *tile, &mut target);
        release_all(rec, r, "R46", &name, &ids);
        if !ok {
            rebuilt = None;
            break;
        }
        if let Some(v) = rebuilt.as_mut() {
            v.push(target.clone());
        }
    }
    let second = retained(rec, r);
    if let (Some(first), Some(rebuilt), Some(second)) = (first, rebuilt, second) {
        for (n, ((a, b), c)) in first.iter().zip(&rebuilt).zip(&second).enumerate() {
            rec.case();
            let name = format!("seeded sequence frame {n}");
            let ab = compare_exact(b, a);
            if !ab.equal() {
                rec.fail(
                    "R46",
                    format!("{name}, rebuilt versus retained"),
                    "equal bytes",
                    ab,
                );
            }
            let ac = compare_exact(c, a);
            if !ac.equal() {
                rec.fail("R46", format!("{name}, repeated run"), "equal bytes", ac);
            }
        }
    }
}
