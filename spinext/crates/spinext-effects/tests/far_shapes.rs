// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Shapes a million pixels away, in a `Blur` and beneath a `BackdropBlur`,
//! on `cpu`. An effect's input has another corner than the surface, so an
//! offset that the renderer takes there can pass its limit in the input (R7),
//! and the renderer refuses the whole input for it. Run in release.

mod common;

use common::desk::{ALL, PAPER};
use common::{Rig, cpu, slab};
use shapeland_effects::{Decisions, Draw, Limits, NodeId, Verdict};
use spinext_core::limits::MAX_INSTANCE_OFFSET;
use spinext_core::{
    Color, Frame, Group, GroupClip, Instance, RasterId, Rect, SurfaceSize, Target, TileSize,
};
use spinext_effects::{BackdropNode, BackdropRegion, Backdrops, Beneath, BlurNode, Blurs, Content};

const SURFACE: SurfaceSize = SurfaceSize::new(160, 120);
const NODE: NodeId = NodeId(1);

/// A node's origins: its input's corner is left of and above that of what
/// the offsets are counted from, and right of and below it.
const ORIGINS: [[i32; 2]; 2] = [[0, 0], [-304, -208]];
const PANEL_ORIGINS: [[i32; 2]; 2] = [[0, 0], [96, 64]];

/// `raster` moved by `offset`, with a clip that does not tell where it is:
/// only the offset can.
fn shape(raster: RasterId, [dx, dy]: [i32; 2], color: Color, group: u32) -> Instance {
    Instance {
        raster,
        dx,
        dy,
        color,
        opacity: 255,
        clip: ALL,
        group,
    }
}

const RED: Color = Color::new(200, 40, 30, 255);
const BLUE: Color = Color::new(20, 60, 220, 255);

fn drawn() -> Decisions {
    Decisions {
        nodes: vec![(NODE, Verdict::Drawn)],
        ..Decisions::default()
    }
}

fn pixels(rig: &mut Rig, frame: &Frame) -> Vec<u8> {
    let mut target = Target::new(SURFACE);
    rig.render(frame, TileSize::T16, &mut target);
    target.into_bytes()
}

/// `content` blurred by sigma 8 with nothing kept, or what refused it; and
/// the instances that the input was rendered from.
fn blurred(
    rig: &mut Rig,
    origin: [i32; 2],
    content: &[Instance],
    draw: Draw,
) -> Result<(Vec<u8>, u64), String> {
    let mut blurs = Blurs::new(SURFACE, Limits::DEFAULT);
    let node = BlurNode {
        node: NODE,
        sigma: [8.0; 2],
        scale: 1.0,
        origin,
        fraction: [0.0; 2],
        opacity: 255,
        clip: ALL,
        visible: true,
        // The same for every content, so that nothing but the shapes differs.
        bounds: ALL,
        content: content.iter().copied().map(Content::Instance).collect(),
        damage: Vec::new(),
    };
    let decisions = match draw {
        Draw::Effect => drawn(),
        // Without a verdict it falls back.
        Draw::Input | Draw::Nothing => Decisions::default(),
    };
    let before = rig.watch.fragment_items;
    let shown = rig.with(|on| blurs.frame(on, &[node], &decisions, u64::MAX))?;
    assert_eq!(shown.drawn, [(NODE, draw)]);
    let items = rig.watch.fragment_items - before;
    let mut frame = Frame::new(SURFACE, PAPER);
    shown.push(0, &mut frame);
    let pixels = pixels(rig, &frame);
    rig.with(|on| blurs.close(on)).unwrap();
    Ok((pixels, items))
}

/// `beneath` under a panel of 60 × 50 at `origin` that blurs it by sigma 5,
/// with nothing kept, or what refused it; and the instances that the second
/// render was made of.
fn frosted(rig: &mut Rig, origin: [i32; 2], beneath: &Frame) -> Result<(Vec<u8>, u64), String> {
    let mut panels = Backdrops::new(SURFACE, Limits::DEFAULT);
    let [x, y] = origin;
    let raster = rig.raster(&slab([0.0, 0.0, 60.0, 50.0]));
    let node = BackdropNode {
        node: NODE,
        sigma: 5.0,
        scale: 1.0,
        origin,
        fraction: [0.0; 2],
        opacity: 255,
        region: Some(BackdropRegion {
            path: (1, 0),
            clip: GroupClip {
                raster,
                dx: x,
                dy: y,
            },
            bounds: Rect::new(x, y, x + 60, y + 50),
        }),
        clip: ALL,
        visible: true,
    };
    let of = Beneath {
        root: NodeId(0),
        root_has_effect: false,
        grant: 0,
        items: &[(NodeId(2), ALL)],
        frame: beneath,
        damage: &[],
    };
    let before = rig.watch.fragment_items;
    panels.start(&[NODE]);
    let shown = rig.with(|on| panels.frame(on, &node, &of, &drawn()))?;
    assert_eq!(shown.draw, Draw::Effect);
    let items = rig.watch.fragment_items - before;
    let mut frame = beneath.clone();
    shown.push(&mut frame, 0).expect("the panel is seen");
    let pixels = pixels(rig, &frame);
    rig.with(|on| panels.finish(on, u64::MAX)).unwrap();
    rig.with(|on| panels.close(on)).unwrap();
    rig.release(raster);
    Ok((pixels, items))
}

/// Offsets on either side of the limit in the input, wherever that has its
/// corner: on each axis and on both, each way, just within the limit as it is
/// given and nearer by 16 pixels a step, and by one less. An input's corner
/// is a multiple of 16 from the node's origin, and the origins here are such
/// too, so some two of the offsets are at the limit and one past it.
fn far_offsets() -> impl Iterator<Item = [i32; 2]> {
    let steps = (0..=24).flat_map(|step| [16 * step, 16 * step + 15]);
    let along = steps.flat_map(|step| [1, -1].map(|sign| sign * (MAX_INSTANCE_OFFSET - step)));
    along.flat_map(|v| [[v, 0], [0, v], [v, v]])
}

/// What a sweep over [`far_offsets`] met: shapes that were part of an input
/// and shapes that were left out.
fn is_met(kept: u32, left_out: u32) {
    assert!(kept > 0 && left_out > 0, "{kept} kept, {left_out} left out");
}

/// A `Blur` with a far shape in it has the pixels it has without, and so
/// where the shape is past any limit already as it is given. The same for a
/// blur that falls back, whose content is drawn on the surface.
///
/// Catches: the offset in the input not looked at; one axis or one sign left
/// out. A shape at the limit taken for one past it changes no pixel; the unit
/// test of a moved frame looks at the offsets.
#[test]
fn far_shapes_in_a_blur() {
    let mut rig = cpu();
    let raster = rig.raster(&slab([0.0, 0.0, 60.0, 40.0]));
    for origin in ORIGINS {
        // It is seen on the surface at (30, 20).
        let near = [30 - origin[0], 20 - origin[1]];
        let near = shape(raster, near, RED, 0);
        let (want, alone) = blurred(&mut rig, origin, &[near], Draw::Effect).unwrap();
        let (sharp, _) = blurred(&mut rig, origin, &[near], Draw::Input).unwrap();
        assert!(want != sharp, "nothing is blurred");
        let beyond = [2 * MAX_INSTANCE_OFFSET, i32::MAX, i32::MIN];
        let beyond = beyond.map(|v| [v, 0]);
        let (mut kept, mut left_out) = (0, 0);
        for at in far_offsets().chain(beyond) {
            let what = format!("origin {origin:?}, a shape at {at:?}");
            let content = [near, shape(raster, at, BLUE, 0)];
            let got = blurred(&mut rig, origin, &content, Draw::Effect);
            let (got, items) = got.unwrap_or_else(|e| panic!("{what}: {e}"));
            assert!(got == want, "{what}");
            match items - alone {
                0 => left_out += 1,
                _ => kept += 1,
            }
            let got = blurred(&mut rig, origin, &content, Draw::Input);
            let (got, _) = got.unwrap_or_else(|e| panic!("{what}, falling back: {e}"));
            assert!(got == sharp, "{what}, falling back");
        }
        is_met(kept, left_out);
    }
    rig.release(raster);
}

/// A panel over a surface with a far shape, or with a group whose clip is
/// far off, has the pixels it has without.
///
/// Catches: as above, for a raster and for a group's clip; a group that is
/// shown without its clip.
#[test]
fn far_shapes_beneath_a_panel() {
    let mut rig = cpu();
    let raster = rig.raster(&slab([0.0, 0.0, 60.0, 40.0]));
    for origin in PANEL_ORIGINS {
        let mut near = Frame::new(SURFACE, PAPER);
        let at = [origin[0] + 20, origin[1] + 15];
        near.instances.push(shape(raster, at, RED, 0));
        let (want, alone) = frosted(&mut rig, origin, &near).unwrap();
        assert!(want != pixels(&mut rig, &near), "nothing is blurred");
        for in_group in [false, true] {
            let (mut kept, mut left_out) = (0, 0);
            for far in far_offsets() {
                let what = format!("origin {origin:?}, {far:?}, a group's clip: {in_group}");
                let mut frame = near.clone();
                if in_group {
                    let [dx, dy] = far;
                    frame.groups.push(Group {
                        parent: 0,
                        opacity: 255,
                        clip: Some(GroupClip { raster, dx, dy }),
                    });
                    frame.instances.push(shape(raster, at, BLUE, 1));
                } else {
                    frame.instances.push(shape(raster, far, BLUE, 0));
                }
                let got = frosted(&mut rig, origin, &frame);
                let (got, items) = got.unwrap_or_else(|e| panic!("{what}: {e}"));
                assert!(got == want, "{what}");
                match items - alone {
                    0 => left_out += 1,
                    _ => kept += 1,
                }
            }
            is_met(kept, left_out);
        }
    }
    rig.release(raster);
}

/// A shape whose raster is drawn 30,000 pixels from its own origin, nearly
/// as far as one may be, and reaches into the input from beyond the surface
/// is drawn: the pixels are those with the same box drawn at its origin, and
/// not those without it. Further out than the reach it is as if it were not
/// there.
///
/// Catches: a shape left out by its offset at a limit that is too low.
#[test]
fn shapes_that_reach_in_are_drawn() {
    let mut rig = cpu();
    let side = 30_000;
    let there = f64::from(side);
    let near = rig.raster(&slab([0.0, 0.0, 60.0, 40.0]));
    let far = [
        (
            rig.raster(&slab([there, 0.0, there + 60.0, 40.0])),
            [-side, 0],
        ),
        (
            rig.raster(&slab([0.0, -there, 60.0, 40.0 - there])),
            [0, side],
        ),
    ];
    // Two pixels right of the surface or below it, and out of reach.
    for (x, y, is_seen) in [(162, 30, true), (40, 122, true), (460, 420, false)] {
        let at_origin = shape(near, [x, y], BLUE, 0);
        let (want, _) = blurred(&mut rig, [0, 0], &[at_origin], Draw::Effect).unwrap();
        let (without, _) = blurred(&mut rig, [0, 0], &[], Draw::Effect).unwrap();
        assert_eq!(want != without, is_seen, "at ({x}, {y})");
        for (raster, [dx, dy]) in far {
            let shape = shape(raster, [x + dx, y + dy], BLUE, 0);
            let (got, _) = blurred(&mut rig, [0, 0], &[shape], Draw::Effect).unwrap();
            assert!(got == want, "at ({x}, {y}) by ({dx}, {dy})");
        }

        let beneath = |shape: Option<Instance>| {
            let mut frame = Frame::new(SURFACE, PAPER);
            frame.instances.extend(shape);
            frame
        };
        // The panel's right and lower edges are the surface's.
        let corner = [100, 70];
        let (want, _) = frosted(&mut rig, corner, &beneath(Some(at_origin))).unwrap();
        let (without, _) = frosted(&mut rig, corner, &beneath(None)).unwrap();
        assert_eq!(want != without, is_seen, "a panel, at ({x}, {y})");
        for (raster, [dx, dy]) in far {
            let shape = shape(raster, [x + dx, y + dy], BLUE, 0);
            let (got, _) = frosted(&mut rig, corner, &beneath(Some(shape))).unwrap();
            assert!(got == want, "a panel, at ({x}, {y}) by ({dx}, {dy})");
        }
    }
    rig.release(near);
    far.into_iter().for_each(|(raster, _)| rig.release(raster));
}
