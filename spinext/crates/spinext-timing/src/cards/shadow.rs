// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `ShapeShadow` (design/022, section 3a) for a rounded rectangle with
//! equal corners: the shadow's coverage image, made in closed form at the
//! working scale, kept between frames and drawn as an image item.
//!
//! What is computed is `shapeland-effects`' where it has it: the working
//! scale, the reach, the bounds, which shadows are drawn. Here are the key,
//! the image and the record of what is kept.
//!
//! An image is a function of its [`Key`] and of nothing else, so an image
//! kept under an equal key is the image that would be made. Colour, opacity,
//! clips and a move by whole pixels are not in the key.
//!
//! The renderer's image pool is the atlas: a shadow has an image of its
//! own, and the renderer copies all that a frame wrote by one dispatch
//! (design/024, section 2). So the passes of a frame do not grow with its
//! shadows. The texels are evaluated on the CPU and written
//! ([`Shadows::frame`]) or by an effect crate's passes
//! ([`Shadows::frame_on`]).

use std::array::from_fn;
use std::collections::{BTreeMap, BTreeSet};

use shapeland_effects::{
    Charge, Conditions, Decisions, Entry, Limits, NodeCost, NodeId, NodeWork, SessionId,
    ShadowEntry, Verdict, decide, reach, shadow_bounds, working_level,
};
use spinext_core::limits::{MAX_PAINT_ENLARGEMENT, MAX_PAINT_ORIGIN};
use spinext_core::{
    Color, Error, Frame, ImageDesc, ImageId, ImageKind, Instance, Paint, RasterId, Rect, Renderer,
    SurfaceSize, TexelRect,
};

use spinext_effects::coverage::{Outline, blurred};
use spinext_effects::{Passes, ShadowJob};

/// The parts of a pixel a position is rounded to.
const PARTS: f64 = 256.0;

/// A rounded rectangle whose first corner is at (0, 0), its four corners
/// circular and equal.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoundRect {
    /// Width and height.
    pub size: [f64; 2],
    /// The corners' radius. More than half the shorter side counts as that.
    pub radius: f64,
}

/// The content `ShapeShadow`, in its node's own units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShapeShadow {
    /// The caster.
    pub caster: RoundRect,
    /// How far the shadow is moved from the caster.
    pub offset: [f64; 2],
    /// The blur. One that comes to less than `Limits::least_sigma` pixels
    /// counts as that many, since the closed form has no value at 0. A
    /// pixel on such an edge differs by up to 12 levels of 255 from the
    /// part of its area that the caster covers.
    pub sigma: f64,
    /// The colour, premultiplied; its alpha is the shadow's strength.
    pub color: Color,
}

/// A `ShapeShadow` in a frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShadowNode {
    /// Its node, once a frame.
    pub node: NodeId,
    /// The content.
    pub shadow: ShapeShadow,
    /// Where the node's origin is, in pixels of the surface.
    pub position: [f64; 2],
    /// Pixels a unit of the node: a uniform scale, more than 0.
    pub scale: f64,
    /// The opacity it is drawn with.
    pub opacity: u8,
    /// What the clips above it leave, in pixels of the surface.
    pub clip: Rect,
}

/// All that the pass that makes a coverage image reads, in pixels. The
/// transform and the scale of the target are in it by what they do to the
/// caster and to sigma.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Key {
    /// The caster's width and height.
    pub size: [f64; 2],
    /// Its corners' radius, at most half the shorter side.
    pub radius: f64,
    /// The blur's sigma, at least `Limits::least_sigma`.
    pub sigma: f64,
    /// The fraction of the position (the node's and the offset) on the
    /// pixel grid, in 256ths of a pixel. Rounded to them, a position keeps
    /// its fraction over a move by whole pixels, which the bits of an `f64`
    /// do not.
    pub fraction: [u8; 2],
}

impl Key {
    /// The working scale's m: a texel is 2^m pixels a side. At most 8, what
    /// a paint can enlarge by.
    pub fn level(&self) -> u8 {
        // At most 31.
        MAX_PAINT_ENLARGEMENT.min(working_level(self.sigma) as u8)
    }

    /// A texel's side in pixels.
    fn texel(&self) -> f64 {
        f64::from(1u32 << self.level())
    }

    /// The caster's first corner in the image, in pixels.
    fn corner(&self) -> [f64; 2] {
        self.fraction
            .map(|f| f64::from(reach(self.sigma)) + f64::from(f) / PARTS)
    }

    /// The image's width and height in texels: the caster grown by the
    /// reach, from the whole pixel its first corner is in, whole and never
    /// cut to a view.
    pub fn image_size(&self) -> [u32; 2] {
        let corner = self.corner();
        from_fn(|i| {
            let end = corner[i] + self.size[i] + f64::from(reach(self.sigma));
            (end / self.texel()).ceil() as u32
        })
    }

    /// The pass that makes `image` this key's: its texels are
    /// [`Self::coverage`]'s where the passes are the CPU's.
    pub fn job(&self, image: ImageId) -> ShadowJob {
        ShadowJob {
            image,
            corner: self.corner(),
            size: self.size,
            radius: self.radius,
            sigma: self.evaluated_sigma(),
            level: self.level(),
        }
    }

    /// The sigma that enlarging by 2^m makes this one (D-114's correction).
    fn evaluated_sigma(&self) -> f64 {
        // The variance that linear enlarging by 2^m adds is 1/6 + 1/(12·4^m)
        // square texels, a texel having 4^m square pixels.
        let enlarging = if self.level() == 0 {
            0.0
        } else {
            self.texel() * self.texel() / 6.0 + 1.0 / 12.0
        };
        (self.sigma * self.sigma - enlarging).sqrt()
    }

    /// The image. It need not be one that a renderer can hold.
    fn desc(&self) -> ImageDesc {
        let [width, height] = self.image_size();
        ImageDesc {
            width,
            height,
            kind: ImageKind::Coverage,
        }
    }

    /// The image's texels, one byte each, row by row from the top: the
    /// blurred coverage at the texel's centre, by closed form.
    pub fn coverage(&self) -> Vec<u8> {
        let outline = Outline {
            at: self.corner(),
            size: self.size,
            radius: self.radius,
        };
        let texels = self.image_size().map(|n| n as usize);
        blurred(&outline, self.evaluated_sigma(), self.texel(), texels)
    }
}

/// How a shadow is drawn on a surface.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plan {
    /// What its image is.
    pub key: Key,
    /// The surface pixel at the first corner of the image.
    pub origin: [i32; 2],
    /// `shapeland_effects::shadow_bounds`: nothing is drawn outside, and
    /// this is what the shadow damages when it changes.
    pub bounds: Rect,
}

impl Plan {
    /// The plan of `shadow` on a node at `position`, `scale` pixels a unit;
    /// `None` for a caster without area.
    pub fn new(shadow: &ShapeShadow, position: [f64; 2], scale: f64) -> Option<Self> {
        let size = shadow.caster.size.map(|s| s * scale);
        let corner: [f64; 2] = from_fn(|i| position[i] + shadow.offset[i] * scale);
        let has_area = size.iter().all(|s| *s > 0.0);
        if !has_area || !size.iter().chain(&corner).all(|v| v.is_finite()) {
            return None;
        }
        let [(x, fx), (y, fy)] = corner.map(on_grid);
        let half = 0.5 * size[0].min(size[1]);
        let key = Key {
            size,
            radius: (shadow.caster.radius * scale).max(0.0).min(half),
            sigma: (shadow.sigma * scale).max(Limits::DEFAULT.least_sigma),
            fraction: [fx, fy],
        };
        // The bounds of what is drawn, whose corner is on the grid of PARTS.
        let corner = [x + f64::from(fx) / PARTS, y + f64::from(fy) / PARTS];
        let caster = [
            corner[0],
            corner[1],
            corner[0] + size[0],
            corner[1] + size[1],
        ];
        let bounds = shadow_bounds(caster, [0.0, 0.0], key.sigma);
        let reach = f64::from(reach(key.sigma));
        Some(Self {
            key,
            origin: [x, y].map(|v| (v - reach) as i32),
            bounds: Rect::new(bounds.x0, bounds.y0, bounds.x1, bounds.y1),
        })
    }

    /// The bytes of its image, one a texel, whether or not one can be made.
    pub fn bytes(&self) -> u64 {
        let [width, height] = self.key.image_size().map(u64::from);
        width * height
    }

    /// The surface pixels its image lands on.
    pub fn footprint(&self) -> Rect {
        let [x, y] = self.origin;
        let [w, h] = self
            .key
            .image_size()
            .map(|n| (f64::from(n) * self.key.texel()) as i32);
        Rect::new(x, y, x.saturating_add(w), y.saturating_add(h))
    }

    /// Whether a renderer that holds images can hold and draw this one.
    fn is_within_limits(&self) -> bool {
        let near = |v: &i32| v.unsigned_abs() <= MAX_PAINT_ORIGIN as u32;
        self.key.desc().validate().is_ok() && self.origin.iter().all(near)
    }
}

/// The whole pixel `v` is in and the fraction beyond it in [`PARTS`], `v`
/// rounded to them, halves up: up on both sides of 0, so that a move by
/// whole pixels keeps the fraction.
pub(crate) fn on_grid(v: f64) -> (f64, u8) {
    let parts = (v * PARTS + 0.5).floor();
    let whole = (parts / PARTS).floor();
    (whole, (parts - whole * PARTS) as u8)
}

/// The pixels in both.
pub(crate) fn meet(r: Rect, s: Rect) -> Rect {
    Rect::new(
        r.x0.max(s.x0),
        r.y0.max(s.y0),
        r.x1.min(s.x1),
        r.y1.min(s.y1),
    )
}

/// A kept image as an item of a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Item {
    /// The coverage image.
    pub image: ImageId,
    /// Its texels: all of them.
    pub source: TexelRect,
    /// [`Plan::origin`].
    pub origin: [i32; 2],
    /// [`Key::level`].
    pub level: u8,
    /// The shadow's colour.
    pub color: Color,
    /// The node's opacity.
    pub opacity: u8,
    /// The node's clip.
    pub clip: Rect,
}

impl Item {
    /// Adds the item in front of what `frame` holds: an instance of `cover`
    /// at (0, 0), whose coverage must be full over the surface, and its
    /// paint.
    pub fn push(&self, frame: &mut Frame, cover: RasterId) {
        frame.paints.push(Paint {
            instance: frame.instances.len() as u32,
            image: self.image,
            source: self.source,
            ax: self.origin[0],
            ay: self.origin[1],
            m: self.level,
            opaque: false,
        });
        frame.instances.push(Instance {
            raster: cover,
            dx: 0,
            dy: 0,
            color: self.color,
            opacity: self.opacity,
            // Cut to the surface it is within what a frame takes.
            clip: meet(self.clip, Rect::of_surface(frame.size)),
            group: 0,
        });
    }
}

/// What [`Shadows::frame`] gives.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShadowFrame {
    /// An item for each node given, in their order; `None` for a shadow
    /// that is left out or that shows nothing.
    pub items: Vec<Option<Item>>,
    /// The nodes whose images this frame made, in their order. A frame that
    /// makes none writes and creates none.
    pub made: Vec<NodeId>,
    /// Where the shadows differ from the last frame given, in pixels of
    /// the surface: section 5's table. Empty when nothing differs.
    pub damage: Vec<Rect>,
}

impl ShadowFrame {
    /// What the frame made for every shadow drawn of `nodes`, those it was
    /// given, by the `decisions` it was taken with: once each, in their
    /// order. That is the bytes of its image, or 0 where it was kept. No
    /// content is rendered for a shadow, and the pass that makes the images
    /// is one for all: it is told as a time and is no node's.
    ///
    /// # Panics
    ///
    /// If `decisions` have no charge for one of them.
    pub fn work(&self, nodes: &[ShadowNode], decisions: &Decisions) -> Vec<NodeWork> {
        let costs = decisions.charges.iter().map(|cost| (cost.node, cost));
        let costs: BTreeMap<NodeId, &NodeCost> = costs.collect();
        let made: BTreeSet<NodeId> = self.made.iter().copied().collect();
        let drawn = nodes.iter().zip(&self.items);
        let drawn = drawn.filter_map(|(node, item)| item.is_some().then_some(node.node));
        let work = |node: NodeId| {
            let cost = costs[&node];
            NodeWork {
                node,
                session: cost.session,
                area: 0,
                passes: 0,
                // The image is charged as it is made, without rounding.
                bytes: if made.contains(&node) {
                    cost.charge.images
                } else {
                    0
                },
            }
        };
        drawn.map(work).collect()
    }
}

/// An image held for a node.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Kept {
    /// The image.
    pub image: ImageId,
    /// What it was made from.
    pub key: Key,
}

/// The shadows of one surface and what is kept of them on one renderer,
/// which every call must be given.
///
/// Rules, all from design/022:
/// - A shadow *shows nothing* at opacity 0, without area, or where its
///   bounds, its clip and the surface do not meet. It is then charged
///   nothing and nothing is made for it.
/// - Which of the others are drawn is `shapeland_effects::decide`'s, from
///   the scene alone: one session, each shadow charged its image's bytes,
///   with no image item where the renderer holds no images
///   (`Error::NoImages`). One whose image passes the renderer's limits on
///   an image is given to it as well, as not within size: it is then left
///   out by name and with its charge, where a shadow only missing here would
///   be missing without a word.
/// - A drawn shadow's image is used if it was made from an equal key, else
///   made in this frame. Nothing is shown late.
/// - The image of a node that is not drawn is held while the images held
///   fit in the allowance together; the least recently drawn goes first.
/// - A node not given is forgotten: its image is released, and where it was
///   shown is damage.
#[derive(Debug)]
pub struct Shadows {
    surface: SurfaceSize,
    limits: Limits,
    /// Whether the renderer may hold images: until it has said it does not.
    holds_images: bool,
    /// The images held.
    held: BTreeMap<NodeId, Held>,
    /// The shadows of the last frame given.
    shown: BTreeMap<NodeId, Seen>,
    /// The damage of frames that ended in an error.
    owed: Vec<Rect>,
    /// The frames taken.
    frames: u64,
}

/// An image held, whether or not it is drawn.
#[derive(Clone, Copy, Debug)]
struct Held {
    kept: Kept,
    bytes: u64,
    /// The frame it was last drawn in and its place there from the back.
    drawn: (u64, usize),
}

/// All that a shadow's pixels depend on: two equal ones are the same
/// picture, whichever image it is drawn from.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Seen {
    plan: Plan,
    color: Color,
    opacity: u8,
    /// The surface pixels it may change: its bounds inside its clip.
    area: Rect,
}

impl Seen {
    /// How `node` is seen if it is drawn; `None` if it shows nothing. One
    /// that no image can hold is given too, since only a verdict leaves out
    /// a shadow that would show.
    fn of(node: &ShadowNode, surface: SurfaceSize) -> Option<Self> {
        let plan = Plan::new(&node.shadow, node.position, node.scale)?;
        let area = meet(meet(plan.bounds, node.clip), Rect::of_surface(surface));
        let shows = node.opacity > 0 && !area.is_empty();
        shows.then_some(Self {
            plan,
            color: node.shadow.color,
            opacity: node.opacity,
            area,
        })
    }
}

/// What is drawn of the nodes of a frame.
struct Decided {
    /// A shadow a node; `None` for one left out or that shows nothing.
    seen: Vec<Option<Seen>>,
    /// The bytes all images may have together.
    allowance: u64,
}

impl Shadows {
    /// Holds nothing. `surface` is the display whose allowance is divided.
    pub fn new(surface: SurfaceSize, limits: Limits) -> Self {
        Self {
            surface,
            limits,
            holds_images: true,
            held: BTreeMap::new(),
            shown: BTreeMap::new(),
            owed: Vec::new(),
            frames: 0,
        }
    }

    /// Takes every shadow of the scene, back to front, through one frame,
    /// writing to `r` the images it lacks. The nodes' order among
    /// themselves and among other content is the caller's, and so is the
    /// damage when it changes.
    ///
    /// After an error an image that was not written does not count as made,
    /// and the next frame's damage covers whatever this one's would have.
    pub fn frame(
        &mut self,
        r: &mut dyn Renderer,
        nodes: &[ShadowNode],
    ) -> Result<ShadowFrame, String> {
        self.frames += 1;
        let mut decided = self.decide(nodes);
        let mut made = self.make(&mut Written(r), nodes, &decided);
        if made == Err(Error::NoImages) {
            self.holds_images = false;
            decided = self.decide(nodes);
            made = Ok(Vec::new());
        }
        self.shown(nodes, &decided, made)
    }

    /// The frame of what was decided, whose images are `made` or were not.
    fn shown(
        &mut self,
        nodes: &[ShadowNode],
        decided: &Decided,
        made: Result<Vec<NodeId>, Error>,
    ) -> Result<ShadowFrame, String> {
        let ids = nodes.iter().map(|n| n.node);
        let shown: BTreeMap<NodeId, Seen> = ids
            .zip(&decided.seen)
            .filter_map(|(id, seen)| Some((id, (*seen)?)))
            .collect();
        self.owe(&shown);
        let made = made.map_err(|e| {
            // One rect for all, however many frames fail.
            self.owed = self.owed.iter().copied().reduce(join).into_iter().collect();
            format!("a shadow's image: {e:?}")
        })?;
        self.shown = shown;
        let item = |(node, seen): (&ShadowNode, &Option<Seen>)| {
            let Plan { key, origin, .. } = (*seen)?.plan;
            Some(Item {
                image: self.held.get(&node.node)?.kept.image,
                source: TexelRect::of_image(key.desc()),
                origin,
                level: key.level(),
                color: node.shadow.color,
                opacity: node.opacity,
                clip: node.clip,
            })
        };
        Ok(ShadowFrame {
            items: nodes.iter().zip(&decided.seen).map(item).collect(),
            made,
            damage: std::mem::take(&mut self.owed),
        })
    }

    /// `node` as `shapeland_effects::decide` takes it, from the scene
    /// alone; `None` for one that shows nothing.
    pub fn entry(&self, node: &ShadowNode) -> Option<Entry> {
        let seen = Seen::of(node, self.surface)?;
        Some(Entry::Shadow(ShadowEntry {
            node: node.node,
            within_size: seen.plan.is_within_limits(),
            // Closed-form: nothing is drawn again. One that no image can
            // hold is charged what it would take, as any effect that falls
            // back is.
            charge: Charge {
                images: seen.plan.bytes(),
                ..Charge::default()
            },
        }))
    }

    /// The bytes the images have after a frame of `nodes` by `decisions` if
    /// it lets go of none that is hidden.
    pub(super) fn wanted(&self, nodes: &[ShadowNode], decisions: &Decisions) -> u64 {
        let seen = self.decided(nodes, decisions, 0).seen;
        let bytes = |(node, seen): (&ShadowNode, &Option<Seen>)| match seen {
            Some(seen) => seen.plan.bytes(),
            None => self.held.get(&node.node).map_or(0, |held| held.bytes),
        };
        nodes.iter().zip(&seen).map(bytes).sum()
    }

    /// As [`Self::frame`], but the images it lacks are made by `on`, all in
    /// one pass, and which shadows are drawn is said by `decisions`, which
    /// holds a verdict for every [`Self::entry`]: for shadows that share
    /// the display's allowance with other effects. The images held have
    /// `allowance` bytes together.
    ///
    /// One [`Shadows`] is given to either this or [`Self::frame`]. Its
    /// images are then released by `on` ([`Self::drop_images_on`]).
    pub fn frame_on(
        &mut self,
        on: &mut dyn Passes,
        nodes: &[ShadowNode],
        decisions: &Decisions,
        allowance: u64,
    ) -> Result<ShadowFrame, String> {
        self.frames += 1;
        let decided = self.decided(nodes, decisions, allowance);
        let mut images = Computed {
            on,
            jobs: Vec::new(),
        };
        let mut made = self.make(&mut images, nodes, &decided);
        let Computed { on, jobs } = images;
        if made.is_ok()
            && let Err(e) = on.shadows(&jobs)
        {
            made = Err(e);
        }
        if made.is_err() {
            for job in jobs {
                self.held.retain(|_, held| held.kept.image != job.image);
                // The error to tell of is the first.
                let _ = on.release_image(job.image);
            }
        }
        self.shown(nodes, &decided, made)
    }

    /// As [`Self::drop_images`], for images made by `on`.
    pub fn drop_images_on(&mut self, on: &mut dyn Passes) -> Result<(), String> {
        let jobs = Vec::new();
        self.drop_from(&mut Computed { on, jobs })
    }

    /// Which shadows are drawn, from the scene alone.
    fn decide(&self, nodes: &[ShadowNode]) -> Decided {
        let entries: Vec<Entry> = nodes.iter().filter_map(|n| self.entry(n)).collect();
        let display = [self.surface.width, self.surface.height];
        let conditions = Conditions {
            image_item: self.holds_images,
            omits_effects: false,
        };
        let decisions = decide(SessionId(0), &entries, display, conditions, &self.limits);
        // There is one session, and it holds the whole of it.
        let allowance = decisions.sessions.iter().map(|s| s.held.bytes).sum();
        self.decided(nodes, &decisions, allowance)
    }

    /// What is drawn of `nodes` by `decisions`, which have a verdict for
    /// every entry of theirs.
    fn decided(&self, nodes: &[ShadowNode], decisions: &Decisions, allowance: u64) -> Decided {
        let drawn: BTreeSet<NodeId> = decisions
            .nodes
            .iter()
            .filter(|(_, verdict)| *verdict == Verdict::Drawn)
            .map(|(node, _)| *node)
            .collect();
        let seen = |n: &ShadowNode| {
            let seen = Seen::of(n, self.surface);
            seen.filter(|_| drawn.contains(&n.node))
        };
        Decided {
            seen: nodes.iter().map(seen).collect(),
            allowance,
        }
    }

    /// Lets go of the images that have no node or no room and makes those
    /// that the shadows drawn lack; which these are.
    fn make(
        &mut self,
        images: &mut dyn Images,
        nodes: &[ShadowNode],
        decided: &Decided,
    ) -> Result<Vec<NodeId>, Error> {
        let given: BTreeSet<NodeId> = nodes.iter().map(|n| n.node).collect();
        let held: Vec<NodeId> = self.held.keys().copied().collect();
        for node in held {
            if !given.contains(&node) {
                self.let_go(images, node)?;
            }
        }

        let drawn = || {
            let pairs = nodes.iter().zip(&decided.seen).enumerate();
            pairs.filter_map(|(place, (n, seen))| Some((place, n.node, (*seen)?.plan)))
        };
        let in_use: BTreeSet<NodeId> = drawn().map(|(_, node, _)| node).collect();
        let idle = self.held.iter().filter(|(node, _)| !in_use.contains(node));
        let mut idle: Vec<(NodeId, Held)> = idle.map(|(node, held)| (*node, *held)).collect();
        idle.sort_by_key(|(_, held)| held.drawn);
        let mut bytes: u64 = drawn().map(|(_, _, plan)| plan.bytes()).sum();
        bytes += idle.iter().map(|(_, held)| held.bytes).sum::<u64>();
        for (node, held) in idle {
            if bytes <= decided.allowance {
                break;
            }
            self.let_go(images, node)?;
            bytes -= held.bytes;
        }

        let mut made = Vec::new();
        for (place, node, plan) in drawn() {
            let drawn = (self.frames, place);
            if let Some(held) = self.held.get_mut(&node)
                && held.kept.key == plan.key
            {
                held.drawn = drawn;
                continue;
            }
            self.let_go(images, node)?;
            let kept = Kept {
                image: images.make(&plan.key)?,
                key: plan.key,
            };
            let bytes = plan.bytes();
            self.held.insert(node, Held { kept, bytes, drawn });
            made.push(node);
        }
        Ok(made)
    }

    /// Releases what is held for `node`, if anything is.
    fn let_go(&mut self, images: &mut dyn Images, node: NodeId) -> Result<(), Error> {
        match self.held.remove(&node) {
            Some(held) => images.release(held.kept.image),
            None => Ok(()),
        }
    }

    /// Adds to the damage owed where `shown` differs from the last frame
    /// given.
    fn owe(&mut self, shown: &BTreeMap<NodeId, Seen>) {
        for (one, other) in [(&self.shown, shown), (shown, &self.shown)] {
            for (node, seen) in one {
                if other.get(node) != Some(seen) && !self.owed.contains(&seen.area) {
                    self.owed.push(seen.area);
                }
            }
        }
    }

    /// What is held for `node`.
    pub fn kept(&self, node: NodeId) -> Option<Kept> {
        self.held.get(&node).map(|held| held.kept)
    }

    /// The bytes of the images held, one a texel.
    pub fn bytes(&self) -> u64 {
        self.held.values().map(|held| held.bytes).sum()
    }

    /// Releases every image. What the last frame showed is still known, so
    /// this alone damages nothing.
    pub fn drop_images(&mut self, r: &mut dyn Renderer) -> Result<(), String> {
        self.drop_from(&mut Written(r))
    }

    fn drop_from(&mut self, images: &mut dyn Images) -> Result<(), String> {
        while let Some((node, _)) = self.held.first_key_value() {
            let node = *node;
            self.let_go(images, node)
                .map_err(|e| format!("release a shadow's image: {e:?}"))?;
        }
        Ok(())
    }
}

/// The least rect that holds both, neither being empty.
pub(crate) fn join(r: Rect, s: Rect) -> Rect {
    Rect::new(
        r.x0.min(s.x0),
        r.y0.min(s.y0),
        r.x1.max(s.x1),
        r.y1.max(s.y1),
    )
}

/// The way images are made and released.
trait Images {
    /// The image of `key`.
    fn make(&mut self, key: &Key) -> Result<ImageId, Error>;

    fn release(&mut self, image: ImageId) -> Result<(), Error>;
}

/// Images computed here and written to a renderer.
struct Written<'a>(&'a mut dyn Renderer);

impl Images for Written<'_> {
    fn make(&mut self, key: &Key) -> Result<ImageId, Error> {
        let desc = key.desc();
        let image = self.0.create_image(desc)?;
        let (whole, bytes) = (TexelRect::of_image(desc), key.coverage());
        if let Err(e) = self.0.write_image(image, whole, &bytes) {
            // The write's error is the one to tell of.
            let _ = self.0.release_image(image);
            return Err(e);
        }
        Ok(image)
    }

    fn release(&mut self, image: ImageId) -> Result<(), Error> {
        self.0.release_image(image)
    }
}

/// Images that the passes make, all together after the last is asked for.
struct Computed<'a> {
    on: &'a mut dyn Passes,
    jobs: Vec<ShadowJob>,
}

impl Images for Computed<'_> {
    fn make(&mut self, key: &Key) -> Result<ImageId, Error> {
        let image = self.on.renderer().create_image(key.desc())?;
        self.jobs.push(key.job(image));
        Ok(image)
    }

    fn release(&mut self, image: ImageId) -> Result<(), Error> {
        self.on.release_image(image)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use spinext_effects::coverage::erf;

    /// An edge read through the enlargement is as wide as sigma says, where
    /// sigma is the fewest texels. How far it is off is fitted: the edge
    /// less the one meant, against how that changes with sigma.
    ///
    /// Catches: what enlarging adds not taken off (1.5% of sigma), which
    /// the bound of 4 levels lets through.
    #[test]
    fn enlarging_is_made_up_for() {
        for sigma in [5.0, 10.0, 20.0, 40.0] {
            let key = Key {
                size: [20.0 * sigma, 20.0 * sigma],
                radius: 0.0,
                sigma,
                fraction: [0, 0],
            };
            let [width, height] = key.image_size().map(|n| n as usize);
            let middle = &key.coverage()[width * (height / 2)..][..width];
            let (texel, edge) = (key.texel(), reach(sigma));
            let (mut along, mut whole) = (0.0, 0.0);
            for x in 0..2 * edge {
                // The value at the pixel's centre, as design/024's R50.
                let at = ((f64::from(x) + 0.5) / texel - 0.5).max(0.0);
                let [a, b] = [0, 1].map(|i| f64::from(middle[at as usize + i]) / 255.0);
                let seen = a + (b - a) * at.fract();
                let z = (f64::from(x) + 0.5 - f64::from(edge)) / sigma;
                let meant = 0.5 + 0.5 * erf(z * std::f64::consts::FRAC_1_SQRT_2);
                let change = -z * (-0.5 * z * z).exp() / std::f64::consts::TAU.sqrt();
                along += (seen - meant) * change;
                whole += change * change;
            }
            let off = along / whole;
            assert!(off.abs() < 0.01, "sigma {sigma}: {off} of it off");
        }
    }
}
