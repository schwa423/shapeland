// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Checks against resvg's test suite. Each test passes after printing a
//! `SKIPPED:` line when the corpus has not been fetched.

use std::io::Write;
use std::path::PathBuf;

use kurbo::Shape;
use spinext_testkit::corpus::{self, CorpusScene, Item, SvgGroup};

fn tests_dir_or_skip(test: &str) -> Option<PathBuf> {
    let dir = corpus::corpus_tests_dir();
    if dir.is_dir() {
        Some(dir)
    } else {
        // Written to the stderr handle directly, not with eprintln!, so the
        // test harness does not capture it and the skip is always visible.
        let _ = writeln!(
            std::io::stderr(),
            "SKIPPED: {test}: resvg corpus absent; run spinext/scripts/fetch-corpus.sh to fetch it"
        );
        None
    }
}

fn committed_manifest() -> String {
    std::fs::read_to_string(corpus::manifest_path()).expect("read corpus-manifest.txt")
}

/// Fills that can mark the surface: not fully transparent, and with a
/// bounding box that overlaps the surface. A scene can have fills and
/// still render nothing when they all lie outside it (as in
/// `structure/svg/preserveAspectRatio=xMaxYMax-slice.svg`).
fn visible_fills(scene: &CorpusScene) -> usize {
    fn walk(group: &SvgGroup, opacity: f32, scene: &CorpusScene) -> usize {
        let opacity = opacity * group.opacity;
        group
            .children
            .iter()
            .map(|item| match item {
                Item::Group(child) => walk(child, opacity, scene),
                Item::Fill(fill) => {
                    let alpha = opacity * fill.opacity * f32::from(fill.color[3]) / 255.0;
                    let r = fill.path.bounding_box();
                    let overlaps = r.x1 > 0.0
                        && r.y1 > 0.0
                        && r.x0 < f64::from(scene.width)
                        && r.y0 < f64::from(scene.height);
                    usize::from(alpha > 0.0 && overlaps)
                }
            })
            .sum()
    }
    walk(&scene.root, 1.0, scene)
}

#[test]
fn manifest_entries_load_and_render() {
    let Some(dir) = tests_dir_or_skip("manifest_entries_load_and_render") else {
        return;
    };
    let manifest = committed_manifest();
    let entries = corpus::manifest_entries(&manifest);
    assert!(!entries.is_empty(), "manifest lists no tests");
    for rel in entries {
        let path = dir.join(rel);
        let scene = corpus::load_svg(&path).unwrap_or_else(|e| panic!("{rel}: {e}"));
        let image = corpus::render_reference(&path).unwrap_or_else(|e| panic!("{rel}: {e}"));
        assert_eq!(
            (image.width, image.height),
            (scene.width, scene.height),
            "{rel}: reference size differs from scene size"
        );
        assert_eq!(
            image.data.len(),
            image.width as usize * image.height as usize * 4
        );
        if visible_fills(&scene) > 0 {
            assert!(
                !image.is_blank(),
                "{rel}: reference is blank but the scene has fills on the surface"
            );
        }
    }
}

#[test]
fn manifest_is_reproducible() {
    let Some(dir) = tests_dir_or_skip("manifest_is_reproducible") else {
        return;
    };
    let regenerated = corpus::manifest_text(&dir).expect("walk corpus");
    assert!(
        regenerated == committed_manifest(),
        "corpus-manifest.txt is stale; run `cargo run -p spinext-testkit --bin make-manifest`"
    );
}
