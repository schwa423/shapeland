// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The GPU times of a frame's effects (design/035, step c2), macOS only and
//! only with `SPINEXT_REQUIRE_METAL=1` (otherwise a skip line and a pass;
//! with it a Metal device is required). No test compares a time with
//! another length of time: they are of whom they are, there once each, and
//! the driver's.

#![cfg(target_os = "macos")]

mod cost_scene;

use std::time::{Duration, Instant};

use cost_scene::{BLUR, BLURS, PANEL, PANELS, Scene};
use shapeland_effects::{FrameCost, Kernel, TexelRect as Texels, Timed, Times};
use spinext_core::{Color, Frame, ImageDesc, ImageId, ImageKind, Rect, Renderer, SurfaceSize};
use spinext_effects::{BlurJob, CostError, MetalPasses, PassKind, Passes, ShadowJob};
use spinext_metal::metal::tally;
use spinext_metal::renderer::MetalRenderer;

/// A renderer with its passes; `None`, and a line that says so, without
/// `SPINEXT_REQUIRE_METAL=1`.
fn metal(test: &str) -> Option<(MetalRenderer, MetalPasses)> {
    if !std::env::var("SPINEXT_REQUIRE_METAL").is_ok_and(|v| v == "1") {
        eprintln!("SKIPPED: {test}: set SPINEXT_REQUIRE_METAL=1 to run it");
        return None;
    }
    let mut r = MetalRenderer::new().expect("a Metal device");
    let passes = MetalPasses::new(&mut r).expect("the kernels compile");
    Some((r, passes))
}

/// Asks until something is told, for at most 20 s.
fn told(passes: &mut MetalPasses) -> Result<Vec<FrameCost>, CostError> {
    let start = Instant::now();
    loop {
        let told = passes.take_costs();
        if told != Ok(Vec::new()) {
            return told;
        }
        assert!(start.elapsed() < Duration::from_secs(20), "nothing told");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// The names and the times of a frame whose times are known.
fn times(cost: &FrameCost) -> (Vec<Timed>, Vec<f64>) {
    match &cost.times {
        Times::Known(times) => times.iter().map(|t| (t.of, t.seconds)).unzip(),
        other => panic!("frame {}: {other:?}", cost.frame),
    }
}

/// What a first frame of the scene commits, in that order.
const FIRST: [Timed; 4] = [
    Timed::FragmentRender {
        node: BLUR,
        session: BLURS,
    },
    Timed::Blur {
        node: BLUR,
        session: BLURS,
    },
    Timed::SecondRender {
        node: PANEL,
        session: PANELS,
    },
    Timed::Blur {
        node: PANEL,
        session: PANELS,
    },
];

/// A frame that is asked for is told of with its work when it is made, and
/// with its times later, under its number and by node and session. The
/// blurs' times are those that `take_times` reads from the same command
/// buffers. A frame of hits has no times at once. Frames before and after,
/// not asked for, are never told of.
///
/// Catches: a time under the next frame's number or another node's name; a
/// second render not timed; a time that is not its command buffer's; a frame
/// recorded that nobody asked for; the copies of a cut, or the clip's second
/// render, left out.
#[test]
fn times_belong_to_their_frame_and_node() {
    let Some((mut r, mut passes)) = metal("times_belong_to_their_frame_and_node") else {
        return;
    };
    let mut scene = Scene::new(&mut passes.on(&mut r));
    assert_eq!(passes.end_frame(Vec::new()), None);

    passes.set_timed(true);
    passes.start_frame(41);
    let work = scene.step(&mut passes.on(&mut r)).work;
    let made = passes.end_frame(work.clone()).expect("a frame started");
    assert_eq!((made.frame, &made.work), (41, &work));
    assert_eq!(made.times, Times::Pending);
    let known = told(&mut passes).unwrap();
    assert_eq!(known.len(), 1);
    assert_eq!((known[0].frame, &known[0].work), (41, &work));
    let (of, seconds) = times(&known[0]);
    assert_eq!(of, FIRST);
    assert!(seconds.iter().all(|s| *s > 0.0), "{seconds:?}");
    let buffers = passes.take_times().unwrap();
    let blurs: Vec<f64> = buffers.iter().map(|t| t.gpu_seconds).collect();
    assert_eq!(blurs, [seconds[1], seconds[3]]);
    assert!(buffers.iter().all(|t| t.kind == PassKind::Blur));
    passes.set_timed(false);

    passes.start_frame(42);
    let work = scene.step(&mut passes.on(&mut r)).work;
    let hit = passes.end_frame(work).unwrap();
    assert_eq!((hit.frame, hit.times), (42, Times::Known(Vec::new())));

    // Not asked for: all is made again.
    scene.blur.sigma = [9.0; 2];
    let unasked = scene.step(&mut passes.on(&mut r));
    assert!(unasked.log.passes() > 0);
    drain(&mut r);
    assert_eq!(passes.take_costs(), Ok(Vec::new()));

    passes.start_frame(43);
    scene.blur.clip = Rect::new(64, 0, 160, 120);
    let cut = scene.step(&mut passes.on(&mut r));
    assert!(cut.log.copies > 0);
    passes.end_frame(cut.work).unwrap();
    let known = told(&mut passes).unwrap();
    assert_eq!((known.len(), known[0].frame), (1, 43));
    let (of, _) = times(&known[0]);
    let copies = of.iter().filter(|of| **of == Timed::Copies).count();
    assert_eq!(copies as u64, cut.log.copies, "{of:?}");
    assert!(!of.contains(&FIRST[0]), "nothing of it is rendered: {of:?}");
    scene.close(&mut passes.on(&mut r));
}

/// Waits for all that was committed.
fn drain(r: &mut MetalRenderer) {
    let last = r.image_pass(&[], &[]).expect("no image").commit();
    r.wait_until(last);
}

/// Asking for a frame's cost makes the passes, the command encoders and the
/// waits that not asking makes. Two renderers draw the same four scenes, one
/// after the other, and one is asked every time.
///
/// The scenes are compared by their place and not with each other: a renderer
/// makes some things once, and one encoder more in every other scene, by what
/// the scenes before it left in its pools, asked or not.
///
/// Catches: a command buffer waited for to be timed; a pass, or a command
/// encoder, that only frames asked for have.
#[test]
fn asking_makes_no_pass_and_no_wait() {
    let used = |is_asked: bool| {
        let (mut r, mut passes) = metal("asking_makes_no_pass_and_no_wait")?;
        let scenes = (0..4).map(|frame| {
            let mut scene = Scene::new(&mut passes.on(&mut r));
            // So that no frame waits for the one before.
            drain(&mut r);
            let start = tally();
            if is_asked {
                passes.start_frame(frame);
            }
            let step = scene.step(&mut passes.on(&mut r));
            assert_eq!(passes.end_frame(step.work).is_some(), is_asked);
            let _ = passes.take_costs().unwrap();
            let used = tally().since(start);
            scene.close(&mut passes.on(&mut r));
            (step.log, used.encoders, used.waits)
        });
        Some(scenes.collect::<Vec<_>>())
    };
    let Some(unasked) = used(false) else {
        return;
    };
    assert!(unasked.iter().all(|(log, ..)| log.passes() > 0));
    assert_eq!(used(true), Some(unasked));
}

/// All shadows of a call have one time, for the kind. A blur that nobody
/// said the node of is an error and no time without a name, and the frame
/// after it is told as ever. A render that damages nothing has no time: its
/// frame has nothing to wait for.
///
/// Catches: a time for each shadow, by a division; a time left out in
/// silence; a time of 0 for what was not done.
#[test]
fn one_time_for_all_shadows_and_none_without_a_name() {
    let test = "one_time_for_all_shadows_and_none_without_a_name";
    let Some((mut r, mut passes)) = metal(test) else {
        return;
    };
    let mut image = |kind| {
        let desc = ImageDesc {
            width: 64,
            height: 64,
            kind,
        };
        r.create_image(desc).unwrap()
    };
    let shadows = [ImageKind::Coverage; 3].map(&mut image);
    let [input, output] = [ImageKind::Color; 2].map(&mut image);
    let shadow = |image: ImageId| ShadowJob {
        image,
        corner: [16.0; 2],
        size: [32.0; 2],
        radius: 4.0,
        sigma: 4.0,
        level: 0,
    };

    passes.start_frame(1);
    let on = &mut passes.on(&mut r);
    let blur = BlurJob {
        input,
        input_at: [0, 0],
        output,
        output_at: [0, 0],
        kernel: Kernel {
            sigma: [2.0; 2],
            level: 0,
        },
        texels: vec![Texels(shapeland_damage::PixelRect::new(8, 8, 40, 40))],
    };
    on.blur(&blur).unwrap();
    passes.end_frame(Vec::new()).unwrap();
    passes.start_frame(2);
    let on = &mut passes.on(&mut r);
    on.shadows(&shadows.map(shadow)).unwrap();
    passes.end_frame(Vec::new()).unwrap();

    let error = told(&mut passes).expect_err("a blur of nobody's");
    assert_eq!(error.frame, 1, "{error}");
    let known = told(&mut passes).unwrap();
    assert_eq!((known.len(), known[0].frame), (1, 2));
    assert_eq!(times(&known[0]).0, [Timed::Shadows]);

    passes.start_frame(3);
    let mut nothing = Frame::new(SurfaceSize::new(64, 64), Color::TRANSPARENT);
    nothing.damage.clear();
    let on = &mut passes.on(&mut r);
    on.render_fragment(&nothing, input).unwrap();
    let cost = passes.end_frame(Vec::new()).unwrap();
    assert_eq!(cost.times, Times::Known(Vec::new()));
    for image in shadows.into_iter().chain([input, output]) {
        r.release_image(image).unwrap();
    }
}

/// A frame that ends in an error after a part of it was committed is given
/// up: it is never told of, no more than the frames behind it that nobody
/// asked for, and the next frame asked for has its own times alone.
///
/// Catches: a frame given up that still records; what it had committed told
/// with the next one.
#[test]
fn a_frame_given_up_is_never_told_of() {
    let Some((mut r, mut passes)) = metal("a_frame_given_up_is_never_told_of") else {
        return;
    };
    let mut scene = Scene::new(&mut passes.on(&mut r));
    passes.start_frame(1);
    let made = scene.step(&mut passes.on(&mut r));
    assert!(made.log.passes() > 0);
    passes.give_up_frame();
    scene.blur.sigma = [9.0; 2];
    let unasked = scene.step(&mut passes.on(&mut r));
    assert!(unasked.log.passes() > 0);
    assert_eq!(passes.end_frame(unasked.work), None);
    drain(&mut r);
    assert_eq!(passes.take_costs(), Ok(Vec::new()));

    // Another scene has nothing kept: a first frame.
    let mut other = Scene::new(&mut passes.on(&mut r));
    passes.start_frame(3);
    let step = other.step(&mut passes.on(&mut r));
    passes.end_frame(step.work).expect("a frame started");
    let known = told(&mut passes).unwrap();
    assert_eq!((known.len(), known[0].frame), (1, 3));
    assert_eq!(times(&known[0]).0, FIRST);
    scene.close(&mut passes.on(&mut r));
    other.close(&mut passes.on(&mut r));
}
