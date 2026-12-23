// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An opaque paint (R50) belongs to the use of an image, not to the image
//! (D-130): the cases that `model_opaque_paint.rs` runs on `cpu`, `simd`
//! and the staged model, and `gpu_opaque_paint.rs` on `metal`.
//!
//! What a frame must show is worked out here from SPEC's R38, R39 and R50
//! (the test file's `image_cases`), never by another renderer.

// Each test file includes this module and uses only part of it.
#![allow(dead_code)]

use spinext_core::{
    Color, Frame, ImageId, ImageKind, Paint, RasterId, Rect, Renderer, SurfaceSize, Target,
    TexelRect, TileSize,
};
use spinext_testkit::compare::compare_exact;
use spinext_testkit::image_scene::{ImageContent, footprint, pixels_reading};
use spinext_testkit::rng::Rng;

use super::image_cases::{IntoImage, cover, desc, div255, expect_image, make, over, source, whole};

/// The surface: its right and bottom edges cut tiles of 16 pixels.
pub const SIZE: SurfaceSize = SurfaceSize::new(40, 24);
const TRANSLUCENT: Color = Color::new(100, 0, 40, 180);
const OTHER: Color = Color::new(0, 90, 60, 120);
const SOLID: Color = Color::new(20, 140, 60, 255);

/// A renderer under test, and its work counter if it has one.
pub trait Counted: Renderer {
    /// The keys (an instance in a tile) that the last render of a surface
    /// of `size` left out because an opaque instance hides them (R41).
    fn skipped(&mut self, size: SurfaceSize, tile: TileSize) -> Option<u64>;
}

/// One instance over the whole surface, with coverage 255.
#[derive(Clone, Copy, Debug)]
pub struct Layer {
    color: Color,
    opacity: u8,
    /// Its paint, `image` an index into the images; `instance` is not
    /// read.
    paint: Option<Paint>,
}

impl Layer {
    pub fn plain(color: Color) -> Self {
        Self {
            color,
            opacity: 255,
            paint: None,
        }
    }

    /// Image `image` of `content`'s size, enlarged by 2^`m` from
    /// (`ax`, `ay`), in an instance of `color`.
    fn image(
        image: u32,
        content: &ImageContent,
        (ax, ay, m): (i32, i32, u8),
        opaque: bool,
        color: Color,
    ) -> Self {
        Self {
            color,
            opacity: 255,
            paint: Some(Paint {
                instance: u32::MAX,
                image: ImageId(image),
                source: TexelRect::of_image(content.desc),
                ax,
                ay,
                m,
                opaque,
            }),
        }
    }

    /// Image 0, `content`, a pixel a texel from the surface's first pixel.
    pub fn at_origin(content: &ImageContent, opaque: bool) -> Self {
        Self::image(0, content, (0, 0, 0), opaque, Color::WHITE)
    }
}

/// The frame of `layers`, the first at the bottom, all of it damaged.
pub fn frame_of(background: Color, cover: RasterId, ids: &[ImageId], layers: &[Layer]) -> Frame {
    let mut f = Frame::new(SIZE, background);
    for (k, l) in layers.iter().enumerate() {
        f.instances.push(whole(cover, l.color, l.opacity));
        if let Some(p) = l.paint {
            f.paints.push(Paint {
                instance: k as u32,
                image: ids[p.image.0 as usize],
                ..p
            });
        }
    }
    f.damage = vec![Rect::of_surface(SIZE)];
    f
}

/// What [`frame_of`] shows: R38, R39 and R50 at every pixel.
fn picture(background: Color, images: &[ImageContent], layers: &[Layer]) -> Target {
    let mut out = Target::new(SIZE);
    for y in 0..SIZE.height as i32 {
        for x in 0..SIZE.width as i32 {
            let mut dst = background.to_bytes();
            for l in layers {
                let src = match &l.paint {
                    Some(p) if !contains(footprint(p), x, y) => continue,
                    Some(p) => source(&images[p.image.0 as usize], p, l.color, l.opacity, x, y),
                    None => l
                        .color
                        .to_bytes()
                        .map(|c| div255(u32::from(c) * u32::from(l.opacity)) as u8),
                };
                dst = over(src, dst);
            }
            out.set_pixel(x as u32, y as u32, Color::from_bytes(dst));
        }
    }
    out
}

fn contains(r: Rect, x: i32, y: i32) -> bool {
    (r.x0..r.x1).contains(&x) && (r.y0..r.y1).contains(&y)
}

#[track_caller]
fn assert_same(what: &str, got: &Target, want: &Target) {
    let cmp = compare_exact(got, want);
    assert!(cmp.equal(), "{what}: {cmp}");
}

/// Draws the layers onto a target of other bytes, requires
/// [`picture`]'s pixels, and returns them.
#[track_caller]
fn draw(
    what: &str,
    r: &mut dyn Counted,
    cover: RasterId,
    (ids, images): (&[ImageId], &[ImageContent]),
    (background, layers): (Color, &[Layer]),
    tile: TileSize,
) -> Target {
    let frame = frame_of(background, cover, ids, layers);
    let mut got = Target::filled(SIZE, Color::new(1, 2, 3, 4));
    r.render(&frame, tile, &mut got)
        .unwrap_or_else(|e| panic!("{what}: {e}"));
    let what = format!("{what}, T{}", tile.pixels());
    assert_same(&what, &got, &picture(background, images, layers));
    got
}

/// A colour image with every alpha in `alphas`, the other bytes any.
pub fn colors(rng: &mut Rng, (w, h): (u32, u32), alphas: core::ops::Range<usize>) -> ImageContent {
    let n = alphas.len();
    let texels = (0..w * h)
        .flat_map(|_| {
            let [r, g, b, _] = (rng.next_u64() as u32).to_le_bytes();
            [r, g, b, (alphas.start + rng.below(n)) as u8]
        })
        .collect();
    ImageContent::new(desc(w, h, ImageKind::Color), texels)
}

/// The tiles of the surface at `tile` whose first column is at least `x0`.
fn tiles_from(x0: u32, tile: TileSize) -> u64 {
    let t = tile.pixels();
    let columns = (0..SIZE.width.div_ceil(t)).filter(|c| c * t >= x0).count();
    columns as u64 * u64::from(SIZE.height.div_ceil(t))
}

// ------------------------------------------------------------ the cases

/// One texel (200, 100, 50, 128) in two paints of one frame, by hand:
/// (200, 100, 50, 255) where the paint is opaque, and with the clamp to
/// alpha (128, 100, 50, 128) where it is not, whichever comes first. Then
/// seeded texels of alpha below 255: side by side, one above the other,
/// and enlarged over each other at less than full opacity.
pub fn both_ways_in_one_frame(r: &mut dyn Counted) {
    let cover = cover(r);
    let mut rng = Rng::new(0x0130_0001);
    let one = ImageContent::new(desc(1, 1, ImageKind::Color), vec![200, 100, 50, 128]);
    let many = colors(&mut rng, (20, 24), 0..255);
    let images = [one, many];
    let ids = images.each_ref().map(|c| make(r, c));
    let held = (&ids[..], &images[..]);
    let clear = Color::TRANSPARENT;
    for tile in TileSize::ALL {
        for first in [true, false] {
            let what = format!("the first opaque: {first}");
            let at = |image: u32, place, opaque| {
                Layer::image(image, &images[image as usize], place, opaque, SOLID)
            };

            let layers = [at(0, (3, 2, 0), first), at(0, (4, 2, 0), !first)];
            let got = draw(&what, r, cover, held, (clear, &layers), tile);
            let seen = [3, 4].map(|x| got.pixel(x, 2).to_bytes());
            let mut want = [[200, 100, 50, 255], [128, 100, 50, 128]];
            if !first {
                want.reverse();
            }
            assert_eq!(seen, want, "{what}, T{}", tile.pixels());

            let layers = [at(1, (0, 0, 0), first), at(1, (20, 0, 0), !first)];
            let got = draw(&what, r, cover, held, (clear, &layers), tile);
            for (x0, opaque) in [(0, first), (20, !first)] {
                for (x, y) in (0..24).flat_map(|y| (0..20).map(move |x| (x, y))) {
                    let stored = images[1].texel(x, y)[3];
                    let alpha = got.pixel(x0 + x, y).to_bytes()[3];
                    let want = if opaque { 255 } else { stored };
                    assert_eq!(alpha, want, "{what}: alpha of texel ({x}, {y}) at {x0}");
                }
            }

            let what = format!("{what}, stacked");
            let layers = [at(1, (9, 0, 0), first), at(1, (9, 0, 0), !first)];
            draw(&what, r, cover, held, (TRANSLUCENT, &layers), tile);
            let mut layers: Vec<Layer> = (0..6u8)
                .map(|k| {
                    let place = (6 * i32::from(k) - 9, 3 * i32::from(k) - 7, k % 3);
                    at(1, place, (k % 2 == 0) == first)
                })
                .collect();
            for (l, o) in layers.iter_mut().zip([255, 200, 90, 255, 131, 255]) {
                l.opacity = o;
            }
            draw(&what, r, cover, held, (TRANSLUCENT, &layers), tile);
        }
    }
}

/// The flag on a paint of a coverage image changes no pixel, whatever the
/// texels, the enlargement and the instance's colour, and hides nothing
/// below it.
pub fn no_effect_on_coverage(r: &mut dyn Counted) {
    let cover = cover(r);
    let mut rng = Rng::new(0x0130_0002);
    let d = desc(40, 24, ImageKind::Coverage);
    let bytes = |f: &mut dyn FnMut() -> u8| (0..40 * 24).map(|_| f()).collect();
    let images = [
        ImageContent::new(d, bytes(&mut || rng.next_u64() as u8)),
        ImageContent::new(d, bytes(&mut || 255)),
        ImageContent::new(d, bytes(&mut || 0)),
    ];
    let ids = images.each_ref().map(|c| make(r, c));
    let held = (&ids[..], &images[..]);
    for tile in TileSize::ALL {
        for (image, content) in (0..).zip(&images) {
            for color in [SOLID, OTHER] {
                for m in 0..4 {
                    let what = format!("coverage image {image}, {color:?}, m {m}");
                    let [off, on] = [false, true].map(|opaque| {
                        let place = (-3 * i32::from(m), -2 * i32::from(m), m);
                        let layers = [
                            Layer::plain(TRANSLUCENT),
                            Layer::image(image, content, place, opaque, color),
                        ];
                        let what = format!("{what}, opaque {opaque}");
                        let got = draw(&what, r, cover, held, (Color::WHITE, &layers), tile);
                        (got, r.skipped(SIZE, tile))
                    });
                    assert_same(&format!("{what}: on against off"), &on.0, &off.0);
                    assert_eq!(on.1, off.1, "{what}: keys skipped, on against off");
                }
            }
        }
    }
}

/// What lies below an opaque paint is left out, and only there: the same
/// image under a paint that is not opaque shows all that is below, and
/// no key is left out. Counted in keys, one an instance a tile, for the
/// renderers that count them.
pub fn the_skip_follows_the_paint(r: &mut dyn Counted) {
    let cover = cover(r);
    let mut rng = Rng::new(0x0130_0003);
    // Alphas of 1 to 200: what is below shows through every texel, unless
    // the paint is opaque.
    let images = [colors(&mut rng, (40, 24), 1..201)];
    let ids = [make(r, &images[0])];
    let held = (&ids[..], &images[..]);
    let image = |opaque| Layer::at_origin(&images[0], opaque);
    let (a, b) = (Layer::plain(TRANSLUCENT), Layer::plain(OTHER));
    let bg = Color::WHITE;
    for tile in TileSize::ALL {
        let tiles = tiles_from(0, tile);
        let counted = |r: &mut dyn Counted, what: &str, want: u64| {
            if let Some(got) = r.skipped(SIZE, tile) {
                assert_eq!(got, want, "{what}, T{}: keys skipped", tile.pixels());
            }
        };

        let on = draw("on", r, cover, held, (bg, &[a, b, image(true)]), tile);
        counted(r, "on", 2 * tiles);
        let alone = draw("alone", r, cover, held, (bg, &[image(true)]), tile);
        counted(r, "alone", 0);
        assert_same("nothing below an opaque paint shows", &on, &alone);

        let off = draw("off", r, cover, held, (bg, &[a, b, image(false)]), tile);
        counted(r, "off", 0);
        for (what, below) in [("without a", b), ("without b", a)] {
            let got = draw(what, r, cover, held, (bg, &[below, image(false)]), tile);
            counted(r, what, 0);
            assert!(
                !compare_exact(&got, &off).equal(),
                "{what}: both layers below show"
            );
        }

        // Both paints in one frame: the skip starts from the opaque one.
        let layers = [a, image(true), b, image(false)];
        draw("on below off", r, cover, held, (bg, &layers), tile);
        counted(r, "on below off", tiles);
        let layers = [a, image(false), b, image(true)];
        draw("off below on", r, cover, held, (bg, &layers), tile);
        counted(r, "off below on", 3 * tiles);

        // Only where the paint is: here from column 16 on.
        for opaque in [true, false] {
            let part = Layer::image(0, &images[0], (16, 0, 0), opaque, SOLID);
            let what = format!("from column 16, opaque {opaque}");
            draw(&what, r, cover, held, (bg, &[a, b, part]), tile);
            let hidden = 2 * tiles_from(16, tile);
            counted(r, &what, if opaque { hidden } else { 0 });
        }
    }
}

/// R46: two paints that differ only in the flag draw alike where every
/// alpha read is 255, and unlike at each pixel that reads the one texel
/// whose alpha is not. A paint of an equal image draws as one of the same
/// image with the same flag.
pub fn alike_when_every_alpha_is_255(r: &mut dyn Counted) {
    const AT: (u32, u32) = (7, 5);
    let cover = cover(r);
    let mut rng = Rng::new(0x0130_0004);
    let full = colors(&mut rng, (40, 24), 255..256);
    let with_alpha = |a: u8| {
        let mut c = full.clone();
        let t = full.texel(AT.0, AT.1);
        let rect = TexelRect::new(AT.0, AT.1, AT.0 + 1, AT.1 + 1);
        c.write(rect, &[t[0], t[1], t[2], a]);
        c
    };
    let images = [full.clone(), with_alpha(254), with_alpha(0), with_alpha(0)];
    let ids = images.each_ref().map(|c| make(r, c));
    let held = (&ids[..], &images[..]);
    let clear = Color::TRANSPARENT;
    for tile in TileSize::ALL {
        // An alpha of 254 is lost in the rounding where its weight is
        // small, so it is drawn at m = 0 only.
        for (image, m) in [(0, 0), (0, 1), (0, 3), (1, 0), (2, 0), (2, 1), (2, 3)] {
            let what = format!("image {image}, m {m}");
            // The odd texel's pixels lie inside the surface.
            let place = (12 - (7 << m), 9 - (5 << m), m);
            let paint = |opaque| Layer::image(image, &images[0], place, opaque, SOLID);
            let [off, on] = [false, true].map(|opaque| {
                let what = format!("{what}, opaque {opaque}");
                draw(&what, r, cover, held, (clear, &[paint(opaque)]), tile)
            });
            let p = paint(true).paint.expect("a paint");
            let odd = pixels_reading(&p, TexelRect::new(AT.0, AT.1, AT.0 + 1, AT.1 + 1));
            assert!(!odd.is_empty() && odd.x0 >= 0 && odd.y0 >= 0, "{odd:?}");
            assert!(odd.x1 <= 40 && odd.y1 <= 24, "{odd:?}");
            for y in 0..SIZE.height {
                for x in 0..SIZE.width {
                    let differs = off.pixel(x, y) != on.pixel(x, y);
                    let want = image != 0 && contains(odd, x as i32, y as i32);
                    assert_eq!(
                        differs,
                        want,
                        "{what}, T{}: pixel ({x}, {y})",
                        tile.pixels()
                    );
                }
            }
        }
        // One image or two equal ones, by paints with the same flags.
        for first in [true, false] {
            let [one, two] = [2, 3].map(|second| {
                let layers = [
                    Layer::image(2, &images[2], (0, 0, 0), first, SOLID),
                    Layer::image(second, &images[2], (5, 3, 0), !first, SOLID),
                ];
                let what = format!("images 2 and {second}, the first opaque: {first}");
                draw(&what, r, cover, held, (clear, &layers), tile)
            });
            assert_same("one image or two", &two, &one);
        }
    }
}

/// The same frame again and again on one target, the flag changed between
/// some of them: each render shows its own, over the whole surface and
/// then in part damage, and so do the keys left out.
pub fn the_flag_changed_between_frames(r: &mut dyn Counted) {
    let cover = cover(r);
    let mut rng = Rng::new(0x0130_0005);
    let images = [colors(&mut rng, (40, 24), 0..200)];
    let ids = [make(r, &images[0])];
    let bg = Color::WHITE;
    for tile in TileSize::ALL {
        let t = tile.pixels();
        let mut target = Target::new(SIZE);
        let mut shown = Target::new(SIZE);
        let mut previous = None;
        for (k, part) in [false, true]
            .into_iter()
            .flat_map(|part| (0..7).map(move |k| (k, part)))
        {
            let opaque = [true, false, false, true, true, false, true][k];
            let what = format!("frame {k}, opaque {opaque}, part {part}, T{t}");
            let layers = [
                Layer::plain(TRANSLUCENT),
                Layer::at_origin(&images[0], opaque),
            ];
            let mut frame = frame_of(bg, cover, &ids, &layers);
            // Grown to whole tiles (R43) this is columns 0 to 15 and rows 0
            // to 7 at 4 and at 8 pixels, 0 to 15 at 16.
            if part {
                frame.damage = vec![Rect::new(3, 3, 14, 7)];
            }
            let end = if part { (16, t.max(8)) } else { (40, 24) };
            r.render(&frame, tile, &mut target)
                .unwrap_or_else(|e| panic!("{what}: {e}"));
            let want = picture(bg, &images, &layers);
            for (x, y) in (0..end.1).flat_map(|y| (0..end.0).map(move |x| (x, y))) {
                shown.set_pixel(x, y, want.pixel(x, y));
            }
            assert_same(&what, &target, &shown);
            if let Some(got) = r.skipped(SIZE, tile) {
                let tiles = u64::from(end.0.div_ceil(t) * end.1.div_ceil(t));
                let hidden = if opaque { tiles } else { 0 };
                assert_eq!(got, hidden, "{what}: keys skipped");
            }
            // The flag alone changes the picture, so a stale one shows.
            if let Some((flag, before)) = previous.replace((opaque, want.clone())) {
                assert_eq!(
                    compare_exact(&before, &want).equal(),
                    flag == opaque,
                    "{what}"
                );
            }
        }
    }
}

/// Renders into images, issued one after another without a wait where the
/// renderer allows it, that differ only in the flag: each image holds its
/// own.
pub fn frames_in_flight_keep_their_flags<R: IntoImage>(r: &mut R) {
    let cover = cover(r);
    let mut rng = Rng::new(0x0130_0006);
    let images = [colors(&mut rng, (40, 24), 0..200)];
    let ids = [make(r, &images[0])];
    let bg = Color::WHITE;
    let d = desc(SIZE.width, SIZE.height, ImageKind::Color);
    let into: Vec<ImageId> = (0..6)
        .map(|_| r.create_image(d).expect("an image is made"))
        .collect();
    for (round, tile) in TileSize::ALL.into_iter().enumerate() {
        let opaque = |k: usize| (k + round).is_multiple_of(2);
        let layers = |k| {
            [
                Layer::plain(TRANSLUCENT),
                Layer::at_origin(&images[0], opaque(k)),
            ]
        };
        for (k, &image) in into.iter().enumerate() {
            let frame = frame_of(bg, cover, &ids, &layers(k));
            r.draw_into(&frame, tile, &frame.damage, image)
                .expect("the render into an image");
        }
        for (k, &image) in into.iter().enumerate() {
            let want = picture(bg, &images, &layers(k));
            let content = ImageContent::new(d, want.into_bytes());
            let what = format!("render {k}, opaque {}, T{}", opaque(k), tile.pixels());
            expect_image(&what, r, cover, image, false, &content);
        }
    }
}
