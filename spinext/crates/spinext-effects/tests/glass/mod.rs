// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A surface on which a scene with glass panels (`BackdropBlur`, design/022,
//! section 6, step e8) is drawn frame after frame. The desk of e6's tests
//! ([`crate::common::desk`]) does the same for `Blur` alone.
//!
//! The scene is a flat list, back to front. There is no scene graph here:
//! **what is beneath a panel is handed in**, the items before it in the list
//! from [`Glass::from`] on, which stands for the first item within the
//! panel's backdrop root. That is what `shapeland_effects::backdrop_root`
//! and a session's grants would settle; those are tested there.
//!
//! [`cases`] holds the tests themselves, for any renderer.

// Each test file uses a part of this.
#![allow(dead_code)]

pub mod cases;

use std::collections::BTreeMap;

use shapeland_effects::{
    Conditions, CostLimits, Decisions, Draw, Entry, Limits, NodeId, SessionId, ViewportEntry,
    decide, reach, working_level,
};
use spinext_core::{
    Color, Fill, Frame, GroupClip, Instance, RasterId, Rect, SurfaceSize, Target, TileSize,
};
use spinext_effects::{
    BackdropFrame, BackdropNode, BackdropRegion, Backdrops, Beneath, BlurFrame, BlurNode, Blurs,
    Content, PassLog,
};

use crate::common::desk::{ALL, PAPER, roomy};
use crate::common::{Rig, Watch, meet, moved, polygon, slab};

/// The shape of a panel's clip.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Shape {
    Box,
    /// A box whose corners are cut off slantwise, 9 pixels one way and 7 the
    /// other, so that some pixels are covered in part. Its bounds are the
    /// box's.
    Cut,
}

/// A box of one colour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mark {
    pub id: u64,
    /// On the surface; of a panel's content, from the panel's corner.
    pub at: [i32; 2],
    pub size: [u32; 2],
    pub color: Color,
}

impl Mark {
    pub fn area(&self) -> Rect {
        let [x, y] = self.at;
        Rect::new(x, y, x + self.size[0] as i32, y + self.size[1] as i32)
    }
}

/// A node with a `Blur` and one mark in it, in its corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Soft {
    pub mark: Mark,
    pub sigma: f64,
}

/// A panel.
#[derive(Clone, Debug, PartialEq)]
pub struct Glass {
    pub id: u64,
    pub origin: [i32; 2],
    pub size: [u32; 2],
    pub shape: Shape,
    pub sigma: f64,
    pub scale: f64,
    pub opacity: u8,
    /// What the clips above leave.
    pub clip: Rect,
    pub visible: bool,
    /// The place in the scene of the first item it reads. The items are over
    /// the surface's background if it is 0, else over nothing.
    pub from: usize,
    pub grant: u32,
    pub content: Vec<Mark>,
}

impl Glass {
    /// An opaque box that reads all beneath it, with two marks in it.
    pub fn new(id: u64, origin: [i32; 2], size: [u32; 2], sigma: f64) -> Self {
        let mark = |i: u64, at, size, color| Mark {
            id: 100 * id + i,
            at,
            size,
            color,
        };
        Self {
            id,
            origin,
            size,
            shape: Shape::Box,
            sigma,
            scale: 1.0,
            opacity: 255,
            clip: ALL,
            visible: true,
            from: 0,
            grant: 0,
            content: vec![
                mark(1, [0, 0], size, Color::new(60, 60, 60, 60)),
                mark(2, [8, 6], [20, 5], Color::new(20, 20, 40, 255)),
            ],
        }
    }

    pub fn region(&self) -> Rect {
        let [x, y] = self.origin;
        Rect::new(x, y, x + self.size[0] as i32, y + self.size[1] as i32)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Mark(Mark),
    Soft(Soft),
    Glass(Glass),
}

impl Item {
    pub fn id(&self) -> u64 {
        match self {
            Self::Mark(mark) => mark.id,
            Self::Soft(soft) => soft.mark.id,
            Self::Glass(glass) => glass.id,
        }
    }

    /// The pixels it may touch.
    pub fn bounds(&self) -> Rect {
        match self {
            Self::Mark(mark) => mark.area(),
            Self::Soft(soft) => {
                let (r, by) = (soft.mark.area(), reach(soft.sigma) as i32 + 1);
                Rect::new(r.x0 - by, r.y0 - by, r.x1 + by, r.y1 + by)
            }
            Self::Glass(glass) => glass.region(),
        }
    }

    /// The boxes whose damage is the caller's to tell, where they are on the
    /// surface. Those of a blur are its node's to tell.
    fn boxes(&self) -> Vec<(Rect, Color)> {
        match self {
            Self::Mark(mark) => vec![(mark.area(), mark.color)],
            Self::Soft(_) => Vec::new(),
            Self::Glass(glass) => {
                let on_surface = |m: &Mark| (moved(m.area(), glass.origin), m.color);
                glass.content.iter().map(on_surface).collect()
            }
        }
    }
}

/// The panel with `id`.
pub fn glass(items: &mut [Item], id: u64) -> &mut Glass {
    let mut panels = items.iter_mut().filter_map(|item| match item {
        Item::Glass(glass) => Some(glass),
        _ => None,
    });
    panels.find(|glass| glass.id == id).expect("a panel")
}

/// The mark with `id`, not one inside a panel.
pub fn mark(items: &mut [Item], id: u64) -> &mut Mark {
    let mut marks = items.iter_mut().filter_map(|item| match item {
        Item::Mark(mark) => Some(mark),
        _ => None,
    });
    marks.find(|mark| mark.id == id).expect("a mark")
}

/// What design/022 says of a panel's levels (section 1, "Bounds", with the
/// region for the visible output), computed here and not by the crate.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Levels {
    pub level: u32,
    /// Level one, in texels from the origin.
    pub output: Rect,
    /// Level two, in pixels of the surface, which does not cut it.
    pub input: Rect,
}

impl Levels {
    pub fn of(glass: &Glass, surface: SurfaceSize) -> Self {
        let sigma = glass.sigma * glass.scale;
        let level = working_level(sigma);
        let texel = 1i32 << level;
        let far = ((3.0 * sigma).ceil() as i32 + texel - 1) / texel;
        let seen = meet(meet(glass.region(), glass.clip), Rect::of_surface(surface));
        let axis = |from: i32, to: i32, origin: i32| {
            let first = (from - origin).div_euclid(texel) - 1;
            let last = -(origin - to).div_euclid(texel) + 1;
            let input = [first - far, last + far].map(|t| t * texel + origin);
            ([first, last], input)
        };
        let (ox, ix) = axis(seen.x0, seen.x1, glass.origin[0]);
        let (oy, iy) = axis(seen.y0, seen.y1, glass.origin[1]);
        Self {
            level,
            output: Rect::new(ox[0], oy[0], ox[1], oy[1]),
            input: Rect::new(ix[0], iy[0], ix[1], iy[1]),
        }
    }

    /// The pixels of the second render.
    pub fn second_render(&self) -> u64 {
        self.input.area()
    }

    /// Section 4's "Memory", with the ruling of e6 on the first direction:
    /// both levels at four bytes a texel; the first direction, the output's
    /// columns by the halved input's rows, and the halvings at eight.
    pub fn charge(&self) -> u64 {
        let input = self.input.area();
        let halvings: u64 = (1..=self.level).map(|i| input >> (2 * i)).sum();
        let columns = (self.output.x1 - self.output.x0) as u64;
        let rows = ((self.input.y1 - self.input.y0) >> self.level) as u64;
        4 * (input + self.output.area()) + 8 * (columns * rows + halvings)
    }
}

/// The rasters of the scene.
#[derive(Default)]
pub struct Table(BTreeMap<(Shape, [u32; 2]), RasterId>);

impl Table {
    fn make(&mut self, rig: &mut Rig, shape: Shape, size: [u32; 2]) {
        let raster = || rig.raster(&fill(shape, size));
        self.0.entry((shape, size)).or_insert_with(raster);
    }

    fn make_all(&mut self, rig: &mut Rig, items: &[Item]) {
        for item in items {
            match item {
                Item::Mark(mark) => self.make(rig, Shape::Box, mark.size),
                Item::Soft(soft) => self.make(rig, Shape::Box, soft.mark.size),
                Item::Glass(glass) => {
                    self.make(rig, glass.shape, glass.size);
                    for mark in &glass.content {
                        self.make(rig, Shape::Box, mark.size);
                    }
                }
            }
        }
    }

    /// `mark` from `at` in `group`.
    pub fn instance(&self, mark: &Mark, at: [i32; 2], group: u32, clip: Rect) -> Instance {
        Instance {
            raster: self.0[&(Shape::Box, mark.size)],
            dx: at[0] + mark.at[0],
            dy: at[1] + mark.at[1],
            color: mark.color,
            opacity: 255,
            clip,
            group,
        }
    }

    pub fn clip(&self, glass: &Glass) -> GroupClip {
        GroupClip {
            raster: self.0[&(glass.shape, glass.size)],
            dx: glass.origin[0],
            dy: glass.origin[1],
        }
    }

    /// The panel as the crate takes it.
    pub fn node(&self, glass: &Glass) -> BackdropNode {
        let [w, h] = glass.size.map(u64::from);
        BackdropNode {
            node: NodeId(glass.id),
            sigma: glass.sigma,
            scale: glass.scale,
            origin: glass.origin,
            fraction: [0.0; 2],
            opacity: glass.opacity,
            region: Some(BackdropRegion {
                // Another shape or size is another revision of its path.
                path: (glass.id, ((glass.shape as u64) << 40) | (w << 20) | h),
                clip: self.clip(glass),
                bounds: glass.region(),
            }),
            clip: glass.clip,
            visible: glass.visible,
        }
    }

    /// The blur as the crate takes it; `was` is it in the last frame taken.
    fn soft(&self, soft: &Soft, was: Option<&Soft>) -> BlurNode {
        let within = |mark: &Mark| Rect::new(0, 0, mark.size[0] as i32, mark.size[1] as i32);
        let inside = Mark {
            at: [0, 0],
            ..soft.mark
        };
        let looks = |s: &Soft| (s.mark.size, s.mark.color);
        let damage = match was {
            Some(was) if looks(was) != looks(soft) => vec![within(&was.mark), within(&inside)],
            _ => Vec::new(),
        };
        BlurNode {
            node: NodeId(soft.mark.id),
            sigma: [soft.sigma; 2],
            scale: 1.0,
            origin: soft.mark.at,
            fraction: [0.0; 2],
            opacity: 255,
            clip: ALL,
            visible: true,
            bounds: within(&inside),
            content: vec![Content::Instance(self.instance(&inside, [0, 0], 0, ALL))],
            damage,
        }
    }

    fn softs(&self, items: &[Item], last: &[Item]) -> Vec<BlurNode> {
        let softs = |of: &[Item]| -> Vec<Soft> {
            let soft = |item: &Item| match item {
                Item::Soft(soft) => Some(*soft),
                _ => None,
            };
            of.iter().filter_map(soft).collect()
        };
        let last = softs(last);
        let node = |soft: &Soft| {
            let was = last.iter().find(|w| w.mark.id == soft.mark.id);
            self.soft(soft, was)
        };
        softs(items).iter().map(node).collect()
    }
}

fn fill(shape: Shape, size: [u32; 2]) -> Fill {
    let [w, h] = size.map(f64::from);
    match shape {
        Shape::Box => slab([0.0, 0.0, w, h]),
        Shape::Cut => polygon(&[
            [9.0, 0.0],
            [w - 9.0, 0.0],
            [w, 7.0],
            [w, h - 7.0],
            [w - 9.0, h],
            [9.0, h],
            [0.0, h - 7.0],
            [0.0, 7.0],
        ]),
    }
}

/// The caller's damage between two scenes.
struct Changes {
    /// Of items in both: where their own boxes differ. A panel over them is
    /// told of it.
    own: BTreeMap<u64, Vec<Rect>>,
    /// Of items that are new, gone or in another place of the order: the
    /// frame's alone. **No panel is told of it**: it has to find that out
    /// from the items beneath it ([`Beneath::items`]). Of a panel that is
    /// gone these are its content's boxes; the rest of it is the crate's to
    /// tell ([`Backdrops::start`]).
    order: Vec<Rect>,
}

impl Changes {
    fn between(last: &[Item], now: &[Item]) -> Self {
        let mut changes = Self {
            own: BTreeMap::new(),
            order: Vec::new(),
        };
        let find = |of: &[Item], id: u64| of.iter().position(|item| item.id() == id);
        for item in now {
            let was = find(last, item.id()).map_or_else(Vec::new, |i| last[i].boxes());
            let is = item.boxes();
            let mut own = Vec::new();
            for i in 0..was.len().max(is.len()) {
                let [a, b] = [&was, &is].map(|boxes| boxes.get(i));
                if a != b {
                    own.extend([a, b].into_iter().flatten().map(|(r, _)| *r));
                }
            }
            if find(last, item.id()).is_none() {
                changes.order.append(&mut own);
            }
            changes.own.insert(item.id(), own);
        }
        let gone = last.iter().filter(|item| find(now, item.id()).is_none());
        let boxes = gone.flat_map(Item::boxes);
        changes.order.extend(boxes.map(|(r, _)| r));
        let left: Vec<&Item> = last
            .iter()
            .filter(|item| find(now, item.id()).is_some())
            .collect();
        let stayed: Vec<&Item> = now
            .iter()
            .filter(|item| find(last, item.id()).is_some())
            .collect();
        for (a, b) in left.into_iter().zip(stayed) {
            if a.id() != b.id() {
                changes.order.extend([a.bounds(), b.bounds()]);
            }
        }
        changes
    }
}

/// What a frame of the scene is made of.
pub struct Taken {
    soft: BlurFrame,
    glasses: BTreeMap<u64, BackdropFrame>,
    /// The frame, damaged where the scene differs.
    pub frame: Frame,
    /// What it asked of the passes.
    pub log: PassLog,
}

impl Taken {
    /// How each effect was drawn.
    pub fn drawn(&self) -> BTreeMap<u64, Draw> {
        let softs = self.soft.drawn.iter().map(|(n, d)| (n.0, *d));
        softs
            .chain(self.glasses.iter().map(|(id, g)| (*id, g.draw)))
            .collect()
    }

    /// The damage the crate gave for a panel.
    pub fn damage(&self, id: u64) -> &[Rect] {
        &self.glasses[&id].damage
    }
}

/// The items `from..to` of the scene, back to front.
fn list(
    table: &Table,
    items: &[Item],
    [from, to]: [usize; 2],
    (soft, glasses): (&BlurFrame, &BTreeMap<u64, BackdropFrame>),
    mut frame: Frame,
) -> Frame {
    let is_soft = |item: &&Item| matches!(item, Item::Soft(_));
    let mut softs = items[..from].iter().filter(is_soft).count();
    for item in &items[from..to] {
        match item {
            Item::Mark(mark) => {
                let instance = table.instance(mark, [0, 0], 0, mark.area());
                frame.instances.push(instance);
            }
            Item::Soft(_) => {
                soft.push(softs, &mut frame);
                softs += 1;
            }
            Item::Glass(glass) => {
                if let Some(group) = glasses[&glass.id].push(&mut frame, 0) {
                    let content = glass.content.iter();
                    let content =
                        content.map(|m| table.instance(m, glass.origin, group, glass.clip));
                    frame.instances.extend(content);
                }
            }
        }
    }
    frame
}

/// The effects of one side: those kept, or those made anew.
pub struct Side {
    pub blurs: Blurs,
    pub glasses: Backdrops,
}

impl Side {
    fn new(size: SurfaceSize) -> Self {
        Self {
            blurs: Blurs::new(size, Limits::DEFAULT),
            glasses: Backdrops::new(size, Limits::DEFAULT),
        }
    }
}

/// The error of a frame that was given up.
const ABANDONED: &str = "abandoned";

/// A frame to be taken.
struct Given<'a> {
    table: &'a Table,
    size: SurfaceSize,
    items: &'a [Item],
    last: &'a [Item],
    decisions: &'a Decisions,
    room: u64,
    /// Whether it ends in an error after the last panel, before
    /// [`Backdrops::finish`], as if what the caller does next had failed.
    is_abandoned: bool,
}

impl Given<'_> {
    fn run(&self, side: &mut Side, rig: &mut Rig) -> Result<Taken, String> {
        let start = rig.log();
        let (table, items) = (self.table, self.items);
        let changes = Changes::between(self.last, items);
        let softs = table.softs(items, self.last);
        let ids = items.iter().filter_map(|item| match item {
            Item::Glass(glass) => Some(NodeId(glass.id)),
            _ => None,
        });
        let ids: Vec<NodeId> = ids.collect();
        let made = rig.with(|on| -> Result<_, String> {
            // A blur lets go of nothing here, not of the scratch either: the
            // room is the panels' to make.
            let soft = side.blurs.frame(on, &softs, self.decisions, u64::MAX)?;
            // Beneath every panel.
            let mut common = side.glasses.start(&ids);
            common.extend(&soft.damage);
            // Each item's, in the scene's order.
            let mut own: Vec<Vec<Rect>> = Vec::new();
            let mut glasses = BTreeMap::new();
            for (i, item) in items.iter().enumerate() {
                let mut damage = changes.own[&item.id()].clone();
                if let Item::Glass(glass) = item {
                    let from = glass.from.min(i);
                    let background = if from == 0 { PAPER } else { Color::TRANSPARENT };
                    let under = Frame::new(self.size, background);
                    let frame = list(table, items, [from, i], (&soft, &glasses), under);
                    let beneath = items[from..i].iter();
                    let beneath: Vec<_> = beneath.map(|b| (NodeId(b.id()), b.bounds())).collect();
                    let mut changed = common.clone();
                    changed.extend(own[from..i].iter().flatten());
                    let beneath = Beneath {
                        root: NodeId(1000 + from as u64),
                        root_has_effect: false,
                        grant: glass.grant,
                        items: &beneath,
                        frame: &frame,
                        damage: &changed,
                    };
                    let node = table.node(glass);
                    let shown = side.glasses.frame(on, &node, &beneath, self.decisions)?;
                    damage.extend(&shown.damage);
                    glasses.insert(glass.id, shown);
                }
                own.push(damage);
            }
            if self.is_abandoned {
                return Err(ABANDONED.into());
            }
            let room = self.room.saturating_sub(side.blurs.bytes());
            side.glasses.finish(on, room)?;
            common.extend(own.iter().flatten());
            common.extend(&changes.order);
            Ok((soft, glasses, common))
        });
        let (soft, glasses, damage) = made?;
        let paper = Frame::new(self.size, PAPER);
        let all = [0, items.len()];
        let mut frame = list(table, items, all, (&soft, &glasses), paper);
        frame.damage = damage;
        Ok(Taken {
            soft,
            glasses,
            frame,
            log: rig.log().since(&start),
        })
    }
}

/// The session that the scene is the content of. The root embeds it.
pub const SESSION: SessionId = SessionId(1);

/// The surface.
pub struct GlassDesk {
    pub rig: Rig,
    pub kept: Side,
    /// Lets go of all it holds before every frame.
    anew: Side,
    pub size: SurfaceSize,
    /// The limits the next frame's verdicts are given by.
    pub limits: Limits,
    /// The panels that the root lets [`SESSION`] have.
    panels: u32,
    /// The bytes that all levels and the scratch may have.
    pub room: u64,
    pub target: Target,
    pub table: Table,
    /// The scene of the last frame that was taken.
    last: Vec<Item>,
}

impl GlassDesk {
    pub fn new(mut rig: Rig, size: SurfaceSize) -> Self {
        rig.watch = Watch::default();
        let mut desk = Self {
            rig,
            kept: Side::new(size),
            anew: Side::new(size),
            size,
            limits: roomy(),
            panels: 0,
            room: u64::MAX,
            target: Target::filled(size, PAPER),
            table: Table::default(),
            last: Vec::new(),
        };
        desk.room_for(100);
        desk
    }

    /// Lets `n` panels of one size be drawn, whatever that size is.
    ///
    /// **This is the one place where these tests know what the limit is.**
    /// It is the count that an embedder names on a viewport: a display has
    /// none of its own (design/035). Should it become a budget of area, only
    /// this changes: to `n` times what one panel is charged. The tests that
    /// call it with less than there are give all panels one size and one
    /// sigma.
    pub fn room_for(&mut self, n: u32) {
        self.panels = n;
    }

    /// The verdicts on `items` as `side` has them.
    fn decide(&self, side: &Side, items: &[Item]) -> Decisions {
        let mut softs = self.table.softs(items, &[]).into_iter();
        let mut entries: Vec<Entry> = Vec::new();
        for item in items {
            match item {
                Item::Mark(_) => {}
                Item::Soft(_) => entries.extend(side.blurs.entries(&softs.next().unwrap())),
                Item::Glass(glass) => {
                    entries.extend(side.glasses.entry(&self.table.node(glass)).unwrap());
                }
            }
        }
        let conditions = Conditions {
            image_item: true,
            omits_effects: false,
        };
        let display = [self.size.width, self.size.height];
        let scene = [Entry::Viewport(ViewportEntry {
            session: SESSION,
            limits: CostLimits {
                backdrops: self.panels,
                ..CostLimits::default()
            },
            inside: entries,
        })];
        decide(SessionId(0), &scene, display, conditions, &self.limits)
    }

    /// Makes the rasters of `items`, for calls on [`Self::table`].
    pub fn make(&mut self, items: &[Item]) {
        self.table.make_all(&mut self.rig, items);
    }

    /// The verdicts on `items`, which are the same from the side that keeps
    /// and the one that holds nothing.
    ///
    /// Catches: a verdict that depends on what is kept.
    pub fn verdicts(&mut self, items: &[Item]) -> Decisions {
        self.make(items);
        let decisions = self.decide(&self.kept, items);
        let bare = Side::new(self.size);
        assert_eq!(decisions, self.decide(&bare, items), "from the scene alone");
        decisions
    }

    /// Takes `items` through a frame of the kept side alone; an error leaves
    /// the desk as it was before.
    pub fn take(&mut self, items: &[Item]) -> Result<Taken, String> {
        let taken = self.run_kept(items, false)?;
        self.last = items.to_vec();
        Ok(taken)
    }

    /// Takes `items` through a frame of the kept side whose passes all
    /// succeed and which is given up before it is finished. It is never
    /// shown: the next frame's damage is from the one before it.
    pub fn abandon(&mut self, items: &[Item]) {
        let error = self.run_kept(items, true).err();
        assert_eq!(error.as_deref(), Some(ABANDONED));
    }

    fn run_kept(&mut self, items: &[Item], is_abandoned: bool) -> Result<Taken, String> {
        let decisions = self.verdicts(items);
        self.rig.watch = Watch {
            fail_after: self.rig.watch.fail_after,
            ..Watch::default()
        };
        let given = Given {
            table: &self.table,
            size: self.size,
            items,
            last: &self.last,
            decisions: &decisions,
            room: self.room,
            is_abandoned,
        };
        given.run(&mut self.kept, &mut self.rig)
    }

    /// Takes `items` through a frame, draws only its damage onto what the
    /// frames before left, at the smallest tile, and compares all of the
    /// surface with the same frame made with nothing kept, on the same
    /// renderer (P8). Every pixel that changed is in the damage as given,
    /// and what the passes say they did is what they were asked.
    ///
    /// Catches: a level kept that is not what would be made; damage that
    /// misses a pixel, also one that a tile's rounding covers; damage of one
    /// panel not told to the one over it; an effect drawn otherwise because
    /// of what is kept.
    pub fn show(&mut self, items: &[Item], what: &str) -> Taken {
        let last = self.last.clone();
        let taken = self.take(items).unwrap_or_else(|e| panic!("{what}: {e}"));
        let (watch, log) = (self.rig.watch, taken.log);
        let asked = (watch.renders, watch.tiles, watch.halvings, watch.blurs);
        let said = (
            log.fragment_renders,
            log.fragment_tiles,
            log.halvings,
            log.blurs,
        );
        assert_eq!(said, asked, "{what}: the counters");
        let before = self.target.clone();
        self.rig
            .render(&taken.frame, TileSize::T4, &mut self.target);

        let decisions = self.decide(&self.anew, items);
        let anew = &mut self.anew;
        let dropped = self.rig.with(|on| {
            anew.blurs.drop_kept(on)?;
            anew.glasses.drop_kept(on)
        });
        dropped.unwrap();
        let given = Given {
            table: &self.table,
            size: self.size,
            items,
            last: &last,
            decisions: &decisions,
            room: self.room,
            is_abandoned: false,
        };
        let mut fresh = given
            .run(&mut self.anew, &mut self.rig)
            .unwrap_or_else(|e| panic!("{what}, made anew: {e}"));
        assert_eq!(taken.drawn(), fresh.drawn(), "{what}: how all is drawn");
        fresh.frame.damage = vec![Rect::of_surface(self.size)];
        let mut target = Target::new(self.size);
        self.rig.render(&fresh.frame, TileSize::T16, &mut target);
        self.expect(&target, what);
        for y in 0..self.size.height {
            for x in 0..self.size.width {
                let changed = before.pixel(x, y) != target.pixel(x, y);
                let mut damage = taken.frame.damage.iter();
                assert!(
                    !changed || damage.any(|r| r.contains(x as i32, y as i32)),
                    "{what}: pixel ({x}, {y}) changed and is not damaged"
                );
            }
        }
        taken
    }

    /// Compares what the frames so far left with `want`.
    pub fn expect(&self, want: &Target, what: &str) {
        for y in 0..self.size.height {
            for x in 0..self.size.width {
                let (got, want) = (self.target.pixel(x, y), want.pixel(x, y));
                assert_eq!(got, want, "{what}: pixel ({x}, {y})");
            }
        }
    }

    /// Lets go of everything, after which the renderer holds nothing.
    ///
    /// Catches: an image or a raster that is never released.
    pub fn close(mut self) {
        for side in [self.kept, self.anew] {
            let closed = self.rig.with(|on| {
                side.blurs.close(on)?;
                side.glasses.close(on)
            });
            closed.unwrap();
        }
        for raster in self.table.0.values() {
            self.rig.release(*raster);
        }
        if let Some(holds) = self.rig.holds() {
            assert_eq!(holds, (0, 0), "images and rasters held at the end");
        }
    }
}
