// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The multi-app scene generator: determinism, validity and glyph sharing.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;

use spinext_core::{RasterId, limits, validate_frame, validate_path};
use spinext_testkit::corpus::FETCH_HINT;
use spinext_testkit::goldens;
use spinext_testkit::hash::Fnv1a64;
use spinext_testkit::multiapp::{
    Config, FillRole, Granularity, Interaction, MultiApp, Phase, Recording, TextSource, WindowKind,
    noto_sans,
};
use spinext_testkit::scene::{self, FillId, SceneDesc};

/// The goldens' pinned multi-app configuration
/// ([`goldens::pinned_multiapp_config()`]), with glyphs from `text`.
fn small(granularity: Granularity, text: TextSource) -> Config {
    Config {
        text,
        ..goldens::pinned_multiapp_config(granularity)
    }
}

/// Every interaction, some together.
fn script(app: &MultiApp) -> Vec<Phase> {
    let doc = app.window_of(WindowKind::Document).unwrap();
    let list = app.window_of(WindowKind::List).unwrap();
    let form = app.window_of(WindowKind::Form).unwrap();
    vec![
        Phase::new(
            Interaction::Scroll {
                window: doc,
                pixels: 7,
            },
            2,
        ),
        Phase::new(
            Interaction::ScrollEased {
                window: list,
                distance: 90,
            },
            4,
        ),
        Phase::new(
            Interaction::ScrollFractional {
                window: list,
                pixels: 2.3,
            },
            2,
        ),
        Phase::new(
            Interaction::Drag {
                window: form,
                dx: -5,
                dy: 3,
            },
            2,
        ),
        Phase::new(Interaction::BlinkCursor, 2),
        Phase::new(
            Interaction::Type {
                window: doc,
                chars: 3,
            },
            2,
        ),
        Phase::new(
            Interaction::Type {
                window: form,
                chars: 1,
            },
            1,
        ),
        Phase::new(Interaction::Fade { window: doc, to: 0 }, 3),
        Phase::new(Interaction::Highlight { window: list }, 2),
        Phase::new(Interaction::Highlight { window: form }, 1),
        Phase::new(Interaction::Clock, 2),
        Phase::new(Interaction::Idle, 1),
        Phase {
            interactions: vec![
                Interaction::Scroll {
                    window: list,
                    pixels: -4,
                },
                Interaction::BlinkCursor,
                Interaction::Clock,
            ],
            frames: 2,
        },
    ]
}

#[track_caller]
fn assert_valid(scene: &SceneDesc, what: &str) {
    let map: BTreeMap<FillId, RasterId> =
        scene.fills.keys().map(|&id| (id, RasterId(id.0))).collect();
    let frame = scene.to_frame(&map).unwrap();
    assert_eq!(validate_frame(&frame, |_| true), Ok(()), "{what}");
    assert_eq!(
        scene.frame.used_fills(),
        scene.fills.keys().copied().collect::<BTreeSet<_>>(),
        "{what}"
    );
    for (id, fill) in &scene.fills {
        assert_eq!(validate_path(&fill.path), Ok(()), "{what}, {id}");
        for (x, y) in scene::transformed_points(fill) {
            assert!(
                (32.0 * x).abs() <= limits::MAX_CONTROL_POINT_SUBPIXELS
                    && (32.0 * y).abs() <= limits::MAX_CONTROL_POINT_SUBPIXELS,
                "{what}, {id}: ({x}, {y})"
            );
        }
    }
}

#[track_caller]
fn assert_recording_valid(rec: &Recording, what: &str) {
    let scenes: Vec<&SceneDesc> = rec.sequence.scenes().collect();
    assert_eq!(scenes.len(), rec.keys.len());
    let mut contents: BTreeMap<FillId, &spinext_core::Fill> = BTreeMap::new();
    for (f, scene) in scenes.iter().enumerate() {
        assert_valid(scene, &format!("{what}, frame {f}"));
        assert_eq!(scene.frame.instances.len(), rec.keys[f].len());
        // A fill id names the same content in every frame.
        for (id, fill) in &scene.fills {
            assert_eq!(
                **contents.entry(*id).or_insert(fill),
                **fill,
                "{what}, {id}"
            );
        }
    }
}

fn record(config: Config) -> Recording {
    let mut app = MultiApp::new(config).unwrap();
    let phases = script(&app);
    app.record(&phases)
}

#[test]
fn same_seed_same_sequence() {
    let a = record(small(Granularity::Glyph, TextSource::Synthetic));
    let b = record(small(Granularity::Glyph, TextSource::Synthetic));
    assert_eq!(a, b);
    let mut other = small(Granularity::Glyph, TextSource::Synthetic);
    other.seed = 12;
    assert_ne!(a.sequence.initial, record(other).sequence.initial);
}

#[test]
fn frames_are_valid_synthetic() {
    for g in Granularity::ALL {
        let rec = record(small(g, TextSource::Synthetic));
        assert_eq!(rec.sequence.frame_count(), 1 + 26);
        assert_recording_valid(&rec, &format!("synthetic {g:?}"));
    }
}

#[test]
fn frames_are_valid_font() {
    let Some(font) = noto_sans() else {
        assert!(
            !spinext_testkit::conformance::corpus_required(),
            "frames_are_valid_font: resvg corpus absent and {} is set; {}",
            spinext_testkit::conformance::REQUIRE_CORPUS_VAR,
            FETCH_HINT
        );
        let _ = writeln!(
            std::io::stderr(),
            "SKIPPED: frames_are_valid_font: resvg corpus absent; {FETCH_HINT}"
        );
        return;
    };
    for g in Granularity::ALL {
        let rec = record(small(g, TextSource::Font(font.clone())));
        assert_recording_valid(&rec, &format!("font {g:?}"));
    }
}

#[test]
fn missing_font_is_an_error() {
    let config = small(
        Granularity::Glyph,
        TextSource::Font("/nonexistent/font.ttf".into()),
    );
    assert!(MultiApp::new(config).is_err());
}

#[test]
fn default_scene_is_valid_and_covers_the_layers() {
    let mut app = MultiApp::new(Config::default()).unwrap();
    assert_eq!(
        app.windows(),
        vec![WindowKind::Document, WindowKind::List, WindowKind::Form]
    );
    let (scene, keys) = app.scene();
    assert_valid(&scene, "default");
    assert_eq!(keys.len(), scene.frame.instances.len());
    // Launcher, three windows, system UI.
    assert_eq!(scene.frame.groups.len(), 5);
    let roles: BTreeSet<_> = scene
        .fills
        .keys()
        .map(|&id| format!("{:?}", app.role(id).unwrap()))
        .collect();
    assert!(
        roles.contains("Shape") && roles.contains("Glyph"),
        "{roles:?}"
    );
}

/// Repeated glyphs share fills: on a text-heavy scene with one fill per
/// glyph, there are at least eight glyph instances per distinct glyph
/// fill.
#[test]
fn glyph_fills_are_shared() {
    let mut app = MultiApp::new(Config {
        windows: 4,
        text_density: 2.0,
        ..Config::default()
    })
    .unwrap();
    let (scene, _) = app.scene();
    let is_glyph = |id: &FillId| app.role(*id) == Some(FillRole::Glyph);
    let instances = scene
        .frame
        .instances
        .iter()
        .filter(|i| is_glyph(&i.fill))
        .count();
    let fills = scene.fills.keys().filter(|id| is_glyph(id)).count();
    println!("{instances} glyph instances, {fills} glyph fills");
    assert!(instances >= 2000, "{instances} glyph instances");
    assert!(
        instances >= 8 * fills,
        "{instances} glyph instances, {fills} glyph fills"
    );
}

/// The figures for the step report: instances, distinct fills and path
/// commands of the default scene for each granularity and text source.
#[test]
fn default_scene_summary() {
    let mut sources = vec![("synthetic", TextSource::Synthetic)];
    match noto_sans() {
        Some(font) => sources.push(("noto", TextSource::Font(font))),
        None => assert!(
            !spinext_testkit::conformance::corpus_required(),
            "default_scene_summary: resvg corpus absent and {} is set; {}",
            spinext_testkit::conformance::REQUIRE_CORPUS_VAR,
            FETCH_HINT
        ),
    }
    for (name, source) in sources {
        for g in Granularity::ALL {
            let mut app = MultiApp::new(Config {
                text: source.clone(),
                granularity: g,
                ..Config::default()
            })
            .unwrap();
            let (scene, _) = app.scene();
            let commands: usize = scene.fills.values().map(|f| f.path.commands.len()).sum();
            println!(
                "{name} {g:?}: {} instances, {} fills, {commands} path commands",
                scene.frame.instances.len(),
                scene.fills.len()
            );
            assert!(!scene.frame.instances.is_empty());
        }
    }
}

/// A hash of a recording's keys, frames, damage and fills, with every
/// float written as its bits. It is the test kit's FNV-1a ([`Fnv1a64`])
/// rather than one of `std`'s hashers, which are not guaranteed stable
/// across Rust releases.
///
/// For the same reason the hashed scene must come only from arithmetic
/// that IEEE 754 fixes: `+ - × ÷`, `sqrt`, `floor`, `ceil`, `round` and
/// casts. Rust neither contracts `a * b + c` into a fused multiply-add nor
/// has a fast-math mode, so these give the same bits on x86_64 and
/// aarch64. Functions `std` documents with unspecified precision, such as
/// `sin` and `cos`, vary by platform and Rust version and must not feed it.
fn content_hash(rec: &Recording) -> u64 {
    use spinext_core::PathCommand;
    use std::fmt::Write as _;
    let mut h = Fnv1a64::new();
    let p = |p: spinext_core::Point| format!("{:x},{:x}", p.x.to_bits(), p.y.to_bits());
    let kinds = std::iter::once(None).chain(rec.sequence.steps.iter().map(|s| Some(s.kind)));
    for ((scene, keys), kind) in rec.sequence.scenes().zip(&rec.keys).zip(kinds) {
        let f = &scene.frame;
        let c = f.background;
        writeln!(h, "frame {kind:?} {}x{}", f.size.width, f.size.height).unwrap();
        writeln!(h, "background {} {} {} {}", c.r, c.g, c.b, c.a).unwrap();
        for g in &f.groups {
            writeln!(h, "group {} {}", g.parent, g.opacity).unwrap();
        }
        for (i, key) in f.instances.iter().zip(keys) {
            let (c, r) = (i.color, i.clip);
            writeln!(
                h,
                "instance {} fill {} at {},{} color {} {} {} {} opacity {} clip {} {} {} {} group {}",
                key.0, i.fill.0, i.dx, i.dy, c.r, c.g, c.b, c.a, i.opacity, r.x0, r.y0, r.x1, r.y1,
                i.group
            )
            .unwrap();
        }
        for r in &f.damage {
            writeln!(h, "damage {} {} {} {}", r.x0, r.y0, r.x1, r.y1).unwrap();
        }
        for (id, fill) in &scene.fills {
            let m = fill.transform;
            writeln!(
                h,
                "fill {} {:?} {:x} {:x} {:x} {:x}",
                id.0,
                fill.rule,
                m.m00.to_bits(),
                m.m01.to_bits(),
                m.m10.to_bits(),
                m.m11.to_bits()
            )
            .unwrap();
            for cmd in &fill.path.commands {
                match *cmd {
                    PathCommand::MoveTo(a) => writeln!(h, "M {}", p(a)),
                    PathCommand::LineTo(a) => writeln!(h, "L {}", p(a)),
                    PathCommand::QuadTo(a, b) => writeln!(h, "Q {} {}", p(a), p(b)),
                    PathCommand::CubicTo(a, b, e) => writeln!(h, "C {} {} {}", p(a), p(b), p(e)),
                    PathCommand::Close => writeln!(h, "Z"),
                }
                .unwrap();
            }
        }
    }
    h.finish()
}

/// Pins the content of one small recording per granularity. When a change
/// to the generator is meant to change the scenes, update these values on
/// purpose, after checking the new scenes.
#[test]
fn scene_content_is_pinned() {
    let expected = [
        (Granularity::Glyph, 0xa2ea6f9010713aae),
        (Granularity::Line, 0xc505cf5c2e8718f0),
        (Granularity::Paragraph, 0xbadca7e166e23740),
    ];
    assert_eq!(expected.map(|(g, _)| g), Granularity::ALL);
    for (g, want) in expected {
        let got = content_hash(&record(goldens::pinned_multiapp_config(g)));
        assert_eq!(got, want, "{g:?}: {got:#018x}");
    }
}

// ------------------------------------------------------- rounded windows

/// The corner radius the rounded-window tests use.
const RADIUS: u32 = 12;

/// [`record`] with rounded windows of radius `radius`.
fn record_rounded(config: Config, radius: Option<u32>) -> Recording {
    let mut app = MultiApp::new(config).unwrap();
    app.set_window_radius(radius);
    let phases = script(&app);
    app.record(&phases)
}

/// The groups of the windows: group 1 is the launcher, then one per
/// window, then the system UI.
fn window_groups(scene: &SceneDesc) -> std::ops::RangeInclusive<usize> {
    2..=scene.frame.groups.len() - 1
}

#[test]
fn rounded_windows_are_seeded_and_reproducible() {
    let config = small(Granularity::Glyph, TextSource::Synthetic);
    let a = record_rounded(config.clone(), Some(RADIUS));
    assert_eq!(a, record_rounded(config.clone(), Some(RADIUS)));
    assert_ne!(content_hash(&a), content_hash(&record(config.clone())));
    let mut other = config.clone();
    other.seed = 12;
    assert_ne!(
        a.sequence.initial,
        record_rounded(other, Some(RADIUS)).sequence.initial
    );
    // Off is the default, and off gives the recording without the setting.
    let app = MultiApp::new(config.clone()).unwrap();
    assert_eq!(app.window_radius(), None);
    assert_eq!(record_rounded(config.clone(), None), record(config));
}

#[test]
fn rounded_window_frames_are_valid() {
    for g in Granularity::ALL {
        let rec = record_rounded(small(g, TextSource::Synthetic), Some(RADIUS));
        assert_recording_valid(&rec, &format!("rounded {g:?}"));
    }
}

#[test]
fn every_window_group_has_a_rounded_clip() {
    let config = small(Granularity::Line, TextSource::Synthetic);
    let mut app = MultiApp::new(config).unwrap();
    app.set_window_radius(Some(RADIUS));
    let phases = script(&app);
    let rec = app.record(&phases);
    for (f, scene) in rec.sequence.scenes().enumerate() {
        let groups = &scene.frame.groups;
        assert_eq!(groups.len(), 2 + 3, "frame {f}");
        for g in 1..=groups.len() {
            let clip = scene::clip_fill(&groups[g - 1]);
            if !window_groups(scene).contains(&g) {
                assert_eq!(clip, None, "frame {f}, group {g}");
                continue;
            }
            let id = clip.unwrap_or_else(|| panic!("frame {f}: window group {g} has no clip"));
            assert_eq!(app.role(id), Some(FillRole::Clip), "frame {f}, group {g}");
            // A rounded rectangle of lines and cubics only.
            let fill = &scene.fills[&id];
            use spinext_core::PathCommand::*;
            let kinds: Vec<&str> = fill
                .path
                .commands
                .iter()
                .map(|c| match c {
                    MoveTo(_) => "M",
                    LineTo(_) => "L",
                    CubicTo(..) => "C",
                    Close => "Z",
                    QuadTo(..) => "Q",
                })
                .collect();
            assert_eq!(
                kinds,
                ["M", "L", "C", "L", "C", "L", "C", "L", "C", "Z"],
                "frame {f}, group {g}"
            );
            // The window's first instance is its background, a rectangle
            // of the window's size at the window's position: the clip has
            // the same bounds and the same offset.
            let k = scene
                .frame
                .instances
                .iter()
                .position(|i| i.group == g as u32)
                .expect("a background");
            let bg = &scene.frame.instances[k];
            let c = groups[g - 1].clip.unwrap();
            assert_eq!((c.dx, c.dy), (bg.dx, bg.dy), "frame {f}, group {g}");
            assert_eq!(
                scene::fill_bounds(fill),
                scene::fill_bounds(&scene.fills[&bg.fill]),
                "frame {f}, group {g}"
            );
        }
    }
}

#[test]
fn same_size_windows_share_one_clip_fill() {
    let mut app = MultiApp::new(small(Granularity::Glyph, TextSource::Synthetic)).unwrap();
    app.set_window_radius(Some(RADIUS));
    let (scene, _) = app.scene();
    // Every window of a desktop has the same size.
    let clips: BTreeSet<FillId> = scene
        .frame
        .groups
        .iter()
        .filter_map(scene::clip_fill)
        .collect();
    assert_eq!(clips.len(), 1, "{clips:?}");
    let offsets: BTreeSet<(i32, i32)> = scene
        .frame
        .groups
        .iter()
        .filter_map(|g| g.clip.map(|c| (c.dx, c.dy)))
        .collect();
    assert_eq!(offsets.len(), 3, "three windows at three positions");
    // Another radius is another fill.
    let mut other = MultiApp::new(small(Granularity::Glyph, TextSource::Synthetic)).unwrap();
    other.set_window_radius(Some(RADIUS + 1));
    let (o, _) = other.scene();
    let a = &scene.fills[clips.first().unwrap()];
    let b = &o.fills[&scene::clip_fill(&o.frame.groups[1]).unwrap()];
    assert_ne!(a, b);
}

#[test]
fn a_window_move_changes_only_its_clip_offset() {
    let mut app = MultiApp::new(small(Granularity::Line, TextSource::Synthetic)).unwrap();
    app.set_window_radius(Some(RADIUS));
    let form = app.window_of(WindowKind::Form).unwrap();
    let doc = app.window_of(WindowKind::Document).unwrap();
    let rec = app.record(&[
        Phase::new(
            Interaction::Drag {
                window: form,
                dx: -5,
                dy: 3,
            },
            3,
        ),
        Phase::new(Interaction::Fade { window: doc, to: 0 }, 2),
    ]);
    let scenes: Vec<&SceneDesc> = rec.sequence.scenes().collect();
    let g = 2 + form;
    for (k, w) in scenes.windows(2).enumerate() {
        let (a, b) = (&w[0].frame.groups, &w[1].frame.groups);
        for h in 1..=a.len() {
            let (ca, cb) = (a[h - 1].clip, b[h - 1].clip);
            if k < 3 && h == g {
                let (ca, cb) = (ca.unwrap(), cb.unwrap());
                assert_eq!(ca.raster, cb.raster, "step {}: same fill", k + 1);
                assert_eq!((cb.dx - ca.dx, cb.dy - ca.dy), (-5, 3), "step {}", k + 1);
            } else {
                // Other windows, and a fading window, keep their clips.
                assert_eq!(ca, cb, "step {}, group {h}", k + 1);
            }
        }
        // No fill is new: the moved clip keeps its fill.
        let before = w[0].frame.used_fills();
        assert!(
            w[1].frame.used_fills().is_subset(&before),
            "step {}: a new fill",
            k + 1
        );
        // The step's damage covers the clip's bounds before and after.
        if k < 3 {
            let damage = &w[1].frame.damage;
            let surface = spinext_core::Rect::of_surface(w[1].frame.size);
            for s in [w[0], w[1]] {
                let b = scene::intersect(
                    spinext_testkit::generate::clip_bounds(s, g as u32).unwrap(),
                    surface,
                );
                assert!(
                    (b.y0..b.y1)
                        .all(|y| (b.x0..b.x1).all(|x| damage.iter().any(|d| d.contains(x, y)))),
                    "step {}: {damage:?} misses {b:?}",
                    k + 1
                );
            }
        }
    }
}
