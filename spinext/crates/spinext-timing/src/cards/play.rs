// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The cards on a renderer. A card's raster is kept as its shadow's image
//! is: until its outline in pixels or the fraction of its position changes.
//!
//! A [`Player::new`] draws the cards, their shadows' images made on the CPU
//! ([`Player::build`]). A [`Player::with_panel`] draws the panel in front of
//! them as well, and the images of both are made by an effect crate's passes
//! ([`Player::build_on`]): on `metal` those of the GPU. A
//! [`Player::with_glass`] draws the glass panel in front of all that.

use shapeland_effects::{Conditions, Decisions, Entry, Limits, NodeId, SessionId, Verdict, decide};
use spinext_core::{
    Color, Error, Fill, FillRule, Frame, GroupClip, Instance, RasterId, Rect, Renderer,
    SurfaceSize, Target, TileSize, Transform, prepare,
};
use spinext_effects::{
    BackdropFrame, BackdropNode, BackdropRegion, Backdrops, Beneath, BlurFrame, BlurNode, Blurs,
    Content, Made, Passes,
};

use super::cost::Report;
use super::glass::Glass;
use super::panel::Panel;
use super::shadow::{RoundRect, ShadowFrame, ShadowNode, Shadows, join, meet, on_grid};
use super::show::Stop;
use super::{Card, Cards};
use crate::meadow::shapes::Outline;

/// The counts of the last frame built.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// The cards.
    pub cards: u64,
    /// The shadows drawn.
    pub shadows: u64,
    /// The shadows' images made for it.
    pub images_made: u64,
    /// The bytes of the images held.
    pub image_bytes: u64,
    /// The cards' rasters made for it.
    pub rasters_made: u64,
}

/// All that a raster is made from, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shape {
    size: [f64; 2],
    radius: f64,
    /// The fraction of the position in 256ths, as its shadow's
    /// [`super::shadow::Key::fraction`].
    fraction: [u8; 2],
}

/// A shape somewhere, in its colour.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Spot {
    shape: Shape,
    /// The whole pixel its first corner is in.
    at: [i32; 2],
    color: Color,
}

impl Spot {
    /// The pixels it may touch.
    fn area(&self) -> Rect {
        let [x, y] = self.at;
        let [x1, y1] = self.shape.ends().map(|v| v.ceil() as i32);
        Rect::new(x, y, x + x1, y + y1)
    }
}

/// A spot with its raster.
#[derive(Clone, Copy, Debug)]
struct Placed {
    spot: Spot,
    raster: RasterId,
}

impl Placed {
    /// It as an instance cut to `clip`.
    fn instance(&self, clip: Rect) -> Instance {
        let [dx, dy] = self.spot.at;
        Instance {
            raster: self.raster,
            dx,
            dy,
            color: self.spot.color,
            opacity: 255,
            clip,
            group: 0,
        }
    }
}

/// What [`place`] did.
struct Changed {
    /// How many rasters it made.
    made: u64,
    /// Where the spots differ from those before.
    damage: Vec<Rect>,
}

/// Makes `placed` hold `spots`, whose first ones give no damage. A raster is kept while its shape is the same; one that no spot uses any
/// more is `stale`. After an error nothing has changed.
fn place(
    r: &mut dyn Renderer,
    placed: &mut Vec<Placed>,
    spots: Vec<Spot>,
    stale: &mut Vec<RasterId>,
) -> Result<Changed, String> {
    let is_new = |i: &usize| placed.get(*i).map(|p| p.spot.shape) != Some(spots[*i].shape);
    let new: Vec<usize> = (0..spots.len()).filter(is_new).collect();
    let fills: Vec<Fill> = new.iter().map(|i| spots[*i].shape.fill()).collect();
    let made = rasterize(r, &fills)?;
    let mut damage = Vec::new();
    let mut fresh = new.iter().zip(&made).peekable();
    let before = std::mem::take(placed);
    for (i, spot) in spots.into_iter().enumerate() {
        let raster = fresh.next_if(|(j, _)| **j == i).map(|(_, id)| *id);
        let was = before.get(i);
        if !before.is_empty() && was.map(|p| p.spot) != Some(spot) {
            damage.extend(was.map(|p| p.spot.area()));
            damage.push(spot.area());
        }
        if raster.is_some() {
            stale.extend(was.map(|p| p.raster));
        }
        let raster = raster.or(was.map(|p| p.raster));
        let raster = raster.expect("a spot without a raster is new");
        placed.push(Placed { spot, raster });
    }
    for gone in before.iter().skip(placed.len()) {
        stale.push(gone.raster);
        damage.push(gone.spot.area());
    }
    Ok(Changed {
        made: made.len() as u64,
        damage,
    })
}

impl Shape {
    /// The first corner in the raster.
    fn corner(&self) -> [f64; 2] {
        self.fraction.map(|f| f64::from(f) / 256.0)
    }

    /// The last corner in the raster.
    fn ends(&self) -> [f64; 2] {
        let [x, y] = self.corner();
        [x + self.size[0], y + self.size[1]]
    }

    /// Its outline.
    fn fill(&self) -> Fill {
        let ([x0, y0], [x1, y1]) = (self.corner(), self.ends());
        fill(Outline::new().slab([x0, y0, x1, y1], self.radius))
    }
}

fn fill(outline: Outline) -> Fill {
    Fill {
        path: outline.0,
        rule: FillRule::NonZero,
        transform: Transform::IDENTITY,
    }
}

/// What a card is on the pixel grid.
fn on_surface(card: &Card) -> Spot {
    let size = card.outline.size.map(|s| s * card.scale);
    let radius = card.outline.radius * card.scale;
    let [(x, fx), (y, fy)] = card.position.map(on_grid);
    let shape = Shape {
        size,
        radius: radius.min(0.5 * size[0].min(size[1])),
        fraction: [fx, fy],
    };
    Spot {
        shape,
        at: [x as i32, y as i32],
        color: card.color,
    }
}

/// The panel's blur and the rasters of its shapes, whose places are from the
/// panel's origin.
#[derive(Debug)]
struct Blurred {
    blurs: Blurs,
    placed: Vec<Placed>,
    /// The rasters made for the last frame.
    made: u64,
}

impl Blurred {
    /// `panel`, whose first corner is `fraction` 256ths beyond its origin,
    /// as the effect takes it, its rasters made.
    fn node(
        &mut self,
        r: &mut dyn Renderer,
        panel: &Panel,
        fraction: [u8; 2],
        stale: &mut Vec<RasterId>,
    ) -> Result<BlurNode, String> {
        let spot = |s: &super::panel::Shape| Spot {
            shape: Shape {
                size: s.outline.size,
                radius: s.outline.radius,
                fraction,
            },
            at: s.at,
            color: s.color,
        };
        let spots: Vec<Spot> = panel.shapes.iter().map(spot).collect();
        let bounds = spots.iter().map(Spot::area).reduce(join);
        let changed = place(r, &mut self.placed, spots, stale)?;
        self.made = changed.made;
        let content = self.placed.iter().map(|p| p.instance(p.spot.area()));
        Ok(BlurNode {
            node: panel.node,
            sigma: [panel.sigma; 2],
            scale: 1.0,
            origin: panel.origin,
            fraction: fraction.map(|f| f64::from(f) / 256.0),
            opacity: panel.opacity,
            clip: panel.clip,
            visible: true,
            bounds: bounds.unwrap_or(Rect::new(0, 0, 0, 0)),
            content: content.map(Content::Instance).collect(),
            damage: changed.damage,
        })
    }
}

/// The glass panel's backdrop blur and the rasters of its clip and, after
/// it, of its shapes, whose places are from the panel's first corner.
#[derive(Debug)]
struct Glazed {
    backdrops: Backdrops,
    placed: Vec<Placed>,
}

/// The glass panel in a frame, its rasters made.
struct Pane {
    node: BackdropNode,
    /// Its shapes, on the surface.
    content: Vec<Instance>,
    /// Damage of the frame but not of what is beneath: where the shapes
    /// differ.
    damage: Vec<Rect>,
    /// Damage of the frame and of what is beneath: what
    /// [`Backdrops::start`] gave.
    owed: Vec<Rect>,
}

/// The surface's own root: the glass panel's backdrop root, and none of the
/// scene's nodes.
const ROOT: NodeId = NodeId(u64::MAX);

impl Glazed {
    /// Starts a frame with `glass`. Whatever ends the frame before
    /// [`Self::glaze`] is through, the next one makes all again.
    fn start(
        &mut self,
        r: &mut dyn Renderer,
        glass: &Glass,
        stale: &mut Vec<RasterId>,
    ) -> Result<Pane, String> {
        let owed = self.backdrops.start(&[glass.node]);
        let spot = |outline: RoundRect, at, color| Spot {
            shape: Shape {
                size: outline.size,
                radius: outline.radius,
                fraction: [0, 0],
            },
            at,
            color,
        };
        let shapes = glass.shapes.iter();
        let shapes = shapes.map(|s| spot(s.outline, s.at, s.color));
        let clip = spot(glass.outline, [0, 0], Color::WHITE);
        let spots = [clip].into_iter().chain(shapes).collect();
        let changed = place(r, &mut self.placed, spots, stale)?;

        let [x, y] = glass.origin;
        let landed = |r: Rect| Rect::new(r.x0 + x, r.y0 + y, r.x1 + x, r.y1 + y);
        let [clip, shapes @ ..] = &self.placed[..] else {
            return Err("a glass panel without its clip".into());
        };
        let instance = |shape: &Placed| {
            let instance = shape.instance(meet(landed(shape.spot.area()), glass.clip));
            Instance {
                dx: instance.dx + x,
                dy: instance.dy + y,
                ..instance
            }
        };
        let region = BackdropRegion {
            // Another outline has another raster, and no id comes twice.
            path: (glass.node.0, clip.raster.0.into()),
            clip: GroupClip {
                raster: clip.raster,
                dx: x,
                dy: y,
            },
            bounds: landed(clip.spot.area()),
        };
        Ok(Pane {
            node: BackdropNode {
                node: glass.node,
                sigma: glass.sigma,
                scale: 1.0,
                origin: glass.origin,
                fraction: [0.0; 2],
                opacity: glass.opacity,
                region: Some(region),
                clip: glass.clip,
                visible: true,
            },
            content: shapes.iter().map(instance).collect(),
            damage: changed.damage.into_iter().map(landed).collect(),
            owed,
        })
    }

    /// Puts `pane` in front of `frame`, which holds all that is beneath it,
    /// `nodes` from back to front, damaged where that differs. Gives what
    /// was drawn, for who asks what that took.
    fn glaze(
        &mut self,
        on: &mut dyn Passes,
        pane: Pane,
        nodes: impl Iterator<Item = NodeId>,
        frame: &mut Frame,
        decisions: &Decisions,
        room: u64,
    ) -> Result<BackdropFrame, String> {
        // Only a change of order reads the bounds, and there is none.
        let surface = Rect::of_surface(frame.size);
        let items: Vec<(NodeId, Rect)> = nodes.map(|node| (node, surface)).collect();
        frame.damage.extend(&pane.owed);
        let beneath = Beneath {
            root: ROOT,
            root_has_effect: false,
            grant: 0,
            items: &items,
            frame: &*frame,
            damage: &frame.damage,
        };
        let shown = self.backdrops.frame(on, &pane.node, &beneath, decisions)?;
        self.backdrops.finish(on, room)?;
        if let Some(group) = shown.push(frame, 0) {
            let content = pane.content.into_iter();
            let content = content.map(|instance| Instance { group, ..instance });
            frame.instances.extend(content);
        }
        frame.damage.extend(&shown.damage);
        frame.damage.extend(pane.damage);
        Ok(shown)
    }
}

/// The scene with its rasters and images on one renderer, which every call
/// must be given.
#[derive(Debug)]
pub struct Player {
    cards: Cards,
    /// What the display's allowance is given by, for a player with a panel.
    limits: Limits,
    shadows: Shadows,
    /// The raster that shadows are drawn through: all of the surface.
    cover: RasterId,
    /// The cards of the last frame, and each on the surface. Both are empty
    /// before the first frame.
    now: Vec<Card>,
    placed: Vec<Placed>,
    /// Rasters the last frame does not use.
    stale: Vec<RasterId>,
    frame: Frame,
    /// Whether the next frame's damage is all of the surface.
    whole: bool,
    counts: Counts,
    /// The panel; `None` for a player without one.
    panel: Option<Blurred>,
    /// The glass panel; `None` for a player without one.
    glass: Option<Glazed>,
    /// How much of the panel's blur the last frame made; `None` if that drew
    /// none.
    blur_made: Option<Made>,
    /// Whether a report is kept of every frame, and the last frame's.
    keeps_report: bool,
    report: Option<Report>,
}

impl Player {
    /// The scene for a surface of `size`, with design/022's limits.
    pub fn new(r: &mut dyn Renderer, size: SurfaceSize) -> Result<Self, String> {
        Self::of(r, Cards::new(size))
    }

    /// [`Self::new`] of `cards`.
    fn of(r: &mut dyn Renderer, cards: Cards) -> Result<Self, String> {
        let size = cards.size();
        let whole = [0.0, 0.0, f64::from(size.width), f64::from(size.height)];
        let [cover] = rasterize(r, &[fill(Outline::new().slab(whole, 0.0))])?[..] else {
            return Err("a raster for one fill".into());
        };
        Ok(Self {
            limits: Limits::DEFAULT,
            shadows: Shadows::new(size, Limits::DEFAULT),
            cover,
            now: Vec::new(),
            placed: Vec::new(),
            stale: Vec::new(),
            frame: Frame::new(size, cards.background()),
            whole: true,
            counts: Counts::default(),
            panel: None,
            glass: None,
            blur_made: None,
            keeps_report: false,
            report: None,
            cards,
        })
    }

    /// The scene with its panel. Every later call is given the same passes,
    /// and [`Self::build_on`], [`Self::drop_kept_on`] and
    /// [`Self::close_on`] take the place of [`Self::build`],
    /// [`Self::drop_images`] and [`Self::close`].
    pub fn with_panel(on: &mut dyn Passes, size: SurfaceSize) -> Result<Self, String> {
        Self::with_panel_of(on, Cards::new(size))
    }

    /// [`Self::with_panel`] of `cards`.
    pub(crate) fn with_panel_of(on: &mut dyn Passes, cards: Cards) -> Result<Self, String> {
        let size = cards.size();
        let mut player = Self::of(on.renderer(), cards)?;
        player.panel = Some(Blurred {
            blurs: Blurs::new(size, Limits::DEFAULT),
            placed: Vec::new(),
            made: 0,
        });
        Ok(player)
    }

    /// The scene with its panel and with the glass panel ([`Cards::glass`])
    /// in front of both. The calls are those of a player with a panel. The
    /// cards' shadows, the blur and the backdrop share one allowance, by one
    /// `decide`.
    pub fn with_glass(on: &mut dyn Passes, size: SurfaceSize) -> Result<Self, String> {
        let mut player = Self::with_panel(on, size)?;
        player.glass = Some(Glazed {
            backdrops: Backdrops::new(size, player.limits),
            placed: Vec::new(),
        });
        Ok(player)
    }

    /// The glass panel's backdrop blur, of a player that has one.
    pub fn backdrops(&self) -> Option<&Backdrops> {
        self.glass.as_ref().map(|glass| &glass.backdrops)
    }

    /// The panel's blur, of a player that has one.
    pub fn blurs(&self) -> Option<&Blurs> {
        self.panel.as_ref().map(|panel| &panel.blurs)
    }

    /// How much of the panel's blur the last frame built made; `None` if it
    /// drew no blur, or failed.
    pub fn blur_made(&self) -> Option<Made> {
        self.blur_made
    }

    /// Sets the most pixels that a frame may draw again for its effects and
    /// the most passes it may run for them, `None` for no such limit, as
    /// whoever owns the display does (`shapeland_effects::Limits`). An effect
    /// whose charge does not fit is not drawn from the next frame on, whether
    /// or not it is kept. They are read for a player with a panel; a shadow
    /// is charged neither.
    pub fn set_limits(&mut self, area: Option<u64>, passes: Option<u64>) {
        self.limits = Limits {
            area,
            passes,
            ..self.limits
        };
    }

    /// Keeps a [`Report`] of every frame from here on, or none. None is kept
    /// at first: a report copies the decisions and lists the work, which a
    /// frame that is timed must not pay for.
    pub fn keep_report(&mut self, on: bool) {
        self.keeps_report = on;
        self.report = None;
    }

    /// What the last frame built was charged and made; `None` if it failed,
    /// if no report is kept, or for a frame of [`Self::build`], whose shadows
    /// are decided without one.
    pub fn report(&self) -> Option<&Report> {
        self.report.as_ref()
    }

    /// As [`Self::build`], with the panel and the glass panel if it has one,
    /// by the passes of `on`. The cards' shadows and the panels share one
    /// session's allowance, by one `decide`.
    pub fn build_on(&mut self, on: &mut dyn Passes, f: u64) -> Result<&Frame, String> {
        let panel = self.cards.panel(f);
        self.build_with(on, f, &panel, [0, 0])
    }

    /// Frame `f` of `stop`: [`Self::build_on`] in the scene's own play, else
    /// with the cards as in frame 0. Any may follow any other.
    pub fn build_shown(
        &mut self,
        on: &mut dyn Passes,
        f: u64,
        stop: Stop,
    ) -> Result<&Frame, String> {
        match stop.shot(&self.cards, f) {
            Some(shot) => self.build_with(on, 0, &shot.panel, shot.fraction),
            None => self.build_on(on, f),
        }
    }

    /// As [`Self::build_on`], the panel being `shown` and not that of frame
    /// `f`, its first corner `fraction` 256ths of a pixel beyond its origin.
    pub(crate) fn build_with(
        &mut self,
        on: &mut dyn Passes,
        f: u64,
        shown: &Panel,
        fraction: [u8; 2],
    ) -> Result<&Frame, String> {
        let whole = self.start(f);
        let nodes = self.shadow_nodes();
        // First of all that may fail: it then knows that the frame did.
        let mut pane = None;
        if let Some(glass) = &mut self.glass {
            let shown = self.cards.glass(f);
            pane = Some(glass.start(on.renderer(), &shown, &mut self.stale)?);
        }
        let Some(panel) = &mut self.panel else {
            return Err("a player without its panel".into());
        };
        let blur = panel.node(on.renderer(), shown, fraction, &mut self.stale)?;

        // Back to front: the panel is in front of every card, and the glass
        // in front of the panel.
        let entries = nodes.iter().filter_map(|n| self.shadows.entry(n));
        let mut entries: Vec<Entry> = entries.chain(panel.blurs.entries(&blur)).collect();
        if let (Some(glass), Some(pane)) = (&self.glass, &pane) {
            entries.extend(glass.backdrops.entry(&pane.node)?);
        }
        let SurfaceSize { width, height } = self.frame.size;
        let conditions = Conditions {
            image_item: true,
            omits_effects: false,
        };
        let display = [width, height];
        let decisions = decide(SessionId(0), &entries, display, conditions, &self.limits);

        // There is one session, and it holds the whole of it.
        let allowance: u64 = decisions.sessions.iter().map(|s| s.held.bytes).sum();

        // What is hidden makes room for what is drawn: scratch first, then
        // the panel's levels, then the shadows' images. The scratch is one for
        // both panels: as much as the one that needs more of it.
        let mut glass_scratch = 0;
        let mut allowed = allowance;
        if let (Some(glass), Some(pane)) = (&self.glass, &pane)
            && decisions.nodes.contains(&(pane.node.node, Verdict::Drawn))
        {
            let [images, scratch] = glass.backdrops.needs(&pane.node)?;
            glass_scratch = scratch;
            allowed = allowed.saturating_sub(images);
        }
        panel.blurs.reserve_scratch(glass_scratch);
        let room = allowed.saturating_sub(self.shadows.wanted(&nodes, &decisions));
        // Right after the panel's rasters: their damage is told only once.
        let blurred = panel.blurs.frame(on, &[blur], &decisions, room)?;
        let made = blurred.made.first().map(|(_, made)| *made);
        let held = panel.blurs.bytes() + on.log().scratch_bytes.max(glass_scratch);
        let room = allowed.saturating_sub(held);
        let shadows = self.shadows.frame_on(on, &nodes, &decisions, room)?;
        let held = self.shadows.bytes() + panel.blurs.bytes();
        self.compose(on.renderer(), &shadows, Some(&blurred))?;
        let mut glazed = None;
        if let (Some(glass), Some(pane)) = (&mut self.glass, pane) {
            let beneath = self.now.iter().map(|card| card.node).chain([shown.node]);
            let room = allowance.saturating_sub(held);
            let frame = &mut self.frame;
            glazed = Some(glass.glaze(on, pane, beneath, frame, &decisions, room)?);
        }
        // Told only of a frame that did not fail.
        self.blur_made = made;
        if self.keeps_report {
            // The effects tell of their own; the shadows are the scene's.
            let mut work = shadows.work(&nodes, &decisions);
            work.extend(blurred.work(&decisions));
            work.extend(glazed.and_then(|glazed| glazed.work(&decisions)));
            self.report = Some(Report { decisions, work });
        }
        Ok(self.taken(whole))
    }

    /// Lets go of every shadow's image and of both levels of the panels'
    /// blurs. The damage is as without this.
    pub fn drop_kept_on(&mut self, on: &mut dyn Passes) -> Result<(), String> {
        self.shadows.drop_images_on(on)?;
        if let Some(glass) = &mut self.glass {
            glass.backdrops.drop_kept(on)?;
        }
        match &mut self.panel {
            Some(panel) => panel.blurs.drop_kept(on),
            None => Ok(()),
        }
    }

    /// Releases everything it holds.
    pub fn close_on(mut self, on: &mut dyn Passes) -> Result<(), String> {
        self.shadows.drop_images_on(on)?;
        if let Some(panel) = self.panel.take() {
            self.stale.extend(panel.placed.iter().map(|p| p.raster));
            panel.blurs.close(on)?;
        }
        if let Some(glass) = self.glass.take() {
            self.stale.extend(glass.placed.iter().map(|p| p.raster));
            glass.backdrops.close(on)?;
        }
        self.release_all(on.renderer())
    }

    /// The scene.
    pub fn cards(&self) -> &Cards {
        &self.cards
    }

    /// The shadows.
    pub fn shadows(&self) -> &Shadows {
        &self.shadows
    }

    /// The rasters of the panel's shapes made for the last frame built;
    /// [`Counts::rasters_made`] has the cards' alone.
    pub fn panel_rasters_made(&self) -> u64 {
        self.panel.as_ref().map_or(0, |panel| panel.made)
    }

    /// Composes frame `f`, which it gives: under each card its shadow. Its
    /// damage is what differs from the frame built before, whatever that
    /// one's number was; all of the surface for the first, and for the
    /// first after [`Self::redraw`] or an error. The rasters no longer used
    /// are held until [`Self::release`], which comes before the next build.
    pub fn build(&mut self, r: &mut dyn Renderer, f: u64) -> Result<&Frame, String> {
        let whole = self.start(f);
        let nodes = self.shadow_nodes();
        let shadows = self.shadows.frame(r, &nodes)?;
        self.compose(r, &shadows, None)?;
        Ok(self.taken(whole))
    }

    /// Starts frame `f`: takes its cards, and gives whether its damage is
    /// all of the surface. Until this frame is whole, the next one is owed
    /// all of it.
    fn start(&mut self, f: u64) -> bool {
        self.cards.at(f, &mut self.now);
        self.blur_made = None;
        self.report = None;
        std::mem::replace(&mut self.whole, true)
    }

    /// The shadows of the frame's cards.
    fn shadow_nodes(&self) -> Vec<ShadowNode> {
        let shadow = |c: &Card| ShadowNode {
            node: c.node,
            shadow: c.shadow,
            position: c.position,
            scale: c.scale,
            opacity: c.shadow_opacity,
            clip: Rect::of_surface(self.frame.size),
        };
        self.now.iter().map(shadow).collect()
    }

    /// The frame of the cards taken, each over its shadow, and of the panel
    /// in front of them, damaged where they differ.
    fn compose(
        &mut self,
        r: &mut dyn Renderer,
        shadows: &ShadowFrame,
        panel: Option<&BlurFrame>,
    ) -> Result<(), String> {
        let surface = Rect::of_surface(self.frame.size);
        let spots = self.now.iter().map(on_surface).collect();
        let cards = place(r, &mut self.placed, spots, &mut self.stale)?;
        let mut damage = shadows.damage.clone();
        damage.extend(cards.damage.iter().map(|area| meet(*area, surface)));

        self.frame.instances.clear();
        self.frame.groups.clear();
        self.frame.paints.clear();
        for (placed, shadow) in self.placed.iter().zip(&shadows.items) {
            if let Some(shadow) = shadow {
                shadow.push(&mut self.frame, self.cover);
            }
            // As tight as it can be, for the glass panel's second render. The
            // cut by the surface, here and in the damage above, is right as
            // long as nothing the glass reads is beyond the edge
            // ([`Cards::glass`]): one that reaches past it needs both uncut.
            let clip = meet(placed.spot.area(), surface);
            self.frame.instances.push(placed.instance(clip));
        }
        if let Some(panel) = panel {
            panel.push(0, &mut self.frame);
            damage.extend(&panel.damage);
        }
        self.frame.damage = damage;
        self.counts = Counts {
            cards: self.now.len() as u64,
            shadows: shadows.items.iter().flatten().count() as u64,
            images_made: shadows.made.len() as u64,
            image_bytes: self.shadows.bytes(),
            rasters_made: cards.made,
        };
        Ok(())
    }

    /// The frame composed, all of it damaged if it is to be drawn `whole`.
    fn taken(&mut self, whole: bool) -> &Frame {
        if whole {
            self.frame.damage = vec![Rect::of_surface(self.frame.size)];
        }
        self.whole = false;
        &self.frame
    }

    /// The last frame built.
    pub fn frame(&self) -> &Frame {
        &self.frame
    }

    /// Makes the next frame's damage all of the surface: for a target that
    /// does not hold the last frame.
    pub fn redraw(&mut self) {
        self.whole = true;
    }

    /// Releases the rasters the last frame built does not use: after its
    /// render.
    pub fn release(&mut self, r: &mut dyn Renderer) -> Result<(), String> {
        while let Some(id) = self.stale.pop() {
            r.release(id).map_err(|e| format!("release: {e:?}"))?;
        }
        Ok(())
    }

    /// Releases every shadow's image, so that the next frame makes those it
    /// draws. The damage is as without this.
    pub fn drop_images(&mut self, r: &mut dyn Renderer) -> Result<(), String> {
        self.shadows.drop_images(r)
    }

    /// Frame `f` drawn into `target`, which holds the last frame drawn
    /// unless the damage is all of the surface; then [`Self::release`].
    pub fn draw(
        &mut self,
        r: &mut dyn Renderer,
        f: u64,
        tile: TileSize,
        target: &mut Target,
    ) -> Result<(), String> {
        self.build(r, f)?;
        self.render(r, tile, target)
    }

    /// As [`Self::draw`], with the panel, by the passes of `on`.
    pub fn draw_on(
        &mut self,
        on: &mut dyn Passes,
        f: u64,
        tile: TileSize,
        target: &mut Target,
    ) -> Result<(), String> {
        self.build_on(on, f)?;
        self.render(on.renderer(), tile, target)
    }

    /// As [`Self::draw_on`], the frame being that of
    /// [`Self::build_shown`].
    pub fn draw_shown(
        &mut self,
        on: &mut dyn Passes,
        f: u64,
        stop: Stop,
        tile: TileSize,
        target: &mut Target,
    ) -> Result<(), String> {
        self.build_shown(on, f, stop)?;
        self.render(on.renderer(), tile, target)
    }

    /// The frame built drawn into `target`; then [`Self::release`].
    fn render(
        &mut self,
        r: &mut dyn Renderer,
        tile: TileSize,
        target: &mut Target,
    ) -> Result<(), String> {
        let drawn = r.render(&self.frame, tile, target);
        if drawn.is_err() {
            self.redraw();
        }
        self.release(r)?;
        drawn.map_err(|e| format!("render: {e:?}"))
    }

    /// The counts of the last frame built.
    pub fn counts(&self) -> Counts {
        self.counts
    }

    /// Releases everything it holds on `r`: the rasters and the images.
    pub fn close(mut self, r: &mut dyn Renderer) -> Result<(), String> {
        self.drop_images(r)?;
        self.release_all(r)
    }

    /// Releases every raster.
    fn release_all(&mut self, r: &mut dyn Renderer) -> Result<(), String> {
        let placed = self.placed.iter().map(|p| p.raster);
        self.stale.extend(placed.chain([self.cover]));
        self.release(r)
    }
}

/// The rasters of `fills`, made together; nothing is asked of `r` for none.
fn rasterize(r: &mut dyn Renderer, fills: &[Fill]) -> Result<Vec<RasterId>, String> {
    if fills.is_empty() {
        return Ok(Vec::new());
    }
    let prepared: Result<Vec<_>, Error> = fills.iter().map(prepare).collect();
    prepared
        .and_then(|fills| r.rasterize_all(&fills))
        .map_err(|e| format!("rasterize: {e:?}"))
}

#[cfg(test)]
mod allowance;
#[cfg(test)]
mod stops;

#[cfg(test)]
mod tests {
    use super::*;
    use spinext_cpu::CpuRenderer;

    /// With no room for a shadow the cards' own damage is all there is.
    ///
    /// Catches: a card's damage left out where its shadow's covers it.
    #[test]
    fn cards_without_shadows_are_never_stale() {
        let size = SurfaceSize::new(256, 256);
        let mut limits = Limits::DEFAULT;
        limits.display_areas = 0;
        let mut r = CpuRenderer::new();
        let mut player = Player::new(&mut r, size).unwrap();
        player.shadows = Shadows::new(size, limits);
        let (mut kept, mut anew) = (Target::new(size), Target::new(size));
        for f in [0, 1, 2, 60, 61, 90, 400, 401, 30] {
            player.draw(&mut r, f, TileSize::T4, &mut kept).unwrap();
            assert_eq!(player.counts().shadows, 0);
            player.redraw();
            player.draw(&mut r, f, TileSize::T4, &mut anew).unwrap();
            assert!(kept.as_bytes() == anew.as_bytes(), "frame {f}");
        }
    }
}
