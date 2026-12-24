// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What effects cost, as records, and who is told what (design/035,
//! sections 2 and 3).
//!
//! Every figure of a node names the node and its session. A charge follows
//! from the scene alone; work is what a frame in fact made, and goes to the
//! root session only.

use std::collections::BTreeMap;

use crate::{Allowance, Decisions, Entry, NodeId, Reason, SessionId, Spent};

/// What one effect or shadow costs if nothing kept can be reused.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Charge {
    /// Pixels rendered a second time: the region of a `BackdropBlur` grown
    /// by the reach, the kept input of a `Blur`, the raster of a path
    /// shadow; 0 for a closed-form shadow.
    pub area: u64,
    /// m + 3 for a `Blur` or a `BackdropBlur`, 0 for a shadow.
    pub passes: u64,
    /// The bytes of the images it keeps.
    pub images: u64,
    /// The bytes it uses between its passes. One scratch serves all the
    /// effects of a session in turn.
    pub scratch: u64,
}

impl Charge {
    /// The bytes it is charged alone: its images and all of its scratch. A
    /// sum past `u64::MAX` is `u64::MAX`.
    pub fn bytes(&self) -> u64 {
        self.images.saturating_add(self.scratch)
    }
}

/// The amounts that can be limited.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Amount {
    /// Pixels drawn again in a frame.
    Area,
    /// Passes in a frame.
    Passes,
    /// Backdrop regions.
    Backdrops,
    /// Bytes of images, and of one scratch a session.
    Bytes,
}

/// What an embedder names for a viewport's session. A named limit is a most
/// and not a reserve, and never more than the embedder has left. An amount
/// that is not named (`None`) is a part of what the embedder has left; it is
/// without a limit only where the embedder's is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CostLimits {
    /// Pixels drawn again in a frame.
    pub area: Option<u64>,
    /// Passes in a frame.
    pub passes: Option<u64>,
    /// Backdrop regions. They pass by name only: 0 is what a viewport has
    /// that names nothing.
    pub backdrops: u32,
    /// Bytes.
    pub bytes: Option<u64>,
}

/// The charge of a node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NodeCost {
    /// The effect or shadow.
    pub node: NodeId,
    /// Its session.
    pub session: SessionId,
    /// As its entry gives it.
    pub charge: Charge,
}

/// An effect that falls back, or a shadow left out, in this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Refusal {
    /// The effect or shadow.
    pub node: NodeId,
    /// Its session.
    pub session: SessionId,
    /// Why.
    pub reason: Reason,
    /// By how much it did not fit; always there for [`Reason::Memory`] and
    /// [`Reason::Limit`].
    pub short: Option<Short>,
}

/// What a refused node needed and what its session had left when its turn
/// came, in the unit of the amount its reason names. Its scratch counts for
/// what it adds to the largest of the session's effects drawn before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Short {
    /// More than `left`.
    pub needed: u64,
    /// See above.
    pub left: u64,
}

/// What an embedder is told of a viewport: sums, and none of the nodes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ViewportCost {
    /// The session in the viewport.
    pub session: SessionId,
    /// The charges of every effect and shadow in it, drawn or not, those of
    /// the sessions it embeds included; the scratch once a session, the
    /// largest. Sums past `u64::MAX` are `u64::MAX`.
    pub charged: Spent,
    /// How many of them fall back or are left out, by reason. A reason that
    /// none has is not in it.
    pub refused: BTreeMap<Reason, u32>,
}

/// What a frame in fact made for a node: all 0 if everything kept was
/// reused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NodeWork {
    /// The effect or shadow.
    pub node: NodeId,
    /// Its session.
    pub session: SessionId,
    /// Pixels rendered a second time.
    pub area: u64,
    /// Passes.
    pub passes: u64,
    /// Bytes of the images made.
    pub bytes: u64,
}

/// What a measured time is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Timed {
    /// The second render of a `BackdropBlur`.
    SecondRender {
        /// The effect.
        node: NodeId,
        /// Its session.
        session: SessionId,
    },
    /// The render of the content of a `Blur`.
    FragmentRender {
        /// The effect.
        node: NodeId,
        /// Its session.
        session: SessionId,
    },
    /// The passes that blur for one node.
    Blur {
        /// The effect.
        node: NodeId,
        /// Its session.
        session: SessionId,
    },
    /// Shadows. Those of every session share a pass.
    Shadows,
    /// Copies from an image to the one that takes its place.
    Copies,
}

/// A measured GPU time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PassSeconds {
    /// Of what.
    pub of: Timed,
    /// End less start.
    pub seconds: f64,
}

/// The measured times of a frame.
#[derive(Clone, Debug, PartialEq)]
pub enum Times {
    /// The GPU has not finished the frame.
    Pending,
    /// This device gives none.
    Unavailable,
    /// All of them.
    Known(Vec<PassSeconds>),
}

/// What a frame made and how long that took. For the root session only.
#[derive(Clone, Debug, PartialEq)]
pub struct FrameCost {
    /// The frame's number.
    pub frame: u64,
    /// Every effect and shadow that was drawn, once each.
    pub work: Vec<NodeWork>,
    /// Told with a later frame, and never waited for.
    pub times: Times,
}

/// All that one session is told with a frame.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionReport {
    /// The session.
    pub session: SessionId,
    /// Its own effects and shadows, drawn or not, once each.
    pub charges: Vec<NodeCost>,
    /// Those of them that fall back or are left out, once each.
    pub refusals: Vec<Refusal>,
    /// [`crate::SessionUse::left`].
    pub left: Allowance,
    /// The viewports it embeds itself, back to front.
    pub viewports: Vec<ViewportCost>,
    /// The root session's: the frames given. Empty for every other.
    pub frames: Vec<FrameCost>,
}

/// Who is told what with a frame: one report for every session of the scene,
/// in no order.
///
/// `root`, `scene` and `decisions` are those of [`crate::decide`]; the scene
/// says which session embeds which. `frames` are the frames whose work or
/// times have become known since the last call; they reach the root alone.
pub fn tell(
    root: SessionId,
    scene: &[Entry],
    decisions: &Decisions,
    frames: &[FrameCost],
) -> Vec<SessionReport> {
    let mut reports: BTreeMap<SessionId, SessionReport> = BTreeMap::new();
    for used in &decisions.sessions {
        let is_root = used.session == root;
        let report = SessionReport {
            session: used.session,
            charges: Vec::new(),
            refusals: Vec::new(),
            left: used.left,
            viewports: Vec::new(),
            frames: if is_root { frames.to_vec() } else { Vec::new() },
        };
        reports.insert(used.session, report);
    }
    for cost in &decisions.charges {
        if let Some(report) = reports.get_mut(&cost.session) {
            report.charges.push(*cost);
        }
    }
    for refusal in &decisions.refusals {
        if let Some(report) = reports.get_mut(&refusal.session) {
            report.refusals.push(*refusal);
        }
    }
    tell_embedders(root, scene, &mut reports);
    reports.into_values().collect()
}

/// Adds to the report of `session`, whose content is `inside`, and to those
/// of all that is embedded in it the viewports each embeds itself. Gives the
/// sums of `session` with all of it, as its own embedder is told.
fn tell_embedders(
    session: SessionId,
    inside: &[Entry],
    reports: &mut BTreeMap<SessionId, SessionReport>,
) -> ViewportCost {
    let mut own = Own::default();
    own.read(inside, reports);
    let Own {
        spent: mut charged,
        scratch,
        viewports,
    } = own;
    charged.bytes = charged.bytes.saturating_add(scratch);
    let mut refused: BTreeMap<Reason, u32> = BTreeMap::new();
    for viewport in &viewports {
        charged = charged.plus(viewport.charged);
        for (reason, count) in &viewport.refused {
            *refused.entry(*reason).or_insert(0) += count;
        }
    }
    if let Some(report) = reports.get_mut(&session) {
        for refusal in &report.refusals {
            *refused.entry(refusal.reason).or_insert(0) += 1;
        }
        report.viewports = viewports;
    }
    ViewportCost {
        session,
        charged,
        refused,
    }
}

/// What a session has in it, not what it embeds.
#[derive(Default)]
struct Own {
    /// The charges of its effects and shadows, but for the scratch.
    spent: Spent,
    /// The largest scratch.
    scratch: u64,
    /// Its viewports, back to front.
    viewports: Vec<ViewportCost>,
}

impl Own {
    /// Adds the entries of the session, those inside its effects included.
    fn read(&mut self, entries: &[Entry], reports: &mut BTreeMap<SessionId, SessionReport>) {
        for entry in entries {
            match entry {
                Entry::Effect(e) => {
                    self.charge(e.charge, e.backdrop);
                    self.read(&e.inside, reports);
                }
                Entry::Shadow(s) => self.charge(s.charge, false),
                Entry::Viewport(v) => {
                    let below = tell_embedders(v.session, &v.inside, reports);
                    self.viewports.push(below);
                }
            }
        }
    }

    fn charge(&mut self, charge: Charge, backdrop: bool) {
        self.spent = self.spent.plus(Spent {
            area: charge.area,
            passes: charge.passes,
            backdrops: backdrop.into(),
            bytes: charge.images,
        });
        self.scratch = self.scratch.max(charge.scratch);
    }
}
