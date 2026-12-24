// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The tests of `BackdropBlur` (design/022, sections 1, 4, 5 and 6), for any
//! renderer: `backdrop.rs` runs them on `cpu` and `simd`, `gpu_backdrop.rs`
//! on `metal`. "Beneath" is always what the desk hands in ([`super`]).

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use shapeland_damage::PixelRect;
use shapeland_effects::{
    Amount, Decisions, Draw, Kernel, Level, Limits, NodeId, Reason, TexelRect as Texels, Verdict,
    working_level,
};
use spinext_core::{
    Color, Frame, Group, GroupClip, ImageKind, Instance, Paint, RasterId, Rect, Renderer,
    SurfaceSize, Target, TexelRect, TileSize,
};
use spinext_cpu::CpuRenderer;
use spinext_effects::{BackdropNode, BackdropRegion, Backdrops, Beneath, BlurJob, PassLog};
use spinext_testkit::rng::Rng;

use super::{Glass, GlassDesk, Item, Levels, Mark, SESSION, Shape, Soft, glass, mark};
use crate::common::desk::{ALL, PAPER, roomy};
use crate::common::reference::{PICTURE, Picture, gaussian};
use crate::common::{Make, Rig, moved, slab};

const STAGE: SurfaceSize = SurfaceSize::new(220, 160);

fn item(id: u64, at: [i32; 2], size: [u32; 2], color: Color) -> Item {
    Item::Mark(Mark {
        id,
        at,
        size,
        color,
    })
}

/// Marks 1 to 4 under panel 5, which is at (70, 50) with 90 by 60 pixels,
/// and mark 6 in front of it. Mark 1 is behind all of the panel, 2 and 3
/// overlap each other behind it, and 4 is out of its reach at every sigma up
/// to 8.
fn scene(sigma: f64) -> Vec<Item> {
    vec![
        item(1, [40, 30], [150, 100], Color::new(30, 60, 180, 255)),
        item(2, [80, 60], [40, 8], Color::new(250, 240, 230, 255)),
        item(3, [100, 56], [12, 40], Color::new(200, 20, 10, 220)),
        item(4, [2, 140], [20, 12], Color::new(0, 120, 30, 255)),
        Item::Glass(Glass::new(5, [70, 50], [90, 60], sigma)),
        item(6, [140, 90], [40, 30], Color::new(90, 0, 90, 130)),
    ]
}

/// Fragment renders, halvings and blurs one way.
fn passes(log: &PassLog) -> (u64, u64, u64) {
    (log.fragment_renders, log.halvings, log.blurs)
}

/// Nothing was made.
fn is_hit(log: &PassLog, what: &str) {
    let nothing = PassLog {
        scratch_bytes: log.scratch_bytes,
        ..PassLog::default()
    };
    assert_eq!(*log, nothing, "{what}: all is kept");
}

// ---- What is beneath ----

/// What lies in front of the panel, what is in it and what is under its
/// backdrop root is no part of what it reads: an edit, a move and a new item
/// there make nothing. What lies between its root and it is.
///
/// Catches: the whole scene read, or the frame as it was drawn last; the
/// panel's own content blurred behind it or counted as damage beneath; the
/// root left out of what decides which items are read.
pub fn what_is_beneath(make: Make) {
    let mut desk = GlassDesk::new(make(), STAGE);
    let mut items = scene(5.0);
    // Its root's first item is mark 2.
    glass(&mut items, 5).from = 1;
    let made = desk.show(&items, "first").log;
    assert_eq!(passes(&made), (1, 1, 2));

    mark(&mut items, 6).color = Color::new(0, 200, 200, 200);
    is_hit(&desk.show(&items, "front").log, "an edit in front");
    mark(&mut items, 6).at = [90, 60];
    is_hit(&desk.show(&items, "front").log, "a move in front");
    items.push(item(7, [75, 55], [30, 30], Color::new(9, 9, 9, 99)));
    is_hit(&desk.show(&items, "front").log, "a new item in front");

    let content = &mut glass(&mut items, 5).content;
    content[1].color = Color::new(255, 255, 255, 255);
    content[1].at = [30, 40];
    is_hit(&desk.show(&items, "content").log, "its own content");
    glass(&mut items, 5).content.pop();
    is_hit(&desk.show(&items, "content").log, "less content");

    mark(&mut items, 1).color = Color::new(180, 60, 30, 255);
    is_hit(&desk.show(&items, "root").log, "an edit under its root");

    mark(&mut items, 2).color = Color::new(0, 0, 0, 255);
    let log = desk.show(&items, "beneath").log;
    assert_eq!(log.fragment_renders, 1, "an edit beneath");
    desk.close();
}

/// A panel over a panel reads the lower one's blurred backdrop and its
/// content; a panel over a `Blur` reads the blurred output. Whatever changes
/// the lower one is damage beneath the upper one, with the lower one's growth
/// in it, and a change of the upper one is none beneath the lower.
///
/// Catches: panels computed before what lies under them; a lower panel's
/// damage that is not passed on, or passed on before it grew; an effect
/// beneath read as if it had none.
pub fn one_over_another(make: Make) {
    let mut desk = GlassDesk::new(make(), STAGE);
    let soft = Soft {
        mark: Mark {
            id: 8,
            at: [60, 40],
            size: [30, 30],
            color: Color::new(10, 200, 90, 255),
        },
        sigma: 6.0,
    };
    let mut items = scene(5.0);
    items.insert(3, Item::Soft(soft));
    items.push(Item::Glass(Glass::new(9, [120, 80], [70, 60], 4.0)));
    let made = desk.show(&items, "first").log;
    assert_eq!(made.fragment_renders, 3, "the blur's and each panel's");

    // Far from the upper panel, but for the lower one's growth.
    mark(&mut items, 2).color = Color::new(1, 2, 3, 255);
    desk.show(&items, "beneath both");
    glass(&mut items, 5).content[1].at = [70, 45];
    let log = desk.show(&items, "the lower one's content").log;
    assert_eq!(log.fragment_renders, 1, "beneath the upper one alone");
    glass(&mut items, 9).sigma = 3.0;
    let log = desk.show(&items, "the upper one's sigma").log;
    assert_eq!(passes(&log), (0, 0, 2), "the upper one alone");
    glass(&mut items, 5).opacity = 130;
    let log = desk.show(&items, "the lower one's opacity").log;
    assert_eq!(log.fragment_renders, 1, "beneath the upper one");
    if let Item::Soft(soft) = &mut items[3] {
        soft.mark.color = Color::new(200, 10, 90, 255);
    }
    desk.show(&items, "the blur beneath");
    glass(&mut items, 5).visible = false;
    desk.show(&items, "the lower one hidden");
    glass(&mut items, 5).visible = true;
    desk.show(&items, "the lower one back");
    items.retain(|item| item.id() != 5);
    desk.show(&items, "the lower one gone");
    items.retain(|item| item.id() != 9);
    desk.show(&items, "both gone");
    assert_eq!(
        desk.kept.glasses.bytes(),
        0,
        "a node not given is forgotten"
    );
    desk.close();
}

/// A node without a clip is an error, from every call that takes it, before
/// anything is done; the panel is right in the frame after.
///
/// Catches: the node's bounds or the surface taken for the region; a pass
/// run, or damage lost, before the error.
pub fn no_clip_is_an_error(make: Make) {
    let mut desk = GlassDesk::new(make(), STAGE);
    let mut items = scene(5.0);
    desk.show(&items, "first");
    let Item::Glass(panel) = items[4].clone() else {
        panic!("the panel");
    };
    let bare = BackdropNode {
        region: None,
        ..desk.table.node(&panel)
    };
    let glasses = &mut desk.kept.glasses;
    assert!(glasses.entry(&bare).is_err());
    assert!(glasses.second_render(&bare).is_err());
    let start = desk.rig.log();
    let under = Frame::new(STAGE, PAPER);
    let beneath = Beneath {
        root: NodeId(1000),
        root_has_effect: false,
        grant: 0,
        items: &[],
        frame: &under,
        damage: &[],
    };
    let decisions = verdict(5, Verdict::Drawn);
    let failed = desk.rig.with(|on| {
        glasses.start(&[bare.node]);
        glasses.frame(on, &bare, &beneath, &decisions).is_err()
    });
    assert!(failed);
    is_hit(&desk.rig.log().since(&start), "an error");
    mark(&mut items, 2).color = Color::new(1, 2, 3, 255);
    desk.show(&items, "after the error");
    desk.close();
}

/// A panel whose backdrop root is a node with an effect is refused, with one
/// and the same error whatever that effect does: drawn, its sigma too small
/// to blur, hidden, and as sigma goes up and down between frames; and also
/// when the panel itself is hidden or has such a sigma. Nothing is made for
/// it. The same panel is served where its root has no effect, before and
/// after a refusal.
///
/// The root is a real `Blur`, taken through each frame first. That it has an
/// effect is handed in from the scene, as all of what is beneath is.
///
/// Catches: a refusal that depends on whether an effect is drawn, so that an
/// animated sigma turns a picture into an error and back; every root but the
/// surface's refused; a panel that stays refused.
pub fn a_root_with_an_effect_is_refused(make: Make) {
    let mut desk = GlassDesk::new(make(), STAGE);
    let root = |sigma| Soft {
        mark: Mark {
            id: 1000,
            at: [60, 40],
            size: [120, 90],
            color: Color::new(10, 200, 90, 255),
        },
        sigma,
    };
    let inside = Mark {
        id: 2,
        at: [80, 60],
        size: [40, 8],
        color: Color::new(250, 240, 230, 255),
    };
    let panel = Glass::new(5, [70, 50], [90, 60], 5.0);
    desk.make(&[
        Item::Soft(root(6.0)),
        Item::Mark(inside),
        Item::Glass(panel.clone()),
    ]);
    let node = desk.table.node(&panel);
    let small = BackdropNode {
        sigma: 0.1,
        ..node.clone()
    };
    let hidden = BackdropNode {
        visible: false,
        ..node.clone()
    };

    let mut frame = Frame::new(STAGE, Color::TRANSPARENT);
    let mark = desk.table.instance(&inside, [0, 0], 0, inside.area());
    frame.instances.push(mark);
    let items = [(NodeId(2), inside.area())];
    let plain = Beneath {
        root: NodeId(1000),
        root_has_effect: false,
        grant: 0,
        items: &items,
        frame: &frame,
        damage: &[],
    };
    let within_effect = Beneath {
        root_has_effect: true,
        ..plain
    };
    let decisions = Decisions {
        nodes: vec![(NodeId(1000), Verdict::Drawn), (NodeId(5), Verdict::Drawn)],
        ..Decisions::default()
    };

    let mut errors = BTreeSet::new();
    for (sigma, visible, drawn) in [
        (6.0, true, Draw::Effect),
        (0.1, true, Draw::Input),
        (6.0, true, Draw::Effect),
        (6.0, false, Draw::Nothing),
        (0.1, false, Draw::Nothing),
        (9.0, true, Draw::Effect),
        (0.1, true, Draw::Input),
    ] {
        let what = format!("the root's sigma {sigma}, visible {visible}");
        let mut blur = desk.table.soft(&root(sigma), None);
        blur.visible = visible;
        let blurs = &mut desk.kept.blurs;
        let shown = desk
            .rig
            .with(|on| blurs.frame(on, &[blur], &decisions, u64::MAX));
        assert_eq!(shown.unwrap().drawn, [(NodeId(1000), drawn)], "{what}");
        for panel in [&node, &small, &hidden] {
            let start = desk.rig.log();
            let glasses = &mut desk.kept.glasses;
            let refused = desk.rig.with(|on| {
                glasses.start(&[panel.node]);
                glasses.frame(on, panel, &within_effect, &decisions)
            });
            errors.insert(refused.expect_err(&what));
            is_hit(&desk.rig.log().since(&start), &what);
        }
    }
    assert_eq!(errors.len(), 1, "one error for all: {errors:?}");
    assert_eq!(desk.kept.glasses.bytes(), 0, "nothing is held");

    for beneath in [&plain, &within_effect, &plain] {
        let glasses = &mut desk.kept.glasses;
        let shown = desk.rig.with(|on| {
            glasses.start(&[node.node]);
            let shown = glasses.frame(on, &node, beneath, &decisions)?;
            glasses.finish(on, u64::MAX)?;
            Ok::<_, String>(shown.draw)
        });
        if beneath.root_has_effect {
            errors.insert(shown.expect_err("its root has an effect now"));
        } else {
            assert_eq!(shown, Ok(Draw::Effect), "a root without an effect");
        }
    }
    assert_eq!(errors.len(), 1, "still the same: {errors:?}");
    desk.close();
}

fn verdict(node: u64, verdict: Verdict) -> Decisions {
    Decisions {
        nodes: vec![(NodeId(node), verdict)],
        ..Decisions::default()
    }
}

// ---- Pixels ----

/// A picture and where its first corner is.
struct Under<'a> {
    name: &'a str,
    picture: &'a Picture,
    at: [i32; 2],
}

/// The surface's pixels with one panel, a box over `region` with nothing in
/// it, over `under` and the paper.
fn seen(rig: &mut Rig, under: &Under<'_>, region: Rect, sigma: f64, size: SurfaceSize) -> Vec<u8> {
    let mut frame = Frame::new(size, PAPER);
    frame.instances = rig.with(|on| under.picture.instances(on.renderer(), under.at));
    let rasters: BTreeSet<RasterId> = frame.instances.iter().map(|i| i.raster).collect();
    let [w, h] = [region.x1 - region.x0, region.y1 - region.y0];
    let raster = rig.raster(&slab([0.0, 0.0, f64::from(w), f64::from(h)]));
    let node = BackdropNode {
        node: NodeId(1),
        sigma,
        scale: 1.0,
        origin: [region.x0, region.y0],
        fraction: [0.0; 2],
        opacity: 255,
        region: Some(BackdropRegion {
            path: (1, 1),
            clip: GroupClip {
                raster,
                dx: region.x0,
                dy: region.y0,
            },
            bounds: region,
        }),
        clip: ALL,
        visible: true,
    };
    let items = [(NodeId(2), moved(under.picture.bounds(), under.at))];
    let mut glasses = Backdrops::new(size, Limits::DEFAULT);
    let shown = rig.with(|on| {
        glasses.start(&[node.node]);
        let beneath = Beneath {
            root: NodeId(1000),
            root_has_effect: false,
            grant: 0,
            items: &items,
            frame: &frame,
            damage: &[],
        };
        let shown = glasses.frame(on, &node, &beneath, &verdict(1, Verdict::Drawn));
        glasses.finish(on, 0)?;
        shown
    });
    let shown = shown.unwrap();
    assert_eq!(shown.draw, Draw::Effect);
    assert!(shown.push(&mut frame, 0).is_some());
    let mut target = Target::new(size);
    rig.render(&frame, TileSize::T16, &mut target);
    rig.with(|on| glasses.close(on)).unwrap();
    rasters.into_iter().for_each(|id| rig.release(id));
    rig.release(raster);
    target.into_bytes()
}

/// The panel of [`seen`] against the f64 Gaussian of what is beneath,
/// rendered at full size over an area that the surface does not cut: the
/// largest difference of 255 within the region.
fn off(rig: &mut Rig, under: &Under<'_>, region: Rect, sigma: f64, size: SurfaceSize) -> f64 {
    let got = seen(rig, under, region, sigma, size);
    // Beyond 5 sigma lies under a millionth of the weight.
    let by = (5.0 * sigma).ceil() as i32 + 1;
    let area = Rect::new(
        region.x0 - by,
        region.y0 - by,
        region.x1 + by,
        region.y1 + by,
    );
    let whole = SurfaceSize::new((area.x1 - area.x0) as u32, (area.y1 - area.y0) as u32);
    let mut r = CpuRenderer::new();
    let mut frame = Frame::new(whole, PAPER);
    let at = [under.at[0] - area.x0, under.at[1] - area.y0];
    frame.instances = under.picture.instances(&mut r, at);
    let mut target = Target::new(whole);
    r.render(&frame, TileSize::T16, &mut target).unwrap();

    let step = (sigma / 4.0) as usize | 1;
    let columns: Vec<i32> = (region.x0..region.x1).step_by(step).collect();
    let rows: Vec<i32> = (region.y0..region.y1).step_by(step).collect();
    let want = gaussian(target.as_bytes(), area, [sigma; 2], &columns, &rows);
    let mut most = 0.0f64;
    for (j, y) in rows.iter().enumerate() {
        for (i, x) in columns.iter().enumerate() {
            let at = 4 * (*y as usize * size.width as usize + *x as usize);
            for c in 0..4 {
                let off = f64::from(got[at + c]) - want[j * columns.len() + i][c];
                most = most.max(off.abs());
            }
        }
    }
    eprintln!("{}, sigma {sigma}, {region:?}: {most:.2}", under.name);
    most
}

/// The rule of `Blur`: within 4 levels of 255 of the f64 Gaussian of what is
/// beneath at full size, at sigma 1 to 40, on text, thin strokes and a ramp
/// over an opaque surface; in the middle of it, and against its edges, with
/// content that goes on beyond them.
///
/// Choice: the surface's edge does not cut what is beneath. Section 6 says
/// "a target over the region grown by the reach" and `EffectFrame::regions`
/// cuts no input; `research/spinext-backdrop-limit.md` and step e8m cut it by
/// the surface. Cut, a panel at an edge would fade to nothing along it.
///
/// Catches: the second render cut at the region, so that what is within the
/// reach is missing; its place off by a texel; the surface's background left
/// out; a panel that is darker or thinner along the surface's edges.
pub fn against_the_gaussian(make: Make) {
    let pictures = [
        ("text", Picture::text(PICTURE)),
        ("strokes", Picture::strokes()),
        ("ramp", Picture::ramp()),
    ];
    let size = SurfaceSize::new(240, 170);
    let regions = [
        Rect::new(71, 43, 170, 121),
        Rect::new(0, 0, 90, 40),
        Rect::new(151, 97, 240, 170),
    ];
    let mut rig = make();
    let mut bad = Vec::new();
    for (name, picture) in &pictures {
        // It goes on beyond every edge of the surface but the right one.
        let under = Under {
            name,
            picture,
            at: [-21, -11],
        };
        for sigma in [1.0, 2.4, 4.99, 5.0, 8.0, 12.0, 20.0, 40.0] {
            for region in regions {
                let most = off(&mut rig, &under, region, sigma, size);
                if most > 4.0 {
                    bad.push(format!("{name}, sigma {sigma}, {region:?}: {most:.2}"));
                }
            }
        }
    }
    assert!(bad.is_empty(), "over 4 levels:\n{}", bad.join("\n"));
}

/// Text with a panel partly beyond the surface's first corner, so that
/// texels at negative places of the surface are read, at sigmas of m = 0 to
/// 4: the surface's bytes for each.
pub fn realistic(rig: &mut Rig, size: [u32; 2]) -> Vec<(f64, Vec<u8>)> {
    let picture = Picture::text(size);
    let under = Under {
        name: "text",
        picture: &picture,
        at: [-9, -5],
    };
    let [w, h] = size.map(|v| v as i32);
    let region = Rect::new(-30, -20, w / 2, 2 * h / 3);
    let surface = SurfaceSize::new(size[0], size[1]);
    let one = |sigma| (sigma, seen(rig, &under, region, sigma, surface));
    [1.0, 4.99, 8.0, 20.0, 45.0].map(one).to_vec()
}

/// `frame`'s instances from `at`, as a list of their own.
fn from_corner(instances: &[Instance], at: [i32; 2]) -> Vec<Instance> {
    let by = at.map(|v| -v);
    let one = |i: &Instance| Instance {
        dx: i.dx + by[0],
        dy: i.dy + by[1],
        clip: moved(i.clip, by),
        ..*i
    };
    instances.iter().map(one).collect()
}

/// Section 6's split by hand, byte for byte: a list of the items beneath is
/// rendered into a target over the region grown by the reach and blurred by
/// the passes alone, and a second list, the frame, has all items once and
/// the image at the panel's place. With clips square and cut, opacities full
/// and not, m = 0 to 3, over the surface's background, and with a root whose
/// list is over nothing.
///
/// Choice: over nothing the blurred image is see-through, and the panel shows
/// what is under its root sharp behind it.
///
/// Catches: the image outside the clip's group, or its opacity left out; the
/// clip's soft edge applied twice; the content under the image or outside the
/// group; the image drawn as opaque where it is not; items beneath drawn
/// again in the frame, or left out of it.
pub fn equals_two_lists(make: Make) {
    let mut desk = GlassDesk::new(make(), STAGE);
    let ways = [
        (2.0, Shape::Box, 255, 0),
        (4.9, Shape::Cut, 255, 0),
        (7.0, Shape::Cut, 160, 0),
        (13.0, Shape::Box, 90, 1),
        (23.0, Shape::Cut, 255, 2),
    ];
    for (sigma, shape, opacity, from) in ways {
        let what = format!("sigma {sigma}, {shape:?}, opacity {opacity}, from {from}");
        let mut items = scene(sigma);
        let panel = glass(&mut items, 5);
        (panel.shape, panel.opacity, panel.from) = (shape, opacity, from);
        let panel = panel.clone();
        let taken = desk.show(&items, &what);
        assert_eq!(taken.drawn()[&5], Draw::Effect);

        let marks = |of: Range<usize>| -> Vec<Instance> {
            let marks = items[of].iter().map(|item| match item {
                Item::Mark(mark) => desk.table.instance(mark, [0, 0], 0, ALL),
                _ => panic!("a mark"),
            });
            marks.collect()
        };
        let levels = Levels::of(&panel, STAGE);
        let size = |r: Rect| [(r.x1 - r.x0) as u32, (r.y1 - r.y0) as u32];
        let ([iw, ih], [ow, oh]) = (size(levels.input), size(levels.output));
        let corner = [levels.input.x0, levels.input.y0];
        let background = if from == 0 { PAPER } else { Color::TRANSPARENT };
        let mut first = Frame::new(SurfaceSize::new(iw, ih), background);
        first.instances = from_corner(&marks(from..4), corner);

        let mut second = Frame::new(STAGE, PAPER);
        second.instances = marks(0..4);
        second.groups.push(Group {
            parent: 0,
            opacity,
            clip: Some(desk.table.clip(&panel)),
        });
        let content = panel.content.iter();
        let content = content.map(|m| desk.table.instance(m, panel.origin, 1, ALL));
        let content: Vec<Instance> = content.collect();
        let front = marks(5..6);

        let rig = &mut desk.rig;
        let input = rig.image([iw, ih], ImageKind::Color);
        let output = rig.image([ow, oh], ImageKind::Color);
        rig.with(|on| on.render_fragment(&first, input)).unwrap();
        let texel = 1i32 << levels.level;
        let output_at = [levels.output.x0, levels.output.y0];
        let output_region = PixelRect::new(
            levels.output.x0,
            levels.output.y0,
            levels.output.x1,
            levels.output.y1,
        );
        let job = BlurJob {
            input,
            input_at: [0, 1].map(|i| (corner[i] - panel.origin[i]) / texel),
            output,
            output_at,
            kernel: Kernel {
                sigma: [sigma; 2],
                level: levels.level,
            },
            texels: vec![Texels(output_region)],
        };
        rig.with(|on| on.blur(&job)).unwrap();
        let [w, h] = [STAGE.width, STAGE.height].map(f64::from);
        let cover = rig.raster(&slab([0.0, 0.0, w, h]));
        second.paints.push(Paint {
            instance: second.instances.len() as u32,
            image: output,
            source: TexelRect::new(0, 0, ow, oh),
            ax: panel.origin[0] + texel * output_at[0],
            ay: panel.origin[1] + texel * output_at[1],
            m: levels.level as u8,
            opaque: false,
        });
        second.instances.push(Instance {
            raster: cover,
            dx: 0,
            dy: 0,
            color: Color::WHITE,
            opacity: 255,
            clip: panel.region(),
            group: 1,
        });
        second.instances.extend(content);
        second.instances.extend(front);
        let mut want = Target::new(STAGE);
        rig.render(&second, TileSize::T8, &mut want);
        rig.release(cover);
        rig.release_image(input);
        rig.release_image(output);
        desk.expect(&want, &what);
    }
    desk.close();
}

/// The frame is rendered once: it holds each item of the scene once, and for
/// the panel one group and one image item. The second render holds what
/// touches the region grown by the reach and not the rest of the scene.
///
/// Choice: that the second render leaves out what is out of reach is e8m's
/// rule; section 6 only says over what it is.
///
/// Catches: the frame cut into runs; the items beneath drawn a second time in
/// the frame; a second render of the whole scene, whose cost does not follow
/// the region.
pub fn the_frames_own_items_are_drawn_once(make: Make) {
    let mut desk = GlassDesk::new(make(), STAGE);
    let mut items = scene(5.0);
    // Forty along the lower edge, out of reach.
    let far = |i: u64| item(20 + i, [5 * i as i32, 150], [4, 6], Color::WHITE);
    drop(items.splice(0..0, (0..40).map(far)));
    let taken = desk.take(&items).unwrap();
    let input = Levels::of(glass(&mut items, 5), STAGE).input;
    let beneath = items.iter().take_while(|item| item.id() != 5);
    let touch = |item: &&Item| {
        let r = item.bounds();
        r.x0 < input.x1 && input.x0 < r.x1 && r.y0 < input.y1 && input.y0 < r.y1
    };
    let touching = beneath.filter(touch).count() as u64;
    assert_eq!(touching, 3, "the marks about the panel");
    let frame = &taken.frame;
    // 45 marks, two in the panel, and the image.
    assert_eq!(frame.instances.len(), 48, "each item once");
    assert_eq!((frame.groups.len(), frame.paints.len()), (1, 1));
    let watch = desk.rig.watch;
    assert_eq!(watch.renders, 1, "one second render");
    assert!(
        (1..=touching).contains(&watch.fragment_items),
        "{} items rendered a second time, {touching} touch the region",
        watch.fragment_items
    );
    desk.close();
}

/// Sigma is in the node's units: 4 at scale 2 is 8 pixels.
///
/// Catches: the scale left out.
pub fn sigma_is_scaled(make: Make) {
    let mut desk = GlassDesk::new(make(), STAGE);
    let mut items = scene(8.0);
    desk.show(&items, "8 at 1");
    let want = desk.target.clone();
    (glass(&mut items, 5).sigma, glass(&mut items, 5).scale) = (4.0, 2.0);
    desk.show(&items, "4 at 2");
    desk.expect(&want, "4 at 2 is 8 at 1");
    desk.close();
}

// ---- Kept or remade ----

/// Section 4's rule for a backdrop, by the counters.
///
/// What costs nothing: rest, the node's own opacity, a change beneath out of
/// reach, hiding and showing again. What costs a part: a change beneath
/// within the region, or outside it and within the reach. What costs all: a
/// move, by whole pixels too, and back again.
///
/// Catches: a second render each frame; the region taken for all that is
/// read, or the surface; all rendered again for a small edit; a move taken
/// for free, as a `Blur`'s is; a place that returns found good.
pub fn kept_or_remade(make: Make) {
    let mut desk = GlassDesk::new(make(), STAGE);
    let mut items = scene(5.0);
    let first = desk.show(&items, "first").log;
    assert_eq!(passes(&first), (1, 1, 2), "P1: a miss is m + 3");
    let whole = first.fragment_tiles;

    let taken = desk.show(&items, "at rest");
    is_hit(&taken.log, "at rest");
    assert_eq!(taken.frame.damage, [], "at rest nothing is damaged");
    for opacity in [200, 1, 255] {
        glass(&mut items, 5).opacity = opacity;
        is_hit(&desk.show(&items, "fade").log, "its own opacity");
    }
    mark(&mut items, 4).color = Color::new(9, 9, 200, 255);
    let taken = desk.show(&items, "far");
    is_hit(&taken.log, "a change out of reach");
    assert_eq!(taken.damage(5), [], "and it damages nothing here");

    let part = |log: &PassLog, what: &str| {
        assert_eq!(log.fragment_renders, 1, "{what}");
        assert!(
            2 * log.fragment_tiles < whole,
            "{what}: {} tiles of {whole}",
            log.fragment_tiles
        );
    };
    mark(&mut items, 2).color = Color::new(9, 90, 9, 255);
    part(
        &desk.show(&items, "within").log,
        "a change within the region",
    );
    // 2 pixels wide, 6 to the left of the region, and the reach is 15.
    items.insert(4, item(7, [62, 70], [2, 8], Color::WHITE));
    desk.show(&items, "a new item near it");
    mark(&mut items, 7).color = Color::new(255, 0, 0, 255);
    part(&desk.show(&items, "near").log, "a change within the reach");

    glass(&mut items, 5).visible = false;
    is_hit(&desk.show(&items, "hidden").log, "hidden");
    glass(&mut items, 5).visible = true;
    is_hit(&desk.show(&items, "shown").log, "shown again");

    for by in [[1, 0], [-1, 0], [16, 0], [0, -32]] {
        let panel = glass(&mut items, 5);
        panel.origin = [panel.origin[0] + by[0], panel.origin[1] + by[1]];
        let log = desk.show(&items, "a move").log;
        assert_eq!(passes(&log), (1, 1, 2), "moved by {by:?}");
        assert_eq!(log.fragment_tiles, whole, "moved by {by:?}: a miss");
    }
    desk.close();
}

/// The last pixel on each side that the second render covers, and the first
/// beyond it: an edit there is part of what is read, and is not. By the hand
/// computation of [`Levels`], at m = 0 to 2.
///
/// Catches: the region grown by the reach in pixels and not by whole texels;
/// one side off by one.
pub fn the_edge_of_what_is_read(make: Make) {
    let mut desk = GlassDesk::new(make(), STAGE);
    for sigma in [3.0, 5.0, 10.3] {
        let mut items = scene(sigma);
        let r = Levels::of(glass(&mut items, 5), STAGE).input;
        let (x, y) = (100, 75);
        let spots = [
            ([r.x0, y], [r.x0 - 1, y]),
            ([r.x1 - 1, y], [r.x1, y]),
            ([x, r.y0], [x, r.y0 - 1]),
            ([x, r.y1 - 1], [x, r.y1]),
        ];
        for (i, (inside, beyond)) in spots.into_iter().enumerate() {
            for (at, renders) in [(inside, 1), (beyond, 0)] {
                let what = format!("sigma {sigma}, side {i}, at {at:?}");
                let mut items = items.clone();
                items.insert(4, item(7, at, [1, 1], Color::WHITE));
                desk.show(&items, &what);
                mark(&mut items, 7).color = Color::new(0, 0, 0, 255);
                let log = desk.show(&items, &what).log;
                assert_eq!(log.fragment_renders, renders, "{what}");
            }
        }
        // A panel that goes and comes back is a new one.
        desk.show(&[], "nothing");
    }
    desk.close();
}

/// A reorder beneath, an item that comes to lie beneath or goes from there,
/// the root, the grant and the clip: each alone is a change of what was read.
/// A reorder out of reach is none.
///
/// Choice: section 4 calls a changed order a miss, section 6 "damage
/// beneath". Here something is made and the pixels are right; how much is
/// left open. For the root, the grant and the clip only section 4 speaks.
///
/// Catches: levels keyed by the items' own damage alone; a list of all the
/// scene's items as the key, so that any change of it is a miss.
pub fn what_was_read_changes(make: Make) {
    let mut desk = GlassDesk::new(make(), STAGE);
    let mut items = scene(5.0);
    items.insert(4, item(7, [6, 144], [20, 12], Color::new(200, 0, 0, 255)));
    desk.show(&items, "first");
    let remade = |desk: &mut GlassDesk, items: &[Item], what: &str| {
        let log = desk.show(items, what).log;
        assert_eq!(log.fragment_renders, 1, "{what}");
    };
    items.swap(1, 2);
    remade(&mut desk, &items, "two that overlap change places");
    items.swap(3, 4);
    is_hit(&desk.show(&items, "far").log, "two out of reach do");

    // Mark 6 is in front of the panel, and goes behind it.
    items.swap(5, 6);
    remade(&mut desk, &items, "an item goes beneath");
    items.swap(5, 6);
    remade(&mut desk, &items, "and comes out again");

    glass(&mut items, 5).from = 1;
    remade(&mut desk, &items, "the root moves in");
    glass(&mut items, 5).grant = 1;
    remade(&mut desk, &items, "a grant alone");
    glass(&mut items, 5).from = 0;
    remade(&mut desk, &items, "the root moves out");
    glass(&mut items, 5).shape = Shape::Cut;
    remade(&mut desk, &items, "another path with the same bounds");
    glass(&mut items, 5).size = [80, 64];
    remade(&mut desk, &items, "another size");
    // What a clip above leaves, smaller and larger again.
    for clip in [Rect::new(90, 0, 140, 90), Rect::new(60, 60, 200, 160), ALL] {
        glass(&mut items, 5).clip = clip;
        desk.show(&items, "the clip above");
    }
    desk.close();
}

/// A change of sigma makes level one again, and of level two at most what
/// the longer reach adds; one that returns after an edit beneath under
/// another sigma is not stale (section 4's first case), with m the same and
/// not.
///
/// Catches: the second render repeated for sigma alone; damage grown by the
/// sigma of the frame and not by the one the level was made with.
pub fn sigma_changes(make: Make) {
    let mut desk = GlassDesk::new(make(), STAGE);
    let mut items = scene(9.0);
    let whole = desk.show(&items, "first").log.fragment_tiles;
    for sigma in [8.0, 6.0] {
        glass(&mut items, 5).sigma = sigma;
        let log = desk.show(&items, "less").log;
        assert_eq!(passes(&log), (0, 1, 2), "P1: sigma alone is m + 2");
    }
    glass(&mut items, 5).sigma = 9.0;
    let log = desk.show(&items, "more").log;
    assert_eq!(passes(&log), (1, 1, 2), "what the reach adds");
    assert!(log.fragment_tiles < whole, "not all of it");
    for (i, other) in [6.0, 3.0, 12.0, 3.0].into_iter().enumerate() {
        glass(&mut items, 5).sigma = other;
        desk.show(&items, "the other sigma");
        mark(&mut items, 3).color = Color::new(20, 50 * i as u8, 9, 255);
        desk.show(&items, "an edit under it");
        glass(&mut items, 5).sigma = 9.0;
        desk.show(&items, &format!("back from {other}"));
    }
    desk.close();
}

/// Changed while it is not drawn, by each of the ways it may not be: hidden,
/// off the surface, at opacity 0, clipped away and fallen back; what returns
/// is right, and with nothing changed and nothing moved nothing is made.
///
/// Catches: section 4's second stale case; the damage of a frame in which a
/// panel is not drawn never told to its levels.
pub fn hidden_and_changed(make: Make) {
    type Hide = fn(&mut Glass, &mut Limits);
    let ways: [(&str, bool, Hide); 5] = [
        ("hidden", true, |g, _| g.visible = false),
        ("off the surface", false, |g, _| g.origin[0] += 900),
        ("opacity 0", true, |g, _| g.opacity = 0),
        ("clipped away", true, |g, _| g.clip = Rect::new(0, 0, 9, 9)),
        ("fallen back", true, |_, limits| limits.display_areas = 0),
    ];
    let mut desk = GlassDesk::new(make(), STAGE);
    let mut items = scene(5.0);
    desk.show(&items, "first");
    let limits = desk.limits;
    for (i, (way, stays, hide)) in ways.into_iter().enumerate() {
        for edit in [false, true] {
            let what = format!("{way}, edit {edit}");
            let mut away = items.clone();
            hide(glass(&mut away, 5), &mut desk.limits);
            let log = desk.show(&away, &what).log;
            is_hit(&log, &what);
            if edit {
                let color = Color::new(40 * i as u8, 9, 99, 255);
                mark(&mut away, 2).color = color;
                mark(&mut items, 2).color = color;
                is_hit(&desk.show(&away, &what).log, &what);
            }
            desk.limits = limits;
            let log = desk.show(&items, &format!("{what}, back")).log;
            let makes = u64::from(edit || !stays);
            assert_eq!(log.fragment_renders, makes, "{what}, back");
        }
    }
    desk.close();
}

/// Beyond the surface's edge, too, what is beneath may change: a panel in
/// the corner reads there.
///
/// Catches: damage beneath cut to the surface.
pub fn a_change_beyond_the_surface(make: Make) {
    let mut desk = GlassDesk::new(make(), STAGE);
    let mut items = vec![
        item(1, [-12, -10], [10, 60], Color::new(200, 0, 0, 255)),
        Item::Glass(Glass::new(5, [0, 0], [70, 50], 6.0)),
    ];
    desk.show(&items, "first");
    mark(&mut items, 1).color = Color::new(0, 0, 200, 255);
    let log = desk.show(&items, "a change beyond the edge").log;
    assert_eq!(log.fragment_renders, 1);
    desk.close();
}

// ---- Damage ----

/// Section 5's rule by hand: the pixels that `d` damages in a panel.
fn landing(d: Rect, glass: &Glass) -> Vec<[i32; 2]> {
    let level = working_level(glass.sigma);
    let texel = 1i32 << level;
    let far = ((3.0 * glass.sigma).ceil() as i32 + texel - 1) / texel;
    let axis = |from: i32, to: i32, origin: i32, [r0, r1]: [i32; 2]| {
        let first = (from - origin).div_euclid(texel) - far;
        let last = -(origin - to).div_euclid(texel) + far;
        let half = texel / 2;
        let from = (first * texel + origin - half).max(r0);
        from..(last * texel + origin + half).min(r1)
    };
    let r = glass.region();
    let columns = axis(d.x0, d.x1, glass.origin[0], [r.x0, r.x1]);
    let rows = axis(d.y0, d.y1, glass.origin[1], [r.y0, r.y1]);
    rows.flat_map(|y| columns.clone().map(move |x| [x, y]))
        .collect()
}

/// One small change beneath, at places within the region, at its corner,
/// beside it within the reach and out of reach: the panel's damage is the
/// change grown by section 5's rule and cut by the region, exactly, at m = 0
/// to 3.
///
/// Catches: the change grown by the reach alone, too small by up to a texel
/// and a half; the whole region damaged by any change; damage that leaves the
/// region; none for a change beside it.
pub fn damage_grows_by_the_reach(make: Make) {
    let mut desk = GlassDesk::new(make(), STAGE);
    for sigma in [1.5, 4.0, 8.0, 13.0, 20.0] {
        for at in [[101, 77], [71, 51], [66, 80], [161, 111], [30, 20], [3, 3]] {
            let what = format!("sigma {sigma}, a change at {at:?}");
            let mut items = scene(sigma);
            items.insert(4, item(7, at, [3, 1], Color::WHITE));
            desk.show(&items, "before");
            mark(&mut items, 7).color = Color::new(0, 0, 0, 255);
            let taken = desk.show(&items, &what);
            let damage = taken.damage(5).iter();
            let pixels = damage.flat_map(|r| {
                let columns = r.x0..r.x1;
                (r.y0..r.y1).flat_map(move |y| columns.clone().map(move |x| [x, y]))
            });
            let pixels: BTreeSet<[i32; 2]> = pixels.collect();
            let changed = mark(&mut items, 7).area();
            let want = landing(changed, glass(&mut items, 5));
            let want: BTreeSet<[i32; 2]> = want.into_iter().collect();
            assert!(
                pixels == want,
                "{what}: {} pixels damaged, not {}",
                pixels.len(),
                want.len()
            );
        }
    }
    desk.close();
}

// ---- The limit ----

/// Four panels of one size over the marks, 11 to 14, 14 being the front-most.
fn row_of_panels() -> Vec<Item> {
    let mut items = scene(4.0);
    items.retain(|item| item.id() != 5);
    let panel = |i: u64| {
        let at = [4 + 53 * i as i32, 40 + 9 * i as i32];
        let mut panel = Glass::new(11 + i, at, [50, 44], 4.0);
        panel.opacity = 230;
        panel.shape = Shape::Cut;
        Item::Glass(panel)
    };
    items.extend((0..4).map(panel));
    items
}

/// The panels drawn with their effect.
fn blurred(drawn: &BTreeMap<u64, Draw>) -> Vec<u64> {
    let blurred = drawn.iter().filter(|(_, d)| **d == Draw::Effect);
    blurred.map(|(id, _)| *id).collect()
}

/// With room for fewer panels than there are, the front-most have it, and
/// the others are drawn as their content over the sharp backdrop: byte for
/// byte the scene with no effect in it, with their clip and opacity. As the
/// room, the order and the panels that are seen change, so do the verdicts,
/// whatever is kept: a panel at rest counts as one that is made. No number
/// here is the design's: see [`GlassDesk::room_for`].
///
/// Choice: a panel of which nothing is seen takes no room, as with `Blur`.
///
/// Catches: a hit that takes no room, which would make another panel's
/// verdict depend on what is kept; the hind-most kept; a fallback without
/// clip, opacity or content; a panel that shows nothing at all over the
/// limit; a change of verdict that is not damage.
pub fn over_the_limit(make: Make) {
    let mut desk = GlassDesk::new(make(), STAGE);
    let mut items = row_of_panels();
    for (room, want) in [
        (4, vec![11, 12, 13, 14]),
        (3, vec![12, 13, 14]),
        (1, vec![14]),
        (0, vec![]),
        (2, vec![13, 14]),
        (4, vec![11, 12, 13, 14]),
    ] {
        desk.room_for(room);
        for _ in 0..2 {
            let taken = desk.show(&items, &format!("room for {room}"));
            assert_eq!(blurred(&taken.drawn()), want, "room for {room}");
        }
        for (node, verdict) in desk.verdicts(&items).nodes {
            let drawn = if want.contains(&node.0) {
                Verdict::Drawn
            } else {
                Verdict::FallsBack(Reason::Limit(Amount::Backdrops))
            };
            assert_eq!(verdict, drawn, "{node:?}, room for {room}");
        }
    }

    desk.room_for(2);
    glass(&mut items, 14).visible = false;
    let taken = desk.show(&items, "the front-most hidden");
    assert_eq!(blurred(&taken.drawn()), [12, 13]);
    glass(&mut items, 14).visible = true;
    let taken = desk.show(&items, "and shown");
    assert_eq!(blurred(&taken.drawn()), [13, 14]);

    desk.room_for(0);
    let taken = desk.show(&items, "no room");
    is_hit(&taken.log, "nothing is made for a fallback");
    let plain = without_effects(&mut desk, &items);
    desk.expect(&plain, "no room");
    desk.close();
}

/// A scene of marks and panels with no effect, drawn without the crate.
fn without_effects(desk: &mut GlassDesk, items: &[Item]) -> Target {
    let mut frame = Frame::new(desk.size, PAPER);
    for item in items {
        match item {
            Item::Mark(mark) => {
                let instance = desk.table.instance(mark, [0, 0], 0, ALL);
                frame.instances.push(instance);
            }
            Item::Glass(glass) => {
                frame.groups.push(Group {
                    parent: 0,
                    opacity: glass.opacity,
                    clip: Some(desk.table.clip(glass)),
                });
                let group = frame.groups.len() as u32;
                for mark in &glass.content {
                    let instance = desk.table.instance(mark, glass.origin, group, glass.clip);
                    frame.instances.push(instance);
                }
            }
            Item::Soft(_) => panic!("marks and panels only"),
        }
    }
    let mut target = Target::new(desk.size);
    desk.rig.render(&frame, TileSize::T8, &mut target);
    target
}

/// The other ways to fall back, and a sigma too small to matter: the scene
/// with no effect, nothing made and nothing held.
///
/// Catches: a panic, or an image too large, at a sigma without measure; a
/// panel left out whole; a blur of a sigma under the least.
pub fn a_fallback_is_no_effect(make: Make) {
    type Set = fn(&mut Glass, &mut Limits);
    let ways: [(&str, Set); 5] = [
        ("no bytes", |_, limits| limits.display_areas = 0),
        ("no passes", |_, limits| limits.passes = Some(0)),
        ("no depth", |_, limits| limits.depth = 0),
        ("sigma 0.29", |g, _| g.sigma = 0.29),
        ("sigma without measure", |g, _| g.sigma = 1e12),
    ];
    let mut desk = GlassDesk::new(make(), STAGE);
    let limits = desk.limits;
    for (way, set) in ways {
        let mut items = scene(5.0);
        let panel = glass(&mut items, 5);
        (panel.opacity, panel.shape) = (170, Shape::Cut);
        desk.limits = limits;
        set(panel, &mut desk.limits);
        desk.room = 0;
        let taken = desk.show(&items, way);
        assert_eq!(taken.drawn()[&5], Draw::Input, "{way}");
        is_hit(&taken.log, way);
        assert_eq!(desk.kept.glasses.bytes(), 0, "{way}");
        let plain = without_effects(&mut desk, &items);
        desk.expect(&plain, way);
    }
    desk.close();
}

/// The pixels of a second render, which a limit by area would charge: the
/// region that is seen, grown, by the hand computation of [`Levels`]; the
/// same whatever is kept, more with a larger sigma, less behind a clip, and
/// none for a panel of which nothing is seen.
///
/// Choice: the surface does not cut the grown region (see
/// [`against_the_gaussian`]), so it does not cut the charge.
///
/// Catches: the region charged without its reach; a hit charged nothing; a
/// charge that is what the passes happened to render.
pub fn the_second_render_is_known_beforehand(make: Make) {
    let mut desk = GlassDesk::new(make(), STAGE);
    let mut last = 0;
    for sigma in [1.0, 4.0, 8.0, 15.0, 27.0] {
        let mut items = scene(sigma);
        let what = format!("sigma {sigma}");
        for clip in [ALL, Rect::new(100, 0, 220, 90)] {
            glass(&mut items, 5).clip = clip;
            let panel = glass(&mut items, 5).clone();
            let want = Levels::of(&panel, STAGE).second_render();
            desk.make(&items);
            let node = desk.table.node(&panel);
            for _ in 0..2 {
                assert_eq!(desk.kept.glasses.second_render(&node), Ok(want), "{what}");
                desk.show(&items, &what);
            }
            if clip == ALL {
                assert!(want > last, "{what}: more than with less");
                last = want;
            }
            let hidden = BackdropNode {
                visible: false,
                ..node
            };
            assert_eq!(desk.kept.glasses.second_render(&hidden), Ok(0), "{what}");
        }
    }
    desk.close();
}

// ---- Bytes ----

/// Both levels, their sizes and what a panel is charged, as with `Blur`: P4's
/// bounds, level one and level two rounded out to 16 from the origin, and
/// section 4's sum with the scratch in it. One byte less than that sum lets
/// the panel fall back.
///
/// Choice: that the images are rounded as e6's are, since the same code can
/// hold them; the charge is of the regions, not of the rounded images.
///
/// Catches: a level as large as the surface; scratch left out of the charge;
/// a panel's bytes not charged, since "it reads the frame".
pub fn charged_and_held_as_a_blur(make: Make) {
    let mut desk = GlassDesk::new(make(), STAGE);
    for (sigma, clip) in [
        (4.0, ALL),
        (11.0, ALL),
        (11.0, Rect::new(90, 60, 130, 90)),
        (24.0, ALL),
    ] {
        let what = format!("sigma {sigma}, {clip:?}");
        let mut items = scene(sigma);
        glass(&mut items, 5).clip = clip;
        let panel = glass(&mut items, 5).clone();
        let levels = Levels::of(&panel, STAGE);
        let decisions = desk.verdicts(&items);
        let mut sessions = decisions.sessions.iter();
        let own = sessions.find(|s| s.session == SESSION).unwrap().own;
        let one = (1, u64::from(levels.level) + 3, levels.second_render());
        assert_eq!((own.backdrops, own.passes, own.area), one, "{what}");
        assert_eq!(own.bytes, levels.charge(), "{what}");
        desk.show(&items, &what);

        let round = |from: i32, to: i32| (-(-to).div_euclid(16) - from.div_euclid(16)) as u32 * 16;
        let [x, y] = panel.origin;
        let (o, i) = (levels.output, moved(levels.input, [-x, -y]));
        let held = desk.kept.glasses.held(NodeId(5));
        let sizes = [held.output, held.input].map(|image| image.map(|image| image.size));
        let want = [o, i].map(|r| Some([round(r.x0, r.x1), round(r.y0, r.y1)]));
        assert_eq!(sizes, want, "{what}: level one and level two");
        let bytes: u64 = [held.output, held.input]
            .iter()
            .flatten()
            .map(|image| image.bytes())
            .sum();
        assert_eq!(desk.kept.glasses.bytes(), bytes, "{what}: bytes held");
    }

    // A display one pixel high is an allowance of any number of pixels.
    let panel = glass(&mut scene(4.0), 5).clone();
    let charge = Levels::of(&panel, STAGE).charge();
    let node = desk.table.node(&panel);
    let entry = desk.kept.glasses.entry(&node).unwrap();
    let entry = [entry.expect("a panel that is seen")];
    for (pixels, fits) in [(charge.div_ceil(4), true), (charge.div_ceil(4) - 1, false)] {
        let limits = Limits {
            display_areas: 1,
            ..roomy()
        };
        let conditions = shapeland_effects::Conditions {
            image_item: true,
            omits_effects: false,
        };
        let session = shapeland_effects::SessionId(0);
        let display = [pixels as u32, 1];
        let decisions = shapeland_effects::decide(session, &entry, display, conditions, &limits);
        assert_eq!(decisions.nodes[0].1 == Verdict::Drawn, fits, "{pixels}");
    }
    desk.close();
}

/// With no room to spare, what a drawn panel needs stays and what a hidden
/// one keeps goes, the scratch with it; with room it stays.
///
/// Catches: a hidden panel's levels held beside the allowance; scratch that
/// nothing needs counted by nobody; a drawn panel's levels let go of; the
/// scratch that a drawn panel needs counted as free, or a hidden panel's
/// levels let go of though all fits, to the byte.
pub fn the_hidden_make_room(make: Make) {
    let mut desk = GlassDesk::new(make(), STAGE);
    let mut items = scene(6.0);
    items.push(Item::Glass(Glass::new(9, [10, 90], [60, 40], 6.0)));
    desk.room = 0;
    desk.show(&items, "both drawn");
    let both = desk.kept.glasses.bytes();
    is_hit(&desk.show(&items, "at rest").log, "drawn and kept");
    glass(&mut items, 9).visible = false;
    desk.show(&items, "one hidden");
    let held = desk.kept.glasses.held(NodeId(9));
    assert!(held.input.is_none() && held.output.is_none());
    let one = desk.kept.glasses.bytes();
    assert!(0 < one && one < both, "{one} of {both}");
    glass(&mut items, 5).visible = false;
    let log = desk.show(&items, "both hidden").log;
    assert_eq!((desk.kept.glasses.bytes(), log.scratch_bytes), (0, 0));

    desk.room = u64::MAX;
    glass(&mut items, 5).visible = true;
    glass(&mut items, 9).visible = true;
    desk.show(&items, "both back");
    glass(&mut items, 9).visible = false;
    desk.show(&items, "one hidden, with room");
    assert_eq!(desk.kept.glasses.bytes(), both, "nothing had to go");

    // The scratch is what the larger panel needs, which is drawn.
    let scratch = desk.rig.log().scratch_bytes;
    assert!(scratch > 0);
    for (short, stays) in [(0, true), (1, false)] {
        glass(&mut items, 9).visible = true;
        desk.room = u64::MAX;
        desk.show(&items, "both, with room");
        assert_eq!(desk.kept.glasses.bytes(), both);
        glass(&mut items, 9).visible = false;
        desk.room = both + scratch - short;
        desk.take(&items).unwrap();
        let held = desk.kept.glasses.bytes();
        assert_eq!(held == both, stays, "{short} bytes short: {held}");
        assert!(held + desk.rig.log().scratch_bytes <= desk.room);
        assert!(held >= one, "what is drawn stays");
    }
    desk.close();
}

// ---- Sequences ----

/// Each call of the passes in a frame fails in turn: nothing of it counts as
/// made, and the next frame is right and damages what the failed one would
/// have, whether or not it shows the same scene. No level is told as held
/// after the error, as [`Backdrops::frame`] says.
///
/// Catches: a level recorded before its passes ran; damage that is told once
/// and lost with the error; the upper panel right and the lower one stale.
pub fn a_failed_pass_is_not_kept(make: Make) {
    let mut desk = GlassDesk::new(make(), STAGE);
    let mut items = scene(5.0);
    items.push(Item::Glass(Glass::new(9, [120, 80], [70, 60], 4.0)));
    desk.show(&items, "first");
    let mut failed = 0;
    for moves in [false, true] {
        // Two second renders and two blurs.
        for call in 0..4 {
            let shade = 50 * call as u8 + u8::from(moves);
            mark(&mut items, 3).color = Color::new(250, shade, 9, 255);
            let mut tried = items.clone();
            if moves {
                glass(&mut tried, 5).origin[0] += 20;
            }
            desk.rig.watch.fail_after = Some(call);
            failed += u32::from(desk.take(&tried).is_err());
            for id in [5, 9] {
                let held = desk.kept.glasses.held(NodeId(id));
                assert!(held.input.is_none() && held.output.is_none(), "{id}");
            }
            desk.rig.watch.fail_after = None;
            desk.show(&items, &format!("call {call} failed, {moves}"));
        }
    }
    assert_eq!(failed, 8, "every call told to fail did");
    desk.close();
}

/// A frame whose panels were all made and which was then given up, for a
/// reason of the caller's: the next one is right, though the caller's damage
/// says nothing of the scene between. The change is just outside the region
/// and within the reach, so that nothing else damages the panel, and the next
/// frame damages a piece of the panel from in front, where a stale level
/// would show.
///
/// Catches: levels of a scene that was never shown taken as this one's; the
/// damage of a move, or of a panel that goes, told to the frame given up and
/// lost with it; a panel's old place left on the surface; an order compared
/// with the one that was never shown.
pub fn an_abandoned_frame(make: Make) {
    // Mark 7 touches the region's right side, near mark 6.
    let start = |desk: &mut GlassDesk| {
        let mut items = scene(5.0);
        items.insert(4, item(7, [160, 84], [8, 22], Color::new(0, 0, 0, 255)));
        items.push(Item::Glass(Glass::new(9, [10, 90], [60, 40], 4.0)));
        glass(&mut items, 9).content.clear();
        desk.show(&items, "at first");
        items
    };
    let white = |items: &mut Vec<Item>| mark(items, 7).color = Color::WHITE;
    let front = |items: &mut Vec<Item>| mark(items, 6).color = Color::new(0, 90, 0, 130);
    type Edit = fn(&mut Vec<Item>);
    let gone = |items: &mut Vec<Item>| items.retain(|item| item.id() != 9);
    let ways: [(&str, Edit, Edit); 9] = [
        ("back as it was", white, front),
        ("shown after all", white, white),
        (
            "moved twice",
            |i| glass(i, 5).origin[0] += 40,
            |i| glass(i, 5).origin[0] -= 30,
        ),
        // Panel 9 is without content, so the crate alone tells where it was.
        ("then moved", white, |i| glass(i, 9).origin[0] += 80),
        ("then gone", white, gone),
        ("gone", gone, gone),
        ("gone and back", gone, front),
        ("another order", |i| i.swap(1, 2), |i| i.swap(1, 2)),
        ("another order and back", |i| i.swap(1, 2), front),
    ];
    for (way, tried, shown) in ways {
        for times in [1, 2] {
            let mut desk = GlassDesk::new(make(), STAGE);
            let items = start(&mut desk);
            let (mut a, mut b) = (items.clone(), items);
            tried(&mut a);
            shown(&mut b);
            for _ in 0..times {
                desk.abandon(&a);
            }
            desk.show(&b, &format!("{way}, {times} given up"));
            let taken = desk.show(&b, way);
            is_hit(&taken.log, way);
            desk.close();
        }
    }
}

/// The items beneath a panel that come, go or change places, with nothing
/// told of it: a mark, a `Blur`, and another panel, blurred or fallen back,
/// one of them without content, whose own damage when it goes only the crate
/// can tell.
///
/// Catches: a panel that knows of a changed order only what its caller says;
/// each of coming, going and changing places left out; a panel that is gone
/// and still on the surface.
pub fn a_changed_order_is_not_told(make: Make) {
    let mut desk = GlassDesk::new(make(), STAGE);
    let items = scene(5.0);
    let soft = Soft {
        mark: Mark {
            id: 8,
            at: [90, 70],
            size: [30, 20],
            color: Color::new(10, 200, 90, 255),
        },
        sigma: 3.0,
    };
    let mut bare = Glass::new(9, [50, 40], [60, 50], 4.0);
    bare.content.clear();
    let full = Glass::new(9, [50, 40], [60, 50], 4.0);
    let mark7 = item(7, [95, 60], [30, 30], Color::new(250, 0, 250, 255));
    let room = desk.limits;
    for (what, new) in [
        ("a mark", mark7),
        ("a blur", Item::Soft(soft)),
        ("a panel without content", Item::Glass(bare)),
        ("a panel", Item::Glass(full)),
    ] {
        for backdrops in [100, 1] {
            desk.limits = room;
            desk.room_for(backdrops);
            let mut with = items.clone();
            // Under mark 3, then over it and last in front of panel 5.
            with.insert(2, new.clone());
            for (step, scene) in [("without", &items), ("comes", &with), ("goes", &items)] {
                let log = desk.show(scene, &format!("{what}, {step}")).log;
                assert!(
                    step == "without" || log.fragment_renders > 0,
                    "{what}, {step}"
                );
            }
            desk.show(&with, what);
            for i in [2, 3, 4] {
                with.swap(i, i + 1);
                desk.show(&with, &format!("{what} changes places with {i}"));
            }
            desk.show(&items, &format!("{what} goes from in front"));
        }
    }
    desk.close();
}

/// P8 over random scenes: two panels, one partly over the other, over marks
/// and a `Blur`, with edits beneath and in front, moves, reorders, sigma,
/// clips and paths, roots and grants, hiding, pressure on the limit, the
/// allowance and what is kept, and levels dropped alone.
///
/// Catches: what the cases above do not name.
pub fn random_sequences(make: Make, seeds: Range<u64>, frames: usize) {
    let (mut hits, mut parts) = (0, 0);
    let mut drawn = BTreeMap::new();
    for seed in seeds {
        let mut rng = Rng::new(0xe8_0000 + seed);
        let mut desk = GlassDesk::new(make(), STAGE);
        let mut items = scene(5.0);
        items.insert(
            2,
            Item::Soft(Soft {
                mark: Mark {
                    id: 8,
                    at: [60, 40],
                    size: [40, 30],
                    color: Color::new(10, 200, 90, 255),
                },
                sigma: 4.0,
            }),
        );
        items.push(Item::Glass(Glass::new(9, [120, 80], [70, 60], 8.0)));
        let mut whole = 0;
        for f in 0..frames {
            let mut what = format!("seed {seed}, frame {f}");
            for _ in 0..1 + rng.below(2) {
                what = format!("{what}, {}", step(&mut rng, &mut desk, &mut items));
            }
            let taken = desk.show(&items, &what);
            let log = &taken.log;
            let how = taken.drawn();
            whole = whole.max(log.fragment_tiles);
            let effect = [5, 9].iter().any(|id| how[id] == Draw::Effect);
            hits += u32::from(effect && log.passes() == 0);
            parts += u32::from(log.passes() > 0 && 4 * log.fragment_tiles < whole);
            for id in [5, 9] {
                *drawn.entry((id, format!("{:?}", how[&id]))).or_insert(0u32) += 1;
            }
        }
        desk.close();
    }
    eprintln!("{hits} frames from what is kept, {parts} with little made, {drawn:?}");
    assert!(hits > 0 && parts > 0, "{hits} hits, {parts} partial");
    // Each panel is met with its effect, without it and not at all.
    assert_eq!(drawn.len(), 6, "{drawn:?}");
}

/// One random change of the scene or of its conditions, and its name.
fn step(rng: &mut Rng, desk: &mut GlassDesk, items: &mut [Item]) -> String {
    let bytes = rng.next_u64().to_le_bytes();
    let color = Color::new(bytes[0], bytes[1], bytes[2], 255);
    let by = [0; 2].map(|_: i32| rng.range(-9, 10) as i32);
    let id = [5, 9][rng.below(2)];
    let kind = rng.below(19);
    let change = match kind {
        0 => "rest",
        1 | 2 => {
            mark(items, 1 + rng.below(4) as u64).color = color;
            "a colour beneath"
        }
        3 => {
            let mark = mark(items, 1 + rng.below(4) as u64);
            mark.at = [mark.at[0] + by[0], mark.at[1] + by[1]];
            "a mark moved"
        }
        4 => {
            mark(items, 6).color = color;
            "mark 6"
        }
        5 => {
            let mark = &mut glass(items, id).content[1];
            (mark.at, mark.color) = ([20 + by[0], 20 + by[1]], color);
            "content of"
        }
        6 => {
            let glass = glass(items, id);
            glass.visible = !glass.visible;
            "hide or show"
        }
        7 => {
            glass(items, id).opacity = [0, 90, 255, 255][rng.below(4)];
            "opacity of"
        }
        8 => {
            glass(items, id).sigma = [0.1, 2.0, 4.9, 5.1, 9.0, 10.5][rng.below(6)];
            "sigma of"
        }
        9 => {
            let [x, y] = [60 + 3 * by[0], 50 + 3 * by[1]];
            let cut = Rect::new(x, y, x + 80, y + 50);
            glass(items, id).clip = [ALL, cut][rng.below(2)];
            "the clip above"
        }
        10 => {
            let origin = &mut glass(items, id).origin;
            origin[0] = (origin[0] + 3 * by[0]).clamp(-40, 180);
            origin[1] = (origin[1] + 3 * by[1]).clamp(-30, 130);
            "a move of"
        }
        11 => {
            let glass = glass(items, id);
            glass.shape = [Shape::Box, Shape::Cut][rng.below(2)];
            glass.size = [[90, 60], [70, 64]][rng.below(2)];
            "the path of"
        }
        12 => {
            glass(items, id).from = [0, 0, 1, 3][rng.below(4)];
            "the root of"
        }
        13 => {
            glass(items, id).grant = rng.below(2) as u32;
            "the grant of"
        }
        14 => {
            let i = rng.below(items.len() - 1);
            items.swap(i, i + 1);
            "two changed places, not"
        }
        15 => {
            desk.room_for([100, 1, 0][rng.below(3)]);
            "the limit, not"
        }
        16 => {
            desk.limits.display_areas = [1000, 1000, 2, 0][rng.below(4)];
            "the allowance, not"
        }
        17 => {
            desk.room = [u64::MAX, 60_000, 0][rng.below(3)];
            "the room, not"
        }
        _ => {
            let level = [Level::Input, Level::Output][rng.below(2)];
            let kept = &mut desk.kept.glasses;
            let dropped = desk.rig.with(|on| kept.drop_level(on, NodeId(id), level));
            dropped.unwrap();
            "a level dropped of"
        }
    };
    format!("{change} {id}")
}
