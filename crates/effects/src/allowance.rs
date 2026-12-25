// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which effects are drawn: depth, allowances and their division among
//! sessions (design/022, section 1; design/035, sections 1, 3 and 4).

use std::array::from_fn;

use crate::{Amount, Charge, CostLimits, Limits, NodeCost, NodeId, Refusal, SessionId, Short};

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

impl Spent {
    pub(crate) fn plus(self, more: Self) -> Self {
        Self {
            area: self.area.saturating_add(more.area),
            passes: self.passes.saturating_add(more.passes),
            backdrops: self.backdrops.saturating_add(more.backdrops),
            bytes: self.bytes.saturating_add(more.bytes),
        }
    }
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
    /// part of them, are spent: also where more than that part was named.
    Memory,
    /// A limit that the root set on its display or an embedder on a
    /// viewport is spent, or a viewport that names no backdrop region has
    /// one. Of bytes, only the limit named for the session itself.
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
    /// named 10 that spends 2 has 8 left. So the limits of siblings may sum
    /// past what their embedder has left, though what they hold does not.
    /// One without a name that needs no more than an equal part has that
    /// part as its limit; one with nothing in it, the part that it would
    /// have with an effect.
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
///
/// Where several reasons hold, the first of capture, renderer, depth,
/// transform and size is given; where several amounts do not fit, the first
/// of backdrop regions, area, passes and bytes.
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
        decisions: Decisions::default(),
    };
    let session = reader.session(root, [None; 4], scene, 0);
    let mut decisions = reader.decisions;
    let [width, height] = display.map(u64::from);
    let area = (width * height).saturating_mul(4);
    let held = [
        None,
        limits.area,
        limits.passes,
        Some(area.saturating_mul(u64::from(limits.display_areas))),
    ];
    let parts = held.map(|held| Part { limit: held, held });
    serve(&session, parts, &mut decisions);
    decisions
}

/// The amounts in the order in which one is given as the reason. All are
/// divided in the same way, as numbers of one type.
const ORDER: [Amount; 4] = [
    Amount::Backdrops,
    Amount::Area,
    Amount::Passes,
    Amount::Bytes,
];
/// The place of the bytes in [`ORDER`].
const BYTES: usize = 3;

/// A number for each of [`ORDER`].
type Amounts = [u64; 4];

/// A limit on each of [`ORDER`], or none.
type Limited = [Option<u64>; 4];

fn plus(a: Amounts, b: Amounts) -> Amounts {
    from_fn(|i| a[i].saturating_add(b[i]))
}

fn spent([backdrops, area, passes, bytes]: Amounts) -> Spent {
    Spent {
        area,
        passes,
        backdrops: backdrops.try_into().unwrap_or(u32::MAX),
        bytes,
    }
}

fn allowance([backdrops, area, passes, bytes]: Limited) -> Allowance {
    Allowance {
        area,
        passes,
        // A part of a `u32` that an embedder names.
        backdrops: backdrops.map(|n| n as u32),
        // The root's are limited, and so are all parts of them.
        bytes: bytes.unwrap_or(u64::MAX),
    }
}

/// A session as the scene shows it, before anything is given out.
struct Session {
    id: SessionId,
    /// What its embedder names for it.
    named: Limited,
    /// Its own effects and shadows that nothing but an amount can keep from
    /// being drawn, in the order they are served.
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
    backdrop: bool,
    charge: Charge,
}

impl Own {
    /// What it adds to what its session spends, whose largest scratch so far
    /// is `scratch`.
    fn needs(&self, scratch: u64) -> Amounts {
        let Charge {
            area,
            passes,
            images,
            scratch: own,
        } = self.charge;
        let bytes = images.saturating_add(own.saturating_sub(scratch));
        [self.backdrop.into(), area, passes, bytes]
    }
}

/// Turns the scene into sessions, setting apart what falls back whatever
/// the limits on amounts are.
struct Reader<'a> {
    conditions: Conditions,
    limits: &'a Limits,
    /// Every charge, and what is set apart.
    decisions: Decisions,
}

impl Reader<'_> {
    /// `depth` is the number of effect nodes on the path to the session.
    fn session(&mut self, id: SessionId, named: Limited, inside: &[Entry], depth: u32) -> Session {
        let mut session = Session {
            id,
            named,
            own: Vec::new(),
            children: Vec::new(),
            any: false,
            need: [0; 4],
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
                    let own = Own {
                        node: e.node,
                        depth,
                        backdrop: e.backdrop,
                        charge: e.charge,
                    };
                    self.own(own, self.effect_refusal(e, depth), session);
                    self.entries(&e.inside, depth, session);
                }
                Entry::Shadow(s) => {
                    let own = Own {
                        node: s.node,
                        depth: depth + 1,
                        backdrop: false,
                        charge: s.charge,
                    };
                    self.own(own, self.shadow_refusal(s), session);
                }
                Entry::Viewport(v) => {
                    let named = [
                        // A backdrop region passes only by name.
                        Some(v.limits.backdrops.into()),
                        v.limits.area,
                        v.limits.passes,
                        v.limits.bytes,
                    ];
                    let child = self.session(v.session, named, &v.inside, depth);
                    session.any |= child.any;
                    session.children.push(child);
                }
            }
        }
    }

    fn own(&mut self, own: Own, reason: Option<Reason>, session: &mut Session) {
        session.any = true;
        self.decisions.charges.push(NodeCost {
            node: own.node,
            session: session.id,
            charge: own.charge,
        });
        match reason {
            Some(reason) => self.decisions.refuse(Refusal {
                node: own.node,
                session: session.id,
                reason,
                short: None,
            }),
            None => session.own.push(own),
        }
    }

    /// Why an effect falls back whatever is left for it.
    fn effect_refusal(&self, effect: &EffectEntry, depth: u32) -> Option<Reason> {
        if self.conditions.omits_effects {
            Some(Reason::Capture)
        } else if !self.conditions.image_item {
            Some(Reason::Renderer)
        } else if depth > self.limits.depth {
            Some(Reason::Depth)
        } else if !effect.honoured {
            Some(Reason::Transform)
        } else if !effect.within_size {
            Some(Reason::Size)
        } else {
            None
        }
    }

    /// Why a shadow is left out whatever is left for it. It is content:
    /// neither depth nor a capture that omits effects leaves it out.
    fn shadow_refusal(&self, shadow: &ShadowEntry) -> Option<Reason> {
        if !self.conditions.image_item {
            Some(Reason::Renderer)
        } else if !shadow.within_size {
            Some(Reason::Size)
        } else {
            None
        }
    }
}

impl Decisions {
    /// The verdict and the list agree: this alone adds a fallback to either.
    fn refuse(&mut self, refusal: Refusal) {
        let verdict = Verdict::FallsBack(refusal.reason);
        self.nodes.push((refusal.node, verdict));
        self.refusals.push(refusal);
    }
}

/// What a session spends itself if all of its own is drawn, with what its
/// children need, each up to what is named for it.
fn need(session: &Session) -> Amounts {
    let mut need: Amounts = [0; 4];
    let mut scratch = 0;
    for own in &session.own {
        need = plus(need, own.needs(scratch));
        scratch = scratch.max(own.charge.scratch);
    }
    for child in &session.children {
        let most = child.named.map(|named| named.unwrap_or(u64::MAX));
        need = plus(need, from_fn(|i| child.need[i].min(most[i])));
    }
    need
}

/// What a session has of one amount.
#[derive(Clone, Copy, Default)]
struct Part {
    /// The most it may spend with all it embeds. Over `held` only where it
    /// needs less than its limit, so that it cannot spend the difference.
    limit: Option<u64>,
    /// The limit, or what it needs if that is less; none without a limit.
    held: Option<u64>,
}

/// Spends what a session may: on its own first, then on its children.
fn serve(session: &Session, parts: [Part; 4], decisions: &mut Decisions) {
    let limit = parts.map(|part| part.limit);
    // A name past what the embedder has left is not what stops it.
    let is_named = limit[BYTES] == session.named[BYTES];
    let mut own_spent: Amounts = [0; 4];
    let mut scratch = 0;
    for own in &session.own {
        let needs = own.needs(scratch);
        let short = (0..4).find_map(|i| {
            // What is spent under a limit is never more than the limit.
            let left = limit[i]? - own_spent[i];
            let needed = needs[i];
            (needed > left).then_some((ORDER[i], Short { needed, left }))
        });
        let Some((amount, short)) = short else {
            own_spent = plus(own_spent, needs);
            scratch = scratch.max(own.charge.scratch);
            decisions.nodes.push((own.node, Verdict::Drawn));
            continue;
        };
        // One that does not fit does not stop a smaller one after it.
        decisions.refuse(Refusal {
            node: own.node,
            session: session.id,
            reason: if amount == Amount::Bytes && !is_named {
                Reason::Memory
            } else {
                Reason::Limit(amount)
            },
            short: Some(short),
        });
    }
    let left: Limited = from_fn(|i| limit[i].map(|limit| limit - own_spent[i]));
    decisions.sessions.push(SessionUse {
        session: session.id,
        held: allowance(parts.map(|part| part.held)),
        own: spent(own_spent),
        left: allowance(left),
    });
    let divided: [Vec<Part>; 4] = from_fn(|i| divide(left[i], &session.children, i));
    for (c, child) in session.children.iter().enumerate() {
        serve(child, from_fn(|i| divided[i][c]), decisions);
    }
}

/// Divides what is `left` of the amount at place `i` among `children`, back
/// to front. What they hold is never more than `left` together.
fn divide(left: Option<u64>, children: &[Session], i: usize) -> Vec<Part> {
    let mut parts = vec![Part::default(); children.len()];
    // A named limit is a most and not a reserve: what its child does not
    // need is left for the others.
    let mut rest = left;
    for (part, child) in parts.iter_mut().zip(children).rev() {
        if let Some(named) = child.named[i] {
            let limit = rest.map_or(named, |rest| named.min(rest));
            let held = limit.min(child.need[i]);
            rest = rest.map(|rest| rest - held);
            *part = Part {
                limit: Some(limit),
                held: Some(held),
            };
        }
    }
    // Without a limit here, those without a name have none either.
    let Some(mut rest) = rest else {
        return parts;
    };
    // An equal part of the rest for each other child, or what it needs.
    let is_unnamed = |child: &Session| child.named[i].is_none();
    let sharing = children.iter().filter(|c| is_unnamed(c) && c.any).count() as u64;
    let equal = rest.checked_div(sharing).unwrap_or(0);
    // Of one with nothing in it: what it would have if it shared.
    let of_empty = rest / (sharing + 1);
    for (part, child) in parts.iter_mut().zip(children) {
        if is_unnamed(child) {
            let limit = if child.any { equal } else { of_empty };
            let held = limit.min(child.need[i]);
            rest -= held;
            *part = Part {
                limit: Some(limit),
                held: Some(held),
            };
        }
    }
    // What is over, to the front-most that needs more.
    for (part, child) in parts.iter_mut().zip(children).rev() {
        if is_unnamed(child)
            && let Some(held) = part.held
            && child.need[i] > held
        {
            let more = rest.min(child.need[i] - held);
            *part = Part {
                limit: Some(held + rest),
                held: Some(held + more),
            };
            rest -= more;
        }
    }
    parts
}
