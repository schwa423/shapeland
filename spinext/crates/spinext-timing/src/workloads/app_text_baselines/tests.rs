// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `text-baselines` blocks (design/020 step a6) on a small page of
//! Noto Sans ([`config`]): 304 × 120 at 14 px, line height 20, margin 7,
//! five drawn lines and five further ones, so that tri(f) turns at frame 5.
//! Vello draws a font's glyphs only, so every test that draws needs the
//! corpus's font and is skipped without it, unless the corpus is required.
//!
//! `vello_cpu` runs in every such test; `vello` and `vello_hybrid` are
//! `wgpu` renderers and run only with `SPINEXT_REQUIRE_METAL=1`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use spinext_core::{PathCommand, SurfaceSize};
use spinext_testkit::conformance::{REQUIRE_CORPUS_VAR, corpus_required};
use spinext_testkit::multiapp::{TextSource, noto_sans};
use spinext_testkit::textpage::Placement;

use super::*;
use crate::tsv::{SampleRecord, SamplesFile, read_table};
use crate::workloads::app_counts::{RatiosArgs, quality_row, ratio_pairs, run_ratios};
use crate::workloads::app_text::text_blocks;
use crate::workloads::stages::cpu_bytes;
use crate::workloads::{TEXT_BASELINES_UNITS, TEXT_UNITS, Unit};

const TILE: TileSize = TileSize::T16;
/// The page's line height.
const LINE_HEIGHT: f64 = 20.0;
/// The lines beyond the drawn ones.
const EXTRA: u64 = 5;

fn config(font: &Path) -> PageConfig {
    PageConfig {
        size: SurfaceSize::new(304, 120),
        em_px: 14.0,
        line_height: LINE_HEIGHT as i32,
        margin: 7,
        glyphs: None,
        extra_lines: EXTRA as usize,
        text: TextSource::Font(font.to_path_buf()),
        seed: 1,
    }
}

/// The corpus's Noto Sans, or a skip line.
fn font(test: &str) -> Option<PathBuf> {
    let font = noto_sans();
    if font.is_none() {
        assert!(!corpus_required(), "{test}: {REQUIRE_CORPUS_VAR} is set");
        println!("SKIPPED: {test}: the corpus has no Noto Sans");
    }
    font
}

fn page(c: &PageConfig) -> TextPage {
    TextPage::new(c.clone()).expect("the page")
}

const fn block(renderer: VelloRenderer, frame: VelloFrame) -> TextBaselineBlock {
    TextBaselineBlock { renderer, frame }
}

const RENDERERS: [VelloRenderer; 5] = [
    VelloRenderer::Compute,
    VelloRenderer::Hybrid,
    VelloRenderer::HybridAtlas,
    VelloRenderer::Cpu8,
    VelloRenderer::Cpu8Atlas,
];

fn on_cpu(r: VelloRenderer) -> bool {
    matches!(r, VelloRenderer::Cpu8 | VelloRenderer::Cpu8Atlas)
}

/// The renderers of `list` this run can use: `wgpu`'s only with
/// `SPINEXT_REQUIRE_METAL=1`.
fn usable(test: &str, list: &[VelloRenderer]) -> Vec<VelloRenderer> {
    let metal = std::env::var_os("SPINEXT_REQUIRE_METAL").is_some();
    if !metal {
        println!("SKIPPED: {test}: vello, vello_hybrid: SPINEXT_REQUIRE_METAL is not set");
    }
    list.iter()
        .copied()
        .filter(|&r| metal || on_cpu(r))
        .collect()
}

/// One frame as the host runs it: `setup`, then `frame`.
#[track_caller]
fn step(w: &mut BaselineFrames, what: &str) -> FrameOut {
    w.setup().unwrap_or_else(|e| panic!("{what}: setup: {e}"));
    w.frame().unwrap_or_else(|e| panic!("{what}: frame: {e}"))
}

/// The pixels of the page at `scroll`.
#[track_caller]
fn drawn(w: &mut BaselineFrames, scroll: f64, what: &str) -> Vec<u8> {
    w.setup().unwrap_or_else(|e| panic!("{what}: setup: {e}"));
    w.draw_at(scroll)
        .unwrap_or_else(|e| panic!("{what}: {scroll}: {e}"));
    w.pixels().unwrap_or_else(|e| panic!("{what}: {e}"))
}

/// `scroll-kept`'s scroll at frame `f`, worked here: a line and a quarter
/// pixel a step of the triangle wave.
fn kept_scroll(f: u64, extra: u64) -> f64 {
    let at = f % (2 * extra);
    (LINE_HEIGHT + 0.25) * at.min(2 * extra - at) as f64
}

/// Whether two frames of text show the same page: `rel` of one against the
/// other under 0.001. Not equality of the bytes: `vello`'s compute frames of
/// one scene differ by a value in a few pixels (`rel` some 1e-6).
fn same(a: &[u8], b: &[u8]) -> bool {
    rel(a, b).expect("two grey frames") < 0.001
}

// ------------------------------------------------------ names and pairs

/// A unit's blocks after `text-baselines/{unit}/`, in the listed order.
const BLOCKS: [(TextBaselineBlock, &str); 6] = {
    use VelloFrame::{Full, ScrollFrac};
    use VelloRenderer::{Compute, Cpu8, Cpu8Atlas, Hybrid, HybridAtlas};
    [
        (block(Compute, Full), "vello-full"),
        (block(Hybrid, Full), "vello_hybrid-full"),
        (block(HybridAtlas, Full), "vello_hybrid-atlas-full"),
        (
            block(HybridAtlas, ScrollFrac),
            "vello_hybrid-atlas-scroll-frac",
        ),
        (block(Cpu8, Full), "vello_cpu-t8-full"),
        (block(Cpu8Atlas, Full), "vello_cpu-t8-atlas-full"),
    ]
};

/// Each unit's blocks and their names, in order, for the four units, which
/// are the `text` units' by name.
///
/// Catches: `scroll-frac` for `vello_cpu`, or for a renderer without an
/// atlas; `full` of an atlas left out; a name without its unit, or under
/// `text/` or `baselines/`.
#[test]
fn the_blocks_of_a_unit_and_their_names() {
    let units: Vec<&str> = TEXT_BASELINES_UNITS
        .iter()
        .map(|u| {
            let Unit::TextBaselines(unit) = u else {
                panic!("{u:?}")
            };
            *unit
        })
        .collect();
    let text: Vec<&str> = TEXT_UNITS
        .iter()
        .map(|u| {
            let Unit::Text(unit) = u else { panic!("{u:?}") };
            *unit
        })
        .collect();
    assert_eq!(units, text);
    for unit in units {
        let got: Vec<(TextBaselineBlock, String)> = text_baseline_blocks()
            .into_iter()
            .map(|b| (b, b.name(unit)))
            .collect();
        let want: Vec<(TextBaselineBlock, String)> = BLOCKS
            .iter()
            .map(|(b, n)| (*b, format!("text-baselines/{unit}/{n}")))
            .collect();
        assert_eq!(got, want);
    }
}

/// Section 4's second table and the sentence after it: a Vello block, and
/// what its row is read over, a `text` block's name after its unit or a
/// block of the same unit.
const PAIRS: [(&str, &str); 13] = [
    ("vello-full", "glyph full; metal in place"),
    ("vello-full", "line full; metal in place"),
    ("vello_hybrid-full", "glyph full; metal in place"),
    ("vello_hybrid-full", "line full; metal in place"),
    ("vello_hybrid-atlas-full", "glyph retained; metal in place"),
    ("vello_hybrid-atlas-full", "glyph scroll; metal in place"),
    (
        "vello_hybrid-atlas-scroll-frac",
        "glyph scroll-kept; metal in place",
    ),
    ("vello_cpu-t8-full", "glyph full; simd"),
    ("vello_cpu-t8-full", "line full; simd"),
    ("vello_cpu-t8-atlas-full", "glyph retained; simd"),
    ("vello_hybrid-atlas-full", "vello_hybrid-full"),
    ("vello_hybrid-atlas-scroll-frac", "vello_hybrid-full"),
    ("vello_cpu-t8-atlas-full", "vello_cpu-t8-full"),
];

/// [`PAIRS`]' names in the unit `unit`.
fn pair_names(unit: &str) -> impl Iterator<Item = (String, String)> {
    PAIRS.iter().map(move |(num, den)| {
        let den = if den.starts_with("vello") {
            format!("text-baselines/{unit}/{den}")
        } else {
            format!("text/{unit}/{den}; b2b warm")
        };
        (format!("text-baselines/{unit}/{num}"), den)
    })
}

/// `baseline_pairs()` is, for each unit, [`PAIRS`] on `frame_wall`, each
/// once: 13 a unit, 52; and each side is the name of a block its group
/// runs.
///
/// READING: as `baseline_pairs` says: Vello over Spinext, `scroll-frac` too
/// over `vello_hybrid-full`, no pair for the one reading across pairs.
///
/// Catches: a `text` block that no run holds (`scroll-kept; simd`,
/// `retained; metal`); a renderer beside the other's column (`vello_cpu`
/// over `metal`); Spinext over Vello; an atlas block over itself; Line
/// beside an atlas; a unit left out, or a pair across units.
#[test]
#[ignore = "a6"]
fn the_pairs_are_section_4s() {
    let mut want = BTreeSet::new();
    let mut run = BTreeSet::new();
    for (u, t) in TEXT_BASELINES_UNITS.iter().zip(TEXT_UNITS) {
        let (Unit::TextBaselines(unit), Unit::Text(text)) = (u, t) else {
            panic!("{u:?} {t:?}")
        };
        run.extend(text_baseline_blocks().iter().map(|b| b.name(unit)));
        run.extend(text_blocks().iter().map(|b| b.name(text)));
        want.extend(pair_names(unit));
    }
    let pairs = baseline_pairs();
    assert_eq!(want.len(), 52);
    for p in &pairs {
        assert_eq!(p.rows, ["frame_wall"], "{}", p.name());
        for side in [&p.num, &p.den] {
            assert!(run.contains(side), "no run holds {side:?}");
        }
    }
    let got: BTreeSet<(String, String)> = pairs
        .iter()
        .map(|p| (p.num.clone(), p.den.clone()))
        .collect();
    assert_eq!(got.len(), pairs.len(), "a pair twice");
    assert_eq!(got, want);
}

/// A temporary directory of the system's, removed when dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let p = std::env::temp_dir().join(format!(
            "spinext-timing-text-baselines-test-{}-{tag}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).expect("a temporary directory");
        TempDir(p)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `app-counts ratios` over a hand-made comparison of `text` and
/// `text-baselines` (two sides of one run, each block's `frame_wall` a
/// value of its own): `ratios.tsv` holds every row of [`ratio_pairs`] as
/// before, then the 52 of section 4 with their own ratios, over two runs.
///
/// Catches: the pairs named and never taken by the command; the `text`
/// group's pairs lost; numerator and denominator swapped.
#[test]
#[ignore = "a6"]
fn app_counts_ratios_takes_the_pairs() {
    let dir = TempDir::new("ratios");
    let mut value: BTreeMap<String, f64> = BTreeMap::new();
    let mut samples = Vec::new();
    let mut add = |block: String, row: &str, v: f64| {
        samples.push(SampleRecord {
            run: 1,
            block,
            row: row.into(),
            value_us: Some(v),
            ..SampleRecord::default()
        });
    };
    for (u, t) in TEXT_BASELINES_UNITS.iter().zip(TEXT_UNITS) {
        let (Unit::TextBaselines(unit), Unit::Text(text)) = (u, t) else {
            panic!("{u:?} {t:?}")
        };
        let names = text_blocks().into_iter().map(|b| b.name(text));
        for n in names.chain(text_baseline_blocks().iter().map(|b| b.name(unit))) {
            let v = 100.0 + 7.0 * value.len() as f64;
            add(n.clone(), "frame_wall", v);
            if n.contains(" scroll-blit; ") {
                add(n.clone(), "strips_wall", v / 2.0);
            }
            value.insert(n, v);
        }
    }
    for side in ["a", "b"] {
        let d = dir.0.join(side);
        std::fs::create_dir_all(&d).expect("a side's directory");
        let mut bytes = Vec::new();
        SamplesFile {
            header: vec![("timebase".into(), "125/3".into())],
            samples: samples.clone(),
        }
        .write(&mut bytes)
        .expect("a samples table");
        std::fs::write(d.join("samples.tsv"), bytes).expect("samples.tsv");
    }
    let args = RatiosArgs {
        data: dir.0.clone(),
        out: dir.0.join("out"),
    };
    run_ratios(&args).expect("ratios");
    let f = std::fs::File::open(args.out.join("ratios.tsv")).expect("ratios.tsv");
    let table = read_table(std::io::BufReader::new(f)).expect("a table");
    let before: usize = ratio_pairs().iter().map(|p| p.rows.len()).sum();
    let mut got: Vec<Vec<String>> = table.rows;
    let ours = got.split_off(before);
    assert!(
        got.iter().all(|r| !r[0].contains("text-baselines/")),
        "the text group's rows come first"
    );
    let ours: BTreeMap<String, Vec<String>> = ours
        .into_iter()
        .map(|r| (r[0].clone(), r[1..4].to_vec()))
        .collect();
    let want: BTreeMap<String, Vec<String>> = TEXT_UNITS
        .iter()
        .flat_map(|u| {
            let unit = u.name().replace("text:", "");
            pair_names(&unit).collect::<Vec<_>>()
        })
        .map(|(n, d)| {
            let ratio = format!("{:.4}", value[&n] / value[&d]);
            let row = vec!["frame_wall".to_string(), "2".to_string(), ratio];
            (format!("{n} over {d}"), row)
        })
        .collect();
    assert_eq!(want.len(), 52);
    assert_eq!(ours, want);
}

// ------------------------------------------------- the page's positions

/// `full`'s scroll is 0 at every frame; `scroll-frac`'s is a line and a
/// quarter pixel a step of the triangle wave over the page's extra lines,
/// for a small page and for a unit's 64.
///
/// Catches: `scroll`'s whole lines; a quarter pixel in all, not a step; a
/// wave to n − 1, or one that never turns.
#[test]
#[ignore = "a6"]
fn the_scroll_of_a_frame() {
    for extra in [EXTRA, 64] {
        let p = page(&PageConfig {
            extra_lines: extra as usize,
            text: TextSource::Synthetic,
            ..config(Path::new(""))
        });
        for f in 0..4 * extra + 2 {
            assert_eq!(frame_scroll(&p, VelloFrame::Full, f), 0.0, "{f}");
            assert_eq!(
                frame_scroll(&p, VelloFrame::ScrollFrac, f),
                kept_scroll(f, extra),
                "{extra} further lines, frame {f}"
            );
        }
    }
}

/// The first point of a fill's path.
fn first_point(path: &spinext_core::Path) -> (f64, f64) {
    match path.commands.first() {
        Some(PathCommand::MoveTo(p)) => (p.x, p.y),
        c => panic!("a glyph that starts with {c:?}"),
    }
}

/// `page_glyphs` at `scroll-frac`'s scrolls gives the glyphs that
/// `scroll-kept`'s scenes draw (`TextPage::scene` at Glyph, four y phases):
/// line by line and in order, each instance's outline lies at its glyph's
/// position, exactly in y, a multiple of 1/4 px, and within 1/8 px in x
/// (Spinext rounds the pen to a phase, a Vello renderer is given the exact
/// one); the ids and pens are the runs'.
///
/// Catches: the scroll added; the scroll's fraction dropped or rounded to a
/// pixel; the lines of the page's top at every scroll; an x rounded to
/// 1/4 px; the character for the glyph's id; one vector for the whole page.
#[test]
#[ignore = "a6"]
fn the_glyphs_are_where_scroll_kept_draws_them() {
    let Some(font) = font("the_glyphs_are_where_scroll_kept_draws_them") else {
        return;
    };
    let c = config(&font);
    let (vello, mut kept) = (page(&c), page(&c));
    // Each glyph id's first outline point from its pen, as frame 0 has it
    // the first time it is met.
    let mut outline: BTreeMap<u32, (f64, f64)> = BTreeMap::new();
    let mut fractions = BTreeSet::new();
    for f in 0..2 * EXTRA {
        let scroll = frame_scroll(&vello, VelloFrame::ScrollFrac, f);
        let lines = page_glyphs(&vello, scroll, |id, x, y| (id, x, y));
        let (scene, _) = kept.scene(Placement::Glyph { phases: 4 }, kept_scroll(f, EXTRA), 4);
        let runs = kept.runs(kept_scroll(f, EXTRA)).0;
        assert_eq!(lines.len(), runs.len(), "frame {f}: a vector a line");
        assert!(lines.len() == 5 && lines.iter().all(|l| l.len() > 9));
        for (l, r) in lines.iter().zip(runs) {
            let got: Vec<(u32, f32)> = l.iter().map(|&(id, x, _)| (id, x)).collect();
            let want: Vec<(u32, f32)> = r
                .glyphs
                .iter()
                .map(|g| (u32::from(g.id), g.x as f32))
                .collect();
            assert_eq!(got, want, "frame {f}: ids and pens");
        }
        let glyphs: Vec<(u32, f32, f32)> = lines.concat();
        // The first instance is the white page.
        let instances = &scene.frame.instances[1..];
        assert_eq!(glyphs.len(), instances.len(), "frame {f}");
        for (&(id, x, y), i) in glyphs.iter().zip(instances) {
            let p = first_point(&scene.fills[&i.fill].path);
            let at = (
                f64::from(i.dx) + p.0 - f64::from(x),
                f64::from(i.dy) + p.1 - f64::from(y),
            );
            let o = *outline.entry(id).or_insert(at);
            assert!((at.1 - o.1).abs() < 1e-9, "frame {f}: glyph {id}'s y {y}");
            assert!(
                (at.0 - o.0).abs() <= 0.25 + 1e-4,
                "frame {f}: glyph {id}'s x {x}"
            );
            assert_eq!((4.0 * y).fract(), 0.0, "frame {f}: y {y}");
            fractions.insert((4.0 * y.rem_euclid(1.0)) as u8);
        }
    }
    assert_eq!(fractions, BTreeSet::from([0, 1, 2, 3]));
}

/// `scroll-frac`'s frames show those positions: frames 1 to 6, over the
/// turn at 5, against `cpu`'s Exact frame at `scroll-kept`'s scroll are
/// within the check's bound on `vello_cpu` without an atlas (no block of a
/// unit; drawn here because it shows the fraction), and with an atlas
/// within it of the frame whose lines stand at the whole pixel at or above.
///
/// READING: that whole pixel is what `glifo` does
/// (`renderer.rs`, `render_outline_glyph_from_atlas`: `ty.floor()`), which
/// section 4 leaves unknown; a change of Vello's revision may change it.
///
/// Catches: `scroll-frac` drawn as `full`; the fraction dropped for every
/// renderer; the quarter's sign; the frames begun at 1, or advanced by two.
#[test]
#[ignore = "a6"]
fn scroll_frac_frames_show_scroll_kepts_positions() {
    let test = "scroll_frac_frames_show_scroll_kepts_positions";
    let Some(font) = font(test) else { return };
    let c = config(&font);
    let mut check = PageCheck::new(&c, TILE).expect("the check");
    let list = [
        VelloRenderer::HybridAtlas,
        VelloRenderer::Cpu8,
        VelloRenderer::Cpu8Atlas,
    ];
    for r in usable(test, &list) {
        let b = block(r, VelloFrame::ScrollFrac);
        let mut w = BaselineFrames::new(b, page(&c), &c).expect("the block");
        step(&mut w, "frame 0");
        for f in 1..=6 {
            let what = format!("{r:?}: frame {f}");
            step(&mut w, &what);
            let got = w.pixels().expect(&what);
            let exact = kept_scroll(f, EXTRA);
            let at = if r.atlas() { exact.ceil() } else { exact };
            let rel = check.rel_at(&got, at).expect(&what);
            assert!(rel <= check.bound(), "{what}: rel {rel} at {at}");
        }
    }
}

// ---------------------------------------------------------- the check

/// A grey opaque pixel a value.
fn grey(values: &[u8]) -> Vec<u8> {
    values.iter().flat_map(|&v| [v, v, v, 255]).collect()
}

/// `rel` by hand: 0 for equal frames; 1 for a blank page; 2 for the ink
/// moved clear of itself; a difference counted whichever way it goes, over
/// the Exact frame's ink and not the other's. Errors: lengths that differ;
/// coloured ink, which one channel alone would take for black or for
/// white; an Exact frame without ink, whose ratio is no number.
///
/// Catches: signed differences, which cancel; Σ over the pixels or the
/// bytes, not the ink; NaN let through.
#[test]
#[ignore = "a6"]
fn rel_by_hand() {
    let exact = grey(&[255, 0, 155, 255]);
    let of = |v: &[u8]| rel(&grey(v), &exact).expect("a number");
    assert_eq!(of(&[255, 0, 155, 255]), 0.0);
    assert_eq!(of(&[255, 255, 255, 255]), 1.0);
    assert_eq!(of(&[0, 255, 255, 155]), 2.0);
    // 20 lighter and 15 darker: 35 of the ink 355.
    assert_eq!(of(&[255, 20, 140, 255]), 35.0 / 355.0);
    assert!(rel(&grey(&[255, 0, 155]), &exact).is_err());
    let blue: Vec<u8> = [[255; 4], [0, 0, 255, 255], [155, 155, 155, 255], [255; 4]].concat();
    assert!(rel(&blue, &exact).is_err());
    let blank = grey(&[255; 4]);
    assert!(rel(&blank, &blank).is_err());
}

/// The bound is twice `rel` of Glyph at four phases on the page, as
/// `app-counts text` counts it, and `cpu`'s own Exact frame has `rel` 0 at
/// scroll 0 and at a quarter pixel.
///
/// Catches: the bound of Line or of one phase; the bound at another em, or
/// not doubled; the Exact frame rounded to whole pixels.
#[test]
#[ignore = "a6"]
fn the_bound_is_twice_glyph_at_four_phases() {
    let Some(font) = font("the_bound_is_twice_glyph_at_four_phases") else {
        return;
    };
    let c = config(&font);
    let mut p = page(&c);
    let row = quality_row(&mut p, 14.0, Placement::Glyph { phases: 4 }).expect("a row");
    let mut check = PageCheck::new(&c, TILE).expect("the check");
    assert_eq!(check.bound(), 2.0 * row.rel);
    assert!(check.bound() > 0.0 && check.bound() < 0.5, "{}", row.rel);
    for (scroll, y_phases) in [(0.0, 1), (20.25, 4)] {
        let (scene, _) = p.scene(Placement::Exact, scroll, y_phases);
        let own = cpu_bytes(&scene, TILE).expect("cpu");
        assert_eq!(check.rel_at(&own, scroll), Ok(0.0), "{scroll}");
    }
    let (scene, _) = p.scene(Placement::Glyph { phases: 4 }, 0.0, 1);
    let glyph = cpu_bytes(&scene, TILE).expect("cpu");
    assert_eq!(check.full(&glyph), Ok(row.rel));
}

/// The Steps row, on every renderer: the page passes the check; a blank
/// frame (scrolled past the last line: the white page alone) and the page
/// one line off (scrolled by a line) fail it, with `rel` 1 and over 1.
///
/// Catches: a renderer that draws nothing, at another em, hinted, or in
/// another place; the check of `share_over_32` that `baselines` has, whose
/// bound a blank page of text may pass; `rel` of the frame against itself.
#[test]
#[ignore = "a6"]
fn a_right_page_passes_and_a_wrong_one_fails() {
    let test = "a_right_page_passes_and_a_wrong_one_fails";
    let Some(font) = font(test) else { return };
    let c = config(&font);
    let mut check = PageCheck::new(&c, TILE).expect("the check");
    for r in usable(test, &RENDERERS) {
        let what = format!("{r:?}");
        let b = block(r, VelloFrame::Full);
        let mut w = BaselineFrames::new(b, page(&c), &c).expect(&what);
        for f in 0..2 {
            step(&mut w, &what);
            let got = w.pixels().expect(&what);
            let rel = check.full(&got);
            println!(
                "{what}: frame {f}: rel {rel:?}, the bound {}",
                check.bound()
            );
            assert!(rel.is_ok(), "{what}: frame {f}: {rel:?}");
        }
        let blank = drawn(&mut w, 1000.0 * LINE_HEIGHT, &what);
        assert!(blank == grey(&vec![255; 304 * 120]), "{what}: not blank");
        assert_eq!(check.rel_at(&blank, 0.0), Ok(1.0), "{what}");
        assert!(check.full(&blank).is_err(), "{what}: a blank frame passes");
        let off = drawn(&mut w, LINE_HEIGHT, &what);
        let rel = check.rel_at(&off, 0.0).expect(&what);
        assert!(rel > 1.0, "{what}: a line off: {rel}");
        assert!(check.full(&off).is_err(), "{what}: a line off passes");
        assert!(check.rel_at(&off, LINE_HEIGHT).expect(&what) <= check.bound());
    }
}

/// [`baseline_checked`] on every block of a unit: the items, by name and
/// each once, with their values, and the frames going on from the check's
/// (`scroll-frac` at frame 5); and on a page of other text it is an error
/// that names the block, for `full` and for `scroll-frac`.
///
/// READING: section 4 names only `rel` of `scroll-frac` as an item, and
/// that the rows say the atlas is experimental; the rest is the least that
/// tells a reader what a row drew. Frame 0 of `scroll-frac` is the
/// renderer's `full` frame, so it is held to the bound too.
///
/// Catches: the check made and its result dropped; `scroll-frac` stopped by
/// the bound at a fraction of a pixel, or its `rel` of frame 0 alone; the
/// frames begun again at 0; the atlas items on a renderer without one.
#[test]
#[ignore = "a6"]
fn the_check_gives_the_items_and_stops_a_wrong_page() {
    let test = "the_check_gives_the_items_and_stops_a_wrong_page";
    let Some(font) = font(test) else { return };
    let c = config(&font);
    let other = PageConfig {
        seed: 2,
        ..c.clone()
    };
    let mut check = PageCheck::new(&c, TILE).expect("the check");
    let usable = usable(test, &RENDERERS);
    for (b, name) in BLOCKS {
        if !usable.contains(&b.renderer) {
            continue;
        }
        let wrong = BaselineFrames::new(b, page(&other), &other).expect(name);
        let Err(e) = baseline_checked(wrong, &mut check, name) else {
            panic!("{name}: another page passes")
        };
        assert!(e.contains(name), "{e:?} does not name {name}");

        let w = BaselineFrames::new(b, page(&c), &c).expect(name);
        let (mut w, items) = baseline_checked(w, &mut check, name).expect(name);
        let n = items.len();
        let items: BTreeMap<String, String> = items.into_iter().collect();
        assert_eq!(items.len(), n, "{name}: an item twice");
        let mut keys = BTreeSet::from(["rel", "rel_bound", "glyphs", "lines", "threads", "note"]);
        if b.renderer.atlas() {
            keys.insert("atlas_glyphs");
            assert!(items["note"].contains("experimental"), "{name}: {items:?}");
            let held = w.atlas_glyphs().expect(name);
            assert_eq!(items["atlas_glyphs"], held.to_string(), "{name}");
        }
        assert_eq!(
            items.keys().map(String::as_str).collect::<BTreeSet<_>>(),
            keys,
            "{name}"
        );
        let runs = page(&c);
        let runs = runs.runs(0.0).0;
        let glyphs: usize = runs.iter().map(|l| l.glyphs.len()).sum();
        assert_eq!(items["glyphs"], glyphs.to_string(), "{name}");
        assert_eq!(items["lines"], runs.len().to_string(), "{name}");
        let threads = if on_cpu(b.renderer) { "8" } else { "1" };
        assert_eq!(items["threads"], threads, "{name}");
        assert_eq!(
            items["rel_bound"],
            format!("{:.6}", check.bound()),
            "{name}"
        );

        // The same frames again, on a renderer of their own.
        let mut own = BaselineFrames::new(b, page(&c), &c).expect(name);
        let scrolls = b.frame == VelloFrame::ScrollFrac;
        let last = if scrolls { 4 } else { 0 };
        let mut rels = Vec::new();
        for f in 0..=last {
            step(&mut own, name);
            if f == last || scrolls {
                let scroll = if scrolls { kept_scroll(f, EXTRA) } else { 0.0 };
                let got = own.pixels().expect(name);
                rels.push(check.rel_at(&got, scroll).expect(name));
            }
        }
        let rels = if scrolls { &rels[1..] } else { &rels[..] };
        let got: Vec<f64> = items["rel"]
            .split(',')
            .map(|r| r.parse().expect(name))
            .collect();
        assert_eq!(got.len(), rels.len(), "{name}: {got:?}");
        for (g, r) in got.iter().zip(rels) {
            assert!((g - r).abs() < 0.001, "{name}: {got:?}, not {rels:?}");
        }
        if scrolls {
            assert!(rels[0] > check.bound(), "{name}: {rels:?}: nothing shown");
        }
        step(&mut w, name);
        step(&mut own, name);
        let (got, want) = (w.pixels().expect(name), own.pixels().expect(name));
        assert!(same(&got, &want), "{name}: the frame after the check");
    }
}

// ---------------------------------------------------------- the atlas

/// The cells an atlas of four x buckets needs for the glyphs of `lines`: a
/// glyph id and the bucket nearest its pen's fraction, the last bucket for
/// a fraction that would round to the next pixel (`glifo`'s
/// `quantize_subpixel`).
fn cells(lines: &[Vec<(u32, f32, f32)>]) -> BTreeSet<(u32, u8)> {
    lines
        .iter()
        .flatten()
        .map(|&(id, x, _)| (id, ((4.0 * x.fract()).round() as u8).min(3)))
        .collect()
}

/// An atlas block draws from Vello's atlas and the others do not, by the
/// two traces Vello leaves in public:
///
/// - the `Debug` text of its `Resources` ([`BaselineFrames::atlas_glyphs`]):
///   none before a frame, and never without `atlas_cache(true)`; with it,
///   a cell a (glyph, x bucket) of the page, as many after a second frame,
///   and after a scroll those of the lines met, none a y fraction;
/// - the pixels: a cell is drawn at whole pixels, so two scrolls 1/4 px
///   apart under one whole pixel give one frame with the atlas and two
///   without it.
///
/// What nothing public shows: that a frame's glyphs were hits. The hit and
/// miss counts are behind `Resources`' private fields.
///
/// Catches: `.atlas_cache` never called (it is off by default), or on for
/// every renderer; an atlas made anew each frame; the atlas filled by one
/// run and the page drawn without it.
#[test]
#[ignore = "a6"]
fn an_atlas_block_draws_from_the_atlas() {
    let test = "an_atlas_block_draws_from_the_atlas";
    let Some(font) = font(test) else { return };
    let c = config(&font);
    let p = page(&c);
    for r in usable(test, &RENDERERS) {
        let what = format!("{r:?}");
        let b = block(r, VelloFrame::Full);
        let mut w = BaselineFrames::new(b, page(&c), &c).expect(&what);
        assert_eq!(w.atlas_glyphs(), None, "{what}: before a frame");
        let mut want = BTreeSet::new();
        for scroll in [0.0, 0.0, 20.25, 20.5, 40.75] {
            drawn(&mut w, scroll, &what);
            want.extend(cells(&page_glyphs(&p, scroll, |id, x, y| (id, x, y))));
            let held = r.atlas().then_some(want.len() as u64);
            assert_eq!(w.atlas_glyphs(), held, "{what}: at {scroll}");
        }
        let (quarter, half) = (drawn(&mut w, 20.25, &what), drawn(&mut w, 20.5, &what));
        let apart = rel(&half, &quarter).expect(&what);
        if r.atlas() {
            assert_eq!(apart, 0.0, "{what}: 1/4 px apart");
        } else {
            assert!(apart > 0.05, "{what}: 1/4 px apart: {apart}");
        }
    }
}

// ------------------------------------------------- the timed span

/// The rows of every renderer's frames are the module's four, each once,
/// and no GPU span: `build_wall` and `encode_wall` above 0 and together no
/// more than `frame_wall`; `encode_wall` the larger where it holds the
/// strips (`vello_hybrid` and `vello_cpu` without an atlas), and under half
/// the least frame on `vello`, whose render makes them.
///
/// It does not pin which call falls in which row: `encode_wall` begun with
/// the frame, or ended before `vello_cpu`'s `flush`, passes. The module's
/// table says it, and a reader of the builder's code checks it.
///
/// Catches: a row missing, or of the `text` blocks (`prepare_wall`); the
/// two rows swapped; `encode_wall` to the end of the render.
#[test]
#[ignore = "a6"]
fn the_rows_of_every_renderer() {
    let test = "the_rows_of_every_renderer";
    let Some(font) = font(test) else { return };
    let c = config(&font);
    for r in usable(test, &RENDERERS) {
        let b = block(r, VelloFrame::Full);
        let mut w = BaselineFrames::new(b, page(&c), &c).expect("the block");
        let (mut least_wall, mut least_encode) = (f64::INFINITY, f64::INFINITY);
        for f in 0..4 {
            let what = format!("{r:?}: frame {f}");
            let out = step(&mut w, &what);
            assert_eq!(out.gpu, None, "{what}");
            let names: Vec<&str> = out.rows.iter().map(|(k, _)| k.as_str()).collect();
            assert_eq!(
                names,
                ["frame_wall", "frame_cpu", "build_wall", "encode_wall"],
                "{what}"
            );
            let [wall, cpu, build, encode] = [0, 1, 2, 3].map(|i| out.rows[i].1);
            println!("{what}: {:?}", out.rows);
            assert!(wall.is_finite() && cpu.is_finite() && cpu >= 0.0, "{what}");
            assert!(build > 0.0 && encode > 0.0, "{what}: {:?}", out.rows);
            assert!(build + encode < wall, "{what}: {:?}", out.rows);
            if matches!(r, VelloRenderer::Hybrid | VelloRenderer::Cpu8) {
                assert!(encode > build, "{what}: {:?}", out.rows);
            }
            least_wall = least_wall.min(wall);
            least_encode = least_encode.min(encode);
        }
        if r == VelloRenderer::Compute {
            assert!(
                least_encode < least_wall / 2.0,
                "{least_encode} of {least_wall}"
            );
        }
    }
}

/// A frame's scene holds its own page alone, on `vello_cpu`: the least time
/// outside `build_wall` and `encode_wall` (the render) of the last
/// eight of 200 frames is not six times that of frames 1 to 8. The white rectangle hides from the
/// pixels what an earlier frame left in a scene that was not cleared.
///
/// Not on `vello_hybrid`: there 64 frames without a reset add half to a
/// render of 1.7 ms, most of it the wait for the GPU, too little to tell
/// from load. A reader of the builder's code checks that one.
///
/// Catches: a `vello_cpu` scene never reset, whose frames cost more and
/// more.
#[test]
#[ignore = "a6"]
fn a_frame_draws_no_earlier_frames_scene() {
    let test = "a_frame_draws_no_earlier_frames_scene";
    let Some(font) = font(test) else { return };
    let c = config(&font);
    for r in [VelloRenderer::Cpu8, VelloRenderer::Cpu8Atlas] {
        let b = block(r, VelloFrame::Full);
        let mut w = BaselineFrames::new(b, page(&c), &c).expect("the block");
        let what = format!("{r:?}");
        let renders: Vec<f64> = (0..200)
            .map(|_| {
                let out = step(&mut w, &what);
                let [wall, build, encode] = ["frame_wall", "build_wall", "encode_wall"]
                    .map(|k| out.rows.iter().find(|(n, _)| n == k).expect(k).1);
                wall - build - encode
            })
            .collect();
        let least = |r: &[f64]| r.iter().copied().fold(f64::INFINITY, f64::min);
        let (first, last) = (least(&renders[1..9]), least(&renders[192..]));
        println!("{what}: the render {first} us, then {last} us");
        assert!(last < 6.0 * first, "{what}: {first} us, then {last} us");
    }
}

/// No frame lays out or reads the font's file: both are made from a copy of
/// it, the copy is deleted, and every block's frames still draw text, over
/// `scroll-frac`'s turn. That [`BaselineFrames`] holds a laid-out
/// [`TextPage`] and no [`PageConfig`] keeps it so by its types; this pins
/// that none gets round it. And a page of synthetic glyphs, whose ids are
/// all 0, is refused, not drawn as the font's missing glyph.
///
/// Catches: `TextPage::new` or the font's bytes read in `setup` or `frame`.
#[test]
#[ignore = "a6"]
fn no_frame_lays_out() {
    let test = "no_frame_lays_out";
    let Some(font) = font(test) else { return };
    let usable = usable(test, &RENDERERS);
    for (b, name) in BLOCKS {
        if !usable.contains(&b.renderer) {
            continue;
        }
        let dir = TempDir::new("font");
        let copy = dir.0.join("font.ttf");
        std::fs::copy(&font, &copy).expect("a copy of the font");
        let c = config(&copy);
        let mut w = BaselineFrames::new(b, page(&c), &c).expect(name);
        drop(dir);
        assert!(
            TextPage::new(c.clone()).is_err(),
            "a layout without its font"
        );
        for _ in 0..=EXTRA {
            step(&mut w, name);
        }
        let got = w.pixels().expect(name);
        assert!(got.as_chunks::<4>().0.iter().any(|p| p[0] < 64), "{name}");
        let synthetic = PageConfig {
            text: TextSource::Synthetic,
            ..c
        };
        assert!(BaselineFrames::new(b, page(&synthetic), &synthetic).is_err());
    }
}
