// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What effects cost (design/035, step c2) on `cpu`: the charge of a node,
//! what a frame made of it, and what is refused for its size. The times are
//! in `gpu_costs.rs`.

mod cost_scene;

use cost_scene::{BLUR, BLURS, PANEL, PANELS, Scene, blur_node, panel_node};
use shapeland_effects::{Amount, Entry, Limits, NodeId, NodeWork, Reason, SessionId};
use spinext_core::{RasterId, Rect, SurfaceSize};
use spinext_cpu::CpuRenderer;
use spinext_effects::{Backdrops, Blurs, CpuPasses, Passes};

/// The two nodes and their sessions.
const NODES: [(NodeId, SessionId); 2] = [(BLUR, BLURS), (PANEL, PANELS)];

/// With nothing kept a frame makes what is charged: the area and the passes
/// exactly, and images that hold a little more. With all kept it makes
/// nothing and still tells of both nodes, whose charge is the same. Each is
/// told with its own session, and the passes are those the passes count.
///
/// Catches: work that is the charge again on a hit; a hit left out of the
/// list; the render, or a direction of the blur, not counted; the images'
/// bytes counted whenever they are held; a node named with another's session;
/// a charge that depends on what is kept.
#[test]
fn work_is_the_charge_and_then_nothing() {
    let (mut r, mut passes) = (CpuRenderer::new(), CpuPasses::new());
    let on = &mut passes.on(&mut r);
    let mut scene = Scene::new(on);
    let first = scene.step(on);
    let (mut all, mut area) = (0, 0);
    for (node, session) in NODES {
        let (charge, work) = (first.charge(node), first.work(node));
        let want = NodeWork {
            node,
            session,
            area: charge.area,
            passes: charge.passes,
            bytes: scene.held(node),
        };
        assert_eq!(work, want);
        assert!(work.area > 0 && work.bytes >= charge.images, "{work:?}");
        assert!(work.bytes < 2 * charge.images, "{work:?}");
        all += work.passes;
        area += work.area;
    }
    assert_eq!(first.log.passes(), all, "{:?}", first.log);
    assert!(256 * first.log.fragment_tiles >= area, "{:?}", first.log);

    let second = scene.step(on);
    assert_eq!(second.log.passes(), 0);
    assert_eq!(second.decisions, first.decisions, "from the scene alone");
    for (node, session) in NODES {
        let nothing = NodeWork {
            node,
            session,
            area: 0,
            passes: 0,
            bytes: 0,
        };
        assert_eq!(second.work(node), nothing);
    }
    scene.close(on);
}

/// An edit in the blur's content makes a part of both nodes anew, by all
/// their passes, in the images that are there. A clip that cuts the blur
/// makes smaller images and copies into them, which is bytes and no pass.
///
/// Catches: the whole area told for a part; an image counted that stays; one
/// created and not counted; a copy counted as a pass.
#[test]
fn a_part_is_told_as_a_part() {
    let (mut r, mut passes) = (CpuRenderer::new(), CpuPasses::new());
    let on = &mut passes.on(&mut r);
    let mut scene = Scene::new(on);
    scene.step(on);
    // Its right end, which the panel's reach takes in.
    scene.blur.damage = vec![Rect::new(50, 30, 54, 34)];
    let edited = scene.step(on);
    assert_eq!(edited.work(BLUR).area, 16);
    let mut all = 0;
    for (node, _) in NODES {
        let (charge, work) = (edited.charge(node), edited.work(node));
        assert!(work.area > 0 && work.area < charge.area, "{work:?}");
        assert_eq!((work.passes, work.bytes), (charge.passes, 0), "{node:?}");
        all += work.passes;
    }
    assert_eq!(edited.log.passes(), all);

    let before = scene.held(BLUR);
    scene.blur.clip = Rect::new(64, 0, 160, 120);
    let cut = scene.step(on);
    let work = cut.work(BLUR);
    assert_eq!((work.area, work.passes), (0, 0));
    assert_eq!(work.bytes, scene.held(BLUR));
    assert!(work.bytes > 0 && work.bytes < before, "{work:?}, {before}");
    assert!(cut.log.copies > 0, "{:?}", cut.log);
    assert_eq!(cut.log.passes(), cut.work(PANEL).passes);
    scene.close(on);
}

/// Over a limit of the caller's nothing is made, and what is not drawn is in
/// the list with its charge and not in the work.
///
/// Catches: a fallback told as drawn from what is kept; a refusal without
/// its figures.
#[test]
fn a_fallback_makes_nothing_and_is_listed() {
    let (mut r, mut passes) = (CpuRenderer::new(), CpuPasses::new());
    let on = &mut passes.on(&mut r);
    let mut scene = Scene::new(on);
    let drawn = scene.step(on);
    scene.limits.area = Some(0);
    let refused = scene.step(on);
    assert!(refused.work.is_empty(), "{:?}", refused.work);
    assert_eq!(refused.log.passes(), 0);
    assert_eq!(refused.decisions.charges, drawn.decisions.charges);
    let refusals = &refused.decisions.refusals;
    assert_eq!(refusals.len(), 2, "{refusals:?}");
    for refusal in refusals {
        assert_eq!(refusal.reason, Reason::Limit(Amount::Area));
        let short = refusal.short.expect("by how much");
        let charge = refused.charge(refusal.node);
        assert_eq!((short.needed, short.left), (charge.area, 0));
    }
    scene.close(on);
}

/// Whether an entry is honoured, and whether it is within size.
fn told(entries: &[Entry]) -> [bool; 2] {
    match entries {
        [Entry::Effect(effect)] => [effect.honoured, effect.within_size],
        _ => panic!("one effect: {entries:?}"),
    }
}

/// A sigma out of the passes' reach, and an image wider than a renderer
/// holds, are told as the size's fault and not the transform's, of a blur
/// and of a panel.
///
/// Catches: `Transform` given for either; the image's size not looked at.
#[test]
fn what_cannot_be_made_is_told_as_size() {
    let raster = RasterId(0);
    for (width, sigma, is_within) in [
        (8000, 2.0, true),
        (9000, 2.0, false),
        (160, 2.0, true),
        (160, 1e12, false),
    ] {
        let size = SurfaceSize::new(width, 40);
        let wide = Rect::new(0, 0, width as i32, 40);
        let what = format!("{width} wide, sigma {sigma}");
        let mut blur = blur_node(raster);
        (blur.origin, blur.bounds, blur.clip) = ([0, 0], wide, wide);
        blur.sigma = [sigma; 2];
        let entries = Blurs::new(size, Limits::DEFAULT).entries(&blur);
        assert_eq!(told(&entries), [true, is_within], "a blur, {what}");

        let mut panel = panel_node(raster);
        (panel.origin, panel.sigma) = ([0, 0], sigma);
        panel.region.as_mut().unwrap().bounds = wide;
        panel.clip = wide;
        let entry = Backdrops::new(size, Limits::DEFAULT).entry(&panel);
        let entry = entry.unwrap().expect("it is seen");
        assert_eq!(told(&[entry]), [true, is_within], "a panel, {what}");
    }
}
