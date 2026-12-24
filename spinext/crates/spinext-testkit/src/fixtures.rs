// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Expected data for the conformance suite.
//!
//! The JSON files in this crate's `fixtures/` directory are written by
//! `spinext/spec-check/gen_fixtures.py` from the specification author's
//! Python prototype, independently of every Rust implementation. They are
//! compiled into the crate, so any crate can run the suite without
//! knowing where this one lives. Regenerate them with
//! `python3 spinext/spec-check/gen_fixtures.py`; the output is
//! deterministic.
//!
//! In the files every f64 is the 16 hex digits of its bit pattern and
//! target bytes are hex strings, row-major, 4 bytes per pixel (R6).
//!
//! The frames with group clips (R13, R48) are in `fixtures-clip/` and
//! load with [`frame_clip_cases`]. The frames with images (R49, R50) are
//! in `fixtures-image/` and load with [`frame_image_cases`], as a type of
//! their own.
//!
//! [`examples`] holds `SPEC.md` section 9 (and the examples of R18 to R20)
//! as hand-written data taken from the specification text.

pub mod examples;

use std::sync::OnceLock;

use serde::Deserialize;
use spinext_core::{
    Color, Error, Fill, FillRule, Frame, Group, GroupClip, ImageDesc, ImageId, ImageKind, Instance,
    Paint, Path, PathCommand, PathGrammarError, Point, PreparedFill, RasterId, RasterValue, Rect,
    Segment, SurfaceSize, Target, TexelRect, TileSize, Transform,
};

use crate::image_scene::{ImageContent, with_images};

const PREPARE_JSON: &str = include_str!("../fixtures/prepare.json");
const RASTER_JSON: &str = include_str!("../fixtures/raster.json");
const FRAME_JSON: &str = include_str!("../fixtures/frame.json");
const FRAME_CLIP_JSON: &str = include_str!("../fixtures-clip/frame-clip.json");
const FRAME_IMAGE_JSON: &str = include_str!("../fixtures-image/frame-image.json");

/// A fill and what preparation must produce for it: the prepared segments
/// (in the prototype's order, which carries no meaning, R21) or an error.
#[derive(Clone, Debug, PartialEq)]
pub struct PrepareCase {
    /// The case's name in the fixture file.
    pub name: String,
    /// The fill to prepare.
    pub fill: Fill,
    /// The expected result.
    pub expected: Result<Vec<Segment>, Error>,
}

/// A prepared fill and its raster value (R29).
#[derive(Clone, Debug, PartialEq)]
pub struct RasterCase {
    /// The case's name in the fixture file.
    pub name: String,
    /// The prepared fill to rasterize.
    pub fill: PreparedFill,
    /// The expected raster value.
    pub value: RasterValue,
}

/// A complete frame: the prepared fills it uses, the frame itself, the
/// previous target and the expected target after rendering with each
/// tile size.
#[derive(Clone, Debug, PartialEq)]
pub struct FrameCase {
    /// The case's name in the fixture file.
    pub name: String,
    /// The fills to rasterize. Instance and group clip `raster` fields in
    /// [`Self::frame`] are indices into this list, as `RasterId(index)`;
    /// use [`FrameCase::frame_with`] to substitute real ids.
    pub rasters: Vec<PreparedFill>,
    /// The frame, with placeholder raster ids.
    pub frame: Frame,
    /// The target's bytes before rendering.
    pub previous: Target,
    /// The expected target after rendering onto `previous`, for tile sizes
    /// 4, 8 and 16 in that order.
    pub expected: [(TileSize, Target); 3],
}

impl FrameCase {
    /// The frame with real raster ids substituted in its instances and
    /// its group clips, as [`with_rasters`] does.
    pub fn frame_with(&self, ids: &[RasterId]) -> Frame {
        with_rasters(&self.frame, ids)
    }

    /// The expected target for tile size `tile`.
    pub fn expected_for(&self, tile: TileSize) -> &Target {
        &self
            .expected
            .iter()
            .find(|(t, _)| *t == tile)
            .expect("every tile size has an expected target")
            .1
    }
}

/// A copy of `frame` with each placeholder raster id `RasterId(index)`,
/// of every instance and every group clip, replaced by `ids[index]`.
/// Fixture and example frames name rasters this way, by index into the
/// list of fills they come with.
pub fn with_rasters(frame: &Frame, ids: &[RasterId]) -> Frame {
    let mut frame = frame.clone();
    for inst in &mut frame.instances {
        inst.raster = ids[inst.raster.0 as usize];
    }
    for g in &mut frame.groups {
        if let Some(clip) = &mut g.clip {
            clip.raster = ids[clip.raster.0 as usize];
        }
    }
    frame
}

/// Every preparation fixture, parsed once.
pub fn prepare_cases() -> &'static [PrepareCase] {
    static CASES: OnceLock<Vec<PrepareCase>> = OnceLock::new();
    CASES.get_or_init(|| {
        parse_file::<RawPrepareCase>(PREPARE_JSON)
            .into_iter()
            .map(RawPrepareCase::convert)
            .collect()
    })
}

/// Every raster fixture, parsed once.
pub fn raster_cases() -> &'static [RasterCase] {
    static CASES: OnceLock<Vec<RasterCase>> = OnceLock::new();
    CASES.get_or_init(|| {
        parse_file::<RawRasterCase>(RASTER_JSON)
            .into_iter()
            .map(RawRasterCase::convert)
            .collect()
    })
}

/// Every frame fixture, parsed once.
pub fn frame_cases() -> &'static [FrameCase] {
    static CASES: OnceLock<Vec<FrameCase>> = OnceLock::new();
    CASES.get_or_init(|| {
        parse_file::<RawFrameCase>(FRAME_JSON)
            .into_iter()
            .map(RawFrameCase::convert)
            .collect()
    })
}

/// Every frame fixture with group clips (`fixtures-clip/frame-clip.json`),
/// parsed once. Each group's clip is set from the file's `group_clips`.
///
/// A clip's `raster` is a placeholder too, `RasterId(index)` into
/// [`FrameCase::rasters`], like an instance's. [`FrameCase::frame_with`]
/// and [`with_rasters`] substitute both.
pub fn frame_clip_cases() -> &'static [FrameCase] {
    static CASES: OnceLock<Vec<FrameCase>> = OnceLock::new();
    CASES.get_or_init(|| {
        parse_file::<RawFrameCase>(FRAME_CLIP_JSON)
            .into_iter()
            .map(|c| {
                assert!(
                    c.group_clips.is_some(),
                    "{}: a clip fixture has group_clips",
                    c.name
                );
                c.convert()
            })
            .collect()
    })
}

/// A frame with images: a [`FrameCase`] whose frame has paints, and the
/// images they name.
#[derive(Clone, Debug, PartialEq)]
pub struct FrameImageCase {
    /// The frame, its rasters and its targets. A paint's `image` is a
    /// placeholder, `ImageId(index)` into [`Self::images`].
    pub case: FrameCase,
    /// The images to make.
    pub images: Vec<ImageContent>,
}

impl FrameImageCase {
    /// The frame with real raster and image ids substituted.
    pub fn frame_with(&self, rasters: &[RasterId], images: &[ImageId]) -> Frame {
        with_images(&self.case.frame_with(rasters), images)
    }
}

/// Every frame fixture with images (`fixtures-image/frame-image.json`),
/// parsed once. Every case is valid under R7, some have no paint, and the
/// cases whose names begin with `r46-`, `p7-`, `p8-` and `p9-` come in
/// pairs, one after the other, with equal previous and expected targets.
pub fn frame_image_cases() -> &'static [FrameImageCase] {
    static CASES: OnceLock<Vec<FrameImageCase>> = OnceLock::new();
    CASES.get_or_init(|| {
        parse_file::<RawFrameImageCase>(FRAME_IMAGE_JSON)
            .into_iter()
            .map(RawFrameImageCase::convert)
            .collect()
    })
}

// ------------------------------------------------------------------ parsing
//
// The files are part of this crate and checked by its tests, so a
// malformed file is a bug in the crate and panics.

#[derive(Deserialize)]
struct RawFile<T> {
    cases: Vec<T>,
}

fn parse_file<T: for<'de> Deserialize<'de>>(text: &str) -> Vec<T> {
    serde_json::from_str::<RawFile<T>>(text)
        .expect("fixture file parses")
        .cases
}

fn f64_from_hex(s: &str) -> f64 {
    assert_eq!(s.len(), 16, "f64 bit pattern {s:?} must be 16 hex digits");
    f64::from_bits(u64::from_str_radix(s, 16).expect("f64 bit pattern is hex"))
}

fn bytes_from_hex(s: &str) -> Vec<u8> {
    assert!(s.len().is_multiple_of(2), "hex byte string has odd length");
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).expect("hex byte"))
        .collect()
}

fn rule_from(s: &str) -> FillRule {
    match s {
        "nonzero" => FillRule::NonZero,
        "evenodd" => FillRule::EvenOdd,
        other => panic!("unknown fill rule {other:?}"),
    }
}

fn segments_from(raw: &[[i32; 4]]) -> Vec<Segment> {
    raw.iter()
        .map(|s| Segment::new(s[0], s[1], s[2], s[3]))
        .collect()
}

fn color_from(c: [u8; 4]) -> Color {
    Color::from_bytes(c)
}

fn rect_from(r: [i32; 4]) -> Rect {
    Rect::new(r[0], r[1], r[2], r[3])
}

#[derive(Deserialize)]
struct RawError {
    kind: String,
    command: Option<usize>,
    grammar: Option<String>,
}

impl RawError {
    fn convert(self) -> Error {
        let command = || self.command.expect("error names its command");
        match self.kind.as_str() {
            "NonFiniteTransform" => Error::NonFiniteTransform,
            "ControlPointOutOfRange" => Error::ControlPointOutOfRange { command: command() },
            "PathGrammar" => Error::PathGrammar {
                command: command(),
                error: match self.grammar.as_deref() {
                    Some("DrawingWithoutMoveTo") => PathGrammarError::DrawingWithoutMoveTo,
                    Some("CommandAfterClose") => PathGrammarError::CommandAfterClose,
                    Some("CloseWithoutMoveTo") => PathGrammarError::CloseWithoutMoveTo,
                    other => panic!("unknown grammar error {other:?}"),
                },
            },
            other => panic!("unknown error kind {other:?}"),
        }
    }
}

#[derive(Deserialize)]
struct RawPrepareCase {
    name: String,
    path: Vec<Vec<String>>,
    transform: [String; 4],
    rule: String,
    segments: Option<Vec<[i32; 4]>>,
    error: Option<RawError>,
}

impl RawPrepareCase {
    fn convert(self) -> PrepareCase {
        let mut path = Path::new();
        for cmd in &self.path {
            let pts: Vec<Point> = cmd[1..]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|xy| Point::new(f64_from_hex(&xy[0]), f64_from_hex(&xy[1])))
                .collect();
            let command = match (cmd[0].as_str(), pts.as_slice()) {
                ("M", [p]) => PathCommand::MoveTo(*p),
                ("L", [p]) => PathCommand::LineTo(*p),
                ("Q", [c, p]) => PathCommand::QuadTo(*c, *p),
                ("C", [c1, c2, p]) => PathCommand::CubicTo(*c1, *c2, *p),
                ("Z", []) => PathCommand::Close,
                _ => panic!("{}: malformed path command {cmd:?}", self.name),
            };
            path.commands.push(command);
        }
        let [m00, m01, m10, m11] = self.transform.each_ref().map(|s| f64_from_hex(s));
        let expected = match (self.segments, self.error) {
            (Some(segs), None) => Ok(segments_from(&segs)),
            (None, Some(e)) => Err(e.convert()),
            _ => panic!("{}: needs exactly one of segments and error", self.name),
        };
        PrepareCase {
            name: self.name,
            fill: Fill {
                path,
                rule: rule_from(&self.rule),
                transform: Transform::new(m00, m01, m10, m11),
            },
            expected,
        }
    }
}

#[derive(Deserialize)]
struct RawRasterCase {
    name: String,
    rule: String,
    segments: Vec<[i32; 4]>,
    value: Vec<[i64; 4]>,
}

impl RawRasterCase {
    fn convert(self) -> RasterCase {
        RasterCase {
            name: self.name,
            fill: PreparedFill {
                segments: segments_from(&self.segments),
                rule: rule_from(&self.rule),
            },
            value: self
                .value
                .iter()
                .map(|v| (v[0] as i32, v[1] as i32, v[2], v[3]))
                .collect(),
        }
    }
}

#[derive(Deserialize)]
struct RawFill {
    rule: String,
    segments: Vec<[i32; 4]>,
}

#[derive(Deserialize)]
struct RawInstance {
    raster: u32,
    dx: i32,
    dy: i32,
    color: [u8; 4],
    opacity: u8,
    clip: [i32; 4],
    group: u32,
}

/// A group's clip in `frame-clip.json`: `raster` indexes the case's
/// `rasters`.
#[derive(Deserialize)]
struct RawGroupClip {
    raster: u32,
    dx: i32,
    dy: i32,
}

#[derive(Deserialize)]
struct RawExpected {
    #[serde(rename = "4")]
    t4: String,
    #[serde(rename = "8")]
    t8: String,
    #[serde(rename = "16")]
    t16: String,
}

#[derive(Deserialize)]
struct RawFrameCase {
    name: String,
    width: u32,
    height: u32,
    background: [u8; 4],
    rasters: Vec<RawFill>,
    groups: Vec<[u32; 2]>,
    /// One entry per group, in the order of `groups`; only in
    /// `frame-clip.json`. Absent, no group has a clip.
    #[serde(default)]
    group_clips: Option<Vec<Option<RawGroupClip>>>,
    instances: Vec<RawInstance>,
    damage: Vec<[i32; 4]>,
    previous: String,
    expected: RawExpected,
}

impl RawFrameCase {
    fn convert(self) -> FrameCase {
        let size = SurfaceSize::new(self.width, self.height);
        let target = |hex: &str| Target::from_bytes(size, bytes_from_hex(hex));
        let mut frame = Frame::new(size, color_from(self.background));
        let clips: Vec<Option<GroupClip>> = match &self.group_clips {
            None => vec![None; self.groups.len()],
            Some(clips) => {
                assert_eq!(
                    clips.len(),
                    self.groups.len(),
                    "{}: one group_clips entry per group",
                    self.name
                );
                clips
                    .iter()
                    .map(|c| {
                        c.as_ref().map(|c| GroupClip {
                            raster: RasterId(c.raster),
                            dx: c.dx,
                            dy: c.dy,
                        })
                    })
                    .collect()
            }
        };
        frame.groups = self
            .groups
            .iter()
            .zip(clips)
            .map(|(g, clip)| Group {
                parent: g[0],
                opacity: u8::try_from(g[1]).expect("group opacity fits u8"),
                clip,
            })
            .collect();
        frame.instances = self
            .instances
            .iter()
            .map(|i| Instance {
                raster: RasterId(i.raster),
                dx: i.dx,
                dy: i.dy,
                color: color_from(i.color),
                opacity: i.opacity,
                clip: rect_from(i.clip),
                group: i.group,
            })
            .collect();
        frame.damage = self.damage.iter().copied().map(rect_from).collect();
        FrameCase {
            rasters: self
                .rasters
                .iter()
                .map(|f| PreparedFill {
                    segments: segments_from(&f.segments),
                    rule: rule_from(&f.rule),
                })
                .collect(),
            frame,
            previous: target(&self.previous),
            expected: [
                (TileSize::T4, target(&self.expected.t4)),
                (TileSize::T8, target(&self.expected.t8)),
                (TileSize::T16, target(&self.expected.t16)),
            ],
            name: self.name,
        }
    }
}

#[derive(Deserialize)]
struct RawImage {
    width: u32,
    height: u32,
    kind: String,
    opaque: bool,
    texels: String,
}

#[derive(Deserialize)]
struct RawPaint {
    instance: u32,
    image: u32,
    source: [u32; 4],
    origin: [i32; 2],
    m: u8,
}

/// A case of `frame-image.json`: the fields of `frame-clip.json`'s, and
/// images and paints. The file says at each image whether it is opaque;
/// here every paint of it is.
#[derive(Deserialize)]
struct RawFrameImageCase {
    #[serde(flatten)]
    frame: RawFrameCase,
    images: Vec<RawImage>,
    paints: Vec<RawPaint>,
}

impl RawFrameImageCase {
    fn convert(self) -> FrameImageCase {
        let mut case = self.frame.convert();
        case.frame.paints = self
            .paints
            .iter()
            .map(|p| Paint {
                instance: p.instance,
                image: ImageId(p.image),
                source: TexelRect::new(p.source[0], p.source[1], p.source[2], p.source[3]),
                ax: p.origin[0],
                ay: p.origin[1],
                m: p.m,
                opaque: self.images[p.image as usize].opaque,
            })
            .collect();
        let images = self
            .images
            .iter()
            .map(|i| {
                let desc = ImageDesc {
                    width: i.width,
                    height: i.height,
                    kind: match i.kind.as_str() {
                        "color" => ImageKind::Color,
                        "coverage" => ImageKind::Coverage,
                        other => panic!("{}: unknown image kind {other:?}", case.name),
                    },
                };
                ImageContent::new(desc, bytes_from_hex(&i.texels))
            })
            .collect();
        FrameImageCase { case, images }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_round_trips() {
        for v in [0.0, -0.0, 1.5, -4.6, f64::INFINITY, f64::MIN_POSITIVE] {
            let s = format!("{:016x}", v.to_bits());
            assert_eq!(f64_from_hex(&s).to_bits(), v.to_bits());
        }
        assert!(f64_from_hex("7ff8000000000000").is_nan());
        assert_eq!(bytes_from_hex("00ff7f"), vec![0, 255, 127]);
    }

    #[test]
    fn fixtures_parse() {
        assert!(prepare_cases().len() >= 100);
        assert!(raster_cases().len() >= 100);
        assert!(frame_cases().len() >= 40);
        for case in frame_cases() {
            for (_, t) in &case.expected {
                assert_eq!(t.size(), case.frame.size, "{}", case.name);
            }
        }
    }

    #[test]
    fn clip_fixtures_parse() {
        let cases = frame_clip_cases();
        assert!(cases.len() >= 20);
        for case in cases {
            for (_, t) in &case.expected {
                assert_eq!(t.size(), case.frame.size, "{}", case.name);
            }
            for g in &case.frame.groups {
                if let Some(clip) = g.clip {
                    assert!(
                        (clip.raster.0 as usize) < case.rasters.len(),
                        "{}",
                        case.name
                    );
                }
            }
        }
        assert!(
            cases
                .iter()
                .any(|c| c.frame.groups.iter().any(|g| g.clip.is_some()))
        );
        // Example 9.7's clipped group, as the file has it.
        let ex = cases.iter().find(|c| c.name == "9.7-opacity-255").unwrap();
        assert_eq!(
            ex.frame.groups,
            vec![Group {
                parent: 0,
                opacity: 255,
                clip: Some(GroupClip {
                    raster: RasterId(1),
                    dx: 0,
                    dy: 0,
                }),
            }]
        );
        // The frame fixtures have no clips.
        assert!(
            frame_cases()
                .iter()
                .all(|c| c.frame.groups.iter().all(|g| g.clip.is_none()))
        );
    }

    #[test]
    fn image_fixtures_parse() {
        let cases = frame_image_cases();
        assert_eq!(cases.len(), 38);
        for c in cases {
            let name = &c.case.name;
            assert!(!c.case.expected.is_empty(), "{name}");
            for (_, t) in &c.case.expected {
                assert_eq!(t.size(), c.case.frame.size, "{name}");
            }
            for p in &c.case.frame.paints {
                let d = c.images[p.image.0 as usize].desc;
                assert!(p.source.u1 <= d.width && p.source.v1 <= d.height, "{name}");
                assert!(
                    (p.instance as usize) < c.case.frame.instances.len(),
                    "{name}"
                );
            }
        }
        // Example 9.11's image and paint, as the file has them.
        let ex = cases
            .iter()
            .find(|c| c.case.name == "9.11-over-nothing")
            .unwrap();
        assert_eq!(ex.images.len(), 1);
        assert_eq!(ex.images[0].texel(0, 0), [200, 0, 0, 200]);
        assert_eq!(ex.images[0].texel(1, 0), [0, 0, 100, 255]);
        assert_eq!(
            ex.case.frame.paints,
            vec![Paint {
                instance: 0,
                image: ImageId(0),
                source: TexelRect::new(0, 0, 2, 1),
                ax: 0,
                ay: 0,
                m: 1,
                opaque: false,
            }]
        );
        // The substitution replaces raster and image ids.
        let f = ex.frame_with(&[RasterId(40)], &[ImageId(50)]);
        assert_eq!(
            (f.instances[0].raster, f.paints[0].image),
            (RasterId(40), ImageId(50))
        );
        // The pairs.
        for (k, c) in cases.iter().enumerate() {
            let paired = |c: &FrameImageCase| {
                ["r46-", "p7-", "p8-", "p9-"]
                    .iter()
                    .any(|p| c.case.name.starts_with(p))
            };
            let before = cases[..k].iter().filter(|c| paired(c)).count();
            if paired(c) && before.is_multiple_of(2) {
                let other = &cases[k + 1];
                assert!(paired(other), "{} has no partner", c.case.name);
                assert_eq!(c.case.previous, other.case.previous);
                assert_eq!(c.case.expected, other.case.expected);
            }
        }
        // The other fixtures have no paints.
        assert!(
            frame_cases()
                .iter()
                .chain(frame_clip_cases())
                .all(|c| c.frame.paints.is_empty())
        );
    }

    #[test]
    fn fixture_spot_checks_agree_with_the_spec_text() {
        // R19's quadratic: P_1 ... P_5 as printed in SPEC.md, rounded by R20.
        let quad = prepare_cases()
            .iter()
            .find(|c| c.name == "r19-quad")
            .unwrap();
        assert_eq!(
            quad.expected,
            Ok(examples::r19_quadratic_segments()),
            "r19-quad"
        );
        // Example 9.2's raster value.
        let tri = raster_cases()
            .iter()
            .find(|c| c.name == "prepared-9.2-triangle")
            .unwrap();
        assert_eq!(tri.value, examples::example_9_2().value);
    }
}
