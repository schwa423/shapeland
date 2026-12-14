// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The seeded generators and the corpus conversion.

use std::collections::{BTreeMap, BTreeSet};

use spinext_core::{
    Color, Fill, PathCommand, RasterId, Rect, SurfaceSize, limits, validate_frame, validate_path,
};
use spinext_testkit::conformance::Rng;
use spinext_testkit::corpus::{self, CorpusScene};
use spinext_testkit::generate::{self, FillKind, Placement, StepKind};
use spinext_testkit::scene::{self, FillId, InstanceDesc, SceneDesc};

const SIZE: SurfaceSize = SurfaceSize::new(37, 29);

/// Every fill id maps to the raster of the same number.
fn identity_map(scene: &SceneDesc) -> BTreeMap<FillId, RasterId> {
    scene.fills.keys().map(|&id| (id, RasterId(id.0))).collect()
}

/// The scene is valid once every fill has a raster, every fill is within
/// R7's limits and the grammar of R9, and every fill is used.
#[track_caller]
fn assert_valid(scene: &SceneDesc, what: &str) {
    let frame = scene
        .to_frame(&identity_map(scene))
        .unwrap_or_else(|id| panic!("{what}: {id} missing"));
    assert_eq!(validate_frame(&frame, |_| true), Ok(()), "{what}");
    assert_eq!(
        scene.frame.used_fills(),
        scene.fills.keys().copied().collect()
    );
    for (id, fill) in &scene.fills {
        assert_fill_in_limits(fill, &format!("{what}, {id}"));
    }
}

#[track_caller]
fn assert_fill_in_limits(fill: &Fill, what: &str) {
    assert_eq!(validate_path(&fill.path), Ok(()), "{what}");
    let m = fill.transform;
    assert!(
        [m.m00, m.m01, m.m10, m.m11].iter().all(|v| v.is_finite()),
        "{what}"
    );
    for (x, y) in scene::transformed_points(fill) {
        assert!(
            (32.0 * x).abs() <= limits::MAX_CONTROL_POINT_SUBPIXELS
                && (32.0 * y).abs() <= limits::MAX_CONTROL_POINT_SUBPIXELS,
            "{what}: ({x}, {y})"
        );
    }
}

#[test]
fn fills_are_seeded() {
    assert_eq!(generate::fills(7, SIZE, 40), generate::fills(7, SIZE, 40));
    assert_ne!(generate::fills(7, SIZE, 40), generate::fills(8, SIZE, 40));
}

#[test]
fn fills_are_varied_and_within_limits() {
    let mut rng = Rng::new(99);
    let (mut quads, mut cubics, mut multi, mut empty, mut tiny, mut huge, mut off) =
        (0, 0, 0, 0, 0, 0, 0);
    let mut singular = 0;
    let surface = Rect::of_surface(SIZE);
    for kind in FillKind::ALL {
        for n in 0..300 {
            let fill = generate::fill_of_kind(&mut rng, kind, SIZE);
            assert_fill_in_limits(&fill, &format!("{kind:?} {n}"));
            let cmds = &fill.path.commands;
            quads += usize::from(cmds.iter().any(|c| matches!(c, PathCommand::QuadTo(..))));
            cubics += usize::from(cmds.iter().any(|c| matches!(c, PathCommand::CubicTo(..))));
            let moves = cmds
                .iter()
                .filter(|c| matches!(c, PathCommand::MoveTo(_)))
                .count();
            multi += usize::from(moves > 1);
            empty += usize::from(cmds.is_empty());
            let m = fill.transform;
            singular += usize::from(m.m00 * m.m11 - m.m01 * m.m10 == 0.0);
            if let Some(b) = scene::fill_bounds(&fill) {
                let (w, h) = (b.x1 - b.x0, b.y1 - b.y0);
                tiny += usize::from(kind == FillKind::Tiny && w <= 3 && h <= 3);
                huge += usize::from(w > 10 * SIZE.width as i32 || h > 10 * SIZE.height as i32);
                off += usize::from(scene::intersect(b, surface).is_empty());
            }
        }
    }
    for (what, n) in [
        ("quadratic", quads),
        ("cubic", cubics),
        ("several subpaths", multi),
        ("empty", empty),
        ("tiny", tiny),
        ("huge", huge),
        ("wholly off-surface", off),
        ("singular transform", singular),
    ] {
        assert!(n >= 5, "only {n} {what} fills");
    }
}

/// Every wholly-off fill's bounds miss the surface, whatever its kind,
/// transform and size, and it stays within R7's limits.
#[test]
fn wholly_off_fills_miss_the_surface() {
    let mut rng = Rng::new(5);
    for size in [SIZE, SurfaceSize::new(1024, 1024), SurfaceSize::new(1, 300)] {
        let surface = Rect::of_surface(size);
        for kind in FillKind::ALL {
            for n in 0..400 {
                let fill =
                    generate::fill_with_placement(&mut rng, kind, Placement::WhollyOff, size);
                let what = format!("{size:?} {kind:?} {n}");
                assert_fill_in_limits(&fill, &what);
                if let Some(b) = scene::fill_bounds(&fill) {
                    assert!(scene::intersect(b, surface).is_empty(), "{what}: {b:?}");
                }
            }
        }
    }
}

#[test]
fn scenes_are_seeded_and_valid() {
    assert_eq!(generate::scene(5, SIZE), generate::scene(5, SIZE));
    assert_ne!(generate::scene(5, SIZE), generate::scene(6, SIZE));
    let (mut deep, mut shared, mut zero_opacity, mut empty_clip) = (0, 0, 0, 0);
    for seed in 0..400 {
        let s = generate::scene(seed, SIZE);
        assert_valid(&s, &format!("scene {seed}"));
        let depth = (1..=s.frame.groups.len() as u32)
            .map(|g| s.frame.chain(g).len())
            .max()
            .unwrap_or(0);
        deep += usize::from(depth > 8);
        shared += usize::from(s.frame.used_fills().len() < s.frame.instances.len());
        zero_opacity += usize::from(s.frame.instances.iter().any(|i| i.opacity == 0));
        empty_clip += usize::from(s.frame.instances.iter().any(|i| i.clip.is_empty()));
    }
    for (what, n) in [
        ("deep groups", deep),
        ("shared fills", shared),
        ("opacity 0", zero_opacity),
        ("empty clips", empty_clip),
    ] {
        assert!(n >= 10, "only {n} scenes with {what}");
    }
}

#[test]
fn sequences_are_seeded_and_valid_at_every_step() {
    assert_eq!(
        generate::sequence(3, SIZE, 30),
        generate::sequence(3, SIZE, 30)
    );
    assert_ne!(
        generate::sequence(3, SIZE, 30),
        generate::sequence(4, SIZE, 30)
    );
    let mut kinds = BTreeSet::new();
    for seed in 0..60 {
        let seq = generate::sequence(seed, SIZE, 40);
        assert_eq!(seq.frame_count(), 41);
        assert_eq!(seq.initial.frame.damage, vec![Rect::of_surface(SIZE)]);
        // A fill id names the same content wherever it appears.
        let mut content: BTreeMap<FillId, &Fill> = BTreeMap::new();
        for (k, s) in seq.scenes().enumerate() {
            assert_valid(s, &format!("sequence {seed} frame {k}"));
            for (id, fill) in &s.fills {
                assert_eq!(
                    **content.entry(*id).or_insert(fill),
                    **fill,
                    "sequence {seed} frame {k}: {id} changed"
                );
            }
        }
        for (k, step) in seq.steps.iter().enumerate() {
            kinds.insert(step.kind);
            let damage = &step.scene.frame.damage;
            assert!(damage.len() <= limits::MAX_DAMAGE_RECTS);
            for r in damage {
                assert!(!r.is_empty(), "sequence {seed} step {k}: empty damage");
                assert_eq!(scene::intersect(*r, Rect::of_surface(SIZE)), *r);
            }
            if step.kind == StepKind::Nothing {
                assert!(damage.is_empty());
                let before = if k == 0 {
                    &seq.initial
                } else {
                    &seq.steps[k - 1].scene
                };
                assert_eq!(before.frame.instances, step.scene.frame.instances);
                assert_eq!(before.frame.groups, step.scene.frame.groups);
            }
        }
    }
    assert_eq!(kinds, StepKind::UNCLIPPED.into_iter().collect());
}

/// A `MoveFraction` step moves a fill by whole subpixels in y and, in
/// some steps, by a part of a subpixel in x: measured on the first
/// transformed point of the instance whose fill changed.
#[test]
fn move_fraction_moves_on_and_off_the_subpixel_grid() {
    let sub = f64::from(limits::SUBPIXELS_PER_PIXEL);
    // The distance, in pixels, from `d` to the nearest multiple of a
    // subpixel.
    let off_grid = |d: f64| (d * sub - (d * sub).round()).abs() / sub;
    let (mut moves, mut off_x, mut moved_y) = (0, 0, 0);
    for seed in 0..20 {
        let seq = generate::sequence(seed, SIZE, 40);
        let mut before = &seq.initial;
        for (n, step) in seq.steps.iter().enumerate() {
            let after = &step.scene;
            if step.kind == StepKind::MoveFraction {
                let (a, b) = (&before.frame.instances, &after.frame.instances);
                let k = (0..a.len())
                    .find(|&k| a[k].fill != b[k].fill)
                    .expect("a fill changed");
                let old = scene::transformed_points(&before.fills[&a[k].fill]);
                let new = scene::transformed_points(&after.fills[&b[k].fill]);
                if let (Some(p), Some(q)) = (old.first(), new.first()) {
                    let (dx, dy) = (q.0 - p.0, q.1 - p.1);
                    moves += 1;
                    assert!(off_grid(dy) < 1e-6, "seed {seed} step {n}: dy {dy}");
                    if dy.abs() >= 1.0 / sub - 1e-6 {
                        moved_y += 1;
                    }
                    if off_grid(dx) >= 1e-6 {
                        off_x += 1;
                    }
                }
            }
            before = after;
        }
    }
    assert!(moves >= 10, "only {moves} moves");
    assert!(off_x > 0, "no move off the grid in x among {moves}");
    assert!(
        moved_y > 0,
        "no move of a subpixel or more in y among {moves}"
    );
}

/// Damage covers the before and after bounds of every instance that
/// differs between two consecutive scenes, matched by position and fill
/// where z-order is unchanged, and of every member of a group whose
/// opacity changed.
#[test]
fn step_damage_covers_changed_instances() {
    let covered = |damage: &[Rect], r: Rect| {
        let r = scene::intersect(r, Rect::of_surface(SIZE));
        r.is_empty()
            || (r.y0..r.y1).all(|y| (r.x0..r.x1).all(|x| damage.iter().any(|d| d.contains(x, y))))
    };
    let mut group_changes = 0;
    for seed in 0..40 {
        let seq = generate::sequence(seed, SIZE, 30);
        let mut before = &seq.initial;
        for (n, step) in seq.steps.iter().enumerate() {
            let after = &step.scene;
            let (a, b) = (&before.frame.instances, &after.frame.instances);
            if a.len() == b.len() && step.kind != StepKind::Reorder {
                for k in 0..a.len() {
                    if a[k] != b[k] || before.fills[&a[k].fill] != after.fills[&b[k].fill] {
                        for (when, scene) in [("before", before), ("after", after)] {
                            assert!(
                                covered(&step.scene.frame.damage, scene.instance_bounds(k)),
                                "seed {seed} step {n} ({}): instance {k} {when}",
                                step.kind
                            );
                        }
                    }
                }
            }
            let (ga, gb) = (&before.frame.groups, &after.frame.groups);
            if ga.len() == gb.len() && a == b {
                for g in 1..=ga.len() as u32 {
                    let i = g as usize - 1;
                    if ga[i].opacity == gb[i].opacity {
                        continue;
                    }
                    group_changes += 1;
                    for (k, inst) in b.iter().enumerate() {
                        if after.frame.chain(inst.group).contains(&g) {
                            assert!(
                                covered(&step.scene.frame.damage, after.instance_bounds(k)),
                                "seed {seed} step {n} ({}): instance {k} in group {g}",
                                step.kind
                            );
                        }
                    }
                }
            }
            before = after;
        }
    }
    assert!(group_changes > 0, "no step changed a group's opacity");
}

// ------------------------------------------------------- corpus conversion

const SVG_NS: &str = r#"xmlns="http://www.w3.org/2000/svg""#;

fn convert(body: &str) -> SceneDesc {
    let scene = corpus::load_svg_str(
        &format!(r#"<svg {SVG_NS} width="20" height="10">{body}</svg>"#),
        None,
    )
    .unwrap();
    scene::from_corpus(&scene)
}

#[test]
fn corpus_premultiplies_colors() {
    let mut scene = CorpusScene {
        width: 4,
        height: 3,
        root: corpus::SvgGroup {
            opacity: 1.0,
            clips: Vec::new(),
            children: Vec::new(),
        },
    };
    let mut path = kurbo::BezPath::new();
    path.move_to((0.0, 0.0));
    path.line_to((2.0, 0.0));
    path.line_to((2.0, 2.0));
    path.close_path();
    for color in [[200, 100, 50, 128], [255, 255, 255, 255], [9, 0, 255, 0]] {
        scene
            .root
            .children
            .push(corpus::Item::Fill(corpus::SvgFill {
                path: path.clone(),
                rule: corpus::FillRule::EvenOdd,
                color,
                opacity: 1.0,
            }));
    }
    let desc = scene::from_corpus(&scene);
    let colors: Vec<Color> = desc.frame.instances.iter().map(|i| i.color).collect();
    // div255(200·128) = div255(25600) = 100 (100.39); 12800 → 50 (50.20);
    // 6400 → 25 (25.10).
    assert_eq!(
        colors,
        vec![
            Color::new(100, 50, 25, 128),
            Color::WHITE,
            Color::TRANSPARENT
        ]
    );
    let fill = &desc.fills[&FillId(0)];
    assert_eq!(fill.rule, spinext_core::FillRule::EvenOdd);
    assert_eq!(fill.transform, spinext_core::Transform::IDENTITY);
    assert_eq!(desc.frame.size, SurfaceSize::new(4, 3));
    assert_eq!(desc.frame.background, Color::TRANSPARENT);
    assert_eq!(desc.frame.damage, vec![Rect::new(0, 0, 4, 3)]);
}

#[test]
fn corpus_opacity_rounds_to_nearest() {
    let desc = convert(
        r##"<rect width="4" height="4" fill="#ff8000" fill-opacity="0.5"/>
           <rect width="4" height="4" fill="#ff8000" fill-opacity="0.25"/>
           <rect width="4" height="4" fill="#ff8000" fill-opacity="0.1"/>
           <rect width="4" height="4" fill="#ff8000"/>"##,
    );
    let opacities: Vec<u8> = desc.frame.instances.iter().map(|i| i.opacity).collect();
    // 127.5 → 128; 63.75 → 64; 25.5 (0.1 as f32 is slightly above) → 26.
    assert_eq!(opacities, vec![128, 64, 26, 255]);
    let i: &InstanceDesc = &desc.frame.instances[0];
    assert_eq!(i.color, Color::new(255, 128, 0, 255));
    assert_eq!((i.dx, i.dy, i.group), (0, 0, 0));
    assert_eq!(i.clip, Rect::new(0, 0, 20, 10));
}

#[test]
fn corpus_groups_keep_nesting() {
    let desc = convert(
        r#"<rect width="1" height="1"/>
           <g opacity="0.5">
             <g opacity="0.25"><rect width="1" height="1"/></g>
             <rect x="2" width="1" height="1"/>
           </g>
           <rect x="5" width="1" height="1"/>"#,
    );
    let groups: Vec<(u32, u8)> = desc
        .frame
        .groups
        .iter()
        .map(|g| (g.parent, g.opacity))
        .collect();
    assert_eq!(groups, vec![(0, 128), (1, 64)]);
    let placed: Vec<(FillId, u32)> = desc
        .frame
        .instances
        .iter()
        .map(|i| (i.fill, i.group))
        .collect();
    assert_eq!(
        placed,
        vec![
            (FillId(0), 0),
            (FillId(1), 2),
            (FillId(2), 1),
            (FillId(3), 0)
        ]
    );
    let frame = desc.to_frame(&identity_map(&desc)).unwrap();
    assert_eq!(validate_frame(&frame, |_| true), Ok(()));
}

fn convert_clipped(body: &str) -> SceneDesc {
    let scene = corpus::load_svg_str_with(
        &format!(r#"<svg {SVG_NS} width="20" height="10">{body}</svg>"#),
        None,
        corpus::ClipPaths::Map,
    )
    .unwrap();
    scene::from_corpus(&scene)
}

#[test]
fn corpus_clips_become_group_clips() {
    let desc = convert_clipped(
        r#"<clipPath id="inner"><rect x="2" y="2" width="6" height="6"/></clipPath>
           <clipPath id="outer" clip-path="url(#inner)">
             <rect width="5" height="5" clip-rule="evenodd"/>
           </clipPath>
           <rect width="1" height="1"/>
           <g opacity="0.5" clip-path="url(#outer)">
             <rect width="20" height="10"/>
           </g>
           <rect x="3" width="1" height="1"/>"#,
    );
    // Group 1 is the clipped group, with its opacity and the outer clip;
    // group 2, inside it, has opacity 255 and the inner clip.
    let groups: Vec<(u32, u8, Option<FillId>)> = desc
        .frame
        .groups
        .iter()
        .map(|g| (g.parent, g.opacity, scene::clip_fill(g)))
        .collect();
    assert_eq!(
        groups,
        vec![(0, 128, Some(FillId(1))), (1, 255, Some(FillId(2)))]
    );
    for g in &desc.frame.groups {
        let clip = g.clip.expect("a clip");
        assert_eq!((clip.dx, clip.dy), (0, 0));
    }
    let placed: Vec<(FillId, u32)> = desc
        .frame
        .instances
        .iter()
        .map(|i| (i.fill, i.group))
        .collect();
    assert_eq!(placed, vec![(FillId(0), 0), (FillId(3), 2), (FillId(4), 0)]);
    assert_eq!(desc.fills[&FillId(1)].rule, spinext_core::FillRule::EvenOdd);
    assert_eq!(desc.fills[&FillId(2)].rule, spinext_core::FillRule::NonZero);
    for id in [FillId(1), FillId(2)] {
        assert_eq!(desc.fills[&id].transform, spinext_core::Transform::IDENTITY);
    }
    let bounds = |id: FillId| scene::fill_bounds(&desc.fills[&id]).expect("points");
    assert_eq!(bounds(FillId(1)), Rect::new(-1, -1, 6, 6));
    assert_eq!(bounds(FillId(2)), Rect::new(1, 1, 9, 9));
    let frame = desc.to_frame(&identity_map(&desc)).unwrap();
    assert_eq!(validate_frame(&frame, |_| true), Ok(()));
}

#[test]
fn a_corpus_clip_on_the_svg_element_wraps_everything() {
    // usvg builds the tree's root as an empty group and puts the
    // `clip-path` of the `<svg>` element on a child group, so this goes
    // through the clips of a nested group, not of the corpus root.
    let scene = corpus::load_svg_str_with(
        &format!(
            r#"<svg {SVG_NS} width="20" height="10" clip-path="url(#c)">
                 <clipPath id="c"><rect width="5" height="5"/></clipPath>
                 <rect width="20" height="10"/>
                 <g opacity="0.5"><rect width="1" height="1"/></g>
               </svg>"#
        ),
        None,
        corpus::ClipPaths::Map,
    )
    .unwrap();
    let desc = scene::from_corpus(&scene);
    let groups: Vec<(u32, u8, Option<FillId>)> = desc
        .frame
        .groups
        .iter()
        .map(|g| (g.parent, g.opacity, scene::clip_fill(g)))
        .collect();
    assert!(
        groups.first() == Some(&(0, 255, Some(FillId(0)))),
        "{groups:?}"
    );
    // Every instance is inside the clipped group.
    for inst in &desc.frame.instances {
        assert_eq!(desc.frame.chain(inst.group).first(), Some(&1), "{inst:?}");
    }
    let frame = desc.to_frame(&identity_map(&desc)).unwrap();
    assert_eq!(validate_frame(&frame, |_| true), Ok(()));
}

#[test]
fn a_corpus_root_clip_wraps_everything() {
    // A hand-built scene whose root has a clip, which no loaded SVG gives
    // (see the test above).
    let rect = |x1: f64, y1: f64| {
        let mut path = kurbo::BezPath::new();
        path.move_to((0.0, 0.0));
        path.line_to((x1, 0.0));
        path.line_to((x1, y1));
        path.line_to((0.0, y1));
        path.close_path();
        path
    };
    let fill = |x1: f64, y1: f64| {
        corpus::Item::Fill(corpus::SvgFill {
            path: rect(x1, y1),
            rule: corpus::FillRule::NonZero,
            color: [0, 0, 0, 255],
            opacity: 1.0,
        })
    };
    let scene = CorpusScene {
        width: 20,
        height: 10,
        root: corpus::SvgGroup {
            opacity: 1.0,
            clips: vec![
                corpus::SvgClip {
                    path: rect(5.0, 5.0),
                    rule: corpus::FillRule::NonZero,
                },
                corpus::SvgClip {
                    path: rect(4.0, 6.0),
                    rule: corpus::FillRule::NonZero,
                },
            ],
            children: vec![
                fill(20.0, 10.0),
                corpus::Item::Group(corpus::SvgGroup {
                    opacity: 0.5,
                    clips: Vec::new(),
                    children: vec![fill(1.0, 1.0)],
                }),
            ],
        },
    };
    let desc = scene::from_corpus(&scene);
    let groups: Vec<(u32, u8, Option<FillId>)> = desc
        .frame
        .groups
        .iter()
        .map(|g| (g.parent, g.opacity, scene::clip_fill(g)))
        .collect();
    // Each clip has a group, the second inside the first.
    assert_eq!(
        groups,
        vec![
            (0, 255, Some(FillId(0))),
            (1, 255, Some(FillId(1))),
            (2, 128, None)
        ]
    );
    // Every other group and every instance is inside both clipped groups.
    for g in 3..=desc.frame.groups.len() as u32 {
        assert!(desc.frame.chain(g).starts_with(&[1, 2]), "group {g}");
    }
    assert_eq!(desc.frame.instances.len(), 2);
    for inst in &desc.frame.instances {
        assert!(
            desc.frame.chain(inst.group).starts_with(&[1, 2]),
            "{inst:?}"
        );
    }
    let frame = desc.to_frame(&identity_map(&desc)).unwrap();
    assert_eq!(validate_frame(&frame, |_| true), Ok(()));
}

// ------------------------------------------------------------ clipped scenes

const CLIPS: generate::Options = generate::Options { clips: true };

/// Every fill id, of an instance or a clip, maps to the raster of the
/// same number.
fn identity_map_with_clips(scene: &SceneDesc) -> BTreeMap<FillId, RasterId> {
    scene
        .frame
        .used_fills()
        .into_iter()
        .map(|id| (id, RasterId(id.0)))
        .collect()
}

/// A clipped scene is valid once every fill has a raster, every fill is
/// within R7's limits and the grammar of R9, and every fill is used by an
/// instance or a clip.
#[track_caller]
fn assert_valid_with_clips(scene: &SceneDesc, what: &str) {
    let frame = scene
        .to_frame(&identity_map_with_clips(scene))
        .unwrap_or_else(|id| panic!("{what}: {id} missing"));
    assert_eq!(validate_frame(&frame, |_| true), Ok(()), "{what}");
    assert_eq!(
        scene.frame.used_fills(),
        scene.fills.keys().copied().collect(),
        "{what}"
    );
    for (id, fill) in &scene.fills {
        assert_fill_in_limits(fill, &format!("{what}, {id}"));
    }
}

#[test]
fn options_off_by_default_give_the_unclipped_generators() {
    assert_eq!(
        generate::Options::default(),
        generate::Options { clips: false }
    );
    for seed in 0..50 {
        let opts = generate::Options::default();
        assert_eq!(
            generate::scene_with(seed, SIZE, opts),
            generate::scene(seed, SIZE)
        );
        assert_eq!(
            generate::sequence_with(seed, SIZE, 20, opts),
            generate::sequence(seed, SIZE, 20)
        );
    }
    for seed in 0..400 {
        let s = generate::scene(seed, SIZE);
        assert!(
            s.frame.groups.iter().all(|g| g.clip.is_none()),
            "scene {seed}"
        );
    }
}

#[test]
fn clipped_scenes_are_seeded_valid_and_varied() {
    assert_eq!(
        generate::scene_with(5, SIZE, CLIPS),
        generate::scene_with(5, SIZE, CLIPS)
    );
    assert_ne!(
        generate::scene_with(5, SIZE, CLIPS),
        generate::scene_with(6, SIZE, CLIPS)
    );
    let surface = Rect::of_surface(SIZE);
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for seed in 0..300 {
        let s = generate::scene_with(seed, SIZE, CLIPS);
        assert_valid_with_clips(&s, &format!("clipped scene {seed}"));
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        for g in 1..=s.frame.groups.len() as u32 {
            let group = &s.frame.groups[g as usize - 1];
            let Some(fill) = scene::clip_fill(group) else {
                continue;
            };
            seen.insert(if group.opacity == 255 {
                "clipped at opacity 255"
            } else {
                "clipped below opacity 255"
            });
            let chain = s.frame.chain(g);
            if chain[..chain.len() - 1]
                .iter()
                .any(|&h| s.frame.groups[h as usize - 1].clip.is_some())
            {
                seen.insert("nested in a clipped group");
            }
            if s.frame.instance_fills().contains(&fill) {
                seen.insert("clip raster shared with an instance");
            }
            let members = s
                .frame
                .instances
                .iter()
                .filter(|i| s.frame.chain(i.group).contains(&g))
                .count();
            if members == 0 {
                seen.insert("clipped group with no instance");
            }
            let clip = group.clip.expect("a clip");
            if clip.dx.abs().max(clip.dy.abs()) > 30_000 {
                seen.insert("clip offset past R7's fill coordinates");
            }
            let b = generate::clip_bounds(&s, g).expect("a clip");
            if !b.is_empty() {
                let inside = scene::intersect(b, surface);
                if inside.is_empty() {
                    seen.insert("clip wholly off the surface");
                } else if inside != b {
                    seen.insert("clip partly off the surface");
                } else {
                    seen.insert("clip within the surface");
                }
            }
        }
        for what in seen {
            *counts.entry(what).or_default() += 1;
        }
    }
    for what in [
        "clipped at opacity 255",
        "clipped below opacity 255",
        "nested in a clipped group",
        "clip raster shared with an instance",
        "clipped group with no instance",
        "clip wholly off the surface",
        "clip partly off the surface",
        "clip within the surface",
        "clip offset past R7's fill coordinates",
    ] {
        let n = counts.get(what).copied().unwrap_or(0);
        assert!(n >= 10, "only {n} clipped scenes with a {what}: {counts:?}");
    }
}

#[test]
fn clipped_sequences_are_seeded_and_valid_at_every_step() {
    assert_eq!(
        generate::sequence_with(3, SIZE, 30, CLIPS),
        generate::sequence_with(3, SIZE, 30, CLIPS)
    );
    assert_ne!(
        generate::sequence_with(3, SIZE, 30, CLIPS),
        generate::sequence_with(4, SIZE, 30, CLIPS)
    );
    let mut kinds = BTreeSet::new();
    for seed in 0..60 {
        let seq = generate::sequence_with(seed, SIZE, 40, CLIPS);
        assert_eq!(seq.frame_count(), 41);
        let mut content: BTreeMap<FillId, &Fill> = BTreeMap::new();
        for (k, s) in seq.scenes().enumerate() {
            assert_valid_with_clips(s, &format!("clipped sequence {seed} frame {k}"));
            for (id, fill) in &s.fills {
                assert_eq!(
                    **content.entry(*id).or_insert(fill),
                    **fill,
                    "clipped sequence {seed} frame {k}: {id} changed"
                );
            }
        }
        for step in &seq.steps {
            kinds.insert(step.kind);
            for r in &step.scene.frame.damage {
                assert!(!r.is_empty());
                assert_eq!(scene::intersect(*r, Rect::of_surface(SIZE)), *r);
            }
        }
    }
    let all: BTreeSet<StepKind> = StepKind::ALL.into_iter().collect();
    assert_eq!(kinds, all);
}

#[test]
fn a_clip_add_step_with_no_fill_in_use_makes_one() {
    // Seed 2 reaches a scene with unclipped groups and no fill in use at
    // step 336, where a clip step must make a fill for the clip.
    let seq = generate::sequence_with(2, SIZE, 336, CLIPS);
    assert_eq!(seq.frame_count(), 337);
    assert_eq!(seq.steps[335].kind, StepKind::ClipAdd);
    assert!(
        seq.steps[334].scene.frame.used_fills().is_empty(),
        "a fill is in use before step 336"
    );
    for (k, s) in seq.scenes().enumerate() {
        assert_valid_with_clips(s, &format!("seed 2 frame {k}"));
    }
}

/// A step that changes group g's clip damages, before and after it, the
/// bounds of every instance whose chain contains g within the clip's
/// bounds (all of them for no clip). Each clip step changes one group's
/// clip and nothing else, and a `ClipMove` keeps the clip's fill.
#[test]
fn clip_step_damage_covers_the_clip_change() {
    let covered = |damage: &[Rect], r: Rect| {
        let r = scene::intersect(r, Rect::of_surface(SIZE));
        r.is_empty()
            || (r.y0..r.y1).all(|y| (r.x0..r.x1).all(|x| damage.iter().any(|d| d.contains(x, y))))
    };
    let mut changed = BTreeMap::new();
    for seed in 0..60 {
        let seq = generate::sequence_with(seed, SIZE, 30, CLIPS);
        let mut before = &seq.initial;
        for (n, step) in seq.steps.iter().enumerate() {
            let after = &step.scene;
            if StepKind::CLIPS.contains(&step.kind) {
                assert_eq!(before.frame.instances, after.frame.instances);
                let (ga, gb) = (&before.frame.groups, &after.frame.groups);
                let diff: Vec<u32> = (1..=ga.len() as u32)
                    .filter(|&g| ga[g as usize - 1] != gb[g as usize - 1])
                    .collect();
                assert_eq!(diff.len(), 1, "seed {seed} step {n} ({})", step.kind);
                let g = diff[0];
                let (a, b) = (ga[g as usize - 1], gb[g as usize - 1]);
                assert_eq!((a.parent, a.opacity), (b.parent, b.opacity));
                match step.kind {
                    StepKind::ClipAdd => assert!(a.clip.is_none() && b.clip.is_some()),
                    StepKind::ClipRemove => assert!(a.clip.is_some() && b.clip.is_none()),
                    StepKind::ClipMove => {
                        assert_eq!(scene::clip_fill(&a), scene::clip_fill(&b));
                    }
                    _ => assert_ne!(scene::clip_fill(&a), scene::clip_fill(&b)),
                }
                *changed.entry(step.kind).or_insert(0) += 1;
                for s in [before, after] {
                    let region = generate::clip_bounds(s, g);
                    for (k, inst) in s.frame.instances.iter().enumerate() {
                        if s.frame.chain(inst.group).contains(&g) {
                            let b = s.instance_bounds(k);
                            let r = region.map_or(b, |c| scene::intersect(b, c));
                            assert!(
                                covered(&step.scene.frame.damage, r),
                                "seed {seed} step {n} ({}): instance {k}",
                                step.kind
                            );
                        }
                    }
                }
            }
            before = after;
        }
    }
    assert_eq!(changed.len(), StepKind::CLIPS.len(), "{changed:?}");
}

/// With clips on, [`generate::Options::clips`] gives half of the groups
/// the frame generator opens a clip. The groups that windows add come
/// last (a window's first instance names the backdrop, the scene's
/// highest fill id, which no other instance names), and the clipped
/// groups left empty hold no instance; every other group that holds an
/// instance got its clip, or none, with probability one half when it was
/// opened.
#[test]
fn half_of_the_generated_groups_with_instances_are_clipped() {
    let (mut groups, mut clipped) = (0usize, 0usize);
    for seed in 0..300 {
        let s = generate::scene_with(seed, SIZE, CLIPS);
        let backdrop = *s.fills.keys().last().expect("fills");
        let first_window = s
            .frame
            .instances
            .iter()
            .find(|i| i.fill == backdrop)
            .map(|i| i.group)
            .expect("a window");
        assert!(
            s.frame
                .instances
                .iter()
                .filter(|i| i.fill == backdrop)
                .all(|i| s.frame.groups[i.group as usize - 1].parent == 0),
            "seed {seed}: the backdrop outside a window"
        );
        for g in 1..first_window {
            let holds = s
                .frame
                .instances
                .iter()
                .any(|i| s.frame.chain(i.group).contains(&g));
            if holds {
                groups += 1;
                clipped += usize::from(s.frame.groups[g as usize - 1].clip.is_some());
            }
        }
    }
    assert!(groups >= 300, "only {groups} groups with instances");
    let share = clipped as f64 / groups as f64;
    assert!(
        (0.4..=0.6).contains(&share),
        "{clipped} of {groups} groups with instances clipped ({share:.3})"
    );
}
