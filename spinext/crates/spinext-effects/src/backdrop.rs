// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The effect `BackdropBlur` (design/022, section 6): what is drawn beneath
//! a node, blurred, drawn within the node's clip and under its content.
//!
//! What is beneath is rendered a second time, over the region grown by the
//! reach, into level two; level one is made of it as [`crate::Blurs`] makes
//! its own, by the same [`Passes`]. What is kept and what is damaged is
//! `shapeland-effects`' to say (`Reads::Backdrop`); nothing of it is written
//! again here.
//!
//! The scene graph is the caller's, and so is the answer to what is beneath
//! ([`Beneath`]): how far down the backdrop root is, what a grant opens, in
//! which order the items lie. A backdrop inside a [`crate::BlurNode`] or
//! inside another backdrop has that node as its root and is not offered yet.
//!
//! The levels are held by a [`Blurs`], to which a backdrop is a blur without
//! content that reads something else.

use std::collections::{BTreeMap, BTreeSet};

use shapeland_effects::{
    Backdrop, Decisions, Draw, Entry, Level, Limits, NodeId, NodeWork, Reads, Verdict, Work,
};
use spinext_core::{Error, Frame, Group, GroupClip, Rect, SurfaceSize};

use crate::blurs::{Item, Place, Plan, entries_of, pixels, rect, release_failed, slot};
use crate::costs::{Remade, work_of};
use crate::{BlurNode, Blurs, Held, Passes};

/// A node with a `BackdropBlur` in one frame, in pixels of the surface.
#[derive(Clone, Debug, PartialEq)]
pub struct BackdropNode {
    /// The node, once a frame.
    pub node: NodeId,
    /// Sigma, in the node's own units, one for both axes (section 1).
    pub sigma: f64,
    /// Pixels a unit of the node: a uniform scale, more than 0.
    pub scale: f64,
    /// The whole pixel its origin is in.
    pub origin: [i32; 2],
    /// The fraction beyond it.
    pub fraction: [f64; 2],
    /// The opacity the node is drawn with, its blurred backdrop included. It
    /// is not a backdrop root for the node itself.
    pub opacity: u8,
    /// The node's own clip, which is the region. Without one every call is
    /// an error (section 6).
    pub region: Option<BackdropRegion>,
    /// What the clips above the node leave.
    pub clip: Rect,
    /// Whether it is drawn at all.
    pub visible: bool,
}

/// The clip of a [`BackdropNode`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BackdropRegion {
    /// The path: its identity and its revision.
    pub path: (u64, u64),
    /// The path as a raster, placed on the surface.
    pub clip: GroupClip,
    /// The pixels it may touch.
    pub bounds: Rect,
}

/// What is drawn beneath a node, up to its backdrop root: the caller's
/// answer, the node's own content left out.
#[derive(Clone, Copy, Debug)]
pub struct Beneath<'a> {
    /// The backdrop root (`shapeland_effects::backdrop_root`).
    pub root: NodeId,
    /// Whether the root is a node with an effect, from the scene alone:
    /// also when that is hidden, falls back or has too small a sigma. A
    /// backdrop inside another effect is not offered yet: an error.
    pub root_has_effect: bool,
    /// How many session roots the grants let it read past.
    pub grant: u32,
    /// The items, back to front, each with the pixels it may touch. They
    /// may lie anywhere; those out of reach are no part of what is read.
    /// Those that come, go or change places since the last frame are damage
    /// without the caller telling it.
    pub items: &'a [(NodeId, Rect)],
    /// The same items drawn, of the surface's size: rasters, groups and the
    /// images of effects and shadows beneath. Its background is what lies
    /// under the root's first item: the surface's for the surface's own
    /// root, else transparent. Its damage is not read.
    ///
    /// The surface's edge does not end what is beneath: beyond it lie the
    /// background and whatever of the items reaches there. (Of an effect's
    /// image nothing does: it is made for the surface.)
    ///
    /// An instance is left out of the second render if its clip or its
    /// paint does not reach there, and if its raster, or the clip of a group
    /// it is in, lies further off than the renderer takes offsets: about a
    /// million pixels. Nothing else tells what it touches, so any other one
    /// whose clip is no tighter than the surface is always rendered.
    pub frame: &'a Frame,
    /// Where what is beneath differs from the last frame taken, also beyond
    /// the surface's edge. It includes the damage of effects beneath; items
    /// that come, go or change places need not be told ([`Self::items`]).
    pub damage: &'a [Rect],
}

/// How one node is drawn.
#[derive(Clone, Debug)]
pub struct BackdropFrame {
    /// `Draw::Input` for a fallback and for a sigma too small: its content
    /// over the sharp backdrop.
    pub draw: Draw,
    /// Where the node differs from the last frame taken, in pixels of the
    /// surface and within the region; the damage of its content is the
    /// caller's to add. It is damage beneath whatever is in front.
    pub damage: Vec<Rect>,
    /// `None` if nothing of the node is seen.
    panel: Option<Panel>,
    /// `None` if it is not drawn with its effect.
    remade: Option<Remade>,
}

/// What a node that is seen is drawn as, but for its content.
#[derive(Clone, Debug)]
struct Panel {
    opacity: u8,
    clip: GroupClip,
    /// The blurred backdrop, if the effect is drawn.
    blurred: Option<Item>,
}

impl BackdropFrame {
    /// What the frame made for the node, as [`crate::BlurFrame::work`] tells
    /// it of a blur; `None` if it is not drawn with its effect. The area is
    /// that of the second render.
    ///
    /// # Panics
    ///
    /// If `decisions`, those the frame was taken with, have no charge for it.
    pub fn work(&self, decisions: &Decisions) -> Option<NodeWork> {
        work_of(self.remade.as_slice(), decisions).pop()
    }

    /// Adds the node in front of what `frame` holds: a group in group
    /// `parent`, with the node's opacity and its clip, and in it, if the
    /// effect is drawn, the blurred backdrop as one image item. The
    /// instances of the content follow, in the group whose number this
    /// gives. `None`, and nothing added, if nothing of the node is seen.
    ///
    /// The item's paint is `opaque` only if every texel of it is.
    pub fn push(&self, frame: &mut Frame, parent: u32) -> Option<u32> {
        let panel = self.panel.as_ref()?;
        frame.groups.push(Group {
            parent,
            opacity: panel.opacity,
            clip: Some(panel.clip),
        });
        let group = frame.groups.len() as u32;
        if let Some(blurred) = &panel.blurred {
            let place = Place {
                at: [0, 0],
                clip: pixels(Rect::of_surface(frame.size)),
                group,
            };
            blurred.push(place, frame);
        }
        Some(group)
    }
}

/// The backdrop blurs of one surface and what is kept of them on one
/// renderer. Every call must be given the same [`Passes`].
///
/// A frame is [`Self::start`]; [`Self::frame`] for each node, back to front,
/// since one may lie beneath the next; [`Self::finish`].
#[derive(Debug)]
pub struct Backdrops {
    /// The images and the records. What it owes is all the damage given
    /// since the last frame that was finished.
    blurs: Blurs,
    surface: SurfaceSize,
    /// What was beneath each node in the last frame.
    beneath: BTreeMap<NodeId, Vec<(NodeId, Rect)>>,
    /// The nodes of this frame that are not drawn with their effect, and the
    /// most scratch that one of the others needs.
    hidden: Vec<NodeId>,
    scratch: u64,
    /// Whether the last frame started was finished.
    is_finished: bool,
}

impl Backdrops {
    /// Holds nothing. Of `limits` only the least sigma is read here: the
    /// others are the caller's, for `decide`.
    pub fn new(surface: SurfaceSize, limits: Limits) -> Self {
        Self {
            blurs: Blurs::new(surface, limits),
            surface,
            beneath: BTreeMap::new(),
            hidden: Vec::new(),
            scratch: 0,
            is_finished: true,
        }
    }

    /// `node` as `shapeland_effects::decide` takes it, from the scene alone;
    /// `None` if nothing of it is seen or its sigma is too small. An error
    /// for a node without a clip.
    pub fn entry(&self, node: &BackdropNode) -> Result<Option<Entry>, String> {
        let blur = as_blur(node)?;
        let plans = self.plan(&blur, alone(node)?, &|_| true);
        Ok(entries_of(&plans, 0).pop())
    }

    /// The bytes that `node` takes when it is drawn: those of its images,
    /// which hold a little more than [`Self::entry`] charges, and those of
    /// the scratch, which one effect after the other uses. 0 where that
    /// gives `None`.
    pub fn needs(&self, node: &BackdropNode) -> Result<[u64; 2], String> {
        let blur = as_blur(node)?;
        let plans = self.plan(&blur, alone(node)?, &|_| true);
        let has_entry = !entries_of(&plans, 0).is_empty();
        Ok(if has_entry {
            [plans[0].image_bytes(), plans[0].scratch()]
        } else {
            [0, 0]
        })
    }

    /// The pixels of the second render of `node`, were nothing kept: the
    /// region that is seen, grown by the reach. From the scene alone: it is
    /// what a limit by area charges. 0 where [`Self::entry`] gives `None`.
    pub fn second_render(&self, node: &BackdropNode) -> Result<u64, String> {
        let blur = as_blur(node)?;
        let plans = self.plan(&blur, alone(node)?, &|_| true);
        let has_entry = !entries_of(&plans, 0).is_empty();
        Ok(if has_entry {
            plans[0].regions.input.area()
        } else {
            0
        })
    }

    /// Starts a frame in which `nodes` are all there are. Gives the damage
    /// of those that are gone, and what an error left owed: damage beneath
    /// every node.
    pub fn start(&mut self, nodes: &[NodeId]) -> Vec<Rect> {
        let was_finished = std::mem::replace(&mut self.is_finished, false);
        let nodes: BTreeMap<_, _> = nodes.iter().map(|node| (*node, None)).collect();
        let before = std::mem::replace(&mut self.blurs.parents, nodes);
        for node in before.into_keys() {
            // After a frame that was not finished no record can be relied
            // on: the caller's damage starts from the frame before it.
            if !was_finished || !self.blurs.parents.contains_key(&node) {
                self.beneath.remove(&node);
                let area = self.blurs.kept.forget(slot(node));
                self.blurs.owed.push(area);
            }
        }
        if !was_finished {
            // One rect for all, however many frames fail.
            let all = self.blurs.owed.drain(..).reduce(|all, r| all.union(r));
            self.blurs.owed.extend(all);
        }
        self.blurs.owed.retain(|r| !r.is_empty());
        self.hidden.clear();
        self.scratch = 0;
        self.blurs.owed.iter().map(|r| rect(*r)).collect()
    }

    /// Takes one node through the frame, also one that is hidden or falls
    /// back, and computes what it lacks. `decisions` holds a verdict if
    /// [`Self::entry`] gave an entry.
    ///
    /// After an error the frame is over, nothing kept counts as made, and
    /// the next [`Self::start`] gives the damage this frame would have. For
    /// a node without a clip it is an error before anything is done, and for
    /// one whose backdrop root is another effect.
    pub fn frame(
        &mut self,
        on: &mut dyn Passes,
        node: &BackdropNode,
        beneath: &Beneath<'_>,
        decisions: &Decisions,
    ) -> Result<BackdropFrame, String> {
        let blur = as_blur(node)?;
        let reads = Backdrop {
            root: beneath.root,
            grant: beneath.grant,
            ..alone(node)?
        };
        self.check(node, beneath)?;
        debug_assert!(self.blurs.parents.contains_key(&node.node), "started");
        let is_drawn = |node: NodeId| decisions.nodes.contains(&(node, Verdict::Drawn));
        let mut plans = self.plan(&blur, reads, &is_drawn);

        let before = self.beneath.insert(node.node, beneath.items.to_vec());
        let order = before.map_or_else(Vec::new, |before| reordered(&before, beneath.items));
        let damage = beneath.damage.iter().chain(&order);
        plans[0].frame.damage = damage.map(|r| pixels(*r)).collect();
        let plan = &plans[0];
        let work = self.blurs.kept.frame(slot(node.node), &plan.frame);
        self.blurs.owed.extend(&work.landing);
        if plan.is_drawn() {
            self.scratch = self.scratch.max(plan.scratch());
        } else {
            self.hidden.push(node.node);
        }

        let made = self.make(on, &plans, &work, beneath.frame, decisions);
        on.end_node();
        let remade = match made {
            Ok(remade) => remade,
            Err(e) => {
                // The records say that the levels are made. The error to tell
                // of is the first.
                let _ = self.blurs.drop_kept(on);
                return Err(format!("a backdrop blur: {e:?}"));
            }
        };
        let plan = &plans[0];
        let panel = match node.region {
            Some(region) if plan.is_seen => Some(Panel {
                opacity: node.opacity,
                clip: region.clip,
                blurred: match plan.shown() {
                    // The group has the opacity.
                    Draw::Effect => self.blurs.output(plan, 255),
                    Draw::Input | Draw::Nothing => None,
                },
            }),
            _ => None,
        };
        Ok(BackdropFrame {
            draw: plan.shown(),
            damage: work.landing.into_iter().map(rect).collect(),
            panel,
            remade,
        })
    }

    /// Makes what the one plan lacks, and releases what is no longer kept.
    /// Gives what was made if the node is drawn with its effect.
    fn make(
        &mut self,
        on: &mut dyn Passes,
        plans: &[Plan],
        work: &Work,
        beneath: &Frame,
        decisions: &Decisions,
    ) -> Result<Option<Remade>, Error> {
        let mut remade = None;
        if plans[0].is_drawn() {
            // Always of one size: the panels before this one are drawn
            // through it too.
            self.blurs.hold_cover(on, [0, 0])?;
            on.start_node(plans[0].node(), true, decisions);
            remade = Some(self.blurs.make(on, plans, 0, work, Some(beneath))?);
        }
        self.blurs.release_unused(on)?;
        Ok(remade)
    }

    /// An error for a node that would be drawn wrong.
    fn check(&self, node: &BackdropNode, beneath: &Beneath<'_>) -> Result<(), String> {
        let (id, root) = (node.node, beneath.root);
        if beneath.root_has_effect {
            return Err(format!(
                "the backdrop blur {id:?} is inside another effect, {root:?}: not offered yet"
            ));
        }
        if beneath.frame.size != self.surface {
            let size = beneath.frame.size;
            return Err(format!(
                "beneath the backdrop blur {id:?} is a frame of {size:?} and not the surface's"
            ));
        }
        Ok(())
    }

    /// The one plan of a node that [`as_blur`] gave.
    fn plan<'a>(
        &self,
        blur: &'a BlurNode,
        reads: Backdrop,
        is_drawn: &dyn Fn(NodeId) -> bool,
    ) -> Vec<Plan<'a>> {
        let mut plans = Vec::new();
        let (reads, whole) = (Reads::Backdrop(reads), self.blurs.whole());
        self.blurs
            .plan(blur, None, reads, whole, is_drawn, &mut plans);
        plans
    }

    /// Ends the frame: the images here and the scratch of `on` have `room`
    /// bytes together, if letting go of what no node drawn needs is enough:
    /// as [`crate::Blurs::frame`] does, the scratch first.
    pub fn finish(&mut self, on: &mut dyn Passes, room: u64) -> Result<(), String> {
        let made = self.blurs.make_room(on, self.scratch, &self.hidden, room);
        made.map_err(release_failed)?;
        self.blurs.owed.clear();
        self.is_finished = true;
        Ok(())
    }

    /// What is held for `node`.
    pub fn held(&self, node: NodeId) -> Held {
        self.blurs.held(node)
    }

    /// The bytes of the images held.
    pub fn bytes(&self) -> u64 {
        self.blurs.bytes()
    }

    /// Lets go of one level of `node`; no damage.
    pub fn drop_level(
        &mut self,
        on: &mut dyn Passes,
        node: NodeId,
        level: Level,
    ) -> Result<(), String> {
        self.blurs.drop_level(on, node, level)
    }

    /// Lets go of every level of every node; no damage.
    pub fn drop_kept(&mut self, on: &mut dyn Passes) -> Result<(), String> {
        self.blurs.drop_kept(on)
    }

    /// Releases all it holds on the renderer, rasters included.
    pub fn close(self, on: &mut dyn Passes) -> Result<(), String> {
        self.blurs.close(on)
    }
}

fn region_of(node: &BackdropNode) -> Result<BackdropRegion, String> {
    let id = node.node;
    node.region
        .ok_or_else(|| format!("the backdrop blur {id:?} has no clip"))
}

/// `node` as a blur that has nothing in it.
fn as_blur(node: &BackdropNode) -> Result<BlurNode, String> {
    let Rect { x0, y0, x1, y1 } = region_of(node)?.bounds;
    let [x, y] = node.origin;
    Ok(BlurNode {
        node: node.node,
        sigma: [node.sigma; 2],
        scale: node.scale,
        origin: node.origin,
        fraction: node.fraction,
        opacity: node.opacity,
        clip: node.clip,
        visible: node.visible,
        bounds: Rect::new(
            x0.saturating_sub(x),
            y0.saturating_sub(y),
            x1.saturating_sub(x),
            y1.saturating_sub(y),
        ),
        content: Vec::new(),
        damage: Vec::new(),
    })
}

/// What `node` reads besides pixels, as far as the node tells. The order of
/// what is beneath is never in it: a change of that is damage, not a miss.
fn alone(node: &BackdropNode) -> Result<Backdrop, String> {
    Ok(Backdrop {
        root: node.node,
        grant: 0,
        clip: region_of(node)?.path,
        beneath: Vec::new(),
    })
}

/// Where the order of what is beneath differs: the bounds, before and now,
/// of the items that came, went or changed places.
fn reordered(before: &[(NodeId, Rect)], now: &[(NodeId, Rect)]) -> Vec<Rect> {
    let ids = |items: &[(NodeId, Rect)]| -> Vec<NodeId> { items.iter().map(|i| i.0).collect() };
    let (was, is) = (ids(before), ids(now));
    if was == is {
        return Vec::new();
    }
    let set = |ids: Vec<NodeId>| -> BTreeSet<NodeId> { ids.into_iter().collect() };
    let (was, is) = (set(was), set(is));
    let (left, gone): (Vec<&(NodeId, Rect)>, Vec<_>) =
        before.iter().partition(|i| is.contains(&i.0));
    let (stayed, new): (Vec<&(NodeId, Rect)>, Vec<_>) =
        now.iter().partition(|i| was.contains(&i.0));
    // Two items that lie the other way round now are not both in the place
    // they had among those that stayed.
    let moved = left.into_iter().zip(stayed).filter(|(a, b)| a.0 != b.0);
    let moved = moved.flat_map(|(a, b)| [a, b]);
    moved.chain(gone).chain(new).map(|i| i.1).collect()
}
