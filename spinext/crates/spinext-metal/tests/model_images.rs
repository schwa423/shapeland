// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Images on the staged model (design/024, sections 2 and 3): the rows,
//! the image form of composite, the upload, the growth copy, and the
//! image pool's bookkeeping. Check 15 on the whole model is in
//! `model_conformance.rs`.
//!
//! The clamps of every texel, row and pool index are tested here, on rows
//! no valid frame gives: the kernels have the same clamp at the same
//! place, and no kernel ever runs without one. Taking a clamp out is a
//! mutation made in the model only.
//!
//! The tests are ignored until step i5 fills in the model
//! (`#[ignore = "i5"]`).

mod image_cases;
mod stage_check;

use std::collections::{BTreeMap, BTreeSet};
use std::panic::{AssertUnwindSafe, catch_unwind};

use image_cases::{
    StagedImages, bases, desc, into_error_order, pool_of, r50, random_image, texel_of,
};
use spinext_core::layout::{Field, InstanceRow, Scalar, StructLayout};
use spinext_core::{
    Color, Frame, ImageDesc, ImageId, ImageKind, Paint, RasterId, Rect, SurfaceSize, TexelRect,
    TimelineValue,
};
use spinext_metal::model::ModelRenderer;
use spinext_metal::model::composite::Rgba8;
use spinext_metal::model::image::{
    self, CopyRow, ImageInputs, ImageRow, ImageTables, PaintRow, Ranges, UploadWord, Uploads,
};
use spinext_metal::model::place::{self, rgba8};
use spinext_metal::msl;
use spinext_testkit::image_scene::{ImageContent, footprint, random_write_rect};
use spinext_testkit::rng::Rng;
use spinext_testkit::{generate, goldens};
use stage_check::all_staged;

const KINDS: [ImageKind; 2] = [ImageKind::Color, ImageKind::Coverage];

fn tv(n: u64) -> TimelineValue {
    TimelineValue::new(n)
}

// -------------------------------------------------------- declarations

/// The structs of images as MSL declares them: the design's sizes, every
/// field a 32-bit word in the Rust struct's order, all inside one image
/// block, and no name that another struct or constant has.
///
/// Mutations: a field left out of a layout table; the declarations
/// outside the markers.
#[test]
fn image_declarations_are_one_block_of_the_rust_layouts() {
    let text = msl::image_declarations();
    assert_eq!(msl::without_images(&text), "");
    let sizes: Vec<(&str, usize)> = msl::IMAGE_STRUCTS
        .iter()
        .map(|s| (s.name, s.size))
        .collect();
    assert_eq!(sizes[..2], [("ImageRow", 16), ("PaintRow", 32)]);
    let plain = msl::kernel_source("");
    for StructLayout {
        name,
        size,
        align,
        fields,
    } in msl::IMAGE_STRUCTS
    {
        assert_eq!((*size, *align), (4 * fields.len(), 4), "{name}");
        assert!(!plain.contains(&format!("struct {name} ")), "{name}");
        let mut body = String::new();
        for (
            i,
            Field {
                name: f,
                offset,
                scalar,
            },
        ) in fields.iter().enumerate()
        {
            assert_eq!((*offset, *scalar), (4 * i, Scalar::U32), "{name}.{f}");
            body += &format!("    uint {f};\n");
        }
        let declared = format!("struct {name} {{\n{body}}};\n");
        assert!(text.contains(&declared), "{declared} not in\n{text}");
    }
    for name in ["PAINT_COVERAGE", "PAINT_OPAQUE"] {
        assert!(text.contains(&format!("constant uint {name} = ")), "{name}");
        assert!(!plain.contains(name), "{name}");
    }
}

/// A frame without paints has the instance rows it had: `reserved0` 0 and
/// the instance's own colour and clip.
#[test]
fn a_plain_frame_has_no_paint_in_its_rows() {
    for scene in stage_check::scenes() {
        let tables = place::frame_tables(&scene.frame, |id| id.0);
        for (row, ins) in tables.instances.iter().zip(&scene.frame.instances) {
            assert_eq!((row.reserved0, row.reserved1), (0, 0), "{}", scene.name);
            assert_eq!(row.color, rgba8(ins.color), "{}", scene.name);
            assert_eq!(clip_of(row), ins.clip, "{}", scene.name);
        }
    }
}

fn clip_of(row: &InstanceRow) -> Rect {
    Rect::new(row.clip_x0, row.clip_y0, row.clip_x1, row.clip_y1)
}

// ---------------------------------------------------------------- rows

/// A row's stride is a word a texel for a colour image, and four texels a
/// word, padded, for a coverage image.
#[test]
#[ignore = "i5"]
fn image_rows_have_the_strides_of_their_kinds() {
    for (w, h, color, coverage) in [
        (1, 1, 1, 1),
        (4, 3, 4, 1),
        (5, 3, 5, 2),
        (8, 1, 8, 2),
        (8191, 2, 8191, 2048),
        (8192, 4096, 8192, 2048),
    ] {
        for (kind, stride) in [(ImageKind::Color, color), (ImageKind::Coverage, coverage)] {
            assert_eq!(
                image::image_row(desc(w, h, kind, false), 77),
                ImageRow {
                    base: 77,
                    stride,
                    words: stride * h,
                    page: 0
                },
                "{w} x {h} {kind:?}"
            );
        }
    }
}

/// A painted instance's row carries its paint, the clip cut to the
/// footprint and the opaque skip's colour word; everything else is
/// `frame_tables`'.
///
/// Mutations: the paint's index without the plus one; the clip not cut;
/// the footprint without the enlargement; a coverage image or an unmarked
/// one given alpha 255; the coverage image's own colour left out of the
/// paint row; an image row's index taken for its id.
#[test]
#[ignore = "i5"]
fn painted_instances_get_their_rows() {
    let size = SurfaceSize::new(90, 70);
    let (mut marked, mut coverage, mut cut) = (0, 0, 0);
    for seed in 0..80 {
        let d = generate::image_scene(seed, size);
        let rasters: BTreeMap<_, _> = d.scene.fills.keys().map(|&f| (f, RasterId(f.0))).collect();
        // Ids that are not indices.
        let ids: Vec<ImageId> = (0..d.images.len() as u32)
            .map(|k| ImageId(90 - 7 * k))
            .collect();
        let mut frame = d.to_frame(&rasters, &ids).expect("every fill");
        if let Some(p) = frame.paints.first_mut() {
            // The widest footprint R7 allows, over a clip of its own.
            (p.ax, p.ay, p.m) = (-1 << 20, 1 << 20, 8);
        }
        let rows = bases(&d.images);
        let find = |id: ImageId| ids.iter().position(|&i| i == id).expect("a named image");
        let plain = place::frame_tables(&frame, |r| r.0);
        let mut tables = plain.clone();
        let got = image::image_tables(&frame, &mut tables, |id| {
            (rows[find(id)], d.images[find(id)].desc)
        });
        assert_eq!(got.paints.len(), frame.paints.len(), "seed {seed}");
        let mut expected = plain.clone();
        for (k, p) in frame.paints.iter().enumerate() {
            let what = format!("seed {seed}, paint {k}");
            let i = find(p.image);
            let (image, row) = (&d.images[i], got.paints[k]);
            assert_eq!(got.images[row.image as usize], rows[i], "{what}");
            let (r, ins) = (p.source, &frame.instances[p.instance as usize]);
            let form = u32::from(p.m)
                + match image.desc.kind {
                    ImageKind::Coverage => msl::PAINT_COVERAGE,
                    ImageKind::Color if image.desc.opaque => msl::PAINT_OPAQUE,
                    ImageKind::Color => 0,
                };
            let want = PaintRow {
                image: row.image,
                first: r.u0 | r.v0 << 16,
                end: r.u1 | r.v1 << 16,
                ax: p.ax as u32,
                ay: p.ay as u32,
                form,
                color: row.color,
                pad: 0,
            };
            assert_eq!(row, want, "{what}");
            if image.desc.kind == ImageKind::Coverage {
                assert_eq!(row.color, rgba8(ins.color), "{what}");
                coverage += 1;
            }
            let e = &mut expected.instances[p.instance as usize];
            let t = &tables.instances[p.instance as usize];
            assert!(same_pixels(clip_of(t), ins.clip, footprint(p)), "{what}");
            cut += usize::from(clip_of(t) != ins.clip);
            e.reserved0 = k as u32 + 1;
            (e.clip_x0, e.clip_y0) = (t.clip_x0, t.clip_y0);
            (e.clip_x1, e.clip_y1) = (t.clip_x1, t.clip_y1);
            let opaque = image.desc.kind == ImageKind::Color && image.desc.opaque;
            assert_eq!(t.color >> 24, if opaque { 255 } else { 0 }, "{what}");
            e.color = t.color;
            marked += usize::from(opaque);
        }
        assert_eq!(tables, expected, "seed {seed}");
    }
    assert!(
        marked > 10 && coverage > 10 && cut > 50,
        "{marked} {coverage} {cut}"
    );
}

/// Whether `got` holds the pixels that are in `a` and in `b`.
fn same_pixels(got: Rect, a: Rect, b: Rect) -> bool {
    let (x0, y0) = (a.x0.max(b.x0), a.y0.max(b.y0));
    let (x1, y1) = (a.x1.min(b.x1), a.y1.min(b.y1));
    if x0 >= x1 || y0 >= y1 {
        got.x0 >= got.x1 || got.y0 >= got.y1
    } else {
        got == Rect::new(x0, y0, x1, y1)
    }
}

// ---------------------------------------------------------- one texel

/// The tables of one image at `row` under one paint.
fn one_paint(row: ImageRow, d: ImageDesc, p: &Paint) -> ImageTables {
    let mut frame = Frame::new(SurfaceSize::new(4, 4), Color::WHITE);
    frame.instances = vec![image_cases::whole(RasterId(0), Color::WHITE, 255)];
    frame.paints = vec![*p];
    let mut tables = place::frame_tables(&frame, |r| r.0);
    image::image_tables(&frame, &mut tables, |_| (row, d))
}

/// A paint of an inner source rectangle of `d` at `m`.
fn random_paint(rng: &mut Rng, d: ImageDesc, m: u8) -> Paint {
    let (u0, v0) = (rng.below(d.width as usize), rng.below(d.height as usize));
    let u1 = u0 + 1 + rng.below(d.width as usize - u0);
    let v1 = v0 + 1 + rng.below(d.height as usize - v0);
    let origin = |rng: &mut Rng| match rng.below(4) {
        0 => -(1 << 20),
        1 => 1 << 20,
        _ => rng.range(-300, 300) as i32,
    };
    Paint {
        instance: 0,
        image: ImageId(0),
        source: TexelRect::new(u0 as u32, v0 as u32, u1 as u32, v1 as u32),
        ax: origin(rng),
        ay: origin(rng),
        m,
    }
}

/// R50 at every m, both kinds, marked and unmarked, inner source
/// rectangles, origins at R7's limits and negative, with the words around
/// each image holding other bytes.
///
/// Mutations: a truncated division in place of the floor; the rounding
/// term left out; a weight of the wrong side; the clamp of a texel index
/// taken at the image's edge and not the source's; the clamp to alpha
/// before the mark; the coverage texel's byte taken from the wrong end.
#[test]
#[ignore = "i5"]
fn paint_values_are_r50() {
    let mut rng = Rng::new(0x1AA_0051);
    for m in 0..=8u8 {
        for case in 0..60 {
            let kind = KINDS[case % 2];
            let (w, h) = (1 + rng.below(9) as u32, 1 + rng.below(6) as u32);
            let image = random_image(&mut rng, desc(w, h, kind, case % 4 == 0));
            let rows = bases(std::slice::from_ref(&image));
            let pool = pool_of(std::slice::from_ref(&image), &rows);
            let p = random_paint(&mut rng, image.desc, m);
            let tables = one_paint(rows[0], image.desc, &p);
            let inputs = ImageInputs {
                tables: &tables,
                pool: &pool,
            };
            let area = footprint(&p);
            for n in 0..40 {
                // The corners, then pixels inside.
                let x = match n {
                    0 => area.x0,
                    1 => area.x1 - 1,
                    _ => rng.range(area.x0.into(), i64::from(area.x1) - 1) as i32,
                };
                let y = match n {
                    0 | 2 => area.y0,
                    1 | 3 => area.y1 - 1,
                    _ => rng.range(area.y0.into(), i64::from(area.y1) - 1) as i32,
                };
                let got = image::paint_value(&inputs, 0, x, y).to_le_bytes();
                assert_eq!(
                    got,
                    r50(&image, &p, x, y),
                    "{p:?} of {:?} at ({x}, {y})",
                    image.desc
                );
            }
        }
    }
}

/// The largest sum of R50, at m = 8 on texels of 255, does not wrap, and
/// gives 255.
///
/// Mutation: the weights multiplied in 16 bits.
#[test]
#[ignore = "i5"]
fn the_largest_weights_do_not_wrap() {
    let image = ImageContent::new(desc(3, 3, ImageKind::Color, false), vec![255; 36]);
    let rows = bases(std::slice::from_ref(&image));
    let pool = pool_of(std::slice::from_ref(&image), &rows);
    let p = Paint {
        instance: 0,
        image: ImageId(0),
        source: TexelRect::new(0, 0, 3, 3),
        ax: 0,
        ay: 0,
        m: 8,
    };
    let tables = one_paint(rows[0], image.desc, &p);
    let inputs = ImageInputs {
        tables: &tables,
        pool: &pool,
    };
    for y in (0..768).step_by(5) {
        for x in (0..768).step_by(5) {
            assert_eq!(image::paint_value(&inputs, 0, x, y), u32::MAX, "({x}, {y})");
        }
    }
}

// -------------------------------------------------------------- clamps

/// Two images, their rows and pool, and a paint row of all of each at
/// m = 0 and origin (0, 0).
struct Clamps {
    images: [ImageContent; 2],
    tables: ImageTables,
    pool: Vec<u32>,
}

impl Clamps {
    fn new() -> Self {
        let mut rng = Rng::new(0x1AA_0052);
        let images = [
            random_image(&mut rng, desc(6, 5, ImageKind::Color, true)),
            random_image(&mut rng, desc(7, 4, ImageKind::Color, true)),
        ];
        let rows = bases(&images);
        let pool = pool_of(&images, &rows);
        let paints = images
            .iter()
            .enumerate()
            .map(|(k, i)| PaintRow {
                image: k as u32,
                first: 0,
                end: i.desc.width | i.desc.height << 16,
                form: msl::PAINT_OPAQUE,
                ..PaintRow::default()
            })
            .collect();
        Self {
            images,
            tables: ImageTables {
                images: rows,
                paints,
            },
            pool,
        }
    }

    fn value(&self, paint: u32, x: i32, y: i32) -> u32 {
        let inputs = ImageInputs {
            tables: &self.tables,
            pool: &self.pool,
        };
        image::paint_value(&inputs, paint, x, y)
    }

    /// The pool's word `at` as a marked image draws it.
    fn word(&self, at: usize) -> u32 {
        self.pool[at] | 0xFF00_0000
    }
}

/// An instance's paint index past the last paint row reads the last.
///
/// Mutation (model only): the clamp of the paint index left out.
#[test]
#[ignore = "i5"]
fn a_paint_index_is_clamped_to_the_rows() {
    let c = Clamps::new();
    let last = c.value(1, 3, 2);
    assert_eq!(last.to_le_bytes()[..3], c.images[1].texel(3, 2)[..3]);
    for paint in [2, 3, 1 << 20, u32::MAX - 1, u32::MAX] {
        assert_eq!(c.value(paint, 3, 2), last, "paint {paint}");
    }
}

/// A paint's image index past the last image row reads the last.
///
/// Mutation (model only): the clamp of the image index left out.
#[test]
#[ignore = "i5"]
fn an_image_index_is_clamped_to_the_rows() {
    let mut c = Clamps::new();
    let last = c.value(1, 4, 3);
    for image in [2, 77, u32::MAX] {
        c.tables.paints[1].image = image;
        assert_eq!(c.value(1, 4, 3), last, "image {image}");
    }
}

/// A texel word past its image's words reads the image's last word, not
/// the next image's; past the pool's words, the pool's last word.
///
/// Mutations (model only): the clamp to the image left out; the clamp to
/// the pool left out; either one past the end.
#[test]
#[ignore = "i5"]
fn a_texel_word_is_clamped_to_the_image_and_the_pool() {
    let mut c = Clamps::new();
    let row = c.tables.images[0];
    // A source rectangle far past the image: texel (u, v) = (x, y).
    c.tables.paints[0].end = 8192 | 8192 << 16;
    let last = c.word((row.base + row.words - 1) as usize);
    assert_eq!(c.value(0, 5, 4), last, "the last texel itself");
    for (x, y) in [(0, 5), (5, 5), (100, 0), (8191, 8191)] {
        assert_eq!(c.value(0, x, y), last, "texel ({x}, {y})");
    }
    // An image that reaches past the pool.
    let end = c.pool.len();
    c.tables.images[0] = ImageRow {
        base: end as u32 - 3,
        stride: 6,
        words: 60,
        page: 0,
    };
    assert_eq!(c.value(0, 1, 0), c.word(end - 2), "a word of the pool");
    for (x, y) in [(2, 0), (3, 0), (5, 9), (8191, 8191)] {
        assert_eq!(c.value(0, x, y), c.word(end - 1), "texel ({x}, {y})");
    }
    c.tables.images[0].base = end as u32 + 1000;
    assert_eq!(c.value(0, 0, 0), c.word(end - 1), "a base past the pool");
}

/// The four texels of a filtered pixel are each clamped, for a colour and
/// a coverage image, also where the rows hold no valid value at all: no
/// read leaves the pool, which here would panic.
///
/// Mutation (model only): the pool's clamp on the first of the four
/// texels only.
#[test]
#[ignore = "i5"]
fn no_row_reads_outside_the_pool() {
    let mut rng = Rng::new(0x1AA_0053);
    for n in 0..20_000 {
        let mut c = Clamps::new();
        c.pool.truncate(1 + rng.below(40));
        let word = |rng: &mut Rng, small: usize| match rng.below(3) {
            0 => rng.below(small) as u32,
            1 => rng.next_u64() as u32,
            _ => u32::MAX - rng.below(small) as u32,
        };
        for row in &mut c.tables.images {
            *row = ImageRow {
                base: word(&mut rng, 50),
                stride: word(&mut rng, 9),
                words: word(&mut rng, 40),
                page: 0,
            };
        }
        for row in &mut c.tables.paints {
            *row = PaintRow {
                image: word(&mut rng, 3),
                first: word(&mut rng, 9),
                end: word(&mut rng, 9),
                ax: word(&mut rng, 9),
                ay: word(&mut rng, 9),
                form: word(&mut rng, 16),
                color: 0,
                pad: 0,
            };
        }
        let (x, y) = (rng.range(0, 16383) as i32, rng.range(0, 16383) as i32);
        let paint = word(&mut rng, 3);
        let r = catch_unwind(AssertUnwindSafe(|| c.value(paint, x, y)));
        assert!(r.is_ok(), "case {n}: {:?} at ({x}, {y})", c.tables);
    }
}

/// An enlargement above 8 is drawn as 8.
///
/// Mutation (model only): the clamp of m left out.
#[test]
#[ignore = "i5"]
fn an_enlargement_is_clamped_to_eight() {
    let mut c = Clamps::new();
    let mut at = |form: u32| {
        c.tables.paints[0].form = form | msl::PAINT_OPAQUE;
        [(0, 0), (300, 700), (900, 1000)].map(|(x, y)| c.value(0, x, y))
    };
    let eight = at(8);
    assert_ne!(at(7), eight);
    for m in 9..16 {
        assert_eq!(at(m), eight, "m = {m}");
    }
}

// ------------------------------------------------ composite's image form

/// The image form on frames without paints writes what the plain form
/// writes, whatever the rows hold.
///
/// Mutation: the test of `reserved0` inverted.
#[test]
#[ignore = "i5"]
fn the_image_form_draws_plain_frames_as_the_plain_form() {
    let c = Clamps::new();
    let images = ImageInputs {
        tables: &c.tables,
        pool: &c.pool,
    };
    for (_, runs) in all_staged() {
        for s in runs {
            let mut target = s.target_in.clone();
            let mut counts = s.placed.counts.clone();
            let inputs = s.composite_inputs();
            image::composite_images::<Rgba8>(&inputs, &images, &mut target, &mut counts);
            assert!(target == s.target_out, "{}: the target", s.what);
            assert_eq!(counts, s.counts_out, "{}: the counts", s.what);
        }
    }
}

/// The frames of images, stage by stage, give the pixels that the whole
/// model gives through its public calls: these are the buffers the GPU's
/// image form is compared with.
#[test]
#[ignore = "i5"]
fn the_stages_give_the_models_frames() {
    let mut r = ModelRenderer::new();
    for scene in goldens::image_scenes() {
        let want = goldens::render_image_scene(&mut r, &scene).expect("the model renders");
        for (tile, want) in want {
            let s = StagedImages::run(&scene, tile);
            let got: Vec<u8> = s
                .staged
                .target_out
                .iter()
                .flat_map(|w| w.to_le_bytes())
                .collect();
            assert!(got == want.as_bytes(), "{}", s.staged.what);
        }
    }
}

// -------------------------------------------------------------- upload

/// Each staged word lands at its destination and nowhere else, in any
/// order.
#[test]
#[ignore = "i5"]
fn an_upload_writes_its_words_only() {
    let mut rng = Rng::new(0x1AA_0054);
    for n in [0, 1, 2, 700] {
        let before: Vec<u32> = (0..1000).map(|_| rng.next_u64() as u32).collect();
        let mut at: Vec<u32> = (0..1000).collect();
        rng.shuffle(&mut at);
        let words: Vec<UploadWord> = at[..n]
            .iter()
            .map(|&at| UploadWord {
                at,
                value: rng.next_u64() as u32,
            })
            .collect();
        let mut want = before.clone();
        for w in &words {
            want[w.at as usize] = w.value;
        }
        let mut pool = before;
        image::upload(&words, &mut pool);
        assert_eq!(pool, want, "{n} words");
    }
}

/// A staged word whose destination is not in the pool is not written.
///
/// Mutations (model only): the test left out; `at` clamped to the pool's
/// last word instead.
#[test]
#[ignore = "i5"]
fn an_upload_past_the_pool_is_not_written() {
    let mut pool = vec![7; 10];
    let words = [9, 10, 11, 1 << 31, u32::MAX].map(|at| UploadWord { at, value: at });
    image::upload(&words, &mut pool);
    assert_eq!(pool, [7, 7, 7, 7, 7, 7, 7, 7, 7, 9]);
}

// --------------------------------------------------------- growth copy

fn copy_rows(ranges: &[(u32, u32)]) -> (Vec<CopyRow>, u32) {
    let mut first = 0;
    let rows = ranges
        .iter()
        .map(|&(base, words)| {
            let row = CopyRow { first, base };
            first += words;
            row
        })
        .collect();
    (rows, first)
}

/// The growth copies the words of the live ranges, to the same words of
/// the new pool, and no other.
///
/// Mutations: the search ending one row early; a range's last word left
/// out; the words between two ranges copied too.
#[test]
#[ignore = "i5"]
fn a_growth_copies_the_live_ranges() {
    let old: Vec<u32> = (0..600).map(|i| 1000 + i).collect();
    let mut rng = Rng::new(0x1AA_0055);
    for case in 0..200 {
        let mut ranges = Vec::new();
        let mut at = rng.below(4) as u32;
        while at < 600 && ranges.len() < 40 {
            let words = 1 + rng.below(if case % 2 == 0 { 3 } else { 60 }) as u32;
            ranges.push((at, words.min(600 - at)));
            at += words + rng.below(5) as u32;
        }
        // The order of the table is the caller's.
        rng.shuffle(&mut ranges);
        let (rows, words) = copy_rows(&ranges);
        let mut want = vec![5; 900];
        for &(base, n) in &ranges {
            for i in base..base + n {
                want[i as usize] = old[i as usize];
            }
        }
        let mut new = vec![5; 900];
        image::copy_live(&rows, words, &old, &mut new);
        assert_eq!(new, want, "case {case}: {ranges:?}");
    }
    let mut new = vec![5; 9];
    image::copy_live(&[], 0, &old, &mut new);
    assert_eq!(new, [5; 9], "no live range");
}

/// A row that reaches past either pool copies only the words in both.
///
/// Mutations (model only): the test against the old pool left out; the
/// test against the new pool left out.
#[test]
#[ignore = "i5"]
fn a_growth_copies_nothing_past_either_pool() {
    let old: Vec<u32> = (0..10).collect();
    let rows = [(2, 1), (8, 5), (1 << 31, 4), (4, 1)];
    let (rows, words) = copy_rows(&rows);
    let mut new = vec![99; 20];
    image::copy_live(&rows, words, &old, &mut new);
    let mut want = vec![99; 20];
    for i in [2, 4, 8, 9] {
        want[i] = i as u32;
    }
    assert_eq!(new, want);
    let mut short = vec![99; 9];
    image::copy_live(&rows, words, &old, &mut short);
    assert_eq!(short, want[..9]);
}

// -------------------------------------------------------------- ranges

/// The pool's ranges by a word-by-word account: first fit at the
/// alignment, no word in two live ranges, a range given back not taken
/// before its value is complete, growth free at the end.
///
/// Mutations: best fit; the alignment left out; a range given back while
/// its value runs taken again; two free neighbours not joined; the words
/// skipped for the alignment lost.
#[test]
#[ignore = "i5"]
fn ranges_are_first_fit_and_wait_for_their_values() {
    /// Each word: free, taken, or free once this value is complete.
    #[derive(Clone, Copy, PartialEq)]
    enum Word {
        Free,
        Taken,
        Until(u64),
        /// Waits for the next commit.
        Unvalued,
    }
    for seed in 0..40 {
        let mut rng = Rng::new(0x1AA_0060 + seed);
        let mut words = vec![Word::Free; 256];
        let mut ranges = Ranges::new(256);
        let mut live: BTreeMap<u32, u32> = BTreeMap::new();
        let (mut issued, mut completed) = (0u64, 0u64);
        let (mut waited, mut full) = (0, 0);
        for step in 0..600 {
            let what = format!("seed {seed}, step {step}");
            match rng.below(10) {
                0..=4 => {
                    let n = 1 + rng.below(40) as u32;
                    let align = [1, 1, 4, 64][rng.below(4)];
                    let fits = |w: &[Word], done: &dyn Fn(Word) -> bool| {
                        (0..w.len() as u32).step_by(align as usize).find(|&b| {
                            b + n <= w.len() as u32
                                && w[b as usize..(b + n) as usize].iter().all(|&x| done(x))
                        })
                    };
                    let free = |x| match x {
                        Word::Free => true,
                        Word::Until(v) => v <= completed,
                        _ => false,
                    };
                    let want = fits(&words, &free);
                    waited += usize::from(want != fits(&words, &|x| x != Word::Taken));
                    full += usize::from(want.is_none());
                    let got = ranges.take(n, align, tv(completed));
                    assert_eq!(got, want, "{what}: {n} words at {align}");
                    if let Some(b) = got {
                        words[b as usize..(b + n) as usize].fill(Word::Taken);
                        live.insert(b, n);
                    }
                }
                5..=7 if !live.is_empty() => {
                    let b = *live.keys().nth(rng.below(live.len())).unwrap();
                    let n = live.remove(&b).unwrap();
                    let (until, word) = match rng.below(3) {
                        0 => (None, Word::Unvalued),
                        1 => (Some(tv(issued)), Word::Until(issued)),
                        _ => (Some(tv(0)), Word::Until(0)),
                    };
                    ranges.give(b, until);
                    words[b as usize..(b + n) as usize].fill(word);
                }
                8 => {
                    issued += 1;
                    ranges.committed(tv(issued));
                    for w in words.iter_mut().filter(|w| **w == Word::Unvalued) {
                        *w = Word::Until(issued);
                    }
                }
                _ => completed = issued,
            }
            if step == 300 {
                words.resize(400, Word::Free);
                ranges.grow(400);
            }
            assert_eq!(ranges.words(), words.len() as u32, "{what}");
            let want: Vec<_> = live.iter().map(|(&b, &n)| b..b + n).collect();
            assert_eq!(ranges.live(), want, "{what}");
        }
        assert!(waited > 0 && full > 0, "seed {seed}: {waited} {full}");
    }
}

/// Giving back a range that is not taken, or twice, panics.
#[test]
#[ignore = "i5"]
fn a_range_is_given_back_once() {
    let give = |bases: &[u32]| {
        let mut r = Ranges::new(64);
        assert_eq!(r.take(8, 4, tv(0)), Some(0));
        assert_eq!(r.take(8, 4, tv(0)), Some(8));
        let give = AssertUnwindSafe(|| bases.iter().for_each(|&b| r.give(b, Some(tv(0)))));
        catch_unwind(give).is_ok()
    };
    assert!(give(&[0, 8]));
    assert!(!give(&[8, 8]) && !give(&[4]) && !give(&[16]));
}

// ------------------------------------------------------------- uploads

/// Writes in call order through the staged words give the image that the
/// writes one after another give, with each destination staged once and
/// nothing written outside the written texels' words.
///
/// Mutations: the earlier words kept (a destination twice); an earlier
/// upload dropped whole when a later one covers a part of it; the later
/// write's words dropped instead; another image's words dropped; a
/// coverage row's last word carrying bytes of the next row.
#[test]
#[ignore = "i5"]
fn staged_writes_keep_call_order_and_no_word_twice() {
    for seed in 0..200 {
        let mut rng = Rng::new(0x1AA_0070 + seed);
        let mut images: Vec<ImageContent> = (0..3)
            .map(|k| {
                let (w, h) = (1 + rng.below(21) as u32, 1 + rng.below(12) as u32);
                random_image(&mut rng, desc(w, h, KINDS[k % 2], false))
            })
            .collect();
        let rows = bases(&images);
        let ids = [ImageId(4), ImageId(9), ImageId(2)];
        let before = pool_of(&images, &rows);
        let mut uploads = Uploads::new();
        let mut touched: BTreeSet<u32> = BTreeSet::new();
        for _ in 0..rng.range(1, 9) {
            let k = rng.below(3);
            let d = images[k].desc;
            let r = random_write_rect(&mut rng, d);
            let n = (r.u1 - r.u0) as usize * (r.v1 - r.v0) as usize * d.kind.texel_bytes();
            let bytes: Vec<u8> = (0..n).map(|_| rng.next_u64() as u8).collect();
            uploads.stage(ids[k], &rows[k], d, r, &bytes);
            assert!(uploads.is_pending(ids[k]), "seed {seed}");
            images[k].write(r, &bytes);
            for v in r.v0..r.v1 {
                for u in r.u0..r.u1 {
                    let at = match d.kind {
                        ImageKind::Color => u,
                        ImageKind::Coverage => u / 4,
                    };
                    let word = rows[k].base + v * rows[k].stride + at;
                    touched.insert(word);
                }
            }
        }
        let words = uploads.take(&ids);
        let at: BTreeSet<u32> = words.iter().map(|w| w.at).collect();
        assert_eq!(at.len(), words.len(), "seed {seed}: a destination twice");
        assert_eq!(at, touched, "seed {seed}: the destinations");
        let mut pool = before;
        image::upload(&words, &mut pool);
        for (image, row) in images.iter().zip(&rows) {
            let d = image.desc;
            for v in 0..d.height {
                for u in 0..d.width {
                    let got = texel_of(&pool, row, d.kind, (u, v));
                    assert_eq!(got, image.texel(u, v), "seed {seed}: {d:?} ({u}, {v})");
                }
            }
        }
        assert!(uploads.take(&ids).is_empty(), "seed {seed}: taken twice");
    }
}

/// Three overlapping writes by hand: the second covers a part of the
/// first, the third a part of both.
#[test]
#[ignore = "i5"]
fn three_overlapping_writes_by_hand() {
    let d = desc(4, 1, ImageKind::Color, false);
    let row = image::image_row(d, 10);
    let mut uploads = Uploads::new();
    let mut write = |u0, u1, c: u8| {
        let bytes = vec![c; 4 * (u1 - u0) as usize];
        uploads.stage(ImageId(0), &row, d, TexelRect::new(u0, 0, u1, 1), &bytes);
    };
    write(0, 4, 1);
    write(1, 3, 2);
    write(2, 4, 3);
    let mut words = uploads.take(&[ImageId(0)]);
    words.sort_unstable();
    let value = |c: u8| u32::from_le_bytes([c; 4]);
    let want = [(10, 1), (11, 2), (12, 3), (13, 3)].map(|(at, c)| UploadWord {
        at,
        value: value(c),
    });
    assert_eq!(words, want);
}

/// Only the named images' uploads are taken, and a released image's are
/// dropped; the others stay pending.
///
/// Mutations: `take` of every image; `forget` of nothing.
#[test]
#[ignore = "i5"]
fn uploads_are_taken_and_dropped_by_image() {
    let d = desc(2, 2, ImageKind::Coverage, false);
    let ids = [ImageId(0), ImageId(1), ImageId(2)];
    let mut uploads = Uploads::new();
    for (k, &id) in ids.iter().enumerate() {
        let row = image::image_row(d, 10 * k as u32);
        uploads.stage(id, &row, d, TexelRect::of_image(d), &[k as u8; 4]);
    }
    uploads.forget(ids[1]);
    assert_eq!(ids.map(|i| uploads.is_pending(i)), [true, false, true]);
    let mut bases = |of: &[ImageId]| {
        let mut at: Vec<u32> = uploads.take(of).iter().map(|w| w.at).collect();
        at.sort_unstable();
        at
    };
    assert_eq!(bases(&ids[..2]), [0, 1]);
    assert!(bases(&ids[..2]).is_empty());
    assert_eq!(bases(&ids), [20, 21]);
}

/// The last word of a coverage row holds 0 past the image's edge.
#[test]
#[ignore = "i5"]
fn a_coverage_row_is_padded_with_zero() {
    let d = desc(6, 2, ImageKind::Coverage, false);
    let row = image::image_row(d, 0);
    let mut uploads = Uploads::new();
    let bytes: Vec<u8> = (1..=12).collect();
    uploads.stage(ImageId(0), &row, d, TexelRect::of_image(d), &bytes);
    let mut pool = vec![u32::MAX; 4];
    image::upload(&uploads.take(&[ImageId(0)]), &mut pool);
    let got: Vec<u8> = pool.iter().flat_map(|w| w.to_le_bytes()).collect();
    assert_eq!(got, [1, 2, 3, 4, 5, 6, 0, 0, 7, 8, 9, 10, 11, 12, 0, 0]);
}

// ------------------------------------------------------------ renderer

/// The order of a render into an image's errors (a ruling the owner has
/// not seen; `image_cases::into_error_order`).
#[test]
#[ignore = "i5"]
fn a_refused_render_into_an_image_reports_the_first_error() {
    into_error_order(&mut ModelRenderer::new());
}

/// The tests' own R50 on example 9.11's image: at m = 0 the texel, at
/// m = 1 the values by hand from the formula.
#[test]
fn the_tests_r50_by_hand() {
    let image = ImageContent::new(desc(2, 1, ImageKind::Coverage, false), vec![0, 255]);
    let mut p = Paint {
        instance: 0,
        image: ImageId(0),
        source: TexelRect::new(0, 0, 2, 1),
        ax: -1,
        ay: 0,
        m: 0,
    };
    assert_eq!([-1, 0].map(|x| r50(&image, &p, x, 0)[0]), [0, 255]);
    // S = 2: pixels at 1/4, 3/4, 5/4 and 7/4 of a texel from the edge;
    // weights of texel 1: 0, 1/4, 3/4, 1. 255/4 = 63.75, 765/4 = 191.25.
    p.m = 1;
    let got = [-1, 0, 1, 2].map(|x| r50(&image, &p, x, 0)[0]);
    assert_eq!(got, [0, 64, 191, 255]);
    assert_eq!(footprint(&p), Rect::new(-1, 0, 3, 2));
}
