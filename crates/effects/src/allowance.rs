// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which effects are drawn: depth, allowances and their division among
//! sessions (design/022, section 1).

use std::array::from_fn;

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
/// before what is inside it and the front-most of equals first; one that
/// does not fit does not stop a smaller one after it. Of what is left, a
/// child with a named share has what it needs, up to the share; the rest is
/// split equally among the other children with any effect or shadow in them,
/// and what one of those cannot use goes to the front-most that can.
pub fn decide(
    root: SessionId,
    scene: &[Entry],
    display: [u32; 2],
    conditions: Conditions,
    limits: &Limits,
) -> Decisions {
    let mut reader = Reader {
        conditions,
        limits,
        refused: Vec::new(),
    };
    let session = reader.session(root, [None; 3], scene, 0);
    let mut decisions = Decisions {
        nodes: reader.refused,
        sessions: Vec::new(),
    };
    let [width, height] = display.map(u64::from);
    let area = (width * height).saturating_mul(4);
    let held = [
        u64::from(limits.effects),
        u64::from(limits.backdrops),
        area.saturating_mul(u64::from(limits.display_areas)),
    ];
    serve(&session, held, &mut decisions);
    decisions
}

/// Effects, backdrop regions and bytes, in this order: an [`Allowance`] as
/// numbers of one type, since each is divided in the same way.
type Amounts = [u64; 3];

fn allowance([effects, backdrops, bytes]: Amounts) -> Allowance {
    // Both counts are parts of a `u32` of `Limits`.
    Allowance {
        effects: effects as u32,
        backdrops: backdrops as u32,
        bytes,
    }
}

/// A session as the scene shows it, before anything is given out.
struct Session {
    id: SessionId,
    /// What its embedder names for it.
    named: [Option<u64>; 3],
    /// Its own effects and shadows that nothing but an allowance can keep
    /// from being drawn, in the order they are served.
    own: Vec<Own>,
    /// The sessions it embeds, back to front.
    children: Vec<Session>,
    /// Whether there is any effect or shadow in it or in its children.
    any: bool,
    /// What would let all in it be drawn.
    need: Amounts,
}

/// One effect or shadow of a session.
struct Own {
    node: NodeId,
    /// How many effect nodes are on its path, itself counted.
    depth: u32,
    cost: Amounts,
}

/// Turns the scene into sessions, setting apart what falls back whatever
/// the allowances are.
struct Reader<'a> {
    conditions: Conditions,
    limits: &'a Limits,
    refused: Vec<(NodeId, Verdict)>,
}

impl Reader<'_> {
    /// `depth` is the number of effect nodes on the path to the session.
    fn session(
        &mut self,
        id: SessionId,
        named: [Option<u64>; 3],
        inside: &[Entry],
        depth: u32,
    ) -> Session {
        let mut session = Session {
            id,
            named,
            own: Vec::new(),
            children: Vec::new(),
            any: false,
            need: [0; 3],
        };
        self.entries(inside, depth, &mut session);
        // From the outside in, and front to back at each depth.
        session.own.reverse();
        session.own.sort_by_key(|own| own.depth);
        session.need = need(&session);
        session
    }

    /// Adds entries to the session they belong to.
    fn entries(&mut self, entries: &[Entry], depth: u32, session: &mut Session) {
        for entry in entries {
            match entry {
                Entry::Effect(e) => {
                    let depth = depth + 1;
                    let cost = [1, u64::from(e.backdrop), e.bytes];
                    let own = Own {
                        node: e.node,
                        depth,
                        cost,
                    };
                    self.own(own, self.effect_refusal(e, depth), session);
                    self.entries(&e.inside, depth, session);
                }
                Entry::Shadow(s) => {
                    let own = Own {
                        node: s.node,
                        depth: depth + 1,
                        cost: [0, 0, s.bytes],
                    };
                    // A shadow is content: neither depth nor a capture that
                    // omits effects leaves it out.
                    let refusal = (!self.conditions.image_item).then_some(Reason::Renderer);
                    self.own(own, refusal, session);
                }
                Entry::Viewport(v) => {
                    let named = [
                        v.share.effects.map(u64::from),
                        // A backdrop region passes only by name.
                        Some(v.share.backdrops.map_or(0, u64::from)),
                        v.share.bytes,
                    ];
                    let child = self.session(v.session, named, &v.inside, depth);
                    session.any |= child.any;
                    session.children.push(child);
                }
            }
        }
    }

    fn own(&mut self, own: Own, refusal: Option<Reason>, session: &mut Session) {
        session.any = true;
        match refusal {
            Some(reason) => self.refused.push((own.node, Verdict::FallsBack(reason))),
            None => session.own.push(own),
        }
    }

    /// Why an effect falls back whatever is left for it.
    fn effect_refusal(&self, effect: &EffectEntry, depth: u32) -> Option<Reason> {
        if !self.conditions.image_item {
            Some(Reason::Renderer)
        } else if self.conditions.omits_effects {
            Some(Reason::Capture)
        } else if depth > self.limits.depth {
            Some(Reason::Depth)
        } else if !effect.honoured {
            Some(Reason::Transform)
        } else {
            None
        }
    }
}

/// What a session spends itself if all of its own is drawn, with what its
/// children need, each up to its named share.
fn need(session: &Session) -> Amounts {
    if !session.any {
        return [0; 3];
    }
    let own = session.own.iter().map(|own| own.cost);
    let children = session
        .children
        .iter()
        .map(|c| from_fn(|i| c.need[i].min(c.named[i].unwrap_or(u64::MAX))));
    own.chain(children).fold([0; 3], |sum: Amounts, more| {
        from_fn(|i| sum[i].saturating_add(more[i]))
    })
}

/// Spends what a session holds: on its own first, then on its children.
fn serve(session: &Session, held: Amounts, decisions: &mut Decisions) {
    let mut left = held;
    for own in &session.own {
        // One that does not fit does not stop a smaller one after it.
        let fits = (0..3).all(|i| own.cost[i] <= left[i]);
        let verdict = if fits {
            left = from_fn(|i| left[i] - own.cost[i]);
            Verdict::Drawn
        } else {
            Verdict::FallsBack(Reason::Allowance)
        };
        decisions.nodes.push((own.node, verdict));
    }
    decisions.sessions.push(SessionUse {
        session: session.id,
        held: allowance(held),
        own: allowance(from_fn(|i| held[i] - left[i])),
    });
    let parts: [Vec<u64>; 3] = from_fn(|i| divide(left[i], &session.children, i));
    for (c, child) in session.children.iter().enumerate() {
        serve(child, from_fn(|i| parts[i][c]), decisions);
    }
}

/// Divides what is `left` of amount `i` among `children`, back to front:
/// what each is to hold, never more than `left` together.
fn divide(mut left: u64, children: &[Session], i: usize) -> Vec<u64> {
    let mut parts = vec![0; children.len()];
    // A named share is a most and not a reserve: what its child does not
    // need is left for the others.
    for (part, child) in parts.iter_mut().zip(children).rev() {
        if let Some(named) = child.named[i] {
            *part = named.min(child.need[i]).min(left);
            left -= *part;
        }
    }
    // An equal part of the rest for each other child, or what it needs.
    let shares = |child: &Session| child.any && child.named[i].is_none();
    let sharing = children.iter().filter(|c| shares(c)).count() as u64;
    let equal = left.checked_div(sharing).unwrap_or(0);
    for (part, child) in parts.iter_mut().zip(children) {
        if shares(child) {
            *part = child.need[i].min(equal);
            left -= *part;
        }
    }
    // What is over, to the front-most that needs more.
    for (part, child) in parts.iter_mut().zip(children).rev() {
        if shares(child) {
            let more = left.min(child.need[i] - *part);
            *part += more;
            left -= more;
        }
    }
    parts
}
