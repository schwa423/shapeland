// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A scene of two sessions whose costs are told (design/035, step c2): a
//! node with a `Blur` in one, and over it a panel with a `BackdropBlur` in
//! the other. `costs.rs` runs it on `cpu`, `gpu_costs.rs` on `metal`.

// Each test file uses a part of this.
#![allow(dead_code)]

use shapeland_effects::{
    Charge, Conditions, CostLimits, Decisions, Entry, Limits, NodeId, NodeWork, SessionId,
    ViewportEntry, decide,
};
use spinext_core::{
    Color, Fill, FillRule, Frame, GroupClip, Instance, Path, RasterId, Rect, SurfaceSize,
    Transform, prepare,
};
use spinext_effects::{
    BackdropNode, BackdropRegion, Backdrops, Beneath, BlurNode, Blurs, Content, Held, PassLog,
    Passes,
};

pub const SURFACE: SurfaceSize = SurfaceSize::new(160, 120);
pub const BLUR: NodeId = NodeId(3);
pub const PANEL: NodeId = NodeId(5);
/// The sessions of the two; the root, 0, embeds both.
pub const BLURS: SessionId = SessionId(1);
pub const PANELS: SessionId = SessionId(2);

/// Any clip that cuts nothing.
const ALL: Rect = Rect::new(-1000, -1000, 1000, 1000);

pub struct Scene {
    blurs: Blurs,
    panels: Backdrops,
    /// The blur's content and the panel's clip.
    rasters: [RasterId; 2],
    /// Its damage is that of the next frame alone.
    pub blur: BlurNode,
    pub panel: BackdropNode,
    pub limits: Limits,
}

/// What a frame was decided to be and made.
pub struct Step {
    pub decisions: Decisions,
    pub work: Vec<NodeWork>,
    pub log: PassLog,
}

impl Step {
    pub fn charge(&self, node: NodeId) -> Charge {
        let mut charges = self.decisions.charges.iter();
        charges.find(|c| c.node == node).expect("a charge").charge
    }

    pub fn work(&self, node: NodeId) -> NodeWork {
        let work: Vec<&NodeWork> = self.work.iter().filter(|w| w.node == node).collect();
        assert_eq!(work.len(), 1, "{node:?} is told of once: {:?}", self.work);
        *work[0]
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

/// A `Blur` of a box of 60 × 40, of sigma 8 at (20, 20).
pub fn blur_node(raster: RasterId) -> BlurNode {
    BlurNode {
        node: BLUR,
        sigma: [8.0; 2],
        scale: 1.0,
        origin: [20, 20],
        fraction: [0.0; 2],
        opacity: 255,
        clip: ALL,
        visible: true,
        bounds: Rect::new(0, 0, 60, 40),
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

/// A panel of 60 × 50, of sigma 5 at (70, 30).
pub fn panel_node(raster: RasterId) -> BackdropNode {
    BackdropNode {
        node: PANEL,
        sigma: 5.0,
        scale: 1.0,
        origin: [70, 30],
        fraction: [0.0; 2],
        opacity: 255,
        region: Some(BackdropRegion {
            path: (PANEL.0, 0),
            clip: GroupClip {
                raster,
                dx: 70,
                dy: 30,
            },
            bounds: Rect::new(70, 30, 130, 80),
        }),
        clip: ALL,
        visible: true,
    }
}

impl Scene {
    pub fn new(on: &mut dyn Passes) -> Self {
        let rasters = [[60.0, 40.0], [60.0, 50.0]].map(|size| slab(on, size));
        Self {
            blurs: Blurs::new(SURFACE, Limits::DEFAULT),
            panels: Backdrops::new(SURFACE, Limits::DEFAULT),
            rasters,
            blur: blur_node(rasters[0]),
            panel: panel_node(rasters[1]),
            // Room for whatever is asked.
            limits: Limits {
                display_areas: 1000,
                ..Limits::DEFAULT
            },
        }
    }

    /// Takes both through a frame.
    pub fn step(&mut self, on: &mut dyn Passes) -> Step {
        let blurs = self.blurs.entries(&self.blur);
        let panel = self.panels.entry(&self.panel).expect("a panel with a clip");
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
        let scene = [
            view(BLURS, 0, blurs),
            view(PANELS, 1, panel.into_iter().collect()),
        ];
        let conditions = Conditions {
            image_item: true,
            omits_effects: false,
        };
        let display = [SURFACE.width, SURFACE.height];
        let decisions = decide(SessionId(0), &scene, display, conditions, &self.limits);

        let start = on.log();
        let nodes = [self.blur.clone()];
        self.blur.damage.clear();
        let blurred = self.blurs.frame(on, &nodes, &decisions, u64::MAX);
        let blurred = blurred.expect("the blur");
        let mut damage = self.panels.start(&[PANEL]);
        damage.extend(&blurred.damage);
        let mut frame = Frame::new(SURFACE, Color::new(236, 240, 220, 255));
        blurred.push(0, &mut frame);
        let beneath = Beneath {
            root: NodeId(0),
            root_has_effect: false,
            grant: 0,
            items: &[(BLUR, ALL)],
            frame: &frame,
            damage: &damage,
        };
        let shown = self.panels.frame(on, &self.panel, &beneath, &decisions);
        let shown = shown.expect("the panel");
        self.panels.finish(on, u64::MAX).expect("room");
        let mut work = blurred.work(&decisions);
        work.extend(shown.work(&decisions));
        Step {
            work,
            log: on.log().since(&start),
            decisions,
        }
    }

    /// The bytes of the images held for `node`.
    pub fn held(&self, node: NodeId) -> u64 {
        let Held { input, output } = if node == PANEL {
            self.panels.held(node)
        } else {
            self.blurs.held(node)
        };
        let images = [input, output].into_iter().flatten();
        images.map(|image| image.bytes()).sum()
    }

    pub fn close(self, on: &mut dyn Passes) {
        self.blurs.close(on).unwrap();
        self.panels.close(on).unwrap();
        for raster in self.rasters {
            on.renderer().release(raster).unwrap();
        }
    }
}
