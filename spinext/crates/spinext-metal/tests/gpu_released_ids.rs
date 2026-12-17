// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Raster ids once released, as a case of the GPU harness (`harness`,
//! described in `gpu.rs`): in a child process under API and shader
//! validation, killed at its timeout, run only when
//! `SPINEXT_REQUIRE_METAL=1` is set (D-21) and otherwise printing a skip
//! line and passing.
//!
//! A released id is unknown to every call that takes one: frame
//! validation in `render` and `render_in_place` (as an instance's raster
//! and as a group's clip), `raster_value` and a second `release`; an id
//! never issued is unknown as well, and an id still held renders.

mod harness;
mod stage_check;

use std::env;
use std::time::Duration;

use harness::{CASE_VAR, run_in_child};

/// A few renders of small rectangles: seconds in debug under shader
/// validation, with a wide margin.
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

/// A released id is unknown to frame validation in `render` and
/// `render_in_place` (`UnknownRaster` naming the instance,
/// `UnknownGroupClipRaster` naming the group), to `raster_value` and to
/// `release`; an id never issued is unknown too; the id still held
/// renders before and after.
///
/// Mutation checked: with `release` leaving the id's header slot in
/// place (no `RELEASED` written), this case fails: the render of a frame
/// naming the released id returns `Ok(())` where `UnknownRaster` is
/// expected.
#[test]
fn a_released_id_is_unknown() {
    run_in_child("released_ids/unknown", TIMEOUT);
}

#[cfg(target_os = "macos")]
mod cases {
    use spinext_core::{
        Color, Error, FillRule, Frame, Group, GroupClip, RasterId, Rect, Renderer, SurfaceSize,
        Target, TileSize,
    };
    use spinext_metal::metal::MTLCreateSystemDefaultDevice;
    use spinext_metal::renderer::MetalRenderer;

    use super::harness::{NO_DEVICE, PASSED};
    use super::stage_check::{fill, instance, rect};

    /// The tile size of the frames.
    const TILE: TileSize = TileSize::T16;

    pub fn run(case: &str) {
        if MTLCreateSystemDefaultDevice().is_none() {
            println!("{NO_DEVICE}");
            return;
        }
        objc2::rc::autoreleasepool(|_| match case {
            "released_ids/unknown" => unknown(),
            _ => panic!("unknown GPU case {case}"),
        });
        println!("{PASSED}: {case}");
    }

    /// A frame on a 40 × 30 surface, its whole surface damaged, with one
    /// instance of each of `ids`.
    fn frame_of(ids: &[RasterId]) -> Frame {
        let size = SurfaceSize::new(40, 30);
        let mut f = Frame::new(size, Color::new(30, 30, 30, 255));
        f.instances = ids
            .iter()
            .map(|&id| instance(id, 0, 0, Color::new(0, 120, 200, 220), 0))
            .collect();
        f.damage = vec![Rect::of_surface(size)];
        f
    }

    fn unknown() {
        let mut r = MetalRenderer::new().expect("a Metal device");
        let kept = r
            .rasterize(&fill(rect(1, 1, 38, 28), FillRule::NonZero))
            .expect("rasterize");
        let gone = r
            .rasterize(&fill(rect(5, 5, 20, 20), FillRule::NonZero))
            .expect("rasterize");
        let both = frame_of(&[kept, gone]);
        let mut target = Target::new(both.size);
        r.render(&both, TILE, &mut target)
            .expect("a render of both held rasters");

        r.release(gone).expect("release");

        let unknown_instance = Err(Error::UnknownRaster {
            raster: gone,
            instance: Some(1),
        });
        assert_eq!(
            r.render(&both, TILE, &mut target),
            unknown_instance,
            "render naming the released id"
        );
        assert_eq!(
            r.render_in_place(&both, TILE, &both.damage).map(|_| ()),
            unknown_instance,
            "render_in_place naming the released id"
        );

        let mut clipped = frame_of(&[kept]);
        clipped.groups = vec![Group {
            parent: 0,
            opacity: 255,
            clip: Some(GroupClip {
                raster: gone,
                dx: 0,
                dy: 0,
            }),
        }];
        clipped.instances[0].group = 1;
        assert_eq!(
            r.render(&clipped, TILE, &mut target),
            Err(Error::UnknownGroupClipRaster {
                group: 1,
                raster: gone,
            }),
            "render with a group clipped by the released id"
        );

        let unknown = Error::UnknownRaster {
            raster: gone,
            instance: None,
        };
        assert_eq!(r.raster_value(gone).err(), Some(unknown), "raster_value");
        assert_eq!(r.release(gone), Err(unknown), "a second release");

        let never = RasterId(gone.0 + 1);
        assert_eq!(
            r.render(&frame_of(&[kept, never]), TILE, &mut target),
            Err(Error::UnknownRaster {
                raster: never,
                instance: Some(1),
            }),
            "render naming an id never issued"
        );

        r.render(&frame_of(&[kept]), TILE, &mut target)
            .expect("a render of the held raster");
    }
}
