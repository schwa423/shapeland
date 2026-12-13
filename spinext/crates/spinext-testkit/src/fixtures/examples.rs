// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The worked examples of `SPEC.md`: R18, R19, R20, R22 and section 9,
//! transcribed by hand from the specification text. They do not come from
//! the prototype, so they check the fixtures as well as implementations.

use spinext_core::{
    Color, Fill, FillRule, Frame, Group, Instance, Path, Point, PreparedFill, RasterId,
    RasterValue, Rect, Segment, SurfaceSize, TileSize, Transform,
};

/// Expected coverage for a run of pixels of one row of a raster, observed
/// with the raster placed at offset (0, 0).
#[derive(Clone, Debug, PartialEq)]
pub struct CoverageRow {
    /// The fill rule the raster is made with.
    pub rule: FillRule,
    /// The row j.
    pub row: i32,
    /// Coverage of pixels 0, 1, 2, ... of the row.
    pub coverage: Vec<u8>,
}

/// A fill with its prepared segments, raster value and some coverage.
#[derive(Clone, Debug, PartialEq)]
pub struct RasterExample {
    /// Where in `SPEC.md` the example is.
    pub name: &'static str,
    /// The fill.
    pub fill: Fill,
    /// The prepared segments (as a set; order carries no meaning, R21).
    pub segments: Vec<Segment>,
    /// The raster value.
    pub value: RasterValue,
    /// Coverage rows stated by the example, for each fill rule it states.
    pub coverage: Vec<CoverageRow>,
}

impl RasterExample {
    /// The prepared fill with the given rule.
    pub fn prepared(&self, rule: FillRule) -> PreparedFill {
        PreparedFill {
            segments: self.segments.clone(),
            rule,
        }
    }
}

fn identity_fill(path: Path, rule: FillRule) -> Fill {
    Fill {
        path,
        rule,
        transform: Transform::IDENTITY,
    }
}

fn s(x0: i32, y0: i32, x1: i32, y1: i32) -> Segment {
    Segment::new(x0, y0, x1, y1)
}

fn value(entries: &[(i32, i32, i64, i64)]) -> RasterValue {
    entries.iter().copied().collect()
}

/// 9.1: a pixel-aligned rectangle.
pub fn example_9_1() -> RasterExample {
    let mut path = Path::new();
    path.move_to(1.0, 1.0)
        .line_to(3.0, 1.0)
        .line_to(3.0, 2.0)
        .line_to(1.0, 2.0)
        .close();
    let row = |row, coverage: &[u8]| CoverageRow {
        rule: FillRule::NonZero,
        row,
        coverage: coverage.to_vec(),
    };
    RasterExample {
        name: "9.1",
        fill: identity_fill(path, FillRule::NonZero),
        segments: vec![
            s(32, 32, 96, 32),
            s(96, 32, 96, 64),
            s(96, 64, 32, 64),
            s(32, 64, 32, 32),
        ],
        value: value(&[(1, 1, -32, 0), (3, 1, 32, 0)]),
        coverage: vec![
            row(0, &[0, 0, 0, 0, 0]),
            row(1, &[0, 255, 255, 0, 0]),
            row(2, &[0, 0, 0, 0, 0]),
        ],
    }
}

/// 9.2: a triangle with a slanted edge.
pub fn example_9_2() -> RasterExample {
    let mut path = Path::new();
    path.move_to(0.5, 0.25)
        .line_to(4.6, 1.8)
        .line_to(0.5, 1.8)
        .close();
    let row = |row, coverage: &[u8]| CoverageRow {
        rule: FillRule::NonZero,
        row,
        coverage: coverage.to_vec(),
    };
    RasterExample {
        name: "9.2",
        fill: identity_fill(path, FillRule::NonZero),
        segments: vec![s(16, 8, 147, 58), s(147, 58, 16, 58), s(16, 58, 16, 8)],
        value: value(&[
            (0, 0, -18, -480),
            (1, 0, 12, 384),
            (2, 0, 6, 90),
            (0, 1, -26, -832),
            (2, 1, 7, 329),
            (3, 1, 12, 384),
            (4, 1, 7, 133),
        ]),
        coverage: vec![
            row(0, &[84, 96, 11, 0, 0, 0]),
            row(1, &[104, 207, 192, 104, 17, 0]),
        ],
    }
}

/// 9.3: overlapping subpaths. The example states coverage under both
/// rules; `fill.rule` is `EvenOdd`.
pub fn example_9_3() -> RasterExample {
    let mut path = Path::new();
    path.move_to(0.0, 0.0)
        .line_to(2.0, 0.0)
        .line_to(2.0, 1.0)
        .line_to(0.0, 1.0)
        .close()
        .move_to(1.5, 0.0)
        .line_to(3.5, 0.0)
        .line_to(3.5, 1.0)
        .line_to(1.5, 1.0)
        .close();
    RasterExample {
        name: "9.3",
        fill: identity_fill(path, FillRule::EvenOdd),
        segments: vec![
            s(0, 0, 64, 0),
            s(64, 0, 64, 32),
            s(64, 32, 0, 32),
            s(0, 32, 0, 0),
            s(48, 0, 112, 0),
            s(112, 0, 112, 32),
            s(112, 32, 48, 32),
            s(48, 32, 48, 0),
        ],
        value: value(&[
            (2, 0, 32, 0),
            (0, 0, -32, 0),
            (3, 0, 32, 1024),
            (1, 0, -32, -1024),
        ]),
        coverage: vec![
            CoverageRow {
                rule: FillRule::NonZero,
                row: 0,
                coverage: vec![255, 255, 255, 128, 0],
            },
            CoverageRow {
                rule: FillRule::EvenOdd,
                row: 0,
                coverage: vec![255, 128, 255, 128, 0],
            },
        ],
    }
}

/// Section 9's raster examples.
pub fn raster_examples() -> Vec<RasterExample> {
    vec![example_9_1(), example_9_2(), example_9_3()]
}

/// A fill and the prepared segments the specification states for it.
#[derive(Clone, Debug, PartialEq)]
pub struct PrepareExample {
    /// Where in `SPEC.md` the example is.
    pub name: &'static str,
    /// The rule a failure of the example is reported under.
    pub rule: &'static str,
    /// The fill.
    pub fill: Fill,
    /// The prepared segments, as a set.
    pub segments: Vec<Segment>,
}

/// R19's quadratic (0, 0), (2, 4), (4, 0): n = 6 and P_1 ... P_5 as
/// printed, times 32 and rounded (R20), closed back to (0, 0).
pub fn r19_quadratic_segments() -> Vec<Segment> {
    let v = [
        (0, 0),
        (21, 36),
        (43, 57),
        (64, 64),
        (85, 57),
        (107, 36),
        (128, 0),
    ];
    (0..v.len())
        .map(|k| {
            let (a, b) = (v[k], v[(k + 1) % v.len()]);
            s(a.0, a.1, b.0, b.1)
        })
        .collect()
}

/// R19's cubic (0, 0), (0, 2), (6, 2), (6, 0): n = 9, so 9 segments from
/// (0, 0) to (192, 0) and the closing segment. Only the count and the end
/// points are stated by the specification.
pub fn r19_cubic() -> (Fill, usize) {
    let mut path = Path::new();
    path.move_to(0.0, 0.0).cubic_to(
        Point::new(0.0, 2.0),
        Point::new(6.0, 2.0),
        Point::new(6.0, 0.0),
    );
    (identity_fill(path, FillRule::NonZero), 10)
}

/// The preparation examples of R18, R19 (quadratic), R20, R22 and
/// section 9.
pub fn prepare_examples() -> Vec<PrepareExample> {
    let mut out = Vec::new();

    // R18: M = [[2, 0], [0, 1]], (1.5, 2) becomes (3, 2), that is
    // (96, 64) subpixels.
    let mut path = Path::new();
    path.move_to(0.0, 0.0).line_to(1.5, 2.0).line_to(0.0, 2.0);
    out.push(PrepareExample {
        name: "R18",
        rule: "R18",
        fill: Fill {
            path,
            rule: FillRule::NonZero,
            transform: Transform::new(2.0, 0.0, 0.0, 1.0),
        },
        segments: vec![s(0, 0, 96, 64), s(96, 64, 0, 64), s(0, 64, 0, 0)],
    });

    let mut path = Path::new();
    path.move_to(0.0, 0.0)
        .quad_to(Point::new(2.0, 4.0), Point::new(4.0, 0.0));
    out.push(PrepareExample {
        name: "R19 quadratic",
        rule: "R19",
        fill: identity_fill(path, FillRule::NonZero),
        segments: r19_quadratic_segments(),
    });

    // R20: 4.6 px rounds to 147, 0.015625 px to 1, -0.015625 px to 0.
    let mut path = Path::new();
    path.move_to(0.0, 0.0)
        .line_to(4.6, 0.015625)
        .line_to(-0.015625, 1.0);
    out.push(PrepareExample {
        name: "R20",
        rule: "R20",
        fill: identity_fill(path, FillRule::EvenOdd),
        segments: vec![s(0, 0, 147, 1), s(147, 1, 0, 32), s(0, 32, 0, 0)],
    });

    // R22: degenerate input produces no segments.
    let none = |name, path: Path, transform| PrepareExample {
        name,
        rule: "R22",
        fill: Fill {
            path,
            rule: FillRule::NonZero,
            transform,
        },
        segments: Vec::new(),
    };
    out.push(none("R22 empty path", Path::new(), Transform::IDENTITY));
    let mut path = Path::new();
    path.move_to(2.0, 3.0).close();
    out.push(none("R22 single vertex", path, Transform::IDENTITY));
    let mut path = Path::new();
    path.move_to(0.0, 0.0)
        .line_to(0.01, 0.0)
        .line_to(0.0, 0.01)
        .close();
    out.push(none("R22 rounds to one point", path, Transform::IDENTITY));
    let mut path = Path::new();
    path.move_to(0.0, 0.0)
        .line_to(5.0, 1.0)
        .line_to(2.0, 7.0)
        .close();
    out.push(none(
        "R22 singular transform",
        path,
        Transform::new(0.0, 0.0, 0.0, 0.0),
    ));

    for ex in raster_examples() {
        // Section 9's examples are polygons, prepared by R20 alone.
        out.push(PrepareExample {
            name: ex.name,
            rule: "R20",
            fill: ex.fill,
            segments: ex.segments,
        });
    }
    out
}

/// A frame on a 1 × 1 surface and its stated result.
#[derive(Clone, Debug, PartialEq)]
pub struct FrameExample {
    /// Where in `SPEC.md` the example is.
    pub name: &'static str,
    /// Rasters to make; instances refer to them as `RasterId(index)`.
    pub rasters: Vec<PreparedFill>,
    /// The frame, with placeholder raster ids.
    pub frame: Frame,
    /// The single pixel's value F.
    pub expected: Color,
}

/// A clockwise square covering pixel (0, 0): coverage 255.
pub fn full_pixel() -> PreparedFill {
    PreparedFill {
        segments: vec![
            s(0, 0, 32, 0),
            s(32, 0, 32, 32),
            s(32, 32, 0, 32),
            s(0, 32, 0, 0),
        ],
        rule: FillRule::NonZero,
    }
}

/// A clockwise rectangle covering the left half of pixel (0, 0):
/// V = −1024, coverage 128.
pub fn left_half_pixel() -> PreparedFill {
    PreparedFill {
        segments: vec![
            s(0, 0, 16, 0),
            s(16, 0, 16, 32),
            s(16, 32, 0, 32),
            s(0, 32, 0, 0),
        ],
        rule: FillRule::NonZero,
    }
}

fn one_pixel_instance(raster: u32, color: Color, opacity: u8, group: u32) -> Instance {
    Instance {
        raster: RasterId(raster),
        dx: 0,
        dy: 0,
        color,
        opacity,
        clip: Rect::new(0, 0, 1, 1),
        group,
    }
}

/// Examples 9.4 and 9.5 (all three variants).
pub fn frame_examples() -> Vec<FrameExample> {
    let size = SurfaceSize::new(1, 1);
    let white = Color::WHITE;
    let red = Color::new(255, 0, 0, 255);
    let blue = Color::new(0, 0, 255, 255);
    let mut out = Vec::new();

    let mut f = Frame::new(size, white);
    f.instances = vec![
        one_pixel_instance(0, Color::new(128, 0, 0, 128), 255, 0),
        one_pixel_instance(1, Color::new(0, 0, 200, 200), 128, 0),
    ];
    out.push(FrameExample {
        name: "9.4",
        rasters: vec![full_pixel(), left_half_pixel()],
        frame: f,
        expected: Color::new(205, 102, 152, 255),
    });

    let mut f = Frame::new(size, white);
    f.groups = vec![Group {
        parent: 0,
        opacity: 128,
        clip: None,
    }];
    f.instances = vec![
        one_pixel_instance(0, red, 255, 1),
        one_pixel_instance(0, blue, 255, 1),
    ];
    out.push(FrameExample {
        name: "9.5 group",
        rasters: vec![full_pixel()],
        frame: f,
        expected: Color::new(127, 127, 255, 255),
    });

    let mut f = Frame::new(size, white);
    f.instances = vec![
        one_pixel_instance(0, red, 128, 0),
        one_pixel_instance(0, blue, 128, 0),
    ];
    out.push(FrameExample {
        name: "9.5 root",
        rasters: vec![full_pixel()],
        frame: f,
        expected: Color::new(127, 63, 191, 255),
    });

    let mut f = Frame::new(size, white);
    f.groups = vec![
        Group {
            parent: 0,
            opacity: 200,
            clip: None,
        },
        Group {
            parent: 1,
            opacity: 100,
            clip: None,
        },
    ];
    f.instances = vec![
        one_pixel_instance(0, red, 255, 1),
        one_pixel_instance(0, blue, 255, 2),
    ];
    out.push(FrameExample {
        name: "9.5 nested",
        rasters: vec![full_pixel()],
        frame: f,
        expected: Color::new(177, 55, 133, 255),
    });
    out
}

/// Example 9.6: damage not aligned to tiles.
#[derive(Clone, Debug, PartialEq)]
pub struct DamageExample {
    /// The surface size, 20 × 12.
    pub size: SurfaceSize,
    /// The damage rectangles.
    pub damage: Vec<Rect>,
    /// For each tile size: the grown rectangles and the number of pixels
    /// written.
    pub grown: Vec<(TileSize, Vec<Rect>, usize)>,
    /// Pixel (2, 2) and whether each tile size writes it.
    pub probe: ((u32, u32), [(TileSize, bool); 3]),
}

/// Example 9.6.
pub fn example_9_6() -> DamageExample {
    DamageExample {
        size: SurfaceSize::new(20, 12),
        damage: vec![
            Rect::new(5, 3, 13, 4),
            Rect::new(18, 10, 30, 11),
            Rect::new(7, 7, 7, 9),
        ],
        grown: vec![
            (
                TileSize::T4,
                vec![Rect::new(4, 0, 16, 4), Rect::new(16, 8, 20, 12)],
                64,
            ),
            (
                TileSize::T8,
                vec![Rect::new(0, 0, 16, 8), Rect::new(16, 8, 20, 12)],
                144,
            ),
            (
                TileSize::T16,
                vec![Rect::new(0, 0, 16, 12), Rect::new(16, 0, 20, 12)],
                240,
            ),
        ],
        probe: (
            (2, 2),
            [
                (TileSize::T4, false),
                (TileSize::T8, true),
                (TileSize::T16, true),
            ],
        ),
    }
}
