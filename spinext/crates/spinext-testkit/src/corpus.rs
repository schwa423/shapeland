// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! resvg's SVG test suite as a correctness corpus.
//!
//! [`load_svg`] turns an SVG into a [`CorpusScene`]: plain data (groups
//! with opacities, solid fills with fill rules) that any renderer can
//! draw, or an [`Unsupported`] naming the first feature outside Spinext's
//! scope. [`render_reference`] renders the same file with resvg for
//! comparison. [`manifest_text`] lists the corpus tests that load.
//!
//! The corpus itself is fetched by `spinext/scripts/fetch-corpus.sh` into
//! the gitignored `spinext/corpus/resvg`; see [`corpus_tests_dir`].
//!
//! A `clip-path` in a corpus file maps to a group clip (R13, R48) where
//! the mapping is exact ([`ClipPaths::Map`]), in every directory of the
//! corpus; where it is not exact the file is
//! [`Unsupported::ClipPathNotExact`].
//!
//! A stroked entry is a source of fill outlines for the renderer: the
//! converter is fixed where it produces a wrong shape, not extended to
//! match resvg's or SVG's stroking rules, and an entry that fails for
//! such a reason is a candidate for an exception in
//! `corpus-exceptions.txt`.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

use kurbo::{
    Affine, BezPath, Cap, Circle, Join, ParamCurve, ParamCurveDeriv, ParamCurveNearest, PathEl,
    PathSeg, Point, Shape, Stroke, StrokeOpts, Vec2,
};
use usvg::tiny_skia_path::PathSegment;

pub use spinext_core::FillRule;

/// Largest distance, in surface pixels, between a curve and the stroke
/// outline that [`kurbo::stroke`] may produce for it.
pub const STROKE_TOLERANCE_PX: f64 = 0.01;

/// A scene loaded from an SVG, independent of any renderer.
///
/// Coordinates are surface pixels with y pointing down; one SVG user unit
/// at the root is one pixel.
#[derive(Clone, Debug)]
pub struct CorpusScene {
    /// Surface width in pixels.
    pub width: u32,
    /// Surface height in pixels.
    pub height: u32,
    /// The outermost group. Its opacity is 1.
    pub root: SvgGroup,
}

impl CorpusScene {
    /// Number of fills anywhere in the scene.
    pub fn fill_count(&self) -> usize {
        self.root.fill_count()
    }
}

/// A group of items composited together, then onto its parent with
/// [`SvgGroup::opacity`], shown only where its clips cover.
#[derive(Clone, Debug, Default)]
pub struct SvgGroup {
    /// Opacity in [0, 1] applied to the group as a whole.
    pub opacity: f32,
    /// The group's clips, outermost first: its own `clip-path`, then the
    /// `clip-path` of that `clipPath` element, and so on. Empty without a
    /// `clip-path`. Each multiplies the group's coverage.
    pub clips: Vec<SvgClip>,
    /// Contents in paint order, back to front.
    pub children: Vec<Item>,
}

/// One clip of an [`SvgGroup`]: the content of a `clipPath` element as
/// one outline with one fill rule, whose coverage at every pixel is that
/// of the union of the element's shapes.
#[derive(Clone, Debug)]
pub struct SvgClip {
    /// The outline in surface pixels, with the `clipPath`'s transforms
    /// and the clipped group's applied.
    pub path: BezPath,
    /// The `clip-rule`.
    pub rule: FillRule,
}

impl SvgGroup {
    fn fill_count(&self) -> usize {
        self.children
            .iter()
            .map(|item| match item {
                Item::Group(group) => group.fill_count(),
                Item::Fill(_) => 1,
            })
            .sum()
    }
}

/// One entry in a [`SvgGroup`].
#[derive(Clone, Debug)]
pub enum Item {
    /// A nested group.
    Group(SvgGroup),
    /// A filled path.
    Fill(SvgFill),
}

/// A path filled with a solid colour.
#[derive(Clone, Debug)]
pub struct SvgFill {
    /// The outline in surface pixels.
    pub path: BezPath,
    /// Which regions of the outline are filled.
    pub rule: FillRule,
    /// Straight-alpha RGBA8 colour.
    pub color: [u8; 4],
    /// Opacity in [0, 1], multiplied with the colour's alpha.
    pub opacity: f32,
}

/// Why an SVG cannot be loaded as a [`CorpusScene`]: the first feature
/// found that the scene type cannot express.
#[derive(Clone, Debug, PartialEq)]
pub enum Unsupported {
    /// The file could not be read, or usvg rejected it.
    Unreadable(String),
    /// A linear or radial gradient paint.
    Gradient,
    /// A pattern paint.
    Pattern,
    /// An `image` element.
    Image,
    /// A `text` element.
    Text,
    /// A mask on a group.
    Mask,
    /// A clip path on a group, loaded with [`ClipPaths::Refuse`] (as
    /// [`load_svg_str`] does).
    ClipPath,
    /// A clip path that does not map exactly to group clips
    /// ([`ClipPaths::Map`]); holds what is not exact.
    ClipPathNotExact(String),
    /// A filter on a group.
    Filter,
    /// A blend mode other than normal; holds the mode's name.
    BlendMode(String),
    /// `isolation: isolate` on a group.
    Isolation,
    /// A `shape-rendering` value that turns off anti-aliasing.
    ShapeRendering,
    /// The `miter-clip` stroke line join.
    MiterClipJoin,
}

impl Unsupported {
    /// A short stable name for the reason, used in the manifest's counts.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Unreadable(_) => "unreadable",
            Self::Gradient => "gradient",
            Self::Pattern => "pattern",
            Self::Image => "image",
            Self::Text => "text",
            Self::Mask => "mask",
            Self::ClipPath => "clip-path",
            Self::ClipPathNotExact(_) => "clip-path-not-exact",
            Self::Filter => "filter",
            Self::BlendMode(_) => "blend-mode",
            Self::Isolation => "isolation",
            Self::ShapeRendering => "shape-rendering",
            Self::MiterClipJoin => "miter-clip-join",
        }
    }
}

impl fmt::Display for Unsupported {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable(why) => write!(f, "unreadable: {why}"),
            Self::BlendMode(mode) => write!(f, "blend-mode: {mode}"),
            Self::ClipPathNotExact(why) => write!(f, "clip-path-not-exact: {why}"),
            other => f.write_str(other.kind()),
        }
    }
}

impl std::error::Error for Unsupported {}

/// What the loader does with a `clip-path` on a group.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ClipPaths {
    /// Every `clip-path` is [`Unsupported::ClipPath`].
    #[default]
    Refuse,
    /// A `clip-path` becomes the group's [`SvgGroup::clips`] where that is
    /// exact: the `clipPath`'s visible shapes, after usvg's resolution
    /// (units, transforms, `use`), with its transforms and the group's
    /// applied, are one path, or several with one `clip-rule` whose
    /// conservative pixel boxes are pairwise disjoint, so that one raster
    /// of them all has at every pixel the coverage of the one shape there.
    /// A `clip-path` on the `clipPath` element adds a clip after it. A
    /// `clip-path` on a shape inside a `clipPath`, shapes that may share a
    /// pixel, or shapes with different `clip-rule`s are
    /// [`Unsupported::ClipPathNotExact`].
    Map,
}

/// Loads the SVG file at `path`, its `clip-path`s mapped
/// ([`ClipPaths::Map`]), wherever the file is in the corpus. Relative
/// references in it resolve against its directory.
pub fn load_svg(path: &Path) -> Result<CorpusScene, Unsupported> {
    let text = read_svg(path)?;
    load_svg_str_with(&text, path.parent(), ClipPaths::Map)
}

/// Loads an SVG document from a string, refusing every `clip-path`.
/// Relative references in it resolve against `resources_dir`, if given.
pub fn load_svg_str(text: &str, resources_dir: Option<&Path>) -> Result<CorpusScene, Unsupported> {
    load_svg_str_with(text, resources_dir, ClipPaths::Refuse)
}

/// [`load_svg_str`] with `clip_paths` deciding what a `clip-path` does.
/// Strokes are outlined to [`STROKE_TOLERANCE_PX`]
/// ([`load_svg_str_with_tolerance`]).
pub fn load_svg_str_with(
    text: &str,
    resources_dir: Option<&Path>,
    clip_paths: ClipPaths,
) -> Result<CorpusScene, Unsupported> {
    load_svg_str_with_tolerance(text, resources_dir, clip_paths, STROKE_TOLERANCE_PX)
}

/// [`load_svg_str_with`] with the stroke outlines' tolerance as a
/// parameter: the largest distance, in surface pixels (root user units),
/// between a curve and the outline [`kurbo::stroke`] makes for it. The
/// corpus passes [`STROKE_TOLERANCE_PX`]; the timing harness's demo
/// (design/013) passes finer ones for zoomed views. A tolerance that is
/// not finite and positive is [`Unsupported::Unreadable`].
pub fn load_svg_str_with_tolerance(
    text: &str,
    resources_dir: Option<&Path>,
    clip_paths: ClipPaths,
    stroke_tolerance_px: f64,
) -> Result<CorpusScene, Unsupported> {
    if !(stroke_tolerance_px.is_finite() && stroke_tolerance_px > 0.0) {
        return Err(Unsupported::Unreadable(format!(
            "stroke tolerance {stroke_tolerance_px} is not finite and positive"
        )));
    }
    let tree = parse(text, resources_dir)?;
    let size = tree.size().to_int_size();
    let options = Convert {
        clip_paths,
        stroke_tolerance_px,
    };
    let root = convert_group(tree.root(), Affine::IDENTITY, options)?;
    // usvg drops `text` elements when built without its text feature, so
    // they are found in the XML instead, after everything else.
    if has_text_element(text)? {
        return Err(Unsupported::Text);
    }
    Ok(CorpusScene {
        width: size.width(),
        height: size.height(),
        root,
    })
}

/// A premultiplied RGBA8 image, rows top to bottom, 4 bytes per pixel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PremulImage {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// `width * height * 4` bytes.
    pub data: Vec<u8>,
}

impl PremulImage {
    /// Whether every byte is zero (fully transparent everywhere).
    pub fn is_blank(&self) -> bool {
        self.data.iter().all(|&b| b == 0)
    }
}

/// Renders the SVG file at `path` with resvg at the size [`load_svg`]
/// gives it, onto a transparent surface.
pub fn render_reference(path: &Path) -> Result<PremulImage, Unsupported> {
    let text = read_svg(path)?;
    render_reference_str(&text, path.parent())
}

/// Like [`render_reference`], for an SVG document in a string.
pub fn render_reference_str(
    text: &str,
    resources_dir: Option<&Path>,
) -> Result<PremulImage, Unsupported> {
    let tree = parse(text, resources_dir)?;
    let size = tree.size().to_int_size();
    let mut pixmap = resvg::tiny_skia::Pixmap::new(size.width(), size.height())
        .ok_or_else(|| Unsupported::Unreadable("surface too large".to_owned()))?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut pixmap.as_mut(),
    );
    Ok(PremulImage {
        width: size.width(),
        height: size.height(),
        data: pixmap.take(),
    })
}

fn read_svg(path: &Path) -> Result<String, Unsupported> {
    std::fs::read_to_string(path)
        .map_err(|e| Unsupported::Unreadable(format!("{}: {e}", path.display())))
}

fn parse(text: &str, resources_dir: Option<&Path>) -> Result<usvg::Tree, Unsupported> {
    let options = usvg::Options {
        resources_dir: resources_dir.map(Path::to_path_buf),
        ..usvg::Options::default()
    };
    usvg::Tree::from_str(text, &options, &usvg::Resolvers::default())
        .map_err(|e| Unsupported::Unreadable(e.to_string()))
}

fn has_text_element(text: &str) -> Result<bool, Unsupported> {
    let options = usvg::roxmltree::ParsingOptions {
        allow_dtd: true,
        ..Default::default()
    };
    let doc = usvg::roxmltree::Document::parse_with_options(text, options)
        .map_err(|e| Unsupported::Unreadable(e.to_string()))?;
    Ok(doc.descendants().any(|node| {
        node.is_element()
            && node.tag_name().name() == "text"
            && node.tag_name().namespace() == Some("http://www.w3.org/2000/svg")
    }))
}

/// What the conversion is asked to do, passed down the tree.
#[derive(Clone, Copy, Debug)]
struct Convert {
    clip_paths: ClipPaths,
    /// Stroke outlines' tolerance in surface pixels.
    stroke_tolerance_px: f64,
}

/// Converts `group`, whose parent maps to the surface by `parent`.
///
/// Transforms are composed down the tree, as resvg does when it renders,
/// rather than read from `Path::abs_transform()`: usvg leaves that at the
/// identity on paths it synthesizes, such as the root background.
fn convert_group(
    group: &usvg::Group,
    parent: Affine,
    options: Convert,
) -> Result<SvgGroup, Unsupported> {
    let clip_paths = options.clip_paths;
    let transform = parent * to_affine(group.transform());
    // A refused `clip-path` is reported before the features below, which
    // keeps the manifest's reasons for files outside `masking/clipPath/`
    // as they are. A mapped one is converted after them, so that a group
    // with a feature the spec cannot express is reported for that
    // feature, not for a clip that may be exact.
    if group.clip_path().is_some() && clip_paths == ClipPaths::Refuse {
        return Err(Unsupported::ClipPath);
    }
    if group.mask().is_some() {
        return Err(Unsupported::Mask);
    }
    if !group.filters().is_empty() {
        return Err(Unsupported::Filter);
    }
    if group.blend_mode() != usvg::BlendMode::Normal {
        return Err(Unsupported::BlendMode(format!("{:?}", group.blend_mode())));
    }
    if group.isolate() {
        return Err(Unsupported::Isolation);
    }
    let clips = match group.clip_path() {
        None => Vec::new(),
        Some(clip) => convert_clip_path(clip, transform)?,
    };
    let mut children = Vec::new();
    for node in group.children() {
        match node {
            usvg::Node::Group(child) => {
                children.push(Item::Group(convert_group(child, transform, options)?));
            }
            usvg::Node::Path(path) => {
                convert_path(path, transform, options.stroke_tolerance_px, &mut children)?
            }
            usvg::Node::Image(_) => return Err(Unsupported::Image),
            usvg::Node::Text(_) => return Err(Unsupported::Text),
        }
    }
    Ok(SvgGroup {
        opacity: group.opacity().get(),
        clips,
        children,
    })
}

/// The deepest chain of `clipPath` elements, each clipped by the next,
/// that [`convert_clip_path`] follows; a longer one is
/// [`Unsupported::ClipPathNotExact`]. Each clip becomes a nested group,
/// and R7 allows a depth of 32: the gap leaves room for the SVG's own
/// group nesting. The limit is per group, so a file whose groups and
/// clips together still nest deeper than 32 loads, and then fails R7 in
/// frame validation and in the test kit's corpus test
/// `manifest_entries_are_within_r7` instead of being reported out of
/// scope.
const MAX_CLIP_CHAIN: usize = 8;

/// The clips of a group clipped by `clip`, whose content maps to the
/// surface by `transform`: `clip` itself, then those of the `clip-path` on
/// its `clipPath` element, which resvg applies in the same user space.
fn convert_clip_path(
    clip: &usvg::ClipPath,
    transform: Affine,
) -> Result<Vec<SvgClip>, Unsupported> {
    let mut out = Vec::new();
    let mut next = Some(clip);
    while let Some(clip) = next {
        if out.len() == MAX_CLIP_CHAIN {
            return Err(Unsupported::ClipPathNotExact(format!(
                "a chain of more than {MAX_CLIP_CHAIN} clipPath elements"
            )));
        }
        out.push(clip_shape(
            clip.root(),
            transform * to_affine(clip.transform()),
        )?);
        next = clip.clip_path();
    }
    Ok(out)
}

/// The content of a `clipPath` as one [`SvgClip`]; see [`ClipPaths::Map`].
fn clip_shape(root: &usvg::Group, transform: Affine) -> Result<SvgClip, Unsupported> {
    let mut shapes: Vec<(BezPath, FillRule)> = Vec::new();
    collect_clip_shapes(root, transform, &mut shapes)?;
    let Some(rule) = shapes.first().map(|s| s.1) else {
        // No visible shape: the clip covers no pixel.
        return Ok(SvgClip {
            path: BezPath::new(),
            rule: FillRule::NonZero,
        });
    };
    if shapes.iter().any(|s| s.1 != rule) {
        return Err(Unsupported::ClipPathNotExact(
            "clipPath shapes with different clip-rules".to_owned(),
        ));
    }
    let boxes: Vec<[i64; 4]> = shapes.iter().map(|s| pixel_box(&s.0)).collect();
    for (i, a) in boxes.iter().enumerate() {
        for b in &boxes[i + 1..] {
            let apart = a[2] <= b[0] || b[2] <= a[0] || a[3] <= b[1] || b[3] <= a[1];
            if !apart {
                return Err(Unsupported::ClipPathNotExact(
                    "clipPath shapes that may share a pixel".to_owned(),
                ));
            }
        }
    }
    let mut path = BezPath::new();
    for (shape, _) in shapes {
        path.extend(shape);
    }
    Ok(SvgClip { path, rule })
}

/// Appends the visible shapes of a `clipPath`'s content `group`, which
/// maps to the surface by `transform`, each in surface pixels with its
/// `clip-rule`.
fn collect_clip_shapes(
    group: &usvg::Group,
    transform: Affine,
    out: &mut Vec<(BezPath, FillRule)>,
) -> Result<(), Unsupported> {
    for node in group.children() {
        match node {
            usvg::Node::Group(child) => {
                if child.clip_path().is_some() {
                    return Err(Unsupported::ClipPathNotExact(
                        "a clip-path on a shape inside a clipPath".to_owned(),
                    ));
                }
                collect_clip_shapes(child, transform * to_affine(child.transform()), out)?;
            }
            usvg::Node::Path(path) => {
                if !path.is_visible() {
                    continue;
                }
                if !path.rendering_mode().use_shape_antialiasing() {
                    return Err(Unsupported::ShapeRendering);
                }
                // usvg gives every shape in a clipPath a fill: black, with
                // the shape's clip-rule.
                let Some(fill) = path.fill() else {
                    continue;
                };
                let rule = match fill.rule() {
                    usvg::FillRule::NonZero => FillRule::NonZero,
                    usvg::FillRule::EvenOdd => FillRule::EvenOdd,
                };
                out.push((transform * to_bezpath(path.data()), rule));
            }
            usvg::Node::Image(_) => return Err(Unsupported::Image),
            usvg::Node::Text(_) => return Err(Unsupported::Text),
        }
    }
    Ok(())
}

/// A box of whole pixels outside which `path` has no coverage: the box
/// around its control points, grown by one pixel on every side, as
/// [`crate::scene::fill_bounds`] gives for a fill of it. Two shapes whose
/// boxes are disjoint have no pixel where both have a nonzero accumulated
/// value (R31, P3), so a raster of both has, at every pixel, the coverage
/// of the one shape that reaches it.
fn pixel_box(path: &BezPath) -> [i64; 4] {
    let r = path.control_box();
    [
        r.x0.floor() as i64 - 1,
        r.y0.floor() as i64 - 1,
        r.x1.ceil() as i64 + 1,
        r.y1.ceil() as i64 + 1,
    ]
}

/// Converts `path`, which maps to the surface by `transform`, its strokes
/// outlined to `stroke_tolerance_px`.
fn convert_path(
    path: &usvg::Path,
    transform: Affine,
    stroke_tolerance_px: f64,
    out: &mut Vec<Item>,
) -> Result<(), Unsupported> {
    if !path.is_visible() {
        return Ok(());
    }
    if !path.rendering_mode().use_shape_antialiasing() {
        return Err(Unsupported::ShapeRendering);
    }
    let local = to_bezpath(path.data());
    let fill = path
        .fill()
        .map(|f| fill_item(f, &local, transform))
        .transpose()?;
    let stroke = path
        .stroke()
        .map(|s| stroke_item(s, &local, transform, stroke_tolerance_px))
        .transpose()?;
    let ordered = match path.paint_order() {
        usvg::PaintOrder::FillAndStroke => [fill, stroke],
        usvg::PaintOrder::StrokeAndFill => [stroke, fill],
    };
    out.extend(ordered.into_iter().flatten().map(Item::Fill));
    Ok(())
}

fn fill_item(
    fill: &usvg::Fill,
    local: &BezPath,
    transform: Affine,
) -> Result<SvgFill, Unsupported> {
    Ok(SvgFill {
        path: transform * local.clone(),
        rule: match fill.rule() {
            usvg::FillRule::NonZero => FillRule::NonZero,
            usvg::FillRule::EvenOdd => FillRule::EvenOdd,
        },
        color: solid_color(fill.paint())?,
        opacity: fill.opacity().get(),
    })
}

fn stroke_item(
    stroke: &usvg::Stroke,
    local: &BezPath,
    transform: Affine,
    stroke_tolerance_px: f64,
) -> Result<SvgFill, Unsupported> {
    let color = solid_color(stroke.paint())?;
    let join = match stroke.linejoin() {
        usvg::LineJoin::Miter => Join::Miter,
        usvg::LineJoin::MiterClip => return Err(Unsupported::MiterClipJoin),
        usvg::LineJoin::Round => Join::Round,
        usvg::LineJoin::Bevel => Join::Bevel,
    };
    let cap = match stroke.linecap() {
        usvg::LineCap::Butt => Cap::Butt,
        usvg::LineCap::Round => Cap::Round,
        usvg::LineCap::Square => Cap::Square,
    };
    let width = f64::from(stroke.width().get());
    let style = Stroke::new(width)
        .with_join(join)
        .with_caps(cap)
        .with_miter_limit(f64::from(stroke.miterlimit().get()));
    // Dashing is done here, not by `kurbo::stroke()`, so that zero-length
    // dashes can be found: kurbo's stroker draws nothing for them.
    let dashed: Option<BezPath> = stroke.dasharray().map(|dashes| {
        let dashes: Vec<f64> = dashes.iter().map(|&d| f64::from(d)).collect();
        kurbo::dash(local.iter(), f64::from(stroke.dashoffset()), &dashes).collect()
    });
    let (to_stroke, dots) = split_zero_length(dashed.as_ref().unwrap_or(local));
    // The outline is computed in the path's own coordinates, where the
    // stroke width is defined, then mapped to the surface; the tolerance
    // is scaled so that it is `stroke_tolerance_px` after the mapping.
    let scale = max_scale(transform);
    let outline = if scale > 0.0 {
        let tolerance = stroke_tolerance_px / scale;
        let mut outline =
            kurbo::stroke(to_stroke.iter(), &style, &StrokeOpts::default(), tolerance);
        for centre in dots {
            // SVG 2 aligns the square of a zero-length subpath with the x
            // axis, and that of a zero-length dash with the path there.
            let direction = match &dashed {
                Some(_) => path_direction_at(local, centre),
                None => Vec2::new(1.0, 0.0),
            };
            push_cap_dot(&mut outline, cap, centre, direction, width / 2.0, tolerance);
        }
        transform * outline
    } else {
        BezPath::new()
    };
    Ok(SvgFill {
        path: outline,
        rule: FillRule::NonZero,
        color,
        opacity: stroke.opacity().get(),
    })
}

/// Largest distance, in user units, between the points of a subpath for
/// it to count as zero-length. kurbo's dasher can end a zero-length dash
/// one ulp away from where it starts (at 120.00000000000001 for a dash at
/// 120), so exact equality misses some. 1e-9 is many ulps at any
/// coordinate the corpus uses and far below anything visible.
const ZERO_LENGTH_EPS: f64 = 1e-9;

/// Whether `p` is within [`ZERO_LENGTH_EPS`] of `origin`: the test for
/// each point of a zero-length subpath or segment.
fn at_zero_length(p: Point, origin: Point) -> bool {
    (p - origin).hypot() <= ZERO_LENGTH_EPS
}

/// Splits `path` into the subpaths of positive length and the points at
/// which a subpath has zero length (all of its points, control points
/// included, within [`ZERO_LENGTH_EPS`] of its first). A lone move-to
/// counts as having positive length; the stroker draws nothing for it.
///
/// A move-to followed directly by a close counts as a lone move-to, so
/// it gets no cap. SVG 2 and tiny-skia cap it as a zero-length line;
/// this is a known limit, under the module's policy for stroked entries.
fn split_zero_length(path: &BezPath) -> (BezPath, Vec<Point>) {
    let mut kept = BezPath::new();
    let mut dots = Vec::new();
    let mut flush = |subpath: &mut Vec<PathEl>| {
        let mut ends = subpath.iter().filter_map(|el| el.end_point());
        if let Some(first) = ends.next() {
            let has_segment = ends.next().is_some();
            let mut points = subpath.iter().flat_map(|&el| match el {
                PathEl::MoveTo(p) | PathEl::LineTo(p) => vec![p],
                PathEl::QuadTo(p1, p2) => vec![p1, p2],
                PathEl::CurveTo(p1, p2, p3) => vec![p1, p2, p3],
                PathEl::ClosePath => Vec::new(),
            });
            if has_segment && points.all(|p| at_zero_length(p, first)) {
                dots.push(first);
            } else {
                subpath.iter().for_each(|&el| kept.push(el));
            }
        }
        subpath.clear();
    };
    let mut subpath = Vec::new();
    for &el in path.elements() {
        if matches!(el, PathEl::MoveTo(_)) {
            flush(&mut subpath);
        }
        subpath.push(el);
    }
    flush(&mut subpath);
    (kept, dots)
}

/// The direction in which `path` leaves `point`, for a point on it: the
/// tangent of the first segment of positive length that starts there or
/// passes through it, else of the first that ends there. Where a path
/// crosses itself the first segment in path order is taken. The x axis if
/// no segment of positive length meets `point`.
fn path_direction_at(path: &BezPath, point: Point) -> Vec2 {
    // Dash ends lie on the curve to about the accuracy of kurbo's
    // arc-length inversion; this is far looser than that and far tighter
    // than a pixel.
    const ON_PATH: f64 = 1e-6;
    let mut ending_here = None;
    for seg in path.segments() {
        let degenerate = std::iter::once(seg.end())
            .chain(control_points(seg))
            .all(|p| at_zero_length(p, seg.start()));
        if degenerate {
            continue;
        }
        // The accuracy asked of the nearest-point search: far below
        // `ON_PATH`, so the search's error cannot decide the test below.
        let nearest = seg.nearest(point, 1e-9);
        if nearest.distance_sq.sqrt() > ON_PATH {
            continue;
        }
        if (seg.end() - point).hypot() > ON_PATH {
            return tangent(seg, nearest.t);
        }
        ending_here.get_or_insert(seg);
    }
    ending_here.map_or(Vec2::new(1.0, 0.0), |seg| tangent(seg, 1.0))
}

fn control_points(seg: PathSeg) -> Vec<Point> {
    match seg {
        PathSeg::Line(_) => Vec::new(),
        PathSeg::Quad(q) => vec![q.p1],
        PathSeg::Cubic(c) => vec![c.p1, c.p2],
    }
}

/// The direction of `seg` at `t`, for a segment of positive length. Where
/// the derivative vanishes (a control point on an end point) it is the
/// direction just inside the segment.
fn tangent(seg: PathSeg, t: f64) -> Vec2 {
    let derivative = |t: f64| match seg {
        PathSeg::Line(l) => l.p1 - l.p0,
        PathSeg::Quad(q) => q.deriv().eval(t).to_vec2(),
        PathSeg::Cubic(c) => c.deriv().eval(t).to_vec2(),
    };
    let d = derivative(t);
    if d.hypot() > ZERO_LENGTH_EPS {
        return d;
    }
    // A step of a thousandth of the parameter range: far enough in for
    // the derivative to grow past `ZERO_LENGTH_EPS` when only a control
    // point coincides with the end, near enough that it is still the
    // direction at the end.
    let inside = derivative(if t < 0.5 { t + 1e-3 } else { t - 1e-3 });
    if inside.hypot() > ZERO_LENGTH_EPS {
        inside
    } else {
        seg.end() - seg.start()
    }
}

/// Appends the cap of a zero-length subpath or dash at `centre`: a circle
/// of `radius` for round caps, a square of side `2 * radius` with one pair
/// of sides along `direction` for square caps, nothing for butt caps.
/// The dot winds the same way as kurbo's stroke outlines, so that where it
/// overlaps one under the nonzero rule it adds to it.
fn push_cap_dot(
    outline: &mut BezPath,
    cap: Cap,
    centre: Point,
    direction: Vec2,
    radius: f64,
    tolerance: f64,
) {
    let dot = match cap {
        Cap::Butt => return,
        // A tenth of the stroke tolerance. At the full tolerance kurbo
        // draws a 10 px dot as four cubics whose radius errs by up to
        // about 2e-4 of it; the corpus's dot edges sit so near the
        // comparison's limit against resvg (research/
        // spinext-corpus-failures.md, group D) that this tips them over:
        // `painting/stroke-dasharray/0-n-with-round-caps.svg` depends on
        // it, with 80 bad pixels of the 80 allowed here and 200 at the
        // full tolerance.
        Cap::Round => Circle::new(centre, radius).to_path(tolerance / 10.0),
        Cap::Square => {
            // `direction` is zero only for a curve that ends where it
            // starts and whose derivative vanishes both at the dot and a
            // step inside (`tangent()`). The square's points are then NaN,
            // which preparation rejects, so such an entry fails loudly
            // rather than rendering a wrong square.
            let u = direction.normalize() * radius;
            let n = u.turn_90();
            let mut square = BezPath::new();
            square.move_to(centre - u - n);
            square.line_to(centre + u - n);
            square.line_to(centre + u + n);
            square.line_to(centre - u + n);
            square.close_path();
            square
        }
    };
    let dot = if (dot.area() > 0.0) == STROKE_WINDS_POSITIVE {
        dot
    } else {
        dot.reverse_subpaths()
    };
    outline.extend(dot);
}

/// Whether kurbo's stroke outlines have positive signed area
/// ([`Shape::area`]). Rotation and translation keep a winding direction,
/// so this holds for every stroke; a unit test checks it.
const STROKE_WINDS_POSITIVE: bool = true;

fn solid_color(paint: &usvg::Paint) -> Result<[u8; 4], Unsupported> {
    match paint {
        usvg::Paint::Color(c) => Ok([c.red, c.green, c.blue, 255]),
        usvg::Paint::LinearGradient(_) | usvg::Paint::RadialGradient(_) => {
            Err(Unsupported::Gradient)
        }
        usvg::Paint::Pattern(_) => Err(Unsupported::Pattern),
    }
}

fn to_affine(t: usvg::Transform) -> Affine {
    Affine::new([t.sx, t.ky, t.kx, t.sy, t.tx, t.ty].map(f64::from))
}

/// The largest factor by which `transform` stretches any vector: its
/// largest singular value.
fn max_scale(transform: Affine) -> f64 {
    let [a, b, c, d, _, _] = transform.as_coeffs();
    let sum_sq = a * a + b * b + c * c + d * d;
    let det = a * d - b * c;
    let disc = (sum_sq * sum_sq - 4.0 * det * det).max(0.0).sqrt();
    ((sum_sq + disc) / 2.0).sqrt()
}

fn to_bezpath(path: &usvg::tiny_skia_path::Path) -> BezPath {
    let pt = |p: usvg::tiny_skia_path::Point| kurbo::Point::new(f64::from(p.x), f64::from(p.y));
    let mut out = BezPath::new();
    for segment in path.segments() {
        match segment {
            PathSegment::MoveTo(p) => out.move_to(pt(p)),
            PathSegment::LineTo(p) => out.line_to(pt(p)),
            PathSegment::QuadTo(p1, p2) => out.quad_to(pt(p1), pt(p2)),
            PathSegment::CubicTo(p1, p2, p3) => out.curve_to(pt(p1), pt(p2), pt(p3)),
            PathSegment::Close => out.close_path(),
        }
    }
    out
}

/// What to do when the corpus is absent, for the end of a message.
pub const FETCH_HINT: &str = "run spinext/scripts/fetch-corpus.sh to fetch it";

/// The environment variable naming the corpus's directory at run time:
/// the directory that is `spinext/corpus` in a checkout. Read before the
/// path compiled into the binary, so that a binary built in a temporary
/// worktree since removed (`spinext/scripts/build-rev.sh`) finds the
/// corpus of the checkout it runs from. Unset or empty: the compiled
/// path.
pub const CORPUS_VAR: &str = "SPINEXT_CORPUS";

/// Where a corpus directory came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CorpusSource {
    /// The path compiled into the binary, beside this crate's manifest.
    Compiled,
    /// [`CORPUS_VAR`].
    Environment,
}

impl CorpusSource {
    /// `compiled` or `environment`: what a run records, never the path
    /// (a path can hold a user name).
    pub fn name(self) -> &'static str {
        match self {
            CorpusSource::Compiled => "compiled",
            CorpusSource::Environment => "environment",
        }
    }
}

/// The corpus's directory (`spinext/corpus` in a checkout) given the
/// value of [`CORPUS_VAR`]: that value when it is set and not empty,
/// else the path compiled into the binary. A pure function of `var`.
pub fn corpus_root_from(var: Option<&std::ffi::OsStr>) -> (PathBuf, CorpusSource) {
    match var {
        Some(v) if !v.is_empty() => (PathBuf::from(v), CorpusSource::Environment),
        _ => (
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus"),
            CorpusSource::Compiled,
        ),
    }
}

/// The corpus's directory and where it came from, by
/// [`corpus_root_from`] on this process's [`CORPUS_VAR`].
pub fn corpus_root() -> (PathBuf, CorpusSource) {
    corpus_root_from(std::env::var_os(CORPUS_VAR).as_deref())
}

/// Where `spinext/scripts/fetch-corpus.sh` puts resvg's test SVGs, under
/// [`corpus_root`]: [`CORPUS_VAR`] when set, else the compiled path.
pub fn corpus_tests_dir() -> PathBuf {
    corpus_root().0.join("resvg/crates/resvg/tests/tests")
}

/// The committed manifest of in-scope corpus tests.
pub fn manifest_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("corpus-manifest.txt")
}

/// Every `.svg` under `tests_dir`, as `/`-separated paths relative to it,
/// sorted.
pub fn corpus_svgs(tests_dir: &Path) -> std::io::Result<Vec<String>> {
    fn walk(dir: &Path, prefix: &str, out: &mut Vec<String>) -> std::io::Result<()> {
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let rel = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}/{name}")
            };
            if entry.file_type()?.is_dir() {
                walk(&entry.path(), &rel, out)?;
            } else if name.ends_with(".svg") {
                out.push(rel);
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    walk(tests_dir, "", &mut out)?;
    out.sort();
    Ok(out)
}

/// The manifest for the corpus at `tests_dir`: the relative path of each
/// test that [`load_svg`] accepts, sorted, one per line, then a comment
/// block counting in-scope and out-of-scope tests per top-level category
/// and out-of-scope tests per [`Unsupported::kind`].
pub fn manifest_text(tests_dir: &Path) -> std::io::Result<String> {
    let mut in_scope = Vec::new();
    let mut per_category: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    let mut per_reason: BTreeMap<&'static str, usize> = BTreeMap::new();
    for rel in corpus_svgs(tests_dir)? {
        let category = rel.split('/').next().unwrap_or_default().to_owned();
        let counts = per_category.entry(category).or_default();
        match load_svg(&tests_dir.join(&rel)) {
            Ok(_) => {
                counts.0 += 1;
                in_scope.push(rel);
            }
            Err(reason) => {
                counts.1 += 1;
                *per_reason.entry(reason.kind()).or_default() += 1;
            }
        }
    }
    let mut text = String::new();
    for rel in &in_scope {
        text.push_str(rel);
        text.push('\n');
    }
    let total_in: usize = per_category.values().map(|c| c.0).sum();
    let total_out: usize = per_category.values().map(|c| c.1).sum();
    text.push_str("\n# Generated by `cargo run -p spinext-testkit --bin make-manifest`.\n");
    text.push_str("#\n# category: in-scope out-of-scope\n");
    for (category, (n_in, n_out)) in &per_category {
        text.push_str(&format!("# {category}: {n_in} {n_out}\n"));
    }
    text.push_str(&format!("# total: {total_in} {total_out}\n"));
    text.push_str("#\n# out-of-scope reason: count\n");
    for (reason, n) in &per_reason {
        text.push_str(&format!("# {reason}: {n}\n"));
    }
    Ok(text)
}

/// Reads the committed manifest's test paths, trimmed of surrounding
/// whitespace (including a `\r` from CRLF line ends), skipping comments
/// and blank lines.
pub fn manifest_entries(manifest: &str) -> Vec<&str> {
    manifest
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use kurbo::Shape;

    const SVG_NS: &str = r#"xmlns="http://www.w3.org/2000/svg""#;

    /// dm4: the corpus's directory is [`CORPUS_VAR`]'s value when it is
    /// set and not empty, before the compiled path; unset or empty, the
    /// compiled path beside this crate's manifest, as before. Mutation,
    /// run and restored (D-19): the match's first arm made
    /// `Some(v) if v.is_empty()` (the variable ignored): caught here.
    #[test]
    fn the_corpus_variable_is_read_before_the_compiled_path() {
        let compiled = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus");
        let v = std::ffi::OsStr::new("/elsewhere/corpus");
        assert_eq!(
            corpus_root_from(Some(v)),
            (
                PathBuf::from("/elsewhere/corpus"),
                CorpusSource::Environment
            )
        );
        assert_eq!(
            corpus_root_from(None),
            (compiled.clone(), CorpusSource::Compiled)
        );
        assert_eq!(
            corpus_root_from(Some(std::ffi::OsStr::new(""))),
            (compiled, CorpusSource::Compiled)
        );
        assert_eq!(
            (
                CorpusSource::Compiled.name(),
                CorpusSource::Environment.name()
            ),
            ("compiled", "environment")
        );
        // With the variable unset, the tests' directory is where it was.
        if std::env::var_os(CORPUS_VAR).is_none() {
            assert_eq!(
                corpus_tests_dir(),
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../corpus/resvg/crates/resvg/tests/tests")
            );
        }
    }

    fn load(body: &str) -> Result<CorpusScene, Unsupported> {
        load_svg_str(
            &format!(r#"<svg {SVG_NS} width="20" height="10">{body}</svg>"#),
            None,
        )
    }

    fn only_fill(group: &SvgGroup) -> &SvgFill {
        match group.children.as_slice() {
            [Item::Fill(fill)] => fill,
            [Item::Group(inner)] => only_fill(inner),
            other => panic!("expected one fill, got {other:?}"),
        }
    }

    fn bbox(fill: &SvgFill) -> [f64; 4] {
        let r = fill.path.bounding_box();
        [r.x0, r.y0, r.x1, r.y1].map(|v| (v * 1e4).round() / 1e4)
    }

    fn load_mapped(body: &str) -> Result<CorpusScene, Unsupported> {
        load_svg_str_with(
            &format!(r#"<svg {SVG_NS} width="20" height="10">{body}</svg>"#),
            None,
            ClipPaths::Map,
        )
    }

    /// The only group of `scene`'s root.
    fn only_group(scene: &CorpusScene) -> &SvgGroup {
        match scene.root.children.as_slice() {
            [Item::Group(g)] => g,
            other => panic!("expected one group, got {other:?}"),
        }
    }

    fn clip_bbox(clip: &SvgClip) -> [f64; 4] {
        let r = clip.path.bounding_box();
        [r.x0, r.y0, r.x1, r.y1].map(|v| (v * 1e4).round() / 1e4)
    }

    #[test]
    fn the_string_loader_refuses_every_clip_path() {
        // The string loader refuses, whatever the content.
        let body = r#"<clipPath id="c"><rect width="2" height="2"/></clipPath>
                      <rect width="4" height="4" clip-path="url(#c)"/>"#;
        assert_eq!(load(body).unwrap_err(), Unsupported::ClipPath);
        assert!(load_mapped(body).is_ok());
    }

    #[test]
    fn a_clip_path_maps_to_one_clip_with_its_rule_and_transforms() {
        let scene = load_mapped(
            r#"<clipPath id="c" transform="translate(1 0)">
                 <rect x="1" y="2" width="3" height="4" clip-rule="evenodd"/>
               </clipPath>
               <g transform="translate(0 1)">
                 <rect width="20" height="10" clip-path="url(#c)" fill="green"/>
               </g>"#,
        )
        .unwrap();
        // The translated group, then the clipped element's group.
        let outer = only_group(&scene);
        assert!(outer.clips.is_empty());
        let [Item::Group(clipped)] = outer.children.as_slice() else {
            panic!("expected the clipped group, got {:?}", outer.children);
        };
        assert_eq!(clipped.opacity, 1.0);
        let [clip] = clipped.clips.as_slice() else {
            panic!("expected one clip, got {:?}", clipped.clips);
        };
        assert_eq!(clip.rule, FillRule::EvenOdd);
        assert_eq!(clip_bbox(clip), [2.0, 3.0, 5.0, 7.0]);
        assert_eq!(bbox(only_fill(clipped)), [0.0, 1.0, 20.0, 11.0]);
    }

    #[test]
    fn object_bounding_box_units_resolve_to_user_space() {
        let scene = load_mapped(
            r#"<clipPath id="c" clipPathUnits="objectBoundingBox">
                 <rect x="0.25" y="0.5" width="0.5" height="0.5"/>
               </clipPath>
               <rect x="4" y="2" width="8" height="4" clip-path="url(#c)"/>"#,
        )
        .unwrap();
        let g = only_group(&scene);
        assert_eq!(g.clips.len(), 1);
        assert_eq!(g.clips[0].rule, FillRule::NonZero);
        assert_eq!(clip_bbox(&g.clips[0]), [6.0, 4.0, 10.0, 6.0]);
    }

    #[test]
    fn a_clip_path_on_the_clip_path_element_adds_a_clip_after_it() {
        let scene = load_mapped(
            r#"<clipPath id="inner"><rect x="2" y="2" width="6" height="6"/></clipPath>
               <clipPath id="outer" clip-path="url(#inner)" transform="translate(1 0)">
                 <rect width="5" height="5"/>
               </clipPath>
               <rect width="20" height="10" clip-path="url(#outer)"/>"#,
        )
        .unwrap();
        let g = only_group(&scene);
        // The outer clip has its own transform; the inner one is in the
        // clipped element's user space.
        let boxes: Vec<[f64; 4]> = g.clips.iter().map(clip_bbox).collect();
        assert_eq!(boxes, vec![[1.0, 0.0, 6.0, 5.0], [2.0, 2.0, 8.0, 8.0]]);
    }

    #[test]
    fn separate_shapes_with_one_rule_make_one_clip() {
        let scene = load_mapped(
            r#"<clipPath id="c">
                 <rect x="1" y="1" width="3" height="3"/>
                 <circle cx="12" cy="5" r="2"/>
               </clipPath>
               <rect width="20" height="10" clip-path="url(#c)"/>"#,
        )
        .unwrap();
        let g = only_group(&scene);
        let [clip] = g.clips.as_slice() else {
            panic!("expected one clip, got {:?}", g.clips);
        };
        assert_eq!(clip.rule, FillRule::NonZero);
        assert_eq!(clip_bbox(clip), [1.0, 1.0, 14.0, 7.0]);
        let subpaths = clip
            .path
            .elements()
            .iter()
            .filter(|e| matches!(e, PathEl::MoveTo(_)))
            .count();
        assert_eq!(subpaths, 2);
    }

    #[test]
    fn clips_that_are_not_exact_are_refused() {
        let not_exact = |body: &str, why: &str| {
            assert_eq!(
                load_mapped(body).unwrap_err(),
                Unsupported::ClipPathNotExact(why.to_owned()),
                "{body}"
            );
        };
        // Shapes whose pixel boxes meet: one pixel apart is not enough,
        // since each box is grown by a pixel.
        not_exact(
            r#"<clipPath id="c">
                 <rect x="1" y="1" width="3" height="3"/>
                 <rect x="5" y="1" width="3" height="3"/>
               </clipPath>
               <rect width="20" height="10" clip-path="url(#c)"/>"#,
            "clipPath shapes that may share a pixel",
        );
        not_exact(
            r#"<clipPath id="c">
                 <rect x="1" y="1" width="3" height="3" clip-rule="evenodd"/>
                 <rect x="12" y="1" width="3" height="3"/>
               </clipPath>
               <rect width="20" height="10" clip-path="url(#c)"/>"#,
            "clipPath shapes with different clip-rules",
        );
        not_exact(
            r#"<clipPath id="a"><rect width="5" height="5"/></clipPath>
               <clipPath id="c"><rect width="3" height="3" clip-path="url(#a)"/></clipPath>
               <rect width="20" height="10" clip-path="url(#c)"/>"#,
            "a clip-path on a shape inside a clipPath",
        );
        // A mapped clip that is not exact, on a group with a mask: the
        // mask, outside the spec, is reported.
        assert_eq!(
            load_mapped(
                r#"<mask id="m"><rect width="5" height="5" fill="white"/></mask>
                   <clipPath id="c">
                     <rect x="1" y="1" width="3" height="3"/>
                     <rect x="2" y="2" width="3" height="3"/>
                   </clipPath>
                   <rect width="20" height="10" clip-path="url(#c)" mask="url(#m)"/>"#,
            )
            .unwrap_err(),
            Unsupported::Mask
        );
        // A chain of `n` clipPath elements, each clipped by the next.
        let chain = |n: usize| {
            let mut body = String::new();
            for i in 0..n {
                let next = if i + 1 < n {
                    format!(r#" clip-path="url(#c{})""#, i + 1)
                } else {
                    String::new()
                };
                body.push_str(&format!(
                    r#"<clipPath id="c{i}"{next}><rect width="5" height="5"/></clipPath>"#
                ));
            }
            body.push_str(r#"<rect width="20" height="10" clip-path="url(#c0)"/>"#);
            body
        };
        not_exact(
            &chain(MAX_CLIP_CHAIN + 1),
            "a chain of more than 8 clipPath elements",
        );
        let scene = load_mapped(&chain(MAX_CLIP_CHAIN)).unwrap();
        assert_eq!(only_group(&scene).clips.len(), MAX_CLIP_CHAIN);
        // Two pixels between the shapes: their grown boxes do not meet.
        assert!(
            load_mapped(
                r#"<clipPath id="c">
                     <rect x="1" y="1" width="3" height="3"/>
                     <rect x="6" y="1" width="3" height="3"/>
                   </clipPath>
                   <rect width="20" height="10" clip-path="url(#c)"/>"#,
            )
            .is_ok()
        );
    }

    #[test]
    fn rectangle() {
        let scene = load(r##"<rect x="2" y="3" width="4" height="5" fill="#ff8000"/>"##).unwrap();
        assert_eq!((scene.width, scene.height), (20, 10));
        assert_eq!(scene.root.opacity, 1.0);
        assert_eq!(scene.fill_count(), 1);
        let fill = only_fill(&scene.root);
        assert_eq!(bbox(fill), [2.0, 3.0, 6.0, 8.0]);
        assert!((fill.path.area().abs() - 20.0).abs() < 1e-9);
        assert_eq!(fill.rule, FillRule::NonZero);
        assert_eq!(fill.color, [255, 128, 0, 255]);
        assert_eq!(fill.opacity, 1.0);
    }

    #[test]
    fn fill_rule_and_opacity() {
        let scene = load(
            r#"<rect width="4" height="4" fill="blue" fill-rule="evenodd" fill-opacity="0.25"/>"#,
        )
        .unwrap();
        let fill = only_fill(&scene.root);
        assert_eq!(fill.rule, FillRule::EvenOdd);
        assert_eq!(fill.color, [0, 0, 255, 255]);
        assert_eq!(fill.opacity, 0.25);
    }

    #[test]
    fn nested_groups_with_opacities() {
        let scene = load(
            r#"<g opacity="0.5">
                 <g opacity="0.25"><rect width="1" height="1"/></g>
                 <rect x="2" width="1" height="1"/>
               </g>"#,
        )
        .unwrap();
        assert_eq!(scene.fill_count(), 2);
        let [Item::Group(outer)] = scene.root.children.as_slice() else {
            panic!("expected one group, got {:?}", scene.root.children);
        };
        assert_eq!(outer.opacity, 0.5);
        let [Item::Group(inner), Item::Fill(second)] = outer.children.as_slice() else {
            panic!("expected a group then a fill, got {:?}", outer.children);
        };
        assert_eq!(inner.opacity, 0.25);
        assert_eq!(bbox(only_fill(inner)), [0.0, 0.0, 1.0, 1.0]);
        assert_eq!(bbox(second), [2.0, 0.0, 3.0, 1.0]);
    }

    #[test]
    fn stroke_becomes_fill() {
        let scene = load(
            r##"<rect x="4" y="2" width="6" height="4" fill="none"
                 stroke="#00ff00" stroke-width="2" stroke-opacity="0.5"/>"##,
        )
        .unwrap();
        let fill = only_fill(&scene.root);
        assert_eq!(bbox(fill), [3.0, 1.0, 11.0, 7.0]);
        assert_eq!(fill.rule, FillRule::NonZero);
        assert_eq!(fill.color, [0, 255, 0, 255]);
        assert_eq!(fill.opacity, 0.5);
        // An 8×6 outer square less a 4×2 hole, by the nonzero rule.
        assert!((winding_area(&fill.path) - 40.0).abs() < 1e-6);
    }

    #[test]
    fn paint_order_and_dashes() {
        let scene = load(
            r#"<path d="M 1 5 H 19" fill="red" stroke="black" stroke-width="2"
                 stroke-dasharray="4 2" style="paint-order: stroke"/>"#,
        )
        .unwrap();
        let fills: Vec<&SvgFill> = scene
            .root
            .children
            .iter()
            .map(|item| match item {
                Item::Fill(fill) => fill,
                Item::Group(_) => panic!("unexpected group"),
            })
            .collect();
        assert_eq!(fills.len(), 2);
        assert_eq!(fills[0].color, [0, 0, 0, 255]);
        assert_eq!(fills[1].color, [255, 0, 0, 255]);
        // The path is 18 long; dashes of length 4 start at 0, 6 and 12
        // (a fourth would start at the end), each 2 wide.
        let segments = fills[0].path.segments().count();
        assert!(segments >= 12, "expected several dash outlines");
        assert!((winding_area(&fills[0].path) - 2.0 * 12.0).abs() < 1e-6);
    }

    #[test]
    fn transform() {
        let scene =
            load(r#"<rect width="2" height="2" transform="translate(10 5) scale(3 1.5)"/>"#)
                .unwrap();
        assert_eq!(bbox(only_fill(&scene.root)), [10.0, 5.0, 16.0, 8.0]);
    }

    #[test]
    fn view_box_maps_to_pixels() {
        let scene = load_svg_str(
            &format!(
                r#"<svg {SVG_NS} width="20" height="10" viewBox="0 0 10 5">
                     <rect x="1" y="1" width="2" height="2"/></svg>"#
            ),
            None,
        )
        .unwrap();
        assert_eq!((scene.width, scene.height), (20, 10));
        assert_eq!(bbox(only_fill(&scene.root)), [2.0, 2.0, 6.0, 6.0]);
    }

    #[test]
    fn transforms_compose_parent_first() {
        // The viewBox scales by 2 and the group translates by (3, 1) inside
        // it: the rectangle at (1, 1) to (3, 3) lands at (8, 4) to (12, 8).
        // Composed the other way round it would land at (5, 3) to (9, 7).
        let scene = load_svg_str(
            &format!(
                r#"<svg {SVG_NS} width="20" height="10" viewBox="0 0 10 5">
                     <g transform="translate(3 1)">
                       <rect x="1" y="1" width="2" height="2"/></g></svg>"#
            ),
            None,
        )
        .unwrap();
        assert_eq!(bbox(only_fill(&scene.root)), [8.0, 4.0, 12.0, 8.0]);
    }

    #[test]
    fn hidden_paths_are_dropped() {
        let scene = load(r#"<rect width="2" height="2" visibility="hidden"/>"#).unwrap();
        assert_eq!(scene.fill_count(), 0);
    }

    fn stroke_dot(body: &str) -> SvgFill {
        only_fill(&load(body).unwrap().root).clone()
    }

    #[test]
    fn zero_length_subpaths_get_caps() {
        let round = stroke_dot(
            r#"<path d="M 5 5 L 5 5" fill="none" stroke="black" stroke-width="4"
                 stroke-linecap="round"/>"#,
        );
        assert_eq!(bbox(&round), [3.0, 3.0, 7.0, 7.0]);
        assert!((round.path.area() - 4.0 * std::f64::consts::PI).abs() < 0.01);
        // The square of a zero-length subpath lies along the x axis even
        // on a sloped path.
        let square = stroke_dot(
            r#"<path d="M 0 0 L 4 3 M 15 5 L 15 5" fill="none" stroke="black"
                 stroke-width="4" stroke-linecap="square"/>"#,
        );
        let squares =
            BezPath::from_vec(square.path.elements()[square.path.elements().len() - 5..].to_vec());
        let r = squares.bounding_box();
        assert_eq!([r.x0, r.y0, r.x1, r.y1], [13.0, 3.0, 17.0, 7.0]);
        assert!((squares.area() - 16.0).abs() < 1e-9);
        let butt =
            stroke_dot(r#"<path d="M 5 5 L 5 5" fill="none" stroke="black" stroke-width="4"/>"#);
        assert!(butt.path.elements().is_empty());
    }

    #[test]
    fn a_curve_looping_to_its_start_is_stroked() {
        // One cubic whose end is its start but whose control points are
        // far from it: a loop reaching y = 23.75, not a dot.
        let d = "M 5 5 C 30 30 -20 30 5 5";
        let (kept, dots) = split_zero_length(&BezPath::from_svg(d).unwrap());
        assert_eq!(kept.elements().len(), 2);
        assert!(dots.is_empty());
        for cap in ["round", "butt"] {
            let fill = stroke_dot(&format!(
                r#"<path d="{d}" fill="none" stroke="black" stroke-width="2"
                     stroke-linecap="{cap}"/>"#
            ));
            let [_, y0, _, y1] = bbox(&fill);
            assert!(y0 < 5.0 && y1 > 23.0, "{cap}: {:?}", bbox(&fill));
        }
    }

    #[test]
    fn zero_length_dashes_get_caps() {
        // Length 15 with dashes 0 4 4 4: dots at x = 2 and 14, a dash from
        // 6 to 10. The dots wind as the dash's outline does, so the
        // signed area is the sum of the parts.
        let round = stroke_dot(
            r#"<path d="M 2 5 H 17" fill="none" stroke="black" stroke-width="2"
                 stroke-linecap="round" stroke-dasharray="0 4 4 4"/>"#,
        );
        assert_eq!(bbox(&round), [1.0, 4.0, 15.0, 6.0]);
        let expected = 4.0 * 2.0 + 3.0 * std::f64::consts::PI;
        assert!(
            (round.path.area() - expected).abs() < 0.01,
            "{}",
            round.path.area()
        );
        // A zero-length dash's square lies along the path: on a 45° line
        // its corners are √2 from its centre along the axes.
        let square = stroke_dot(
            r#"<path d="M 5 5 L 15 15" fill="none" stroke="black" stroke-width="2"
                 stroke-linecap="square" stroke-dasharray="0 100"/>"#,
        );
        let h = 2f64.sqrt();
        assert_eq!(
            bbox(&square),
            [5.0 - h, 5.0 - h, 5.0 + h, 5.0 + h].map(|v| (v * 1e4).round() / 1e4)
        );
        assert!((square.path.area() - 4.0).abs() < 1e-9);

        // A zero-length dash at the end of a sloped line takes the line's
        // direction there. The line is 1.25 long and the gap 5e-7 shorter,
        // so the last dot lies on the end point to within `ON_PATH`. Its
        // corners are 1.4 from its centre (5.75, 6) along the axes, not 1
        // as an axis-aligned square's would be.
        let last_square = |fill: &SvgFill| {
            let els = fill.path.elements();
            assert_eq!(els.len(), 10, "two squares: {:?}", fill.path);
            let square = els
                .chunks(5)
                .map(|el| BezPath::from_vec(el.to_vec()))
                .find(|sq| sq.bounding_box().center().distance((5.75, 6.0).into()) < 1e-4)
                .unwrap_or_else(|| panic!("no square at the end: {:?}", fill.path));
            assert!((square.area().abs() - 4.0).abs() < 1e-9, "{square:?}");
            let r = square.bounding_box();
            [r.x0, r.y0, r.x1, r.y1].map(|v| (v * 1e4).round() / 1e4)
        };
        let rotated = [4.35, 4.6, 7.15, 7.4];
        let line = stroke_dot(
            r#"<path d="M 5 5 L 5.75 6" fill="none" stroke="black" stroke-width="2"
                 stroke-linecap="square" stroke-dasharray="0 1.2499995"/>"#,
        );
        assert_eq!(last_square(&line), rotated);
        // The same where the path is a cubic whose last control point is
        // its end point, so the derivative there vanishes and the
        // direction is taken just inside.
        let cubic = stroke_dot(
            r#"<path d="M 5 5 C 5.375 5.5 5.75 6 5.75 6" fill="none" stroke="black"
                 stroke-width="2" stroke-linecap="square" stroke-dasharray="0 1.2499995"/>"#,
        );
        assert_eq!(last_square(&cubic), rotated);
    }

    #[test]
    fn group_transforms_reach_synthesized_paths() {
        // usvg draws the background colour as a path in the group that
        // maps the viewBox; it must cover the whole surface.
        let scene = load_svg_str(
            &format!(
                r#"<svg {SVG_NS} width="20" height="10" viewBox="0 0 10 5"
                     style="background-color: red"/>"#
            ),
            None,
        )
        .unwrap();
        let fill = only_fill(&scene.root);
        assert_eq!(fill.color, [255, 0, 0, 255]);
        assert_eq!(bbox(fill), [0.0, 0.0, 20.0, 10.0]);
    }

    #[test]
    fn stroke_outlines_wind_as_dots_assume() {
        let mut line = BezPath::new();
        line.move_to((0.0, 0.0));
        line.line_to((3.0, 1.0));
        let outline = kurbo::stroke(line.iter(), &Stroke::new(1.0), &StrokeOpts::default(), 0.01);
        assert_eq!(outline.area() > 0.0, STROKE_WINDS_POSITIVE);
    }

    /// Area where the winding number is nonzero, sampled at the centres of
    /// a quarter-pixel grid; exact for unions of rectangles whose edges lie
    /// on that grid.
    fn winding_area(path: &BezPath) -> f64 {
        let step = 0.25;
        let r = path.bounding_box();
        let mut area = 0.0;
        let mut y = r.y0 + step / 2.0;
        while y < r.y1 {
            let mut x = r.x0 + step / 2.0;
            while x < r.x1 {
                if path.winding(kurbo::Point::new(x, y)) != 0 {
                    area += step * step;
                }
                x += step;
            }
            y += step;
        }
        area
    }

    const PNG_1X1: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

    #[test]
    fn each_unsupported_reason() {
        let image =
            format!(r#"<image width="4" height="4" href="data:image/png;base64,{PNG_1X1}"/>"#);
        let cases: Vec<(&str, String)> = vec![
            ("unreadable", "<svg".to_owned()),
            (
                "gradient",
                r#"<linearGradient id="g"><stop offset="0" stop-color="red"/>
                     <stop offset="1" stop-color="blue"/></linearGradient>
                   <rect width="4" height="4" fill="url(#g)"/>"#
                    .to_owned(),
            ),
            (
                "gradient",
                r#"<radialGradient id="g"><stop offset="0" stop-color="red"/>
                     <stop offset="1" stop-color="blue"/></radialGradient>
                   <rect width="4" height="4" stroke="url(#g)" fill="none"/>"#
                    .to_owned(),
            ),
            (
                "pattern",
                r#"<pattern id="p" width="2" height="2" patternUnits="userSpaceOnUse">
                     <rect width="1" height="1"/></pattern>
                   <rect width="4" height="4" fill="url(#p)"/>"#
                    .to_owned(),
            ),
            ("image", image),
            ("text", r#"<text x="1" y="8">hi</text>"#.to_owned()),
            (
                "mask",
                r#"<mask id="m"><rect width="2" height="2" fill="white"/></mask>
                   <rect width="4" height="4" mask="url(#m)"/>"#
                    .to_owned(),
            ),
            (
                "clip-path",
                r#"<clipPath id="c"><rect width="2" height="2"/></clipPath>
                   <rect width="4" height="4" clip-path="url(#c)"/>"#
                    .to_owned(),
            ),
            (
                "filter",
                r#"<filter id="f"><feGaussianBlur stdDeviation="1"/></filter>
                   <rect width="4" height="4" filter="url(#f)"/>"#
                    .to_owned(),
            ),
            (
                "blend-mode",
                r#"<rect width="4" height="4" style="mix-blend-mode: multiply"/>"#.to_owned(),
            ),
            (
                "isolation",
                r#"<g style="isolation: isolate"><rect width="4" height="4"/></g>"#.to_owned(),
            ),
            (
                "shape-rendering",
                r#"<rect width="4" height="4" shape-rendering="crispEdges"/>"#.to_owned(),
            ),
            (
                "miter-clip-join",
                r#"<path d="M 1 1 L 5 5 L 9 1" fill="none" stroke="black"
                     stroke-linejoin="miter-clip"/>"#
                    .to_owned(),
            ),
        ];
        for (expected, body) in cases {
            let result = if expected == "unreadable" {
                load_svg_str(&body, None)
            } else {
                load(&body)
            };
            match result {
                Err(reason) => assert_eq!(reason.kind(), expected, "for {body}"),
                Ok(scene) => panic!("expected {expected} for {body}, loaded {scene:?}"),
            }
        }
    }

    #[test]
    fn reference_render_matches_scene_size() {
        let svg = format!(
            r#"<svg {SVG_NS} width="7" height="3"><rect width="2" height="2" fill="red"/></svg>"#
        );
        let image = render_reference_str(&svg, None).unwrap();
        assert_eq!((image.width, image.height), (7, 3));
        assert_eq!(image.data.len(), 7 * 3 * 4);
        assert_eq!(&image.data[..4], &[255, 0, 0, 255]);
        assert_eq!(&image.data[4 * 3..4 * 4], &[0, 0, 0, 0]);
    }

    /// The stroke tolerance is a parameter: the corpus's default gives the
    /// same outline as [`load_svg_str_with`]; a finer one gives more
    /// segments, each within it of the offset curve (here in surface
    /// pixels under a `scale(4)`, so the tolerance is scaled as the
    /// outline is); one that is not finite and positive is refused.
    /// Mutation, run and restored (D-19): the stroke using
    /// `STROKE_TOLERANCE_PX` in place of the parameter fails here.
    #[test]
    fn stroke_tolerance_is_a_parameter() {
        let svg = |paint: &str| {
            format!(
                r#"<svg {SVG_NS} width="40" height="40"><g transform="scale(4)">
                     <circle cx="5" cy="5" r="3" {paint}/></g></svg>"#
            )
        };
        let stroked = svg(r#"fill="none" stroke="black" stroke-width="1""#);
        let at = |tol: f64| {
            let scene =
                load_svg_str_with_tolerance(&stroked, None, ClipPaths::Refuse, tol).unwrap();
            only_fill(&scene.root).path.clone()
        };
        let default = load_svg_str_with(&stroked, None, ClipPaths::Refuse).unwrap();
        assert_eq!(only_fill(&default.root).path, at(STROKE_TOLERANCE_PX));
        let source = load_svg_str(&svg(r#"fill="black""#), None).unwrap();
        let source: Vec<PathSeg> = only_fill(&source.root).path.segments().collect();
        let mut counts = Vec::new();
        for tol in [1e-2, 1e-3, 1e-5] {
            let outline = at(tol);
            counts.push(outline.segments().count());
            for seg in outline.segments() {
                for k in 0..=16 {
                    let p = seg.eval(f64::from(k) / 16.0);
                    let d = source
                        .iter()
                        .map(|s| s.nearest(p, 1e-12).distance_sq.sqrt())
                        .fold(f64::INFINITY, f64::min);
                    // The stroke is 1 unit wide at scale 4: 2 px from the
                    // circle on each side.
                    assert!(
                        (d - 2.0).abs() <= tol,
                        "tolerance {tol}: a point {d} px from the circle"
                    );
                }
            }
        }
        assert!(
            counts.windows(2).all(|w| w[0] <= w[1]) && counts[0] < counts[2],
            "{counts:?}"
        );
        for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert!(matches!(
                load_svg_str_with_tolerance(&stroked, None, ClipPaths::Refuse, bad),
                Err(Unsupported::Unreadable(_))
            ));
        }
    }

    #[test]
    fn manifest_entries_are_trimmed() {
        assert_eq!(
            manifest_entries("a.svg\r\n# c\r\n\r\nb.svg \n"),
            ["a.svg", "b.svg"]
        );
    }
}
