// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which effects are drawn: depth, allowances and their division among
//! sessions (design/022, section 1; design/035, sections 1, 3 and 4).

use crate::{Amount, Charge, CostLimits, Limits, NodeCost, NodeId, Refusal, SessionId};

/// What a session holds or has left. `None` is no limit; the bytes always
/// have one. Only the root session is without one on backdrop regions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Allowance {
    /// Pixels drawn again in a frame.
    pub area: Option<u64>,
    /// Passes in a frame.
    pub passes: Option<u64>,
    /// Backdrop regions.
    pub backdrops: Option<u32>,
    /// Bytes of images and scratch.
    pub bytes: u64,
}

/// A sum of what effects and shadows spend. Past the largest number it is
/// that number.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Spent {
    /// Pixels drawn again in a frame.
    pub area: u64,
    /// Passes in a frame.
    pub passes: u64,
    /// Backdrop regions.
    pub backdrops: u32,
    /// Bytes of images, and of one scratch a session: the largest.
    pub bytes: u64,
}

/// The scene, reduced to what an allowance is spent on. Lists of entries
/// are in z-order, back to front.
#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    /// A node with an effect.
    Effect(EffectEntry),
    /// A `ShapeShadow`: content, and no effect.
    Shadow(ShadowEntry),
    /// Another session's content.
    Viewport(ViewportEntry),
}

/// A node with an effect.
#[derive(Clone, Debug, PartialEq)]
pub struct EffectEntry {
    /// The node.
    pub node: NodeId,
    /// Whether the kind is `BackdropBlur`.
    pub backdrop: bool,
    /// Whether the kind is honoured under the node's transform.
    pub honoured: bool,
    /// Whether the passes can blur by its sigma and an image can hold it,
    /// where it is.
    pub within_size: bool,
    /// What it is charged ([`crate::blur_charge`]), from the scene alone.
    pub charge: Charge,
    /// What is in its subtree.
    pub inside: Vec<Entry>,
}

/// A `ShapeShadow`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShadowEntry {
    /// The node.
    pub node: NodeId,
    /// Whether an image can hold it, where it is.
    pub within_size: bool,
    /// What it is charged, from the scene alone.
    pub charge: Charge,
}

/// A viewport and the session in it.
#[derive(Clone, Debug, PartialEq)]
pub struct ViewportEntry {
    /// The session embedded.
    pub session: SessionId,
    /// What the embedder names for it.
    pub limits: CostLimits,
    /// What is in it.
    pub inside: Vec<Entry>,
}

/// What a frame's renderer and target allow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Conditions {
    /// Whether the renderer can draw an image as an item.
    pub image_item: bool,
    /// Whether the frame is a capture that omits effects.
    pub omits_effects: bool,
}

/// Why an effect falls back, or a shadow is left out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Reason {
    /// More than [`Limits::depth`] effect nodes on its path, itself counted.
    Depth,
    /// The display's bytes ([`Limits::display_areas`]), or its session's
    /// part of them, are spent.
    Memory,
    /// A limit that the root set on its display or an embedder on a
    /// viewport is spent, or a viewport that names no backdrop region has
    /// one.
    Limit(Amount),
    /// A sigma that the passes cannot blur by, or an image that the renderer
    /// cannot hold or place.
    Size,
    /// A transform the kind does not honour.
    Transform,
    /// A capture that omits effects.
    Capture,
    /// A renderer with no image item.
    Renderer,
}

/// Whether an effect or a shadow is drawn in a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// It is.
    Drawn,
    /// An effect's unmodified input is drawn; of a shadow, nothing.
    FallsBack(Reason),
}

/// What a session was given and spent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionUse {
    /// The session.
    pub session: SessionId,
    /// What it holds. What it spends itself and what its children hold
    /// never sum past it.
    pub held: Allowance,
    /// What its own drawn effects and shadows spend.
    pub own: Spent,
    /// Its limit on each amount less `own`: what its children divide.
    /// Unlike `held`, a limit does not shrink to what the session needs: one
    /// named 10 that spends 2 has 8 left.
    pub left: Allowance,
}

/// A frame's decisions.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Decisions {
    /// Every effect and shadow of the scene, once each.
    pub nodes: Vec<(NodeId, Verdict)>,
    /// The charge of every effect and shadow of the scene, drawn or not,
    /// once each.
    pub charges: Vec<NodeCost>,
    /// Every one that is not drawn, once each.
    pub refusals: Vec<Refusal>,
    /// Every session of the scene, once each.
    pub sessions: Vec<SessionUse>,
}

/// Decides a frame from the scene alone: nothing kept is an input.
///
/// `scene` is the content of the root session, `root`, which holds the
/// whole of the display's allowance: [`Limits::display_areas`] of bytes, the
/// area and the passes it set itself, and backdrop regions without a limit.
/// `display` is the display's size in pixels. In
/// each session its own entries are served first, an enclosing effect
/// before what is inside it and the front-most of equals first; one that
/// does not fit does not stop a smaller one after it. Each is charged its
/// images and what its scratch adds to the largest drawn before it in its
/// session. Of what is left, of each amount apart, a
/// child with a named limit has what it needs, up to the limit; the rest is
/// split equally among the other children with any effect or shadow in them,
/// and what one of those cannot use goes to the front-most that can.
pub fn decide(
    root: SessionId,
    scene: &[Entry],
    display: [u32; 2],
    conditions: Conditions,
    limits: &Limits,
) -> Decisions {
    todo!("design/035, step c1")
}
