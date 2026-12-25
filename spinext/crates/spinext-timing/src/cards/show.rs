// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the demo shows of the scene: its own play, or the panel still or in
//! one smooth motion while the cards rest. One key steps through them all.
//!
//! The motions change the panel in the ways of [`super::scripts`], each by
//! the time alone: there and back in [`PERIOD`] frames, slow at both ends,
//! over a way laid out for the surface.

use spinext_core::Rect;
use spinext_effects::Made;

use super::scripts::Shot;
use super::shadow::on_grid;
use super::{Cards, LAID_OUT, mix, step};

/// The frames of a motion there and back: four seconds at [`super::RATE`].
pub const PERIOD: u64 = 480;

/// The way of a slide: the first corner's x at its ends, in units of the
/// page, and its y. All that the blur shows stays on the surface. What does
/// not slide stands halfway.
const WAY: [f64; 2] = [60.0, 820.0];
const DOWN: f64 = 290.0;

/// What the slide under a clip is seen through, in units of the page: left,
/// top, right and bottom. It is less tall than the panel.
const WINDOW: [f64; 4] = [440.0, 320.0, 840.0, 480.0];

/// The ends of sigma, in units.
const SIGMA: [f64; 2] = [4.0, 30.0];

/// What is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Stop {
    /// The scene's own play: every card and the panel.
    #[default]
    OwnPlay,
    /// Nothing moves.
    Still,
    /// The opacity, to 0 and back.
    Fade,
    /// The position by whole pixels, all of the blur on the surface.
    Slide,
    /// The same under a clip that stays.
    SlideUnderClip,
    /// The same way as [`Self::Slide`], not rounded to pixels.
    FractionalSlide,
    /// Sigma.
    Radius,
}

impl Stop {
    /// Every stop, in the key's order. The demo starts at the first.
    pub const ALL: [Self; 7] = [
        Self::OwnPlay,
        Self::Still,
        Self::Fade,
        Self::Slide,
        Self::SlideUnderClip,
        Self::FractionalSlide,
        Self::Radius,
    ];

    /// The one after it; the first after the last.
    #[must_use]
    pub fn following(self) -> Self {
        // `ALL` is in the order of the variants.
        Self::ALL[(self as usize + 1) % Self::ALL.len()]
    }

    /// The name the title shows.
    pub fn name(self) -> &'static str {
        match self {
            Self::OwnPlay => "own play",
            Self::Still => "still",
            Self::Fade => "fade",
            Self::Slide => "slide",
            Self::SlideUnderClip => "slide under a clip",
            Self::FractionalSlide => "fractional slide",
            Self::Radius => "radius",
        }
    }

    /// The panel in frame `f` of the stop on the surface of `cards`; `None`
    /// in the scene's own play.
    pub fn shot(self, cards: &Cards, f: u64) -> Option<Shot> {
        if self == Self::OwnPlay {
            return None;
        }
        let (f, half) = (f % PERIOD, PERIOD / 2);
        let t = step(f, 0, half) - step(f, half, half);
        let across = |x: f64| (x * f64::from(cards.size.width) / LAID_OUT[0]).round();
        let down = |y: f64| (y * f64::from(cards.size.height) / LAID_OUT[1]).round();
        let along = |t: f64| mix(across(WAY[0]), across(WAY[1]), t);

        let mut panel = cards.panel(0);
        let mut x = along(0.5).round();
        match self {
            Self::OwnPlay | Self::Still => {}
            Self::Fade => panel.opacity = mix(255.0, 0.0, t).round() as u8,
            Self::Slide => x = along(t).round(),
            Self::SlideUnderClip => {
                x = along(t).round();
                let [x0, y0, x1, y1] = WINDOW;
                let [x0, x1] = [x0, x1].map(|x| across(x) as i32);
                let [y0, y1] = [y0, y1].map(|y| down(y) as i32);
                panel.clip = Rect::new(x0, y0, x1, y1);
            }
            Self::FractionalSlide => x = along(t),
            Self::Radius => panel.sigma = cards.unit * mix(SIGMA[0], SIGMA[1], t),
        }
        let (x, fraction) = on_grid(x);
        panel.origin = [x as i32, down(DOWN) as i32];
        Some(Shot {
            panel,
            fraction: [fraction, 0],
        })
    }

    /// The title's text after a frame that made `made` of the panel's blur.
    /// The glass panel has a blur of its own, of which it says nothing.
    pub fn label(self, made: Option<Made>) -> String {
        let blur = match made {
            Some(Made::Nothing) => "panel blur kept",
            Some(Made::Part) => "panel blur made in part",
            Some(Made::Whole) => "panel blur made whole",
            None => "panel blur not drawn",
        };
        format!("{}: {blur}", self.name())
    }
}
