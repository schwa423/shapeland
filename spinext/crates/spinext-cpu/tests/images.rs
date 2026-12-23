// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `cpu` and check 15 (R47 item 12: frames with images).

use std::collections::BTreeMap;

use spinext_core::{Error, Rect, Renderer, SurfaceSize, TileSize, prepare};
use spinext_cpu::CpuRenderer;
use spinext_testkit::conformance::{self, Check};
use spinext_testkit::generate;
use spinext_testkit::image_scene::footprint;

/// `cpu` holds no images: check 15 fails wherever it makes one, with
/// [`Error::NoImages`], and nowhere else.
#[test]
fn check_15_fails_at_no_images_only() {
    let report = conformance::check_images(spinext_core::prepare, &mut CpuRenderer::new());
    let summary = report.summary(Check::Images).expect("check 15 ran");
    assert!(summary.failures > 0, "{report}");
    let only = format!("error: {}", Error::NoImages);
    for f in &report.failures {
        assert_eq!((f.rule, f.actual.as_str()), ("R49", only.as_str()), "{f}");
    }
}

/// `COUNTERS.md`, placed tiles: for an instance with a paint, C is its
/// clip rectangle cut to the paint's footprint. So a frame counts as the
/// same frame without paints whose painted instances have the cut clip.
///
/// Mutations: the footprint ignored; the instance's clip ignored; a
/// footprint without the enlargement; a paint's cut taken for another
/// instance.
#[test]
#[ignore = "i3"]
fn counters_cut_a_clip_to_the_footprint() {
    let size = SurfaceSize::new(96, 80);
    let mut painted = 0;
    let mut cuts = 0;
    for seed in 0..60 {
        let d = generate::image_scene(seed, size);
        let mut r = CpuRenderer::new();
        let rasters: BTreeMap<_, _> = d
            .scene
            .fills
            .iter()
            .map(|(id, f)| (*id, r.rasterize(&prepare(f).unwrap()).unwrap()))
            .collect();
        let images: Vec<_> = d
            .images
            .iter()
            .map(|i| r.create_image(i.desc).unwrap())
            .collect();
        let frame = d.to_frame(&rasters, &images).unwrap();
        let mut plain = frame.clone();
        plain.paints.clear();
        for p in &frame.paints {
            let k = &mut plain.instances[p.instance as usize];
            let (c, f) = (k.clip, footprint(p));
            let (x0, y0) = (c.x0.max(f.x0), c.y0.max(f.y0));
            let (x1, y1) = (c.x1.min(f.x1), c.y1.min(f.y1));
            k.clip = Rect::new(x0, y0, x1.max(x0), y1.max(y0));
            painted += 1;
        }
        for tile in [TileSize::T4, TileSize::T8, TileSize::T16] {
            let got = r.frame_counts(&frame, &frame.damage, tile).unwrap();
            let want = r.frame_counts(&plain, &frame.damage, tile).unwrap();
            assert_eq!(got, want, "seed {seed}, tile {}", tile.pixels());
            let mut uncut = frame.clone();
            uncut.paints.clear();
            let uncut = r.frame_counts(&uncut, &frame.damage, tile).unwrap();
            cuts += usize::from(uncut.keys_all != got.keys_all);
        }
    }
    assert!(painted > 60 && cuts > 30, "{painted} paints, {cuts} cuts");
}
