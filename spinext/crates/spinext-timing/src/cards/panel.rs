// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The one blurred panel of the scene (design/022, step e6), in front of
//! the cards: a node with a `Blur` and some shapes in it. The blur is of
//! the panel's own shapes; the cards beneath are seen between them, sharp.
//!
//! It changes in one way at a time and rests in between, so that every line
//! of design/022's section 4 for a blur alone is on screen: at rest, on a
//! move by whole pixels and in a fade nothing is made; when sigma changes,
//! the output; when a shape changes, a part of the input as well.

use shapeland_effects::NodeId;
use spinext_core::{Color, Rect};

use super::shadow::RoundRect;
use super::{Cards, LAID_OUT, PAGE, mix, step};

/// Frames after which the panel does the same again.
pub const PERIOD: u64 = 1200;

/// The panel in a frame, in pixels of the surface.
#[derive(Clone, Debug, PartialEq)]
pub struct Panel {
    /// Its node: none of the cards'.
    pub node: NodeId,
    /// Its first corner.
    pub origin: [i32; 2],
    /// The blur's sigma.
    pub sigma: f64,
    /// The opacity it is drawn with.
    pub opacity: u8,
    /// What it is cut to.
    pub clip: Rect,
    /// What is in it, back to front; always as many.
    pub shapes: Vec<Shape>,
}

/// A shape in a [`Panel`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    /// Its first corner, in whole pixels from the panel's.
    pub at: [i32; 2],
    /// Its outline.
    pub outline: RoundRect,
    /// Its colour.
    pub color: Color,
}

/// A shape of the panel: its first corner from the panel's, its width and
/// height, in units of the page, its corners' radius and its colour, 0xRRGGBB.
type Spot = ([f64; 4], f64, u32);

/// The shapes, which span 400 × 220 units: three discs, a bar whose length
/// changes, and a small slab.
const SHAPES: [Spot; 5] = [
    ([0.0, 0.0, 180.0, 180.0], 90.0, 0x6c5ce7),
    ([130.0, 40.0, 180.0, 180.0], 90.0, 0xff8f7a),
    ([250.0, 0.0, 150.0, 150.0], 75.0, 0x22b8a0),
    ([30.0, 150.0, 120.0, 40.0], 20.0, 0xffb86b),
    ([310.0, 170.0, 60.0, 50.0], 12.0, 0x4f6bed),
];

/// The place of the bar in [`SHAPES`], and how much longer it gets.
const BAR: usize = 3;
const LONGER: f64 = 180.0;

/// Where the panel is first and where it goes, in units of the page. All
/// that its blur shows stays on the surface, so that a move is free.
const FROM: [f64; 2] = [300.0, 420.0];
const TO: [f64; 2] = [500.0, 330.0];

/// The ends of sigma, in units: more than twice apart, so that the working
/// scale changes on the way.
const SIGMA: [f64; 2] = [12.0, 30.0];

/// The least opacity of the fade.
const FADED: f64 = 90.0;

impl Cards {
    /// The panel in frame `f`. From a frame to the next at most one of its
    /// place, its opacity, its sigma and its shapes changes, and not by a
    /// jump; each of them does in a [`PERIOD`], and in some frames nothing.
    /// At least part of it is on the surface and drawn in every frame.
    /// Sigma changes both within one working scale and to another.
    pub fn panel(&self, f: u64) -> Panel {
        let f = f % PERIOD;
        // 1 from the end of the first to the start of the second.
        let there = |out: u64, back: u64, length: u64| step(f, out, length) - step(f, back, length);
        let at = there(90, 1010, 150);
        let faded = there(270, 330, 60);
        let longer = there(420, 720, 80);
        let blurred = there(530, 830, 150);

        let scale = [
            f64::from(self.size.width) / LAID_OUT[0],
            f64::from(self.size.height) / LAID_OUT[1],
        ];
        let whole = |v: f64, axis: usize| (v * scale[axis]).round();
        let shape = |(i, spot): (usize, &Spot)| {
            let ([x, y, mut w, h], radius, color) = *spot;
            if i == BAR {
                w += LONGER * longer;
            }
            let [_, r, g, b] = color.to_be_bytes();
            let size = [whole(w, 0), whole(h, 1)];
            Shape {
                at: [whole(x, 0) as i32, whole(y, 1) as i32],
                outline: RoundRect {
                    size,
                    radius: (radius * self.unit).min(0.5 * size[0].min(size[1])),
                },
                color: Color::new(r, g, b, 255),
            }
        };
        Panel {
            node: NodeId(PAGE.len() as u64),
            origin: [0, 1].map(|i| whole(mix(FROM[i], TO[i], at), i) as i32),
            sigma: self.unit * mix(SIGMA[0], SIGMA[1], blurred),
            opacity: mix(255.0, FADED, faded).round() as u8,
            clip: Rect::of_surface(self.size),
            shapes: SHAPES.iter().enumerate().map(shape).collect(),
        }
    }
}
