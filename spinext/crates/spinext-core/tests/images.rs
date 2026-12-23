// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! design/024 step i2, core: images (R49), paints (R50), their limits and
//! errors (R7), both validators and the defaults of the trait's three
//! image methods.
//!
//! A test that needs a validator's body is ignored until step i2 writes
//! it (`#[ignore = "i2"]`); the others pass without it. Each test's
//! comment names the mutation it is meant to catch.

use std::collections::BTreeMap;

use spinext_core::limits::{
    MAX_IMAGE_DIMENSION, MAX_IMAGE_TEXELS, MAX_PAINT_ENLARGEMENT, MAX_PAINT_ORIGIN,
    MIN_IMAGE_DIMENSION,
};
use spinext_core::{
    Color, Error, Frame, Group, ImageDesc, ImageId, ImageKind, Instance, Paint, PreparedFill,
    RasterId, RasterValue, Rect, Renderer, SurfaceSize, Target, TexelRect, TileSize,
    validate_frame, validate_frame_with_images, validate_render, validate_render_with_images,
};

const SIZE: SurfaceSize = SurfaceSize::new(16, 16);

fn desc(width: u32, height: u32, kind: ImageKind) -> ImageDesc {
    ImageDesc {
        width,
        height,
        kind,
        opaque: false,
    }
}

/// Image 4 is a 10 × 6 colour image, image 7 a 9 × 3 coverage image; no
/// other is held.
fn held(id: ImageId) -> Option<ImageDesc> {
    match id.0 {
        4 => Some(desc(10, 6, ImageKind::Color)),
        7 => Some(desc(9, 3, ImageKind::Coverage)),
        _ => None,
    }
}

fn instance() -> Instance {
    Instance {
        raster: RasterId(0),
        dx: 0,
        dy: 0,
        color: Color::WHITE,
        opacity: 255,
        clip: Rect::of_surface(SIZE),
        group: 0,
    }
}

/// A valid paint of instance `k`.
fn paint(k: u32) -> Paint {
    Paint {
        instance: k,
        image: ImageId(4),
        source: TexelRect::new(1, 2, 10, 6),
        ax: -3,
        ay: 5,
        m: 2,
    }
}

/// Five instances and `paints`.
fn frame(paints: Vec<Paint>) -> Frame {
    let mut f = Frame::new(SIZE, Color::WHITE);
    f.instances = vec![instance(); 5];
    f.paints = paints;
    f
}

fn check(f: &Frame) -> Result<(), Error> {
    validate_frame_with_images(f, |id| id == RasterId(0), held)
}

// ------------------------------------------------------- limits and types

/// R7's image rows. Mutation: any limit changed.
#[test]
fn r7_image_limits() {
    assert_eq!((MIN_IMAGE_DIMENSION, MAX_IMAGE_DIMENSION), (1, 8192));
    assert_eq!(MAX_IMAGE_TEXELS, 33_554_432);
    assert_eq!(MAX_PAINT_ENLARGEMENT, 8);
    assert_eq!(MAX_PAINT_ORIGIN, 1_048_576);
}

#[test]
fn r49_texel_bytes_and_whole_image() {
    assert_eq!(ImageKind::Color.texel_bytes(), 4);
    assert_eq!(ImageKind::Coverage.texel_bytes(), 1);
    assert_eq!(
        TexelRect::of_image(desc(10, 6, ImageKind::Color)),
        TexelRect::new(0, 0, 10, 6)
    );
}

/// `Frame::new` makes no paint, and a frame without paints asks for no
/// image.
#[test]
fn a_frame_without_paints_asks_for_no_image() {
    assert_eq!(Frame::new(SIZE, Color::WHITE).paints, vec![]);
    let never = |id: ImageId| -> Option<ImageDesc> { panic!("asked for {id:?}") };
    let f = frame(vec![]);
    assert_eq!(validate_frame_with_images(&f, |_| true, never), Ok(()));
    let t = Target::new(SIZE);
    assert_eq!(validate_render_with_images(&f, &t, |_| true, never), Ok(()));
}

/// R7: both dimensions and the texel count, each at its limit and past
/// it. Mutations: < for ≤ at any limit; the product taken in 32 bits;
/// only one side checked.
#[test]
#[ignore = "i2"]
fn r7_image_size() {
    for kind in [ImageKind::Color, ImageKind::Coverage] {
        for (w, h, ok) in [
            (1, 1, true),
            (8192, 1, true),
            (1, 8192, true),
            (8192, 4096, true),
            (4096, 8192, true),
            (5793, 5792, true),
            (0, 1, false),
            (1, 0, false),
            (0, 0, false),
            (8193, 1, false),
            (1, 8193, false),
            (8192, 4097, false),
            (4097, 8192, false),
            (5793, 5793, false),
            (8192, 8192, false),
            (1 << 16, 1 << 16, false),
            (u32::MAX, u32::MAX, false),
            (0, u32::MAX, false),
        ] {
            let expected = if ok {
                Ok(())
            } else {
                Err(Error::ImageSize {
                    width: w,
                    height: h,
                })
            };
            assert_eq!(desc(w, h, kind).validate(), expected, "{w}×{h} {kind:?}");
        }
    }
}

// ----------------------------------------------------------------- writes

/// R7: rectangles that are empty or not inside the image. Mutations: a
/// side not checked; a reversed rectangle let through; the size taken as
/// u1 − u0 before the check.
#[test]
#[ignore = "i2"]
fn r7_write_rectangle() {
    let d = desc(10, 6, ImageKind::Color);
    for (r, len) in [
        (TexelRect::new(0, 0, 10, 6), 240),
        (TexelRect::new(9, 5, 10, 6), 4),
        (TexelRect::new(3, 1, 5, 4), 24),
    ] {
        assert_eq!(d.validate_write(r, len), Ok(()), "{r:?}");
    }
    for r in [
        TexelRect::new(3, 1, 3, 4),
        TexelRect::new(3, 4, 5, 4),
        TexelRect::new(5, 1, 3, 4),
        TexelRect::new(3, 4, 5, 1),
        TexelRect::new(0, 0, 11, 6),
        TexelRect::new(0, 0, 10, 7),
        TexelRect::new(10, 0, 11, 1),
        TexelRect::new(0, 6, 1, 7),
        TexelRect::new(9, 5, u32::MAX, u32::MAX),
    ] {
        let expected = Err(Error::TexelRectOutOfImage {
            rect: r,
            width: 10,
            height: 6,
        });
        // The rectangle is reported whatever the bytes are.
        for len in [0, 4, 24, 240] {
            assert_eq!(d.validate_write(r, len), expected, "{r:?} {len}");
        }
    }
}

/// R7: the bytes must be exactly the rectangle's. Mutations: ≥ for =;
/// one byte a texel for a colour image, or four for a coverage one.
#[test]
#[ignore = "i2"]
fn r7_write_bytes() {
    let r = TexelRect::new(4, 1, 8, 3);
    for (kind, expected) in [(ImageKind::Color, 32), (ImageKind::Coverage, 8)] {
        let d = desc(10, 6, kind);
        assert_eq!(d.validate_write(r, expected), Ok(()));
        for actual in [0, 8, 31, 32, 33, 7, 9, 240] {
            if actual != expected {
                assert_eq!(
                    d.validate_write(r, actual),
                    Err(Error::TexelBytes { expected, actual }),
                    "{kind:?} {actual}"
                );
            }
        }
    }
}

/// R7: a coverage rectangle's u0 is a multiple of 4, its u1 a multiple of
/// 4 or W_I; a colour rectangle's are any. Mutations: v checked instead
/// of u; u0 allowed at any place when u1 = W_I; the rule applied to
/// colour images; the byte count checked after the alignment.
#[test]
#[ignore = "i2"]
fn r7_coverage_write_alignment() {
    let coverage = desc(10, 6, ImageKind::Coverage);
    let color = desc(10, 6, ImageKind::Color);
    for (u0, u1, ok) in [
        (0, 4, true),
        (0, 8, true),
        (4, 8, true),
        (0, 10, true),
        (4, 10, true),
        (8, 10, true),
        (0, 9, false),
        (8, 9, false),
        (0, 3, false),
        (1, 4, false),
        (2, 8, false),
        (3, 10, false),
        (9, 10, false),
        (5, 7, false),
    ] {
        let r = TexelRect::new(u0, 1, u1, 4);
        let n = (u1 - u0) as usize * 3;
        let expected = if ok {
            Ok(())
        } else {
            Err(Error::TexelRectUnaligned { rect: r })
        };
        assert_eq!(coverage.validate_write(r, n), expected, "{r:?}");
        assert_eq!(color.validate_write(r, 4 * n), Ok(()), "{r:?}");
        assert_eq!(
            coverage.validate_write(r, n + 1),
            Err(Error::TexelBytes {
                expected: n,
                actual: n + 1
            }),
            "{r:?}"
        );
    }
    // The rule is about texels, not about the image's multiple of 4.
    let narrow = desc(3, 2, ImageKind::Coverage);
    assert_eq!(narrow.validate_write(TexelRect::new(0, 0, 3, 2), 6), Ok(()));
    assert_eq!(
        narrow.validate_write(TexelRect::new(0, 0, 2, 2), 4),
        Err(Error::TexelRectUnaligned {
            rect: TexelRect::new(0, 0, 2, 2)
        })
    );
}

// ----------------------------------------------------------------- paints

/// Valid paints: none, some, all instances painted, both kinds, every m,
/// origins at R7's limit, one-texel sources at each corner. Mutation: any
/// limit off by one towards refusing.
#[test]
#[ignore = "i2"]
fn r7_valid_paints() {
    assert_eq!(check(&frame(vec![paint(3)])), Ok(()));
    assert_eq!(check(&frame(vec![paint(0), paint(4)])), Ok(()));
    assert_eq!(check(&frame((0..5).map(paint).collect())), Ok(()));
    for m in 0..=8 {
        assert_eq!(check(&frame(vec![Paint { m, ..paint(1) }])), Ok(()), "{m}");
    }
    let l = MAX_PAINT_ORIGIN;
    for (ax, ay) in [(l, l), (-l, -l), (l, -l)] {
        let p = Paint { ax, ay, ..paint(1) };
        assert_eq!(check(&frame(vec![p])), Ok(()), "({ax}, {ay})");
    }
    for source in [
        TexelRect::new(0, 0, 10, 6),
        TexelRect::new(0, 0, 1, 1),
        TexelRect::new(9, 5, 10, 6),
    ] {
        let p = Paint { source, ..paint(1) };
        assert_eq!(check(&frame(vec![p])), Ok(()), "{source:?}");
    }
    // A paint of a coverage image needs no alignment.
    let p = Paint {
        image: ImageId(7),
        source: TexelRect::new(1, 0, 7, 3),
        ..paint(1)
    };
    assert_eq!(check(&frame(vec![p])), Ok(()));
}

/// R7: the paint's instance exists and is above the previous paint's.
/// Mutations: ≥ for >; the paint compared with the first and not the
/// previous one; > for ≥ at the instance count.
#[test]
#[ignore = "i2"]
fn r7_paint_instance() {
    for (instances, paint_index, instance, exists) in [
        (vec![5], 0, 5, false),
        (vec![u32::MAX], 0, u32::MAX, false),
        (vec![1, 5], 1, 5, false),
        (vec![2, 2], 1, 2, true),
        (vec![2, 1], 1, 1, true),
        (vec![0, 3, 2, 4], 2, 2, true),
        (vec![0, 0], 1, 0, true),
    ] {
        let f = frame(instances.iter().copied().map(paint).collect());
        let expected = if exists {
            Error::PaintsOutOfOrder {
                paint: paint_index,
                instance,
            }
        } else {
            Error::PaintUnknownInstance {
                paint: paint_index,
                instance,
            }
        };
        assert_eq!(check(&f), Err(expected), "{instances:?}");
    }
}

/// R7: the paint's image is held. Mutation: the paint's index left out
/// of the error, or the first paint's given.
#[test]
#[ignore = "i2"]
fn r7_paint_image() {
    let bad = Paint {
        image: ImageId(5),
        ..paint(3)
    };
    assert_eq!(
        check(&frame(vec![paint(1), bad])),
        Err(Error::UnknownImage {
            image: ImageId(5),
            paint: Some(1)
        })
    );
}

/// R7: the source rectangle, against the image the paint names.
/// Mutations: a side not checked; the other image's size used.
#[test]
#[ignore = "i2"]
fn r7_paint_source() {
    for (image, source) in [
        (4, TexelRect::new(2, 2, 2, 5)),
        (4, TexelRect::new(2, 5, 4, 5)),
        (4, TexelRect::new(4, 2, 2, 5)),
        (4, TexelRect::new(2, 5, 4, 2)),
        (4, TexelRect::new(0, 0, 11, 6)),
        (4, TexelRect::new(0, 0, 10, 7)),
        (4, TexelRect::new(10, 6, 11, 7)),
        (4, TexelRect::new(0, 0, u32::MAX, 1)),
        (7, TexelRect::new(0, 0, 10, 3)),
        (7, TexelRect::new(0, 0, 9, 4)),
    ] {
        let bad = Paint {
            image: ImageId(image),
            source,
            ..paint(3)
        };
        assert_eq!(
            check(&frame(vec![paint(1), bad])),
            Err(Error::PaintSourceOutOfImage { paint: 1, source }),
            "{image} {source:?}"
        );
    }
}

/// R7: m ≤ 8 and |ax|, |ay| ≤ 2^20. Mutations: either limit off by one;
/// one sign or one axis not checked; `abs` of i32::MIN.
#[test]
#[ignore = "i2"]
fn r7_paint_enlargement_and_origin() {
    for m in [9, 10, 31, 32, 255] {
        let bad = Paint { m, ..paint(3) };
        assert_eq!(
            check(&frame(vec![paint(1), bad])),
            Err(Error::PaintEnlargement { paint: 1, m })
        );
    }
    let l = MAX_PAINT_ORIGIN;
    for (ax, ay) in [
        (l + 1, 0),
        (-l - 1, 0),
        (0, l + 1),
        (0, -l - 1),
        (i32::MIN, 0),
        (0, i32::MIN),
        (i32::MAX, i32::MAX),
    ] {
        let bad = Paint { ax, ay, ..paint(3) };
        assert_eq!(
            check(&frame(vec![paint(1), bad])),
            Err(Error::PaintOriginOutOfRange { paint: 1, ax, ay }),
            "({ax}, {ay})"
        );
    }
}

/// A paint with every fault from the `from`-th of R7's order on, and the
/// error the first of them gives as paint 1 after a paint of instance 2:
/// 0 its instance, 1 its order, 2 its image, 3 its source, 4 m, 5 its
/// origin.
fn faulty_from(from: usize) -> (Paint, Error) {
    let source = TexelRect::new(3, 3, 3, 3);
    let l = MAX_PAINT_ORIGIN;
    let mut p = paint(3);
    if from <= 5 {
        p.ax = l + 1;
    }
    if from <= 4 {
        p.m = 9;
    }
    if from <= 3 {
        p.source = source;
    }
    if from <= 2 {
        p.image = ImageId(1);
    }
    if from <= 1 {
        p.instance = 1;
    }
    if from == 0 {
        p.instance = 9;
    }
    let error = match from {
        0 => Error::PaintUnknownInstance {
            paint: 1,
            instance: 9,
        },
        1 => Error::PaintsOutOfOrder {
            paint: 1,
            instance: 1,
        },
        2 => Error::UnknownImage {
            image: ImageId(1),
            paint: Some(1),
        },
        3 => Error::PaintSourceOutOfImage { paint: 1, source },
        4 => Error::PaintEnlargement { paint: 1, m: 9 },
        _ => Error::PaintOriginOutOfRange {
            paint: 1,
            ax: l + 1,
            ay: 5,
        },
    };
    (p, error)
}

/// R7's order within a paint and across paints. Mutations: any two of a
/// paint's checks swapped; one check run over all paints before the
/// next.
#[test]
#[ignore = "i2"]
fn r7_paint_order() {
    for from in 0..6 {
        let (bad, error) = faulty_from(from);
        // A paint after it with the fault R7 checks first.
        let last = Paint {
            instance: 77,
            ..paint(4)
        };
        assert_eq!(
            check(&frame(vec![paint(2), bad, last])),
            Err(error),
            "faults from {from}"
        );
    }
}

/// Paints are checked after everything else of a frame, the target's
/// size after them. Mutation: the paints checked before any of the
/// others.
#[test]
#[ignore = "i2"]
fn r7_paints_are_checked_last() {
    let bad = Paint {
        instance: 9,
        ..paint(0)
    };
    let base = frame(vec![bad]);
    let paint_error = Error::PaintUnknownInstance {
        paint: 0,
        instance: 9,
    };
    assert_eq!(check(&base), Err(paint_error));

    let mut f = base.clone();
    f.damage.push(Rect::new(i32::MIN, 0, 0, 0));
    assert!(matches!(check(&f), Err(Error::DamageOutOfRange { .. })));
    let mut f = base.clone();
    f.instances[4].dx = i32::MAX;
    assert!(matches!(
        check(&f),
        Err(Error::InstanceOffsetOutOfRange { .. })
    ));
    let mut f = base.clone();
    let g = Group {
        parent: 0,
        opacity: 9,
        clip: None,
    };
    f.groups = vec![g, g];
    for (inst, g) in f.instances.iter_mut().zip([1, 2, 1, 0, 0]) {
        inst.group = g;
    }
    assert!(matches!(check(&f), Err(Error::NotContiguous { .. })));

    let small = Target::new(SurfaceSize::new(1, 1));
    let render = |f: &Frame| validate_render_with_images(f, &small, |id| id == RasterId(0), held);
    assert_eq!(render(&base), Err(paint_error));
    assert!(matches!(
        render(&frame(vec![paint(2)])),
        Err(Error::TargetSizeMismatch { .. })
    ));
}

/// The validators without images treat every image as unknown.
#[test]
#[ignore = "i2"]
fn validators_without_images_know_none() {
    let f = frame(vec![paint(2)]);
    let expected = Err(Error::UnknownImage {
        image: ImageId(4),
        paint: Some(0),
    });
    assert_eq!(validate_frame(&f, |_| true), expected);
    assert_eq!(validate_render(&f, &Target::new(SIZE), |_| true), expected);
}

// -------------------------------------------------------- trait's defaults

/// A renderer that does not mention images.
#[derive(Default)]
struct Plain {
    rasters: BTreeMap<RasterId, ()>,
}

impl Renderer for Plain {
    fn name(&self) -> &str {
        "plain"
    }

    fn rasterize(&mut self, _fill: &PreparedFill) -> Result<RasterId, Error> {
        let id = RasterId(self.rasters.len() as u32);
        self.rasters.insert(id, ());
        Ok(id)
    }

    fn release(&mut self, _raster: RasterId) -> Result<(), Error> {
        Ok(())
    }

    fn raster_value(&mut self, _raster: RasterId) -> Result<RasterValue, Error> {
        Ok(RasterValue::new())
    }

    fn render(&mut self, frame: &Frame, _tile: TileSize, target: &mut Target) -> Result<(), Error> {
        validate_render(frame, target, |id| self.rasters.contains_key(&id))
    }
}

/// design/024 section 2: the defaults refuse, a bad size included, and
/// the trait stays object safe. Mutation: a default that panics, or that
/// checks the size first.
#[test]
fn trait_defaults_refuse() {
    let mut plain = Plain::default();
    let r: &mut dyn Renderer = &mut plain;
    let id = ImageId(3);
    let unknown = Err(Error::UnknownImage {
        image: id,
        paint: None,
    });
    for (w, h) in [(4, 4), (0, 9000)] {
        assert_eq!(
            r.create_image(desc(w, h, ImageKind::Color)),
            Err(Error::NoImages)
        );
    }
    assert_eq!(
        r.write_image(id, TexelRect::new(0, 0, 1, 1), &[0; 4]),
        unknown
    );
    assert_eq!(r.release_image(id), unknown);
}

/// A frame with a paint is refused by a renderer that holds no images,
/// with `UnknownImage`; without a paint it renders.
#[test]
#[ignore = "i2"]
fn a_renderer_without_images_refuses_a_paint() {
    let mut r = Plain::default();
    r.rasterize(&PreparedFill::default()).unwrap();
    let mut t = Target::new(SIZE);
    assert_eq!(r.render(&frame(vec![]), TileSize::T8, &mut t), Ok(()));
    assert_eq!(
        r.render(&frame(vec![paint(1)]), TileSize::T8, &mut t),
        Err(Error::UnknownImage {
            image: ImageId(4),
            paint: Some(0)
        })
    );
}

/// Every new error's text says what is wrong and with what: it holds the
/// values it was given and is one line.
#[test]
fn error_texts() {
    let rect = TexelRect::new(11, 12, 13, 14);
    let image = ImageId(71);
    for (e, parts) in [
        (Error::NoImages, vec!["no images"]),
        (
            Error::ImageSize {
                width: 9001,
                height: 17,
            },
            vec!["9001×17"],
        ),
        (
            Error::UnknownImage { image, paint: None },
            vec!["unknown image 71"],
        ),
        (
            Error::UnknownImage {
                image,
                paint: Some(23),
            },
            vec!["paint 23", "unknown image 71"],
        ),
        (
            Error::TexelRectOutOfImage {
                rect,
                width: 21,
                height: 22,
            },
            vec!["u0: 11", "v1: 14", "21×22"],
        ),
        (
            Error::TexelBytes {
                expected: 640,
                actual: 639,
            },
            vec!["639 bytes", "of 640"],
        ),
        (Error::TexelRectUnaligned { rect }, vec!["u0: 11", "u1: 13"]),
        (
            Error::PaintUnknownInstance {
                paint: 23,
                instance: 31,
            },
            vec!["paint 23", "instance 31"],
        ),
        (
            Error::PaintsOutOfOrder {
                paint: 23,
                instance: 31,
            },
            vec!["paint 23", "instance 31"],
        ),
        (
            Error::PaintSourceOutOfImage {
                paint: 23,
                source: rect,
            },
            vec!["paint 23", "u0: 11"],
        ),
        (
            Error::PaintEnlargement { paint: 23, m: 9 },
            vec!["paint 23", "m = 9"],
        ),
        (
            Error::PaintOriginOutOfRange {
                paint: 23,
                ax: -5,
                ay: 6,
            },
            vec!["paint 23", "(-5, 6)"],
        ),
        (
            Error::ImageSizeMismatch {
                image,
                width: 21,
                height: 22,
                frame: SurfaceSize::new(33, 34),
            },
            vec!["image 71", "21×22", "33×34"],
        ),
        (Error::RenderIntoCoverage { image }, vec!["image 71"]),
        (
            Error::PaintReadsTarget { paint: 23, image },
            vec!["paint 23", "image 71"],
        ),
    ] {
        let text = e.to_string();
        for p in parts {
            assert!(text.contains(p), "{text:?} lacks {p:?}");
        }
        assert!(!text.contains('\n'));
    }
}
