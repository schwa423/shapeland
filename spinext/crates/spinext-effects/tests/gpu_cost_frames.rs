// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Whose the GPU times of many frames in flight are (design/035, section 2),
//! macOS only and only with `SPINEXT_REQUIRE_METAL=1` (otherwise a skip line
//! and a pass; with it a Metal device is required). The scene and the
//! account of what was asked for are `cost_world`'s. No test compares a time
//! with another length of time: each is held to the bit to what the driver
//! says of the command buffer that was committed for it, which the
//! renderer's probe and `take_times` record in commit order.

#![cfg(target_os = "macos")]

mod cost_world;

use std::time::{Duration, Instant};

use cost_world::{Call, Recorder, SHADES, Shared, World};
use shapeland_effects::{FrameCost, PassSeconds, Timed, Times};
use spinext_effects::{MetalPasses, PassKind, Passes};
use spinext_metal::renderer::MetalRenderer;
use spinext_metal::renderer::testing::Hooks;
use spinext_testkit::rng::Rng;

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

fn is_render(of: Timed) -> bool {
    matches!(
        of,
        Timed::SecondRender { .. } | Timed::FragmentRender { .. }
    )
}

/// 90 frames of a scene that changes at random, none waited for. Of some no
/// cost is asked, and some are asked for and given up. Costs are taken now
/// and then for 30 frames and then not at all for 60, which leaves more
/// command buffers untaken than a queue has running at once (64). Every
/// frame ended is told of once with its times, in order: one time for each
/// call that had something to do, in the order of the calls, named as the
/// design has it, and the very one of its command buffer. The shadows of
/// both sessions have one.
///
/// Catches: a time that slips to the next frame, node or session, or that is
/// read of the last command buffer; a frame not asked for told in another's
/// place; a second render without a time; a time for each shadow; a queue
/// that stops because command buffers are kept.
#[test]
fn each_time_is_that_of_its_own_command_buffer() {
    let Some((mut r, mut passes)) = metal("each_time_is_that_of_its_own_command_buffer") else {
        return;
    };
    r.set_probe(false).expect("no stages are sampled");
    passes.set_timed(true);
    let log = Shared::default();
    let mut world = World::new(&mut passes.on(&mut r));
    let mut rng = Rng::new(0x2035);

    // The frames ended, without their times yet, and every call in commit
    // order with the place of its frame among them.
    let mut ended: Vec<FrameCost> = Vec::new();
    let mut commits: Vec<(Option<usize>, Timed)> = Vec::new();
    let mut told: Vec<FrameCost> = Vec::new();
    let (mut untaken, mut given_up) = (0, 0);
    for frame in 0..90u64 {
        let (is_asked, is_ended) =
            [(true, true), (true, false), (false, false)][[0, 0, 0, 0, 0, 1, 2, 2][rng.below(8)]];
        if is_asked {
            passes.start_frame(frame);
        }
        let step = {
            let mut on = passes.on(&mut r);
            world.step(&mut Recorder::new(&mut on, &log)).unwrap()
        };
        let calls: Vec<Timed> = {
            let calls = std::mem::take(&mut log.borrow_mut().calls);
            calls.iter().map(Call::timed).collect()
        };
        if is_ended {
            let made = passes.end_frame(step.work.clone()).expect("it was started");
            assert_eq!((made.frame, &made.work), (frame, &step.work));
            for shade in SHADES {
                assert!(made.work.iter().any(|w| w.node == shade));
            }
            if calls.is_empty() {
                assert_eq!(made.times, Times::Known(Vec::new()), "frame {frame}");
            } else {
                assert_eq!(made.times, Times::Pending, "frame {frame}");
            }
        }
        given_up += usize::from(is_asked && !is_ended && !calls.is_empty());
        let place = (is_ended && !calls.is_empty()).then(|| {
            ended.push(FrameCost {
                frame,
                work: step.work,
                times: Times::Pending,
            });
            ended.len() - 1
        });
        if frame < 30 {
            if rng.below(4) == 0 {
                told.extend(passes.take_costs().unwrap());
            }
        } else if place.is_some() {
            untaken += calls.len();
        }
        commits.extend(calls.into_iter().map(|of| (place, of)));
        world.change(&mut rng);
    }
    assert!(untaken > 64, "only {untaken} command buffers untaken");
    assert!(given_up > 0, "no frame was given up");

    let last = r.image_pass(&[], &[]).expect("no image").commit();
    r.wait_until(last);
    told.extend(passes.take_costs().unwrap());
    assert_eq!(passes.take_costs(), Ok(Vec::new()), "all was finished");

    let buffers = passes.take_times().unwrap();
    let renders = r.take_render_times();
    let (mut buffers, mut renders) = (buffers.iter(), renders.iter());
    let mut times: Vec<Vec<PassSeconds>> = vec![Vec::new(); ended.len()];
    for (place, of) in commits {
        let seconds = if is_render(of) {
            renders.next().expect("a render probed").gpu_seconds
        } else {
            let buffer = buffers.next().expect("a pass timed");
            let kind = match of {
                Timed::Shadows => PassKind::Shadows,
                Timed::Copies => PassKind::Copy,
                _ => PassKind::Blur,
            };
            assert_eq!(buffer.kind, kind, "{of:?}");
            buffer.gpu_seconds
        };
        if let Some(place) = place {
            times[place].push(PassSeconds { of, seconds });
        }
    }
    assert!(buffers.next().is_none() && renders.next().is_none());
    for (cost, times) in ended.iter_mut().zip(times) {
        cost.times = Times::Known(times);
    }
    assert_eq!(told, ended);
    let of: Vec<Timed> = ended.iter().flat_map(names).collect();
    let has = |is: fn(&Timed) -> bool| of.iter().any(is);
    assert!(has(|of| *of == Timed::Shadows), "shadows were made");
    assert!(has(|of| *of == Timed::Copies), "texels were copied");
    assert!(has(|of| matches!(of, Timed::SecondRender { .. })));
    assert!(has(|of| matches!(of, Timed::FragmentRender { .. })));
    world.close(&mut passes.on(&mut r));
}

/// What the times of a frame are of.
fn names(cost: &FrameCost) -> Vec<Timed> {
    match &cost.times {
        Times::Known(times) => times.iter().map(|t| t.of).collect(),
        other => panic!("frame {}: {other:?}", cost.frame),
    }
}

/// A frame's times come also after its images and rasters are released and
/// the renderer is gone, as when a display is closed with frames in flight.
///
/// Catches: a time that is asked of the renderer; one that is never told
/// because nobody commits after it.
#[test]
fn times_come_after_the_renderer_is_gone() {
    let Some((mut r, mut passes)) = metal("times_come_after_the_renderer_is_gone") else {
        return;
    };
    let mut world = World::new(&mut passes.on(&mut r));
    passes.start_frame(7);
    let step = world.step(&mut passes.on(&mut r)).unwrap();
    passes.end_frame(step.work.clone()).expect("it was started");
    world.close(&mut passes.on(&mut r));
    drop(r);
    let start = Instant::now();
    let told = loop {
        let told = passes.take_costs().unwrap();
        if !told.is_empty() {
            break told;
        }
        assert!(start.elapsed() < Duration::from_secs(20), "nothing told");
        std::thread::sleep(Duration::from_millis(1));
    };
    assert_eq!((told.len(), told[0].frame), (1, 7));
    assert_eq!(told[0].work, step.work);
    // Three blurs and two panels, a render and a blur each, and the shadows.
    assert_eq!(names(&told[0]).len(), 11);
}
