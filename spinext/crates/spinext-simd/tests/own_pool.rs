// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `simd` runs its parallel work on its own thread pool, never on rayon's
//! global pool. In a process of its own, this test gives the global pool
//! one thread and keeps that thread busy; a renderer that sent any work
//! to the global pool would then never finish.

use std::sync::mpsc;
use std::time::Duration;

use spinext_core::{Color, Rect, Renderer, Target, TileSize};
use spinext_simd::SimdRenderer;
use spinext_testkit::goldens::pinned_multiapp_config;
use spinext_testkit::multiapp::{Granularity, MultiApp};

/// How long the rasterizing and rendering may take before the test
/// decides the work is stuck behind the busy global pool.
const TIMEOUT: Duration = Duration::from_secs(60);

/// The fewest segments for which `simd` rasterizes a fill on several
/// threads.
const PARALLEL_SEGMENTS: usize = 4096;

/// With the global pool's only thread blocked, a renderer of 4 threads
/// rasterizes the multi-app paragraph scene's fills (some large enough
/// to be rasterized on several threads) and renders its whole frame at
/// tile size 16, all within [`TIMEOUT`].
///
/// Mutations checked: rendering the damaged tile rows without
/// `pool.install` in `compose::render_frame()`, and rasterizing without
/// `pool.install` at either site in `Raster::new()`, each fail this test
/// by timeout.
#[test]
fn work_runs_on_the_renderers_own_pool() {
    rayon::ThreadPoolBuilder::new()
        .num_threads(1)
        .build_global()
        .expect("this process configures the global pool once");
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let (busy_tx, busy_rx) = mpsc::channel::<()>();
    rayon::spawn(move || {
        busy_tx.send(()).expect("the test waits for this");
        // Holds the global pool's only thread until the test releases it.
        let _ = release_rx.recv();
    });
    busy_rx
        .recv()
        .expect("the global pool's thread is now busy");

    let (done_tx, done_rx) = mpsc::channel::<usize>();
    std::thread::spawn(move || {
        let mut app = MultiApp::new(pinned_multiapp_config(Granularity::Paragraph))
            .expect("synthetic glyphs need no font");
        let (scene, _) = app.scene();
        let mut r = SimdRenderer::with_threads(4);
        let mut large = 0;
        let rasters = scene
            .fills
            .iter()
            .map(|(&id, fill)| {
                let prepared = spinext_core::prepare(fill).expect("the fill prepares");
                if prepared.segments.len() >= PARALLEL_SEGMENTS {
                    large += 1;
                }
                (id, r.rasterize(&prepared).expect("the fill rasterizes"))
            })
            .collect();
        let mut frame = scene.to_frame(&rasters).expect("every fill rasterized");
        frame.damage = vec![Rect::of_surface(frame.size)];
        let mut target = Target::filled(frame.size, Color::new(1, 2, 3, 4));
        r.render(&frame, TileSize::T16, &mut target)
            .expect("the frame renders");
        // The receiver is gone only if the test already failed.
        let _ = done_tx.send(large);
    });

    let done = done_rx.recv_timeout(TIMEOUT);
    release_tx
        .send(())
        .expect("the global pool's thread waits for this");
    let large = done.expect("rasterizing and rendering finish while the global pool is busy");
    assert!(
        large > 0,
        "no fill has {PARALLEL_SEGMENTS} segments or more, so the parallel rasterize path did not run"
    );
}
