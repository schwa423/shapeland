// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How far down a backdrop reads (design/022, section 6).

use crate::NodeId;

/// Whether a node is the root of a session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionEdge {
    /// It is not.
    Inside,
    /// It is, and `granted` says whether the embedder's viewport lets a
    /// backdrop read on into the embedder.
    Root {
        /// The embedder's grant.
        granted: bool,
    },
}

/// A node above a backdrop blur, as far as it bears on what is beneath.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ancestor {
    /// The node.
    pub node: NodeId,
    /// Whether it has an effect.
    pub effect: bool,
    /// Its group opacity.
    pub opacity: f32,
    /// Whether it is a lifted plane.
    pub lifted: bool,
    /// Whether it is its session's root.
    pub edge: SessionEdge,
}

/// The backdrop root of a node under `above`, which lists every ancestor
/// from the display's root to the parent: the nearest one with an effect,
/// with opacity below full, lifted, or a session's root without a grant;
/// else the first of the list. `None` if the list is empty. A clip does not
/// make a root.
pub fn backdrop_root(above: &[Ancestor]) -> Option<NodeId> {
    let ends_here = |a: &&Ancestor| {
        a.effect || a.opacity < 1.0 || a.lifted || a.edge == SessionEdge::Root { granted: false }
    };
    let nearest = above.iter().rev().find(ends_here);
    nearest.or(above.first()).map(|a| a.node)
}
