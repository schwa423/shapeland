// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Allocation-free damage-rect representation and frame damage history.
//!
//! Implements `design/001-damage.md`. Boundary rules: pure logic only, no
//! graphics or platform dependencies, no heap allocation in steady state
//! (enforced mechanically: the crate is `no_std` with no `alloc`). This
//! crate sits in shapeland's core-portable subset and must remain usable
//! as-is in a Fuchsia port.
//!
//! The pieces:
//!
//! - [`PixelRect`]: an axis-aligned rect in integer device pixels.
//! - [`Damage`]: a frame's damage, either a bounded inline list of rects
//!   ([`InlineRects`]) or `Full`; `Copy`, ~256 bytes, coalesces on overflow.
//! - [`Damage::disjoint`] / [`DisjointRects`]: a pairwise-disjoint view for
//!   consumers that require one.
//! - [`DamageHistory`]: the buffer-age ring answering "what do I blit
//!   forward to reuse an image of age `a`?".

#![forbid(unsafe_code)]
#![no_std]

#[cfg(test)]
extern crate std;

mod damage;
mod disjoint;
mod history;
mod rect;

pub use damage::{Damage, InlineRects, InlineRectsIter};
pub use disjoint::{DisjointIter, DisjointRects};
pub use history::DamageHistory;
pub use rect::PixelRect;

#[cfg(test)]
mod model_tests;
