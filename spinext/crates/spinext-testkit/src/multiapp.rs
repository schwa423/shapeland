// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Plausible multi-app content: a system UI, a launcher and several app
//! windows composited into one scene, with text, and frame sequences of
//! typical interactions on it.
//!
//! [`MultiApp`] holds the state of such a desktop and turns it into a
//! [`SceneDesc`] each frame. Layout, bottom to top:
//!
//! - a wallpaper of a few large curved shapes (root group);
//! - a launcher (one group): a grid of icons, each a rounded rectangle
//!   with a symbol of a few curves and a one-word label;
//! - app windows (one group each), overlapping: an opaque background
//!   rectangle whose bounds clip everything in the window, a title bar
//!   with text and three buttons, and content of a [`WindowKind`]: a
//!   scrolling document, a scrolling list, or a form;
//! - a system UI (one group): a status bar with a clock and small icons,
//!   and a dock.
//!
//! Text is glyph outlines placed by advance width ([`TextSource`]), turned
//! into fills as [`Granularity`] says. Content outside its window's
//! content area is left out of the frame, as a real toolkit would cull it.
//!
//! [`MultiApp::record`] plays [`Interaction`]s, in parallel within a
//! [`Phase`] and phases in series, into a [`Recording`]: a
//! [`Sequence`] whose damage follows [`crate::generate`]'s rule (computed
//! by [`keyed_damage`]), and an [`InstanceKey`] for every instance of
//! every frame, for [`crate::workload::analyze`].

mod text;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;

use spinext_core::{
    Color, Fill, FillRule, Group, Path, PathCommand, Point, Rect, SurfaceSize, Transform,
};

pub use text::{CHARSET, FontError, TextSource};
use text::{GlyphSet, ellipse, layout, rect as rect_path, wrap};

use crate::conformance::Rng;
use crate::generate::{Sequence, Step, StepKind};
use crate::scene::{
    FillId, FrameDesc, InstanceDesc, SceneDesc, fill_bounds, intersect, premultiply,
};
use crate::workload::{InstanceKey, keyed_damage};

/// How text becomes fills.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Granularity {
    /// One fill per (glyph, size, horizontal phase), with 4 phases: the
    /// glyph's x position rounded to a quarter pixel, the fraction folded
    /// into the path. Every occurrence is an instance of the shared fill
    /// at a whole-pixel offset.
    Glyph,
    /// One fill per line of text holding all its glyph outlines.
    Line,
    /// One fill per paragraph.
    Paragraph,
}

impl Granularity {
    /// Every granularity.
    pub const ALL: [Self; 3] = [Self::Glyph, Self::Line, Self::Paragraph];
}

/// What a window shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WindowKind {
    /// A scrolling text document of paragraphs, the first a heading.
    Document,
    /// A scrolling list of rows, each an icon, two lines of text and a
    /// separator.
    List,
    /// A form: labels, text fields and buttons.
    Form,
}

/// What a fill of a [`MultiApp`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FillRole {
    /// A shape: wallpaper, icon, rectangle, cursor.
    Shape,
    /// One glyph ([`Granularity::Glyph`]).
    Glyph,
    /// One line of text ([`Granularity::Line`], or a one-line run).
    Line,
    /// A paragraph of several lines ([`Granularity::Paragraph`]).
    Paragraph,
}

/// What [`MultiApp::new`] builds.
#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    /// The surface size.
    pub size: SurfaceSize,
    /// The number of app windows; kinds cycle document, list, form.
    pub windows: usize,
    /// Scales the amount of text: paragraphs per document, words per
    /// paragraph and per list row. 1.0 is typical.
    pub text_density: f64,
    /// Where glyph outlines come from.
    pub text: TextSource,
    /// How text becomes fills.
    pub granularity: Granularity,
    /// The seed of every random choice.
    pub seed: u64,
}

impl Default for Config {
    /// 1280 × 800, three windows, density 1, synthetic glyphs, one fill
    /// per glyph, seed 1.
    fn default() -> Self {
        Self {
            size: SurfaceSize::new(1280, 800),
            windows: 3,
            text_density: 1.0,
            text: TextSource::Synthetic,
            granularity: Granularity::Glyph,
            seed: 1,
        }
    }
}

/// Noto Sans Regular from the fetched resvg corpus, if present.
pub fn noto_sans() -> Option<PathBuf> {
    let path = crate::corpus::corpus_tests_dir().join("../fonts/NotoSans-Regular.ttf");
    path.is_file().then_some(path)
}

/// One change to the desktop, applied once per frame of its [`Phase`].
/// Windows are numbered bottom to top from 0. An interaction that does not
/// apply to a window (scrolling a form that fits, typing into a list)
/// changes nothing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Interaction {
    /// Scrolls a window's content by `pixels` whole pixels per frame
    /// (positive reveals content further down), within the content.
    Scroll {
        /// The window.
        window: usize,
        /// Pixels per frame.
        pixels: i32,
    },
    /// Scrolls a window's content by `distance` pixels over the phase with
    /// an ease-in-out curve; each frame's step is whole pixels and steps
    /// vary.
    ScrollEased {
        /// The window.
        window: usize,
        /// Pixels over the whole phase.
        distance: i32,
    },
    /// Scrolls by `pixels` per frame, rounded to 1/64 pixel, so shapes
    /// land at fractional positions and need new fills. Text baselines
    /// stay on whole pixels.
    ScrollFractional {
        /// The window.
        window: usize,
        /// Pixels per frame.
        pixels: f64,
    },
    /// Moves a window by whole pixels per frame.
    Drag {
        /// The window.
        window: usize,
        /// Pixels per frame, x.
        dx: i32,
        /// Pixels per frame, y.
        dy: i32,
    },
    /// Shows or hides the text cursor (its opacity becomes 0 or 255).
    BlinkCursor,
    /// Gives a document or form window the focus and types `chars`
    /// characters per frame at the end of its typing paragraph or focused
    /// field.
    Type {
        /// The window.
        window: usize,
        /// Characters per frame.
        chars: usize,
    },
    /// Changes a window group's opacity linearly to `to` over the phase.
    Fade {
        /// The window.
        window: usize,
        /// The final opacity.
        to: u8,
    },
    /// Moves a highlight (a colour change) to the next visible list row,
    /// form button or title-bar button.
    Highlight {
        /// The window.
        window: usize,
    },
    /// Advances the status-bar clock by a minute.
    Clock,
    /// Changes nothing.
    Idle,
}

impl Interaction {
    fn step_kind(self) -> StepKind {
        match self {
            Self::Scroll { .. } | Self::ScrollEased { .. } | Self::Drag { .. } => {
                StepKind::MoveWhole
            }
            Self::ScrollFractional { .. } => StepKind::MoveFraction,
            Self::BlinkCursor => StepKind::Opacity,
            Self::Type { .. } | Self::Clock => StepKind::ReplaceFill,
            Self::Fade { .. } => StepKind::GroupOpacity,
            Self::Highlight { .. } => StepKind::Recolor,
            Self::Idle => StepKind::Nothing,
        }
    }
}

/// Interactions applied together for a number of frames.
#[derive(Clone, Debug, PartialEq)]
pub struct Phase {
    /// Applied in order every frame.
    pub interactions: Vec<Interaction>,
    /// Frames (sequence steps) in the phase.
    pub frames: usize,
}

impl Phase {
    /// One interaction for `frames` frames.
    pub fn new(interaction: Interaction, frames: usize) -> Self {
        Self {
            interactions: vec![interaction],
            frames,
        }
    }
}

/// A recorded sequence with the keys of its instances.
#[derive(Clone, Debug, PartialEq)]
pub struct Recording {
    /// The frames. Step kinds name the first interaction of the phase.
    pub sequence: Sequence,
    /// `keys[f][k]` is the key of instance k of frame f.
    pub keys: Vec<Vec<InstanceKey>>,
}

// -------------------------------------------------------------- the model

const TITLE_H: i32 = 28;
const MARGIN: i32 = 20;
const ROW_H: i32 = 56;
const FIELD_H: i32 = 64;
const BODY: TextStyle = TextStyle {
    size: 14,
    line_height: 20,
};
const HEADING: TextStyle = TextStyle {
    size: 22,
    line_height: 30,
};
const PARA_GAP: i32 = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TextStyle {
    size: u32,
    line_height: i32,
}

impl TextStyle {
    const fn single(size: u32) -> Self {
        Self {
            size,
            line_height: size as i32 + 6,
        }
    }

    fn ascent(self) -> i32 {
        (f64::from(self.line_height) * 0.75).round() as i32
    }
}

const INK: Color = Color::new(30, 30, 34, 255);
const GREY: Color = Color::new(110, 110, 118, 255);
const RULE: Color = Color::new(220, 220, 224, 255);
const PAPER: Color = Color::new(250, 250, 250, 255);
const BAR: Color = Color::new(232, 232, 236, 255);
const HIGHLIGHT: Color = Color::new(200, 222, 250, 255);
const PALETTE: [Color; 6] = [
    Color::new(230, 80, 70, 255),
    Color::new(240, 170, 40, 255),
    Color::new(70, 170, 90, 255),
    Color::new(50, 120, 220, 255),
    Color::new(150, 90, 210, 255),
    Color::new(30, 160, 170, 255),
];

#[derive(Clone, Debug, PartialEq)]
struct Blob {
    cx: f64,
    cy: f64,
    radii: Vec<f64>,
    color: Color,
}

#[derive(Clone, Debug, PartialEq)]
struct Icon {
    x: i32,
    y: i32,
    size: i32,
    color: Color,
    symbol: u8,
    label: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
struct Row {
    primary: String,
    secondary: String,
    color: Color,
    symbol: u8,
}

#[derive(Clone, Debug, PartialEq)]
struct Window {
    kind: WindowKind,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    title: String,
    accent: Color,
    opacity: u8,
    /// Content scroll in pixels, a multiple of 1/64.
    scroll: f64,
    highlight: Option<usize>,
    paragraphs: Vec<String>,
    typing_para: usize,
    rows: Vec<Row>,
    fields: Vec<(String, String)>,
    buttons: Vec<String>,
}

impl Window {
    fn rect(&self) -> Rect {
        Rect::new(self.x, self.y, self.x + self.w, self.y + self.h)
    }

    fn content(&self) -> Rect {
        Rect::new(self.x, self.y + TITLE_H, self.x + self.w, self.y + self.h)
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Model {
    background: Color,
    wallpaper: Vec<Blob>,
    launcher: Vec<Icon>,
    windows: Vec<Window>,
    dock: Vec<Icon>,
    focus: Option<usize>,
    cursor_on: bool,
    /// Minutes since midnight.
    clock: u32,
    typing: Vec<char>,
    typed: usize,
}

// ------------------------------------------------------------ random text

fn uniform(rng: &mut Rng, lo: f64, hi: f64) -> f64 {
    lo + (hi - lo) * ((rng.next_u64() >> 11) as f64 / (1u64 << 53) as f64)
}

fn word(rng: &mut Rng) -> String {
    const C: &[u8] = b"bcdfghklmnprstvwz";
    const V: &[u8] = b"aeiou";
    let syllables = 1 + rng.below(3);
    let mut w = String::new();
    for _ in 0..syllables {
        w.push(C[rng.below(C.len())] as char);
        w.push(V[rng.below(V.len())] as char);
        if rng.below(3) == 0 {
            w.push(C[rng.below(C.len())] as char);
        }
    }
    w
}

fn capitalized(w: &str) -> String {
    let mut c = w.chars();
    c.next()
        .map(|f| f.to_ascii_uppercase().to_string() + c.as_str())
        .unwrap_or_default()
}

/// `words` words of sentences, capitalized and ending in full stops, with
/// some commas.
fn prose(rng: &mut Rng, words: usize) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut in_sentence = 0;
    let mut sentence_len = 4 + rng.below(10);
    for i in 0..words.max(1) {
        let mut w = word(rng);
        if in_sentence == 0 {
            w = capitalized(&w);
        }
        in_sentence += 1;
        if in_sentence == sentence_len || i + 1 == words.max(1) {
            w.push('.');
            in_sentence = 0;
            sentence_len = 4 + rng.below(10);
        } else if rng.below(9) == 0 {
            w.push(',');
        }
        out.push(w);
    }
    out.join(" ")
}

fn scaled(n: f64, density: f64) -> usize {
    (n * density).round().max(1.0) as usize
}

fn build_model(config: &Config, glyphs: &GlyphSet) -> Model {
    let mut rng = Rng::new(config.seed);
    let (sw, sh) = (config.size.width as i32, config.size.height as i32);
    let (w, h) = (f64::from(sw), f64::from(sh));
    let density = config.text_density.max(0.0);

    let background = Color::new(24, 40, 72, 255);
    let wallpaper = (0..4)
        .map(|_| Blob {
            cx: uniform(&mut rng, 0.0, w),
            cy: uniform(&mut rng, 0.0, h),
            radii: (0..6)
                .map(|_| uniform(&mut rng, 0.2, 0.45) * w.max(h))
                .collect(),
            color: premultiply([
                rng.range(40, 120) as u8,
                rng.range(60, 140) as u8,
                rng.range(120, 220) as u8,
                rng.range(90, 200) as u8,
            ]),
        })
        .collect();

    // Launcher grid, centred.
    let cols = (sw / 120).clamp(1, 6);
    let rows = 3;
    let (gx, gy) = ((sw - cols * 120) / 2 + 28, (sh / 6).max(40));
    let mut launcher = Vec::new();
    for r in 0..rows {
        for c in 0..cols {
            launcher.push(Icon {
                x: gx + c * 120,
                y: gy + r * 110,
                size: 64,
                color: PALETTE[rng.below(PALETTE.len())],
                symbol: rng.below(6) as u8,
                label: Some(capitalized(&word(&mut rng))),
            });
        }
    }

    // Windows, spread across the surface so that neighbours overlap.
    let n = config.windows;
    let ww = ((w * 0.45) as i32).max(200).min(sw);
    let wh = ((h * 0.72) as i32).max(140).min(sh - 30);
    let span = (sw - ww).max(0);
    let mut windows = Vec::new();
    for i in 0..n {
        let kind = [WindowKind::Document, WindowKind::List, WindowKind::Form][i % 3];
        let x = if n > 1 {
            span * i as i32 / (n as i32 - 1)
        } else {
            span / 2
        } + rng.range(-12, 12) as i32;
        let y = 36 + rng.range(0, i64::from((sh - wh - 40).max(0))) as i32;
        let title = match kind {
            WindowKind::Document => "Notes",
            WindowKind::List => "Inbox",
            WindowKind::Form => "Settings",
        };
        let mut win = Window {
            kind,
            x: x.clamp(0, span),
            y,
            w: ww,
            h: wh,
            title: format!("{title} - {}", capitalized(&word(&mut rng))),
            accent: PALETTE[rng.below(PALETTE.len())],
            opacity: 255,
            scroll: 0.0,
            highlight: None,
            paragraphs: Vec::new(),
            typing_para: 0,
            rows: Vec::new(),
            fields: Vec::new(),
            buttons: Vec::new(),
        };
        match kind {
            WindowKind::Document => {
                let heading = (2..5).map(|_| word(&mut rng)).collect::<Vec<_>>();
                win.paragraphs.push(capitalized(&heading.join(" ")));
                for _ in 0..scaled(10.0, density) {
                    let words = scaled(rng.range(25, 70) as f64, density);
                    win.paragraphs.push(prose(&mut rng, words));
                }
                win.typing_para = 1.min(win.paragraphs.len() - 1);
            }
            WindowKind::List => {
                let width = f64::from(ww - 64 - MARGIN);
                for _ in 0..30 {
                    let primary = format!(
                        "{} {}",
                        capitalized(&word(&mut rng)),
                        capitalized(&word(&mut rng))
                    );
                    let mut secondary = prose(&mut rng, scaled(10.0, density));
                    while glyphs.width(&secondary, 12.0) > width {
                        match secondary.rfind(' ') {
                            Some(i) => secondary.truncate(i),
                            None => break,
                        }
                    }
                    win.rows.push(Row {
                        primary,
                        secondary,
                        color: PALETTE[rng.below(PALETTE.len())],
                        symbol: rng.below(6) as u8,
                    });
                }
            }
            WindowKind::Form => {
                for _ in 0..6 {
                    let label = capitalized(&word(&mut rng));
                    let value = (0..scaled(2.0, density))
                        .map(|_| word(&mut rng))
                        .collect::<Vec<_>>()
                        .join(" ");
                    win.fields.push((label, value));
                }
                win.buttons = vec!["Cancel".into(), "Apply".into(), "Save".into()];
            }
        }
        windows.push(win);
    }

    let dock_n = 8.min((sw - 40) / 64).max(1);
    let dock_x = (sw - dock_n * 64) / 2;
    let dock = (0..dock_n)
        .map(|i| Icon {
            x: dock_x + i * 64 + 8,
            y: sh - 60,
            size: 48,
            color: PALETTE[rng.below(PALETTE.len())],
            symbol: rng.below(6) as u8,
            label: None,
        })
        .collect();

    let focus = windows
        .iter()
        .rposition(|w| matches!(w.kind, WindowKind::Document | WindowKind::Form));
    let typing: Vec<char> = (0..400)
        .map(|_| word(&mut rng))
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .collect();
    Model {
        background,
        wallpaper,
        launcher,
        windows,
        dock,
        focus,
        cursor_on: true,
        clock: 9 * 60 + 41,
        typing,
        typed: 0,
    }
}

// --------------------------------------------------------------- shapes

/// A rounded rectangle [x0, x1] × [y0, y1] with corner radius r.
fn rounded(path: &mut Path, x0: f64, y0: f64, x1: f64, y1: f64, r: f64, clockwise: bool) {
    let k = 0.552_284_749_8 * r;
    let p = Point::new;
    if clockwise {
        path.move_to(x0 + r, y0).line_to(x1 - r, y0);
        path.cubic_to(p(x1 - r + k, y0), p(x1, y0 + r - k), p(x1, y0 + r));
        path.line_to(x1, y1 - r);
        path.cubic_to(p(x1, y1 - r + k), p(x1 - r + k, y1), p(x1 - r, y1));
        path.line_to(x0 + r, y1);
        path.cubic_to(p(x0 + r - k, y1), p(x0, y1 - r + k), p(x0, y1 - r));
        path.line_to(x0, y0 + r);
        path.cubic_to(p(x0, y0 + r - k), p(x0 + r - k, y0), p(x0 + r, y0));
    } else {
        path.move_to(x0 + r, y0);
        path.cubic_to(p(x0 + r - k, y0), p(x0, y0 + r - k), p(x0, y0 + r));
        path.line_to(x0, y1 - r);
        path.cubic_to(p(x0, y1 - r + k), p(x0 + r - k, y1), p(x0 + r, y1));
        path.line_to(x1 - r, y1);
        path.cubic_to(p(x1 - r + k, y1), p(x1, y1 - r + k), p(x1, y1 - r));
        path.line_to(x1, y0 + r);
        path.cubic_to(p(x1, y0 + r - k), p(x1 - r + k, y0), p(x1 - r, y0));
    }
    path.close();
}

fn rounded_rect(w: f64, h: f64, r: f64) -> Path {
    let mut p = Path::new();
    rounded(&mut p, 0.0, 0.0, w, h, r, true);
    p
}

/// A rounded-rectangle outline of thickness t.
fn rounded_ring(w: f64, h: f64, r: f64, t: f64) -> Path {
    let mut p = Path::new();
    rounded(&mut p, 0.0, 0.0, w, h, r, true);
    rounded(&mut p, t, t, w - t, h - t, (r - t).max(0.0), false);
    p
}

fn solid_rect(w: f64, h: f64) -> Path {
    let mut p = Path::new();
    rect_path(&mut p, 0.0, 0.0, w, h);
    p
}

fn circle(r: f64) -> Path {
    let mut p = Path::new();
    ellipse(&mut p, r, r, r, r, true);
    p
}

/// A symbol of a few curves in an s × s box.
fn symbol(kind: u8, s: f64) -> Path {
    let mut p = Path::new();
    let c = s / 2.0;
    match kind % 6 {
        0 => ellipse(&mut p, c, c, s * 0.3, s * 0.3, true),
        1 => {
            ellipse(&mut p, c, c, s * 0.32, s * 0.32, true);
            ellipse(&mut p, c, c, s * 0.2, s * 0.2, false);
        }
        2 => {
            p.move_to(c, s * 0.2);
            p.quad_to(Point::new(s * 0.8, s * 0.5), Point::new(s * 0.78, s * 0.78));
            p.line_to(s * 0.22, s * 0.78);
            p.quad_to(Point::new(s * 0.2, s * 0.5), Point::new(c, s * 0.2));
            p.close();
        }
        3 => {
            rect_path(&mut p, s * 0.42, s * 0.2, s * 0.58, s * 0.8);
            rect_path(&mut p, s * 0.2, s * 0.42, s * 0.8, s * 0.58);
        }
        4 => {
            p.move_to(c, s * 0.18);
            p.cubic_to(
                Point::new(s * 0.7, s * 0.35),
                Point::new(s * 0.82, s * 0.45),
                Point::new(s * 0.82, c),
            );
            p.cubic_to(
                Point::new(s * 0.7, s * 0.65),
                Point::new(s * 0.6, s * 0.75),
                Point::new(c, s * 0.82),
            );
            p.cubic_to(
                Point::new(s * 0.3, s * 0.65),
                Point::new(s * 0.18, s * 0.55),
                Point::new(s * 0.18, c),
            );
            p.cubic_to(
                Point::new(s * 0.3, s * 0.35),
                Point::new(s * 0.4, s * 0.25),
                Point::new(c, s * 0.18),
            );
            p.close();
        }
        _ => {
            p.move_to(s * 0.2, s * 0.6);
            p.quad_to(Point::new(s * 0.35, s * 0.25), Point::new(c, s * 0.5));
            p.quad_to(Point::new(s * 0.65, s * 0.75), Point::new(s * 0.8, s * 0.4));
            p.line_to(s * 0.8, s * 0.55);
            p.quad_to(Point::new(s * 0.65, s * 0.9), Point::new(c, s * 0.65));
            p.quad_to(Point::new(s * 0.35, s * 0.4), Point::new(s * 0.2, s * 0.75));
            p.close();
        }
    }
    p
}

/// A smooth closed curve through points at the given radii around the
/// origin, as quadratic curves between midpoints.
fn blob(radii: &[f64]) -> Path {
    let n = radii.len();
    let pts: Vec<Point> = radii
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let a = std::f64::consts::TAU * i as f64 / n as f64;
            Point::new(r * a.cos(), r * a.sin())
        })
        .collect();
    let mid = |a: Point, b: Point| Point::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
    let mut p = Path::new();
    let start = mid(pts[n - 1], pts[0]);
    p.move_to(start.x, start.y);
    for i in 0..n {
        p.quad_to(pts[i], mid(pts[i], pts[(i + 1) % n]));
    }
    p.close();
    p
}

/// The path moved by (fx, fy).
fn translated(path: &Path, fx: f64, fy: f64) -> Path {
    let m = |p: Point| Point::new(p.x + fx, p.y + fy);
    Path {
        commands: path
            .commands
            .iter()
            .map(|c| match *c {
                PathCommand::MoveTo(p) => PathCommand::MoveTo(m(p)),
                PathCommand::LineTo(p) => PathCommand::LineTo(m(p)),
                PathCommand::QuadTo(c, p) => PathCommand::QuadTo(m(c), m(p)),
                PathCommand::CubicTo(c1, c2, p) => PathCommand::CubicTo(m(c1), m(c2), m(p)),
                PathCommand::Close => PathCommand::Close,
            })
            .collect(),
    }
}

/// Appends `glyph` scaled by `size` and moved by (dx, dy).
fn push_glyph(out: &mut Path, glyph: &Path, size: f64, dx: f64, dy: f64) {
    let m = |p: Point| Point::new(p.x * size + dx, p.y * size + dy);
    out.commands.extend(glyph.commands.iter().map(|c| match *c {
        PathCommand::MoveTo(p) => PathCommand::MoveTo(m(p)),
        PathCommand::LineTo(p) => PathCommand::LineTo(m(p)),
        PathCommand::QuadTo(c, p) => PathCommand::QuadTo(m(c), m(p)),
        PathCommand::CubicTo(c1, c2, p) => PathCommand::CubicTo(m(c1), m(c2), m(p)),
        PathCommand::Close => PathCommand::Close,
    }));
}

// ------------------------------------------------------------- fill table

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum TextKey {
    Glyph(usize, u32, u8),
    Line(String, u32),
    Paragraph(Vec<String>, u32, i32),
}

/// Every fill ever made, interned by content so that a fill id always
/// names the same content and the same content always gets the same id.
#[derive(Clone, Debug, Default)]
struct FillTable {
    fills: BTreeMap<FillId, Fill>,
    roles: BTreeMap<FillId, FillRole>,
    bounds: HashMap<FillId, Option<Rect>>,
    by_content: HashMap<Vec<u64>, FillId>,
    text: HashMap<TextKey, FillId>,
}

fn content_key(fill: &Fill) -> Vec<u64> {
    let m = fill.transform;
    let mut k = vec![
        u64::from(fill.rule == FillRule::EvenOdd),
        m.m00.to_bits(),
        m.m01.to_bits(),
        m.m10.to_bits(),
        m.m11.to_bits(),
    ];
    for c in &fill.path.commands {
        let pts: &[Point] = match c {
            PathCommand::MoveTo(p) => {
                k.push(0);
                std::slice::from_ref(p)
            }
            PathCommand::LineTo(p) => {
                k.push(1);
                std::slice::from_ref(p)
            }
            PathCommand::QuadTo(a, b) => {
                k.push(2);
                k.extend([a.x.to_bits(), a.y.to_bits()]);
                std::slice::from_ref(b)
            }
            PathCommand::CubicTo(a, b, c) => {
                k.push(3);
                k.extend([a.x.to_bits(), a.y.to_bits(), b.x.to_bits(), b.y.to_bits()]);
                std::slice::from_ref(c)
            }
            PathCommand::Close => {
                k.push(4);
                &[]
            }
        };
        for p in pts {
            k.extend([p.x.to_bits(), p.y.to_bits()]);
        }
    }
    k
}

impl FillTable {
    fn intern(&mut self, path: Path, role: FillRole) -> FillId {
        let fill = Fill {
            path,
            rule: FillRule::NonZero,
            transform: Transform::IDENTITY,
        };
        let key = content_key(&fill);
        if let Some(&id) = self.by_content.get(&key) {
            return id;
        }
        let id = FillId(self.fills.len() as u32);
        self.by_content.insert(key, id);
        self.bounds.insert(id, fill_bounds(&fill));
        self.fills.insert(id, fill);
        self.roles.insert(id, role);
        id
    }

    fn bounds(&self, id: FillId, dx: i32, dy: i32, clip: Rect) -> Rect {
        match self.bounds[&id] {
            None => Rect::default(),
            Some(b) => intersect(Rect::new(b.x0 + dx, b.y0 + dy, b.x1 + dx, b.y1 + dy), clip),
        }
    }
}

// ---------------------------------------------------------------- keys

/// An instance key from its parts, by FNV-1a over their bytes.
fn key(parts: &[u64]) -> InstanceKey {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for p in parts {
        for b in p.to_le_bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    }
    InstanceKey(h)
}

const K_WALLPAPER: u64 = 1;
const K_LAUNCHER: u64 = 2;
const K_WINDOW: u64 = 3;
const K_SYSTEM: u64 = 4;

// ------------------------------------------------------------ the emitter

/// Builds one frame.
struct Emit<'a> {
    table: &'a mut FillTable,
    glyphs: &'a GlyphSet,
    granularity: Granularity,
    surface: Rect,
    frame: FrameDesc,
    keys: Vec<InstanceKey>,
    seen: HashSet<InstanceKey>,
}

impl Emit<'_> {
    fn group(&mut self, opacity: u8) -> u32 {
        self.frame.groups.push(Group { parent: 0, opacity });
        self.frame.groups.len() as u32
    }

    /// Adds an instance unless its bounds miss the surface.
    #[allow(clippy::too_many_arguments)]
    fn push(
        &mut self,
        key: InstanceKey,
        fill: FillId,
        dx: i32,
        dy: i32,
        color: Color,
        opacity: u8,
        clip: Rect,
        group: u32,
    ) {
        if intersect(self.table.bounds(fill, dx, dy, clip), self.surface).is_empty() {
            return;
        }
        assert!(self.seen.insert(key), "{key} repeated");
        self.frame.instances.push(InstanceDesc {
            fill,
            dx,
            dy,
            color,
            opacity,
            clip,
            group,
        });
        self.keys.push(key);
    }

    /// A shape whose local origin lands at (x, y): whole pixels become
    /// the offset, the fraction (rounded to 1/64) is folded into the path.
    #[allow(clippy::too_many_arguments)]
    fn shape(
        &mut self,
        key: InstanceKey,
        path: &Path,
        x: f64,
        y: f64,
        color: Color,
        clip: Rect,
        group: u32,
    ) {
        let split = |v: f64| {
            let q = (v * 64.0).round();
            let whole = (q / 64.0).floor();
            (whole as i32, (q - whole * 64.0) / 64.0)
        };
        let ((dx, fx), (dy, fy)) = (split(x), split(y));
        let id = if fx == 0.0 && fy == 0.0 {
            self.table.intern(path.clone(), FillRole::Shape)
        } else {
            self.table.intern(translated(path, fx, fy), FillRole::Shape)
        };
        self.push(key, id, dx, dy, color, 255, clip, group);
    }

    fn glyph_fill(&mut self, glyph: usize, size: u32, phase: u8) -> FillId {
        let tk = TextKey::Glyph(glyph, size, phase);
        if let Some(&id) = self.table.text.get(&tk) {
            return id;
        }
        let mut p = Path::new();
        push_glyph(
            &mut p,
            &self.glyphs.glyph(glyph).path,
            f64::from(size),
            f64::from(phase) / 4.0,
            0.0,
        );
        let id = self.table.intern(p, FillRole::Glyph);
        self.table.text.insert(tk, id);
        id
    }

    /// The glyphs of `lines` laid out at `size`, line l at l·line_height.
    fn text_path(&self, lines: &[&str], style: TextStyle) -> Path {
        let mut p = Path::new();
        let size = f64::from(style.size);
        for (l, line) in lines.iter().enumerate() {
            let (placed, _) = layout(self.glyphs, line, size, 0);
            for g in placed {
                let dx = f64::from(g.x) + f64::from(g.phase) / 4.0;
                let dy = f64::from(l as i32 * style.line_height);
                push_glyph(&mut p, &self.glyphs.glyph(g.glyph).path, size, dx, dy);
            }
        }
        p
    }

    fn line_fill(&mut self, line: &str, style: TextStyle) -> FillId {
        let tk = TextKey::Line(line.to_string(), style.size);
        if let Some(&id) = self.table.text.get(&tk) {
            return id;
        }
        let p = self.text_path(&[line], style);
        let id = self.table.intern(p, FillRole::Line);
        self.table.text.insert(tk, id);
        id
    }

    fn paragraph_fill(&mut self, lines: &[(usize, String)], style: TextStyle) -> FillId {
        let texts: Vec<String> = lines.iter().map(|(_, t)| t.clone()).collect();
        let tk = TextKey::Paragraph(texts, style.size, style.line_height);
        if let Some(&id) = self.table.text.get(&tk) {
            return id;
        }
        let refs: Vec<&str> = lines.iter().map(|(_, t)| t.as_str()).collect();
        let role = if lines.len() > 1 {
            FillRole::Paragraph
        } else {
            FillRole::Line
        };
        let p = self.text_path(&refs, style);
        let id = self.table.intern(p, role);
        self.table.text.insert(tk, id);
        id
    }

    /// A run of text of one colour: `lines` (each with the index of its
    /// first character) from whole-pixel x, first baseline at `baseline`
    /// rounded to whole pixels. Key parts are `base` plus a glyph, line or
    /// no index, by granularity.
    #[allow(clippy::too_many_arguments)]
    fn text(
        &mut self,
        base: &[u64],
        lines: &[(usize, String)],
        style: TextStyle,
        x: i32,
        baseline: f64,
        color: Color,
        clip: Rect,
        group: u32,
    ) {
        let y0 = baseline.round() as i32;
        let lh = style.line_height;
        let size = f64::from(style.size);
        let visible = |y: i32| y + lh >= clip.y0 && y - lh <= clip.y1;
        let sub = |i: usize| {
            let mut k = base.to_vec();
            k.push(i as u64);
            key(&k)
        };
        match self.granularity {
            Granularity::Glyph => {
                for (l, (start, line)) in lines.iter().enumerate() {
                    let y = y0 + l as i32 * lh;
                    if !visible(y) {
                        continue;
                    }
                    let (placed, _) = layout(self.glyphs, line, size, 0);
                    for g in placed {
                        let id = self.glyph_fill(g.glyph, style.size, g.phase);
                        self.push(
                            sub(start + g.char_index),
                            id,
                            x + g.x,
                            y,
                            color,
                            255,
                            clip,
                            group,
                        );
                    }
                }
            }
            Granularity::Line => {
                for (l, (_, line)) in lines.iter().enumerate() {
                    let y = y0 + l as i32 * lh;
                    if !visible(y) {
                        continue;
                    }
                    let id = self.line_fill(line, style);
                    self.push(sub(l), id, x, y, color, 255, clip, group);
                }
            }
            Granularity::Paragraph => {
                let last = y0 + (lines.len() as i32 - 1) * lh;
                if last + lh < clip.y0 || y0 - lh > clip.y1 {
                    return;
                }
                let id = self.paragraph_fill(lines, style);
                self.push(sub(0), id, x, y0, color, 255, clip, group);
            }
        }
    }

    /// One line of text.
    #[allow(clippy::too_many_arguments)]
    fn label(
        &mut self,
        base: &[u64],
        text: &str,
        size: u32,
        x: i32,
        baseline: f64,
        color: Color,
        clip: Rect,
        group: u32,
    ) {
        self.text(
            base,
            &[(0, text.to_string())],
            TextStyle::single(size),
            x,
            baseline,
            color,
            clip,
            group,
        );
    }
}

// --------------------------------------------------------------- MultiApp

/// A desktop of a launcher, app windows and a system UI; see the module
/// documentation.
#[derive(Clone, Debug)]
pub struct MultiApp {
    config: Config,
    glyphs: GlyphSet,
    model: Model,
    table: FillTable,
}

/// One laid-out document paragraph, in content coordinates before
/// scrolling.
struct ParaLayout {
    top: i32,
    style: TextStyle,
    lines: Vec<(usize, String)>,
}

impl MultiApp {
    /// A desktop from `config`. Fails only when a font cannot be loaded.
    pub fn new(config: Config) -> Result<Self, FontError> {
        let glyphs = GlyphSet::load(&config.text)?;
        let model = build_model(&config, &glyphs);
        Ok(Self {
            config,
            glyphs,
            model,
            table: FillTable::default(),
        })
    }

    /// The configuration.
    pub fn config(&self) -> &Config {
        &self.config
    }

    /// The kind of each window, bottom to top.
    pub fn windows(&self) -> Vec<WindowKind> {
        self.model.windows.iter().map(|w| w.kind).collect()
    }

    /// The topmost window of `kind`.
    pub fn window_of(&self, kind: WindowKind) -> Option<usize> {
        self.model.windows.iter().rposition(|w| w.kind == kind)
    }

    /// What fill `id` is, for any fill this desktop has made.
    pub fn role(&self, id: FillId) -> Option<FillRole> {
        self.table.roles.get(&id).copied()
    }

    fn doc_layout(&self, win: &Window) -> (Vec<ParaLayout>, i32) {
        let width = f64::from(win.w - 2 * MARGIN);
        let mut top = MARGIN;
        let mut out = Vec::new();
        for (i, text) in win.paragraphs.iter().enumerate() {
            let style = if i == 0 { HEADING } else { BODY };
            let lines = wrap(&self.glyphs, text, f64::from(style.size), width);
            let height = lines.len() as i32 * style.line_height;
            out.push(ParaLayout { top, style, lines });
            top += height + PARA_GAP;
        }
        (out, top + MARGIN)
    }

    fn content_height(&self, win: &Window) -> i32 {
        match win.kind {
            WindowKind::Document => self.doc_layout(win).1,
            WindowKind::List => win.rows.len() as i32 * ROW_H,
            WindowKind::Form => MARGIN + win.fields.len() as i32 * FIELD_H + 32 + 2 * MARGIN,
        }
    }

    fn max_scroll(&self, w: usize) -> f64 {
        let win = &self.model.windows[w];
        f64::from((self.content_height(win) - (win.h - TITLE_H)).max(0))
    }

    /// The scene of the current state and the keys of its instances. The
    /// frame's damage is the whole surface.
    pub fn scene(&mut self) -> (SceneDesc, Vec<InstanceKey>) {
        let size = self.config.size;
        let model = self.model.clone();
        let docs: Vec<Option<(Vec<ParaLayout>, i32)>> = model
            .windows
            .iter()
            .map(|w| (w.kind == WindowKind::Document).then(|| self.doc_layout(w)))
            .collect();
        let mut e = Emit {
            table: &mut self.table,
            glyphs: &self.glyphs,
            granularity: self.config.granularity,
            surface: Rect::of_surface(size),
            frame: FrameDesc::new(size, model.background),
            keys: Vec::new(),
            seen: HashSet::new(),
        };
        let surface = e.surface;

        // Wallpaper.
        for (i, b) in model.wallpaper.iter().enumerate() {
            let p = blob(&b.radii);
            e.shape(
                key(&[K_WALLPAPER, i as u64]),
                &p,
                b.cx.round(),
                b.cy.round(),
                b.color,
                surface,
                0,
            );
        }

        // Launcher.
        let g = e.group(255);
        for (i, icon) in model.launcher.iter().enumerate() {
            emit_icon(&mut e, &[K_LAUNCHER, i as u64], icon, surface, g);
        }

        // Windows.
        for (wi, win) in model.windows.iter().enumerate() {
            let g = e.group(win.opacity);
            let wk = |parts: &[u64]| {
                let mut k = vec![K_WINDOW, wi as u64];
                k.extend_from_slice(parts);
                k
            };
            let (wrect, content) = (win.rect(), win.content());
            let (x, y) = (f64::from(win.x), f64::from(win.y));
            e.shape(
                key(&wk(&[0])),
                &solid_rect(f64::from(win.w), f64::from(win.h)),
                x,
                y,
                PAPER,
                wrect,
                g,
            );
            e.shape(
                key(&wk(&[1])),
                &solid_rect(f64::from(win.w), f64::from(TITLE_H)),
                x,
                y,
                BAR,
                wrect,
                g,
            );
            for (b, &normal) in PALETTE[..3].iter().enumerate() {
                let color = if win.highlight == Some(b) && win.kind == WindowKind::Document {
                    HIGHLIGHT
                } else {
                    normal
                };
                let bx = x + 10.0 + 18.0 * b as f64;
                e.shape(
                    key(&wk(&[2, b as u64])),
                    &circle(6.0),
                    bx,
                    y + 8.0,
                    color,
                    wrect,
                    g,
                );
            }
            let title_w = self.glyphs.width(&win.title, 13.0);
            let tx = win.x + ((f64::from(win.w) - title_w) / 2.0).round() as i32;
            e.label(&wk(&[3]), &win.title, 13, tx, y + 19.0, INK, wrect, g);

            let top = f64::from(content.y0) - win.scroll;
            match win.kind {
                WindowKind::Document => {
                    let (paras, _) = docs[wi].as_ref().expect("document layout");
                    for (pi, para) in paras.iter().enumerate() {
                        let baseline = top + f64::from(para.top + para.style.ascent());
                        e.text(
                            &wk(&[10, pi as u64]),
                            &para.lines,
                            para.style,
                            win.x + MARGIN,
                            baseline,
                            INK,
                            content,
                            g,
                        );
                    }
                    if model.focus == Some(wi) {
                        let para = &paras[win.typing_para];
                        let (_, last) = para.lines.last().expect("a line");
                        let (_, pen) = layout(&self.glyphs, last, f64::from(para.style.size), 0);
                        let baseline = (top + f64::from(para.top + para.style.ascent())).round()
                            as i32
                            + (para.lines.len() as i32 - 1) * para.style.line_height;
                        emit_cursor(
                            &mut e,
                            &wk(&[50]),
                            win.x + MARGIN + pen.round() as i32,
                            baseline,
                            para.style.size,
                            model.cursor_on,
                            content,
                            g,
                        );
                    }
                }
                WindowKind::List => {
                    for (ri, row) in win.rows.iter().enumerate() {
                        let ry = top + f64::from(ri as i32 * ROW_H);
                        if ry + f64::from(ROW_H) < f64::from(content.y0)
                            || ry > f64::from(content.y1)
                        {
                            continue;
                        }
                        let rk = |part: u64| wk(&[20, ri as u64, part]);
                        let bg = if win.highlight == Some(ri) {
                            HIGHLIGHT
                        } else {
                            PAPER
                        };
                        e.shape(
                            key(&rk(0)),
                            &solid_rect(f64::from(win.w), f64::from(ROW_H)),
                            x,
                            ry,
                            bg,
                            content,
                            g,
                        );
                        e.shape(
                            key(&rk(1)),
                            &circle(18.0),
                            x + 14.0,
                            ry + 10.0,
                            row.color,
                            content,
                            g,
                        );
                        e.shape(
                            key(&rk(2)),
                            &symbol(row.symbol, 36.0),
                            x + 14.0,
                            ry + 10.0,
                            Color::WHITE,
                            content,
                            g,
                        );
                        e.label(
                            &rk(3),
                            &row.primary,
                            15,
                            win.x + 64,
                            ry + 24.0,
                            INK,
                            content,
                            g,
                        );
                        e.label(
                            &rk(4),
                            &row.secondary,
                            12,
                            win.x + 64,
                            ry + 44.0,
                            GREY,
                            content,
                            g,
                        );
                        e.shape(
                            key(&rk(5)),
                            &solid_rect(f64::from(win.w - 64), 1.0),
                            x + 64.0,
                            ry + f64::from(ROW_H - 1),
                            RULE,
                            content,
                            g,
                        );
                    }
                }
                WindowKind::Form => {
                    let fw = f64::from(win.w - 2 * MARGIN);
                    for (fi, (label, value)) in win.fields.iter().enumerate() {
                        let fy = top + f64::from(MARGIN + fi as i32 * FIELD_H);
                        let fk = |part: u64| wk(&[30, fi as u64, part]);
                        e.label(
                            &fk(0),
                            label,
                            12,
                            win.x + MARGIN,
                            fy + 12.0,
                            GREY,
                            content,
                            g,
                        );
                        e.shape(
                            key(&fk(1)),
                            &rounded_ring(fw, 32.0, 6.0, 1.0),
                            x + f64::from(MARGIN),
                            fy + 18.0,
                            RULE,
                            content,
                            g,
                        );
                        e.label(
                            &fk(2),
                            value,
                            14,
                            win.x + MARGIN + 8,
                            fy + 39.0,
                            INK,
                            content,
                            g,
                        );
                        if model.focus == Some(wi) && fi == 0 {
                            let (_, pen) = layout(&self.glyphs, value, 14.0, 0);
                            let baseline = (fy + 39.0).round() as i32;
                            emit_cursor(
                                &mut e,
                                &wk(&[50]),
                                win.x + MARGIN + 8 + pen.round() as i32,
                                baseline,
                                14,
                                model.cursor_on,
                                content,
                                g,
                            );
                        }
                    }
                    let by = top + f64::from(MARGIN + win.fields.len() as i32 * FIELD_H + 8);
                    let mut bx = f64::from(win.x + MARGIN);
                    for (bi, text) in win.buttons.iter().enumerate() {
                        let tw = self.glyphs.width(text, 14.0).round();
                        let bw = tw + 32.0;
                        let color = if win.highlight == Some(bi) {
                            HIGHLIGHT
                        } else {
                            win.accent
                        };
                        e.shape(
                            key(&wk(&[40, bi as u64, 0])),
                            &rounded_rect(bw, 32.0, 8.0),
                            bx,
                            by,
                            color,
                            content,
                            g,
                        );
                        e.label(
                            &wk(&[40, bi as u64, 1]),
                            text,
                            14,
                            bx as i32 + 16,
                            by + 21.0,
                            Color::WHITE,
                            content,
                            g,
                        );
                        bx += bw + 12.0;
                    }
                }
            }
        }

        // System UI.
        let g = e.group(255);
        let sw = f64::from(size.width);
        let status = premultiply([0, 0, 0, 150]);
        e.shape(
            key(&[K_SYSTEM, 0]),
            &solid_rect(sw, 28.0),
            0.0,
            0.0,
            status,
            surface,
            g,
        );
        let clock = format!("{}:{:02}", model.clock / 60 % 24, model.clock % 60);
        let cw = self.glyphs.width(&clock, 13.0);
        let cx = ((sw - cw) / 2.0).round() as i32;
        e.label(
            &[K_SYSTEM, 1],
            &clock,
            13,
            cx,
            19.0,
            Color::WHITE,
            surface,
            g,
        );
        for b in 0..4 {
            let h = 4.0 + 3.0 * b as f64;
            e.shape(
                key(&[K_SYSTEM, 2, b]),
                &solid_rect(3.0, h),
                sw - 120.0 + 5.0 * b as f64,
                20.0 - h,
                Color::WHITE,
                surface,
                g,
            );
        }
        let mut wifi = Path::new();
        wifi.move_to(8.0, 14.0).line_to(0.0, 5.0);
        wifi.quad_to(Point::new(8.0, -2.0), Point::new(16.0, 5.0));
        wifi.close();
        e.shape(
            key(&[K_SYSTEM, 3]),
            &wifi,
            sw - 90.0,
            6.0,
            Color::WHITE,
            surface,
            g,
        );
        e.shape(
            key(&[K_SYSTEM, 4]),
            &rounded_ring(24.0, 12.0, 3.0, 1.5),
            sw - 60.0,
            8.0,
            Color::WHITE,
            surface,
            g,
        );
        e.shape(
            key(&[K_SYSTEM, 5]),
            &solid_rect(15.0, 7.0),
            sw - 57.0,
            10.5,
            Color::WHITE,
            surface,
            g,
        );
        if let (Some(first), Some(last)) = (model.dock.first(), model.dock.last()) {
            let (x0, x1) = (first.x - 8, last.x + last.size + 8);
            let plate = rounded_rect(f64::from(x1 - x0), 64.0, 16.0);
            let y0 = f64::from(first.y - 8);
            e.shape(
                key(&[K_SYSTEM, 6]),
                &plate,
                f64::from(x0),
                y0,
                premultiply([255, 255, 255, 90]),
                surface,
                g,
            );
        }
        for (i, icon) in model.dock.iter().enumerate() {
            emit_icon(&mut e, &[K_SYSTEM, 7, i as u64], icon, surface, g);
        }

        let mut frame = e.frame;
        let keys = e.keys;
        let used = frame.used_fills();
        let fills = used
            .iter()
            .map(|id| (*id, self.table.fills[id].clone()))
            .collect();
        frame.damage = vec![Rect::of_surface(size)];
        (SceneDesc { fills, frame }, keys)
    }

    /// Applies frame `i` (from 1) of `n` of an interaction; `start` is the
    /// state when its phase began.
    fn apply(&mut self, it: Interaction, start: &Model, i: usize, n: usize) {
        let nw = self.model.windows.len();
        let valid = |w: usize| w < nw;
        match it {
            Interaction::Scroll { window, pixels } if valid(window) => {
                self.scroll_to(
                    window,
                    self.model.windows[window].scroll + f64::from(pixels),
                );
            }
            Interaction::ScrollEased { window, distance } if valid(window) => {
                let t = i as f64 / n as f64;
                let ease = t * t * (3.0 - 2.0 * t);
                let target = start.windows[window].scroll + (f64::from(distance) * ease).round();
                self.scroll_to(window, target);
            }
            Interaction::ScrollFractional { window, pixels } if valid(window) => {
                let step = (pixels * 64.0).round() / 64.0;
                self.scroll_to(window, self.model.windows[window].scroll + step);
            }
            Interaction::Drag { window, dx, dy } if valid(window) => {
                let w = &mut self.model.windows[window];
                w.x += dx;
                w.y += dy;
            }
            Interaction::BlinkCursor => self.model.cursor_on = !self.model.cursor_on,
            Interaction::Type { window, chars } if valid(window) => {
                let kind = self.model.windows[window].kind;
                if kind == WindowKind::List {
                    return;
                }
                self.model.focus = Some(window);
                for _ in 0..chars {
                    let m = &mut self.model;
                    let c = m.typing[m.typed % m.typing.len()];
                    m.typed += 1;
                    let w = &mut m.windows[window];
                    match kind {
                        WindowKind::Document => w.paragraphs[w.typing_para].push(c),
                        _ => {
                            if let Some(f) = w.fields.first_mut() {
                                f.1.push(c);
                            }
                        }
                    }
                }
            }
            Interaction::Fade { window, to } if valid(window) => {
                let from = f64::from(start.windows[window].opacity);
                let t = i as f64 / n as f64;
                let opacity = from + (f64::from(to) - from) * t;
                self.model.windows[window].opacity = opacity.round().clamp(0.0, 255.0) as u8;
            }
            Interaction::Highlight { window } if valid(window) => {
                let w = &self.model.windows[window];
                let (first, count) = match w.kind {
                    WindowKind::List => {
                        let first = (w.scroll / f64::from(ROW_H)).ceil() as usize;
                        let count = ((w.h - TITLE_H) / ROW_H).max(1) as usize;
                        (first, count.min(w.rows.len().saturating_sub(first)).max(1))
                    }
                    WindowKind::Form => (0, w.buttons.len()),
                    WindowKind::Document => (0, 3),
                };
                let next = match w.highlight {
                    Some(h) if h + 1 >= first && h + 1 < first + count => h + 1,
                    _ => first,
                };
                self.model.windows[window].highlight = Some(next);
            }
            Interaction::Clock => self.model.clock += 1,
            _ => {}
        }
    }

    fn scroll_to(&mut self, window: usize, target: f64) {
        let max = self.max_scroll(window);
        self.model.windows[window].scroll = target.clamp(0.0, max);
    }

    /// Records the current state as the first frame, then plays `phases`
    /// in order, one frame per phase frame with every interaction of the
    /// phase applied together. The desktop is left in the final state.
    pub fn record(&mut self, phases: &[Phase]) -> Recording {
        let (initial, k0) = self.scene();
        let mut keys = vec![k0];
        let mut steps = Vec::new();
        let mut prev = initial.clone();
        for phase in phases {
            let start = self.model.clone();
            let kind = phase
                .interactions
                .first()
                .map_or(StepKind::Nothing, |it| it.step_kind());
            for i in 1..=phase.frames {
                for &it in &phase.interactions {
                    self.apply(it, &start, i, phase.frames);
                }
                let (mut scene, k) = self.scene();
                let damage = keyed_damage(&prev, keys.last().expect("keys"), &scene, &k);
                scene.frame.damage = damage.clone();
                steps.push(Step {
                    kind,
                    scene: scene.clone(),
                    damage,
                });
                prev = scene;
                keys.push(k);
            }
        }
        Recording {
            sequence: Sequence { initial, steps },
            keys,
        }
    }

    /// A recording of `frames` frames: the current state, then
    /// `frames - 1` frames of `interaction`.
    pub fn interact(&mut self, interaction: Interaction, frames: usize) -> Recording {
        self.record(&[Phase::new(interaction, frames.saturating_sub(1))])
    }
}

fn emit_icon(e: &mut Emit<'_>, base: &[u64], icon: &Icon, clip: Rect, group: u32) {
    let s = f64::from(icon.size);
    let (x, y) = (f64::from(icon.x), f64::from(icon.y));
    let k = |part: u64| {
        let mut v = base.to_vec();
        v.push(part);
        v
    };
    e.shape(
        key(&k(0)),
        &rounded_rect(s, s, s * 0.22),
        x,
        y,
        icon.color,
        clip,
        group,
    );
    e.shape(
        key(&k(1)),
        &symbol(icon.symbol, s),
        x,
        y,
        Color::new(245, 245, 245, 255),
        clip,
        group,
    );
    if let Some(label) = &icon.label {
        let w = e.glyphs.width(label, 12.0);
        let lx = icon.x + ((s - w) / 2.0).round() as i32;
        e.label(
            &k(2),
            label,
            12,
            lx,
            y + s + 16.0,
            Color::WHITE,
            clip,
            group,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_cursor(
    e: &mut Emit<'_>,
    base: &[u64],
    x: i32,
    baseline: i32,
    size: u32,
    on: bool,
    clip: Rect,
    group: u32,
) {
    let h = f64::from(size) * 1.15;
    let id = e.table.intern(solid_rect(2.0, h.round()), FillRole::Shape);
    let top = baseline - (f64::from(size) * 0.9).round() as i32;
    e.push(
        key(base),
        id,
        x,
        top,
        INK,
        if on { 255 } else { 0 },
        clip,
        group,
    );
}
