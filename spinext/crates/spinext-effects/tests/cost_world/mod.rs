// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A scene of three sessions, and an account of its frames that is kept
//! beside the crate's own (design/035, section 2): every call of the passes
//! is written down where it is made ([`Recorder`]), and every image where it
//! is created ([`Traced`]). What a frame is told to have cost is held to
//! that, since figures that only agree with each other may be wrong together.
//!
//! Session 1 has a `Blur` with another inside it and a shadow; session 2, in
//! front, a `Blur`, a shadow and a panel; the root, which embeds both, a
//! panel over everything. So each panel reads another session's content, and
//! the shadows of two sessions are made in one pass.
//!
//! `cost_frames.rs` runs it on `cpu`, `gpu_cost_frames.rs` on `metal`.

// Each test file uses a part of this.
#![allow(dead_code)]

use std::cell::RefCell;
use std::rc::Rc;

use shapeland_effects::{
    Charge, Conditions, CostLimits, Decisions, Draw, Entry, Limits, NodeId, NodeWork, SessionId,
    ShadowEntry, Timed, ViewportEntry, decide,
};
use spinext_core::{
    Color, Error, Fill, FillRule, Frame, GroupClip, ImageDesc, ImageId, ImageKind, Instance, Path,
    PreparedFill, RasterId, RasterValue, Rect, Renderer, SurfaceSize, Target, TexelRect, TileSize,
    Transform, prepare,
};
use spinext_effects::{
    BackdropNode, BackdropRegion, Backdrops, Beneath, BlurJob, BlurNode, Blurs, Content, CopyJob,
    Held, PassLog, Passes, ShadowJob,
};
use spinext_testkit::rng::Rng;

pub const SURFACE: SurfaceSize = SurfaceSize::new(128, 96);

pub const ROOT: SessionId = SessionId(0);
pub const ONE: SessionId = SessionId(1);
pub const TWO: SessionId = SessionId(2);

/// Session 1's, the second inside the first.
pub const OUTER: NodeId = NodeId(11);
pub const INNER: NodeId = NodeId(12);
/// Session 2's: a blur, and a panel over it and over session 1's.
pub const SIDE: NodeId = NodeId(21);
pub const LOW: NodeId = NodeId(22);
/// The root's panel, over all.
pub const HIGH: NodeId = NodeId(31);
/// Session 1's shadow and session 2's.
pub const SHADES: [NodeId; 2] = [NodeId(13), NodeId(23)];

/// Written out here and not read from the decisions, which the crate reads.
pub fn session_of(node: NodeId) -> SessionId {
    match node.0 {
        11..=13 => ONE,
        21..=23 => TWO,
        31 => ROOT,
        _ => panic!("no node of the scene: {node:?}"),
    }
}

pub fn is_panel(node: NodeId) -> bool {
    node == LOW || node == HIGH
}

/// Any clip that cuts nothing.
const ALL: Rect = Rect::new(-1000, -1000, 1000, 1000);
/// The side of a shadow's image.
const SHADE: u32 = 32;

/// A call of the passes that had something to do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Call {
    /// The node the passes were told of last, and whether as a panel.
    pub named: Option<(NodeId, bool)>,
    pub what: What,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum What {
    /// Of so many pixels, each counted once.
    Render {
        into: ImageId,
        area: u64,
    },
    /// Halvings and two directions.
    Blur {
        into: ImageId,
        passes: u64,
    },
    Copy,
    Shadows,
}

impl Call {
    /// What design/035 says its time is told as.
    pub fn timed(&self) -> Timed {
        let named = || {
            let (node, is_backdrop) = self.named.expect("a render or a blur is some node's");
            (node, session_of(node), is_backdrop)
        };
        match self.what {
            What::Render { .. } => match named() {
                (node, session, true) => Timed::SecondRender { node, session },
                (node, session, false) => Timed::FragmentRender { node, session },
            },
            What::Blur { .. } => {
                let (node, session, _) = named();
                Timed::Blur { node, session }
            }
            What::Copy => Timed::Copies,
            What::Shadows => Timed::Shadows,
        }
    }
}

/// What was asked for since it was last emptied.
#[derive(Debug, Default)]
pub struct Log {
    pub calls: Vec<Call>,
    /// The bytes of each image created, and for which node.
    pub created: Vec<(Option<NodeId>, u64)>,
    /// The node that is current.
    pub named: Option<(NodeId, bool)>,
    /// The call after this many more fails, once.
    pub fail_after: Option<usize>,
}

pub type Shared = Rc<RefCell<Log>>;

/// The passes `inner`, each call written down in the log.
pub struct Recorder<'a> {
    inner: &'a mut (dyn Passes + 'a),
    log: Shared,
}

impl<'a> Recorder<'a> {
    pub fn new(inner: &'a mut (dyn Passes + 'a), log: &Shared) -> Self {
        let log = Rc::clone(log);
        Self { inner, log }
    }

    fn may_fail(&self) -> Result<(), Error> {
        let mut log = self.log.borrow_mut();
        match log.fail_after {
            Some(0) => {
                log.fail_after = None;
                // Any but `NoImages`, which has a meaning of its own.
                Err(Error::InvalidLevel)
            }
            Some(n) => {
                log.fail_after = Some(n - 1);
                Ok(())
            }
            None => Ok(()),
        }
    }

    fn write_down(&self, what: What) {
        let mut log = self.log.borrow_mut();
        let named = log.named;
        log.calls.push(Call { named, what });
    }
}

/// The pixels of a surface of `size` that are in any of `rects`.
fn pixels_in(rects: &[Rect], size: SurfaceSize) -> u64 {
    let [w, h] = [size.width, size.height].map(|v| v as i32);
    let is_in = |x: i32, y: i32| {
        let mut rects = rects.iter();
        rects.any(|r| r.x0 <= x && x < r.x1 && r.y0 <= y && y < r.y1)
    };
    let row = |y: i32| (0..w).filter(|x| is_in(*x, y)).count() as u64;
    (0..h).map(row).sum()
}

impl Passes for Recorder<'_> {
    fn renderer(&mut self) -> &mut dyn Renderer {
        self.inner.renderer()
    }

    fn start_node(&mut self, node: NodeId, is_backdrop: bool, decisions: &Decisions) {
        self.log.borrow_mut().named = Some((node, is_backdrop));
        self.inner.start_node(node, is_backdrop, decisions);
    }

    fn end_node(&mut self) {
        self.log.borrow_mut().named = None;
        self.inner.end_node();
    }

    fn render_fragment(&mut self, frame: &Frame, input: ImageId) -> Result<(), Error> {
        let area = pixels_in(&frame.damage, frame.size);
        if area > 0 {
            self.may_fail()?;
            self.write_down(What::Render { into: input, area });
        }
        self.inner.render_fragment(frame, input)
    }

    fn blur(&mut self, job: &BlurJob) -> Result<(), Error> {
        if job.texels.iter().any(|t| !t.0.is_empty()) {
            self.may_fail()?;
            self.write_down(What::Blur {
                into: job.output,
                passes: u64::from(job.kernel.level) + 2,
            });
        }
        self.inner.blur(job)
    }

    fn copy(&mut self, jobs: &[CopyJob]) -> Result<(), Error> {
        if !jobs.is_empty() {
            self.may_fail()?;
            self.write_down(What::Copy);
        }
        self.inner.copy(jobs)
    }

    fn shadows(&mut self, jobs: &[ShadowJob]) -> Result<(), Error> {
        if !jobs.is_empty() {
            self.may_fail()?;
            self.write_down(What::Shadows);
        }
        self.inner.shadows(jobs)
    }

    fn release_scratch(&mut self) {
        self.inner.release_scratch();
    }

    fn release_image(&mut self, image: ImageId) -> Result<(), Error> {
        self.inner.release_image(image)
    }

    fn log(&self) -> PassLog {
        self.inner.log()
    }
}

/// A renderer whose images are written down in the log when created.
pub struct Traced<R> {
    pub inner: R,
    pub log: Shared,
}

impl<R: Renderer> Renderer for Traced<R> {
    fn name(&self) -> &str {
        self.inner.name()
    }

    fn rasterize(&mut self, fill: &PreparedFill) -> Result<RasterId, Error> {
        self.inner.rasterize(fill)
    }

    fn rasterize_all(&mut self, fills: &[PreparedFill]) -> Result<Vec<RasterId>, Error> {
        self.inner.rasterize_all(fills)
    }

    fn release(&mut self, raster: RasterId) -> Result<(), Error> {
        self.inner.release(raster)
    }

    fn raster_value(&mut self, raster: RasterId) -> Result<RasterValue, Error> {
        self.inner.raster_value(raster)
    }

    fn render(&mut self, frame: &Frame, tile: TileSize, target: &mut Target) -> Result<(), Error> {
        self.inner.render(frame, tile, target)
    }

    fn create_image(&mut self, desc: ImageDesc) -> Result<ImageId, Error> {
        let image = self.inner.create_image(desc)?;
        let texels = u64::from(desc.width) * u64::from(desc.height);
        let bytes = texels * desc.kind.texel_bytes() as u64;
        let mut log = self.log.borrow_mut();
        let node = log.named.map(|(node, _)| node);
        log.created.push((node, bytes));
        Ok(image)
    }

    fn write_image(&mut self, image: ImageId, rect: TexelRect, bytes: &[u8]) -> Result<(), Error> {
        self.inner.write_image(image, rect, bytes)
    }

    fn release_image(&mut self, image: ImageId) -> Result<(), Error> {
        self.inner.release_image(image)
    }
}

pub struct World {
    blurs: Blurs,
    panels: Backdrops,
    rasters: Vec<RasterId>,
    shades: [ImageId; 2],
    /// [`INNER`] is its second item. Its damage and that of what is in it
    /// are the next frame's alone.
    pub outer: BlurNode,
    pub side: BlurNode,
    pub low: BackdropNode,
    pub high: BackdropNode,
    pub limits: Limits,
    /// Whether the next frame makes both shadows.
    pub shades_change: bool,
}

/// What a frame was decided to be, and what the crate says that it made.
#[derive(Debug)]
pub struct Step {
    pub scene: Vec<Entry>,
    pub decisions: Decisions,
    /// The effects drawn as such.
    pub drawn: Vec<NodeId>,
    /// Of the effects by the crate, of the shadows by the caller: design/035
    /// has every shadow drawn in it.
    pub work: Vec<NodeWork>,
}

impl Step {
    pub fn charge(&self, node: NodeId) -> Charge {
        let mut charges = self.decisions.charges.iter();
        charges.find(|c| c.node == node).expect("a charge").charge
    }

    pub fn work(&self, node: NodeId) -> NodeWork {
        let mut work = self.work.iter();
        *work.find(|w| w.node == node).expect("work")
    }
}

fn slab(on: &mut dyn Passes, [w, h]: [f64; 2]) -> RasterId {
    let mut path = Path::new();
    path.move_to(0.0, 0.0)
        .line_to(w, 0.0)
        .line_to(w, h)
        .line_to(0.0, h)
        .close();
    let fill = Fill {
        path,
        rule: FillRule::NonZero,
        transform: Transform::IDENTITY,
    };
    let fill = prepare(&fill).expect("a box");
    on.renderer().rasterize(&fill).expect("a box")
}

/// A blur of one box, `raster`, of `size` at `origin`.
fn blur(node: NodeId, origin: [i32; 2], size: [i32; 2], sigma: f64, raster: RasterId) -> BlurNode {
    BlurNode {
        node,
        sigma: [sigma; 2],
        scale: 1.0,
        origin,
        fraction: [0.0; 2],
        opacity: 255,
        clip: ALL,
        visible: true,
        bounds: Rect::new(0, 0, size[0], size[1]),
        content: vec![Content::Instance(Instance {
            raster,
            dx: 0,
            dy: 0,
            color: Color::new(200, 40, 30, 255),
            opacity: 255,
            clip: ALL,
            group: 0,
        })],
        damage: Vec::new(),
    }
}

/// A panel over `bounds`, which `raster` covers from its first corner.
fn panel(node: NodeId, bounds: Rect, sigma: f64, raster: RasterId) -> BackdropNode {
    let [dx, dy] = [bounds.x0, bounds.y0];
    BackdropNode {
        node,
        sigma,
        scale: 1.0,
        origin: [dx, dy],
        fraction: [0.0; 2],
        opacity: 255,
        region: Some(BackdropRegion {
            path: (node.0, 0),
            clip: GroupClip { raster, dx, dy },
            bounds,
        }),
        clip: ALL,
        visible: true,
    }
}

impl World {
    pub fn new(on: &mut dyn Passes) -> Self {
        let sizes = [
            [56.0, 36.0],
            [24.0, 16.0],
            [40.0, 30.0],
            [48.0, 36.0],
            [90.0, 48.0],
        ];
        let rasters = sizes.map(|size| slab(on, size));
        let mut outer = blur(OUTER, [8, 8], [56, 36], 4.0, rasters[0]);
        let inner = blur(INNER, [12, 8], [24, 16], 2.0, rasters[1]);
        outer.content.push(Content::Blur(inner));
        let shade = ImageDesc {
            width: SHADE,
            height: SHADE,
            kind: ImageKind::Coverage,
        };
        let shades = [(); 2].map(|()| on.renderer().create_image(shade).expect("a shadow's image"));
        Self {
            blurs: Blurs::new(SURFACE, Limits::DEFAULT),
            panels: Backdrops::new(SURFACE, Limits::DEFAULT),
            rasters: rasters.to_vec(),
            shades,
            outer,
            side: blur(SIDE, [64, 50], [40, 30], 3.0, rasters[2]),
            low: panel(LOW, Rect::new(40, 24, 88, 60), 4.0, rasters[3]),
            high: panel(HIGH, Rect::new(20, 40, 110, 88), 3.0, rasters[4]),
            // Bytes for whatever is asked.
            limits: Limits {
                display_areas: 1000,
                ..Limits::DEFAULT
            },
            shades_change: true,
        }
    }

    /// The node inside [`OUTER`].
    pub fn inner(&mut self) -> &mut BlurNode {
        match &mut self.outer.content[1] {
            Content::Blur(inner) => inner,
            Content::Instance(_) => panic!("the second item is a blur"),
        }
    }

    /// Changes one thing, or nothing, for the next frame.
    pub fn change(&mut self, rng: &mut Rng) {
        let mut small = |[w, h]: [i64; 2]| {
            let [x, y] = [w, h].map(|side| rng.range(0, side - 6) as i32);
            vec![Rect::new(x, y, x + 5, y + 4)]
        };
        let [outer, inner, side] = [[56, 36], [24, 16], [40, 30]].map(&mut small);
        let toggled = |clip: Rect, other: Rect| if clip == ALL { other } else { ALL };
        match rng.below(12) {
            0 | 1 => {}
            2 => self.outer.damage = outer,
            3 => self.inner().damage = inner,
            4 => self.side.damage = side,
            // By whole pixels: nothing of the blur itself.
            5 => self.side.origin[0] = 50 + rng.range(0, 20) as i32,
            6 => self.side.sigma = [[2.0, 3.0, 5.0][rng.below(3)]; 2],
            7 => self.low.sigma = [3.0, 4.0][rng.below(2)],
            8 => self.side.clip = toggled(self.side.clip, Rect::new(84, 0, 128, 96)),
            9 => self.high.clip = toggled(self.high.clip, Rect::new(0, 0, 66, 96)),
            10 => {
                let passes = [None, None, None, Some(0), Some(7), Some(14)];
                self.limits.passes = passes[rng.below(passes.len())];
            }
            _ => self.outer.opacity = 255 - self.outer.opacity,
        }
        self.shades_change = rng.below(3) == 0;
    }

    /// Lets go of all that is kept, so that the next frame makes everything.
    pub fn forget(&mut self, on: &mut dyn Passes) {
        self.blurs.drop_kept(on).unwrap();
        self.panels.drop_kept(on).unwrap();
    }

    fn scene(&self) -> Result<Vec<Entry>, String> {
        let shadow = |node| {
            Entry::Shadow(ShadowEntry {
                node,
                within_size: true,
                charge: Charge {
                    images: u64::from(SHADE * SHADE),
                    ..Charge::default()
                },
            })
        };
        let view = |session, backdrops, inside| {
            Entry::Viewport(ViewportEntry {
                session,
                limits: CostLimits {
                    backdrops,
                    ..CostLimits::default()
                },
                inside,
            })
        };
        let mut one = vec![shadow(SHADES[0])];
        one.extend(self.blurs.entries(&self.outer));
        let mut two = vec![shadow(SHADES[1])];
        two.extend(self.blurs.entries(&self.side));
        two.extend(self.panels.entry(&self.low)?);
        let mut scene = vec![view(ONE, 0, one), view(TWO, 1, two)];
        scene.extend(self.panels.entry(&self.high)?);
        Ok(scene)
    }

    /// Takes the scene through a frame.
    pub fn step(&mut self, on: &mut dyn Passes) -> Result<Step, String> {
        let scene = self.scene()?;
        let conditions = Conditions {
            image_item: true,
            omits_effects: false,
        };
        let display = [SURFACE.width, SURFACE.height];
        let decisions = decide(ROOT, &scene, display, conditions, &self.limits);

        let nodes = [self.outer.clone(), self.side.clone()];
        self.outer.damage.clear();
        self.inner().damage.clear();
        self.side.damage.clear();
        let blurred = self.blurs.frame(on, &nodes, &decisions, u64::MAX)?;
        let is_drawn = |(node, draw): &(NodeId, Draw)| (*draw == Draw::Effect).then_some(*node);
        let mut drawn: Vec<NodeId> = blurred.drawn.iter().filter_map(is_drawn).collect();
        let mut work = blurred.work(&decisions);

        if self.shades_change {
            let jobs = self.shades.map(|image| ShadowJob {
                image,
                corner: [8.0; 2],
                size: [16.0; 2],
                radius: 4.0,
                sigma: 2.0,
                level: 0,
            });
            on.shadows(&jobs).map_err(|e| format!("shadows: {e:?}"))?;
        }
        // Their images stay, and a shadow has neither area nor passes.
        work.extend(SHADES.map(|node| NodeWork {
            node,
            session: session_of(node),
            area: 0,
            passes: 0,
            bytes: 0,
        }));

        let mut damage = self.panels.start(&[LOW, HIGH]);
        damage.extend(&blurred.damage);
        let mut frame = Frame::new(SURFACE, Color::new(236, 240, 220, 255));
        (0..nodes.len()).for_each(|i| blurred.push(i, &mut frame));
        let mut items = vec![(OUTER, ALL), (SIDE, ALL)];
        for panel in [&self.low, &self.high] {
            let beneath = Beneath {
                root: NodeId(0),
                root_has_effect: false,
                grant: 0,
                items: &items,
                frame: &frame,
                damage: &damage,
            };
            let shown = self.panels.frame(on, panel, &beneath, &decisions)?;
            shown.push(&mut frame, 0);
            damage.extend(&shown.damage);
            items.push((panel.node, ALL));
            drawn.extend((shown.draw == Draw::Effect).then_some(panel.node));
            work.extend(shown.work(&decisions));
        }
        self.panels.finish(on, u64::MAX)?;
        Ok(Step {
            scene,
            decisions,
            drawn,
            work,
        })
    }

    pub fn held(&self, node: NodeId) -> Held {
        if is_panel(node) {
            self.panels.held(node)
        } else {
            self.blurs.held(node)
        }
    }

    pub fn close(self, on: &mut dyn Passes) {
        self.blurs.close(on).unwrap();
        self.panels.close(on).unwrap();
        for shade in self.shades {
            on.release_image(shade).unwrap();
        }
        for raster in self.rasters {
            on.renderer().release(raster).unwrap();
        }
    }
}
