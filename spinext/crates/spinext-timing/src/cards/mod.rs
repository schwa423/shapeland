// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Cards with soft shadows, a scene of the demo (design/022, step e5):
//! rounded rectangles as in an ordinary UI, each over a `ShapeShadow` of
//! its own outline, each moving or changing in one way, so that every line
//! of design/022's table for a `ShapeShadow` (section 5) is on screen.
//!
//! - This module: what is where in a frame, from the frame's number alone.
//! - [`shadow`]: which shadows are drawn, what of them is kept, and the
//!   items they are drawn as.
//! - [`panel`]: the blurred panel in front of them (step e6).
//! - [`glass`]: the glass panel in front of all (step e8).
//! - [`play`]: the scene on a renderer.
//! - [`cost`]: what its effects cost, for who asks (design/035, step c3).
//! - [`scripts`]: the panel animated in one way at a time (step e7).
//! - [`show`]: what of it the demo shows, one key stepping through all.
//!
//! [`RATE`] frames are a second, whatever the display shows of them.

pub mod cost;
pub mod glass;
pub mod panel;
pub mod play;
pub mod scripts;
pub mod shadow;
pub mod show;

use std::f64::consts::TAU;

use shapeland_effects::NodeId;
use spinext_core::{Color, SurfaceSize};

use shadow::{RoundRect, ShapeShadow};

/// Frames a second.
pub const RATE: f64 = 120.0;

/// The one way a card changes. Everything of the card not named here is
/// the same in every frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Motion {
    /// Nothing changes.
    Rest,
    /// Its position, by whole pixels at every step. Part of its way takes
    /// it partly out of the surface, and never all of it.
    Slide,
    /// Its position, by fractions of a pixel.
    Drift,
    /// Its size, and with it its shadow's caster.
    Resize,
    /// Its corner radius, and with it its shadow's caster.
    Round,
    /// Its height over the desk: its shadow's sigma and offset. The card
    /// itself stays.
    Lift,
    /// Its shadow's colour and opacity.
    Tint,
    /// Its scale.
    Zoom,
}

impl Motion {
    /// Every way.
    pub const ALL: [Self; 8] = [
        Self::Rest,
        Self::Slide,
        Self::Drift,
        Self::Resize,
        Self::Round,
        Self::Lift,
        Self::Tint,
        Self::Zoom,
    ];
}

/// A card in a frame. Lengths are in the card's own units but for
/// [`Self::position`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Card {
    /// The node of its shadow, the same in every frame.
    pub node: NodeId,
    /// How it changes.
    pub motion: Motion,
    /// The card's first corner, in pixels of the surface.
    pub position: [f64; 2],
    /// Pixels a unit.
    pub scale: f64,
    /// Its outline, which is its shadow's caster.
    pub outline: RoundRect,
    /// Its colour, opaque.
    pub color: Color,
    /// Its shadow, drawn right beneath it.
    pub shadow: ShapeShadow,
    /// The opacity its shadow is drawn with.
    pub shadow_opacity: u8,
}

/// The page [`PAGE`] is laid out on, in units; it is stretched to the
/// surface's width and height apart.
const LAID_OUT: [f64; 2] = [1280.0, 800.0];

/// The desk.
const DESK: Color = Color::new(0xe7, 0xea, 0xf1, 255);

/// What a shadow is drawn with: a dark blue at modest strength.
const INK: Color = Color::new(4, 7, 15, 76);

/// The other end of a tint's colour: the card's own, as if light came
/// through it.
const GLOW: Color = Color::new(38, 32, 82, 90);

/// A shadow's offset down the surface for a card one unit over the desk
/// whose sigma is one unit.
const DROP: f64 = 0.6;

/// A card of the page.
struct Spot {
    motion: Motion,
    /// First corner, width and height, in units of [`LAID_OUT`].
    at: [f64; 4],
    /// The corners' radius.
    radius: f64,
    /// The height over the desk: the shadow's sigma.
    height: f64,
    /// 0xRRGGBB.
    color: u32,
}

const fn spot(motion: Motion, at: [f64; 4], radius: f64, height: f64, color: u32) -> Spot {
    Spot {
        motion,
        at,
        radius,
        height,
        color,
    }
}

/// The page, back to front.
const PAGE: [Spot; 15] = {
    use Motion::{Drift, Lift, Resize, Rest, Round, Slide, Tint, Zoom};
    [
        // The sidebar with its entries, the second of them chosen, and a
        // button that glows.
        spot(Rest, [24.0, 24.0, 240.0, 752.0], 20.0, 10.0, 0xffffff),
        spot(Rest, [44.0, 48.0, 200.0, 56.0], 14.0, 3.0, 0xf3f5fa),
        spot(Rest, [44.0, 128.0, 200.0, 40.0], 12.0, 5.0, 0x4f6bed),
        spot(Rest, [44.0, 180.0, 200.0, 40.0], 12.0, 2.0, 0xf3f5fa),
        spot(Rest, [44.0, 232.0, 200.0, 40.0], 12.0, 2.0, 0xf3f5fa),
        spot(Tint, [44.0, 704.0, 200.0, 48.0], 24.0, 9.0, 0x6c5ce7),
        // The bar at the top with a face at its end.
        spot(Rest, [288.0, 24.0, 892.0, 60.0], 30.0, 6.0, 0xffffff),
        spot(Rest, [1196.0, 24.0, 60.0, 60.0], 30.0, 6.0, 0xffb86b),
        // The panels: a list that opens, a card that is dragged slowly, a
        // cover that becomes a disc, one the pointer enlarges, one it lifts.
        spot(Resize, [936.0, 112.0, 320.0, 200.0], 18.0, 8.0, 0xffffff),
        spot(Drift, [936.0, 536.0, 320.0, 232.0], 18.0, 8.0, 0xffffff),
        spot(Round, [288.0, 440.0, 300.0, 300.0], 12.0, 8.0, 0xff8f7a),
        spot(Zoom, [612.0, 440.0, 296.0, 304.0], 18.0, 8.0, 0xd9f2ec),
        spot(Lift, [288.0, 112.0, 620.0, 300.0], 22.0, 4.0, 0xffffff),
        // A round button over a panel, and a message that comes and goes.
        spot(Rest, [1168.0, 688.0, 60.0, 60.0], 30.0, 10.0, 0x22b8a0),
        spot(Slide, [872.0, 104.0, 384.0, 84.0], 16.0, 14.0, 0x2b3044),
    ]
};

/// 0 to 1 and back in `period` frames, from the middle up at frame 0.
fn wave(f: u64, period: u64) -> f64 {
    0.5 + 0.5 * swing(f, period)
}

/// A sine of `period` frames.
fn swing(f: u64, period: u64) -> f64 {
    (TAU * (f % period) as f64 / period as f64).sin()
}

/// 0 up to frame `from`, 1 from `length` frames later, smooth between.
fn step(f: u64, from: u64, length: u64) -> f64 {
    let t = (f.saturating_sub(from) as f64 / length as f64).min(1.0);
    t * t * (3.0 - 2.0 * t)
}

/// From `a` at 0 to `b` at 1.
fn mix(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

/// The scene on a surface of one size.
#[derive(Debug)]
pub struct Cards {
    size: SurfaceSize,
    /// Pixels a unit, for what is not stretched: radii, heights, drifts.
    unit: f64,
    /// The cards at the least of what their motions change.
    still: Vec<Card>,
}

impl Cards {
    /// The scene laid out for `size`, any the demo's `--size` takes. It has
    /// at least one card of every [`Motion`], and some cards overlap. Every
    /// card is at least partly on the surface in every frame, and no value
    /// of a card jumps from a frame to the next.
    pub fn new(size: SurfaceSize) -> Self {
        let [across, down] = [
            f64::from(size.width) / LAID_OUT[0],
            f64::from(size.height) / LAID_OUT[1],
        ];
        let unit = across.min(down);
        let card = |(i, spot): (usize, &Spot)| {
            // Whole pixels, so that what stands still has sharp edges.
            let [x, y, w, h] = spot.at;
            let [x, w] = [x, w].map(|v| (v * across).round());
            let [y, h] = [y, h].map(|v| (v * down).round());
            let outline = RoundRect {
                size: [w, h],
                radius: (spot.radius * unit).min(0.5 * w.min(h)),
            };
            let [_, r, g, b] = spot.color.to_be_bytes();
            Card {
                node: NodeId(i as u64),
                motion: spot.motion,
                position: [x, y],
                scale: 1.0,
                outline,
                color: Color::new(r, g, b, 255),
                shadow: ShapeShadow {
                    caster: outline,
                    offset: [0.0, DROP * spot.height * unit],
                    sigma: spot.height * unit,
                    color: INK,
                },
                shadow_opacity: 255,
            }
        };
        Self {
            size,
            unit,
            still: PAGE.iter().enumerate().map(card).collect(),
        }
    }

    /// The scene with every card but those of `motion` as it is in frame 0.
    #[must_use]
    pub fn only(mut self, motion: Motion) -> Self {
        for i in 0..self.still.len() {
            let card = self.still[i];
            if card.motion != motion {
                let motion = Motion::Rest;
                self.still[i] = Card {
                    motion,
                    ..self.moved(card, 0)
                };
            }
        }
        self
    }

    /// The surface's size.
    pub fn size(&self) -> SurfaceSize {
        self.size
    }

    /// The desk's colour, opaque.
    pub fn background(&self) -> Color {
        DESK
    }

    /// The cards of frame `f`, back to front, into `out`, which is cleared
    /// first. The nodes and their order are the same in every frame.
    pub fn at(&self, f: u64, out: &mut Vec<Card>) {
        out.clear();
        out.extend(self.still.iter().map(|card| self.moved(*card, f)));
    }

    /// `card` as its motion has it in frame `f`.
    fn moved(&self, mut card: Card, f: u64) -> Card {
        match card.motion {
            Motion::Rest => {}
            Motion::Slide => {
                // Beyond the surface's right edge but for a strip; in, a
                // stay, out, a stay.
                let away = f64::from(self.size.width) - (0.12 * card.outline.size[0]).ceil();
                let f = f % 960;
                let there = step(f, 0, 180) - step(f, 480, 180);
                card.position[0] = mix(away, card.position[0], there).round();
            }
            Motion::Drift => {
                card.position[0] += 14.0 * self.unit * swing(f, 420);
                card.position[1] += 9.0 * self.unit * swing(f, 330);
            }
            Motion::Resize => {
                card.outline.size[1] *= mix(1.0, 1.9, wave(f, 600));
                card.shadow.caster = card.outline;
            }
            Motion::Round => {
                let [w, h] = card.outline.size;
                card.outline.radius = mix(card.outline.radius, 0.5 * w.min(h), wave(f, 900));
                card.shadow.caster = card.outline;
            }
            Motion::Lift => {
                let sigma = card.shadow.sigma + 22.0 * self.unit * wave(f, 360);
                card.shadow.sigma = sigma;
                card.shadow.offset[1] = DROP * sigma;
            }
            Motion::Tint => {
                let t = wave(f, 300);
                let [from, to] = [INK, GLOW].map(|c| c.to_bytes().map(f64::from));
                let byte = |i: usize| mix(from[i], to[i], t).round() as u8;
                card.shadow.color = Color::from_bytes(std::array::from_fn(byte));
                card.shadow_opacity = mix(110.0, 255.0, wave(f, 420)).round() as u8;
            }
            Motion::Zoom => card.scale = mix(1.0, 1.07, wave(f, 540)),
        }
        card
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(cards: &Cards, f: u64) -> Vec<Card> {
        let mut out = Vec::new();
        cards.at(f, &mut out);
        out
    }

    /// [`Cards::only`] of each motion: in every frame its cards are the whole
    /// scene's of that frame, and the others the whole scene's of frame 0,
    /// at rest. The panel is not touched.
    ///
    /// Catches: a card taken before its motion's frame 0 (a card's middle
    /// size, not its least); the named motion stopped and the others left.
    #[test]
    fn only_one_motion_moves() {
        let size = SurfaceSize::new(1920, 1080);
        let whole = Cards::new(size);
        let first = at(&whole, 0);
        for motion in Motion::ALL {
            let only = Cards::new(size).only(motion);
            assert_eq!(only.panel(500), whole.panel(500));
            for f in [0, 1, 77, 480] {
                let now = at(&whole, f);
                let got = at(&only, f);
                assert_eq!(got.len(), now.len());
                for ((got, now), first) in got.iter().zip(&now).zip(&first) {
                    let want = if now.motion == motion {
                        *now
                    } else {
                        Card {
                            motion: Motion::Rest,
                            ..*first
                        }
                    };
                    assert_eq!(*got, want, "{motion:?}, frame {f}");
                }
            }
        }
    }
}
