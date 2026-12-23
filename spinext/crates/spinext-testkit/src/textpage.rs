// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A page of body text (design/020 section 3): lines of [`crate::multiapp`]'s
//! prose wrapped to the page, laid out once, drawn as a [`SceneDesc`] at
//! one of three [`Placement`]s and handed out as glyph runs
//! ([`TextPage::runs`]) for renderers that place glyphs themselves.
//!
//! Text is black on a white rectangle the size of the surface. Glyphs are
//! placed by advance width with no shaping or kerning, as
//! [`crate::multiapp`] places them; a glyph's exact pen is the running sum
//! of the advances before it on its line, from the left margin.
//!
//! Line l of the page (from 0) has its baseline at margin + ascent + l ×
//! line_height, the ascent 0.75 × line_height rounded (`multiapp`'s). Without a glyph
//! count, L is the number of whole line boxes below the top margin.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use spinext_core::{Color, Fill, FillRule, Path, Point, Rect, SurfaceSize, Transform};

use crate::hash::Fnv1a64;
use crate::multiapp::text::{GLYPH_PHASES, GlyphSet, wrap};
use crate::multiapp::{CHARSET, FontError, TextSource, prose};
use crate::rng::Rng;
use crate::scene::{FillId, FrameDesc, InstanceDesc, SceneDesc, map_points};
use crate::workload::InstanceKey;

/// What a page holds and how it is laid out.
#[derive(Clone, Debug, PartialEq)]
pub struct PageConfig {
    /// The surface.
    pub size: SurfaceSize,
    /// Pixels per em.
    pub em_px: f64,
    /// Pixels from baseline to baseline.
    pub line_height: i32,
    /// The left, right and top margins, in pixels.
    pub margin: i32,
    /// L, the drawn lines: the fewest lines holding this many glyphs;
    /// `None`: as many lines as fit on the surface.
    pub glyphs: Option<usize>,
    /// Lines of text beyond L, to scroll into.
    pub extra_lines: usize,
    /// Where glyph outlines come from; [`TextSource::Font`] for glyph ids.
    pub text: TextSource,
    /// The seed of the page's prose.
    pub seed: u64,
}

/// How a page's glyphs become fills.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Placement {
    /// A fill per (glyph, x phase), placed at whole pixels; the pen
    /// rounded to the nearest 1/`phases` pixel (1, 2 or 4).
    Glyph {
        /// P: 1, 2 or 4.
        phases: u8,
    },
    /// A fill per line; pens rounded to 1/4 px.
    Line,
    /// A fill per line; pens not rounded.
    Exact,
}

/// One glyph of a run: its glyph id in the face (0 when synthetic), its
/// character and its exact pen x in surface pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RunGlyph {
    /// The glyph id in the face; 0 for a synthetic glyph.
    pub id: u16,
    /// The character.
    pub ch: char,
    /// The exact pen x.
    pub x: f64,
}

/// One line of a run: its baseline in page pixels and its glyphs, left to
/// right.
#[derive(Clone, Debug, PartialEq)]
pub struct RunLine {
    /// The baseline's y in page pixels (unscrolled).
    pub baseline: f64,
    /// The glyphs, left to right.
    pub glyphs: Vec<RunGlyph>,
}

/// A glyph of a laid-out line: its index in the glyph set (its place in
/// [`CHARSET`]), its instance's key and its exact pen from the margin.
#[derive(Clone, Copy, Debug)]
struct Laid {
    glyph: usize,
    key: InstanceKey,
    pen: f64,
}

/// What a fill of the page is, so that a fill id always names the same
/// content.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum FillKey {
    /// The white rectangle.
    Page,
    /// Glyph `glyph` at x phase `phase` of `phases`, y phase `y` of `y_phases`.
    Glyph {
        glyph: usize,
        phases: u8,
        phase: u8,
        y_phases: u8,
        y: u8,
    },
    /// Line `line` of the page, pens rounded (`Line`) or exact, without its
    /// last glyph when `cut`.
    Line {
        line: usize,
        exact: bool,
        cut: bool,
        y_phases: u8,
        y: u8,
    },
}

/// What a fill of the page draws, whatever its y phase
/// ([`TextPage::fill_kinds`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum FillKind {
    /// The white rectangle.
    Page,
    /// A glyph at an x phase: its place in the glyph set, and the phase.
    Glyph(usize, u8),
    /// A line of the page, from 0.
    Line(usize),
}

/// Instance key parts: the first names the element's kind.
const K_PAGE: u64 = 0;
const K_GLYPH: u64 = 1;
const K_LINE: u64 = 2;

fn key(parts: &[u64]) -> InstanceKey {
    let mut h = Fnv1a64::new();
    for p in parts {
        h.write(&p.to_le_bytes());
    }
    InstanceKey(h.finish())
}

/// `pen` rounded to the nearest 1/`phases` px: whole pixels and the phase.
fn quantized(pen: f64, phases: u8) -> (i32, u8) {
    let q = (pen * f64::from(phases)).round() as i64;
    (
        q.div_euclid(i64::from(phases)) as i32,
        q.rem_euclid(i64::from(phases)) as u8,
    )
}

/// A laid-out page.
#[derive(Debug)]
pub struct TextPage {
    config: PageConfig,
    set: GlyphSet,
    /// L.
    drawn: usize,
    /// Every laid-out line (L and the extra ones): its run.
    runs: Vec<RunLine>,
    /// Every laid-out line's glyphs, as its run's.
    laid: Vec<Vec<Laid>>,
    /// Whether the last drawn line's last glyph is drawn.
    typed: bool,
    /// Fills made so far, by content.
    fill_ids: HashMap<FillKey, FillId>,
    fills: BTreeMap<FillId, Arc<Fill>>,
}

impl TextPage {
    /// Loads the glyphs and lays the page out: L drawn lines and
    /// `extra_lines` more. Fails if the font cannot be loaded.
    pub fn new(config: PageConfig) -> Result<TextPage, FontError> {
        let set = GlyphSet::load(&config.text)?;
        let em = config.em_px;
        let lh = config.line_height.max(1);
        let width = f64::from(config.size.width as i32 - 2 * config.margin);
        let fit = usize::try_from((config.size.height as i32 - config.margin) / lh).unwrap_or(0);
        let glyph_count = |text: &str| text.chars().filter(|&c| c != ' ').count();
        // More prose until the text runs past the lines the page needs, so
        // that every needed line is wrapped as in a longer text. A longer
        // prose of one seed starts with a shorter one's words.
        let mut words = 256usize;
        let (lines, drawn) = loop {
            let text = prose(&mut Rng::new(config.seed), words);
            let lines = wrap(&set, &text, em, width);
            let drawn = match config.glyphs {
                None => Some(fit),
                Some(n) => {
                    let mut total = 0;
                    lines.iter().position(|(_, l)| {
                        total += glyph_count(l);
                        total >= n
                    })
                }
                .map(|k| k + 1),
            };
            match drawn {
                Some(d) if lines.len() > d + config.extra_lines => {
                    break (lines, d);
                }
                _ => words *= 2,
            }
        };
        let ascent = (f64::from(lh) * 0.75).round() as i32;
        let mut runs = Vec::new();
        let mut laid = Vec::new();
        for (l, (_, text)) in lines.iter().take(drawn + config.extra_lines).enumerate() {
            let baseline = f64::from(config.margin + ascent + l as i32 * lh);
            let mut pen = 0.0;
            let mut glyphs = Vec::new();
            let mut placed = Vec::new();
            // The pen summed as `multiapp::text::layout` sums it.
            for (char_index, c) in text.chars().enumerate() {
                if let Some(glyph) = set.glyph_of(c) {
                    glyphs.push(RunGlyph {
                        id: set.glyph(glyph).id,
                        ch: c,
                        x: f64::from(config.margin) + pen,
                    });
                    placed.push(Laid {
                        glyph,
                        key: key(&[K_GLYPH, l as u64, char_index as u64]),
                        pen,
                    });
                }
                pen += set.advance(c) * em;
            }
            runs.push(RunLine { baseline, glyphs });
            laid.push(placed);
        }
        Ok(TextPage {
            config,
            set,
            drawn,
            runs,
            laid,
            typed: true,
            fill_ids: HashMap::new(),
            fills: BTreeMap::new(),
        })
    }

    /// L, the drawn lines.
    pub fn lines(&self) -> usize {
        self.drawn
    }

    /// Pixels from baseline to baseline, as the page is laid out.
    pub fn line_height(&self) -> i32 {
        self.config.line_height.max(1)
    }

    /// The left, right and top margins, in pixels.
    pub fn margin(&self) -> i32 {
        self.config.margin
    }

    /// The lines of text beyond [`TextPage::lines`].
    pub fn extra_lines(&self) -> usize {
        self.config.extra_lines
    }

    /// What each fill made so far draws, by fill id.
    pub fn fill_kinds(&self) -> BTreeMap<FillId, FillKind> {
        let kind = |key: &FillKey| match *key {
            FillKey::Page => FillKind::Page,
            FillKey::Glyph { glyph, phase, .. } => FillKind::Glyph(glyph, phase),
            FillKey::Line { line, .. } => FillKind::Line(line),
        };
        self.fill_ids.iter().map(|(k, &id)| (id, kind(k))).collect()
    }

    /// The first drawn line at `scroll` and the lines drawn from it.
    fn window(&self, scroll: f64) -> std::ops::Range<usize> {
        let lh = f64::from(self.config.line_height.max(1));
        let first = ((scroll / lh).floor().max(0.0) as usize).min(self.runs.len());
        first..(first + self.drawn).min(self.runs.len())
    }

    /// The L drawn lines and the y to subtract from their baselines.
    pub fn runs(&self, scroll: f64) -> (&[RunLine], f64) {
        (&self.runs[self.window(scroll)], scroll)
    }

    /// The fill of `key`, made from `path` the first time.
    fn fill(&mut self, key: FillKey, path: impl FnOnce(&Self) -> Path) -> (FillId, Arc<Fill>) {
        let id = match self.fill_ids.get(&key) {
            Some(&id) => id,
            None => {
                let id = FillId(self.fills.len() as u32);
                let fill = Fill {
                    path: path(self),
                    rule: FillRule::NonZero,
                    transform: Transform::IDENTITY,
                };
                self.fills.insert(id, Arc::new(fill));
                self.fill_ids.insert(key, id);
                id
            }
        };
        (id, self.fills[&id].clone())
    }

    /// Glyph `glyph`'s outline at em scale, its pen at (dx, dy).
    fn glyph_path(&self, out: &mut Path, glyph: usize, dx: f64, dy: f64) {
        let em = self.config.em_px;
        let placed = map_points(&self.set.glyph(glyph).path, |p| {
            Point::new(p.x * em + dx, p.y * em + dy)
        });
        out.commands.extend(placed.commands);
    }

    /// Lines floor(scroll / line_height) .. + L, black on a white rectangle;
    /// scroll's fraction rounded to 1/y_phases px (1 or 4), a fill per y phase.
    /// The last of those lines is drawn without its last glyph after
    /// [`TextPage::set_typed`]`(false)`.
    pub fn scene(
        &mut self,
        p: Placement,
        scroll: f64,
        y_phases: u8,
    ) -> (SceneDesc, Vec<InstanceKey>) {
        let size = self.config.size;
        let clip = Rect::of_surface(size);
        let yp = y_phases.max(1);
        // Scroll rounded to 1/yp px, in yp-ths of a pixel.
        let s = (scroll * f64::from(yp)).round() as i64;
        let mut fills = BTreeMap::new();
        let mut frame = FrameDesc::new(size, Color::WHITE);
        let window = self.window(scroll);
        let instances = 1 + match p {
            Placement::Glyph { .. } => self.laid[window.clone()].iter().map(Vec::len).sum(),
            Placement::Line | Placement::Exact => window.len(),
        };
        frame.instances.reserve_exact(instances);
        let mut keys = Vec::with_capacity(instances);
        let mut push = |frame: &mut FrameDesc, k: InstanceKey, fill: FillId, dx, dy, color| {
            frame.instances.push(InstanceDesc {
                fill,
                dx,
                dy,
                color,
                opacity: 255,
                clip,
                group: 0,
            });
            keys.push(k);
        };

        let (w, h) = (f64::from(size.width), f64::from(size.height));
        let (id, fill) = self.fill(FillKey::Page, |_| {
            let mut path = Path::new();
            path.move_to(0.0, 0.0)
                .line_to(w, 0.0)
                .line_to(w, h)
                .line_to(0.0, h)
                .close();
            path
        });
        fills.insert(id, fill);
        push(&mut frame, key(&[K_PAGE]), id, 0, 0, Color::WHITE);

        let black = Color::new(0, 0, 0, 255);
        let margin = self.config.margin;
        // Glyph: the fill of each (glyph, x phase) this scene has met, at
        // glyph index × phases + phase. The y phase needs no index: baselines
        // are whole pixels, so every line of a scene has the same one.
        let mut met: Vec<Option<FillId>> = match p {
            Placement::Glyph { phases } => {
                vec![None; CHARSET.chars().count() * usize::from(phases)]
            }
            Placement::Line | Placement::Exact => Vec::new(),
        };
        for l in window.clone() {
            let glyphs = self.laid[l].len();
            let cut = !self.typed && l + 1 == window.end && glyphs > 0;
            let drawn = glyphs - usize::from(cut);
            // The baseline on the surface in yp-ths of a pixel: whole
            // pixels to the instance, the phase to the fill.
            let q = self.runs[l].baseline as i64 * i64::from(yp) - s;
            let dy = q.div_euclid(i64::from(yp)) as i32;
            let y = q.rem_euclid(i64::from(yp)) as u8;
            let fy = f64::from(y) / f64::from(yp);
            match p {
                Placement::Glyph { phases } => {
                    for k in 0..drawn {
                        let g = self.laid[l][k];
                        let (whole, phase) = quantized(g.pen, phases);
                        let at = g.glyph * usize::from(phases) + usize::from(phase);
                        let id = match met[at] {
                            Some(id) => id,
                            None => {
                                let fk = FillKey::Glyph {
                                    glyph: g.glyph,
                                    phases,
                                    phase,
                                    y_phases: yp,
                                    y,
                                };
                                let fx = f64::from(phase) / f64::from(phases);
                                let (id, fill) = self.fill(fk, |page| {
                                    let mut path = Path::new();
                                    page.glyph_path(&mut path, g.glyph, fx, fy);
                                    path
                                });
                                fills.insert(id, fill);
                                met[at] = Some(id);
                                id
                            }
                        };
                        push(&mut frame, g.key, id, margin + whole, dy, black);
                    }
                }
                Placement::Line | Placement::Exact => {
                    let exact = p == Placement::Exact;
                    let fk = FillKey::Line {
                        line: l,
                        exact,
                        cut,
                        y_phases: yp,
                        y,
                    };
                    let (id, fill) = self.fill(fk, |page| {
                        let mut path = Path::new();
                        for g in &page.laid[l][..drawn] {
                            let x = if exact {
                                g.pen
                            } else {
                                let (whole, phase) = quantized(g.pen, GLYPH_PHASES);
                                f64::from(whole) + f64::from(phase) / f64::from(GLYPH_PHASES)
                            };
                            page.glyph_path(&mut path, g.glyph, x, fy);
                        }
                        path
                    });
                    fills.insert(id, fill);
                    push(&mut frame, key(&[K_LINE, l as u64]), id, margin, dy, black);
                }
            }
        }
        (SceneDesc { fills, frame }, keys)
    }

    /// Whether [`TextPage::scene`] draws the last drawn line's last glyph,
    /// as it does on a new page. [`TextPage::runs`] and
    /// [`TextPage::pen_error`] hold it either way.
    pub fn set_typed(&mut self, on: bool) {
        self.typed = on;
    }

    /// The distance from each drawn glyph's exact pen to the pen `p`
    /// places it at: the maximum and the mean over the glyphs of the L
    /// drawn lines, in pixels.
    pub fn pen_error(&self, p: Placement) -> (f64, f64) {
        let phases = match p {
            Placement::Glyph { phases } => phases,
            Placement::Line => GLYPH_PHASES,
            Placement::Exact => return (0.0, 0.0),
        };
        let (mut max, mut sum, mut n) = (0.0f64, 0.0, 0usize);
        for g in self.laid[..self.drawn].iter().flatten() {
            let (whole, phase) = quantized(g.pen, phases);
            let at = f64::from(whole) + f64::from(phase) / f64::from(phases);
            let e = (g.pen - at).abs();
            max = max.max(e);
            sum += e;
            n += 1;
        }
        if n == 0 {
            (0.0, 0.0)
        } else {
            (max, sum / n as f64)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::io::Write as _;

    use spinext_core::{Color, FillRule, Path, PathCommand, Point, SurfaceSize, Transform};

    use super::{PageConfig, Placement, RunLine, TextPage};
    use crate::conformance::{REQUIRE_CORPUS_VAR, corpus_required};
    use crate::corpus::FETCH_HINT;
    use crate::hash::Fnv1a64;
    use crate::multiapp::text::{GlyphSet, layout};
    use crate::multiapp::{CHARSET, TextSource, noto_sans};
    use crate::scene::{FillId, InstanceDesc, SceneDesc};
    use crate::workload::InstanceKey;

    const BLACK: Color = Color::new(0, 0, 0, 255);
    /// Agreement of two pen or outline coordinates computed in different
    /// orders: f64 sums of values under 10^4 differ by under 10^-11, a
    /// phase step is at least 1/4.
    const EPS: f64 = 1e-9;

    /// A small page: 360 × 104, left margin 7 (odd, so a page drawn from
    /// x = 0 or from a margin of 0 is seen), line height ⌈1.43 em⌉ as
    /// `app-counts text`'s pages.
    fn config(text: TextSource, em: f64, glyphs: Option<usize>, extra_lines: usize) -> PageConfig {
        PageConfig {
            size: SurfaceSize::new(360, 104),
            em_px: em,
            line_height: (1.43 * em).ceil() as i32,
            margin: 7,
            glyphs,
            extra_lines,
            text,
            seed: 1,
        }
    }

    /// The synthetic glyphs, and Noto Sans when the corpus has it (else
    /// an error if the corpus is required).
    fn sources(test: &str) -> Vec<TextSource> {
        let mut out = vec![TextSource::Synthetic];
        match noto_sans() {
            Some(font) => out.push(TextSource::Font(font)),
            None => {
                assert!(
                    !corpus_required(),
                    "{test}: resvg corpus absent and {REQUIRE_CORPUS_VAR} is set; {FETCH_HINT}"
                );
                let _ = writeln!(
                    std::io::stderr(),
                    "{test}: Noto Sans skipped, resvg corpus absent; {FETCH_HINT}"
                );
            }
        }
        out
    }

    /// The text of a drawn line rebuilt from its run: its characters, with
    /// as many spaces between two glyphs as the pen advanced by whole
    /// spaces. Asserts on the way that the run's exact pens are the
    /// running sums of the advances from the left margin, summed in the
    /// order `layout` sums them, so a run whose pens are rounded, scaled
    /// by another em, or not from the margin fails here. Spaces in the run,
    /// if it holds them, are skipped: they place nothing.
    fn line_text(set: &GlyphSet, line: &RunLine, em: f64, margin: i32, what: &str) -> String {
        let space = set.advance(' ') * em;
        let mut text = String::new();
        let mut pen = 0.0;
        for (k, g) in line.glyphs.iter().filter(|g| g.ch != ' ').enumerate() {
            let gap = g.x - f64::from(margin) - pen;
            let spaces = (gap / space).round();
            assert!(
                k > 0 || gap.abs() < EPS,
                "{what}: the line's first glyph at {} not at the margin {margin}",
                g.x
            );
            assert!(
                spaces >= 0.0 && (gap - spaces * space).abs() < 1e-6,
                "{what}: glyph {k} {:?} at {}: {gap} px after the last glyph's advance, \
                 not a whole number of spaces of {space}",
                g.ch,
                g.x
            );
            for _ in 0..spaces as usize {
                text.push(' ');
                pen += space;
            }
            assert!(
                (g.x - f64::from(margin) - pen).abs() < EPS,
                "{what}: glyph {k} {:?}: exact pen {} against the advances' sum {}",
                g.ch,
                g.x,
                f64::from(margin) + pen
            );
            text.push(g.ch);
            pen += set.advance(g.ch) * em;
        }
        text
    }

    /// Every point of `path` (control points included) moved by (dx, dy),
    /// each with its command's kind.
    fn points(path: &Path, dx: f64, dy: f64) -> Vec<(u8, f64, f64)> {
        let mut out = Vec::new();
        for c in &path.commands {
            let (kind, pts): (u8, Vec<Point>) = match *c {
                PathCommand::MoveTo(p) => (0, vec![p]),
                PathCommand::LineTo(p) => (1, vec![p]),
                PathCommand::QuadTo(a, b) => (2, vec![a, b]),
                PathCommand::CubicTo(a, b, p) => (3, vec![a, b, p]),
                PathCommand::Close => (4, vec![]),
            };
            if pts.is_empty() {
                out.push((kind, 0.0, 0.0));
            }
            for p in pts {
                out.push((kind, p.x + dx, p.y + dy));
            }
        }
        out
    }

    /// Glyph `ch` of `set` at `em`, its pen at (x, baseline).
    fn glyph_points(
        set: &GlyphSet,
        ch: char,
        em: f64,
        x: f64,
        baseline: f64,
    ) -> Vec<(u8, f64, f64)> {
        let i = set.glyph_of(ch).expect("not a space");
        points(&set.glyph(i).path, 0.0, 0.0)
            .into_iter()
            .map(|(k, px, py)| {
                if k == 4 {
                    (k, 0.0, 0.0)
                } else {
                    (k, px * em + x, py * em + baseline)
                }
            })
            .collect()
    }

    /// The instance's outline in surface pixels.
    fn placed(scene: &SceneDesc, inst: &InstanceDesc) -> Vec<(u8, f64, f64)> {
        points(
            &scene.fills[&inst.fill].path,
            f64::from(inst.dx),
            f64::from(inst.dy),
        )
        .into_iter()
        .map(|(k, x, y)| if k == 4 { (k, 0.0, 0.0) } else { (k, x, y) })
        .collect()
    }

    fn assert_same_outline(got: &[(u8, f64, f64)], want: &[(u8, f64, f64)], what: &str) {
        assert_eq!(got.len(), want.len(), "{what}: points");
        for (n, (g, w)) in got.iter().zip(want).enumerate() {
            assert!(
                g.0 == w.0 && (g.1 - w.1).abs() < EPS && (g.2 - w.2).abs() < EPS,
                "{what}: point {n}: {g:?}, want {w:?}"
            );
        }
    }

    /// The text instances (every instance but the white rectangle),
    /// top to bottom and left to right.
    fn text_instances(scene: &SceneDesc) -> Vec<InstanceDesc> {
        let mut v: Vec<InstanceDesc> = scene
            .frame
            .instances
            .iter()
            .filter(|i| i.color != Color::WHITE)
            .copied()
            .collect();
        v.sort_by_key(|i| (i.dy, i.dx));
        v
    }

    /// Glyph { phases } for P = 1, 2, 4 draws each glyph of the runs as its
    /// outline at em scale, its pen the exact pen rounded to the nearest
    /// 1/P px; at P = 4 that pen is `multiapp`'s `layout` of the line's
    /// text (x and phase, from the margin), the Must pass of design/020's
    /// step a2. Each (glyph, x phase) is one fill, shared by its
    /// instances. Synthetic glyphs and Noto Sans, at 10 and 14 px.
    ///
    /// Catches: a phase off by one or taken by truncation (a pen a phase
    /// or up to a phase away); a fill per instance (no sharing) or one
    /// fill for every phase of a glyph; pens from x = 0 instead of the
    /// margin, or not restarted at each line; a glyph scaled by another
    /// em; P ignored (always 4).
    #[test]
    fn glyph_pens_equal_multiapp_layout() {
        for source in sources("glyph_pens_equal_multiapp_layout") {
            let set = GlyphSet::load(&source).expect("glyphs");
            for em in [10.0, 14.0] {
                for phases in [1u8, 2, 4] {
                    let what = format!("{source:?} em {em} Glyph {{ phases: {phases} }}");
                    let cfg = config(source.clone(), em, None, 0);
                    let margin = cfg.margin;
                    let mut page = TextPage::new(cfg).expect("page");
                    let (scene, _) = page.scene(Placement::Glyph { phases }, 0.0, 1);
                    let (runs, y) = page.runs(0.0);
                    assert_eq!(y, 0.0, "{what}");
                    let text = text_instances(&scene);
                    let mut it = text.iter();
                    let mut fill_of: BTreeMap<(char, u64), FillId> = BTreeMap::new();
                    let p = f64::from(phases);
                    for (l, line) in runs.iter().enumerate() {
                        let s = line_text(&set, line, em, margin, &what);
                        let (laid, _) = layout(&set, &s, em, 0);
                        let glyphs: Vec<_> = line.glyphs.iter().filter(|g| g.ch != ' ').collect();
                        assert_eq!(laid.len(), glyphs.len(), "{what} line {l}");
                        for (k, (g, lg)) in glyphs.iter().zip(&laid).enumerate() {
                            let pen = if phases == 4 {
                                f64::from(lg.x) + f64::from(lg.phase) / 4.0
                            } else {
                                ((g.x - f64::from(margin)) * p).round() / p
                            };
                            let x = f64::from(margin) + pen;
                            let inst = it.next().unwrap_or_else(|| {
                                panic!("{what}: line {l} glyph {k}: no instance left")
                            });
                            assert_eq!(inst.color, BLACK, "{what}");
                            let w = glyph_points(&set, g.ch, em, x, line.baseline);
                            assert_same_outline(
                                &placed(&scene, inst),
                                &w,
                                &format!("{what} line {l} glyph {k} {:?}", g.ch),
                            );
                            let phase = (pen.fract() * p).round() as u64;
                            let f = *fill_of.entry((g.ch, phase)).or_insert(inst.fill);
                            assert_eq!(f, inst.fill, "{what}: {:?} phase {phase}", g.ch);
                        }
                    }
                    assert!(
                        it.next().is_none(),
                        "{what}: instances beyond the runs' glyphs"
                    );
                    let distinct: BTreeSet<FillId> = fill_of.values().copied().collect();
                    assert_eq!(
                        distinct.len(),
                        fill_of.len(),
                        "{what}: two (glyph, phase) pairs share a fill"
                    );
                }
            }
        }
    }

    /// Line draws each drawn line as one fill: its glyphs at `layout`'s
    /// pens (rounded to 1/4 px), from the margin, at the run's baseline;
    /// one instance a line.
    ///
    /// Catches: exact pens in the Line fill (Exact's); pens rounded to
    /// 1/P with P not 4; a line's glyphs from x = 0; a fill per glyph.
    #[test]
    fn line_pens_equal_multiapp_layout() {
        for source in sources("line_pens_equal_multiapp_layout") {
            let set = GlyphSet::load(&source).expect("glyphs");
            for em in [10.0, 14.0] {
                let what = format!("{source:?} em {em} Line");
                let cfg = config(source.clone(), em, None, 0);
                let margin = cfg.margin;
                let mut page = TextPage::new(cfg).expect("page");
                let lines = page.lines();
                let (scene, _) = page.scene(Placement::Line, 0.0, 1);
                let (runs, _) = page.runs(0.0);
                let text = text_instances(&scene);
                assert_eq!(runs.len(), lines, "{what}");
                assert_eq!(text.len(), lines, "{what}: one instance a line");
                for (l, (line, inst)) in runs.iter().zip(&text).enumerate() {
                    let s = line_text(&set, line, em, margin, &what);
                    let (laid, _) = layout(&set, &s, em, 0);
                    let mut want = Vec::new();
                    for lg in &laid {
                        let ch = s.chars().nth(lg.char_index).expect("a character");
                        let x = f64::from(margin) + f64::from(lg.x) + f64::from(lg.phase) / 4.0;
                        want.extend(glyph_points(&set, ch, em, x, line.baseline));
                    }
                    assert_eq!(inst.color, BLACK, "{what}");
                    assert_same_outline(&placed(&scene, inst), &want, &format!("{what} line {l}"));
                }
            }
        }
    }

    /// Exact draws each drawn line as one fill with its glyphs at the
    /// runs' exact pens, unrounded. The page has pens off the quarter
    /// grid, so Exact is not Line here.
    ///
    /// Catches: Exact's pens rounded (to 1/4 px, as Line's); Exact drawn
    /// per glyph.
    #[test]
    fn exact_pens_are_the_runs() {
        for source in sources("exact_pens_are_the_runs") {
            let set = GlyphSet::load(&source).expect("glyphs");
            let what = format!("{source:?} em 14 Exact");
            let cfg = config(source.clone(), 14.0, None, 0);
            let margin = cfg.margin;
            let mut page = TextPage::new(cfg).expect("page");
            let (scene, _) = page.scene(Placement::Exact, 0.0, 1);
            let (runs, _) = page.runs(0.0);
            let text = text_instances(&scene);
            assert_eq!(text.len(), runs.len(), "{what}: one instance a line");
            let mut off_grid = 0;
            for (l, (line, inst)) in runs.iter().zip(&text).enumerate() {
                let _ = line_text(&set, line, 14.0, margin, &what);
                let mut want = Vec::new();
                for g in line.glyphs.iter().filter(|g| g.ch != ' ') {
                    let q = (g.x - f64::from(margin)) * 4.0;
                    if (q - q.round()).abs() > 1e-6 {
                        off_grid += 1;
                    }
                    want.extend(glyph_points(&set, g.ch, 14.0, g.x, line.baseline));
                }
                assert_eq!(inst.color, BLACK, "{what}");
                assert_same_outline(&placed(&scene, inst), &want, &format!("{what} line {l}"));
            }
            assert!(off_grid > 0, "{what}: every pen on the quarter grid");
        }
    }

    /// The pen error at P = 1, 2, 4 is at most 1/(2P) px, and is the
    /// maximum and mean over the drawn glyphs of |pen − round(pen P)/P|,
    /// computed here from the runs; Line's is Glyph { 4 }'s; Exact's is 0.
    /// The page (no extra lines) has enough glyphs that the maximum is
    /// over 0.4/P, near its bound.
    ///
    /// Catches: a truncated phase (error up to 1/P); the error in phases
    /// instead of pixels; a mean over lines instead of glyphs; Line's
    /// error computed at another P; a constant 0.
    #[test]
    fn pen_error_is_at_most_half_a_phase() {
        for source in sources("pen_error_is_at_most_half_a_phase") {
            for em in [10.0, 14.0, 28.0] {
                let what = format!("{source:?} em {em}");
                let cfg = config(source.clone(), em, None, 0);
                let margin = f64::from(cfg.margin);
                let page = TextPage::new(cfg).expect("page");
                let (runs, _) = page.runs(0.0);
                let pens: Vec<f64> = runs
                    .iter()
                    .flat_map(|l| l.glyphs.iter().filter(|g| g.ch != ' '))
                    .map(|g| g.x - margin)
                    .collect();
                assert!(pens.len() > 30, "{what}: {} glyphs", pens.len());
                for phases in [1u8, 2, 4] {
                    let p = f64::from(phases);
                    let errs: Vec<f64> = pens
                        .iter()
                        .map(|&x| (x - (x * p).round() / p).abs())
                        .collect();
                    let max = errs.iter().copied().fold(0.0, f64::max);
                    let mean = errs.iter().sum::<f64>() / errs.len() as f64;
                    let (got_max, got_mean) = page.pen_error(Placement::Glyph { phases });
                    let w = format!("{what} P {phases}: (max, mean) ({got_max}, {got_mean})");
                    assert!(got_max <= 0.5 / p + 1e-12, "{w}");
                    assert!(got_max > 0.4 / p, "{w}: the page's maximum {max}");
                    assert!(
                        (got_max - max).abs() < EPS && (got_mean - mean).abs() < EPS,
                        "{w}: want ({max}, {mean})"
                    );
                }
                assert_eq!(
                    page.pen_error(Placement::Line),
                    page.pen_error(Placement::Glyph { phases: 4 }),
                    "{what}"
                );
                assert_eq!(page.pen_error(Placement::Exact), (0.0, 0.0), "{what}");
            }
        }
    }

    /// With `glyphs: Some(n)`, L is the fewest lines holding n glyphs:
    /// the runs' L lines hold at least n glyphs and the first L − 1
    /// fewer. `runs(scroll)` gives lines floor(scroll / line_height) on,
    /// L of them while the page has them (`extra_lines` 3 here); the
    /// baselines are the page's, the y to subtract is not 0.
    ///
    /// Catches: L counted in characters (spaces included) or as the lines
    /// holding at most n glyphs; `runs` starting at line 0 whatever the
    /// scroll; extra lines not laid out.
    #[test]
    fn glyphs_give_the_fewest_lines() {
        for source in sources("glyphs_give_the_fewest_lines") {
            for n in [1usize, 60, 130] {
                let what = format!("{source:?} glyphs {n}");
                let cfg = config(source.clone(), 10.0, Some(n), 3);
                let lh = f64::from(cfg.line_height);
                let page = TextPage::new(cfg).expect("page");
                let lines = page.lines();
                let (runs, _) = page.runs(0.0);
                assert_eq!(runs.len(), lines, "{what}");
                let count = |l: &RunLine| l.glyphs.iter().filter(|g| g.ch != ' ').count();
                let total: usize = runs.iter().map(count).sum();
                let last = runs.last().map_or(0, count);
                assert!(
                    total >= n && total - last < n,
                    "{what}: {lines} lines hold {total}, the last {last}"
                );
                let first: Vec<RunLine> = runs.to_vec();
                let (scrolled, y) = page.runs(2.0 * lh + 0.5);
                assert_eq!(scrolled.len(), lines, "{what}");
                assert_eq!(y, 2.0 * lh + 0.5, "{what}");
                if lines > 2 {
                    assert_eq!(scrolled[0], first[2], "{what}");
                }
                assert!(scrolled[0].baseline > first[0].baseline, "{what}");
            }
        }
    }

    /// A scene is black text on one white rectangle: the rectangle is the
    /// bottom instance; every other instance is black, opaque; one key an
    /// instance, no two equal; every fill named is in the scene. At every
    /// placement.
    ///
    /// Catches: text without its page (no rectangle, or over it); keys
    /// missing or repeated (`keyed_damage` would follow the wrong
    /// instance).
    #[test]
    fn scene_is_black_text_on_a_white_rectangle() {
        let mut page = TextPage::new(config(TextSource::Synthetic, 14.0, None, 0)).expect("page");
        for p in [
            Placement::Glyph { phases: 1 },
            Placement::Glyph { phases: 4 },
            Placement::Line,
            Placement::Exact,
        ] {
            let (scene, keys) = page.scene(p, 0.0, 1);
            let inst = &scene.frame.instances;
            assert!(inst.len() > 1, "{p:?}");
            assert_eq!(inst[0].color, Color::WHITE, "{p:?}");
            assert!(
                inst[1..]
                    .iter()
                    .all(|i| i.color == BLACK && i.opacity == 255),
                "{p:?}"
            );
            assert_eq!(keys.len(), inst.len(), "{p:?}");
            assert_eq!(
                keys.iter().collect::<BTreeSet<_>>().len(),
                keys.len(),
                "{p:?}"
            );
            assert!(
                inst.iter().all(|i| scene.fills.contains_key(&i.fill)),
                "{p:?}"
            );
        }
    }

    /// A glyph's id is its index in the font's face (`ttf_parser`'s
    /// `glyph_index`), in the glyph set and in the runs; 0 for every
    /// synthetic glyph.
    ///
    /// Catches: the id left 0 for a font; the id taken as the glyph's
    /// position in `CHARSET` (the set's own index); the runs' ids not the
    /// set's.
    #[test]
    fn glyph_ids_are_the_faces() {
        let synthetic = GlyphSet::synthetic();
        for c in CHARSET.chars() {
            let i = synthetic.glyph_of(c).expect("a glyph");
            assert_eq!(synthetic.glyph(i).id, 0, "synthetic {c:?}");
        }
        let page = TextPage::new(config(TextSource::Synthetic, 14.0, None, 0)).expect("page");
        assert!(
            page.runs(0.0)
                .0
                .iter()
                .flat_map(|l| &l.glyphs)
                .all(|g| g.id == 0)
        );

        for source in sources("glyph_ids_are_the_faces") {
            let TextSource::Font(path) = &source else {
                continue;
            };
            let data = std::fs::read(path).expect("the font");
            let face = ttf_parser::Face::parse(&data, 0).expect("a face");
            let id = |c: char| face.glyph_index(c).expect("in the face").0;
            let set = GlyphSet::load(&source).expect("glyphs");
            for c in CHARSET.chars() {
                let i = set.glyph_of(c).expect("a glyph");
                assert_eq!(set.glyph(i).id, id(c), "{c:?}");
                assert_ne!(id(c), 0, "{c:?}");
            }
            let page = TextPage::new(config(source.clone(), 14.0, None, 0)).expect("page");
            let (runs, _) = page.runs(0.0);
            let mut n = 0;
            for g in runs.iter().flat_map(|l| &l.glyphs).filter(|g| g.ch != ' ') {
                assert_eq!(g.id, id(g.ch), "{:?}", g.ch);
                n += 1;
            }
            assert!(n > 0);
        }
    }

    /// Every value of a scene and its keys as one number: the surface, the
    /// background and the damage; each fill's id, outline (exact `f64`
    /// bits) and rule in id order; each instance and its key in order.
    fn digest(scene: &SceneDesc, keys: &[InstanceKey]) -> u64 {
        let mut h = Fnv1a64::new();
        let mut put = |v: i64| h.write(&v.to_le_bytes());
        let f = &scene.frame;
        let color = |c: Color| i64::from(u32::from_le_bytes([c.r, c.g, c.b, c.a]));
        put(i64::from(f.size.width));
        put(i64::from(f.size.height));
        put(color(f.background));
        put(f.groups.len() as i64);
        for r in &f.damage {
            for v in [r.x0, r.y0, r.x1, r.y1] {
                put(i64::from(v));
            }
        }
        for (id, fill) in &scene.fills {
            put(i64::from(id.0));
            put(i64::from(fill.rule == FillRule::NonZero));
            assert_eq!(fill.transform, Transform::IDENTITY);
            for (kind, x, y) in points(&fill.path, 0.0, 0.0) {
                put(i64::from(kind));
                put(x.to_bits() as i64);
                put(y.to_bits() as i64);
            }
        }
        for (i, k) in f.instances.iter().zip(keys) {
            put(i64::from(i.fill.0));
            let c = i.clip;
            for v in [i.dx, i.dy, c.x0, c.y0, c.x1, c.y1] {
                put(i64::from(v));
            }
            put(color(i.color));
            put(i64::from(i.opacity));
            put(i64::from(i.group));
            put(k.0 as i64);
        }
        h.finish()
    }

    /// a4b: the scenes of one small page (synthetic glyphs, 360 × 104 at
    /// 14 px), one after another, are the values recorded from the first
    /// implementation of [`TextPage::scene`], which looked every glyph's
    /// fill up in ordered maps: at Glyph with 4 and 2 phases, Line and
    /// Exact; typed on and off; at scroll 0 and at a scroll of one line and
    /// 0.25 px with 4 y phases; then the first scene again. Each is given
    /// as its instances, its fills and [`digest`], ids included, so the
    /// order fills are first seen in is pinned too.
    ///
    /// Catches: a table that mixes two phases of a glyph, or two glyphs; a
    /// table kept from a scene of another y phase or another P; a key, an
    /// id or the order of instances changed.
    #[test]
    fn scenes_are_the_recorded_values() {
        let mut page =
            TextPage::new(config(TextSource::Synthetic, 14.0, Some(120), 2)).expect("page");
        let mut got = Vec::new();
        let placements = [
            Placement::Glyph { phases: 4 },
            Placement::Glyph { phases: 2 },
            Placement::Line,
            Placement::Exact,
        ];
        let mut record = |page: &mut TextPage, p, scroll, y_phases| {
            let (scene, keys) = page.scene(p, scroll, y_phases);
            assert_eq!(scene.frame.instances.len(), keys.len());
            got.push((keys.len(), scene.fills.len(), digest(&scene, &keys)));
        };
        for p in placements {
            for (scroll, y_phases) in [(0.0, 1), (21.25, 4)] {
                for typed in [true, false] {
                    page.set_typed(typed);
                    record(&mut page, p, scroll, y_phases);
                }
            }
        }
        page.set_typed(true);
        record(&mut page, placements[0], 0.0, 1);
        let want: [(usize, usize, u64); 17] = [
            (129, 65, 0x283e_9326_e78e_d91a),
            (128, 65, 0xc3dd_f2dc_a274_606c),
            (127, 68, 0x2ab4_6180_be00_ac96),
            (126, 68, 0xcdc6_ad81_3d0a_4e47),
            (129, 43, 0x28c6_0ea3_6f8b_b107),
            (128, 43, 0x94df_31cc_78ca_863e),
            (127, 45, 0x4159_230b_654b_e0ec),
            (126, 45, 0x604b_5627_1feb_f25b),
            (4, 4, 0x9e68_03cc_2ce4_1f89),
            (4, 4, 0x74d2_fca4_cd27_7be7),
            (4, 4, 0x8082_0440_38bc_4dbe),
            (4, 4, 0x76b7_44c6_43dd_8790),
            (4, 4, 0xf929_fd55_f6e6_4f8a),
            (4, 4, 0x3984_751a_ee22_344a),
            (4, 4, 0x6ccd_a30e_dcbe_5056),
            (4, 4, 0x709a_283a_2c84_3639),
            (129, 65, 0x283e_9326_e78e_d91a),
        ];
        assert_eq!(got, want);
    }
}
