// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Five scripts over the scene's panel (design/022, step e7, measurement
//! M6): what is kept of a blur while one thing about it is animated.
//!
//! A script is a fixed list of [`Shot`]s, the same in a test and in a timing
//! block. A [`Stage`] plays them: the cards stand as in frame 0, so that all
//! that is made after the first shot is the panel's.
//!
//! All scripts are for a surface of [`SIZE`], where a unit of the page is
//! half a pixel and the panel's shapes, as in frame 0, span exactly 200 by
//! 110 pixels from its origin.

use spinext_core::{Frame, Rect, Renderer, SurfaceSize};
use spinext_effects::Passes;

use super::Cards;
use super::panel::Panel;
use super::play::Player;

/// The surface the scripts are for.
pub const SIZE: SurfaceSize = SurfaceSize::new(640, 400);

/// The panel in one frame of a script.
#[derive(Clone, Debug, PartialEq)]
pub struct Shot {
    /// The panel. Its origin is the whole pixel its first corner is in.
    pub panel: Panel,
    /// The fraction of its first corner beyond that pixel, in 256ths, x and
    /// y. Its shapes' rasters are made at it.
    pub fraction: [u8; 2],
}

/// A script. What it does not name is as in `Cards::panel(0)`, but for
/// sigma, which is 8 (m = 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Script {
    /// The opacity alone: 255, 191, 128, 64, 1, 0, 0, 1, 128, 255.
    Fade,
    /// The origin alone, by whole pixels, cut by the surface: in from the
    /// right edge, by one pixel first, then across the surface until the
    /// blur's own edge is cut at the left. (440, 200), (439, 200),
    /// (438, 200), (431, 200), (431, 207), (416, 200), (415, 200),
    /// (300, 190), (24, 24), (23, 24), (22, 24).
    Slide,
    /// The origin alone, by whole pixels, under a clip that stays: the
    /// pixels (200, 150) to (320, 250). (180, 160), (179, 160), (178, 160),
    /// (170, 160), (164, 150), (164, 150), (40, 100), (-100, 100), where
    /// nothing of it is seen, and (40, 100).
    SlideUnderClip,
    /// The position alone, by fractions and at times by whole pixels, with
    /// fractions that return. (150, 210) and 0, 64, 128 and 192 256ths of a
    /// pixel in x; (151, 210); (152, 210); (152, 210) and 64; (155, 210)
    /// and 64; the same and 128 in y; the same without; the same.
    FractionalSlide,
    /// Sigma alone: 6, 6.5, 6.6, 6.6, 9, 9.5 with m = 1, 11 and 10 with
    /// m = 2, and 9.5, 9, 9 with m = 1 again.
    Radius,
}

impl Script {
    /// Every script.
    pub const ALL: [Self; 5] = [
        Self::Fade,
        Self::Slide,
        Self::SlideUnderClip,
        Self::FractionalSlide,
        Self::Radius,
    ];

    /// Its name in a table: lower case words with `-` between them.
    pub fn name(self) -> &'static str {
        match self {
            Self::Fade => "fade",
            Self::Slide => "slide",
            Self::SlideUnderClip => "slide-under-clip",
            Self::FractionalSlide => "fractional-slide",
            Self::Radius => "radius",
        }
    }

    /// Its frames in order. The first is meant for a [`Stage`] that holds
    /// nothing.
    pub fn shots(self) -> Vec<Shot> {
        let mut panel = Cards::new(SIZE).panel(0);
        panel.sigma = 8.0;
        let still = Shot {
            panel,
            fraction: [0, 0],
        };
        let with = |change: &dyn Fn(&mut Shot)| {
            let mut shot = still.clone();
            change(&mut shot);
            shot
        };
        match self {
            Self::Fade => [255, 191, 128, 64, 1, 0, 0, 1, 128, 255]
                .map(|opacity| with(&|shot| shot.panel.opacity = opacity))
                .into(),
            Self::Slide => [
                [440, 200],
                [439, 200],
                [438, 200],
                [431, 200],
                [431, 207],
                [416, 200],
                [415, 200],
                [300, 190],
                [24, 24],
                [23, 24],
                [22, 24],
            ]
            .map(|origin| with(&|shot| shot.panel.origin = origin))
            .into(),
            Self::SlideUnderClip => [
                [180, 160],
                [179, 160],
                [178, 160],
                [170, 160],
                [164, 150],
                [164, 150],
                [40, 100],
                [-100, 100],
                [40, 100],
            ]
            .map(|origin| {
                with(&|shot| {
                    shot.panel.origin = origin;
                    shot.panel.clip = Rect::new(200, 150, 320, 250);
                })
            })
            .into(),
            Self::FractionalSlide => [
                (150, [0, 0]),
                (150, [64, 0]),
                (150, [128, 0]),
                (150, [192, 0]),
                (151, [0, 0]),
                (152, [0, 0]),
                (152, [64, 0]),
                (155, [64, 0]),
                (155, [64, 128]),
                (155, [64, 0]),
                (155, [64, 0]),
            ]
            .map(|(x, fraction)| {
                with(&|shot| {
                    shot.panel.origin = [x, 210];
                    shot.fraction = fraction;
                })
            })
            .into(),
            Self::Radius => [6.0, 6.5, 6.6, 6.6, 9.0, 9.5, 11.0, 10.0, 9.5, 9.0, 9.0]
                .map(|sigma| with(&|shot| shot.panel.sigma = sigma))
                .into(),
        }
    }
}

/// The scene `cards` with its panel on a surface of [`SIZE`] and on one
/// renderer: the cards as in frame 0, the panel as a [`Shot`] has it. Every
/// call must be given the same passes.
#[derive(Debug)]
pub struct Stage {
    player: Player,
}

impl Stage {
    /// The scene, nothing of its effects made yet.
    pub fn new(on: &mut dyn Passes) -> Result<Self, String> {
        let player = Player::with_panel(on, SIZE)?;
        Ok(Self { player })
    }

    /// Makes what `shot` lacks and composes its frame, whose damage is what
    /// differs from the shot built before: all of the surface for the first
    /// and after [`Self::redraw`] or an error. Any shot may follow any
    /// other, also with other colours of the panel's shapes: that is an edit
    /// inside the blur.
    pub fn build(&mut self, on: &mut dyn Passes, shot: &Shot) -> Result<&Frame, String> {
        self.player.build_with(on, 0, &shot.panel, shot.fraction)
    }

    /// Makes the next frame's damage all of the surface.
    pub fn redraw(&mut self) {
        self.player.redraw();
    }

    /// Releases the rasters the last frame built does not use: after its
    /// render and before the next [`Self::build`].
    pub fn release(&mut self, r: &mut dyn Renderer) -> Result<(), String> {
        self.player.release(r)
    }

    /// Lets go of both levels of the panel's blur and of the shadows'
    /// images. The damage is as without this.
    pub fn drop_kept(&mut self, on: &mut dyn Passes) -> Result<(), String> {
        self.player.drop_kept_on(on)
    }

    /// Releases everything it holds.
    pub fn close(self, on: &mut dyn Passes) -> Result<(), String> {
        self.player.close_on(on)
    }
}
