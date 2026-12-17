// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `render_in_place`'s damage argument, as cases of the GPU harness
//! (`harness`, described in `gpu.rs`): each in a child process under API
//! and shader validation, killed at its timeout, run only when
//! `SPINEXT_REQUIRE_METAL=1` is set (D-21) and otherwise printing a skip
//! line and passing.
//!
//! - An argument with a rectangle out of range returns
//!   `DamageOutOfRange` with the rectangle's index in the argument.
//! - An argument with more rectangles than `MAX_DAMAGE_RECTS` returns
//!   `TooManyDamageRects`.
//! - A valid argument that differs from the frame's valid damage is the
//!   damage rendered: the pixels equal `cpu`'s for the frame with the
//!   argument as its damage.
//! - An argument of exactly `MAX_DAMAGE_RECTS` valid rectangles renders.
//! - A read after a later render returns that render's pixels.
//! - Reading the solid and skipped key counts leaves the last render's
//!   frame log as it was.
//!
//! In each, the frame's own damage is valid.

mod common;
mod harness;

use std::env;
use std::time::Duration;

use harness::{CASE_VAR, run_in_child};

/// A few renders of a small generated scene: under 10 s in debug under
/// shader validation, with a wide margin.
const TIMEOUT: Duration = Duration::from_secs(3 * 60);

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

/// An argument rectangle out of range is refused with its index.
///
/// Mutation checked: with the argument's range check removed from
/// `render_in_place`, this case fails (the render is not refused).
#[test]
fn argument_out_of_range() {
    run_in_child("in_place_damage/out_of_range", TIMEOUT);
}

/// An argument with too many rectangles is refused.
///
/// Mutation checked: with the argument's count check removed from
/// `render_in_place`, this case fails (the render is not refused).
#[test]
fn argument_too_many_rects() {
    run_in_child("in_place_damage/too_many", TIMEOUT);
}

/// A valid argument, not the frame's damage, is the damage rendered.
#[test]
fn argument_is_the_damage_rendered() {
    run_in_child("in_place_damage/rendered", TIMEOUT);
}

/// An argument of exactly `MAX_DAMAGE_RECTS` valid rectangles renders,
/// and the pixels equal `cpu`'s for that damage.
///
/// Mutation checked: with `render_in_place()`'s count check as
/// `damage.len() >= MAX_DAMAGE_RECTS`, this case fails (the render is
/// refused with `TooManyDamageRects`).
#[test]
fn argument_of_the_most_rects_renders() {
    run_in_child("in_place_damage/most_rects", TIMEOUT);
}

/// A read after a later render returns that render's pixels: render A
/// in place, then B (the same scene on another background) into the same
/// target buffer without waiting, then read A's pixels: B has completed
/// and the pixels are `cpu`'s for B. This follows the interim answer to
/// the owner's open choice on `InPlace`: a token's read waits for every
/// render issued into the target buffer up to the read.
///
/// Mutation checked: with `InPlace::pixels()` not calling `wait_each()`
/// (the later renders not waited for), this case fails (B not complete).
#[test]
fn a_read_after_a_later_render_returns_its_pixels() {
    run_in_child("in_place_damage/later_render", TIMEOUT);
}

/// Reading `keys_skipped()` after an in-place render that has not been
/// waited for leaves the render's frame log as it was: the wait for the
/// render is not counted in it.
///
/// Mutation checked: with `skip_stat()` calling `self.wait_all()`, this
/// case fails (the frame log's waits one more).
#[test]
fn skip_stats_leave_the_frame_log() {
    run_in_child("in_place_damage/skip_stats_log", TIMEOUT);
}

#[cfg(target_os = "macos")]
mod cases {
    use std::collections::BTreeMap;

    use spinext_core::limits::{MAX_DAMAGE_RECTS, MAX_RECT_COORDINATE};
    use spinext_core::{Color, Error, Frame, Rect, Renderer, Target, TileSize};
    use spinext_cpu::CpuRenderer;
    use spinext_metal::metal::MTLCreateSystemDefaultDevice;
    use spinext_metal::renderer::MetalRenderer;
    use spinext_metal::renderer::testing::Hooks;
    use spinext_testkit::generate::Sequence;
    use spinext_testkit::scene::FillId;

    use super::common::{generated_cases, sequence_fills};
    use super::harness::{NO_DEVICE, PASSED};

    pub fn run(case: &str) {
        if MTLCreateSystemDefaultDevice().is_none() {
            println!("{NO_DEVICE}");
            return;
        }
        objc2::rc::autoreleasepool(|_| match case {
            "in_place_damage/out_of_range" => out_of_range(),
            "in_place_damage/too_many" => too_many(),
            "in_place_damage/rendered" => rendered(),
            "in_place_damage/most_rects" => most_rects(),
            "in_place_damage/later_render" => later_render(),
            "in_place_damage/skip_stats_log" => skip_stats_log(),
            _ => panic!("unknown GPU case {case}"),
        });
        println!("{PASSED}: {case}");
    }

    /// The first generated sequence's first frame on `r`, with every fill
    /// it uses rasterized there, and its damage the whole surface.
    fn first_frame(r: &mut dyn Renderer, sequence: &Sequence) -> Frame {
        let fills: BTreeMap<FillId, _> = sequence_fills(sequence)
            .into_iter()
            .map(|(id, fill)| (id, spinext_core::prepare(&fill).expect("a valid fill")))
            .collect();
        let list: Vec<_> = fills.values().cloned().collect();
        let ids = r.rasterize_all(&list).expect("the fills rasterize");
        let ids: BTreeMap<FillId, _> = fills.keys().copied().zip(ids).collect();
        let mut frame = sequence.initial.to_frame(&ids).expect("every fill held");
        frame.damage = vec![Rect::of_surface(frame.size)];
        frame
    }

    fn out_of_range() {
        let sequence = &generated_cases()[0].sequence;
        let mut r = MetalRenderer::new().expect("a Metal device");
        let frame = first_frame(&mut r, sequence);
        let past = MAX_RECT_COORDINATE + 1;
        for rect in [
            Rect::new(0, 0, past, 8),
            Rect::new(-past, 0, 8, 8),
            Rect::new(0, 0, 8, past),
        ] {
            let damage = [Rect::new(0, 0, 8, 8), rect];
            let got = r.render_in_place(&frame, TileSize::T8, &damage).map(|_| ());
            assert_eq!(
                got,
                Err(Error::DamageOutOfRange { index: 1, rect }),
                "argument {damage:?}"
            );
        }
    }

    fn too_many() {
        let sequence = &generated_cases()[0].sequence;
        let mut r = MetalRenderer::new().expect("a Metal device");
        let frame = first_frame(&mut r, sequence);
        let damage = vec![Rect::new(0, 0, 8, 8); MAX_DAMAGE_RECTS + 1];
        let got = r.render_in_place(&frame, TileSize::T8, &damage).map(|_| ());
        assert_eq!(
            got,
            Err(Error::TooManyDamageRects {
                count: MAX_DAMAGE_RECTS + 1
            })
        );
    }

    /// The frame's damage the surface's top-left 8 × 8 pixels, the
    /// argument its bottom-right quarter: the pixels equal `cpu`'s for
    /// the frame with the argument as its damage, and differ from
    /// `cpu`'s with the frame's own.
    fn rendered() {
        let sequence = &generated_cases()[0].sequence;
        let mut cpu = CpuRenderer::new();
        let mut cpu_frame = first_frame(&mut cpu, sequence);
        let size = cpu_frame.size;
        let (w, h) = (size.width as i32, size.height as i32);
        let own = vec![Rect::new(0, 0, 8, 8)];
        let argument = [Rect::new(w / 2, h / 2, w, h)];
        for tile in TileSize::ALL {
            let what = format!("T{}", tile.pixels());
            let mut r = MetalRenderer::new().expect("a Metal device");
            let mut frame = first_frame(&mut r, sequence);
            frame.damage = own.clone();
            let token = r
                .render_in_place(&frame, tile, &argument)
                .expect("in place");
            let pixels = token.pixels();
            cpu_frame.damage = argument.to_vec();
            let mut want = Target::new(size);
            cpu.render(&cpu_frame, tile, &mut want).expect("cpu render");
            cpu_frame.damage = own.clone();
            let mut not = Target::new(size);
            cpu.render(&cpu_frame, tile, &mut not).expect("cpu render");
            assert_ne!(
                not.as_bytes(),
                want.as_bytes(),
                "{what}: the two damages give the same pixels"
            );
            assert_eq!(pixels.len(), want.as_bytes().len(), "{what}: pixel bytes");
            if let Some(at) = pixels.iter().zip(want.as_bytes()).position(|(a, b)| a != b) {
                let w = size.width as usize;
                panic!(
                    "{what}: differs from cpu at ({}, {})",
                    (at / 4) % w,
                    (at / 4) / w
                );
            }
            println!("{what}: the argument's damage rendered, equal to cpu");
        }
    }

    /// Panics naming the first pixel where `got` differs from `want`.
    #[track_caller]
    fn assert_pixels(what: &str, got: &[u8], want: &Target) {
        assert_eq!(got.len(), want.as_bytes().len(), "{what}: pixel bytes");
        if let Some(at) = got.iter().zip(want.as_bytes()).position(|(a, b)| a != b) {
            let w = want.size().width as usize;
            panic!(
                "{what}: differs from cpu at ({}, {})",
                (at / 4) % w,
                (at / 4) / w
            );
        }
    }

    /// `MAX_DAMAGE_RECTS` rectangles of one pixel each over the left half
    /// of the surface, row by row, repeating once they have covered it.
    fn most_rects() {
        let sequence = &generated_cases()[1].sequence;
        let mut cpu = CpuRenderer::new();
        let mut cpu_frame = first_frame(&mut cpu, sequence);
        let size = cpu_frame.size;
        let half = size.width as usize / 2;
        let h = size.height as usize;
        let argument: Vec<Rect> = (0..MAX_DAMAGE_RECTS)
            .map(|n| {
                let (x, y) = ((n % half) as i32, ((n / half) % h) as i32);
                Rect::new(x, y, x + 1, y + 1)
            })
            .collect();
        let mut r = MetalRenderer::new().expect("a Metal device");
        let frame = first_frame(&mut r, sequence);
        let token = r
            .render_in_place(&frame, TileSize::T8, &argument)
            .expect("MAX_DAMAGE_RECTS rectangles render");
        let pixels = token.pixels();
        cpu_frame.damage = argument;
        let mut want = Target::new(size);
        cpu.render(&cpu_frame, TileSize::T8, &mut want)
            .expect("cpu render");
        assert_pixels("MAX_DAMAGE_RECTS rectangles", &pixels, &want);
    }

    fn later_render() {
        let sequence = &generated_cases()[1].sequence;
        let mut cpu = CpuRenderer::new();
        let mut cpu_frame = first_frame(&mut cpu, sequence);
        let size = cpu_frame.size;
        let mut r = MetalRenderer::new().expect("a Metal device");
        let frame_a = first_frame(&mut r, sequence);
        let mut frame_b = frame_a.clone();
        frame_b.background = Color::new(200, 40, 90, 255);
        assert_ne!(frame_a.background, frame_b.background);
        let a = r
            .render_in_place(&frame_a, TileSize::T8, &frame_a.damage)
            .expect("A in place");
        let b = r
            .render_in_place(&frame_b, TileSize::T8, &frame_b.damage)
            .expect("B in place");
        let pixels = a.pixels();
        assert!(b.is_complete(), "B not complete after A's read");
        cpu_frame.background = frame_b.background;
        let mut want = Target::new(size);
        cpu.render(&cpu_frame, TileSize::T8, &mut want)
            .expect("cpu render");
        assert_pixels("A's read after B", &pixels, &want);
    }

    /// The largest surface the other cases use, its whole surface
    /// damaged, so the render is likely still running when the counts
    /// are read; on correct code the case does not depend on that.
    fn skip_stats_log() {
        let sequence = &generated_cases()[1].sequence;
        let mut r = MetalRenderer::new().expect("a Metal device");
        let frame = first_frame(&mut r, sequence);
        let token = r
            .render_in_place(&frame, TileSize::T8, &frame.damage)
            .expect("in place");
        let before = r.frame_log();
        let skipped = r.keys_skipped();
        assert_eq!(r.frame_log(), before, "after keys_skipped() ({skipped})");
        let solid = r.solid_keys();
        assert_eq!(r.frame_log(), before, "after solid_keys() ({solid})");
        token.wait();
    }
}
