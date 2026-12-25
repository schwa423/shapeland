// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `ImageRender::gpu_seconds` (design/035, step c2), as cases of the GPU
//! harness (`harness`, described in `gpu.rs`): each in a child process
//! under API and shader validation, killed at its timeout, run only when
//! `SPINEXT_REQUIRE_METAL=1` is set (D-21) and otherwise printing a skip
//! line and passing.

mod harness;
mod image_cases;
mod stage_check;

use std::env;
use std::time::Duration;

use harness::{CASE_VAR, run_in_child};

const TIMEOUT: Duration = Duration::from_secs(2 * 60);

/// The child: runs the case its environment names, or nothing.
#[test]
fn child() {
    let Ok(case) = env::var(CASE_VAR) else {
        return;
    };
    #[cfg(target_os = "macos")]
    cases::run(&case);
    #[cfg(not(target_os = "macos"))]
    panic!("GPU case {case} in a child on a host without Metal");
}

/// The time of a finished render is what the renderer's probe records of
/// its command buffer, to the bit, at every call; the tokens of two renders
/// each have their own.
///
/// Catches: another command buffer's time, as the last one committed; a
/// time in other units; one that changes from call to call.
#[test]
fn the_drivers_time() {
    run_in_child("image_times/the_drivers_time", TIMEOUT);
}

/// While a long render runs there is no time, and asking waits for nothing,
/// reads nothing and makes no encoder; when it has finished there is one.
/// The case is repeated, and must have seen the render run.
///
/// Catches: a wait in the call; a time of 0, or one read before the end, for
/// a render that runs.
#[test]
fn no_time_and_no_wait_while_it_runs() {
    run_in_child("image_times/no_time_and_no_wait_while_it_runs", TIMEOUT);
}

/// A render without a damaged tile took no time. It says so at once, also
/// while a render before it still runs: it has nothing to wait for.
///
/// Catches: `None` for ever, which would leave a frame's cost pending; the
/// time of the last command buffer; an answer that waits for the renders
/// before it.
#[test]
fn nothing_to_render_took_no_time() {
    run_in_child("image_times/nothing_to_render_took_no_time", TIMEOUT);
}

#[cfg(target_os = "macos")]
mod cases {
    use objc2::rc::autoreleasepool;
    use spinext_core::{
        Color, FillRule, Frame, ImageId, ImageKind, Rect, Renderer, SurfaceSize, TileSize,
    };
    use spinext_metal::images::ImageRender;
    use spinext_metal::metal::{MTLCreateSystemDefaultDevice, Tally, tally};
    use spinext_metal::renderer::MetalRenderer;
    use spinext_metal::renderer::testing::Hooks;

    use super::harness::{NO_DEVICE, PASSED};
    use super::image_cases::{desc, whole};
    use super::stage_check::{fill, instance, rect};

    pub fn run(case: &str) {
        if MTLCreateSystemDefaultDevice().is_none() {
            println!("{NO_DEVICE}");
            return;
        }
        autoreleasepool(|_| match case.strip_prefix("image_times/").unwrap_or("") {
            "the_drivers_time" => drivers_time(),
            "no_time_and_no_wait_while_it_runs" => while_it_runs(),
            "nothing_to_render_took_no_time" => nothing(),
            _ => panic!("unknown GPU case {case}"),
        });
        println!("{PASSED}: {case}");
    }

    /// The side of the images.
    const SIDE: u32 = 2048;
    const SIZE: SurfaceSize = SurfaceSize::new(SIDE, SIDE);
    /// The repetitions of the case that needs a render running.
    const REPS: usize = 4;

    /// A renderer, an image and a frame of `n` boxes over all of it.
    fn scene(n: usize) -> (MetalRenderer, ImageId, Frame) {
        let mut r = MetalRenderer::new().expect("a Metal device");
        let image = r.create_image(desc(SIDE, SIDE, ImageKind::Color)).unwrap();
        let side = SIDE as i32;
        let all = fill(rect(-1, -1, side + 1, side + 1), FillRule::NonZero);
        let all = r.rasterize(&all).expect("a box");
        let mut frame = Frame::new(SIZE, Color::new(10, 20, 30, 255));
        let color = Color::new(230, 40, 160, 255);
        // Of opacity 230, so that none hides those under it.
        frame.instances = vec![instance(all, 0, 0, color, 0); n];
        (r, image, frame)
    }

    fn render(r: &mut MetalRenderer, frame: &Frame, damage: &[Rect], into: ImageId) -> ImageRender {
        r.render_to_image(frame, TileSize::T16, damage, into)
            .expect("the render")
    }

    fn drivers_time() {
        let (mut r, image, long) = scene(40);
        r.set_probe(false).expect("no stages are sampled");
        let mut short = long.clone();
        short.instances = vec![whole(long.instances[0].raster, Color::WHITE, 255)];
        let all = [Rect::of_surface(SIZE)];
        let tokens = [&long, &short].map(|frame| render(&mut r, frame, &all, image));
        tokens.iter().for_each(ImageRender::wait);
        let times: Vec<f64> = tokens
            .iter()
            .map(|t| t.gpu_seconds().unwrap().unwrap())
            .collect();
        let again: Vec<f64> = tokens
            .iter()
            .map(|t| t.gpu_seconds().unwrap().unwrap())
            .collect();
        assert_eq!(times, again);
        let probed = r.take_render_times();
        let probed: Vec<f64> = probed.iter().map(|t| t.gpu_seconds).collect();
        assert_eq!(times, probed);
        assert!(times.iter().all(|t| *t > 0.0), "{times:?}");
        assert_ne!(times[0], times[1], "one for both");
    }

    fn while_it_runs() {
        let (mut r, image, frame) = scene(300);
        let mut seen_running = 0;
        for _ in 0..REPS {
            let token = render(&mut r, &frame, &[Rect::of_surface(SIZE)], image);
            let start = tally();
            let asked = token.gpu_seconds();
            let used = tally().since(start);
            assert_eq!(used, Tally::default(), "asking");
            if !token.is_complete() {
                assert_eq!(asked, Ok(None), "it still runs");
                seen_running += 1;
            }
            token.wait();
            assert!(token.gpu_seconds().unwrap().is_some_and(|s| s > 0.0));
        }
        assert!(seen_running > 0, "never seen running in {REPS}");
    }

    fn nothing() {
        let (mut r, image, frame) = scene(300);
        let mut seen_running = 0;
        for _ in 0..REPS {
            let before = render(&mut r, &frame, &[Rect::of_surface(SIZE)], image);
            let token = render(&mut r, &frame, &[], image);
            assert_eq!(token.gpu_seconds(), Ok(Some(0.0)));
            seen_running += usize::from(before.gpu_seconds() == Ok(None));
            before.wait();
        }
        assert!(seen_running > 0, "never seen running in {REPS}");
    }
}
