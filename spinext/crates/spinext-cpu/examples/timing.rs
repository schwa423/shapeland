// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Whole-frame timing of `cpu`: a baseline for the faster
//! implementations, not a target.
//!
//! ```text
//! cargo run --release -p spinext-cpu --example timing
//! ```
//!
//! For each scene of a fixed list (the three multi-app granularities at
//! the generator's default 1280 × 800, and five corpus entries of
//! increasing complexity) it prints the surface size, the number of
//! instances and of prepared segments, the time to rasterize every fill
//! and the time to render the whole frame at tile sizes 4, 8 and 16. Each
//! time is the median of [`RUNS`] runs. Preparation is done once,
//! untimed. Rasterizing is timed on a fresh renderer each run; rendering
//! reuses one set of rasters and a fresh (0, 0, 0, 0) target each run,
//! allocated outside the timed region. The corpus entries need the
//! corpus; without it they are left out with a note.

use std::collections::BTreeMap;
use std::hint::black_box;
use std::time::{Duration, Instant};

use spinext_core::{PreparedFill, RasterId, Rect, Renderer, Target, TileSize};
use spinext_cpu::CpuRenderer;
use spinext_testkit::corpus;
use spinext_testkit::goldens;
use spinext_testkit::multiapp::{Config, Granularity, MultiApp};
use spinext_testkit::scene::{FillId, SceneDesc};

/// Runs per measurement; the median is reported.
const RUNS: usize = 9;

/// Corpus entries, in increasing order of prepared segments.
const CORPUS: [&str; 5] = [
    "painting/fill/icc-color.svg",
    "painting/fill-opacity/nested.svg",
    "painting/stroke-dasharray/even-count.svg",
    "painting/opacity/group-opacity.svg",
    "painting/stroke/control-points-clamping-1.svg",
];

fn median(mut times: Vec<Duration>) -> Duration {
    times.sort();
    times[times.len() / 2]
}

fn format_duration(d: Duration) -> String {
    let us = d.as_secs_f64() * 1e6;
    if us >= 1000.0 {
        format!("{:.2} ms", us / 1000.0)
    } else {
        format!("{us:.1} µs")
    }
}

/// One row of the table.
fn measure(name: &str, desc: &SceneDesc) -> String {
    let prepared: Vec<(FillId, PreparedFill)> = desc
        .fills
        .iter()
        .map(|(&id, fill)| (id, spinext_core::prepare(fill).expect("prepares")))
        .collect();
    let segments: usize = prepared.iter().map(|(_, p)| p.segments.len()).sum();

    let mut raster_times = Vec::with_capacity(RUNS);
    for _ in 0..RUNS {
        let mut r = CpuRenderer::new();
        let start = Instant::now();
        for (_, fill) in &prepared {
            black_box(r.rasterize(black_box(fill)).expect("rasterizes"));
        }
        raster_times.push(start.elapsed());
    }

    let mut r = CpuRenderer::new();
    let rasters: BTreeMap<FillId, RasterId> = prepared
        .iter()
        .map(|(id, fill)| (*id, r.rasterize(fill).expect("rasterizes")))
        .collect();
    let mut frame = desc.to_frame(&rasters).expect("every fill rasterized");
    frame.damage = vec![Rect::of_surface(frame.size)];
    let mut render = Vec::new();
    for tile in TileSize::ALL {
        let mut times = Vec::with_capacity(RUNS);
        for _ in 0..RUNS {
            let mut target = Target::new(frame.size);
            let start = Instant::now();
            r.render(black_box(&frame), tile, &mut target)
                .expect("renders");
            times.push(start.elapsed());
            black_box(&target);
        }
        render.push(format_duration(median(times)));
    }
    let size = frame.size;
    format!(
        "| {name} | {}×{} | {} | {segments} | {} | {} | {} | {} |",
        size.width,
        size.height,
        frame.instances.len(),
        format_duration(median(raster_times)),
        render[0],
        render[1],
        render[2],
    )
}

fn main() {
    if cfg!(debug_assertions) {
        eprintln!("note: a debug build; run with --release for the baseline");
    }
    println!("Median of {RUNS} runs; whole frames, (0, 0, 0, 0) target.\n");
    println!(
        "| scene | surface | instances | prepared segments | rasterize | render T4 | render T8 | render T16 |"
    );
    println!("|---|---|---|---|---|---|---|---|");
    for g in Granularity::ALL {
        let mut app = MultiApp::new(Config {
            granularity: g,
            ..Config::default()
        })
        .expect("synthetic glyphs need no font file");
        let (desc, _) = app.scene();
        println!("{}", measure(&format!("multiapp {g:?}"), &desc));
    }
    let dir = corpus::corpus_tests_dir();
    if !dir.is_dir() {
        println!("\n(corpus entries left out: resvg corpus absent)");
        return;
    }
    for rel in CORPUS {
        let scene = goldens::corpus_scene(&dir, rel).expect("manifest entry loads");
        let goldens::Content::Scene(desc) = &scene.content else {
            unreachable!("corpus scenes are scene descriptions");
        };
        println!("{}", measure(rel, desc));
    }
}
