// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Glyph outlines and a simple text layout: glyphs placed by advance
//! width, no shaping, no kerning.

use std::collections::HashMap;
use std::fmt;
use std::path::{Path as FsPath, PathBuf};

use spinext_core::{Path, PathCommand, Point};

use crate::rng::Rng;

/// The characters text is made of, besides the space. Any other character
/// is drawn as `?`.
pub const CHARSET: &str = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789.,:'-!?";

/// Where glyph outlines come from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextSource {
    /// Built-in glyph shapes made of lines and curves, one per character
    /// of [`CHARSET`] (69 of them), with varied advance widths. Needs no
    /// file.
    Synthetic,
    /// Outlines and advances from a TrueType or OpenType font file.
    Font(PathBuf),
}

/// Why a font could not be loaded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontError {
    /// The file.
    pub path: PathBuf,
    /// What went wrong.
    pub reason: String,
}

impl fmt::Display for FontError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.path.display(), self.reason)
    }
}

impl std::error::Error for FontError {}

/// One glyph: its outline in em units (y down, baseline at y = 0, pen at
/// x = 0), its advance in em units and its glyph id in the font's face (0
/// when synthetic).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Glyph {
    pub path: Path,
    pub advance: f64,
    pub id: u16,
}

/// The glyphs of [`CHARSET`] from one source. Glyph indices are positions
/// in [`CHARSET`].
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct GlyphSet {
    glyphs: Vec<Glyph>,
    index: HashMap<char, usize>,
    space: f64,
}

impl GlyphSet {
    fn from_glyphs(glyphs: Vec<Glyph>, space: f64) -> Self {
        let index = CHARSET.chars().enumerate().map(|(i, c)| (c, i)).collect();
        Self {
            glyphs,
            index,
            space,
        }
    }

    pub fn load(source: &TextSource) -> Result<Self, FontError> {
        match source {
            TextSource::Synthetic => Ok(Self::synthetic()),
            TextSource::Font(path) => Self::from_font(path),
        }
    }

    /// The glyph index of `c`; `None` for a space.
    pub fn glyph_of(&self, c: char) -> Option<usize> {
        if c == ' ' {
            None
        } else {
            Some(self.index.get(&c).copied().unwrap_or(self.index[&'?']))
        }
    }

    pub fn glyph(&self, i: usize) -> &Glyph {
        &self.glyphs[i]
    }

    /// The advance of `c` in em units.
    pub fn advance(&self, c: char) -> f64 {
        self.glyph_of(c)
            .map_or(self.space, |i| self.glyphs[i].advance)
    }

    /// The width of `text` at `size` pixels per em.
    pub fn width(&self, text: &str, size: f64) -> f64 {
        text.chars().map(|c| self.advance(c) * size).sum()
    }

    fn from_font(path: &FsPath) -> Result<Self, FontError> {
        let err = |reason: String| FontError {
            path: path.to_path_buf(),
            reason,
        };
        let data = std::fs::read(path).map_err(|e| err(e.to_string()))?;
        let face = ttf_parser::Face::parse(&data, 0).map_err(|e| err(e.to_string()))?;
        let upem = f64::from(face.units_per_em());
        let advance =
            |id: ttf_parser::GlyphId| f64::from(face.glyph_hor_advance(id).unwrap_or(0)) / upem;
        let glyphs = CHARSET
            .chars()
            .map(|c| {
                let id = face.glyph_index(c).unwrap_or(ttf_parser::GlyphId(0));
                let mut b = Outline {
                    path: Path::new(),
                    scale: 1.0 / upem,
                };
                let _ = face.outline_glyph(id, &mut b);
                Glyph {
                    path: b.path,
                    advance: advance(id),
                    id: id.0,
                }
            })
            .collect();
        let space = face.glyph_index(' ').map_or(0.25, advance);
        Ok(Self::from_glyphs(glyphs, space))
    }

    /// The built-in glyphs; see [`TextSource::Synthetic`].
    pub fn synthetic() -> Self {
        let glyphs = CHARSET
            .chars()
            .enumerate()
            .map(|(i, c)| synthetic_glyph(i, c))
            .collect();
        Self::from_glyphs(glyphs, 0.27)
    }
}

/// Collects a font outline as a path in em units with y down.
struct Outline {
    path: Path,
    scale: f64,
}

impl Outline {
    fn p(&self, x: f32, y: f32) -> Point {
        Point::new(f64::from(x) * self.scale, -f64::from(y) * self.scale)
    }
}

impl ttf_parser::OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        let p = self.p(x, y);
        self.path.commands.push(PathCommand::MoveTo(p));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let p = self.p(x, y);
        self.path.commands.push(PathCommand::LineTo(p));
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (c, p) = (self.p(x1, y1), self.p(x, y));
        self.path.commands.push(PathCommand::QuadTo(c, p));
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (c1, c2, p) = (self.p(x1, y1), self.p(x2, y2), self.p(x, y));
        self.path.commands.push(PathCommand::CubicTo(c1, c2, p));
    }

    fn close(&mut self) {
        self.path.commands.push(PathCommand::Close);
    }
}

// ------------------------------------------------------- synthetic glyphs

/// The cubic control distance for a quarter ellipse, per unit radius.
pub(crate) const KAPPA: f64 = 0.552_284_749_8;

/// Appends an ellipse around (cx, cy) as a closed subpath of four cubics,
/// clockwise on screen (y down) or counterclockwise.
pub(crate) fn ellipse(path: &mut Path, cx: f64, cy: f64, rx: f64, ry: f64, clockwise: bool) {
    let (kx, ky) = (KAPPA * rx, KAPPA * ry);
    let s = if clockwise { 1.0 } else { -1.0 };
    let p = |x: f64, y: f64| Point::new(cx + x, cy + y);
    path.move_to(cx + rx, cy);
    path.cubic_to(p(rx, s * ky), p(kx, s * ry), p(0.0, s * ry));
    path.cubic_to(p(-kx, s * ry), p(-rx, s * ky), p(-rx, 0.0));
    path.cubic_to(p(-rx, -s * ky), p(-kx, -s * ry), p(0.0, -s * ry));
    path.cubic_to(p(kx, -s * ry), p(rx, -s * ky), p(rx, 0.0));
    path.close();
}

/// Appends the rectangle [x0, x1] × [y0, y1], clockwise on screen.
pub(crate) fn rect(path: &mut Path, x0: f64, y0: f64, x1: f64, y1: f64) {
    path.move_to(x0, y0)
        .line_to(x1, y0)
        .line_to(x1, y1)
        .line_to(x0, y1)
        .close();
}

/// Stroke weight in em units.
const STROKE: f64 = 0.085;

/// A vertical stem.
fn stem(path: &mut Path, x: f64, top: f64, bottom: f64) {
    rect(path, x, top, x + STROKE, bottom);
}

/// An elliptical ring: the outer ellipse clockwise, the inner one
/// counterclockwise, so the counter is a hole under either rule.
fn bowl(path: &mut Path, x0: f64, x1: f64, top: f64, bottom: f64) {
    let (cx, cy) = ((x0 + x1) / 2.0, (top + bottom) / 2.0);
    let (rx, ry) = ((x1 - x0) / 2.0, (bottom - top) / 2.0);
    ellipse(path, cx, cy, rx, ry, true);
    ellipse(path, cx, cy, rx - STROKE, ry - STROKE, false);
}

/// A slanted stroke from (x0, top) to (x1, bottom).
fn diagonal(path: &mut Path, x0: f64, x1: f64, top: f64, bottom: f64) {
    path.move_to(x0, top)
        .line_to(x0 + STROKE * 1.2, top)
        .line_to(x1 + STROKE * 1.2, bottom)
        .line_to(x1, bottom)
        .close();
}

/// An arch: two legs joined by a curved top, one closed contour.
fn arch(path: &mut Path, x0: f64, x1: f64, top: f64, bottom: f64) {
    let xm = (x0 + x1) / 2.0;
    let ym = top + (bottom - top) * 0.45;
    let s = STROKE;
    path.move_to(x0, bottom).line_to(x0, ym);
    path.quad_to(Point::new(x0, top), Point::new(xm, top));
    path.quad_to(Point::new(x1, top), Point::new(x1, ym));
    path.line_to(x1, bottom)
        .line_to(x1 - s, bottom)
        .line_to(x1 - s, ym);
    path.quad_to(Point::new(x1 - s, top + s), Point::new(xm, top + s));
    path.quad_to(Point::new(x0 + s, top + s), Point::new(x0 + s, ym));
    path.line_to(x0 + s, bottom).close();
}

fn dot(path: &mut Path, cx: f64, cy: f64) {
    ellipse(path, cx, cy, 0.06, 0.06, true);
}

/// Glyph `i` of [`CHARSET`], character `c`: one to three strokes (stems,
/// bowls, diagonals, arches, bars, dots) inside the glyph's box, seeded
/// by `i` alone.
fn synthetic_glyph(i: usize, c: char) -> Glyph {
    let mut rng = Rng::new(0x6c79_7068_0000 + i as u64);
    let mut path = Path::new();
    let (advance, top) = if c.is_ascii_lowercase() {
        let tall = rng.below(3) == 0;
        (rng.uniform(0.40, 0.66), if tall { -0.74 } else { -0.52 })
    } else if c.is_ascii_uppercase() {
        (rng.uniform(0.56, 0.80), -0.70)
    } else if c.is_ascii_digit() {
        (rng.uniform(0.50, 0.62), -0.70)
    } else {
        (rng.uniform(0.24, 0.34), -0.70)
    };
    let (x0, x1, bottom) = (0.07, advance - 0.07, 0.0);
    match c {
        '.' => dot(&mut path, advance / 2.0, -0.06),
        ',' => {
            dot(&mut path, advance / 2.0, -0.06);
            diagonal(&mut path, advance / 2.0, advance / 2.0 - 0.1, -0.02, 0.16);
        }
        ':' => {
            dot(&mut path, advance / 2.0, -0.06);
            dot(&mut path, advance / 2.0, -0.44);
        }
        '\'' => stem(&mut path, advance / 2.0 - STROKE / 2.0, -0.72, -0.5),
        '-' => rect(&mut path, x0, -0.30, x1, -0.30 + STROKE),
        '!' => {
            stem(&mut path, advance / 2.0 - STROKE / 2.0, -0.70, -0.2);
            dot(&mut path, advance / 2.0, -0.06);
        }
        '?' => {
            arch(&mut path, x0, x1, -0.70, -0.4);
            dot(&mut path, advance / 2.0, -0.06);
        }
        _ => {
            let strokes = 1 + rng.below(3);
            for _ in 0..strokes {
                match rng.below(6) {
                    0 => {
                        let x = rng.uniform(x0, x1 - STROKE);
                        stem(&mut path, x, top, bottom);
                    }
                    1 => {
                        let t = if rng.below(2) == 0 { top } else { -0.52 };
                        bowl(&mut path, x0, x1, t, bottom);
                    }
                    2 => {
                        if rng.below(2) == 0 {
                            diagonal(&mut path, x0, x1 - STROKE, top, bottom);
                        } else {
                            diagonal(&mut path, x1 - STROKE, x0, top, bottom);
                        }
                    }
                    3 => arch(&mut path, x0, x1, top.max(-0.6), bottom),
                    4 => {
                        let y = rng.uniform(top, bottom - STROKE);
                        rect(&mut path, x0, y, x1, y + STROKE);
                    }
                    _ => dot(&mut path, rng.uniform(x0, x1), top - 0.1),
                }
            }
        }
    }
    Glyph {
        path,
        advance,
        id: 0,
    }
}

// ------------------------------------------------------------------ layout

/// One glyph of a laid-out run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Placed {
    /// The glyph index.
    pub glyph: usize,
    /// The character's index in the run's text.
    pub char_index: usize,
    /// Whole pixels from the run's origin, rounded down.
    pub x: i32,
    /// The fractional position in 1/[`GLYPH_PHASES`] of a pixel, 0 to
    /// `GLYPH_PHASES - 1`.
    pub phase: u8,
}

/// Horizontal positions a glyph can take within a pixel: [`layout`]
/// rounds each pen position to the nearest 1/`GLYPH_PHASES` of a pixel.
pub(crate) const GLYPH_PHASES: u8 = 4;

/// Lays `text` out at `size` pixels per em, starting at `phase0` phases
/// ([`GLYPH_PHASES`] to a pixel) from a whole-pixel origin: each glyph's
/// pen position is rounded to the nearest phase. Spaces advance the pen but place
/// nothing. Returns the glyphs and the final pen position in pixels.
pub(crate) fn layout(set: &GlyphSet, text: &str, size: f64, phase0: u8) -> (Vec<Placed>, f64) {
    let phases = f64::from(GLYPH_PHASES);
    let mut pen = f64::from(phase0) / phases;
    let mut out = Vec::new();
    for (char_index, c) in text.chars().enumerate() {
        if let Some(glyph) = set.glyph_of(c) {
            let q = (pen * phases).round() as i64;
            out.push(Placed {
                glyph,
                char_index,
                x: q.div_euclid(i64::from(GLYPH_PHASES)) as i32,
                phase: q.rem_euclid(i64::from(GLYPH_PHASES)) as u8,
            });
        }
        pen += set.advance(c) * size;
    }
    (out, pen)
}

/// Breaks `text` into lines no wider than `width` pixels at `size`,
/// greedily at single spaces; a word wider than a line gets a line of its
/// own. Returns each line's text and the index in `text` of its first
/// character.
pub(crate) fn wrap(set: &GlyphSet, text: &str, size: f64, width: f64) -> Vec<(usize, String)> {
    let mut lines: Vec<(usize, String)> = Vec::new();
    let mut start = 0usize;
    let mut line = String::new();
    let mut index = 0usize;
    for word in text.split(' ') {
        let n = word.chars().count();
        if line.is_empty() {
            start = index;
            line.push_str(word);
        } else {
            let candidate = format!("{line} {word}");
            if set.width(&candidate, size) <= width {
                line = candidate;
            } else {
                lines.push((start, std::mem::take(&mut line)));
                start = index;
                line.push_str(word);
            }
        }
        index += n + 1;
    }
    lines.push((start, line));
    lines
}
