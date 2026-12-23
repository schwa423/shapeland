// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! R41's stop below an opaque paint of an image, which no output shows: the
//! instances it leaves out, and that leaving them out gives `cpu`'s bytes
//! in nested groups. Check 15 compares frames with images in general.

use spinext_core::{
    Color, FillRule, Group, GroupClip, ImageDesc, Paint, PreparedFill, Renderer, Segment,
    SurfaceSize, TexelRect,
};
use spinext_cpu::CpuRenderer;
use spinext_testkit::rng::Rng;

use super::*;
use crate::SimdRenderer;

const SIZE: SurfaceSize = SurfaceSize::new(37, 21);

/// Raster ids: a rectangle over the whole surface, and one over part of
/// it with partly covered edges. Image ids: images of 24 × 16 texels, two
/// colour images, of which [`paint`] paints one opaque and one not, and a
/// coverage image, which it paints opaque: R50 gives that no effect.
const COVER: RasterId = RasterId(0);
const PART: RasterId = RasterId(1);
const OPAQUE: ImageId = ImageId(0);
const PLAIN: ImageId = ImageId(1);
const COVERAGE: ImageId = ImageId(2);

fn setup(r: &mut dyn Renderer) {
    let rect = |x0, y0, x1, y1| PreparedFill {
        segments: vec![
            Segment::new(x0, y0, x1, y0),
            Segment::new(x1, y0, x1, y1),
            Segment::new(x1, y1, x0, y1),
            Segment::new(x0, y1, x0, y0),
        ],
        rule: FillRule::NonZero,
    };
    let fills = [rect(-320, -320, 1920, 1920), rect(150, 90, 900, 500)];
    assert_eq!(r.rasterize_all(&fills).unwrap(), [COVER, PART]);
    let mut rng = Rng::new(0x1AA_1501);
    for (id, kind) in [
        (OPAQUE, ImageKind::Color),
        (PLAIN, ImageKind::Color),
        (COVERAGE, ImageKind::Coverage),
    ] {
        let desc = ImageDesc {
            width: 24,
            height: 16,
            kind,
        };
        assert_eq!(r.create_image(desc), Ok(id));
        let bytes: Vec<u8> = (0..24 * 16 * kind.texel_bytes())
            .map(|_| rng.below(256) as u8)
            .collect();
        r.write_image(id, TexelRect::of_image(desc), &bytes)
            .unwrap();
    }
}

fn instance(raster: RasterId, group: u32) -> Instance {
    Instance {
        raster,
        dx: 0,
        dy: 0,
        color: Color::new(20, 90, 10, 140),
        opacity: 255,
        clip: Rect::of_surface(SIZE),
        group,
    }
}

/// A paint of the whole image over [ax, ax + 48) × [ay, ay + 32), opaque
/// but for [`PLAIN`].
fn paint(instance: u32, image: ImageId, ax: i32, ay: i32) -> Paint {
    Paint {
        instance,
        image,
        source: TexelRect::new(0, 0, 24, 16),
        ax,
        ay,
        m: 1,
        opaque: image != PLAIN,
    }
}

/// The instances of `frame` that [`find_visible`] keeps of all of them,
/// in the region [x0, x0 + w) × [0, 16). The frame has a paint.
fn visible(simd: &SimdRenderer, frame: &Frame, x0: i64, w: usize) -> Vec<u32> {
    let tables = Tables::new(&simd.rasters, &simd.images, frame, 16, Kernels::default());
    let region = Region {
        x0,
        y0: 0,
        w,
        h: 16,
    };
    let list: Vec<u32> = (0..frame.instances.len() as u32).collect();
    let mut out = vec![99];
    find_visible(&tables, region, &list, &mut Vec::new(), &mut out);
    out
}

/// An image painted opaque hides what is below it on its own stack level:
/// within a group that may be isolated the instances of that group,
/// elsewhere all. It hides nothing where its paint is not opaque or is so
/// without effect, its opacity or coverage is below 255, or the region
/// passes its box.
///
/// Mutations checked: `Paint::opaque` ignored, the opacity ignored, the
/// coverage ignored, the box ignored, and the isolated group taken for the
/// root each fail this test.
#[test]
fn an_opaque_image_hides_its_level_only() {
    let mut simd = SimdRenderer::with_threads(1);
    setup(&mut simd);
    let mut frame = Frame::new(SIZE, Color::WHITE);
    let group = |parent, opacity, clip| Group {
        parent,
        opacity,
        clip,
    };
    let clip = Some(GroupClip {
        raster: PART,
        dx: 0,
        dy: 0,
    });
    // 1: isolated; 2, in 1: passed through; 3: clipped; 4: passed through.
    frame.groups = vec![
        group(0, 128, None),
        group(1, 255, None),
        group(0, 255, clip),
        group(0, 255, None),
    ];
    for g in [0, 1, 1, 2, 2, 3, 3, 4, 4, 0] {
        frame.instances.push(instance(COVER, g));
    }
    let all: Vec<u32> = (0..10).collect();

    // In group 2, inside group 1: hides group 1's below it.
    frame.paints = vec![paint(4, OPAQUE, 0, 0)];
    assert_eq!(visible(&simd, &frame, 0, 37), [0, 4, 5, 6, 7, 8, 9]);
    // Group 3 may be isolated by its clip.
    frame.paints.push(paint(6, OPAQUE, 0, 0));
    assert_eq!(visible(&simd, &frame, 0, 37), [0, 4, 6, 7, 8, 9]);
    // Group 4 is passed through, so its image hides the root's.
    frame.paints.push(paint(8, OPAQUE, 0, 0));
    assert_eq!(visible(&simd, &frame, 0, 37), [8, 9]);

    frame.paints = vec![paint(9, OPAQUE, 0, 0)];
    assert_eq!(visible(&simd, &frame, 0, 37), [9]);
    for image in [PLAIN, COVERAGE] {
        frame.paints = vec![paint(9, image, 0, 0)];
        assert_eq!(visible(&simd, &frame, 0, 37), all);
    }
    // The footprint begins at column 1, then ends at column 32.
    frame.paints = vec![paint(9, OPAQUE, 1, 0)];
    assert_eq!(visible(&simd, &frame, 0, 37), all);
    assert_eq!(visible(&simd, &frame, 16, 21), [9]);
    frame.paints = vec![paint(9, OPAQUE, -16, 0)];
    assert_eq!(visible(&simd, &frame, 16, 16), [9]);
    assert_eq!(visible(&simd, &frame, 16, 17), all);
    frame.paints = vec![paint(9, OPAQUE, 0, 0)];
    frame.instances[9].opacity = 254;
    assert_eq!(visible(&simd, &frame, 0, 37), all);
    // PART covers columns 4.7 to 28.1 and rows 2.8 to 15.6, so its bounds,
    // in whole raster tiles, hold a region that it covers in part.
    frame.instances[9] = instance(PART, 0);
    assert_eq!(visible(&simd, &frame, 0, 16), all);
}

/// One image under two paints of one frame: the stop begins at the paint
/// that is opaque, whichever of the two it is, and with neither opaque
/// nothing is left out.
///
/// Mutation checked: the flag of an image's first paint taken for all its
/// paints fails this test.
#[test]
fn the_stop_follows_the_paint_not_the_image() {
    let mut simd = SimdRenderer::with_threads(1);
    setup(&mut simd);
    let mut frame = Frame::new(SIZE, Color::WHITE);
    frame.instances = vec![instance(COVER, 0); 5];
    let cases: [([bool; 2], &[u32]); 4] = [
        ([true, false], &[1, 2, 3, 4]),
        ([false, true], &[3, 4]),
        ([false, false], &[0, 1, 2, 3, 4]),
        ([true, true], &[3, 4]),
    ];
    for image in [OPAQUE, PLAIN, COVERAGE] {
        for ([first, second], want) in cases {
            let with = |k, opaque| Paint {
                opaque,
                ..paint(k, image, 0, 0)
            };
            frame.paints = vec![with(1, first), with(3, second)];
            // A coverage image hides nothing, whatever its paints say.
            let want = if image == COVERAGE { cases[2].1 } else { want };
            let got = visible(&simd, &frame, 0, 37);
            assert_eq!(got, want, "{image:?}, opaque {first} and {second}");
        }
    }
}

/// Adds two to four instances or groups to group `g`, at depth `depth`.
fn fill_group(frame: &mut Frame, g: u32, depth: u32, rng: &mut Rng) {
    for _ in 0..rng.range(2, 4) {
        if depth < 3 && rng.below(3) == 0 {
            frame.groups.push(Group {
                parent: g,
                opacity: [255, 255, 255, 128, 0][rng.below(5)],
                clip: (rng.below(3) == 0).then(|| GroupClip {
                    raster: [COVER, PART][rng.below(2)],
                    dx: rng.range(-6, 6) as i32,
                    dy: rng.range(-6, 6) as i32,
                }),
            });
            let child = frame.groups.len() as u32;
            fill_group(frame, child, depth + 1, rng);
            continue;
        }
        let k = frame.instances.len() as u32;
        let mut inst = instance([COVER, COVER, PART][rng.below(3)], g);
        inst.opacity = [255, 255, 255, 200][rng.below(4)];
        frame.instances.push(inst);
        if rng.below(2) == 0 {
            let image = [OPAQUE, OPAQUE, PLAIN, COVERAGE][rng.below(4)];
            let (ax, ay) = (rng.range(-12, 6) as i32, rng.range(-10, 4) as i32);
            frame.paints.push(paint(k, image, ax, ay));
        }
    }
}

/// Frames of nested groups with images painted opaque at every level equal
/// `cpu`'s, whole and in narrow damage, at every tile size, with both
/// forms of the kernels.
///
/// Mutation checked: taking the innermost group that may be isolated for
/// the root in [`find_visible`] fails this test.
#[test]
fn opaque_images_in_nested_groups_equal_cpu() {
    let mut cpu = CpuRenderer::new();
    setup(&mut cpu);
    let mut simd: Vec<SimdRenderer> = [(1, Kernels::Vector), (4, Kernels::Scalar)]
        .map(|(threads, kernels)| SimdRenderer::with_threads_and_kernels(threads, kernels))
        .into();
    for r in &mut simd {
        setup(r);
    }
    let mut hidden = 0;
    for seed in 0..400 {
        let mut rng = Rng::new(0x1AA_1502 + seed);
        let mut frame = Frame::new(SIZE, Color::new(9, 30, 60, 200));
        fill_group(&mut frame, 0, 0, &mut rng);
        if !frame.paints.is_empty() {
            hidden += frame.instances.len() - visible(&simd[0], &frame, 0, 16).len();
        }
        for damage in [Rect::of_surface(SIZE), Rect::new(7, 5, 20, 9)] {
            frame.damage = vec![damage];
            for tile in TileSize::ALL {
                let mut want = Target::filled(SIZE, Color::new(1, 2, 3, 4));
                let mut got = want.clone();
                cpu.render(&frame, tile, &mut want).unwrap();
                for r in &mut simd {
                    r.render(&frame, tile, &mut got).unwrap();
                    assert!(
                        got.as_bytes() == want.as_bytes(),
                        "seed {seed}, {damage:?}, tile {}, {:?}",
                        tile.pixels(),
                        r.kernels()
                    );
                }
            }
        }
    }
    assert!(hidden > 200, "{hidden} instances hidden");
}
