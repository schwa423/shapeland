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

#[cfg(target_os = "macos")]
mod cases {
    use std::collections::BTreeMap;

    use spinext_core::limits::{MAX_DAMAGE_RECTS, MAX_RECT_COORDINATE};
    use spinext_core::{Error, Frame, Rect, Renderer, Target, TileSize};
    use spinext_cpu::CpuRenderer;
    use spinext_metal::metal::MTLCreateSystemDefaultDevice;
    use spinext_metal::renderer::MetalRenderer;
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
}
