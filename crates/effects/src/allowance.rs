// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which effects are drawn: depth, allowances and their division among
//! sessions (design/022, section 1).

use crate::{Limits, NodeId, SessionId};

/// An amount of what a display has to give to effects.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Allowance {
    /// Effects.
    pub effects: u32,
    /// Backdrop regions.
    pub backdrops: u32,
    /// Bytes of targets, scratch and coverage images.
    pub bytes: u64,
}

/// What an embedder names for a viewport's session, each amount apart.
/// `None` names nothing: an equal part of what is left for effects and
/// bytes, no backdrop region.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Share {
    /// Effects.
    pub effects: Option<u32>,
    /// Backdrop regions.
    pub backdrops: Option<u32>,
    /// Bytes.
    pub bytes: Option<u64>,
}

/// The scene, reduced to what an allowance is spent on. Lists of entries
/// are in z-order, back to front.
#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    /// A node with an effect.
    Effect(EffectEntry),
    /// A `ShapeShadow`: content, spending bytes only.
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
    /// What it is charged ([`crate::blur_charge`]), from the scene alone.
    pub bytes: u64,
    /// What is in its subtree.
    pub inside: Vec<Entry>,
}

/// A `ShapeShadow`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShadowEntry {
    /// The node.
    pub node: NodeId,
    /// What its coverage image is charged.
    pub bytes: u64,
}

/// A viewport and the session in it.
#[derive(Clone, Debug, PartialEq)]
pub struct ViewportEntry {
    /// The session embedded.
    pub session: SessionId,
    /// What the embedder names for it.
    pub share: Share,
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// More than [`Limits::depth`] effect nodes on its path, itself counted.
    Depth,
    /// Its session's share is spent.
    Allowance,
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
    pub own: Allowance,
}

/// A frame's decisions.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Decisions {
    /// Every effect and shadow of the scene, once each.
    pub nodes: Vec<(NodeId, Verdict)>,
    /// Every session of the scene, once each.
    pub sessions: Vec<SessionUse>,
}

/// Decides a frame from the scene alone: nothing kept is an input.
///
/// `scene` is the content of the root session, `root`, which holds the
/// whole of the display's allowance; `display` is its size in pixels. In
/// each session its own entries are served first, an enclosing effect
/// before what is inside it and the front-most of equals first. Of what is
/// left, the shares the session names on its viewports are set aside; the
/// rest is split equally among the other children with any effect or shadow
/// in them, and what one of those cannot use goes to the front-most that
/// can.
pub fn decide(
    root: SessionId,
    scene: &[Entry],
    display: [u32; 2],
    conditions: Conditions,
    limits: &Limits,
) -> Decisions {
    let _ = (root, scene, display, conditions, limits);
    todo!("e4")
}
