// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The tests, for any renderer: `effects.rs` runs them on `cpu` and `simd`,
//! `gpu_effects.rs` on `metal`.

use std::collections::BTreeMap;

use shapeland_damage::PixelRect;
use shapeland_effects::{
    Decisions, Draw, Kernel, Level, Limits, NodeId, Reason, TexelRect as Texels, Verdict, reach,
    working_level,
};
use spinext_core::{Color, Frame, ImageKind, Rect, SurfaceSize, Target, TexelRect, TileSize};
use spinext_effects::{BlurJob, BlurNode, Blurs, Content, HeldImage, PassLog, ShadowJob};
use spinext_testkit::rng::Rng;

use super::desk::{ALL, Blur, Desk, Item, marks, roomy};
use super::reference::{PICTURE, Picture, gaussian, weights};
use super::{Make, Rig};

/// `content` in one blur over black, whose own origin is at `at` on a
/// surface of `size` pixels: the surface's pixels.
fn seen(
    rig: &mut Rig,
    content: Vec<Content>,
    bounds: Rect,
    sigma: [f64; 2],
    at: [i32; 2],
    size: SurfaceSize,
) -> Vec<u8> {
    let node = BlurNode {
        node: NodeId(1),
        sigma,
        scale: 1.0,
        origin: at,
        fraction: [0.0; 2],
        opacity: 255,
        clip: ALL,
        visible: true,
        bounds,
        content,
        damage: Vec::new(),
    };
    let decisions = Decisions {
        nodes: vec![(node.node, Verdict::Drawn)],
        ..Decisions::default()
    };
    let mut blurs = Blurs::new(size, Limits::DEFAULT);
    let shown = rig
        .with(|on| blurs.frame(on, &[node], &decisions, 0))
        .unwrap();
    assert_eq!(shown.drawn, [(NodeId(1), Draw::Effect)]);
    let mut frame = Frame::new(size, Color::new(0, 0, 0, 255));
    shown.push(0, &mut frame);
    let mut target = Target::new(size);
    rig.render(&frame, TileSize::T16, &mut target);
    rig.with(|on| blurs.close(on)).unwrap();
    target.into_bytes()
}

/// The f64 Gaussian of the content rendered at full size against what is
/// seen of the blur, enlarged and all, over black: at most 4 levels of 255
/// apart, at sigma 1 to 80 and with two sigmas that differ, on text, thin
/// strokes and a ramp. The largest difference of each is printed.
///
/// The effect's origin is off the surface's first pixel and the content
/// starts left of it, so texels at negative places are read. Pixels are
/// taken on an odd step of at most a quarter sigma, so every place in a
/// texel is met; all of them at small sigmas.
///
/// Catches: a wrong radius, scale or weight; the grid moved by half a
/// texel; the input rendered small instead of halved; content cut within
/// the reach; x and y exchanged; the last texels of an odd size left out.
pub fn against_the_gaussian(make: Make) {
    let pictures = [
        ("text", Picture::text(PICTURE)),
        ("strokes", Picture::strokes()),
        ("ramp", Picture::ramp()),
    ];
    let one = |s: f64| [s, s];
    let mut sigmas: Vec<[f64; 2]> = [1.0, 2.4, 4.99, 5.0, 8.0, 9.99, 10.0, 16.0, 20.0, 40.0, 80.0]
        .map(one)
        .to_vec();
    sigmas.extend([[1.5, 12.0], [23.0, 6.0]]);
    let mut rig = make();
    let mut bad = Vec::new();
    for (name, picture) in &pictures {
        // The content from (-5, -3) on.
        let shift = [-5, -3];
        let bounds = super::moved(picture.bounds(), shift);
        let input = picture.at_full_size(picture.bounds());
        for sigma in &sigmas {
            let by = sigma.map(|s| reach(s) as i32 + 9);
            let origin = [by[0] + 1 - bounds.x0, by[1] + 1 - bounds.y0];
            let size = SurfaceSize::new(
                (bounds.x1 - bounds.x0 + 2 * by[0]) as u32,
                (bounds.y1 - bounds.y0 + 2 * by[1]) as u32,
            );
            let content = rig.with(|on| picture.instances(on.renderer(), shift));
            let rasters: std::collections::BTreeSet<_> = content.iter().map(|i| i.raster).collect();
            let content = content.into_iter().map(Content::Instance).collect();
            let got = seen(&mut rig, content, bounds, *sigma, origin, size);
            rasters.into_iter().for_each(|id| rig.release(id));

            let step = |s: f64| (s / 4.0) as usize | 1;
            let columns: Vec<i32> = (0..size.width as i32).step_by(step(sigma[0])).collect();
            let rows: Vec<i32> = (0..size.height as i32).step_by(step(sigma[1])).collect();
            let area = super::moved(bounds, origin);
            let want = gaussian(&input, area, *sigma, &columns, &rows);
            let (mut most, mut place) = (0.0f64, [0, 0]);
            for (j, y) in rows.iter().enumerate() {
                for (i, x) in columns.iter().enumerate() {
                    let at = 4 * (*y as usize * size.width as usize + *x as usize);
                    for c in 0..3 {
                        let off = f64::from(got[at + c]) - want[j * columns.len() + i][c];
                        if off.abs() > most {
                            (most, place) = (off.abs(), [*x, *y]);
                        }
                    }
                }
            }
            eprintln!("{name}, sigma {sigma:?}: {most:.2} of 255 at {place:?}");
            if most > 4.0 {
                bad.push(format!("{name}, sigma {sigma:?}: {most:.2} at {place:?}"));
            }
        }
    }
    assert!(bad.is_empty(), "over 4 levels:\n{}", bad.join("\n"));
}

/// An edge seen through the blur and the enlargement is as wide as sigma
/// says, where sigma is the fewest texels (2.5), within 1% of sigma. How
/// far it is off is fitted: the edge less the one meant, against how that
/// one changes with sigma.
///
/// How far it is off depends on where in a texel the edge is: by the f64 sum
/// from -1.5% on a texel's border to 1.5% in its middle, since what a halving
/// adds to an edge is a mean over its places. So the mean is held to 1%,
/// over up to 8 places of the edge spread over a texel, and each place to
/// 2%.
///
/// Catches: what halving and enlarging add not taken off sigma (1.9% at
/// every m from 1 up), which the bound of 4 levels lets through.
pub fn sigma_is_what_was_asked(make: Make) {
    let mut rig = make();
    for sigma in [5.0, 10.0, 20.0, 40.0] {
        let far = 12 * sigma as i32;
        let half = reach(sigma) as i32;
        let texel = 1usize << working_level(sigma);
        let places = (0..texel as i32).step_by(texel.div_ceil(8));
        let offs: Vec<f64> = places
            .map(|at| off_at(&mut rig, sigma, far, half, at))
            .collect();
        let off = offs.iter().sum::<f64>() / offs.len() as f64;
        eprintln!("sigma {sigma}: {off:.4} of it off, by the edge's place {offs:.4?}");
        assert!(off.abs() < 0.01, "sigma {sigma}: {off} of it off");
        let most = offs.iter().fold(0.0, |m: f64, o| m.max(o.abs()));
        assert!(most < 0.02, "sigma {sigma}: {most} of it off at one place");
    }
}

/// How far off sigma an edge is, as a share of it, that lies `at` pixels
/// from the blur's origin, of a box of `far` pixels.
fn off_at(rig: &mut Rig, sigma: f64, far: i32, half: i32, at: i32) -> f64 {
    let raster = rig.raster(&super::slab([0.0, 0.0, f64::from(far), f64::from(2 * far)]));
    let content = vec![Content::Instance(spinext_core::Instance {
        raster,
        dx: at,
        dy: 0,
        color: Color::WHITE,
        opacity: 255,
        clip: ALL,
        group: 0,
    })];
    // The edge is in the middle of a low surface.
    let size = SurfaceSize::new(2 * half as u32, 4);
    let bounds = Rect::new(at, 0, at + far, 2 * far);
    let got = seen(rig, content, bounds, [sigma; 2], [half - at, -far], size);
    rig.release(raster);
    let edge = |x: i32, sigma: f64| -> f64 {
        let inside = weights(x, sigma, half, far as usize);
        inside.iter().sum()
    };
    let (mut along, mut whole) = (0.0, 0.0);
    for x in 0..2 * half {
        let seen = f64::from(got[4 * x as usize]) / 255.0;
        let (more, less) = (edge(x, 1.001 * sigma), edge(x, 0.999 * sigma));
        // For one whole sigma more, as a share of it.
        let change = (more - less) / 0.002;
        along += (seen - edge(x, sigma)) * change;
        whole += change * change;
    }
    along / whole
}

/// A blur of a picture by the passes alone: the texels `region`, computed
/// in `calls` of rects, with both images `spare` texels larger than needed
/// on each side.
fn blurred(
    rig: &mut Rig,
    picture: &Picture,
    kernel: Kernel,
    region: PixelRect,
    calls: &[Vec<Texels>],
    spare: [i32; 4],
) -> Vec<[u8; 4]> {
    let around = |r: PixelRect| {
        let [a, b, c, d] = spare;
        PixelRect::new(r.x0 - a, r.y0 - b, r.x1 + c, r.y1 + d)
    };
    let texel = 1i32 << kernel.level;
    let needed = around(Texels(region).grown(kernel.reach_texels()).0);
    let output_region = around(region);
    let size = |r: PixelRect| [r.width() as u32, r.height() as u32];
    let input_at = [needed.x0, needed.y0];
    let input = picture.fragment(
        rig,
        input_at.map(|v| v * texel),
        size(needed).map(|v| v * texel as u32),
    );
    let out = size(output_region);
    let output = rig.image(out, ImageKind::Color);
    let other = [9u8, 8, 7, 255];
    let all = TexelRect::new(0, 0, out[0], out[1]);
    let bytes = other.repeat((out[0] * out[1]) as usize);
    rig.with(|on| on.renderer().write_image(output, all, &bytes))
        .unwrap();
    for texels in calls {
        let job = BlurJob {
            input,
            input_at,
            output,
            output_at: [output_region.x0, output_region.y0],
            kernel,
            texels: texels.clone(),
        };
        rig.with(|on| on.blur(&job)).unwrap();
    }
    let got = rig.texels(output, out);
    rig.release_image(input);
    rig.release_image(output);
    let mut kept = Vec::new();
    for (i, texel) in got.into_iter().enumerate() {
        let x = output_region.x0 + (i as u32 % out[0]) as i32;
        let y = output_region.y0 + (i as u32 / out[0]) as i32;
        let inside = x >= region.x0 && x < region.x1 && y >= region.y0 && y < region.y1;
        if inside {
            kept.push(texel);
        } else {
            assert_eq!(texel, other, "texel ({x}, {y}) was not asked for");
        }
    }
    kept
}

/// The kernel `Blurs` uses for `sigma`.
fn kernel(sigma: [f64; 2]) -> Kernel {
    Kernel {
        sigma,
        level: working_level(sigma[0].min(sigma[1])),
    }
}

/// The texels a picture of `size` pixels from (0, 0) shows in, some cut off
/// at the right.
fn region(kernel: Kernel, size: [u32; 2]) -> PixelRect {
    let texel = 1i32 << kernel.level;
    let [rx, ry] = kernel.reach_texels().map(|r| r as i32);
    let [w, h] = size.map(|v| v as i32);
    PixelRect::new(-rx, -ry, (w - 10) / texel, h / texel + ry)
}

/// Texels computed all at once and in random pieces, one to three rects a
/// call, from an input and into an output that lie elsewhere, have the same
/// bytes, and none but those asked for are written.
///
/// Catches: a grid counted from the image and not from the effect's origin;
/// a rect's edge halved from what lies in it alone; scratch left over from
/// the rect before; a write over a neighbour. Each of them is stale pixels
/// after an edit.
pub fn pieces_equal_the_whole(make: Make) {
    let mut rig = make();
    let mut rng = Rng::new(0xe6);
    let picture = Picture::text(PICTURE);
    for sigma in [
        [2.0; 2],
        [4.9; 2],
        [7.0; 2],
        [12.0; 2],
        [3.0, 30.0],
        [45.0; 2],
    ] {
        let kernel = kernel(sigma);
        let region = region(kernel, PICTURE);
        let whole = vec![vec![Texels(region)]];
        let want = blurred(&mut rig, &picture, kernel, region, &whole, [0; 4]);
        for round in 0..2 {
            // A grid of random lines, its cells in random order.
            let mut cuts = |from: i32, to: i32| {
                let mut cuts = vec![from, to];
                cuts.extend((0..3).map(|_| rng.range(from.into(), to.into()) as i32));
                cuts.sort_unstable();
                cuts
            };
            let (xs, ys) = (cuts(region.x0, region.x1), cuts(region.y0, region.y1));
            let mut cells = Vec::new();
            for y in ys.windows(2) {
                for x in xs.windows(2) {
                    let cell = PixelRect::new(x[0], y[0], x[1], y[1]);
                    if !cell.is_empty() {
                        cells.push(Texels(cell));
                    }
                }
            }
            rng.shuffle(&mut cells);
            let calls: Vec<_> = cells.chunks(1 + round).map(<[_]>::to_vec).collect();
            let spare = std::array::from_fn(|_| rng.range(1, 9) as i32);
            let got = blurred(&mut rig, &picture, kernel, region, &calls, spare);
            assert!(got == want, "sigma {sigma:?}, pieces {round}");
        }
    }
}

/// Soft shadows as an interface has them, and at the ends of what may be
/// asked: corners round and sharp, a disc, a sliver, sigma 0.3 to 80,
/// places at fractions and before the image's first texel.
fn shadow_jobs(rig: &mut Rig) -> Vec<(ShadowJob, [u32; 2])> {
    let shapes: [([f64; 2], f64, f64); 10] = [
        ([400.0, 300.0], 18.0, 8.0),
        ([400.0, 300.0], 0.0, 20.0),
        ([60.0, 60.0], 30.0, 4.99),
        ([0.5, 90.0], 0.25, 3.0),
        ([200.0, 40.0], 12.0, 1.0),
        ([64.0, 48.0], 6.0, 0.3),
        ([320.0, 200.0], 22.0, 5.0),
        ([30.0, 20.0], 10.0, 80.0),
        ([900.0, 10.0], 5.0, 33.0),
        ([123.4, 56.7], 8.9, 12.3),
    ];
    let mut jobs = Vec::new();
    for (i, (size, radius, sigma)) in shapes.into_iter().enumerate() {
        let level = working_level(sigma) as u8;
        let texel = f64::from(1u32 << level);
        let margin = f64::from(reach(sigma));
        let corner = if i % 4 == 3 {
            [-7.3, 5.5]
        } else {
            [margin + i as f64 / 11.0, margin + 0.996]
        };
        let texels = [0, 1].map(|k| ((corner[k] + size[k] + margin) / texel).ceil() as u32);
        // What enlarging adds (step e5): nothing at m = 0.
        let adds = if level == 0 {
            0.0
        } else {
            texel * texel / 6.0 + 1.0 / 12.0
        };
        let job = ShadowJob {
            image: rig.image(texels, ImageKind::Coverage),
            corner,
            size,
            radius,
            sigma: (sigma * sigma - adds).sqrt(),
            level,
        };
        jobs.push((job, texels));
    }
    jobs
}

/// The coverages that one call makes of [`shadow_jobs`].
pub fn shadows(rig: &mut Rig) -> Vec<Vec<[u8; 4]>> {
    let jobs = shadow_jobs(rig);
    let start = rig.log();
    let asked: Vec<ShadowJob> = jobs.iter().map(|(job, _)| *job).collect();
    rig.with(|on| on.shadows(&asked)).unwrap();
    let log = rig.log().since(&start);
    assert_eq!(
        (log.shadow_passes, log.passes()),
        (1, 1),
        "one pass for all"
    );
    assert_eq!(
        log.dispatches,
        u64::from(rig.is_gpu()),
        "one dispatch for all"
    );
    jobs.iter()
        .map(|(job, size)| {
            let texels = rig.texels(job.image, *size);
            rig.release_image(job.image);
            texels
        })
        .collect()
}

/// The blurs whose bytes are compared between the GPU and the CPU, with
/// text of `size` pixels in them. The first texels are left of the origin
/// and above it.
pub fn blurs(rig: &mut Rig, size: [u32; 2]) -> Vec<([f64; 2], Vec<[u8; 4]>)> {
    let picture = Picture::text(size);
    let sigmas = [
        [1.0; 2],
        [4.99; 2],
        [8.0; 2],
        [20.0; 2],
        [30.0, 3.0],
        [80.0; 2],
    ];
    let one = |sigma| {
        let kernel = kernel(sigma);
        let region = region(kernel, size);
        let whole = [vec![Texels(region)]];
        let got = blurred(rig, &picture, kernel, region, &whole, [2, 3, 1, 0]);
        (sigma, got)
    };
    sigmas.map(one).to_vec()
}

/// P1 and P2 by the counters, exactly, on a surface with room for all.
///
/// Choice: moving kept texels to another image, when the region needed
/// passes a multiple of 16 texels, is counted apart (`PassLog::copies`):
/// design/022 has no word for it.
///
/// Catches: the input rendered again when only sigma changes; all of it
/// rendered for an edit, or for the strip a larger sigma lacks; a pass at
/// rest, for a fade or for a move by whole pixels; a pass a rect.
pub fn passes_are_counted(make: Make) {
    let mut desk = Desk::new(make(), SurfaceSize::new(330, 260));
    let gpu = u64::from(desk.rig.is_gpu());
    // m = 3 at sigma 20 to 39.9; the output stays inside the surface.
    let mut blur = marks(Blur::new(1, [112, 98], 24.0));
    let made = desk.show(&[blur.clone()], "first").log;
    let passes = |l: &PassLog| (l.fragment_renders, l.halvings, l.blurs, l.shadow_passes);
    assert_eq!(passes(&made), (1, 3, 2, 0), "P1: a miss is m + 3");
    assert_eq!(made.dispatches, 5 * gpu, "a dispatch a pass");
    assert_eq!(made.copies, 0);
    let whole = made.fragment_tiles;

    let free = |log: PassLog, what: &str| {
        let nothing = PassLog {
            scratch_bytes: log.scratch_bytes,
            ..PassLog::default()
        };
        assert_eq!(log, nothing, "P2: {what}");
    };
    let shown = desk.show(&[blur.clone()], "at rest");
    free(shown.log, "at rest");
    assert_eq!(shown.damage, [], "at rest nothing is damaged");
    for opacity in [250, 120, 1, 255] {
        blur.opacity = opacity;
        free(desk.show(&[blur.clone()], "fade").log, "opacity");
    }
    for by in [[1, 0], [7, -5], [-20, 9], [0, 12]] {
        blur.origin = [blur.origin[0] + by[0], blur.origin[1] + by[1]];
        free(desk.show(&[blur.clone()], "move").log, "a move");
    }

    for sigma in [23.0, 20.0] {
        blur.sigma = [sigma; 2];
        let log = desk.show(&[blur.clone()], "less sigma").log;
        assert_eq!(passes(&log), (0, 3, 2, 0), "P1: sigma alone is m + 2");
        assert_eq!(log.fragment_tiles, 0, "sigma {sigma}");
    }
    blur.sigma = [24.0; 2];
    let log = desk.show(&[blur.clone()], "more sigma").log;
    assert_eq!(passes(&log), (1, 3, 2, 0), "the strip that is missing");
    assert!(
        log.fragment_tiles < whole,
        "{} tiles of {whole} for a strip",
        log.fragment_tiles
    );

    blur.mark_mut(2).at = [13, 30];
    let log = desk.show(&[blur], "an edit").log;
    assert_eq!(passes(&log), (1, 3, 2, 0), "P1: an edit");
    // 5 by 24 pixels and one around them: at most 2 by 3 tiles.
    assert!(
        (1..=6).contains(&log.fragment_tiles),
        "{} tiles for a small edit",
        log.fragment_tiles
    );
    desk.close();
}

/// `v` down and `w` up to a multiple of `by`.
fn rounded_out(v: i32, w: i32, by: i32) -> [i32; 2] {
    [v.div_euclid(by) * by, -(-w).div_euclid(by) * by]
}

/// P4: the images held are the visible output's texels grown by 1, and by
/// ⌈reach / 2^m⌉ more at full size, each rounded out to multiples of 16
/// from the origin, over places cut by the surface and by a clip, one
/// after the other in one desk; what is held in all is their bytes.
///
/// Choices. The input's texels are pixels, so it is rounded to 16 pixels,
/// not to 16 of the grid's texels (512 pixels at m = 5). P4's bound on
/// scratch does not hold as written: the first direction's result is as
/// large as the output one way and as the halved input the other, which
/// "one more level one" leaves out. For a box of 400 x 10 pixels at sigma
/// 4.9 that is 432 x 72 = 31,104 texels, where P4 allows 29,232 in all.
/// Here that result takes the place of the "one more level one".
///
/// Catches: an image as large as the uncut subtree; one that never shrinks;
/// scratch of 32-bit floats, or one kept for each blur.
pub fn targets_are_as_small_as_said(make: Make) {
    let size = SurfaceSize::new(300, 220);
    let all = (0, 0, size.width as i32, size.height as i32);
    let mut desk = Desk::new(make(), size);
    let mut most_scratch = 0;
    let cases: [([f64; 2], [i32; 2], Rect); 8] = [
        ([4.0; 2], [40, 60], ALL),
        ([4.0; 2], [40, 60], Rect::new(60, 70, 91, 85)),
        ([4.0; 2], [-70, 200], ALL),
        ([11.0; 2], [90, 80], ALL),
        ([11.0; 2], [90, 80], Rect::new(0, 100, 300, 140)),
        ([26.0; 2], [250, -30], ALL),
        ([3.0, 21.0], [100, 80], ALL),
        ([85.0; 2], [100, 80], Rect::new(130, 90, 180, 120)),
    ];
    for (sigma, origin, clip) in cases {
        let what = format!("sigma {sigma:?}, origin {origin:?}, clip {clip:?}");
        let mut blur = marks(Blur::new(1, origin, 1.0));
        blur.sigma = sigma;
        blur.clip = clip;
        let shown = desk.show(&[blur], &what);
        assert_eq!(shown.drawn[&1], Draw::Effect);

        let level = working_level(sigma[0].min(sigma[1]));
        let texel = 1i32 << level;
        // (from, to) on each axis; the marks' rasters are 100 by 60 pixels
        // and one more on each side.
        let axis = |i: usize| {
            let (from, to, clip, surface) = [
                (-1, 101, (clip.x0, clip.x1), (all.0, all.2)),
                (-1, 61, (clip.y0, clip.y1), (all.1, all.3)),
            ][i];
            let far = reach(sigma[i]) as i32;
            let from = (origin[i] + from - far).max(clip.0).max(surface.0) - origin[i];
            let to = (origin[i] + to + far).min(clip.1).min(surface.1) - origin[i];
            let [a, b] = rounded_out(from, to, texel).map(|v| v / texel);
            let r = (far + texel - 1) / texel;
            let output = rounded_out(a - 1, b + 1, 16);
            let input = [a - 1 - r, b + 1 + r].map(|v| v * texel);
            let input = rounded_out(input[0], input[1], 16.max(texel));
            let first = b - a + 2 + 2 * r;
            (output[1] - output[0], input[1] - input[0], first)
        };
        let [x, y] = [axis(0), axis(1)];
        let held = desk.kept.held(NodeId(1));
        let sides = |i: Option<HeldImage>| i.map(|i| i.size.map(|v| v as i32));
        assert_eq!(sides(held.output), Some([x.0, y.0]), "level one, {what}");
        assert_eq!(sides(held.input), Some([x.1, y.1]), "level two, {what}");
        let area = |a: i32, b: i32| a as u64 * b as u64;
        let bytes = 4 * (area(x.0, y.0) + area(x.1, y.1));
        assert_eq!(desk.kept.bytes(), bytes, "bytes held, {what}");
        // A direction's result may be rounded out to 16 as well.
        let up = |v: i32| (v + 15) / 16 * 16 + 16;
        let first = area(up(x.2), y.0).max(area(x.0, up(y.2)));
        most_scratch = most_scratch.max(8 * (first + area(x.1, y.1) / 3));
        let scratch = shown.log.scratch_bytes;
        assert!(scratch > 0, "scratch is counted");
        assert!(
            scratch <= most_scratch,
            "{scratch} over {most_scratch}, {what}"
        );
    }
    desk.close();
}

/// A blur with marks at (70, 50) that has a blur in it, sigma 6 and 4.
fn nested() -> Blur {
    let inner = Blur::new(2, [60, 10], 4.0)
        .mark([0, 0], [50, 30], Color::new(255, 200, 0, 255))
        .mark([5, 5], [6, 20], Color::new(0, 0, 90, 255));
    marks(Blur::new(1, [40, 40], 6.0)).inside(inner)
}

const STAGE: SurfaceSize = SurfaceSize::new(200, 150);

/// Section 4's first stale case: a parameter that comes back, with m the
/// same (10 and 12) and not (10 and 4), after nothing else changed and
/// after an edit made under the other one.
///
/// Catches: an output found good because its sigma matches the last but
/// one frame's; an input's damage cleared by a frame that did not read it.
pub fn a_parameter_returns(make: Make) {
    let mut desk = Desk::new(make(), STAGE);
    let mut blur = marks(Blur::new(1, [40, 40], 10.0));
    desk.show(&[blur.clone()], "first");
    for (i, other) in [12.0, 4.0, 12.0, 4.0].into_iter().enumerate() {
        blur.sigma = [other; 2];
        desk.show(&[blur.clone()], "the other sigma");
        if i >= 2 {
            blur.mark_mut(2).color = Color::new(0, 255, 40 * i as u8, 255);
            desk.show(&[blur.clone()], "an edit under it");
        }
        blur.sigma = [10.0; 2];
        desk.show(&[blur.clone()], &format!("back from {other}, {i}"));
    }
    desk.close();
}

/// Section 4's second: hidden, by each of the four ways, and changed while
/// it is. A small edit costs a part of the input when it returns; one over
/// half of it lets the input go; and so does pressure, after which what
/// returns is right.
///
/// Catches: damage under a hidden effect forgotten; level two dropped with
/// the damage that level one still owes; a hidden blur let go of at once.
pub fn hidden_and_changed(make: Make) {
    let mut desk = Desk::new(make(), STAGE);
    let mut blur = marks(Blur::new(1, [40, 40], 6.0));
    // So that the big mark is over half of the input.
    blur.clip = Rect::new(60, 50, 120, 80);
    let whole = desk.show(&[blur.clone()], "first").log.fragment_tiles;
    type Hide = fn(&mut Blur, &mut Desk);
    let ways: [(&str, Hide); 4] = [
        ("hidden", |b, _| b.visible = false),
        ("scrolled off", |b, _| b.origin[0] += 900),
        ("opacity 0", |b, _| b.opacity = 0),
        ("fallen back", |_, desk| desk.limits.display_areas = 0),
    ];
    let mut now = blur;
    for (i, (way, hide)) in ways.into_iter().enumerate() {
        for (edit, pressure) in [
            ("no", false),
            ("a small", false),
            ("a big", false),
            ("a small", true),
        ] {
            let what = format!("{way}, {edit} edit, pressure {pressure}");
            let mut away = now.clone();
            hide(&mut away, &mut desk);
            desk.show(&[away.clone()], &what);
            match edit {
                "a small" => away.mark_mut(2).at[1] = 28 + 2 * i as i32 + i32::from(pressure),
                "a big" => away.mark_mut(0).color = Color::new(200, 30 + i as u8, 80, 255),
                _ => {}
            }
            now.items.clone_from(&away.items);
            desk.free = if pressure { 0 } else { u64::MAX };
            desk.show(&[away], &what);
            desk.free = u64::MAX;
            desk.limits = roomy();
            let log = desk.show(&[now.clone()], &format!("{what}, back")).log;
            match (edit, pressure) {
                ("no", _) => assert_eq!(log.passes(), 0, "{what}: all is kept"),
                ("a small", false) => assert!(
                    log.fragment_renders == 1 && log.fragment_tiles < whole / 2,
                    "{what}: {} tiles of {whole}",
                    log.fragment_tiles
                ),
                _ => assert_eq!(log.fragment_renders, 1, "{what}"),
            }
        }
    }
    desk.close();
}

/// Section 4's third: a nested blur is cut by the outer one's clip, changes
/// beyond the cut, and is scrolled into view; and the scroll under a clip
/// alone, which renders the strip that comes in and no more.
///
/// Catches: a level valid over the uncut region though only a part was
/// made; an inner blur cut to the outer's output and not to its input;
/// damage beyond the cut lost; all of the input rendered for a scroll.
pub fn cut_then_scrolled(make: Make) {
    let mut desk = Desk::new(make(), STAGE);
    let mut outer = nested();
    let window = Rect::new(20, 20, 84, 120);
    outer.clip = window;
    desk.show(&[outer.clone()], "cut");
    // The inner blur is at 100 to 150, the cut at 84.
    outer.blur_mut(4).mark_mut(0).color = Color::new(255, 0, 255, 255);
    outer.blur_mut(4).sigma = [5.0; 2];
    desk.show(&[outer.clone()], "changed beyond the cut");
    for by in [-3, -14, -30, 11, -40, 60] {
        outer.origin[0] += by;
        desk.show(&[outer.clone()], &format!("scrolled by {by}"));
    }
    outer.clip = ALL;
    desk.show(&[outer.clone()], "the clip gone");
    outer.blur_mut(4).clip = Rect::new(50, 0, 80, 100);
    desk.show(&[outer.clone()], "the inner one cut");
    outer.blur_mut(4).clip = Rect::new(75, 0, 120, 100);
    desk.show(&[outer], "the inner one cut elsewhere");

    // A long list under a window, a strip at a time.
    let mut list = Blur::new(7, [10, 20], 4.0);
    for i in 0..40 {
        let color = Color::new(6 * i as u8, 250 - 6 * i as u8, 90, 255);
        list = list.mark([0, 14 * i], [110, 9], color);
    }
    list.clip = Rect::new(10, 20, 130, 130);
    desk.show(&[], "nothing");
    let whole = desk.show(&[list.clone()], "a list").log.fragment_tiles;
    for i in 0..6 {
        list.origin[1] -= 5;
        let log = desk.show(&[list.clone()], &format!("list {i}")).log;
        assert!(
            2 * log.fragment_tiles < whole,
            "{} tiles of {whole} for a strip",
            log.fragment_tiles
        );
    }
    desk.close();
}

/// Section 4's fourth: the inner blur, the outer one and both fall back and
/// return, with nothing changed, with edits inside and with edits outside
/// the inner one, so that a level holds the inner blur drawn one way while
/// it is shown the other.
///
/// Catches: a verdict that is not part of what the outer level was made
/// from; an edit under a fallback not owed to the levels kept.
pub fn fallbacks_come_and_go(make: Make) {
    let mut desk = Desk::new(make(), STAGE);
    let mut scene = nested();
    // Both drawn; the outer one alone, which is served first; neither; and
    // the inner one alone, whose bytes fit where the outer one's do not. The
    // passes are the root's own limit: the outer one, at sigma 6 and m = 1,
    // has 4, and the inner one, at sigma 4 and m = 0, has 3.
    let [both, outer, none, inner] = [(7, 1000), (4, 1000), (0, 1000), (7, 1)];
    let mut met = BTreeMap::new();
    let mut n = 0u8;
    for edit in ["no", "inside", "outside"] {
        for room in [
            both, outer, both, none, both, inner, outer, none, inner, both,
        ] {
            n += 1;
            match edit {
                "inside" => scene.blur_mut(4).mark_mut(1).color = Color::new(n, 0, 90, 255),
                "outside" => scene.mark_mut(1).color = Color::new(250, n, 250, 255),
                _ => {}
            }
            desk.limits.passes = Some(room.0);
            desk.limits.display_areas = room.1;
            let shown = desk.show(&[scene.clone()], &format!("{edit} edit, {room:?}, {n}"));
            *met.entry(format!("{:?}", shown.drawn)).or_insert(0) += 1;
        }
    }
    assert_eq!(met.len(), 4, "each of the four is met: {met:?}");
    desk.close();
}

/// P8 over random scenes: three blurs, one in another, with edits inside,
/// hide and show, fades, sigma, clips, moves and scrolls under them, scales
/// and fractions, blurs that come and go, pressure on the allowance and on
/// what is kept, and levels dropped alone. Every kind of step is met and so
/// is a frame from what is kept.
///
/// Catches: what the sequences above do not name.
pub fn random_sequences(make: Make, seeds: std::ops::Range<u64>, frames: usize) {
    let (mut hits, mut parts) = (0, 0);
    let mut verdicts = BTreeMap::new();
    for seed in seeds {
        let mut rng = Rng::new(0xb1e5_0000 + seed);
        let mut desk = Desk::new(make(), STAGE);
        let mut scene = vec![
            nested(),
            Blur::new(3, [110, 70], 3.0).mark([0, 0], [40, 40], Color::new(20, 20, 20, 90)),
        ];
        let mut whole = 0;
        for f in 0..frames {
            let mut what = format!("seed {seed}, frame {f}");
            for _ in 0..1 + rng.below(2) {
                let step = step(&mut rng, &mut desk, &mut scene);
                what = format!("{what}, {step}");
            }
            let shown = desk.show(&scene, &what);
            let effect = shown.drawn.values().any(|d| *d == Draw::Effect);
            whole = whole.max(shown.log.fragment_tiles);
            hits += u32::from(effect && shown.log.passes() == 0);
            parts += u32::from(shown.log.passes() > 0 && 4 * shown.log.fragment_tiles < whole);
            for (id, draw) in &shown.drawn {
                *verdicts.entry((*id, format!("{draw:?}"))).or_insert(0u32) += 1;
            }
        }
        desk.close();
    }
    eprintln!("{hits} frames from what is kept, {parts} with little made, {verdicts:?}");
    assert!(hits > 0 && parts > 0, "{hits} hits, {parts} partial");
    // Each of the three is met with its effect, without it and not at all.
    assert_eq!(verdicts.len(), 9, "{verdicts:?}");
}

/// One random change of the scene or of its conditions, and its name.
fn step(rng: &mut Rng, desk: &mut Desk, scene: &mut Vec<Blur>) -> String {
    let bits = rng.next_u64().to_le_bytes();
    let color = |b: [u8; 8]| Color::new(b[0], b[1], b[2], 255);
    let kind = rng.below(14);
    if kind >= 11 {
        return match kind {
            11 => {
                desk.limits.display_areas = [1000, 4, 2, 1][rng.below(4)];
                format!("{} areas", desk.limits.display_areas)
            }
            12 => {
                desk.free = [u64::MAX, 60_000, 0][rng.below(3)];
                format!("{} bytes free", desk.free)
            }
            _ => {
                let level = [Level::Input, Level::Output][rng.below(2)];
                let node = NodeId(1 + rng.below(3) as u64);
                let kept = &mut desk.kept;
                desk.rig
                    .with(|on| kept.drop_level(on, node, level))
                    .unwrap();
                format!("{level:?} of {node:?} dropped")
            }
        };
    }
    if kind == 10 {
        // The last blur leaves, or it comes back.
        if scene.len() == 2 {
            scene.pop();
            return "the last blur left".into();
        }
        scene.push(Blur::new(3, [60, 20], 8.0).mark([0, 0], [70, 30], color(bits)));
        return "a blur came".into();
    }
    let which = rng.below(scene.len() + 1);
    let blur = if which == scene.len() {
        scene[0].blur_mut(4)
    } else {
        &mut scene[which]
    };
    let marks: Vec<usize> = (0..blur.items.len())
        .filter(|i| matches!(blur.items[*i], Item::Mark(_)))
        .collect();
    let mark = marks[rng.below(marks.len())];
    let change = match kind {
        0 => "rest",
        1 => {
            blur.mark_mut(mark).color = color(bits);
            "a colour"
        }
        2 => {
            let at = &mut blur.mark_mut(mark).at;
            *at = [
                at[0] + rng.range(-6, 6) as i32,
                at[1] + rng.range(-6, 6) as i32,
            ];
            "a mark moved"
        }
        3 => {
            blur.visible = !blur.visible;
            "hide or show"
        }
        4 => {
            blur.opacity = [0, 90, 200, 255][rng.below(4)];
            "opacity"
        }
        5 => {
            blur.sigma = [
                [0.1; 2],
                [2.2; 2],
                [4.9; 2],
                [5.1; 2],
                [9.0; 2],
                [10.5; 2],
                [3.0, 9.0],
            ][rng.below(7)];
            "sigma"
        }
        6 => {
            let [x, y] = [rng.range(-20, 120) as i32, rng.range(-20, 90) as i32];
            let cut = Rect::new(x, y, x + 60, y + 50);
            blur.clip = if rng.below(3) == 0 { ALL } else { cut };
            "clip"
        }
        7 | 8 => {
            let origin = &mut blur.origin;
            origin[0] = (origin[0] + rng.range(-25, 25) as i32).clamp(-60, 160);
            origin[1] = (origin[1] + rng.range(-25, 25) as i32).clamp(-60, 110);
            "a scroll"
        }
        _ => {
            blur.scale = [1.0, 1.0, 0.75, 1.3][rng.below(4)];
            blur.fraction = [[0.0; 2], [0.25, 0.5]][rng.below(2)];
            "scale and fraction"
        }
    };
    format!("{change} of {}", blur.id)
}

/// A blur that falls back, for lack of room, for its depth or because no
/// image can hold it, and one whose sigma is too small are drawn as their
/// content, byte for byte as a scene with no effect in it, clips and
/// opacities included; and no image is held for them.
///
/// Choice: a node scaled so that sigma is small on the surface is "too
/// small" as well (`least_sigma` counts texels of the target).
///
/// Catches: a fallback that drops the node's opacity or its clip, or
/// places what is in it from the wrong origin; a panic at a sigma without
/// measure.
pub fn a_fallback_is_no_effect(make: Make) {
    let mut desk = Desk::new(make(), STAGE);
    let mut scene = nested();
    scene.opacity = 180;
    scene.clip = Rect::new(45, 30, 170, 95);
    scene.blur_mut(4).opacity = 90;
    scene.blur_mut(4).clip = Rect::new(55, 15, 100, 38);
    type Set = fn(&mut Desk, &mut Blur);
    let ways: [(&str, Set); 5] = [
        ("no room", |desk, _| desk.limits.display_areas = 0),
        ("no depth", |desk, _| desk.limits.depth = 0),
        ("sigma 0", |_, b| {
            b.sigma = [0.0; 2];
            b.blur_mut(4).sigma = [0.29; 2];
        }),
        ("sigma small by scale", |_, b| {
            (b.scale, b.sigma) = (0.5, [0.5; 2]);
            (b.blur_mut(4).scale, b.blur_mut(4).sigma) = (0.5, [0.1; 2]);
        }),
        ("sigma without measure", |_, b| {
            b.sigma = [1e12; 2];
            b.blur_mut(4).sigma = [f64::MAX; 2];
        }),
    ];
    for (way, set) in ways {
        desk.limits = roomy();
        let mut blur = scene.clone();
        set(&mut desk, &mut blur);
        let shown = desk.show(&[blur.clone()], way);
        let input = BTreeMap::from([(1, Draw::Input), (2, Draw::Input)]);
        assert_eq!(shown.drawn, input, "{way}");
        assert_eq!(shown.log.passes(), 0, "{way}");
        assert_eq!(desk.kept.bytes(), 0, "{way}");
        let plain = desk.without_effects(&[blur]);
        desk.expect(&plain, way);
    }
    // What no image can hold is not honoured, whatever the allowance.
    desk.limits = roomy();
    let verdicts = desk.verdicts(&[marks(Blur::new(1, [0, 0], 1e12))]);
    let not_honoured = Verdict::FallsBack(Reason::Transform);
    assert_eq!(verdicts, [(NodeId(1), not_honoured)]);
    desk.close();
}

/// A call that fails, each of the calls of a frame in turn, leaves nothing
/// that counts as made: the next frame, of the same scene and of another,
/// is right, and its damage covers what the failed one would have changed.
///
/// Catches: a level recorded as made before its passes ran; damage given
/// with an error and lost.
pub fn a_failed_pass_is_not_kept(make: Make) {
    let mut desk = Desk::new(make(), STAGE);
    let mut scene = nested();
    desk.show(&[scene.clone()], "first");
    let mut failed = 0;
    for (round, resigns) in [(0u8, false), (1, true)] {
        // Two fragments and two blurs; any copies come on top.
        for call in 0..4 {
            scene.mark_mut(1).color = Color::new(250, 60 * call as u8, 100 * round, 255);
            let shade = Color::new(255, 60 * call as u8, 100 * round, 255);
            scene.blur_mut(4).mark_mut(0).color = shade;
            scene.sigma = [[6.0; 2], [7.0; 2]][usize::from(round)];
            let mut tried = scene.clone();
            if resigns {
                // Then the frame after the failed one is another.
                tried.origin[0] += 30;
            }
            desk.rig.watch.fail_after = Some(call);
            failed += u32::from(desk.take(&[tried]).is_err());
            desk.rig.watch.fail_after = None;
            desk.show(&[scene.clone()], &format!("call {call} failed, {resigns}"));
        }
    }
    assert_eq!(failed, 8, "every call told to fail did");
    desk.close();
}
