// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Comparing rendered targets.
//!
//! - [`compare_exact`]: byte equality, for Spinext against Spinext and
//!   against fixtures.
//! - [`compare_tolerant`]: against a reference renderer (resvg), with the
//!   tolerances [`INTERIOR_TOLERANCE`], [`EDGE_TOLERANCE`] and
//!   [`MAX_BAD_PER_MILLE`].
//! - [`Exceptions`]: the corpus exceptions file, `corpus-exceptions.txt`.
//! - [`dump_images`]: PNGs of a failed comparison, written by
//!   [`dump_on_failure`] when the environment variable `SPINEXT_DUMP_DIR`
//!   is set.

use std::collections::BTreeMap;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use spinext_core::Target;

use crate::corpus::PremulImage;

// The three numbers of the reference comparison. They are part of the
// test regime, fixed before any renderer was compared, and are not to be
// changed to make a test pass. Changing one stops the run and is Josh's
// decision (design/003, "When the run stops and asks"). So is adding an
// entry to `corpus-exceptions.txt`, which relaxes the comparison as a
// tolerance change does: a builder whose corpus test fails does not add
// one, but stops and reports.
//
// Why byte equality with resvg is not expected. resvg draws with
// tiny-skia, which differs from SPEC.md in two ways:
//
// - Rounding. tiny-skia's low-precision pipeline divides by 255 as
//   `(v + 255) >> 8` (tiny-skia 0.12.0, `src/pipeline/lowp.rs`,
//   `div255()`), where SPEC.md R4 rounds to the nearest integer. Every
//   blend (R38 to R40) applies such a division, so the two can disagree
//   by a level or more even where coverage agrees.
// - Anti-aliasing. tiny-skia supersamples: `src/scan/path_aa.rs` scales
//   the path by `1 << SUPERSAMPLE_SHIFT` (4) and accumulates coverage
//   over sub-scanlines. SPEC.md sections 4 and 5 instead compute each
//   pixel's coverage from the signed area of the polygon cut at pixel
//   boundaries on a 1/32 px grid (R31 to R33). Edge pixels can
//   therefore get different coverage.
//
// What each number absorbs:
//
// - INTERIOR_TOLERANCE: a pixel whose reference 3×3 neighbourhood is
//   one colour is away from any edge, where SPEC.md gives coverage 0 or
//   255 (R35), so what remains is the blend rounding above; 3 levels
//   lets it accumulate over a few divisions.
// - EDGE_TOLERANCE: at other pixels the coverage models differ as well;
//   32 levels is an eighth of full coverage.
// - MAX_BAD_PER_MILLE: the few pixels where the coverage models differ
//   by more than that, such as those of features thinner than a pixel.

/// A pixel whose reference 3×3 neighbourhood is one colour is bad if any
/// channel differs from the reference by more than this.
pub const INTERIOR_TOLERANCE: u8 = 3;
/// Any other pixel is bad if any channel differs by more than this.
pub const EDGE_TOLERANCE: u8 = 32;
/// A comparison passes when at most this many pixels per thousand (0.2%)
/// are bad.
pub const MAX_BAD_PER_MILLE: u64 = 2;

/// A premultiplied RGBA8 image to compare, borrowed: `width * height * 4`
/// bytes, row-major (R6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Image<'a> {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// The bytes.
    pub data: &'a [u8],
}

impl<'a> Image<'a> {
    /// An image over `data`.
    ///
    /// # Panics
    ///
    /// If `data` is not `width * height * 4` bytes long.
    pub fn new(width: u32, height: u32, data: &'a [u8]) -> Self {
        assert_eq!(
            data.len(),
            width as usize * height as usize * 4,
            "image byte length must be 4·W·H"
        );
        Self {
            width,
            height,
            data,
        }
    }

    fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let o = 4 * (y as usize * self.width as usize + x as usize);
        [
            self.data[o],
            self.data[o + 1],
            self.data[o + 2],
            self.data[o + 3],
        ]
    }

    fn pixels(&self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }
}

impl<'a> From<&'a Target> for Image<'a> {
    fn from(t: &'a Target) -> Self {
        Self::new(t.size().width, t.size().height, t.as_bytes())
    }
}

impl<'a> From<&'a PremulImage> for Image<'a> {
    fn from(i: &'a PremulImage) -> Self {
        Self::new(i.width, i.height, &i.data)
    }
}

/// One differing pixel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Difference {
    /// Column.
    pub x: u32,
    /// Row.
    pub y: u32,
    /// The pixel in the first image.
    pub actual: [u8; 4],
    /// The pixel in the second image.
    pub expected: [u8; 4],
}

impl fmt::Display for Difference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "pixel ({}, {}): expected {:?}, got {:?}",
            self.x, self.y, self.expected, self.actual
        )
    }
}

/// The result of [`compare_exact`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExactComparison {
    /// The sizes differ; nothing else was compared.
    pub size_mismatch: Option<((u32, u32), (u32, u32))>,
    /// The number of pixels whose four bytes differ.
    pub differing: u64,
    /// The first differing pixel in row-major order.
    pub first: Option<Difference>,
}

impl ExactComparison {
    /// True when the images have the same size and bytes.
    pub fn equal(&self) -> bool {
        self.size_mismatch.is_none() && self.differing == 0
    }
}

impl fmt::Display for ExactComparison {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some((a, e)) = self.size_mismatch {
            return write!(f, "size {}×{}, expected {}×{}", a.0, a.1, e.0, e.1);
        }
        match &self.first {
            None => f.write_str("identical"),
            Some(d) => write!(f, "{} pixels differ; first: {d}", self.differing),
        }
    }
}

/// Compares two images byte for byte.
pub fn compare_exact<'a, 'b>(
    actual: impl Into<Image<'a>>,
    expected: impl Into<Image<'b>>,
) -> ExactComparison {
    let (a, e) = (actual.into(), expected.into());
    if (a.width, a.height) != (e.width, e.height) {
        return ExactComparison {
            size_mismatch: Some(((a.width, a.height), (e.width, e.height))),
            differing: 0,
            first: None,
        };
    }
    let mut out = ExactComparison {
        size_mismatch: None,
        differing: 0,
        first: None,
    };
    for y in 0..a.height {
        for x in 0..a.width {
            let (pa, pe) = (a.pixel(x, y), e.pixel(x, y));
            if pa != pe {
                out.differing += 1;
                out.first.get_or_insert(Difference {
                    x,
                    y,
                    actual: pa,
                    expected: pe,
                });
            }
        }
    }
    out
}

/// The result of [`compare_tolerant`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TolerantComparison {
    /// The sizes differ; nothing else was compared and the comparison
    /// fails.
    pub size_mismatch: Option<((u32, u32), (u32, u32))>,
    /// Pixels in the surface.
    pub pixels: u64,
    /// Bad pixels whose reference neighbourhood is one colour.
    pub bad_interior: u64,
    /// Bad pixels elsewhere.
    pub bad_edge: u64,
    /// The largest difference in any channel of any pixel.
    pub max_difference: u8,
    /// Where `max_difference` first occurs.
    pub max_at: Option<Difference>,
}

impl TolerantComparison {
    /// All bad pixels.
    pub fn bad(&self) -> u64 {
        self.bad_interior + self.bad_edge
    }

    /// True when the sizes match and at most [`MAX_BAD_PER_MILLE`] per
    /// thousand pixels are bad.
    pub fn passes(&self) -> bool {
        self.size_mismatch.is_none() && self.bad() * 1000 <= MAX_BAD_PER_MILLE * self.pixels
    }
}

impl fmt::Display for TolerantComparison {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some((a, e)) = self.size_mismatch {
            return write!(f, "size {}×{}, reference {}×{}", a.0, a.1, e.0, e.1);
        }
        write!(
            f,
            "{} of {} pixels bad ({} interior, {} edge; limit {} per mille), largest difference {}",
            self.bad(),
            self.pixels,
            self.bad_interior,
            self.bad_edge,
            MAX_BAD_PER_MILLE,
            self.max_difference
        )?;
        if let Some(d) = &self.max_at {
            write!(f, " at {d}")?;
        }
        Ok(())
    }
}

/// True when the reference's 3×3 neighbourhood of (x, y), clipped to the
/// image, is one colour.
fn is_interior(reference: &Image<'_>, x: u32, y: u32) -> bool {
    let centre = reference.pixel(x, y);
    for ny in y.saturating_sub(1)..=(y + 1).min(reference.height - 1) {
        for nx in x.saturating_sub(1)..=(x + 1).min(reference.width - 1) {
            if reference.pixel(nx, ny) != centre {
                return false;
            }
        }
    }
    true
}

/// Compares `actual` against a reference renderer's image with the
/// tolerances of this module.
pub fn compare_tolerant<'a, 'b>(
    actual: impl Into<Image<'a>>,
    reference: impl Into<Image<'b>>,
) -> TolerantComparison {
    let (a, r) = (actual.into(), reference.into());
    let mut out = TolerantComparison {
        size_mismatch: None,
        pixels: r.pixels(),
        bad_interior: 0,
        bad_edge: 0,
        max_difference: 0,
        max_at: None,
    };
    if (a.width, a.height) != (r.width, r.height) {
        out.size_mismatch = Some(((a.width, a.height), (r.width, r.height)));
        return out;
    }
    for y in 0..r.height {
        for x in 0..r.width {
            let (pa, pr) = (a.pixel(x, y), r.pixel(x, y));
            let diff = (0..4).map(|c| pa[c].abs_diff(pr[c])).max().unwrap_or(0);
            if diff > out.max_difference {
                out.max_difference = diff;
                out.max_at = Some(Difference {
                    x,
                    y,
                    actual: pa,
                    expected: pr,
                });
            }
            if diff == 0 {
                continue;
            }
            if is_interior(&r, x, y) {
                if diff > INTERIOR_TOLERANCE {
                    out.bad_interior += 1;
                }
            } else if diff > EDGE_TOLERANCE {
                out.bad_edge += 1;
            }
        }
    }
    out
}

// --------------------------------------------------------------- exceptions

/// The committed exceptions file of the corpus comparison.
pub fn exceptions_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("corpus-exceptions.txt")
}

/// A malformed line of an exceptions file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExceptionsError {
    /// 1-based line number.
    pub line: usize,
    /// What is wrong.
    pub message: String,
}

impl fmt::Display for ExceptionsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "corpus-exceptions.txt line {}: {}",
            self.line, self.message
        )
    }
}

impl std::error::Error for ExceptionsError {}

/// Corpus tests that are allowed to fail, each with a written reason.
///
/// File format: one entry per line, a corpus path (relative to the
/// corpus's `tests` directory, as in `corpus-manifest.txt`), whitespace,
/// then the reason, which must not be empty. Blank lines and lines whose
/// first non-blank character is `#` are ignored. A path may appear once.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Exceptions {
    entries: BTreeMap<String, String>,
}

impl Exceptions {
    /// Parses the text of an exceptions file.
    pub fn parse(text: &str) -> Result<Self, ExceptionsError> {
        let mut entries = BTreeMap::new();
        for (i, raw) in text.lines().enumerate() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let err = |message: &str| ExceptionsError {
                line: i + 1,
                message: message.to_owned(),
            };
            let (path, reason) = match line.split_once(char::is_whitespace) {
                Some((p, r)) => (p, r.trim()),
                None => (line, ""),
            };
            if reason.is_empty() {
                return Err(err("an exception needs a written reason after the path"));
            }
            if entries.insert(path.to_owned(), reason.to_owned()).is_some() {
                return Err(err("path listed twice"));
            }
        }
        Ok(Self { entries })
    }

    /// Reads and parses [`exceptions_path`].
    pub fn load() -> Result<Self, Box<dyn std::error::Error>> {
        Ok(Self::parse(&std::fs::read_to_string(exceptions_path())?)?)
    }

    /// The reason a corpus path is excepted, if it is.
    pub fn reason(&self, path: &str) -> Option<&str> {
        self.entries.get(path).map(String::as_str)
    }

    /// The listed corpus paths, in sorted order.
    pub fn paths(&self) -> impl Iterator<Item = &str> {
        self.entries.keys().map(String::as_str)
    }

    /// The number of entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True when there are no entries.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Classifies a corpus test's result.
    pub fn outcome(&self, path: &str, passed: bool) -> Outcome {
        match (passed, self.reason(path)) {
            (true, None) => Outcome::Passed,
            (true, Some(_)) => Outcome::UnexpectedPass,
            (false, Some(reason)) => Outcome::Excepted(reason.to_owned()),
            (false, None) => Outcome::Failed,
        }
    }
}

/// How a corpus test is reported.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The comparison passed and the path is not excepted.
    Passed,
    /// The comparison failed and the path is not excepted.
    Failed,
    /// The comparison failed and the path is excepted, for this reason.
    Excepted(String),
    /// The comparison passed but the path is excepted: the exception is
    /// no longer needed. Check 12 reports this as a failure so that the
    /// exceptions file lists only tests that fail.
    UnexpectedPass,
}

// ---------------------------------------------------------------- dumping

/// The environment variable naming a directory for images of failed
/// comparisons. Files there are overwritten, never removed, so the
/// directory may hold images from earlier runs.
pub const DUMP_DIR_VAR: &str = "SPINEXT_DUMP_DIR";

/// If `SPINEXT_DUMP_DIR` is set, writes [`dump_images`] there and returns
/// the paths written. Call it when a comparison fails.
pub fn dump_on_failure<'a, 'b>(
    name: &str,
    actual: impl Into<Image<'a>>,
    expected: impl Into<Image<'b>>,
) -> io::Result<Option<Vec<PathBuf>>> {
    match std::env::var_os(DUMP_DIR_VAR) {
        Some(dir) => dump_images(Path::new(&dir), name, actual, expected).map(Some),
        None => Ok(None),
    }
}

/// Writes `<name>.actual.png`, `<name>.expected.png` and `<name>.diff.png`
/// into `dir`, creating it if needed. Characters of `name` other than
/// ASCII letters, digits, `-`, `_` and `.` become `_`. The first two are
/// the images converted from premultiplied to straight alpha. The
/// difference image is opaque: black where the pixels are equal, and
/// otherwise red with intensity growing with the largest channel
/// difference (at least 64, so single-level differences are visible).
/// When the sizes differ, the difference image covers the overlap. An
/// image with a zero width or height is not written, since PNG cannot
/// hold it. Returns the paths written, in the order above. Files are
/// overwritten, never removed, so `dir` may hold images from earlier
/// runs; the returned list is what this call wrote.
pub fn dump_images<'a, 'b>(
    dir: &Path,
    name: &str,
    actual: impl Into<Image<'a>>,
    expected: impl Into<Image<'b>>,
) -> io::Result<Vec<PathBuf>> {
    let (a, e) = (actual.into(), expected.into());
    std::fs::create_dir_all(dir)?;
    let safe: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "-_.".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    let mut written = Vec::with_capacity(3);
    let actual_path = dir.join(format!("{safe}.actual.png"));
    if write_png(&actual_path, a.width, a.height, &unpremultiply(a.data))? {
        written.push(actual_path);
    }
    let expected_path = dir.join(format!("{safe}.expected.png"));
    if write_png(&expected_path, e.width, e.height, &unpremultiply(e.data))? {
        written.push(expected_path);
    }
    let (w, h) = (a.width.min(e.width), a.height.min(e.height));
    let mut diff = Vec::with_capacity(w as usize * h as usize * 4);
    for y in 0..h {
        for x in 0..w {
            let (pa, pe) = (a.pixel(x, y), e.pixel(x, y));
            let d = (0..4).map(|c| pa[c].abs_diff(pe[c])).max().unwrap_or(0);
            let red = if d == 0 {
                0
            } else {
                (64 + u16::from(d) * 4).min(255) as u8
            };
            diff.extend_from_slice(&[red, 0, 0, 255]);
        }
    }
    let diff_path = dir.join(format!("{safe}.diff.png"));
    if write_png(&diff_path, w, h, &diff)? {
        written.push(diff_path);
    }
    Ok(written)
}

/// Writes `image` as a PNG at `path`, converted from premultiplied to
/// straight alpha as [`dump_images`] writes its first two images, and
/// returns true; for an image with a zero width or height, which PNG
/// cannot hold, writes nothing and returns false. A file already at
/// `path` is overwritten. The directory must exist.
pub fn write_image_png<'a>(path: &Path, image: impl Into<Image<'a>>) -> io::Result<bool> {
    let image = image.into();
    write_png(path, image.width, image.height, &unpremultiply(image.data))
}

fn unpremultiply(data: &[u8]) -> Vec<u8> {
    data.as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| {
            let a = u16::from(p[3]);
            let un = |c: u8| {
                (u16::from(c) * 255 + a / 2)
                    .checked_div(a)
                    .map_or(0, |v| v.min(255) as u8)
            };
            [un(p[0]), un(p[1]), un(p[2]), p[3]]
        })
        .collect()
}

/// Writes `rgba` as a PNG at `path` and returns true, or, for an image
/// with a zero width or height, which PNG cannot hold, writes nothing and
/// returns false.
fn write_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> io::Result<bool> {
    if width == 0 || height == 0 {
        return Ok(false);
    }
    let file = std::io::BufWriter::new(std::fs::File::create(path)?);
    let mut encoder = png::Encoder::new(file, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(io::Error::other)?;
    writer.write_image_data(rgba).map_err(io::Error::other)?;
    writer.finish().map_err(io::Error::other)?;
    Ok(true)
}
