// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A surface on which a scene of blurs is drawn frame after frame.

use std::collections::BTreeMap;

use shapeland_effects::{
    Conditions, Decisions, Draw, Entry, Limits, NodeId, SessionId, Verdict, decide,
};
use spinext_core::{Color, Frame, Group, Instance, RasterId, Rect, SurfaceSize, Target, TileSize};
use spinext_effects::{BlurFrame, BlurNode, Blurs, Content, PassLog};
use spinext_testkit::scene::fill_bounds;

use super::{Rig, Watch, join, meet, moved, slab};

/// What every [`Desk`] is cleared to: no blur of the tests leaves it as it
/// is.
pub const PAPER: Color = Color::new(236, 240, 220, 255);

/// Any clip that cuts nothing.
pub const ALL: Rect = Rect::new(-(1 << 20), -(1 << 20), 1 << 20, 1 << 20);

/// A box in a blur, in the blur's units: its first corner, whole, its width
/// and height, and its colour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mark {
    pub at: [i32; 2],
    pub size: [u32; 2],
    pub color: Color,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Mark(Mark),
    Blur(Blur),
}

/// A blur of a test's scene. Its fields are those of [`BlurNode`]; what the
/// others hold follows from them.
#[derive(Clone, Debug, PartialEq)]
pub struct Blur {
    pub id: u64,
    pub sigma: [f64; 2],
    pub scale: f64,
    pub fraction: [f64; 2],
    pub origin: [i32; 2],
    pub opacity: u8,
    pub clip: Rect,
    pub visible: bool,
    pub items: Vec<Item>,
}

impl Blur {
    /// An opaque blur of nothing at `origin`.
    pub fn new(id: u64, origin: [i32; 2], sigma: f64) -> Self {
        Self {
            id,
            sigma: [sigma; 2],
            scale: 1.0,
            fraction: [0.0; 2],
            origin,
            opacity: 255,
            clip: ALL,
            visible: true,
            items: Vec::new(),
        }
    }

    pub fn mark(mut self, at: [i32; 2], size: [u32; 2], color: Color) -> Self {
        self.items.push(Item::Mark(Mark { at, size, color }));
        self
    }

    pub fn inside(mut self, blur: Blur) -> Self {
        self.items.push(Item::Blur(blur));
        self
    }

    /// The `i`-th item, a mark.
    pub fn mark_mut(&mut self, i: usize) -> &mut Mark {
        match &mut self.items[i] {
            Item::Mark(mark) => mark,
            Item::Blur(_) => panic!("item {i} is a blur"),
        }
    }

    /// The `i`-th item, a blur.
    pub fn blur_mut(&mut self, i: usize) -> &mut Blur {
        match &mut self.items[i] {
            Item::Blur(blur) => blur,
            Item::Mark(_) => panic!("item {i} is a mark"),
        }
    }
}

/// Several marks, some small, one see-through, in a box of 100 × 60.
pub fn marks(blur: Blur) -> Blur {
    blur.mark([0, 0], [100, 60], Color::new(30, 60, 180, 255))
        .mark([10, 8], [30, 6], Color::new(250, 250, 250, 255))
        .mark([12, 30], [4, 24], Color::new(240, 40, 30, 255))
        .mark([50, 20], [44, 34], Color::new(0, 100, 20, 120))
}

/// All a box's raster is made from: size, fraction and scale, by their
/// bits.
type RasterKey = ([u32; 2], [u64; 2], u64);

/// What a frame did.
#[derive(Clone, Debug)]
pub struct Shown {
    /// How each blur was drawn.
    pub drawn: BTreeMap<u64, Draw>,
    /// What the kept blurs asked of the passes, not those made anew.
    pub log: PassLog,
    /// The damage given.
    pub damage: Vec<Rect>,
}

/// A surface that a scene's blurs are drawn on frame after frame.
pub struct Desk {
    pub rig: Rig,
    pub kept: Blurs,
    /// Lets go of all it holds before every frame.
    anew: Blurs,
    pub size: SurfaceSize,
    /// The limits the next frame's verdicts are given by.
    pub limits: Limits,
    /// The bytes that levels not drawn may keep.
    pub free: u64,
    pub target: Target,
    /// The blurs of the last frame that was taken.
    last: Vec<Blur>,
    rasters: BTreeMap<RasterKey, (RasterId, Rect)>,
    /// What lies under the blurs.
    under: Vec<Instance>,
}

/// Room for whatever a test asks.
pub fn roomy() -> Limits {
    Limits {
        display_areas: 1000,
        ..Limits::DEFAULT
    }
}

impl Desk {
    pub fn new(mut rig: Rig, size: SurfaceSize) -> Self {
        let mut desk = Self {
            under: Vec::new(),
            kept: Blurs::new(size, Limits::DEFAULT),
            anew: Blurs::new(size, Limits::DEFAULT),
            size,
            limits: roomy(),
            free: u64::MAX,
            target: Target::filled(size, PAPER),
            last: Vec::new(),
            rasters: BTreeMap::new(),
            rig: {
                rig.watch = Watch::default();
                rig
            },
        };
        // Stripes, so that what a blur's damage uncovers is not plain.
        let (raster, _) = desk.raster([7, size.height], [0.0; 2], 1.0);
        for x in (0..size.width as i32).step_by(23) {
            desk.under.push(Instance {
                raster,
                dx: x,
                dy: 0,
                color: Color::new(90, 200, 150, 255),
                opacity: 255,
                clip: Rect::of_surface(size),
                group: 0,
            });
        }
        let frame = desk.frame_under();
        desk.rig.render(&frame, TileSize::T16, &mut desk.target);
        desk
    }

    /// The raster of a box and the pixels it may touch from its place.
    fn raster(&mut self, size: [u32; 2], fraction: [f64; 2], scale: f64) -> (RasterId, Rect) {
        let key = (size, fraction.map(f64::to_bits), scale.to_bits());
        if let Some(known) = self.rasters.get(&key) {
            return *known;
        }
        let [x, y] = fraction;
        let [w, h] = size.map(|v| f64::from(v) * scale);
        let fill = slab([x, y, x + w, y + h]);
        let made = (self.rig.raster(&fill), fill_bounds(&fill).unwrap());
        self.rasters.insert(key, made);
        made
    }

    /// A mark of `blur` as an instance from the blur's origin, and the
    /// pixels it may touch.
    fn instance(&mut self, blur: &Blur, mark: &Mark) -> (Instance, Rect) {
        let (raster, bounds) = self.raster(mark.size, blur.fraction, blur.scale);
        let [dx, dy] = mark.at.map(|v| (f64::from(v) * blur.scale).round() as i32);
        let instance = Instance {
            raster,
            dx,
            dy,
            color: mark.color,
            opacity: 255,
            clip: ALL,
            group: 0,
        };
        (instance, moved(bounds, [dx, dy]))
    }

    /// `blur` as the crate takes it; `was` is the same blur in the last
    /// frame that was taken.
    fn node(&mut self, blur: &Blur, was: Option<&Blur>) -> BlurNode {
        let mut node = BlurNode {
            node: NodeId(blur.id),
            sigma: blur.sigma,
            scale: blur.scale,
            origin: blur.origin,
            fraction: blur.fraction,
            opacity: blur.opacity,
            clip: blur.clip,
            visible: blur.visible,
            bounds: Rect::new(0, 0, 0, 0),
            content: Vec::new(),
            damage: Vec::new(),
        };
        let before = |id: u64| {
            let items = was.iter().flat_map(|w| &w.items);
            let mut blurs = items.filter_map(|item| match item {
                Item::Blur(b) => Some(b),
                Item::Mark(_) => None,
            });
            blurs.find(|b| b.id == id)
        };
        let mut now = Vec::new();
        for item in &blur.items {
            match item {
                Item::Mark(mark) => {
                    let (instance, touched) = self.instance(blur, mark);
                    node.bounds = join(node.bounds, touched);
                    node.content.push(Content::Instance(instance));
                    now.push(Some((instance, touched)));
                }
                Item::Blur(b) => {
                    let inner = self.node(b, before(b.id));
                    node.content.push(Content::Blur(inner));
                    now.push(None);
                }
            }
        }
        if let Some(was) = was {
            let then: Vec<_> = was
                .items
                .iter()
                .map(|item| match item {
                    Item::Mark(mark) => Some(self.instance(was, mark)),
                    Item::Blur(_) => None,
                })
                .collect();
            for i in 0..now.len().max(then.len()) {
                let [a, b] = [&then, &now].map(|v| v.get(i).copied().flatten());
                if a != b {
                    node.damage
                        .extend([a, b].into_iter().flatten().map(|(_, r)| r));
                }
            }
        }
        node
    }

    fn nodes(&mut self, blurs: &[Blur]) -> Vec<BlurNode> {
        let last = std::mem::take(&mut self.last);
        let node = |b: &Blur| {
            let was = last.iter().find(|w| w.id == b.id);
            self.node(b, was)
        };
        let nodes = blurs.iter().map(node).collect();
        self.last = last;
        nodes
    }

    /// The verdicts on `nodes`.
    pub fn decide(&self, nodes: &[BlurNode]) -> Decisions {
        let entries: Vec<Entry> = nodes.iter().flat_map(|n| self.kept.entries(n)).collect();
        let conditions = Conditions {
            image_item: true,
            omits_effects: false,
        };
        let display = [self.size.width, self.size.height];
        decide(SessionId(0), &entries, display, conditions, &self.limits)
    }

    /// The verdicts on `blurs` as a frame of them would have them.
    pub fn verdicts(&mut self, blurs: &[Blur]) -> Vec<(NodeId, Verdict)> {
        let nodes = self.nodes(blurs);
        self.decide(&nodes).nodes
    }

    /// The frame of what lies under the blurs, all of it damaged.
    fn frame_under(&self) -> Frame {
        let mut frame = Frame::new(self.size, PAPER);
        frame.instances.clone_from(&self.under);
        frame
    }

    fn compose(&self, blurs: &BlurFrame, n: usize) -> Frame {
        let mut frame = self.frame_under();
        (0..n).for_each(|i| blurs.push(i, &mut frame));
        frame
    }

    /// Takes `blurs` through a frame of the kept blurs alone; an error
    /// leaves the desk as it was before.
    pub fn take(&mut self, blurs: &[Blur]) -> Result<(BlurFrame, PassLog), String> {
        let nodes = self.nodes(blurs);
        let decisions = self.decide(&nodes);
        let free = self.free;
        let start = self.rig.log();
        self.rig.watch = Watch {
            fail_after: self.rig.watch.fail_after,
            ..Watch::default()
        };
        let kept = &mut self.kept;
        let taken = self
            .rig
            .with(|on| kept.frame(on, &nodes, &decisions, free))?;
        let log = self.rig.log().since(&start);
        self.last = blurs.to_vec();
        Ok((taken, log))
    }

    /// Takes `blurs` through a frame, draws only its damage onto what the
    /// frames before left, at the smallest tile, and compares all of the
    /// surface with the same frame made by blurs that hold nothing, on the
    /// same renderer (P8). What the passes say they did is what they were
    /// asked.
    ///
    /// Catches: a level kept that is not what would be made; damage that
    /// misses a pixel; an effect drawn otherwise because of what is kept; a
    /// counter that miscounts.
    pub fn show(&mut self, blurs: &[Blur], what: &str) -> Shown {
        let nodes = self.nodes(blurs);
        let decisions = self.decide(&nodes);
        let (taken, log) = self.take(blurs).unwrap_or_else(|e| panic!("{what}: {e}"));
        let watch = self.rig.watch;
        let asked = (watch.renders, watch.tiles, watch.halvings, watch.blurs);
        let said = (
            log.fragment_renders,
            log.fragment_tiles,
            log.halvings,
            log.blurs,
        );
        assert_eq!(said, asked, "{what}: the counters");
        let mut frame = self.compose(&taken, blurs.len());
        frame.damage.clone_from(&taken.damage);
        self.rig.render(&frame, TileSize::T4, &mut self.target);

        let (anew, free) = (&mut self.anew, self.free);
        let fresh = self.rig.with(|on| {
            anew.drop_kept(on)?;
            anew.frame(on, &nodes, &decisions, free)
        });
        let fresh = fresh.unwrap_or_else(|e| panic!("{what}, made anew: {e}"));
        let drawn = by_id(&taken);
        assert_eq!(drawn, by_id(&fresh), "{what}: how the blurs are drawn");
        let frame = self.compose(&fresh, blurs.len());
        let mut target = Target::new(self.size);
        self.rig.render(&frame, TileSize::T16, &mut target);
        self.expect(&target, what);
        Shown {
            drawn,
            log,
            damage: taken.damage,
        }
    }

    /// Compares what the frames so far left with `want`.
    pub fn expect(&self, want: &Target, what: &str) {
        let (got, want) = (self.target.as_bytes(), want.as_bytes());
        if let Some(i) = (0..want.len()).find(|&i| got[i] != want[i]) {
            let (x, y) = (
                i as u32 / 4 % self.size.width,
                i as u32 / 4 / self.size.width,
            );
            panic!("{what}: pixel ({x}, {y}) is {}, not {}", got[i], want[i]);
        }
    }

    /// `blurs` with no effect: their content in groups, drawn without the
    /// crate.
    pub fn without_effects(&mut self, blurs: &[Blur]) -> Target {
        let mut frame = self.frame_under();
        for blur in blurs {
            self.push_plain(&mut frame, blur, 0, [0, 0], Rect::of_surface(self.size));
        }
        let mut target = Target::new(self.size);
        self.rig.render(&frame, TileSize::T8, &mut target);
        target
    }

    fn push_plain(
        &mut self,
        frame: &mut Frame,
        blur: &Blur,
        parent: u32,
        at: [i32; 2],
        clip: Rect,
    ) {
        if !blur.visible {
            return;
        }
        frame.groups.push(Group {
            parent,
            opacity: blur.opacity,
            clip: None,
        });
        let group = frame.groups.len() as u32;
        let clip = meet(clip, moved(blur.clip, at));
        let at = [at[0] + blur.origin[0], at[1] + blur.origin[1]];
        for item in &blur.items {
            match item {
                Item::Mark(mark) => {
                    let (mut instance, _) = self.instance(blur, mark);
                    instance.dx += at[0];
                    instance.dy += at[1];
                    instance.clip = clip;
                    instance.group = group;
                    frame.instances.push(instance);
                }
                Item::Blur(inner) => self.push_plain(frame, inner, group, at, clip),
            }
        }
    }

    /// Lets go of everything, after which the renderer holds nothing.
    ///
    /// Catches: an image or a raster that is never released.
    pub fn close(mut self) {
        let (kept, anew) = (self.kept, self.anew);
        self.rig.with(|on| kept.close(on)).unwrap();
        self.rig.with(|on| anew.close(on)).unwrap();
        for (raster, _) in self.rasters.values() {
            self.rig.release(*raster);
        }
        if let Some(holds) = self.rig.holds() {
            assert_eq!(holds, (0, 0), "images and rasters held at the end");
        }
    }
}

fn by_id(frame: &BlurFrame) -> BTreeMap<u64, Draw> {
    let ids: BTreeMap<u64, Draw> = frame.drawn.iter().map(|(n, d)| (n.0, *d)).collect();
    assert_eq!(ids.len(), frame.drawn.len(), "a blur is told of once");
    ids
}
