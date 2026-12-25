// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The panel's blur and the cards' shadows hold no more than the display's
//! allowance together, scratch included.

use spinext_cpu::CpuRenderer;
use spinext_effects::CpuPasses;

use super::*;
use crate::cards::Motion;
use crate::cards::shadow::RoundRect;

/// Makes every card a square of `side` pixels that stands still, whose
/// shadow, of sigma 1, has an image of `side` + 6 texels a side.
fn resize(player: &mut Player, side: f64) {
    for card in &mut player.cards.still {
        card.motion = Motion::Rest;
        card.position = [40.0, 40.0];
        card.outline = RoundRect {
            size: [side; 2],
            radius: 0.0,
        };
        card.shadow.caster = card.outline;
        card.shadow.offset = [0.0; 2];
        card.shadow.sigma = 1.0;
        card.shadow_opacity = 255;
    }
}

/// Builds a frame with `panel` in it, and gives the bytes that the shadows'
/// images, the levels of the panel's blur and the scratch then have.
fn show(player: &mut Player, on: &mut dyn Passes, panel: &Panel) -> [u64; 3] {
    player.build_with(on, 0, panel, [0, 0]).unwrap();
    player.release(on.renderer()).unwrap();
    let levels = player.blurs().unwrap().bytes();
    [player.shadows.bytes(), levels, on.log().scratch_bytes]
}

/// While the panel is hidden the shadows grow, until there is no room for
/// the scratch, for one level and for the other. In the frame that shows
/// the panel again they are hidden, and then sigma falls while they are
/// drawn. What is drawn has its bytes, and what is hidden keeps only what
/// that leaves.
///
/// Catches: scratch not counted, or kept while a level goes; the levels
/// measured against the shadows as they were before the frame; an image's
/// rounding not counted; scratch of a larger sigma kept beside a drawn
/// panel.
#[test]
fn the_hidden_make_room_for_the_drawn() {
    let size = SurfaceSize::new(256, 256);
    let mut r = CpuRenderer::new();
    let mut passes = CpuPasses::new();
    let on = &mut passes.on(&mut r);
    let mut player = Player::with_panel(on, size).unwrap();
    player.limits.display_areas = 1;
    let allowance = 4 * 256 * 256;
    let shown = player.cards.panel(0);
    let mut hidden = shown.clone();
    hidden.opacity = 0;

    // Sigma 2.4 over 80 by 71 pixels, m = 0, reach 8. Level one is 98 by 89
    // texels in an image of 112 by 96, level two 114 by 105 in one of 144
    // by 128, and the first direction 98 by 105.
    let [one, two, scratch] = [4 * 112 * 96, 4 * 144 * 128, 8 * 98 * 105];
    let few = 15 * 10 * 10;
    resize(&mut player, 4.0);
    assert_eq!(show(&mut player, on, &shown), [few, one + two, scratch]);
    // Nothing else changes: all that was held fits, and stays.
    assert_eq!(show(&mut player, on, &hidden), [few, one + two, scratch]);

    // At 104 there is room for both regions, but not for their images.
    for (side, levels) in [(94u32, one + two), (104, one), (130, 0)] {
        resize(&mut player, f64::from(side - 6));
        let images = 15 * u64::from(side * side);
        assert!(images + levels <= allowance);
        let held = show(&mut player, on, &hidden);
        assert_eq!(held, [images, levels, 0], "{side}");
        assert_eq!(player.counts().shadows, 15);
    }

    for card in &mut player.cards.still {
        card.shadow_opacity = 0;
    }
    // Three images of 130 by 130 fit beside the panel.
    let held = show(&mut player, on, &shown);
    assert_eq!(held, [3 * 130 * 130, one + two, scratch]);

    // Sigma 1 needs 59,840 bytes of scratch, which would fit.
    let mut sharper = shown.clone();
    sharper.sigma = 1.0;
    resize(&mut player, 78.0);
    let [images, levels, scratch] = show(&mut player, on, &sharper);
    assert_eq!([images, scratch], [15 * 84 * 84, 0]);
    assert!(levels > 0, "the panel is drawn");
    assert!(images + levels <= allowance, "{images} and {levels}");
    player.close_on(on).unwrap();
}

/// The same with the glass panel, whose images and scratch are counted
/// too: the blurred panel is hidden while the shadows grow, and then the
/// glass falls back while they do and the panel is drawn. What is hidden is
/// held only within the allowance, and stays while there is room beside what
/// is drawn, that "counted as if everything missed" (section 4).
///
/// The glass falls back under an area that the display's owner sets. It is
/// served first, so it must need more than the panel. By hand: the glass is
/// 72 by 64 with a reach of 9 at sigma 2.8, its input 92 by 84 texels, 7728.
/// The panel is 80 by 71. At sigma 0.6 its reach is 2, which it is grown by
/// for what it shows and again for what it reads, with a texel between: 90
/// by 81, 7290. At its own sigma it would need more than the glass.
///
/// Catches: the glass's bytes left out of the room for the others; its
/// images' rounding not counted; its levels kept past the allowance once it
/// is not drawn; what is hidden let go too early.
#[test]
fn the_hidden_make_room_for_the_glass() {
    let size = SurfaceSize::new(256, 256);
    let mut r = CpuRenderer::new();
    let mut passes = CpuPasses::new();
    let on = &mut passes.on(&mut r);
    let mut player = Player::with_glass(on, size).unwrap();
    player.limits.display_areas = 1;
    let allowance = 4 * 256 * 256;
    let glass = |player: &Player| player.backdrops().unwrap().bytes();

    for is_glass_drawn in [true, false] {
        let mut shown = player.cards.panel(0);
        if !is_glass_drawn {
            shown.sigma = 0.6;
        }
        let mut hidden = shown.clone();
        hidden.opacity = 0;
        let area = (!is_glass_drawn).then_some(7290);
        let panel = if is_glass_drawn { &hidden } else { &shown };
        let (mut kept, mut gone) = (0, 0);
        // The scratch of what is drawn, all of it made anew.
        player.limits.area = area;
        player.limits.display_areas = 6;
        player.drop_kept_on(on).unwrap();
        on.release_scratch();
        let [_, levels, needed] = show(&mut player, on, panel);
        assert!(needed > 0);
        let drawn = [glass(&player) > 0, levels > 0];
        assert_eq!(drawn, [is_glass_drawn, !is_glass_drawn]);
        for side in 10..120u32 {
            // All held anew, as without shadows.
            player.limits.area = None;
            player.limits.display_areas = 6;
            resize(&mut player, 1.0);
            player.drop_kept_on(on).unwrap();
            show(&mut player, on, &shown);
            let all = player.blurs().unwrap().bytes() + glass(&player);

            player.limits.area = area;
            player.limits.display_areas = 1;
            resize(&mut player, f64::from(side));
            let [images, levels, scratch] = show(&mut player, on, panel);
            if player.counts().shadows < 15 {
                break;
            }
            let held = images + levels + glass(&player) + scratch;
            let spare = if is_glass_drawn {
                levels
            } else {
                glass(&player)
            };
            assert!(held <= allowance || spare == 0, "{side}: {held}, {spare}");
            if levels + glass(&player) == all {
                kept += 1;
            } else {
                let whole = images + all + needed;
                assert!(whole > allowance, "{side}: all fits, with {whole}");
                gone += 1;
            }
        }
        assert!(kept > 0 && gone > 0, "{kept} and {gone}");
    }
    player.close_on(on).unwrap();
}
