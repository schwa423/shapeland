// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The demo's stops drawn by their damage, with the glass panel in front.

use spinext_cpu::CpuRenderer;
use spinext_effects::CpuPasses;

use super::*;
use crate::cards::show::PERIOD;

/// P8 where the cards rest, so that nothing of theirs is damaged: the
/// blurred panel's damage alone reaches the frame, and the glass, under
/// which the panel passes. Each frame drawn by its damage equals the same
/// frame of a player that let go of all before it, also when one stop
/// follows another.
///
/// Catches: the panel's damage left out of the frame or not told to the
/// glass.
#[test]
fn each_stop_is_drawn_by_its_damage() {
    let size = SurfaceSize::new(400, 300);
    let mut r = CpuRenderer::new();
    let mut passes = CpuPasses::new();
    let on = &mut passes.on(&mut r);
    let mut kept = Player::with_glass(on, size).unwrap();
    let mut anew = Player::with_glass(on, size).unwrap();
    let (mut target, mut whole) = (Target::new(size), Target::new(size));
    let half = PERIOD / 2;
    for stop in Stop::ALL {
        for f in [0, 100, 101, 150, 151, half, half + 90, half + 91] {
            kept.draw_shown(on, f, stop, TileSize::T4, &mut target)
                .unwrap();
            anew.drop_kept_on(on).unwrap();
            anew.redraw();
            anew.draw_shown(on, f, stop, TileSize::T4, &mut whole)
                .unwrap();
            assert!(target.as_bytes() == whole.as_bytes(), "{stop:?}, {f}");
        }
    }
    kept.close_on(on).unwrap();
    anew.close_on(on).unwrap();
}
