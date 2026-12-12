// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The renderer-agnostic scene description consumed by the render seam.
//!
//! M1 has no scene graph (that is M3); this is the minimal display list the
//! demo needs: a background color and a list of solid-colored shapes. It
//! deliberately contains no Vello, kurbo, or wgpu types, so the crates above
//! the render boundary can build scenes without seeing renderer internals.

/// An sRGB color with straight (unpremultiplied) alpha.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    /// Red, in `[0, 1]`.
    pub r: f32,
    /// Green, in `[0, 1]`.
    pub g: f32,
    /// Blue, in `[0, 1]`.
    pub b: f32,
    /// Alpha, in `[0, 1]`; 1 is opaque.
    pub a: f32,
}

impl Color {
    /// An opaque color from its components.
    pub const fn rgb(r: f32, g: f32, b: f32) -> Self {
        Self { r, g, b, a: 1.0 }
    }
}

/// A filled shape, in device-pixel coordinates (f64 so animation can be
/// subpixel-smooth; damage rects stay integral).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    /// An axis-aligned rectangle spanning `(x0, y0)`..`(x1, y1)`.
    Rect {
        /// Left edge.
        x0: f64,
        /// Top edge.
        y0: f64,
        /// Right edge (exclusive).
        x1: f64,
        /// Bottom edge (exclusive).
        y1: f64,
    },
    /// A circle.
    Circle {
        /// Center x.
        cx: f64,
        /// Center y.
        cy: f64,
        /// Radius.
        radius: f64,
    },
}

/// One draw: a shape filled with a solid color.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Item {
    /// The filled shape.
    pub shape: Shape,
    /// Its fill color, composited over what is below in list order.
    pub color: Color,
}

/// A whole frame's scene: `background` everywhere, then `items` in order.
///
/// The background is total, so any damaged region is repainted from scratch;
/// the renderer relies on this when clearing only the damaged rects.
#[derive(Clone, Debug, PartialEq)]
pub struct SceneSpec {
    /// The color of every pixel no item covers.
    pub background: Color,
    /// The shapes, back to front.
    pub items: Vec<Item>,
}

impl SceneSpec {
    /// An empty scene over a background color.
    pub fn with_background(background: Color) -> Self {
        Self {
            background,
            items: Vec::new(),
        }
    }
}
