// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `simd`'s thread count: the constructors, repeated renders at many
//! threads, surfaces with fewer tile rows than threads, a validation
//! error at many threads (R7, R46), and a renderer that is `Send` and
//! renders on a thread other than the one that built its rasters.

mod common;

use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::panic;

use spinext_core::{
    Color, Error, Instance, RasterId, Rect, Renderer, SurfaceSize, Target, TileSize,
};
use spinext_cpu::CpuRenderer;
use spinext_simd::{Kernels, SimdRenderer};
use spinext_testkit::compare::compare_exact;
use spinext_testkit::generate::{self, Options};
use spinext_testkit::goldens::pinned_multiapp_config;
use spinext_testkit::multiapp::{Granularity, MultiApp, WINDOW_RADIUS};
use spinext_testkit::scene::{FillId, SceneDesc};

use common::{Case, assert_cases_equal_cpu};

/// `name()` is `"simd"`, whatever the thread count.
#[test]
fn name_is_simd() {
    assert_eq!(SimdRenderer::new().name(), "simd");
    assert_eq!(SimdRenderer::with_threads(1).name(), "simd");
    assert_eq!(SimdRenderer::with_threads(8).name(), "simd");
}

/// `with_threads(n).threads()` is n, and `new()` has as many threads as
/// the machine offers.
#[test]
fn threads_is_the_count_asked_for() {
    for n in [1, 2, 3, 4, 7, 8, 16, 64] {
        assert_eq!(SimdRenderer::with_threads(n).threads(), n);
    }
    let offered = std::thread::available_parallelism().map_or(1, NonZeroUsize::get);
    assert_eq!(SimdRenderer::new().threads(), offered);
    assert_eq!(SimdRenderer::default().threads(), offered);
}

/// `kernels()` is the forms asked for, and `with_threads` runs the
/// default forms, which are the vector forms.
///
/// Mutation checked: `kernels()` returning `Kernels::Vector`
/// unconditionally fails this test, and so does moving `#[default]` on
/// `Kernels` from `Vector` to `Scalar`.
#[test]
fn kernels_is_the_forms_asked_for() {
    assert_eq!(
        SimdRenderer::with_threads_and_kernels(2, Kernels::Scalar).kernels(),
        Kernels::Scalar
    );
    assert_eq!(
        SimdRenderer::with_threads_and_kernels(2, Kernels::Vector).kernels(),
        Kernels::Vector
    );
    assert_eq!(SimdRenderer::with_threads(2).kernels(), Kernels::default());
    assert_eq!(Kernels::default(), Kernels::Vector);
}

/// The text of a panic's payload.
fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_owned()))
        .expect("a text panic message")
}

/// `with_threads(0)` panics, and the message names the function and the
/// argument, `n`. `with_threads_and_kernels(0, _)` panics too, naming
/// itself.
///
/// Mutation checked: deleting the assert in `with_threads_and_kernels()`
/// fails this test, and so does deleting the assert in `with_threads()`.
#[test]
fn with_threads_zero_panics_naming_the_argument() {
    let payload = panic::catch_unwind(|| SimdRenderer::with_threads(0))
        .expect_err("with_threads(0) must panic");
    let message = panic_message(&*payload);
    let words: Vec<&str> = message
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .collect();
    assert!(
        words.contains(&"n"),
        "the panic message does not name `n`: {message:?}"
    );
    // The callee's message has `with_threads_and_kernels` here, so this
    // holds only if `with_threads()` itself panicked.
    assert!(
        message.contains("with_threads: n must be at least 1"),
        "the panic message does not name `with_threads` and `n`: {message:?}"
    );

    let payload =
        panic::catch_unwind(|| SimdRenderer::with_threads_and_kernels(0, Kernels::Scalar))
            .expect_err("with_threads_and_kernels(0, _) must panic");
    let message = panic_message(&*payload);
    assert!(
        message.contains("with_threads_and_kernels: n must be at least 1"),
        "the panic message does not name the function and `n`: {message:?}"
    );
}

/// Every fill of `scene` rasterized on `r`.
fn rasterize_all(r: &mut dyn Renderer, scene: &SceneDesc) -> BTreeMap<FillId, RasterId> {
    scene
        .fills
        .iter()
        .map(|(&id, fill)| {
            let prepared = spinext_core::prepare(fill).expect("the fill prepares");
            let raster = r
                .rasterize(&prepared)
                .unwrap_or_else(|e| panic!("{}: rasterizing {id}: {e}", r.name()));
            (id, raster)
        })
        .collect()
}

/// The multi-app glyph scene with rounded windows, rendered 20 times at 8
/// threads onto a fresh target each time, at every tile size: the bytes
/// are the same every time.
#[test]
fn repeated_renders_at_8_threads_are_identical() {
    let mut app = MultiApp::new(pinned_multiapp_config(Granularity::Glyph))
        .expect("synthetic glyphs need no font");
    app.set_window_radius(Some(WINDOW_RADIUS));
    let (scene, _) = app.scene();
    let mut r = SimdRenderer::with_threads(8);
    let rasters = rasterize_all(&mut r, &scene);
    let frame = scene.to_frame(&rasters).expect("every fill rasterized");
    for tile in TileSize::ALL {
        let mut first: Option<Target> = None;
        for run in 0..20 {
            let mut target = Target::filled(frame.size, Color::new(1, 2, 3, 4));
            r.render(&frame, tile, &mut target)
                .unwrap_or_else(|e| panic!("T{} run {run}: {e}", tile.pixels()));
            match &first {
                None => first = Some(target),
                Some(f) => {
                    let cmp = compare_exact(&target, f);
                    assert!(
                        cmp.equal(),
                        "T{} run {run} differs from run 0: {cmp}",
                        tile.pixels()
                    );
                }
            }
        }
    }
}

/// Surfaces with fewer tile rows than threads at some or every tile size
/// (one row at every tile size, and 4, 2 and 1 rows at tile sizes 4, 8
/// and 16), at 8 threads: seeded sequences with and without clips render
/// as `cpu` renders them, whole and damage-only.
#[test]
fn fewer_tile_rows_than_threads() {
    let mut cases = Vec::new();
    for (k, size) in [SurfaceSize::new(45, 3), SurfaceSize::new(33, 13)]
        .into_iter()
        .enumerate()
    {
        for clips in [false, true] {
            let seed = 0x51D_1000 + 2 * k as u64 + u64::from(clips);
            cases.push(Case {
                name: format!(
                    "seed {seed:#x}, {}×{}, clips {clips}",
                    size.width, size.height
                ),
                sequence: generate::sequence_with(seed, size, 10, Options { clips }),
            });
        }
    }
    assert_cases_equal_cpu(&cases, &[8]);
}

/// A frame with an instance whose raster is unknown (released before the
/// render) fails validation at 8 threads: the error is returned, not a
/// panic, it is the error `validate_frame` gives, and the target is
/// unchanged (R7). The renderer then renders a valid frame as `cpu` does.
#[test]
fn validation_error_at_8_threads_is_returned() {
    let scene = generate::scene_with(
        0x51D_2000,
        SurfaceSize::new(61, 50),
        Options { clips: true },
    );
    let mut r = SimdRenderer::with_threads(8);
    let rasters = rasterize_all(&mut r, &scene);
    let mut frame = scene.to_frame(&rasters).expect("every fill rasterized");

    let fill = scene.fills.values().next().expect("a fill");
    let prepared = spinext_core::prepare(fill).expect("the fill prepares");
    let gone = r.rasterize(&prepared).expect("rasterize");
    r.release(gone).expect("release");
    let bad = frame.instances.len();
    let mut broken = frame.clone();
    broken.instances.push(Instance {
        raster: gone,
        dx: 0,
        dy: 0,
        color: Color::WHITE,
        opacity: 255,
        clip: Rect::of_surface(frame.size),
        group: 0,
    });
    let marker = Target::filled(frame.size, Color::new(1, 2, 3, 4));
    for tile in TileSize::ALL {
        let mut target = marker.clone();
        let got = r.render(&broken, tile, &mut target);
        assert_eq!(
            got,
            Err(Error::UnknownRaster {
                raster: gone,
                instance: Some(bad),
            }),
            "T{}",
            tile.pixels()
        );
        assert!(
            target.as_bytes() == marker.as_bytes(),
            "T{}: the target changed on error",
            tile.pixels()
        );
    }

    // Still works: the valid frame renders as `cpu` renders it.
    let mut cpu = CpuRenderer::new();
    let cpu_rasters = rasterize_all(&mut cpu, &scene);
    let mut cpu_frame = scene.to_frame(&cpu_rasters).expect("every fill rasterized");
    frame.damage = vec![Rect::of_surface(frame.size)];
    cpu_frame.damage = frame.damage.clone();
    for tile in TileSize::ALL {
        let mut got = marker.clone();
        r.render(&frame, tile, &mut got)
            .unwrap_or_else(|e| panic!("T{} after the error: {e}", tile.pixels()));
        let mut expected = marker.clone();
        cpu.render(&cpu_frame, tile, &mut expected)
            .expect("cpu renders");
        let cmp = compare_exact(&got, &expected);
        assert!(cmp.equal(), "T{} after the error: {cmp}", tile.pixels());
    }
}

/// `SimdRenderer` is `Send`, so a compositor can render on a thread of
/// its own.
///
/// Mutation checked: adding a field
/// `_not_send: PhantomData<Rc<()>>` to `SimdRenderer` makes this file fail
/// to compile.
#[test]
fn renderer_is_send() {
    fn assert_send<T: Send>() {}
    assert_send::<SimdRenderer>();
}

/// The multi-app glyph scene with rounded windows, its fills rasterized
/// at 4 threads on the test thread, then the renderer moved to another
/// thread and the whole frame rendered there at tile size 16: the bytes
/// equal `cpu`'s.
#[test]
fn renderer_used_from_another_thread() {
    let mut app = MultiApp::new(pinned_multiapp_config(Granularity::Glyph))
        .expect("synthetic glyphs need no font");
    app.set_window_radius(Some(WINDOW_RADIUS));
    let (scene, _) = app.scene();
    let background = Color::new(1, 2, 3, 4);

    let mut r = SimdRenderer::with_threads(4);
    let rasters = rasterize_all(&mut r, &scene);
    let mut frame = scene.to_frame(&rasters).expect("every fill rasterized");
    frame.damage = vec![Rect::of_surface(frame.size)];
    let got = std::thread::spawn(move || {
        let mut target = Target::filled(frame.size, background);
        r.render(&frame, TileSize::T16, &mut target)
            .expect("the frame renders");
        target
    })
    .join()
    .expect("the rendering thread does not panic");

    let mut cpu = CpuRenderer::new();
    let cpu_rasters = rasterize_all(&mut cpu, &scene);
    let mut cpu_frame = scene.to_frame(&cpu_rasters).expect("every fill rasterized");
    cpu_frame.damage = vec![Rect::of_surface(cpu_frame.size)];
    let mut expected = Target::filled(cpu_frame.size, background);
    cpu.render(&cpu_frame, TileSize::T16, &mut expected)
        .expect("cpu renders");
    let cmp = compare_exact(&got, &expected);
    assert!(cmp.equal(), "rendered on another thread: {cmp}");
}
