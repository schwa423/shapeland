// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the tests of images share: SPEC's R50, R37 and R38 written out
//! again from the text, an image drawn alone and compared with them, and
//! the order of a refused render's errors.

// Each test file includes this module and uses only part of it.
#![allow(dead_code)]

use spinext_core::limits::{MAX_DAMAGE_RECTS, MAX_RECT_COORDINATE};
use spinext_core::{
    Color, Error, FillRule, Frame, ImageDesc, ImageId, ImageKind, Instance, Paint, PreparedFill,
    RasterId, RasterValue, Rect, Renderer, SurfaceSize, Target, TexelRect, TileSize,
};
use spinext_metal::model::ModelRenderer;
use spinext_metal::model::composite::Rgba8;
use spinext_metal::model::image::{self, ImageInputs, ImageRow, ImageTables};
use spinext_metal::model::place::{self, Damage};
use spinext_metal::model::pool::RasterPool;
use spinext_metal::model::{rasterize, sort};
use spinext_testkit::compare::compare_exact;
use spinext_testkit::conformance::RendersIntoImages;
use spinext_testkit::generate;
use spinext_testkit::goldens::ImageGoldenScene;
use spinext_testkit::image_scene::{ImageContent, footprint};
use spinext_testkit::rng::Rng;

use super::stage_check::{Staged, fill, rect, target_pattern};

/// The clip rectangle that cuts nothing.
pub const EVERYWHERE: Rect = Rect::new(-1 << 20, -1 << 20, 1 << 20, 1 << 20);

/// A colour or coverage image's description.
pub fn desc(width: u32, height: u32, kind: ImageKind) -> ImageDesc {
    ImageDesc {
        width,
        height,
        kind,
    }
}

/// An image of `desc` with seeded bytes, most of which break R5.
pub fn random_image(rng: &mut Rng, desc: ImageDesc) -> ImageContent {
    let n = desc.width as usize * desc.height as usize * desc.kind.texel_bytes();
    ImageContent::new(desc, (0..n).map(|_| rng.next_u64() as u8).collect())
}

/// An image of `desc` whose every byte is 0.
pub fn zero_image(desc: ImageDesc) -> ImageContent {
    let n = desc.width as usize * desc.height as usize * desc.kind.texel_bytes();
    ImageContent::new(desc, vec![0; n])
}

/// R4: the integer nearest v / 255.
pub fn div255(v: u32) -> u32 {
    (2 * v + 255) / 510
}

/// R50's value at surface pixel (`x`, `y`) of `paint`, whose image is
/// `image`, after alpha 255 for an opaque paint and the clamp: four
/// channels, or the one of a coverage image four times. Every quantity a
/// signed 64-bit integer and every division a division, as the text has it.
pub fn r50(image: &ImageContent, paint: &Paint, x: i32, y: i32) -> [u8; 4] {
    let s = 1i64 << paint.m;
    let r = paint.source;
    let axis = |at: i32, origin: i32, first: u32, end: u32| {
        let n = 2 * (i64::from(at) - i64::from(origin)) + 1 - s;
        let i = n.div_euclid(2 * s);
        let w = n - 2 * s * i;
        let texel = |i: i64| first + i.clamp(0, i64::from(end - first) - 1) as u32;
        (texel(i), texel(i + 1), w)
    };
    let (u0, u1, wx) = axis(x, paint.ax, r.u0, r.u1);
    let (v0, v1, wy) = axis(y, paint.ay, r.v0, r.v1);
    let bytes = image.desc.kind.texel_bytes();
    let value = |c: usize| {
        let t = |u, v| i64::from(image.texel(u, v)[c % bytes]);
        let sum = (2 * s - wx) * (2 * s - wy) * t(u0, v0)
            + wx * (2 * s - wy) * t(u1, v0)
            + (2 * s - wx) * wy * t(u0, v1)
            + wx * wy * t(u1, v1);
        ((sum + 2 * s * s) / (4 * s * s)) as u8
    };
    let mut p = [value(0), value(1), value(2), value(3)];
    if image.desc.kind == ImageKind::Color {
        if paint.opaque {
            p[3] = 255;
        }
        p = p.map(|c| c.min(p[3]));
    }
    p
}

/// R38: the source colour of an instance of `color` and `opacity` with
/// coverage 255 and `paint`, at a pixel of its footprint.
pub fn source(
    image: &ImageContent,
    paint: &Paint,
    color: Color,
    opacity: u8,
    x: i32,
    y: i32,
) -> [u8; 4] {
    let p = r50(image, paint, x, y);
    let (cov, c) = match image.desc.kind {
        ImageKind::Color => (255, p),
        ImageKind::Coverage => (u32::from(p[0]), color.to_bytes()),
    };
    let s = div255(cov * u32::from(opacity));
    c.map(|c| div255(u32::from(c) * s) as u8)
}

/// R39: `src` composited onto `dst`.
pub fn over(src: [u8; 4], dst: [u8; 4]) -> [u8; 4] {
    let inv = 255 - u32::from(src[3]);
    std::array::from_fn(|c| (u32::from(src[c]) + div255(u32::from(dst[c]) * inv)) as u8)
}

/// A rectangle over every pixel of a surface of up to 2,048 on a side,
/// on `r`.
pub fn cover(r: &mut dyn Renderer) -> RasterId {
    r.rasterize(&cover_fill()).expect("the cover rasterizes")
}

/// The fill of [`cover`].
pub fn cover_fill() -> PreparedFill {
    fill(rect(-1, -1, 2050, 2050), FillRule::NonZero)
}

/// An instance of `raster` that nothing cuts.
pub fn whole(raster: RasterId, color: Color, opacity: u8) -> Instance {
    Instance {
        raster,
        dx: 0,
        dy: 0,
        color,
        opacity,
        clip: EVERYWHERE,
        group: 0,
    }
}

/// A paint of instance 0 with all of an image of `desc` at m = 0 from the
/// surface's first pixel.
pub fn plain_paint(image: ImageId, desc: ImageDesc, opaque: bool) -> Paint {
    Paint {
        instance: 0,
        image,
        source: TexelRect::of_image(desc),
        ax: 0,
        ay: 0,
        m: 0,
        opaque,
    }
}

/// One instance of `cover` of `color` and `opacity` with `paint` over
/// `background`, all of it damaged.
pub fn painted_frame(
    size: SurfaceSize,
    background: Color,
    cover: RasterId,
    (color, opacity): (Color, u8),
    paint: Paint,
) -> Frame {
    let mut f = Frame::new(size, background);
    f.instances = vec![whole(cover, color, opacity)];
    f.paints = vec![paint];
    f.damage = vec![Rect::of_surface(size)];
    f
}

/// What [`painted_frame`] draws, by [`r50`], [`source`] and [`over`].
pub fn painted_target(
    size: SurfaceSize,
    background: Color,
    (color, opacity): (Color, u8),
    paint: &Paint,
    image: &ImageContent,
) -> Target {
    let area = footprint(paint);
    let mut bytes = Vec::with_capacity(4 * (size.width * size.height) as usize);
    for y in 0..size.height as i32 {
        for x in 0..size.width as i32 {
            let inside = (area.x0..area.x1).contains(&x) && (area.y0..area.y1).contains(&y);
            let back = background.to_bytes();
            let pixel = if inside {
                over(source(image, paint, color, opacity, x, y), back)
            } else {
                back
            };
            bytes.extend(pixel);
        }
    }
    Target::from_bytes(size, bytes)
}

/// Draws `image` alone, a pixel a texel, by a paint that is `opaque` or
/// not, and requires it to hold `content`. A colour image is drawn onto
/// (0, 0, 0, 0), which shows each texel after the clamp; a coverage image
/// in opaque white, which shows each byte.
#[track_caller]
pub fn expect_image(
    what: &str,
    r: &mut dyn Renderer,
    cover: RasterId,
    image: ImageId,
    opaque: bool,
    content: &ImageContent,
) {
    let d = content.desc;
    let size = SurfaceSize::new(d.width, d.height);
    let how = (Color::WHITE, 255);
    let paint = plain_paint(image, d, opaque);
    let frame = painted_frame(size, Color::TRANSPARENT, cover, how, paint);
    let mut got = Target::new(size);
    r.render(&frame, TileSize::T16, &mut got)
        .unwrap_or_else(|e| panic!("{what}: drawing the image: {e}"));
    let want = painted_target(size, Color::TRANSPARENT, how, &paint, content);
    let cmp = compare_exact(&got, &want);
    assert!(cmp.equal(), "{what}: the image's texels differ: {cmp}");
}

/// A renderer's render into an image, behind the test kit's trait.
pub trait IntoImage: Renderer {
    /// `render_into_image` or `render_to_image`, waited for or not.
    fn draw_into(
        &mut self,
        frame: &Frame,
        tile: TileSize,
        damage: &[Rect],
        image: ImageId,
    ) -> Result<(), Error>;
}

impl IntoImage for ModelRenderer {
    fn draw_into(
        &mut self,
        frame: &Frame,
        tile: TileSize,
        damage: &[Rect],
        image: ImageId,
    ) -> Result<(), Error> {
        self.render_into_image(frame, tile, damage, image)
    }
}

#[cfg(target_os = "macos")]
impl IntoImage for spinext_metal::renderer::MetalRenderer {
    fn draw_into(
        &mut self,
        frame: &Frame,
        tile: TileSize,
        damage: &[Rect],
        image: ImageId,
    ) -> Result<(), Error> {
        self.render_to_image(frame, tile, damage, image).map(|_| ())
    }
}

/// `R` as the test kit's [`RendersIntoImages`].
pub struct AsKit<R>(pub R);

impl<R: IntoImage> Renderer for AsKit<R> {
    fn name(&self) -> &str {
        self.0.name()
    }
    fn rasterize(&mut self, fill: &PreparedFill) -> Result<RasterId, Error> {
        self.0.rasterize(fill)
    }
    fn release(&mut self, raster: RasterId) -> Result<(), Error> {
        self.0.release(raster)
    }
    fn raster_value(&mut self, raster: RasterId) -> Result<RasterValue, Error> {
        self.0.raster_value(raster)
    }
    fn render(&mut self, frame: &Frame, tile: TileSize, target: &mut Target) -> Result<(), Error> {
        self.0.render(frame, tile, target)
    }
    fn create_image(&mut self, desc: ImageDesc) -> Result<ImageId, Error> {
        self.0.create_image(desc)
    }
    fn write_image(&mut self, image: ImageId, rect: TexelRect, bytes: &[u8]) -> Result<(), Error> {
        self.0.write_image(image, rect, bytes)
    }
    fn release_image(&mut self, image: ImageId) -> Result<(), Error> {
        self.0.release_image(image)
    }
}

impl<R: IntoImage> RendersIntoImages for AsKit<R> {
    fn render_into_image(
        &mut self,
        frame: &Frame,
        tile: TileSize,
        damage: &[Rect],
        image: ImageId,
    ) -> Result<(), Error> {
        self.0.draw_into(frame, tile, damage, image)
    }
}

/// Makes `content` on `r`, written whole.
#[track_caller]
pub fn make(r: &mut dyn Renderer, content: &ImageContent) -> ImageId {
    let id = r.create_image(content.desc).expect("an image is made");
    r.write_image(id, TexelRect::of_image(content.desc), &content.texels)
        .expect("the image is written");
    id
}

/// The order of the errors of a render into an image: the frame's, the
/// damage's, an image not held, its size, its kind, a paint that names it.
/// One render has every fault that can be had at once; each is mended in
/// turn, and the next is reported. No call changes an image.
///
/// The order is a ruling of step i5-t that the owner has not seen; SPEC
/// and design/024 give none.
pub fn into_error_order<R: IntoImage>(r: &mut R) {
    let mut rng = Rng::new(0x1AA_0050);
    let size = SurfaceSize::new(12, 7);
    let contents = [
        // Neither the surface's size nor a colour image.
        random_image(&mut rng, desc(9, 7, ImageKind::Coverage)),
        random_image(&mut rng, desc(12, 7, ImageKind::Coverage)),
        random_image(&mut rng, desc(12, 7, ImageKind::Color)),
    ];
    let ids = contents.each_ref().map(|c| make(r, c));
    let unknown = ImageId(ids.iter().map(|i| i.0).max().unwrap() + 100);
    let raster = cover(r);
    let paint = |instance, image| Paint {
        instance,
        image,
        source: TexelRect::new(0, 0, 9, 7),
        ax: 0,
        ay: 0,
        m: 0,
        opaque: false,
    };
    let mut frame = Frame::new(size, Color::WHITE);
    frame.instances = vec![whole(raster, Color::new(9, 9, 9, 99), 255); 3];
    // Each image under a paint, so that whichever is rendered into is named.
    frame.paints = (0..3).map(|k| paint(k, ids[k as usize])).collect();
    let mut broken = frame.clone();
    broken.paints[1].m = 9;
    let mut absent = frame.clone();
    absent.paints[2].image = unknown;
    let fine = Rect::of_surface(size);
    let far = Rect::new(0, 0, MAX_RECT_COORDINATE + 1, 1);
    let many = vec![far; MAX_DAMAGE_RECTS + 1];
    let steps: [(&str, &Frame, &[Rect], ImageId, Error); 8] = [
        (
            "a paint in error",
            &broken,
            &many,
            unknown,
            Error::PaintEnlargement { paint: 1, m: 9 },
        ),
        (
            "a paint with an image not held",
            &absent,
            &many,
            unknown,
            Error::UnknownImage {
                image: unknown,
                paint: Some(2),
            },
        ),
        (
            "too many rectangles",
            &frame,
            &many,
            unknown,
            Error::TooManyDamageRects { count: many.len() },
        ),
        (
            "a rectangle out of range",
            &frame,
            &[fine, far],
            unknown,
            Error::DamageOutOfRange {
                index: 1,
                rect: far,
            },
        ),
        (
            "an image not held",
            &frame,
            &[fine],
            unknown,
            Error::UnknownImage {
                image: unknown,
                paint: None,
            },
        ),
        (
            "a coverage image of another size",
            &frame,
            &[fine],
            ids[0],
            Error::ImageSizeMismatch {
                image: ids[0],
                width: 9,
                height: 7,
                frame: size,
            },
        ),
        (
            "a coverage image",
            &frame,
            &[fine],
            ids[1],
            Error::RenderIntoCoverage { image: ids[1] },
        ),
        (
            "an image that paint 2 names",
            &frame,
            &[fine],
            ids[2],
            Error::PaintReadsTarget {
                paint: 2,
                image: ids[2],
            },
        ),
    ];
    for (what, frame, damage, image, error) in steps {
        let got = r.draw_into(frame, TileSize::T8, damage, image);
        assert_eq!(got, Err(error), "{what}");
        for (id, content) in ids.iter().zip(&contents) {
            expect_image(what, r, raster, *id, false, content);
        }
    }
    for id in ids {
        r.release_image(id).expect("an image held");
    }
}

/// Where each of `images` lies in a pool that holds them with words
/// between, from word 3.
pub fn bases(images: &[ImageContent]) -> Vec<ImageRow> {
    let mut base = 3;
    images
        .iter()
        .map(|i| {
            let row = image::image_row(i.desc, base);
            base += row.words + 5;
            row
        })
        .collect()
}

/// A pool holding `images` at `rows`, 0xA5 in every other byte.
pub fn pool_of(images: &[ImageContent], rows: &[ImageRow]) -> Vec<u32> {
    let end = rows.iter().map(|r| r.base + r.words).max().unwrap_or(0) + 7;
    let mut pool = vec![0xA5A5_A5A5; end as usize];
    for (image, row) in images.iter().zip(rows) {
        for v in 0..image.desc.height {
            for u in 0..image.desc.width {
                set_texel(&mut pool, row, image.desc.kind, (u, v), image.texel(u, v));
            }
        }
    }
    pool
}

/// The pool layout of design/024 section 3, by hand.
fn set_texel(pool: &mut [u32], row: &ImageRow, kind: ImageKind, (u, v): (u32, u32), t: &[u8]) {
    let line = row.base + v * row.stride;
    match kind {
        ImageKind::Color => pool[(line + u) as usize] = u32::from_le_bytes(t.try_into().unwrap()),
        ImageKind::Coverage => {
            let word = &mut pool[(line + u / 4) as usize];
            let mut bytes = word.to_le_bytes();
            bytes[(u % 4) as usize] = t[0];
            *word = u32::from_le_bytes(bytes);
        }
    }
}

/// The bytes of texel (u, v) in `pool`.
pub fn texel_of(pool: &[u32], row: &ImageRow, kind: ImageKind, (u, v): (u32, u32)) -> Vec<u8> {
    let line = row.base + v * row.stride;
    match kind {
        ImageKind::Color => pool[(line + u) as usize].to_le_bytes().to_vec(),
        ImageKind::Coverage => {
            vec![pool[(line + u / 4) as usize].to_le_bytes()[(u % 4) as usize]]
        }
    }
}

/// The generated scene of `seed` in the golden scenes' form, moved by
/// (`dx`, `dy`) pixels, the surface left where it is.
pub fn generated(seed: u64, size: SurfaceSize, (dx, dy): (i32, i32)) -> ImageGoldenScene {
    let d = generate::image_scene(seed, size);
    let ids = d
        .scene
        .fills
        .keys()
        .enumerate()
        .map(|(k, &f)| (f, RasterId(k as u32)))
        .collect();
    let images: Vec<ImageId> = (0..d.images.len() as u32).map(ImageId).collect();
    let mut frame = d.to_frame(&ids, &images).expect("every fill");
    for ins in &mut frame.instances {
        (ins.dx, ins.dy) = (ins.dx + dx, ins.dy + dy);
        let c = ins.clip;
        ins.clip = Rect::new(c.x0 + dx, c.y0 + dy, c.x1 + dx, c.y1 + dy);
    }
    for clip in frame.groups.iter_mut().filter_map(|g| g.clip.as_mut()) {
        (clip.dx, clip.dy) = (clip.dx + dx, clip.dy + dy);
    }
    for p in &mut frame.paints {
        (p.ax, p.ay) = (p.ax + dx, p.ay + dy);
    }
    ImageGoldenScene {
        name: format!("generated {seed:#x} by ({dx}, {dy})"),
        fills: d
            .scene
            .fills
            .values()
            .map(|f| spinext_core::prepare(f).expect("a valid fill"))
            .collect(),
        images: d.images,
        frame,
    }
}

/// Every buffer of one render of a scene with images as the model writes
/// it, and what the image form of composite reads besides.
pub struct StagedImages {
    /// The stages' buffers, composite's the image form's.
    pub staged: Staged,
    /// The rows.
    pub tables: ImageTables,
    /// The image pool.
    pub pool: Vec<u32>,
}

impl StagedImages {
    /// [`Staged::run`] of `scene` with its images, whole frame damaged.
    pub fn run(scene: &ImageGoldenScene, tile: TileSize) -> Self {
        let mut frame = scene.frame.clone();
        let size = frame.size;
        frame.damage = vec![Rect::of_surface(size)];
        let mut rasters = RasterPool::default();
        for f in &scene.fills {
            let rule = rasterize::rule_word(f.rule);
            let (buffers, _) = rasterize::rasterize(&rasterize::segments_of(f), rule);
            rasters.add(buffers);
        }
        let rows = bases(&scene.images);
        let pool = pool_of(&scene.images, &rows);
        let mut frame_tables = place::frame_tables(&frame, |id| id.0);
        let tables = image::image_tables(&frame, &mut frame_tables, |id| {
            let k = id.0 as usize;
            (rows[k], scene.images[k].desc)
        });
        let damage = Damage::of(&frame.damage, tile, size);
        let view = rasters.view();
        let items = place::place_items(&frame_tables, view.headers, &damage, tile, size);
        let capacity = spinext_core::layout::MAX_KEY_CAPACITY;
        let placed = place::place(&items, &frame_tables, &view, &damage, tile, capacity);
        let total = placed.counts[spinext_core::layout::COUNT_TOTAL as usize];
        let sorted = sort::sort_keys(&placed.keys);
        let ranges = sort::segment(&sorted, &damage, total);
        let target_in = target_pattern(size.width as usize * size.height as usize);
        let (mut target_out, mut counts_out) = (target_in.clone(), placed.counts.clone());
        let mut staged = Staged {
            what: format!("{}, T{}", scene.name, tile.pixels()),
            tile,
            size,
            frame,
            pool: rasters,
            tables: frame_tables,
            damage,
            items,
            placed,
            sorted,
            ranges,
            target_in,
            target_out: Vec::new(),
            counts_out: Vec::new(),
        };
        let images = ImageInputs {
            tables: &tables,
            pool: &pool,
        };
        let inputs = staged.composite_inputs();
        image::composite_images::<Rgba8>(&inputs, &images, &mut target_out, &mut counts_out);
        (staged.target_out, staged.counts_out) = (target_out, counts_out);
        Self {
            staged,
            tables,
            pool,
        }
    }

    /// The image form's further inputs.
    pub fn images(&self) -> ImageInputs<'_> {
        ImageInputs {
            tables: &self.tables,
            pool: &self.pool,
        }
    }
}

/// Requires the words of a buffer to be the model's, naming the first
/// that is not.
#[track_caller]
pub fn assert_words(what: &str, buffer: &str, got: &[u32], want: &[u32]) {
    assert_eq!(got.len(), want.len(), "{what}: {buffer}: length");
    if let Some(i) = (0..got.len()).find(|&i| got[i] != want[i]) {
        let n = got.iter().zip(want).filter(|(g, w)| g != w).count();
        let (g, w) = (got[i], want[i]);
        panic!("{what}: {buffer}: word {i} is {g:#010x}, not {w:#010x}; {n} differ");
    }
}
