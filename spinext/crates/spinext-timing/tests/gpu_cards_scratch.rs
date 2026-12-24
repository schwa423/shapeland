// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the scene `cards` holds on `metal` while its panel's sigma rises and
//! falls (design/022, step e6, with the rulings of its brief), macOS only
//! and only with `SPINEXT_REQUIRE_METAL=1` (otherwise a skip line and a
//! pass; with it a Metal device is required).

#![cfg(target_os = "macos")]

use shapeland_effects::Limits;
use spinext_core::SurfaceSize;
use spinext_effects::{MetalPasses, Passes};
use spinext_metal::renderer::MetalRenderer;
use spinext_timing::cards::Cards;
use spinext_timing::cards::panel::PERIOD;
use spinext_timing::cards::play::Player;

const REQUIRE_VAR: &str = "SPINEXT_REQUIRE_METAL";

/// Every third frame of the panel's rise and fall of sigma and of as much
/// before and after: the images as allocated and the scratch are within the
/// allowance, and the scratch changes its size in at most a quarter of the
/// frames in which sigma changes.
///
/// The scene does not come near its allowance, so the first is a check
/// against holding ever more and not one of what yields to what. For that
/// the panel must be hidden and the limits small, which only the unit tests
/// of `Player` can do.
///
/// Catches: a new scratch buffer for nearly every frame of the rise, as the
/// demo would have it; scratch or levels of past frames that add up.
#[test]
fn gpu_scratch_does_not_follow_sigma() {
    if std::env::var(REQUIRE_VAR).map_or(true, |v| v != "1") {
        eprintln!("SKIPPED: gpu_scratch_does_not_follow_sigma: set {REQUIRE_VAR}=1 to run it");
        return;
    }
    let size = SurfaceSize::new(1280, 800);
    let cards = Cards::new(size);
    let sigma = |f: u64| cards.panel(f).sigma;
    let moving: Vec<u64> = (1..PERIOD).filter(|f| sigma(*f) != sigma(f - 1)).collect();
    let (first, last) = (moving[0], moving[moving.len() - 1]);

    let mut r = MetalRenderer::new().expect("a Metal device");
    let mut passes = MetalPasses::new(&mut r).expect("the kernels compile");
    let on = &mut passes.on(&mut r);
    let mut player = Player::with_panel(on, size).unwrap();
    let area = 4 * u64::from(size.width) * u64::from(size.height);
    let allowance = area * u64::from(Limits::DEFAULT.display_areas);
    let (mut frames, mut changes) = (0, 0);
    let mut before: Option<(f64, u64)> = None;
    for f in (first.saturating_sub(30)..last + 30).step_by(3) {
        player.build_on(on, f).unwrap();
        player.release(on.renderer()).unwrap();
        let scratch = on.log().scratch_bytes;
        let panel = player.blurs().expect("a panel").bytes();
        assert!(panel > 0 && scratch > 0, "frame {f}: the panel is drawn");
        let held = panel + scratch + player.shadows().bytes();
        assert!(held <= allowance, "frame {f}: {held} of {allowance} bytes");
        if let Some((sigma_then, scratch_then)) = before {
            frames += u64::from(sigma_then != sigma(f));
            changes += u64::from(scratch_then != scratch);
        }
        before = Some((sigma(f), scratch));
    }
    assert!(frames >= 40, "sigma changes in {frames} frames");
    assert!(4 * changes <= frames, "{changes} sizes in {frames} frames");
    player.close_on(on).unwrap();
}
