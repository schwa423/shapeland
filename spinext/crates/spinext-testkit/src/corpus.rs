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

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

use kurbo::{Affine, BezPath, Cap, Join, Stroke, StrokeOpts};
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
/// [`SvgGroup::opacity`].
#[derive(Clone, Debug, Default)]
pub struct SvgGroup {
    /// Opacity in [0, 1] applied to the group as a whole.
    pub opacity: f32,
    /// Contents in paint order, back to front.
    pub children: Vec<Item>,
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
    /// A clip path on a group.
    ClipPath,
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
            other => f.write_str(other.kind()),
        }
    }
}

impl std::error::Error for Unsupported {}

/// Loads the SVG file at `path`. Relative references in it resolve
/// against its directory.
pub fn load_svg(path: &Path) -> Result<CorpusScene, Unsupported> {
    let text = read_svg(path)?;
    load_svg_str(&text, path.parent())
}

/// Loads an SVG document from a string. Relative references in it
/// resolve against `resources_dir`, if given.
pub fn load_svg_str(text: &str, resources_dir: Option<&Path>) -> Result<CorpusScene, Unsupported> {
    let tree = parse(text, resources_dir)?;
    let size = tree.size().to_int_size();
    let root = convert_group(tree.root())?;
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

fn convert_group(group: &usvg::Group) -> Result<SvgGroup, Unsupported> {
    if group.clip_path().is_some() {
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
    let mut children = Vec::new();
    for node in group.children() {
        match node {
            usvg::Node::Group(child) => children.push(Item::Group(convert_group(child)?)),
            usvg::Node::Path(path) => convert_path(path, &mut children)?,
            usvg::Node::Image(_) => return Err(Unsupported::Image),
            usvg::Node::Text(_) => return Err(Unsupported::Text),
        }
    }
    Ok(SvgGroup {
        opacity: group.opacity().get(),
        children,
    })
}

fn convert_path(path: &usvg::Path, out: &mut Vec<Item>) -> Result<(), Unsupported> {
    if !path.is_visible() {
        return Ok(());
    }
    if !path.rendering_mode().use_shape_antialiasing() {
        return Err(Unsupported::ShapeRendering);
    }
    let transform = to_affine(path.abs_transform());
    let local = to_bezpath(path.data());
    let fill = path
        .fill()
        .map(|f| fill_item(f, &local, transform))
        .transpose()?;
    let stroke = path
        .stroke()
        .map(|s| stroke_item(s, &local, transform))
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
    let mut style = Stroke::new(f64::from(stroke.width().get()))
        .with_join(join)
        .with_caps(cap)
        .with_miter_limit(f64::from(stroke.miterlimit().get()));
    if let Some(dashes) = stroke.dasharray() {
        style = style.with_dashes(
            f64::from(stroke.dashoffset()),
            dashes.iter().map(|&d| f64::from(d)),
        );
    }
    // The outline is computed in the path's own coordinates, where the
    // stroke width is defined, then mapped to the surface; the tolerance
    // is scaled so that it is STROKE_TOLERANCE_PX after the mapping.
    let scale = max_scale(transform);
    let outline = if scale > 0.0 {
        let tolerance = STROKE_TOLERANCE_PX / scale;
        transform * kurbo::stroke(local.iter(), &style, &StrokeOpts::default(), tolerance)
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

/// Where `spinext/scripts/fetch-corpus.sh` puts resvg's test SVGs.
pub fn corpus_tests_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/resvg/crates/resvg/tests/tests")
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
    fn hidden_paths_are_dropped() {
        let scene = load(r#"<rect width="2" height="2" visibility="hidden"/>"#).unwrap();
        assert_eq!(scene.fill_count(), 0);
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

    #[test]
    fn manifest_entries_are_trimmed() {
        assert_eq!(
            manifest_entries("a.svg\r\n# c\r\n\r\nb.svg \n"),
            ["a.svg", "b.svg"]
        );
    }
}
