// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The renderer-agnostic scene description consumed by the render seam.
//!
//! M1 has no scene graph (that is M3); this is the minimal display list the
//! demo needs: a background color and a list of solid-colored shapes. It
//! deliberately contains no Vello, kurbo, or wgpu types, so the crates above
//! the render boundary can build scenes without seeing renderer internals.
//!
//! [`SceneSpec`] is that list. [`Scene`] is the same with images among its
//! items ([`ImageItem`], design/024), and is what a renderer is given.

use crate::scene_image::{ImageDesc, ImageItem, ImageSupport, Refusal, SceneError, SceneImageId};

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

impl Shape {
    /// Whether every coordinate, and the radius, is a finite number.
    pub(crate) fn is_finite(self) -> bool {
        match self {
            Self::Rect { x0, y0, x1, y1 } => [x0, y0, x1, y1].into_iter().all(f64::is_finite),
            Self::Circle { cx, cy, radius } => [cx, cy, radius].into_iter().all(f64::is_finite),
        }
    }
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

/// One draw of a [`Scene`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SceneItem {
    /// A shape filled with a solid color.
    Fill(Item),
    /// An image.
    Image(ImageItem),
}

impl From<Item> for SceneItem {
    fn from(item: Item) -> Self {
        Self::Fill(item)
    }
}

impl From<ImageItem> for SceneItem {
    fn from(item: ImageItem) -> Self {
        Self::Image(item)
    }
}

/// A whole frame's scene, as [`SceneSpec`], with images among the items.
#[derive(Clone, Debug, PartialEq)]
pub struct Scene {
    /// The color of every pixel no item covers.
    pub background: Color,
    /// The shapes and images, back to front.
    pub items: Vec<SceneItem>,
}

impl From<&SceneSpec> for Scene {
    fn from(spec: &SceneSpec) -> Self {
        Self {
            background: spec.background,
            items: spec.items.iter().map(|&item| item.into()).collect(),
        }
    }
}

impl Scene {
    /// Whether a renderer that reports `support` can draw the scene: the
    /// first item it cannot, in list order, with the first of
    /// [`Refusal`](crate::Refusal)'s reasons that holds. `desc_of` gives
    /// what a held image is, and `None` for any other. A fill passes if
    /// its shape is finite. An image item whose source rectangle is empty
    /// but which is otherwise in order passes too: it draws nothing.
    pub fn check(
        &self,
        support: ImageSupport,
        desc_of: impl Fn(SceneImageId) -> Option<ImageDesc>,
    ) -> Result<(), SceneError> {
        for (index, item) in self.items.iter().enumerate() {
            let checked = match item {
                SceneItem::Fill(fill) if !fill.shape.is_finite() => Err(Refusal::Shape),
                SceneItem::Fill(_) => Ok(()),
                SceneItem::Image(image) => image.check(support, desc_of(image.image)),
            };
            checked.map_err(|refusal| SceneError {
                item: index,
                refusal,
            })?;
        }
        Ok(())
    }
}
