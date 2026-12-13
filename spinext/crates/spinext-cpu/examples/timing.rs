// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Timing of `cpu`: a baseline for the faster implementations, not a
//! target.
//!
//! ```text
//! cargo run --release -p spinext-cpu --example timing
//! ```
//!
//! For each scene of a fixed list (the three multi-app granularities at
//! the generator's default 1280 × 800, and five corpus entries of
//! increasing complexity) it prints the surface size, the number of
//! instances and of prepared segments, the time to rasterize every fill
//! and the time to render the whole frame at tile sizes 4, 8 and 16. A
//! second table renders the multi-app scenes with partial damage: a
//! window-sized rectangle (a quarter of the surface) and a 32 × 32
//! rectangle, each at tile sizes 4, 8 and 16. Each time is the median of
//! [`RUNS`] runs. Preparation is done once, untimed. Rasterizing is timed
//! on a fresh renderer each run; rendering reuses one set of rasters and
//! a fresh (0, 0, 0, 0) target each run, allocated outside the timed
//! region. The corpus entries need the corpus; without it they are left
//! out with a note.

use std::collections::BTreeMap;
use std::hint::black_box;
use std::time::{Duration, Instant};

use spinext_core::{Frame, PreparedFill, RasterId, Rect, Renderer, SurfaceSize, Target, TileSize};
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

/// The partial damages of the second table: a window-sized rectangle, a
/// quarter of the surface, and a 32 × 32 rectangle. Neither is aligned to
/// a tile, so both grow at every tile size.
fn partial_damages(size: SurfaceSize) -> [(&'static str, Rect); 2] {
    let (w, h) = (size.width as i32, size.height as i32);
    [
        (
            "window",
            Rect::new(w / 3 + 1, h / 3 + 1, w / 3 + 1 + w / 2, h / 3 + 1 + h / 2),
        ),
        (
            "32×32",
            Rect::new(w / 2 + 3, h / 2 + 5, w / 2 + 35, h / 2 + 37),
        ),
    ]
}

/// The median render time of `frame` at each tile size, onto a fresh
/// (0, 0, 0, 0) target each run.
fn render_times(r: &mut CpuRenderer, frame: &Frame) -> Vec<String> {
    let mut render = Vec::new();
    for tile in TileSize::ALL {
        let mut times = Vec::with_capacity(RUNS);
        for _ in 0..RUNS {
            let mut target = Target::new(frame.size);
            let start = Instant::now();
            r.render(black_box(frame), tile, &mut target)
                .expect("renders");
            times.push(start.elapsed());
            black_box(&target);
        }
        render.push(format_duration(median(times)));
    }
    render
}

/// One row of the whole-frame table, and, when `partial` is set, the rows
/// of the partial-damage table for the same scene.
fn measure(name: &str, desc: &SceneDesc, partial: Option<&mut Vec<String>>) -> String {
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
    let size = frame.size;
    frame.damage = vec![Rect::of_surface(size)];
    let render = render_times(&mut r, &frame);
    if let Some(rows) = partial {
        rows.push(format!(
            "| {name} | whole surface | {}×{} | {} | {} | {} |",
            size.width, size.height, render[0], render[1], render[2]
        ));
        for (label, rect) in partial_damages(size) {
            frame.damage = vec![rect];
            let t = render_times(&mut r, &frame);
            rows.push(format!(
                "| {name} | {label} | {}×{} at ({}, {}) | {} | {} | {} |",
                rect.x1 - rect.x0,
                rect.y1 - rect.y0,
                rect.x0,
                rect.y0,
                t[0],
                t[1],
                t[2]
            ));
        }
    }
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
    let mut partial = Vec::new();
    for g in Granularity::ALL {
        let mut app = MultiApp::new(Config {
            granularity: g,
            ..Config::default()
        })
        .expect("synthetic glyphs need no font file");
        let (desc, _) = app.scene();
        println!(
            "{}",
            measure(&format!("multiapp {g:?}"), &desc, Some(&mut partial))
        );
    }
    let dir = corpus::corpus_tests_dir();
    if dir.is_dir() {
        for rel in CORPUS {
            let scene = goldens::corpus_scene(&dir, rel).expect("manifest entry loads");
            let goldens::Content::Scene(desc) = &scene.content else {
                unreachable!("corpus scenes are scene descriptions");
            };
            println!("{}", measure(rel, desc, None));
        }
    } else {
        println!("\n(corpus entries left out: resvg corpus absent)");
    }
    println!("\nPartial damage, multi-app scenes; (0, 0, 0, 0) target.\n");
    println!("| scene | damage | damage rectangle | render T4 | render T8 | render T16 |");
    println!("|---|---|---|---|---|---|");
    for row in &partial {
        println!("{row}");
    }
}
