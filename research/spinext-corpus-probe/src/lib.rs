// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::collections::BTreeMap;
use std::path::Path;
use spinext_core::{RasterId, Renderer, Target, TileSize};
use spinext_cpu::CpuRenderer;
use spinext_testkit::compare::{compare_tolerant, TolerantComparison};
use spinext_testkit::corpus::{self, CorpusScene, PremulImage};
use spinext_testkit::scene::{self, SceneDesc};

pub fn dir() -> std::path::PathBuf { corpus::corpus_tests_dir() }

pub fn entries() -> Vec<String> {
    let m = std::fs::read_to_string(corpus::manifest_path()).unwrap();
    corpus::manifest_entries(&m).into_iter().map(String::from).collect()
}

pub fn load(rel: &str) -> (CorpusScene, PremulImage) {
    let p = dir().join(rel);
    (corpus::load_svg(&p).unwrap(), corpus::render_reference(&p).unwrap())
}

pub fn render_desc(desc: &SceneDesc) -> Target {
    let mut r = CpuRenderer::new();
    let mut rasters: BTreeMap<_, RasterId> = BTreeMap::new();
    for (&id, fill) in &desc.fills {
        let p = spinext_core::prepare(fill).unwrap();
        rasters.insert(id, r.rasterize(&p).unwrap());
    }
    let frame = desc.to_frame(&rasters).unwrap();
    let mut t = Target::new(desc.frame.size);
    r.render(&frame, TileSize::T8, &mut t).unwrap();
    t
}

pub fn run(rel: &str) -> (CorpusScene, PremulImage, Target, TolerantComparison) {
    let (s, r) = load(rel);
    let desc = scene::from_corpus(&s);
    let t = render_desc(&desc);
    let c = compare_tolerant(&t, &r);
    (s, r, t, c)
}
pub fn _p(_: &Path) {}
pub mod convert2;
