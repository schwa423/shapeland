// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `SimdRenderer::with_thread_start`, the constructor whose callback runs
//! in each worker thread as it starts (design/009, "The window", H4):
//!
//! - with 2 and 4 threads, the callback runs exactly once in each worker
//!   thread of the pool (distinct thread ids, the indices 0 to n - 1),
//!   never on the calling thread; with 1 thread, where all work runs on
//!   the calling thread, never;
//! - it runs before the worker runs any of the renderer's work: while
//!   every worker is held inside its callback, rasterizing and rendering
//!   do not complete, and once they are released they do;
//! - the pixels are those of `with_threads()` at the same count.
//!
//! The default constructors (`new()`, `default()`, `with_threads()`,
//! `with_threads_and_kernels()`) take no callback, so the API itself
//! makes them run none; there is nothing to observe.

mod common;

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, ThreadId};
use std::time::{Duration, Instant};

use spinext_core::{Color, RasterId, Rect, Renderer, SurfaceSize, Target, TileSize};
use spinext_simd::SimdRenderer;
use spinext_testkit::generate::{self, Options};
use spinext_testkit::play::{DamageMode, Reuse};
use spinext_testkit::scene::{FillId, SceneDesc};

use common::{assert_frames_equal, play_ok};

/// How long the workers may take to start, or a render to finish once
/// they are released: a deadline for a stuck test, not a measurement.
const DEADLINE: Duration = Duration::from_secs(60);

/// How long a render is given to complete while every worker is held in
/// its callback. It must not complete at all; a longer hold only makes a
/// render that ignores the hold more likely to be seen.
const HOLD: Duration = Duration::from_millis(500);

/// What the callbacks of one renderer saw.
#[derive(Default)]
struct Seen {
    /// Calls, counted.
    calls: AtomicUsize,
    /// The thread and index of each call.
    threads: Mutex<Vec<(ThreadId, usize)>>,
}

impl Seen {
    /// A callback recording into `self`.
    fn callback(self: &Arc<Self>) -> impl Fn(usize) + Send + Sync + 'static {
        let seen = Arc::clone(self);
        move |worker| {
            seen.threads
                .lock()
                .expect("the threads' lock")
                .push((thread::current().id(), worker));
            seen.calls.fetch_add(1, Ordering::SeqCst);
        }
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    /// Waits until `n` calls have been counted, up to [`DEADLINE`].
    fn wait_for(&self, n: usize) {
        let start = Instant::now();
        while self.calls() < n {
            assert!(
                start.elapsed() < DEADLINE,
                "{} of {n} worker callbacks after {DEADLINE:?}",
                self.calls()
            );
            thread::sleep(Duration::from_millis(1));
        }
    }
}

/// Every fill of `scene` rasterized on `r`.
fn rasterize_all(r: &mut dyn Renderer, scene: &SceneDesc) -> BTreeMap<FillId, RasterId> {
    scene
        .fills
        .iter()
        .map(|(&id, fill)| {
            let prepared = spinext_core::prepare(fill).expect("the fill prepares");
            (id, r.rasterize(&prepared).expect("the fill rasterizes"))
        })
        .collect()
}

/// A seeded scene rasterized and rendered whole on `r`, at tile size 4
/// (the most tile rows, so the most units of parallel work).
fn render_scene(r: &mut SimdRenderer) -> Target {
    let scene = generate::scene_with(
        0x51D_3000,
        SurfaceSize::new(61, 50),
        Options { clips: true },
    );
    let rasters = rasterize_all(r, &scene);
    let mut frame = scene.to_frame(&rasters).expect("every fill rasterized");
    frame.damage = vec![Rect::of_surface(frame.size)];
    let mut target = Target::filled(frame.size, Color::new(1, 2, 3, 4));
    r.render(&frame, TileSize::T4, &mut target)
        .expect("the frame renders");
    target
}

/// At 1, 2 and 4 threads: after construction and a render, the callback
/// has run once per worker (n calls at n > 1, none at 1), each on a
/// distinct thread that is not the calling thread, with the indices 0
/// to n - 1; three more renders add no call.
///
/// Mutations checked: the callback also run on the calling thread at
/// construction (in `build()`) fails this test (1 call at 1 thread);
/// the callback run only in worker 0 fails it (1 of 2 calls by the
/// deadline).
#[test]
fn runs_once_in_each_worker_and_not_on_the_caller() {
    for n in [1, 2, 4] {
        let seen = Arc::new(Seen::default());
        let mut r = SimdRenderer::with_thread_start(n, seen.callback());
        assert_eq!(r.threads(), n);
        render_scene(&mut r);
        let workers = if n == 1 { 0 } else { n };
        seen.wait_for(workers);
        for _ in 0..3 {
            render_scene(&mut r);
        }
        assert_eq!(
            seen.calls(),
            workers,
            "{n} threads: the callback's calls after four renders"
        );
        let threads = seen.threads.lock().expect("the threads' lock").clone();
        let me = thread::current().id();
        assert!(
            threads.iter().all(|&(t, _)| t != me),
            "{n} threads: the callback ran on the calling thread: {threads:?}"
        );
        let ids: HashSet<ThreadId> = threads.iter().map(|&(t, _)| t).collect();
        assert_eq!(
            ids.len(),
            workers,
            "{n} threads: distinct threads: {threads:?}"
        );
        let indices: BTreeSet<usize> = threads.iter().map(|&(_, i)| i).collect();
        assert_eq!(
            indices,
            (0..workers).collect::<BTreeSet<usize>>(),
            "{n} threads: the workers' indices: {threads:?}"
        );
        drop(r);
        assert_eq!(seen.calls(), workers, "{n} threads: calls after the drop");
    }
}

/// A gate the callbacks wait at until it opens.
#[derive(Default)]
struct Gate {
    open: Mutex<bool>,
    changed: Condvar,
}

impl Gate {
    fn wait(&self) {
        let mut open = self.open.lock().expect("the gate's lock");
        while !*open {
            open = self.changed.wait(open).expect("the gate's lock");
        }
    }

    fn open(&self) {
        *self.open.lock().expect("the gate's lock") = true;
        self.changed.notify_all();
    }
}

/// At 2 and 4 threads, with every worker held inside its callback (each
/// waits at a gate after being counted): construction returns (the docs
/// allow the calls to come after it), and a rasterize and render do not
/// complete within [`HOLD`], so no worker ran the renderer's work before
/// its callback returned; once the gate opens they complete, with the
/// pixels of `with_threads()`. Construction and rendering run on a
/// thread of their own, so that a callback run on the constructing
/// thread fails the test instead of blocking it.
///
/// Mutations checked: the callback also run on the calling thread at
/// construction fails this test (construction does not return while
/// held); the callback run only in worker 0 fails it (1 of 2 calls by
/// the deadline). Not checked: a callback run after a worker's first job; that
/// mutation would change when the pool's threads run the kernels' work,
/// which this step's mutations do not touch. Such a renderer would
/// complete while held, which is what the hold watches for.
#[test]
fn runs_before_any_work_on_the_worker() {
    for n in [2, 4] {
        let seen = Arc::new(Seen::default());
        let gate = Arc::new(Gate::default());
        let record = seen.callback();
        let hold = Arc::clone(&gate);
        let (built_tx, built_rx) = mpsc::channel::<()>();
        let (done_tx, done_rx) = mpsc::channel::<Target>();
        let worker = thread::spawn(move || {
            let mut r = SimdRenderer::with_thread_start(n, move |worker| {
                record(worker);
                hold.wait();
            });
            // The receivers are gone only if the test already failed.
            let _ = built_tx.send(());
            let target = render_scene(&mut r);
            let _ = done_tx.send(target);
        });
        let built = built_rx.recv_timeout(DEADLINE);
        if built.is_err() {
            gate.open();
        }
        built.expect("construction returns while every worker is held in its callback");
        seen.wait_for(n);
        let held = done_rx.recv_timeout(HOLD);
        gate.open();
        assert!(
            held.is_err(),
            "{n} threads: the render completed while every worker was inside its callback"
        );
        let got = done_rx
            .recv_timeout(DEADLINE)
            .expect("the render completes once the callbacks return");
        worker.join().expect("the rendering thread");
        let want = render_scene(&mut SimdRenderer::with_threads(n));
        assert_frames_equal(&format!("{n} threads, held then released"), &[got], &[want]);
        assert_eq!(seen.calls(), n, "{n} threads: calls");
    }
}

/// A seeded sequence played at 1, 2 and 4 threads through the callback
/// constructor equals its play through `with_threads()`, frame by frame,
/// with retained rasters and each step's damage, at every tile size.
#[test]
fn pixels_equal_with_threads() {
    let sequence = generate::sequence_with(
        0x51D_3001,
        SurfaceSize::new(61, 50),
        16,
        Options { clips: true },
    );
    for n in [1, 2, 4] {
        for tile in TileSize::ALL {
            let what = format!("{n} threads, T{}", tile.pixels());
            let mut plain = SimdRenderer::with_threads(n);
            let want = play_ok(
                &what,
                &sequence,
                &mut plain,
                Reuse::Retain,
                DamageMode::Minimal,
                tile,
            );
            let seen = Arc::new(Seen::default());
            let mut called = SimdRenderer::with_thread_start(n, seen.callback());
            let got = play_ok(
                &what,
                &sequence,
                &mut called,
                Reuse::Retain,
                DamageMode::Minimal,
                tile,
            );
            assert_frames_equal(&what, &got, &want);
        }
    }
}
