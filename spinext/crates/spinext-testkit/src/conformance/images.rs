// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Check 15: frames with images (R47 item 12: R49, R50, R38, P7 to P9).

use std::collections::BTreeMap;

use spinext_core::limits::{
    MAX_IMAGE_DIMENSION, MAX_IMAGE_TEXELS, MAX_PAINT_ENLARGEMENT, MAX_PAINT_ORIGIN,
    SUBPIXELS_PER_PIXEL,
};
use spinext_core::{
    Color, Error, FillRule, Frame, Group, GroupClip, ImageDesc, ImageId, ImageKind, Instance,
    Paint, PreparedFill, RasterId, Rect, Renderer, Segment, SurfaceSize, Target, TexelRect,
    TileSize,
};

use super::{
    Check, PrepareFn, Recorder, Report, Rng, in_d_t, observe_coverage, rasterize, release, render,
};
use crate::compare::compare_exact;
use crate::fixtures::{self, FrameImageCase};
use crate::generate::{self, ImageSequence};
use crate::image_scene::{ImageContent, ImageSceneDesc, footprint, random_write_rect};
use crate::scene::{FillId, div255};

/// Subpixels per pixel.
const S: i32 = SUBPIXELS_PER_PIXEL;

/// Every pixel: a clip rectangle that clips nothing.
const EVERYWHERE: Rect = Rect::new(-(1 << 20), -(1 << 20), 1 << 20, 1 << 20);

/// A renderer that can also render a frame into an image it holds (R7:
/// "A render into an image"). `spinext-core`'s trait has no such method:
/// only `metal` has one (design/024 section 2), and its tests implement
/// this trait for it.
pub trait RendersIntoImages: Renderer {
    /// Renders `frame` into `image` with tile size `tile`, as
    /// [`Renderer::render`] renders it into a target that holds the
    /// image's texels, with `damage` in place of the frame's own damage.
    /// The render need not have completed when this returns.
    ///
    /// Fails as [`spinext_core::validate_frame_with_images`] does, and
    /// with [`Error::UnknownImage`] with no paint,
    /// [`Error::ImageSizeMismatch`], [`Error::RenderIntoCoverage`] or
    /// [`Error::PaintReadsTarget`]; the image is then unchanged.
    fn render_into_image(
        &mut self,
        frame: &Frame,
        tile: TileSize,
        damage: &[Rect],
        image: ImageId,
    ) -> Result<(), Error>;
}

/// Check 15: frames with images.
///
/// - R50, R38, R37: every image fixture
///   ([`fixtures::frame_image_cases`]) with each tile size, byte for
///   byte, with its own damage.
/// - R44: every image fixture whose damage covers the surface, rendered
///   again with seeded damage: F on D_T and the previous bytes elsewhere.
/// - P7 ([`p7_cases`]): at m = 0 the texel's bytes, after R50's last two
///   steps, over an opaque instance: both kinds, painted opaque and not,
///   texels that break R5, a source inside an atlas, footprints past each
///   edge of the surface.
/// - P8 ([`p8_cases`]): a group against an image that holds its buffer, at
///   every pixel where the group's factor is not 255.
/// - P9 ([`p9_cases`]): a paint whose origin moves by whole pixels, at
///   every m.
/// - R46 on where texels are ([`atlas_cases`], [`far_origin_cases`]): a
///   source inside an atlas against the same texels alone; two paints of
///   one image against two images; a source 8192 texels wide drawn from
///   the farthest origin against the few texels the surface shows.
/// - R46 on what is kept ([`changed_alone`]): a paint of which one part
///   changes from the frame before.
/// - R49 and R46 on writes ([`texel_cases`]): a new image reads zero, also
///   after a release; texels not written stay zero; rectangles written in
///   any order, overlapping, between renders, read as the last write of
///   each texel; ids are never reused; releasing an image leaves the
///   others.
/// - R7 ([`write_errors`], [`paint_errors`], [`limit_cases`]): every error
///   of the image rows and text; each leaves every image and the target
///   unchanged, shown by a render after it; a frame's paints are checked
///   in R7's order; values at each limit are accepted.
/// - R44, R45 and R46 on generated scenes ([`generated_scenes`]) and
///   sequences ([`generated_sequences`]): damage-only renders, tile sizes,
///   images written in pieces against written whole, kept over frames
///   against made again.
///
/// The fills of the generated scenes are prepared with `prepare`. A
/// renderer that holds no images fails wherever this check makes an
/// image, with [`Error::NoImages`], and nowhere else.
pub fn check_images(prepare: PrepareFn, r: &mut dyn Renderer) -> Report {
    let mut rec = Recorder::new(Check::Images);
    run(&mut rec, prepare, r);
    rec.finish()
}

/// [`check_images`], and generated frames byte-identical to `cpu`'s (R47
/// item 12, [`equals_cpu`]). For every renderer but `cpu` itself.
pub fn check_images_against(
    prepare: PrepareFn,
    r: &mut dyn Renderer,
    cpu: &mut dyn Renderer,
) -> Report {
    let mut rec = Recorder::new(Check::Images);
    run(&mut rec, prepare, r);
    equals_cpu(&mut rec, prepare, r, cpu);
    rec.finish()
}

fn run(rec: &mut Recorder, prepare: PrepareFn, r: &mut dyn Renderer) {
    image_fixtures(rec, r);
    p7_cases(rec, r);
    p8_cases(rec, r);
    p9_cases(rec, r);
    atlas_cases(rec, r);
    changed_alone(rec, r);
    far_origin_cases(rec, r);
    texel_cases(rec, r);
    write_errors(rec, r);
    paint_errors(rec, r);
    limit_cases(rec, r);
    generated_scenes(rec, prepare, r);
    generated_sequences(rec, prepare, r);
}

// ------------------------------------------------------------------ helpers

// `noise`, `seeded_damage`, `rects`, `instance` and `with_d_t` are copies
// of `clips.rs`'s, which this check leaves as it is, as that file's copies
// of `frames.rs`'s are.

/// A previous target with recognisable, seeded bytes.
fn noise(size: SurfaceSize, seed: u64) -> Target {
    let mut rng = Rng::new(seed);
    let bytes = (0..size.width as usize * size.height as usize * 4)
        .map(|_| rng.next_u64() as u8)
        .collect();
    Target::from_bytes(size, bytes)
}

/// Seeded damage rectangles, some empty, some past the surface.
fn seeded_damage(rng: &mut Rng, size: SurfaceSize) -> Vec<Rect> {
    let (w, h) = (i64::from(size.width), i64::from(size.height));
    (0..rng.range(1, 4))
        .map(|_| {
            let (x0, y0) = (rng.range(-5, w + 1), rng.range(-5, h + 1));
            Rect::new(
                x0 as i32,
                y0 as i32,
                (x0 + rng.range(-1, w)) as i32,
                (y0 + rng.range(-1, h)) as i32,
            )
        })
        .collect()
}

/// `previous` with the pixels of D_T for `damage` taken from `full`.
fn with_d_t(previous: &Target, full: &Target, damage: &[Rect], tile: TileSize) -> Target {
    let size = previous.size();
    let mut out = previous.clone();
    for y in 0..size.height {
        for x in 0..size.width {
            if in_d_t(damage, tile, size, x.into(), y.into()) {
                out.set_pixel(x, y, full.pixel(x, y));
            }
        }
    }
    out
}

/// The clockwise rectangle with corners (x0, y0) and (x1, y1) in
/// subpixels, under NonZero.
fn rect_fill(x0: i32, y0: i32, x1: i32, y1: i32) -> PreparedFill {
    PreparedFill {
        segments: vec![
            Segment::new(x0, y0, x1, y0),
            Segment::new(x1, y0, x1, y1),
            Segment::new(x1, y1, x0, y1),
            Segment::new(x0, y1, x0, y0),
        ],
        rule: FillRule::NonZero,
    }
}

/// A rectangle whose coverage is 255 at every pixel of the surfaces used
/// here, also when placed a few pixels off: [-16, 112) both ways.
fn cover_fill() -> PreparedFill {
    rect_fill(-16 * S, -16 * S, 112 * S, 112 * S)
}

fn instance(raster: RasterId, color: Color, group: u32) -> Instance {
    Instance {
        raster,
        dx: 0,
        dy: 0,
        color,
        opacity: 255,
        clip: EVERYWHERE,
        group,
    }
}

/// How an image's texels are written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Upload {
    /// One write of the whole image.
    Whole,
    /// Some writes of other bytes, then the image cut into rectangles
    /// written in a seeded order.
    Pieces(u64),
}

/// The random bytes of a write of `rect`.
fn random_rows(rng: &mut Rng, desc: ImageDesc, rect: TexelRect) -> Vec<u8> {
    let n = (rect.u1 - rect.u0) as usize * (rect.v1 - rect.v0) as usize * desc.kind.texel_bytes();
    (0..n).map(|_| rng.next_u64() as u8).collect()
}

/// The image cut into rectangles R7 lets be written, in a seeded order.
fn pieces(rng: &mut Rng, desc: ImageDesc) -> Vec<TexelRect> {
    let step = match desc.kind {
        ImageKind::Color => 1,
        ImageKind::Coverage => 4,
    };
    let mut cuts = |n: u32, step: u32| {
        let mut at = vec![0];
        at.extend(
            (1..n)
                .filter(|v| v % step == 0)
                .filter(|_| rng.below(3) == 0),
        );
        at.push(n);
        at
    };
    let (us, vs) = (cuts(desc.width, step), cuts(desc.height, 1));
    let mut out: Vec<TexelRect> = vs
        .windows(2)
        .flat_map(|v| {
            us.windows(2)
                .map(|u| TexelRect::new(u[0], v[0], u[1], v[1]))
        })
        .collect();
    rng.shuffle(&mut out);
    out
}

/// Writes `bytes` to `rect`, recording a failure under `rule` on error.
fn write(
    rec: &mut Recorder,
    r: &mut dyn Renderer,
    rule: &'static str,
    case: &str,
    id: ImageId,
    rect: TexelRect,
    bytes: &[u8],
) -> bool {
    match r.write_image(id, rect, bytes) {
        Ok(()) => true,
        Err(e) => {
            rec.fail(rule, case, "the write succeeds", format!("error: {e}"));
            false
        }
    }
}

/// Makes an image of `desc`, recording a failure under R49 on error.
fn create(
    rec: &mut Recorder,
    r: &mut dyn Renderer,
    case: &str,
    desc: ImageDesc,
) -> Option<ImageId> {
    match r.create_image(desc) {
        Ok(id) => Some(id),
        Err(e) => {
            rec.fail("R49", case, "an image", format!("error: {e}"));
            None
        }
    }
}

/// Makes the image `content`, written as `how` says.
fn make_image(
    rec: &mut Recorder,
    r: &mut dyn Renderer,
    rule: &'static str,
    case: &str,
    content: &ImageContent,
    how: Upload,
) -> Option<ImageId> {
    let desc = content.desc;
    let id = create(rec, r, case, desc)?;
    let mut writes = Vec::new();
    match how {
        Upload::Whole => writes.push((TexelRect::of_image(desc), content.texels.to_vec())),
        Upload::Pieces(seed) => {
            let mut rng = Rng::new(seed);
            for _ in 0..rng.below(3) {
                let rect = random_write_rect(&mut rng, desc);
                writes.push((rect, random_rows(&mut rng, desc, rect)));
            }
            for rect in pieces(&mut rng, desc) {
                writes.push((rect, content.rows(rect)));
            }
        }
    }
    for (rect, bytes) in writes {
        if !write(rec, r, rule, case, id, rect, &bytes) {
            release_image(rec, r, rule, case, id);
            return None;
        }
    }
    Some(id)
}

fn release_image(
    rec: &mut Recorder,
    r: &mut dyn Renderer,
    rule: &'static str,
    case: &str,
    id: ImageId,
) {
    if let Err(e) = r.release_image(id) {
        rec.fail(rule, case, "release succeeds", format!("error: {e}"));
    }
}

/// The rasters and images a case made.
#[derive(Default)]
struct Made {
    rasters: Vec<RasterId>,
    images: Vec<ImageId>,
}

impl Made {
    /// Rasterizes `fills` and makes `images`, each written as `how` says.
    /// `None`, after releasing what was made, if anything was refused.
    fn new(
        rec: &mut Recorder,
        r: &mut dyn Renderer,
        rule: &'static str,
        case: &str,
        fills: &[PreparedFill],
        images: &[ImageContent],
        how: Upload,
    ) -> Option<Self> {
        let mut made = Self::default();
        for fill in fills {
            match rasterize(rec, r, rule, case, fill) {
                Some(id) => made.rasters.push(id),
                None => {
                    made.release(rec, r, rule, case);
                    return None;
                }
            }
        }
        for (k, content) in images.iter().enumerate() {
            let how = match how {
                Upload::Whole => how,
                Upload::Pieces(seed) => Upload::Pieces(seed.wrapping_add(k as u64)),
            };
            match make_image(rec, r, rule, case, content, how) {
                Some(id) => made.images.push(id),
                None => {
                    made.release(rec, r, rule, case);
                    return None;
                }
            }
        }
        Some(made)
    }

    fn release(self, rec: &mut Recorder, r: &mut dyn Renderer, rule: &'static str, case: &str) {
        for id in self.rasters {
            release(rec, r, rule, case, id);
        }
        for id in self.images {
            release_image(rec, r, rule, case, id);
        }
    }
}

/// Renders `frame` onto a copy of `previous` and compares the whole
/// target with `expected`, recording a failure under `rule`.
#[allow(clippy::too_many_arguments)]
fn render_and_compare(
    rec: &mut Recorder,
    r: &mut dyn Renderer,
    rule: &'static str,
    case: &str,
    frame: &Frame,
    tile: TileSize,
    previous: &Target,
    expected: &Target,
) {
    let mut target = previous.clone();
    if render(rec, r, rule, case, frame, tile, &mut target) {
        let cmp = compare_exact(&target, expected);
        if !cmp.equal() {
            let _ = crate::compare::dump_on_failure(case, &target, expected);
            rec.fail(rule, case, "the expected target", cmp);
        }
    }
}

/// Renders `a` and `b` onto the same previous target with each tile size
/// and records a failure under `rule` where they differ.
fn compare_frames(
    rec: &mut Recorder,
    r: &mut dyn Renderer,
    rule: &'static str,
    case: &str,
    a: &Frame,
    b: &Frame,
) {
    let previous = noise(a.size, 0x1AA_0001);
    for tile in TileSize::ALL {
        rec.case();
        let name = format!("{case} T{}", tile.pixels());
        let mut ta = previous.clone();
        let mut tb = previous.clone();
        if !render(rec, r, rule, &name, a, tile, &mut ta)
            || !render(rec, r, rule, &name, b, tile, &mut tb)
        {
            continue;
        }
        let cmp = compare_exact(&ta, &tb);
        if !cmp.equal() {
            rec.fail(rule, &name, "the bytes of the equivalent frame", cmp);
        }
    }
}

/// R50's last two steps, for a colour texel: alpha 255 for an opaque
/// paint, then the clamp.
fn drawn_texel(opaque: bool, t: &[u8]) -> [u8; 4] {
    let a = if opaque { 255 } else { t[3] };
    [t[0].min(a), t[1].min(a), t[2].min(a), a]
}

/// R39.
fn over(src: [u8; 4], dst: [u8; 4]) -> [u8; 4] {
    let inv = 255 - u32::from(src[3]);
    std::array::from_fn(|c| (u32::from(src[c]) + div255(u32::from(dst[c]) * inv)) as u8)
}

fn desc(width: u32, height: u32, kind: ImageKind) -> ImageDesc {
    ImageDesc {
        width,
        height,
        kind,
    }
}

/// An image of `desc` with seeded bytes, which break R5 in most colour
/// texels.
fn random_image(rng: &mut Rng, desc: ImageDesc) -> ImageContent {
    let bytes = random_rows(rng, desc, TexelRect::of_image(desc));
    ImageContent::new(desc, bytes)
}

/// What an image is and whether its paints are opaque: colour, colour
/// painted opaque, coverage.
const KINDS: [(&str, ImageKind, bool); 3] = [
    ("colour", ImageKind::Color, false),
    ("opaque colour", ImageKind::Color, true),
    ("coverage", ImageKind::Coverage, false),
];

/// Shows every texel of an image of up to 96 × 96 texels through one
/// render, by a paint that is `opaque` or not, at m = 0 over (0, 0, 0, 0)
/// with colour (255, 255, 255, 255), and compares with `content` as P7
/// gives it. `cover` is a raster of [`cover_fill`]. The surface has two
/// pixels more than the image each way, which stay (0, 0, 0, 0).
#[allow(clippy::too_many_arguments)]
fn expect_texels(
    rec: &mut Recorder,
    r: &mut dyn Renderer,
    rule: &'static str,
    case: &str,
    cover: RasterId,
    id: ImageId,
    opaque: bool,
    content: &ImageContent,
) {
    rec.case();
    let d = content.desc;
    let size = SurfaceSize::new(d.width + 2, d.height + 2);
    let mut frame = Frame::new(size, Color::TRANSPARENT);
    frame.instances = vec![instance(cover, Color::WHITE, 0)];
    frame.paints = vec![Paint {
        instance: 0,
        image: id,
        source: TexelRect::of_image(d),
        ax: 1,
        ay: 1,
        m: 0,
        opaque,
    }];
    let mut expected = Target::new(size);
    for v in 0..d.height {
        for u in 0..d.width {
            let t = content.texel(u, v);
            let p = match d.kind {
                ImageKind::Color => drawn_texel(opaque, t),
                ImageKind::Coverage => [t[0]; 4],
            };
            expected.set_pixel(u + 1, v + 1, Color::from_bytes(p));
        }
    }
    let previous = noise(size, 0x1AA_0002);
    render_and_compare(
        rec,
        r,
        rule,
        case,
        &frame,
        TileSize::T8,
        &previous,
        &expected,
    );
}

/// An image id no call returned: none is near `held`'s.
fn unknown_image(held: &[ImageId]) -> ImageId {
    let top = held.iter().map(|i| i.0).max().unwrap_or(0);
    ImageId(top.wrapping_add(1_000_003))
}

// ----------------------------------------------------------------- fixtures

/// The image fixtures with their own damage, then with their images
/// written in pieces, then seeded damage on those whose damage covers the
/// surface.
fn image_fixtures(rec: &mut Recorder, r: &mut dyn Renderer) {
    let mut rng = Rng::new(0x1AA_0003);
    for (k, fixture) in fixtures::frame_image_cases().iter().enumerate() {
        let case = &fixture.case;
        let name = format!("image fixture {}", case.name);
        let whole = Upload::Whole;
        let Some(made) = Made::new(rec, r, "R50", &name, &case.rasters, &fixture.images, whole)
        else {
            rec.case();
            continue;
        };
        let frame = fixture.frame_with(&made.rasters, &made.images);
        for (tile, expected) in &case.expected {
            rec.case();
            let name = format!("{name} T{}", tile.pixels());
            render_and_compare(
                rec,
                r,
                "R50",
                &name,
                &frame,
                *tile,
                &case.previous,
                expected,
            );
        }
        if covers_surface(fixture) {
            let full = case.expected_for(TileSize::T16);
            for (n, tile) in TileSize::ALL.into_iter().enumerate() {
                rec.case();
                let mut damaged = frame.clone();
                damaged.damage = seeded_damage(&mut rng, frame.size);
                let expected = with_d_t(&case.previous, full, &damaged.damage, tile);
                let name = format!("{name}, seeded damage {n} T{}", tile.pixels());
                render_and_compare(
                    rec,
                    r,
                    "R44",
                    &name,
                    &damaged,
                    tile,
                    &case.previous,
                    &expected,
                );
            }
        }
        made.release(rec, r, "R50", &name);

        let name = format!("{name}, images written in pieces");
        let how = Upload::Pieces(0x1AA_0100 + 16 * k as u64);
        rec.case();
        let Some(made) = Made::new(rec, r, "R46", &name, &case.rasters, &fixture.images, how)
        else {
            continue;
        };
        let frame = fixture.frame_with(&made.rasters, &made.images);
        render_and_compare(
            rec,
            r,
            "R46",
            &name,
            &frame,
            TileSize::T8,
            &case.previous,
            case.expected_for(TileSize::T8),
        );
        made.release(rec, r, "R46", &name);
    }
}

/// Whether the case's own damage covers its whole surface, so that its
/// expected target is F at every pixel.
fn covers_surface(fixture: &FrameImageCase) -> bool {
    let frame = &fixture.case.frame;
    (0..frame.size.height as i32).all(|y| {
        (0..frame.size.width as i32).all(|x| frame.damage.iter().any(|d| d.contains(x, y)))
    })
}

// ----------------------------------------------------------------------- P7

/// P7: at m = 0 each pixel of the footprint is a texel. A 40 × 24 surface,
/// so that whole tiles of every size lie inside a footprint, holds an
/// opaque instance over the surface, then an instance of a larger
/// rectangle, placed off its own grid's origin, with a paint: the source is
/// a part of a random image, whose other texels are unlike it. Opacity
/// 255. Inside the footprint the pixel is the texel's bytes, after
/// R50's last two steps, over the instance below (R39); outside it is that
/// instance. For a coverage image the instance's colour scaled by the
/// texel stands for the texel's bytes (R38).
fn p7_cases(rec: &mut Recorder, r: &mut dyn Renderer) {
    let size = SurfaceSize::new(40, 24);
    let below = Color::new(30, 160, 90, 255);
    let color = Color::new(200, 40, 10, 255);
    let mut rng = Rng::new(0x1AA_0007);
    for (kind_name, kind, opaque) in KINDS {
        for (place, ax, ay) in [
            ("inside", 3, 2),
            ("over the whole surface", -4, -3),
            ("past the left and top edges", -20, -9),
            ("past the right and bottom edges", 17, 11),
        ] {
            let case = format!("P7, {kind_name} image, footprint {place}");
            let content = random_image(&mut rng, desc(53, 37, kind));
            // 36 × 20 inside the surface, or 46 × 30, which spans it.
            let source = match place {
                "over the whole surface" => TexelRect::new(5, 4, 51, 34),
                _ => TexelRect::new(5, 4, 41, 24),
            };
            let images = [content.clone()];
            let whole = Upload::Whole;
            let Some(made) = Made::new(rec, r, "P7", &case, &[cover_fill()], &images, whole) else {
                rec.case();
                continue;
            };
            let mut frame = Frame::new(size, Color::new(250, 250, 250, 255));
            frame.instances = vec![
                instance(made.rasters[0], below, 0),
                Instance {
                    dx: 5,
                    dy: -7,
                    ..instance(made.rasters[0], color, 0)
                },
            ];
            let paint = Paint {
                instance: 1,
                image: made.images[0],
                source,
                ax,
                ay,
                m: 0,
                opaque,
            };
            frame.paints = vec![paint];
            let at = footprint(&paint);
            let mut expected = Target::filled(size, below);
            for y in 0..size.height as i32 {
                for x in 0..size.width as i32 {
                    if at.contains(x, y) {
                        let u = source.u0 + (x - ax) as u32;
                        let v = source.v0 + (y - ay) as u32;
                        let t = content.texel(u, v);
                        let src = match kind {
                            ImageKind::Color => drawn_texel(opaque, t),
                            ImageKind::Coverage => color
                                .to_bytes()
                                .map(|c| div255(u32::from(c) * u32::from(t[0])) as u8),
                        };
                        let p = Color::from_bytes(over(src, below.to_bytes()));
                        expected.set_pixel(x as u32, y as u32, p);
                    }
                }
            }
            let previous = noise(size, 0x1AA_0008);
            for tile in TileSize::ALL {
                rec.case();
                let case = format!("{case} T{}", tile.pixels());
                render_and_compare(rec, r, "P7", &case, &frame, tile, &previous, &expected);
            }
            made.release(rec, r, "P7", &case);
        }
    }
}

// ----------------------------------------------------------------------- P8

/// Where a P8 frame's group g is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Parent {
    /// At the root.
    Root,
    /// In a group of opacity 140.
    Isolated,
    /// In a group of opacity 255 without a clip.
    PassedThrough,
}

const P8_SIZE: SurfaceSize = SurfaceSize::new(21, 13);

/// The fills of the P8 frames: the cover, a triangle with slanted edges, a
/// rectangle with half-pixel edges, and a clip with a slanted edge whose
/// coverage is 0, 255 and between on the surface.
fn p8_fills() -> [PreparedFill; 4] {
    let closed = |points: &[(i32, i32)]| PreparedFill {
        segments: (0..points.len())
            .map(|k| {
                let (a, b) = (points[k], points[(k + 1) % points.len()]);
                Segment::new(a.0, a.1, b.0, b.1)
            })
            .collect(),
        rule: FillRule::NonZero,
    };
    [
        cover_fill(),
        closed(&[
            (S / 2, 12 * S + 7),
            (11 * S + 5, S / 3),
            (20 * S + 20, 9 * S + 3),
        ]),
        rect_fill(3 * S + S / 2, 2 * S, 15 * S + S / 2, 11 * S),
        closed(&[(0, 5), (13 * S + 9, 0), (19 * S, 10 * S), (4 * S, 12 * S)]),
    ]
}

/// The contents of g, with g's own number left as 0 and its subgroup as
/// group 1: instances that overlap and are partly transparent, one of
/// them with a paint of image 0 at m = 1. The clip of the subgroup is the
/// half-pixel rectangle.
fn p8_contents(made: &Made) -> (Vec<Instance>, Vec<Group>, Paint) {
    let [cover, triangle, block, _] = made.rasters[..] else {
        unreachable!("p8_fills has four fills");
    };
    let with = |i: Instance, opacity| Instance { opacity, ..i };
    let instances = vec![
        with(instance(triangle, Color::new(128, 0, 0, 128), 0), 255),
        with(instance(cover, Color::WHITE, 0), 190),
        with(instance(block, Color::new(20, 90, 40, 140), 1), 255),
        with(instance(triangle, Color::new(0, 0, 200, 200), 1), 130),
        with(instance(block, Color::new(60, 60, 0, 70), 0), 255),
    ];
    let sub = Group {
        parent: 0,
        opacity: 170,
        clip: Some(GroupClip {
            raster: block,
            dx: 2,
            dy: -1,
        }),
    };
    let paint = Paint {
        instance: 1,
        image: made.images[0],
        source: TexelRect::new(1, 0, 7, 5),
        ax: 2,
        ay: 1,
        m: 1,
        opaque: false,
    };
    (instances, vec![sub], paint)
}

/// A frame with instances below and above `middle` at the root and, with
/// a parent, in the parent; `middle` is given the parent's number.
fn p8_around(
    made: &Made,
    parent: Parent,
    middle: impl FnOnce(u32) -> (Vec<Instance>, Vec<Group>, Vec<Paint>),
) -> Frame {
    let mut f = Frame::new(P8_SIZE, Color::new(200, 210, 220, 255));
    let (triangle, block) = (made.rasters[1], made.rasters[2]);
    f.instances
        .push(instance(block, Color::new(0, 60, 0, 90), 0));
    let p = match parent {
        Parent::Root => 0,
        Parent::Isolated | Parent::PassedThrough => {
            f.groups.push(Group {
                parent: 0,
                opacity: if parent == Parent::Isolated { 140 } else { 255 },
                clip: None,
            });
            f.instances
                .push(instance(triangle, Color::new(30, 0, 60, 100), 1));
            1
        }
    };
    let (instances, groups, mut paints) = middle(p);
    for paint in &mut paints {
        paint.instance += f.instances.len() as u32;
    }
    f.instances.extend(instances);
    f.groups.extend(groups);
    f.paints = paints;
    if p == 1 {
        f.instances
            .push(instance(block, Color::new(10, 10, 0, 40), 1));
    }
    f.instances
        .push(instance(triangle, Color::new(0, 50, 50, 70), 0));
    f
}

/// P8: the frame with a group g, with a subgroup and a paint inside it,
/// against the frame with one instance in g's place, whose paint's image
/// holds g's buffer. The buffer is read by rendering g's contents by
/// themselves over (0, 0, 0, 0), which composites them as R40 does into
/// g's buffer. The texels where g's factor f is 255 are seeded bytes, and
/// so are those of the atlas around the source. f comes from the clip
/// raster's coverage ([`observe_coverage`]) and R48. Every pixel where f
/// is not 255 must be the same.
fn p8_cases(rec: &mut Recorder, r: &mut dyn Renderer) {
    let size = P8_SIZE;
    let mut rng = Rng::new(0x1AA_0009);
    let inner = random_image(&mut rng, desc(8, 6, ImageKind::Color));
    let name = "P8 frames";
    let images = [inner];
    let Some(mut made) = Made::new(rec, r, "P8", name, &p8_fills(), &images, Upload::Whole) else {
        rec.case();
        return;
    };
    let clip_at = (1, 2);
    let clip = GroupClip {
        raster: made.rasters[3],
        dx: clip_at.0,
        dy: clip_at.1,
    };
    let clip_coverage = observe_coverage(rec, r, name, clip.raster, size, clip_at);

    let mut buffer = Target::new(size);
    let mut contents = Frame::new(size, Color::TRANSPARENT);
    let (instances, groups, paint) = p8_contents(&made);
    (contents.instances, contents.groups, contents.paints) = (instances, groups, vec![paint]);
    let ok = render(rec, r, "P8", name, &contents, TileSize::T8, &mut buffer);
    let Some(clip_coverage) = clip_coverage.filter(|_| ok) else {
        made.release(rec, r, "P8", name);
        return;
    };

    for parent in [Parent::Root, Parent::Isolated, Parent::PassedThrough] {
        for (clipped, opacity) in [(false, 128), (false, 1), (true, 255), (true, 77)] {
            let case = format!("P8, {parent:?} parent, clipped {clipped}, opacity {opacity}");
            let factor = |x: u32, y: u32| {
                let c = match clipped {
                    true => clip_coverage[(y * size.width + x) as usize],
                    false => 255,
                };
                div255(u32::from(c) * u32::from(opacity))
            };
            // The buffer in an atlas, at texel (3, 2).
            let mut atlas = random_image(&mut rng, desc(27, 16, ImageKind::Color));
            for y in 0..size.height {
                for x in 0..size.width {
                    if factor(x, y) != 255 {
                        let t = buffer.pixel(x, y).to_bytes();
                        let at = TexelRect::new(x + 3, y + 2, x + 4, y + 3);
                        atlas.write(at, &t);
                    }
                }
            }
            let Some(image) = make_image(rec, r, "P8", &case, &atlas, Upload::Whole) else {
                rec.case();
                continue;
            };
            made.images.push(image);
            let group_frame = p8_around(&made, parent, |p| {
                let (mut instances, mut groups, paint) = p8_contents(&made);
                let g = p + 1;
                for i in &mut instances {
                    i.group += g;
                }
                for sub in &mut groups {
                    sub.parent = g;
                }
                let group = Group {
                    parent: p,
                    opacity,
                    clip: clipped.then_some(clip),
                };
                groups.insert(0, group);
                (instances, groups, vec![paint])
            });
            let image_frame = p8_around(&made, parent, |p| {
                let raster = if clipped {
                    clip.raster
                } else {
                    made.rasters[0]
                };
                let (dx, dy) = if clipped { clip_at } else { (0, 0) };
                let inst = Instance {
                    dx,
                    dy,
                    opacity,
                    ..instance(raster, Color::TRANSPARENT, p)
                };
                let paint = Paint {
                    instance: 0,
                    image,
                    source: TexelRect::new(3, 2, 3 + size.width, 2 + size.height),
                    ax: 0,
                    ay: 0,
                    m: 0,
                    opaque: false,
                };
                (vec![inst], vec![], vec![paint])
            });
            for tile in TileSize::ALL {
                rec.case();
                let case = format!("{case} T{}", tile.pixels());
                let (mut a, mut b) = (Target::new(size), Target::new(size));
                if !render(rec, r, "P8", &case, &group_frame, tile, &mut a)
                    || !render(rec, r, "P8", &case, &image_frame, tile, &mut b)
                {
                    continue;
                }
                let mut wrong = Vec::new();
                for y in 0..size.height {
                    for x in 0..size.width {
                        let f = factor(x, y);
                        let (g, i) = (a.pixel(x, y).to_bytes(), b.pixel(x, y).to_bytes());
                        if f != 255 && g != i {
                            wrong.push(format!("({x}, {y}) f {f}: {i:?}, the group {g:?}"));
                        }
                    }
                }
                if !wrong.is_empty() {
                    rec.fail(
                        "P8",
                        &case,
                        "the group's bytes where its factor is not 255",
                        format!("{} pixels, first {}", wrong.len(), wrong[0]),
                    );
                }
            }
            made.images.pop();
            release_image(rec, r, "P8", &case, image);
        }
    }
    made.release(rec, r, "P8", name);
}

// ----------------------------------------------------------------------- P9

/// P9: the origin moved by (k, l) with nothing else changed moves the
/// paint by (k, l). One instance that covers the surface, over (0, 0, 0,
/// 0): wherever both pixels are on the surface, the moved frame at
/// (x + k, y + l) equals the first at (x, y). Every m and kind, moves of
/// both signs, first origins that put texel boundaries on the surface.
fn p9_cases(rec: &mut Recorder, r: &mut dyn Renderer) {
    let size = SurfaceSize::new(35, 27);
    let mut rng = Rng::new(0x1AA_000A);
    for m in 0..=MAX_PAINT_ENLARGEMENT {
        for (kind_name, kind, opaque) in KINDS {
            rec.case();
            let case = format!("P9, m {m}, {kind_name} image");
            let content = random_image(&mut rng, desc(6, 5, kind));
            let whole = Upload::Whole;
            let fills = [cover_fill()];
            let Some(made) = Made::new(rec, r, "P9", &case, &fills, &[content], whole) else {
                continue;
            };
            // The boundary between texels 2 and 3 is near the middle.
            let ax = 17 - (3 << m) + rng.range(-3, 3) as i32;
            let ay = 13 - (2 << m) + rng.range(-3, 3) as i32;
            let frame_at = |ax, ay| {
                let mut f = Frame::new(size, Color::TRANSPARENT);
                f.instances = vec![Instance {
                    opacity: 201,
                    ..instance(made.rasters[0], Color::new(90, 180, 255, 255), 0)
                }];
                f.paints = vec![Paint {
                    instance: 0,
                    image: made.images[0],
                    source: TexelRect::new(1, 0, 6, 4),
                    ax,
                    ay,
                    m,
                    opaque,
                }];
                f
            };
            let mut first = Target::new(size);
            if render(
                rec,
                r,
                "P9",
                &case,
                &frame_at(ax, ay),
                TileSize::T8,
                &mut first,
            ) {
                for (k, l) in [(1, 0), (0, 1), (-7, 5), (12, -9)] {
                    rec.case();
                    let case = format!("{case}, moved by ({k}, {l})");
                    let mut moved = Target::new(size);
                    let frame = frame_at(ax + k, ay + l);
                    if !render(rec, r, "P9", &case, &frame, TileSize::T16, &mut moved) {
                        continue;
                    }
                    let on = Rect::of_surface(size);
                    let wrong = (0..size.height as i32)
                        .flat_map(|y| (0..size.width as i32).map(move |x| (x, y)))
                        .filter(|&(x, y)| on.contains(x + k, y + l))
                        .find(|&(x, y)| {
                            moved.pixel((x + k) as u32, (y + l) as u32)
                                != first.pixel(x as u32, y as u32)
                        });
                    if let Some((x, y)) = wrong {
                        rec.fail(
                            "P9",
                            &case,
                            "the first frame's values, moved",
                            format!("pixel ({x}, {y}) differs from its moved one"),
                        );
                    }
                }
            }
            made.release(rec, r, "P9", &case);
        }
    }
}

// ---------------------------------------------------------- where texels are

/// R46: a source inside an atlas gives the bytes the same texels alone
/// give, at every m and for every kind: no texel outside the source is
/// read. Two paints of one image give the bytes of two images with equal
/// texels.
fn atlas_cases(rec: &mut Recorder, r: &mut dyn Renderer) {
    let size = SurfaceSize::new(33, 25);
    let mut rng = Rng::new(0x1AA_000B);
    for m in 0..=MAX_PAINT_ENLARGEMENT {
        for (kind_name, kind, opaque) in KINDS {
            let case = format!("atlas, m {m}, {kind_name} image");
            let atlas = random_image(&mut rng, desc(11, 9, kind));
            let source = TexelRect::new(3, 2, 7, 5);
            let alone = ImageContent::new(desc(4, 3, kind), atlas.rows(source));
            let images = [atlas.clone(), alone.clone(), alone, atlas];
            let whole = Upload::Whole;
            let Some(made) = Made::new(rec, r, "R46", &case, &[cover_fill()], &images, whole)
            else {
                rec.case();
                continue;
            };
            // Two footprints, one near each corner, both cut by an edge.
            let half = 1 << m >> 1;
            let origins = [(-half, 1 - half), (20 - half, 12)];
            let frame = |ids: [ImageId; 2], source: TexelRect| {
                let mut f = Frame::new(size, Color::new(90, 100, 110, 255));
                f.instances = [230, 255]
                    .map(|opacity| Instance {
                        opacity,
                        ..instance(made.rasters[0], Color::new(200, 90, 0, 220), 0)
                    })
                    .to_vec();
                f.paints = (0..2)
                    .map(|k| Paint {
                        instance: k as u32,
                        image: ids[k],
                        source,
                        ax: origins[k].0,
                        ay: origins[k].1,
                        m,
                        opaque,
                    })
                    .collect();
                f
            };
            let i = &made.images;
            let whole = TexelRect::new(0, 0, 4, 3);
            compare_frames(
                rec,
                r,
                "R46",
                &format!("{case}, against its source alone"),
                &frame([i[0], i[0]], source),
                &frame([i[1], i[1]], whole),
            );
            compare_frames(
                rec,
                r,
                "R46",
                &format!("{case}, one image against two"),
                &frame([i[0], i[0]], source),
                &frame([i[3], i[0]], source),
            );
            made.release(rec, r, "R46", &case);
        }
    }
}

/// R46: frames that differ from the one before in one part of a paint,
/// with everything kept, give the bytes they give with the image and the
/// raster just made: the origin, m, the source and the image (with whether
/// the paint is opaque), each alone.
fn changed_alone(rec: &mut Recorder, r: &mut dyn Renderer) {
    let name = "one part of a paint changed";
    let size = SurfaceSize::new(29, 23);
    let mut rng = Rng::new(0x1AA_0014);
    let images = [
        random_image(&mut rng, desc(9, 8, ImageKind::Color)),
        random_image(&mut rng, desc(9, 8, ImageKind::Color)),
        random_image(&mut rng, desc(9, 8, ImageKind::Coverage)),
    ];
    let first = Paint {
        instance: 0,
        image: ImageId(0),
        source: TexelRect::new(1, 1, 6, 6),
        ax: 2,
        ay: 1,
        m: 2,
        opaque: false,
    };
    let mut paints = vec![first];
    let mut then = |change: fn(&mut Paint)| {
        let mut p = *paints.last().expect("one paint");
        change(&mut p);
        paints.push(p);
    };
    then(|p| p.m = 1);
    then(|p| p.m = 0);
    then(|p| p.m = 4);
    then(|p| p.ax = -5);
    then(|p| p.ay = -9);
    then(|p| p.source.u0 = 2);
    then(|p| p.source.v0 = 3);
    then(|p| p.source.u1 = 9);
    then(|p| p.source.v1 = 5);
    then(|p| (p.image, p.opaque) = (ImageId(1), true));
    then(|p| p.m = 3);
    then(|p| (p.image, p.opaque) = (ImageId(2), false));
    then(|p| p.source = TexelRect::new(4, 0, 9, 8));
    then(|p| p.image = ImageId(0));
    let previous = noise(size, 0x1AA_0015);
    let frame = |made: &Made, p: &Paint| {
        let mut f = Frame::new(size, Color::new(60, 70, 80, 255));
        f.instances = vec![instance(made.rasters[0], Color::new(250, 120, 0, 255), 0)];
        f.paints = vec![Paint {
            image: made.images[p.image.0 as usize],
            ..*p
        }];
        f
    };
    let whole = Upload::Whole;
    let fills = [cover_fill()];
    let Some(kept) = Made::new(rec, r, "R46", name, &fills, &images, whole) else {
        rec.case();
        return;
    };
    let mut targets = Vec::new();
    for (k, p) in paints.iter().enumerate() {
        let mut target = previous.clone();
        let case = format!("{name}, frame {k}, kept");
        let f = frame(&kept, p);
        let ok = render(rec, r, "R46", &case, &f, TileSize::T8, &mut target);
        targets.push(ok.then_some(target));
    }
    kept.release(rec, r, "R46", name);
    for (k, (p, target)) in paints.iter().zip(&targets).enumerate() {
        rec.case();
        let case = format!("{name}, frame {k}, {p:?}");
        let Some(made) = Made::new(rec, r, "R46", &case, &fills, &images, whole) else {
            continue;
        };
        if let Some(target) = target {
            let mut fresh = previous.clone();
            let f = frame(&made, p);
            if render(rec, r, "R46", &case, &f, TileSize::T8, &mut fresh) {
                let cmp = compare_exact(target, &fresh);
                if !cmp.equal() {
                    rec.fail("R46", &case, "the frame with its image just made", cmp);
                }
            }
        }
        made.release(rec, r, "R46", &case);
    }
}

/// R50 far from the origin: a source as long as an image may be, enlarged
/// by 256 from an origin at -2^20, so that the surface shows texels near
/// 4096 and |nx| is near its largest, against the six texels around them
/// from an origin near the surface. The clamp plays no part in either.
fn far_origin_cases(rec: &mut Recorder, r: &mut dyn Renderer) {
    let size = SurfaceSize::new(19, 14);
    let mut rng = Rng::new(0x1AA_000C);
    let far = -MAX_PAINT_ORIGIN;
    let long = MAX_IMAGE_DIMENSION;
    for (kind_name, kind, opaque) in KINDS {
        for wide in [true, false] {
            let axis = if wide { "x" } else { "y" };
            let case = format!("far origin in {axis}, {kind_name} image");
            let (d, near, part) = if wide {
                (
                    desc(long, 1, kind),
                    TexelRect::new(4093, 0, 4099, 1),
                    (6, 1),
                )
            } else {
                (
                    desc(1, long, kind),
                    TexelRect::new(0, 4093, 1, 4099),
                    (1, 6),
                )
            };
            let full = random_image(&mut rng, d);
            let part = ImageContent::new(desc(part.0, part.1, kind), full.rows(near));
            let images = [full, part];
            let whole = Upload::Whole;
            let Some(made) = Made::new(rec, r, "R50", &case, &[cover_fill()], &images, whole)
            else {
                rec.case();
                continue;
            };
            // Texel 4096 begins at pixel 0 for the origin at -2^20.
            let shift = |a: i32| a + 256 * 4093;
            let frame = |image: ImageId, a: i32, n: u32| {
                let mut f = Frame::new(size, Color::WHITE);
                f.instances = vec![instance(made.rasters[0], Color::new(0, 80, 160, 200), 0)];
                let (ax, ay) = if wide { (a, -100) } else { (-100, a) };
                let source = if wide {
                    TexelRect::new(0, 0, n, 1)
                } else {
                    TexelRect::new(0, 0, 1, n)
                };
                f.paints = vec![Paint {
                    instance: 0,
                    image,
                    source,
                    ax,
                    ay,
                    m: 8,
                    opaque,
                }];
                f
            };
            for a in [far, far + 118] {
                compare_frames(
                    rec,
                    r,
                    "R50",
                    &format!("{case} {a}"),
                    &frame(made.images[0], a, long),
                    &frame(made.images[1], shift(a), 6),
                );
            }
            made.release(rec, r, "R50", &case);
        }
    }
}

// ------------------------------------------------------- writes and lifetime

/// R49 and R46: what an image holds after it is made, written and
/// released, each state shown by a render ([`expect_texels`]).
fn texel_cases(rec: &mut Recorder, r: &mut dyn Renderer) {
    let name = "texels";
    let Some(cover) = rasterize(rec, r, "R49", name, &cover_fill()) else {
        return;
    };
    let mut rng = Rng::new(0x1AA_000D);
    let mut ids: Vec<ImageId> = Vec::new();
    for (kind_name, kind, opaque) in KINDS {
        // Widths that are and are not multiples of four.
        for (w, h) in [(8, 5), (7, 6), (1, 1), (33, 40)] {
            let d = desc(w, h, kind);
            let case = format!("{kind_name} image {w} × {h}");
            let zero = ImageContent::new(d, vec![0; d.kind.texel_bytes() * (w * h) as usize]);

            // A new image reads zero, and does so after the texels of a
            // released one of the same size were not zero.
            for (again, what) in ["a new image", "a new image after a release"]
                .into_iter()
                .enumerate()
            {
                let Some(id) = create(rec, r, &case, d) else {
                    rec.case();
                    break;
                };
                ids.push(id);
                let case = format!("{case}, {what}");
                expect_texels(rec, r, "R49", &case, cover, id, opaque, &zero);
                if again == 0 {
                    let full = ImageContent::new(d, vec![255; zero.texels.len()]);
                    let whole = TexelRect::of_image(d);
                    if write(rec, r, "R49", &case, id, whole, &full.texels) {
                        expect_texels(rec, r, "R49", &case, cover, id, opaque, &full);
                    }
                }
                release_image(rec, r, "R49", &case, id);
            }

            // Seeded writes, some shown at once and some not: the last
            // write of a texel counts, and one never written is zero.
            let Some(id) = create(rec, r, &case, d) else {
                rec.case();
                continue;
            };
            ids.push(id);
            let mut content = zero.clone();
            for k in 0..10 {
                let rect = random_write_rect(&mut rng, d);
                let bytes = random_rows(&mut rng, d, rect);
                let case = format!("{case}, write {k} {rect:?}");
                if write(rec, r, "R49", &case, id, rect, &bytes) {
                    content.write(rect, &bytes);
                }
                if k == 0 || rng.below(2) == 0 {
                    expect_texels(rec, r, "R46", &case, cover, id, opaque, &content);
                }
            }
            expect_texels(rec, r, "R46", &case, cover, id, opaque, &content);
            release_image(rec, r, "R49", &case, id);
        }
    }

    // Four images held at once: a write or a release of one leaves the
    // others.
    let mut held: Vec<(ImageId, ImageContent)> = Vec::new();
    for (k, (w, h, kind)) in [
        (9, 4, ImageKind::Color),
        (6, 5, ImageKind::Coverage),
        (3, 3, ImageKind::Coverage),
        (5, 7, ImageKind::Color),
    ]
    .into_iter()
    .enumerate()
    {
        let content = random_image(&mut rng, desc(w, h, kind));
        let case = format!("image {k} of several");
        if let Some(id) = make_image(rec, r, "R49", &case, &content, Upload::Whole) {
            ids.push(id);
            held.push((id, content));
        }
    }
    let mut round = 0;
    while !held.is_empty() {
        let k = rng.below(held.len());
        let (id, content) = &mut held[k];
        let rect = random_write_rect(&mut rng, content.desc);
        let bytes = random_rows(&mut rng, content.desc, rect);
        if write(rec, r, "R49", "a write among several", *id, rect, &bytes) {
            content.write(rect, &bytes);
        }
        for (id, content) in &held {
            let case = format!("several images, round {round}, {id:?}");
            expect_texels(rec, r, "R49", &case, cover, *id, false, content);
        }
        let (id, _) = held.remove(rng.below(held.len()));
        release_image(rec, r, "R49", "several images", id);
        round += 1;
    }

    rec.case();
    let mut distinct = ids.clone();
    distinct.sort_unstable();
    distinct.dedup();
    if distinct.len() != ids.len() {
        rec.fail(
            "R49",
            "image ids",
            "no id returned twice, also after a release",
            format!("{} ids, {} of them distinct", ids.len(), distinct.len()),
        );
    }
    release(rec, r, "R49", name, cover);
}

// ------------------------------------------------------------------- errors

/// Records a failure under R7 unless `got` is `error`.
fn expect_error<T: std::fmt::Debug>(
    rec: &mut Recorder,
    case: &str,
    error: Error,
    got: Result<T, Error>,
) {
    rec.case();
    match got {
        Err(e) => {
            rec.expect_eq("R7", case, &error, &e);
        }
        Ok(v) => rec.fail("R7", case, format!("error {error:?}"), format!("Ok({v:?})")),
    }
}

/// R7's text on making, writing and releasing images: each error, and
/// after it the images held as they were.
fn write_errors(rec: &mut Recorder, r: &mut dyn Renderer) {
    let name = "image errors";
    let mut rng = Rng::new(0x1AA_000E);
    let contents = [
        random_image(&mut rng, desc(10, 6, ImageKind::Color)),
        random_image(&mut rng, desc(10, 6, ImageKind::Coverage)),
        random_image(&mut rng, desc(3, 3, ImageKind::Color)),
    ];
    let whole = Upload::Whole;
    let Some(mut made) = Made::new(rec, r, "R49", name, &[cover_fill()], &contents, whole) else {
        rec.case();
        return;
    };
    let cover = made.rasters[0];
    let released = made.images.pop().expect("three images");
    release_image(rec, r, "R49", name, released);
    let (color, coverage) = (made.images[0], made.images[1]);
    let unknown = unknown_image(&made.images);
    let unchanged = |rec: &mut Recorder, r: &mut dyn Renderer, case: &str| {
        let case = format!("{case}: the images after it");
        expect_texels(rec, r, "R7", &case, cover, color, false, &contents[0]);
        expect_texels(rec, r, "R7", &case, cover, coverage, false, &contents[1]);
    };

    let side = MAX_IMAGE_DIMENSION;
    for (width, height) in [
        (0, 4),
        (4, 0),
        (side + 1, 1),
        (1, side + 1),
        (side, MAX_IMAGE_TEXELS / side + 1),
        (MAX_IMAGE_TEXELS / side + 1, side),
        (1 << 16, 1 << 16),
        (u32::MAX, u32::MAX),
    ] {
        for kind in [ImageKind::Color, ImageKind::Coverage] {
            let case = format!("making a {kind:?} image {width} × {height}");
            let got = r.create_image(desc(width, height, kind));
            if let Ok(id) = got {
                release_image(rec, r, "R7", &case, id);
            }
            expect_error(rec, &case, Error::ImageSize { width, height }, got);
        }
    }
    unchanged(rec, r, "making images beyond a limit");

    for (what, image) in [("an unknown", unknown), ("a released", released)] {
        let error = Error::UnknownImage { image, paint: None };
        let rect = TexelRect::new(0, 0, 1, 1);
        let case = format!("writing to {what} image");
        let got = r.write_image(image, rect, &[9; 4]);
        expect_error(rec, &case, error, got);
        let case = format!("releasing {what} image");
        let got = r.release_image(image);
        expect_error(rec, &case, error, got);
    }
    unchanged(rec, r, "writes and releases of images not held");

    // Rectangles that are empty or not inside the 10 × 6 image. The bytes
    // are the rectangle's size where it has one.
    for (rect, texels) in [
        (TexelRect::new(4, 1, 4, 3), 0),
        (TexelRect::new(4, 3, 8, 3), 0),
        (TexelRect::new(8, 1, 4, 3), 8),
        (TexelRect::new(4, 3, 8, 1), 8),
        (TexelRect::new(8, 0, 12, 1), 4),
        (TexelRect::new(0, 5, 4, 7), 8),
        (TexelRect::new(12, 0, 16, 1), 4),
        (TexelRect::new(0, 6, 4, 7), 4),
        (TexelRect::new(0, 0, u32::MAX, 1), 4),
    ] {
        for (id, n) in [(color, 4), (coverage, 1)] {
            let case = format!("writing {rect:?} of a 10 × 6 image of {n} bytes a texel");
            let got = r.write_image(id, rect, &vec![0xA5; texels * n]);
            let error = Error::TexelRectOutOfImage {
                rect,
                width: 10,
                height: 6,
            };
            expect_error(rec, &case, error, got);
            unchanged(rec, r, &case);
        }
    }

    // Bytes that are not the rectangle's size.
    let rect = TexelRect::new(4, 1, 8, 4);
    for (id, expected) in [(color, 48), (coverage, 12)] {
        for actual in [0, 12, 47, 48, 49, 11, 13, 240] {
            if actual == expected {
                continue;
            }
            let case = format!("writing {actual} bytes for {expected}");
            let got = r.write_image(id, rect, &vec![0xA5; actual]);
            expect_error(rec, &case, Error::TexelBytes { expected, actual }, got);
            unchanged(rec, r, &case);
        }
    }

    // Rectangles of a coverage image off the four-texel grid. A colour
    // image takes them.
    for (u0, u1) in [(1, 4), (2, 8), (3, 10), (9, 10), (0, 3), (4, 9), (5, 7)] {
        let rect = TexelRect::new(u0, 2, u1, 4);
        let n = 2 * (u1 - u0) as usize;
        let case = format!("writing {rect:?} of a coverage image 10 wide");
        let got = r.write_image(coverage, rect, &vec![0xA5; n]);
        expect_error(rec, &case, Error::TexelRectUnaligned { rect }, got);
        unchanged(rec, r, &case);
        rec.case();
        let same = contents[0].rows(rect);
        write(
            rec,
            r,
            "R7",
            &format!("{rect:?}, colour"),
            color,
            rect,
            &same,
        );
    }
    unchanged(rec, r, "every write error");
    made.release(rec, r, "R49", name);
}

/// R7's checks of a frame's paints: each error, the order of the checks
/// within a paint and across paints, paints after everything else of the
/// frame; the target unchanged after each, and a valid frame rendered
/// right after it.
fn paint_errors(rec: &mut Recorder, r: &mut dyn Renderer) {
    let name = "paint errors";
    let size = SurfaceSize::new(12, 10);
    let mut rng = Rng::new(0x1AA_000F);
    let contents = [
        random_image(&mut rng, desc(10, 6, ImageKind::Color)),
        random_image(&mut rng, desc(5, 9, ImageKind::Coverage)),
        random_image(&mut rng, desc(10, 6, ImageKind::Color)),
    ];
    let whole = Upload::Whole;
    let Some(mut made) = Made::new(rec, r, "R49", name, &[cover_fill()], &contents, whole) else {
        rec.case();
        return;
    };
    let released = made.images.pop().expect("three images");
    release_image(rec, r, "R49", name, released);
    let (cover, color, coverage) = (made.rasters[0], made.images[0], made.images[1]);
    let unknown = unknown_image(&made.images);

    // Four instances; paint 0 paints instance 1 and paint 1 instance 2.
    let paint = |instance: u32| Paint {
        instance,
        image: color,
        source: TexelRect::new(1, 1, 9, 5),
        ax: 1,
        ay: -2,
        m: 1,
        opaque: false,
    };
    let frame = |paints: Vec<Paint>| {
        let mut f = Frame::new(size, Color::new(10, 20, 30, 255));
        f.instances = (0..4)
            .map(|k| Instance {
                opacity: 180,
                ..instance(cover, Color::new(40 * k, 100, 0, 160), 0)
            })
            .collect();
        f.paints = paints;
        f
    };
    let previous = noise(size, 0x1AA_0010);
    let good = frame(vec![paint(1), paint(2)]);
    let mut reference = previous.clone();
    if !render(rec, r, "R50", name, &good, TileSize::T8, &mut reference) {
        made.release(rec, r, "R49", name);
        return;
    }
    let refuse = |rec: &mut Recorder, r: &mut dyn Renderer, case: &str, f: &Frame, error| {
        let mut target = previous.clone();
        let got = r.render(f, TileSize::T8, &mut target);
        expect_error(rec, case, error, got);
        if target != previous {
            rec.fail(
                "R7",
                case,
                "target unchanged after an error",
                compare_exact(&target, &previous),
            );
        }
        rec.case();
        let case = format!("{case}: a valid frame after it");
        render_and_compare(
            rec,
            r,
            "R7",
            &case,
            &good,
            TileSize::T8,
            &previous,
            &reference,
        );
    };

    let l = MAX_PAINT_ORIGIN;
    let source = |u0, v0, u1, v1| TexelRect::new(u0, v0, u1, v1);
    let mut bad: Vec<(String, Paint, Error)> = Vec::new();
    for instance in [4, u32::MAX] {
        bad.push((
            format!("instance {instance} of 4"),
            paint(instance),
            Error::PaintUnknownInstance { paint: 1, instance },
        ));
    }
    for instance in [1, 0] {
        bad.push((
            format!("instance {instance} after instance 1"),
            paint(instance),
            Error::PaintsOutOfOrder { paint: 1, instance },
        ));
    }
    for (what, image) in [("unknown", unknown), ("released", released)] {
        bad.push((
            format!("{what} image"),
            Paint { image, ..paint(2) },
            Error::UnknownImage {
                image,
                paint: Some(1),
            },
        ));
    }
    for (image, source) in [
        (color, source(3, 2, 3, 4)),
        (color, source(3, 4, 5, 4)),
        (color, source(5, 2, 3, 4)),
        (color, source(3, 4, 5, 2)),
        (color, source(0, 0, 11, 6)),
        (color, source(0, 0, 10, 7)),
        (color, source(10, 0, 11, 1)),
        (coverage, source(0, 0, 6, 9)),
        (coverage, source(0, 0, 5, 10)),
        (color, source(0, 0, u32::MAX, 1)),
    ] {
        bad.push((
            format!("source {source:?} of {image:?}"),
            Paint {
                image,
                source,
                ..paint(2)
            },
            Error::PaintSourceOutOfImage { paint: 1, source },
        ));
    }
    for m in [9, 32, 255] {
        bad.push((
            format!("m = {m}"),
            Paint { m, ..paint(2) },
            Error::PaintEnlargement { paint: 1, m },
        ));
    }
    for (ax, ay) in [
        (l + 1, 0),
        (-l - 1, 0),
        (0, l + 1),
        (0, -l - 1),
        (i32::MIN, 0),
    ] {
        bad.push((
            format!("origin ({ax}, {ay})"),
            Paint { ax, ay, ..paint(2) },
            Error::PaintOriginOutOfRange { paint: 1, ax, ay },
        ));
    }
    for (what, p, error) in &bad {
        let case = format!("paint 1 with {what}");
        refuse(rec, r, &case, &frame(vec![paint(1), *p]), *error);
    }

    let error = Error::PaintsOutOfOrder {
        paint: 2,
        instance: 2,
    };
    let f = frame(vec![paint(1), paint(3), paint(2)]);
    refuse(rec, r, "paints of instances 1, 3 and 2", &f, error);

    // R7's order. A paint with every fault from one place of the order on
    // gives the first; a paint after it, which names no instance, is not
    // reached. The faults are applied last first.
    let empty = source(3, 3, 3, 3);
    type Fault = fn(&mut Paint, ImageId);
    let steps: [(Fault, Error); 6] = [
        (
            |p, _| p.instance = 9,
            Error::PaintUnknownInstance {
                paint: 1,
                instance: 9,
            },
        ),
        (
            |p, _| p.instance = 0,
            Error::PaintsOutOfOrder {
                paint: 1,
                instance: 0,
            },
        ),
        (
            |p, unknown| p.image = unknown,
            Error::UnknownImage {
                image: unknown,
                paint: Some(1),
            },
        ),
        (
            |p, _| p.source = TexelRect::new(3, 3, 3, 3),
            Error::PaintSourceOutOfImage {
                paint: 1,
                source: empty,
            },
        ),
        (|p, _| p.m = 9, Error::PaintEnlargement { paint: 1, m: 9 }),
        (
            |p, _| p.ay = MAX_PAINT_ORIGIN + 1,
            Error::PaintOriginOutOfRange {
                paint: 1,
                ax: 1,
                ay: l + 1,
            },
        ),
    ];
    let mut p = paint(2);
    for (k, (fault, error)) in steps.iter().enumerate().rev() {
        fault(&mut p, unknown);
        let last = Paint {
            instance: 77,
            ..paint(3)
        };
        let case = format!("paint 1 with every fault from R7's number {k} on");
        refuse(rec, r, &case, &frame(vec![paint(1), p, last]), *error);
    }

    // Paints come after the instances, contiguity and the damage.
    let faulty = frame(vec![Paint {
        instance: 9,
        ..paint(1)
    }]);
    let mut f = faulty.clone();
    f.instances[3].dx = i32::MAX;
    let error = Error::InstanceOffsetOutOfRange {
        instance: 3,
        dx: i32::MAX,
        dy: 0,
    };
    refuse(rec, r, "a bad paint and a bad instance", &f, error);
    let mut f = faulty.clone();
    let group = Group {
        parent: 0,
        opacity: 9,
        clip: None,
    };
    f.groups = vec![group, group];
    for (inst, g) in f.instances.iter_mut().zip([1, 2, 1, 0]) {
        inst.group = g;
    }
    let error = Error::NotContiguous {
        group: 1,
        instance: 2,
    };
    refuse(rec, r, "a bad paint and a broken group", &f, error);
    let mut f = faulty;
    let rect = Rect::new(i32::MIN, 0, 1, 1);
    f.damage.push(rect);
    let error = Error::DamageOutOfRange { index: 1, rect };
    refuse(rec, r, "a bad paint and a bad damage rectangle", &f, error);
    made.release(rec, r, "R49", name);
}

/// Values at R7's limits are accepted: images of 8192 × 4096 and 4096 ×
/// 8192 texels, whose last four texels are written and drawn from their
/// far corner; footprints from origins at ±2^20 at m = 8.
fn limit_cases(rec: &mut Recorder, r: &mut dyn Renderer) {
    let name = "image limits";
    let Some(cover) = rasterize(rec, r, "R7", name, &cover_fill()) else {
        return;
    };
    let size = SurfaceSize::new(9, 6);
    let (side, short) = (MAX_IMAGE_DIMENSION, MAX_IMAGE_TEXELS / MAX_IMAGE_DIMENSION);
    let below = Color::new(9, 99, 199, 255);
    for (width, height, kind) in [
        (side, short, ImageKind::Coverage),
        (short, side, ImageKind::Coverage),
        (short, side, ImageKind::Color),
    ] {
        rec.case();
        let case = format!("a {kind:?} image {width} × {height}");
        let Some(id) = create(rec, r, &case, desc(width, height, kind)) else {
            continue;
        };
        let corner = TexelRect::new(width - 4, height - 1, width, height);
        let bytes: Vec<u8> = (1..=4)
            .flat_map(|t: u8| match kind {
                ImageKind::Color => vec![10 * t, 20 * t, 30 * t, 60 * t],
                ImageKind::Coverage => vec![60 * t],
            })
            .collect();
        if write(rec, r, "R7", &case, id, corner, &bytes) {
            let mut frame = Frame::new(size, below);
            frame.instances = vec![instance(cover, Color::WHITE, 0)];
            // The last two rows and six columns, from pixel (2, 3).
            frame.paints = vec![Paint {
                instance: 0,
                image: id,
                source: TexelRect::new(width - 6, height - 2, width, height),
                ax: 2,
                ay: 3,
                m: 0,
                opaque: false,
            }];
            let mut expected = Target::filled(size, below);
            for (k, t) in bytes.chunks_exact(kind.texel_bytes()).enumerate() {
                let src = match kind {
                    ImageKind::Color => [t[0], t[1], t[2], t[3]],
                    ImageKind::Coverage => [t[0]; 4],
                };
                let p = Color::from_bytes(over(src, below.to_bytes()));
                expected.set_pixel(4 + k as u32, 4, p);
            }
            let previous = noise(size, 0x1AA_0011);
            let tile = TileSize::T4;
            render_and_compare(rec, r, "R7", &case, &frame, tile, &previous, &expected);
        }
        release_image(rec, r, "R7", &case, id);
    }

    // Origins at the limit: from +2^20 no footprint reaches the surface,
    // and from -2^20 one of 4096 texels at m = 8 ends at pixel 0.
    let d = desc(4097, 1, ImageKind::Coverage);
    let content = ImageContent::new(d, vec![255; 4097]);
    let l = MAX_PAINT_ORIGIN;
    let case = "origins at ±2^20";
    if let Some(id) = make_image(rec, r, "R7", case, &content, Upload::Whole) {
        for (ax, ay, texels, covered) in [
            (l, l, 4097, false),
            (-l, -l, 4096, false),
            (-l, -200, 4096, false),
            (-l, -200, 4097, true),
            (0, -l, 4097, false),
        ] {
            rec.case();
            let color = Color::new(120, 0, 60, 255);
            let mut frame = Frame::new(size, below);
            frame.instances = vec![instance(cover, color, 0)];
            frame.paints = vec![Paint {
                instance: 0,
                image: id,
                source: TexelRect::new(0, 0, texels, 1),
                ax,
                ay,
                m: 8,
                opaque: false,
            }];
            let expected = Target::filled(size, if covered { color } else { below });
            let previous = noise(size, 0x1AA_0012);
            let case = format!("a paint of {texels} texels at ({ax}, {ay})");
            let tile = TileSize::T8;
            render_and_compare(rec, r, "R7", &case, &frame, tile, &previous, &expected);
        }
        release_image(rec, r, "R7", case, id);
    } else {
        rec.case();
    }
    release(rec, r, "R7", name, cover);
}

// ---------------------------------------------------------- generated scenes

/// The surface of the generated scenes and sequences: not a multiple of
/// any tile size, as check 11's.
const GENERATED_SURFACE: SurfaceSize = SurfaceSize::new(37, 29);

/// The seeds of [`generated_scenes`].
const SCENE_SEEDS: std::ops::Range<u64> = 0x1AA_1000..0x1AA_100C;

/// The seeds of [`equals_cpu`].
const CPU_SEEDS: std::ops::Range<u64> = 0x1AA_1100..0x1AA_1130;

/// The seeds of [`generated_sequences`].
const SEQUENCE_SEEDS: std::ops::Range<u64> = 0x1AA_1200..0x1AA_1208;

/// The steps of each generated sequence.
const SEQUENCE_STEPS: usize = 24;

/// The rasters and images of a generated scene.
struct MadeScene {
    rasters: BTreeMap<FillId, RasterId>,
    images: Vec<ImageId>,
}

impl MadeScene {
    /// Prepares with `prepare` and rasterizes the scene's fills, and makes
    /// its images. `None`, after releasing what was made, if anything was
    /// refused.
    fn new(
        rec: &mut Recorder,
        prepare: PrepareFn,
        r: &mut dyn Renderer,
        rule: &'static str,
        case: &str,
        scene: &ImageSceneDesc,
        how: Upload,
    ) -> Option<Self> {
        let mut fills = Vec::new();
        for (id, fill) in &scene.scene.fills {
            match prepare(fill) {
                Ok(prepared) => fills.push(prepared),
                Err(e) => {
                    rec.fail(rule, case, format!("{id} prepares"), format!("error: {e}"));
                    return None;
                }
            }
        }
        let made = Made::new(rec, r, rule, case, &fills, &scene.images, how)?;
        Some(Self {
            rasters: scene
                .scene
                .fills
                .keys()
                .copied()
                .zip(made.rasters)
                .collect(),
            images: made.images,
        })
    }

    fn frame(&self, scene: &ImageSceneDesc) -> Frame {
        scene
            .to_frame(&self.rasters, &self.images)
            .expect("every fill was rasterized")
    }

    fn release(self, rec: &mut Recorder, r: &mut dyn Renderer, rule: &'static str, case: &str) {
        let made = Made {
            rasters: self.rasters.into_values().collect(),
            images: self.images,
        };
        made.release(rec, r, rule, case);
    }
}

/// R47 items 9 and 10 on generated scenes ([`generate::image_scene`]),
/// each onto a seeded previous target:
///
/// 1. With the images written in pieces, for each tile size, two seeded
///    damage-only renders, then a whole-frame render.
/// 2. With every raster and image made again, each image written whole, a
///    whole-frame render at each tile size: the reference.
///
/// Then the references agree across tile sizes (R45); each whole-frame
/// render of step 1 equals the reference (R46); and each damage-only
/// render equals it on D_T and the previous target elsewhere (R44).
fn generated_scenes(rec: &mut Recorder, prepare: PrepareFn, r: &mut dyn Renderer) {
    let size = GENERATED_SURFACE;
    for seed in SCENE_SEEDS {
        let name = format!("generated image scene {seed:#x}");
        let scene = generate::image_scene(seed, size);
        let mut rng = Rng::new(seed ^ 0x00DA_4A6E);
        let previous = noise(size, seed);
        let damages: Vec<Vec<Rect>> = (0..2).map(|_| seeded_damage(&mut rng, size)).collect();

        let how = Upload::Pieces(seed);
        let Some(made) = MadeScene::new(rec, prepare, r, "R46", &name, &scene, how) else {
            rec.case();
            continue;
        };
        let frame = made.frame(&scene);
        let mut partial: Vec<(TileSize, usize, Option<Target>)> = Vec::new();
        let mut kept: Vec<(TileSize, Option<Target>)> = Vec::new();
        for tile in TileSize::ALL {
            for (k, damage) in damages.iter().enumerate() {
                let mut damaged = frame.clone();
                damaged.damage.clone_from(damage);
                let mut target = previous.clone();
                let case = format!("{name}, seeded damage {k} T{}", tile.pixels());
                let ok = render(rec, r, "R44", &case, &damaged, tile, &mut target);
                partial.push((tile, k, ok.then_some(target)));
            }
            let mut target = previous.clone();
            let case = format!("{name}, whole frame T{}", tile.pixels());
            let ok = render(rec, r, "R46", &case, &frame, tile, &mut target);
            kept.push((tile, ok.then_some(target)));
        }
        made.release(rec, r, "R46", &name);

        let how = Upload::Whole;
        let Some(made) = MadeScene::new(rec, prepare, r, "R46", &name, &scene, how) else {
            rec.case();
            continue;
        };
        let frame = made.frame(&scene);
        let mut reference: Vec<(TileSize, Option<Target>)> = Vec::new();
        for tile in TileSize::ALL {
            let mut target = previous.clone();
            let case = format!("{name}, reference T{}", tile.pixels());
            let ok = render(rec, r, "R45", &case, &frame, tile, &mut target);
            reference.push((tile, ok.then_some(target)));
        }
        made.release(rec, r, "R46", &name);

        let reference_at = |tile: TileSize| {
            reference
                .iter()
                .find(|(t, _)| *t == tile)
                .and_then(|(_, t)| t.as_ref())
        };
        let mut compare = |rule, case: String, what: &str, got: &Target, expected: &Target| {
            rec.case();
            let cmp = compare_exact(got, expected);
            if !cmp.equal() {
                rec.fail(rule, case, what, cmp);
            }
        };
        if let Some(t4) = reference_at(TileSize::T4) {
            for tile in [TileSize::T8, TileSize::T16] {
                if let Some(other) = reference_at(tile) {
                    let case = format!("{name}, whole frame T{} against T4", tile.pixels());
                    compare("R45", case, "the bytes at tile size 4", other, t4);
                }
            }
        }
        for (tile, target) in &kept {
            if let (Some(target), Some(expected)) = (target, reference_at(*tile)) {
                let case = format!("{name}, images written in pieces T{}", tile.pixels());
                let what = "the bytes with images made again and written whole";
                compare("R46", case, what, target, expected);
            }
        }
        for (tile, k, target) in &partial {
            if let (Some(target), Some(full)) = (target, reference_at(*tile)) {
                let expected = with_d_t(&previous, full, &damages[*k], *tile);
                let case = format!("{name}, seeded damage {k} T{}", tile.pixels());
                let what = "F on D_T and the previous bytes elsewhere";
                compare("R44", case, what, target, &expected);
            }
        }
    }
}

/// R47 item 12: generated scenes ([`generate::image_scene`]) render the
/// bytes `cpu` renders, at each tile size, with the whole surface damaged
/// and with seeded damage. Every raster and image is made in both.
fn equals_cpu(
    rec: &mut Recorder,
    prepare: PrepareFn,
    r: &mut dyn Renderer,
    cpu: &mut dyn Renderer,
) {
    let size = GENERATED_SURFACE;
    for seed in CPU_SEEDS {
        let name = format!("generated image scene {seed:#x} against cpu");
        let scene = generate::image_scene(seed, size);
        let mut rng = Rng::new(seed ^ 0x00DA_4A6E);
        let previous = noise(size, seed);
        let whole = Upload::Whole;
        let Some(ours) = MadeScene::new(rec, prepare, r, "R50", &name, &scene, whole) else {
            rec.case();
            continue;
        };
        let theirs = MadeScene::new(rec, prepare, cpu, "R50", &name, &scene, whole);
        if let Some(theirs) = theirs {
            let (a, b) = (ours.frame(&scene), theirs.frame(&scene));
            for tile in TileSize::ALL {
                for damaged in [false, true] {
                    rec.case();
                    let (mut a, mut b) = (a.clone(), b.clone());
                    let mut case = format!("{name} T{}", tile.pixels());
                    if damaged {
                        a.damage = seeded_damage(&mut rng, size);
                        b.damage.clone_from(&a.damage);
                        case += ", seeded damage";
                    }
                    let mut expected = previous.clone();
                    if render(rec, cpu, "R50", &case, &b, tile, &mut expected) {
                        render_and_compare(rec, r, "R50", &case, &a, tile, &previous, &expected);
                    }
                }
            }
            theirs.release(rec, cpu, "R50", &name);
        }
        ours.release(rec, r, "R50", &name);
    }
}

// ------------------------------------------------------- generated sequences

/// How [`play`] keeps rasters and images from frame to frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Keep {
    /// Kept: a step's writes go to the images held, and only the images
    /// it makes anew are released and made.
    Kept,
    /// Made again for every frame.
    MadeAgain,
}

/// Plays `sequence` into one target carried from frame to frame, with
/// each step's damage or the whole surface, and returns the target after
/// each frame. `None` after a failure, which is recorded under R46.
fn play(
    rec: &mut Recorder,
    prepare: PrepareFn,
    r: &mut dyn Renderer,
    sequence: &ImageSequence,
    keep: Keep,
    minimal: bool,
    tile: TileSize,
) -> Option<Vec<Target>> {
    let size = sequence.initial.scene.frame.size;
    let case = format!(
        "image sequence seed {:#x} T{}, {keep:?}, minimal damage {minimal}",
        sequence.seed,
        tile.pixels()
    );
    let whole = Upload::Whole;
    let first = &sequence.initial;
    let mut made = MadeScene::new(rec, prepare, r, "R46", &case, first, whole)?;
    let mut target = noise(size, sequence.seed);
    let mut out = Vec::new();
    let mut ok = true;
    for k in 0..=sequence.steps.len() {
        let step = k.checked_sub(1).map(|k| &sequence.steps[k]);
        let scene = step.map_or(first, |s| &s.scene);
        if let Some(step) = step {
            if keep == Keep::MadeAgain {
                made.release(rec, r, "R46", &case);
                made = MadeScene::new(rec, prepare, r, "R46", &case, scene, whole)?;
            } else {
                for &i in &step.made {
                    // A failed release or making leaves no id to use.
                    release_image(rec, r, "R46", &case, made.images[i]);
                    match make_image(rec, r, "R46", &case, &scene.images[i], whole) {
                        Some(id) => made.images[i] = id,
                        None => {
                            made.images.remove(i);
                            made.release(rec, r, "R46", &case);
                            return None;
                        }
                    }
                }
                for &(i, rect) in &step.written {
                    let bytes = scene.images[i].rows(rect);
                    ok &= write(rec, r, "R46", &case, made.images[i], rect, &bytes);
                }
            }
        }
        let mut frame = made.frame(scene);
        if !minimal {
            frame.damage = vec![Rect::of_surface(size)];
        }
        ok &= render(rec, r, "R46", &case, &frame, tile, &mut target);
        if !ok {
            break;
        }
        out.push(target.clone());
    }
    made.release(rec, r, "R46", &case);
    ok.then_some(out)
}

/// R47 item 10 on frames with images: generated sequences
/// ([`generate::image_sequence`]) played with rasters and images kept and
/// each step's damage equal, frame by frame, the sequence played with
/// everything made again and the whole surface damaged. A difference is
/// R46's if the play with everything made again and each step's damage
/// differs from the kept one, else R44's, as check 11 attributes it.
fn generated_sequences(rec: &mut Recorder, prepare: PrepareFn, r: &mut dyn Renderer) {
    for seed in SEQUENCE_SEEDS {
        let sequence = generate::image_sequence(seed, GENERATED_SURFACE, SEQUENCE_STEPS);
        for tile in TileSize::ALL {
            let mut run = |rec: &mut Recorder, keep, minimal| {
                play(rec, prepare, r, &sequence, keep, minimal, tile)
            };
            let kept = run(rec, Keep::Kept, true);
            let fresh = kept
                .is_some()
                .then(|| run(rec, Keep::MadeAgain, false))
                .flatten();
            let (Some(kept), Some(fresh)) = (kept, fresh) else {
                rec.case();
                continue;
            };
            let mut again = None;
            for (k, (a, b)) in kept.iter().zip(&fresh).enumerate() {
                rec.case();
                let cmp = compare_exact(a, b);
                if cmp.equal() {
                    continue;
                }
                let step = match k {
                    0 => "initial frame".to_owned(),
                    _ => format!("after {:?}", sequence.steps[k - 1].kind),
                };
                let again = again.get_or_insert_with(|| run(rec, Keep::MadeAgain, true));
                let rule = match again {
                    Some(c) if compare_exact(a, &c[k]).equal() => "R44",
                    _ => "R46",
                };
                rec.fail(
                    rule,
                    format!(
                        "image sequence seed {seed:#x} T{}, frame {k} ({step}), kept with minimal \
                         damage",
                        tile.pixels()
                    ),
                    "the frame with everything made again and full damage",
                    cmp,
                );
            }
        }
    }
}

// --------------------------------------------------------- renders into images

/// The seeds of [`check_renders_into_images`].
const INTO_SEEDS: std::ops::Range<u64> = 0x1AA_1300..0x1AA_1306;

/// The part of check 15 for a renderer that renders into images (R46: "how
/// an image's texels were written"). Two images hold the same seeded
/// texels; one is rendered into with [`RendersIntoImages`], for the other
/// the same frame is rendered into a target that holds those texels and
/// the target is uploaded. After every render the first image holds the
/// target's bytes, and drawn by a paint, enlarged and with an opacity, the
/// two give the same bytes. Covered:
///
/// - generated frames with images, with whole and seeded damage, given in
///   place of the frame's own, at every tile size;
/// - an image rendered into and then drawn by a frame that is itself
///   rendered into an image;
/// - a write before and a write after a render, with no other call
///   between, in call order;
/// - an image whose paints are opaque: the render writes the frame's bytes,
///   and opaque changes only how they are drawn;
/// - R7's errors: an image not held, a size that is not the surface's, a
///   coverage image, a paint that names the image; each leaves the image
///   unchanged.
pub fn check_renders_into_images(prepare: PrepareFn, r: &mut dyn RendersIntoImages) -> Report {
    let mut rec = Recorder::new(Check::Images);
    for seed in INTO_SEEDS {
        renders_of_a_scene(&mut rec, prepare, r, seed);
    }
    into_errors(&mut rec, r);
    rec.finish()
}

/// Renders into `image`, recording a failure under R46 on error.
fn render_into(
    rec: &mut Recorder,
    r: &mut dyn RendersIntoImages,
    case: &str,
    frame: &Frame,
    tile: TileSize,
    damage: &[Rect],
    image: ImageId,
) -> bool {
    match r.render_into_image(frame, tile, damage, image) {
        Ok(()) => true,
        Err(e) => {
            rec.fail("R46", case, "render succeeds", format!("error: {e}"));
            false
        }
    }
}

fn renders_of_a_scene(
    rec: &mut Recorder,
    prepare: PrepareFn,
    r: &mut dyn RendersIntoImages,
    seed: u64,
) {
    let size = GENERATED_SURFACE;
    let name = format!("render into an image, scene {seed:#x}");
    let scene = generate::image_scene(seed, size);
    let mut rng = Rng::new(seed);
    let whole = Upload::Whole;
    let Some(made) = MadeScene::new(rec, prepare, r, "R46", &name, &scene, whole) else {
        rec.case();
        return;
    };
    let opaque = seed % 2 == 1;
    let d = desc(size.width, size.height, ImageKind::Color);
    let start = ImageContent::new(d, noise(size, seed).into_bytes());
    let images = [start.clone(), start.clone(), start.clone()];
    let Some(own) = Made::new(rec, r, "R46", &name, &[cover_fill()], &images, whole) else {
        rec.case();
        made.release(rec, r, "R46", &name);
        return;
    };
    let cover = own.rasters[0];
    let (into, twin, second) = (own.images[0], own.images[1], own.images[2]);
    let frame = made.frame(&scene);
    let mut content = start.clone();
    let to_target = |content: &ImageContent| Target::from_bytes(size, content.texels.to_vec());
    let mut target = to_target(&content);
    for tile in TileSize::ALL {
        for (what, damage) in [
            ("whole", vec![Rect::of_surface(size)]),
            ("seeded", seeded_damage(&mut rng, size)),
        ] {
            rec.case();
            let case = format!("{name} T{}, {what} damage", tile.pixels());
            // A write, a render and a write, with nothing between.
            let before = random_write_rect(&mut rng, d);
            let bytes = random_rows(&mut rng, d, before);
            write(rec, r, "R46", &case, into, before, &bytes);
            content.write(before, &bytes);
            target = to_target(&content);
            render_into(rec, r, &case, &frame, tile, &damage, into);
            let mut damaged = frame.clone();
            damaged.damage = damage;
            render(rec, r, "R46", &case, &damaged, tile, &mut target);
            content = ImageContent::new(d, target.as_bytes().to_vec());
            expect_texels(rec, r, "R46", &case, cover, into, opaque, &content);

            let after = random_write_rect(&mut rng, d);
            let bytes = random_rows(&mut rng, d, after);
            render_into(rec, r, &case, &damaged, tile, &damaged.damage, into);
            write(rec, r, "R46", &case, into, after, &bytes);
            content.write(after, &bytes);
            expect_texels(rec, r, "R46", &case, cover, into, opaque, &content);
            let all = TexelRect::of_image(d);
            write(rec, r, "R46", &case, twin, all, &content.texels);
        }
        // Drawn enlarged, and through a second render into an image.
        let show = |image: ImageId| {
            let mut f = Frame::new(size, Color::new(80, 90, 100, 255));
            f.instances = vec![Instance {
                opacity: 200,
                ..instance(cover, Color::WHITE, 0)
            }];
            f.paints = vec![Paint {
                instance: 0,
                image,
                source: TexelRect::new(4, 5, 30, 27),
                ax: -3,
                ay: 2,
                m: 1,
                opaque,
            }];
            f
        };
        let case = format!("{name}, drawn, T{}", tile.pixels());
        compare_frames(rec, r, "R46", &case, &show(into), &show(twin));
        rec.case();
        let case = format!("{name}, drawn into a second image, T{}", tile.pixels());
        let all = [Rect::of_surface(size)];
        render_into(rec, r, &case, &frame, tile, &all, into);
        render_into(rec, r, &case, &show(into), tile, &all, second);
        let mut first = target.clone();
        render(rec, r, "R46", &case, &frame, tile, &mut first);
        write(
            rec,
            r,
            "R46",
            &case,
            twin,
            TexelRect::of_image(d),
            first.as_bytes(),
        );
        let mut chained = Target::new(size);
        render(rec, r, "R46", &case, &show(twin), tile, &mut chained);
        let chained = ImageContent::new(d, chained.into_bytes());
        expect_texels(rec, r, "R46", &case, cover, second, opaque, &chained);
        content = ImageContent::new(d, first.into_bytes());
    }
    own.release(rec, r, "R46", &name);
    made.release(rec, r, "R46", &name);
}

/// R7 on a render into an image: each error, and the image after it.
fn into_errors(rec: &mut Recorder, r: &mut dyn RendersIntoImages) {
    let name = "render into an image, errors";
    let mut rng = Rng::new(0x1AA_0013);
    let contents = [
        random_image(&mut rng, desc(12, 7, ImageKind::Color)),
        random_image(&mut rng, desc(12, 7, ImageKind::Coverage)),
        random_image(&mut rng, desc(5, 5, ImageKind::Color)),
    ];
    let whole = Upload::Whole;
    let Some(made) = Made::new(rec, r, "R7", name, &[cover_fill()], &contents, whole) else {
        rec.case();
        return;
    };
    let cover = made.rasters[0];
    let [color, coverage, other] = made.images[..] else {
        unreachable!("three images");
    };
    let unknown = unknown_image(&made.images);
    let paint = |instance, image| Paint {
        instance,
        image,
        source: TexelRect::new(0, 0, 5, 5),
        ax: 0,
        ay: 0,
        m: 0,
        opaque: false,
    };
    let frame = |width, height, paints: Vec<Paint>| {
        let mut f = Frame::new(SurfaceSize::new(width, height), Color::WHITE);
        f.instances = vec![instance(cover, Color::new(9, 9, 9, 99), 0); 3];
        f.paints = paints;
        f
    };
    let l = MAX_PAINT_ORIGIN;
    let far = Paint {
        ax: l + 1,
        ..paint(1, other)
    };
    let mismatch = |width, height| Error::ImageSizeMismatch {
        image: color,
        width: 12,
        height: 7,
        frame: SurfaceSize::new(width, height),
    };
    for (what, f, into, error) in [
        (
            "an unknown image",
            frame(12, 7, vec![paint(1, other)]),
            unknown,
            Error::UnknownImage {
                image: unknown,
                paint: None,
            },
        ),
        (
            "a wider surface",
            frame(13, 7, vec![]),
            color,
            mismatch(13, 7),
        ),
        (
            "a lower surface",
            frame(12, 6, vec![]),
            color,
            mismatch(12, 6),
        ),
        (
            "a turned surface",
            frame(7, 12, vec![]),
            color,
            mismatch(7, 12),
        ),
        (
            "a coverage image",
            frame(12, 7, vec![paint(1, other)]),
            coverage,
            Error::RenderIntoCoverage { image: coverage },
        ),
        (
            "an image that paint 1 names",
            frame(12, 7, vec![paint(0, other), paint(2, color)]),
            color,
            Error::PaintReadsTarget {
                paint: 1,
                image: color,
            },
        ),
        (
            "a frame in error",
            frame(12, 7, vec![paint(0, other), far]),
            color,
            Error::PaintOriginOutOfRange {
                paint: 1,
                ax: l + 1,
                ay: 0,
            },
        ),
    ] {
        let case = format!("render into an image: {what}");
        let damage = [Rect::new(0, 0, 12, 7)];
        let got = r.render_into_image(&f, TileSize::T8, &damage, into);
        expect_error(rec, &case, error, got);
        for (id, content) in made.images.iter().zip(&contents) {
            let case = format!("{case}: the images after it");
            expect_texels(rec, r, "R7", &case, cover, *id, false, content);
        }
    }
    made.release(rec, r, "R7", name);
}
