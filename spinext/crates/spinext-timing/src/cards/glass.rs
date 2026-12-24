// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The one glass panel of the scene (design/022, step e8), in front of the
//! cards and of the blurred panel: a node with a `BackdropBlur`, whose clip
//! is a rounded rectangle, and a few shapes in it.
//!
//! What it blurs is the scene beneath it, which moves, so it shows what a
//! backdrop costs: a second render in every frame that changes something in
//! its reach, and nothing in one that does not. The shapes are to be read
//! without the effect too (section 6): one of them, see-through, covers the
//! whole panel.

use shapeland_effects::NodeId;
use spinext_core::{Color, Rect};

use super::panel::{PERIOD, Shape};
use super::shadow::RoundRect;
use super::{Cards, LAID_OUT, PAGE, mix, step};

/// The glass panel in a frame, in pixels of the surface.
#[derive(Clone, Debug, PartialEq)]
pub struct Glass {
    /// Its node: none of the cards' and not the blurred panel's.
    pub node: NodeId,
    /// Its first corner.
    pub origin: [i32; 2],
    /// Its clip, from its first corner: the region.
    pub outline: RoundRect,
    /// The blur's sigma.
    pub sigma: f64,
    /// The opacity it is drawn with.
    pub opacity: u8,
    /// What the clips above it leave.
    pub clip: Rect,
    /// What is in it, back to front, from its first corner; always as many.
    pub shapes: Vec<Shape>,
}

/// Its width and height and its corners' radius, in units of the page.
const SIZE: [f64; 2] = [360.0, 200.0];
const RADIUS: f64 = 24.0;

/// Where it is first and where it goes, in units of the page: over cards
/// that move and over the blurred panel. All that it reads is on the surface.
const FROM: [f64; 2] = [560.0, 380.0];
const TO: [f64; 2] = [620.0, 400.0];

/// Its sigma, in units.
const SIGMA: f64 = 14.0;

/// What is in it, as first corner, width and height in units, its corners'
/// radius and its colour: the tint, a disc and three lines.
const SHAPES: [([f64; 4], f64, Color); 5] = [
    // Square: the clip rounds it.
    (
        [0.0, 0.0, SIZE[0], SIZE[1]],
        0.0,
        Color::new(110, 110, 114, 114),
    ),
    ([24.0, 24.0, 56.0, 56.0], 28.0, INK),
    ([100.0, 32.0, 200.0, 16.0], 8.0, INK),
    ([100.0, 60.0, 140.0, 12.0], 6.0, INK),
    ([24.0, 112.0, 312.0, 12.0], 6.0, INK),
];

const INK: Color = Color::new(0x2b, 0x30, 0x44, 255);

impl Cards {
    /// The glass panel in frame `f`. At least part of it is on the surface
    /// and drawn in every frame, over some card, and it stands still in most
    /// frames.
    pub fn glass(&self, f: u64) -> Glass {
        let f = f % PERIOD;
        let at = step(f, 560, 120) - step(f, 880, 120);
        let scale = [
            f64::from(self.size.width) / LAID_OUT[0],
            f64::from(self.size.height) / LAID_OUT[1],
        ];
        let whole = |v: f64, axis: usize| (v * scale[axis]).round();
        let outline = |[w, h]: [f64; 2], radius: f64| {
            let size = [whole(w, 0), whole(h, 1)];
            RoundRect {
                size,
                radius: (radius * self.unit).min(0.5 * size[0].min(size[1])),
            }
        };
        let shape = |&([x, y, w, h], radius, color): &([f64; 4], f64, Color)| Shape {
            at: [whole(x, 0) as i32, whole(y, 1) as i32],
            outline: outline([w, h], radius),
            color,
        };
        Glass {
            node: NodeId(PAGE.len() as u64 + 1),
            origin: [0, 1].map(|i| whole(mix(FROM[i], TO[i], at), i) as i32),
            outline: outline(SIZE, RADIUS),
            sigma: self.unit * SIGMA,
            opacity: 255,
            clip: Rect::of_surface(self.size),
            shapes: SHAPES.iter().map(shape).collect(),
        }
    }
}
