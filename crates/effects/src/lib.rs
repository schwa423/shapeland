// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Effects on scene-graph nodes as pure logic: `design/022-effects.md`,
//! sections 1, 4 and 5, and the geometry of sections 3b and 3c.
//!
//! Prototype-only: nothing here belongs to the core-portable subset, and
//! nothing here knows a renderer. A caller goes through a frame so:
//!
//! 1. [`decide`] says, from the scene alone, which effects and shadows are
//!    drawn and which fall back, what each is charged and why one is not
//!    drawn; [`tell`] says which session is told what of it (design/035).
//! 2. [`EffectFrame::regions`], from the outermost effect in, gives the
//!    region each level is needed over; an inner effect is cut to its
//!    enclosing effect's [`Regions::input`].
//! 3. [`Retention::frame`], from the innermost effect out, for every
//!    effect whether it is drawn or not, gives what must be computed and
//!    the damage where the effect lands, which is part of the enclosing
//!    effect's own damage.
//!
//! Rects are half-open. A *pixel* is a device pixel of the target an effect
//! is drawn into: the display, a capture, or an enclosing effect's input. A
//! *texel* is 2^m pixels a side, counted from the effect's origin.

#![forbid(unsafe_code)]

mod allowance;
mod backdrop;
mod cost;
mod grid;
mod limits;
mod projected;
mod rects;
mod regions;
mod retention;

pub use allowance::{
    Allowance, Conditions, Decisions, EffectEntry, Entry, Reason, SessionUse, ShadowEntry, Spent,
    Verdict, ViewportEntry, decide,
};
pub use backdrop::{Ancestor, SessionEdge, backdrop_root};
pub use cost::{
    Amount, Charge, CostLimits, FrameCost, NodeCost, NodeWork, PassSeconds, Refusal, SessionReport,
    Short, Timed, Times, ViewportCost, tell,
};
pub use grid::{Grid, Grown, Kernel, TexelRect, draws_input, grow_damage, reach, working_level};
pub use limits::Limits;
pub use projected::{Cast, Light, Projection, Receiver, projected_damage};
pub use rects::Region;
pub use regions::{Regions, blur_charge, shadow_bounds};
pub use retention::{
    Backdrop, Draw, EffectFrame, Kept, Level, Reads, Retention, Slot, Surface, Work,
};

/// A node of the scene graph: an effect, a `ShapeShadow` or any other. Ids
/// are unique across sessions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(pub u64);

/// A session.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SessionId(pub u64);
