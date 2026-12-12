// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The multi-app scene generator: determinism, validity and glyph sharing.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;

use spinext_core::{RasterId, SurfaceSize, limits, validate_frame, validate_path};
use spinext_testkit::multiapp::{
    Config, FillRole, Granularity, Interaction, MultiApp, Phase, Recording, TextSource, WindowKind,
    noto_sans,
};
use spinext_testkit::scene::{self, FillId, SceneDesc};

fn small(granularity: Granularity, text: TextSource) -> Config {
    Config {
        size: SurfaceSize::new(640, 400),
        windows: 3,
        text_density: 0.6,
        text,
        granularity,
        seed: 11,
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
            assert_eq!(*contents.entry(*id).or_insert(fill), fill, "{what}, {id}");
        }
    }
    for step in &rec.sequence.steps {
        assert_eq!(step.scene.frame.damage, step.damage);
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
            "frames_are_valid_font: resvg corpus absent and {} is set; \
             run spinext/scripts/fetch-corpus.sh",
            spinext_testkit::conformance::REQUIRE_CORPUS_VAR
        );
        let _ = writeln!(
            std::io::stderr(),
            "SKIPPED: frames_are_valid_font: resvg corpus absent; run spinext/scripts/fetch-corpus.sh to fetch it"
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
    if let Some(font) = noto_sans() {
        sources.push(("noto", TextSource::Font(font)));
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
