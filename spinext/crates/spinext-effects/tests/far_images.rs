// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What `far_shapes.rs` leaves open, by a second reader, on `cpu`: an image
//! that reaches a panel's input from an origin past the renderer's limit (R7,
//! R50), whose source is cut there and which must not show it; and a far
//! shape that comes back over an input that is kept.

mod common;

use common::desk::{ALL, PAPER};
use common::{Rig, cpu, slab};
use shapeland_effects::{Decisions, Draw, Limits, NodeId, Verdict};
use spinext_core::limits::{MAX_INSTANCE_OFFSET, MAX_PAINT_ORIGIN};
use spinext_core::{
    Color, Frame, GroupClip, ImageKind, Instance, Paint, RasterId, Rect, SurfaceSize, Target,
    TexelRect, TileSize,
};
use spinext_effects::{BackdropNode, BackdropRegion, Backdrops, Beneath, BlurNode, Blurs, Content};

const SURFACE: SurfaceSize = SurfaceSize::new(160, 120);
const NODE: NodeId = NodeId(1);

/// The panel's corner. Its input begins 15 pixels, the reach of sigma 5, or
/// a little more before it, so it lies right of and below the surface's
/// corner: what is far to the left is further off in the input.
const PANEL: [i32; 2] = [96, 64];

fn drawn() -> Decisions {
    Decisions {
        nodes: vec![(NODE, Verdict::Drawn)],
        ..Decisions::default()
    }
}

fn instance(raster: RasterId, [dx, dy]: [i32; 2]) -> Instance {
    Instance {
        raster,
        dx,
        dy,
        color: Color::new(200, 40, 30, 255),
        opacity: 255,
        clip: ALL,
        group: 0,
    }
}

fn pixels(rig: &mut Rig, frame: &Frame) -> Vec<u8> {
    let mut target = Target::new(SURFACE);
    rig.render(frame, TileSize::T16, &mut target);
    target.into_bytes()
}

/// What a frame shows, and where it may differ from the one before.
type Shown = (Vec<u8>, Vec<Rect>);

/// Shows a shape at a place, with the damage since the frame before.
type Show<'a> = &'a mut dyn FnMut(&mut Rig, [i32; 2], &[Rect]) -> Shown;

/// `beneath` with a panel of 60 × 50, whose shape is `clip`, that blurs it by
/// sigma 5 with what `panels` keeps.
fn frosted(
    rig: &mut Rig,
    panels: &mut Backdrops,
    clip: RasterId,
    beneath: &Frame,
    damage: &[Rect],
) -> Shown {
    let [x, y] = PANEL;
    let node = BackdropNode {
        node: NODE,
        sigma: 5.0,
        scale: 1.0,
        origin: PANEL,
        fraction: [0.0; 2],
        opacity: 255,
        region: Some(BackdropRegion {
            path: (1, 0),
            clip: GroupClip {
                raster: clip,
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
        damage,
    };
    let mut changed = panels.start(&[NODE]);
    let shown = rig
        .with(|on| panels.frame(on, &node, &of, &drawn()))
        .unwrap();
    assert_eq!(shown.draw, Draw::Effect);
    changed.extend(damage.iter().chain(&shown.damage));
    let mut frame = beneath.clone();
    shown.push(&mut frame, 0).expect("the panel is seen");
    let pixels = pixels(rig, &frame);
    rig.with(|on| panels.finish(on, u64::MAX)).unwrap();
    (pixels, changed)
}

/// [`frosted`] with nothing kept.
fn frosted_anew(rig: &mut Rig, clip: RasterId, beneath: &Frame) -> Vec<u8> {
    let mut panels = Backdrops::new(SURFACE, Limits::DEFAULT);
    let (pixels, _) = frosted(rig, &mut panels, clip, beneath, &[]);
    rig.with(|on| panels.close(on)).unwrap();
    pixels
}

/// An image enlarged by 256, 4100 texels along one axis, covers the surface
/// from an origin at the limit or up to 112 pixels within it. In the panel's
/// input, whose corner is at least 64 pixels on, the first of these origins
/// are past the limit and the last are not. The other picture has the same
/// image with its first 4090 texels taken off here, by hand: six more than
/// are before the surface stay, so that what the surface shows is the same
/// by R50, which is checked, and its origin is near zero. Under a panel the
/// two are the same as well, along either axis, opaque or not.
///
/// The first pixel of the input is in the first half of its texel for the
/// first of the origins, and so reads the texel before it too.
///
/// Catches: an image left out for its origin, or refused; a source cut by a
/// texel too many or an origin moved by another number; one axis cut by the
/// other's number; `opaque` lost.
#[test]
fn a_panel_over_an_image_from_afar() {
    const LONG: u32 = 4100;
    const CUT: u32 = 4090;
    let mut rig = cpu();
    let clip = rig.raster(&slab([0.0, 0.0, 60.0, 50.0]));
    let cover = rig.raster(&slab([-64.0, -64.0, 256.0, 256.0]));
    for is_wide in [true, false] {
        let along = |long: u32, short: u32| {
            if is_wide {
                [long, short]
            } else {
                [short, long]
            }
        };
        let size = along(LONG, 4);
        let image = rig.image(size, ImageKind::Color);
        // No texel is like one beside it, and none is all opaque. Each colour
        // is at most its alpha.
        let texel = |i: u32| [i * 37 % 119, i * 101 % 113, 60, 120 + i * 53 % 127];
        let texels = (0..size[0] * size[1]).flat_map(texel);
        let texels: Vec<u8> = texels.map(|v| v as u8).collect();
        let [width, height] = size;
        let all = TexelRect::new(0, 0, width, height);
        rig.with(|on| on.renderer().write_image(image, all, &texels))
            .unwrap();

        for opaque in [false, true] {
            // The picture with `cut` texels taken off along the image.
            let picture = |within: i32, cut: u32| {
                let [u0, v0] = along(cut, 0);
                let origin = -MAX_PAINT_ORIGIN + within + 256 * cut as i32;
                let [ax, ay] = if is_wide { [origin, 0] } else { [0, origin] };
                let mut frame = Frame::new(SURFACE, PAPER);
                frame.instances.push(instance(cover, [0, 0]));
                frame.paints.push(Paint {
                    instance: 0,
                    image,
                    source: TexelRect::new(u0, v0, width, height),
                    ax,
                    ay,
                    m: 8,
                    opaque,
                });
                frame
            };
            for within in (0..=112).step_by(16).flat_map(|v| [v, v + 1]) {
                let what = format!("wide: {is_wide}, opaque: {opaque}, {within} within");
                let (far, by_hand) = (picture(within, 0), picture(within, CUT));
                let bare = pixels(&mut rig, &far);
                assert!(bare == pixels(&mut rig, &by_hand), "{what}: the pictures");
                let want = frosted_anew(&mut rig, clip, &by_hand);
                assert!(want != bare, "{what}: nothing is blurred");
                assert!(frosted_anew(&mut rig, clip, &far) == want, "{what}");
            }
        }
        rig.release_image(image);
    }
    rig.release(clip);
    rig.release(cover);
}

/// Shows a shape of 60 × 40 near, far off to the left, near again, far above,
/// near in another place, far off on both axes, and a pixel from there, each
/// frame with the damage of the shape's box before and now: `show` with what
/// is kept, `anew` with nothing. `near` is where it is seen.
///
/// Every frame is as made anew and differs from the one before only in its
/// damage. A shape that is far off is as none, and a move among such places
/// makes nothing.
fn comes_and_goes(
    rig: &mut Rig,
    near: [i32; 2],
    show: Show<'_>,
    anew: &mut dyn FnMut(&mut Rig, [i32; 2]) -> Vec<u8>,
) {
    let [x, y] = near;
    let far = -MAX_INSTANCE_OFFSET;
    let places = [
        (near, true),
        ([far, y], false),
        (near, true),
        ([x, far], false),
        ([x + 7, y - 5], true),
        ([far, far], false),
        ([far + 1, far], false),
    ];
    let none = anew(rig, [far, far]);
    let mut before: Option<([i32; 2], Vec<u8>)> = None;
    for (step, (at, is_near)) in places.into_iter().enumerate() {
        let area = |[x, y]: [i32; 2]| Rect::new(x, y, x + 60, y + 40);
        let damage = before.as_ref().map(|(was, _)| [area(*was), area(at)]);
        let renders = rig.watch.renders;
        let (got, changed) = show(rig, at, damage.as_ref().map_or(&[] as &[Rect], |d| &d[..]));
        let has_rendered = rig.watch.renders > renders;
        assert!(got == anew(rig, at), "step {step}, at {at:?}: kept");
        assert_eq!(got != none, is_near, "step {step}, at {at:?}: is it seen");
        if step == places.len() - 1 {
            assert!(!has_rendered, "a move out of reach renders");
        }
        if let Some((_, was)) = &before {
            let width = SURFACE.width as usize;
            let differs = (0..got.len() / 4).filter(|i| got[4 * i..][..4] != was[4 * i..][..4]);
            for i in differs {
                let (px, py) = ((i % width) as i32, (i / width) as i32);
                let is_told = changed.iter().any(|r| r.contains(px, py));
                assert!(is_told, "step {step}, at {at:?}: pixel ({px}, {py})");
            }
        }
        before = Some((at, got));
    }
}

/// A shape that leaves a panel's input for a place past the limit and comes
/// back, by the caller's damage, over an input that is held.
///
/// Catches: a held input that keeps the shape once it is left out, or that
/// lacks it once it is back; damage that is cut off with the shape.
#[test]
fn a_far_shape_comes_back_beneath_a_kept_panel() {
    let mut rig = cpu();
    let shape = rig.raster(&slab([0.0, 0.0, 60.0, 40.0]));
    let clip = rig.raster(&slab([0.0, 0.0, 60.0, 50.0]));
    let beneath = |at| {
        let mut frame = Frame::new(SURFACE, PAPER);
        frame.instances.push(instance(shape, at));
        frame
    };
    let mut panels = Backdrops::new(SURFACE, Limits::DEFAULT);
    comes_and_goes(
        &mut rig,
        [PANEL[0] + 20, PANEL[1] + 15],
        &mut |rig, at, damage| frosted(rig, &mut panels, clip, &beneath(at), damage),
        &mut |rig, at| frosted_anew(rig, clip, &beneath(at)),
    );
    rig.with(|on| panels.close(on)).unwrap();
    rig.release(clip);
    rig.release(shape);
}

/// The same for a shape in a `Blur`, whose offsets count from the node's
/// origin, left of and above the surface: a list scrolled by so much.
///
/// Catches: as above, for the content of a blur.
#[test]
fn a_far_shape_comes_back_in_a_kept_blur() {
    const ORIGIN: [i32; 2] = [-304, -208];
    let mut rig = cpu();
    let shape = rig.raster(&slab([0.0, 0.0, 60.0, 40.0]));
    let blurred = |rig: &mut Rig, blurs: &mut Blurs, at, damage: &[Rect]| {
        let node = BlurNode {
            node: NODE,
            sigma: [8.0; 2],
            scale: 1.0,
            origin: ORIGIN,
            fraction: [0.0; 2],
            opacity: 255,
            clip: ALL,
            visible: true,
            bounds: ALL,
            content: vec![Content::Instance(instance(shape, at))],
            damage: damage.to_vec(),
        };
        let shown = rig
            .with(|on| blurs.frame(on, &[node], &drawn(), u64::MAX))
            .unwrap();
        assert_eq!(shown.drawn, [(NODE, Draw::Effect)]);
        let mut frame = Frame::new(SURFACE, PAPER);
        shown.push(0, &mut frame);
        (pixels(rig, &frame), shown.damage)
    };
    let mut kept = Blurs::new(SURFACE, Limits::DEFAULT);
    comes_and_goes(
        &mut rig,
        [30 - ORIGIN[0], 20 - ORIGIN[1]],
        &mut |rig, at, damage| blurred(rig, &mut kept, at, damage),
        &mut |rig, at| {
            let mut blurs = Blurs::new(SURFACE, Limits::DEFAULT);
            let (pixels, _) = blurred(rig, &mut blurs, at, &[]);
            rig.with(|on| blurs.close(on)).unwrap();
            pixels
        },
    );
    rig.with(|on| kept.close(on)).unwrap();
    rig.release(shape);
}
