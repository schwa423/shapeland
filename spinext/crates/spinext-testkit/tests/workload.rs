// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Workload statistics: each interaction of the multi-app generator
//! produces the changes it should, and a hand-built sequence gives the
//! values written out below.

use std::collections::BTreeMap;
use std::sync::Arc;

use spinext_core::{
    Color, Error, Fill, FillRule, Group, Path, PathCommand, PreparedFill, Rect, Segment,
    SurfaceSize, Transform,
};
use spinext_testkit::generate::{Sequence, Step, StepKind};
use spinext_testkit::multiapp::{
    Config, Granularity, Interaction, MultiApp, Phase, Recording, TextSource, WindowKind,
};
use spinext_testkit::scene::{self, FillId, FrameDesc, InstanceDesc, SceneDesc};
use spinext_testkit::workload::{
    FrameStats, InstanceKey, Tally, Workload, WorkloadError, analyze, format_table, keyed_damage,
};

/// A stand-in for preparation, enough to weight by segments: each fill's
/// control polygon (one segment per line, two per quadratic, three per
/// cubic) plus a closing segment per open subpath, in subpixels. Not R19
/// or R20.
fn prepare_control_polygon(fill: &Fill) -> Result<PreparedFill, Error> {
    let m = fill.transform;
    let sp = |p: spinext_core::Point| {
        let x = m.m00 * p.x + m.m01 * p.y;
        let y = m.m10 * p.x + m.m11 * p.y;
        ((32.0 * x).round() as i32, (32.0 * y).round() as i32)
    };
    // Each subpath as its list of control points, first to last.
    let mut subpaths: Vec<Vec<(i32, i32)>> = Vec::new();
    for cmd in &fill.path.commands {
        match *cmd {
            PathCommand::MoveTo(p) => subpaths.push(vec![sp(p)]),
            PathCommand::LineTo(p) => subpaths.last_mut().unwrap().push(sp(p)),
            PathCommand::QuadTo(c, p) => subpaths.last_mut().unwrap().extend([sp(c), sp(p)]),
            PathCommand::CubicTo(c1, c2, p) => {
                subpaths.last_mut().unwrap().extend([sp(c1), sp(c2), sp(p)]);
            }
            PathCommand::Close => {}
        }
    }
    let mut segments = Vec::new();
    for pts in subpaths {
        for w in pts.windows(2) {
            segments.push(Segment::new(w[0].0, w[0].1, w[1].0, w[1].1));
        }
        let (first, last) = (pts[0], pts[pts.len() - 1]);
        if first != last {
            segments.push(Segment::new(last.0, last.1, first.0, first.1));
        }
    }
    Ok(PreparedFill {
        segments,
        rule: fill.rule,
    })
}

fn app(granularity: Granularity) -> MultiApp {
    MultiApp::new(Config {
        size: SurfaceSize::new(640, 400),
        windows: 3,
        text_density: 1.0,
        text: TextSource::Synthetic,
        granularity,
        seed: 5,
    })
    .unwrap()
}

fn stats(rec: &Recording) -> Workload {
    analyze(&rec.sequence, &rec.keys, prepare_control_polygon).unwrap()
}

/// The frames after frame 0.
fn steps(w: &Workload) -> &[FrameStats] {
    &w.frames[1..]
}

const ZERO: Tally = Tally::new(0, 0);

#[track_caller]
fn assert_only_moves(st: &FrameStats) {
    assert_eq!(st.new_fill_content, ZERO, "{st:?}");
    assert_eq!(st.restyled, ZERO, "{st:?}");
    assert_eq!(st.new_fill_fractional, ZERO, "{st:?}");
}

#[test]
fn whole_pixel_scroll_moves_without_new_fills() {
    for g in Granularity::ALL {
        let mut a = app(g);
        let doc = a.window_of(WindowKind::Document).unwrap();
        let rec = a.interact(
            Interaction::Scroll {
                window: doc,
                pixels: 3,
            },
            4,
        );
        let w = stats(&rec);
        for st in steps(&w) {
            assert!(st.moved_whole.instances > 0, "{g:?}: {st:?}");
            assert_only_moves(st);
            assert_eq!(st.new_fills, 0, "{g:?}: {st:?}");
            assert_eq!(st.moved_at_window, ZERO, "{g:?}: scrolling is inside");
            assert_eq!(st.moved_inside, st.moved_whole);
            assert!(st.damaged_pixels > 0);
        }
    }
}

#[test]
fn eased_scroll_steps_vary() {
    let mut a = app(Granularity::Line);
    let list = a.window_of(WindowKind::List).unwrap();
    let rec = a.record(&[Phase::new(
        Interaction::ScrollEased {
            window: list,
            distance: 60,
        },
        6,
    )]);
    let w = stats(&rec);
    // Follow one row's separator, present in every frame, by its key.
    let frames: Vec<&SceneDesc> = rec.sequence.scenes().collect();
    let key = rec.keys[0].iter().copied().find(|k| {
        rec.keys.iter().all(|ks| ks.contains(k)) && {
            let i = rec.keys[0].iter().position(|x| x == k).unwrap();
            frames[0].frame.instances[i].group == list as u32 + 2
                && frames[0].frame.instances[i].dy > frames[0].frame.instances[0].dy
        }
    });
    let key = key.expect("an instance present throughout");
    let ys: Vec<i32> = frames
        .iter()
        .zip(&rec.keys)
        .map(|(s, ks)| s.frame.instances[ks.iter().position(|k| *k == key).unwrap()].dy)
        .collect();
    let deltas: Vec<i32> = ys.windows(2).map(|p| p[0] - p[1]).collect();
    assert_eq!(deltas.iter().sum::<i32>(), 60, "{deltas:?}");
    assert!(deltas.iter().any(|&d| d != deltas[0]), "{deltas:?}");
    for st in steps(&w) {
        assert_only_moves(st);
    }
}

#[test]
fn fractional_scroll_makes_new_fills() {
    let mut a = app(Granularity::Glyph);
    let list = a.window_of(WindowKind::List).unwrap();
    let rec = a.interact(
        Interaction::ScrollFractional {
            window: list,
            pixels: 1.25,
        },
        4,
    );
    let w = stats(&rec);
    for st in steps(&w) {
        assert!(st.new_fill_fractional.instances > 0, "{st:?}");
        assert!(st.new_fills > 0, "{st:?}");
        assert_eq!(st.new_fill_content, ZERO);
        assert_eq!(st.restyled, ZERO);
    }
}

#[test]
fn drag_moves_a_window() {
    let mut a = app(Granularity::Glyph);
    let form = a.window_of(WindowKind::Form).unwrap();
    let rec = a.interact(
        Interaction::Drag {
            window: form,
            dx: 8,
            dy: 0,
        },
        3,
    );
    let w = stats(&rec);
    for st in steps(&w) {
        assert!(st.moved_whole.instances > 20, "{st:?}");
        assert_only_moves(st);
        assert_eq!(st.moved_at_window, st.moved_whole);
        assert_eq!(st.moved_inside, ZERO);
        assert_eq!(st.moved_tiles[0], st.moved_whole);
        assert_eq!(st.moved_tiles[1], st.moved_whole);
        assert_eq!(st.moved_tiles[2], ZERO);
        assert_eq!(st.new_fills, 0);
    }
}

#[test]
fn cursor_blink_changes_one_instance() {
    let mut a = app(Granularity::Glyph);
    let rec = a.interact(Interaction::BlinkCursor, 3);
    let w = stats(&rec);
    for st in steps(&w) {
        assert_eq!(st.restyled.instances, 1, "{st:?}");
        assert_eq!(st.unchanged.instances, st.instances.instances - 1);
        assert_eq!(st.removed, ZERO);
        assert!(st.damaged_pixels > 0 && st.damaged_pixels < 200, "{st:?}");
    }
}

#[test]
fn idle_changes_nothing() {
    let mut a = app(Granularity::Paragraph);
    let rec = a.interact(Interaction::Idle, 3);
    for step in &rec.sequence.steps {
        assert!(step.scene.frame.damage.is_empty());
    }
    let w = stats(&rec);
    for st in steps(&w) {
        assert_eq!(st.unchanged, st.instances);
        assert_eq!(st.removed, ZERO);
        assert_eq!(st.damaged_pixels, 0);
        assert_eq!(st.in_damage, ZERO);
        assert_eq!(st.new_fills, 0);
    }
}

#[test]
fn typing_replaces_one_paragraph_fill() {
    let mut a = app(Granularity::Paragraph);
    let doc = a.window_of(WindowKind::Document).unwrap();
    let rec = a.interact(
        Interaction::Type {
            window: doc,
            chars: 1,
        },
        3,
    );
    let w = stats(&rec);
    for (i, st) in steps(&w).iter().enumerate() {
        assert_eq!(st.new_fill_content.instances, 1, "{st:?}");
        assert_eq!(st.new_fills, 1, "{st:?}");
        // The first step moves the focus, and the cursor with it, from
        // the form to the document.
        let moved_focus = u64::from(i == 0);
        assert_eq!(st.added.instances, moved_focus, "{st:?}");
        assert_eq!(st.removed.instances, moved_focus, "{st:?}");
        assert_eq!(st.restyled, ZERO);
    }
}

#[test]
fn typing_adds_glyph_instances() {
    let mut a = app(Granularity::Glyph);
    let form = a.window_of(WindowKind::Form).unwrap();
    let rec = a.interact(
        Interaction::Type {
            window: form,
            chars: 1,
        },
        3,
    );
    let w = stats(&rec);
    // The first step moves the focus (and cursor) from the document to
    // the form.
    for st in &steps(&w)[1..] {
        assert_eq!(st.added.instances, 1, "{st:?}");
        assert_eq!(st.new_fill_content, ZERO, "{st:?}");
        assert_eq!(st.moved_whole.instances, 1, "the cursor: {st:?}");
    }
}

#[test]
fn highlight_is_color_only() {
    for (kind, g) in [
        (WindowKind::List, Granularity::Glyph),
        (WindowKind::Form, Granularity::Line),
    ] {
        let mut a = app(g);
        let window = a.window_of(kind).unwrap();
        // Scroll the form's buttons into view first.
        let rec = a.record(&[
            Phase::new(
                Interaction::Scroll {
                    window,
                    pixels: 400,
                },
                1,
            ),
            Phase::new(Interaction::Highlight { window }, 3),
        ]);
        let w = stats(&rec);
        for (i, st) in steps(&w)[1..].iter().enumerate() {
            let expected = if i == 0 { 1 } else { 2 };
            assert_eq!(st.restyled.instances, expected, "{kind:?}: {st:?}");
            assert_eq!(st.unchanged.instances + expected, st.instances.instances);
            assert_eq!(st.new_fills, 0);
        }
    }
}

#[test]
fn fade_changes_group_opacity_only() {
    let mut a = app(Granularity::Line);
    let list = a.window_of(WindowKind::List).unwrap();
    let rec = a.interact(
        Interaction::Fade {
            window: list,
            to: 0,
        },
        5,
    );
    let w = stats(&rec);
    let opacities: Vec<u8> = rec
        .sequence
        .scenes()
        .map(|s| s.frame.groups[list + 1].opacity)
        .collect();
    assert_eq!(opacities, vec![255, 191, 128, 64, 0]);
    for st in steps(&w) {
        assert!(st.restyled.instances > 10, "{st:?}");
        assert_eq!(
            st.restyled.instances + st.unchanged.instances,
            st.instances.instances
        );
    }
}

#[test]
fn clock_changes_a_few_glyphs() {
    let mut a = app(Granularity::Glyph);
    let rec = a.interact(Interaction::Clock, 3);
    let w = stats(&rec);
    for st in steps(&w) {
        let changed = st.new_fill_content.instances + st.new_fill_fractional.instances;
        assert!((1..=4).contains(&changed), "{st:?}");
        assert_eq!(st.added, st.removed);
    }
}

// ------------------------------------------------------------ hand-built

fn rect_path(w: f64, h: f64, x: f64) -> Path {
    let mut p = Path::new();
    p.move_to(x, 0.0)
        .line_to(x + w, 0.0)
        .line_to(x + w, h)
        .line_to(x, h)
        .close();
    p
}

fn fill(path: Path) -> Fill {
    Fill {
        path,
        rule: FillRule::NonZero,
        transform: Transform::IDENTITY,
    }
}

const SIZE: SurfaceSize = SurfaceSize::new(32, 16);

fn inst(fill: u32, dx: i32, dy: i32, color: Color, group: u32) -> InstanceDesc {
    InstanceDesc {
        fill: FillId(fill),
        dx,
        dy,
        color,
        opacity: 255,
        clip: Rect::of_surface(SIZE),
        group,
    }
}

/// Fills: A a 4×4 square (4 segments), B a triangle (3), C the square
/// moved half a pixel right (4), D a 2×2 square (4).
///
/// - Frame 0: k1 = A at (0, 0) and k2 = A at (8, 0) in group 1; k3 = B at
///   (16, 0); k4 = D at (20, 8).
/// - Frame 1: group 1 moves by (4, 0); k3 turns red.
/// - Frame 2: k1 becomes C (a fractional move); k2 is removed; k5 = D at
///   (0, 8) is added.
fn hand_built() -> (Sequence, Vec<Vec<InstanceKey>>) {
    let mut tri = Path::new();
    tri.move_to(0.0, 0.0)
        .line_to(4.0, 0.0)
        .line_to(0.0, 4.0)
        .close();
    let all = BTreeMap::from([
        (FillId(0), fill(rect_path(4.0, 4.0, 0.0))),
        (FillId(1), fill(tri)),
        (FillId(2), fill(rect_path(4.0, 4.0, 0.5))),
        (FillId(3), fill(rect_path(2.0, 2.0, 0.0))),
    ]);
    let scene = |instances: Vec<InstanceDesc>, damage: Vec<Rect>| {
        let mut frame = FrameDesc::new(SIZE, Color::TRANSPARENT);
        frame.groups = vec![Group {
            parent: 0,
            opacity: 255,
            clip: None,
        }];
        frame.instances = instances;
        frame.damage = damage;
        let used = frame.used_fills();
        let fills = all
            .iter()
            .filter(|(id, _)| used.contains(id))
            .map(|(id, f)| (*id, Arc::new(f.clone())))
            .collect();
        SceneDesc { fills, frame }
    };
    let (white, red) = (Color::WHITE, Color::new(255, 0, 0, 255));
    let f0 = scene(
        vec![
            inst(0, 0, 0, white, 1),
            inst(0, 8, 0, white, 1),
            inst(1, 16, 0, white, 0),
            inst(3, 20, 8, white, 0),
        ],
        vec![Rect::of_surface(SIZE)],
    );
    let d1 = vec![Rect::new(0, 0, 10, 6), Rect::new(8, 2, 20, 6)];
    let f1 = scene(
        vec![
            inst(0, 4, 0, white, 1),
            inst(0, 12, 0, white, 1),
            inst(1, 16, 0, red, 0),
            inst(3, 20, 8, white, 0),
        ],
        d1,
    );
    let d2 = vec![Rect::new(-10, -10, 4, 4)];
    let f2 = scene(
        vec![
            inst(2, 4, 0, white, 1),
            inst(1, 16, 0, red, 0),
            inst(3, 20, 8, white, 0),
            inst(3, 0, 8, white, 0),
        ],
        d2,
    );
    let k = InstanceKey;
    let keys = vec![
        vec![k(1), k(2), k(3), k(4)],
        vec![k(1), k(2), k(3), k(4)],
        vec![k(1), k(3), k(4), k(5)],
    ];
    let seq = Sequence {
        initial: f0,
        steps: vec![
            Step {
                kind: StepKind::MoveWhole,
                scene: f1,
            },
            Step {
                kind: StepKind::MoveFraction,
                scene: f2,
            },
        ],
    };
    (seq, keys)
}

#[test]
fn hand_built_sequence_matches_written_values() {
    let (seq, keys) = hand_built();
    let w = analyze(&seq, &keys, prepare_control_polygon).unwrap();
    let t = Tally::new;
    let tiles = |a, b, c| [a, b, c];

    let frame0 = FrameStats {
        instances: t(4, 15),
        added: t(4, 15),
        fills_in_use: 3,
        segments_in_use: 11,
        new_fills: 3,
        new_fill_segments: 11,
        damaged_pixels: 512,
        surface_pixels: 512,
        in_damage: t(4, 15),
        ..FrameStats::default()
    };
    // Bounds (fill box grown by a pixel): k1 (3, 0)-(9, 5), k2 (11, 0)-(17,
    // 5), k3 (15, 0)-(21, 5) meet the damage; k4 (19, 7)-(23, 11) does not.
    // Damage union: 60 + 48 - 8 = 100 pixels.
    let frame1 = FrameStats {
        instances: t(4, 15),
        unchanged: t(1, 4),
        moved_whole: t(2, 8),
        moved_tiles: tiles(t(2, 8), t(0, 0), t(0, 0)),
        restyled: t(1, 3),
        moved_at_window: t(2, 8),
        fills_in_use: 3,
        segments_in_use: 11,
        damaged_pixels: 100,
        surface_pixels: 512,
        in_damage: t(3, 11),
        ..FrameStats::default()
    };
    // k1 alone in group 1 moved half a pixel: the whole group moved. The
    // damage clips to (0, 0)-(4, 4), 16 pixels, which only k1 meets.
    let frame2 = FrameStats {
        instances: t(4, 15),
        unchanged: t(2, 7),
        new_fill_fractional: t(1, 4),
        added: t(1, 4),
        removed: t(1, 4),
        moved_at_window: t(1, 4),
        fills_in_use: 3,
        segments_in_use: 11,
        new_fills: 1,
        new_fill_segments: 4,
        damaged_pixels: 16,
        surface_pixels: 512,
        in_damage: t(1, 4),
        ..FrameStats::default()
    };
    assert_eq!(w.frames, vec![frame0, frame1, frame2]);
    let total = FrameStats {
        instances: t(8, 30),
        unchanged: t(3, 11),
        moved_whole: t(2, 8),
        moved_tiles: tiles(t(2, 8), t(0, 0), t(0, 0)),
        new_fill_fractional: t(1, 4),
        restyled: t(1, 3),
        added: t(1, 4),
        removed: t(1, 4),
        moved_at_window: t(3, 12),
        fills_in_use: 6,
        segments_in_use: 22,
        new_fills: 1,
        new_fill_segments: 4,
        damaged_pixels: 116,
        surface_pixels: 1024,
        in_damage: t(4, 15),
        ..FrameStats::default()
    };
    assert_eq!(w.steps_total, total);
    assert_eq!(w.frames[1].damage_fraction(), 100.0 / 512.0);

    let table = format_table(&w);
    assert!(table.contains("weighted by instances"), "{table}");
    assert!(table.contains("weighted by segments"), "{table}");
    assert!(
        table.lines().any(|l| l.trim_start().starts_with("steps")),
        "{table}"
    );
}

#[test]
fn mismatched_keys_are_reported() {
    let (seq, mut keys) = hand_built();
    keys[1].pop();
    assert_eq!(
        analyze(&seq, &keys, prepare_control_polygon),
        Err(WorkloadError::KeyCount {
            frame: 1,
            expected: 4,
            got: 3
        })
    );
    let (seq, mut keys) = hand_built();
    keys.pop();
    let e = analyze(&seq, &keys, prepare_control_polygon).unwrap_err();
    assert_eq!(
        e,
        WorkloadError::FrameCount {
            expected: 3,
            got: 2
        }
    );
    assert_eq!(e.to_string(), "3 frames but 2 key lists");
    let (seq, mut keys) = hand_built();
    keys[2][1] = InstanceKey(1);
    assert_eq!(
        analyze(&seq, &keys, prepare_control_polygon),
        Err(WorkloadError::DuplicateKey {
            frame: 2,
            key: InstanceKey(1)
        })
    );
}

// ---------------------------------------------------------- keyed damage

/// A scene of two root-level groups of opacity 255 holding `instances`.
fn two_group_scene(instances: Vec<InstanceDesc>) -> SceneDesc {
    let mut frame = FrameDesc::new(SIZE, Color::TRANSPARENT);
    frame.groups = vec![
        Group {
            parent: 0,
            opacity: 255,
            clip: None,
        };
        2
    ];
    frame.instances = instances;
    let fills = frame
        .used_fills()
        .into_iter()
        .map(|id| (id, Arc::new(fill(rect_path(4.0, 4.0, 0.0)))))
        .collect();
    SceneDesc { fills, frame }
}

#[test]
fn keyed_damage_covers_a_move_to_another_group() {
    let white = Color::WHITE;
    // The same group structure; key 1 moves from group 1 to group 2,
    // keeping its place in z-order.
    let before = two_group_scene(vec![inst(0, 2, 2, white, 1), inst(0, 20, 2, white, 2)]);
    let after = two_group_scene(vec![inst(0, 2, 2, white, 2), inst(0, 20, 2, white, 2)]);
    let (kb, ka) = (
        [InstanceKey(1), InstanceKey(2)],
        [InstanceKey(1), InstanceKey(2)],
    );
    let damage = keyed_damage(&before, &kb, &after, &ka);
    let b = scene::instance_bounds(&after.fills[&FillId(0)], &after.frame.instances[0]);
    assert!(!b.is_empty());
    assert!(
        (b.y0..b.y1).all(|y| (b.x0..b.x1).all(|x| damage.iter().any(|d| d.contains(x, y)))),
        "{damage:?} misses {b:?}"
    );
    // Key 2 did not change, and its bounds are disjoint from key 1's.
    let b2 = scene::instance_bounds(&after.fills[&FillId(0)], &after.frame.instances[1]);
    assert!(damage.iter().all(|d| scene::intersect(*d, b2).is_empty()));

    // A change of group structure damages every instance in a group.
    let mut nested = after.clone();
    nested.frame.groups[1].parent = 1;
    let damage = keyed_damage(&after, &ka, &nested, &ka);
    assert!(damage.iter().any(|d| !scene::intersect(*d, b2).is_empty()));
}

#[test]
fn keyed_damage_covers_an_instance_whose_group_numbers_were_reused() {
    let white = Color::WHITE;
    // Key 1 stays in group 1, whose chain is [(1, 255)] in both frames,
    // but group 2 moves under group 1, so the structure changed and the
    // group numbers cannot be compared.
    let before = two_group_scene(vec![inst(0, 2, 2, white, 1), inst(0, 20, 2, white, 2)]);
    let mut after = before.clone();
    after.frame.groups[1].parent = 1;
    let keys = [InstanceKey(1), InstanceKey(2)];
    let damage = keyed_damage(&before, &keys, &after, &keys);
    let b1 = scene::instance_bounds(&after.fills[&FillId(0)], &after.frame.instances[0]);
    assert!(!b1.is_empty());
    assert!(
        (b1.y0..b1.y1).all(|y| (b1.x0..b1.x1).all(|x| damage.iter().any(|d| d.contains(x, y)))),
        "{damage:?} misses {b1:?}"
    );
}

#[test]
fn a_change_of_group_alone_is_restyled() {
    let white = Color::WHITE;
    // Groups 1 and 2 have the same opacity; key 1 moves from one to the
    // other and nothing else changes.
    let before = two_group_scene(vec![inst(0, 2, 2, white, 1), inst(0, 20, 2, white, 2)]);
    let after = two_group_scene(vec![inst(0, 2, 2, white, 2), inst(0, 20, 2, white, 2)]);
    let seq = Sequence {
        initial: before,
        steps: vec![Step {
            kind: StepKind::Reorder,
            scene: after,
        }],
    };
    let keys = vec![vec![InstanceKey(1), InstanceKey(2)]; 2];
    let w = analyze(&seq, &keys, prepare_control_polygon).unwrap();
    let st = &w.frames[1];
    assert_eq!(st.restyled, Tally::new(1, 4), "{st:?}");
    assert_eq!(st.unchanged, Tally::new(1, 4), "{st:?}");
}

#[test]
#[should_panic(expected = "changed z-order")]
fn keyed_damage_refuses_a_z_order_swap() {
    let white = Color::WHITE;
    let before = two_group_scene(vec![inst(0, 2, 2, white, 0), inst(0, 4, 2, white, 0)]);
    let after = two_group_scene(vec![inst(0, 4, 2, white, 0), inst(0, 2, 2, white, 0)]);
    let _ = keyed_damage(
        &before,
        &[InstanceKey(1), InstanceKey(2)],
        &after,
        &[InstanceKey(2), InstanceKey(1)],
    );
}

// ----------------------------------------------------------- group clips

/// Fills of [`clip_steps`]: 0, the 4×4 square of the instances; 1, a 6×6
/// square; 2, an 8×4 rectangle. 1 and 2 are named only by group clips.
fn clip_fills() -> BTreeMap<FillId, Arc<Fill>> {
    BTreeMap::from([
        (FillId(0), Arc::new(fill(rect_path(4.0, 4.0, 0.0)))),
        (FillId(1), Arc::new(fill(rect_path(6.0, 6.0, 0.0)))),
        (FillId(2), Arc::new(fill(rect_path(8.0, 4.0, 0.0)))),
    ])
}

/// [`two_group_scene`] with key 1 = fill 0 at (2, 2) in group 1, key 2 =
/// fill 0 at (20, 2) in group 2, and group 1's clip `clip` (fill, dx,
/// dy). The scene holds the fills it uses.
fn clip_scene(clip: Option<(u32, i32, i32)>) -> SceneDesc {
    let white = Color::WHITE;
    let mut s = two_group_scene(vec![inst(0, 2, 2, white, 1), inst(0, 20, 2, white, 2)]);
    s.frame.groups[0].clip = clip.map(|(f, dx, dy)| scene::clip_of(FillId(f), dx, dy));
    let all = clip_fills();
    s.fills = s
        .frame
        .used_fills()
        .into_iter()
        .map(|id| (id, Arc::clone(&all[&id])))
        .collect();
    s
}

/// Group 1's clip over five frames: none; added (fill 1 at (1, 1));
/// moved (fill 1 at (3, 2)); replaced (fill 2 at (3, 2)); removed.
fn clip_steps() -> Vec<SceneDesc> {
    [
        None,
        Some((1, 1, 1)),
        Some((1, 3, 2)),
        Some((2, 3, 2)),
        None,
    ]
    .map(clip_scene)
    .to_vec()
}

const CLIP_KEYS: [InstanceKey; 2] = [InstanceKey(1), InstanceKey(2)];

#[test]
fn keyed_damage_of_a_clip_added_moved_replaced_and_removed() {
    let scenes = clip_steps();
    let damage: Vec<Vec<Rect>> = scenes
        .windows(2)
        .map(|w| keyed_damage(&w[0], &CLIP_KEYS, &w[1], &CLIP_KEYS))
        .collect();
    // Bounds by hand (`fill_bounds` pads the points' box by one pixel):
    // key 1's instance, the 4×4 square at (2, 2), is [1, 7) × [1, 7);
    // fill 1 at (1, 1) is [0, 8) × [0, 8), at (3, 2) [2, 10) × [1, 9);
    // fill 2 at (3, 2) is [2, 12) × [1, 7). Each step damages the clip's
    // bounds in the frames that have a clip, then key 1's bounds, whose
    // chain changed, once (before and after are equal). Key 2, in group
    // 2, is never damaged.
    let inst1 = Rect::new(1, 1, 7, 7);
    assert_eq!(
        damage,
        [
            vec![Rect::new(0, 0, 8, 8), inst1],
            vec![Rect::new(0, 0, 8, 8), Rect::new(2, 1, 10, 9), inst1],
            vec![Rect::new(2, 1, 10, 9), Rect::new(2, 1, 12, 7), inst1],
            vec![Rect::new(2, 1, 12, 7), inst1],
        ]
    );
}

#[test]
fn analyze_counts_clip_fills_and_clip_damage() {
    let scenes = clip_steps();
    let mut steps = Vec::new();
    for w in scenes.windows(2) {
        let mut after = w[1].clone();
        after.frame.damage = keyed_damage(&w[0], &CLIP_KEYS, &w[1], &CLIP_KEYS);
        steps.push(Step {
            kind: StepKind::ClipMove,
            scene: after,
        });
    }
    let seq = Sequence {
        initial: scenes[0].clone(),
        steps,
    };
    let keys = vec![CLIP_KEYS.to_vec(); 5];
    let w = analyze(&seq, &keys, prepare_control_polygon).unwrap();
    // Every fill is a 4-segment rectangle. Fill 1 is new when the clip
    // is added, nothing is new when it moves, fill 2 is new when it is
    // replaced, and nothing when it is removed.
    let new: Vec<(u64, u64)> = w
        .frames
        .iter()
        .map(|f| (f.new_fills, f.new_fill_segments))
        .collect();
    assert_eq!(new, [(1, 4), (1, 4), (0, 0), (1, 4), (0, 0)]);
    let in_use: Vec<u64> = w.frames.iter().map(|f| f.fills_in_use).collect();
    assert_eq!(in_use, [1, 2, 2, 2, 1]);
    // Damaged pixels, the union of each step's rectangles above: 64;
    // 64 + 64 − 42 (the overlap [2, 8) × [1, 8)) = 86; 64 + 60 − 48 = 76
    // plus key 1's column x = 1, 6 pixels, = 82; 60 + 36 − 30 = 66.
    let pixels: Vec<u64> = w.frames.iter().map(|f| f.damaged_pixels).collect();
    assert_eq!(pixels, [32 * 16, 64, 86, 82, 66]);
    // Key 1's group clip changed in every step: restyled; key 2 is not.
    for (k, st) in w.frames.iter().enumerate().skip(1) {
        assert_eq!(st.restyled, Tally::new(1, 4), "frame {k}");
        assert_eq!(st.unchanged, Tally::new(1, 4), "frame {k}");
        assert_eq!(st.in_damage, Tally::new(1, 4), "frame {k}");
    }

    // A clip naming a fill the scene lacks is reported.
    let mut missing = seq.clone();
    missing.steps[1].scene.fills.remove(&FillId(1));
    assert_eq!(
        analyze(&missing, &keys, prepare_control_polygon),
        Err(WorkloadError::MissingFill {
            frame: 2,
            fill: FillId(1)
        })
    );
}

#[test]
fn clips_change_nothing_without_a_clip_change() {
    // The same clip in both frames: only key 1's move is damaged, and no
    // clip bounds.
    let before = clip_scene(Some((1, 1, 1)));
    let mut after = before.clone();
    after.frame.instances[0].dx += 1;
    let damage = keyed_damage(&before, &CLIP_KEYS, &after, &CLIP_KEYS);
    assert_eq!(damage, [Rect::new(1, 1, 7, 7), Rect::new(2, 1, 8, 7)]);
}
