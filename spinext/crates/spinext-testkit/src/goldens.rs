// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Goldens: `cpu`'s output, frozen, for later implementations to match
//! byte for byte (design/003).
//!
//! The golden scenes are those whose content is the same on every
//! platform ([`Source`]): the frame fixtures, `SPEC.md`'s worked examples,
//! every corpus manifest entry and the multi-app scenes whose content
//! hashes are pinned. Scenes from [`crate::generate`]'s random generators
//! are not among them, since those call `sin` and `cos`.
//!
//! Every golden scene is rendered as a whole frame: its damage is
//! replaced by one rectangle over the whole surface and it is rendered
//! onto a (0, 0, 0, 0) target. Then D_T is the whole surface for every
//! tile size, so R45 requires the renders at tile sizes 4, 8 and 16 to be
//! byte-identical, and they are compared before anything is recorded or
//! matched. Renders with partial damage stay covered by the frame
//! fixtures' expected targets (checks 8 and 9).
//!
//! The stored form, under this crate's `goldens/` directory:
//!
//! - `goldens.txt`: one line per scene, sorted by name: the name, the
//!   surface size `WxH` and the [`fnv1a64`] hash of the target bytes as
//!   16 hex digits, separated by single spaces. Lines starting with `#`
//!   are comments.
//! - `images/<name>.png`: the rendering of each scene in [`IMAGED`], with
//!   `/` in the name replaced by `_`, written by
//!   [`crate::compare::write_image_png`] (straight alpha). They are for
//!   looking at a failure and are not compared.
//!
//! [`check_goldens`] compares an implementation with the stored hashes
//! and returns a [`Report`] for [`Check::Goldens`], beside the thirteen
//! conformance checks (it is not part of
//! [`run_all`](crate::conformance::run_all)). [`regenerate`] rewrites
//! the files from a renderer; `spinext-cpu`'s ignored test
//! `regenerate_goldens` calls it with `cpu` when [`REGENERATE_VAR`] is
//! set.
//!
//! Corpus goldens are compared only when the corpus is present. Without
//! it the corpus part prints a `SKIPPED:` line and is left out, unless
//! [`REQUIRE_CORPUS_VAR`](crate::conformance::REQUIRE_CORPUS_VAR) is set,
//! when it is one R47 failure, as in check 12.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};

use spinext_core::{
    Color, Frame, Instance, PreparedFill, RasterId, Rect, Renderer, SurfaceSize, Target, TileSize,
};

use crate::PrepareFn;
use crate::compare::write_image_png;
use crate::conformance::{Check, Recorder, Report, corpus_absent, corpus_required};
use crate::corpus;
use crate::fixtures::{self, examples};
use crate::multiapp::{Config, Granularity, MultiApp, TextSource};
use crate::scene::{self, FillId, SceneDesc};

/// The name of [`REGENERATE_VAR`], as a literal for `concat!`.
macro_rules! regenerate_var {
    () => {
        "SPINEXT_REGENERATE_GOLDENS"
    };
}

/// [`REGENERATE_COMMAND`], as a literal for `concat!`.
macro_rules! regenerate_command {
    () => {
        concat!(
            regenerate_var!(),
            "=1 cargo test -p spinext-cpu --test goldens -- --ignored"
        )
    };
}

/// The environment variable that [`regenerate`]'s callers require before
/// rewriting the golden files: `SPINEXT_REGENERATE_GOLDENS`.
pub const REGENERATE_VAR: &str = regenerate_var!();

/// The command that regenerates the goldens from `cpu`.
pub const REGENERATE_COMMAND: &str = regenerate_command!();

/// True when [`REGENERATE_VAR`] is set to a non-empty value.
pub fn regeneration_requested() -> bool {
    std::env::var_os(REGENERATE_VAR).is_some_and(|v| !v.is_empty())
}

/// The most scenes [`IMAGED`] may list. The hashes in `goldens.txt` are
/// what is compared; the images are only for looking at a failure, so a
/// few suffice and the repository stays small.
pub const MAX_IMAGED: usize = 20;

/// The scenes whose renderings are stored as images, at most
/// [`MAX_IMAGED`]. One multi-app scene suffices: the three granularities
/// render identically.
pub const IMAGED: [&str; 19] = [
    "corpus/painting/fill-opacity/50percent.svg",
    "corpus/painting/fill-rule/evenodd.svg",
    "corpus/painting/opacity/group-opacity.svg",
    "corpus/painting/stroke-dasharray/n-0.svg",
    "corpus/painting/stroke-linecap/round.svg",
    "corpus/painting/stroke-linejoin/round.svg",
    "corpus/shapes/circle/simple-case.svg",
    "corpus/shapes/ellipse/simple-case.svg",
    "corpus/shapes/path/A.svg",
    "corpus/shapes/rect/rounded-rect.svg",
    "corpus/structure/style/important.svg",
    "corpus/structure/transform/rotate.svg",
    "example/9.2",
    "example/clipped-windows",
    "fixture/alpha-extremes-0",
    "fixture/depth-32",
    "fixture/overhang-0",
    "fixture/random-00",
    "multiapp/glyph",
];

/// This crate's `goldens/` directory.
pub fn goldens_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("goldens")
}

/// The golden list, `goldens/goldens.txt`.
pub fn list_path() -> PathBuf {
    goldens_dir().join("goldens.txt")
}

/// The image directory, `goldens/images/`.
pub fn images_dir() -> PathBuf {
    goldens_dir().join("images")
}

/// The image file of scene `name` within an image directory.
pub fn image_file_name(name: &str) -> String {
    format!("{}.png", name.replace('/', "_"))
}

pub use crate::hash::fnv1a64;

// ------------------------------------------------------------- the list

/// One line of the golden list.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Golden {
    /// The scene's name, such as `fixture/depth-32`.
    pub name: String,
    /// The surface size.
    pub size: SurfaceSize,
    /// [`fnv1a64`] of the rendered target's bytes.
    pub hash: u64,
}

impl fmt::Display for Golden {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} {}x{} {:016x}",
            self.name, self.size.width, self.size.height, self.hash
        )
    }
}

/// A line of the golden list that does not parse.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError {
    /// The line number, from 1.
    pub line: usize,
    /// What is wrong.
    pub reason: String,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "goldens.txt line {}: {}", self.line, self.reason)
    }
}

impl std::error::Error for ParseError {}

/// The header written at the top of the golden list.
const HEADER: &str = concat!(
    "# Spinext goldens: cpu's whole-frame renderings (spinext-testkit src/goldens.rs).\n",
    "# name WxH fnv1a64-of-target-bytes\n",
    "# Regenerate with\n",
    "#   ",
    regenerate_command!(),
    "\n",
);

/// The golden list's text for `goldens`, sorted by name.
pub fn format_list(goldens: &[Golden]) -> String {
    let mut sorted: Vec<&Golden> = goldens.iter().collect();
    sorted.sort_by(|a, b| a.name.cmp(&b.name));
    let mut text = String::from(HEADER);
    for g in sorted {
        text.push_str(&g.to_string());
        text.push('\n');
    }
    text
}

/// Parses the golden list. Names must be unique.
pub fn parse_list(text: &str) -> Result<Vec<Golden>, ParseError> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for (i, line) in text.lines().enumerate() {
        let err = |reason: String| ParseError {
            line: i + 1,
            reason,
        };
        let line = line.trim_end_matches('\r');
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let fields: Vec<&str> = line.split(' ').collect();
        let [name, size, hash] = fields[..] else {
            return Err(err(format!("expected 3 fields, got {}", fields.len())));
        };
        let (w, h) = size
            .split_once('x')
            .and_then(|(w, h)| Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?)))
            .ok_or_else(|| err(format!("bad size {size:?}")))?;
        if hash.len() != 16 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(err(format!("hash {hash:?} is not 16 hex digits")));
        }
        let hash = u64::from_str_radix(hash, 16).map_err(|e| err(format!("hash {hash:?}: {e}")))?;
        if !seen.insert(name.to_owned()) {
            return Err(err(format!("{name} listed twice")));
        }
        out.push(Golden {
            name: name.to_owned(),
            size: SurfaceSize::new(w, h),
            hash,
        });
    }
    Ok(out)
}

/// Reads and parses `goldens/goldens.txt`.
pub fn load_list() -> Result<Vec<Golden>, Box<dyn std::error::Error>> {
    let text = std::fs::read_to_string(list_path())?;
    Ok(parse_list(&text)?)
}

// ------------------------------------------------------------- the scenes

/// Where a golden scene comes from; its name starts with the prefix.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Source {
    /// `fixture/`: a frame fixture ([`fixtures::frame_cases`]).
    Fixture,
    /// `example/`: a worked example of `SPEC.md` section 9.
    Example,
    /// `corpus/`: a corpus manifest entry, converted by
    /// [`scene::from_corpus`].
    Corpus,
    /// `multiapp/`: the first scene of a multi-app recording whose content
    /// hash is pinned ([`pinned_multiapp_config`]).
    MultiApp,
}

impl Source {
    /// Every source.
    pub const ALL: [Self; 4] = [Self::Fixture, Self::Example, Self::Corpus, Self::MultiApp];

    /// The name prefix, ending in `/`.
    pub fn prefix(self) -> &'static str {
        match self {
            Self::Fixture => "fixture/",
            Self::Example => "example/",
            Self::Corpus => "corpus/",
            Self::MultiApp => "multiapp/",
        }
    }

    /// The source of the scene called `name`, from its prefix.
    pub fn of(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| name.starts_with(s.prefix()))
    }
}

/// What a golden scene is made of.
#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    /// Prepared fills and a frame whose instances name them as
    /// `RasterId(index)`, as the fixtures do.
    Prepared {
        /// The fills.
        fills: Vec<PreparedFill>,
        /// The frame.
        frame: Frame,
    },
    /// A scene description whose fills the preparation function under
    /// test prepares.
    Scene(SceneDesc),
}

/// A golden scene.
#[derive(Clone, Debug, PartialEq)]
pub struct GoldenScene {
    /// The name, starting with its source's prefix.
    pub name: String,
    /// The content. Its damage is ignored: [`render_scene`] renders the
    /// whole frame.
    pub content: Content,
}

impl GoldenScene {
    /// The surface size.
    pub fn size(&self) -> SurfaceSize {
        match &self.content {
            Content::Prepared { frame, .. } => frame.size,
            Content::Scene(desc) => desc.frame.size,
        }
    }
}

/// The configuration of `spinext-testkit`'s pinned multi-app recordings
/// (test `scene_content_is_pinned`): 640 × 400, three windows, density
/// 0.6, synthetic glyphs, seed 11.
pub fn pinned_multiapp_config(granularity: Granularity) -> Config {
    Config {
        size: SurfaceSize::new(640, 400),
        windows: 3,
        text_density: 0.6,
        text: TextSource::Synthetic,
        granularity,
        seed: 11,
    }
}

/// The name of the multi-app golden for `granularity`.
fn multiapp_name(granularity: Granularity) -> String {
    let g = match granularity {
        Granularity::Glyph => "glyph",
        Granularity::Line => "line",
        Granularity::Paragraph => "paragraph",
    };
    format!("{}{g}", Source::MultiApp.prefix())
}

/// The golden scenes that need no corpus, in a fixed order: the frame
/// fixtures, the worked examples, then the multi-app scenes.
pub fn builtin_scenes() -> Vec<GoldenScene> {
    let mut out = Vec::new();
    for case in fixtures::frame_cases() {
        out.push(GoldenScene {
            name: format!("{}{}", Source::Fixture.prefix(), case.name),
            content: Content::Prepared {
                fills: case.rasters.clone(),
                frame: case.frame.clone(),
            },
        });
    }
    for ex in examples::raster_examples() {
        let mut rules = Vec::new();
        for row in &ex.coverage {
            if !rules.contains(&row.rule) {
                rules.push(row.rule);
            }
        }
        let width = ex.coverage.iter().map(|row| row.coverage.len()).max();
        let height = ex.coverage.iter().map(|row| row.row + 1).max();
        let (Some(width), Some(height)) = (width, height) else {
            continue;
        };
        let size = SurfaceSize::new(width as u32, height as u32);
        for rule in rules.iter().copied() {
            let name = if rules.len() > 1 {
                format!("{}{}-{rule:?}", Source::Example.prefix(), ex.name).to_lowercase()
            } else {
                format!("{}{}", Source::Example.prefix(), ex.name)
            };
            let mut frame = Frame::new(size, Color::TRANSPARENT);
            frame.instances.push(Instance {
                raster: RasterId(0),
                dx: 0,
                dy: 0,
                color: Color::WHITE,
                opacity: 255,
                clip: Rect::of_surface(size),
                group: 0,
            });
            out.push(GoldenScene {
                name,
                content: Content::Prepared {
                    fills: vec![ex.prepared(rule)],
                    frame,
                },
            });
        }
    }
    for ex in examples::frame_examples() {
        out.push(GoldenScene {
            name: format!("{}{}", Source::Example.prefix(), ex.name.replace(' ', "-")),
            content: Content::Prepared {
                fills: ex.rasters,
                frame: ex.frame,
            },
        });
    }
    // Hand-built clipped scenes, with literal path commands only (lines and
    // cubics, coordinates combined by addition alone), so that their
    // content is the same on every platform. Named under `example/`, the
    // prefix of the built-in scenes that are not fixtures, corpus entries
    // or multi-app scenes.
    {
        use crate::scene::{FrameDesc, InstanceDesc, clip_of};
        use spinext_core::{Fill, FillRule, Group, Path, Point, Transform};
        use std::sync::Arc;

        fn fill(path: Path, rule: FillRule) -> Arc<Fill> {
            Arc::new(Fill {
                path,
                rule,
                transform: Transform::IDENTITY,
            })
        }
        fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Path {
            let mut p = Path::new();
            p.move_to(x0, y0)
                .line_to(x1, y0)
                .line_to(x1, y1)
                .line_to(x0, y1)
                .close();
            p
        }
        // A rectangle with corners of radius r, each a cubic whose control
        // points lie k from the corner (k = r·(1 − 0.5523) to four places,
        // written out).
        fn rounded(x0: f64, y0: f64, x1: f64, y1: f64, r: f64, k: f64) -> Path {
            let mut p = Path::new();
            p.move_to(x0 + r, y0)
                .line_to(x1 - r, y0)
                .cubic_to(
                    Point::new(x1 - k, y0),
                    Point::new(x1, y0 + k),
                    Point::new(x1, y0 + r),
                )
                .line_to(x1, y1 - r)
                .cubic_to(
                    Point::new(x1, y1 - k),
                    Point::new(x1 - k, y1),
                    Point::new(x1 - r, y1),
                )
                .line_to(x0 + r, y1)
                .cubic_to(
                    Point::new(x0 + k, y1),
                    Point::new(x0, y1 - k),
                    Point::new(x0, y1 - r),
                )
                .line_to(x0, y0 + r)
                .cubic_to(
                    Point::new(x0, y0 + k),
                    Point::new(x0 + k, y0),
                    Point::new(x0 + r, y0),
                )
                .close();
            p
        }

        let size = SurfaceSize::new(48, 40);
        let all = Rect::of_surface(size);
        let mut desc = SceneDesc {
            fills: BTreeMap::new(),
            frame: FrameDesc::new(size, Color::new(220, 220, 220, 255)),
        };
        let mut blob = Path::new();
        blob.move_to(14.0, 9.25)
            .cubic_to(
                Point::new(24.5, 2.0),
                Point::new(41.75, 6.5),
                Point::new(39.0, 18.0),
            )
            .cubic_to(
                Point::new(36.25, 29.5),
                Point::new(16.0, 31.75),
                Point::new(9.5, 22.0),
            )
            .close();
        let mut triangle = Path::new();
        triangle
            .move_to(-3.25, 37.5)
            .line_to(25.5, 1.75)
            .line_to(44.125, 41.0)
            .close();
        for (id, f) in [
            // 0: a background that extends past every clip.
            fill(rect(-2.0, -2.0, 50.0, 42.0), FillRule::NonZero),
            // 1: the window clip, a rounded rectangle with straight edges
            // on whole pixels.
            fill(
                rounded(4.0, 4.0, 36.0, 32.0, 6.0, 2.6863),
                FillRule::NonZero,
            ),
            // 2: content with slanted edges across the window's edges.
            fill(triangle, FillRule::NonZero),
            // 3: a curved shape across the window's top and right edges.
            fill(blob, FillRule::EvenOdd),
            // 4: the nested clip, across the window's bottom-right corner.
            fill(
                rounded(18.0, 16.0, 42.0, 37.0, 4.0, 1.7909),
                FillRule::NonZero,
            ),
            // 5: the clip of the group on top, with edges at fractions of
            // a pixel.
            fill(rect(10.5, 14.75, 30.25, 36.5), FillRule::NonZero),
        ]
        .into_iter()
        .enumerate()
        {
            desc.fills.insert(FillId(id as u32), f);
        }
        let inst = |fill: u32, dx: i32, dy: i32, color: Color, group: u32| InstanceDesc {
            fill: FillId(fill),
            dx,
            dy,
            color,
            opacity: 255,
            clip: all,
            group,
        };
        desc.frame.groups = vec![
            // 1: the window, opaque, clipped by fill 1.
            Group {
                parent: 0,
                opacity: 255,
                clip: Some(clip_of(FillId(1), 0, 0)),
            },
            // 2: a translucent group in the window, clipped by fill 4
            // moved by whole pixels.
            Group {
                parent: 1,
                opacity: 200,
                clip: Some(clip_of(FillId(4), 1, -1)),
            },
            // 3: a translucent group on top, clipped by fill 5.
            Group {
                parent: 0,
                opacity: 160,
                clip: Some(clip_of(FillId(5), 0, 0)),
            },
        ];
        desc.frame.instances = vec![
            inst(2, 0, 0, Color::new(40, 40, 40, 255), 0),
            inst(0, 0, 0, Color::new(30, 60, 150, 255), 1),
            inst(2, 2, 1, Color::new(0, 90, 0, 140), 1),
            inst(3, 0, 0, Color::new(120, 30, 0, 170), 1),
            inst(0, 0, 0, Color::new(200, 160, 0, 255), 2),
            inst(3, -6, 9, Color::new(0, 40, 80, 128), 2),
            inst(2, -1, 0, Color::new(90, 0, 90, 100), 1),
            inst(0, 0, 0, Color::new(10, 120, 110, 200), 3),
            inst(3, 2, 2, Color::new(128, 0, 0, 128), 3),
        ];
        out.push(GoldenScene {
            name: format!("{}clipped-windows", Source::Example.prefix()),
            content: Content::Scene(desc),
        });
    }
    for g in Granularity::ALL {
        let mut app =
            MultiApp::new(pinned_multiapp_config(g)).expect("synthetic glyphs need no font file");
        let (desc, _) = app.scene();
        out.push(GoldenScene {
            name: multiapp_name(g),
            content: Content::Scene(desc),
        });
    }
    out
}

/// The golden scene of corpus manifest entry `rel` in the corpus at
/// `tests_dir`.
pub fn corpus_scene(tests_dir: &Path, rel: &str) -> Result<GoldenScene, corpus::Unsupported> {
    let scene = corpus::load_svg(&tests_dir.join(rel))?;
    Ok(GoldenScene {
        name: format!("{}{rel}", Source::Corpus.prefix()),
        content: Content::Scene(scene::from_corpus(&scene)),
    })
}

/// The corpus manifest's entries, read from the committed manifest.
pub fn corpus_entries() -> std::io::Result<Vec<String>> {
    let text = std::fs::read_to_string(corpus::manifest_path())?;
    Ok(corpus::manifest_entries(&text)
        .into_iter()
        .map(str::to_owned)
        .collect())
}

// ------------------------------------------------------------- rendering

/// Why a golden scene could not be rendered.
#[derive(Clone, Debug, PartialEq)]
pub enum RenderError {
    /// Preparation failed on a scene description's fill.
    Prepare(FillId, spinext_core::Error),
    /// The renderer refused a scene description's fill.
    RasterizeScene(FillId, spinext_core::Error),
    /// The renderer refused a prepared fill, at this index of
    /// [`Content::Prepared`]'s `fills`.
    RasterizePrepared(usize, spinext_core::Error),
    /// The render failed.
    Render(TileSize, spinext_core::Error),
    /// The render changed the target's size.
    TargetResized(TileSize),
}

impl fmt::Display for RenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Prepare(id, e) => write!(f, "preparing {id}: {e}"),
            Self::RasterizeScene(id, e) => write!(f, "rasterizing {id}: {e}"),
            Self::RasterizePrepared(i, e) => write!(f, "rasterizing the fill at index {i}: {e}"),
            Self::Render(t, e) => write!(f, "rendering at {t:?}: {e}"),
            Self::TargetResized(t) => write!(f, "rendering at {t:?} resized the target"),
        }
    }
}

/// The rasters made for one scene, released when dropped.
struct Rasters<'a> {
    r: &'a mut dyn Renderer,
    ids: Vec<RasterId>,
}

impl Drop for Rasters<'_> {
    fn drop(&mut self) {
        for id in self.ids.drain(..) {
            let _ = self.r.release(id);
        }
    }
}

/// Prepares and rasterizes `scene`'s fills and renders it as a whole
/// frame onto a (0, 0, 0, 0) target at tile sizes 4, 8 and 16, in that
/// order. Releases every raster it made, also on error.
///
/// Public, with [`tile_disagreements`] and [`write_image`], for
/// implementation crates debugging a goldens failure.
pub fn render_scene(
    prepare: PrepareFn,
    r: &mut dyn Renderer,
    scene: &GoldenScene,
) -> Result<[(TileSize, Target); 3], RenderError> {
    let mut held = Rasters { r, ids: Vec::new() };
    let mut frame = match &scene.content {
        Content::Prepared { fills, frame } => {
            for (i, fill) in fills.iter().enumerate() {
                let id = held
                    .r
                    .rasterize(fill)
                    .map_err(|e| RenderError::RasterizePrepared(i, e))?;
                held.ids.push(id);
            }
            fixtures::with_rasters(frame, &held.ids)
        }
        Content::Scene(desc) => {
            let mut map: BTreeMap<FillId, RasterId> = BTreeMap::new();
            for (&id, fill) in &desc.fills {
                let prepared = prepare(fill).map_err(|e| RenderError::Prepare(id, e))?;
                let raster = held
                    .r
                    .rasterize(&prepared)
                    .map_err(|e| RenderError::RasterizeScene(id, e))?;
                held.ids.push(raster);
                map.insert(id, raster);
            }
            desc.to_frame(&map)
                .expect("a scene description names only fills it holds")
        }
    };
    frame.damage = vec![Rect::of_surface(frame.size)];
    let mut render = |tile: TileSize| -> Result<(TileSize, Target), RenderError> {
        let mut target = Target::new(frame.size);
        held.r
            .render(&frame, tile, &mut target)
            .map_err(|e| RenderError::Render(tile, e))?;
        if target.size() != frame.size {
            return Err(RenderError::TargetResized(tile));
        }
        Ok((tile, target))
    };
    Ok([
        render(TileSize::T4)?,
        render(TileSize::T8)?,
        render(TileSize::T16)?,
    ])
}

/// Where renders at different tile sizes disagree: the tile size that
/// differs from tile size 4, the number of differing pixels and the
/// first few of them as (x, y, bytes at T4, bytes at the other).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TileDisagreement {
    /// The tile size compared with tile size 4.
    pub tile: TileSize,
    /// The number of pixels that differ.
    pub pixels: usize,
    /// Up to [`SHOWN_PIXELS`] differing pixels, in row-major order.
    pub first: Vec<(u32, u32, [u8; 4], [u8; 4])>,
}

/// The most differing pixels a [`TileDisagreement`] lists, for
/// implementation crates reading one while debugging a goldens failure.
pub const SHOWN_PIXELS: usize = 8;

impl fmt::Display for TileDisagreement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:?} differs from T4 at {} pixels:",
            self.tile, self.pixels
        )?;
        for (x, y, a, b) in &self.first {
            write!(f, " ({x}, {y}) {a:?} vs {b:?};")?;
        }
        Ok(())
    }
}

/// Compares the renders at tile sizes 8 and 16 with the one at tile size
/// 4 and returns every disagreement. With whole-frame damage R45 requires
/// none. For implementation crates debugging a goldens failure, as
/// [`render_scene`] is.
pub fn tile_disagreements(renders: &[(TileSize, Target); 3]) -> Vec<TileDisagreement> {
    let (_, base) = &renders[0];
    let width = base.size().width as usize;
    let mut out = Vec::new();
    for (tile, other) in &renders[1..] {
        let mut d = TileDisagreement {
            tile: *tile,
            pixels: 0,
            first: Vec::new(),
        };
        let pairs = base
            .as_bytes()
            .as_chunks::<4>()
            .0
            .iter()
            .zip(other.as_bytes().as_chunks::<4>().0);
        for (i, (a, b)) in pairs.enumerate() {
            if a != b {
                d.pixels += 1;
                if d.first.len() < SHOWN_PIXELS {
                    let (x, y) = ((i % width) as u32, (i / width) as u32);
                    d.first.push((x, y, *a, *b));
                }
            }
        }
        if d.pixels > 0 {
            out.push(d);
        }
    }
    out
}

/// Writes the rendering `target` of scene `name` as
/// `dir/<image_file_name(name)>`, through [`write_image_png`], creating
/// `dir` if needed. Writes no other file. Returns the path. For
/// implementation crates debugging a goldens failure, as
/// [`render_scene`] is.
pub fn write_image(dir: &Path, name: &str, target: &Target) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let to = dir.join(image_file_name(name));
    if !write_image_png(&to, target)? {
        return Err(std::io::Error::other(format!("{name}: no image written")));
    }
    Ok(to)
}

// ------------------------------------------------------------- the check

/// Compares `r`'s whole-frame rendering of every golden scene, at tile
/// sizes 4, 8 and 16, with the stored goldens. See
/// [`check_goldens_where`].
///
/// Without the corpus, and without
/// [`REQUIRE_CORPUS_VAR`](crate::conformance::REQUIRE_CORPUS_VAR) set, a
/// passing report covers only the builtin scenes ([`builtin_scenes`]):
/// the corpus goldens are left out after a `SKIPPED:` line, and the
/// report does not mark the check skipped. A caller that must know
/// whether the corpus goldens were compared counts the report's cases.
pub fn check_goldens(prepare: PrepareFn, r: &mut dyn Renderer) -> Report {
    check_goldens_where(prepare, r, &|_| true)
}

/// [`check_goldens`] on the golden scenes whose names `select` accepts.
///
/// One case per selected scene. Failures: `R7` when a scene cannot be
/// prepared, rasterized or rendered; `R45` when the renders at tile sizes
/// 8 or 16 differ from the one at 4; `R46` when the scene has no golden,
/// or its size or hash differs from the golden (compared for each tile
/// size that agrees with tile size 4, and once otherwise); and `R46` for
/// each selected golden with no scene, such as a corpus entry no longer
/// in the manifest. With [`SPINEXT_DUMP_DIR`](crate::compare::DUMP_DIR_VAR)
/// set, a scene that fails writes its tile size 4 rendering there with
/// [`write_image`].
///
/// When the corpus is absent its goldens are not compared: the check
/// prints a `SKIPPED:` line, or with
/// [`REQUIRE_CORPUS_VAR`](crate::conformance::REQUIRE_CORPUS_VAR) set
/// records one R47 failure. When the golden list cannot be read or
/// parsed the check records one R46 failure and compares nothing.
pub fn check_goldens_where(
    prepare: PrepareFn,
    r: &mut dyn Renderer,
    select: &dyn Fn(&str) -> bool,
) -> Report {
    let mut rec = Recorder::new(Check::Goldens);
    let goldens: BTreeMap<String, Golden> = match load_list() {
        Ok(list) => list.into_iter().map(|g| (g.name.clone(), g)).collect(),
        Err(e) => {
            rec.case();
            rec.fail("R46", "goldens.txt", "a readable golden list", e);
            return rec.finish();
        }
    };
    let mut seen: BTreeSet<String> = BTreeSet::new();

    for scene in builtin_scenes() {
        if select(&scene.name) {
            check_scene(&mut rec, prepare, r, &scene, &goldens);
            seen.insert(scene.name);
        }
    }

    let tests_dir = corpus::corpus_tests_dir();
    let corpus_selected = goldens
        .keys()
        .any(|n| Source::of(n) == Some(Source::Corpus) && select(n));
    let corpus_present = tests_dir.is_dir();
    if corpus_present {
        match corpus_entries() {
            Ok(entries) => {
                for rel in entries {
                    let name = format!("{}{rel}", Source::Corpus.prefix());
                    if !select(&name) {
                        continue;
                    }
                    match corpus_scene(&tests_dir, &rel) {
                        Ok(scene) => check_scene(&mut rec, prepare, r, &scene, &goldens),
                        Err(e) => {
                            rec.case();
                            rec.fail("R7", &name, "the manifest entry loads", e);
                        }
                    }
                    seen.insert(name);
                }
            }
            Err(e) => {
                rec.case();
                rec.fail("R46", "corpus-manifest.txt", "readable", e);
                return rec.finish();
            }
        }
    } else if corpus_selected {
        // Not marked skipped: the builtin scenes were compared.
        corpus_absent(
            &mut rec,
            "corpus goldens",
            &tests_dir,
            corpus_required(),
            false,
        );
    }

    for name in goldens.keys() {
        if !select(name) || seen.contains(name) {
            continue;
        }
        if Source::of(name) == Some(Source::Corpus) && !corpus_present {
            continue;
        }
        rec.fail(
            "R46",
            name,
            "a golden scene of this name",
            "none; the golden list names a scene that no longer exists",
        );
    }
    rec.finish()
}

/// One case of [`check_goldens_where`].
fn check_scene(
    rec: &mut Recorder,
    prepare: PrepareFn,
    r: &mut dyn Renderer,
    scene: &GoldenScene,
    goldens: &BTreeMap<String, Golden>,
) {
    rec.case();
    let name = &scene.name;
    let renders = match render_scene(prepare, r, scene) {
        Ok(renders) => renders,
        Err(e) => {
            rec.fail("R7", name, "the scene renders", e);
            return;
        }
    };
    let disagreements = tile_disagreements(&renders);
    let mut failed = !disagreements.is_empty();
    for d in &disagreements {
        rec.fail(
            "R45",
            name,
            "identical bytes at tile sizes 4, 8 and 16 (whole-frame damage)",
            d,
        );
    }
    match goldens.get(name) {
        None => {
            failed = true;
            rec.fail(
                "R46",
                name,
                "a golden for this scene",
                "none in goldens.txt",
            );
        }
        Some(golden) => {
            // Each tile size that agrees with T4 gives the same answer, so
            // compare T4 once, and each disagreeing tile size on its own.
            let tiles = std::iter::once(TileSize::T4).chain(disagreements.iter().map(|d| d.tile));
            for tile in tiles {
                let (_, target) = renders
                    .iter()
                    .find(|(t, _)| *t == tile)
                    .expect("three tile sizes");
                let actual = Golden {
                    name: name.clone(),
                    size: target.size(),
                    hash: fnv1a64(target.as_bytes()),
                };
                if actual != *golden {
                    failed = true;
                    rec.fail(
                        "R46",
                        format!("{name} at {tile:?}"),
                        format!("golden {golden}"),
                        actual,
                    );
                }
            }
        }
    }
    if failed && let Some(dir) = std::env::var_os(crate::compare::DUMP_DIR_VAR) {
        let _ = write_image(Path::new(&dir), name, &renders[0].1);
    }
}

// ---------------------------------------------------------- regeneration

/// What [`regenerate`] wrote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Regenerated {
    /// The number of goldens per source.
    pub per_source: BTreeMap<Source, usize>,
    /// The files written.
    pub files: Vec<PathBuf>,
}

/// Renders every golden scene with `r` and rewrites `goldens/goldens.txt`
/// and `goldens/images/`. Needs the corpus. Every scene's renders at tile
/// sizes 4, 8 and 16 must be byte-identical; otherwise nothing is written
/// and the error names each scene and its differing pixels. The image
/// directory is emptied of other `.png` files first, so a run writes the
/// same files whatever was there before.
///
/// This does not check [`REGENERATE_VAR`]; its callers must.
pub fn regenerate(prepare: PrepareFn, r: &mut dyn Renderer) -> Result<Regenerated, String> {
    let tests_dir = corpus::corpus_tests_dir();
    if !tests_dir.is_dir() {
        return Err(format!(
            "resvg corpus absent at {}; {}",
            tests_dir.display(),
            corpus::FETCH_HINT
        ));
    }
    let entries = corpus_entries().map_err(|e| format!("corpus-manifest.txt: {e}"))?;
    let imaged: BTreeSet<&str> = IMAGED.into_iter().collect();

    let mut goldens = Vec::new();
    let mut images: Vec<(String, Target)> = Vec::new();
    let mut problems = Vec::new();
    let mut per_source: BTreeMap<Source, usize> = BTreeMap::new();
    let mut record = |scene: GoldenScene, problems: &mut Vec<String>| {
        if scene.name.contains(char::is_whitespace) {
            problems.push(format!("{}: whitespace in the name", scene.name));
            return;
        }
        match render_scene(prepare, r, &scene) {
            Err(e) => problems.push(format!("{}: {e}", scene.name)),
            Ok(renders) => {
                let disagreements = tile_disagreements(&renders);
                if !disagreements.is_empty() {
                    for d in disagreements {
                        problems.push(format!("{}: {d}", scene.name));
                    }
                    return;
                }
                let [(_, target), ..] = renders;
                goldens.push(Golden {
                    name: scene.name.clone(),
                    size: target.size(),
                    hash: fnv1a64(target.as_bytes()),
                });
                if let Some(source) = Source::of(&scene.name) {
                    *per_source.entry(source).or_default() += 1;
                }
                if imaged.contains(scene.name.as_str()) {
                    images.push((scene.name, target));
                }
            }
        }
    };
    for scene in builtin_scenes() {
        record(scene, &mut problems);
    }
    for rel in &entries {
        match corpus_scene(&tests_dir, rel) {
            Ok(scene) => record(scene, &mut problems),
            Err(e) => problems.push(format!("corpus/{rel}: {e}")),
        }
    }
    let imaged_found: BTreeSet<&str> = images.iter().map(|(n, _)| n.as_str()).collect();
    for name in &imaged {
        if !imaged_found.contains(name) {
            problems.push(format!("{name}: in IMAGED but not a golden scene"));
        }
    }
    if !problems.is_empty() {
        return Err(format!(
            "nothing written; {} problems:\n{}",
            problems.len(),
            problems.join("\n")
        ));
    }

    let write_err = |path: &Path, e: std::io::Error| format!("writing {}: {e}", path.display());
    let mut files = Vec::new();
    let dir = goldens_dir();
    std::fs::create_dir_all(&dir).map_err(|e| write_err(&dir, e))?;
    // The list is written, the old images removed and the new ones
    // written in turn, so an I/O error part way leaves the list and the
    // images inconsistent; `imaged_scenes_have_goldens_and_images()` then
    // fails until a rerun succeeds, and git restores the committed files.
    let list = list_path();
    std::fs::write(&list, format_list(&goldens)).map_err(|e| write_err(&list, e))?;
    files.push(list);

    let images_dir = images_dir();
    std::fs::create_dir_all(&images_dir).map_err(|e| write_err(&images_dir, e))?;
    let old = std::fs::read_dir(&images_dir).map_err(|e| write_err(&images_dir, e))?;
    for entry in old {
        let path = entry.map_err(|e| write_err(&images_dir, e))?.path();
        if path.extension().is_some_and(|x| x == "png") {
            std::fs::remove_file(&path).map_err(|e| write_err(&path, e))?;
        }
    }
    for (name, target) in &images {
        let path = write_image(&images_dir, name, target).map_err(|e| write_err(&images_dir, e))?;
        files.push(path);
    }
    Ok(Regenerated { per_source, files })
}
