// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The scrolling kinds of the `text` blocks (design/020 step a5) on two
//! small pages of synthetic glyphs, six drawn lines each and five further
//! ones, so that tri(f) turns at frames 5 and 10 and the frames 0 to 11
//! ([`FRAMES`]) hold both turns, where a unit's 64 lines would take 129:
//!
//! - [`tight`]: 400 × 96 at 28 px with a line height of 16, no margin: the
//!   ink of a line reaches into both neighbours' slots, the slots fall on
//!   tile edges at 16 (so no strip is grown past what is asked of it), and
//!   the ink that leaves the six lines' rows leaves the surface;
//! - [`loose`]: 208 × 130 at 14 px with a line height of 20 and a margin
//!   of 7, as a unit's page: every line's ink inside its slot, rows above
//!   and below the lines, the slots off the tile edges.

use std::ops::Range;

use spinext_core::Color;

use super::*;
use crate::tsv::SampleRecord;
use crate::workloads::app_counts::ratio_rows;

/// The lines beyond the drawn ones on both pages.
const EXTRA: u64 = 5;
/// L on both pages.
const LINES: usize = 6;
/// The frames taken: one period of tri and two frames of the next.
const FRAMES: u64 = 2 * EXTRA + 2;

const LINE: Placement = Placement::Line;

fn tight() -> PageConfig {
    PageConfig {
        size: SurfaceSize::new(400, 96),
        em_px: 28.0,
        line_height: 16,
        margin: 0,
        glyphs: None,
        extra_lines: EXTRA as usize,
        text: TextSource::Synthetic,
        seed: 1,
    }
}

fn loose() -> PageConfig {
    PageConfig {
        size: SurfaceSize::new(208, 130),
        em_px: 14.0,
        line_height: 20,
        margin: 7,
        ..tight()
    }
}

/// Step a5's ten blocks with their names after `text/{unit}/`, in the
/// listed order (READING of [`text_blocks`]).
const A5: [(TextBlock, &str); 10] = {
    use TextKind::{Scroll, ScrollBlit, ScrollKept};
    use TextRenderer::{Metal, MetalInPlace, Simd};
    [
        (
            block(GLYPH, Scroll, MetalInPlace),
            "glyph scroll; metal in place; b2b warm",
        ),
        (
            block(LINE, Scroll, MetalInPlace),
            "line scroll; metal in place; b2b warm",
        ),
        (
            block(GLYPH, ScrollKept, MetalInPlace),
            "glyph scroll-kept; metal in place; b2b warm",
        ),
        (
            block(LINE, ScrollKept, MetalInPlace),
            "line scroll-kept; metal in place; b2b warm",
        ),
        (
            block(GLYPH, ScrollBlit, Metal),
            "glyph scroll-blit; metal; b2b warm",
        ),
        (
            block(LINE, ScrollBlit, Metal),
            "line scroll-blit; metal; b2b warm",
        ),
        (block(GLYPH, Scroll, Simd), "glyph scroll; simd; b2b warm"),
        (block(LINE, Scroll, Simd), "line scroll; simd; b2b warm"),
        (
            block(GLYPH, ScrollBlit, Simd),
            "glyph scroll-blit; simd; b2b warm",
        ),
        (
            block(LINE, ScrollBlit, Simd),
            "line scroll-blit; simd; b2b warm",
        ),
    ]
};

/// Step a5's blocks on `simd`, or those on `metal`.
fn a5_on(simd: bool) -> impl Iterator<Item = (TextBlock, &'static str)> {
    A5.into_iter()
        .filter(move |(b, _)| (b.renderer == TextRenderer::Simd) == simd)
}

/// The triangle wave of the tests' own.
fn wave(f: u64) -> u64 {
    let at = f % (2 * EXTRA);
    at.min(2 * EXTRA - at)
}

/// The fill of a line at any y phase, or of a (glyph, x phase) at any.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Class {
    Page,
    Line(u64),
    Glyph(char, u8),
}

/// Section 3's frames of one kind and placement, and the rasters its
/// table keeps, from a page of the test's own.
struct Oracle {
    page: TextPage,
    config: PageConfig,
    block: TextBlock,
    held: BTreeMap<FillId, (Class, u64)>,
    /// What gives a raster's bytes: `metal` for its blocks, `cpu` for
    /// `simd`'s, as [`exact_bytes`] says.
    metal: Option<MetalRenderer>,
    bytes: BTreeMap<FillId, u64>,
}

/// What the table gives of one frame.
struct Expected {
    scene: SceneDesc,
    made: u64,
    /// The rasters held after the frame's releases, and their bytes.
    held: u64,
    raster_bytes: u64,
    /// The most rasters held of one line, or of one (glyph, x phase).
    phases: usize,
}

impl Oracle {
    fn new(c: &PageConfig, b: &TextBlock) -> Oracle {
        let page = page(c);
        assert_eq!(page.lines(), LINES, "the drawn lines");
        Oracle {
            page,
            config: c.clone(),
            block: *b,
            held: BTreeMap::new(),
            metal: (b.renderer != TextRenderer::Simd)
                .then(|| MetalRenderer::new().expect("a Metal device")),
            bytes: BTreeMap::new(),
        }
    }

    /// The scroll of frame `f` and its y phases to a pixel.
    fn scroll(&self, f: u64) -> (f64, u8) {
        let lh = f64::from(self.config.line_height);
        match self.block.kind {
            TextKind::ScrollKept => ((lh + 0.25) * wave(f) as f64, 4),
            _ => (lh * wave(f) as f64, 1),
        }
    }

    fn scene(&mut self, f: u64) -> (SceneDesc, Vec<InstanceKey>) {
        let (scroll, y_phases) = self.scroll(f);
        self.page.scene(self.block.placement, scroll, y_phases)
    }

    /// Each fill of frame `f`'s scene with its [`Class`], the glyph and x
    /// phase read from the page's runs.
    fn classes(&self, f: u64, scene: &SceneDesc, keys: &[InstanceKey]) -> BTreeMap<FillId, Class> {
        let of = scene.frame.instances.iter().map(|i| i.fill);
        let classes: Vec<Class> = if self.block.placement == LINE {
            keys.iter().map(|k| Class::Line(k.0)).collect()
        } else {
            let (runs, _) = self.page.runs(self.scroll(f).0);
            let glyphs = runs.iter().flat_map(|l| &l.glyphs).map(|g| {
                let q = (g.x - f64::from(self.config.margin)) * 4.0;
                let off = (q - q.floor() - 0.5).abs();
                assert!(off > 1e-6, "a pen between two phases: {g:?}");
                Class::Glyph(g.ch, (q.round() as i64).rem_euclid(4) as u8)
            });
            std::iter::once(Class::Page).chain(glyphs).collect()
        };
        assert_eq!(classes.len(), scene.frame.instances.len());
        let mut out: BTreeMap<FillId, Class> = BTreeMap::new();
        for (fill, class) in of.zip(classes) {
            assert_eq!(
                *out.entry(fill).or_insert(class),
                class,
                "one fill, one class"
            );
        }
        out
    }

    /// The exact bytes of the rasters of `scene`'s fills, the new ones
    /// asked of the renderer together.
    fn bytes(&mut self, scene: &SceneDesc) {
        let new: Vec<(FillId, spinext_core::PreparedFill)> = scene
            .fills
            .iter()
            .filter(|(id, _)| !self.bytes.contains_key(id))
            .map(|(id, fill)| (*id, spinext_core::prepare(fill).expect("prepare")))
            .collect();
        let list: Vec<spinext_core::PreparedFill> = new.iter().map(|(_, p)| p.clone()).collect();
        let sizes: Vec<_> = if let Some(r) = &mut self.metal {
            let ids = r.rasterize_all(&list).expect("rasterize");
            r.flush();
            ids.iter().map(|&id| r.bytes(id).expect("held")).collect()
        } else {
            let mut r = CpuRenderer::new();
            let ids = r.rasterize_all(&list).expect("rasterize");
            ids.iter().map(|&id| r.bytes(id).expect("held")).collect()
        };
        for ((id, _), b) in new.iter().zip(sizes) {
            assert!(b.exact, "a bound, not the bytes");
            self.bytes.insert(*id, b.bytes);
        }
    }

    /// Frame `f`, the frames taken in order from 0: what it lacks is made;
    /// then a raster is released when the frame does not use it, or, for
    /// `scroll-kept`, when no fill of its class is in the frame.
    fn frame(&mut self, f: u64) -> Expected {
        let (scene, keys) = self.scene(f);
        let classes = self.classes(f, &scene, &keys);
        self.bytes(&scene);
        let before = self.held.len();
        for (id, class) in &classes {
            self.held.insert(*id, (*class, self.bytes[id]));
        }
        let made = (self.held.len() - before) as u64;
        let present: BTreeSet<Class> = classes.values().copied().collect();
        let kept = self.block.kind == TextKind::ScrollKept;
        self.held
            .retain(|id, (class, _)| classes.contains_key(id) || (kept && present.contains(class)));
        let mut phases: BTreeMap<Class, usize> = BTreeMap::new();
        for (class, _) in self.held.values() {
            *phases.entry(*class).or_default() += 1;
        }
        Expected {
            scene,
            made,
            held: self.held.len() as u64,
            raster_bytes: self.held.values().map(|(_, b)| b).sum(),
            phases: phases.into_values().max().unwrap_or(0),
        }
    }
}

// ------------------------------------------------- names, order and pairs

/// Each unit's blocks are section 3's 20, in [`text_blocks`]' order:
/// `metal` with all six kinds in the table's order, `scroll-blit` with the
/// copy back and the rest in place, then `simd` with four; Glyph before
/// Line.
///
/// Catches: `scroll-kept` on `simd`, or `typing`; `scroll-blit` in place,
/// or named so; a5's blocks ahead of a4's; a placement left out.
#[test]
fn the_twenty_blocks_of_a_unit() {
    let want: Vec<(TextBlock, &str)> = [&A4[..6], &A5[..6], &A4[6..], &A5[6..]].concat();
    assert_eq!(want.len(), 20);
    for u in TEXT_UNITS {
        let Unit::Text(unit) = u else { panic!("{u:?}") };
        let got: Vec<(TextBlock, String)> = text_blocks()
            .into_iter()
            .map(|b| (b, b.name(unit)))
            .collect();
        let want: Vec<(TextBlock, String)> = want
            .iter()
            .map(|(b, n)| (*b, format!("text/{unit}/{n}")))
            .collect();
        assert_eq!(got, want);
    }
}

/// `ratio_pairs()` over one run of a hand-made samples table that holds
/// every `text` block with a `frame_wall` of its own (and `scroll-blit` on
/// `metal` a `strips_wall`): the rows of the pairs with a block of step a5
/// are exactly section 7's, each with its own ratio: a unit's 5 Glyph over
/// Line, 2 `scroll-kept` over `scroll` (`metal` in place), 4 `scroll-blit`
/// over `scroll` (`simd`; `metal` over the block in place) on
/// `frame_wall`; and 2 of `scroll-blit`'s `strips_wall` over `scroll`'s
/// `frame_wall` on `metal`. 13 a unit, 52.
///
/// READING: `scroll` has no `strips_wall` (section 3 gives the row to
/// `scroll-blit` alone), so "on `metal` also `strips_wall`" is over
/// `scroll`'s `frame_wall`, as the table of decisions reads it. How a
/// [`RatioPair`] says so is free: the row's cell only starts with
/// `strips_wall`.
///
/// Catches: `strips_wall` taken as a row of both blocks, an error on every
/// real comparison; `scroll-blit` on `metal` over `scroll` on `simd`;
/// `scroll` over `scroll-kept`; Glyph over Line across kinds; a `simd`
/// `strips_wall` pair; a unit or a placement left out.
#[test]
#[ignore = "a5"]
fn the_ratio_pairs_of_the_scrolling_kinds() {
    let mut samples = Vec::new();
    let mut value: BTreeMap<(String, &str), f64> = BTreeMap::new();
    let (mut ours, mut want) = (BTreeSet::new(), Vec::new());
    let mut next = 100.0;
    for u in TEXT_UNITS {
        let Unit::Text(unit) = u else { panic!("{u:?}") };
        let name = |n: &str| format!("text/{unit}/{n}");
        for (b, n) in A4.iter().chain(&A5) {
            let mut rows = vec!["frame_wall"];
            if b.kind == TextKind::ScrollBlit {
                rows.push("strips_wall");
            }
            for row in rows {
                next += 1.0;
                value.insert((name(n), row), next);
                samples.push(SampleRecord {
                    run: 1,
                    block: name(n),
                    row: row.into(),
                    value_us: Some(next),
                    ..SampleRecord::default()
                });
            }
        }
        ours.extend(A5.iter().map(|(_, n)| name(n)));
        for (b, n) in &A5 {
            if b.placement != LINE {
                want.push((name(n), name(&n.replace("glyph ", "line ")), "frame_wall"));
            }
            let over = match (b.kind, b.renderer) {
                (TextKind::Scroll, _) => continue,
                (_, TextRenderer::Simd) => "scroll; simd; b2b warm",
                _ => "scroll; metal in place; b2b warm",
            };
            let placement = if b.placement == LINE { "line" } else { "glyph" };
            let over = name(&format!("{placement} {over}"));
            want.push((name(n), over.clone(), "frame_wall"));
            if b.renderer == TextRenderer::Metal {
                want.push((name(n), over, "strips_wall"));
            }
        }
    }
    let pairs: Vec<RatioPair> = ratio_pairs()
        .into_iter()
        .filter(|p| ours.contains(&p.num) || ours.contains(&p.den))
        .collect();
    let mut got: Vec<(String, bool, f64)> = ratio_rows(&samples, &samples, &pairs)
        .expect("ratios of a whole run")
        .into_iter()
        .map(|r| {
            let strips = r.row.starts_with("strips_wall");
            assert!(strips || r.row == "frame_wall", "{:?}", r.row);
            (r.pair, strips, r.median)
        })
        .collect();
    let mut want: Vec<(String, bool, f64)> = want
        .into_iter()
        .map(|(num, den, row)| {
            let v = value[&(num.clone(), row)] / value[&(den.clone(), "frame_wall")];
            (format!("{num} over {den}"), row == "strips_wall", v)
        })
        .collect();
    assert_eq!(want.len(), 52);
    let by = |a: &(String, bool, f64), b: &(String, bool, f64)| (&a.0, a.1).cmp(&(&b.0, b.1));
    got.sort_by(by);
    want.sort_by(by);
    assert_eq!(got, want);
}

// --------------------------------------------- the wave, the move, the strips

/// tri is 0, 1, ..., n, n − 1, ..., 0, 1, ...: up by one, down by one,
/// each end once a period, for a unit's 64 as for a small n.
///
/// Catches: a saw-tooth (n, then 0); an end taken twice (a frame in which
/// no line enters); a wave to n − 1.
#[test]
#[ignore = "a5"]
fn the_triangle_wave() {
    let of = |n, f: Range<u64>| f.map(|f| tri(f, n)).collect::<Vec<u64>>();
    assert_eq!(of(3, 0..14), [0, 1, 2, 3, 2, 1, 0, 1, 2, 3, 2, 1, 0, 1]);
    assert_eq!(of(1, 0..5), [0, 1, 0, 1, 0]);
    assert_eq!(of(0, 0..3), [0; 3]);
    assert_eq!(of(64, 62..67), [62, 63, 64, 63, 62]);
    assert_eq!(of(64, 126..131), [2, 1, 0, 1, 2]);
    assert_eq!(of(EXTRA, 0..30), (0..30).map(wave).collect::<Vec<u64>>());
}

/// [`move_rows`] on a 3 × 9 target whose rows are told apart: the rows 2
/// to 6 moved by 2 up and down, by 4, by their count and past it, and by
/// 0. Rows with no source, and rows outside, keep their bytes.
///
/// Catches: the wrong way; rows outside the lines moved in; an overlapping
/// copy in the wrong order (a row repeated); part of a row; a move by more
/// than there are rows out of bounds.
#[test]
#[ignore = "a5"]
fn a_move_of_rows() {
    let size = SurfaceSize::new(3, 9);
    let moved = |by: i32| {
        let mut t = Target::new(size);
        for y in 0..9u32 {
            for x in 0..3u32 {
                t.set_pixel(x, y, Color::new(y as u8, x as u8, 7, 255));
            }
        }
        move_rows(&mut t, 2..7, by);
        (0..9u32)
            .map(|y| {
                let row = t.pixel(0, y).r;
                for x in 0..3u32 {
                    assert_eq!(t.pixel(x, y), Color::new(row, x as u8, 7, 255));
                }
                row
            })
            .collect::<Vec<u8>>()
    };
    assert_eq!(moved(-2), [0, 1, 4, 5, 6, 5, 6, 7, 8]);
    assert_eq!(moved(2), [0, 1, 2, 3, 2, 3, 4, 7, 8]);
    assert_eq!(moved(-4), [0, 1, 6, 3, 4, 5, 6, 7, 8]);
    for none in [0, 5, -5, 40, -40] {
        assert_eq!(moved(none), [0, 1, 2, 3, 4, 5, 6, 7, 8], "by {none}");
    }
}

/// [`strips`] of six lines of 20 rows from row 7 on a surface of 208 ×
/// 130: the entering line's slot at the end it enters by, widened to its
/// ink either way and no further, and the slot at the other end; whole
/// rows; clipped to the surface.
///
/// READING: as [`strips`] says: whole rows, the second not widened.
///
/// Catches: the two ends swapped; the slot replaced by the ink's bounds
/// (rows of the slot with old ink left); a slot counted from row 0; ink
/// off the surface kept.
#[test]
#[ignore = "a5"]
fn the_two_strips() {
    let size = SurfaceSize::new(208, 130);
    let of =
        |up, ink: Range<i32>| strips(7..127, 20, up, Rect::new(9, ink.start, 60, ink.end), size);
    let rows = |a: i32, b: i32| Rect::new(0, a, 208, b);
    assert_eq!(of(true, 110..124), [rows(107, 127), rows(7, 27)]);
    assert_eq!(of(true, 100..129), [rows(100, 129), rows(7, 27)]);
    assert_eq!(of(true, 90..140), [rows(90, 130), rows(7, 27)]);
    assert_eq!(of(false, 10..24), [rows(7, 27), rows(107, 127)]);
    assert_eq!(of(false, 3..31), [rows(3, 31), rows(107, 127)]);
    assert_eq!(of(false, -4..20), [rows(0, 27), rows(107, 127)]);
}

// ----------------------------------------------------------------- frames

/// The frames 0 to 11 of every a5 block of `simd` or of `metal` on both
/// pages equal, byte for byte, `cpu`'s whole frame of the scene section 3
/// gives for that f; and `scroll`'s and `scroll-kept`'s damage is the
/// surface.
fn scrolls_equal_cpu(simd: bool) {
    // One page's reference frames serve every renderer and `scroll-blit`.
    let mut cpu: BTreeMap<(i32, bool, bool, u64), Vec<u8>> = BTreeMap::new();
    for c in [tight(), loose()] {
        for (b, name) in a5_on(simd) {
            let what = format!("{name}, line height {}", c.line_height);
            let mut w = TextFrames::new(b, page(&c), TILE).expect(name);
            let mut reference = page(&c);
            for f in 0..FRAMES {
                step(&mut w, &what);
                let kept = b.kind == TextKind::ScrollKept;
                let at = (c.line_height, b.placement == LINE, kept, wave(f));
                let want = cpu.entry(at).or_insert_with(|| {
                    let lh = f64::from(c.line_height);
                    let (by, y) = if kept { (lh + 0.25, 4) } else { (lh, 1) };
                    let (scene, _) = reference.scene(b.placement, by * wave(f) as f64, y);
                    cpu_bytes(&scene, TILE).expect("cpu")
                });
                assert!(want.contains(&0), "{what}: a blank reference");
                assert!(w.pixels() == *want, "{what}: frame {f} differs from cpu's");
                if b.kind != TextKind::ScrollBlit {
                    assert_eq!(w.damage(), [Rect::of_surface(c.size)], "{what}: frame {f}");
                }
            }
        }
    }
}

/// [`scrolls_equal_cpu`] for `simd`'s four blocks.
///
/// READING: `scroll`'s and `scroll-kept`'s frames damage the surface: every
/// line moves, and the table gives a damage to `typing` and `scroll-blit`
/// alone.
///
/// Catches: a page that stays at scroll 0, or goes the other way first;
/// tri that does not turn; a raster released and named again when its line
/// comes back; `scroll-blit` moved the wrong way, by a line too many, or
/// not at all.
#[test]
#[ignore = "a5"]
fn simd_scrolls_equal_cpu() {
    scrolls_equal_cpu(true);
}

/// [`scrolls_equal_cpu`] for `metal`'s six blocks.
///
/// Catches: also `scroll-kept` at whole pixels (y phases dropped), or its
/// phases of the wrong sign; `scroll-blit`'s copy back left out, or into a
/// new target each frame.
#[test]
#[ignore = "a5"]
fn metal_scrolls_equal_cpu() {
    if gpu("metal_scrolls_equal_cpu") {
        scrolls_equal_cpu(false);
    }
}

/// The rows of `a` and `b` (whole frames of `size`) that differ.
fn rows_differing(a: &[u8], b: &[u8], size: SurfaceSize) -> BTreeSet<i32> {
    let row = 4 * size.width as usize;
    let differ = |(_, (a, b)): &(usize, (&[u8], &[u8]))| a != b;
    let rows = a.chunks(row).zip(b.chunks(row)).enumerate();
    rows.filter(differ).map(|(y, _)| y as i32).collect()
}

/// `bytes`' rows `rows` moved by `by` within `rows`, the test's own way:
/// from a copy, the rows with no source as they were.
fn moved(bytes: &[u8], size: SurfaceSize, rows: Range<i32>, by: i32) -> Vec<u8> {
    let at =
        |y: i32| 4 * size.width as usize * y as usize..4 * size.width as usize * (y as usize + 1);
    let mut out = bytes.to_vec();
    for y in rows.clone() {
        if rows.contains(&(y - by)) {
            out[at(y)].copy_from_slice(&bytes[at(y - by)]);
        }
    }
    out
}

/// What the page [`tight`] tests: over the steps of `cpu`'s frames, what a
/// move of the lines' rows gets wrong (outside the entering slot) is only
/// in the slot beside it, where the entering line's ink reaches, and in
/// the kept slot at the other end, where the leaving line's did; each of
/// the two is seen in both directions. So on this page a strip that is not
/// widened fails, and so does a missing second one, and the two strips of
/// section 3 suffice. The ink off the slots is more than a tile's growth:
/// the slots are tiles' rows at 16.
///
/// Catches nothing of the blocks: it keeps the page from going blind.
#[test]
fn the_tight_page_needs_both_strips() {
    let c = tight();
    let (lh, end) = (c.line_height, c.size.height as i32);
    let mut p = page(&c);
    let frames: Vec<Vec<u8>> = (0..=EXTRA)
        .map(|k| {
            let (scene, _) = p.scene(LINE, f64::from(lh) * k as f64, 1);
            cpu_bytes(&scene, TILE).expect("cpu")
        })
        .collect();
    let mut seen = BTreeSet::new();
    for k in 0..EXTRA as usize {
        for up in [true, false] {
            let (from, to) = if up { (k, k + 1) } else { (k + 1, k) };
            let by = if up { -lh } else { lh };
            let wrong = rows_differing(
                &moved(&frames[from], c.size, 0..end, by),
                &frames[to],
                c.size,
            );
            for slot in wrong.iter().map(|y| y / lh) {
                // Slots from the entering line's end.
                let slot = if up { LINES as i32 - 1 - slot } else { slot };
                assert!([0, 1, LINES as i32 - 1].contains(&slot), "slot {slot}");
                seen.insert((up, slot));
            }
        }
    }
    let last = LINES as i32 - 1;
    let all = [true, false].map(|up| [(up, 0), (up, 1), (up, last)]);
    assert_eq!(seen, all.as_flattened().iter().copied().collect());
}

/// `scroll-blit` beside `scroll` of the same renderer on [`tight`], at the
/// tile sizes 16 and 4, and on [`loose`], whose lines begin at its margin,
/// over both directions: equal byte for byte; frame 0's damage is the surface, a later frame's the two strips of section 3
/// ([`strips`]: the entering line's slot widened to its instances' bounds,
/// the kept slot at the other end).
fn blit_equals_scroll(simd: bool) {
    for (b, name) in a5_on(simd).filter(|(b, _)| b.kind == TextKind::ScrollBlit) {
        let scroll = TextBlock {
            kind: TextKind::Scroll,
            renderer: match b.renderer {
                TextRenderer::Simd => TextRenderer::Simd,
                _ => TextRenderer::MetalInPlace,
            },
            ..b
        };
        for (c, tile) in [
            (tight(), TileSize::T16),
            (tight(), TileSize::T4),
            (loose(), TILE),
        ] {
            let lh = c.line_height;
            let (start, end) = (c.margin, c.margin + LINES as i32 * lh);
            let mut blit = TextFrames::new(b, page(&c), tile).expect(name);
            let mut whole = TextFrames::new(scroll, page(&c), tile).expect(name);
            let mut reference = page(&c);
            for f in 0..FRAMES {
                let what = format!("{name}, line height {lh}, {tile:?}: frame {f}");
                step(&mut blit, &what);
                step(&mut whole, &what);
                assert!(
                    blit.pixels() == whole.pixels(),
                    "{what} differs from scroll's"
                );
                if f == 0 {
                    assert_eq!(blit.damage(), [Rect::of_surface(c.size)], "{what}");
                    continue;
                }
                let up = wave(f) > wave(f - 1);
                let scroll = f64::from(lh) * wave(f) as f64;
                let (scene, _) = reference.scene(b.placement, scroll, 1);
                let (first, last) = (start..start + lh, end - lh..end);
                let (slot, other) = if up { (last, first) } else { (first, last) };
                // The entering line's instances: Line's one, or as many
                // as its glyphs, at the end it enters by.
                let lines = &reference.runs(scroll).0;
                let n = |l: usize| {
                    if b.placement == LINE {
                        1
                    } else {
                        lines[l].glyphs.len()
                    }
                };
                let total = scene.frame.instances.len();
                let entering = if up {
                    total - n(LINES - 1)..total
                } else {
                    1..1 + n(0)
                };
                let (mut y0, mut y1) = (slot.start, slot.end);
                for r in entering.map(|k| scene.instance_bounds(k)) {
                    if !r.is_empty() {
                        (y0, y1) = (y0.min(r.y0), y1.max(r.y1));
                    }
                }
                let rows: Vec<(i32, i32)> = blit.damage().iter().map(|r| (r.y0, r.y1)).collect();
                assert_eq!(rows, [(y0, y1), (other.start, other.end)], "{what}: strips");
            }
        }
    }
}

/// [`blit_equals_scroll`] on `simd`.
///
/// Catches: the entering slot not widened to its line's ink; no second
/// strip, or at the wrong end; the strips of one direction used for both;
/// a move the wrong way; the margin forgotten (its frames may be equal all
/// the same, a strip grown to tiles hiding it); the surface damaged each
/// frame (equal frames too).
#[test]
#[ignore = "a5"]
fn simd_blit_equals_scroll() {
    blit_equals_scroll(true);
}

/// [`blit_equals_scroll`] on `metal`.
///
/// Catches: also strips rendered in place and never copied back.
#[test]
#[ignore = "a5"]
fn metal_blit_equals_scroll() {
    if gpu("metal_blit_equals_scroll") {
        blit_equals_scroll(false);
    }
}

/// A pixel marked in the block's target between two frames, in the third
/// line's slot, is moved by one line height with its row in both
/// directions, and every other pixel is the frame's: the kept rows come
/// from the move and are not rendered. A block in place has no target.
///
/// Catches: the whole surface rendered whatever [`TextFrames::damage`]
/// says; a strip that covers the kept lines; a move of a copy that is not
/// the target.
fn blit_keeps_the_moved_rows(simd: bool) {
    let c = tight();
    let lh = c.line_height;
    let marker = Color::new(1, 2, 3, 255);
    for (b, name) in a5_on(simd) {
        if b.renderer == TextRenderer::MetalInPlace {
            let mut w = TextFrames::new(b, page(&c), TILE).expect(name);
            step(&mut w, name);
            assert!(w.target_mut().is_none(), "{name}");
            continue;
        }
        if b.kind != TextKind::ScrollBlit {
            continue;
        }
        // A frame that goes on, and one that comes back.
        for (f, by) in [(2, -lh), (EXTRA + 1, lh)] {
            let mut w = TextFrames::new(b, page(&c), TILE).expect(name);
            for _ in 0..f {
                step(&mut w, name);
            }
            let (x, y) = (200, 2 * lh + 5);
            let held = w.target_mut().expect("the block's target");
            held.set_pixel(x, y as u32, marker);
            step(&mut w, name);
            let (scene, _) = page(&c).scene(b.placement, f64::from(lh) * wave(f) as f64, 1);
            let cpu = cpu_bytes(&scene, TILE).expect("cpu");
            let mut want = Target::from_bytes(c.size, cpu);
            want.set_pixel(x, (y + by) as u32, marker);
            assert!(w.pixels() == want.as_bytes(), "{name}: frame {f}");
        }
    }
}

/// [`blit_keeps_the_moved_rows`] on `simd`.
#[test]
#[ignore = "a5"]
fn simd_blit_keeps_the_moved_rows() {
    blit_keeps_the_moved_rows(true);
}

/// [`blit_keeps_the_moved_rows`] on `metal`.
#[test]
#[ignore = "a5"]
fn metal_blit_keeps_the_moved_rows() {
    if gpu("metal_blit_keeps_the_moved_rows") {
        blit_keeps_the_moved_rows(false);
    }
}

// ----------------------------------------------------------------- counts

/// Every count of the frames 0 to 11 of the a5 blocks on [`loose`]
/// against the table's rule worked in [`Oracle`]. Frame 0's
/// `rasters_made` is left out, as `typing`'s. The Steps row: Line `scroll`
/// makes 1 raster a frame, both ways and at the turns; `scroll-kept` holds
/// four y phases of a line and of a (glyph, x phase) at some frame and
/// never more (that its rasters are released with their line is in the
/// rasters held after each frame).
fn scroll_counts(simd: bool) {
    let c = loose();
    for (b, name) in a5_on(simd) {
        let mut w = TextFrames::new(b, page(&c), TILE).expect(name);
        let mut oracle = Oracle::new(&c, &b);
        let (mut made, mut phases, mut dropped) = (Vec::new(), 0, 0);
        let mut held = 0;
        for f in 0..FRAMES {
            step(&mut w, name);
            let got = w.counts().expect(name);
            let want = oracle.frame(f);
            let what = format!("{name}: frame {f}: {got:?}");
            let instances = want.scene.frame.instances.len() as u64;
            assert_eq!(got.instances, instances, "{what}");
            assert_eq!(got.fills, want.scene.fills.len() as u64, "{what}");
            if f > 0 {
                assert_eq!(got.rasters_made, want.made, "{what}");
                made.push(got.rasters_made);
                dropped += held + want.made - want.held;
            }
            assert_eq!(got.rasters_held, want.held, "{what}");
            assert_eq!(got.raster_bytes, want.raster_bytes, "{what}");
            assert_eq!(got.candidates.is_some(), !simd, "{what}");
            assert_eq!(got.keys_skipped.is_some(), !simd, "{what}");
            phases = phases.max(want.phases);
            held = want.held;
        }
        // What the page shows, so that the counts above say it.
        assert!(dropped > 0, "{name}: nothing is ever released");
        match (b.kind, b.placement) {
            (TextKind::ScrollKept, _) => assert_eq!(phases, 4, "{name}"),
            (_, LINE) => assert_eq!(made, [1; FRAMES as usize - 1], "{name}"),
            _ => assert!(made.iter().any(|&m| m > 0), "{name}: {made:?}"),
        }
    }
}

/// [`scroll_counts`] on `simd`.
///
/// Catches: every raster made each frame; rasters of lines that left the
/// page kept (Line then makes 0 on the way back); a raster made for a line
/// before it enters.
#[test]
#[ignore = "a5"]
fn simd_scroll_counts() {
    scroll_counts(true);
}

/// [`scroll_counts`] on `metal`.
///
/// READING: "its (glyph, x phase) leaves the page" is that no instance of
/// the frame draws it at any y phase.
///
/// Catches: also `scroll-kept` that releases what the frame does not use,
/// as `scroll` does (each phase made again); one that never releases; one
/// that holds three phases at most; one that keeps a glyph at every x
/// phase while one of them is on the page.
#[test]
#[ignore = "a5"]
fn metal_scroll_counts() {
    if gpu("metal_scroll_counts") {
        scroll_counts(false);
    }
}

// ------------------------------------------------------------- rows, items

/// The further rows of a `scroll-blit` block.
const BLIT_ROWS: [&str; 2] = ["blit_wall", "strips_wall"];

/// `out`'s rows by name, checked against section 3's list for `b`: each
/// once and no other, finite and not negative; the spans apart from one
/// another inside the frame's; on `metal`, in place or not, `gpu_frame`
/// less `gpu_flush` the render's GPU time.
fn scroll_rows(out: &FrameOut, b: &TextBlock, what: &str) -> BTreeMap<String, f64> {
    let rows: BTreeMap<String, f64> = out.rows.iter().cloned().collect();
    assert_eq!(rows.len(), out.rows.len(), "{what}: a row twice");
    let (simd, blit) = (
        b.renderer == TextRenderer::Simd,
        b.kind == TextKind::ScrollBlit,
    );
    let mut want: BTreeSet<&str> = ROWS.into();
    if !simd {
        want.extend(METAL_ROWS);
    }
    if blit {
        want.extend(BLIT_ROWS);
    }
    let got: BTreeSet<&str> = rows.keys().map(String::as_str).collect();
    assert_eq!(got, want, "{what}");
    for (k, v) in &rows {
        assert!(v.is_finite() && *v >= 0.0, "{what}: {k} {v}");
    }
    let mut spans = rows["build_wall"] + rows["prepare_wall"];
    assert!(rows["build_wall"] > 0.0, "{what}: {rows:?}");
    if blit {
        assert!(rows["blit_wall"] > 0.0, "{what}: {rows:?}");
        spans += rows["blit_wall"] + rows["strips_wall"];
    }
    assert!(spans <= rows["frame_wall"] + 1e-3, "{what}: {rows:?}");
    let Some((start, end)) = out.gpu else {
        assert!(simd, "{what}: no GPU span");
        return rows;
    };
    assert!(!simd, "{what}: a GPU span");
    let render = (end - start) * 1e6;
    assert!(render > 0.0, "{what}");
    let sum = render + rows["gpu_flush"];
    assert!(
        (rows["gpu_frame"] - sum).abs() <= 1e-3 * sum,
        "{what}: gpu_frame of {rows:?} is not the render's {render} and gpu_flush"
    );
    if blit {
        assert!(rows["strips_wall"] >= render, "{what}: {rows:?}");
    }
    rows
}

/// The rows of frames 1 to 3 of the a5 blocks of `simd` or `metal`
/// ([`scroll_rows`]). Frame 0, which is never timed, has nothing to move
/// and is not looked at.
fn scroll_rows_of_every_block(simd: bool) {
    for (b, name) in a5_on(simd) {
        let mut w = TextFrames::new(b, page(&loose()), TILE).expect(name);
        step(&mut w, name);
        let rows: Vec<BTreeMap<String, f64>> = (1..4)
            .map(|f| scroll_rows(&step(&mut w, name), &b, &format!("{name}: frame {f}")))
            .collect();
        if b.kind == TextKind::ScrollBlit {
            // A move of 100 kB against a render of two strips, the least of
            // the frames each, so that a preempted move is no failure.
            let least = |k: &str| rows.iter().map(|r| r[k]).fold(f64::INFINITY, f64::min);
            let (strips, blit) = (least("strips_wall"), least("blit_wall"));
            assert!(strips > blit, "{name}: strips {strips}, move {blit}");
        }
    }
}

/// [`scroll_rows_of_every_block`] on `simd`.
///
/// Catches: `blit_wall` or `strips_wall` missing, swapped, or on `scroll`
/// too; a span that holds another (`strips_wall` as the whole frame).
#[test]
#[ignore = "a5"]
fn simd_scroll_rows() {
    scroll_rows_of_every_block(true);
}

/// [`scroll_rows_of_every_block`] on `metal`; then Line `scroll` and
/// `scroll-blit` with the tail floor at one piece (design/019's T2), so
/// that the entering line is flushed early: `gpu_flush` is above 0 and in
/// `gpu_frame`.
///
/// Catches: also `scroll-blit` on `metal` without its GPU rows, or with
/// `gpu_cb_plain`; `strips_wall` that ends before the GPU does; no probe
/// set, or early flushes off, on the renderer of the copy back.
#[test]
#[ignore = "a5"]
fn metal_scroll_rows() {
    if !gpu("metal_scroll_rows") {
        return;
    }
    scroll_rows_of_every_block(false);
    for (b, name) in [A5[1], A5[5]] {
        let mut w = TextFrames::new(b, page(&loose()), TILE).expect(name);
        w.metal().expect("a metal block").set_tail_floor(1);
        step(&mut w, name);
        for f in 1..4 {
            let what = format!("{name}: frame {f}, flushed early");
            let rows = scroll_rows(&step(&mut w, name), &b, &what);
            assert!(rows["gpu_flush"] > 0.0, "{what}: {rows:?}");
        }
    }
}

/// [`text_checked`] on [`loose`], every a5 block: its items are `pixels`,
/// section 3's counts of the check's frames 2 and 3 ([`Oracle`]) and, for
/// `scroll-blit` alone, `image_bytes`, 4 W H; the frames go on from frame
/// 4, through the turn, equal to `cpu`'s.
///
/// READING: `image_bytes` is one value, as it is the block's and no
/// frame's.
///
/// Catches: the check's reference left at scroll 0 (the block would not
/// start); `image_bytes` on `scroll`, as W H, or of the strips; the frames
/// begun again at 0 on the check's target.
#[test]
#[ignore = "a5"]
fn the_check_gives_the_scrolls_items() {
    let metal = gpu("the_check_gives_the_scrolls_items");
    for (b, name) in A5 {
        if b.renderer != TextRenderer::Simd && !metal {
            continue;
        }
        let c = loose();
        let (mut w, items) = text_checked(b, name, &c, TILE).expect(name);
        let n = items.len();
        let mut items: BTreeMap<String, String> = items.into_iter().collect();
        assert_eq!(items.len(), n, "{name}: an item twice");
        let mut oracle = Oracle::new(&c, &b);
        let frames: Vec<Expected> = (0..4).map(|f| oracle.frame(f)).collect();
        let mut take = |k: &str| {
            items
                .remove(k)
                .unwrap_or_else(|| panic!("{name}: no item {k}"))
        };
        let pair = |g: fn(&Expected) -> u64| format!("{},{}", g(&frames[2]), g(&frames[3]));
        assert!(!take("pixels").is_empty(), "{name}");
        assert_eq!(
            take("instances"),
            pair(|e| e.scene.frame.instances.len() as u64),
            "{name}"
        );
        assert_eq!(
            take("fills"),
            pair(|e| e.scene.fills.len() as u64),
            "{name}"
        );
        assert_eq!(take("rasters_held"), pair(|e| e.held), "{name}");
        assert_eq!(take("raster_bytes"), pair(|e| e.raster_bytes), "{name}");
        assert_eq!(take("rasters_made"), pair(|e| e.made), "{name}");
        if b.renderer != TextRenderer::Simd {
            for k in METAL_ITEMS {
                let v = take(k);
                let v: Vec<u64> = v.split(',').map(|v| v.parse().expect(k)).collect();
                assert_eq!(v.len(), 2, "{name}: {k}");
                assert!(k != "candidates" || v.iter().all(|&n| n > 0), "{name}");
            }
        }
        if b.kind == TextKind::ScrollBlit {
            assert_eq!(take("image_bytes"), (4 * 208 * 130).to_string(), "{name}");
        }
        items.remove("note");
        assert!(items.is_empty(), "{name}: further items {items:?}");
        for f in 4..EXTRA + 2 {
            step(&mut w, name);
            let cpu = cpu_bytes(&oracle.scene(f).0, TILE).expect("cpu");
            assert!(w.pixels() == cpu, "{name}: frame {f} after the check");
        }
    }
}

/// No frame of a scrolling kind lays out, as `no_frame_lays_out` has it
/// for the other kinds: the font file is gone once the page is laid out,
/// and a period's first half still draws. A line that enters is prepared
/// from the page as laid out.
///
/// Catches: `TextPage::new` in `setup` or `frame`, as for the line that
/// enters.
#[test]
#[ignore = "a5"]
fn no_scroll_lays_out() {
    let test = "no_scroll_lays_out";
    let Some(font) = noto_sans() else {
        assert!(!corpus_required(), "{test}: {REQUIRE_CORPUS_VAR} is set");
        println!("SKIPPED: {test}: the corpus has no Noto Sans");
        return;
    };
    let metal = gpu(test);
    for (b, name) in A5 {
        if b.renderer != TextRenderer::Simd && !metal {
            continue;
        }
        let dir = TempDir::new("scroll-font");
        let copy = dir.0.join("font.ttf");
        std::fs::copy(&font, &copy).expect("a copy of the font");
        let c = PageConfig {
            text: TextSource::Font(copy),
            ..loose()
        };
        let mut w = TextFrames::new(b, page(&c), TILE).expect(name);
        drop(dir);
        assert!(TextPage::new(c).is_err(), "a layout without its font");
        for _ in 0..=EXTRA {
            step(&mut w, name);
        }
    }
}
